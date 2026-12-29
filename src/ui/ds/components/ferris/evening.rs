//! Late in the evening Ferris sleeps on the page where nothing is selected.
//!
//! The rules take the local time from the caller, so they are tested
//! without a clock.

use chrono::{Days, NaiveDate, NaiveDateTime, NaiveTime, Timelike as _};

/// The hour he falls asleep, local time.
const BEGINS: u32 = 21;
/// The hour he is up again.
const ENDS: u32 = 5;

/// Whether Ferris sleeps at `time`, from nine in the evening until five in
/// the morning.
pub fn is_late(time: NaiveTime) -> bool {
    time.hour() >= BEGINS || time.hour() < ENDS
}

/// Lets the line that says he has turned in stand once per evening and start
/// of the app. Nobody wants to read it at each entry of a night's work.
#[derive(Clone, Copy, Debug, Default)]
pub struct EveningLine {
    said: Option<NaiveDate>,
}

impl EveningLine {
    /// Asked when the page opens at `now`, once: whether the line stands
    /// there for as long as the page does. By day it never does.
    pub fn may_show(&mut self, now: NaiveDateTime) -> bool {
        if !is_late(now.time()) {
            return false;
        }
        // The hours after midnight belong to the evening before.
        let evening = if now.hour() < ENDS {
            now.date().checked_sub_days(Days::new(1))
        } else {
            Some(now.date())
        };
        evening.is_some() && self.said.replace(evening.unwrap_or_default()) != evening
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day)
            .and_then(|date| date.and_hms_opt(hour, minute, 0))
            .expect("a time")
    }

    #[test]
    fn it_is_late_from_nine_until_five() {
        for (hour, minute, late) in [
            (20, 59, false),
            (21, 0, true),
            (23, 59, true),
            (0, 0, true),
            (4, 59, true),
            (5, 0, false),
            (12, 0, false),
        ] {
            assert_eq!(
                is_late(at(23, hour, minute).time()),
                late,
                "{hour}:{minute}"
            );
        }
    }

    #[test]
    fn the_line_stands_once_per_evening() {
        let mut line = EveningLine::default();
        assert!(!line.may_show(at(23, 20, 0)), "not before");
        assert!(line.may_show(at(23, 22, 0)));
        assert!(!line.may_show(at(23, 22, 1)), "said already");
        assert!(!line.may_show(at(24, 1, 0)), "still the same evening");
        assert!(!line.may_show(at(24, 9, 0)), "never by day");
        assert!(line.may_show(at(24, 21, 0)), "the next evening");
        assert!(line.may_show(at(27, 3, 0)), "past midnight, days later");
        // Another start of the app begins anew.
        assert!(EveningLine::default().may_show(at(27, 3, 1)));
    }
}
