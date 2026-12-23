//! Taking a vault off the list, with everything FerrisPass has stored for it.
//!
//! The file stays. What goes is the master password in the login keychain,
//! the settings of its sync, and the Microsoft sign-in if no other vault needs
//! it. The keychain comes first: as long as a password is in it, the vault
//! stays in the list, because that is where Touch ID can be turned off.

use super::*;

/// What FerrisPass has stored for a vault besides its place in the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoredForVault {
    /// Its master password, in the login keychain.
    pub touch_id: bool,
    /// The settings of its sync.
    pub sync: bool,
}

/// Why a vault was not removed. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalRefused {
    /// It is unlocked, and something in it is not in its file yet.
    Unsaved,
    /// macOS did not delete the master password from the login keychain.
    TouchIdStays,
}

/// What becomes of the Microsoft sign-in when a vault is no longer synced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInAfterwards {
    /// There is none: the vault does not sync, or with iCloud Drive.
    NotUsed,
    /// It is deleted on this Mac.
    Deleted,
    /// These vaults sync with the same account, so it stays.
    NeededBy(Vec<PathBuf>),
    /// The sync settings of the other vaults could not be read.
    Unknown,
}

impl AppState {
    /// What [`Self::remove_vault`] would delete for the vault at `target`. It
    /// looks for a file, so not for every frame.
    pub fn stored_for(&self, target: &Path) -> StoredForVault {
        StoredForVault {
            touch_id: self.uses_touch_id(target),
            sync: self.has_sync_binding_for(target) || crate::sync::config::is_on_record(target),
        }
    }

    /// What [`Self::disconnect_sync_for`] would do with the Microsoft sign-in
    /// of the vault at `target`. It reads files, so not for every frame.
    pub fn sign_in_after_disconnect(&self, target: &Path) -> SignInAfterwards {
        use crate::sync::config::{self, SyncProvider};
        let bound = self.snapshot_sync_inputs(target).map(|(config, _)| config);
        let config = match bound {
            Some(config) => config,
            None => match config::load(target) {
                Ok(Some(config)) => config,
                Ok(None) => return SignInAfterwards::NotUsed,
                Err(_) => return SignInAfterwards::Unknown,
            },
        };
        if config.provider != SyncProvider::SharePoint {
            return SignInAfterwards::NotUsed;
        }
        match config::vaults_of_account(&config.account_email) {
            Ok(mut vaults) => {
                vaults.retain(|vault| vault != target);
                if vaults.is_empty() {
                    SignInAfterwards::Deleted
                } else {
                    vaults.sort();
                    SignInAfterwards::NeededBy(vaults)
                }
            }
            Err(_) => SignInAfterwards::Unknown,
        }
    }

    /// Takes the vault at `target` off the list, with its Touch ID and its
    /// sync. An unlocked one is locked with it, and only that one.
    ///
    /// The settings of a sync go in the background, and the vault leaves the
    /// list with them. If they stay, so does the vault, and
    /// [`Self::take_pending_notice`] has the sentence.
    pub fn remove_vault(
        &mut self,
        target: &Path,
        cx: &mut Context<Self>,
    ) -> Result<(), RemovalRefused> {
        if self.has_something_unsaved(target) {
            return Err(RemovalRefused::Unsaved);
        }
        if !self.forget_enrollment(target) {
            return Err(RemovalRefused::TouchIdStays);
        }
        let syncs = self.stored_for(target).sync;
        // One without a sync may be about to get one. Otherwise there is
        // nothing to end, and a connection of another vault goes on.
        let may_connect = self.is_active_vault(target) || self.has_cloud_copy(target);
        let sync_data_is_gone = (syncs || may_connect).then(|| self.end_sync_of(target, cx));
        self.close_vault(target);
        self.password_changes.remove(target);
        cx.notify();
        let Some(sync_data_is_gone) = sync_data_is_gone else {
            self.remove_recent(target, cx);
            return Ok(());
        };
        if !syncs {
            // It looks for what a connection may have left a moment ago.
            // Nobody knows of a sync here, so nobody waits for it.
            sync_data_is_gone.detach();
            self.remove_recent(target, cx);
            return Ok(());
        }
        let target = target.to_path_buf();
        cx.spawn(async move |this, cx| {
            let failure = sync_data_is_gone.await;
            let _ = this.update(cx, |state, cx| {
                // Unlocked again meanwhile: somebody wants to keep it.
                if state.vault_session_id_for(&target).is_some() {
                    return;
                }
                if failure.is_none() {
                    state.remove_recent(&target, cx);
                    return;
                }
                let vault = crate::ui::vm::panel::vault_name(&target);
                state.leave_pending_notice(crate::tr!(
                    "vault_settings.remove.sync_stays",
                    vault = vault
                ));
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    /// Whether closing the vault would lose something: a save that waits or
    /// runs, or a form that is open on it.
    fn has_something_unsaved(&self, target: &Path) -> bool {
        let session = self.vault_session_id_for(target);
        let waits = session.is_some_and(|session| {
            self.unpersisted_vault_sessions.contains(&session)
                || self.save_queue_contains_session(session)
        });
        let mut behind_the_lock = self.deferred_lock_sessions.values();
        let edited = self.is_active_vault(target)
            && matches!(
                self.overlay,
                Overlay::AddEntry
                    | Overlay::EditEntry { .. }
                    | Overlay::AddGroup { .. }
                    | Overlay::RenameGroup { .. }
            );
        waits || edited || behind_the_lock.any(|session| session.path == target)
    }

    /// Takes one vault out of memory. Another unlocked one comes to the front
    /// if this one was there, and without any it is a lock.
    fn close_vault(&mut self, target: &Path) {
        let was_in_front = self.is_active_vault(target);
        if was_in_front {
            self.park_active();
            if matches!(self.overlay, Overlay::Conflict | Overlay::Connect) {
                self.overlay = Overlay::None;
            }
        }
        self.parked_order.retain(|path| path != target);
        if self.parked.remove(target).is_some() {
            self.rotate_auto_type_context();
        }
        let asked_for = match &self.vault {
            VaultStatus::AwaitingPassword { path, .. } | VaultStatus::Opening { path, .. } => {
                Some(path)
            }
            VaultStatus::Error { path, .. } => path.as_ref(),
            _ => None,
        };
        let was_asked_for = asked_for.is_some_and(|path| path == target);
        if !was_in_front && !was_asked_for {
            return;
        }
        self.vault = VaultStatus::Empty;
        self.clear_biometric_attempt();
        match self.parked_order.last().cloned() {
            Some(next) => {
                self.unpark(&next);
            }
            None if !self.has_unpersisted_save_work() => self.lock_vault_now(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests;
