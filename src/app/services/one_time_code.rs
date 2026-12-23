//! When a one-time code may be copied, and how long the copy may stay.
//!
//! A code is copied to be typed or pasted somewhere else, and that takes a
//! moment. In the last five seconds before it ends it would arrive too late,
//! so a copy then waits for the next code instead ([`copying`]). The copy is
//! cleared after the time from the settings and at the latest when its code
//! ends ([`clear_after`]): afterwards it opens nothing and only confuses.
//!
//! Whoever copies, the quick access panel or the main window, keeps the wait
//! itself, because each has its own idea of what ends it: Escape, another
//! selection, a lock, a window that closes. What they share is here, and so
//! is the one end no window sees by itself: something else was copied
//! meanwhile, in the other window, as selected text or in another app
//! ([`Waiting`]). The code would take its place on the clipboard, and
//! someone who just copied a password would paste a code.

use std::time::Duration;

use gpui::App;
use zeroize::Zeroizing;

use crate::app::services::clipboard::{ClipboardMark, ClipboardService};
use crate::keepass::OtpDisplay;

/// With less than this left, a code is not copied any more. The ring around
/// a code warns from the same moment on.
pub const LAST_SECONDS: Duration = Duration::from_secs(5);

/// How often a wait for the next code looks whether it still stands. A
/// countdown that is over goes this soon, and the clipboard is asked once
/// more right before the code is written.
const LOOK: Duration = Duration::from_millis(250);

/// The shortest sleep between two looks. The timer and the wall clock, which
/// the codes follow, are not the same clock: a timer can be over a moment
/// before the next code starts.
const SHORTEST_LOOK: Duration = Duration::from_millis(10);

/// A wait for the next code of one entry, from the moment it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub entry_id: String,
    /// The clipboard at that moment.
    since: ClipboardMark,
}

impl Waiting {
    pub fn new(entry_id: &str, cx: &mut App) -> Self {
        Self {
            entry_id: entry_id.to_string(),
            since: ClipboardService::handle(cx).read(cx).mark(),
        }
    }

    /// Whether something was copied since, by anyone. The last copy is the
    /// one that counts, so the wait is over then.
    pub fn overtaken(&self, cx: &mut App) -> bool {
        ClipboardService::handle(cx)
            .read(cx)
            .copied_since(self.since)
    }

    /// How long to sleep before looking again, when the next code starts in
    /// `starts_in`.
    pub fn next_look(starts_in: Duration) -> Duration {
        starts_in.clamp(SHORTEST_LOOK, LOOK)
    }
}

/// What copying a one-time code does.
pub enum Copying {
    /// Copy `code`, its digits without the space between them. It ends in
    /// `ends_in`.
    Now {
        code: Zeroizing<String>,
        ends_in: Duration,
    },
    /// The code is about to end. The next one starts in `starts_in`.
    WhenNextStarts { starts_in: Duration },
}

/// What copying `otp` does now. A code that never holds much longer than
/// five seconds is copied in the first half of its time.
pub fn copying(otp: &OtpDisplay) -> Copying {
    if about_to_end(otp) {
        Copying::WhenNextStarts {
            starts_in: otp.remaining,
        }
    } else {
        Copying::Now {
            code: Zeroizing::new(otp.code.chars().filter(|c| !c.is_whitespace()).collect()),
            ends_in: otp.remaining,
        }
    }
}

/// How long the code of the moment still holds, for a ring that is drawn many
/// times a second and needs no code: codes that hold for `period` begin at
/// whole multiples of it since 1970.
pub fn left(period: Duration, now: Duration) -> Duration {
    let into = now.as_nanos().checked_rem(period.as_nanos());
    let into = into.and_then(|into| u64::try_from(into).ok());
    into.map_or(Duration::ZERO, |into| period - Duration::from_nanos(into))
}

/// Whether a copy of `otp` would wait for the next code.
pub fn about_to_end(otp: &OtpDisplay) -> bool {
    otp.remaining < LAST_SECONDS.min(otp.period / 2)
}

/// When a copied code that ends in `ends_in` is cleared: after the time from
/// the settings, but never later than its end, also with "Never".
pub fn clear_after(setting: Option<Duration>, ends_in: Duration) -> Duration {
    setting.map_or(ends_in, |setting| setting.min(ends_in))
}

/// Whole seconds as a countdown shows them, rounded up: "3 s" until the
/// second is over, and never 0.
pub fn countdown_seconds(left: Duration) -> u64 {
    (left.as_secs() + u64::from(left.subsec_nanos() > 0)).max(1)
}

/// The time since 1970 that one-time codes are made from. Everything in the
/// app that shows, copies or clears a code asks here. In tests it stands
/// still, in the first instant of a code, until a test starts it.
#[cfg(not(test))]
pub fn now(_: &App) -> Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

#[cfg(test)]
pub fn now(cx: &App) -> Duration {
    test_clock::now(cx)
}

/// The clock of the codes in tests: it runs with the test's own clock.
#[cfg(test)]
pub(crate) mod test_clock {
    use std::time::{Duration, Instant};

    use gpui::{App, BorrowAppContext as _, Global};

    /// The first instant of a code that holds for 30 seconds.
    const START_OF_A_CODE: Duration = Duration::from_secs(1_700_000_040);

    #[derive(Default)]
    struct Clock {
        started: Option<(Instant, Duration)>,
    }

    impl Global for Clock {}

    pub(super) fn now(cx: &App) -> Duration {
        match cx.try_global::<Clock>().and_then(|clock| clock.started) {
            Some((at, since_epoch)) => {
                since_epoch + cx.background_executor().now().saturating_duration_since(at)
            }
            None => START_OF_A_CODE,
        }
    }

    /// Starts the clock, with `remaining` left of a code that holds for 30
    /// seconds. It moves on when the test advances its executor's clock.
    pub(crate) fn start_with(remaining: Duration, cx: &mut App) {
        let at = cx.background_executor().now();
        let since_epoch = START_OF_A_CODE + Duration::from_secs(30) - remaining;
        cx.default_global::<Clock>();
        cx.update_global::<Clock, _>(|clock, _| clock.started = Some((at, since_epoch)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn otp(remaining: Duration, period: u64) -> OtpDisplay {
        OtpDisplay {
            code: "739\u{2009}114".to_string(),
            remaining,
            period: Duration::from_secs(period),
        }
    }

    fn copied(remaining: Duration, period: u64) -> Option<(String, Duration)> {
        match copying(&otp(remaining, period)) {
            Copying::Now { code, ends_in } => Some((code.to_string(), ends_in)),
            Copying::WhenNextStarts { starts_in } => {
                assert_eq!(
                    starts_in, remaining,
                    "the next code starts when this one ends"
                );
                None
            }
        }
    }

    /// The ring and the code go by the same clock, although the ring makes no
    /// code.
    #[test]
    fn the_ring_has_as_much_left_as_the_code() {
        use crate::keepass::repository::snapshot_from_database;

        for period in [30_u64, 45, 60] {
            let mut database = keepass::db::Database::new();
            let mut root = database.root_mut();
            let mut entry = root.add_entry();
            let id = entry.id().to_string();
            let seed = format!("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&period={period}");
            entry.set_protected(keepass::db::fields::OTP, seed);
            let snapshot = snapshot_from_database(&database);
            let document =
                crate::keepass::VaultDocument::new(database, snapshot, "pw".into(), None);
            let of_a_code = document.code_period(&id).expect("a code");
            assert_eq!(of_a_code, Duration::from_secs(period));
            for millis in [0, 1, 999, 29_999, 30_000, 44_500, 1_700_000_041_250] {
                let now = Duration::from_millis(millis);
                let code = document.totp_for_entry_at(&id, now).expect("a code");
                assert_eq!(left(of_a_code, now), code.remaining, "{period} at {now:?}");
            }
        }
        assert_eq!(left(Duration::ZERO, Duration::from_secs(1)), Duration::ZERO);
    }

    #[test]
    fn a_code_in_its_last_five_seconds_waits_for_the_next_one() {
        let digits = "739114".to_string();
        for remaining in [30_000, 12_345, 5_001, 5_000] {
            let remaining = Duration::from_millis(remaining);
            assert_eq!(copied(remaining, 30), Some((digits.clone(), remaining)));
        }
        for remaining in [4_999, 3_000, 1_000, 1] {
            let remaining = Duration::from_millis(remaining);
            assert_eq!(copied(remaining, 30), None, "{remaining:?} left");
        }
        // A code that holds for six seconds is not always about to end.
        assert!(copied(Duration::from_secs(3), 6).is_some());
        assert!(copied(Duration::from_millis(2_999), 6).is_none());
    }

    #[test]
    fn a_copied_code_is_cleared_when_it_ends_at_the_latest() {
        let secs = Duration::from_secs;
        assert_eq!(clear_after(Some(secs(10)), secs(25)), secs(10));
        assert_eq!(clear_after(Some(secs(10)), secs(6)), secs(6));
        assert_eq!(clear_after(Some(secs(60)), secs(30)), secs(30));
        assert_eq!(clear_after(None, secs(17)), secs(17), "with Never as well");
    }

    /// Right before the next code a wait looks again soon, but never at
    /// once, or it would keep the main thread busy until the code starts.
    #[test]
    fn a_wait_sleeps_between_two_looks() {
        let millis = Duration::from_millis;
        assert_eq!(Waiting::next_look(millis(3_000)), millis(250));
        assert_eq!(Waiting::next_look(millis(100)), millis(100));
        assert_eq!(Waiting::next_look(Duration::from_nanos(1)), millis(10));
        assert_eq!(Waiting::next_look(Duration::ZERO), millis(10));
    }

    #[test]
    fn the_countdown_rounds_up_and_never_says_zero() {
        for (millis, shown) in [
            (4_999, 5),
            (3_000, 3),
            (2_001, 3),
            (1_000, 1),
            (1, 1),
            (0, 1),
        ] {
            assert_eq!(countdown_seconds(Duration::from_millis(millis)), shown);
        }
    }
}
