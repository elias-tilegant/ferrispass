//! The keyboard of the five fields for the words.
//!
//! What is typed goes straight into the first start, which keeps it in memory
//! that is wiped. The fields of the Kit would make a second copy of it, with
//! a history to undo. So the text input of macOS is answered here: letters, and
//! accents that are put together from two keys, come through
//! [`EntityInputHandler`]. An input method and dictation would too. Whether
//! macOS lets them, while the keys are kept from other programs, is the same
//! here and on the lock screen. Nothing can be pasted, since this is about
//! remembering, and nothing that is there can be read back out.

use std::ops::Range;

use gpui::{
    App, Bounds, Context, EntityInputHandler, FocusHandle, KeyDownEvent, Pixels, Point,
    UTF16Selection, Window,
};
use zeroize::Zeroizing;

use super::StartView;
use crate::app::start::recall::Typed;
use crate::keepass::master_password::WORDS;

/// The focus of the five fields, and what of a word is still being put
/// together.
pub(super) struct Slots {
    pub focus: [FocusHandle; WORDS],
    /// The accent that waits for its letter, or a word that an input method
    /// has not settled on.
    marked: Zeroizing<String>,
}

impl Slots {
    pub fn new(cx: &mut App) -> Self {
        Self {
            focus: std::array::from_fn(|_| cx.focus_handle()),
            marked: Zeroizing::default(),
        }
    }

    /// The field with the caret.
    pub fn focused(&self, window: &Window) -> Option<usize> {
        self.focus.iter().position(|focus| focus.is_focused(window))
    }

    /// What stands in field `n` before it is settled.
    pub fn waiting(&self, n: usize, at: usize) -> &str {
        if n == at { &self.marked } else { "" }
    }

    pub fn forget(&mut self) {
        self.marked = Zeroizing::default();
    }
}

impl StartView {
    /// Backspace, and with Command or Option the whole word. Everything else
    /// that is a letter comes as text.
    pub(super) fn slot_key(
        &mut self,
        key: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key.keystroke.key != "backspace" || self.slots.focused(window).is_none() {
            return false;
        }
        let held = key.keystroke.modifiers;
        self.somebody_types(cx);
        self.recall(window, cx, |recall| {
            if held.platform || held.alt {
                recall.clear_word();
            } else {
                recall.backspace();
            }
        });
        true
    }

    fn typed(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.slots.forget();
        self.somebody_types(cx);
        if self.recall(window, cx, |recall| recall.type_text(text)) == Some(Typed::Check) {
            self.check(window, cx);
        }
    }

    /// Changes what is typed, and lets the caret follow.
    pub(super) fn recall<R>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut crate::app::start::recall::Recall) -> R,
    ) -> Option<R> {
        let done = self.service.update(cx, |service, cx| {
            service.act(cx, |flow| flow.recall_mut().map(change))
        });
        self.caret_follows(window, cx);
        done
    }

    /// Puts the caret into the field that is typed into. After a wrong word
    /// that is the first wrong one.
    pub(super) fn caret_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.service.read(cx).flow().recall().at();
        if self.slots.focused(window).is_some_and(|now| now != at) {
            window.focus(&self.slots.focus[at], cx);
        }
    }
}

impl EntityInputHandler for StartView {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.slots.focused(window)?;
        let recall = self.service.read(cx).flow().recall();
        let typed = recall.word(recall.at()).encode_utf16().count();
        let end = typed + self.slots.marked.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        let waiting = self.slots.marked.encode_utf16().count();
        let recall = self.service.read(cx).flow().recall();
        let typed = recall.word(recall.at()).encode_utf16().count();
        (waiting > 0).then_some(typed..typed + waiting)
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waiting = std::mem::take(&mut self.slots.marked);
        self.typed(&waiting, window, cx);
    }

    fn paste(&mut self, _: gpui::ClipboardItem, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.typed(text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.marked = Zeroizing::new(text.to_owned());
        cx.notify();
    }

    /// Where the window of an input method comes up: under the field.
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        field: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(field)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.slots.focused(window).is_some()
    }
}
