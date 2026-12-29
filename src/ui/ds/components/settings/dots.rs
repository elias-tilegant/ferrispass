//! The color of a vault, chosen from a few dots.

use std::rc::Rc;

use gpui::{
    App, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::main_window::{outside_ring, tip};
use super::choices::Choices;
use super::row::OptionControl;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// The diameter of a dot, in points.
const DOT: f32 = 16.;

/// A few colors, each with a name. The name is in the tooltip and for
/// VoiceOver: a color says nothing by itself.
#[derive(IntoElement)]
pub struct ColorDots {
    choices: Choices,
    colors: Vec<Hsla>,
}

impl ColorDots {
    /// The colors with their names, and the place of the one that holds.
    pub fn new(
        id: impl Into<ElementId>,
        colors: impl IntoIterator<Item = (SharedString, Hsla)>,
        chosen: usize,
    ) -> Self {
        let mut choices = Choices::new(id);
        let (labels, colors) = colors.into_iter().unzip();
        choices.labels = labels;
        choices.chosen = chosen;
        Self { choices, colors }
    }

    /// What VoiceOver calls the group, where the name of the row does not say
    /// it: "Color of the vault".
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.choices.name = name.into();
        self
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

    /// Runs with the place of the color somebody takes.
    pub fn on_choose(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.choices.on_choose = Some(Rc::new(handler));
        self
    }
}

impl OptionControl for ColorDots {
    fn called(mut self, name: &SharedString, about: Option<&SharedString>) -> Self {
        if self.choices.name.is_empty() {
            self.choices.name = name.clone();
        }
        self.choices.about = about.cloned();
        self
    }
}

impl RenderOnce for ColorDots {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let mut choices = self.choices;
        let ringed = choices.shows_ring(window, cx);
        // The one that holds has a ring of its own, 2 away from the dot. The
        // focus ring goes around that one.
        let chosen_ring = |color: Hsla, outset: f32| {
            div()
                .absolute()
                .top(px(-outset))
                .left(px(-outset))
                .right(px(-outset))
                .bottom(px(-outset))
                .rounded_full()
                .border(px(dimension::FOCUS_WIDTH))
                .border_color(color)
        };
        let dots: Vec<_> = self
            .colors
            .into_iter()
            .enumerate()
            .map(|(at, color)| {
                let holds = at == choices.chosen;
                let over = colors.border_control.hsla;
                let group = SharedString::from(format!("fp-color-{at}"));
                let dot = div()
                    .debug_selector(move || format!("fp-color-{at}"))
                    .group(group.clone())
                    .relative()
                    .flex_none()
                    .size(u(DOT))
                    .rounded_full()
                    .bg(color)
                    .when(holds, |this| {
                        this.child(chosen_ring(colors.text_primary.hsla, 4.))
                    })
                    .when(!holds && choices.works(), |this| {
                        this.child(
                            chosen_ring(gpui::transparent_black(), 4.)
                                .group_hover(group, move |style| style.border_color(over)),
                        )
                    })
                    .when(holds && ringed, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top(px(-4.))
                                .left(px(-4.))
                                .right(px(-4.))
                                .bottom(px(-4.))
                                .child(outside_ring(colors.focus_ring.hsla, None)),
                        )
                    });
                let name = choices.labels[at].clone();
                choices.choice(at, dot, window, cx).tooltip(tip(name))
            })
            .collect();
        let row = div()
            .debug_selector(|| "fp-colors".into())
            .flex()
            .flex_none()
            .gap(u(dimension::SPACE_12))
            .children(dots);
        choices.group(row, window, cx)
    }
}
