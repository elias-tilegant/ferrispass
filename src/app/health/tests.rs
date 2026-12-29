//! The rules one by one. The random test of the page holds what is true for
//! any vault.

use chrono::{FixedOffset, NaiveDate, TimeDelta};
use proptest::prelude::*;

use super::leaving::{Past, Standing, end_of, judge};
use super::*;
use crate::domain::CustomField;
use crate::keepass::PasswordState;

fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("a time")
}

fn now() -> DateTime<Utc> {
    at("2026-12-23T10:00:00Z")
}

fn entry(title: &str, user: &str, url: &str) -> VaultEntry {
    VaultEntry {
        id: format!("{title}/{user}/{url}"),
        title: title.into(),
        username: user.into(),
        url: url.into(),
        ..VaultEntry::default()
    }
}

fn with_field(mut entry: VaultEntry, key: &str, value: &str) -> VaultEntry {
    entry.custom_fields.push(CustomField {
        key: key.into(),
        value: value.into(),
        protected: false,
    });
    entry
}

fn checked<'a>(entry: &'a VaultEntry, password: &'a str) -> Checked<'a> {
    Checked {
        vault: 0,
        entry,
        password: (!password.is_empty()).then_some(password),
        expires_at: None,
        estimate: Estimate::Done(Strength::Strong),
        hidden: false,
    }
}

/// How many logins there are among entries with one password.
fn places(entries: &[VaultEntry]) -> usize {
    let checked: Vec<Checked> = entries.iter().map(|one| checked(one, "pw")).collect();
    let found = check(&checked, &now());
    let places = found.shown.first().map_or(1, |finding| {
        finding.shared.as_ref().expect("reused").others + 1
    });
    for finding in &found.shown {
        assert_eq!(finding.shared.as_ref().expect("reused").others + 1, places);
    }
    places
}

// ------------------------------------------------------------- one login --

#[test]
fn the_same_user_of_the_same_website_is_one_login() {
    for (one, other) in [
        ("https://example.com", "https://example.com/account?id=1"),
        ("https://example.com", "http://www.example.com"),
        ("https://example.com", "accounts.example.com"),
        ("example.com", "https://login.example.com:443/"),
        ("https://www.login.example.com", "EXAMPLE.com."),
        ("https://accounts.example.co.uk", "https://example.co.uk"),
        ("https://appleid.apple.com", "https://idmsa.apple.com"),
        ("10.0.0.7", "https://10.0.0.7/"),
        ("cmd://tool", "cmd://tool"),
    ] {
        let entries = [entry("A", "Me", one), entry("B", " me ", other)];
        assert_eq!(places(&entries), 1, "{one} and {other}");
    }
}

#[test]
fn another_place_or_another_user_is_another_login() {
    for (one, other) in [
        ("https://example.com", "https://example.org"),
        // Two machines at home, each with its own "admin".
        ("https://nas.example.com", "https://router.example.com"),
        ("https://example.com", "https://nas.example.com"),
        ("https://192.168.1.5:3000", "https://192.168.1.5:9443"),
        // The word in front is the domain itself here.
        ("https://id.co.uk", "https://my.co.uk"),
        ("https://login.com", "https://account.com"),
    ] {
        let entries = [entry("A", "admin", one), entry("B", "admin", other)];
        assert_eq!(places(&entries), 2, "{one} and {other}");
    }
    let two_people = [
        entry("Ours", "me", "https://example.com"),
        entry("Ours", "you", "https://example.com"),
    ];
    assert_eq!(places(&two_people), 2);
}

#[test]
fn a_copy_is_the_same_login() {
    let door = entry("Door", "", "");
    assert_eq!(places(&[door.clone(), door.clone()]), 1, "in two vaults");
    assert_eq!(places(&[door.clone(), entry("Door - Copy", "", "")]), 1);
    assert_eq!(places(&[door.clone(), entry("Garage", "", "")]), 2);
    // Renamed in one of two copies of a vault.
    let mut renamed = entry("Front door", "", "");
    renamed.id = door.id.clone();
    assert_eq!(places(&[door, renamed]), 1);
    // The address or the user is missing in one of them.
    let full = entry("Shop", "me", "https://shop.example");
    assert_eq!(places(&[full.clone(), entry("shop", "me", "")]), 1);
    assert_eq!(places(&[full.clone(), entry("shop", "", "")]), 1);
    let other_title = entry("Books", "", "https://shop.example");
    assert_eq!(places(&[full.clone(), other_title]), 1);
    assert_eq!(places(&[entry("shop", "you", ""), full]), 2);
    // A missing title says nothing.
    let untitled = crate::keepass::repository::UNTITLED;
    let mut two = [entry(untitled, "", ""), entry(untitled, "", "")];
    two[1].id = "another".into();
    assert_eq!(places(&two), 2);
}

/// An entry without a user does not make one login of two people.
#[test]
fn two_users_are_never_one_login() {
    let router = entry("Admin", "", "https://router.example");
    let anna = entry("Admin", "anna", "");
    let bert = entry("Admin", "bert", "");
    assert_eq!(places(&[router.clone(), anna.clone(), bert.clone()]), 3);
    assert_eq!(places(&[bert, router, anna.clone()]), 3);
    // Copies of one entry in two vaults, and in one of them somebody else has
    // taken it over.
    let mut taken_over = entry("Admin", "carl", "");
    taken_over.id = anna.id.clone();
    assert_eq!(places(&[anna.clone(), taken_over.clone()]), 2);
    let mut nobody = entry("Admin", "", "");
    nobody.id = anna.id.clone();
    assert_eq!(places(&[anna, nobody, taken_over]), 2);
}

/// An entry that names less joins one that names more, wherever it stands.
#[test]
fn the_order_of_the_list_does_not_matter() {
    let entries = [
        entry("Shop", "", ""),
        entry("Shop", "me", "https://shop.example"),
        entry("Shop", "me", ""),
    ];
    for order in [[0, 1, 2], [2, 1, 0], [1, 0, 2], [0, 2, 1], [2, 0, 1]] {
        assert_eq!(places(&order.map(|at| entries[at].clone())), 1, "{order:?}");
    }
}

#[test]
fn an_sap_system_is_its_sid_client_and_host() {
    let brq = entry("BRQ 200", "N.WEISS", "");
    let renamed = with_field(entry("Quality", "n.weiss", ""), "SAP_SID", "BRQ");
    let renamed = with_field(renamed, "SAP_CLIENT", "200");
    assert_eq!(places(&[brq.clone(), renamed]), 1);
    assert_eq!(places(&[brq.clone(), entry("BRQ 100", "N.WEISS", "")]), 2);
    assert_eq!(places(&[brq.clone(), entry("BRP 200", "N.WEISS", "")]), 2);
    let on = |host| with_field(entry("PRD 100", "N.WEISS", ""), "SAP_HOST", host);
    assert_eq!(places(&[on("a.example"), on("A.example")]), 1);
    assert_eq!(places(&[on("a.example"), on("b.example")]), 2);
}

#[test]
fn a_network_is_its_name() {
    let network = |title, name| with_field(entry(title, "", ""), "SSID", name);
    let same = [network("At home", "Birch"), network("Wi-Fi", "Birch")];
    assert_eq!(places(&same), 1);
    let two = [network("Wi-Fi", "Birch"), network("Wi-Fi", "Guests")];
    assert_eq!(places(&two), 2);
}

// ------------------------------------------------------------- the lists --

#[test]
fn a_copy_of_a_login_does_not_count_as_a_place() {
    let entries = [
        entry("Books", "me", "https://books.example"),
        entry("Books", "me", "https://www.books.example"),
        entry("Club", "me", "https://club.example"),
        entry("Films", "me", "https://films.example"),
    ];
    let all: Vec<Checked> = entries.iter().map(|one| checked(one, "pw")).collect();
    let found = check(&all, &now());
    let with: Vec<(usize, Vec<usize>, usize)> = found
        .shown
        .iter()
        .map(|finding| {
            let shared = finding.shared.clone().expect("reused");
            (finding.at, shared.with, shared.others)
        })
        .collect();
    assert_eq!(
        with,
        [
            (0, vec![2, 3], 2),
            (1, vec![2, 3], 2),
            (2, vec![0, 3], 2),
            (3, vec![0, 2], 2),
        ]
    );
}

#[test]
fn dates_count_in_days_of_the_calendar() {
    let zone = FixedOffset::east_opt(3600).expect("a zone");
    let now = at("2026-12-23T22:30:00Z").with_timezone(&zone); // 23:30 there
    let due = |text| super::due(Some(at(text)), &now);
    assert_eq!(due("2026-12-23T22:30:00Z"), Some(Due::Since(0)));
    assert_eq!(due("2026-12-22T22:59:00Z"), Some(Due::Since(1)));
    assert_eq!(due("2026-12-20T10:00:00Z"), Some(Due::Since(3)));
    assert_eq!(due("2026-12-23T22:59:00Z"), Some(Due::In(0)));
    assert_eq!(due("2026-12-23T23:01:00Z"), Some(Due::In(1)));
    assert_eq!(due("2027-01-06T22:00:00Z"), Some(Due::In(14)));
    assert_eq!(due("2027-01-07T10:00:00Z"), None);
    assert_eq!(super::due(None, &now), None);
}

#[test]
fn an_entry_stands_under_its_most_urgent_reason_and_knows_the_others() {
    let one = entry("One", "me", "https://one.example");
    let two = entry("Two", "me", "https://two.example");
    let mut first = checked(&one, "pw");
    first.expires_at = Some(now() - TimeDelta::days(3));
    first.estimate = Estimate::Done(Strength::Weak);
    let mut second = checked(&two, "pw");
    second.estimate = Estimate::Done(Strength::Fair);
    let found = check(&[first, second], &now());
    assert_eq!(found.shown.len(), 2);
    assert_eq!(
        found.shown[0].reasons,
        [Reason::Expired, Reason::Reused, Reason::Guessable]
    );
    assert_eq!(found.shown[0].due, Some(Due::Since(3)));
    assert_eq!(found.shown[1].reasons, [Reason::Reused, Reason::Guessable]);
}

#[test]
fn the_lists_are_in_the_order_of_their_urgency() {
    let titles = ["Old", "NHP 100", "Zoo", "Ant", "Bee", "Cat", "Dog", "Eel"];
    let entries = titles.map(|title| entry(title, "me", ""));
    let mut all = entries.each_ref().map(|one| checked(one, ""));
    let days = |days| Some(now() + TimeDelta::days(days));
    all[0].expires_at = days(-30);
    all[1].expires_at = days(-2); // production
    all[2].expires_at = days(3);
    all[3].expires_at = days(5);
    all[4].password = Some("shared by b and g");
    all[5].estimate = Estimate::Done(Strength::Fair);
    all[6].password = Some("shared by b and g");
    all[7].estimate = Estimate::Done(Strength::Weak);
    let found = check(&all, &now());
    let order: Vec<&str> = found.shown.iter().map(|one| titles[one.at]).collect();
    assert_eq!(
        order,
        ["NHP 100", "Old", "Zoo", "Ant", "Bee", "Dog", "Eel", "Cat"]
    );
}

#[test]
fn entries_with_one_password_stand_next_to_each_other() {
    let entries = ["Ant", "Bee", "Cat", "Dog"].map(|title| entry(title, "me", ""));
    let passwords = ["x", "y", "y", "x"];
    let all: Vec<Checked> = (0..4)
        .map(|at| checked(&entries[at], passwords[at]))
        .collect();
    let order: Vec<usize> = check(&all, &now()).shown.iter().map(|one| one.at).collect();
    assert_eq!(order, [0, 3, 1, 2]);
}

/// Entries with one password are sorted by the title of the first of them. That
/// title can be long, and there can be tens of thousands of entries, so it
/// must not be there once for each of them.
#[test]
fn a_long_title_is_sorted_by_once() {
    let taken = |entries: usize| {
        let mut entries: Vec<VaultEntry> = (0..entries)
            .map(|number| entry(&number.to_string(), "me", ""))
            .collect();
        // It comes before the others, so the set is named after it.
        entries[0].title = "!".to_string() + &"\u{c4}".repeat(1_500_000);
        let all: Vec<Checked> = entries.iter().map(|one| checked(one, "pw")).collect();
        let start = std::time::Instant::now();
        let found = check(&all, &now());
        let taken = start.elapsed();
        assert_eq!(found.shown.len(), entries.len());
        taken
    };
    // Once for each would take a hundred times as long. A busy Mac can hold
    // one of the two up, but not every time.
    let tries = [(); 3].map(|()| (taken(10), taken(1_000)));
    assert!(
        tries.iter().any(|(few, many)| *many < *few * 10),
        "{tries:?}"
    );
}

/// The password of an entry with a hidden notice is still the password of
/// another login.
#[test]
fn a_hidden_notice_is_counted_and_still_known_to_the_others() {
    let entries = [entry("One", "me", ""), entry("Two", "me", "")];
    let mut all = entries.each_ref().map(|one| checked(one, "pw"));
    all[0].hidden = true;
    let found = check(&all, &now());
    assert_eq!(
        found.hidden.iter().map(|one| one.at).collect::<Vec<_>>(),
        [0]
    );
    assert_eq!(
        found.shown.iter().map(|one| one.at).collect::<Vec<_>>(),
        [1]
    );
}

#[test]
fn what_cannot_be_longer_is_not_easy_to_guess() {
    let to_estimate = has_a_password_to_estimate;
    let card = with_field(entry("Giro", "", ""), "Number", "4000 1234");
    assert!(to_estimate(&card, "471100000"), "a number alone is no card");
    assert!(!to_estimate(
        &with_field(card.clone(), "holder", "N"),
        "4711"
    ));
    assert!(!to_estimate(&with_field(card, "PIN", "4711"), "pin 4711"));
    assert!(!to_estimate(
        &with_field(entry("Visa", "", ""), "cvv", "123"),
        "4711"
    ));

    let door = entry("Front door", "", "");
    assert!(!to_estimate(&door, "4711"));
    assert!(!to_estimate(&door, "12345678"));
    assert!(to_estimate(&door, "123456789"));
    assert!(to_estimate(&door, "4711a"));
    // For a login the same digits are a password that could be longer.
    assert!(to_estimate(
        &entry("Bank", "", "https://bank.example"),
        "4711"
    ));
    assert!(to_estimate(&entry("Router", "admin", ""), "123456"));
    assert!(to_estimate(&entry("NHP 100", "", ""), "123456"));
    assert!(to_estimate(&with_field(door, "SSID", "Birch"), "12345678"));
}

#[test]
fn a_password_without_its_estimate_is_counted_as_waiting() {
    let one = entry("One", "me", "");
    let mut waiting = checked(&one, "pw");
    waiting.estimate = Estimate::Pending(None);
    let found = check(&[waiting], &now());
    assert_eq!((found.pending, found.shown.len()), (1, 0));
    assert_eq!(check(&[checked(&one, "pw")], &now()).pending, 0);
}

/// A new title does not make a password better.
#[test]
fn while_it_is_estimated_again_the_last_estimate_counts() {
    let one = entry("One", "me", "");
    for (before, shown) in [
        (Strength::Weak, 1),
        (Strength::Fair, 1),
        (Strength::Strong, 0),
    ] {
        let mut again = checked(&one, "pw");
        again.estimate = Estimate::Pending(Some(before));
        let found = check(&[again], &now());
        assert_eq!((found.pending, found.shown.len()), (1, shown), "{before:?}");
    }
}

// ------------------------------------------------------ somebody who leaves --

fn past<'a>(created: &str, states: &[(&str, &'a str)]) -> Past<'a> {
    let state = |(since, password): &(&str, &'a str)| PasswordState {
        since: (!since.is_empty()).then(|| at(since)),
        password,
    };
    let (now, earlier) = states.split_last().expect("today's password");
    Past {
        counts: true,
        created_at: (!created.is_empty()).then(|| at(created)),
        now: state(now),
        earlier: earlier.iter().map(state).collect(),
    }
}

const JUNE: &str = "2026-06-01T08:00:00Z";
const AUGUST: &str = "2026-08-01T08:00:00Z";
const DAY: &str = "2026-12-01T00:00:00Z";
const LATER: &str = "2026-12-05T08:00:00Z";
const BETWEEN: &str = "2026-12-07T08:00:00Z";
const LAST: &str = "2026-12-10T08:00:00Z";

fn standings(pasts: &[Past<'_>]) -> Vec<Standing> {
    judge(pasts, at(DAY), true).into_iter().flatten().collect()
}

#[test]
fn how_an_entry_stands_after_somebody_left() {
    let new = |since| Standing::New(Some(at(since)));
    for (says, created, states, stands) in [
        ("never changed", JUNE, vec![(JUNE, "a")], Standing::Old),
        (
            "another password since",
            JUNE,
            vec![(JUNE, "a"), (LATER, "b")],
            new(LATER),
        ),
        (
            "changed before that day",
            JUNE,
            vec![(JUNE, "a"), (AUGUST, "b")],
            Standing::Old,
        ),
        (
            "only the title changed since",
            JUNE,
            vec![(JUNE, "a"), (LATER, "a")],
            Standing::Old,
        ),
        (
            "a new password, then a new title",
            JUNE,
            vec![(JUNE, "a"), (LATER, "b"), (LAST, "b")],
            new(LATER),
        ),
        (
            "back to the password of that day",
            JUNE,
            vec![(JUNE, "a"), (LATER, "b"), (LAST, "a")],
            Standing::Old,
        ),
        (
            "back to one from before that day",
            JUNE,
            vec![(JUNE, "a"), (AUGUST, "b"), (LAST, "a")],
            Standing::Old,
        ),
        (
            "the versions do not reach back",
            JUNE,
            vec![(LATER, "b"), (LAST, "b")],
            Standing::Unknown,
        ),
        (
            "no versions at all",
            JUNE,
            vec![(LATER, "b")],
            Standing::Unknown,
        ),
        (
            "they do not reach back, but show a change",
            JUNE,
            vec![(LATER, "a"), (LAST, "b")],
            new(LAST),
        ),
        (
            "not there on that day",
            LATER,
            vec![(LATER, "b")],
            new(LATER),
        ),
        ("no times at all", "", vec![("", "a")], Standing::Unknown),
        (
            "a version without a time has the password",
            JUNE,
            vec![("", "b"), (JUNE, "a"), (LATER, "b")],
            Standing::Unknown,
        ),
        (
            "a version without a time had another",
            JUNE,
            vec![("", "a"), (LATER, "b")],
            Standing::Unknown,
        ),
        (
            "KeePassXC has made up the time of creation",
            LAST,
            vec![(LATER, "a")],
            Standing::Unknown,
        ),
        (
            "the same with a new title since",
            BETWEEN,
            vec![(LATER, "a"), (LAST, "a")],
            Standing::Unknown,
        ),
        (
            "the same with another password since",
            BETWEEN,
            vec![(LATER, "a"), (LAST, "b")],
            new(LAST),
        ),
        (
            "today's time is missing, a version is from after that day",
            JUNE,
            vec![(LATER, "a"), ("", "b")],
            Standing::New(None),
        ),
        (
            "today's time is missing, the version is from before",
            JUNE,
            vec![(JUNE, "a"), ("", "b")],
            Standing::Unknown,
        ),
    ] {
        assert_eq!(standings(&[past(created, &states)]), [stands], "{says}");
        // The order of the versions in the file says nothing.
        let mut turned = past(created, &states);
        turned.earlier.reverse();
        assert_eq!(standings(&[turned]), [stands], "{says}, turned around");
        // Without versions the file cannot show that a password is new, only
        // that one is old.
        let judged = judge(&[past(created, &states)], at(DAY), false);
        let expected = match stands {
            Standing::Old => Standing::Old,
            Standing::Unknown | Standing::New(_) => Standing::Unknown,
        };
        assert_eq!(judged, [Some(expected)], "{says}, without versions");
    }
}

/// A password from before that day is known wherever it stands today.
#[test]
fn a_known_password_does_not_get_new_in_another_entry() {
    let mut deleted = past(JUNE, &[(JUNE, "a")]);
    deleted.counts = false;
    let copied = past(LATER, &[(LATER, "a")]);
    let taken = past(JUNE, &[(JUNE, "x"), (LATER, "a")]);
    let judged = judge(&[deleted, copied, taken], at(DAY), true);
    assert_eq!(judged, [None, Some(Standing::Old), Some(Standing::Old)]);
}

#[test]
fn the_last_day_belongs_to_the_one_who_leaves() {
    let day = NaiveDate::from_ymd_opt(2026, 11, 30).expect("a day");
    let berlin = FixedOffset::east_opt(3600).expect("a zone");
    assert_eq!(end_of(day, &berlin), at("2026-11-30T23:00:00Z"));
    assert_eq!(end_of(day, &Utc), at(DAY));
}

proptest! {
    /// Whatever the entries say: two that name different users or different
    /// places are two logins, and an entry more never makes them one.
    #[test]
    fn what_differs_is_never_one_login(
        entries in proptest::collection::vec((0usize..3, 0usize..4, 0usize..3, 0usize..5), 2..7),
    ) {
        let entries: Vec<VaultEntry> = entries
            .iter()
            .map(|(title, user, url, id)| {
                let title = ["Admin", "Router", ""][*title];
                let user = ["", "anna", "bert", "carl"][*user];
                let url = ["", "https://a.example", "https://b.example"][*url];
                let mut entry = entry(title, user, url);
                entry.id = format!("id {id}");
                entry
            })
            .collect();
        let logins = logins::logins(entries.iter());
        let differ = |one: &str, other: &str| !one.is_empty() && !other.is_empty() && one != other;
        for (one, login) in entries.iter().zip(&logins) {
            for (other, its_login) in entries.iter().zip(&logins) {
                let two = differ(&one.username, &other.username) || differ(&one.url, &other.url);
                prop_assert!(!two || login != its_login, "{one:?} and {other:?}");
            }
        }
    }
}
