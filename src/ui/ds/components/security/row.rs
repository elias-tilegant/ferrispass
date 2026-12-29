//! One line of these pages: a check, a step or a vault that could not be
//! looked at.

use gpui::{App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Window};

use super::super::main_window::axis::Hairline;
use super::super::main_window::{EntryShape, QuietVerb, VerbTone};
use super::bar::ThinBar;
use super::hang::{Room, hang, number, sign, title, words};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;

/// Over and under the words, in points.
const ROOM: f32 = 14.;

/// What stands before a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowMark {
    /// The turn of a step.
    Number(usize),
    /// A check mark: it is so, and FerrisPass has seen it.
    Done,
    /// What it is about, such as the shut chest of a locked vault.
    Sign(FpIcon),
    /// The same for something that needs somebody.
    Attention(FpIcon),
}

/// A title with a sentence under it and at most one verb, under a hairline.
#[derive(IntoElement)]
pub struct MarkedRow {
    id: ElementId,
    shape: EntryShape,
    mark: RowMark,
    title: SharedString,
    why: SharedString,
    says: Option<SharedString>,
    verb: Option<QuietVerb>,
    bar: Option<ThinBar>,
}

impl MarkedRow {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        mark: RowMark,
        title: impl Into<SharedString>,
        why: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            mark,
            title: title.into(),
            why: why.into(),
            says: None,
            verb: None,
            bar: None,
        }
    }

    /// What VoiceOver reads for the title, where the mark says more than the
    /// words do: "Step 2, done: Change the master password". It reads the
    /// sentence after it either way.
    pub fn says(mut self, words: impl Into<SharedString>) -> Self {
        self.says = Some(words.into());
        self
    }

    /// The one thing to do from here.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verb = Some(verb.tone(VerbTone::Primary));
        self
    }

    /// How far a step is that takes many days.
    pub fn bar(mut self, bar: ThinBar) -> Self {
        self.bar = Some(bar);
        self
    }
}

impl RenderOnce for MarkedRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let mark = match self.mark {
            RowMark::Number(turn) => number(turn, cx),
            RowMark::Done => sign(FpIcon::Check, colors.status_ok_text.hsla),
            RowMark::Sign(icon) => sign(icon, colors.text_secondary.hsla),
            RowMark::Attention(icon) => sign(icon, colors.status_attention_text.hsla),
        };
        let begins = self.says.unwrap_or_else(|| self.title.clone());
        let says = format!("{begins}. {}", self.why);
        let head = title(self.id, self.title, says, cx);
        let verbs = self.verb.into_iter().collect();
        let row = words(self.shape, head, Some(self.why), verbs, cx).children(self.bar);
        let room = Room {
            over: ROOM,
            under: ROOM,
            mark: 0.,
        };
        hang(self.shape, Some(mark), room, row, Hairline::Above, cx)
    }
}
