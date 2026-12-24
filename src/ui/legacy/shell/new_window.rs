//! The vault in its new shape inside the old window.
//!
//! While the switch for it is on (`ui::windows::main`), the shell draws
//! [`MainView`] in the place of the old list and entry. Everything else is
//! still drawn by the old screens. Dialogs lie over the view, and the editor
//! of an entry is the view's own. Settings, a conflict and the lock screen
//! take its place. They know nothing of a window without a title bar, so they
//! stand below a strip that is as high as one.

use std::rc::Rc;

use gpui::{AnyElement, PathPromptOptions, prelude::FluentBuilder as _};
use gpui_component::FocusTrapElement as _;

use super::*;
use crate::app::VaultStatus;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::typography::u;
use crate::ui::windows::main::{Host, MainView, STRIP, moves_the_window};

impl AppShell {
    /// Shows vaults in the new shape from now on, in the view it returns.
    pub(crate) fn use_new_main_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MainView> {
        let (locks, shell) = (cx.weak_entity(), cx.weak_entity());
        let state = self.state.clone();
        let host = Host {
            lock: Rc::new(move |click, window, cx| {
                let _ = locks.update(cx, |shell, cx| shell.click_lock_vault(click, window, cx));
            }),
            open_vault: Rc::new(move |path, _, cx| {
                state.update(cx, |state, cx| state.request_password(path, cx));
            }),
            choose_files: Rc::new(|_, cx| {
                let chosen = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                cx.background_spawn(async move {
                    // No answer and an error are the same here: no file.
                    let chosen = chosen.await.ok().and_then(Result::ok).flatten();
                    chosen.unwrap_or_default()
                })
            }),
            focus: self.focus_handle.clone(),
            veiled: Rc::new(move |cx| {
                let shell = shell.upgrade();
                shell.is_some_and(|shell| shell.read(cx).lock_screen_fades())
            }),
        };
        let state = self.state.clone();
        let view = cx.new(|cx| MainView::new(state, host, window, cx));
        self.main_view = Some(view.clone());
        cx.notify();
        view
    }

    /// The view the window shows its vault in, also while a dialog lies over
    /// it that shows it at its sides. `None` while another screen stands in
    /// its place.
    pub(super) fn drawn_main_view(&self, window: &Window, cx: &App) -> Option<Entity<MainView>> {
        let view = self.main_view.as_ref()?;
        let state = self.state.read(cx);
        let replaced = matches!(
            state.overlay(),
            Overlay::Settings | Overlay::Connect | Overlay::Conflict
        );
        let open = matches!(state.vault_status(), VaultStatus::Open { .. });
        (open && !replaced && self.lock_screen(window, cx).is_none()).then(|| view.clone())
    }

    /// The same view while nothing lies over it. The commands of the window
    /// are the view's then.
    pub(super) fn shown_main_view(&self, window: &Window, cx: &App) -> Option<Entity<MainView>> {
        self.drawn_main_view(window, cx)
            .filter(|_| !self.state.read(cx).overlay().is_active())
    }

    /// A dialog over the view. Tab stays in it: the view behind it can be
    /// seen at its sides, and what has the focus there would take the keys.
    /// One without a single stop of its own is one itself, or Tab would find
    /// none in it and go on behind it.
    pub(super) fn over_the_view(&self, dialog: AnyElement, cx: &App) -> AnyElement {
        let without_a_stop = matches!(
            self.state.read(cx).overlay(),
            Overlay::AddVault | Overlay::About | Overlay::WhatsNew { .. }
        );
        let focus = self.dialog_focus.clone().tab_stop(without_a_stop);
        div()
            .absolute()
            .inset_0()
            .child(dialog)
            .focus_trap("shell-dialog", &focus)
            .into_any_element()
    }

    /// A dialog that has no field to put the caret in, or that opened without
    /// a word to one, takes the focus from what lies under it. Runs on every
    /// change of the state, before the dialog is drawn: a field of its own
    /// that has the focus already is not in the window yet.
    pub(super) fn dialog_takes_the_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let overlay = self.state.read(cx).overlay();
        let dialog = overlay.is_active().then(|| std::mem::discriminant(overlay));
        if std::mem::replace(&mut self.dialog_seen, dialog) == dialog
            || dialog.is_none()
            || self.drawn_main_view(window, cx).is_none()
        {
            return;
        }
        if window.focused(cx).is_none() || self.focus_handle.contains_focused(window, cx) {
            window.focus(&self.dialog_focus, cx);
        }
    }

    /// An old screen in a window without a title bar.
    pub(super) fn below_the_strip(
        &self,
        screen: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.main_view.is_none() {
            return screen;
        }
        let in_halves = matches!(self.state.read(cx).overlay(), Overlay::Settings);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(u(STRIP))
                    .overflow_hidden()
                    // The settings have two halves in two colors. The strip
                    // above them belongs to the window and to neither. Any
                    // other screen goes on up to the edge of the window.
                    .when(in_halves, |this| this.bg(cx.ds().colors.ground_bg.hsla))
                    .child(moves_the_window("shell-strip", window, cx)),
            )
            .child(div().flex_1().min_h(px(0.)).w_full().child(screen))
            .into_any_element()
    }
    /// A new entry in the new view, for a command that ran while something lay
    /// over it. The old editor is out of reach from there.
    pub(super) fn new_entry_in_the_view(
        &mut self,
        with_a_password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.main_view.clone() else {
            return false;
        };
        self.state.update(cx, |state, cx| state.close_overlay(cx));
        view.update(cx, |view, cx| {
            view.begin_new_entry(with_a_password, window, cx);
        });
        true
    }

    /// Whether the editor of the new view has something to lose. It asks in
    /// its bar then, and does `then` once it has an answer.
    pub(crate) fn unsaved_entry_holds_back(
        &mut self,
        then: fn(&mut App),
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.main_view.clone();
        view.is_some_and(|view| view.update(cx, |view, cx| view.holds_back(then, cx)))
    }

    /// The gate in front of what takes the vault from the screen, with either
    /// editor. The one of the new view stays open under the settings and the
    /// other dialogs, so only these ask it.
    pub(super) fn draft_keeps_the_vault(
        &mut self,
        then: fn(&mut App),
        cx: &mut Context<Self>,
    ) -> bool {
        self.entry_draft_blocks_close(cx) || self.unsaved_entry_holds_back(then, cx)
    }
}
