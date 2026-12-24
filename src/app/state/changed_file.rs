//! A save that finds its file written by another program: KeePassXC, a cloud
//! folder, a second Mac.
//!
//! The rules:
//!
//! 1. The save keeps its place as the one writer of the file, reads what is
//!    there with the key of the vault, merges it with the vault as it is by
//!    then, and writes the result over exactly the bytes it read. A discard
//!    stops it at any point before that.
//! 2. If the file changes once more in between, the round starts again, up to
//!    [`ROUNDS`] times. After that it is a failed save like any other, and
//!    `services::save_retry` goes on with it.
//! 3. A vault somebody edits while the merge is written lacks what the file
//!    has. Its next save must not replace that, so it is a merge as well.
//! 4. Only where nothing says which side is newer does the person decide. The
//!    question comes up after their own save, and only where they see it and
//!    nothing else is in the way: not without a visible main window, not over
//!    an open dialog, not for a vault behind another one, and never behind the
//!    lock. Until then the save counts as failed.
//! 5. While the question is up, no other save of the vault runs and no sync
//!    changes it. The answer goes into the vault first and into the file
//!    second, so whatever happens next comes on top of it.
//! 6. A file that doesn't open with this key, is damaged, is beyond the limits
//!    or has a format FerrisPass can't write is neither merged with nor
//!    replaced.
//!
//! What was read from the file goes away with the round, unless its question
//! is on the screen. A vault behind the lock keeps nothing of it.

use super::merge_save::{MergeSave, MergeSaved, save_merge};
use super::*;
use crate::keepass::merge::{Resolutions, apply_picks, diff};
use crate::keepass::{ChangedFile, SaveError, SaveReceipt, SaveTrouble, Unmergeable};

/// How often one save starts over because the file has changed once more.
const ROUNDS: u32 = 3;

/// A save on its way from a changed file to a merged one.
struct FileMerge {
    target: PathBuf,
    vault: VaultSessionId,
    /// As for any save. Somebody works on the vault then, so a question may
    /// come up.
    sync_after: bool,
    round: u32,
}

/// The question on the screen: the file, what differs, and what the person
/// has picked so far. It lives as long as [`Overlay::FileConflict`].
pub struct FileConflict {
    target: PathBuf,
    vault: VaultSessionId,
    file: ChangedFile,
    /// Shared with the screen, which reads it in every frame.
    pub report: Arc<ConflictReport>,
    pub picks: Resolutions,
    base_generation: u64,
}

impl std::fmt::Debug for FileConflict {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FileConflict")
            .field("conflict_count", &self.report.conflicts.len())
            .finish_non_exhaustive()
    }
}

/// The same side for everything the report asks about.
pub(super) fn all_picks(report: &ConflictReport, side: Side) -> Resolutions {
    let entries = report.conflicts.iter();
    let groups = report.group_conflicts.iter();
    Resolutions {
        entries: entries.map(|it| (it.id.clone(), side)).collect(),
        groups: groups.map(|it| (it.id.clone(), side)).collect(),
        metadata: report.metadata_conflict.is_some().then_some(side),
    }
}

/// Whether a merge has anything the vault it was made from didn't have. Two
/// databases can't be compared as a whole: the numbers their attachments have
/// may differ although the attachments are the same.
fn has_something_new(merged: &Database, vault: &Database) -> bool {
    merged.meta != vault.meta
        || merged.num_entries() != vault.num_entries()
        || merged.num_groups() != vault.num_groups()
        || !merged
            .iter_all_entries()
            .all(|entry| vault.entry(entry.id()).is_some_and(|it| *it == *entry))
        || !merged
            .iter_all_groups()
            .all(|group| vault.group(group.id()).is_some_and(|it| *it == *group))
}

impl AppState {
    /// Goes on with a save that found the file changed. It still holds the
    /// writer slot of the file.
    pub(super) fn merge_with_the_file(
        &mut self,
        target: PathBuf,
        vault: VaultSessionId,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) {
        let merge = FileMerge {
            target,
            vault,
            sync_after,
            round: 1,
        };
        self.look_at_the_file(merge, cx);
    }

    /// Whether the slot of the file is still that of this merge. It isn't
    /// once the changes were discarded.
    fn is_the_writer(&self, merge: &FileMerge) -> bool {
        let writer = self.saves_in_flight.get(&merge.target);
        writer.is_some_and(|queued| queued.owner == merge.vault)
    }

    fn look_at_the_file(&mut self, merge: FileMerge, cx: &mut Context<Self>) {
        let document = self.document_for_session(&merge.target, merge.vault);
        let writer = self.saves_in_flight.get(&merge.target);
        let (Some(document), Some(writer)) = (document, writer) else {
            return self.the_vault_is_gone(&merge, cx);
        };
        let read = document.changed_file_reader(&merge.target, &writer.abort);
        let task = cx.background_spawn(async move { read() });
        cx.spawn(async move |this, cx| {
            let file = task.await;
            let _ = this.update(cx, |state, cx| state.file_was_read(merge, file, cx));
        })
        .detach();
    }

    fn file_was_read(
        &mut self,
        mut merge: FileMerge,
        file: Result<ChangedFile, Unmergeable>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_the_writer(&merge) {
            return;
        }
        let file = match file {
            Ok(file) => file,
            Err(why) => return self.leave_the_file(merge, why.trouble, why.message, cx),
        };
        // Everything asked for until now is in the vault this merges.
        if let Some(queued) = self.saves_in_flight.get_mut(&merge.target)
            && queued
                .pending_session
                .take_if(|it| *it == merge.vault)
                .is_some()
        {
            merge.sync_after |= std::mem::take(&mut queued.sync_after);
        }
        let somebody_sees_it = crate::app::actions::main_window_is_visible(cx);
        let Some(document) = self.document_for_session(&merge.target, merge.vault) else {
            return self.the_vault_is_gone(&merge, cx);
        };
        let base_generation = document.generation();
        let report = diff(document.database(), file.database());
        let in_front = self.is_active_vault(&merge.target)
            && self.active_vault_session_id == Some(merge.vault);
        let plan = RemoteMergePlan::of(
            &report,
            in_front && somebody_sees_it,
            merge.sync_after,
            self.overlay.is_active(),
        );
        if plan == RemoteMergePlan::AutoMerge {
            let merged = apply_picks(
                document.database(),
                file.database(),
                &Resolutions::default(),
                &report,
            );
            match merged {
                Ok(merged) => self.write_over_the_file(merge, &file, merged, base_generation, cx),
                Err(error) => self.merge_is_blocked(merge, &error, cx),
            }
            return;
        }
        let target = merge.target.clone();
        let vault = merge.vault;
        let message = "The file and this vault both changed the same thing.";
        self.leave_the_file(merge, SaveTrouble::BothChanged, message.into(), cx);
        if plan == RemoteMergePlan::Ask {
            self.file_conflict = Some(Box::new(FileConflict {
                target,
                vault,
                file,
                picks: all_picks(&report, Side::Local),
                report: Arc::new(report),
                base_generation,
            }));
            self.overlay = Overlay::FileConflict;
        }
    }

    fn merge_is_blocked(
        &mut self,
        merge: FileMerge,
        error: &crate::keepass::merge::ApplyError,
        cx: &mut Context<Self>,
    ) {
        let message = format!("Merge blocked: {error}");
        self.leave_the_file(merge, SaveTrouble::ChangedElsewhere, message, cx);
    }

    /// The file stays as it is, and the changes stay in the vault.
    fn leave_the_file(
        &mut self,
        merge: FileMerge,
        trouble: SaveTrouble,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let queued = self.saves_in_flight.remove(&merge.target);
        let sync_after = merge.sync_after || queued.as_ref().is_some_and(|it| it.sync_after);
        self.save_failed(&merge.target, merge.vault, trouble, sync_after, message, cx);
        self.go_on_after(&merge, queued, cx);
    }

    /// Nobody has the vault any more. Its slot goes to whoever waits for it.
    fn the_vault_is_gone(&mut self, merge: &FileMerge, cx: &mut Context<Self>) {
        let queued = self.saves_in_flight.remove(&merge.target);
        self.go_on_after(merge, queued, cx);
    }

    /// Another session of the same file had asked for a save meanwhile. What
    /// this one asked for was part of the merge.
    fn go_on_after(
        &mut self,
        merge: &FileMerge,
        queued: Option<QueuedSave>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(queued) = queued else {
            return false;
        };
        let Some(other) = queued.pending_session.filter(|it| *it != merge.vault) else {
            return false;
        };
        self.start_save(merge.target.clone(), other, queued.sync_after, cx);
        true
    }

    /// For a merge nobody had to decide anything about. The vault takes it
    /// once it is in the file.
    fn write_over_the_file(
        &mut self,
        merge: FileMerge,
        file: &ChangedFile,
        mut merged: Database,
        base_generation: u64,
        cx: &mut Context<Self>,
    ) {
        let document = self.document_for_session(&merge.target, merge.vault);
        let writer = self.saves_in_flight.get(&merge.target);
        let (Some(document), Some(writer)) = (document, writer) else {
            return self.the_vault_is_gone(&merge, cx);
        };
        // Whether the vault gets anything it didn't have.
        let brings_something = has_something_new(&merged, document.database());
        // FerrisPass never changes the cipher or the cost of a vault, so if
        // they differ, somebody has set them in the other program.
        merged.config = file.database().config.clone();
        let payload = document.save_payload_over(merged.clone(), file);
        let known_icons = document.known_icons_with(file);
        let save = MergeSave {
            target: merge.target.clone(),
            vault: merge.vault,
            base_generation,
            sync_after: merge.sync_after,
            // It is merged again with the next try.
            keep_if_unsaved: false,
        };
        let abort = writer.abort.clone();
        let target = merge.target.clone();
        let task = cx.background_spawn(async move {
            save_merge(payload, &target, merged, known_icons, &abort)
        });
        cx.spawn(async move |this, cx| {
            let (result, merged) = task.await;
            let _ = this.update(cx, |state, cx| {
                state.merge_was_written(merge, save, merged, brings_something, result, cx);
            });
        })
        .detach();
    }

    fn merge_was_written(
        &mut self,
        mut merge: FileMerge,
        mut save: MergeSave,
        merged: Option<DecodedDatabase>,
        brings_something: bool,
        result: Result<SaveReceipt, SaveError>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_the_writer(&merge) {
            return;
        }
        if matches!(result, Err(SaveError::ExternalModification(_))) && merge.round < ROUNDS {
            merge.round += 1;
            return self.look_at_the_file(merge, cx);
        }
        let queued = self.saves_in_flight.remove(&merge.target);
        let sync_after = merge.sync_after || queued.as_ref().is_some_and(|it| it.sync_after);
        let owed_push = self.owes_a_push(merge.vault);
        // What came from the file is new to the cloud as well.
        let push = sync_after || brings_something;
        save.sync_after = push;
        match self.finish_merge_save(save, merged, result, cx) {
            MergeSaved::NotSaved { .. } | MergeSaved::Unconfirmed { .. } => {
                // As after any other save: what was asked for meanwhile gets
                // a try of its own. It may be what helps.
                if let Some((session, queued)) =
                    queued.and_then(|it| Some((it.pending_session?, it)))
                {
                    let push = queued.sync_after || push;
                    self.start_save(merge.target.clone(), session, push, cx);
                }
            }
            MergeSaved::Overtaken => {
                // A new slot: nobody can stop a save that is through.
                let mut writer = QueuedSave::new(merge.vault);
                if let Some(queued) = queued {
                    writer.pending_session = queued.pending_session;
                    writer.sync_after = queued.sync_after;
                }
                self.saves_in_flight.insert(merge.target.clone(), writer);
                self.apply_save_status_for_session(
                    &merge.target,
                    merge.vault,
                    SaveStatus::Saving,
                    cx,
                );
                merge.sync_after = sync_after;
                self.look_at_the_file(merge, cx);
            }
            MergeSaved::InTheFile { receipt, installed } => {
                if installed {
                    self.mark_vault_session_persisted(merge.vault);
                }
                // Nobody hears about a vault that is locked, also not whoever
                // has another one in front.
                if brings_something && self.vault_session_is_current(&merge.target, merge.vault) {
                    self.merged_files.push(file_name(&merge.target));
                    cx.notify();
                }
                if self.go_on_after(&merge, queued, cx) {
                    return;
                }
                if self.finish_deferred_lock_if_ready() {
                    cx.notify();
                    return;
                }
                if push || owed_push {
                    let bytes = receipt.bytes();
                    self.push_after_save(&merge.target, merge.vault, sync_after, bytes, cx);
                }
            }
        }
    }

    /// The question about a changed file, while it is on the screen.
    pub fn file_conflict(&self) -> Option<&FileConflict> {
        self.file_conflict
            .as_deref()
            .filter(|_| self.overlay == Overlay::FileConflict)
    }

    pub(super) fn file_conflict_mut(&mut self) -> Option<&mut FileConflict> {
        self.file_conflict
            .as_deref_mut()
            .filter(|_| self.overlay == Overlay::FileConflict)
    }

    /// Whether the question about the file of this vault is on the screen.
    pub(super) fn asks_about(&self, vault: VaultSessionId) -> bool {
        self.file_conflict().is_some_and(|it| it.vault == vault)
    }

    /// Takes what the person has picked into the vault, and saves it over the
    /// file they were asked about. If the vault has changed since then, the
    /// question comes again, and so it does if the file has and the new
    /// content is in question as well.
    ///
    /// The vault has the answer before it is written, so an edit in the
    /// meantime comes on top of it. That makes it an ordinary save from here
    /// on, with the retries, the lock and the discard of any other. The icons
    /// of the file were decoded before it was asked about.
    pub fn apply_file_conflict(&mut self, cx: &mut Context<Self>) {
        if self.overlay != Overlay::FileConflict {
            return;
        }
        self.overlay = Overlay::None;
        cx.notify();
        let Some(conflict) = self.file_conflict.take() else {
            return;
        };
        let FileConflict {
            target,
            vault,
            file,
            report,
            picks,
            base_generation,
        } = *conflict;
        let Some(document) = self.document_for_session(&target, vault) else {
            return;
        };
        if document.generation() != base_generation {
            self.request_save_for_session(target, vault, true, cx);
            return;
        }
        match apply_picks(document.database(), file.database(), &picks, &report) {
            Ok(mut merged) => {
                merged.config = file.database().config.clone();
                let merged = DecodedDatabase::of_known(merged, document.known_icons_with(&file));
                self.replace_database_for_session(&target, vault, merged, cx);
                self.request_save_over(target, vault, &file, cx);
            }
            Err(error) => {
                let merge = FileMerge {
                    target,
                    vault,
                    sync_after: true,
                    round: 1,
                };
                self.merge_is_blocked(merge, &error, cx);
            }
        }
    }

    /// The vaults that took in what another program had written, since the
    /// last time somebody asked. Behind the lock there is nobody to tell.
    pub(crate) fn take_merged_files(&mut self) -> Vec<String> {
        if !matches!(self.vault, VaultStatus::Open { .. }) {
            return Vec::new();
        }
        let mut vaults = std::mem::take(&mut self.merged_files);
        vaults.dedup();
        vaults
    }
}

#[cfg(test)]
mod tests;
