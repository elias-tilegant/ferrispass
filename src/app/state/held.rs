//! The way back to a vault that waits behind the lock with changes only the
//! person can bring into the file.
//!
//! The lock keeps such a vault in memory until it is saved or given up, and
//! nobody can see it. "Unlock…" leads from there to the ordinary lock
//! screen. The key the vault had at the lock opens it again, with its changes
//! and as the same session: a second copy, read from the file, would have to
//! overwrite the one or the other. Locking again leads back here.

use super::*;

impl AppState {
    /// Whether the vault the screen behind the lock speaks of needs somebody
    /// to look at it.
    pub fn has_to_be_unlocked_to_save(&self) -> bool {
        matches!(self.vault, VaultStatus::LockedPendingSave)
            && self
                .save_trouble()
                .is_some_and(|trouble| !trouble.remedy().saving_again_helps())
    }

    /// Asks for the password of the vault the screen behind the lock speaks
    /// of. Until it comes, the vault stays as inaccessible as it was, and so
    /// does every other one that waits there.
    pub fn unlock_unsaved_vault(&mut self, cx: &mut Context<Self>) {
        if !self.has_to_be_unlocked_to_save() {
            return;
        }
        let Some(held) = self
            .failed_session_behind_the_lock()
            .and_then(|session| self.deferred_lock_sessions.get(&session))
        else {
            return;
        };
        let path = held.path.clone();
        self.vault = VaultStatus::AwaitingPassword {
            keyfile: self.keyfile_to_try(&path),
            path,
            error: None,
        };
        // A lock that ends by itself would now end this. The next one starts
        // anew with whatever is still not saved.
        self.lock_requested_after_save = false;
        self.deferred_lock_since = None;
        self.discard_deferred_armed = false;
        self.save_status = SaveStatus::Idle;
        self.biometric_confirmation_required = false;
        self.clear_biometric_attempt();
        self.pending_biometric_enrollment = false;
        cx.notify();
    }

    /// The key file the lock screen starts with. The vault whose changes wait
    /// here opens with the one it was opened with, or with none. For any other
    /// it is the one that lies next to the file.
    pub(super) fn keyfile_to_try(&self, path: &Path) -> Option<PathBuf> {
        let held = self
            .held_session(path)
            .and_then(|session| self.deferred_lock_sessions.get(&session));
        match held {
            Some(held) => held.document.keyfile_path().map(Path::to_path_buf),
            None => crate::keepass::KeePassRepository::suggested_keyfile(path),
        }
    }

    fn held_session(&self, path: &Path) -> Option<VaultSessionId> {
        self.deferred_lock_sessions
            .iter()
            .filter(|(_, held)| held.path == path)
            .map(|(session, _)| *session)
            .min_by_key(|session| session.0)
    }

    /// The key of the vault at `path`, if its changes wait here for somebody
    /// to unlock it.
    pub(crate) fn held_key(&self, path: &Path) -> Option<DatabaseKey> {
        let held = self.deferred_lock_sessions.get(&self.held_session(path)?)?;
        Some(held.document.database_key())
    }

    /// The files of the vaults that wait behind the lock with changes. The
    /// one the screen there speaks of comes first.
    pub(crate) fn vaults_behind_the_lock(&self) -> Vec<PathBuf> {
        let speaks_of = self.failed_session_behind_the_lock();
        let mut held: Vec<_> = self.deferred_lock_sessions.iter().collect();
        held.sort_by_key(|(session, _)| (Some(**session) != speaks_of, session.0));
        held.into_iter()
            .map(|(_, held)| held.path.clone())
            .collect()
    }

    /// Whether a vault with unsaved changes waits behind the lock, so that
    /// whoever leaves the lock screen comes back to it.
    pub fn changes_wait_behind_the_lock(&self) -> bool {
        !self.deferred_lock_sessions.is_empty()
    }

    /// Whether the vault at `path` waits here with its changes. It opens with
    /// the key it had at the lock, whatever its file has by now, and a key
    /// file that lies next to it is no part of that.
    pub(crate) fn holds_unsaved_changes_of(&self, path: &Path) -> bool {
        self.held_session(path).is_some()
    }

    /// Takes the vault out from behind the lock. Only for whoever has shown
    /// its key.
    pub(super) fn take_held_vault(
        &mut self,
        path: &Path,
    ) -> Option<(VaultSessionId, Box<VaultDocument>, SaveStatus)> {
        let session = self.held_session(path)?;
        let held = self.deferred_lock_sessions.remove(&session)?;
        Some((session, held.document, held.save_status))
    }
}
