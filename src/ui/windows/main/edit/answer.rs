//! The way in for the verbs of the bar and of what the lines under it ask.
//!
//! The bar changes under the pointer: "Discard" comes up where "Cancel" was,
//! and three other verbs do when a save fails. The second half of a double
//! click, or a key that was on its way, was meant for what stood there before.
//! So none of the verbs does anything by itself. Each is an [`Answer`], and
//! [`MainView::answer`] takes it if the press began once what it answers had
//! stood on the screen for a moment (`on_screen.rs`).

use std::mem::Discriminant;
use std::time::Instant;

use gpui::{App, ClickEvent, Context, Window};

use super::{Editor, MainView};
use crate::app::{AppState, EditorState};
use crate::keepass::{Deleted, EntryField};

/// What somebody says with a verb, or with its key.
#[derive(Clone)]
pub(in crate::ui::windows::main) enum Answer {
    /// "Cancel".
    Leave,
    Save,
    /// "Keep editing".
    Keep,
    Discard,
    /// "Close", after a save that failed.
    Close,
    /// Takes the value from elsewhere.
    TakeOther(EntryField),
}

/// What the verbs are about at the moment.
#[derive(Clone, PartialEq)]
pub(super) struct Asked {
    /// Whether to save before leaving.
    first: bool,
    /// The verb is "Close", as it is during a save, and not "Cancel".
    closes: bool,
    failed: bool,
    /// The way out of that failure is somewhere else. FerrisPass can find out
    /// a while after it has said that the save failed, and with another word on
    /// its button the verbs beside it move.
    leads_on: bool,
    /// A sync took what was saved out of the vault, and the next save writes
    /// it over what is there now.
    replaced: bool,
    deleted: Option<Discriminant<Deleted>>,
    fields: Vec<EntryField>,
    /// How many times the vault has asked, or had something to say about a
    /// save. It can ask about the same field again, with another value, and a
    /// second save can fail for another reason.
    times: usize,
}

impl Asked {
    /// Whether the keys mean something else than they do with nothing asked.
    fn is_a_question(&self) -> bool {
        let of_the_vault = self.failed || self.replaced || self.deleted.is_some();
        self.first || of_the_vault || !self.fields.is_empty()
    }
}

impl Editor {
    /// Whether leaving takes nothing back: all there is has been saved, and is
    /// on its way to the file.
    pub(super) fn closes(&self, state: &AppState) -> bool {
        self.is_on_its_way() && !self.would_lose(state)
    }

    pub(super) fn asked(&self, state: &AppState) -> Asked {
        Asked {
            first: self.asks.is_some(),
            closes: self.closes(state),
            failed: self.trouble().is_some(),
            leads_on: self.trouble().is_some_and(|it| self.has_a_way_out(it)),
            replaced: matches!(self.state, EditorState::Replaced { .. }),
            deleted: self.deleted.as_ref().map(std::mem::discriminant),
            fields: self.questions.iter().map(|it| it.field.clone()).collect(),
            times: self.times_asked,
        }
    }
}

impl MainView {
    /// Does what a verb says, or its key, which is the one without a `click`.
    pub(in crate::ui::windows::main) fn answer(
        &mut self,
        answer: Answer,
        click: Option<&ClickEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_an_answer(click, cx) {
            return;
        }
        let rests = click.is_some() || matches!(answer, Answer::Discard);
        match answer {
            Answer::Leave | Answer::Close => self.leave_editor(window, cx),
            Answer::Save => self.save_entry(window, cx),
            Answer::Keep => self.keep_editing(window, cx),
            Answer::Discard => self.discard_changes(window, cx),
            Answer::TakeOther(field) => self.take_the_other(&field, window, cx),
        }
        // Its key a second time is "Move to Trash" on the page.
        if rests && self.editor.is_none() {
            self.let_the_page_rest();
        }
    }

    /// A menu beside the form went by itself. The press that was on its way to
    /// it is none for the bar.
    pub(in crate::ui::windows::main) fn the_bar_waits(&mut self, now: Instant) {
        if let Some(editor) = &mut self.editor {
            editor.bar_shown.waits_again(now);
        }
    }

    fn is_an_answer(&self, click: Option<&ClickEvent>, cx: &App) -> bool {
        // A key can come before the frame that shows what lies over the bar.
        if !self.sees_the_vault(cx) {
            return false;
        }
        let Some(editor) = &self.editor else {
            return false;
        };
        let asked = editor.asked(self.state.read(cx));
        let at = match click {
            // Both halves of a double click are meant for what was there at
            // the first, however slow somebody has set theirs.
            Some(click) if click.click_count() > 1 => return false,
            Some(click) => self.began(click, cx).at,
            // Nothing comes up under a key.
            None if !asked.is_a_question() => return true,
            None => cx.background_executor().now(),
        };
        editor.bar_shown.is_meant(Some(&asked), at)
    }
}
