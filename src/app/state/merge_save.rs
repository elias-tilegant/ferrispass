//! The local half of a merge, the same for one with the cloud and one with
//! the file another program changed: what becomes of the vault once the save
//! of the merged content has ended.
//!
//! Who merged has held the writer slot of the file and has given it back
//! before this. What a cloud or the next save has to do comes after it.

use super::*;
use crate::custom_icon::CustomIcons;
use crate::keepass::{SaveAbortHandle, SaveError, SaveReceipt};

/// A merge on its way into the file.
pub(super) struct MergeSave {
    pub(super) target: PathBuf,
    pub(super) vault: VaultSessionId,
    /// The state of the vault the merge was made from.
    pub(super) base_generation: u64,
    /// Whether the save is to be followed by a push, as for any other.
    pub(super) sync_after: bool,
    /// Whether the vault takes the merge also if the save fails. It has to
    /// where nothing brings the other side back with the next try.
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

impl MergeSaved {
    fn is_installed(&self) -> bool {
        match self {
            Self::InTheFile { installed, .. }
            | Self::Unconfirmed { installed, .. }
            | Self::NotSaved { installed, .. } => *installed,
            Self::Overtaken => false,
        }
    }
}

/// The part that runs in the background: decodes the icons that came with the
/// merge, which can take seconds, and saves it. In this order, so that nothing
/// holds up installing the merge once its file is there. "Discard changes and
/// lock" stops the decoding before the next icon. The save is not started
/// then, so both copies of the merged database and the key go at once.
///
/// What comes back is what the vault becomes, for
/// [`AppState::finish_merge_save`].
pub(super) fn save_merge(
    payload: SavePayload,
    target: &Path,
    merged: Database,
    known: CustomIcons,
    abort: &SaveAbortHandle,
) -> (Result<SaveReceipt, SaveError>, Option<DecodedDatabase>) {
    match DecodedDatabase::with_abort(merged, known, abort) {
        Some(merged) => (payload.save_to_with_abort(target, abort), Some(merged)),
        None => (Err(SaveError::Aborted), None),
    }
}

impl AppState {
    /// `merged` is what the vault becomes. There is none if its decoding was
    /// aborted.
    pub(super) fn finish_merge_save(
        &mut self,
        merge: MergeSave,
        merged: Option<DecodedDatabase>,
        result: Result<SaveReceipt, SaveError>,
        cx: &mut Context<Self>,
    ) -> MergeSaved {
        let vault = merge.vault;
        let ended = self.install_or_not(merge, merged, result, cx);
        self.a_merge_has_ended(vault, ended.is_installed());
        ended
    }

    fn install_or_not(
        &mut self,
        merge: MergeSave,
        merged: Option<DecodedDatabase>,
        result: Result<SaveReceipt, SaveError>,
        cx: &mut Context<Self>,
    ) -> MergeSaved {
        let MergeSave {
            target,
            vault,
            base_generation,
            sync_after,
            keep_if_unsaved,
        } = merge;
        let receipt = match result {
            Ok(receipt) => receipt,
            Err(error) => {
                let installed = merged.filter(|_| keep_if_unsaved).is_some_and(|merged| {
                    self.install_unsaved_merge(&target, vault, base_generation, merged, cx)
                });
                let message = error.to_string();
                let trouble = error.trouble();
                self.save_failed(&target, vault, trouble, sync_after, message.clone(), cx);
                return MergeSaved::NotSaved { message, installed };
            }
        };
        // The merge was made from it, whatever was typed since.
        self.note_in_file(&target, vault, Some(base_generation));
        if self.document_generation_for_session(&target, vault) != Some(base_generation) {
            // What failed before is over all the same. The save that follows
            // is no repeat of it, and nobody may quit over it.
            if receipt.is_durable() && self.save_worked(vault) {
                cx.notify();
            }
            return MergeSaved::Overtaken;
        }
        let installed = merged
            .is_some_and(|merged| self.replace_database_for_session(&target, vault, merged, cx));
        // As it is with the merge in it, which is what the file has.
        let generation = installed
            .then(|| self.document_generation_for_session(&target, vault))
            .flatten();
        self.note_in_file(&target, vault, generation);
        if let Some(error) = receipt.durability_error() {
            let message = format!("Merge was written, but directory sync failed: {error}");
            self.save_unconfirmed(&target, vault, generation, sync_after, message.clone(), cx);
            return MergeSaved::Unconfirmed { message, installed };
        }
        if installed {
            self.note_saved_state(vault, generation);
            if self.save_worked(vault) {
                cx.notify();
            }
            self.apply_save_status_for_session(&target, vault, SaveStatus::Saved, cx);
        }
        MergeSaved::InTheFile { receipt, installed }
    }
}
