//! A field a row asks something in: the master password before Touch ID goes
//! on, or an order of one's own.
//!
//! It stands under the row that asks, as high as the button beside it, and it
//! frames an input the page brings. What there is to say about it follows under it,
//! where VoiceOver says it by itself.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::main_window::ring_instead_of_edge;
use super::super::{Button, ButtonSize};
use super::{NoteSign, RowNote};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// Between the field and the button, in points: the ring needs 3 of them.
const GAP: f32 = 9.;

/// An input in a frame of its own.
#[derive(IntoElement)]
pub struct AskField {
    id: ElementId,
    input: AnyElement,
    label: Option<SharedString>,
    focused: bool,
    error: Option<SharedString>,
    hint: Option<SharedString>,
    action: Option<Button>,
}

impl AskField {
    /// `input` has neither an edge nor a ring, and a name of its own for
    /// VoiceOver.
    pub fn new(id: impl Into<ElementId>, input: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            input: input.into_any_element(),
            label: None,
            focused: false,
            error: None,
            hint: None,
            action: None,
        }
    }

    /// What it is for, over it, where there is more than one.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Whether the input has the focus. The ring shows then, however it came:
    /// the field is there to be typed into.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// What is wrong with it, under it.
    pub fn error(mut self, words: Option<SharedString>) -> Self {
        self.error = words;
        self
    }

    /// What there is to know about it, under it and under what is wrong.
    pub fn hint(mut self, words: Option<SharedString>) -> Self {
        self.hint = words;
        self
    }

    /// The button that sends it.
    pub fn action(mut self, button: Button) -> Self {
        self.action = Some(button.size(ButtonSize::Capsule32));
        self
    }
}

impl RenderOnce for AskField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let wrong = self.error.is_some();
        let edge = if wrong {
            colors.field_border_error.hsla
        } else {
            colors.field_border.hsla
        };
        let ring = if wrong {
            colors.field_border_error.hsla
        } else {
            colors.focus_ring.hsla
        };
        let frame = div()
            .debug_selector(|| "fp-ask-field".into())
            .relative()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .h(u(dimension::HEIGHT_CONTROL_LG))
            .px(u(10.))
            .rounded(px(dimension::RADIUS_MD))
            .border_1()
            .border_color(edge.opacity(if self.focused { 0. } else { 1. }))
            .bg(colors.field_bg.hsla)
            .child(div().flex_1().min_w(px(0.)).child(self.input))
            .when(self.focused, |this| {
                this.child(ring_instead_of_edge(ring, dimension::RADIUS_MD))
            });
        let label = self.label.map(|label| {
            div()
                .debug_selector(|| "fp-ask-label".into())
                .pb(u(dimension::SPACE_4))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(label)
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .children(label)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(GAP))
                    .child(frame)
                    .children(self.action),
            )
            .children(self.error.map(|words| {
                let id = (self.id.clone(), "error");
                RowNote::new(id, NoteSign::Bad, words)
            }))
            .children(self.hint.map(|words| {
                let id = (self.id.clone(), "hint");
                RowNote::new(id, NoteSign::Attention, words)
            }))
    }
}
