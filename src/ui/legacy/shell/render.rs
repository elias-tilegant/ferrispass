//! Rendering: the body for the current state, the modal overlays, and the
//! clipboard pill.

use super::*;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::windows::input;
use crate::ui::windows::main::LeftOut;

impl AppShell {
    fn render_body(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let screen = self.render_screen(window, cx);
        self.below_the_strip(screen, window, cx)
    }

    fn render_screen(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let vault_status = self.state.read(cx).vault_status();
        let overlay = self.state.read(cx).overlay();

        // Settings is a global overlay - accessible regardless of
        // whether a vault is open (matches the Mac ⌘, convention of
        // Preferences always being reachable).
        if matches!(overlay, Overlay::Settings) {
            return crate::ui::screens::settings::render(self, cx);
        }
        if matches!(overlay, Overlay::Connect) && !self.has_the_new_window() {
            return crate::ui::screens::connect::render(self, cx);
        }
        if let Some(screen) = self.lock_screen(window, cx) {
            return crate::ui::screens::unlock::render(screen, self, window, cx);
        }
        if let Some(screen) = self.waiting_lock(cx) {
            return crate::ui::screens::lock_waits::render(&screen, self, window, cx);
        }
        match vault_status {
            // `show_what_was_locked` leads on from here, as soon as nothing
            // lies over the window any more.
            crate::app::VaultStatus::Empty | crate::app::VaultStatus::Error { .. }
                if self.has_the_new_window() =>
            {
                let ground = cx.ds().colors.bg_window.hsla;
                div().size_full().bg(ground).into_any_element()
            }
            crate::app::VaultStatus::Empty => crate::ui::screens::welcome::render(self, cx),
            // The two screens of the lock, above.
            crate::app::VaultStatus::AwaitingPassword { .. }
            | crate::app::VaultStatus::Opening { .. }
            | crate::app::VaultStatus::LockedPendingSave => div().into_any_element(),
            crate::app::VaultStatus::Open { .. } => match overlay {
                Overlay::Conflict => crate::ui::screens::conflict::render(self, cx),
                Overlay::FileConflict => crate::ui::screens::conflict::render_file(self, cx),
                Overlay::AddEntry | Overlay::EditEntry { .. } => {
                    // The same modal renders both Add and Edit; the variant
                    // tells the inner save handler which AppState method to call.
                    crate::ui::screens::add_entry::render(self, cx)
                }
                Overlay::AddGroup { .. } | Overlay::RenameGroup { .. } => {
                    crate::ui::screens::add_group::render(self, cx)
                }
                _ => crate::ui::screens::vault::render(self, cx),
            },
            crate::app::VaultStatus::Error { .. } => crate::ui::screens::vault::render(self, cx),
        }
    }
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    /// What lies over the vault.
    fn render_modal_overlay(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let overlay = self.state.read(cx).overlay();
        if matches!(overlay, Overlay::VaultSwitcher) {
            return Some(self.vault_switcher.clone().into_any_element());
        }
        if matches!(overlay, Overlay::AddVault) {
            return Some(crate::ui::screens::add_vault::render(cx));
        }
        if matches!(overlay, Overlay::WhatsNew { .. }) {
            return Some(crate::ui::screens::whats_new::render(self, cx));
        }
        if matches!(overlay, Overlay::NotSaved) {
            return crate::ui::screens::not_saved::render(self, cx);
        }
        if matches!(overlay, Overlay::About) {
            return Some(crate::ui::screens::about::render(self, cx));
        }
        None
    }

    /// Tiny pill in the bottom-right corner that counts down the
    /// remaining seconds until the clipboard auto-clear fires. `None`
    /// when no clear is pending or the deadline has lapsed (the clipboard
    /// service drops the deadline when it clears).
    fn render_clipboard_pill(deadline: Option<Instant>) -> Option<impl gpui::IntoElement> {
        let deadline = deadline?;
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let secs = remaining.as_secs();
        if secs == 0 {
            return None;
        }
        #[cfg(test)]
        crate::ui::screens::drawn::note("clipboard_pill");
        Some(
            div().absolute().bottom_4().right_4().child(
                gpui::div()
                    .h(px(28.))
                    .px(px(12.))
                    .rounded(px(14.))
                    .bg(crate::ui::palette::panel())
                    .border_1()
                    .border_color(crate::ui::palette::border_strong())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(crate::ui::palette::text_muted())
                    .flex()
                    .items_center()
                    .child(format!("Clipboard clears in {secs} s")),
            ),
        )
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let new_view = self.drawn_main_view(window, cx);
        let in_new_view = new_view.is_some();
        let held = self.file_in_the_air(window, cx);
        let over_the_lock_screen = (held.as_ref().filter(|_| !in_new_view))
            .map(|held| Self::over_the_lock_screen(held, cx));
        let body = match new_view {
            Some(view) => {
                view.update(cx, |view, _| view.is_under(held));
                view.into_any_element()
            }
            None => match self.news_on_the_window(window, cx) {
                Some(page) => page,
                None => AppShell::render_body(self, window, cx),
            },
        };
        // Over the vault, which is drawn and takes clicks and keys below it.
        let leaving = self.leaving.as_ref().map(|leaving| {
            crate::ui::screens::unlock::leaving(
                &leaving.wake_up,
                &leaving.vault,
                leaving.gone,
                self,
                window,
                cx,
            )
        });
        // In the new window whoever copies says it: the view, or quick access.
        let clipboard_deadline = ClipboardService::handle(cx).read(cx).deadline();
        let clipboard_pill =
            Self::render_clipboard_pill(clipboard_deadline.filter(|_| !self.has_the_new_window()));
        let mut modal_overlay = self.render_modal_overlay(cx);
        if in_new_view {
            modal_overlay = modal_overlay.map(|dialog| self.over_the_view(dialog));
        }

        let hears_presses = (self.has_the_new_window())
            .then(|| crate::ui::windows::main::Notices::hears_presses(&self.notices));
        // The commands of the new view come first, on the same element.
        let (root, left_out) = match self.shown_main_view(window, cx) {
            Some(view) => crate::ui::windows::main::commands(div(), &view, window, cx),
            None => (div().key_context(APP_CONTEXT), LeftOut::default()),
        };
        Self::with_held_files(Self::with_commands(root, left_out, cx), cx)
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_modifiers_changed(cx.listener(|shell, _, window, cx| {
                shell.note_modifiers(window, cx);
            }))
            .child(input::pointer_activity())
            .children(hears_presses)
            .child(Self::note_files_leaving(cx.entity()))
            .child(body)
            .children(leaving)
            .children(over_the_lock_screen)
            .children(modal_overlay)
            .children(clipboard_pill)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
    use gpui_component::Root;

    use super::*;
    use crate::ui::ds::{self, motion};

    /// The handlers that count input for the auto-lock also note its kind:
    /// a key press is keyboard input, a click pointer input, whatever came
    /// before.
    #[gpui::test]
    fn the_root_handlers_note_the_input_kind(cx: &mut TestAppContext) {
        // The window reports its appearance once it opens, which applies the
        // theme and with it the mode of the old screens' colors.
        let _lock = ds::tests::lock_mode();
        cx.update(gpui_component::init);
        let state = cx.new(|_| AppState::default());
        let window = cx.add_window(|window, cx| {
            let shell = cx.new(|cx| AppShell::new(state.clone(), window, cx));
            Root::new(shell, window, cx)
        });
        cx.run_until_parked();
        assert_eq!(cx.read(motion::last_input), motion::Input::System);

        cx.simulate_keystrokes(window.into(), "x");
        cx.run_until_parked();
        assert_eq!(cx.read(motion::last_input), motion::Input::Keyboard);

        let mut in_window = VisualTestContext::from_window(window.into(), cx);
        let at = point(px(40.), px(40.));
        in_window.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        in_window.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        assert_eq!(cx.read(motion::last_input), motion::Input::Pointer);

        cx.simulate_keystrokes(window.into(), "cmd-f");
        cx.run_until_parked();
        assert_eq!(cx.read(motion::last_input), motion::Input::Keyboard);
    }
}
