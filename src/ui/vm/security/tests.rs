//! The page as text, scene by scene.

use std::path::{Path, PathBuf};

use chrono::{NaiveDate, TimeDelta, TimeZone};
use gpui::{AppContext as _, TestAppContext};
use keepass::Database;
use keepass::db::{EntryMut, GroupMut, fields};

use super::*;
use crate::app::EntryInVault;
use crate::i18n::Language;
use crate::i18n::shown_in;
use crate::keepass::EntryDraft;

/// Long and not a word.
const STRONG: [&str; 4] = [
    "kGx7#pQ!v2Lm9Rt",
    "Wz4%tB8&nH1@yCe",
    "uP6^sJ3*fD0(aXq",
    "eR5)gK2_hN9+oVi",
];

/// An entry to put into a vault.
#[derive(Clone, Default)]
struct Held {
    title: &'static str,
    user: &'static str,
    password: &'static str,
    url: &'static str,
    /// Days from [`now`].
    expires: Option<i64>,
    hidden: bool,
}

fn held(title: &'static str, password: &'static str) -> Held {
    Held {
        title,
        user: "me",
        password,
        ..Held::default()
    }
}

fn now() -> DateTime<Local> {
    let day = NaiveDate::from_ymd_opt(2026, 12, 23).expect("a day");
    let at = day.and_hms_opt(10, 42, 0).expect("a time");
    Local.from_local_datetime(&at).earliest().expect("a time")
}

fn around() -> Around {
    Around {
        now: now(),
        sap_gui: true,
        typing: true,
    }
}

fn database(entries: &[Held]) -> Database {
    let mut database = Database::new();
    let mut root = database.root_mut();
    for held in entries {
        fill(&mut root.add_entry(), held);
    }
    database
}

/// Each entry with the folders it is in, from the top. None are the vault
/// itself.
fn in_folders(entries: &[(&[&str], Held)]) -> Database {
    fn put(group: &mut GroupMut<'_>, folders: &[&str], held: &Held) {
        let [name, below @ ..] = folders else {
            return fill(&mut group.add_entry(), held);
        };
        let mut folder = group.add_group();
        folder.name = name.to_string();
        put(&mut folder, below, held);
    }
    let mut database = Database::new();
    for (folders, held) in entries {
        put(&mut database.root_mut(), folders, held);
    }
    database
}

fn fill(entry: &mut EntryMut<'_>, held: &Held) {
    entry.set_unprotected(fields::TITLE, held.title);
    entry.set_unprotected(fields::USERNAME, held.user);
    entry.set_unprotected(fields::URL, held.url);
    if !held.password.is_empty() {
        entry.set_protected(fields::PASSWORD, held.password);
    }
    if let Some(days) = held.expires {
        let at = now() + TimeDelta::days(days);
        entry.times.expires = Some(true);
        entry.times.expiry = Some(at.naive_utc());
    }
    entry.quality_check = held.hidden.then_some(false);
    // Older than any date below, unless a test changes the entry.
    let long_ago = Some((now() - TimeDelta::days(900)).naive_utc());
    entry.times.creation = long_ago;
    entry.times.last_modification = long_ago;
}

fn vault(name: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/ferrispass-security/{name}.kdbx"))
}

fn opened(path: &Path, entries: &[Held]) -> AppState {
    let mut state = AppState::default();
    state.open_in_front_for_test(path, database(entries));
    state.estimate_for_test(usize::MAX);
    state
}

fn page(state: &AppState) -> SecurityPage {
    let mut page = SecurityPage::default();
    assert!(page.refresh(state, &around()));
    page
}

fn vm(page: &SecurityPage) -> &SecurityVm {
    page.vm().expect("a page")
}

fn row<'a>(page: &'a SecurityPage, title: &str) -> &'a Row {
    let rows = vm(page).items.iter().filter_map(|item| match item {
        Item::Entry(row) => Some(&**row),
        Item::Group(_) => None,
    });
    let mut rows = rows.filter(|row| &*row.title == title);
    rows.next().expect("the row")
}

/// The list as somebody reads it.
fn list(page: &SecurityPage) -> Vec<String> {
    let vm = vm(page);
    let count = vm
        .count
        .map(|count| format!(" {count}"))
        .unwrap_or_default();
    let mut lines = vec![format!("{}{count} / {}", vm.title, vm.line)];
    lines.extend(vm.items.iter().map(|item| match item {
        Item::Group(name) => format!("[{name}]"),
        Item::Entry(row) => {
            let second = row.under_the_title().unwrap_or("-".into());
            let role = row.role.map(|role| format!(" ({role:?})"));
            let vault = row.names_vault.then(|| format!(" in {}", row.vault));
            let saved = match row.state {
                RowState::NeedsCare => "",
                RowState::NotDone => " ~",
                RowState::Saved => " +",
            };
            format!(
                "{}{} / {second}{}{saved}",
                row.title,
                role.unwrap_or_default(),
                vault.unwrap_or_default()
            )
        }
    }));
    lines.extend(vm.ends.iter().map(|end| match end {
        EndRow::Hidden { text, verb } => format!("{text} > {verb}"),
        EndRow::SomeoneLeaves { text, .. } => format!("{text} >"),
    }));
    lines
}

fn is_well(page: &SecurityPage) -> bool {
    match &vm(page).beside {
        Beside::Overview(overview) => overview.all_is_well(),
        Beside::Entry { .. } => panic!("an entry is selected"),
    }
}

fn overview(page: &SecurityPage) -> Vec<String> {
    let Beside::Overview(overview) = &vm(page).beside else {
        panic!("an entry is selected");
    };
    let mut lines = vec![overview.title.to_string()];
    lines.extend(overview.line.iter().map(|line| line.to_string()));
    lines.extend(overview.first.iter().map(|first| {
        format!(
            "{}: {} / {} > {}",
            first.label, first.title, first.reason, first.verb
        )
    }));
    let unsaved = overview.unsaved.iter();
    lines.extend(unsaved.map(|vault| format!("! {} {}", vault.title, vault.why)));
    let locked = overview.locked.iter();
    lines.extend(locked.map(|vault| format!("{}. {} > {}", vault.title, vault.why, vault.verb)));
    let counts = overview.counts.iter();
    lines.extend(counts.map(|count| format!("{} {}. {}", count.number, count.name, count.why)));
    lines.extend(overview.checks.iter().map(|check| match check {
        Check::Fine { title, why } => format!("+ {title}. {why}"),
        Check::Hidden { title, why, verb } => format!("{title}. {why} > {verb}"),
    }));
    assert!(!overview.unchecked.title.is_empty());
    assert!(!overview.unchecked.why.is_empty());
    lines
}

fn notice(page: &SecurityPage) -> &Notice {
    let Beside::Entry { notice, .. } = &vm(page).beside else {
        panic!("nothing is selected");
    };
    notice
}

fn beside_entry(page: &SecurityPage) -> Vec<String> {
    let notice = notice(page);
    let mut lines = vec![notice.headline.to_string()];
    lines.extend(notice.why.iter().map(|why| why.to_string()));
    lines.extend(notice.also.iter().map(|also| format!("also: {also}")));
    lines.extend(notice.steps.iter().map(|step| {
        let why = step.why.as_ref().map(|why| format!(" / {why}"));
        let verbs: Vec<String> = step
            .verbs
            .iter()
            .map(|verb| format!(" > {}", verb.word))
            .collect();
        format!(
            "{}. {}{}{}",
            step.number,
            step.title,
            why.unwrap_or_default(),
            verbs.concat()
        )
    }));
    lines.extend(notice.main.iter().map(|main| format!(">> {}", main.word)));
    lines
}

fn select(page: &mut SecurityPage, state: &AppState, title: &str) {
    let key = row(page, title).key.clone();
    page.select(Some(key));
    page.refresh(state, &around());
}

/// Gives the entry in front a new password, as the editor does.
fn change(state: &mut AppState, page: &mut SecurityPage, title: &str, password: &str) {
    let key = row(page, title).key.clone();
    write(state, &key, password);
    page.password_saved(&key, now());
}

/// Writes a password into an entry of the vault in front, and the page hears
/// nothing of it. A sync does that, and so does taking a password away.
fn write(state: &mut AppState, key: &EntryInVault, password: &str) {
    let password = password.to_string();
    let edit = |draft: &mut EntryDraft| draft.password = password.into();
    let document = state.document_for_test();
    document.change_entry(&key.id, edit).expect("changed");
}

fn german<R>(f: impl FnOnce() -> R) -> R {
    shown_in::with(Language::German, f)
}

/// The scene of the design: every reason, three logins with one password, an
/// entry of a vault behind the one on screen, one hidden, one vault locked.
/// `test` names the folder: the tests run at the same time.
fn full(test: &str) -> AppState {
    let vault = |name: &str| vault(&format!("{test}/{name}"));
    let same = STRONG[0];
    let system = Held {
        expires: Some(-3),
        ..held("NHP 100", STRONG[1])
    };
    let passport = Held {
        user: "",
        expires: Some(-1),
        ..held("Passport", "")
    };
    let mut state = opened(
        &vault("Team Harbor"),
        &[Held {
            expires: Some(8),
            ..held("Parking", STRONG[2])
        }],
    );
    state.open_in_front_for_test(
        &vault("Home"),
        database(&[
            system,
            passport,
            held("Shop", same),
            Held {
                url: "https://club.example",
                ..held("Sports club", same)
            },
            held("Movie night", same),
            held("Radio", "monkey12"),
            Held {
                hidden: true,
                ..held("Old forum", "forum")
            },
            held("Fine", STRONG[3]),
        ]),
    );
    state.estimate_for_test(usize::MAX);
    state.remember_for_test(vault("Attic"));
    AppState::share_for_test(&vault("Team Harbor"));
    state
}

#[test]
fn the_list_says_every_reason() {
    let state = full("list");
    assert_eq!(
        list(&page(&state)),
        [
            "Security 7 / Most urgent first",
            "[Expired]",
            "NHP 100 (Prd) / 3 days ago",
            "Passport / yesterday",
            "[Expires soon]",
            "Parking / in 8 days in Team Harbor",
            "[Reused]",
            "Movie night / same as Shop and Sports club",
            "Shop / same as Movie night and Sports club",
            "Sports club / same as Movie night and Shop",
            "[Easy to guess]",
            "Radio / me",
            "1 hidden > Show",
            "When someone leaves >",
        ]
    );
    german(|| {
        assert_eq!(
            list(&page(&state)),
            [
                "Sicherheit 7 / Das Dringendste zuerst",
                "[Abgelaufen]",
                "NHP 100 (Prd) / seit 3 Tagen",
                "Passport / seit gestern",
                "[Läuft bald ab]",
                "Parking / in 8 Tagen in Team Harbor",
                "[Mehrfach benutzt]",
                "Movie night / wie Shop und Sports club",
                "Shop / wie Movie night und Sports club",
                "Sports club / wie Movie night und Shop",
                "[Leicht zu erraten]",
                "Radio / me",
                "1 ausgeblendet > Zeigen",
                "Wenn jemand geht >",
            ]
        );
    });
}

#[test]
fn the_overview_says_what_comes_first() {
    let state = full("overview");
    assert_eq!(
        overview(&page(&state)),
        [
            "Things to take care of",
            "7 of 9 entries, checked on this Mac only.",
            "First: NHP 100 / Password expired 3 days ago > Start here",
            "“Attic” is locked. The entries in it have not been checked. > Unlock…",
            "2 Expired. The date in the entry has passed.",
            "1 Expires soon. Within the next 14 days.",
            "3 Reused. If one gets out, it opens the others too.",
            "1 Easy to guess. A program could guess it quickly.",
        ]
    );
    german(|| {
        assert_eq!(
            overview(&page(&state)),
            [
                "Darum solltest du dich kümmern",
                "7 von 9 Einträgen, nur auf diesem Mac geprüft.",
                "Zuerst: NHP 100 / Passwort seit 3 Tagen abgelaufen > Damit anfangen",
                "„Attic“ ist gesperrt. Die Einträge darin sind nicht geprüft. > Entsperren …",
                "2 Abgelaufen. Das Datum im Eintrag ist vorbei.",
                "1 Läuft bald ab. In den nächsten 14 Tagen.",
                "3 Mehrfach benutzt. Wer eins davon kennt, kommt auch in die anderen Zugänge.",
                "1 Leicht zu erraten. Ein Programm hätte es schnell erraten.",
            ]
        );
    });
}

#[test]
fn a_notice_has_its_three_steps() {
    let state = full("steps");
    let mut page = page(&state);
    let mut shown = |title: &str| {
        select(&mut page, &state, title);
        beside_entry(&page)
    };
    assert_eq!(
        shown("NHP 100"),
        [
            "Password expired 3 days ago",
            "1. Roll a new one here and copy it",
            "2. Change it in NHP 100 > Type in…",
            "3. Save it here after that / Once NHP 100 has accepted it.",
            ">> Change password",
        ]
    );
    assert_eq!(
        shown("Sports club"),
        [
            "The same password in three places",
            "Also for Movie night and Shop.",
            "1. Roll a new one here and copy it",
            "2. Change it on the website > Open website",
            "3. Save it here after that / Once the website has accepted it.",
            ">> Change password",
        ]
    );
    assert_eq!(
        shown("Radio"),
        [
            "Easy to guess",
            "A program could guess it quickly.",
            "1. Roll a new one here and copy it",
            "2. Change it where you sign in with it",
            "3. Save it here after that / Once it has been accepted there.",
            ">> Change password",
        ]
    );
    assert_eq!(
        shown("Parking"),
        [
            "Password expires in 8 days",
            "This affects everyone in “Team Harbor”.",
            "1. Roll a new one here and copy it",
            "2. Change it where you sign in with it",
            "3. Save it here after that / Once it has been accepted there.",
            ">> Change password",
        ]
    );
    // There is no password to change.
    assert_eq!(
        shown("Passport"),
        [
            "Expired yesterday",
            "Enter here what is valid now.",
            ">> Enter the new details",
        ]
    );
}

#[test]
fn the_steps_in_german() {
    let state = full("german");
    german(|| {
        let mut page = page(&state);
        select(&mut page, &state, "Sports club");
        assert_eq!(
            beside_entry(&page),
            [
                "Dasselbe Passwort an drei Stellen",
                "Auch bei Movie night und Shop.",
                "1. Hier ein neues würfeln und kopieren",
                "2. Auf der Website ändern > Website öffnen",
                "3. Erst dann hier sichern / Wenn die Website es angenommen hat.",
                ">> Passwort ändern",
            ]
        );
        let steps = &notice(&page).steps;
        assert_eq!(&*steps[1].spoken, "Schritt 2 von 3, Auf der Website ändern");
        select(&mut page, &state, "Parking");
        assert_eq!(
            beside_entry(&page)[1],
            "Das betrifft alle in „Team Harbor“."
        );
    });
}

/// The heading of a group is no row, so VoiceOver does not read it with one.
/// "Today" alone does not say whether something expired or will.
#[test]
fn a_row_says_that_it_is_about_a_date() {
    let entry = |title, days| Held {
        expires: Some(days),
        ..held(title, "")
    };
    let entries = [entry("Card", 0), entry("Club", 1), entry("Lease", -5)];
    let mut state = AppState::default();
    let mut database = database(&entries);
    // Two of them on the same day: one this morning, one tonight.
    let mut root = database.root_mut();
    let mut later = root.add_entry();
    later.set_unprotected(fields::TITLE, "Ticket");
    later.times.expires = Some(true);
    later.times.expiry = Some((now() + TimeDelta::hours(8)).naive_utc());
    state.open_in_front_for_test(&vault("says"), database);
    let page_ = page(&state);
    let says = |page: &SecurityPage, title| row(page, title).says.to_string();
    assert_eq!(says(&page_, "Card"), "Expired, today");
    assert_eq!(says(&page_, "Lease"), "Expired, 5 days ago");
    assert_eq!(says(&page_, "Ticket"), "Expires soon, today");
    assert_eq!(says(&page_, "Club"), "Expires soon, tomorrow");
    german(|| {
        let page = page(&state);
        assert_eq!(says(&page, "Card"), "Abgelaufen, seit heute");
        assert_eq!(says(&page, "Ticket"), "Läuft bald ab, heute");
    });
}

/// A button is there only when it can do what it says.
#[test]
fn a_step_offers_only_what_works() {
    let mut database = database(&[Held {
        expires: Some(-1),
        ..held("NHP 100", STRONG[0])
    }]);
    let id = database.root().entries().next().expect("one").id();
    let mut entry = database.entry_mut(id).expect("one");
    entry.set_unprotected("SAP_HOST", "nhp.example");
    entry.set_unprotected("SAP_INSTANCE", "00");
    let mut state = AppState::default();
    state.open_in_front_for_test(&vault("offers"), database);
    for (sap_gui, typing, expected) in [
        (true, true, &[StepAction::TypeIn, StepAction::SignIn][..]),
        (true, false, &[StepAction::SignIn]),
        (false, true, &[StepAction::TypeIn]),
        (false, false, &[]),
    ] {
        let around = Around {
            sap_gui,
            typing,
            ..around()
        };
        let mut page = SecurityPage::default();
        page.refresh(&state, &around);
        let key = row(&page, "NHP 100").key.clone();
        page.select(Some(key));
        page.refresh(&state, &around);
        let verbs = notice(&page).steps[1].verbs.iter();
        let actions: Vec<StepAction> = verbs.map(|verb| verb.action).collect();
        assert_eq!(actions, expected);
    }
}

/// An address the app would not open gets no button.
#[test]
fn no_website_button_for_an_address_that_is_none() {
    let entry = Held {
        url: "javascript:alert(1)",
        ..held("Radio", "monkey12")
    };
    let state = opened(&vault("address"), &[entry]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let step = &notice(&page).steps[1];
    assert_eq!(&*step.title, "Change it where you sign in with it");
    assert!(step.verbs.is_empty());
}

#[test]
fn the_other_reasons_stand_with_the_first() {
    let entry = Held {
        expires: Some(0),
        ..held("Radio", "monkey12")
    };
    let state = opened(&vault("also"), &[entry, held("Shop", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    assert_eq!(
        beside_entry(&page)[..3],
        [
            "Password expired today",
            "also: The same password in two places",
            "also: Easy to guess",
        ]
    );
}

#[test]
fn more_than_two_others_are_counted() {
    let titles = ["Ant", "Bee", "Cat", "Dog", "Eel"];
    let entries = titles.map(|title| held(title, STRONG[0]));
    let state = opened(&vault("many"), &entries);
    let mut english = page(&state);
    select(&mut english, &state, "Eel");
    assert_eq!(
        row(&english, "Eel").second_line.as_deref(),
        Some("same as Ant and 3 others")
    );
    assert_eq!(
        beside_entry(&english)[..2],
        [
            "The same password in five places",
            "Also for Ant and 3 others."
        ]
    );
    german(|| {
        let mut page = page(&state);
        select(&mut page, &state, "Eel");
        let second = row(&page, "Eel").second_line.as_deref();
        assert_eq!(second, Some("wie Ant und 3 weitere"));
        assert_eq!(
            beside_entry(&page)[..2],
            [
                "Dasselbe Passwort an fünf Stellen",
                "Auch bei Ant und 3 weiteren."
            ]
        );
    });
}

// ------------------------------------------------------- nothing left to do --

#[test]
fn with_nothing_left_every_check_is_named() {
    let state = opened(&vault("calm"), &[held("One", STRONG[0])]);
    let calm = page(&state);
    assert_eq!(list(&calm), ["Security / No notices"]);
    assert!(is_well(&calm));
    assert_eq!(
        overview(&calm),
        [
            "Nothing to do right now",
            "1 entry checked, on this Mac only.",
            "+ Nothing expired. Nothing expires within the next 14 days either.",
            "+ No password used twice. Every login has its own.",
            "+ None easy to guess. Estimated from length, words and patterns.",
        ]
    );
    german(|| {
        assert_eq!(
            overview(&page(&state)),
            [
                "Gerade nichts zu tun",
                "1 Eintrag geprüft, nur auf diesem Mac.",
                "+ Nichts abgelaufen. Auch in den nächsten 14 Tagen läuft nichts ab.",
                "+ Kein Passwort doppelt. Jeder Zugang hat sein eigenes.",
                "+ Keins leicht zu erraten. Geschätzt nach Länge, Wörtern und Mustern.",
            ]
        );
    });
}

/// A check for a reason a hidden entry has would not be true.
#[test]
fn a_hidden_notice_takes_the_place_of_its_check() {
    let entry = Held {
        hidden: true,
        expires: Some(4),
        ..held("Radio", "monkey12")
    };
    let state = opened(&vault("calm-hidden"), &[entry, held("One", STRONG[0])]);
    let mut page = page(&state);
    assert_eq!(list(&page), ["Security / 1 hidden"]);
    assert!(!is_well(&page), "somebody knows of two things");
    assert_eq!(
        overview(&page),
        [
            "Nothing else to do",
            "2 entries checked, on this Mac only.",
            "Expires soon. One notice is hidden. > Show",
            "+ No password used twice. Every login has its own.",
            "Easy to guess. One notice is hidden. > Show",
        ]
    );
    page.show_hidden();
    page.refresh(&state, &around());
    assert_eq!(
        list(&page),
        ["Security / 1 hidden", "[1 hidden]", "Radio / in 4 days"]
    );
    assert!(row(&page, "Radio").hidden);
    select(&mut page, &state, "Radio");
    let Beside::Entry { hidden, .. } = &vm(&page).beside else {
        panic!("an entry");
    };
    assert_eq!(*hidden, Some(true), "a check mark");
}

#[test]
fn with_a_locked_vault_it_is_nothing_else() {
    let mut state = opened(&vault("calm-locked"), &[held("One", STRONG[0])]);
    state.remember_for_test(vault("Attic"));
    assert!(!is_well(&page(&state)), "not all of it is checked");
    let lines = overview(&page(&state));
    assert_eq!(lines[0], "Nothing else to do");
    assert!(lines[2].starts_with("“Attic” is locked."), "{lines:?}");
}

#[test]
fn while_it_is_checking_nothing_is_called_done() {
    let mut state = AppState::default();
    let entries = [
        held("Radio", "monkey12"),
        held("Two", "two"),
        Held {
            expires: Some(-1),
            ..held("Shop", STRONG[0])
        },
    ];
    state.open_in_front_for_test(&vault("checking"), database(&entries[..2]));
    let nothing_yet = page(&state);
    assert_eq!(list(&nothing_yet), ["Security / Still checking…"]);
    assert_eq!(overview(&nothing_yet), ["Still checking…"]);
    assert!(!is_well(&nothing_yet));

    state.open_in_front_for_test(&vault("checking-too"), database(&entries[2..]));
    state.estimate_for_test(1);
    let some = page(&state);
    let expected = [
        "Security 1 / Still checking…",
        "[Expired]",
        "Shop / yesterday",
    ];
    assert_eq!(list(&some), expected, "no part of a group");
    let lines = overview(&some);
    assert_eq!(lines[..2], ["Things to take care of", "Still checking…"]);
    assert!(!lines.iter().any(|line| line.contains("entries, checked")));

    state.estimate_for_test(usize::MAX);
    assert_eq!(vm(&page(&state)).count, Some(3));
}

// -------------------------------------------------------- a visit to the page --

#[test]
fn a_saved_entry_keeps_its_place_and_the_next_one_is_known() {
    let same = STRONG[0];
    let path = vault("saved");
    let entries = ["Ant", "Bee", "Cat"].map(|title| held(title, same));
    let mut state = opened(&path, &entries);
    let mut page = page(&state);
    select(&mut page, &state, "Bee");
    change(&mut state, &mut page, "Bee", STRONG[1]);
    assert!(page.refresh(&state, &around()));
    let time = crate::i18n::fmt::time(&now());
    let with = |bee: &str| {
        [
            "Security 2 / Most urgent first".to_string(),
            "[Reused]".to_string(),
            "Ant / same as Cat".to_string(),
            format!("Bee / {bee}"),
            "Cat / same as Ant".to_string(),
        ]
    };
    assert_eq!(list(&page), with("checking… ~"), "no check mark yet");
    assert_eq!(notice(&page).tone, Tone::Underway);
    // Nor a way on, before it is known that this one is done.
    assert_eq!(beside_entry(&page), ["Checking the new password…"]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(list(&page), with(&format!("new password, {time} +")));
    assert_eq!(notice(&page).tone, Tone::Done);
    assert_eq!(
        beside_entry(&page),
        [
            "New password saved",
            "If something goes wrong: the old one is under “Earlier versions”.",
            ">> Continue with Cat",
        ]
    );

    // From the last one it goes on at the top, and the last login with that
    // password needs nothing any more.
    select(&mut page, &state, "Cat");
    change(&mut state, &mut page, "Cat", STRONG[2]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(
        list(&page),
        [
            "Security / No notices",
            "[Reused]",
            &format!("Bee / new password, {time} +"),
            &format!("Cat / new password, {time} +"),
        ]
    );
    assert_eq!(notice(&page).main, None, "nothing to go on with");
    page.select(None);
    page.refresh(&state, &around());
    assert_eq!(overview(&page)[0], "Nothing to do right now");

    page.leave();
    page.refresh(&state, &around());
    assert_eq!(list(&page), ["Security / No notices"]);
}

/// With the new password there is no notice any more, so there is none to
/// hide, also when the entry is marked as one to leave out.
#[test]
fn a_saved_entry_has_no_notice_to_hide() {
    let mut state = opened(&vault("saved-hide"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let offers = |page: &SecurityPage| match &vm(page).beside {
        Beside::Entry { hidden, .. } => hidden.is_some(),
        Beside::Overview(_) => panic!("an entry"),
    };
    assert!(offers(&page));
    change(&mut state, &mut page, "Radio", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    let id = row(&page, "Radio").key.id.clone();
    let document = state.document_for_test();
    document.set_left_out(&id, true).expect("left out");
    page.refresh(&state, &around());
    assert!(!offers(&page));
    let row = row(&page, "Radio");
    assert!(row.state == RowState::Saved && !row.hidden);
}

#[test]
fn after_the_last_one_it_goes_on_at_the_top() {
    let entries = [
        held("Ant", "monkey12"),
        held("Bee", "password1"),
        held("Cat", "qwertz"),
    ];
    let mut state = opened(&vault("wrap"), &entries);
    let mut page = page(&state);
    let last = list(&page).pop().expect("a row");
    let last = last.split(" / ").next().expect("a title").to_string();
    select(&mut page, &state, &last);
    change(&mut state, &mut page, &last, STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    let Some(MainAction::GoOn(next)) = notice(&page).main.clone().map(|main| main.action) else {
        panic!("a button to go on");
    };
    let first = vm(&page).items.iter().find_map(|item| match item {
        Item::Entry(row) => Some(row.key.clone()),
        Item::Group(_) => None,
    });
    assert_eq!(Some(next), first);
}

/// A new password can need care as well.
#[test]
fn a_new_password_that_is_no_better_is_not_called_done() {
    let mut state = opened(&vault("no-better"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    change(&mut state, &mut page, "Radio", "monkey13");
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(list(&page)[1..], ["[Easy to guess]", "Radio / me"]);
    assert_eq!(beside_entry(&page)[0], "Easy to guess");
}

/// A check mark is about the password that was saved. One that is gone again
/// has none, whether or not the page heard of it.
#[test]
fn a_password_that_was_taken_away_is_not_called_saved() {
    let entries = [held("Radio", "monkey12"), held("Shop", "qwertz99")];
    let mut state = opened(&vault("taken-away"), &entries);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    change(&mut state, &mut page, "Radio", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::Saved);
    let radio = row(&page, "Radio").key.clone();
    write(&mut state, &radio, "");
    page.refresh(&state, &around());
    let expected = [
        "Security 1 / Most urgent first",
        "[Easy to guess]",
        "Shop / me",
    ];
    assert_eq!(list(&page), expected);
    assert!(matches!(vm(&page).beside, Beside::Overview(_)));
}

/// A sync brings the password somebody else has given the entry. That is not
/// the one that was saved here, whatever it is.
#[test]
fn a_password_from_elsewhere_ends_the_check_mark() {
    for (what, keeps_versions, password) in [
        ("another good one", true, STRONG[2]),
        ("the one it had before", true, "monkey12"),
        ("a good one and no versions", false, STRONG[2]),
    ] {
        let mut database = database(&[held("Radio", "monkey12")]);
        if !keeps_versions {
            database.meta.history_max_items = Some(0);
        }
        let mut state = AppState::default();
        state.open_in_front_for_test(&vault("from-elsewhere"), database);
        state.estimate_for_test(usize::MAX);
        let mut page = page(&state);
        let radio = row(&page, "Radio").key.clone();
        change(&mut state, &mut page, "Radio", STRONG[1]);
        state.estimate_for_test(usize::MAX);
        page.refresh(&state, &around());
        assert_eq!(row(&page, "Radio").state, RowState::Saved, "{what}");
        write(&mut state, &radio, password);
        if !keeps_versions {
            // As the window does before it starts the estimates.
            page.refresh(&state, &around());
        }
        state.estimate_for_test(usize::MAX);
        page.refresh(&state, &around());
        let marked = list(&page).iter().any(|line| line.contains("new password"));
        assert!(!marked, "{what}: {:?}", list(&page));
    }
}

/// Another note does not make it another password.
#[test]
fn a_check_mark_stays_when_the_entry_changes_in_another_way() {
    let mut state = opened(&vault("other-note"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    let radio = row(&page, "Radio").key.clone();
    change(&mut state, &mut page, "Radio", STRONG[1]);
    for note in ["one", "two"] {
        state.estimate_for_test(usize::MAX);
        page.refresh(&state, &around());
        assert_eq!(row(&page, "Radio").state, RowState::Saved, "{note}");
        let edit = |draft: &mut EntryDraft| draft.notes = note.into();
        let document = state.document_for_test();
        document.change_entry(&radio.id, edit).expect("changed");
    }
}

/// The first new password was one another login has. Once that is settled at
/// the other end, the entry stays in the group it stood in last.
#[test]
fn an_entry_does_not_go_back_to_a_group_it_has_left() {
    let entries = [held("Radio", "monkey12"), held("Shop", STRONG[0])];
    let mut state = opened(&vault("other-reason"), &entries);
    let mut page = page(&state);
    change(&mut state, &mut page, "Radio", STRONG[0]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    let reused = ["[Reused]", "Radio / same as Shop", "Shop / same as Radio"];
    assert_eq!(list(&page)[1..], reused);
    change(&mut state, &mut page, "Shop", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    let time = crate::i18n::fmt::time(&now());
    let saved = |title: &str| format!("{title} / new password, {time} +");
    let expected = ["[Reused]".to_string(), saved("Radio"), saved("Shop")];
    assert_eq!(list(&page)[1..], expected);
}

/// The date in the entry stays where it was when only the password changes.
#[test]
fn after_a_new_password_only_the_old_date_is_left() {
    let entry = Held {
        expires: Some(-3),
        ..held("NHP 100", STRONG[0])
    };
    let mut state = opened(&vault("old-date"), &[entry]);
    let mut page = page(&state);
    select(&mut page, &state, "NHP 100");
    change(&mut state, &mut page, "NHP 100", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(
        beside_entry(&page),
        [
            "Expired",
            "The date in the entry has passed.",
            ">> Enter the new details"
        ]
    );
}

/// Until the new password is in the file and judged, nobody knows that the
/// date is all that is left. This one is weak, so it is not.
#[gpui::test]
fn the_old_date_waits_until_the_new_password_is_known(cx: &mut TestAppContext) {
    let expired = Held {
        expires: Some(-3),
        ..held("NHP 100", STRONG[0])
    };
    let entries = [expired, held("Shop", "monkey12")];
    let state = cx.new(|_| opened(&vault("weak-and-old"), &entries));
    let mut page = state.read_with(cx, |state, _| page(state));
    state.update(cx, |state, cx| {
        select(&mut page, state, "NHP 100");
        let shop = row(&page, "Shop").key.clone();
        change(state, &mut page, "NHP 100", "qwertz99");
        page.refresh(state, &around());
        assert_eq!(beside_entry(&page), ["Checking the new password…"]);
        assert_eq!(notice(&page).tone, Tone::Underway);

        change(state, &mut page, "NHP 100", "qwertz88");
        state.hide_notice(&shop, true, cx).expect("hidden");
        page.refresh(state, &around());
        assert_eq!(beside_entry(&page), ["Saving the new password…"]);
        assert_eq!(notice(&page).tone, Tone::Underway);

        state.save_for_test(shop.vault);
        state.estimate_for_test(usize::MAX);
        page.refresh(state, &around());
        let said = beside_entry(&page);
        let date = ["Expired", "The date in the entry has passed."];
        assert_eq!(said[..2], date, "and not the password");
        assert_eq!(said.last().expect("a line"), ">> Change password");
    });
}

#[test]
fn saved_is_said_only_when_it_is_in_the_file() {
    let path = vault("not-in-the-file");
    let mut state = opened(&path, &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let id = row(&page, "Radio").key.vault;
    change(&mut state, &mut page, "Radio", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    state.fail_vault_save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(notice(&page).tone, Tone::Attention);
    let said = beside_entry(&page).join(" ");
    assert!(!said.contains("New password saved"), "{said}");
    assert!(!said.contains("Earlier versions"), "{said}");
    assert_eq!(notice(&page).main, None);
    assert_eq!(
        list(&page),
        [
            "Security / Not saved",
            "[Easy to guess]",
            "Radio / not saved ~"
        ]
    );
    page.select(None);
    page.refresh(&state, &around());
    let lines = overview(&page);
    assert_eq!(lines[0], "Nothing else to do");
    assert!(
        lines[2].starts_with("! not-in-the-file Not saved."),
        "{lines:?}"
    );
    assert_eq!(lines.len(), 3, "nothing is called done: {lines:?}");

    // The next try goes through.
    state.save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::Saved);
    assert_eq!(overview(&page)[0], "Nothing to do right now");
}

/// Whoever goes down the list saves again with each entry. The marks of those
/// before do not go out and on with every save.
#[test]
fn a_check_mark_stays_when_something_else_is_saved() {
    let entries = [held("Radio", "monkey12"), held("Shop", "qwertz99")];
    let mut state = opened(&vault("marks-stay"), &entries);
    let mut page = page(&state);
    let id = row(&page, "Radio").key.vault;
    change(&mut state, &mut page, "Radio", STRONG[0]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::Saved);
    change(&mut state, &mut page, "Shop", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    state.fail_vault_save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::Saved, "it is in there");
    assert_eq!(row(&page, "Shop").state, RowState::NotDone);
    assert_eq!(list(&page)[0], "Security / Not saved");
    // One more for the first entry, and that one is not in the file.
    change(&mut state, &mut page, "Radio", STRONG[2]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::NotDone);
}

/// The new password is weak as well. That it is not in the file comes first.
#[test]
fn a_poor_new_password_that_was_not_saved_says_so() {
    let mut state = opened(&vault("poor-unsaved"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let id = row(&page, "Radio").key.vault;
    change(&mut state, &mut page, "Radio", "monkey13");
    state.estimate_for_test(usize::MAX);
    state.fail_vault_save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::NeedsCare);
    let said = "Not saved. The file could not be written.";
    assert_eq!(beside_entry(&page)[0], said);
    state.save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(beside_entry(&page)[0], "Easy to guess");
}

/// Whatever was not saved: a password that was changed somewhere else in the
/// window does not make the page calm either.
#[test]
fn nothing_is_called_done_while_a_vault_is_not_in_its_file() {
    let mut state = AppState::default();
    let behind = state.open_in_front_for_test(&vault("unsaved-behind"), database(&[]));
    state.open_in_front_for_test(
        &vault("unsaved-front"),
        database(&[held("Fine", STRONG[0])]),
    );
    state.estimate_for_test(usize::MAX);
    assert_eq!(overview(&page(&state))[0], "Nothing to do right now");
    state.fail_vault_save_for_test(behind);
    let page = page(&state);
    assert_eq!(list(&page), ["Security / Not saved"]);
    let lines = overview(&page);
    assert_eq!(lines[0], "Nothing else to do");
    assert!(!lines.iter().any(|line| line.starts_with('+')), "{lines:?}");
    assert!(!is_well(&page));
}

/// With several open vaults "Not saved" alone does not say where.
#[test]
fn the_overview_names_each_vault_that_was_not_saved() {
    let mut state = AppState::default();
    let vaults = ["private", "team", "shared"];
    let ids = vaults.map(|name| state.open_in_front_for_test(&vault(name), database(&[])));
    state.fail_vault_save_for_test(ids[0]);
    state.fail_vault_save_for_test(ids[1]);
    let page = page(&state);
    let lines = overview(&page);
    let named = |line: &&String| line.starts_with("! ");
    let mut named: Vec<_> = lines.iter().filter(named).collect();
    named.sort();
    assert_eq!(named.len(), 2, "{lines:?}");
    assert!(named[0].starts_with("! private Not saved."), "{lines:?}");
    assert!(named[1].starts_with("! team Not saved."), "{lines:?}");
}

/// Weak again, and that is known, but another vault that has just been
/// unlocked is still being checked.
#[test]
fn a_weak_new_password_gets_no_check_mark_while_another_vault_is_checked() {
    let mut state = opened(&vault("weak-again"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    change(&mut state, &mut page, "Radio", "monkey13");
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::NotDone);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    let expected = ["[Easy to guess]", "Radio / me"];
    assert_eq!(list(&page)[1..], expected);
    let another = [held("Shop", "qwertz99")];
    state.open_in_front_for_test(&vault("weak-again-too"), database(&another));
    page.refresh(&state, &around());
    assert_eq!(list(&page)[0], "Security 1 / Still checking…");
    assert_eq!(list(&page)[1..], expected);
    assert_eq!(beside_entry(&page)[0], "Easy to guess");
}

/// The same in a vault that was never checked to the end: its entries that are
/// easy to guess are not in the list yet.
#[test]
fn a_weak_new_password_is_not_done_before_its_group_is_there() {
    let mut state = AppState::default();
    let expired = Held {
        expires: Some(-1),
        ..held("Shop", STRONG[0])
    };
    let entries = [expired, held("Club", STRONG[0]), held("Radio", "monkey12")];
    state.open_in_front_for_test(&vault("first-look"), database(&entries));
    let mut page = page(&state);
    select(&mut page, &state, "Club");
    change(&mut state, &mut page, "Club", "monkey13");
    for _ in 0..3 {
        page.refresh(&state, &around());
        assert_eq!(row(&page, "Club").state, RowState::NotDone);
        state.estimate_for_test(1);
    }
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Club").state, RowState::NeedsCare);
}

/// A new title does not take an entry out of the list for a moment, and the
/// page beside it stays.
#[test]
fn an_entry_stays_while_it_is_estimated_again() {
    let entries = [held("Radio", "monkey12"), held("Shop", "qwertz99")];
    let mut state = opened(&vault("renamed"), &entries);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let key = row(&page, "Radio").key.clone();
    let rename = |draft: &mut EntryDraft| draft.title = "Radio 2".into();
    let document = state.document_for_test();
    document.change_entry(&key.id, rename).expect("renamed");
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio 2").state, RowState::NeedsCare);
    assert_eq!(beside_entry(&page)[0], "Easy to guess");
}

/// The hidden ones stand at the end of the list. One of them that got a new
/// password stays there and says how far it is.
#[test]
fn a_hidden_entry_keeps_its_place_after_a_new_password() {
    let entries = [
        held("Radio", "monkey12"),
        Held {
            hidden: true,
            ..held("Old forum", "qwertz99")
        },
    ];
    let mut state = opened(&vault("hidden-saved"), &entries);
    let mut page = page(&state);
    page.show_hidden();
    page.refresh(&state, &around());
    select(&mut page, &state, "Old forum");
    let id = row(&page, "Old forum").key.vault;
    change(&mut state, &mut page, "Old forum", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    state.fail_vault_save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(list(&page)[3..], ["[Changed]", "Old forum / not saved ~"]);
    assert_eq!(notice(&page).tone, Tone::Attention);
    assert_eq!(notice(&page).main, None, "nothing leads away from it");
    state.save_for_test(id);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Old forum").state, RowState::Saved);
    assert_eq!(beside_entry(&page)[0], "New password saved");
    let on = notice(&page)
        .main
        .as_ref()
        .map(|main| main.word.to_string());
    assert_eq!(on.as_deref(), Some("Continue with Radio"));
}

/// The heading of the hidden ones counts those that still are, as the head of
/// the list does, and not the one that needs nothing any more.
#[test]
fn a_new_password_is_not_counted_as_hidden() {
    let hidden = |title, password| Held {
        hidden: true,
        ..held(title, password)
    };
    let entries = [hidden("Old forum", "qwertz99"), hidden("Radio", "monkey12")];
    let mut state = opened(&vault("hidden-count"), &entries);
    let mut page = page(&state);
    page.show_hidden();
    page.refresh(&state, &around());
    let heads = |page: &SecurityPage| {
        let lines = list(page).into_iter();
        let lines = lines.filter(|line| !line.contains(" / me") && !line.contains(" +"));
        lines.collect::<Vec<_>>()
    };
    assert_eq!(heads(&page), ["Security / 2 hidden", "[2 hidden]"]);
    change(&mut state, &mut page, "Radio", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Radio").state, RowState::Saved);
    assert_eq!(heads(&page), ["Security / 1 hidden", "[1 hidden]"]);
    change(&mut state, &mut page, "Old forum", STRONG[2]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(row(&page, "Old forum").state, RowState::Saved);
    // They stay where they are, under a heading that is still true.
    assert_eq!(heads(&page), ["Security / No notices", "[Changed]"]);
}

/// The date has passed, and the new password is one that everybody guesses.
/// That needs another one and not only another date.
#[test]
fn a_poor_new_password_for_an_expired_entry_is_changed_again() {
    let entry = Held {
        expires: Some(-3),
        ..held("NHP 100", STRONG[0])
    };
    let mut state = opened(&vault("expired-poor"), &[entry]);
    let mut page = page(&state);
    select(&mut page, &state, "NHP 100");
    change(&mut state, &mut page, "NHP 100", "monkey13");
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    let lines = beside_entry(&page);
    let expected = [
        "Expired",
        "The date in the entry has passed.",
        "also: Easy to guess",
    ];
    assert_eq!(lines[..3], expected);
    assert!(lines[3].starts_with("1. "), "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some(">> Change password"));
}

/// What stands on the overview about the entry to start with.
fn first(page: &SecurityPage) -> String {
    let Beside::Overview(overview) = &vm(page).beside else {
        panic!("an entry is selected");
    };
    let first = overview.first.as_ref().expect("one to start with");
    format!("{}: {}", first.title, first.reason)
}

/// The date is still the old one. It says nothing about a password that was
/// changed a minute ago, on the overview neither.
#[test]
fn the_overview_does_not_call_a_new_password_expired() {
    for (days, before, after, german_words) in [
        (
            -3,
            "Password expired 3 days ago",
            "The date in the entry has passed.",
            "Das Datum im Eintrag ist vorbei.",
        ),
        (
            4,
            "Password expires in 4 days",
            "Expires in 4 days",
            "Läuft in 4 Tagen ab",
        ),
    ] {
        let entry = Held {
            expires: Some(days),
            ..held("NHP 100", STRONG[0])
        };
        let mut state = opened(&vault("just-changed"), &[entry]);
        let mut page = page(&state);
        assert_eq!(first(&page), format!("NHP 100: {before}"));
        change(&mut state, &mut page, "NHP 100", STRONG[1]);
        page.refresh(&state, &around());
        assert_eq!(first(&page), format!("NHP 100: {after}"), "at once");
        state.estimate_for_test(usize::MAX);
        page.refresh(&state, &around());
        assert_eq!(first(&page), format!("NHP 100: {after}"));
        german(|| {
            page.refresh(&state, &around());
            assert_eq!(first(&page), format!("NHP 100: {german_words}"));
        });
    }
}

/// On another day the vault itself shows which came later than the time in the
/// entry, also when that was today. Where it cannot, the date is taken for
/// that of the password, as people mean it.
#[test]
fn a_password_younger_than_the_date_did_not_expire() {
    let old = "Password expired 3 days ago";
    let today = "Password expired today";
    let of_the_entry = "The date in the entry has passed.";
    for (what, expired, changed, keeps_versions, expected) in [
        ("before the date", 72, 960, true, old),
        ("earlier on that day", 72, 73, true, old),
        ("later on that day", 72, 71, true, of_the_entry),
        ("after it", 72, 24, true, of_the_entry),
        ("nobody can tell", 72, 24, false, old),
        ("earlier today", 2, 3, true, today),
        ("later today", 2, 1, true, of_the_entry),
    ] {
        let hours_ago = |hours| Some((now() - TimeDelta::hours(hours)).naive_utc());
        let entry = Held {
            expires: Some(0),
            ..held("NHP 100", STRONG[0])
        };
        let mut database = database(&[entry]);
        database.foreach_entry_mut(|mut entry| {
            let mut earlier = keepass::db::History::default();
            earlier.add_entry((*entry).clone());
            entry.history = Some(earlier);
            entry.set_protected(fields::PASSWORD, STRONG[1]);
            entry.times.last_modification = hours_ago(changed);
            entry.times.expiry = hours_ago(expired);
        });
        if !keeps_versions {
            database.meta.history_max_items = Some(0);
        }
        let mut state = AppState::default();
        state.open_in_front_for_test(&vault("younger"), database);
        state.estimate_for_test(usize::MAX);
        let mut page = page(&state);
        assert_eq!(first(&page), format!("NHP 100: {expected}"), "{what}");
        select(&mut page, &state, "NHP 100");
        let lines = beside_entry(&page);
        if expected == of_the_entry {
            let date = ["Expired", of_the_entry, ">> Enter the new details"];
            assert_eq!(lines, date, "{what}");
        } else {
            assert_eq!(lines[0], expected, "{what}");
            assert_eq!(lines.last().expect("a line"), ">> Change password");
        }
    }
}

/// Whether a password is younger than its date takes a look through the whole
/// vault. A key that is held goes from one expired entry to the next, and each
/// has its own date.
#[test]
fn the_passwords_of_a_vault_are_looked_through_once() {
    let entries = [("Door", 2), ("Films", 3), ("Radio", 4)];
    let expired = |days| format!("Password expired {days} days ago");
    let mut at = 0;
    let held = entries.map(|(title, days)| {
        at += 1;
        Held {
            expires: Some(-days),
            ..held(title, STRONG[at])
        }
    });
    let mut state = opened(&vault("through-once"), &held);
    let before = list::passwords_looked_through();
    let mut page = page(&state);
    for (title, days) in entries.into_iter().chain(entries) {
        select(&mut page, &state, title);
        assert_eq!(beside_entry(&page)[0], expired(days));
    }
    assert_eq!(list::passwords_looked_through() - before, 1);

    // A sync brings a new password for one of them. What was found before does
    // not hold any more, and only that one needs a look for its own date.
    let key = row(&page, "Films").key.clone();
    write(&mut state, &key, "Yq5!wEr8@zXc2#N");
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    select(&mut page, &state, "Films");
    assert_eq!(beside_entry(&page)[1], "The date in the entry has passed.");
    select(&mut page, &state, "Radio");
    assert_eq!(beside_entry(&page)[0], expired(4));
    assert_eq!(list::passwords_looked_through() - before, 3);
}

/// Nothing is younger than a date that is still to come.
#[test]
fn a_date_to_come_needs_no_look_through_the_passwords() {
    let soon = Held {
        expires: Some(4),
        ..held("Soon", STRONG[0])
    };
    let state = opened(&vault("not-through"), &[soon]);
    let before = list::passwords_looked_through();
    select(&mut self::page(&state), &state, "Soon");
    assert_eq!(list::passwords_looked_through(), before);
}

/// Without the time of the last change nothing says since when an entry has
/// its password. An earlier version from after the date still says that it was
/// replaced later.
#[test]
fn an_entry_without_a_time_is_judged_by_its_versions() {
    for (what, replaced_days_ago, expected) in [
        ("after the date", 1, "The date in the entry has passed."),
        ("before it", 40, "Password expired 3 days ago"),
    ] {
        let entry = Held {
            expires: Some(-3),
            ..held("NHP 100", STRONG[0])
        };
        let mut database = database(&[entry]);
        database.foreach_entry_mut(|mut entry| {
            let replaced = now() - TimeDelta::days(replaced_days_ago);
            entry.times.last_modification = Some(replaced.naive_utc());
            let mut earlier = keepass::db::History::default();
            earlier.add_entry((*entry).clone());
            entry.history = Some(earlier);
            entry.set_protected(fields::PASSWORD, STRONG[1]);
            entry.times.last_modification = None;
        });
        let mut state = AppState::default();
        state.open_in_front_for_test(&vault("without-a-time"), database);
        state.estimate_for_test(usize::MAX);
        assert_eq!(
            first(&page(&state)),
            format!("NHP 100: {expected}"),
            "{what}"
        );
    }
}

/// The file changes its state without any change in the vault.
#[test]
fn the_page_hears_when_a_save_has_failed() {
    let mut state = opened(&vault("fails-later"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let id = row(&page, "Radio").key.vault;
    change(&mut state, &mut page, "Radio", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(notice(&page).tone, Tone::Done);
    assert_eq!(list(&page)[0], "Security / No notices");
    state.fail_vault_save_for_test(id);
    assert!(page.refresh(&state, &around()));
    assert_eq!(list(&page)[0], "Security / Not saved");
    assert_eq!(notice(&page).tone, Tone::Done, "this one was saved before");
}

#[gpui::test]
fn while_the_file_is_written_it_says_so(cx: &mut TestAppContext) {
    let entries = [held("Radio", "monkey12"), held("Shop", "monkey12")];
    let state = cx.new(|_| opened(&vault("writing"), &entries));
    let mut page = state.read_with(cx, |state, _| page(state));
    state.update(cx, |state, cx| {
        select(&mut page, state, "Radio");
        let shop = row(&page, "Shop").key.clone();
        change(state, &mut page, "Radio", STRONG[1]);
        state.estimate_for_test(usize::MAX);
        // Any change of the vault goes into the same file.
        state.hide_notice(&shop, true, cx).expect("hidden");
        page.refresh(state, &around());
        assert_eq!(beside_entry(&page), ["Saving the new password…"]);
        assert_eq!(notice(&page).tone, Tone::Underway);
        assert_eq!(row(&page, "Radio").state, RowState::NotDone);
        assert_eq!(list(&page)[0], "Security / Still saving…");
        page.select(None);
        page.refresh(state, &around());
        assert_eq!(
            overview(&page),
            ["Still saving…", "2 entries checked, on this Mac only."]
        );
    });
}

#[test]
fn a_vault_without_earlier_versions_does_not_promise_them() {
    let mut database = database(&[held("Radio", "monkey12")]);
    database.meta.history_max_items = Some(0);
    let mut state = AppState::default();
    state.open_in_front_for_test(&vault("no-versions"), database);
    state.estimate_for_test(usize::MAX);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    change(&mut state, &mut page, "Radio", STRONG[1]);
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert_eq!(beside_entry(&page), ["New password saved"]);
}

/// A change somewhere else does not move the rows under the pointer.
#[test]
fn the_rows_stay_where_they_are_during_a_visit() {
    let same = STRONG[0];
    let entries = ["Ant", "Bee", "Cat", "Dog"].map(|title| held(title, same));
    let mut state = opened(&vault("stays"), &entries);
    let mut page = page(&state);
    let titles = |page: &SecurityPage| {
        let rows = vm(page).items.iter().filter_map(|item| match item {
            Item::Entry(row) => Some(row.title.to_string()),
            Item::Group(_) => None,
        });
        rows.collect::<Vec<_>>()
    };
    let key = row(&page, "Ant").key.clone();
    let rename = |draft: &mut EntryDraft| draft.title = "Zebra".into();
    let document = state.document_for_test();
    document.change_entry(&key.id, rename).expect("renamed");
    page.refresh(&state, &around());
    assert_eq!(titles(&page), ["Zebra", "Bee", "Cat", "Dog"]);
    page.leave();
    page.refresh(&state, &around());
    assert_eq!(titles(&page), ["Bee", "Cat", "Dog", "Zebra"]);
}

#[test]
fn the_page_is_built_again_only_when_it_can_differ() {
    let entry = Held {
        expires: Some(1),
        ..held("Shop", STRONG[0])
    };
    let mut state = opened(&vault("again"), &[entry, held("Radio", "monkey12")]);
    let mut page = page(&state);
    assert!(!page.refresh(&state, &around()));
    let until = page.good_until().expect("a time");
    let tomorrow = Around {
        now: until.with_timezone(&Local),
        ..around()
    };
    assert!(page.refresh(&state, &tomorrow));
    assert_eq!(row(&page, "Shop").second_line.as_deref(), Some("today"));

    select(&mut page, &state, "Radio");
    state.lock_for_test();
    assert!(page.refresh(&state, &around()));
    assert!(page.vm().is_none(), "nothing stays after a lock");
    assert!(page.visit.order.is_empty());
    assert!(!page.refresh(&state, &around()));
}

/// Whoever holds an arrow key goes through the list without a new check.
#[test]
fn a_selection_checks_nothing_again() {
    let state = full("turns");
    let mut page = page(&state);
    let keys: Vec<_> = vm(&page)
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Entry(row) => Some(row.key.clone()),
            Item::Group(_) => None,
        })
        .collect();
    let checks = crate::app::health::checks_run();
    for key in keys.iter().chain([&keys[0]]) {
        page.select(Some(key.clone()));
        assert!(page.refresh(&state, &around()));
        let Beside::Entry { key: shown, .. } = &vm(&page).beside else {
            panic!("an entry is selected");
        };
        assert_eq!(shown, key);
        // It says the same as a page that was built from the start.
        let mut fresh = SecurityPage::default();
        fresh.refresh(&state, &around());
        fresh.select(Some(key.clone()));
        fresh.stale = true;
        fresh.refresh(&state, &around());
        assert_eq!(fresh.vm(), page.vm());
    }
    let of_the_fresh_ones = 2 * (keys.len() + 1);
    assert_eq!(crate::app::health::checks_run() - checks, of_the_fresh_ones);
    assert!(!page.refresh(&state, &around()), "nothing has changed");
}

/// Somebody flies to another country with an unlocked vault.
#[test]
fn another_time_zone_counts_the_days_anew() {
    let state = opened(&vault("travel"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    let checks = crate::app::health::checks_run();
    page.refresh(&state, &around());
    assert_eq!(crate::app::health::checks_run(), checks);
    // A test cannot move this Mac, so the last page came from elsewhere.
    let elsewhere = FixedOffset::east_opt(3601).expect("an offset");
    page.built_with.as_mut().expect("it was built").0 = elsewhere;
    page.refresh(&state, &around());
    assert_eq!(crate::app::health::checks_run(), checks + 1);
}

#[test]
fn a_selection_that_is_not_in_the_list_is_dropped() {
    let state = opened(&vault("gone"), &[held("Radio", "monkey12")]);
    let mut page = page(&state);
    let key = EntryInVault {
        id: "gone".into(),
        ..row(&page, "Radio").key.clone()
    };
    page.select(Some(key));
    page.refresh(&state, &around());
    assert!(matches!(vm(&page).beside, Beside::Overview(_)));
}

/// The entry leaves the list with its notice, and the page beside it goes to
/// the overview.
#[test]
fn hiding_the_selected_notice_leads_back_to_the_overview() {
    let entries = [held("Radio", "monkey12"), held("Shop", "qwertz99")];
    let mut state = opened(&vault("hide-selected"), &entries);
    let mut page = page(&state);
    select(&mut page, &state, "Radio");
    let id = row(&page, "Radio").key.id.clone();
    let document = state.document_for_test();
    document.set_left_out(&id, true).expect("left out");
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    assert!(matches!(vm(&page).beside, Beside::Overview(_)));
    assert_eq!(vm(&page).count, Some(1));
}

/// Somebody can be in one team and not in the other, so each shared vault has
/// its own page. They stand in the order of their names, whichever is shown.
#[test]
fn each_shared_vault_has_a_row_when_somebody_leaves() {
    let path = |name: &str| vault(&format!("leaves/{name}"));
    for name in ["Werft", "Hafen", "hafen", "Allein"] {
        if name != "Allein" {
            AppState::share_for_test(&path(name));
        }
    }
    let mut state = opened(&path("Werft"), &[held("Shop", "monkey12")]);
    let ends = |state: &AppState| {
        let page = page(state);
        let ends = vm(&page).ends.iter().map(|end| match end {
            EndRow::SomeoneLeaves { vault, text } => (*vault, text.to_string()),
            EndRow::Hidden { .. } => panic!("nothing is hidden"),
        });
        ends.collect::<Vec<_>>()
    };
    let one = ends(&state);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].1, "When someone leaves");
    let werft = one[0].0;

    let alone = state.open_in_front_for_test(&path("Allein"), database(&[]));
    assert_eq!(ends(&state), one, "nobody else reads that one");
    let hafen = state.open_in_front_for_test(&path("Hafen"), database(&[]));
    let two = [
        (hafen, "When someone leaves: Hafen".to_string()),
        (werft, "When someone leaves: Werft".to_string()),
    ];
    assert_eq!(ends(&state), two);
    state.show_for_test(werft);
    assert_eq!(ends(&state), two, "the shown vault changes no order");
    state.show_for_test(alone);
    german(|| {
        let german: Vec<_> = ends(&state).into_iter().map(|(_, text)| text).collect();
        assert_eq!(
            german,
            ["Wenn jemand geht: Hafen", "Wenn jemand geht: Werft"]
        );
    });
}

/// Two customers have an entry of the same name, and so has another vault.
/// Every sentence says which one it means. A title that is there once stays as
/// it is.
#[test]
fn entries_that_read_the_same_say_where_they_are() {
    let portal = |password| held("Portal", password);
    let mut state = AppState::default();
    let mut open = |name: &str, entries: &[(&[&str], Held)]| {
        let path = vault(&format!("alike/{name}"));
        state.open_in_front_for_test(&path, in_folders(entries))
    };
    open(
        "Beratung",
        &[
            (&["Kunden", "Nordhafen AG", "SAP"], portal("monkey12")),
            (&["Kunden", "Brenner", "SAP"], portal(STRONG[0])),
            (&[], held("Shop", STRONG[0])),
            (&["Privat"], held("Radio", STRONG[1])),
        ],
    );
    open(
        "Eigenes",
        &[
            (&["Privat"], held("Radio", STRONG[1])),
            (&[], held("Mail", "qwertz99")),
        ],
    );
    state.estimate_for_test(usize::MAX);
    let mut page = page(&state);
    assert_eq!(
        list(&page)[1..],
        [
            "[Reused]",
            "Portal / Brenner, SAP · same as Shop",
            "Shop / same as Portal in Brenner, SAP",
            "[Easy to guess]",
            "Mail / me in Eigenes",
            "Portal / Nordhafen AG, SAP · me",
        ]
    );
    let folder = row(&page, "Mail").folder.as_deref();
    assert_eq!(folder, None, "it is in none");
    assert_eq!(
        overview(&page)[2],
        "First: Portal in Brenner, SAP / The same password in two places > Start here"
    );

    // The one to go on with is the second Portal, and it says so as well.
    select(&mut page, &state, "Mail");
    let mail = row(&page, "Mail").key.clone();
    write(&mut state, &mail, STRONG[2]);
    page.password_saved(&mail, now());
    state.estimate_for_test(usize::MAX);
    page.refresh(&state, &around());
    let lines = beside_entry(&page);
    assert_eq!(
        lines.last().expect("a verb"),
        ">> Continue with Portal in Nordhafen AG, SAP"
    );
}

/// Two titles that differ in signs nobody sees are the same to whoever reads
/// them. Each is shown as it is.
#[test]
fn titles_that_look_the_same_say_where_they_are() {
    let mut state = AppState::default();
    state.open_in_front_for_test(
        &vault("unseen"),
        in_folders(&[
            (&["Privat"], held("\u{2764}\u{fe0f} Haus", STRONG[0])),
            (&["Brenner"], held("\u{2764} Ha\u{200b}us", STRONG[0])),
        ]),
    );
    state.estimate_for_test(usize::MAX);
    let mut rows = list(&page(&state))[1..].to_vec();
    rows.sort_unstable();
    let (red, black) = ("\u{2764}\u{fe0f} Haus", "\u{2764} Ha\u{200b}us");
    let mut said = [
        "[Reused]".to_string(),
        format!("{red} / Privat · same as {black} in Brenner"),
        format!("{black} / Brenner · same as {red} in Privat"),
    ];
    said.sort_unstable();
    assert_eq!(rows, said);
}

/// Folders that look the same tell nothing apart. In two vaults the vault does.
#[test]
fn folders_that_look_the_same_leave_it_to_the_vault() {
    let mut state = AppState::default();
    for (name, folder, user) in [("Alt", "Work", "nora"), ("Neu", "Wo\u{200b}rk", "ida")] {
        let vpn = Held {
            user,
            ..held("VPN", STRONG[0])
        };
        let path = vault(&format!("look/{name}"));
        state.open_in_front_for_test(&path, in_folders(&[(&[folder], vpn)]));
    }
    state.estimate_for_test(usize::MAX);
    let mut rows = list(&page(&state))[2..].to_vec();
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            "VPN / same as VPN in Alt in Neu",
            "VPN / same as VPN in Neu",
        ]
    );
}

/// Of a title of any length only the start is looked at, and what is shown of
/// it decides whether it looks like another one.
#[test]
fn a_very_long_title_looks_like_what_is_shown_of_it() {
    let far = " ".repeat(20_000);
    let reads_as = super::names::reads_as;
    assert_eq!(reads_as(&format!("{far}Haus")), "\u{2026}");
    assert_eq!(reads_as(&format!("Haus{far}")), "haus\u{2026}");
    assert_eq!(reads_as(" Haus "), "haus");
    assert_eq!(reads_as("Untitled"), reads_as(""));
}

/// An entry with a title nobody can read is one without a title, in a row and
/// in a sentence.
#[test]
fn a_title_nobody_can_read_is_untitled() {
    let mut state = AppState::default();
    state.open_in_front_for_test(
        &vault("untitled"),
        in_folders(&[
            (&["Nordhafen"], held("", STRONG[0])),
            (&["Brenner"], held("\u{200b}", STRONG[0])),
            (&[], held("\u{202e}\u{2060}", "monkey12")),
        ]),
    );
    state.estimate_for_test(usize::MAX);
    let mut rows = list(&page(&state))[1..].to_vec();
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            "Untitled / Brenner · same as Untitled in Nordhafen",
            "Untitled / Nordhafen · same as Untitled in Brenner",
            "Untitled / me",
            "[Easy to guess]",
            "[Reused]",
        ]
    );
}

/// The same entry in the same folder of two vaults: a copy of a file. The
/// vault tells them apart, and two of one name say their folder on the disk.
#[test]
fn vaults_that_read_the_same_say_where_they_are() {
    let mut state = AppState::default();
    for (folder, user) in [("Hafen", "nora"), ("Werft", "ida")] {
        let shop = Held {
            user,
            ..held("Shop", STRONG[0])
        };
        let path = vault(&format!("same-name/{folder}/Team"));
        AppState::share_for_test(&path);
        state.open_in_front_for_test(&path, in_folders(&[(&["Web"], shop)]));
    }
    state.remember_for_test(vault("same-name/Alt/Team"));
    state.estimate_for_test(usize::MAX);
    let page = page(&state);
    let lines = list(&page);
    let (rows, ends) = lines[2..].split_at(2);
    let mut rows = rows.to_vec();
    rows.sort_unstable();
    assert_eq!(
        rows,
        [
            "Shop / same as Shop in Team in Hafen in Team in Werft",
            "Shop / same as Shop in Team in Werft",
        ]
    );
    assert_eq!(
        ends,
        [
            "When someone leaves: Team in Hafen >",
            "When someone leaves: Team in Werft >",
        ]
    );
    let overview = overview(&page);
    let locked = overview.iter().filter(|line| line.contains("Alt"));
    assert_eq!(locked.count(), 1, "{overview:?}");
}

/// What the page knows is nobody's business in a log. It prints which entry
/// something is about by the id, as the rest of the window does, and no other
/// text at all.
#[test]
fn a_log_does_not_say_what_the_page_knows() {
    let mut state = full("log");
    let mut page = page(&state);
    let check = |page: &SecurityPage| {
        let page = vm(page);
        let texts = said::on_the_page(page).join("\n");
        let ids: Vec<String> = page
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Entry(row) => Some(format!("{:?}", row.key.id)),
                Item::Group(_) => None,
            })
            .collect();
        for printed in [format!("{page:?}"), format!("{page:#?}")] {
            let mut rest = printed.clone();
            for id in &ids {
                rest = rest.replace(id, "");
            }
            assert!(!rest.contains('"'), "a text: {rest}");
            assert!(!rest.contains('/'), "a path: {rest}");
        }
        texts
    };
    let overview = check(&page);
    for name in ["Team Harbor", "Attic", "NHP 100", "Shop", "/tmp/"] {
        assert!(overview.contains(name), "the page says it: {name}");
    }
    select(&mut page, &state, "Shop");
    assert!(check(&page).contains("Movie night"));
    change(&mut state, &mut page, "Shop", STRONG[3]);
    page.show_hidden();
    state.fail_vault_save_for_test(row(&page, "Shop").key.vault);
    page.refresh(&state, &around());
    assert!(check(&page).contains("Old forum"));
}
