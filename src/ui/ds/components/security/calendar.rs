//! The days a calendar shows and where its keys go.
//!
//! One day has the mark, and the month that is shown is its month: whoever
//! turns the pages takes the mark along, so there is no month without it and
//! the arrows go on from what can be seen.

use chrono::{Datelike as _, Days, Months, NaiveDate, Weekday};

/// Weeks shown. A month touches at most six, and with always as many the
/// calendar does not jump from month to month.
pub(super) const WEEKS: usize = 6;

/// One key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Go {
    Days(i32),
    Months(i32),
    WeekStart,
    WeekEnd,
}

/// Where `go` leads from `day`, in a week that starts with `first`. A shorter
/// month has its last day for the 31st. At either end of time the mark stays.
pub(super) fn go(day: NaiveDate, go: Go, first: Weekday) -> NaiveDate {
    let into_week = u64::from(day.weekday().days_since(first));
    let days = |by: i32| {
        let far = Days::new(u64::from(by.unsigned_abs()));
        if by < 0 {
            day.checked_sub_days(far)
        } else {
            day.checked_add_days(far)
        }
    };
    let there = match go {
        Go::Days(by) => days(by),
        Go::Months(by) if by < 0 => day.checked_sub_months(Months::new(by.unsigned_abs())),
        Go::Months(by) => day.checked_add_months(Months::new(by.unsigned_abs())),
        Go::WeekStart => day.checked_sub_days(Days::new(into_week)),
        Go::WeekEnd => day.checked_add_days(Days::new(6 - into_week)),
    };
    there.filter(|day| can_be_picked(*day)).unwrap_or(day)
}

/// The years with four digits, which every form of a date can say.
const YEARS: std::ops::RangeInclusive<i32> = 1000..=9999;

/// Whether the calendar takes `day`. The first and the last month it shows
/// have days of other years beside them.
pub(super) fn can_be_picked(day: NaiveDate) -> bool {
    YEARS.contains(&day.year())
}

/// The days shown for the month of `day`, week by week: all of the month, and
/// what fills up its first and its last weeks. Each stands under the name of
/// its weekday, also where [`can_be_picked`] says no.
pub(super) fn sheet(day: NaiveDate, first: Weekday) -> [[NaiveDate; 7]; WEEKS] {
    let start = day.with_day(1).unwrap_or(day);
    let into_week = u64::from(start.weekday().days_since(first));
    let begin = start
        .checked_sub_days(Days::new(into_week))
        .unwrap_or(start);
    std::array::from_fn(|week| {
        std::array::from_fn(|at| {
            let after = Days::new((week * 7 + at) as u64);
            begin.checked_add_days(after).unwrap_or(begin)
        })
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a date")
    }

    #[test]
    fn the_keys_go_where_they_say() {
        let monday = day(2026, 11, 30);
        let to = |by| go(monday, by, Weekday::Mon);
        assert_eq!(to(Go::Days(1)), day(2026, 12, 1));
        assert_eq!(to(Go::Days(-7)), day(2026, 11, 23));
        assert_eq!(to(Go::Months(1)), day(2026, 12, 30));
        assert_eq!(to(Go::Months(-9)), day(2026, 2, 28));
        assert_eq!(to(Go::WeekStart), monday);
        assert_eq!(to(Go::WeekEnd), day(2026, 12, 6));
        // Where a week starts with Sunday, Monday is its second day.
        assert_eq!(go(monday, Go::WeekStart, Weekday::Sun), day(2026, 11, 29));
        assert_eq!(go(monday, Go::WeekEnd, Weekday::Sun), day(2026, 12, 5));
    }

    #[test]
    fn the_mark_stays_at_the_end_of_time() {
        let last = day(9999, 12, 31);
        assert_eq!(go(last, Go::Days(1), Weekday::Mon), last);
        assert_eq!(go(last, Go::Months(1), Weekday::Mon), last);
    }

    /// The first and the last month there are have every day under its name,
    /// and no day of the year before or after can be picked.
    #[test]
    fn the_first_and_the_last_month_keep_their_columns() {
        for first in (0u8..7).map(|at| Weekday::try_from(at).expect("one of seven")) {
            for (month, outside) in [(day(1000, 1, 15), 999), (day(9999, 12, 15), 10_000)] {
                let weeks = sheet(month, first);
                for week in &weeks {
                    assert_eq!(week[0].weekday(), first, "{month}");
                }
                for one in weeks.iter().flatten() {
                    assert_eq!(can_be_picked(*one), one.year() != outside, "{one}");
                }
            }
        }
    }

    #[test]
    fn a_month_that_starts_with_the_week_begins_in_the_first_row() {
        // February 2027 has four whole weeks from Monday on.
        let weeks = sheet(day(2027, 2, 14), Weekday::Mon);
        assert_eq!(weeks[0][0], day(2027, 2, 1));
        assert_eq!(weeks[3][6], day(2027, 2, 28));
    }

    fn any_day() -> impl Strategy<Value = NaiveDate> {
        (1901i32..2199, 0u64..366).prop_map(|(year, after)| {
            day(year, 1, 1)
                .checked_add_days(Days::new(after))
                .expect("a day of that year or the next")
        })
    }

    fn any_first() -> impl Strategy<Value = Weekday> {
        (0u8..7).prop_map(|at| Weekday::try_from(at).expect("one of seven"))
    }

    proptest! {
        /// Every day of the month is there once, in the column of its weekday.
        #[test]
        fn a_sheet_has_all_of_its_month(day in any_day(), first in any_first()) {
            let weeks = sheet(day, first);
            let all: Vec<_> = weeks.iter().flatten().copied().collect();
            prop_assert!(all.windows(2).all(|two| two[0].succ_opt() == Some(two[1])));
            for week in &weeks {
                prop_assert_eq!(week[0].weekday(), first);
            }
            let same = |one: &&NaiveDate| (one.year(), one.month()) == (day.year(), day.month());
            let of_month = all.iter().filter(same).count();
            prop_assert_eq!(of_month, usize::from(day.num_days_in_month()));
            // The first week has some of it: none of the six is lost above.
            prop_assert!(weeks[0].iter().any(|one| one.month() == day.month()));
        }

        /// What a key does, the opposite key undoes, except for months, where
        /// the 31st is lost, and the ends of a week.
        #[test]
        fn a_step_back_undoes_a_step(day in any_day(), by in 1i32..40, first in any_first()) {
            let there = go(day, Go::Days(by), first);
            prop_assert_eq!(go(there, Go::Days(-by), first), day);
            let months = go(day, Go::Months(by), first);
            prop_assert_eq!(
                months.year() * 12 + months.month0() as i32,
                day.year() * 12 + day.month0() as i32 + by
            );
            prop_assert!(months.day() <= day.day());
            let start = go(day, Go::WeekStart, first);
            let end = go(day, Go::WeekEnd, first);
            prop_assert_eq!(start.weekday(), first);
            prop_assert_eq!((end - start).num_days(), 6);
            prop_assert!(start <= day && day <= end);
        }
    }
}
