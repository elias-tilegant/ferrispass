//! A day as somebody types it: "31.3.2027", "March 31, 2027", "2027-03-31",
//! or "03/27" as it stands on a card, which is the last day of that month.

use chrono::{Datelike as _, Days, Months, NaiveDate};

use crate::i18n::Language;

/// How the months begin in both languages, in the order of the year.
const MONTHS: [&[&str]; 12] = [
    &["jan", "jän"],
    &["feb"],
    &["mar", "mär", "mrz", "maer"],
    &["apr"],
    &["may", "mai"],
    &["jun"],
    &["jul"],
    &["aug"],
    &["sep"],
    &["oct", "okt"],
    &["nov"],
    &["dec", "dez"],
];

/// Whether nothing but one slash stands between two parts, and nothing around
/// them.
fn is_slashed(text: &str) -> bool {
    let is_part = |part: &str| part.trim().chars().all(char::is_alphanumeric);
    text.split_once('/')
        .is_some_and(|(one, two)| is_part(one) && is_part(two))
}

/// The day `text` means, or none. `language` decides what 3/4/2027 is.
pub(super) fn day(text: &str, language: Language) -> Option<NaiveDate> {
    let text = text.trim().to_lowercase();
    let is_part = |sign: char| sign.is_alphanumeric();
    let parts: Vec<&str> = text
        .split(|sign| !is_part(sign))
        .filter(|part| !part.is_empty())
        .collect();
    let named = |part: &str| {
        let month = MONTHS
            .iter()
            .position(|names| names.iter().any(|name| part.starts_with(name)))?;
        u32::try_from(month + 1).ok()
    };
    match parts[..] {
        [one, two, three] => {
            if let Some(month) = named(two) {
                return date(year(three)?, month, number(one)?);
            }
            if let Some(month) = named(one) {
                return date(year(three)?, month, number(two)?);
            }
            if one.len() == 4 {
                return date(year(one)?, number(two)?, number(three)?);
            }
            let (day, month) = if text.contains('/') && language == Language::English {
                (two, one)
            } else {
                (one, two)
            };
            date(year(three)?, number(month)?, number(day)?)
        }
        // Without a day there has to be a sign that it is a month and a year.
        // "12.6." is a day of no year, and so is "June 12".
        [month, of] => {
            let month = match named(month) {
                Some(month) => (of.len() == 4).then_some(month)?,
                None if is_slashed(&text) => number(month)?,
                None => return None,
            };
            let first = date(year(of)?, month, 1)?;
            first
                .checked_add_months(Months::new(1))?
                .checked_sub_days(Days::new(1))
        }
        _ => None,
    }
}

/// The day as the field shows it: "31. März 2027", "March 31, 2027". It is in
/// the language of the app and not in the region of the Mac, so that what
/// stands there can be read again.
pub(super) fn written(day: NaiveDate, language: Language) -> String {
    const GERMAN: [&str; 12] = [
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
    ];
    match language {
        Language::German => {
            let month = GERMAN[day.month0() as usize];
            format!("{}. {month} {}", day.day(), day.year())
        }
        Language::English => day.format("%B %-d, %Y").to_string(),
    }
}

/// How many days from `today` on `day` is, for one that is still to come.
pub(super) fn days_until(day: NaiveDate, today: NaiveDate) -> Option<usize> {
    usize::try_from((day - today).num_days())
        .ok()
        .filter(|days| *days > 0)
}

fn number(text: &str) -> Option<u32> {
    // "31st" is typed as well.
    let ending = ["st", "nd", "rd", "th"];
    let digits = ending.iter().find_map(|ending| text.strip_suffix(ending));
    let digits = digits.unwrap_or(text);
    digits.parse().ok().filter(|_| digits.len() <= 2)
}

/// Two digits are a year of this century. Three are none.
fn year(text: &str) -> Option<i32> {
    let year: i32 = text.parse().ok()?;
    match text.len() {
        2 => Some(2000 + year),
        4 => Some(year),
        _ => None,
    }
}

fn date(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    // KeePass files hold no earlier time.
    (date.year() >= 1900).then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_can_be_typed_in_many_ways() {
        let read = |text: &str, language| day(text, language).map(|day| day.to_string());
        let both = |text: &str| {
            let german = read(text, Language::German);
            assert_eq!(german, read(text, Language::English));
            german
        };
        for (at, text) in [
            "31.3.2027",
            "31.03.27",
            " 31. März 2027 ",
            "31 mrz 2027",
            "March 31, 2027",
            "Mar 31st, 2027",
            "2027-03-31",
            "3/27",
            "03/2027",
            "März 2027",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(both(text).as_deref(), Some("2027-03-31"), "number {at}");
        }
        assert_eq!(both("2/28").as_deref(), Some("2028-02-29"));
        assert_eq!(both("12/29").as_deref(), Some("2029-12-31"));
        let slashes = "3/4/2027";
        assert_eq!(
            read(slashes, Language::German).as_deref(),
            Some("2027-04-03")
        );
        assert_eq!(
            read(slashes, Language::English).as_deref(),
            Some("2027-03-04")
        );
    }

    #[test]
    fn what_is_no_day_is_none() {
        for (at, text) in [
            "",
            "soon",
            "31",
            "31.2.2027",
            "13/27",
            "0/27",
            "1.1.202",
            "1.1.20277",
            "1.1.1",
            "1.2.3.4",
            "99999999999/27",
            // Two numbers with a dot are a day and a month without a year.
            "12.06.",
            "12.06",
            "05.03",
            "5-3",
            "03 27",
            "3//27",
            "3/27/",
            "/3/27",
            "/3 27",
            "3 27/",
            // "June 12" is a day as well, and nobody says of which year.
            "June 12",
            "12. Juni",
            "31 März",
            "12foo.03.2027",
            "12x/2027",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(day(text, Language::German), None, "number {at}");
            assert_eq!(day(text, Language::English), None, "number {at}");
        }
    }

    /// Nobody who goes into the field and out again changes the day.
    #[test]
    fn what_the_field_shows_can_be_read_again() {
        for language in [Language::German, Language::English] {
            for month in 1..=12 {
                let there = NaiveDate::from_ymd_opt(2027, month, 5).expect("a day");
                let shown = written(there, language);
                assert_eq!(day(&shown, Language::German), Some(there), "month {month}");
                assert_eq!(day(&shown, Language::English), Some(there), "month {month}");
            }
        }
        let last = NaiveDate::from_ymd_opt(2027, 3, 31).expect("a day");
        assert_eq!(written(last, Language::German), "31. März 2027");
        assert_eq!(written(last, Language::English), "March 31, 2027");
    }

    #[test]
    fn only_days_to_come_are_counted() {
        let at = |day| NaiveDate::from_ymd_opt(2027, 3, day).expect("a day");
        assert_eq!(days_until(at(31), at(1)), Some(30));
        assert_eq!(days_until(at(1), at(1)), None);
        assert_eq!(days_until(at(1), at(2)), None);
    }
}
