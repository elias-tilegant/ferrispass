//! The month a card is valid until, written as it stands on the card: "11/29".

use chrono::{Datelike, NaiveDate};

#[cfg(test)]
mod tests;

/// The month of this day, for every place that shows until when a card is
/// valid.
pub fn month_text(day: NaiveDate) -> String {
    let (month, year) = (day.month(), day.year());
    if (2000..2100).contains(&year) {
        format!("{month:02}/{:02}", year % 100)
    } else {
        format!("{month:02}/{year}")
    }
}

/// The last day of the month somebody typed, which is the last one a card is
/// valid on. The year can have all of its digits, and what stands between the
/// two, or nothing, doesn't matter.
pub(super) fn last_day_of(text: &str) -> Option<NaiveDate> {
    let is_known = |sign: char| sign.is_ascii_digit() || " /.-".contains(sign);
    if !text.chars().all(is_known) {
        return None;
    }
    let numbers = text.split(|sign: char| !sign.is_ascii_digit());
    let numbers: Vec<&str> = numbers.filter(|number| !number.is_empty()).collect();
    let (month, year) = match numbers.as_slice() {
        [month, year] if month.len() <= 2 => (*month, *year),
        [both] if matches!(both.len(), 4 | 6) => both.split_at(2),
        _ => return None,
    };
    let month: u32 = month.parse().ok()?;
    let year: i32 = match year.len() {
        2 => 2000 + year.parse::<i32>().ok()?,
        4 => year.parse().ok()?,
        _ => return None,
    };
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    first.checked_add_months(chrono::Months::new(1))?.pred_opt()
}
