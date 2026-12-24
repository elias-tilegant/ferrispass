//! A thin bar for a step that takes many days: how many passwords are new.
//!
//! It is the way through a list and no score, so it has no number of its own
//! and no percent; the sentence over it says both numbers. The first
//! one that is done shows as a dot, and as long as one is missing the bar is
//! not full, however small the rest is.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative,
};

use super::super::main_window::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// How high the bar is, in points.
const HEIGHT: f32 = 4.;

#[derive(IntoElement)]
pub struct ThinBar {
    id: ElementId,
    done: usize,
    all: usize,
    says: SharedString,
}

impl ThinBar {
    /// `name` is what VoiceOver reads for it, such as "42 of 171 new".
    /// Panics on a bar of nothing, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        done: usize,
        all: usize,
        name: impl Into<SharedString>,
    ) -> Self {
        assert!(all > 0, "a bar of nothing");
        Self {
            id: id.into(),
            done: done.min(all),
            all,
            says: name.into(),
        }
    }
}

impl RenderOnce for ThinBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (some, all_of_it) = (self.done > 0, self.done == self.all);
        let part = self.done as f32 / self.all as f32;
        let radius = px(HEIGHT / 2.);
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-thin-bar".into())
                .role(Role::ProgressIndicator)
                .aria_label(self.says)
                .aria_min_numeric_value(0.)
                .aria_max_numeric_value(self.all as f64)
                .aria_numeric_value(self.done as f64),
        )
        .flex()
        .w_full()
        .h(u(HEIGHT))
        .mt(u(dimension::SPACE_12))
        .rounded(radius)
        .bg(colors.border_separator.hsla)
        .when(some, |this| {
            this.child(
                div()
                    .debug_selector(|| "fp-thin-bar-done".into())
                    .h_full()
                    .rounded(radius)
                    .bg(colors.status_ok_text.hsla)
                    .w(relative(part))
                    .min_w(u(HEIGHT))
                    .when(!all_of_it, |this| this.max_w(relative(MOST))),
            )
        })
    }
}

/// The most of the bar that is filled while something is missing.
const MOST: f32 = 0.985;
