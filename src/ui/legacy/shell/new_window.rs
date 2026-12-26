//! The vault in its new shape inside the old window.
//!
//! While the switch for it is on (`ui::windows::main`), the shell draws
//! [`MainView`] in the place of the old list and entry. Everything else is
//! still drawn by the shell. Dialogs lie over the view, and the editor of an
//! entry is the view's own. A conflict and the lock screen take its place. They
//! know nothing of a window without a title bar, so they stand below a strip
//! that is as high as one.

use std::rc::Rc;

use gpui::{AnyElement, PathPromptOptions};
use gpui_component::FocusTrapElement as _;

use super::*;
use crate::app::VaultStatus;
use crate::app::services::first_start;
use crate::ui::ds::typography::u;
use crate::ui::windows::main::{Host, MainView, STRIP, moves_the_window};

/// Whether an old screen stands in the place of the vault. Everything else
/// lies over it, but for connecting, which has a window of its own. Each has
/// its name here, so that a new one does not compile until somebody says which
/// it is: a screen nobody draws is a question nobody sees.
fn takes_its_place(overlay: &Overlay) -> bool {
    match overlay {
        Overlay::Settings | Overlay::News(_) => true,
        Overlay::None
        | Overlay::Conflict
        | Overlay::FileConflict
        | Overlay::Connect
        | Overlay::AddEntry
        | Overlay::EditEntry { .. }
        | Overlay::AddGroup { .. }
        | Overlay::RenameGroup { .. }
        | Overlay::NotSaved
        | Overlay::VaultSwitcher
        | Overlay::AddVault
        | Overlay::WhatsNew { .. }
        | Overlay::About => false,
    }
}

impl AppShell {
    /// Shows vaults in the new shape from now on, in the view it returns.
    pub(crate) fn use_new_main_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<MainView> {
        let (locks, advises, shell) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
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
            save_advice: Rc::new(move |window, cx| {
                let _ = advises.update(cx, |shell, cx| shell.show_save_advice(window, cx));
            }),
            focus: self.focus_handle.clone(),
            notices: self.notices.clone(),
            veiled: Rc::new(move |cx| {
                let shell = shell.upgrade();
                shell.is_some_and(|shell| shell.read(cx).lock_screen_fades())
            }),
        };
        let state = self.state.clone();
        let view = cx.new(|cx| MainView::new(state, host, window, cx));
        self.main_view = Some(view.clone());
        self.leave_an_old_dialog(window, cx);
        let form = view.downgrade();
        let unsaved = move |cx: &App| form.upgrade()?.read(cx).unsaved_entry(cx);
        self.state.update(cx, |state, _| {
            state.ask_in_the_window();
            state.ask_for_an_unsaved_form(unsaved);
        });
        self.vault_switcher
            .update(cx, |switcher, _| switcher.offer_new_vaults());
        cx.notify();
        view
    }

    /// Whatever asks for a dialog of the old window, nobody sees it in this
    /// one, which has another place for it. What is new in a version is a line
    /// in the sidebar, and that dialog would even open by itself after an
    /// update.
    pub(super) fn leave_an_old_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_the_new_window() {
            return;
        }
        let state = self.state.read(cx);
        let is_connecting = state.connect_flow().is_some();
        match state.overlay() {
            Overlay::AddVault => self.open_vault_switcher(window, cx),
            // The pages of the first start wait for a file from iCloud Drive
            // with it, and say so. They close it as well.
            Overlay::Connect if is_connecting && first_start::running(cx).is_some() => {}
            Overlay::Settings
            | Overlay::Connect
            | Overlay::AddEntry
            | Overlay::EditEntry { .. }
            | Overlay::AddGroup { .. }
            | Overlay::RenameGroup { .. }
            | Overlay::WhatsNew { .. }
            | Overlay::About
            | Overlay::Conflict
            | Overlay::FileConflict => {
                self.state.update(cx, |state, cx| state.close_overlay(cx));
            }
            Overlay::None | Overlay::NotSaved | Overlay::VaultSwitcher | Overlay::News(_) => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn main_view_for_test(&self) -> Option<Entity<MainView>> {
        self.main_view.clone()
    }

    /// The view the window shows its vault in, also while a dialog lies over
    /// it that shows it at its sides. `None` while another screen stands in
    /// its place.
    pub(super) fn drawn_main_view(&self, window: &Window, cx: &App) -> Option<Entity<MainView>> {
        let view = self.main_view.as_ref()?;
        let state = self.state.read(cx);
        let open = matches!(state.vault_status(), VaultStatus::Open { .. });
        let there = open && !takes_its_place(state.overlay());
        (there && self.lock_screen(window, cx).is_none()).then(|| view.clone())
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
        let lies_over = match self.has_the_new_window() {
            true => overlay.lies_over_the_new_window(),
            false => overlay.is_active(),
        };
        lies_over.then_some(overlay)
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
        // Once the view has heard that nothing lies over it any more. Before
        // that it takes no command.
        cx.defer_in(window, move |_, window, cx| {
            view.update(cx, |view, cx| {
                view.begin_new_entry(with_a_password, window, cx);
            });
        });
        true
    }

    /// Whether the editor of the new view has something to lose. It asks in
    /// its bar then, and does `then` once it has an answer.
    pub(crate) fn unsaved_entry_holds_back(
        &mut self,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.main_view.clone();
        view.is_some_and(|view| view.update(cx, |view, cx| view.holds_back(then, cx)))
    }

    /// Whether something was typed into either editor that is not saved.
    pub(super) fn has_an_unsaved_entry(&self, cx: &App) -> bool {
        let view = self.main_view.as_ref();
        self.entry_form_is_dirty(cx) || view.is_some_and(|view| view.read(cx).has_unsaved_entry(cx))
    }

    /// The gate in front of what takes the vault from the screen, with either
    /// editor. The one of the new view stays open under the settings and the
    /// other dialogs, so only these ask it.
    pub(crate) fn draft_keeps_the_vault(
        &mut self,
        then: impl FnOnce(&mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        self.entry_draft_blocks_close(cx) || self.unsaved_entry_holds_back(then, cx)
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
