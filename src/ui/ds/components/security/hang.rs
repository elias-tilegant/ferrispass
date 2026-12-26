//! How a part of these pages hangs on the axis: a number or a sign where the
//! labels are, and the words beside it.
//!
//! An entry that is too narrow for labels sets them over their values. A
//! number over its step would look like a value of its own, so here it stays
//! before the words, as the sign of a notice does.

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div, px, relative,
};

use super::super::main_window::axis::{Hairline, line};
use super::super::main_window::nodes::spoken;
use super::super::main_window::prose;
use super::super::main_window::{EntryShape, QuietVerb};
use crate::i18n::fmt;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// The height of a title in one line, in points.
pub(super) const TITLE: f32 = TextStyle::Body.line_height();

/// What a line over a stacked value leaves free by itself, in points.
const STACKED_TOP: f32 = 10.;

/// Where the parts of a line are, in points.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::ui::ds::components) struct Room {
    /// Over the words and under them.
    pub over: f32,
    pub under: f32,
    /// How far the mark stands below the top of the words.
    pub mark: f32,
}

/// `words` on the axis with `mark` before it.
pub(in crate::ui::ds::components) fn hang(
    shape: EntryShape,
    mark: Option<AnyElement>,
    room: Room,
    words: Div,
    hairline: Hairline,
    cx: &App,
) -> Div {
    let lined = hairline == Hairline::Above;
    if !shape.stacked() {
        // The hairline is over the words and not over the mark.
        let hair = if lined { 1. } else { 0. };
        return line(
            shape,
            mark.map(|mark| div().ends_at_edge().child(mark)),
            room.over + room.mark + hair,
            words.pt(u(room.over)).pb(u(room.under)),
            hairline,
            cx,
        );
    }
    let over = if lined {
        (room.over - STACKED_TOP).max(0.)
    } else {
        room.over
    };
    let words = div()
        .flex()
        .gap(u(dimension::SPACE_12))
        .pt(u(over))
        .pb(u(room.under))
        .children(mark.map(|mark| {
            div()
                .flex()
                .flex_none()
                .justify_end()
                .min_w(u(dimension::SPACE_16))
                .pt(u(room.mark))
                .child(mark)
        }))
        .child(words.flex_1().min_w(px(0.)));
    line(shape, None, 0., words, hairline, cx)
}

/// A number before what it counts or whose turn it says.
pub(super) fn number(number: usize, cx: &App) -> AnyElement {
    div()
        .debug_selector(|| "fp-mark-number".into())
        .text_style(TextStyle::Headline)
        .line_height(u(TITLE))
        .font_features(tabular_figures())
        .text_color(cx.ds().colors.text_primary.hsla)
        .child(SharedString::from(fmt::count(number)))
        .into_any_element()
}

/// A sign, which stands level with a title in one line.
pub(in crate::ui::ds::components) fn sign(icon: FpIcon, ink: gpui::Hsla) -> AnyElement {
    div()
        .debug_selector(|| "fp-mark-sign".into())
        .flex()
        .h(u(TITLE))
        .items_center()
        .child(glyph(icon, IconSize::Standard16).text_color(ink))
        .into_any_element()
}

/// The title of a line. Its node says the whole line, so that VoiceOver has
/// it in one stop; the words around it have none of their own.
pub(super) fn title(
    id: impl Into<ElementId>,
    words: SharedString,
    says: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    spoken(
        div()
            .id(id)
            .debug_selector(|| "fp-line-title".into())
            .role(Role::Label)
            .aria_value(says)
            .flex_1()
            .min_w(px(0.))
            .text_style(TextStyle::Body)
            .font_weight(MEDIUM)
            .text_color(cx.ds().colors.text_primary.hsla),
    )
    .child(prose(words))
}

/// A quieter sentence under a title.
pub(super) fn sentence(words: SharedString, cx: &App) -> Div {
    prose(words)
        .debug_selector(|| "fp-line-sentence".into())
        .text_style(TextStyle::Callout)
        .text_color(cx.ds().colors.text_secondary.hsla)
}

/// A title, the sentence under it and what can be done about it. The verbs
/// stand at the end of the title, and in a narrow entry under the sentence.
pub(super) fn words(
    shape: EntryShape,
    title: Stateful<Div>,
    why: Option<SharedString>,
    verbs: Vec<QuietVerb>,
    cx: &App,
) -> Div {
    let narrow = shape.narrow();
    let verbs = (!verbs.is_empty()).then(|| {
        let last = verbs.len() - 1;
        let verbs = verbs.into_iter().enumerate().map(|(at, verb)| {
            let verb = verb.in_shape(shape);
            if at == last && !narrow {
                verb.ends_at_edge()
            } else {
                verb
            }
        });
        // They are higher than a line of text, and the line does not get
        // higher for them: only their words have to have room.
        let over = (TITLE - dimension::HEIGHT_CONTROL) / 2.;
        let row = div()
            .debug_selector(|| "fp-line-verbs".into())
            .flex()
            .my(u(over))
            .children(verbs);
        if narrow {
            // The first word begins on the axis, not its box.
            row.flex_wrap()
                .max_w_full()
                .mt(u(dimension::SPACE_8 + over))
                .ml(u(-dimension::SPACE_8))
        } else {
            row.flex_none()
                .max_w(relative(0.6))
                .mr(u(-dimension::SPACE_8))
        }
    });
    let (beside, under) = if narrow { (None, verbs) } else { (verbs, None) };
    div()
        .child(
            div()
                .flex()
                .items_start()
                .gap(u(dimension::SPACE_16))
                .child(title)
                .children(beside),
        )
        .children(why.map(|why| sentence(why, cx).pt(u(SENTENCE_TOP))))
        .children(under)
}

/// Between a title and its sentence, in points.
const SENTENCE_TOP: f32 = 3.;
