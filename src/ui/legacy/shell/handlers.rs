//! What runs the commands of the window.

use super::secrets::look_is_now;
use super::*;
use crate::app::actions::run_in_the_main_window;
use crate::app::start::purpose::Way;
use crate::app::{SyncStatus, VaultStatus};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::vm::lock::Stage;
use crate::ui::vm::save;
use crate::ui::windows::connect;
use crate::ui::windows::{about, settings};

impl AppShell {
    pub(super) fn on_action_open_vault(
        &mut self,
        _: &OpenVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stays_with_this_vault(|cx| run_in_the_main_window(&OpenVault, cx), cx) {
            return;
        }
        self.prompt_for_vault_path(window, cx);
    }

    pub(super) fn on_action_open_vault_switcher(
        &mut self,
        _: &OpenVaultSwitcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // It leads to another vault, so a draft has to be settled first.
        if self.stays_with_this_vault(|cx| run_in_the_main_window(&OpenVaultSwitcher, cx), cx) {
            return;
        }
        // Toggle: ⌘O while the switcher is already open closes it. Same
        // ergonomics as ⌘, on Settings.
        if matches!(self.state.read(cx).overlay(), Overlay::VaultSwitcher) {
            self.state.update(cx, |state, cx| state.close_overlay(cx));
            return;
        }
        self.open_vault_switcher(window, cx);
    }

    pub(super) fn open_vault_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vault_switcher
            .update(cx, |switcher, cx| switcher.begin(window, cx));
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
    }

    pub(super) fn on_action_submit_password(
        &mut self,
        _: &SubmitPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The sheet's default button, unless the focus is on one of them. The
        // press that opened it is none of those, however long it is held.
        if matches!(self.state.read(cx).overlay(), Overlay::NotSaved) {
            if key_repeat::is_a_repeat() {
                return;
            }
            if self.save_advice_focus.is_focused(window) {
                self.take_save_advice(window, cx);
            } else {
                cx.propagate();
            }
            return;
        }
        // With a vault on the screen there is nothing to unlock. Return came
        // past the view because a button has the focus, and goes on to it.
        if self.shown_main_view(window, cx).is_some() {
            cx.propagate();
            return;
        }
        // The Enter keybinding is global, but pressing Enter inside an
        // overlay (the vault switcher, for one) shouldn't also
        // submit the underlying unlock prompt. The overlay's own Input
        // handles its `PressEnter` event; let it own the keystroke. A button
        // with the focus gets Return as a press, once for each time the key
        // goes down.
        if self.is_covered(cx) {
            let in_a_field = window
                .context_stack()
                .iter()
                .any(|context| context.contains("Input"));
            if !in_a_field && !key_repeat::is_a_repeat() {
                cx.propagate();
            }
            return;
        }
        // Over a vault that waits behind the lock Return presses the one
        // button, unless the focus is on another. One that was held down as
        // the lock came presses neither.
        if self.waiting_lock(cx).is_some() {
            if key_repeat::is_a_repeat() {
                return;
            }
            if self.focus_handle.is_focused(window) {
                self.return_on_a_waiting_lock(window, cx);
            } else {
                cx.propagate();
            }
            return;
        }
        // The binding comes before the button with the focus, which takes
        // Return as a click. Over an open vault there is nothing to send.
        if self.lock_screen(window, cx).is_none() || self.return_belongs_to_a_button(window, cx) {
            cx.propagate();
            return;
        }
        // Return presses the one copper button: it asks for Touch ID or the
        // Mac password while that is the way in, and sends the password while
        // the field is there.
        match self.lock_screen(window, cx).map(|screen| screen.stage) {
            Some(Stage::Unusable { .. }) => {}
            Some(Stage::Ask(ask)) if ask.password.is_none() => {
                self.submit_biometric_unlock(window, cx);
            }
            Some(Stage::Ask(ask)) if self.return_asks_for_the_password(&ask, window, cx) => {
                self.show_password_field(window, cx);
            }
            _ => self.submit_password(window, cx),
        }
    }

    pub(super) fn on_action_submit_biometric_unlock(
        &mut self,
        _: &crate::app::actions::SubmitBiometricUnlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Same overlay gate as `submit_password`: don't fire while
        // an overlay's own Input owns the keystroke.
        if self.is_covered(cx) {
            return;
        }
        self.submit_biometric_unlock(window, cx);
    }

    pub(super) fn on_action_toggle_biometric_enrollment(
        &mut self,
        _: &crate::app::actions::ToggleBiometricEnrollment,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unlock_form_paused(cx) {
            return;
        }
        let next = !self.state.read(cx).pending_biometric_enrollment();
        self.state.update(cx, |state, cx| {
            state.set_pending_biometric_enrollment(next, cx)
        });
    }

    pub(super) fn on_action_forget_biometric(
        &mut self,
        _: &crate::app::actions::ForgetBiometric,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unlock_form_paused(cx) {
            return;
        }
        let Some(path) = self.state.read(cx).pending_unlock_path() else {
            return;
        };
        let removed = self
            .state
            .update(cx, |state, cx| state.forget_biometric(&path, cx));
        // Keychain delete couldn't be confirmed - the registry pointer is
        // kept on purpose so the password isn't orphaned. The screen says so
        // rather than silently pretending it worked.
        self.note_forgetting_touch_id(removed, cx);
    }

    pub(super) fn on_action_cancel_unlock(
        &mut self,
        _: &CancelUnlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Each press takes one thing away: what lies over the window, then the
        // question of a lock that waits, then the vault that asks for its
        // password.
        if self.uncover(cx) {
            return;
        }
        if self.waiting_lock(cx).is_some() {
            self.ask_to_discard(false, window, cx);
            return;
        }
        self.cancel_unlock(window, cx);
    }

    pub(super) fn on_action_lock_vault(
        &mut self,
        _: &LockVault,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lock = |cx: &mut App| lock_service::lock_all(LockReason::Key, cx);
        if self.draft_holds_up_a_lock(lock, cx) {
            return;
        }
        self.note_vault_on_screen(cx);
        lock(cx);
    }

    /// The window that signs in again for the vault that is shown.
    fn sign_in_again(&self, cx: &mut Context<Self>) {
        if let VaultStatus::Open { path, .. } = self.state.read(cx).vault_status() {
            connect::open(connect::About::SignInAgain, path.clone(), cx);
        }
    }

    pub(super) fn on_action_open_reconnect(
        &mut self,
        _: &OpenReconnect,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sign_in_again(cx);
    }

    pub(super) fn on_action_add_sharepoint_vault(
        &mut self,
        _: &AddSharePointVault,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_a_vault(Way::Join, cx);
    }

    pub(super) fn on_action_open_settings(
        &mut self,
        _: &OpenSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        settings::open(None, cx);
    }

    pub(super) fn on_action_open_sync_settings(
        &mut self,
        _: &OpenSyncSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vault = settings::vault_in_front(self.state.read(cx));
        settings::open(vault, cx);
    }

    pub(super) fn on_action_install_update(
        &mut self,
        _: &InstallUpdate,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| state.install_update(cx));
    }

    pub(super) fn on_action_open_whats_new(
        &mut self,
        _: &OpenWhatsNew,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_news(About::Running, window, cx);
    }

    pub(super) fn on_action_open_about(
        &mut self,
        _: &OpenAbout,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        about::open(cx);
    }

    pub(super) fn on_action_sync_now(
        &mut self,
        _: &SyncNow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::SyncActivity;

        match self.state.read(cx).sync_activity() {
            SyncActivity::Inactive
                if matches!(self.state.read(cx).sync_status(), SyncStatus::Reconnect) =>
            {
                self.sign_in_again(cx);
            }
            // Nothing to sync against - fall back to the settings of the
            // vault, where somebody can connect it.
            SyncActivity::Inactive => {
                window.dispatch_action(Box::new(OpenSyncSettings), cx);
            }
            // Already in flight or awaiting user input - do nothing.
            SyncActivity::Busy => {}
            SyncActivity::Resting | SyncActivity::Failed | SyncActivity::Waiting => {
                self.state.update(cx, |state, cx| state.sync_now(cx));
            }
        }
    }

    /// The view takes the command itself while nothing lies over it.
    pub(super) fn on_action_new_entry(
        &mut self,
        _: &NewEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_an_entry(false, window, cx);
    }

    /// The same with a password from the generator in it.
    pub(super) fn on_action_generate_password(
        &mut self,
        _: &GeneratePassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_an_entry(true, window, cx);
    }

    fn begin_an_entry(
        &mut self,
        with_a_password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.read(cx).open_vault().is_some() {
            self.new_entry_in_the_view(with_a_password, window, cx);
        } else {
            self.tell(tr!("typing.unlock_first"), cx);
        }
    }

    pub(super) fn on_action_create_vault(
        &mut self,
        _: &CreateVault,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_a_vault(Way::New, cx);
    }

    pub(super) fn on_action_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Rotates System, Light, Dark and remembers the choice. Two of the three
        // look the same, so the window says which one it is now.
        let was_dark = cx.ds().mode.is_dark();
        let settings = self.settings(cx);
        let (next, text_size) = (settings.theme.next(), settings.text_size);
        crate::ui::ds::apply_choice(next, text_size, Some(window), cx);
        self.update_settings(|settings| settings.theme = next, cx);
        // Words would close what somebody reads, for something they see.
        let is_seen = cx.ds().mode.is_dark() != was_dark;
        if !(is_seen && self.makes_room_for_an_answer(cx)) {
            self.tell(look_is_now(next), cx);
        }
    }

    pub(super) fn on_action_save_vault(
        &mut self,
        _: &SaveVault,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Whatever comes of it shows in the status bar, and a question about
        // the file needs the window.
        self.close_save_advice(cx);
        self.state.update(cx, |state, cx| state.save_on_request(cx));
    }

    pub(crate) fn save_advice_focus(&self) -> &FocusHandle {
        &self.save_advice_focus
    }

    /// Opens the sheet that says what to do about a vault that is not saved.
    pub(crate) fn show_save_advice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.state.update(cx, |state, cx| {
            let failed = state.save_advice().is_some();
            if failed {
                state.open_overlay(Overlay::NotSaved, cx);
                state.look_for_the_old_place(cx);
            }
            failed
        });
        if opened {
            self.forget_the_failed_copy();
            window.focus(&self.save_advice_focus, cx);
        }
    }

    pub(crate) fn close_save_advice(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            if matches!(state.overlay(), Overlay::NotSaved) {
                state.close_overlay(cx);
            }
        });
    }

    /// Does what the default button of the sheet does.
    fn take_save_advice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let about_the_copy = self.about_the_copy(cx);
        let advice = self.state.read(cx).save_advice();
        let sheet = advice.map(|why| save::sheet(why, &about_the_copy));
        match sheet {
            Some(save::Sheet {
                action: Some(_), ..
            }) => self.on_action_save_vault(&SaveVault, window, cx),
            Some(save::Sheet {
                copy: Some(save::CopyButton::IsTheWay),
                ..
            }) => self.save_a_copy(cx),
            _ => self.close_save_advice(cx),
        }
    }
}
