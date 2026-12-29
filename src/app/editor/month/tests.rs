use super::*;

#[test]
fn a_month_is_over_when_its_last_day_is() {
    for (at, (typed, day, shown)) in [
        ("11/29", (2029, 11, 30), "11/29"),
        ("1/30", (2030, 1, 31), "01/30"),
        (" 02 / 28 ", (2028, 2, 29), "02/28"),
        ("02/2027", (2027, 2, 28), "02/27"),
        ("12.29", (2029, 12, 31), "12/29"),
        ("12-2029", (2029, 12, 31), "12/29"),
        ("1129", (2029, 11, 30), "11/29"),
        ("112029", (2029, 11, 30), "11/29"),
        ("06/1999", (1999, 6, 30), "06/1999"),
    ]
    .into_iter()
    .enumerate()
    {
        let (year, month, last) = day;
        let day = NaiveDate::from_ymd_opt(year, month, last);
        assert_eq!(last_day_of(typed), day, "number {at}");
        let read = month_text(day.expect("a day"));
        assert_eq!(read, shown);
        assert_eq!(last_day_of(&read), day, "what is shown can be read again");
    }
}

#[test]
fn what_is_no_month_is_told() {
    for (at, typed) in [
        "",
        " ",
        "/",
        "1",
        "11",
        "11/",
        "11/2",
        "11/202",
        "0/29",
        "13/29",
        "1329",
        "129",
        "11/29/1",
        "2029/11",
        "11/20290",
        "Nov 29",
        "11/29x",
        "\u{661}\u{661}/29",
        "99999999999/29",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(last_day_of(typed), None, "number {at}");
    }
}

#[test]
fn no_day_is_too_far_away() {
    for day in [NaiveDate::MAX, NaiveDate::MIN] {
        assert!(month_text(day).contains('/'));
    }
}
