//! Action handlers, the group form, entry and group commands, and error
//! notices.

use super::*;
use crate::app::actions::run_in_the_main_window;
use crate::app::start::purpose::Way;
use crate::app::{SyncStatus, VaultStatus};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::vm::lock::Stage;
use crate::ui::windows::connect;
use crate::ui::windows::{about, settings};

impl AppShell {
    pub(super) fn on_action_open_vault(
        &mut self,
        _: &OpenVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.stays_with_this_vault(|cx| run_in_the_main_window(&OpenVault, cx), window, cx) {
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
        // Opening the switcher replaces the entry editor, so the draft has
        // to be settled first.
        if self.stays_with_this_vault(
            |cx| run_in_the_main_window(&OpenVaultSwitcher, cx),
            window,
            cx,
        ) {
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

    pub(super) fn on_action_open_add_vault(
        &mut self,
        _: &OpenAddVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.stays_with_this_vault(|cx| run_in_the_main_window(&OpenAddVault, cx), window, cx) {
            return;
        }
        self.state
            .update(cx, |state, cx| state.open_overlay(Overlay::AddVault, cx));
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
        // With the vault in its new shape on the screen there is nothing to
        // unlock. Return came past the view because a button has the focus,
        // and goes on to it.
        if self.shown_main_view(window, cx).is_some() {
            cx.propagate();
            return;
        }
        // The Enter keybinding is global, but pressing Enter inside an
        // overlay (vault switcher, conflict picker, …) shouldn't also
        // submit the underlying unlock prompt. The overlay's own Input
        // handles its `PressEnter` event; let it own the keystroke. A button
        // with the focus gets Return as a press, once for each time the key
        // goes down.
        if self.state.read(cx).overlay().is_active() {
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
                self.help_the_waiting_save(window, cx);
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
        if self.state.read(cx).overlay().is_active() {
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
        // Escape unwinds in priority order: a copy that waits for the next
        // one-time code → armed perma-delete → armed group delete → open
        // overlay → unlock prompt. Each layer eats the keystroke so a single
        // Escape never collapses two layers at once.
        if self.waiting_code.is_some() {
            self.cancel_waiting_code(cx);
            return;
        }
        if self.pending_perma_delete.is_some() {
            self.clear_perma_delete(cx);
            return;
        }
        if self.pending_group_delete.is_some() {
            self.cancel_group_delete(cx);
            return;
        }
        if self.disconnect_armed {
            self.cancel_disconnect(cx);
            return;
        }
        if self.new_entry_picker_open
            && matches!(
                self.state.read(cx).overlay(),
                Overlay::AddEntry | Overlay::EditEntry { .. }
            )
        {
            self.close_new_entry_picker(window, cx);
            return;
        }
        // A half-written entry, and its freshly generated password, used to
        // vanish on one Escape with no warning. The first Escape arms the
        // discard, the second one performs it.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        let closed = self.state.update(cx, |state, cx| state.close_overlay(cx));
        if closed {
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

    pub(super) fn on_action_focus_search(
        &mut self,
        _: &FocusSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search(window, cx);
    }

    pub(super) fn on_action_copy_username(
        &mut self,
        _: &CopyUsername,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_value(CopyValueKind::Username, window, cx);
    }

    /// Cmd+Shift+U, the key Copy Username had before.
    pub(super) fn on_action_copy_username_former_key(
        &mut self,
        _: &CopyUsernameFormerKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_value(CopyValueKind::Username, window, cx);
    }

    pub(super) fn on_action_copy_url(
        &mut self,
        _: &CopyUrl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_value(CopyValueKind::Url, window, cx);
    }

    pub(super) fn on_action_copy_password(
        &mut self,
        _: &CopyPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_value(CopyValueKind::Password, window, cx);
    }

    pub(super) fn on_action_copy_code(
        &mut self,
        _: &CopyCode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_one_time_code(window, cx);
    }

    /// The window about the copy of the vault that is shown.
    fn connect_the_shown_vault(&self, about: connect::About, cx: &mut Context<Self>) {
        if let VaultStatus::Open { path, .. } = self.state.read(cx).vault_status() {
            connect::open(about, path.clone(), cx);
        }
    }

    pub(super) fn on_action_open_connect(
        &mut self,
        _: &OpenConnect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            self.connect_the_shown_vault(connect::About::Copy, cx);
            return;
        }
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.draft_keeps_the_vault(|cx| run_in_the_main_window(&OpenConnect, cx), cx) {
            return;
        }
        // The input entity outlives an individual Connect overlay. Clear its
        // displayed value as well as resetting ConnectFlow::Picking::query,
        // otherwise reopening the flow shows the previous session's filter.
        self.picker_query_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::Connect, cx);
            state.begin_connect_flow(cx);
        });
    }

    pub(super) fn on_action_open_reconnect(
        &mut self,
        _: &OpenReconnect,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            self.connect_the_shown_vault(connect::About::SignInAgain, cx);
            return;
        }
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.draft_keeps_the_vault(|cx| run_in_the_main_window(&OpenReconnect, cx), cx) {
            return;
        }
        // Token-only re-auth of the active synced vault - NOT the full
        // picker-driven connect flow (which would download a duplicate
        // local copy). `start_sharepoint_reconnect` reuses the existing
        // on-disk SyncConfig and opens straight onto the device-code step.
        self.state
            .update(cx, |state, cx| state.start_sharepoint_reconnect(cx));
    }

    pub(super) fn on_action_add_sharepoint_vault(
        &mut self,
        _: &AddSharePointVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            self.add_a_vault(Way::Join, window, cx);
            return;
        }
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.stays_with_this_vault(
            |cx| run_in_the_main_window(&AddSharePointVault, cx),
            window,
            cx,
        ) {
            return;
        }
        self.picker_query_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::Connect, cx);
            state.begin_connect_flow(cx);
            state.start_sharepoint_connect(cx);
        });
    }

    pub(super) fn on_action_open_settings(
        &mut self,
        _: &OpenSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            return settings::open(None, cx);
        }
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // Universally available - no vault-open gate.
        self.settings_tab = SettingsTab::General;
        self.state
            .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
    }

    pub(super) fn on_action_open_sync_settings(
        &mut self,
        _: &OpenSyncSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            let vault = settings::vault_in_front(self.state.read(cx));
            return settings::open(vault, cx);
        }
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // Same Settings overlay as ⌘, but jumps directly to the Sync
        // tab. Reachable from the vault-header sync chip and ⌘⇧, so
        // users can land where they were going without a tab click.
        //
        // Gate: Sync makes no sense without a decrypted vault - fall
        // back to General so the keybinding still opens *something*
        // useful from the locked perspective rather than dropping the
        // user onto a tab they can't act on.
        let vault_open = matches!(
            self.state.read(cx).vault_status(),
            crate::app::VaultStatus::Open { .. }
        );
        self.settings_tab = if vault_open {
            SettingsTab::Sync
        } else {
            SettingsTab::General
        };
        self.state
            .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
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
        if self.main_view.is_some() {
            return self.show_news(About::Running, window, cx);
        }
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.state.update(cx, |state, cx| state.open_whats_new(cx));
    }

    pub(super) fn on_action_open_about(
        &mut self,
        _: &OpenAbout,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            return about::open(cx);
        }
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.state.update(cx, |state, cx| state.open_about(cx));
    }

    pub(super) fn on_action_sync_now(
        &mut self,
        _: &SyncNow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::SyncActivity;

        // The `Copy` summary, not a clone of the status: the branch below
        // needs four cases, while cloning `SyncStatus` deep-copies two
        // decrypted databases whenever a conflict is open.
        match self.state.read(cx).sync_activity() {
            SyncActivity::Inactive
                if self.has_the_new_window()
                    && matches!(
                        self.state.read(cx).sync_status(),
                        SyncStatus::Reconnect { .. }
                    ) =>
            {
                self.connect_the_shown_vault(connect::About::SignInAgain, cx);
            }
            // Nothing to sync against - fall back to the Sync settings tab
            // so the user can connect or re-authenticate.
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

    pub(super) fn on_action_download_favicons(
        &mut self,
        _: &DownloadFavicons,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .update(cx, |state, cx| state.start_favicon_download(cx));
    }

    pub(super) fn on_action_new_entry(
        &mut self,
        _: &NewEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = matches!(
            self.state.read(cx).vault_status(),
            crate::app::VaultStatus::Open { .. }
        );
        if is_open && self.new_entry_in_the_view(false, window, cx) {
            return;
        }
        if is_open {
            // Cmd+N over an open editor resets it, so a draft in there has to
            // be settled first.
            if self.entry_draft_blocks_close(cx) {
                return;
            }
            // Reset the form before showing it - otherwise reopening the modal
            // after a previous Save/Cancel would carry the prior values.
            self.clear_entry_form(window, cx);
            self.mark_entry_form_pristine(cx);
            self.state
                .update(cx, |state, cx| state.open_overlay(Overlay::AddEntry, cx));
            // Otherwise the caret stays where it was, and after Cmd+F that is
            // the search box behind the dimmed modal: the user types into an
            // apparently empty form and re-filters the list underneath.
            self.new_entry_title_input
                .update(cx, |input, cx| input.focus(window, cx));
        }
    }

    /// A new entry with a password from the generator in it. A form that
    /// holds a draft stays as it is: the generator is right there, and a
    /// password typed into it must not be replaced from another window.
    pub(super) fn on_action_generate_password(
        &mut self,
        _: &GeneratePassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_open = self.state.read(cx).vault_on_screen().1;
        if is_open && self.new_entry_in_the_view(true, window, cx) || self.entry_form_is_dirty(cx) {
            return;
        }
        self.on_action_new_entry(&NewEntry, window, cx);
        if self.state.read(cx).overlay() == &Overlay::AddEntry {
            self.generate_password(window, cx);
        }
    }

    pub(super) fn on_action_create_vault(
        &mut self,
        _: &CreateVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            self.add_a_vault(Way::New, window, cx);
        } else {
            window.push_notification("Create-vault flow is coming soon.", cx);
        }
    }

    pub(super) fn on_action_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Rotates System, Light, Dark and remembers the choice. It used to
        // flip the live theme and forget it on quit.
        let settings = self.settings(cx);
        let (next, text_size) = (settings.theme.next(), settings.text_size);
        crate::ui::ds::apply_choice(next, text_size, Some(window), cx);
        self.update_settings(|settings| settings.theme = next, cx);
        // The new window shows it by itself.
        if !self.has_the_new_window() {
            let look = crate::ui::vm::settings::general::look_name(next);
            window.push_notification(tr!("app_settings.look.now", look = look), cx);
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
            }
            failed
        });
        if opened {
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
        let advice = self.state.read(cx).save_advice();
        let action = advice.and_then(|(trouble, _)| crate::ui::vm::save::action(trouble));
        match action {
            Some(_) => self.on_action_save_vault(&SaveVault, window, cx),
            None => self.close_save_advice(cx),
        }
    }

    pub(super) fn on_action_edit_entry(
        &mut self,
        _: &EditEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The new view has an editor of its own, and what lies over it now
        // hides the entry this would mean.
        if self.main_view.is_none() {
            self.begin_edit_selected_entry(window, cx);
        }
    }

    pub(super) fn on_action_delete_entry(
        &mut self,
        _: &DeleteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_selected_entry(window, cx);
    }

    pub(super) fn on_action_duplicate_entry(
        &mut self,
        _: &DuplicateEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.main_view.is_none() {
            self.duplicate_selected_entry(window, cx);
        }
    }

    pub(super) fn on_action_move_entry_to_group(
        &mut self,
        _: &MoveEntryToGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.main_view.is_some() {
            return;
        }
        if self.selected_entry_in_trash(cx) {
            window.push_notification("Restore the entry before moving it.", cx);
            return;
        }
        self.begin_edit_selected_entry(window, cx);
        if matches!(self.state.read(cx).overlay(), Overlay::EditEntry { .. }) {
            self.open_new_entry_picker(window, cx);
        }
    }

    pub(super) fn on_action_new_group(
        &mut self,
        _: &NewGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        let root_id = self
            .state
            .read(cx)
            .vault_browser()
            .map(|b| b.snapshot.root.id.clone());
        let Some(root_id) = root_id else {
            return;
        };
        self.begin_add_group(root_id, window, cx);
    }

    pub(super) fn on_action_new_subgroup(
        &mut self,
        action: &NewSubgroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.begin_add_group(action.parent_group_id.clone(), window, cx);
    }

    pub(super) fn on_action_rename_group_op(
        &mut self,
        action: &RenameGroupOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.begin_folder_rename(&action.group_id, window, cx);
        let group_id = action.group_id.clone();
        self.state.clone().update(cx, |state, cx| {
            state.open_overlay(Overlay::RenameGroup { group_id }, cx)
        });
        self.new_group_name_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn on_action_delete_group(
        &mut self,
        action: &DeleteGroup,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_group_delete = Some(action.group_id.clone());
        cx.notify();
    }

    /// Second half of the armed group delete. The id comes from the banner so
    /// a stale arm can never delete a group the user is no longer looking at.
    pub(crate) fn confirm_group_delete(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_group_delete = None;
        self.run_mutation("Group moved to Trash.", window, cx, |state, cx| {
            state.delete_group(group_id, cx)
        });
    }

    pub(crate) fn cancel_group_delete(&mut self, cx: &mut Context<Self>) {
        if self.pending_group_delete.take().is_some() {
            cx.notify();
        }
    }

    fn begin_add_group(
        &mut self,
        parent_group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_group_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.state.clone().update(cx, |state, cx| {
            state.open_overlay(Overlay::AddGroup { parent_group_id }, cx)
        });
        self.new_group_name_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    /// Snapshot the group-form input and dispatch to the right
    /// `AppState` mutation based on the active overlay variant. Toasts
    /// on success/failure and closes the overlay on success.
    pub fn submit_group_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_group_name_input.read(cx).value().to_string();
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            window.push_notification("Group name is required.", cx);
            return;
        }
        let overlay = self.state.read(cx).overlay().clone();
        let state = self.state.clone();
        match overlay {
            Overlay::AddGroup { parent_group_id } => {
                let result = state.update(cx, |state, cx| {
                    state.create_group(&parent_group_id, &trimmed, cx)
                });
                match result {
                    Ok(_) => {
                        self.state
                            .clone()
                            .update(cx, |state, cx| state.close_overlay(cx));
                        window.push_notification("Group created.", cx);
                    }
                    Err(e) => {
                        window.push_notification(format!("Could not create group: {e}"), cx);
                    }
                }
            }
            Overlay::RenameGroup { group_id } => {
                if !self.may_rename_folder(&group_id, &trimmed, window, cx) {
                    return;
                }
                let result =
                    state.update(cx, |state, cx| state.rename_group(&group_id, &trimmed, cx));
                match result {
                    Ok(()) => {
                        self.state
                            .clone()
                            .update(cx, |state, cx| state.close_overlay(cx));
                        window.push_notification("Group renamed.", cx);
                    }
                    Err(e) => {
                        window.push_notification(format!("Could not rename group: {e}"), cx);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn on_new_group_name_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. }) && !key_repeat::is_a_repeat() {
            self.submit_group_form(window, cx);
        }
    }

    /// Move the currently-selected entry to the Recycle Bin. No confirmation
    /// (it's recoverable from Trash). Toasts on success/failure.
    /// An error the user has to read. Every `push_notification` in the app
    /// used the default builder, which auto-hides after a few seconds, so
    /// "Could not save entry" could disappear before the user looked up.
    /// Successes still auto-hide; a failure waits to be dismissed.
    pub(crate) fn notify_error(
        window: &mut Window,
        message: impl Into<SharedString>,
        cx: &mut gpui::App,
    ) {
        #[cfg(test)]
        let message = characterization_tests::record_error_notice(message.into());
        window.push_notification(
            gpui_component::notification::Notification::error(message).autohide(false),
            cx,
        );
    }

    /// Run a vault mutation and tell the user what happened, win or lose.
    /// Every mutation goes through here: the drag-and-drop and star paths
    /// used to discard their `Result`, so a failed drop looked exactly like
    /// a successful one.
    pub(crate) fn run_mutation<F>(
        &mut self,
        success: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        mutate: F,
    ) where
        F: FnOnce(&mut AppState, &mut Context<AppState>) -> Result<(), MutationError>,
    {
        match self.state.clone().update(cx, mutate) {
            Ok(()) => window.push_notification(success.into(), cx),
            Err(error) => Self::notify_error(window, errors::mutation_message(&error), cx),
        }
    }

    pub fn delete_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry_id(cx) else {
            window.push_notification("Select an entry to delete first.", cx);
            return;
        };
        self.run_mutation("Moved to Trash.", window, cx, |state, cx| {
            state.delete_entry(&id, cx)
        });
    }

    pub fn duplicate_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry_id(cx) else {
            window.push_notification("Select an entry to duplicate first.", cx);
            return;
        };
        if self.selected_entry_in_trash(cx) {
            window.push_notification("Restore the entry before duplicating it.", cx);
            return;
        }
        self.run_mutation("Entry duplicated.", window, cx, |state, cx| {
            state.duplicate_entry(&id, cx).map(|_| ())
        });
    }

    pub fn restore_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry_id(cx) else {
            return;
        };
        self.run_mutation("Entry restored.", window, cx, |state, cx| {
            state.restore_entry(&id, cx)
        });
    }

    /// Flip the favourite marker. The star icon is its own success feedback,
    /// so this reports only failures.
    pub(crate) fn toggle_starred(
        &mut self,
        entry_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self
            .state
            .clone()
            .update(cx, |state, cx| state.toggle_starred(entry_id, cx))
        {
            Self::notify_error(window, errors::mutation_message(&error), cx);
        }
    }

    /// Lift a deleted group back out of the Trash. Dispatched from the
    /// "Deleted groups" rows, which are the only place a trashed group shows.
    pub(crate) fn restore_group(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_mutation("Group restored.", window, cx, |state, cx| {
            state.restore_group(group_id, cx)
        });
    }

    /// Permanently delete an entry (id passed in so the call site can match
    /// against the pending-confirm state precisely). Clears the pending flag
    /// on completion regardless of outcome.
    pub fn confirm_perma_delete(
        &mut self,
        entry_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_perma_delete = None;
        self.run_mutation("Entry permanently deleted.", window, cx, |state, cx| {
            state.delete_entry_permanent(&entry_id, cx)
        });
        cx.notify();
    }

    /// Whether the entry the commands act on is in the Trash. Duplicating
    /// and moving refuse it; it has to be restored first.
    fn selected_entry_in_trash(&self, cx: &gpui::App) -> bool {
        self.state
            .read(cx)
            .vault_browser()
            .and_then(|browser| browser.selected_entry)
            .is_some_and(|entry| entry.in_recycle_bin)
    }

    pub(super) fn selected_entry_id(&self, cx: &gpui::App) -> Option<String> {
        #[cfg(test)]
        command_tests::note_the_entry_was_asked_for();
        self.state
            .read(cx)
            .vault_browser()
            .and_then(|b| b.selected_entry_id)
    }

    /// Resolve the currently-selected entry, prefill the form with its values
    /// (incl. the live decrypted password from `VaultDocument`), and switch
    /// the overlay into Edit mode. Called from both the `cmd-e` action and
    /// the Edit button on the detail panel.
    pub fn begin_edit_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = {
            let state = self.state.read(cx);
            let entry = state.vault_browser().and_then(|b| b.selected_entry);
            match (entry, state.vault_status()) {
                (Some(entry), crate::app::VaultStatus::Open { document, .. }) => {
                    document.open_entry(&entry.id)
                }
                _ => None,
            }
        };
        let Some(opened) = opened else {
            window.push_notification("Select an entry to edit first.", cx);
            return;
        };
        if opened.is_too_much_to_edit() {
            window.push_notification(tr!("editor.too_much"), cx);
            return;
        }

        let entry_id = opened.entry_id().to_string();
        self.begin_entry_edit(opened, window, cx);
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::EditEntry { entry_id }, cx);
        });
        self.new_entry_title_input
            .update(cx, |input, cx| input.focus(window, cx));
    }
}
