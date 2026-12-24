//! Changing the master password of an unlocked vault.
//!
//! The new password goes into the file with a save like any other: the same
//! slot for one writer per file, the same check that nobody else wrote it, the
//! same wait of a lock and of Quit. What is special is what happens with it.
//! The vault takes the new key once the file has it and not before, so a save
//! that fails leaves both with the old one, and nothing tries the change again
//! by itself. The keychain item of Touch ID follows in the same step, because
//! a password in it that no longer fits is worth nothing.
//!
//! If another program has written the file, the save is a merge, and the new key
//! goes into the file with that. While somebody has to choose between the two
//! versions the change waits for the answer, and ends with a question that
//! goes away without one.

use super::*;
use crate::keepass::{NewKey, SaveError, SaveReceipt, SaveTrouble};

/// How the change of a vault's master password stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordChange {
    /// On its way into the file. The old password opens it until then.
    Running,
    /// The new password opens the file.
    Done { touch_id: TouchIdAfterwards },
    /// The old password still opens it, and this stood in the way.
    Failed(SaveTrouble),
}

/// What became of Touch ID when the master password was changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchIdAfterwards {
    /// It was off.
    NotUsed,
    /// It has the new password.
    GoesOn,
    /// It is off now, and the old password is out of the keychain.
    TurnedOff,
    /// The old password is still in the keychain, and it opens nothing any
    /// more. Touch ID counts as on, so that it can be turned off again.
    KeepsTheOld,
}

/// Why a change of the master password did not even begin. `R` is the reason
/// of whoever judges new passwords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordRefused<R> {
    /// The vault is locked.
    Locked,
    /// Another change of it is on its way into the file.
    Running,
    /// The current password is not the one of this vault.
    WrongPassword,
    /// The new one is empty.
    Empty,
    /// The new one is the current one.
    TheSame,
    /// The new one is not good enough.
    TooEasy(R),
}

/// A new key on its way into the file.
pub(super) struct KeyChange {
    target: PathBuf,
    new: NewKey,
    /// For Touch ID, if it is on for this vault. Goes at a lock.
    password: Option<Zeroizing<String>>,
    /// The state of the vault that is in the file, if that is known. As long
    /// as the vault is still in it when the change fails, nothing is unsaved.
    in_the_file: Option<u64>,
}

/// Neither the key nor the password.
impl std::fmt::Debug for KeyChange {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("KeyChange")
            .field("has_password", &self.password.is_some())
            .field("in_the_file", &self.in_the_file)
            .finish_non_exhaustive()
    }
}

impl AppState {
    /// Gives the unlocked vault at `target` another master password, once
    /// `current` turned out to be the one it has. [`Self::password_change`]
    /// says how it goes on.
    ///
    /// `judge` says whether the new one is good enough. It gets what somebody
    /// who knows the person would try first: `person`, their names, and the
    /// name of the vault.
    ///
    /// Everything that is not saved yet goes into the file with it.
    pub fn change_master_password<R>(
        &mut self,
        target: &Path,
        current: &str,
        new: Zeroizing<String>,
        person: &[&str],
        judge: impl FnOnce(&str, &[&str]) -> Result<(), R>,
        cx: &mut Context<Self>,
    ) -> Result<(), PasswordRefused<R>> {
        let Some(session) = self.vault_session_id_for(target) else {
            return Err(PasswordRefused::Locked);
        };
        if self.key_changes.contains_key(&session) {
            return Err(PasswordRefused::Running);
        }
        let document = self
            .document_for_session(target, session)
            .ok_or(PasswordRefused::Locked)?;
        if !document.is_opened_by(current) {
            return Err(PasswordRefused::WrongPassword);
        }
        if new.is_empty() {
            return Err(PasswordRefused::Empty);
        }
        if document.is_opened_by(&new) {
            return Err(PasswordRefused::TheSame);
        }
        let vault = target.file_stem().unwrap_or_default().to_string_lossy();
        let about = [person, &[&*vault]].concat();
        judge(&new, &about).map_err(PasswordRefused::TooEasy)?;
        let new_key = document.new_key(&new);
        self.start_key_change(target, session, new_key, new);
        self.request_save_for_session(target.to_path_buf(), session, true, cx);
        cx.notify();
        Ok(())
    }

    /// From here on every save of the vault takes the new key along, the one
    /// after the next as well if somebody else is writing the file.
    pub(super) fn start_key_change(
        &mut self,
        target: &Path,
        session: VaultSessionId,
        new: NewKey,
        password: Zeroizing<String>,
    ) {
        let saved = !self.unpersisted_vault_sessions.contains(&session);
        let generation = self.document_generation_for_session(target, session);
        let change = KeyChange {
            target: target.to_path_buf(),
            new,
            password: self
                .biometric_registry
                .get(target)
                .is_some()
                .then_some(password),
            in_the_file: generation.filter(|_| saved),
        };
        self.key_changes.insert(session, change);
        self.password_changes
            .insert(target.to_path_buf(), PasswordChange::Running);
    }

    /// How the last change of the master password of the vault at `target`
    /// went, until somebody has read it or the next one begins. A change can
    /// end behind the lock, so this is there for a locked vault as well.
    pub fn password_change(&self, target: &Path) -> Option<PasswordChange> {
        self.password_changes.get(target).copied()
    }

    /// The vault was unlocked. Whoever typed the new password knows that it is
    /// the one, and what else there is to say stays: that the change failed, or
    /// that Touch ID no longer works.
    pub(super) fn note_unlocked_with_the_new_password(&mut self, target: &Path) {
        let says_no_more = matches!(
            self.password_change(target),
            Some(PasswordChange::Done {
                touch_id: TouchIdAfterwards::NotUsed | TouchIdAfterwards::GoesOn,
            })
        );
        if says_no_more {
            self.password_changes.remove(target);
        }
    }

    /// The user has read how it went. A change that runs goes on.
    pub fn dismiss_password_change(&mut self, target: &Path, cx: &mut Context<Self>) {
        if self
            .password_change(target)
            .is_some_and(|change| change != PasswordChange::Running)
        {
            self.password_changes.remove(target);
            cx.notify();
        }
    }

    /// The key the next save of the vault gives the file, if it is another.
    pub(super) fn new_key_for(&self, session: VaultSessionId) -> Option<&NewKey> {
        self.key_changes.get(&session).map(|change| &change.new)
    }

    /// The file has the vault as it was at `generation`.
    pub(super) fn note_saved_state(&mut self, session: VaultSessionId, generation: Option<u64>) {
        if let Some(change) = self.key_changes.get_mut(&session) {
            change.in_the_file = generation;
        }
    }

    /// A save has given the file the new key. From here on it is the key of
    /// the vault too, wherever the vault is by now. `written` is the state
    /// that was saved, and its number after this comes back.
    pub(super) fn the_file_has_the_new_key(
        &mut self,
        session: VaultSessionId,
        written: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let Some(change) = self.key_changes.remove(&session) else {
            return written;
        };
        let KeyChange {
            target,
            new,
            password,
            ..
        } = change;
        let has_cloud_copy = self.has_cloud_copy(&target);
        let mut written = written;
        if let Some(document) = self.retained_document_mut(&target, session) {
            let is_what_was_written = written == Some(document.generation());
            document.take_key(new, has_cloud_copy);
            if is_what_was_written {
                written = Some(document.generation());
            }
        }
        self.new_password_answers(&target);
        let touch_id = self.renew_touch_id(&target, password);
        self.password_changes
            .insert(target, PasswordChange::Done { touch_id });
        cx.notify();
        written
    }

    /// The save that was to give the file the new key has failed. The vault
    /// keeps the old one, as the file does. Returns whether everything else is
    /// in the file: then nothing waits for another save.
    pub(super) fn the_new_key_was_not_saved(
        &mut self,
        session: VaultSessionId,
        trouble: SaveTrouble,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.new_key_for(session).is_some() {
            // The page of the vault says so, also of one nobody looks at.
            cx.notify();
        }
        self.end_key_change(session, trouble)
    }

    /// The same for a caller that says itself that something is new.
    pub(super) fn end_key_change(&mut self, session: VaultSessionId, trouble: SaveTrouble) -> bool {
        let Some(change) = self.key_changes.remove(&session) else {
            return false;
        };
        self.password_changes
            .insert(change.target.clone(), PasswordChange::Failed(trouble));
        change.in_the_file.is_some()
            && change.in_the_file == self.document_generation_for_session(&change.target, session)
    }

    /// A save or a merge of the vault is over, and its slot is no longer its
    /// own. If it has given the file the new key, the vault takes that as ever.
    pub(super) fn settle_the_new_key(
        &mut self,
        session: VaultSessionId,
        has_new_key: bool,
        written: Option<u64>,
        result: &Result<SaveReceipt, SaveError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(_) if has_new_key => {
                self.the_file_has_the_new_key(session, written, cx);
            }
            Ok(_) => self.end_a_change_nobody_writes(session, SaveTrouble::Other, cx),
            Err(error) => self.end_a_change_nobody_writes(session, error.trouble(), cx),
        }
    }

    /// If no save of the vault runs or waits, its new key does not get into the
    /// file any more, and the change has failed.
    pub(super) fn end_a_change_nobody_writes(
        &mut self,
        session: VaultSessionId,
        trouble: SaveTrouble,
        cx: &mut Context<Self>,
    ) {
        if !self.save_queue_contains_session(session) {
            self.the_new_key_was_not_saved(session, trouble, cx);
        }
    }

    /// A save of the file is over. Somebody can have changed the password
    /// while it ran, and lost the place behind it to whoever asked for a save
    /// after that: only one waits there. The change still has its turn,
    /// whichever session has just finished. Returns whether another save of the
    /// file goes on.
    pub(super) fn go_on_with_the_new_key(
        &mut self,
        target: &Path,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let changes = self.key_changes.iter();
        let of_this_file = changes.filter(|(_, change)| change.target == target);
        let sessions: Vec<_> = of_this_file.map(|(session, _)| *session).collect();
        for session in sessions {
            if !self.save_queue_contains_session(session) {
                self.start_save(target.to_path_buf(), session, sync_after, cx);
            }
        }
        self.saves_in_flight.contains_key(target)
    }

    /// The new password as text goes at a lock, like every other one. If the
    /// change still gets into the file, Touch ID is off after it.
    pub(super) fn forget_new_passwords(&mut self) {
        for change in self.key_changes.values_mut() {
            change.password = None;
        }
    }

    /// Touch ID is off for the vault at `target`, so nobody needs its new
    /// password as text any more.
    pub(super) fn forget_new_password_of(&mut self, target: &Path) {
        for change in self.key_changes.values_mut() {
            if change.target == target {
                change.password = None;
            }
        }
    }

    /// Every vault leaves memory, and with it what was still on its way.
    pub(super) fn give_up_key_changes(&mut self) {
        for (_, change) in self.key_changes.drain() {
            self.password_changes
                .insert(change.target, PasswordChange::Failed(SaveTrouble::Other));
        }
    }

    /// Sends the vault's file to the cloud if the copy there is older. A save
    /// leaves that to the one after it, and with a new password that one can
    /// fail and still lose nothing.
    pub(super) fn push_what_the_cloud_lacks(&mut self, target: &Path, cx: &mut Context<Self>) {
        let up_to_date = self
            .snapshot_sync_inputs(target)
            .is_some_and(|(config, _)| !Self::local_is_ahead_of_the_cloud(target, &config));
        if self.save_should_reach_the_cloud(target)
            && !up_to_date
            && let Some(session) = self.sync_session_for(target)
        {
            self.sync_now_for_path_inner(target, session, false, None, cx);
        }
    }

    /// The cloud copy opens with this key, or with one that came after it.
    pub(super) fn the_cloud_has(&mut self, target: &Path, session: VaultSessionId, key: KeyNumber) {
        if let Some(document) = self.document_mut_for_session(target, session) {
            document.the_cloud_has(key);
        }
    }

    /// The vault got no copy after all, so there is nothing an old key could
    /// be good for.
    pub(super) fn no_copy_came_about(&mut self, target: &Path, session: VaultSessionId) {
        if !self.has_cloud_copy(target)
            && let Some(document) = self.document_mut_for_session(target, session)
        {
            document.forget_former_keys();
        }
    }

    /// A sync has looked at the cloud copy, and one of the vault's keys opened
    /// it or none did.
    pub(super) fn note_copy_opened(
        &mut self,
        target: &Path,
        session: VaultSessionId,
        opened: bool,
    ) {
        if let Some(document) = self.document_mut_for_session(target, session) {
            document.note_copy_opened(opened);
        }
    }

    /// Whether there is, or may be, a copy of the vault in a cloud. One that is
    /// on its way there counts. A first one that failed is none, and then there
    /// are no settings of a sync either.
    pub(super) fn has_cloud_copy(&self, target: &Path) -> bool {
        let status = if self.is_active_vault(target) {
            Some(&self.sync_status)
        } else {
            self.parked.get(target).map(|parked| &parked.sync_status)
        };
        self.has_sync_binding_for(target)
            || self.is_being_connected(target)
            || status.is_some_and(|status| !matches!(status, SyncStatus::Disconnected))
                && !known_to_have_no_sync_config(crate::sync::config::config_path_for(target))
    }

    /// The document of exactly this session, also behind the lock.
    fn retained_document_mut(
        &mut self,
        target: &Path,
        session: VaultSessionId,
    ) -> Option<&mut VaultDocument> {
        if self.vault_session_is_current(target, session) {
            return self.document_mut_for_session(target, session);
        }
        self.deferred_lock_sessions
            .get_mut(&session)
            .filter(|deferred| deferred.path == target)
            .map(|deferred| &mut *deferred.document)
    }

    /// Puts the new password in the place of the old one. If that does not
    /// work, the old one must not stay either.
    fn renew_touch_id(
        &mut self,
        target: &Path,
        password: Option<Zeroizing<String>>,
    ) -> TouchIdAfterwards {
        let Some(enrollment) = self.biometric_registry.get(target).cloned() else {
            return TouchIdAfterwards::NotUsed;
        };
        if let Some(password) = password {
            match self.biometric.enroll(&enrollment.id, &password) {
                Ok(()) => {
                    self.note_touch_id_is_outdated(target, false);
                    return TouchIdAfterwards::GoesOn;
                }
                Err(error) => {
                    crate::biometric::note_failure("Touch ID kept no new password", &error);
                }
            }
        }
        if self.forget_enrollment(target) {
            TouchIdAfterwards::TurnedOff
        } else {
            self.note_touch_id_is_outdated(target, true);
            TouchIdAfterwards::KeepsTheOld
        }
    }
}

#[cfg(test)]
mod tests;
