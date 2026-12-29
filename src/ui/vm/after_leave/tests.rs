//! The page as text.

use std::path::PathBuf;

use gpui::{AppContext as _, TestAppContext};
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
        open_in_browser: true,
        change_team_password: true,
    };
    page(state, id, abilities, &now()).expect("a page")
}

fn list(vm: &AfterLeaveVm) -> Vec<String> {
    let mut lines = vec![format!("{} {} / {}", vm.name, vm.entries, vm.line)];
    for group in &vm.groups {
        lines.push(format!("[{}]", group.title));
        lines.extend(group.rows.iter().map(|row| {
            let second = row.under_the_title().unwrap_or("-".into());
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
            "1 Remove access. In SharePoint, stop sharing the file with this person. \
             > Open in SharePoint",
            "2 Change the vault’s master password. Afterwards everyone who stays needs the new one. \
             > Change…",
            "3 Change the passwords of the entries. \
             Choose the last day. The list then shows what is still the same.",
            "4 Version history in SharePoint. The older files there still open with the old \
             master password, and so does every copy someone already has.",
        ]
    );
}

/// Whoever shares it out of their OneDrive finds no SharePoint to go to.
#[test]
fn the_steps_name_the_place_the_file_is_in() {
    let (state, id) = opened("onedrive", some_entries());
    let path = state.open_vault_path(id).expect("open").to_path_buf();
    AppState::share_in_onedrive_for_test(&path);
    let steps = steps(&show(&state, id));
    assert_eq!(
        [&steps[0], &steps[3]],
        [
            "1 Remove access. In OneDrive, stop sharing the file with this person. \
             > Open in OneDrive",
            "4 Version history in OneDrive. The older files there still open with the old \
             master password, and so does every copy someone already has.",
        ]
    );
    assert!(steps.iter().all(|step| !step.contains("SharePoint")));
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
            "[Can’t tell if changed]",
            "Door / me",
            "[Changed since 11-30]",
            "Wiki / 12-10",
            "Shop / 12-01",
        ]
    );
    assert_eq!(&*vm.day.text, "2026-11-30");
    assert_eq!(vm.day.remove.as_deref(), Some("Remove the day"));
    assert_eq!(
        steps(&vm)[2],
        "3 Change the passwords of the entries. \
         2 of 6 have been changed since then. The list shows what is left. (2 of 6)"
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
                "[Nicht bekannt, ob geändert]",
                "Door / me",
                "[Geändert seit dem 11-30]",
                "Wiki / 12-10",
                "Shop / 12-01",
            ]
        );
        assert_eq!(
            steps(&vm)[2],
            "3 Passwörter der Einträge ändern. \
             2 von 6 wurden seitdem geändert. Links steht, was noch fehlt. (2 von 6)"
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
    assert_eq!(
        &*vm.steps[2].why,
        "The one password has been changed since 11-30."
    );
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

/// Whoever left can still open the file with what it says. So as long as the
/// last changes are not in it, nothing is done, and the page says why.
#[gpui::test]
fn nothing_is_done_before_it_is_in_the_file(cx: &mut TestAppContext) {
    let mut database = Database::new();
    let new = [("2025-03-01T12:00:00Z", "a"), ("2026-12-10T12:00:00Z", "b")];
    put(&mut database, "Wiki", &new);
    database.meta.master_key_changed = Some(at("2026-12-01T09:00:00Z").naive_utc());
    let path = vault("not-in-the-file");
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let id = state.open_in_front_for_test(&path, database);
        let wiki = state.vault_health().expect("open").key(0);
        // In a vault of one's own this goes into the file.
        state.hide_notice(&wiki, true, cx).expect("hidden");
        AppState::share_for_test(&path);
        state.keep_last_day(id, Some(day())).expect("kept");
        let look = |state: &AppState| {
            let vm = show(state, id);
            assert_eq!(vm.steps[1].verb, None, "it was changed");
            assert_eq!(vm.steps[2].progress, None, "a full bar would say done");
            let step = |at: usize| (vm.steps[at].done, vm.steps[at].why.to_string());
            (vm.line.to_string(), step(1), step(2))
        };
        let not_done = |line: &str, why: &str| {
            let step = (false, why.to_string());
            (line.to_string(), step.clone(), step)
        };

        assert_eq!(state.file_state(id), Some(FileState::Writing));
        let saving = not_done("Still saving\u{2026}", "Still saving\u{2026}");
        assert_eq!(look(state), saving);
        shown_in::with(Language::German, || {
            let saving = not_done(
                "Wird noch gesichert \u{2026}",
                "Wird noch gesichert \u{2026}",
            );
            assert_eq!(look(state), saving);
        });

        state.fail_save_for_test(SaveTrouble::NoRoom);
        let failed = "Not saved. The disk is full.";
        assert_eq!(look(state), not_done("Not saved", failed));
        shown_in::with(Language::German, || {
            let failed = "Nicht gesichert. Auf dem Laufwerk ist kein Platz mehr.";
            assert_eq!(look(state), not_done("Nicht gesichert", failed));
        });

        state.save_for_test(id);
        let (line, team_password, entries) = look(state);
        assert_eq!(line, "All new");
        assert_eq!(team_password, (true, "Changed on 12-01.".into()));
        assert_eq!(
            entries,
            (
                true,
                "The one password has been changed since 11-30.".into()
            )
        );
    });
}

/// What is left to do is that, whether or not the file has the rest. That the
/// new passwords are not in it stands under the name of the vault. While they
/// are being saved the counts stay there, or the line would change twice with
/// every password.
#[gpui::test]
fn a_failed_save_hides_nothing_that_is_left(cx: &mut TestAppContext) {
    let path = vault("left");
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let id = state.open_in_front_for_test(&path, some_entries());
        let door = state.vault_health().expect("open").key(0);
        // In a vault of one's own this goes into the file.
        state.hide_notice(&door, true, cx).expect("hidden");
        AppState::share_for_test(&path);
        state.keep_last_day(id, Some(day())).expect("kept");
        assert_eq!(state.file_state(id), Some(FileState::Writing));
        let saving = show(state, id);
        assert_eq!(&*saving.line, "3 old, 1 unknown, 2 new");
        assert!(saving.steps[2].progress.is_some());

        state.fail_save_for_test(SaveTrouble::NoRoom);
        let failed = show(state, id);
        assert_eq!(&*failed.line, "Not saved");
        shown_in::with(Language::German, || {
            assert_eq!(&*show(state, id).line, "Nicht gesichert");
        });
        let line = saving.line.clone();
        assert_eq!(AfterLeaveVm { line, ..failed }, saving);
    });
}

/// A save that failed is nothing to say here while no password is new.
#[test]
fn a_failed_save_without_a_new_password_leaves_the_counts() {
    let mut database = Database::new();
    put(&mut database, "Mail", &[("2025-03-01T12:00:00Z", "a")]);
    let (mut state, id) = opened_with("none-new", database, day());
    let before = show(&state, id);
    assert_eq!(&*before.line, "1 old");
    state.fail_vault_save_for_test(id);
    assert_eq!(show(&state, id), before);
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
            "[Can’t tell if changed]",
            "Door / me",
            "Shop / me",
            "Wiki / me",
        ]
    );
    assert_eq!(
        steps(&vm)[2],
        "3 Change the passwords of the entries. FerrisPass can’t tell which passwords \
         were changed, because this vault keeps no earlier versions. Entries with any change \
         since then are under “Can’t tell if changed”."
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
    assert!(groups.contains(&"Changed since 2025-02-01"), "{groups:?}");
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

/// Two entries of one name, each in the folder of its customer.
#[test]
fn entries_that_read_the_same_say_their_folder() {
    let mut database = Database::new();
    for (folder, title) in [
        ("Nordhafen", "Portal"),
        ("Brenner", "portal"),
        ("Brenner", "Mail"),
    ] {
        let mut root = database.root_mut();
        let mut group = root.add_group();
        group.name = folder.into();
        let mut entry = group.add_entry();
        entry.set_unprotected(fields::TITLE, title);
        entry.set_unprotected(fields::USERNAME, "me");
        entry.set_protected(fields::PASSWORD, title);
        entry.times.last_modification = Some(at("2025-03-01T12:00:00Z").naive_utc());
    }
    let (state, id) = opened_with("alike", database, day());
    let vm = show(&state, id);
    let mut rows = list(&vm)[2..].to_vec();
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            "Mail / me",
            "Portal / Nordhafen · me",
            "portal / Brenner · me"
        ]
    );
    let rows = &vm.groups[0].rows;
    let mail = rows.iter().find(|row| row.title == "Mail").expect("a row");
    assert_eq!(
        mail.folder.as_deref(),
        Some("Brenner"),
        "VoiceOver hears it"
    );
}

/// A title nobody can read is no title, whatever is in it, so two of those
/// read the same.
#[test]
fn a_title_nobody_can_read_is_untitled() {
    let mut database = Database::new();
    for (folder, title, user) in [
        ("Nordhafen", "", "me"),
        ("Brenner", "\u{200b}", "\u{200b}"),
        ("\u{200b}", " \u{202e}", "me"),
    ] {
        let mut root = database.root_mut();
        let mut group = root.add_group();
        group.name = folder.into();
        let mut entry = group.add_entry();
        entry.set_unprotected(fields::TITLE, title);
        entry.set_unprotected(fields::USERNAME, user);
        entry.set_protected(fields::PASSWORD, folder);
        entry.times.last_modification = Some(at("2025-03-01T12:00:00Z").naive_utc());
    }
    let (state, id) = opened_with("untitled", database, day());
    let mut rows = list(&show(&state, id))[2..].to_vec();
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            "Untitled / Brenner",
            "Untitled / Nordhafen · me",
            "Untitled / Untitled folder · me"
        ]
    );
}

/// The page is about one of two vaults with the same name.
#[test]
fn a_vault_that_reads_the_same_says_its_folder() {
    let (mut state, id) = opened("one-name", some_entries());
    assert_eq!(show(&state, id).name, "Team Harbor");
    state.remember_for_test(vault("another"));
    assert_eq!(show(&state, id).name, "Team Harbor in one-name");
}

/// On a Mac every text of a day makes a formatter, and an import gives all
/// entries the same day.
#[test]
fn a_day_is_written_once_however_many_entries_have_it() {
    let written = |entries: usize| {
        let mut database = Database::new();
        for at in 0..entries {
            let password = format!("password {at}");
            let passwords = [
                ("2025-03-01T12:00:00Z", "before"),
                ("2026-12-01T12:00:00Z", &*password),
            ];
            put(&mut database, &format!("Entry {at}"), &passwords);
        }
        let (state, id) = opened_with(&format!("days-{entries}"), database, day());
        let before = crate::i18n::fmt::days_written();
        let vm = show(&state, id);
        assert_eq!(vm.entries, entries);
        crate::i18n::fmt::days_written() - before
    };
    assert_eq!(written(40), written(1));
}

/// The page has the names of a team's logins and the day somebody was there
/// last. A log has neither.
#[test]
fn a_log_does_not_say_who_has_left() {
    let (state, id) = opened_with("log", some_entries(), day());
    let vm = show(&state, id);
    let texts = crate::ui::vm::security::said::when_someone_leaves(&vm).join("\n");
    for part in ["Team Harbor", "NHP 100", "11-30", "me"] {
        assert!(texts.contains(part), "the page says it: {part}");
    }
    for printed in [format!("{vm:?}"), format!("{vm:#?}")] {
        let mut rest = printed;
        for row in vm.groups.iter().flat_map(|group| &group.rows) {
            rest = rest.replace(&format!("{:?}", row.key.id), "");
        }
        assert!(!rest.contains('"') && !rest.contains("2026"), "{rest}");
    }
}
