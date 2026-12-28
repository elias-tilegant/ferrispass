//! Cancelling an unlock, and what the main window clears after a lock.

use super::*;

impl AppShell {
    pub fn cancel_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlock_form_paused(cx) {
            return;
        }
        if self.state.read(cx).pending_unlock_path().is_none() {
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
        // to lock either. The window stays and shows the way on.
        if !self.state.read(cx).changes_wait_behind_the_lock() {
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
        self.loses_at_a_lock(cx)
    }

    /// Whether a lock that asks nobody would throw away what somebody typed
    /// into an entry.
    pub(crate) fn loses_at_a_lock(&self, cx: &App) -> bool {
        self.main_view.read(cx).loses_at_a_lock(cx)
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
        self.clear_unlock_form(window, cx);
        self.show_what_was_locked(cx);
        self.ride_the_lid_down(event.reason, cx);
        // An idle or screen lock doesn't wait for an answer, so the user is
        // told, rather than finding an empty editor and guessing. The idle
        // time is a setting, so there is something to do about that one.
        if event.lost_draft {
            let says = match event.reason {
                LockReason::Idle => {
                    let page = crate::tr!("app_settings.page.locking");
                    crate::tr!("notice.lost_draft_idle", page = page)
                }
                _ => crate::tr!("notice.lost_draft"),
            };
            self.state.update(cx, |state, cx| {
                state.leave_pending_notice(says);
                cx.notify();
            });
        }
    }

    /// Covers every secret this window shows, for the picture the Dock keeps
    /// of it. They are all still there, and their eyes show them again.
    pub(crate) fn cover_secrets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.main_view.update(cx, |view, cx| {
            view.cover_secrets(cx);
            view.hide_in_the_editor(cx);
        });
        (self.password_input).update(cx, |field, cx| field.set_masked(true, window, cx));
        cx.notify();
    }

    /// The window closes and the vaults stay open. Nothing secret shows when it
    /// is back, and a master password somebody has typed and not sent does not
    /// wait in a window nobody can see.
    pub(crate) fn goes_out_of_sight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cover_secrets(window, cx);
        self.clear_typed_password(window, cx);
    }
}
