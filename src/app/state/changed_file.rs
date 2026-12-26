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
//!    an open dialog, not while they type in an entry, not for a vault behind
//!    another one, and never behind the lock. Until then the save counts as
//!    failed.
//!    The new main window has a page for such questions, so there the save ends
//!    as failed at once and the question waits, see `differences`. A new master
//!    password does not wait with it: that change has failed.
//! 5. While the question is up, no other save of the vault runs and no sync
//!    changes it. The answer goes into the vault first and into the file
//!    second, so whatever happens next comes on top of it.
//! 6. A file that doesn't open with this key, is damaged, is beyond the limits
//!    or has a format FerrisPass can't write is neither merged with nor
//!    replaced.
//! 7. A new master password on its way into the file goes along with the merge,
//!    or with the save of the answer. The file must not have one side of the
//!    content and another key than the vault. If neither comes about, the change
//!    has failed, like after any other save. Whatever way a save or a merge
//!    ends, the change has an end with it, or another save that takes it along.
//! 8. If the password was all that was not in the file, no save follows a change
//!    that failed. The file is another program's by then, so nothing is sent
//!    either. What the cloud still lacks goes with the next save, and the sync
//!    says that it waits.
//!
//! What was read from the file goes away with the round, unless its question
//! is on the screen. A vault behind the lock keeps nothing of it.

use keepass::db::Entry;

use super::merge_save::{MergeSave, MergeSaved, save_merge};
use super::*;
use crate::keepass::merge::{Known, Resolutions, apply_picks, as_saved, can_be_merged, compare};
use crate::keepass::{ChangedFile, SaveError, SaveReceipt, SaveTrouble, Unmergeable};

/// How often one save starts over because the file has changed once more.
const ROUNDS: u32 = 3;

const BOTH_CHANGED: &str = "The file and this vault both changed the same thing.";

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
        || !merged.iter_all_entries().all(|entry| {
            vault
                .entry(entry.id())
                .is_some_and(|it| is_the_same(&it, &entry))
        })
        || !merged
            .iter_all_groups()
            .all(|group| vault.group(group.id()).is_some_and(|it| *it == *group))
}

/// A new entry has fields with nothing in them until the vault is opened again.
/// Those of the file have none, and that is not a change.
fn is_the_same(one: &Entry, other: &Entry) -> bool {
    one == other || as_saved(one) == as_saved(other)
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

    /// Gives the slot of the file back, and returns who waits behind it. If it
    /// is another save's by now, that one keeps it.
    fn give_back_the_slot(&mut self, merge: &FileMerge) -> Option<QueuedSave> {
        if !self.is_the_writer(merge) {
            return None;
        }
        self.saves_in_flight.remove(&merge.target)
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
            self.end_a_change_nobody_writes(merge.vault, SaveTrouble::Other, cx);
            return;
        }
        let file = match file {
            Ok(file) => file,
            Err(why) => {
                self.nobody_asks(merge.vault, false, cx);
                return self.leave_the_file(merge, why.trouble, why.message, cx);
            }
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
        let known = self.known_about_the_file(merge.vault);
        let report = compare(document.database(), file.database(), &known);
        if self.asks_in_the_window() && report.needs_the_window() {
            if let Err(error) = can_be_merged(document.database(), file.database()) {
                return self.merge_is_blocked(merge, &error, cx);
            }
            let vault = merge.vault;
            let is_open = self.vault_session_is_current(&merge.target, vault);
            self.leave_the_file(merge, SaveTrouble::BothChanged, BOTH_CHANGED.into(), cx);
            if is_open {
                let asked = (report, known, base_generation);
                self.ask_about_the_file(vault, file, asked, cx);
            }
            return;
        }
        let in_front = self.is_active_vault(&merge.target)
            && self.active_vault_session_id == Some(merge.vault);
        let plan = RemoteMergePlan::of(
            &report,
            in_front && somebody_sees_it,
            merge.sync_after,
            self.overlay.is_active() || self.has_an_unsaved_form_of(merge.vault, cx),
        );
        if plan == RemoteMergePlan::AutoMerge {
            let merged = apply_picks(
                document.database(),
                file.database(),
                &Resolutions::default(),
                &report,
            );
            match merged {
                Ok(merged) => {
                    self.a_merge_settles_it(merge.vault, false, cx);
                    self.write_over_the_file(merge, &file, merged, base_generation, cx);
                }
                Err(error) => self.merge_is_blocked(merge, &error, cx),
            }
            return;
        }
        if plan != RemoteMergePlan::Ask {
            return self.leave_the_file(merge, SaveTrouble::BothChanged, BOTH_CHANGED.into(), cx);
        }
        let target = merge.target.clone();
        let vault = merge.vault;
        self.file_conflict = Some(Box::new(FileConflict {
            target,
            vault,
            file,
            picks: all_picks(&report, Side::Local),
            report: Arc::new(report),
            base_generation,
        }));
        self.overlay = Overlay::FileConflict;
        // A new master password waits for the answer.
        self.count_as_failed(merge, SaveTrouble::BothChanged, BOTH_CHANGED.into(), cx);
    }

    fn merge_is_blocked(
        &mut self,
        merge: FileMerge,
        error: &crate::keepass::merge::ApplyError,
        cx: &mut Context<Self>,
    ) {
        let message = format!("Merge blocked: {error}");
        self.nobody_asks(merge.vault, false, cx);
        self.leave_the_file(merge, SaveTrouble::ChangedElsewhere, message, cx);
    }

    /// The file stays as it is, and the changes stay in the vault. A new
    /// master password doesn't get into it.
    fn leave_the_file(
        &mut self,
        merge: FileMerge,
        trouble: SaveTrouble,
        message: String,
        cx: &mut Context<Self>,
    ) {
        if self.the_new_key_was_not_saved(merge.vault, trouble, cx) {
            let queued = self.give_back_the_slot(&merge);
            return self.go_on_without_the_key(&merge, queued, cx);
        }
        self.count_as_failed(merge, trouble, message, cx);
    }

    fn count_as_failed(
        &mut self,
        merge: FileMerge,
        trouble: SaveTrouble,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let queued = self.give_back_the_slot(&merge);
        let sync_after = merge.sync_after || queued.as_ref().is_some_and(|it| it.sync_after);
        self.save_failed(&merge.target, merge.vault, trouble, sync_after, message, cx);
        self.go_on_after(&merge, queued, cx);
    }

    /// Nobody has the vault any more. Its slot goes to whoever waits for it.
    fn the_vault_is_gone(&mut self, merge: &FileMerge, cx: &mut Context<Self>) {
        let queued = self.give_back_the_slot(merge);
        self.end_a_change_nobody_writes(merge.vault, SaveTrouble::Other, cx);
        self.go_on_after(merge, queued, cx);
    }

    /// All that did not get into the file is a new master password.
    fn go_on_without_the_key(
        &mut self,
        merge: &FileMerge,
        queued: Option<QueuedSave>,
        cx: &mut Context<Self>,
    ) {
        self.nothing_else_is_unsaved(&merge.target, merge.vault);
        if !self.go_on_after(merge, queued, cx) {
            self.finish_deferred_lock_if_ready();
        }
    }

    /// The vault keeps its old master password, as its file does, and nothing
    /// else of it is unsaved.
    fn nothing_else_is_unsaved(&mut self, target: &Path, vault: VaultSessionId) {
        self.save_worked(vault);
        self.mark_vault_session_persisted(vault);
        self.set_save_status_for_session(target, vault, SaveStatus::Idle);
        self.publish_stalled_save();
        self.leave_the_push_to_the_next_save(target, vault);
    }

    /// The save before the new password may have left its push to it. By now
    /// the file is another program's, and nobody has looked at that yet, so
    /// there is nothing to send. If the cloud lacks something, that goes with
    /// the next save, and the sync says so. If it has everything, a sync that
    /// waited for this save has nothing to wait for any more.
    fn leave_the_push_to_the_next_save(&mut self, target: &Path, vault: VaultSessionId) {
        let sent = self
            .snapshot_sync_inputs(target)
            .and_then(|(config, _)| config.uploaded_local_revision);
        let saved = self
            .document_for_session(target, vault)
            .and_then(VaultDocument::own_revision);
        let waits = sent.is_none() || sent != saved;
        if waits {
            self.owed_pushes.insert(vault);
        }
        match self.sync_status_mut_for(target) {
            Some(status @ (SyncStatus::Idle | SyncStatus::Synced { .. })) if waits => {
                *status = SyncStatus::Waiting;
            }
            Some(status @ SyncStatus::Waiting) if !waits => *status = SyncStatus::Idle,
            _ => {}
        }
    }

    /// The question about a changed file goes, and nobody has answered it. A
    /// new master password that waited for the answer has failed with that.
    /// The caller has something new to say anyway.
    pub(super) fn drop_file_conflict(&mut self) {
        if let Some(conflict) = self.file_conflict.take()
            && self.end_key_change(conflict.vault, SaveTrouble::BothChanged)
        {
            self.nothing_else_is_unsaved(&conflict.target, conflict.vault);
        }
    }

    /// Another session of the same file can have asked for a save meanwhile.
    /// What this one asked for was part of the merge, but for a new master
    /// password. Returns whether another save goes on.
    fn go_on_after(
        &mut self,
        merge: &FileMerge,
        queued: Option<QueuedSave>,
        cx: &mut Context<Self>,
    ) -> bool {
        // Whoever asked for the cloud as well, the next save takes it along.
        let push = merge.sync_after || queued.as_ref().is_some_and(|it| it.sync_after);
        let waits = queued.and_then(|it| it.pending_session);
        if let Some(other) = waits.filter(|it| *it != merge.vault) {
            self.start_save(merge.target.clone(), other, push, cx);
        }
        self.go_on_with_the_new_key(&merge.target, push, cx)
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
        let mut payload = document.save_payload_over(merged.clone(), file);
        let new_key = self.new_key_for(merge.vault);
        if let Some(new) = new_key {
            payload = payload.with_key(new);
            new.is_noted_in(&mut merged);
        }
        let has_new_key = new_key.is_some();
        let known_icons = document.known_icons_with(file);
        let save = MergeSave {
            target: merge.target.clone(),
            vault: merge.vault,
            with_the_cloud: false,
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
                let written = (result, merged);
                state.merge_was_written(merge, save, brings_something, has_new_key, written, cx);
            });
        })
        .detach();
    }

    fn merge_was_written(
        &mut self,
        mut merge: FileMerge,
        mut save: MergeSave,
        brings_something: bool,
        has_new_key: bool,
        (result, merged): (Result<SaveReceipt, SaveError>, Option<DecodedDatabase>),
        cx: &mut Context<Self>,
    ) {
        if !self.is_the_writer(&merge) {
            let written = Some(save.base_generation);
            self.settle_the_new_key(merge.vault, has_new_key, written, &result, cx);
            return;
        }
        if matches!(result, Err(SaveError::ExternalModification(_))) && merge.round < ROUNDS {
            merge.round += 1;
            return self.look_at_the_file(merge, cx);
        }
        let queued = self.saves_in_flight.remove(&merge.target);
        if has_new_key {
            match &result {
                // Whatever comes next, the file has to be read with it.
                Ok(_) => {
                    let base = Some(save.base_generation);
                    let base = self.the_file_has_the_new_key(merge.vault, base, cx);
                    save.base_generation = base.unwrap_or(save.base_generation);
                }
                Err(error) if self.the_new_key_was_not_saved(merge.vault, error.trouble(), cx) => {
                    return self.go_on_without_the_key(&merge, queued, cx);
                }
                Err(_) => {}
            }
        }
        let sync_after = merge.sync_after || queued.as_ref().is_some_and(|it| it.sync_after);
        let owed_push = self.owes_a_push(merge.vault);
        // What came from the file is new to the cloud as well.
        let push = sync_after || brings_something;
        save.sync_after = push;
        match self.finish_merge_save(save, merged, result, cx) {
            MergeSaved::NotSaved { .. } | MergeSaved::Unconfirmed { .. } => {
                // As after any other save: what was asked for meanwhile gets
                // a try of its own. It may be what helps.
                if let Some(session) = queued.and_then(|it| it.pending_session) {
                    self.start_save(merge.target.clone(), session, push, cx);
                }
                self.go_on_with_the_new_key(&merge.target, push, cx);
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
                // A new password that came while the merge was written isn't
                // in there, and behind the lock the vault still waits for it.
                if installed && self.new_key_for(merge.vault).is_none() {
                    self.mark_vault_session_persisted(merge.vault);
                }
                // Nobody hears about a vault that is locked, also not whoever
                // has another one in front.
                if brings_something && self.vault_session_is_current(&merge.target, merge.vault) {
                    self.merged_files.push(merge.target.clone());
                    cx.notify();
                }
                let push = push || owed_push;
                merge.sync_after = push;
                if self.go_on_after(&merge, queued, cx) {
                    return;
                }
                if self.finish_deferred_lock_if_ready() {
                    cx.notify();
                    return;
                }
                if push {
                    let published = receipt.published();
                    self.push_after_save(&merge.target, merge.vault, sync_after, published, cx);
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

    /// Whether the question about the file at `path` is on the screen.
    pub fn asks_about_the_file(&self, path: &Path) -> bool {
        let vault = self.vault_session_id_for(path);
        vault.is_some_and(|vault| self.asks_about(vault))
    }

    /// The same for this vault.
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
        let merge = FileMerge {
            target: target.clone(),
            vault,
            sync_after: true,
            round: 1,
        };
        let Some(document) = self.document_for_session(&target, vault) else {
            return self.the_vault_is_gone(&merge, cx);
        };
        if document.generation() != base_generation {
            self.request_save_for_session(target, vault, true, cx);
            return;
        }
        match apply_picks(document.database(), file.database(), &picks, &report) {
            Ok(mut merged) => {
                merged.config = file.database().config.clone();
                let icons = document.known_icons_with(&file);
                let merged = {
                    let answers = picks.answers(&report);
                    document.answered(merged, file.database(), &answers, &Known::default(), icons)
                };
                self.replace_database_for_session(&target, vault, merged, cx);
                self.request_save_over(target, vault, &file, cx);
            }
            Err(error) => self.merge_is_blocked(merge, &error, cx),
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
        vaults.iter().map(|vault| file_name(vault)).collect()
    }
}

#[cfg(test)]
mod tests;
