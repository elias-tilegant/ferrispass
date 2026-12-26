//! What to do first, the one large thing of the overview: the entry, why it
//! comes first, and the button that opens it.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::axis::{Hairline, label, line};
use super::super::main_window::main_action::in_its_width;
use super::super::main_window::name::wrapped;
use super::super::main_window::nodes::spoken;
use super::super::main_window::{EntryShape, EntryTile, MainAction};
use super::hang::sentence;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The room over it, in points, besides what the head of the page leaves.
const ABOVE: f32 = 3.;

/// The room under the action, in points, and in a narrow entry. It is the
/// largest on the page: under it stands the rest.
const BELOW: (f32, f32) = (36., 22.);

/// How far the label stands below the top of the tile, in points: level with
/// its middle.
const LABEL: f32 = (dimension::HEIGHT_TILE - TextStyle::Callout.line_height()) / 2.;

#[derive(IntoElement)]
pub struct First {
    id: ElementId,
    shape: EntryShape,
    label: SharedString,
    tile: EntryTile,
    name: SharedString,
    reason: SharedString,
    action: MainAction,
}

impl First {
    /// `label` is the word beside it, "First".
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        tile: EntryTile,
        name: impl Into<SharedString>,
        reason: impl Into<SharedString>,
        action: MainAction,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            label: label.into(),
            tile,
            name: name.into(),
            reason: reason.into(),
            action,
        }
    }
}

impl RenderOnce for First {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let says = format!("{}, {}. {}", self.label, self.name, self.reason);
        let name = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-first".into())
                .role(Role::Label)
                .aria_value(says)
                .text_style(TextStyle::Headline)
                .line_height(u(16.))
                .text_color(cx.ds().colors.text_primary.hsla),
        )
        .child(wrapped(self.name));
        let entry = div()
            .flex()
            .gap(u(dimension::SPACE_12))
            .when(shape.stacked(), |this| this.pt(u(dimension::SPACE_6)))
            .child(self.tile)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .flex_1()
                    .min_w(px(0.))
                    .min_h(u(dimension::HEIGHT_TILE))
                    .child(name)
                    .child(sentence(self.reason, cx).pt(u(1.))),
            );
        let first = line(
            shape,
            Some(label(shape, self.label)),
            LABEL,
            entry,
            Hairline::None,
            cx,
        );
        let start = StartAction::new(shape, self.action);
        let action = div().pt(u(dimension::SPACE_16)).child(start);
        div().w_full().pt(u(ABOVE)).child(first).child(action)
    }
}

/// The large button an overview begins with. It stands on the axis of the
/// page and is as wide as the action of an entry, without the line that one
/// keeps free under itself for a question.
#[derive(IntoElement)]
pub struct StartAction {
    shape: EntryShape,
    action: MainAction,
}

impl StartAction {
    pub fn new(shape: EntryShape, action: MainAction) -> Self {
        Self { shape, action }
    }
}

impl RenderOnce for StartAction {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let narrow = shape.narrow();
        let button = self.action.alone();
        let action = div()
            .pb(u(if narrow { BELOW.1 } else { BELOW.0 }))
            .child(if narrow {
                button.into_any_element()
            } else {
                in_its_width(shape, button, None).into_any_element()
            });
        line(shape, None, 0., action, Hairline::None, cx)
    }
}
