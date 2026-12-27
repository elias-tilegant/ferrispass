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
//! - A check that comes late does not believe a fresh input ([`idle_since`]).
//!   An open menu holds up the checks, and the first thing somebody does who
//!   comes back sets both clocks to nothing before the next one.
//!
//! [`Instant`]: std::time::Instant

use std::sync::{Mutex, PoisonError};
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
    with_last_input(|last| last.set(SystemTime::now()));
}

/// Record a queued click at the time it occurred. A delayed event must
/// neither give the vault a new interval nor replace a more recent input
/// or unlock baseline. Preserve a future baseline for the clock rollback check.
pub(super) fn touch_at(_source: ActivitySource, at: SystemTime) {
    with_last_input(|last| {
        let mut current = last.0.lock().unwrap_or_else(PoisonError::into_inner);
        *current = (*current).max(at);
    });
}

/// Start counting idle time from `now`, whatever came before. The auto-lock
/// task calls this when it starts. Nothing else in the app may: a reset holds
/// off the lock just as input does.
pub fn reset(now: SystemTime) {
    with_last_input(|last| last.set(now));
}

/// How long the app has been idle at `now`. A `now` before the last input,
/// which only a clock that went backwards produces, reads as
/// [`Duration::MAX`], so the lock is due instead of postponed.
pub fn idle_for(now: SystemTime) -> Duration {
    let last = with_last_input(LastInput::get);
    now.duration_since(last).unwrap_or(Duration::MAX)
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
/// `platform::system_idle::idle_for` reported, both as [`Check::after`] gives
/// them. `has_changes` asks whether the lock would throw away what somebody
/// typed into an entry, and only if the answer counts. The thresholds are the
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

/// How far apart two checks can be before the second one is late. The timer is
/// not exact, and a check that is a little late has nothing to catch up on.
pub const LATE: Duration = Duration::from_secs(3 * IDLE_CHECK_SECS);

/// How long nobody was there, as far as a check can tell. `idle` is what a clock
/// says now, `before` what it said at the check before, and `passed` the time in
/// between.
///
/// On time that is what the clock says. Late it is the longest break that can
/// have been: from the input before the last check to the latest one. Somebody
/// goes away with a menu open, no check runs, and the click with which somebody
/// comes back is the latest input. Without this the vault would stay open. If
/// there was no input in between, both are the same.
pub fn idle_since(idle: Duration, before: Duration, passed: Duration) -> Duration {
    if passed <= LATE {
        return idle;
    }
    idle.max(before.saturating_add(passed).saturating_sub(idle))
}

/// What the clocks said at a check of the auto-lock.
#[derive(Clone, Copy, Debug)]
pub struct Check {
    /// The time on the wall, which goes on while the Mac sleeps.
    at: SystemTime,
    /// A clock that stands still then, and that nobody can set back.
    steady: Instant,
    pub app_idle: Duration,
    pub mac_idle: Result<Duration, IdleError>,
}

impl Check {
    pub fn new(at: SystemTime, steady: Instant, mac_idle: Result<Duration, IdleError>) -> Self {
        Self {
            at,
            steady,
            app_idle: idle_for(at),
            mac_idle,
        }
    }

    /// The same check, so much earlier.
    #[cfg(test)]
    pub fn earlier(self, by: Duration) -> Self {
        Self {
            at: self.at - by,
            ..self
        }
    }

    /// The same with [`idle_since`] for both clocks. If macOS had no answer at
    /// the check before, this clock stands in for the Mac's, as it does in
    /// [`lock_is_due_with`].
    pub fn after(self, before: &Self) -> Self {
        let on_the_wall = self.at.duration_since(before.at).unwrap_or_default();
        let passed = on_the_wall.max(self.steady.saturating_duration_since(before.steady));
        let mac_before = before.mac_idle.unwrap_or(before.app_idle);
        Self {
            app_idle: idle_since(self.app_idle, before.app_idle, passed),
            mac_idle: (self.mac_idle).map(|idle| idle_since(idle, mac_before, passed)),
            ..self
        }
    }
}

/// The time of the last input. It starts at the epoch, so a clock that was
/// never set reads as idle for decades and the lock is due, not held off.
struct LastInput(Mutex<SystemTime>);

impl LastInput {
    const fn new() -> Self {
        Self(Mutex::new(SystemTime::UNIX_EPOCH))
    }

    fn get(&self) -> SystemTime {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, at: SystemTime) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = at;
    }
}

#[cfg(not(test))]
fn with_last_input<R>(f: impl FnOnce(&LastInput) -> R) -> R {
    static LAST_INPUT: LastInput = LastInput::new();
    f(&LAST_INPUT)
}

/// Unit tests run side by side in one process, each on a thread of its own,
/// and the GPUI test executor runs a test's tasks on that thread. With one
/// clock per thread, a test that types into its window cannot reset the clock
/// another test is watching. Integration tests and the app use the static;
/// `tests/idle_clock.rs` checks it.
#[cfg(test)]
fn with_last_input<R>(f: impl FnOnce(&LastInput) -> R) -> R {
    thread_local! {
        static LAST_INPUT: LastInput = const { LastInput::new() };
    }
    LAST_INPUT.with(f)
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

    #[test]
    fn a_late_check_does_not_believe_a_fresh_input() {
        let day = minutes(24 * 60);
        for before in [Duration::ZERO, minutes(2)] {
            // On time the clock is right, however long it was before.
            for passed in [Duration::ZERO, LATE - SECOND, LATE] {
                assert_eq!(idle_since(SECOND, before, passed), SECOND);
                assert_eq!(idle_since(minutes(9), before, passed), minutes(9));
            }
            for passed in [LATE + SECOND, minutes(20), day] {
                let nobody_came = before + passed;
                assert_eq!(idle_since(nobody_came, before, passed), nobody_came);
                // Whoever comes back does it at the end, also when the check
                // comes a moment after that.
                assert_eq!(idle_since(Duration::ZERO, before, passed), nobody_came);
                let a_moment = nobody_came - SECOND;
                assert_eq!(idle_since(SECOND, before, passed), a_moment);
            }
        }
        // Somebody who has just been busy elsewhere, and a check held up for
        // less than the time in the settings.
        assert!(!lock_is_due(
            idle_since(SECOND, SECOND, FOUR_MINUTES - SECOND),
            Some(FOUR_MINUTES)
        ));
        // A clock that was set back keeps its answer.
        assert_eq!(idle_since(Duration::MAX, SECOND, minutes(1)), Duration::MAX);
        assert_eq!(idle_since(SECOND, Duration::MAX, SECOND), SECOND);
    }

    /// Both clocks, up to the lock and from both sides of each limit.
    #[test]
    fn a_check_catches_up_on_both_clocks() {
        let (now, steady) = (SystemTime::now(), Instant::now());
        // The first check, and a second one `on_the_wall` and `steady_passed`
        // later, with input right before each.
        let due = |on_the_wall: i64, steady_passed: Duration, idle_then: Duration, thresholds| {
            let at = match u64::try_from(on_the_wall) {
                Ok(later) => now + Duration::from_secs(later),
                Err(_) => now - Duration::from_secs(on_the_wall.unsigned_abs()),
            };
            reset(now - idle_then);
            let first = Check::new(now, steady, Ok(idle_then));
            reset(at);
            let second = Check::new(at, steady + steady_passed, Ok(Duration::ZERO));
            let [raw, seen] = [second, second.after(&first)];
            let (app, mac, has_changes): (Option<Duration>, Option<Duration>, bool) = thresholds;
            let is_due = |check: Check| {
                lock_is_due_with(check.app_idle, check.mac_idle, || has_changes, app, mac)
            };
            assert!(!is_due(raw), "the input is fresh");
            is_due(seen)
        };
        let four = Some(FOUR_MINUTES);
        for thresholds in [(four, None, false), (four, None, true), (None, four, false)] {
            for (passed, idle_then, is_due) in [
                (5_i64, minutes(3) + SECOND * 59, false),
                (15, minutes(3) + SECOND * 59, false),
                (16, minutes(3) + SECOND * 43, false),
                (16, minutes(3) + SECOND * 44, true),
                (239, Duration::ZERO, false),
                (240, Duration::ZERO, true),
                (20 * 60, Duration::ZERO, true),
            ] {
                let steady_passed = Duration::from_secs(passed.unsigned_abs());
                let case = format!("{thresholds:?}: {passed} s after {idle_then:?}");
                assert_eq!(
                    due(passed, steady_passed, idle_then, thresholds),
                    is_due,
                    "{case}"
                );
                // The clock set back in between hides nothing and adds nothing.
                assert_eq!(
                    due(-3600, steady_passed, idle_then, thresholds),
                    is_due,
                    "{case}"
                );
            }
            // The Mac asleep: the steady clock stood still.
            assert!(due(8 * 3600, SECOND * 5, Duration::ZERO, thresholds));
            assert!(!due(60, SECOND * 5, Duration::ZERO, thresholds));
        }
    }

    /// Without an answer from macOS this clock stands in, before and now.
    #[test]
    fn a_late_check_needs_no_answer_from_macos() {
        let (now, steady) = (SystemTime::now(), Instant::now());
        let later = minutes(20);
        let no_answer = Err(IdleError::Invalid);
        for (then, reading) in [
            (no_answer, Ok(Duration::ZERO)),
            (Ok(Duration::ZERO), no_answer),
            (no_answer, no_answer),
        ] {
            reset(now);
            let first = Check::new(now, steady, then);
            reset(now + later);
            let second = Check::new(now + later, steady + later, reading).after(&first);
            for (app, mac) in [(Some(FOUR_MINUTES), None), (None, Some(FIFTEEN_MINUTES))] {
                assert!(
                    lock_is_due_with(second.app_idle, second.mac_idle, || true, app, mac),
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
