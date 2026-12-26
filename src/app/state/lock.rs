//! Locking: a failed vault selection, the deferred lock that waits for
//! pending saves, quarantined sessions, and discarding unsaved work to
//! lock now.

use super::*;

/// Whether `at` is less than `window` ago by the clock that goes on while the
/// Mac sleeps. A clock that went backwards says no, which locks.
fn is_within(at: Option<std::time::SystemTime>, window: std::time::Duration) -> bool {
    at.is_some_and(|at| {
        crate::app::time::wall_clock()
            .duration_since(at)
            .is_ok_and(|elapsed| elapsed < window)
    })
}

impl AppState {
    pub fn fail_vault_selection(
        &mut self,
        path: Option<PathBuf>,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.record_vault_selection_failure(path, message.into());
        cx.notify();
    }

    pub(super) fn record_vault_selection_failure(
        &mut self,
        path: Option<PathBuf>,
        message: String,
    ) {
        if matches!(
            self.vault,
            VaultStatus::Open { .. } | VaultStatus::LockedPendingSave
        ) {
            self.vault_selection_error = Some(message);
            return;
        }

        self.active_vault_session_id = None;
        self.vault_selection_error = None;
        self.rotate_auto_type_context();
        self.vault = VaultStatus::Error { message, path };
    }

    pub(super) fn refresh_locked_pending_save_status(&mut self) {
        if !matches!(self.vault, VaultStatus::LockedPendingSave) {
            return;
        }
        self.save_status = self
            .deferred_lock_sessions
            .iter()
            .filter(|(_, session)| matches!(session.save_status, SaveStatus::Failed(_)))
            .min_by_key(|(id, _)| self.place_behind_the_lock(**id))
            .map_or(SaveStatus::Saving, |(_, session)| {
                session.save_status.clone()
            });
    }

    /// What somebody said and asked for while the vaults were unlocked. Every
    /// lock begins with it, also one that still has to wait for a save.
    fn forget_what_was_said(&mut self) {
        self.rotate_auto_type_context();
        self.confirmed.forget();
        // A request to show an entry is about the vault that goes away.
        self.show_request = None;
        self.discard_deferred_armed = false;
        self.health = health::Health::default();
        self.decisions.forget();
    }

    /// Revoke all user access immediately while retaining only documents that
    /// still need a local durability retry. Every public vault lookup ignores
    /// `deferred_lock_sessions` by construction.
    pub(super) fn quarantine_sessions_for_deferred_lock(&mut self) {
        if matches!(self.vault, VaultStatus::LockedPendingSave) {
            return;
        }

        // While its vault is still where it was: it may have nothing left to
        // save then, and doesn't wait behind the lock.
        self.drop_file_conflict();
        self.forget_what_was_said();
        self.forget_new_passwords();
        self.deferred_lock_since = Some(std::time::Instant::now());
        let previous_vault = std::mem::replace(&mut self.vault, VaultStatus::LockedPendingSave);
        let mut candidates = Vec::with_capacity(self.parked.len() + 1);
        if let VaultStatus::Open { path, document, .. } = previous_vault {
            let session_id = self
                .active_vault_session_id
                .take()
                .expect("open vault must have a session id");
            candidates.push((
                path,
                session_id,
                document,
                std::mem::take(&mut self.save_status),
            ));
        }
        for (path, session) in std::mem::take(&mut self.parked) {
            let ParkedSession {
                session_id,
                document,
                save_status,
                ..
            } = session;
            candidates.push((path, session_id, document, save_status));
        }

        for (path, session_id, mut document, save_status) in candidates {
            document.forget_strengths();
            if self.unpersisted_vault_sessions.contains(&session_id)
                || self.save_queue_contains_session(session_id)
            {
                self.deferred_lock_sessions.insert(
                    session_id,
                    DeferredSaveSession {
                        path,
                        document,
                        save_status,
                    },
                );
            }
        }

        self.parked_order.clear();
        self.active_vault_session_id = None;
        self.overlay = Overlay::None;
        self.merged_files.clear();
        self.sync = None;
        self.sync_status = SyncStatus::Disconnected;
        self.deferred_conflicts.clear();
        self.sync_history.clear();
        self.connect_operations.advance();
        self.no_copy_begins_any_more();
        self.connect_flow = None;
        self.pending_sync = None;
        self.reconnect_target = None;
        // Holds published vault ciphertext; it must not outlive the lock.
        self.pushes_awaiting_restore.clear();
        self.auto_sync_in_flight.clear();
        self.forget_what_waits_behind_a_push();
        self.clear_biometric_attempt();
        self.pending_biometric_enrollment = false;
        self.refresh_locked_pending_save_status();

        debug_assert!(
            self.unpersisted_vault_sessions
                .iter()
                .all(|session_id| { self.deferred_lock_sessions.contains_key(session_id) })
        );
    }

    /// The bytes that wait behind a push go with the lock. The push itself is
    /// on its way and keeps its turn, so that nothing goes out beside it after
    /// the next unlock.
    fn forget_what_waits_behind_a_push(&mut self) {
        for push in self.syncs_in_flight.values_mut() {
            push.pending = None;
        }
    }

    /// Remove all decrypted vault state. Callers must first establish that no
    /// local save work can still be lost.
    pub(super) fn lock_vault_now(&mut self) {
        debug_assert!(!self.has_unpersisted_save_work());
        self.forget_what_was_said();
        // Nothing is waiting for an answer once there is nothing to answer
        // about: the next unlock starts from whatever the file says then.
        self.deferred_conflicts.clear();
        #[cfg(test)]
        characterization_tests::WipeWitness::observe(self.wipe_witness.as_ref());
        self.vault = VaultStatus::Empty;
        self.active_vault_session_id = None;
        self.overlay = Overlay::None;
        self.greeting.page_left();
        self.drop_file_conflict();
        self.merged_files.clear();
        self.save_status = SaveStatus::Idle;
        self.sync = None;
        self.sync_status = SyncStatus::Disconnected;
        self.connect_operations.advance();
        self.no_copy_begins_any_more();
        self.connect_flow = None;
        self.pending_sync = None;
        self.reconnect_target = None;
        // Holds published vault ciphertext; it must not outlive the lock.
        self.pushes_awaiting_restore.clear();
        self.forget_what_waits_behind_a_push();
        // A run belonging to the vault being locked. Leaving it Running made
        // `start_favicon_download` early-return for the next vault opened.
        self.favicon_status = FaviconDownloadStatus::Idle;
        // A stale "not a valid KDBX" message would otherwise reappear on the
        // next Welcome screen. The notices stay: nobody has read them yet.
        self.vault_selection_error = None;
        self.lock_has_ended();
        self.deferred_lock_since = None;
        // Clear with the rest of the session secrets - entry titles in
        // the history would otherwise outlive the unlocked DB they came
        // from, which contradicts the rest of the lock contract.
        self.sync_history.clear();
        // Global auto-lock semantics: any parked vault gets wiped too so
        // a single idle timeout sweeps every decrypted session at once.
        self.parked.clear();
        self.parked_order.clear();
        self.may_only_read.clear();
        self.who_gets_to_it.clear();
        self.own_marks.clear();
        self.gone_once.clear();
        self.only_folders_moved.clear();
        self.deferred_lock_sessions.clear();
        self.failed_saves.clear();
        self.owed_pushes.clear();
        self.give_up_key_changes();
        self.lock_requested_after_save = false;
        // Touch ID UI bits are session-scoped; drop them so the next
        // unlock screen starts clean rather than re-showing a stale
        // "Touch ID cancelled" toast from minutes ago.
        self.clear_biometric_attempt();
        self.pending_biometric_enrollment = false;
    }

    pub(super) fn finish_deferred_lock_if_ready(&mut self) -> bool {
        if !self.lock_requested_after_save || self.has_unpersisted_save_work() {
            return false;
        }
        self.lock_vault_now();
        true
    }

    /// The file name of a vault whose last changes could not be saved, while
    /// the lock still waits for them.
    pub(crate) fn failed_save_behind_the_lock(&self) -> Option<String> {
        if !matches!(self.vault, VaultStatus::LockedPendingSave) {
            return None;
        }
        // The one whose reason the lock screen gives.
        self.failed_session_behind_the_lock()
            .and_then(|session| self.path_for_vault_session(session))
            .map(|path| file_name(&path))
    }

    /// `true` when every open vault comes from an unlock that was started
    /// less than `window` ago, sleep included.
    /// `NSWorkspaceDidWakeNotification` and friends routinely arrive
    /// seconds after the user is already back and re-authenticated; without
    /// this grace check the session-lock monitor would re-lock the vault
    /// mid-typing on every wake. The start counts and not the end: an unlock
    /// can begin before the Mac sleeps and end after it woke up.
    pub fn unlocked_within(&self, window: std::time::Duration) -> bool {
        is_within(self.unlocked_since, window)
    }

    /// `true` when the newest unlock was started less than `window` ago, for
    /// the same check: someone who has just sent a password is back.
    pub(crate) fn unlock_started_within(&self, window: std::time::Duration) -> bool {
        is_within(self.unlock_started_at, window)
    }

    /// `true` while a vault is being opened, also with the password Touch ID
    /// gave, and beside the main window. The vault is not `Opening` during
    /// that time.
    pub(crate) fn is_opening(&self) -> bool {
        matches!(self.vault, VaultStatus::Opening { .. })
            || self.biometric_answer_is_in()
            || self.is_held(Held::Unlock)
    }

    /// `true` when nobody has touched a master password on a page or in a field
    /// for `window`, for the same check: whoever is typing one is back.
    pub(crate) fn has_left_a_secret_for(&self, window: std::time::Duration) -> bool {
        (self.held_elsewhere.iter())
            .any(|(held, touched)| held.is_in_sight() && !is_within(Some(*touched), window))
    }

    /// Whether the deferred-lock screen may offer "Discard changes and
    /// lock": every remaining save has actually failed, or the deferred
    /// lock has been waiting long past any realistic save duration - the
    /// flock has a deadline, but open/canonicalize/write/fsync on a dead
    /// network volume can block a save task forever. The action is hidden once
    /// a worker has claimed publication because those bytes can no longer be
    /// truthfully described as discarded.
    pub fn can_discard_deferred_saves(&self) -> bool {
        self.deferred_discard_is_offered() && !self.deferred_save_is_publishing()
    }

    /// The same, also while a save publishes and nobody can press it.
    pub fn deferred_discard_is_offered(&self) -> bool {
        if !matches!(self.vault, VaultStatus::LockedPendingSave) {
            return false;
        }
        let failed_and_settled =
            matches!(self.save_status, SaveStatus::Failed(_)) && self.saves_in_flight.is_empty();
        // FerrisPass tries again by itself, and that must not take the way
        // out away again.
        let failed_before = self.only_repeats_run();
        failed_and_settled || failed_before || self.deferred_save_is_stuck()
    }

    /// The lock waits longer than any save should take.
    pub fn deferred_save_is_stuck(&self) -> bool {
        self.deferred_lock_since
            .is_some_and(|since| since.elapsed() >= DEFERRED_LOCK_STUCK_AFTER)
    }

    /// A writer has crossed the last abortable point and may already have
    /// replaced the vault file. Its task must report the result before the app
    /// can truthfully discard anything or release the lifecycle guard.
    pub fn deferred_save_is_publishing(&self) -> bool {
        matches!(self.vault, VaultStatus::LockedPendingSave)
            && self
                .saves_in_flight
                .values()
                .any(|queued| queued.abort.publication_started())
    }

    pub fn discard_deferred_armed(&self) -> bool {
        self.discard_deferred_armed
    }

    pub fn arm_discard_deferred(&mut self, armed: bool, cx: &mut Context<Self>) {
        self.discard_deferred_armed = armed;
        cx.notify();
    }

    /// Escape hatch for a deferred lock whose save keeps failing (volume
    /// unmounted, disk full, file replaced externally): drop the quarantined
    /// documents together with their unsaved changes and finish the lock.
    /// Without this, a persistent save failure wedges the app - unlock is
    /// refused, quit is vetoed, and retry loops forever.
    pub fn discard_deferred_saves_and_lock(&mut self, cx: &mut Context<Self>) {
        if self.discard_deferred_saves_and_lock_now() {
            cx.notify();
        } else if self.deferred_save_is_publishing() {
            // The confirmation may have raced the worker's publication CAS.
            // Disarm it and redraw so the UI can represent that waiting (or
            // Force Quit) is now the only honest choice.
            self.discard_deferred_armed = false;
            cx.notify();
        }
    }

    pub(super) fn discard_deferred_saves_and_lock_now(&mut self) -> bool {
        // Use the time/status gate directly rather than `can_discard`: the UI
        // may have rendered the action while all writers were still abortable
        // and then lose the CAS race to a publisher before this callback.
        if !self.deferred_discard_is_offered() {
            return false;
        }
        // Arbitrate every writer before mutating AppState. This can partially
        // abort a mixed Writing/Publishing set, but if any publisher already
        // won, every session, document and lifecycle-guard contribution stays
        // retained until its normal completion callback establishes what is
        // durable. `try_abort` is idempotent so a later attempt can safely
        // finish after the publishing slot settles.
        let mut all_aborted = true;
        for queued in self.saves_in_flight.values() {
            all_aborted &= queued.abort.try_abort();
        }
        if !all_aborted {
            return false;
        }

        let sessions: Vec<VaultSessionId> = self
            .unpersisted_vault_sessions
            .iter()
            .copied()
            .chain(self.deferred_lock_sessions.keys().copied())
            .collect();
        for session_id in sessions {
            self.mark_vault_session_persisted(session_id);
        }
        self.saves_in_flight.clear();
        self.lock_requested_after_save = false;
        self.deferred_lock_since = None;
        self.lock_vault_now();
        true
    }

    /// Lock immediately when disk is current, otherwise retry failures and
    /// defer wiping the decrypted sessions until the final save succeeds.
    /// Returns `true` only when the lock completed synchronously.
    #[must_use]
    pub fn lock_vault(&mut self, cx: &mut Context<Self>) -> bool {
        // First of all: without its question a vault may have nothing left to
        // save.
        self.drop_file_conflict();
        if self.has_unpersisted_save_work() {
            self.lock_requested_after_save = true;
            self.quarantine_sessions_for_deferred_lock();
            self.retry_unpersisted_vault_saves(cx);
            // The stuck-save escape (`can_discard_deferred_saves`) is
            // time-gated, but a genuinely hung save emits no further state
            // events to re-render on - poke the UI once the gate opens so
            // the discard button actually appears.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(DEFERRED_LOCK_STUCK_AFTER + std::time::Duration::from_secs(1))
                    .await;
                let _ = this.update(cx, |state, cx| {
                    if matches!(state.vault, VaultStatus::LockedPendingSave) {
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
            return false;
        }

        self.lock_vault_now();
        cx.notify();
        true
    }
}
