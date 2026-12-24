//! The emergency sheet, small, half behind the edge of the page it is about.
//!
//! It is paper: white in the dark too, with the colors of ink. It shows what
//! the printed one has, the file and where it lies, and an empty box, because
//! the password is written into it by hand. VoiceOver has all of that in the
//! words of the page, so the picture says nothing.

use gpui::{
    App, BoxShadow, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, point, px,
};

use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

const WIDTH: f32 = 292.;
const HEIGHT: f32 = 184.;
/// How much of it the page covers.
const BEHIND: f32 = 24.;
const LABEL: f32 = 60.;
const PEN_BOX: f32 = 40.;

#[derive(IntoElement)]
pub struct Slip {
    title: SharedString,
    vault: SharedString,
    facts: Vec<(SharedString, SharedString)>,
    by_hand: SharedString,
}

impl Slip {
    /// `vault` is the line under the title, `by_hand` the one over the box.
    pub fn new(
        title: impl Into<SharedString>,
        vault: impl Into<SharedString>,
        by_hand: impl Into<SharedString>,
    ) -> Self {
        Self {
            title: title.into(),
            vault: vault.into(),
            facts: Vec::new(),
            by_hand: by_hand.into(),
        }
    }

    pub fn fact(mut self, name: impl Into<SharedString>, fact: impl Into<SharedString>) -> Self {
        self.facts.push((name.into(), fact.into()));
        self
    }
}

impl RenderOnce for Slip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (ink, quiet) = (colors.paper_ink.hsla, colors.paper_ink_secondary.hsla);
        let facts = self.facts.into_iter().map(|(name, fact)| {
            div()
                .flex()
                .gap(u(dimension::SPACE_8))
                .child(div().flex_none().w(u(LABEL)).text_color(quiet).child(name))
                .child(div().flex_1().min_w(px(0.)).truncate().child(fact))
        });
        div()
            .debug_selector(|| "fp-slip".into())
            .flex_none()
            .w(u(WIDTH))
            .h(u(HEIGHT))
            .mb(u(-BEHIND))
            .px(u(dimension::SPACE_20))
            .pt(u(18.))
            .rounded_t(px(dimension::RADIUS_XS))
            .bg(colors.paper_bg.hsla)
            .shadow(vec![BoxShadow {
                color: gpui::black().opacity(0.25),
                offset: point(px(0.), px(4.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            }])
            .text_color(ink)
            .text_style(TextStyle::Caption)
            .child(div().text_style(TextStyle::Title3).child(self.title))
            .child(div().truncate().text_color(quiet).child(self.vault))
            .child(
                div()
                    .mt(u(dimension::SPACE_12))
                    .flex()
                    .flex_col()
                    .gap(u(5.))
                    .children(facts),
            )
            .child(
                div()
                    .mt(u(dimension::SPACE_12))
                    .text_color(quiet)
                    .child(self.by_hand),
            )
            .child(
                div()
                    .mt(u(dimension::SPACE_6))
                    .h(u(PEN_BOX))
                    .rounded(px(dimension::RADIUS_XS))
                    .border_1()
                    .border_color(colors.paper_line.hsla),
            )
    }
}
