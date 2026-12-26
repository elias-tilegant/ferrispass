//! Numbers, dates and times, written the way the reader expects them.
//!
//! Counts follow the UI language: 1,234 in English, 1.234 in German. Dates
//! and times come from macOS, which applies the user's region and their 12-
//! or 24-hour setting. Unit tests get a fixed formatter instead, so what they
//! expect does not depend on the Mac they run on.

use chrono::{DateTime, Datelike as _, NaiveDate, TimeZone};
use gpui::SharedString;

use super::{Language, current_language};
use crate::tr;

/// How many there are, as the window writes it: "5,012".
pub fn count(count: usize) -> String {
    integer(count as u64, current_language())
}

/// Names in a sentence: "A", "A and B", "A, B and C".
pub fn names(names: &[SharedString]) -> SharedString {
    match names {
        [] => SharedString::default(),
        [name] => name.clone(),
        [others @ .., last] => tr!("common.and", others = others.join(", "), last = last),
    }
}

/// `n` with thousands separators for `language`.
pub fn integer(n: u64, language: Language) -> String {
    let separator = match language {
        Language::English => ',',
        Language::German => '.',
    };
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// The size of a file the way Finder counts it, a thousand at a time: "312 KB"
/// or "4.2 MB".
pub fn file_size(bytes: u64, language: Language) -> String {
    let thousands = bytes.div_ceil(1000);
    if thousands < 1000 {
        return format!("{thousands} KB");
    }
    let tenths = bytes.div_ceil(100_000);
    let point = match language {
        Language::English => '.',
        Language::German => ',',
    };
    let whole = integer(tenths / 10, language);
    match tenths % 10 {
        0 => format!("{whole} MB"),
        tenth => format!("{whole}{point}{tenth} MB"),
    }
}

/// The time of day, short: "13:40", or "1:40 PM" with the 12-hour clock.
pub fn time<Tz: TimeZone>(at: &DateTime<Tz>) -> String {
    format(at, Style::Time)
}

/// The date at medium length: "28.10.2026" or "Oct 28, 2026".
pub fn date<Tz: TimeZone>(at: &DateTime<Tz>) -> String {
    format(at, Style::Date)
}

/// A date written out: "28. Oktober 2026" or "October 28, 2026". For paper, and
/// for a day that somebody can type, so that what stands there can be read
/// again. In `language` and not in that of macOS, like the text around it.
pub fn written_date(date: NaiveDate, language: Language) -> String {
    let month = date.month0() as usize;
    match language {
        Language::English => {
            let month = [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ][month];
            format!("{month} {}, {}", date.day(), date.year())
        }
        Language::German => {
            let month = [
                "Januar",
                "Februar",
                "März",
                "April",
                "Mai",
                "Juni",
                "Juli",
                "August",
                "September",
                "Oktober",
                "November",
                "Dezember",
            ][month];
            format!("{}. {month} {}", date.day(), date.year())
        }
    }
}

/// Date and time, both short: "28.10.26, 13:40" or "10/28/26, 1:40 PM".
pub fn date_time<Tz: TimeZone>(at: &DateTime<Tz>) -> String {
    format(at, Style::DateTime)
}

/// A day in the middle of a sentence: "30. November" or "November 30".
pub fn day(day: NaiveDate) -> String {
    format_day(day, "MMMMd")
}

/// The same with its year: "30. November 2026" or "November 30, 2026".
pub fn day_and_year(day: NaiveDate) -> String {
    format_day(day, "yMMMMd")
}

/// The same in a list: "30. Nov. 2026" or "Nov 30, 2026".
pub fn short_day_and_year(day: NaiveDate) -> String {
    format_day(day, "yMMMd")
}

/// `day` with `parts` in it, as the region writes them.
#[cfg(all(target_os = "macos", not(test)))]
pub(super) fn format_day(day: NaiveDate, parts: &str) -> String {
    system_day(day, parts)
}

/// How many texts for a day a test has asked for so far. On a Mac each of
/// them makes a formatter, which takes too long for every frame.
#[cfg(test)]
pub(crate) fn days_written() -> usize {
    DAYS_WRITTEN.get()
}

#[cfg(test)]
thread_local! {
    static DAYS_WRITTEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(not(target_os = "macos"), test))]
pub(super) fn format_day(day: NaiveDate, parts: &str) -> String {
    #[cfg(test)]
    DAYS_WRITTEN.set(DAYS_WRITTEN.get() + 1);
    let pattern = match parts {
        "yMMMM" => "%Y-%m",
        "yMMMMEEEEd" => "%A %Y-%m-%d",
        _ if parts.starts_with('y') => "%Y-%m-%d",
        _ => "%m-%d",
    };
    day.format(pattern).to_string()
}

/// `parts` names what the text has in it. The order and what stands in
/// between are the user's region. The months are those of the days themselves
/// also where the region counts by other ones, so that a day reads the same in
/// a sentence and in the calendar it was picked from.
#[cfg(target_os = "macos")]
pub(super) fn system_day(day: NaiveDate, parts: &str) -> String {
    use objc2_foundation::{NSCalendar, NSDate, NSDateFormatter, NSString, NSTimeZone};

    // A day has no time zone. Midnight in the one zone, written in the same
    // one, is that day on every Mac.
    let at = day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    let formatter = NSDateFormatter::new();
    let months = NSCalendar::calendarWithIdentifier(&NSString::from_str("gregorian"));
    formatter.setCalendar(months.as_deref());
    formatter.setTimeZone(Some(&NSTimeZone::timeZoneForSecondsFromGMT(0)));
    formatter.setLocalizedDateFormatFromTemplate(&NSString::from_str(parts));
    let date = NSDate::dateWithTimeIntervalSince1970(at as f64);
    formatter.stringFromDate(&date).to_string()
}

#[derive(Clone, Copy, Debug)]
enum Style {
    Date,
    Time,
    DateTime,
}

#[cfg(all(target_os = "macos", not(test)))]
fn format<Tz: TimeZone>(at: &DateTime<Tz>, style: Style) -> String {
    system(at, style)
}

#[cfg(any(not(target_os = "macos"), test))]
fn format<Tz: TimeZone>(at: &DateTime<Tz>, style: Style) -> String {
    fixed(at, style)
}

/// What macOS writes for the user's region and clock setting.
#[cfg(target_os = "macos")]
fn system<Tz: TimeZone>(at: &DateTime<Tz>, style: Style) -> String {
    use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle};

    let (date_style, time_style) = match style {
        Style::Date => (
            NSDateFormatterStyle::MediumStyle,
            NSDateFormatterStyle::NoStyle,
        ),
        Style::Time => (
            NSDateFormatterStyle::NoStyle,
            NSDateFormatterStyle::ShortStyle,
        ),
        Style::DateTime => (
            NSDateFormatterStyle::ShortStyle,
            NSDateFormatterStyle::ShortStyle,
        ),
    };
    let date = NSDate::dateWithTimeIntervalSince1970(at.timestamp_millis() as f64 / 1000.0);
    NSDateFormatter::localizedStringFromDate_dateStyle_timeStyle(&date, date_style, time_style)
        .to_string()
}

/// The stand-in for unit tests: ISO dates and 24-hour times in UTC, the same
/// on every machine.
#[cfg(any(not(target_os = "macos"), test))]
fn fixed<Tz: TimeZone>(at: &DateTime<Tz>, style: Style) -> String {
    let pattern = match style {
        Style::Date => "%Y-%m-%d",
        Style::Time => "%H:%M",
        Style::DateTime => "%Y-%m-%d %H:%M",
    };
    at.with_timezone(&chrono::Utc).format(pattern).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn a_written_date_is_in_the_language_of_its_text() {
        let date = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        assert_eq!(written_date(date, Language::English), "March 1, 2026");
        assert_eq!(written_date(date, Language::German), "1. März 2026");
        let date = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert_eq!(written_date(date, Language::German), "23. Dezember 2026");
    }

    #[test]
    fn the_last_of_several_names_follows_an_and() {
        for (language, two, three) in [
            (Language::English, "Club and Work", "Home, Club and Work"),
            (Language::German, "Club und Work", "Home, Club und Work"),
        ] {
            crate::i18n::shown_in::with(language, || {
                let all = ["Home", "Club", "Work"].map(SharedString::from);
                assert_eq!(names(&[]), "");
                assert_eq!(names(&all[2..]), "Work");
                assert_eq!(names(&all[1..]), two);
                assert_eq!(names(&all), three);
            });
        }
    }

    #[test]
    fn a_file_is_as_large_as_finder_says() {
        for (bytes, english, german) in [
            (0, "0 KB", "0 KB"),
            (1, "1 KB", "1 KB"),
            (311_200, "312 KB", "312 KB"),
            (999_000, "999 KB", "999 KB"),
            (999_001, "1 MB", "1 MB"),
            (4_150_000, "4.2 MB", "4,2 MB"),
            (250_000_000, "250 MB", "250 MB"),
        ] {
            assert_eq!(file_size(bytes, Language::English), english);
            assert_eq!(file_size(bytes, Language::German), german);
        }
    }

    #[test]
    fn integers_get_the_separator_of_their_language() {
        for (n, english, german) in [
            (0, "0", "0"),
            (7, "7", "7"),
            (999, "999", "999"),
            (1_000, "1,000", "1.000"),
            (12_345, "12,345", "12.345"),
            (1_234_567, "1,234,567", "1.234.567"),
            (
                u64::MAX,
                "18,446,744,073,709,551,615",
                "18.446.744.073.709.551.615",
            ),
        ] {
            assert_eq!(integer(n, Language::English), english);
            assert_eq!(integer(n, Language::German), german);
        }
    }

    #[test]
    fn tests_see_the_fixed_formatter() {
        let at = Utc.with_ymd_and_hms(2026, 10, 28, 13, 40, 5).unwrap();
        assert_eq!(time(&at), "13:40");
        assert_eq!(date(&at), "2026-10-28");
        assert_eq!(date_time(&at), "2026-10-28 13:40");

        // The same instant in another zone reads the same.
        let berlin = at.with_timezone(&chrono::FixedOffset::east_opt(3600).unwrap());
        assert_eq!(date_time(&berlin), "2026-10-28 13:40");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_writes_a_day_with_and_without_its_year() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).expect("a day");
        let short = system_day(day, "MMMMd");
        let long = system_day(day, "yMMMMd");
        assert!(!short.trim().is_empty());
        assert!(long.chars().count() > short.chars().count(), "{long}");
        assert_eq!(super::day(day), "11-30");
        assert_eq!(super::day_and_year(day), "2026-11-30");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_system_formatter_answers_for_every_style() {
        // Region, clock and digits differ from Mac to Mac, so only check that
        // macOS wrote something and that the styles differ.
        let at = Utc.with_ymd_and_hms(2026, 10, 28, 13, 40, 5).unwrap();
        let date = system(&at, Style::Date);
        let time = system(&at, Style::Time);
        let both = system(&at, Style::DateTime);
        for (style, text) in [("date", &date), ("time", &time), ("date and time", &both)] {
            assert!(!text.trim().is_empty(), "no {style} from NSDateFormatter");
        }
        assert_ne!(date, time);
        assert!(both.len() > time.len());
    }
}
