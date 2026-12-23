//! The page as text.

use std::path::PathBuf;

use keepass::Database;
use keepass::db::{History, fields};

use super::*;
use crate::i18n::Language;
use crate::i18n::shown_in;

fn at(text: &str) -> DateTime<Utc> {
    text.parse().expect("a time")
}

fn now() -> DateTime<Utc> {
    at("2026-12-23T10:42:00Z")
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 30).expect("a day")
}

/// Puts an entry into the vault with its passwords, the oldest first, each
/// with the time it was set.
fn put(database: &mut Database, title: &str, passwords: &[(&str, &str)]) {
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected(fields::TITLE, title);
    entry.set_unprotected(fields::USERNAME, "me");
    entry.times.creation = Some(at("2024-01-01T00:00:00Z").naive_utc());
    let mut earlier = History::default();
    for (number, (since, password)) in passwords.iter().enumerate() {
        entry.set_protected(fields::PASSWORD, *password);
        entry.times.last_modification = Some(at(since).naive_utc());
        if number + 1 < passwords.len() {
            earlier.add_entry((*entry).clone());
        }
    }
    entry.history = Some(earlier);
}

fn vault(name: &str) -> PathBuf {
    PathBuf::from(format!(
        "/tmp/ferrispass-after-leave/{name}/Team Harbor.kdbx"
    ))
}

fn some_entries() -> Database {
    let old = "2025-03-01T12:00:00Z";
    let mut database = Database::new();
    put(&mut database, "Printer", &[(old, "printer")]);
    put(&mut database, "Mail", &[("2026-10-01T12:00:00Z", "mail")]);
    put(&mut database, "NHP 100", &[(old, "production")]);
    put(&mut database, "Door", &[("2026-12-05T12:00:00Z", "door")]);
    let new = |at| [(old, "before"), (at, "after")];
    put(&mut database, "Shop", &new("2026-12-01T12:00:00Z"));
    let mut wiki = new("2026-12-10T12:00:00Z");
    wiki[1].1 = "of the wiki";
    put(&mut database, "Wiki", &wiki);
    put(&mut database, "Paper", &[]);
    database
}

/// Opens a vault that comes from SharePoint.
fn opened(name: &str, database: Database) -> (AppState, OpenVaultId) {
    let path = vault(name);
    AppState::share_for_test(&path);
    let mut state = AppState::default();
    let id = state.open_in_front_for_test(&path, database);
    (state, id)
}

/// The same with the last day chosen.
fn opened_with(name: &str, database: Database, day: NaiveDate) -> (AppState, OpenVaultId) {
    let (mut state, id) = opened(name, database);
    state.keep_last_day(id, Some(day)).expect("kept");
    (state, id)
}

fn show(state: &AppState, id: OpenVaultId) -> AfterLeaveVm {
    let abilities = Abilities {
        open_in_sharepoint: true,
        change_team_password: true,
    };
    page(state, id, abilities, &now()).expect("a page")
}

fn list(vm: &AfterLeaveVm) -> Vec<String> {
    let mut lines = vec![format!("{} {} / {}", vm.name, vm.entries, vm.line)];
    for group in &vm.groups {
        lines.push(format!("[{}]", group.title));
        lines.extend(group.rows.iter().map(|row| {
            let second = row.second_line.as_deref().unwrap_or("-");
            format!("{} / {second}", row.title)
        }));
    }
    lines
}

fn steps(vm: &AfterLeaveVm) -> Vec<String> {
    let steps = vm.steps.iter().map(|step| {
        let number = if step.done {
            "+".to_string()
        } else {
            step.number.to_string()
        };
        let verb = step.verb.as_ref().map(|(word, _)| format!(" > {word}"));
        let bar = step
            .progress
            .as_ref()
            .map(|bar| format!(" ({})", bar.spoken));
        format!(
            "{number} {}. {}{}{}",
            step.title,
            step.why,
            bar.unwrap_or_default(),
            verb.unwrap_or_default()
        )
    });
    steps.collect()
}

#[test]
fn without_a_day_it_asks_for_one() {
    let (state, id) = opened("no-day", some_entries());
    let vm = show(&state, id);
    assert_eq!(
        list(&vm),
        [
            "Team Harbor 6 / No day chosen yet",
            "[Entries with a password]",
            "NHP 100 / me",
            "Door / me",
            "Mail / me",
            "Printer / me",
            "Shop / me",
            "Wiki / me",
        ]
    );
    assert_eq!(&*vm.day.text, "Choose the day");
    assert_eq!(vm.day.remove, None);
    assert_eq!(
        steps(&vm),
        [
            "1 Take away access. End the sharing of the file in SharePoint. \
             > Open in SharePoint",
            "2 Change the team password. Afterwards everyone who stays needs the new one. \
             > Change …",
            "3 Change the passwords of the entries. \
             Choose the last day. The list then shows what is still the same.",
            "4 Earlier versions in SharePoint. They still open with the old team password, \
             and so does every copy someone already has.",
        ]
    );
}

#[test]
fn with_a_day_it_says_what_is_left() {
    let (state, id) = opened_with("a-day", some_entries(), day());
    let vm = show(&state, id);
    assert_eq!(
        list(&vm),
        [
            "Team Harbor 6 / 3 old, 1 unknown, 2 new",
            "[Still the old password]",
            "NHP 100 / me",
            "Mail / me",
            "Printer / me",
            "[Not known whether new]",
            "Door / me",
            "[New since 11-30]",
            "Wiki / 12-10",
            "Shop / 12-01",
        ]
    );
    assert_eq!(&*vm.day.text, "2026-11-30");
    assert_eq!(vm.day.remove.as_deref(), Some("Remove the day"));
    assert_eq!(
        steps(&vm)[2],
        "3 Change the passwords of the entries. \
         2 of 6 are new since then. The list shows what is left. (2 of 6)"
    );
    shown_in::with(Language::German, || {
        let vm = show(&state, id);
        assert_eq!(
            list(&vm),
            [
                "Team Harbor 6 / 3 alt, 1 unbekannt, 2 neu",
                "[Noch das alte Passwort]",
                "NHP 100 / me",
                "Mail / me",
                "Printer / me",
                "[Nicht bekannt, ob neu]",
                "Door / me",
                "[Neu seit dem 11-30]",
                "Wiki / 12-10",
                "Shop / 12-01",
            ]
        );
        assert_eq!(
            steps(&vm)[2],
            "3 Passwörter der Einträge wechseln. \
             2 von 6 sind seitdem neu. Links steht, was noch fehlt. (2 von 6)"
        );
    });
}

/// Only what FerrisPass can see gets a check mark.
#[test]
fn a_check_mark_only_for_what_is_known() {
    let changed_on = |day: &str| {
        let mut database = Database::new();
        let new = [("2025-03-01T12:00:00Z", "a"), ("2026-12-10T12:00:00Z", "b")];
        put(&mut database, "Wiki", &new);
        database.meta.master_key_changed = Some(at(day).naive_utc());
        database
    };
    // On the last day itself does not count.
    let (state, id) = opened_with("checks", changed_on("2026-11-30T20:00:00Z"), day());
    let done = |vm: &AfterLeaveVm| vm.steps.each_ref().map(|step| step.done);
    let vm = show(&state, id);
    assert_eq!(done(&vm), [false, false, true, false]);
    assert_eq!(&*vm.line, "All new");
    assert_eq!(&*vm.steps[2].why, "The one entry is new since 11-30.");
    assert_eq!(vm.steps[2].progress, None);

    // The day is still there after the next unlock.
    let (mut state, id) = opened("checks", changed_on("2026-12-01T09:00:00Z"));
    let vm = show(&state, id);
    assert_eq!(done(&vm), [false, true, true, false]);
    assert_eq!(&*vm.steps[1].why, "Changed on 12-01.");
    assert_eq!(vm.steps[1].verb, None);
    // Without a day it says nothing about it.
    state.keep_last_day(id, None).expect("forgotten");
    assert_eq!(done(&show(&state, id)), [false; 4]);
}

/// Nothing to change is not the same as everything changed.
#[test]
fn a_vault_without_passwords_gets_no_check_mark() {
    let mut database = Database::new();
    put(&mut database, "Paper", &[]);
    let (state, id) = opened_with("no-passwords", database, day());
    let vm = show(&state, id);
    assert_eq!(list(&vm), ["Team Harbor 0 / No passwords to change"]);
    assert!(!vm.steps[2].done);
    assert_eq!(vm.steps[2].progress, None, "no bar of none");
    assert_eq!(
        &*vm.steps[2].why,
        "No entry in this vault has a password of its own."
    );
}

/// There the third step can never get its check mark, and it says why.
#[test]
fn a_vault_without_versions_says_that_it_cannot_tell() {
    let mut database = some_entries();
    database.meta.history_max_items = Some(0);
    let (state, id) = opened_with("no-versions", database, day());
    let vm = show(&state, id);
    assert_eq!(
        list(&vm),
        [
            "Team Harbor 6 / 3 old, 3 unknown",
            "[Still the old password]",
            "NHP 100 / me",
            "Mail / me",
            "Printer / me",
            "[Not known whether new]",
            "Door / me",
            "Shop / me",
            "Wiki / me",
        ]
    );
    assert_eq!(
        steps(&vm)[2],
        "3 Change the passwords of the entries. FerrisPass can\u{2019}t tell which are new, \
         because this vault keeps no earlier versions. What was changed since then is under \
         \u{201c}Not known whether new\u{201d}."
    );
}

#[test]
fn a_verb_is_there_only_when_it_works() {
    let (state, id) = opened("verbs", some_entries());
    let vm = page(&state, id, Abilities::default(), &now()).expect("a page");
    assert!(vm.steps.iter().all(|step| step.verb.is_none()));
}

#[test]
fn another_year_is_named() {
    let long_ago = NaiveDate::from_ymd_opt(2025, 2, 1).expect("a day");
    let (state, id) = opened_with("year", some_entries(), long_ago);
    let vm = show(&state, id);
    let groups: Vec<&str> = vm.groups.iter().map(|group| &*group.title).collect();
    assert!(groups.contains(&"New since 2025-02-01"), "{groups:?}");
}

#[test]
fn only_for_a_vault_other_people_read() {
    let mut state = AppState::default();
    let own = vault("own");
    let id = state.open_in_front_for_test(&own, some_entries());
    assert_eq!(
        after_leave(&state, id, Abilities::default(), Local::now()),
        None
    );
}
