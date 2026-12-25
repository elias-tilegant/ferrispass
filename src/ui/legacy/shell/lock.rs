//! Cancelling an unlock, what the main window clears after a lock, and the
//! search field.

use super::*;

impl AppShell {
    pub fn cancel_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlock_form_paused(cx) {
            return;
        }
        if self.state.read(cx).pending_unlock_path().is_none() {
            self.clear_search(window, cx);
            return;
        }

        self.clear_unlock_form(window, cx);
        // Esc on the unlock screen: if the user had a vault open before
        // and was just about to unlock another, snap back to the original
        // instead of hard-locking everything.
        let rehydrated = self
            .state
            .update(cx, |state, cx| state.rehydrate_most_recent_park(cx));
        if rehydrated {
            return;
        }
        // Nothing is open and nothing waits for its save, so there is nothing
        // to lock either. The new window stays and shows the way on.
        let state = self.state.read(cx);
        if self.has_the_new_window() && !state.changes_wait_behind_the_lock() {
            self.open_vault_switcher(window, cx);
            return;
        }
        self.leave_lock_screen();
        lock_service::lock_all(LockReason::UnlockCancelled, cx);
    }

    /// What the lock service has to know, and this view to remember, while
    /// the vault is still there: which one is on the screen, and whether the
    /// lock takes an unsaved entry, which is the answer. A lock that begins
    /// in this view sees to both itself.
    pub(crate) fn before_lock(&mut self, cx: &App) -> bool {
        self.note_vault_on_screen(cx);
        let view = self.main_view.as_ref();
        self.entry_form_is_dirty(cx) || view.is_some_and(|view| view.read(cx).loses_at_a_lock(cx))
    }

    /// The lock service has locked and wiped everything. This is what is left:
    /// the main window's own fields, and what it shows, which is the lock
    /// screen of the vault that was on it.
    pub(super) fn on_locked(
        &mut self,
        _: &Entity<LockService>,
        event: &Locked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.secure_input = None;
        self.hide_secrets(cx);
        self.clear_unlock_form(window, cx);
        self.clear_entry_form(window, cx);
        self.pending_perma_delete = None;
        self.pending_group_delete = None;
        self.disconnect_armed = false;
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        // If Settings was sitting on the Sync tab when the user locked,
        // bounce them back to General - the sidebar will mark Sync
        // disabled while locked, but the active-tab state should
        // already match what's allowed.
        if matches!(self.settings_tab, SettingsTab::Sync) {
            self.settings_tab = SettingsTab::General;
        }
        self.show_what_was_locked(cx);
        self.ride_the_lid_down(event.reason, cx);
        // An idle or screen lock doesn't wait for an answer, so the user is
        // told, rather than finding an empty editor and guessing.
        if event.lost_draft {
            self.state.update(cx, |state, cx| {
                state.leave_pending_notice(crate::tr!("notice.lost_draft"));
                cx.notify();
            });
        }
    }

    /// Masks a revealed password again and ends a wait for the next one-time
    /// code.
    pub(super) fn hide_secrets(&mut self, cx: &mut Context<Self>) {
        self.revealed_entry_id = None;
        self.cancel_waiting_code(cx);
    }

    /// Covers every secret this window shows, for the picture the Dock keeps
    /// of it. They are all still there, and their eyes show them again.
    pub(crate) fn cover_secrets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revealed_entry_id = None;
        if let Some(view) = &self.main_view {
            view.update(cx, |view, cx| view.cover_secrets(cx));
        }
        let own = self.new_entry_custom_fields.iter();
        let own = own.filter(|row| row.protected).map(|row| &row.value_input);
        let fields = [
            &self.password_input,
            &self.new_entry_password_input,
            &self.new_entry_otp_input,
        ];
        for field in fields.into_iter().chain(own) {
            field.update(cx, |field, cx| field.set_masked(true, window, cx));
        }
        self.entry_edit.cover_other_values();
        cx.notify();
    }

    /// Moves the focus into the vault search. Since GPUI Kit 0.7 a text field
    /// passes Cmd+F on to the shell, so this also runs from inside a field; that
    /// is intended, Cmd+F always searches. While an overlay is open the search
    /// field is hidden or behind a modal, so the focus stays where it is.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.vault_browser().is_some() && !state.overlay().is_active() {
            self.search_input
                .update(cx, |input, cx| input.focus(window, cx));
        }
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state.update(cx, |state, cx| state.clear_search(cx));
    }
}
