//! What a sync cannot go on without, and only the user can say.
//!
//! This is no failure: the vault is fine, and so is its copy in the cloud.
//! While the question stands, the sync rests. Nothing is sent, also not after
//! a save, and the background only looks whether the copy has changed. "Sync
//! now", an answer or the next unlock starts it again.

use super::*;

/// Why the copy in the cloud could not be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncQuestion {
    /// Unlocking it takes longer than FerrisPass accepts without being told.
    Cost {
        /// What the vault on this Mac takes. `None` for the older AES
        /// settings, which have no such numbers.
        here: Option<KdfCost>,
        there: KdfCost,
        /// Somebody has seen it and left it for now.
        put_off: bool,
    },
    /// It has a master password that this vault never had since it was
    /// unlocked. Somebody has changed it, here or on another device.
    OtherPassword,
}

impl SyncQuestion {
    /// The question `error` raises, if it raises one. `ours` is the vault on
    /// this Mac.
    pub(super) fn raised_by(
        error: &keepass::db::DatabaseOpenError,
        ours: &Database,
    ) -> Option<Self> {
        if let Some(there) = crate::keepass::limits::confirmation_required(error) {
            return Some(Self::Cost {
                here: KdfCost::of(&ours.config.kdf_config),
                there,
                put_off: false,
            });
        }
        crate::keepass::is_wrong_key(error).then_some(Self::OtherPassword)
    }
}

impl AppState {
    /// What the sync of the unlocked vault at `target` waits for.
    pub fn sync_question(&self, target: &Path) -> Option<SyncQuestion> {
        match self.sync_status_for(target)? {
            SyncStatus::Question { about, .. } => Some(*about),
            _ => None,
        }
    }

    /// "Accept": this cost is fine from now on, for this vault and for any
    /// other, also after the next launch and for the CLI. The sync goes on,
    /// and the vault on this Mac gets the stronger settings with it.
    pub fn accept_cost(&mut self, target: &Path, cx: &mut Context<Self>) {
        let Some(SyncQuestion::Cost { there, .. }) = self.sync_question(target) else {
            return;
        };
        crate::keepass::limits::confirm_kdf_cost(there);
        SettingsStore::handle(cx).update(cx, |settings, cx| {
            if !settings.get().confirmed_kdf_costs.contains(&there) {
                settings.update(|settings| settings.confirmed_kdf_costs.push(there), cx);
            }
        });
        self.sync_now_for_path(target, cx);
    }

    /// "Do not accept": the question stands, and the sync goes on resting.
    pub fn put_off_cost(&mut self, target: &Path, cx: &mut Context<Self>) {
        if let Some(SyncStatus::Question {
            about: SyncQuestion::Cost { put_off, .. },
            ..
        }) = self.sync_status_mut_for(target)
        {
            *put_off = true;
            cx.notify();
        }
    }

    /// The cost to ask about in the old window, which asks once and is quiet
    /// after "Not now".
    pub fn remote_kdf_confirmation_for_active(&self) -> Option<KdfCost> {
        match self.sync_question(&self.current_vault_path()?)? {
            SyncQuestion::Cost {
                there,
                put_off: false,
                ..
            } => Some(there),
            _ => None,
        }
    }

    /// The copy in the cloud that somebody is asked about: before the sync of
    /// `target` can open it, or because the two differ.
    pub(super) fn questioned_revision(&self, target: &Path) -> Option<&str> {
        match self.sync_status_for(target)? {
            SyncStatus::Question { revision, .. } => Some(revision),
            _ => self.revision_in_question(target),
        }
    }

    /// The vault has another password now, so the copy may open with it.
    pub(super) fn new_password_answers(&mut self, target: &Path) {
        if self.sync_question(target) == Some(SyncQuestion::OtherPassword) {
            self.route_sync_status(target, SyncStatus::Idle);
        }
    }

    pub(super) fn sync_status_for(&self, target: &Path) -> Option<&SyncStatus> {
        if self.is_active_vault(target) {
            return Some(&self.sync_status);
        }
        self.parked.get(target).map(|parked| &parked.sync_status)
    }

    pub(super) fn sync_status_mut_for(&mut self, target: &Path) -> Option<&mut SyncStatus> {
        if self.is_active_vault(target) {
            return Some(&mut self.sync_status);
        }
        self.parked
            .get_mut(target)
            .map(|parked| &mut parked.sync_status)
    }
}

#[cfg(test)]
mod tests;
