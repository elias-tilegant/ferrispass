//! Two or three short words beside each other, and one of them holds.

use std::rc::Rc;

use gpui::{
    App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::main_window::outside_ring;
use super::choices::Choices;
use super::row::OptionControl;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// The room between the track and the words on it, in pixels.
const INSET: f32 = 2.;

/// A few short words on one track. For more than three, or for longer words,
/// there is [`Pick`](super::Pick).
#[derive(IntoElement)]
pub struct Segments {
    choices: Choices,
}

impl Segments {
    /// `labels` in their order, and the place of the one that holds.
    pub fn new(
        id: impl Into<ElementId>,
        labels: impl IntoIterator<Item = SharedString>,
        chosen: usize,
    ) -> Self {
        let mut choices = Choices::new(id);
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

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.choices.accessibility_id = Some(id);
        self
    }

    /// Runs with the place of the word somebody takes. Without it the
    /// segments are off.
    pub fn on_choose(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.choices.on_choose = Some(Rc::new(handler));
        self
    }
}

impl OptionControl for Segments {
    const LINE: f32 = dimension::HEIGHT_CONTROL;

    fn called(mut self, name: &SharedString, about: Option<&SharedString>) -> Self {
        self.choices.name = name.clone();
        self.choices.about = about.cloned();
        self
    }
}

impl RenderOnce for Segments {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let mut choices = self.choices;
        let ringed = choices.shows_ring(window, cx);
        let works = choices.works();
        let inner = dimension::RADIUS_MD - INSET;
        let segments: Vec<_> = (0..choices.labels.len())
            .map(|at| {
                let holds = at == choices.chosen;
                let ink = match (works, holds) {
                    (false, _) => colors.text_tertiary.hsla,
                    (true, true) => colors.text_primary.hsla,
                    (true, false) => colors.text_secondary.hsla,
                };
                let edge = div()
                    .absolute()
                    .top(px(-1.))
                    .left(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .rounded(px(inner + 1.))
                    .border_1()
                    .border_color(colors.segment_selected_ring.hsla);
                let over = colors.text_primary.hsla;
                let body = div()
                    .debug_selector(move || format!("fp-segment-{at}"))
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .px(u(dimension::SPACE_12))
                    .rounded(px(inner))
                    .text_color(ink)
                    .when(holds, |this| {
                        this.bg(colors.segment_selected_bg.hsla).child(edge)
                    })
                    .when(works && !holds, |this| {
                        this.hover(move |style| style.text_color(over))
                    })
                    .child(choices.labels[at].clone());
                choices.choice(at, body, window, cx)
            })
            .collect();
        let track = div()
            .debug_selector(|| "fp-segments".into())
            .relative()
            .flex()
            .flex_none()
            .h(u(dimension::HEIGHT_CONTROL))
            .p(px(INSET))
            .rounded(px(dimension::RADIUS_MD))
            .bg(colors.segment_track.hsla)
            .whitespace_nowrap()
            .text_style(TextStyle::Callout)
            .font_weight(MEDIUM)
            .children(segments)
            .children(
                ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
            );
        choices.group(track, window, cx)
    }
}
