//! The app's settings as the window follows them, and its lock button.

use super::*;
use crate::app::About;
use crate::tr;

impl AppShell {
    pub fn settings<'a>(&self, cx: &'a App) -> &'a AppSettings {
        self.settings.read(cx).get()
    }

    /// Makes `change` to the app's settings, which writes them in the
    /// background. The shell follows through `on_settings_event`.
    pub fn update_settings(
        &mut self,
        change: impl FnOnce(&mut AppSettings),
        cx: &mut Context<Self>,
    ) {
        self.settings
            .update(cx, |settings, cx| settings.update(change, cx));
    }

    pub(super) fn on_settings_event(
        &mut self,
        _: Entity<SettingsStore>,
        event: &SettingsEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            // Toggling auto-sync or changing its interval starts or cancels the
            // timer, and switching auto-type on or changing its shortcut
            // registers the shortcut.
            SettingsEvent::Changed { .. } => {
                self.sync_auto_sync_task(cx);
                self.sync_auto_type_listener(cx);
                // They are written once more, and this may work.
                self.state
                    .update(cx, |state, cx| state.settings_are_written_again(cx));
                cx.notify();
            }
            // A failed write used to be invisible, so a preference the UI
            // said was saved silently reverted on the next launch. The notice
            // goes to the main window, also when the quick access panel is in
            // front: it never lands in the panel.
            SettingsEvent::NotSaved { .. } => {
                self.state.update(cx, |state, cx| {
                    state.leave_notice(tr!("notice.settings_not_saved"), About::Settings);
                    cx.notify();
                });
            }
        }
    }

    pub fn click_lock_vault(&mut self, click: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Same gate as Cmd+L: locking clears the editor, and the button and
        // the shortcut are the same action.
        let lock = |cx: &mut App| lock_service::lock_all(LockReason::Click, cx);
        if self.draft_holds_up_a_lock(lock, cx) {
            return;
        }
        self.note_vault_on_screen(cx);
        self.note_lock_click(click);
        lock(cx);
    }
}
