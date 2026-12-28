//! What shows an open vault, inside the window.
//!
//! The shell draws [`MainView`], and everything beside it itself. Dialogs lie
//! over the view, and the editor of an entry is the view's own. The page about
//! a version and the lock screen take its place. They know nothing of a window
//! without a title bar, so they stand below a strip that is as high as one.

use std::rc::Rc;

use gpui::{AnyElement, PathPromptOptions};
use gpui_component::FocusTrapElement as _;

use super::*;
use crate::app::VaultStatus;
use crate::ui::ds::typography::u;
use crate::ui::windows::main::{Host, MainView, Notices, STRIP, moves_the_window};

/// Whether a screen of its own stands in the place of the vault. Everything
/// else lies over it, but for connecting, which has a window of its own. Each
/// has its name here, so that a new one does not compile until somebody says
/// which it is: a screen nobody draws is a question nobody sees.
fn takes_its_place(overlay: &Overlay) -> bool {
    match overlay {
        Overlay::News(_) => true,
        Overlay::None | Overlay::Connect | Overlay::NotSaved | Overlay::VaultSwitcher => false,
    }
}

impl AppShell {
    /// The view that shows vaults, for a shell that is just being made.
    pub(super) fn view_of_the_vaults(
        state: &Entity<AppState>,
        focus: &FocusHandle,
        notices: &Entity<Notices>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MainView> {
        let (locks, advises, shell) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let opens = state.clone();
        let host = Host {
            lock: Rc::new(move |click, window, cx| {
                let _ = locks.update(cx, |shell, cx| shell.click_lock_vault(click, window, cx));
            }),
            open_vault: Rc::new(move |path, _, cx| {
                opens.update(cx, |state, cx| state.request_password(path, cx));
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
            save_advice: Rc::new(move |window, cx| {
                let _ = advises.update(cx, |shell, cx| shell.show_save_advice(window, cx));
            }),
            focus: focus.clone(),
            notices: notices.clone(),
            veiled: Rc::new(move |cx| {
                let shell = shell.upgrade();
                shell.is_some_and(|shell| shell.read(cx).lock_screen_fades())
            }),
        };
        let shown = state.clone();
        let view = cx.new(|cx| MainView::new(shown, host, window, cx));
        let form = view.downgrade();
        let unsaved = move |cx: &App| form.upgrade()?.read(cx).unsaved_entry(cx);
        state.update(cx, |state, _| state.ask_for_an_unsaved_form(unsaved));
        view
    }

    #[cfg(test)]
    pub(crate) fn main_view_for_test(&self) -> Entity<MainView> {
        self.main_view.clone()
    }

    /// The view the window shows its vault in, also while a dialog lies over
    /// it that shows it at its sides. `None` while another screen stands in
    /// its place.
    pub(super) fn drawn_main_view(&self, window: &Window, cx: &App) -> Option<Entity<MainView>> {
        let state = self.state.read(cx);
        let open = matches!(state.vault_status(), VaultStatus::Open { .. });
        let there = open && !takes_its_place(state.overlay());
        (there && self.lock_screen(window, cx).is_none()).then(|| self.main_view.clone())
    }

    /// The same view while nothing lies over it. The commands of the window
    /// are the view's then.
    pub(super) fn shown_main_view(&self, window: &Window, cx: &App) -> Option<Entity<MainView>> {
        self.drawn_main_view(window, cx)
            .filter(|_| !self.is_covered(cx))
    }

    /// What lies over the vault or the lock screen in this window. Whatever
    /// depends on that asks here.
    pub(super) fn lies_over<'a>(&self, cx: &'a App) -> Option<&'a Overlay> {
        let overlay = self.state.read(cx).overlay();
        overlay.lies_over_the_window().then_some(overlay)
    }

    pub(super) fn is_covered(&self, cx: &App) -> bool {
        self.lies_over(cx).is_some()
    }

    /// Closes what lies over it, and nothing that is under way elsewhere.
    pub(super) fn uncover(&self, cx: &mut Context<Self>) -> bool {
        self.is_covered(cx) && self.state.update(cx, |state, cx| state.close_overlay(cx))
    }

    /// A dialog over the view. Tab stays in it: the view behind it can be
    /// seen at its sides, and what has the focus there would take the keys.
    pub(super) fn over_the_view(&self, dialog: AnyElement) -> AnyElement {
        div()
            .absolute()
            .inset_0()
            .child(dialog)
            .focus_trap("shell-dialog", &self.dialog_focus)
            .into_any_element()
    }

    /// A dialog that has no field to put the caret in, or that opened without
    /// a word to one, takes the focus from what lies under it. Runs on every
    /// change of the state, before the dialog is drawn: a field of its own
    /// that has the focus already is not in the window yet.
    pub(super) fn dialog_takes_the_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = self.lies_over(cx).map(std::mem::discriminant);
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

    /// A screen of its own in a window without a title bar.
    pub(super) fn below_the_strip(
        &self,
        screen: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                    .child(moves_the_window("shell-strip", window, cx)),
            )
            .child(div().flex_1().min_h(px(0.)).w_full().child(screen))
            .into_any_element()
    }

    /// A new entry in the view, for a command that ran while something lay over
    /// it.
    pub(super) fn new_entry_in_the_view(
        &mut self,
        with_a_password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.main_view.clone();
        self.uncover(cx);
        // Once the view has heard that nothing lies over it any more. Before
        // that it takes no command.
        cx.defer_in(window, move |_, window, cx| {
            view.update(cx, |view, cx| {
                view.begin_new_entry(with_a_password, window, cx);
            });
        });
    }

    /// Whether something was typed into the editor that is not saved.
    pub(super) fn has_an_unsaved_entry(&self, cx: &App) -> bool {
        self.main_view.read(cx).has_unsaved_entry(cx)
    }

    /// The gate in front of what takes the vault from the screen. The editor
    /// asks in its bar, and does `then` once it has an answer. It stays open
    /// under the dialogs, so only what leads away from the vault asks it.
    pub(crate) fn draft_keeps_the_vault(
        &mut self,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        (self.main_view).update(cx, |view, cx| view.holds_back(then, cx))
    }

    /// For another window that leads to another vault: what somebody was
    /// writing in this one, and nobody has to be asked about, is kept first.
    /// That is the name of a folder. `false`: the vault did not take it, and
    /// this window says why. Then it is the one to show, with its vault.
    pub(crate) fn keeps_what_is_written(cx: &mut App) -> bool {
        let main = |shell: &mut Self, _: &mut Context<Self>| {
            (shell.window_handle, shell.main_view.clone())
        };
        let Some((window, view)) = crate::app::with_shared_shell(cx, main) else {
            return true;
        };
        let kept = window.update(cx, |_, window, cx| {
            view.update(cx, |view, cx| view.keep_the_name(window, cx))
        });
        // Nothing is written in a window that is gone.
        kept.unwrap_or(true)
    }

    /// Whether nothing may lead to another vault now: while a lock waits for a
    /// save, since only that one matters and no other can be opened, and until
    /// the draft in the editor is settled. The view does `then` after that.
    pub(super) fn stays_with_this_vault(
        &mut self,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        self.the_save_comes_first(cx) || self.draft_keeps_the_vault(then, cx)
    }

    /// The same in front of a lock that somebody chose. Everybody else hears
    /// that one is wanted, also while this window asks.
    pub(super) fn draft_holds_up_a_lock(
        &mut self,
        lock: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        let waits = self.draft_keeps_the_vault(lock, cx);
        if waits {
            lock_service::lock_waits(cx);
        }
        waits
    }

    /// What `then` does in this window, for a gate that waits for an answer.
    pub(super) fn after_the_answer(
        window: &Window,
        cx: &Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl FnOnce(&mut App) + 'static {
        let (shell, window) = (cx.weak_entity(), window.window_handle());
        move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let _ = shell.update(cx, |shell, cx| then(shell, window, cx));
            });
        }
    }
}
