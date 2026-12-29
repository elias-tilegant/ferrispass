//! What ends a list of entries: a quiet row that is not one of them. It shows
//! what is hidden, or leads to another page.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::button::PRESSED_OPACITY;
use super::super::main_window::control::{Press, inside_ring};
use super::super::main_window::name::FadingName;
use super::super::main_window::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// How high it is, in points: the row, and what the line above the first one
/// adds.
pub const LIST_END: (f32, f32) = (ROW, ABOVE + 1. + BELOW);

const ROW: f32 = 36.;

/// The room over the line, in points. The gap under the last entry belongs
/// to it.
const ABOVE: f32 = 10.;

/// The room between the line and the row, in points.
const BELOW: f32 = dimension::SPACE_6;

#[derive(IntoElement)]
pub struct ListEnd {
    press: Press,
    words: SharedString,
    verb: Option<SharedString>,
    ruled: bool,
}

impl ListEnd {
    /// A row that leads somewhere, with a chevron at its end. Panics on empty
    /// words, in every build.
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        let words = words.into();
        Self {
            press: Press::new(id, words.clone()),
            words,
            verb: None,
            ruled: false,
        }
    }

    /// What a press does here, such as "Show", in the place of the chevron.
    pub fn verb(mut self, verb: impl Into<SharedString>) -> Self {
        let verb = verb.into();
        self.press.name = format!("{}, {verb}", self.words).into();
        self.verb = Some(verb);
        self
    }

    /// The line that sets the first of these rows apart from the entries.
    pub fn ruled(mut self, ruled: bool) -> Self {
        self.ruled = ruled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ListEnd {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (rest, hover) = (colors.bg_window.hsla, colors.bg_hover.hsla);
        let group: SharedString = format!("end {}", self.press.id).into();
        let end = match self.verb {
            Some(verb) => div()
                .flex_none()
                .text_color(colors.text_primary.hsla)
                .ends_at_edge()
                .child(verb),
            None => div().flex_none().child(
                glyph(FpIcon::ChevronRight, IconSize::Chip12).text_color(colors.text_tertiary.hsla),
            ),
        };
        let row = div()
            .debug_selector(|| "fp-list-end".into())
            .group(group.clone())
            .relative()
            .flex()
            .items_center()
            .w_full()
            .h(u(ROW))
            .gap(u(dimension::SPACE_8))
            // As a row of the list, whose words begin at the same place.
            .px(px(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_MD))
            .text_style(TextStyle::Callout)
            .font_weight(MEDIUM)
            .text_color(colors.text_secondary.hsla)
            .whitespace_nowrap()
            .hover(move |style| style.bg(hover))
            .child(FadingName::new(self.words, rest).hover(group, hover).fill())
            .child(end);
        let (row, ringed) = self.press.make(row, window, cx);
        let row = spoken(row.active(|style| style.opacity(PRESSED_OPACITY))).children(
            ringed.then(|| inside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
        );
        // Padding, since the margin of a first child ends up outside.
        let line = div()
            .pt(u(ABOVE))
            .pb(u(BELOW))
            .px(px(dimension::SPACE_8))
            .child(
                div()
                    .debug_selector(|| "fp-list-end-line".into())
                    .h(px(1.))
                    .bg(colors.border_separator.hsla),
            );
        div()
            .w_full()
            .when(self.ruled, |this| this.child(line))
            .child(row)
    }
}
