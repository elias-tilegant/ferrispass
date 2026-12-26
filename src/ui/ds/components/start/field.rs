//! The one field of a page, large: an own master password, or a link.
//!
//! It is as high as a word tile is wide open: what somebody types here is
//! what the page is about. The text stands in the mono face, in which an l and
//! a 1 are two things.

use gpui::{
    AnyElement, App, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, px,
};
use gpui_component::FocusableExt as _;
use gpui_component::input::{Input, InputState};

use super::super::main_window::control::{outside_edge, outside_ring};
use super::super::{InputKeys as _, OneLine};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

const HEIGHT: f32 = 48.;

/// The frame around an input the caller brings, which has neither an edge
/// nor a ring of its own, and its label above.
#[derive(IntoElement)]
pub struct LargeField {
    label: SharedString,
    input: AnyElement,
    focused: bool,
    error: bool,
}

impl LargeField {
    /// The height of the text in it, for the input.
    pub const TEXT: TextStyle = TextStyle::MonogramMd;

    pub fn new(label: impl Into<SharedString>, input: impl IntoElement) -> Self {
        Self {
            label: label.into(),
            input: input.into_any_element(),
            focused: false,
            error: false,
        }
    }

    /// With an input of its own, for something that is no secret: a link.
    pub fn plain(label: impl Into<SharedString>, state: &Entity<InputState>) -> Self {
        let label = label.into();
        let input = Input::new(state)
            .aria_label(label.clone())
            .appearance(false)
            .focus_ring(false)
            .px_0()
            .text_style(TextStyle::Identifier);
        Self::new(
            label,
            div().keys_of_one_line(state, OneLine::Words).child(input),
        )
    }

    /// The ring shows whenever the field has the focus: the page opens to be
    /// typed into.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }
}

/// Around a field: where the keyboard is, and red around what is wrong, also
/// once the keyboard has gone on.
pub(super) fn ring(focused: bool, wrong: bool, cx: &App) -> Option<Div> {
    let colors = cx.ds().colors;
    let radius = Some(dimension::RADIUS_LG);
    let color = if wrong {
        colors.field_border_error.hsla
    } else {
        colors.focus_ring.hsla
    };
    if focused {
        Some(outside_ring(color, radius))
    } else {
        wrong.then(|| outside_edge(color, radius))
    }
}

impl RenderOnce for LargeField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let edge = if self.error {
            colors.field_border_error.hsla
        } else {
            colors.field_border.hsla
        };
        div()
            .flex_none()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(dimension::SPACE_6))
            .child(
                div()
                    .text_style(TextStyle::Callout)
                    .text_color(colors.text_secondary.hsla)
                    .child(self.label),
            )
            .child(
                div()
                    .debug_selector(|| "fp-large-field".into())
                    .relative()
                    .flex()
                    .items_center()
                    .w_full()
                    .h(u(HEIGHT))
                    .pl(u(15.))
                    .pr(u(10.))
                    .rounded(px(dimension::RADIUS_LG))
                    .border_1()
                    .border_color(edge)
                    .bg(colors.field_bg.hsla)
                    .child(div().flex_1().min_w(px(0.)).child(self.input))
                    .children(ring(self.focused, self.error, cx)),
            )
    }
}
