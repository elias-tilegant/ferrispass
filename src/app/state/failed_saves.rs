//! Saves that did not reach their file: what went wrong, how often in a row,
//! and what the next try has to bring along. When the next try comes is up to
//! `services::save_retry`.
//!
//! A file that is gone is never made again by itself, whoever starts the save:
//! it may only have been moved, and then there would be two. Where its folder
//! still is, FerrisPass offers it, and [`AppState::make_the_file_again`] is the
//! only way to it.

use gpui::Task;

use super::save::Onto;
use super::*;
use crate::keepass::merge::ApplyError;
use crate::keepass::{SaveError, SaveTrouble};
use crate::platform::finder;

/// Why a save did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotWritten {
    pub trouble: SaveTrouble,
    /// The error in its own words, which are English. Only where the trouble
    /// has no name of its own, since a window quotes them then.
    exactly: Option<String>,
    /// See [`Self::the_file_can_be_made_again`].
    can_make_the_file_again: bool,
    /// See [`Self::a_discard_takes_the_entry`].
    is_another_vault: bool,
}

impl NotWritten {
    pub(crate) fn new(trouble: SaveTrouble, error: impl ToString) -> Self {
        Self {
            trouble,
            exactly: (trouble == SaveTrouble::Other).then(|| error.to_string()),
            ..trouble.into()
        }
    }

    /// The file opens with the key of the vault and cannot be put together with
    /// it. It may be another vault.
    pub(crate) fn not_merged(error: &ApplyError) -> Self {
        Self {
            is_another_vault: matches!(error, ApplyError::DifferentRoots),
            ..SaveTrouble::ChangedElsewhere.into()
        }
    }

    /// Whether an entry with changes that are not saved is lost with those of
    /// the vault. The discard itself leaves it where it waits, and it comes back
    /// with the vault. But it is sealed for the key the vault has now, and only
    /// for this vault. So it does not if the file has another key by now or is
    /// another vault.
    ///
    /// Only what a save has seen counts. After any other failure nobody has
    /// opened the file, and then it is taken for the vault it was.
    pub fn a_discard_takes_the_entry(&self) -> bool {
        self.trouble == SaveTrouble::OtherKey || self.is_another_vault
    }

    /// Whether the file is gone while its folder is there and takes a new one.
    /// Nobody knows it before somebody has looked at the folder.
    pub fn the_file_can_be_made_again(&self) -> bool {
        self.trouble == SaveTrouble::Missing && self.can_make_the_file_again
    }

    /// The file is gone, and its folder is there.
    #[cfg(test)]
    pub(crate) fn only_the_file_is_missing() -> Self {
        Self {
            can_make_the_file_again: true,
            ..SaveTrouble::Missing.into()
        }
    }

    pub fn exactly(&self) -> Option<&str> {
        self.exactly.as_deref()
    }
}

impl From<SaveTrouble> for NotWritten {
    fn from(trouble: SaveTrouble) -> Self {
        Self {
            trouble,
            exactly: None,
            can_make_the_file_again: false,
            is_another_vault: false,
        }
    }
}

impl From<&SaveError> for NotWritten {
    fn from(error: &SaveError) -> Self {
        Self::new(error.trouble(), error)
    }
}

/// An error of the disk, in these words.
#[cfg(test)]
impl From<&str> for NotWritten {
    fn from(error: &str) -> Self {
        Self::new(SaveTrouble::Other, error)
    }
}

/// The last save of a vault failed. Kept until a later one is through or the
/// changes are given up.
#[derive(Debug)]
pub(super) struct FailedSave {
    why: NotWritten,
    /// Tries in a row that failed, since the last time somebody asked.
    tries: u32,
    /// All of them, which tells one failure from the next.
    failures: u32,
    /// The state of the vault that is in the file and waits for macOS's word.
    /// Until something changes, there is nothing to write.
    unconfirmed: Option<u64>,
    /// The question failed too, so everything is written again next time. What
    /// the file has still waits for that word.
    question_failed: bool,
    /// The last look at the folder, while it takes. See
    /// [`AppState::look_at_the_folder`].
    look: Option<Task<()>>,
}

/// A vault with changes that are not in its file, and nobody writing them.
/// Two of them are equal while nothing was tried in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnsavedVault {
    session: VaultSessionId,
    failures: u32,
    pub(crate) trouble: SaveTrouble,
    pub(crate) tries: u32,
}

#[cfg(test)]
impl AppState {
    /// The last save of the open vault failed for `trouble`.
    pub(crate) fn fail_save_for_test(&mut self, trouble: SaveTrouble) {
        let session = self.active_vault_session_id.expect("an open vault");
        let why = NotWritten::new(trouble, "/geheim");
        let failed = FailedSave {
            why: why.clone(),
            tries: 1,
            failures: 1,
            unconfirmed: None,
            question_failed: false,
            look: None,
        };
        self.failed_saves.insert(session, failed);
        self.save_status = SaveStatus::Failed(why);
    }

    /// Gives every failed save another reason, for a screen that shows it.
    pub(crate) fn pretend_the_reason_is(&mut self, trouble: SaveTrouble, cx: &mut Context<Self>) {
        for failed in self.failed_saves.values_mut() {
            failed.why = NotWritten::new(trouble, "/geheim");
        }
        cx.notify();
    }

    /// A try of the vault behind the lock is past the point where it can be
    /// stopped, and does not end.
    pub(crate) fn pretend_a_try_publishes(&mut self, cx: &mut Context<Self>) {
        let session = self.failed_session_behind_the_lock().expect("a vault");
        let path = self.path_for_vault_session(session).expect("its file");
        let writer = QueuedSave::new(session);
        assert!(writer.abort.try_begin_publish());
        self.saves_in_flight.insert(path, writer);
        cx.notify();
    }
}

#[cfg(test)]
impl UnsavedVault {
    /// Whether nothing was tried in between, even if somebody asked for it.
    pub(crate) fn is_the_same_failure(&self, other: &Self) -> bool {
        (self.session, self.failures) == (other.session, other.failures)
    }
}

impl AppState {
    /// Every vault with unsaved changes that nobody is writing, also one
    /// behind another vault or behind the lock.
    pub(crate) fn unsaved_vaults(&self) -> Vec<UnsavedVault> {
        self.unpersisted_vault_sessions
            .iter()
            .copied()
            .filter(|session| !self.save_queue_contains_session(*session))
            .filter(|session| self.path_for_vault_session(*session).is_some())
            .map(|session| {
                let failed = self.failed_saves.get(&session);
                UnsavedVault {
                    session,
                    failures: failed.map_or(0, |failed| failed.failures),
                    trouble: failed.map(|failed| failed.why.trouble).unwrap_or_default(),
                    tries: failed.map_or(0, |failed| failed.tries),
                }
            })
            .collect()
    }

    /// One more try for `vault`, unless something happened to it since it was
    /// looked at: another save, a discard, a lock that threw it away.
    pub(crate) fn save_unsaved_vault(&mut self, vault: UnsavedVault, cx: &mut Context<Self>) {
        if self.unsaved_vaults().contains(&vault)
            && let Some(path) = self.path_for_vault_session(vault.session)
        {
            // The push that waits for this save is added there.
            self.start_save(path, vault.session, false, cx);
        }
    }

    /// Somebody asked for a save. That also goes for the other vaults that
    /// wait: what stood in their way may be the same. Whoever asks gets a try
    /// even where FerrisPass sees no use in one: the file may be the old one
    /// again.
    pub fn save_on_request(&mut self, cx: &mut Context<Self>) {
        self.save_async(cx);
        self.try_unsaved_vaults(|_| true, cx);
    }

    /// Tries every vault that waits, at once, unless the same save can't work
    /// there until somebody has looked at the vault.
    pub(crate) fn retry_unpersisted_vault_saves(&mut self, cx: &mut Context<Self>) {
        self.try_unsaved_vaults(|trouble| trouble.remedy().saving_again_helps(), cx);
    }

    /// Whatever changed the situation makes the pauses start small again.
    fn try_unsaved_vaults(&mut self, which: fn(SaveTrouble) -> bool, cx: &mut Context<Self>) {
        for failed in self.failed_saves.values_mut() {
            failed.tries = 0;
        }
        for vault in self.unsaved_vaults() {
            if which(vault.trouble) {
                self.save_unsaved_vault(vault, cx);
            }
        }
    }

    /// Notes a save that failed and says so, also for a vault nobody looks at.
    pub(super) fn save_failed(
        &mut self,
        target: &Path,
        session_id: VaultSessionId,
        why: impl Into<NotWritten>,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) {
        let why = why.into();
        if self.unpersisted_vault_sessions.contains(&session_id) {
            let before = self.failed_saves.get(&session_id);
            let (tries, failures) = before.map_or((0, 0), |it| (it.tries, it.failures));
            // The file may still have an older state that waits for that word.
            let now = self.document_generation_for_session(target, session_id);
            let unconfirmed = before.and_then(|it| it.unconfirmed);
            let is_missing = why.trouble == SaveTrouble::Missing;
            // Until the look at the folder is through, what is known stays, or
            // a button would come and go with every try.
            let known = before.is_some_and(|it| it.why.the_file_can_be_made_again());
            let failed = FailedSave {
                why: NotWritten {
                    can_make_the_file_again: is_missing && known,
                    ..why.clone()
                },
                tries: tries.saturating_add(1),
                failures: failures.wrapping_add(1),
                unconfirmed,
                question_failed: unconfirmed.is_some() && unconfirmed == now,
                look: None,
            };
            self.failed_saves.insert(session_id, failed);
            if is_missing {
                self.look_at_the_folder(target, session_id, cx);
            }
            if sync_after {
                self.owed_pushes.insert(session_id);
            }
        }
        // A sync can have left the rest to this save. Without one nothing would end
        // it, and as long as it runs nobody looks at the copy. An upload from before
        // the vault was locked says nothing to this session. The next interval takes it
        // up like a sync that has failed.
        let session = self.sync_session_for(target);
        let is_on_its_way = self.remote_merges_in_flight.contains_key(target)
            || self.syncs_in_flight.get(target).is_some_and(|sync| {
                let waits = sync.pending.as_ref().map(|pending| pending.session);
                session == Some(sync.owner) || (session.is_some() && session == waits)
            });
        if session.is_some_and(|session| session.vault == session_id)
            && !is_on_its_way
            && let Some(status @ SyncStatus::Syncing) = self.sync_status_mut_for(target)
        {
            *status = SyncStatus::Waiting;
        }
        self.apply_save_status_for_session(target, session_id, SaveStatus::Failed(why), cx);
        cx.notify();
    }

    /// Finds out whether the file could be made again, in the background: a disk
    /// that is gone can keep whoever asks for it waiting.
    fn look_at_the_folder(
        &mut self,
        target: &Path,
        session_id: VaultSessionId,
        cx: &mut Context<Self>,
    ) {
        let document = self.document_for_session(target, session_id);
        // A save that runs looks by itself if it fails.
        let Some(is_free) = document.and_then(|it| it.old_place_is_free(target)) else {
            return;
        };
        let folder = target.parent().map(Path::to_path_buf);
        let look = cx.background_spawn(async move {
            is_free() && folder.is_some_and(|folder| finder::takes_a_file(&folder))
        });
        self.go_by_the_look(look, session_id, cx);
    }

    /// Goes by what `look` finds, unless another one begins before it is
    /// through: that one has seen the disk later.
    fn go_by_the_look(
        &mut self,
        look: Task<bool>,
        session_id: VaultSessionId,
        cx: &mut Context<Self>,
    ) {
        let failed = self.failed_saves.get_mut(&session_id);
        let Some(failed) = failed.filter(|it| it.why.trouble == SaveTrouble::Missing) else {
            return;
        };
        // The one before it ends here.
        failed.look = Some(cx.spawn(async move |this, cx| {
            let can_make_it = look.await;
            let _ = this.update(cx, |state, cx| {
                if let Some(failed) = state.failed_saves.get_mut(&session_id) {
                    failed.why.can_make_the_file_again = can_make_it;
                    cx.notify();
                }
            });
        }));
    }

    /// Looks at the folder of the open vault once more if its file was gone, for
    /// somebody who wants to know what to do about it now. Its disk can be back,
    /// and until the next try nobody else finds out.
    pub(crate) fn look_for_the_old_place(&mut self, cx: &mut Context<Self>) {
        let VaultStatus::Open { path, .. } = &self.vault else {
            return;
        };
        let target = path.clone();
        if let Some(session_id) = self.active_vault_session_id
            && self.trouble_of(session_id) == Some(SaveTrouble::Missing)
        {
            self.look_at_the_folder(&target, session_id, cx);
        }
    }

    /// Makes the file of the open vault again in its old place, with everything
    /// in the vault. Only for somebody who has asked for this very thing, and
    /// for one save. If another one is under way, it is the one after that,
    /// unless there is a file by then.
    pub fn make_the_file_again(&mut self, cx: &mut Context<Self>) {
        let VaultStatus::Open { path, .. } = &self.vault else {
            return;
        };
        let target = path.clone();
        let Some(session_id) = self.active_vault_session_id else {
            return;
        };
        let failed = self.failed_saves.get(&session_id);
        if failed.is_some_and(|it| it.why.the_file_can_be_made_again()) {
            self.start_writing(target, session_id, true, Onto::ItsOldPlace, cx);
        }
    }

    /// Notes that the file has the vault as it was at `generation`, and that
    /// macOS did not confirm it. `sync_after` as for a save that failed.
    pub(super) fn save_unconfirmed(
        &mut self,
        target: &Path,
        session_id: VaultSessionId,
        generation: Option<u64>,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) {
        self.save_failed(target, session_id, SaveTrouble::Unconfirmed, sync_after, cx);
        if let Some(failed) = self.failed_saves.get_mut(&session_id) {
            failed.unconfirmed = generation;
            failed.question_failed = false;
        }
    }

    /// Whether the file has this very state of the vault already, and only
    /// macOS's word is missing.
    pub(super) fn only_confirmation_is_missing(
        &self,
        target: &Path,
        session_id: VaultSessionId,
    ) -> bool {
        let failed = self.failed_saves.get(&session_id);
        let failed = failed.filter(|failed| !failed.question_failed);
        let written = failed.and_then(|failed| failed.unconfirmed);
        written.is_some() && written == self.document_generation_for_session(target, session_id)
    }

    /// The changes since the last state in the file were given up, so
    /// `generation` is that state again. Returns whether macOS has yet to
    /// confirm it, which the next save asks for then, or it writes all again.
    pub(super) fn still_waits_for_confirmation(
        &mut self,
        session_id: VaultSessionId,
        generation: u64,
    ) -> bool {
        let failed = self.failed_saves.get_mut(&session_id);
        let Some(failed) = failed.filter(|failed| failed.unconfirmed.is_some()) else {
            return false;
        };
        failed.unconfirmed = Some(generation);
        failed.why = SaveTrouble::Unconfirmed.into();
        failed.look = None;
        true
    }

    /// A save is in the file for good, so whatever failed before it is over,
    /// also if a later change is still on its way. Returns whether something
    /// had failed, or somebody has waited for it.
    pub(super) fn save_worked(&mut self, session_id: VaultSessionId) -> bool {
        let had_failed = self.failed_saves.remove(&session_id).is_some();
        self.saved_copies.remove(&session_id);
        self.drop_outdated_advice();
        self.answers_are_saved(session_id) || had_failed
    }

    /// Whether a save that failed was to be followed by a push to the cloud.
    /// The last save of the vault makes up for it.
    pub(super) fn owes_a_push(&self, session_id: VaultSessionId) -> bool {
        self.owed_pushes.contains(&session_id)
    }

    /// Why the last save of the vault failed, also while another try runs.
    pub(super) fn trouble_of(&self, session_id: VaultSessionId) -> Option<SaveTrouble> {
        self.failed_saves
            .get(&session_id)
            .map(|failed| failed.why.trouble)
    }

    /// The same, as far as there is something to say about it. That both sides
    /// have changed is over once nothing is left to choose. A save that fails
    /// after that has a reason of its own. The vault is not saved before it is
    /// through, so quitting and the lock ask [`Self::trouble_of`].
    pub(super) fn trouble_to_say(&self, session_id: VaultSessionId) -> Option<SaveTrouble> {
        self.unless_it_is_settled(session_id, self.trouble_of(session_id)?)
    }

    fn unless_it_is_settled(
        &self,
        session_id: VaultSessionId,
        trouble: SaveTrouble,
    ) -> Option<SaveTrouble> {
        let is_over = trouble == SaveTrouble::BothChanged && self.nothing_to_choose(session_id);
        (!is_over).then_some(trouble)
    }

    pub(super) fn save_has_failed_before(&self, session_id: VaultSessionId) -> bool {
        self.failed_saves.contains_key(&session_id)
    }

    /// Whether the last save of the vault at `target` is in its file, also if the
    /// vault is behind the lock. Not if it failed or waits for an answer. And not if
    /// it left its push to the next one because the file is another program's by now:
    /// nobody has looked at what that has kept.
    pub fn last_save_is_in_the_file(&self, target: &Path) -> bool {
        let vault = self.vault_session_id_for(target);
        let waits = vault.is_some_and(|vault| self.decides_before_the_cloud(vault));
        let is_its = |vault: &VaultSessionId| {
            let path = self.path_for_vault_session(*vault);
            path.is_some_and(|path| path == target)
        };
        let mut late = self.failed_saves.keys().chain(&self.owed_pushes);
        !waits && !late.any(is_its)
    }

    /// Whether writers are running and each of them only repeats a save that
    /// failed. Such a writer closes no way out that the failure had opened: a
    /// try that hangs on a dead disk must not hold anybody up.
    pub(super) fn only_repeats_run(&self) -> bool {
        !self.saves_in_flight.is_empty()
            && self
                .saves_in_flight
                .values()
                .all(|queued| self.save_has_failed_before(queued.owner))
    }

    /// The vaults whose changes would be lost now, the one that was unlocked
    /// first in front. Empty while a save runs that only has to end.
    pub(super) fn stalled_vaults(&self) -> Vec<(VaultSessionId, String)> {
        if !self.saves_in_flight.is_empty() && !self.only_repeats_run() {
            return Vec::new();
        }
        let mut stalled: Vec<_> = self
            .unpersisted_vault_sessions
            .iter()
            .filter(|session| self.save_is_stalled(**session))
            .filter_map(|session| {
                let path = self.path_for_vault_session(*session)?;
                Some((*session, file_name(&path)))
            })
            .collect();
        stalled.sort_by_key(|(session, _)| session.0);
        stalled
    }

    /// Whether the last save of the vault failed and nothing but a repeat of
    /// it is running.
    fn save_is_stalled(&self, session_id: VaultSessionId) -> bool {
        self.save_has_failed_before(session_id)
            || matches!(
                self.save_status_for_session(session_id),
                Some(SaveStatus::Failed(_))
            )
    }

    /// Why the save the window shows as failed did not work: that of the open
    /// vault, or one the lock waits for. `None` while nothing has failed.
    /// The reason stays while a repeat runs, so that nothing in the window
    /// jumps with every try. [`Self::save_status`] says whether one does.
    /// Whatever says something about it asks [`Self::save_trouble_to_say`].
    pub fn save_trouble(&self) -> Option<SaveTrouble> {
        let session = self.session_the_window_shows_as_failed()?;
        self.why_not_saved(session).map(|why| why.trouble)
    }

    /// What there is to say about that save, see [`Self::trouble_to_say`].
    pub fn save_trouble_to_say(&self) -> Option<SaveTrouble> {
        let session = self.session_the_window_shows_as_failed()?;
        self.unless_it_is_settled(session, self.save_trouble()?)
    }

    fn session_the_window_shows_as_failed(&self) -> Option<VaultSessionId> {
        match &self.vault {
            VaultStatus::LockedPendingSave => self.failed_session_behind_the_lock(),
            VaultStatus::Open { .. } => self
                .active_vault_session_id
                .filter(|session| self.save_is_stalled(*session)),
            _ => None,
        }
    }

    /// Why the last save of the vault in front failed, for the sheet that says
    /// what to do. A repeat changes nothing before it is over, so the text
    /// stays while somebody reads it.
    pub fn save_advice(&self) -> Option<&NotWritten> {
        self.why_not_saved(self.active_vault_session_id?)
    }

    /// Only the status knows it of a vault that had nothing unsaved.
    pub(super) fn why_not_saved(&self, session: VaultSessionId) -> Option<&NotWritten> {
        if let Some(failed) = self.failed_saves.get(&session) {
            return Some(&failed.why);
        }
        match self.save_status_for_session(session)? {
            SaveStatus::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// Closes the sheet about a failed save once there is none.
    pub(super) fn drop_outdated_advice(&mut self) {
        if self.overlay == Overlay::NotSaved && self.save_advice().is_none() {
            self.overlay = Overlay::None;
        }
    }

    /// The failed save the screen behind the lock speaks of, in its text and
    /// with its buttons, and the same one each time.
    pub(super) fn failed_session_behind_the_lock(&self) -> Option<VaultSessionId> {
        self.deferred_lock_sessions
            .keys()
            .copied()
            .filter(|session| self.save_is_stalled(*session))
            .min_by_key(|session| self.place_behind_the_lock(*session))
    }

    /// Vaults that saving again can help come first, and then the one that was
    /// unlocked first. Giving up the changes gives up those of every vault, so
    /// that is no advice while one of them can still be saved.
    pub(super) fn place_behind_the_lock(&self, session: VaultSessionId) -> impl Ord + use<> {
        let failed = self.failed_saves.get(&session);
        let hopeless = failed.is_some_and(|it| !it.why.trouble.remedy().saving_again_helps());
        (hopeless, session.0)
    }

    /// Whether changes wait behind the lock and all of them are in their files
    /// already, only macOS has not confirmed that yet.
    pub fn changes_behind_the_lock_are_written(&self) -> bool {
        let mut held = self.deferred_lock_sessions.keys().peekable();
        held.peek().is_some()
            && held.all(|session| self.trouble_of(*session) == Some(SaveTrouble::Unconfirmed))
    }

    /// Whether saving again can do anything for the vault the screen behind
    /// the lock speaks of.
    pub fn saving_again_can_help(&self) -> bool {
        self.save_trouble()
            .is_some_and(|trouble| trouble.remedy().saving_again_helps())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(state: &mut AppState, name: &str) -> (PathBuf, VaultSessionId) {
        let path = PathBuf::from(format!("/nonexistent/ferrispass-failed-saves/{name}.kdbx"));
        let snapshot = VaultSnapshot::new(crate::domain::VaultGroup::default());
        let document = VaultDocument::new(Database::new(), snapshot, "pw".to_string(), None);
        state.open_for_test(path.clone(), document);
        let session = state.active_vault_session_id.expect("the vault is open");
        (path, session)
    }

    /// The same vault takes the entry back whatever its merge fails at, and only
    /// another one does not.
    #[test]
    fn only_another_vault_does_not_take_the_entry_back() {
        for error in [
            ApplyError::CustomIconUnrecoverable { id: String::new() },
            ApplyError::DatabaseMerge(String::new()),
            ApplyError::DatabaseMergeWarnings(String::new()),
        ] {
            let why = NotWritten::not_merged(&error);
            assert_eq!(why, SaveTrouble::ChangedElsewhere.into(), "{error}");
            assert!(!why.a_discard_takes_the_entry(), "{error}");
        }
        let why = NotWritten::not_merged(&ApplyError::DifferentRoots);
        assert_eq!(why.trouble, SaveTrouble::ChangedElsewhere);
        assert!(why.a_discard_takes_the_entry());
    }

    /// A vault with a writer waits for nothing else, and a try that comes
    /// late, after another save has begun, starts nothing.
    #[gpui::test]
    fn a_vault_has_one_save_at_a_time(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (path, session) = open(state, "work");
            state.mark_vault_session_unpersisted(session);
            state.save_failed(&path, session, "disk", true, cx);
            let late = state.unsaved_vaults()[0];

            state
                .saves_in_flight
                .insert(path.clone(), QueuedSave::new(session));
            assert_eq!(state.unsaved_vaults(), []);
            state.save_unsaved_vault(late, cx);
            state.retry_unpersisted_vault_saves(cx);
            let running = &state.saves_in_flight[&path];
            assert_eq!(running.pending_session, None, "a second save was queued");

            // That save failed as well, so the late try is about the past.
            state.saves_in_flight.clear();
            state.save_failed(&path, session, "disk", true, cx);
            state.save_unsaved_vault(late, cx);
            assert!(state.saves_in_flight.is_empty(), "the late try ran");
        });
    }

    /// A look that waited for a disk that was gone says what was there before.
    /// It does not come after a later one.
    #[gpui::test]
    fn only_the_last_look_at_the_folder_counts(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        let session = state.update(cx, |state, cx| {
            let (path, session) = open(state, "work");
            state.mark_vault_session_unpersisted(session);
            state.save_failed(&path, session, SaveTrouble::Missing, false, cx);
            session
        });
        let slow = std::time::Duration::from_secs(60);
        for found in [true, false] {
            state.update(cx, |state, cx| {
                let timer = cx.background_executor().timer(slow);
                let waited = cx.background_spawn(async move {
                    timer.await;
                    !found
                });
                state.go_by_the_look(waited, session, cx);
                state.go_by_the_look(Task::ready(found), session, cx);
            });
            for _ in 0..2 {
                cx.run_until_parked();
                state.read_with(cx, |state, _| {
                    let why = state.save_advice().expect("it failed");
                    assert_eq!(why.the_file_can_be_made_again(), found);
                });
                cx.executor().advance_clock(slow);
            }
        }
    }

    /// Somebody takes the last change back, and what is open is in the file. A
    /// look at the folder that still runs has nothing to add to that.
    #[gpui::test]
    fn a_look_ends_with_the_reason_it_was_for(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (path, session) = open(state, "work");
            state.mark_vault_session_unpersisted(session);
            state.save_failed(&path, session, SaveTrouble::Missing, false, cx);
            state.go_by_the_look(Task::ready(true), session, cx);
            let failed = state.failed_saves.get_mut(&session).expect("it failed");
            failed.unconfirmed = Some(1);
            assert!(state.still_waits_for_confirmation(session, 1));
        });
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            let unconfirmed = NotWritten::from(SaveTrouble::Unconfirmed);
            assert_eq!(state.save_advice(), Some(&unconfirmed));
        });
    }

    /// The disk is back, and it is full. Nothing of the missing file is left in
    /// what is said about that.
    #[gpui::test]
    fn another_reason_knows_nothing_of_the_missing_file(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (path, session) = open(state, "work");
            state.mark_vault_session_unpersisted(session);
            state.save_failed(&path, session, SaveTrouble::Missing, false, cx);
            let failed = state.failed_saves.get_mut(&session).expect("it failed");
            failed.why = NotWritten::only_the_file_is_missing();
            let plain = |trouble: SaveTrouble| NotWritten::from(trouble);
            state.save_failed(&path, session, SaveTrouble::Missing, false, cx);
            assert_eq!(
                state.save_advice(),
                Some(&NotWritten::only_the_file_is_missing())
            );
            // The status is only about the save that failed.
            assert_eq!(
                state.save_status,
                SaveStatus::Failed(plain(SaveTrouble::Missing))
            );
            state.save_failed(&path, session, SaveTrouble::NoRoom, false, cx);
            assert_eq!(state.save_advice(), Some(&plain(SaveTrouble::NoRoom)));
        });
    }

    /// A sync writes to the file of a vault that has nothing unsaved, too. If
    /// that fails, the sheet has the same reason for it as for any other.
    #[gpui::test]
    fn a_vault_with_nothing_unsaved_has_its_reason_too(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (path, session) = open(state, "saved");
            assert_eq!(state.save_advice(), None);
            let why = NotWritten::from(SaveTrouble::NoRoom);
            state.save_failed(&path, session, why.clone(), false, cx);
            assert_eq!(state.unsaved_vaults(), []);
            assert_eq!(state.save_trouble(), Some(SaveTrouble::NoRoom));
            assert_eq!(state.save_advice(), Some(&why));
        });
    }

    /// Two vaults behind the lock failed, and each time the same one is named
    /// and explained. Before quitting, both are.
    #[gpui::test]
    fn the_vault_that_is_named_is_the_one_that_is_explained(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let troubles = [
                SaveTrouble::NoRoom,
                SaveTrouble::ChangedElsewhere,
                SaveTrouble::Missing,
                SaveTrouble::InUse,
            ];
            for (index, trouble) in troubles.into_iter().enumerate() {
                state.park_active();
                let (path, session) = open(state, &format!("vault-{index}"));
                state.mark_vault_session_unpersisted(session);
                state.save_failed(&path, session, trouble, false, cx);
            }
            state.quarantine_sessions_for_deferred_lock();
            let named = state.failed_save_behind_the_lock();
            assert_eq!(named.as_deref(), Some("vault-0.kdbx"));
            assert_eq!(state.save_trouble(), Some(SaveTrouble::NoRoom));
            assert!(state.saving_again_can_help(), "for some of them");
            state.publish_stalled_save();
            let vaults: Vec<_> = (0..4).map(|index| format!("vault-{index}.kdbx")).collect();
            assert_eq!(stalled_save_vaults(), vaults);
        });
    }

    /// Said only of changes that are there, and only if it is true for all.
    #[gpui::test]
    fn written_are_only_changes_that_wait(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let are_written = AppState::changes_behind_the_lock_are_written;
            assert!(!are_written(state), "nothing waits");
            let mut waits = |name: &str, trouble: SaveTrouble| {
                state.park_active();
                let (path, session) = open(state, name);
                state.mark_vault_session_unpersisted(session);
                state.save_failed(&path, session, trouble, false, cx);
                state.quarantine_sessions_for_deferred_lock();
                are_written(state)
            };
            assert!(waits("work", SaveTrouble::Unconfirmed));
            assert!(!waits("home", SaveTrouble::NoRoom), "one is in no file");
        });
    }

    /// Of two vaults behind the lock only the second can still be saved. The
    /// screen speaks of that one: giving up the changes would give up both.
    /// Once it is saved, or while its first save has yet to end, the screen
    /// speaks of the other, and there "Save again" can't help.
    #[gpui::test]
    fn text_and_buttons_behind_the_lock_are_about_the_same_vault(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let mut fail = |name: &str, trouble: SaveTrouble| {
                state.park_active();
                let (path, session) = open(state, name);
                state.mark_vault_session_unpersisted(session);
                state.save_failed(&path, session, trouble, false, cx);
                session
            };
            fail("hopeless", SaveTrouble::ChangedElsewhere);
            let other = fail("other", SaveTrouble::Other);
            state.quarantine_sessions_for_deferred_lock();
            let screen = |state: &AppState| {
                let vault = state.failed_save_behind_the_lock();
                let trouble = state.save_trouble();
                (vault, trouble, state.saving_again_can_help())
            };
            let named = |name: &str| Some(format!("{name}.kdbx"));
            assert_eq!(
                screen(state),
                (named("other"), Some(SaveTrouble::Other), true)
            );
            assert_eq!(
                state.save_status,
                SaveStatus::Failed(SaveTrouble::Other.into())
            );

            let only_the_hopeless_one = (
                named("hopeless"),
                Some(SaveTrouble::ChangedElsewhere),
                false,
            );
            state.save_worked(other);
            let behind = state.deferred_lock_sessions.get_mut(&other);
            behind.expect("it is there").save_status = SaveStatus::Saving;
            assert_eq!(screen(state), only_the_hopeless_one, "its save is running");
            state.mark_vault_session_persisted(other);
            assert_eq!(screen(state), only_the_hopeless_one);
        });
    }

    /// The open vault at `vault` is syncing, so a push waits there and does not go
    /// out.
    fn a_sync_is_under_way(state: &mut AppState, vault: &Path) {
        let none = String::new();
        state.sync = Some(SyncBinding {
            config: SyncConfig::new_icloud(vault.into(), vault.into(), none.clone(), none),
            access_token: AccessToken::provider_placeholder(),
        });
        state.sync_status = SyncStatus::Syncing;
        let owner = state.sync_session_for(vault).expect("its sync session");
        let sync = QueuedSync::new(owner);
        state.syncs_in_flight.insert(vault.to_path_buf(), sync);
    }

    /// The failed save was to be followed by a push. The one that works brings
    /// it along, also if it is a save that has none of its own. Nobody asked
    /// for it just then, so it must not open a question over other work.
    #[gpui::test]
    fn the_push_of_a_failed_save_comes_with_the_one_that_works(cx: &mut gpui::TestAppContext) {
        let folder = tempfile::tempdir().expect("a folder");
        let state = cx.new(|_| AppState::default());
        let (path, session) = state.update(cx, |state, cx| {
            let (path, session) = open(state, "work");
            state.save_async(cx);
            (path, session)
        });
        cx.run_until_parked();
        // The same vault at a place where it can be written.
        let there = folder.path().join("work.kdbx");
        state.update(cx, |state, cx| {
            assert!(state.owes_a_push(session), "{path:?} was not written");
            let VaultStatus::Open { path, .. } = &mut state.vault else {
                panic!("the vault is open");
            };
            path.clone_from(&there);
            a_sync_is_under_way(state, &there);
            state.save_async_local_only(cx);
        });
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert_eq!(state.save_status, SaveStatus::Saved);
            let push = state.syncs_in_flight[&there].pending.as_ref();
            assert!(push.is_some(), "the push was forgotten");
            assert!(!state.owes_a_push(session));
        });
    }

    /// Two vaults behind the lock, one of them failed: the screen speaks of
    /// that one, whatever the other does.
    #[gpui::test]
    fn the_lock_screen_names_the_reason_of_the_save_that_failed(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (first, first_session) = open(state, "first");
            state.mark_vault_session_unpersisted(first_session);
            state.save_failed(&first, first_session, SaveTrouble::NoRoom, false, cx);
            assert_eq!(state.save_trouble(), Some(SaveTrouble::NoRoom));
            state.park_active();
            assert_eq!(state.save_trouble(), None, "no vault is on screen");

            let (second, second_session) = open(state, "second");
            assert_eq!(state.save_trouble(), None, "the open vault is saved");
            state.mark_vault_session_unpersisted(second_session);
            state
                .saves_in_flight
                .insert(second, QueuedSave::new(second_session));
            state.quarantine_sessions_for_deferred_lock();
            assert_eq!(state.save_trouble(), Some(SaveTrouble::NoRoom));
        });
    }

    /// Runs one task after another until `done` holds.
    fn run_until(
        state: &gpui::Entity<AppState>,
        cx: &mut gpui::TestAppContext,
        done: impl Fn(&AppState) -> bool,
    ) {
        for _ in 0..1_000 {
            if state.read_with(cx, |state, _| done(state)) {
                return;
            }
            assert!(cx.executor().tick(), "nothing is left to run");
        }
        panic!("it never came to that");
    }

    /// A vault whose first save failed, now at a place where it can be
    /// written, with a sync under way so that no push goes out.
    fn failed_once(
        folder: &tempfile::TempDir,
        cx: &mut gpui::TestAppContext,
    ) -> (gpui::Entity<AppState>, PathBuf, VaultSessionId) {
        let state = cx.new(|_| AppState::default());
        let session = state.update(cx, |state, cx| {
            let (_, session) = open(state, "work");
            state.save_async(cx);
            session
        });
        cx.run_until_parked();
        let there = folder.path().join("work.kdbx");
        state.update(cx, |state, _| {
            assert!(state.save_has_failed_before(session));
            let VaultStatus::Open { path, .. } = &mut state.vault else {
                panic!("the vault is open");
            };
            path.clone_from(&there);
            a_sync_is_under_way(state, &there);
        });
        (state, there, session)
    }

    /// The try worked, and only the edit made meanwhile is still on its way.
    /// That is an ordinary save: nobody may quit over it or discard it.
    #[gpui::test]
    fn an_edit_during_the_try_that_works_starts_afresh(cx: &mut gpui::TestAppContext) {
        let folder = tempfile::tempdir().expect("a folder");
        let (state, there, session) = failed_once(&folder, cx);
        assert!(cx.update(crate::app::actions::quit_waits_for_a_save));
        state.update(cx, |state, cx| {
            state.save_async_local_only(cx);
            assert_eq!(stalled_save_vaults(), ["work.kdbx"]);
            state.save_async_local_only(cx);
        });
        run_until(&state, cx, |state| {
            there.exists() && state.saves_in_flight[&there].pending_session.is_none()
        });
        state.read_with(cx, |state, _| {
            assert!(!state.save_has_failed_before(session), "that one is over");
            assert_eq!(stalled_save_vaults(), [""; 0], "a healthy save is running");
        });
        assert!(
            cx.update(crate::app::actions::quit_waits_for_a_save),
            "quitting lost an edit nobody was told about"
        );
        cx.run_until_parked();
        // The push that the first failure left behind is not forgotten.
        state.read_with(cx, |state, _| {
            assert_eq!(state.save_status, SaveStatus::Saved);
            let push = state.syncs_in_flight[&there].pending.as_ref();
            assert!(push.is_some(), "the push was forgotten");
        });
    }

    /// The last vault to be saved never failed and is behind another one, so
    /// nothing is said about it. The warning is over all the same.
    #[gpui::test]
    fn the_warning_before_quitting_ends_when_everything_is_saved(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        let quit_waits =
            |cx: &mut gpui::TestAppContext| cx.update(crate::app::actions::quit_waits_for_a_save);
        let fail = |state: &mut AppState, path: &Path, session, cx: &mut Context<AppState>| {
            state.mark_vault_session_unpersisted(session);
            state.save_failed(path, session, "disk", false, cx);
        };
        let (path, first) = state.update(cx, |state, cx| {
            let (_, behind) = open(state, "behind");
            state.mark_vault_session_unpersisted(behind);
            state.park_active();
            let (path, first) = open(state, "first");
            fail(state, &path, first, cx);
            (path, (behind, first))
        });
        let (behind, first) = first;
        assert!(quit_waits(cx), "told once");
        state.update(cx, |state, cx| {
            state.mark_vault_session_persisted(first);
            state.mark_vault_session_persisted(behind);
            fail(state, &path, first, cx);
        });
        assert!(quit_waits(cx), "nobody was told about this failure");

        // Another vault failed after the warning, which didn't name it.
        state.update(cx, |state, cx| {
            state.park_active();
            let (path, third) = open(state, "third");
            fail(state, &path, third, cx);
        });
        assert!(quit_waits(cx), "nobody was told about this vault");

        // Another change after the warning is not in it either.
        state.update(cx, |state, cx| {
            state.save_async(cx);
        });
        cx.run_until_parked();
        assert!(quit_waits(cx), "nobody was told about this change");
        assert!(!quit_waits(cx), "told once, asked again");
    }

    /// A conflict was settled, and the result has one entry more.
    fn merge_an_entry(
        state: &mut AppState,
        path: &Path,
        session: VaultSessionId,
        cx: &mut Context<AppState>,
    ) {
        let owner = state.sync_session_for(path).expect("its sync session");
        let mut merged = state.database_clone_for(path).expect("the vault");
        merged.root_mut().add_entry();
        let generation = state.document_generation_for_session(path, session);
        let generation = generation.expect("the vault");
        let etag = "etag-1".to_string();
        state.commit_merged_for(path, owner, merged, etag, 0, true, generation, cx);
    }

    /// The merge is in the file, and only macOS's word is missing. That is no
    /// reason to write it again.
    #[gpui::test]
    fn a_merge_that_waits_for_its_confirmation_is_not_written_again(cx: &mut gpui::TestAppContext) {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

        let folder = tempfile::tempdir().expect("a folder");
        let (state, there, session) = failed_once(&folder, cx);
        state.update(cx, |state, cx| state.save_async_local_only(cx));
        cx.run_until_parked();
        let folder_mode = |mode: u32| {
            std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(mode))
                .expect("the folder's permissions");
        };
        let inode = || std::fs::metadata(&there).expect("the file").ino();
        // Files can be made and renamed in it, and it can't be opened.
        folder_mode(0o300);
        state.update(cx, |state, cx| {
            let binding = super::super::park_tests::fake_binding_for(
                "a@example.invalid",
                there.clone(),
                "item",
            );
            state.sync = Some(binding);
            merge_an_entry(state, &there, session, cx);
        });
        cx.run_until_parked();
        let written = inode();
        let trouble =
            |cx: &mut gpui::TestAppContext| state.read_with(cx, |state, _| state.save_trouble());
        assert_eq!(trouble(cx), Some(SaveTrouble::Unconfirmed));
        for mode in [0o300, 0o700] {
            folder_mode(mode);
            state.update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
            cx.run_until_parked();
            assert_eq!(inode(), written, "written again");
        }
        assert_eq!(trouble(cx), None);
    }

    /// The same for a merge: it is in the file, and only the edit made while
    /// it was written is on its way.
    #[gpui::test]
    fn an_edit_while_a_merge_is_written_starts_afresh(cx: &mut gpui::TestAppContext) {
        let folder = tempfile::tempdir().expect("a folder");
        let (state, there, session) = failed_once(&folder, cx);
        state.update(cx, |state, cx| {
            let binding = super::super::park_tests::fake_binding_for(
                "a@example.invalid",
                there.clone(),
                "item",
            );
            state.sync = Some(binding);
            merge_an_entry(state, &there, session, cx);
            let document = state.document_for_test();
            let root = document.database().root().id().to_string();
            document.create_group(&root, "Added").expect("a folder");
            state.save_async_local_only(cx);
        });
        run_until(&state, cx, |state| {
            there.exists() && state.saves_in_flight[&there].pending_session.is_none()
        });
        state.read_with(cx, |state, _| {
            assert!(!state.save_has_failed_before(session), "that one is over");
            assert_eq!(stalled_save_vaults(), [""; 0], "a healthy save is running");
        });
        for _ in 0..2 {
            assert!(
                cx.update(crate::app::actions::quit_waits_for_a_save),
                "quitting lost an edit nobody was told about"
            );
        }
        cx.run_until_parked();
        let document = crate::keepass::KeePassRepository::open_with_password(&there, "pw");
        let document = document.expect("it opens");
        let mut folders = document.snapshot().root.groups.iter();
        assert!(folders.any(|folder| folder.name == "Added"));
    }

    /// One vault failed, and another one is being saved for the first time.
    /// Quitting has to wait for that one, whatever is said about the other.
    #[gpui::test]
    fn a_first_save_beside_a_failed_one_only_has_to_end(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (path, session) = open(state, "failed");
            state.mark_vault_session_unpersisted(session);
            state.save_failed(&path, session, "disk", false, cx);
            assert_eq!(stalled_save_vaults(), ["failed.kdbx"]);
            state.park_active();
            open(state, "healthy");
            state.save_async(cx);
            assert_eq!(stalled_save_vaults(), [""; 0]);
        });
    }

    /// The person settled a conflict, and the disk was full just then. What
    /// they chose is what the next try writes.
    #[gpui::test]
    fn a_merge_whose_save_failed_is_what_the_next_try_writes(cx: &mut gpui::TestAppContext) {
        for parked in [false, true] {
            let folder = tempfile::tempdir().expect("a folder");
            let (state, there, session) = failed_once(&folder, cx);
            let gone = folder.path().join("away").join("work.kdbx");
            let in_file = |path: &Path| {
                let document = crate::keepass::KeePassRepository::open_with_password(path, "pw");
                document.expect("it opens").snapshot().entry_count
            };
            state.update(cx, |state, cx| {
                // Where it can't be written, and with a cloud behind it.
                let VaultStatus::Open { path, .. } = &mut state.vault else {
                    panic!("the vault is open");
                };
                path.clone_from(&gone);
                state.sync = Some(super::super::park_tests::fake_binding_for(
                    "a@example.invalid",
                    gone.clone(),
                    "item",
                ));
                let owner = state.sync_session_for(&gone).expect("its sync session");
                state
                    .syncs_in_flight
                    .insert(gone.clone(), QueuedSync::new(owner));
                if parked {
                    state.park_active();
                }
                merge_an_entry(state, &gone, session, cx);
            });
            cx.run_until_parked();
            state.read_with(cx, |state, _| {
                assert!(state.save_has_failed_before(session));
            });
            std::fs::create_dir(folder.path().join("away")).expect("a folder");
            state.update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
            cx.run_until_parked();
            assert_eq!(in_file(&gone), 1, "the merge was dropped");
            assert!(!there.exists());
        }
    }
}
