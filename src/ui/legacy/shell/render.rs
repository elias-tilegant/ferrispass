//! Rendering: the body for the current state, and the modal overlays.

use super::*;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::windows::input;
use crate::ui::windows::main::{LeftOut, Notices};

impl AppShell {
    fn render_body(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let screen = self.render_screen(window, cx);
        self.below_the_strip(screen, window, cx)
    }

    fn render_screen(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some(screen) = self.lock_screen(window, cx) {
            return crate::ui::screens::unlock::render(screen, self, window, cx);
        }
        if let Some(screen) = self.waiting_lock(cx) {
            return crate::ui::screens::lock_waits::render(&screen, self, window, cx);
        }
        // `show_what_was_locked` leads on from here, as soon as nothing lies
        // over the window any more.
        let ground = cx.ds().colors.bg_window.hsla;
        div().size_full().bg(ground).into_any_element()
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
        match self.state.read(cx).overlay() {
            Overlay::VaultSwitcher => Some(self.vault_switcher.clone().into_any_element()),
            Overlay::NotSaved => crate::ui::screens::not_saved::render(self, cx),
            _ => None,
        }
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let view = self.drawn_main_view(window, cx);
        let shows_a_vault = view.is_some();
        let held = self.file_in_the_air(window, cx);
        let over_the_lock_screen = (held.as_ref().filter(|_| !shows_a_vault))
            .map(|held| Self::over_the_lock_screen(held, cx));
        let body = match view {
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
                (&leaving.title, &leaving.vault),
                leaving.gone,
                self,
                window,
                cx,
            )
        });
        let mut modal_overlay = self.render_modal_overlay(cx);
        if shows_a_vault {
            modal_overlay = modal_overlay.map(|dialog| self.over_the_view(dialog));
        }

        // The commands of the view come first, on the same element.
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
            .child(Notices::hears_presses(&self.notices))
            .child(Self::note_files_leaving(cx.entity()))
            .child(body)
            .children(leaving)
            .children(over_the_lock_screen)
            .children(modal_overlay)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};
    use gpui_component::Root;

    use super::*;
    use crate::ui::ds::motion;

    /// The handlers that count input for the auto-lock also note its kind:
    /// a key press is keyboard input, a click pointer input, whatever came
    /// before.
    #[gpui::test]
    fn the_root_handlers_note_the_input_kind(cx: &mut TestAppContext) {
        // The window reports its appearance once it opens, which applies the
        // theme.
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
