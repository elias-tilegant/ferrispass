//! What moves in the settings: the thumb of a switch, and a question that
//! unfolds.
//!
//! Both answer a click. After a key, after something nobody did, and with
//! Reduce Motion the end shows at once.

use std::time::{Duration, Instant};

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    Styled as _, Window, div, px,
};

use crate::ui::ds::motion::{self, Input, Token, ease_out};

/// How long something of `token` may move now, or `None`.
pub(super) fn time(token: Token, window: &Window, cx: &App) -> Option<Duration> {
    let clicked = !window.last_input_was_keyboard() && motion::last_input(cx) == Input::Pointer;
    (clicked && motion::springs_allowed(cx)).then(|| motion::duration(token, Input::Pointer, cx))
}

/// Something that goes from one end to the other and back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Passage {
    on: bool,
    /// Where it was when it began to move, from 0 to 1.
    from: f32,
    moves: Option<(Instant, Duration)>,
}

impl Passage {
    /// At rest where `on` says.
    pub fn resting(on: bool) -> Self {
        Self {
            on,
            from: 0.,
            moves: None,
        }
    }

    /// Where it is at `now`, from 0 to 1, and whether it moves.
    fn at(&self, now: Instant) -> (f32, bool) {
        let to = if self.on { 1. } else { 0. };
        let Some((began, time)) = self.moves else {
            return (to, false);
        };
        let elapsed = now.saturating_duration_since(began);
        if elapsed >= time {
            return (to, false);
        }
        let done = ease_out(elapsed.as_secs_f32() / time.as_secs_f32());
        (self.from + (to - self.from) * done, true)
    }

    /// Follows `on` for the frame at `now`, from wherever it is. Without a
    /// time it is there at once.
    pub fn follow(&mut self, on: bool, time: Option<Duration>, now: Instant) -> (f32, bool) {
        if on != self.on {
            self.from = self.at(now).0;
            self.on = on;
            self.moves = time.map(|time| (now, time));
        }
        self.at(now)
    }
}

/// Something that comes up in a page and pushes down what is below it.
///
/// Its height is known once it is laid out, so the first frame of it is empty
/// and the ones after that open it.
#[derive(IntoElement)]
pub(super) struct Unfolds<E: IntoElement + 'static> {
    id: ElementId,
    inner: E,
}

impl<E: IntoElement + 'static> Unfolds<E> {
    /// `id` tells two of them apart. What was there in the frame before does
    /// not unfold again.
    pub fn new(id: impl Into<ElementId>, inner: E) -> Self {
        Self {
            id: id.into(),
            inner,
        }
    }
}

/// How far something is unfolded.
struct Unfolding {
    began: Option<(Instant, Duration)>,
    height: Pixels,
}

impl<E: IntoElement + 'static> RenderOnce for Unfolds<E> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let now = cx.background_executor().now();
        let time = time(Token::Short, window, cx);
        let state = window.use_keyed_state((self.id, "unfolds"), cx, |_, _| Unfolding {
            began: time.map(|time| (now, time)),
            height: px(0.),
        });
        let (began, height) = state.read_with(cx, |state, _| (state.began, state.height));
        let body = div().debug_selector(|| "fp-unfolds".into()).w_full();
        let Some((began, time)) = began else {
            return body.child(self.inner);
        };
        let elapsed = now.saturating_duration_since(began);
        if elapsed >= time {
            state.update(cx, |state, _| state.began = None);
            return body.child(self.inner);
        }
        window.request_animation_frame();
        let done = ease_out(elapsed.as_secs_f32() / time.as_secs_f32());
        body.h(height * done)
            .overflow_hidden()
            .on_children_prepainted(move |children, _, cx| {
                let Some(whole) = children.first() else {
                    return;
                };
                state.update(cx, |state, _| state.height = whole.size.height);
            })
            // As high as it will be, whatever there is room for now.
            .child(div().flex_none().w_full().child(self.inner))
    }
}
