//! The clock behind the copper thread: how long the copy FerrisPass made has
//! left, and when a view has to draw that again.
//!
//! A window that shows the thread keeps one [`CopyClock`] and observes it.
//! The clock follows the clipboard service and is notified:
//!
//! - when a copy is made, cleared or replaced;
//! - while a copy counts down, at most [`TIMER_THREAD_HZ`] times a second;
//! - once more when the thread has shown its end color long enough.
//!
//! With nothing copied it has no timer at all, and neither has it for a copy
//! the settings say to keep. While a copy counts down it asks the service
//! once a second whether the copy is still the newest thing on the
//! clipboard. If something else was copied, the thread goes away without its
//! end color, since FerrisPass did not clear anything. The clock only looks:
//! what is cleared and when is the service's to decide.
//!
//! A view that is drawn does not wait for that second. [`CopyClock::shown`]
//! asks the service each time, and answers for the thread and for "Clear
//! now" at once, so the two never disagree: when a copy is no longer ours,
//! both are gone with the same frame, also for a copy that is kept.

use std::time::{Duration, Instant};

use gpui::{App, Context, Entity, Subscription, Task};

use super::clipboard::{ClipboardEvent, ClipboardService, Countdown};
use crate::ui::ds::components::ThreadState;
use crate::ui::ds::motion::{HOLD_THREAD_END, TIMER_THREAD_HZ};

/// Between two redraws of the thread, rounded up, so that a second never
/// holds more than `TIMER_THREAD_HZ` of them.
const TICK: Duration = Duration::from_millis(1000_u64.div_ceil(TIMER_THREAD_HZ as u64));

/// Follows the copy of the clipboard service for a view that shows it.
pub struct CopyClock {
    service: Entity<ClipboardService>,
    phase: Phase,
    /// Ticks while a copy counts down, or waits for the end of the end
    /// color. Replacing it stops the last one.
    timer: Option<Task<()>>,
    _subscription: Subscription,
}

/// What the thread shows, without the time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// No copy of ours, or one that something newer has replaced.
    Idle,
    /// A copy that stays until the app locks.
    Kept,
    Running(Countdown),
    Cleared,
}

impl Phase {
    fn holds_a_copy(self) -> bool {
        matches!(self, Self::Kept | Self::Running(_))
    }
}

/// What a view shows of the copy, read once for a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CopyShown {
    /// Whether a copy of ours is on the clipboard now, for "Clear now".
    pub held: bool,
    /// The thread. It runs only while `held`.
    pub thread: ThreadState,
}

impl CopyShown {
    /// The seconds until the copy is cleared, if it will be.
    pub fn seconds(self) -> Option<u64> {
        match self.thread {
            ThreadState::Running { seconds, .. } => Some(seconds),
            ThreadState::Idle | ThreadState::Cleared => None,
        }
    }
}

impl CopyClock {
    /// A clock that starts with the copy the service holds now, if any.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let service = ClipboardService::handle(cx);
        let subscription = cx.subscribe(&service, |clock, _, event, cx| match event {
            ClipboardEvent::Written { .. } => clock.follow(cx),
            ClipboardEvent::Cleared => clock.show_end(cx),
            ClipboardEvent::Replaced => clock.stop(cx),
        });
        let mut clock = Self {
            service,
            phase: Phase::Idle,
            timer: None,
            _subscription: subscription,
        };
        clock.follow(cx);
        clock
    }

    /// What to show of the copy now. It asks the clipboard for its change
    /// count and never for what is on it.
    pub fn shown(&self, cx: &App) -> CopyShown {
        let now = cx.background_executor().now();
        let held = self.phase.holds_a_copy() && self.service.read(cx).copy_is_current();
        let thread = match self.phase {
            Phase::Running(countdown) if held => ThreadState::Running {
                share: countdown.share_left(now),
                seconds: whole_seconds(&countdown, now),
            },
            Phase::Idle | Phase::Kept | Phase::Running(_) => ThreadState::Idle,
            Phase::Cleared => ThreadState::Cleared,
        };
        CopyShown { held, thread }
    }

    /// Clears the copy now, if it is still ours.
    pub fn clear_now(&self, cx: &mut App) {
        self.service
            .update(cx, |service, cx| service.clear_owned(cx));
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let service = self.service.read(cx);
        self.phase = match service.countdown() {
            _ if !service.copy_is_current() => Phase::Idle,
            Some(countdown) => Phase::Running(countdown),
            None => Phase::Kept,
        };
        self.timer = matches!(self.phase, Phase::Running(_)).then(|| {
            cx.spawn(async move |clock, cx| {
                for tick in 1_u32.. {
                    cx.background_executor().timer(TICK).await;
                    let goes_on = clock.update(cx, |clock, cx| {
                        let gone = tick % TIMER_THREAD_HZ == 0
                            && !clock.service.read(cx).copy_is_current();
                        if gone {
                            clock.phase = Phase::Idle;
                        }
                        cx.notify();
                        !gone
                    });
                    if !goes_on.unwrap_or(false) {
                        break;
                    }
                }
            })
        });
        cx.notify();
    }

    fn show_end(&mut self, cx: &mut Context<Self>) {
        // The service holds no copy any more, so only the clock knows whether
        // the thread was there to end.
        if !self.phase.holds_a_copy() {
            return self.stop(cx);
        }
        self.phase = Phase::Cleared;
        self.timer = Some(cx.spawn(async move |clock, cx| {
            cx.background_executor().timer(HOLD_THREAD_END).await;
            let _ = clock.update(cx, |clock, cx| {
                clock.phase = Phase::Idle;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.timer = None;
        self.phase = Phase::Idle;
        cx.notify();
    }
}

/// The seconds left as a person counts them: 6.2 seconds is 7.
fn whole_seconds(countdown: &Countdown, now: Instant) -> u64 {
    let left = countdown.left(now);
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{AppContext as _, TestAppContext};
    use zeroize::Zeroizing;

    use super::*;
    use crate::clipboard::AccessBehavior;
    use crate::clipboard::fake::FakePasteboard;

    const SECOND: Duration = Duration::from_secs(1);
    const TEN_SECONDS: Duration = Duration::from_secs(10);

    struct Bench {
        pasteboard: FakePasteboard,
        service: Entity<ClipboardService>,
        clock: Entity<CopyClock>,
        redraws: Rc<Cell<usize>>,
    }

    fn bench(cx: &mut TestAppContext) -> Bench {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let redraws = Rc::new(Cell::new(0));
        let (service, clock) = cx.update(|cx| {
            let service = ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
            let clock = cx.new(CopyClock::new);
            let redraws = redraws.clone();
            cx.observe(&clock, move |_, _| redraws.set(redraws.get() + 1))
                .detach();
            (service, clock)
        });
        cx.run_until_parked();
        redraws.set(0);
        Bench {
            pasteboard,
            service,
            clock,
            redraws,
        }
    }

    impl Bench {
        fn copy(&self, cx: &mut TestAppContext, clear_after: Option<Duration>) {
            self.service.update(cx, |service, cx| {
                let secret = Zeroizing::new("secret".to_string());
                service.write_secret(secret, clear_after, cx).expect("copy");
            });
            cx.run_until_parked();
        }

        fn shown(&self, cx: &mut TestAppContext) -> CopyShown {
            self.clock.read_with(cx, |clock, cx| clock.shown(cx))
        }

        fn thread(&self, cx: &mut TestAppContext) -> ThreadState {
            self.shown(cx).thread
        }

        fn has_copy(&self, cx: &mut TestAppContext) -> bool {
            self.shown(cx).held
        }

        /// How often the clock asked to be drawn again while `time` passed.
        /// The time passes in small steps, as it does outside a test.
        fn redraws_in(&self, cx: &mut TestAppContext, time: Duration) -> usize {
            self.redraws.set(0);
            let step = Duration::from_millis(4);
            let mut passed = Duration::ZERO;
            while passed < time {
                cx.executor().advance_clock(step);
                cx.run_until_parked();
                passed += step;
            }
            self.redraws.get()
        }
    }

    /// The thread is drawn at most twelve times a second while a copy counts
    /// down, and never while nothing is copied, before a copy and after it.
    /// A copy that is kept has no thread and draws nothing either.
    #[gpui::test]
    fn the_thread_is_drawn_twelve_times_a_second_at_most_and_never_when_idle(
        cx: &mut TestAppContext,
    ) {
        let bench = bench(cx);
        assert_eq!(bench.thread(cx), ThreadState::Idle);
        assert_eq!(bench.redraws_in(cx, TEN_SECONDS), 0, "nothing copied");

        bench.copy(cx, Some(TEN_SECONDS));
        for second in 0..9 {
            let redraws = bench.redraws_in(cx, SECOND);
            assert!((10..=12).contains(&redraws), "second {second}: {redraws}");
        }
        bench.redraws_in(cx, SECOND + HOLD_THREAD_END);
        assert_eq!(bench.thread(cx), ThreadState::Idle);
        assert_eq!(bench.redraws_in(cx, TEN_SECONDS), 0, "after the copy");

        bench.copy(cx, None);
        assert_eq!(bench.thread(cx), ThreadState::Idle);
        assert!(bench.has_copy(cx));
        assert_eq!(bench.redraws_in(cx, TEN_SECONDS), 0, "a copy that is kept");
    }

    /// The thread shows the share of the time that is left and the seconds a
    /// person counts, then its end color, then nothing.
    #[gpui::test]
    fn the_thread_runs_out_with_the_copy_and_shows_that_it_was_cleared(cx: &mut TestAppContext) {
        let bench = bench(cx);
        bench.copy(cx, Some(TEN_SECONDS));
        assert_eq!(
            bench.thread(cx),
            ThreadState::Running {
                share: 1.,
                seconds: 10
            }
        );
        cx.executor().advance_clock(Duration::from_millis(2500));
        let ThreadState::Running { share, seconds } = bench.thread(cx) else {
            panic!("the copy still counts down");
        };
        assert!((share - 0.75).abs() < 0.01, "{share}");
        assert_eq!(seconds, 8);

        cx.executor().advance_clock(Duration::from_millis(7600));
        cx.run_until_parked();
        assert_eq!(bench.pasteboard.ledger().clears, 1);
        assert_eq!(bench.thread(cx), ThreadState::Cleared);
        assert!(!bench.has_copy(cx));
        cx.executor().advance_clock(HOLD_THREAD_END);
        cx.run_until_parked();
        assert_eq!(bench.thread(cx), ThreadState::Idle);
    }

    /// Clear now clears the copy at once and shows the end color.
    #[gpui::test]
    fn clear_now_clears_at_once(cx: &mut TestAppContext) {
        let bench = bench(cx);
        bench.copy(cx, Some(TEN_SECONDS));
        cx.update(|cx| {
            let clock = bench.clock.clone();
            clock.update(cx, |clock, cx| clock.clear_now(cx));
        });
        cx.run_until_parked();
        assert_eq!(bench.pasteboard.ledger().clears, 1);
        assert_eq!(bench.thread(cx), ThreadState::Cleared);
    }

    /// Once something else is copied, the thread and "Clear now" go within a
    /// second, without the end color: FerrisPass cleared nothing.
    #[gpui::test]
    fn the_thread_goes_when_something_else_is_copied(cx: &mut TestAppContext) {
        let bench = bench(cx);
        bench.copy(cx, Some(TEN_SECONDS));
        bench.pasteboard.foreign_write("a note");
        bench.redraws_in(cx, SECOND + TICK);
        assert_eq!(bench.thread(cx), ThreadState::Idle);
        assert!(!bench.has_copy(cx));
        assert_eq!(bench.redraws_in(cx, SECOND), 0);

        // The service finds out at the deadline, and still nothing shows.
        cx.executor().advance_clock(TEN_SECONDS);
        cx.run_until_parked();
        assert_eq!(bench.thread(cx), ThreadState::Idle);
        assert_eq!(bench.pasteboard.ledger().clears, 0);
        assert_eq!(bench.pasteboard.ledger().content_reads, 0);
    }

    /// The thread and "Clear now" say the same in every frame: from the
    /// moment something else is copied, before the clock has looked again,
    /// neither is there.
    #[gpui::test]
    fn the_thread_and_clear_now_go_with_the_same_frame(cx: &mut TestAppContext) {
        let bench = bench(cx);
        bench.copy(cx, Some(TEN_SECONDS));
        let shown = bench.shown(cx);
        assert!(shown.held);
        assert_eq!(shown.seconds(), Some(10));
        bench.pasteboard.foreign_write("a note");
        assert_eq!(bench.shown(cx), CopyShown::default());
        assert_eq!(bench.shown(cx).seconds(), None);
    }

    /// "Clear now" goes with a copy that is kept as well, though no timer
    /// looks after it: whether it is still ours is asked when it is drawn.
    #[gpui::test]
    fn clear_now_goes_when_a_kept_copy_is_replaced(cx: &mut TestAppContext) {
        let bench = bench(cx);
        bench.copy(cx, None);
        assert!(bench.has_copy(cx));
        bench.pasteboard.foreign_write("a note");
        assert!(!bench.has_copy(cx));
        assert_eq!(bench.pasteboard.ledger().content_reads, 0);
    }

    /// A clock made while a copy counts down, as when the panel opens again,
    /// shows it where it is.
    #[gpui::test]
    fn a_new_clock_takes_up_a_copy_that_is_there(cx: &mut TestAppContext) {
        let bench = bench(cx);
        bench.copy(cx, Some(TEN_SECONDS));
        cx.executor().advance_clock(TEN_SECONDS / 2);
        let second = cx.update(|cx| cx.new(CopyClock::new));
        let ThreadState::Running { share, seconds } =
            second.read_with(cx, |clock, cx| clock.shown(cx).thread)
        else {
            panic!("the copy still counts down");
        };
        assert!((share - 0.5).abs() < 0.01, "{share}");
        assert_eq!(seconds, 5);
    }
}
