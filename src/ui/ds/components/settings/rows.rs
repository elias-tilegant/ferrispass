//! Choices that are too long to stand beside each other: one under the other,
//! with a check at the one that holds.

use std::rc::Rc;

use gpui::{
    App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::main_window::{outside_ring, wrapped};
use super::choices::Choices;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// One stop for Tab, with a row for each choice. The arrow keys take the next
/// one, and it applies at once.
#[derive(IntoElement)]
pub struct ChoiceRows {
    choices: Choices,
}

impl ChoiceRows {
    /// `name` is what is chosen here. `labels` in their order, and the place of
    /// the one that holds.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        labels: impl IntoIterator<Item = SharedString>,
        chosen: usize,
    ) -> Self {
        let mut choices = Choices::new(id);
        choices.name = name.into();
        choices.labels = labels.into_iter().collect();
        choices.chosen = chosen;
        Self { choices }
    }

    /// See [`Toggle::focus_handle`](super::Toggle::focus_handle).
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.choices.focus = Some(focus);
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.choices.ringed = ringed;
        self
    }

    /// Runs with the place of the choice somebody takes.
    pub fn on_choose(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.choices.on_choose = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ChoiceRows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let mut choices = self.choices;
        let ringed = choices.shows_ring(window, cx);
        let works = choices.works();
        let rows: Vec<_> = (0..choices.labels.len())
            .map(|at| {
                let holds = at == choices.chosen;
                let primary = colors.text_primary.hsla;
                let hover = colors.bg_entry_hover.hsla;
                let mark = div()
                    .flex_none()
                    .size(u(dimension::SPACE_16))
                    .when(holds, |this| {
                        this.child(glyph(FpIcon::Check, IconSize::Standard16).text_color(primary))
                    });
                let body = div()
                    .debug_selector(move || format!("fp-choice-{at}"))
                    .flex()
                    .items_center()
                    .min_h(u(dimension::HEIGHT_CONTROL))
                    .gap(u(dimension::SPACE_8))
                    .px(u(dimension::SPACE_8))
                    .rounded(px(dimension::RADIUS_MD))
                    .text_color(if holds {
                        primary
                    } else {
                        colors.text_secondary.hsla
                    })
                    .when(works && !holds, |this| {
                        this.hover(move |style| style.bg(hover).text_color(primary))
                    })
                    .child(mark)
                    .child(wrapped(choices.labels[at].clone()).min_w(px(0.)));
                choices.choice(at, body, window, cx)
            })
            .collect();
        // The check stands on the axis, and the surface of a row under the
        // pointer reaches over it.
        let body = div()
            .debug_selector(|| "fp-choice-rows".into())
            .relative()
            .flex()
            .flex_col()
            .mx(u(-dimension::SPACE_8))
            .text_style(TextStyle::Body)
            .children(rows)
            .children(
                ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
            );
        choices.group(body, window, cx)
    }
}
