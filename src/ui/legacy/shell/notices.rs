//! What the window says that nobody has asked it. The new window has a slip of
//! paper for that, which stays, and gives answers in place. The old one shows
//! toasts.

use gpui::px;

use super::*;
use crate::app::VaultStatus;
use crate::ui::ds::components::main_window::{GROUND_MARGIN, LiesOn};
use crate::ui::windows::main::{Laid, Notices};

impl AppShell {
    /// After every change of the state, and once when the window opens: a
    /// notice can be older than the window.
    pub(super) fn show_what_is_to_be_said(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let merged = self.state.update(cx, |state, _| state.take_merged_files());
        let merged = (merged.into_iter()).map(|vault| crate::tr!("save.merged", vault = vault));
        if self.has_the_new_window() {
            let answer = self.state.update(cx, |state, _| state.take_answer());
            for words in answer.map(SharedString::from).into_iter().chain(merged) {
                self.answer(words, window, cx);
            }
            self.notices_follow(window, cx);
            return;
        }
        while let Some(words) = self
            .state
            .update(cx, |state, _| state.take_pending_notice())
        {
            Self::notify_error(window, words, cx);
        }
        for words in merged {
            window.push_notification(words, cx);
        }
    }

    /// The answer to something that somebody has just done, in place. For the
    /// old window it is a toast that goes by itself.
    pub(crate) fn tell(
        &mut self,
        words: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_the_new_window() {
            self.answer(words.into(), window, cx);
        } else {
            window.push_notification(words.into(), cx);
        }
    }

    /// The slip follows what there is to say. If it goes while the keyboard is
    /// on it, the keyboard goes where it would be without it.
    fn notices_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = matches!(self.state.read(cx).vault_status(), VaultStatus::Open { .. });
        let on = match is_open {
            true => LiesOn::Ground,
            false => LiesOn::Paper,
        };
        let took_the_keyboard = self
            .notices
            .update(cx, |notices, cx| notices.follow(on, window, cx));
        if !took_the_keyboard {
            return;
        }
        window.focus(&self.focus_handle, cx);
        match &self.main_view {
            Some(view) if is_open => view.update(cx, |view, cx| view.take_focus(window, cx)),
            _ => self.caret_comes_back(window, cx),
        }
    }

    /// The slip at the foot of the lock screen. The old window has shown and
    /// forgotten what there was, and the screen of a lock that waits for a save
    /// says itself what is wrong.
    pub(crate) fn notice_on_the_lock_screen(&self, window: &Window, cx: &App) -> Option<Laid> {
        let wide = window.viewport_size().width - px(2. * GROUND_MARGIN);
        Notices::laid(&self.notices, LiesOn::Paper, wide, window, cx)
    }
}
