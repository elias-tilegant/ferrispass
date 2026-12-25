//! How much of something that takes a while is done.

use gpui::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Styled as _,
    Window, div, px, relative,
};

use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// A bar under a row. The row says the number, so VoiceOver has nothing to
/// read here.
#[derive(IntoElement)]
pub struct Meter {
    done: f32,
}

impl Meter {
    /// `done` goes from 0 to 1.
    pub fn new(done: f32) -> Self {
        Self {
            done: done.clamp(0., 1.),
        }
    }
}

impl RenderOnce for Meter {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let bar = bar(0., self.done, cx);
        div().w_full().pt(u(dimension::SPACE_12)).child(bar)
    }
}

/// The bar itself, filled over `done` of its width from `from` on. Both are
/// parts of the whole.
pub(in crate::ui::ds::components) fn bar(from: f32, done: f32, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let done = div()
        .debug_selector(|| "fp-meter-done".into())
        .ml(relative(from))
        .h_full()
        .w(relative(done))
        .rounded(px(2.))
        .bg(colors.status_ok_text.hsla);
    div()
        .debug_selector(|| "fp-meter".into())
        .w_full()
        .h(u(dimension::SPACE_4))
        .rounded(px(2.))
        .overflow_hidden()
        .bg(colors.border_separator.hsla)
        .child(done)
}
