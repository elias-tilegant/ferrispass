//! The vault in its new shape inside the old window.
//!
//! While the switch for it is on (`ui::windows::main`), the shell draws
//! [`MainView`] in the place of the old list and entry. Everything else is
//! still drawn by the old screens. Dialogs, the editor among them, lie over
//! the view. Settings, a conflict and the lock screen take its place. They
//! know nothing of a window without a title bar, so they stand below a strip
//! that is as high as one.

use std::rc::Rc;

use gpui::{AnyElement, prelude::FluentBuilder as _};
use gpui_component::FocusTrapElement as _;

use super::*;
use crate::app::VaultStatus;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::typography::u;
use crate::ui::windows::main::{Host, MainView, STRIP, moves_the_window};

/// Whether an old screen stands in the place of the vault. Everything else
/// lies over it. Each has its name here, so that a new one does not compile
/// until somebody says which it is: a screen nobody draws is a question
/// nobody sees.
fn takes_its_place(overlay: &Overlay) -> bool {
    match overlay {
        Overlay::Settings
        | Overlay::Connect
        | Overlay::Conflict
        | Overlay::FileConflict
        | Overlay::News(_) => true,
        Overlay::None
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
        let (locks, starts) = (cx.weak_entity(), cx.weak_entity());
        let (advises, shell) = (cx.weak_entity(), cx.weak_entity());
        let state = self.state.clone();
        let host = Host {
            lock: Rc::new(move |click, window, cx| {
                let _ = locks.update(cx, |shell, cx| shell.click_lock_vault(click, window, cx));
            }),
            open_vault: Rc::new(move |path, _, cx| {
                state.update(cx, |state, cx| state.request_password(path, cx));
            }),
            new_entry: Rc::new(move |title, folder, window, cx| {
                let _ = starts.update(cx, |shell, cx| {
                    shell.begin_entry(title, folder, window, cx);
                });
            }),
            save_advice: Rc::new(move |window, cx| {
                let _ = advises.update(cx, |shell, cx| shell.show_save_advice(window, cx));
            }),
            focus: self.focus_handle.clone(),
            veiled: Rc::new(move |cx| {
                let shell = shell.upgrade();
                shell.is_some_and(|shell| shell.read(cx).lock_screen_fades())
            }),
        };
        let state = self.state.clone();
        state.update(cx, |state, cx| {
            // The dialog of the old window opens by itself after an update. In
            // this one a line in the sidebar says it.
            if matches!(state.overlay(), Overlay::WhatsNew { .. }) {
                state.close_overlay(cx);
            }
        });
        let view = cx.new(|cx| MainView::new(state, host, window, cx));
        self.main_view = Some(view.clone());
        self.vault_switcher
            .update(cx, |switcher, _| switcher.offer_new_vaults());
        cx.notify();
        view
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

    /// Opens the editor for a new entry, as Cmd+N does, with a title in it
    /// and in the folder the new view shows.
    fn begin_entry(
        &mut self,
        title: SharedString,
        folder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_action_new_entry(&NewEntry, window, cx);
        if !matches!(self.state.read(cx).overlay(), Overlay::AddEntry) {
            return;
        }
        if !title.is_empty() {
            self.new_entry_title_input
                .update(cx, |input, cx| input.set_value(title, window, cx));
        }
        // Without a folder of its own the editor would take the one the old
        // selection is on, which nobody sees.
        self.new_entry_target_group_id = folder.or_else(|| {
            let browser = self.state.read(cx).vault_browser()?;
            Some(browser.snapshot.root.id.clone())
        });
        cx.notify();
    }
}
