//! Touch ID of an unlocked vault, turned on from its page in the settings.
//!
//! The lock screen can turn it on as well, with the password that just opened
//! the vault. Both store it with [`AppState::complete_biometric_enrollment`],
//! and turning it off is [`AppState::forget_biometric`] on both.

use super::*;

/// Why Touch ID is not on for a vault after it was turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchIdRefused {
    /// The vault is locked.
    Locked,
    /// Its master password is being changed right now, and which one it has
    /// afterwards is not known yet.
    PasswordChanging,
    /// It has no master password, and Touch ID could keep nothing for it.
    NoPassword,
    /// This is not its master password.
    WrongPassword,
    /// macOS did not take the password. There is none in the keychain, or, if
    /// Touch ID was on before and still is, the one from then.
    NotStored,
}

impl AppState {
    /// Turns on Touch ID for the unlocked vault at `target`. `password` is
    /// what somebody typed for it just now. It is held against the key the
    /// vault was opened with, which takes no time, and only the right one
    /// goes into the keychain.
    pub fn turn_on_touch_id(
        &mut self,
        target: &Path,
        password: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), TouchIdRefused> {
        let session = self
            .vault_session_id_for(target)
            .ok_or(TouchIdRefused::Locked)?;
        if self.new_key_for(session).is_some() {
            return Err(TouchIdRefused::PasswordChanging);
        }
        let document = self
            .document_for_session(target, session)
            .ok_or(TouchIdRefused::Locked)?;
        if !document.has_password() {
            return Err(TouchIdRefused::NoPassword);
        }
        if !document.is_opened_by(password) {
            return Err(TouchIdRefused::WrongPassword);
        }
        let key_file = document.keyfile_path().map(Path::to_path_buf);
        self.complete_biometric_enrollment(target.to_path_buf(), key_file, password, cx)
            .map_err(|error| {
                crate::biometric::note_failure("the password was not stored for Touch ID", &error);
                TouchIdRefused::NotStored
            })
    }

    /// Whether Touch ID is on for the vault at `target`, locked or not.
    pub fn uses_touch_id(&self, target: &Path) -> bool {
        self.biometric_registry.get(target).is_some()
    }

    /// Whether the password that Touch ID has for the vault at `target` is from
    /// before its master password was changed. It stays like that until Touch
    /// ID is turned off, or on again.
    pub fn touch_id_is_outdated(&self, target: &Path) -> bool {
        self.biometric_registry.is_outdated(target)
    }

    pub(super) fn note_touch_id_is_outdated(&mut self, target: &Path, outdated: bool) {
        if self.biometric_registry.note_outdated(target, outdated) {
            let _ = crate::biometric::registry::save(&self.biometric_registry);
        }
    }

    /// Whether the unlocked vault at `target` has a master password. `None`
    /// for a locked one: only the key says that.
    pub fn has_password(&self, target: &Path) -> Option<bool> {
        let session = self.vault_session_id_for(target)?;
        let document = self.document_for_session(target, session)?;
        Some(document.has_password())
    }

    /// Whether it is on for any vault. Only then does it matter whether the
    /// Mac password opens them as well.
    pub fn any_vault_uses_touch_id(&self) -> bool {
        !self.biometric_registry.is_empty()
    }

    /// Touch ID was off for every vault and is on now. Whoever turns it on
    /// did so for the finger, so the Mac password stays out of it until
    /// somebody lets it in.
    pub(super) fn first_vault_uses_touch_id(&self, cx: &mut Context<Self>) {
        SettingsStore::handle(cx).update(cx, |settings, cx| {
            settings.update(
                |settings| settings.biometric_allow_passcode_fallback = false,
                cx,
            );
        });
    }
}

#[cfg(test)]
mod tests;
