//! While somebody types a secret here, other programs don't see the keys.
//!
//! That goes for the password of a file, as on the lock screen of the main
//! window, and for what a new vault is made with: the five words, an own
//! password and its repeat. It is the same for all of them on purpose. What
//! cannot be typed while macOS keeps the keys from other programs could not be
//! typed on the lock screen either, and whoever made up such a password would
//! have locked themselves out.
//!
//! The protection is one for the whole Mac. So it is there only while the caret
//! is in such a field and the window in front, and it is over with the page,
//! with a lock and with the window.

use gpui::{Context, Div, Window};

use super::{Page, StartView, below};
use crate::app::start::flow::Step;
use crate::platform::secure_input::{self, HoldError, SecureInputGuard};
use crate::tr;
use crate::ui::ds::components::start::Hint;

/// What a page keeps about it. The next page and a lock begin anew: after a
/// lock an old guard protects nothing any more.
#[derive(Default)]
pub(super) struct SecretKeys {
    guard: Option<SecureInputGuard>,
    /// macOS does not let us hold it, and the page says so.
    pub refused: bool,
}

impl SecretKeys {
    /// Another app came to the front, and may have a password field of its
    /// own.
    pub fn let_go(&mut self) {
        self.guard = None;
    }
}

impl StartView {
    /// The caret is in a field for a secret, and somebody sees that field. A
    /// file that is held over the window covers it.
    pub(super) fn types_a_secret(&self, window: &Window, cx: &gpui::App) -> bool {
        let is_in = |field| Self::is_focused(field, window, cx);
        match self.page {
            _ if self.held.is_some() => false,
            Page::Step(Step::Own) => is_in(&self.own),
            Page::Step(Step::Confirm) => is_in(&self.again) || self.slots.focused(window).is_some(),
            Page::Step(Step::Unlock) => {
                self.asks_for_password(window, cx) && is_in(&self.lock.password)
            }
            _ => false,
        }
    }

    pub(super) fn secure_input_follows(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !(window.is_window_active() && self.types_a_secret(window, cx)) {
            self.keys.let_go();
        } else if self.keys.guard.is_none() {
            let held = secure_input::hold(cx);
            let refused = !matches!(held, Ok(_) | Err(HoldError::Unsupported));
            if std::mem::replace(&mut self.keys.refused, refused) != refused {
                cx.notify();
            }
            self.keys.guard = held.ok();
        }
    }

    /// Under the fields of a new vault, where macOS refused.
    pub(super) fn others_may_listen(&self) -> Option<Div> {
        self.keys.refused.then(|| {
            let words = tr!("lock.secure_input_refused");
            below(14., Hint::attention("start-secure", words))
        })
    }
}
