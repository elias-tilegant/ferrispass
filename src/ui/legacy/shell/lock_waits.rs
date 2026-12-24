//! The lock while a change is not in its file yet: what the screen shows, and
//! what its buttons and keys do.

use super::*;
use crate::app::{SaveStatus, VaultStatus};
use crate::ui::vm::lock_waits::{Facts, Stage, Way};

/// What the screen draws.
pub struct WaitingLock {
    /// The name of the vault it speaks of, and the path of its file.
    pub vault: Option<(SharedString, SharedString)>,
    pub facts: Facts,
}

impl AppShell {
    /// The screen as it is right now, or `None` while no lock waits.
    pub fn waiting_lock(&self, cx: &App) -> Option<WaitingLock> {
        let state = self.state.read(cx);
        if !matches!(state.vault_status(), VaultStatus::LockedPendingSave) {
            return None;
        }
        let vaults = state.vaults_behind_the_lock();
        let facts = Facts {
            trouble: state.save_trouble(),
            saving: !matches!(state.save_status(), SaveStatus::Failed(_)),
            may_discard: state.deferred_discard_is_offered(),
            discards: state.discard_deferred_armed(),
            publishing: state.deferred_save_is_publishing(),
            vaults: vaults.len(),
        };
        let vault = vaults.first().map(|path| {
            let name = self.shown_vault_name(path, cx);
            (name, path.display().to_string().into())
        });
        Some(WaitingLock { vault, facts })
    }

    /// Does what the one button does. Return in the question does nothing.
    pub(crate) fn help_the_waiting_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = self.waiting_lock(cx) else {
            return;
        };
        match screen.facts.stage() {
            Stage::Failed {
                way: Way::SaveAgain,
                can_press: true,
                ..
            } => self.on_action_save_vault(&SaveVault, window, cx),
            Stage::Failed {
                way: Way::Unlock, ..
            } => self
                .state
                .update(cx, |state, cx| state.unlock_unsaved_vault(cx)),
            Stage::Failed { .. } | Stage::Saving { .. } | Stage::Question { .. } => {}
        }
    }

    /// Asks whether the changes are to go, or takes the question back. The
    /// button that was pressed goes with it, so the window has the keyboard.
    pub(crate) fn ask_to_discard(
        &mut self,
        asks: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.state
            .update(cx, |state, cx| state.arm_discard_deferred(asks, cx));
    }
}
