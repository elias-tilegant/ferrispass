//! The local half of a merge, the same for one with the cloud and one with
//! the file another program changed: what becomes of the vault once the save
//! of the merged content has ended.
//!
//! Who merged has held the writer slot of the file and has given it back
//! before this. What a cloud or the next save has to do comes after it.

use super::*;
use crate::keepass::{SaveError, SaveReceipt};

/// A merge on its way into the file.
pub(super) struct MergeSave {
    pub(super) target: PathBuf,
    pub(super) vault: VaultSessionId,
    /// What the vault becomes once it is in the file.
    pub(super) merged: Database,
    /// The state of the vault `merged` was made from.
    pub(super) base_generation: u64,
    /// Whether the save is to be followed by a push, as for any other.
    pub(super) sync_after: bool,
    /// Whether the vault takes the merge also if the save fails. It has to
    /// where the person may have chosen something, and where nothing would
    /// bring the other side back.
    pub(super) keep_if_unsaved: bool,
}

/// How the save of a merge ended. `installed`: the vault has the merge now.
pub(super) enum MergeSaved {
    InTheFile {
        receipt: SaveReceipt,
        installed: bool,
    },
    /// In the file, and macOS did not confirm it.
    Unconfirmed {
        message: String,
        installed: bool,
    },
    /// The vault was changed or locked away in the meantime. The file has the
    /// merge, and the vault doesn't.
    Overtaken,
    NotSaved {
        message: String,
        installed: bool,
    },
}

impl AppState {
    pub(super) fn finish_merge_save(
        &mut self,
        merge: MergeSave,
        result: Result<SaveReceipt, SaveError>,
        cx: &mut Context<Self>,
    ) -> MergeSaved {
        let MergeSave {
            target,
            vault,
            merged,
            base_generation,
            sync_after,
            keep_if_unsaved,
        } = merge;
        let receipt = match result {
            Ok(receipt) => receipt,
            Err(error) => {
                let installed = keep_if_unsaved
                    && self.install_unsaved_merge(&target, vault, base_generation, merged, cx);
                let message = error.to_string();
                let trouble = error.trouble();
                self.save_failed(&target, vault, trouble, sync_after, message.clone(), cx);
                return MergeSaved::NotSaved { message, installed };
            }
        };
        if self.document_generation_for_session(&target, vault) != Some(base_generation) {
            // What failed before is over all the same. The save that follows
            // is no repeat of it, and nobody may quit over it.
            if receipt.is_durable() && self.save_worked(vault) {
                cx.notify();
            }
            return MergeSaved::Overtaken;
        }
        let installed = self.replace_database_for_session(&target, vault, merged, cx);
        if let Some(error) = receipt.durability_error() {
            let message = format!("Merge was written, but directory sync failed: {error}");
            // As it is with the merge in it, which is what the file has.
            let generation = installed
                .then(|| self.document_generation_for_session(&target, vault))
                .flatten();
            self.save_unconfirmed(&target, vault, generation, sync_after, message.clone(), cx);
            return MergeSaved::Unconfirmed { message, installed };
        }
        if installed {
            if self.save_worked(vault) {
                cx.notify();
            }
            self.apply_save_status_for_session(&target, vault, SaveStatus::Saved, cx);
        }
        MergeSaved::InTheFile { receipt, installed }
    }
}
