//! The idle clock behind the auto-lock. There is one for the whole app, not
//! one per window.
//!
//! Activity is input the user gives FerrisPass, and each kind has a name in
//! [`ActivitySource`]: input in a FerrisPass window, keys and clicks in the
//! quick access panel, a global shortcut, a click on the menu bar item, and
//! what an accessibility aid does with an element. The rules:
//!
//! - Only those sources move the clock, and the auto-lock task when it
//!   starts (the last rule). Calls to [`touch`] and [`touch_at`] name their source, and
//!   `activity_is_touched_only_where_listed` in `tests/architecture.rs`
//!   holds the files allowed to call it, with the source each one names, and
//!   each call of [`reset`], with the function it is in. A new caller is a
//!   new line in one of those lists.
//! - Background work never moves it: sync, the TOTP tick, favicon downloads,
//!   the update check, launch cleanup, and the auto-lock check itself, which
//!   only reads it.
//! - Nothing outside the process reaches it. No function here turns an event
//!   from another app into a [`touch`], and a global shortcut counts when it
//!   is pressed, not while it is registered. The pointer passing over a
//!   FerrisPass window while another app is in front is not input either.
//!   VoiceOver or Voice Control is another program, but a press of it is meant
//!   for FerrisPass, as a click is. macOS lets only programs do that which the
//!   user has allowed to control the Mac, and those can click as well.
//! - The clock runs on wall-clock time ([`SystemTime`]), not [`Instant`],
//!   because `Instant` stops while the Mac sleeps and hours asleep would
//!   count as no idle time at all. A clock that jumps backwards makes the
//!   lock due at once rather than postponing it.
//! - The auto-lock task sets the baseline when it starts ([`reset`]), so a
//!   vault opened after a long pause is not locked on the first check.
//! - While an entry has changes that nobody has saved, the Mac's idle time
//!   can hold off the lock as well ([`lock_is_due_with`]). It does not move
//!   this clock, so the clipboard and all the rest go by it as before.
//! - An open menu holds up the checks, and the first thing somebody does who
//!   comes back sets both clocks to nothing. So a check that comes late counts
//!   the longest break since the one before as well ([`check`]). What is late
//!   and how long a break was goes by a clock that nobody can set
//!   ([`Steady`]): setting the time of the Mac makes no break, and sleep locks
//!   by itself.
//!
//! [`Instant`]: std::time::Instant

use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use super::lock::IDLE_CHECK_SECS;
use crate::platform::system_idle::IdleError;

/// Where input that counts as activity comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivitySource {
    /// A key press, a click or a scroll in a FerrisPass window, or the
    /// pointer moving over one while it is in front.
    WindowInput,
    /// A key press or a click in the quick access panel.
    Panel,
    /// A global shortcut, at the moment it is pressed.
    Hotkey,
    /// A click on the menu bar item.
    StatusItem,
    /// VoiceOver, Voice Control or another accessibility aid presses, opens or
    /// steps something in a window or in quick access. GPUI makes neither a
    /// click nor a key press of it.
    Aid,
}

/// Note input from `source` now.
///
/// The clock does not tell the sources apart. The argument is there so that
/// every caller says where its input comes from, which is what the list of
/// call sites in `tests/architecture.rs` is checked against.
pub fn touch(_source: ActivitySource) {
    with_clock(|clock| clock.touch(SystemTime::now(), Steady::now()));
}

/// Record a queued click at the time it occurred. A delayed event must
/// neither give the vault a new interval nor replace a more recent input
/// or unlock baseline. Preserve a future baseline for the clock rollback check.
pub(super) fn touch_at(_source: ActivitySource, at: SystemTime) {
    let waited = SystemTime::now().duration_since(at).unwrap_or_default();
    let steady = Steady::now().before(waited);
    with_clock(|clock| clock.touch(clock.last_input.max(at), steady));
}

/// Start counting idle time from `now`, whatever came before. The auto-lock
/// task calls this when it starts. Nothing else in the app may: a reset holds
/// off the lock just as input does.
pub fn reset(now: SystemTime) {
    with_clock(|clock| {
        *clock = Clock {
            last_input: now,
            unseen: None,
        }
    });
}

/// How long the app has been idle at `now`. A `now` before the last input,
/// which only a clock that went backwards produces, reads as
/// [`Duration::MAX`], so the lock is due instead of postponed.
pub fn idle_for(now: SystemTime) -> Duration {
    with_clock(|clock| clock.idle_for(now))
}

/// Whether the auto-lock is due after `idle`. `threshold` is the setting;
/// `None` means the auto-lock is off.
pub fn lock_is_due(idle: Duration, threshold: Option<Duration>) -> bool {
    threshold.is_some_and(|threshold| idle >= threshold)
}

/// For how long after the last input in FerrisPass what somebody does in
/// other apps can keep the vaults open for an entry that is not saved.
pub const LONGEST_FOR_CHANGES: Duration = Duration::from_secs(60 * 60);

/// Whether the auto-lock is due when the user may also have chosen to lock
/// after the Mac has been idle. `app_idle` is this clock, `mac_idle` what
/// `platform::system_idle::idle_for` reported, both as [`check`] gives them.
/// `has_changes` asks whether somebody has typed something into an entry that is
/// not saved, and only if the answer counts. Nothing of it is lost at a lock, but
/// a lock is in their way while they look something up. The thresholds are the
/// two settings, `None` meaning off.
///
/// - Without a Mac threshold and without such changes this is [`lock_is_due`]
///   with the app's clock and the app's threshold.
/// - Without a Mac threshold and with such changes, the Mac has to be idle for
///   the app's threshold as well: somebody looks something up for the entry.
///   That ends [`LONGEST_FOR_CHANGES`] after the last input in FerrisPass. If
///   macOS cannot say, the app's clock counts alone.
/// - With a Mac threshold, only the Mac's idle time counts, against that
///   threshold. The app's clock and threshold play no part, nor do changes.
/// - With a Mac threshold and no reading from macOS (an error of any kind),
///   the app's clock counts, against the Mac threshold. An error never
///   postpones the lock, so with the Mac threshold set there is no reading on
///   which the lock is never due.
///
/// A clock that went backwards reads as [`Duration::MAX`] in `app_idle` and
/// makes the lock due wherever the app's clock counts.
pub fn lock_is_due_with(
    app_idle: Duration,
    mac_idle: Result<Duration, IdleError>,
    has_changes: impl FnOnce() -> bool,
    app_threshold: Option<Duration>,
    mac_threshold: Option<Duration>,
) -> bool {
    if let Some(mac_threshold) = mac_threshold {
        return mac_idle.unwrap_or(app_idle) >= mac_threshold;
    }
    if !lock_is_due(app_idle, app_threshold) {
        return false;
    }
    if app_idle >= LONGEST_FOR_CHANGES || !has_changes() {
        return true;
    }
    lock_is_due(mac_idle.unwrap_or(app_idle), app_threshold)
}

/// How long after a check the next one has to have come. The timer is not
/// exact, so this is more than the time between two.
pub const LATE: Duration = Duration::from_secs(3 * IDLE_CHECK_SECS);

/// How long nobody was there, as far as a check can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Idle {
    pub app: Duration,
    pub mac: Result<Duration, IdleError>,
}

/// A time on the clock that only runs forward. It begins long before the Mac was
/// switched on: an [`Instant`] cannot go back further than that, and somebody can
/// have been away for longer than the Mac has been awake.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Steady(Duration);

impl Steady {
    pub fn now() -> Self {
        const CENTURY: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        Self(CENTURY + START.elapsed())
    }

    fn before(self, by: Duration) -> Self {
        Self(self.0.saturating_sub(by))
    }

    fn since(self, earlier: Self) -> Duration {
        self.0.saturating_sub(earlier.0)
    }

    #[cfg(test)]
    fn after(self, by: Duration) -> Self {
        Self(self.0 + by)
    }
}

/// A look at both clocks, `now` on the wall and `steady` on the one that nobody
/// can set. `mac_idle` is what macOS says.
///
/// While the checks come on time, the answer is what the clocks say. If
/// somebody goes away with a menu open, no check comes, and the click with
/// which somebody comes back sets the clocks to nothing. So an input that comes
/// later than [`LATE`] after the last check ends a break that no check has seen.
/// The next one counts the longest of these as well, each from one input to the
/// next. An input that comes sooner ends none, as between two checks on time:
/// whoever is back by then is there, whatever holds up the next check.
///
/// Input in FerrisPass is input on the Mac too, and so is an unlock, also where
/// macOS does not count it. Of the input in other apps
/// macOS names only the last one, so a late check knows of none before that.
pub fn check(now: SystemTime, steady: Steady, mac_idle: Result<Duration, IdleError>) -> Idle {
    with_clock(|clock| clock.check(now, steady, mac_idle))
}

/// As if so much time had gone by without a check and without input.
#[cfg(test)]
pub(crate) fn time_passes(by: Duration) {
    with_clock(|clock| {
        clock.last_input -= by;
        if let Some(unseen) = &mut clock.unseen {
            unseen.last_check = unseen.last_check.before(by);
            for breaks in [&mut unseen.app, &mut unseen.mac] {
                breaks.last_input = breaks.last_input.before(by);
                breaks.longest = breaks.longest.map(|end| end.before(by));
            }
        }
    });
}

struct Clock {
    /// The time of the last input. It starts at the epoch, so a clock that was
    /// never set reads as idle for decades and the lock is due, not held off.
    last_input: SystemTime,
    /// What there was since the last check. `None` before the first one.
    unseen: Option<Unseen>,
}

/// On the steady clock. It stands still while the Mac sleeps, but sleep locks
/// by itself.
struct Unseen {
    last_check: Steady,
    app: Breaks,
    mac: Breaks,
}

impl Clock {
    const NEVER_SET: Self = Self {
        last_input: SystemTime::UNIX_EPOCH,
        unseen: None,
    };

    fn idle_for(&self, now: SystemTime) -> Duration {
        now.duration_since(self.last_input).unwrap_or(Duration::MAX)
    }

    fn touch(&mut self, at: SystemTime, steady: Steady) {
        self.last_input = at;
        if let Some(unseen) = &mut self.unseen {
            unseen.app.end_with(steady, unseen.last_check);
            unseen.mac.end_with(steady, unseen.last_check);
        }
    }

    fn check(
        &mut self,
        now: SystemTime,
        steady: Steady,
        mac_idle: Result<Duration, IdleError>,
    ) -> Idle {
        let app_idle = self.idle_for(now);
        let unseen = self.unseen.get_or_insert_with(|| {
            let nothing = Breaks::none_since(steady.before(app_idle));
            Unseen {
                last_check: steady,
                app: nothing,
                mac: nothing,
            }
        });
        if let Ok(idle) = mac_idle {
            (unseen.mac).end_with(steady.before(idle), unseen.last_check);
        }
        // Setting the clock on the wall back does not shorten the one, and input
        // that macOS does not count, a finger on the sensor or a spoken command,
        // ends the other.
        let app_idle = app_idle.max(steady.since(unseen.app.last_input));
        let mac_since = steady.since(unseen.mac.last_input);
        let idle = Idle {
            app: app_idle.max(unseen.app.longest()),
            mac: mac_idle.map(|idle| idle.min(mac_since).max(unseen.mac.longest())),
        };
        *unseen = Unseen {
            last_check: steady,
            app: Breaks::none_since(unseen.app.last_input),
            mac: Breaks::none_since(unseen.mac.last_input),
        };
        idle
    }
}

/// The breaks between the inputs on one clock.
#[derive(Clone, Copy)]
struct Breaks {
    last_input: Steady,
    /// The longest one that no check has seen, from one input to the next.
    longest: [Steady; 2],
}

impl Breaks {
    fn none_since(last_input: Steady) -> Self {
        Self {
            last_input,
            longest: [last_input; 2],
        }
    }

    fn longest(&self) -> Duration {
        length(self.longest)
    }

    /// There was input at `at`.
    fn end_with(&mut self, at: Steady, last_check: Steady) {
        let was_due = at.since(last_check) > LATE;
        let [start, end] = self.longest;
        if at >= self.last_input {
            if was_due {
                self.longest = longer(self.longest, [self.last_input, at]);
            }
            self.last_input = at;
        } else if start < at && at < end {
            // A click that waited in a queue: somebody was there in between.
            let rest = [at, end];
            self.longest = if was_due {
                longer([start, at], rest)
            } else {
                rest
            };
        }
    }
}

fn length([start, end]: [Steady; 2]) -> Duration {
    end.since(start)
}

fn longer(one: [Steady; 2], other: [Steady; 2]) -> [Steady; 2] {
    if length(one) >= length(other) {
        one
    } else {
        other
    }
}

#[cfg(not(test))]
fn with_clock<R>(f: impl FnOnce(&mut Clock) -> R) -> R {
    static CLOCK: Mutex<Clock> = Mutex::new(Clock::NEVER_SET);
    f(&mut CLOCK.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Unit tests run side by side in one process, each on a thread of its own,
/// and the GPUI test executor runs a test's tasks on that thread. With one
/// clock per thread, a test that types into its window cannot reset the clock
/// another test is watching. Integration tests and the app use the static;
/// `tests/idle_clock.rs` checks it.
#[cfg(test)]
fn with_clock<R>(f: impl FnOnce(&mut Clock) -> R) -> R {
    thread_local! {
        static CLOCK: Mutex<Clock> = const { Mutex::new(Clock::NEVER_SET) };
    }
    CLOCK.with(|clock| f(&mut clock.lock().unwrap_or_else(PoisonError::into_inner)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOUR_MINUTES: Duration = Duration::from_secs(240);

    /// Every source, for the tests that go through them all. A new variant
    /// stops `only_listed_sources_exist` from compiling until it gets an arm
    /// in its `match`, but that arm does not add it here. Add it here too, or
    /// `touch_resets_idle` never tries it; nothing checks that second step.
    const ALL_SOURCES: [ActivitySource; 5] = [
        ActivitySource::WindowInput,
        ActivitySource::Panel,
        ActivitySource::Hotkey,
        ActivitySource::StatusItem,
        ActivitySource::Aid,
    ];

    fn minutes_ago(minutes: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(minutes * 60)
    }

    #[test]
    fn lock_is_due_at_threshold() {
        assert!(!lock_is_due(
            FOUR_MINUTES - Duration::from_secs(1),
            Some(FOUR_MINUTES)
        ));
        assert!(lock_is_due(FOUR_MINUTES, Some(FOUR_MINUTES)));
        assert!(lock_is_due(
            FOUR_MINUTES + Duration::from_secs(1),
            Some(FOUR_MINUTES)
        ));
    }

    #[test]
    fn lock_is_due_when_clock_goes_backwards() {
        let now = SystemTime::now();
        reset(now);
        let earlier = now - Duration::from_secs(60);
        let idle = idle_for(earlier);
        assert_eq!(idle, Duration::MAX, "a clock that went back reads as idle");
        assert!(lock_is_due(idle, Some(FOUR_MINUTES)));
        assert!(lock_is_due(idle, Some(Duration::from_secs(u64::MAX))));
    }

    #[test]
    fn lock_never_due_without_threshold() {
        assert!(!lock_is_due(Duration::ZERO, None));
        assert!(!lock_is_due(FOUR_MINUTES, None));
        assert!(!lock_is_due(Duration::MAX, None));
    }

    #[test]
    fn touch_resets_idle() {
        for source in ALL_SOURCES {
            reset(minutes_ago(10));
            assert!(idle_for(SystemTime::now()) >= Duration::from_secs(600));
            touch(source);
            let idle = idle_for(SystemTime::now());
            assert!(idle < Duration::from_secs(60), "{source:?} left {idle:?}");
        }
    }

    #[test]
    fn only_listed_sources_exist() {
        // No `_` arm, so this test does not compile with a source the `match`
        // leaves out. A new source needs its arm here, a place in
        // `ALL_SOURCES` (the arm alone does not put it there) and its call
        // sites in tests/architecture.rs.
        let mut seen = [false; ALL_SOURCES.len()];
        for source in ALL_SOURCES {
            let slot = match source {
                ActivitySource::WindowInput => 0,
                ActivitySource::Panel => 1,
                ActivitySource::Hotkey => 2,
                ActivitySource::StatusItem => 3,
                ActivitySource::Aid => 4,
            };
            assert!(!seen[slot], "{source:?} is listed twice");
            seen[slot] = true;
        }
        assert!(seen.iter().all(|&listed| listed));
    }

    #[test]
    fn reading_the_clock_does_not_reset_it() {
        let last = minutes_ago(10);
        reset(last);
        let now = SystemTime::now();
        let idle = now.duration_since(last).unwrap();
        assert_eq!(idle_for(now), idle);
        assert!(lock_is_due(idle_for(now), Some(FOUR_MINUTES)));
        assert_eq!(idle_for(now), idle, "reading the clock moved it");
    }

    #[test]
    fn reset_moves_the_baseline_both_ways() {
        let now = SystemTime::now();
        reset(now);
        assert_eq!(idle_for(now), Duration::ZERO);
        reset(now - FOUR_MINUTES);
        assert_eq!(idle_for(now), FOUR_MINUTES);
    }

    #[test]
    fn a_clock_never_set_reads_as_idle() {
        // On a thread of its own: this one may have run other tests before.
        let idle = std::thread::spawn(|| idle_for(SystemTime::now()));
        let idle = idle.join().expect("it only reads the clock");
        assert!(lock_is_due(idle, Some(FOUR_MINUTES)));
    }

    const FIFTEEN_MINUTES: Duration = Duration::from_secs(15 * 60);

    fn minutes(minutes: u64) -> Duration {
        Duration::from_secs(minutes * 60)
    }

    #[test]
    fn mac_idle_wins_when_the_alternative_is_set() {
        // Ten minutes away from FerrisPass would lock with the app's clock,
        // but the Mac was in use two minutes ago.
        assert!(lock_is_due(minutes(10), Some(FOUR_MINUTES)));
        assert!(!lock_is_due_with(
            minutes(10),
            Ok(minutes(2)),
            || false,
            Some(FOUR_MINUTES),
            Some(FIFTEEN_MINUTES)
        ));
        assert!(!lock_is_due_with(
            Duration::MAX,
            Ok(Duration::ZERO),
            || false,
            Some(FOUR_MINUTES),
            Some(FIFTEEN_MINUTES)
        ));
        // The Mac idle for fifteen minutes locks, whatever the app's clock
        // says.
        for app_idle in [Duration::ZERO, minutes(2), minutes(10)] {
            assert!(lock_is_due_with(
                app_idle,
                Ok(FIFTEEN_MINUTES),
                || false,
                Some(FOUR_MINUTES),
                Some(FIFTEEN_MINUTES)
            ));
            assert!(!lock_is_due_with(
                app_idle,
                Ok(FIFTEEN_MINUTES - Duration::from_secs(1)),
                || false,
                Some(FOUR_MINUTES),
                Some(FIFTEEN_MINUTES)
            ));
        }
        // The app's threshold may be off; the Mac's still applies.
        assert!(lock_is_due_with(
            Duration::ZERO,
            Ok(FIFTEEN_MINUTES),
            || false,
            None,
            Some(FIFTEEN_MINUTES)
        ));
    }

    #[test]
    fn an_unreadable_mac_idle_falls_back_to_the_app_clock_with_the_mac_threshold() {
        for error in [IdleError::Unsupported, IdleError::Invalid] {
            for app_threshold in [Some(FOUR_MINUTES), None] {
                assert!(
                    !lock_is_due_with(
                        minutes(14),
                        Err(error),
                        || false,
                        app_threshold,
                        Some(FIFTEEN_MINUTES)
                    ),
                    "{error:?} with {app_threshold:?}: locked before the Mac threshold"
                );
                assert!(
                    lock_is_due_with(
                        FIFTEEN_MINUTES,
                        Err(error),
                        || false,
                        app_threshold,
                        Some(FIFTEEN_MINUTES)
                    ),
                    "{error:?} with {app_threshold:?}: an error postponed the lock"
                );
            }
        }
    }

    #[test]
    fn without_the_alternative_the_app_clock_rules() {
        let idles = [
            Duration::ZERO,
            minutes(2),
            FOUR_MINUTES - Duration::from_secs(1),
            FOUR_MINUTES,
            minutes(10),
            Duration::MAX,
        ];
        let readings = [
            Ok(Duration::ZERO),
            Ok(Duration::MAX),
            Err(IdleError::Unsupported),
            Err(IdleError::Invalid),
        ];
        for app_idle in idles {
            for app_threshold in [Some(FOUR_MINUTES), Some(FIFTEEN_MINUTES), None] {
                for mac_idle in readings {
                    assert_eq!(
                        lock_is_due_with(app_idle, mac_idle, || false, app_threshold, None),
                        lock_is_due(app_idle, app_threshold),
                        "{app_idle:?} against {app_threshold:?}, Mac {mac_idle:?}"
                    );
                }
            }
        }
    }

    const SECOND: Duration = Duration::from_secs(1);

    /// The lock of somebody who goes by FerrisPass, with an entry that is not
    /// saved.
    fn is_due_with_changes(
        app_idle: Duration,
        mac_idle: Result<Duration, IdleError>,
        threshold: Option<Duration>,
    ) -> bool {
        lock_is_due_with(app_idle, mac_idle, || true, threshold, None)
    }

    #[test]
    fn with_changes_both_have_to_be_idle() {
        let four = Some(FOUR_MINUTES);
        let [before, after] = [FOUR_MINUTES - SECOND, FOUR_MINUTES + SECOND];
        for (app_idle, mac_idle, is_due) in [
            (before, before, false),
            (before, FOUR_MINUTES, false),
            (before, Duration::MAX, false),
            (FOUR_MINUTES, Duration::ZERO, false),
            (FOUR_MINUTES, before, false),
            (FOUR_MINUTES, FOUR_MINUTES, true),
            (FOUR_MINUTES, after, true),
            (after, before, false),
            (after, FOUR_MINUTES, true),
            (minutes(30), before, false),
            (minutes(30), FOUR_MINUTES, true),
        ] {
            assert_eq!(
                is_due_with_changes(app_idle, Ok(mac_idle), four),
                is_due,
                "FerrisPass {app_idle:?}, the Mac {mac_idle:?}"
            );
            // Without changes FerrisPass's own clock is all there is.
            assert_eq!(
                lock_is_due_with(app_idle, Ok(mac_idle), || false, four, None),
                app_idle >= FOUR_MINUTES,
                "FerrisPass {app_idle:?}, the Mac {mac_idle:?}, no changes"
            );
        }
    }

    #[test]
    fn changes_hold_off_the_lock_for_an_hour() {
        // The settings say so in words.
        assert_eq!(LONGEST_FOR_CHANGES, minutes(60));
        for threshold in [minutes(1), FOUR_MINUTES, FIFTEEN_MINUTES] {
            let is_due = |app_idle| is_due_with_changes(app_idle, Ok(SECOND), Some(threshold));
            assert!(!is_due(minutes(60) - SECOND), "{threshold:?}");
            assert!(is_due(minutes(60)), "{threshold:?}");
            assert!(is_due(minutes(60) + SECOND), "{threshold:?}");
        }
        // From an hour on the threshold is the end of it, as without changes.
        for threshold in [minutes(60), minutes(120)] {
            for busy in [Duration::ZERO, minutes(59)] {
                let is_due = |app_idle| is_due_with_changes(app_idle, Ok(busy), Some(threshold));
                assert!(!is_due(threshold - SECOND), "{threshold:?}");
                assert!(is_due(threshold), "{threshold:?}");
            }
        }
    }

    #[test]
    fn changes_never_wait_for_a_clock_that_is_wrong() {
        let four = Some(FOUR_MINUTES);
        for error in [IdleError::Unsupported, IdleError::Invalid] {
            assert!(!is_due_with_changes(
                FOUR_MINUTES - SECOND,
                Err(error),
                four
            ));
            assert!(is_due_with_changes(FOUR_MINUTES, Err(error), four));
        }
        let now = SystemTime::now();
        reset(now);
        let set_back = idle_for(now - SECOND);
        assert!(is_due_with_changes(set_back, Ok(Duration::ZERO), four));
    }

    #[test]
    fn changes_move_nothing_for_never_and_for_the_mac() {
        let idles = [Duration::ZERO, FOUR_MINUTES, FIFTEEN_MINUTES, Duration::MAX];
        for app_idle in idles {
            for mac_idle in idles.map(Ok).into_iter().chain([Err(IdleError::Invalid)]) {
                assert!(!is_due_with_changes(app_idle, mac_idle, None));
                for app_threshold in [None, Some(FOUR_MINUTES)] {
                    let is_due = |changes| {
                        let mac = Some(FIFTEEN_MINUTES);
                        lock_is_due_with(app_idle, mac_idle, || changes, app_threshold, mac)
                    };
                    assert_eq!(is_due(true), is_due(false), "{app_idle:?}, {mac_idle:?}");
                }
            }
        }
    }

    /// The entry form is looked through only when it can hold off a lock.
    #[test]
    fn nobody_asks_for_what_does_not_count() {
        let never = || -> bool { panic!("asked for changes") };
        let four = Some(FOUR_MINUTES);
        let no_reading = Err(IdleError::Unsupported);
        assert!(!lock_is_due_with(minutes(3), no_reading, never, four, None));
        assert!(lock_is_due_with(minutes(60), no_reading, never, four, None));
        assert!(!lock_is_due_with(minutes(9), no_reading, never, None, None));
        assert!(lock_is_due_with(
            minutes(4),
            no_reading,
            || false,
            four,
            None
        ));
        let mac = Some(FIFTEEN_MINUTES);
        assert!(lock_is_due_with(
            minutes(1),
            Ok(minutes(15)),
            never,
            four,
            mac
        ));
    }

    /// The two settings, and whether an entry has changes.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Setting {
        AppIdle,
        AppIdleWithChanges,
        MacIdle,
    }

    const ALL_SETTINGS: [Setting; 3] = [
        Setting::AppIdle,
        Setting::AppIdleWithChanges,
        Setting::MacIdle,
    ];

    /// Somebody at a Mac that locks after four minutes, second by second.
    struct Somebody {
        setting: Setting,
        clock: Clock,
        now: SystemTime,
        steady: Steady,
        last_on_the_mac: Steady,
        locked: bool,
    }

    impl Somebody {
        /// Has just used FerrisPass, and a check has just seen it.
        fn under(setting: Setting) -> Self {
            let (now, steady) = (SystemTime::now(), Steady::now());
            let mut clock = Clock::NEVER_SET;
            clock.touch(now, steady);
            let mut somebody = Self {
                setting,
                clock,
                now,
                steady,
                last_on_the_mac: steady,
                locked: false,
            };
            somebody.check();
            somebody
        }

        fn waits(&mut self, seconds: u64) -> &mut Self {
            self.now += SECOND * u32::try_from(seconds).unwrap();
            self.steady = self.steady.after(SECOND * u32::try_from(seconds).unwrap());
            self
        }

        /// Input that FerrisPass hears of.
        fn is_here(&mut self) -> &mut Self {
            self.clock.touch(self.now, self.steady);
            self.is_elsewhere()
        }

        /// Input that only macOS knows of.
        fn is_elsewhere(&mut self) -> &mut Self {
            self.last_on_the_mac = self.steady;
            self
        }

        fn idle(&mut self) -> Idle {
            let on_the_mac = self.steady.since(self.last_on_the_mac);
            self.clock.check(self.now, self.steady, Ok(on_the_mac))
        }

        fn check(&mut self) -> &mut Self {
            let idle = self.idle();
            let changes = self.setting == Setting::AppIdleWithChanges;
            let (app, mac) = match self.setting {
                Setting::MacIdle => (None, Some(FOUR_MINUTES)),
                _ => (Some(FOUR_MINUTES), None),
            };
            self.locked |= lock_is_due_with(idle.app, idle.mac, || changes, app, mac);
            self
        }

        /// The checks come on time, with or without input in another app.
        fn is_away_for(&mut self, seconds: u64, works_elsewhere: bool) -> &mut Self {
            for _ in 0..seconds / IDLE_CHECK_SECS {
                self.waits(IDLE_CHECK_SECS);
                if works_elsewhere {
                    self.is_elsewhere();
                }
                self.check();
            }
            self
        }

        fn is_locked(&self) -> bool {
            self.locked
        }
    }

    /// Whoever is back before the lock was due stays, also if a menu holds up the
    /// next check and a click ends it.
    #[test]
    fn who_is_back_in_time_stays_whatever_a_menu_holds_up() {
        for (setting, away, works_elsewhere) in [
            (Setting::AppIdle, 230, false),
            (Setting::AppIdle, 230, true),
            (Setting::AppIdleWithChanges, 230, false),
            (Setting::AppIdleWithChanges, 3590, true),
            (Setting::MacIdle, 230, false),
        ] {
            for closes_here in [true, false] {
                let mut who = Somebody::under(setting);
                who.is_away_for(away, works_elsewhere);
                who.waits(1).is_here().waits(1).is_here().waits(15);
                if closes_here {
                    who.is_here();
                } else {
                    who.is_elsewhere();
                }
                who.check();
                assert!(
                    !who.is_locked(),
                    "{setting:?} after {away} s, {closes_here}"
                );
            }
        }
    }

    /// A menu stays open and nobody is there. Whether FerrisPass hears of the click
    /// that ends it does not matter, nor does a check a moment later.
    #[test]
    fn a_break_that_no_check_has_seen_counts() {
        for setting in ALL_SETTINGS {
            for (open_for, is_due) in [(239, false), (240, true), (241, true), (1200, true)] {
                for closes_here in [true, false] {
                    for a_moment in [0, 3] {
                        let mut who = Somebody::under(setting);
                        who.waits(1).is_here().waits(open_for);
                        if closes_here {
                            who.is_here();
                        } else {
                            who.is_elsewhere();
                        }
                        who.waits(a_moment).check();
                        // FerrisPass's own clock runs on if it hears nothing.
                        let runs_on = setting == Setting::AppIdle && !closes_here;
                        assert_eq!(
                            who.is_locked(),
                            is_due || runs_on && a_moment > 0,
                            "{setting:?}: {open_for} s, {closes_here}, {a_moment}"
                        );
                    }
                }
            }
        }
    }

    /// The input before the last check belongs to the break as well.
    #[test]
    fn an_input_ends_an_unseen_break_only_when_the_check_was_due() {
        assert_eq!(LATE, SECOND * 15);
        for setting in ALL_SETTINGS {
            for (back_after, is_due) in [(14, false), (15, false), (16, true)] {
                for comes_here in [true, false] {
                    if !comes_here && setting == Setting::AppIdle {
                        continue;
                    }
                    let mut who = Somebody::under(setting);
                    who.is_away_for(230, false).waits(back_after);
                    if comes_here {
                        who.is_here();
                    } else {
                        who.is_elsewhere();
                    }
                    who.waits(2).check();
                    assert_eq!(who.is_locked(), is_due, "{setting:?}: {back_after} s");
                }
            }
        }
    }

    /// FerrisPass and the Mac each have a longest break, and it need not be the
    /// same one.
    #[test]
    fn each_clock_has_a_longest_break_of_its_own() {
        for (alone, is_due) in [(239, false), (240, true)] {
            let mut who = Somebody::under(Setting::AppIdleWithChanges);
            // Five minutes in another app, then nobody.
            who.is_away_for(280, true).waits(20).is_here();
            who.waits(alone).is_here().check();
            assert_eq!(who.is_locked(), is_due, "{alone} s");
        }
    }

    /// Nobody was away for an entry that is saved a moment after somebody is back.
    #[test]
    fn saving_after_work_in_another_app_does_not_lock() {
        for closes_here in [true, false] {
            let mut who = Somebody::under(Setting::AppIdleWithChanges);
            who.is_away_for(300, true).waits(1).is_here();
            who.setting = Setting::AppIdle;
            who.waits(20);
            if closes_here {
                who.is_here();
            }
            who.check();
            assert!(!who.is_locked(), "{closes_here}");
        }
    }

    /// Whoever sets the clock on the wall is there, and only that clock moves.
    #[test]
    fn a_clock_that_is_set_makes_no_check_late() {
        let hour = minutes(60);
        for setting in ALL_SETTINGS {
            for held_up in [5, 20] {
                for sets_back in [false, true] {
                    let mut who = Somebody::under(setting);
                    who.waits(held_up);
                    if sets_back {
                        who.now -= hour;
                    } else {
                        who.now += hour;
                    }
                    who.is_here().check();
                    let case = format!("{setting:?}: {held_up} s, back {sets_back}");
                    assert!(!who.is_locked(), "{case}");
                }
            }
            // It hides no break either.
            let mut who = Somebody::under(setting);
            who.waits(1200).now -= hour;
            who.is_here().check();
            assert!(who.is_locked(), "{setting:?}");
        }
    }

    /// A clock set back by less than the time that has gone by still reads as
    /// later than the last input.
    #[test]
    fn a_clock_that_is_set_back_a_little_holds_off_nothing() {
        for (away, is_due) in [(235, false), (240, true)] {
            for setting in ALL_SETTINGS {
                let mut who = Somebody::under(setting);
                who.is_away_for(100, false).now -= SECOND * 60;
                who.is_away_for(away - 100, false);
                assert_eq!(who.is_locked(), is_due, "{setting:?}: {away} s");
            }
        }
        // Neither does it hide a break behind a menu that ends elsewhere.
        for setting in [Setting::AppIdle, Setting::MacIdle] {
            let mut who = Somebody::under(setting);
            who.waits(1200).now -= SECOND * 1000;
            who.is_elsewhere().check();
            assert!(who.is_locked(), "{setting:?}");
        }
    }

    /// macOS counts neither a finger on the sensor nor what somebody says to
    /// Voice Control. Whoever unlocks or uses FerrisPass like that is there.
    #[test]
    fn input_that_macos_does_not_count_is_input_on_the_mac() {
        let (now, steady) = (SystemTime::now(), Steady::now());
        let later = |seconds: u32| (now + SECOND * seconds, steady.after(SECOND * seconds));
        let mut clock = Clock {
            last_input: now,
            unseen: None,
        };
        clock.check(now, steady, Ok(minutes(9)));
        for (at, says) in [(5, 5), (230, 230)] {
            let (now, steady) = later(at);
            let idle = clock.check(now, steady, Ok(minutes(9) + SECOND * at));
            assert_eq!(idle.mac, Ok(SECOND * says), "{at} s after the unlock");
        }
        let (now, steady) = later(232);
        clock.touch(now, steady);
        let (now, steady) = later(235);
        let idle = clock.check(now, steady, Ok(minutes(9) + SECOND * 235));
        assert_eq!(idle.mac, Ok(SECOND * 3));
        // Nobody has touched the Mac since before it was switched on.
        let ages = Duration::from_secs(u64::from(u32::MAX));
        for long in [ages, Duration::MAX] {
            reset(later(0).0);
            for (at, says) in [(0, 0), (5, 5), (240, 240)] {
                let (now, steady) = later(at);
                assert_eq!(check(now, steady, Ok(long)).mac, Ok(SECOND * says));
            }
        }
        // An answer that is missing stays missing.
        let error = Err(IdleError::Unsupported);
        assert_eq!(clock.check(now, steady, error).mac, error);
    }

    /// A click on the menu bar item can wait in a queue until the pointer has moved
    /// over a window. It counts for when it was.
    #[test]
    fn a_click_that_waited_counts_for_when_it_was() {
        // The click, and then the first input that is heard, after the last check.
        for (click, heard, is_due) in [
            (2, 17, false),
            (15, 20, false),
            (16, 20, true),
            (2, 241, false),
            (2, 242, true),
            (300, 310, true),
        ] {
            for setting in ALL_SETTINGS {
                let mut who = Somebody::under(setting);
                who.is_away_for(230, false);
                let at = who.steady.after(SECOND * click);
                who.waits(heard).is_here();
                who.clock.touch(who.now, at);
                who.check();
                assert_eq!(who.is_locked(), is_due, "{setting:?}: {click} s, {heard} s");
            }
        }
    }

    #[test]
    fn a_check_counts_a_break_once() {
        let mut who = Somebody::under(Setting::AppIdle);
        who.waits(200).is_here().waits(1);
        let seen = SECOND * 200;
        let idle = |app, mac| Idle { app, mac: Ok(mac) };
        assert_eq!(who.idle(), idle(seen, seen));
        assert_eq!(who.waits(5).idle(), idle(SECOND * 6, SECOND * 6));
        // Before the first check there is nothing to catch up on.
        let mut clock = Clock::NEVER_SET;
        let (now, steady) = (SystemTime::now(), Steady::now());
        clock.touch(now, steady);
        let first = clock.check(now + minutes(9), steady.after(minutes(9)), Ok(SECOND));
        assert_eq!(first, idle(minutes(9), SECOND));
    }

    /// Without an answer from macOS this clock stands in, before and now.
    #[test]
    fn a_late_check_needs_no_answer_from_macos() {
        let (now, steady) = (SystemTime::now(), Steady::now());
        let later = minutes(20);
        let no_answer = Err(IdleError::Invalid);
        for (then, reading) in [
            (no_answer, Ok(Duration::ZERO)),
            (Ok(Duration::ZERO), no_answer),
            (no_answer, no_answer),
        ] {
            let mut clock = Clock::NEVER_SET;
            clock.touch(now, steady);
            clock.check(now, steady, then);
            clock.touch(now + later, steady.after(later));
            let idle = clock.check(now + later, steady.after(later), reading);
            for (app, mac) in [(Some(FOUR_MINUTES), None), (None, Some(FIFTEEN_MINUTES))] {
                assert!(
                    lock_is_due_with(idle.app, idle.mac, || true, app, mac),
                    "{then:?}, {reading:?}"
                );
            }
        }
    }

    #[test]
    fn a_backwards_clock_is_due_at_once() {
        let now = SystemTime::now();
        reset(now);
        let backwards = idle_for(now - Duration::from_secs(60));
        assert_eq!(backwards, Duration::MAX);
        assert!(lock_is_due_with(
            backwards,
            Ok(Duration::ZERO),
            || false,
            Some(FOUR_MINUTES),
            None
        ));
        for error in [IdleError::Unsupported, IdleError::Invalid] {
            assert!(lock_is_due_with(
                backwards,
                Err(error),
                || false,
                Some(FOUR_MINUTES),
                Some(FIFTEEN_MINUTES)
            ));
            assert!(lock_is_due_with(
                backwards,
                Err(error),
                || false,
                None,
                Some(Duration::from_secs(u64::MAX))
            ));
        }
    }
}
