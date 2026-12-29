//! A line that counts down by itself.
//!
//! The parts keep no time: they show the seconds they are given. Somebody has
//! to draw them again while a countdown runs, and that must not be the
//! window, since the list beside it did not change. [`LiveLine`] is a view of
//! its own around one part. It draws the part again at the rate it is given,
//! and stops for good when the time is up. At rest it sets no timer.
//!
//! GPUI draws a view that changed and the views it stands in, so the window
//! puts its list, its sidebar and its entry into views of their own and
//! caches them with `Entity::cached` while no assistive technology runs. Then
//! a tick in the entry reaches the line and the entry around it, and neither
//! the list nor the sidebar.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, Render, Task, Window, div,
    prelude::*,
};

/// How often a line with seconds and a ring is drawn, the rate of the code
/// ring.
const RING_RATE: Duration = Duration::from_millis(100);

/// What a line is drawn from: the time that is left.
type Draw = Rc<dyn Fn(Duration, &mut Window, &mut App) -> AnyElement>;

/// One part that counts down and draws only itself.
pub struct LiveLine {
    until: Instant,
    rate: Duration,
    draw: Draw,
    timer: Option<Task<()>>,
}

impl LiveLine {
    /// A line that is drawn once a second until `until`, for words such as
    /// "Copied, 7 s left".
    pub fn seconds(
        until: Instant,
        draw: impl Fn(Duration, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        Self::new(until, Duration::from_secs(1), draw, cx)
    }

    /// A line that is drawn ten times a second until `until`, for the ring of
    /// a one-time code.
    pub fn ring(
        until: Instant,
        draw: impl Fn(Duration, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        Self::new(until, RING_RATE, draw, cx)
    }

    fn new(
        until: Instant,
        rate: Duration,
        draw: impl Fn(Duration, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|_| Self {
            until,
            rate,
            draw: Rc::new(draw),
            timer: None,
        })
    }

    /// The time runs until `until` from now on, such as for the next code.
    pub fn restart(&mut self, until: Instant, cx: &mut Context<Self>) {
        self.until = until;
        self.timer = None;
        cx.notify();
    }

    fn left(&self, cx: &App) -> Duration {
        self.until
            .saturating_duration_since(cx.background_executor().now())
    }

    /// How long until the line changes: to the next step of `rate`, counted
    /// back from the end, so that the seconds change when they do.
    fn next(left: Duration, rate: Duration) -> Duration {
        let over = left.as_nanos() % rate.as_nanos();
        if over == 0 {
            rate
        } else {
            Duration::from_nanos(u64::try_from(over).unwrap_or(u64::MAX))
        }
    }
}

impl Render for LiveLine {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let left = self.left(cx);
        if left.is_zero() {
            self.timer = None;
        } else if self.timer.is_none() {
            let wait = Self::next(left, self.rate);
            self.timer = Some(cx.spawn(async move |line, cx| {
                cx.background_executor().timer(wait).await;
                let _ = line.update(cx, |line, cx| {
                    line.timer = None;
                    cx.notify();
                });
            }));
        }
        let draw = self.draw.clone();
        div().w_full().child(draw(left, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::*;

    /// A line that counts down is drawn once for each of its seconds, and
    /// what stands beside it in a view of its own that is cached is not. When
    /// the time is up, nothing is drawn any more.
    #[gpui::test]
    fn a_countdown_draws_only_its_own_line(cx: &mut TestAppContext) {
        struct Beside(Rc<Cell<usize>>);
        impl Render for Beside {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.0.set(self.0.get() + 1);
                div()
            }
        }
        let shown: Rc<RefCell<Vec<u64>>> = Rc::default();
        let beside = Rc::new(Cell::new(0));
        let (seconds, count) = (shown.clone(), beside.clone());
        let views = Rc::new(RefCell::new(None));
        let cx = probe::window(cx, move |_, cx| {
            let mut views = views.borrow_mut();
            let (line, other) = views.get_or_insert_with(|| {
                let seconds = seconds.clone();
                let until = cx.background_executor().now() + Duration::from_millis(3500);
                let line = LiveLine::seconds(
                    until,
                    move |left, _, _| {
                        seconds.borrow_mut().push(left.as_millis() as u64);
                        div().into_any_element()
                    },
                    cx,
                );
                let count = count.clone();
                (line, cx.new(|_| Beside(count)))
            });
            div()
                .child(line.clone())
                .child(gpui::AnyView::from(other.clone()).cached(gpui::StyleRefinement::default()))
                .into_any_element()
        });
        shown.borrow_mut().clear();
        let before = beside.get();
        for _ in 0..80 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        assert_eq!(
            *shown.borrow(),
            [3000, 2000, 1000, 0],
            "once a second, then never"
        );
        assert_eq!(beside.get(), before, "what stands beside it is not drawn");
    }

    #[test]
    fn the_next_step_is_counted_from_the_end() {
        let ms = Duration::from_millis;
        assert_eq!(LiveLine::next(ms(3500), ms(1000)), ms(500));
        assert_eq!(LiveLine::next(ms(3000), ms(1000)), ms(1000));
        assert_eq!(LiveLine::next(ms(40), ms(100)), ms(40));
    }
}
