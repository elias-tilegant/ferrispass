//! What a calendar has to know about the region: the day a week starts with
//! and the names of its days and months.
//!
//! macOS answers, as in [`super::fmt`]. Unit tests get fixed answers: a week
//! that starts on Monday, and ISO dates.

use chrono::{NaiveDate, Weekday};

/// The seven columns of a calendar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Week {
    /// The day a week starts with.
    pub first: Weekday,
    /// The short names of the days, from the first on: "Mo", "Di".
    pub names: [String; 7],
}

/// The week of the user's region.
#[cfg(all(target_os = "macos", not(test)))]
pub fn week() -> Week {
    system_week()
}

#[cfg(any(not(target_os = "macos"), test))]
pub fn week() -> Week {
    fixed_week(Weekday::Mon)
}

/// The name of the region, which changes when somebody chooses another one
/// while FerrisPass runs. The texts of the days follow it.
#[cfg(all(target_os = "macos", not(test)))]
pub fn region() -> String {
    objc2_foundation::NSLocale::currentLocale()
        .localeIdentifier()
        .to_string()
}

#[cfg(not(any(target_os = "macos", test)))]
pub fn region() -> String {
    String::new()
}

#[cfg(test)]
pub fn region() -> String {
    in_region::NAME.with_borrow(Clone::clone)
}

/// The region a unit test is in.
#[cfg(test)]
pub(crate) mod in_region {
    use std::cell::RefCell;

    thread_local! {
        pub(super) static NAME: RefCell<String> = const { RefCell::new(String::new()) };
    }

    /// For the rest of the test.
    pub(crate) fn go_to(name: &str) {
        NAME.set(name.to_string());
    }
}

/// A month in the head of a calendar: "November 2026".
pub fn month(day: NaiveDate) -> String {
    super::fmt::format_day(day, "yMMMM")
}

/// A day with everything there is to say about it, as VoiceOver reads it in a
/// calendar: "Montag, 30. November 2026".
pub fn whole_day(day: NaiveDate) -> String {
    super::fmt::format_day(day, "yMMMMEEEEd")
}

#[cfg(target_os = "macos")]
fn system_week() -> Week {
    use objc2_foundation::NSCalendar;

    let calendar = NSCalendar::currentCalendar();
    // 1 is Sunday, whatever the region starts with.
    let from_sunday = calendar.firstWeekday().saturating_sub(1) % 7;
    let symbols = calendar.shortStandaloneWeekdaySymbols().to_vec();
    let first = [
        Weekday::Sun,
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
    ][from_sunday];
    if symbols.len() != 7 {
        return fixed_week(first);
    }
    Week {
        first,
        names: std::array::from_fn(|at| symbols[(from_sunday + at) % 7].to_string()),
    }
}

/// English names, for a system that has none.
pub fn fixed_week(first: Weekday) -> Week {
    let mut day = first;
    let names = std::array::from_fn(|_| {
        let name = day.to_string();
        day = day.succ();
        name
    });
    Week { first, names }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names stand over the right columns: whatever day this Mac starts
    /// its week with, its name is that of a day known to be one.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_first_name_is_the_name_of_the_first_day() {
        let week = system_week();
        let mut day = NaiveDate::from_ymd_opt(2026, 11, 30).expect("a Monday");
        while chrono::Datelike::weekday(&day) != week.first {
            day = day.succ_opt().expect("the next day");
        }
        for name in &week.names {
            let said = super::super::fmt::system_day(day, "ccc");
            assert_eq!(&said, name, "{day}");
            day = day.succ_opt().expect("the next day");
        }
    }

    #[test]
    fn a_week_begins_where_it_is_told_to() {
        let names = |first| fixed_week(first).names.join(" ");
        assert_eq!(names(Weekday::Mon), "Mon Tue Wed Thu Fri Sat Sun");
        assert_eq!(names(Weekday::Sun), "Sun Mon Tue Wed Thu Fri Sat");
    }
}
