//! What became of an option, or what is wrong with it, under its row.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, accesskit::Live, div, px,
};

use super::super::main_window::{announced, spoken, wrapped};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// How a note is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteSign {
    /// Something to try out on the keyboard.
    Try,
    /// It worked.
    Good,
    /// It needs somebody.
    Attention,
    /// It was refused, or it failed.
    Bad,
}

/// A sentence with a symbol, and one more under it if there is something to
/// do. VoiceOver reads both when they come up.
#[derive(IntoElement)]
pub struct RowNote {
    id: ElementId,
    sign: NoteSign,
    words: SharedString,
    then: Option<SharedString>,
}

impl RowNote {
    pub fn new(id: impl Into<ElementId>, sign: NoteSign, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            sign,
            words: words.into(),
            then: None,
        }
    }

    /// What to do about it, or what holds until then.
    pub fn then(mut self, words: impl Into<SharedString>) -> Self {
        self.then = Some(words.into());
        self
    }
}

/// A sentence that belongs to several rows, or a second one under a row. It
/// is a text of its own for VoiceOver.
#[derive(IntoElement)]
pub struct RowText {
    id: ElementId,
    words: SharedString,
}

impl RowText {
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            words: words.into(),
        }
    }
}

impl RenderOnce for RowText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = div()
            .id(self.id)
            .debug_selector(|| "fp-row-text".into())
            .role(Role::Label)
            .aria_value(self.words.clone());
        spoken(text)
            .w_full()
            .text_style(TextStyle::Callout)
            .text_color(cx.ds().colors.text_secondary.hsla)
            .child(wrapped(self.words))
    }
}

impl RenderOnce for RowNote {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let quiet = colors.text_secondary.hsla;
        let (icon, sign, ink) = match self.sign {
            NoteSign::Try => (FpIcon::Keyboard, quiet, quiet),
            NoteSign::Good => (FpIcon::Check, colors.status_ok_text.hsla, quiet),
            NoteSign::Attention => (
                FpIcon::StatusAttention,
                colors.status_attention_text.hsla,
                quiet,
            ),
            NoteSign::Bad => {
                let red = colors.status_danger_text.hsla;
                (FpIcon::StatusDanger, red, red)
            }
        };
        let live = match self.sign {
            NoteSign::Bad => Live::Assertive,
            _ => Live::Polite,
        };
        let says = match &self.then {
            Some(then) => SharedString::from(format!("{} {then}", self.words)),
            None => self.words.clone(),
        };
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .gap(u(dimension::SPACE_2))
            .child(wrapped(self.words).text_color(ink))
            .children(self.then.map(wrapped));
        let line = div()
            .id(self.id)
            .debug_selector(|| "fp-row-note".into())
            .flex()
            .items_start()
            .pt(u(7.))
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Callout)
            .text_color(quiet)
            .child(
                glyph(icon, IconSize::Standard16)
                    .flex_none()
                    .text_color(sign),
            )
            .child(words);
        announced(line, says, live)
    }
}
