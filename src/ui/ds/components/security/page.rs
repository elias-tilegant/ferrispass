//! What a page without an entry begins and ends with: its head, and a note
//! beside a label.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::super::main_window::axis::{Hairline, beside_the_labels, label, line};
use super::super::main_window::nodes::spoken;
use super::super::main_window::prose;
use super::super::main_window::{BlankTitle, Edge, EntryShape};
use super::hang::sentence;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The room under a head, in points, and in a narrow entry.
const BELOW: (f32, f32) = (22., 16.);

/// Over and under a note, in points.
const NOTE: f32 = 14.;

/// The title of a page and one quiet sentence, on the axis.
#[derive(IntoElement)]
pub struct PageHead {
    id: ElementId,
    shape: EntryShape,
    title: SharedString,
    text: Option<SharedString>,
    figure: Option<AnyElement>,
}

impl PageHead {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            title: title.into(),
            text: None,
            figure: None,
        }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Somebody who stands on the line under the head, see
    /// [`beside_the_labels`].
    pub fn figure(mut self, figure: Option<impl IntoElement>) -> Self {
        self.figure = figure.map(IntoElement::into_any_element);
        self
    }
}

impl RenderOnce for PageHead {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (wide, narrow) = BELOW;
        let under = if self.shape.narrow() { narrow } else { wide };
        let text = self.text.map(|text| {
            spoken(
                div()
                    .id((self.id.clone(), "text"))
                    .debug_selector(|| "fp-page-text".into())
                    .role(Role::Label)
                    .aria_value(text.clone())
                    .pt(u(dimension::SPACE_4))
                    .text_style(TextStyle::Body)
                    .text_color(cx.ds().colors.text_secondary.hsla),
            )
            .child(prose(text))
        });
        let words = div()
            .debug_selector(|| "fp-page-head".into())
            .pb(u(under))
            .child(BlankTitle::new(self.id, self.title))
            .children(text);
        let head = line(self.shape, None, 0., words, Hairline::None, cx);
        beside_the_labels(head, self.shape, self.figure, cx)
    }
}

/// A quiet text beside a label, such as what is not checked.
#[derive(IntoElement)]
pub struct SideNote {
    id: ElementId,
    shape: EntryShape,
    label: SharedString,
    text: SharedString,
    edge: Option<Edge>,
}

impl SideNote {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            label: label.into(),
            text: text.into(),
            edge: None,
        }
    }

    /// It has to be read before somebody answers. The room under its last line
    /// does not count.
    pub fn edge(mut self, edge: &Edge) -> Self {
        self.edge = Some(edge.clone());
        self
    }
}

impl RenderOnce for SideNote {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let stacked = self.shape.stacked();
        let says = format!("{}. {}", self.label, self.text);
        let text = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-side-note".into())
                .role(Role::Label)
                .aria_value(says),
        )
        .child(sentence(self.text, cx));
        let read = div().child(text);
        let value = div()
            .pt(u(if stacked { dimension::SPACE_2 } else { NOTE }))
            .pb(u(NOTE))
            .child(match &self.edge {
                Some(edge) => edge.watches(read),
                None => read,
            });
        line(
            self.shape,
            Some(label(self.shape, self.label)),
            NOTE + 1.,
            value,
            Hairline::Above,
            cx,
        )
    }
}
