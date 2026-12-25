//! What an update that is not installed needs next: its one button, or how
//! far it has loaded. Both have the same place, so nothing moves when one
//! takes over from the other.

use std::time::{Duration, Instant};

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::axis::{Hairline, line};
use super::super::main_window::main_action::in_its_width;
use super::super::main_window::nodes::spoken;
use super::super::main_window::{EntryShape, MainAction};
use super::super::settings::meter::bar;
use crate::ui::ds::motion;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// Between the button and the hairline of what follows, in points.
const UNDER: f32 = 18.;

/// How much of the meter is filled while nobody knows how much there is, and
/// how long it takes from one end to the other.
const PIECE: f32 = 0.3;
const PASS: Duration = Duration::from_millis(1600);

enum What {
    Button(Box<MainAction>),
    Loads {
        id: ElementId,
        words: SharedString,
        percent: Option<u8>,
    },
}

/// The button, or the download that takes its place.
#[derive(IntoElement)]
pub struct NewsAct {
    shape: EntryShape,
    what: What,
}

impl NewsAct {
    /// `button` says by itself whether it is copper and which key it has.
    pub fn button(shape: EntryShape, button: MainAction) -> Self {
        Self {
            shape,
            what: What::Button(Box::new(button.alone())),
        }
    }

    /// `percent` is missing while nobody knows how much there is.
    pub fn loads(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
        percent: Option<u8>,
    ) -> Self {
        Self {
            shape,
            what: What::Loads {
                id: id.into(),
                words: words.into(),
                percent,
            },
        }
    }
}

/// Where the piece of a meter begins that has nothing to say but that
/// something happens. It stands in the middle with Reduce Motion, and while
/// nobody looks. After a key it moves as well: it is no ornament.
fn passes(id: ElementId, window: &mut Window, cx: &mut App) -> f32 {
    let now = cx.background_executor().now();
    let began: Instant = *window
        .use_keyed_state((id, "began"), cx, |_, _| now)
        .read(cx);
    if !motion::springs_allowed(cx) || !window.is_window_active() {
        return (1. - PIECE) / 2.;
    }
    window.request_animation_frame();
    let since = now.saturating_duration_since(began).as_secs_f32() / PASS.as_secs_f32();
    // It comes in from the left and leaves on the right.
    motion::ease_in_out(since.fract()) * (1. + PIECE) - PIECE
}

impl RenderOnce for NewsAct {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let inner = match self.what {
            What::Button(button) => button.into_any_element(),
            What::Loads { id, words, percent } => {
                let (from, done) = match percent {
                    Some(percent) => (0., f32::from(percent.min(100)) / 100.),
                    None => (passes(id.clone(), window, cx), PIECE),
                };
                spoken(
                    div()
                        .id(id)
                        .debug_selector(|| "fp-news-loads".into())
                        .role(Role::ProgressIndicator)
                        .aria_label(words.clone())
                        .when_some(percent, |this, percent| {
                            this.aria_min_numeric_value(0.)
                                .aria_max_numeric_value(100.)
                                .aria_numeric_value(f64::from(percent.min(100)))
                        }),
                )
                .flex()
                .flex_col()
                .justify_center()
                .w_full()
                .h(u(dimension::HEIGHT_CAPSULE))
                .gap(u(dimension::SPACE_8))
                .text_style(TextStyle::RowTitle)
                .line_height(u(TextStyle::Body.line_height()))
                .font_features(tabular_figures())
                .child(words)
                .child(bar(from, done, cx).flex_none())
                .into_any_element()
            }
        };
        let inner = if shape.narrow() {
            div().w_full().child(inner)
        } else {
            in_its_width(shape, div().w_full().child(inner), None)
        };
        let value = div().min_w(px(0.)).child(inner);
        div()
            .debug_selector(|| "fp-news-act".into())
            .pb(u(UNDER))
            .child(line(shape, None, 0., value, Hairline::None, cx))
    }
}
