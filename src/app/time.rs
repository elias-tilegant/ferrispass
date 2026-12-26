//! The clock that goes on while the Mac sleeps, and small time helpers
//! shared across UI surfaces (sync status pill, recents list). Pulled out
//! of `state.rs` so the welcome screen can render relative timestamps
//! without leaking into AppState's API.

use std::time::SystemTime;

use chrono::{DateTime, Local};

/// The time of day, for a span that has to count the hours the Mac sleeps.
/// `Instant` stands still during those on macOS. Tests move this clock
/// forward instead of waiting.
pub(crate) fn wall_clock() -> SystemTime {
    #[cfg(test)]
    {
        SystemTime::now() + wall_clock_for_test::ahead()
    }
    #[cfg(not(test))]
    {
        SystemTime::now()
    }
}

/// How far a test moved [`wall_clock`] forward, on its own thread.
#[cfg(test)]
pub(crate) mod wall_clock_for_test {
    use std::cell::Cell;
    use std::time::Duration;

    thread_local! {
        static AHEAD: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    }

    pub(super) fn ahead() -> Duration {
        AHEAD.with(Cell::get)
    }

    pub(crate) fn move_forward(by: Duration) {
        AHEAD.with(|ahead| ahead.set(ahead.get() + by));
    }

    /// Back to the system's time.
    pub(crate) fn reset() {
        AHEAD.with(|ahead| ahead.set(Duration::ZERO));
    }
}

/// "just now" / "16s ago" / "2m ago" / "3h ago" / "<date>", for the sync
/// status. A time in the future is "just now" as well.
pub fn relative_time_label_short(when: DateTime<Local>, now: DateTime<Local>) -> String {
    let secs = (now - when).num_seconds().max(0);
    if secs < 10 {
        "just now".into()
    } else if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        when.format("%Y-%m-%d").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn anchor() -> DateTime<Local> {
        // Fixed anchor so tests don't depend on wall clock.
        Local::now()
    }

    #[test]
    fn short_form_uses_compact_units() {
        let now = anchor();
        assert_eq!(relative_time_label_short(now, now), "just now");
        assert_eq!(
            relative_time_label_short(now - Duration::seconds(30), now),
            "30s ago"
        );
        assert_eq!(
            relative_time_label_short(now - Duration::minutes(1), now),
            "1m ago"
        );
        assert_eq!(
            relative_time_label_short(now - Duration::minutes(45), now),
            "45m ago"
        );
        assert_eq!(
            relative_time_label_short(now - Duration::hours(2), now),
            "2h ago"
        );
        // Day fallback drops the time-of-day so the pill stays narrow.
        let label = relative_time_label_short(now - Duration::days(2), now);
        assert!(!label.contains("ago"));
        assert_eq!(label.len(), 10); // YYYY-MM-DD
    }

    #[test]
    fn future_timestamps_clip_to_just_now() {
        let now = anchor();
        assert_eq!(
            relative_time_label_short(now + Duration::seconds(30), now),
            "just now"
        );
    }
}
