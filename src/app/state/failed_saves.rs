//! Saves that did not reach their file: what went wrong, how often in a row,
//! and what the next try has to bring along. When the next try comes is up to
//! `services::save_retry`.

use super::*;
use crate::keepass::SaveTrouble;

/// The last save of a vault failed. Kept until a later one is through or the
/// changes are given up.
#[derive(Clone, Copy, Debug)]
pub(super) struct FailedSave {
    trouble: SaveTrouble,
    /// Tries in a row that failed, since the last time somebody asked.
    tries: u32,
    /// All of them, which tells one failure from the next.
    failures: u32,
    /// A failed save took a push to the cloud with it. The save that works
    /// makes up for it.
    sync_after: bool,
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

impl AppState {
    /// Every vault that waits for another try, also one behind another vault
    /// or behind the lock.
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
                    trouble: failed.map(|failed| failed.trouble).unwrap_or_default(),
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
            self.request_save_for_session(path, vault.session, false, cx);
        }
    }

    /// Somebody asked for a save. That also goes for the other vaults that
    /// wait: what stood in their way may be the same.
    pub fn save_on_request(&mut self, cx: &mut Context<Self>) {
        self.save_async(cx);
        self.retry_unpersisted_vault_saves(cx);
    }

    /// Tries every vault that waits, at once. Whatever changed the situation
    /// makes the pauses start small again.
    pub(crate) fn retry_unpersisted_vault_saves(&mut self, cx: &mut Context<Self>) {
        for failed in self.failed_saves.values_mut() {
            failed.tries = 0;
        }
        for vault in self.unsaved_vaults() {
            self.save_unsaved_vault(vault, cx);
        }
    }

    /// Notes a save that failed and says so, also for a vault nobody looks at.
    pub(super) fn save_failed(
        &mut self,
        target: &Path,
        session_id: VaultSessionId,
        trouble: SaveTrouble,
        sync_after: bool,
        message: String,
        cx: &mut Context<Self>,
    ) {
        if self.unpersisted_vault_sessions.contains(&session_id) {
            let before = self.failed_saves.get(&session_id);
            let (tries, failures) = before.map_or((0, 0), |it| (it.tries, it.failures));
            let failed = FailedSave {
                trouble,
                tries: tries.saturating_add(1),
                failures: failures.wrapping_add(1),
                sync_after: sync_after || before.is_some_and(|before| before.sync_after),
            };
            self.failed_saves.insert(session_id, failed);
        }
        self.apply_save_status_for_session(target, session_id, SaveStatus::Failed(message), cx);
        cx.notify();
    }

    /// Whether a save that failed was to be followed by a push to the cloud.
    pub(super) fn owes_a_push(&self, session_id: VaultSessionId) -> bool {
        self.failed_saves
            .get(&session_id)
            .is_some_and(|failed| failed.sync_after)
    }

    pub(super) fn save_has_failed_before(&self, session_id: VaultSessionId) -> bool {
        self.failed_saves.contains_key(&session_id)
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

    /// The vault a repeated save is running for.
    pub(super) fn repeated_save_path(&self) -> Option<&Path> {
        self.saves_in_flight
            .iter()
            .find(|(_, queued)| self.save_has_failed_before(queued.owner))
            .map(|(path, _)| path.as_path())
    }

    /// Why the save the window shows as failed did not work: that of the open
    /// vault, or one the lock waits for. `None` while nothing has failed.
    pub fn save_trouble(&self) -> Option<SaveTrouble> {
        if !matches!(self.save_status, SaveStatus::Failed(_)) {
            return None;
        }
        let session = match &self.vault {
            VaultStatus::Open { .. } => self.active_vault_session_id,
            VaultStatus::LockedPendingSave => self.failed_session_behind_the_lock(),
            _ => None,
        };
        Some(
            session
                .and_then(|session| self.failed_saves.get(&session))
                .map(|failed| failed.trouble)
                .unwrap_or_default(),
        )
    }

    /// The oldest of the failed saves the lock waits for, so that the same one
    /// is named each time.
    pub(super) fn failed_session_behind_the_lock(&self) -> Option<VaultSessionId> {
        self.deferred_lock_sessions
            .iter()
            .filter(|(_, session)| matches!(session.save_status, SaveStatus::Failed(_)))
            .map(|(session, _)| *session)
            .min_by_key(|session| session.0)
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

    /// A vault with a writer waits for nothing else, and a try that comes
    /// late, after another save has begun, starts nothing.
    #[gpui::test]
    fn a_vault_has_one_save_at_a_time(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let (path, session) = open(state, "work");
            state.mark_vault_session_unpersisted(session);
            state.save_failed(&path, session, SaveTrouble::Other, true, "disk".into(), cx);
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
            state.save_failed(&path, session, SaveTrouble::Other, true, "disk".into(), cx);
            state.save_unsaved_vault(late, cx);
            assert!(state.saves_in_flight.is_empty(), "the late try ran");
        });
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
            // A sync is under way, so the push waits here instead of going out.
            state.sync_status = SyncStatus::Syncing;
            let owner = state.sync_session_for(&there).expect("its sync session");
            state
                .syncs_in_flight
                .insert(there.clone(), QueuedSync::new(owner));
            state.save_async_local_only(cx);
        });
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert_eq!(state.save_status, SaveStatus::Saved);
            let push = state.syncs_in_flight[&there].pending.as_ref();
            let push = push.expect("the push was forgotten");
            assert!(!push.interactive, "it would open a question");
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
            state.save_failed(
                &first,
                first_session,
                SaveTrouble::NoRoom,
                false,
                "disk full".into(),
                cx,
            );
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
}
