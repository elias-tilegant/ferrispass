//! The lock while a change is not in its file yet: what the screen shows, and
//! what its buttons and keys do.

use super::*;
use crate::app::{SaveStatus, VaultStatus};
use crate::tr;
use crate::ui::vm::lock_waits::{Facts, Stage, Way};
use crate::ui::vm::panel::display_untrusted;

/// What the screen draws.
pub struct WaitingLock {
    /// The names of the vaults that wait, and the paths of their files. The
    /// one whose save the screen speaks of comes first.
    vaults: Vec<(SharedString, SharedString)>,
    pub facts: Facts,
}

impl WaitingLock {
    /// Every vault that waits, and the paths of their files. To give the
    /// changes up means those of all of them.
    pub fn names(&self) -> Option<(SharedString, SharedString)> {
        let (names, paths): (Vec<_>, Vec<_>) = self.vaults.iter().cloned().unzip();
        (!names.is_empty()).then(|| (names.join(", ").into(), paths.join(", ").into()))
    }

    pub fn waits_for_several(&self) -> bool {
        self.vaults.len() > 1
    }

    /// The reason a save failed, with the vault it is about when several wait.
    pub fn whose(&self, why: SharedString) -> SharedString {
        match self.vaults.first() {
            Some((first, _)) if self.waits_for_several() => format!("{first}: {why}").into(),
            _ => why,
        }
    }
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
            trouble: state.save_trouble_to_say(),
            saving: !matches!(state.save_status(), SaveStatus::Failed(_)),
            is_slow: state.deferred_save_is_stuck(),
            may_discard: state.deferred_discard_is_offered(),
            discards: state.discard_deferred_armed(),
            publishing: state.deferred_save_is_publishing(),
            written: state.changes_behind_the_lock_are_written(),
            vaults: vaults.len(),
            copies: state
                .copies_behind_the_lock()
                .iter()
                .map(|copy| copy.file_name().unwrap_or_default().to_string_lossy())
                .map(|name| display_untrusted(&name))
                .collect(),
            another_key: state.a_vault_behind_the_lock_has_another_key(),
            entries: state.drafts_only_the_old_key_opens(),
        };
        let vaults = vaults
            .iter()
            .map(|path| {
                let name = self.shown_vault_name(path, cx);
                (name, path.display().to_string().into())
            })
            .collect();
        Some(WaitingLock { vaults, facts })
    }

    /// Whether a lock waits for a save. Nothing leads away from its screen, and
    /// whoever tries is told what comes first.
    pub(super) fn the_save_comes_first(&mut self, cx: &mut Context<Self>) -> bool {
        let waits = self.waiting_lock(cx).is_some();
        if waits {
            self.answer(tr!("lock.waiting.comes_first"), cx);
        }
        waits
    }

    /// Does what Return does here: what the one button does. In the question
    /// it does nothing, unless somebody went to its button with Tab.
    pub(crate) fn return_on_a_waiting_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stage = self.waiting_lock(cx).map(|screen| screen.facts.stage());
        if let Some(Stage::Failed { way, .. }) = stage {
            self.help_the_waiting_save(way, window, cx);
        }
    }

    /// Goes one of the ways the screen has at this moment.
    pub(crate) fn help_the_waiting_save(
        &mut self,
        wanted: Way,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stage = self.waiting_lock(cx).map(|screen| screen.facts.stage());
        let Some(Stage::Failed {
            way,
            can_press,
            second,
            ..
        }) = stage
        else {
            return;
        };
        if !(way == wanted && can_press || second == Some(wanted)) {
            return;
        }
        match wanted {
            Way::SaveAgain => self.on_action_save_vault(&SaveVault, window, cx),
            Way::Unlock => self
                .state
                .update(cx, |state, cx| state.unlock_unsaved_vault(cx)),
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
