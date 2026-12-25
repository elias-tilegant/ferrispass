//! The page about a version, wherever the window can show it: in the view of
//! an open vault, or else alone in the window, over the lock screen or the
//! first screen. Only the window in its new shape has it.
//!
//! Nothing that somebody has typed or begun goes for it. A dialog that only
//! offers something makes room; one that holds something stays, and the window
//! says that it has to be closed first.

use std::rc::Rc;

use gpui::{AnyElement, App, px};

use super::*;
use crate::app::VaultStatus;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::EntryShape;
use crate::ui::windows::main::moves_the_window;
use crate::ui::windows::news::Host;

/// Whether something would be lost with the dialog, or is decided in it.
pub(super) fn holds_something(overlay: &Overlay) -> bool {
    match overlay {
        Overlay::Settings
        | Overlay::AddGroup { .. }
        | Overlay::RenameGroup { .. }
        | Overlay::NotSaved
        | Overlay::Connect
        | Overlay::Conflict
        | Overlay::FileConflict => true,
        // The editor is asked for itself.
        Overlay::AddEntry | Overlay::EditEntry { .. } => false,
        Overlay::None
        | Overlay::VaultSwitcher
        | Overlay::AddVault
        | Overlay::WhatsNew { .. }
        | Overlay::News(_)
        | Overlay::About => false,
    }
}

impl AppShell {
    /// Shows the page about a version. While a lock waits for a save, what
    /// stands there is about that, and the state opens nothing over it.
    pub(super) fn show_news(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let is_open = matches!(state.vault_status(), VaultStatus::Open { .. });
        // A lock takes a draft with it.
        let writes = is_open && self.entry_form_is_dirty(cx);
        if writes || holds_something(state.overlay()) {
            self.tell(tr!("news.close_this_first"), window, cx);
            return;
        }
        let Some(view) = self.main_view.clone().filter(|_| is_open) else {
            let page = Overlay::News(about);
            return self
                .state
                .update(cx, |state, cx| state.open_overlay(page, cx));
        };
        self.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        // The view hears a moment later that the dialog is gone.
        window.defer(cx, move |window, cx| {
            view.update(cx, |view, cx| view.open_news(about, window, cx));
        });
    }

    /// Something in the app changed: somebody may have asked for the page
    /// elsewhere, a vault is open that it goes into, or it was closed.
    pub(super) fn news_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.state.update(cx, |state, _| state.take_asked_news());
        if let Some(about) = asked.filter(|_| self.main_view.is_some()) {
            self.show_news(about, window, cx);
        }
        let state = self.state.read(cx);
        let Overlay::News(about) = state.overlay().clone() else {
            if let Some((_, pane)) = self.news_alone.take() {
                pane.update(cx, |pane, cx| pane.left(cx));
            }
            return;
        };
        if matches!(state.vault_status(), VaultStatus::Open { .. }) {
            return self.show_news(about, window, cx);
        }
        if matches!(&self.news_alone, Some((asked, _)) if *asked == about) {
            return;
        }
        let state = self.state.clone();
        let back = move |cx: &mut App| {
            state.update(cx, |state, cx| {
                if matches!(state.overlay(), Overlay::News(_)) {
                    state.close_overlay(cx);
                }
            });
        };
        let host = Host {
            alone: true,
            shape: Rc::new(|window, cx| {
                let width = window.viewport_size().width;
                Some(EntryShape::in_the_middle(width, px(cx.ds().text_size)))
            }),
            // The page itself is what lies over the lock screen.
            covered: Rc::new(|_| false),
            // Nothing leads to "Security" from here: it is in a vault.
            security: Rc::new(|_, _| {}),
            back: Rc::new(move |_, cx| back(cx)),
        };
        let pane = NewsPane::new(self.state.clone(), about.clone(), host, window, cx);
        let Some(pane) = pane else {
            // Withdrawn since somebody asked. The page that is there stays.
            let stays = self.news_alone.as_ref().map(|(about, _)| about.clone());
            self.state.update(cx, |state, cx| match stays {
                Some(about) => state.open_overlay(Overlay::News(about), cx),
                None => {
                    state.close_overlay(cx);
                }
            });
            return;
        };
        window.focus(&pane.read(cx).title(), cx);
        // The other page, with what it was about.
        if let Some((_, other)) = self.news_alone.replace((about, pane)) {
            other.update(cx, |pane, cx| pane.left(cx));
        }
    }

    /// The page alone in the window, up to its edges.
    pub(super) fn news_on_the_window(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (_, pane) = self.news_alone.clone()?;
        let strip = moves_the_window("news-strip", window, cx);
        Some(
            div()
                .relative()
                .size_full()
                .child(strip.absolute().top_0().left_0())
                .child(pane)
                .into_any_element(),
        )
    }
}
