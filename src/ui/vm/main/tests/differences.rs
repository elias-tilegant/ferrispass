//! What the place with differences says about a question, sentence by
//! sentence. The questions come out of the comparison of two copies, so a
//! sentence here is one somebody can get to read.

use ::keepass::db::{EntryId, EntryMut, GroupId, Value as Kept};
use chrono::NaiveDateTime;
use proptest::prelude::*;
use uuid::Uuid;

use super::super::differences::{
    Around, DifferencePage, Other, SideVm, Then, Value, answered, between, line, order, page, waits,
};
use super::*;
use crate::i18n::fmt;
use crate::keepass::append_version;
use crate::keepass::merge::question::{
    Both, Difference, Known, Question, Reason, Setting, Shown, Thing, What, Which, Why,
};
use crate::keepass::merge::{Side, compare};
use crate::sync::config::CloudPlace;

const ICLOUD: Other = Other::Cloud(CloudPlace::ICloudDrive);

/// Everything secret in these vaults has this in it.
pub(crate) const SECRET: &str = "s3cret";

fn utc(at: DateTime<Local>) -> NaiveDateTime {
    at.to_utc().naive_utc()
}

/// Two copies of one vault, and what is known about them.
struct Copies {
    here: Database,
    there: Database,
    known: Known,
    shop: EntryId,
}

/// What is no secret is settled by its time, so only one time for both sides
/// makes it a question.
fn at_once() -> [DateTime<Local>; 2] {
    [at(23, 9, 15); 2]
}

/// The same on both sides since noon of the 20th: a trash, two folders and the
/// bookshop in one of them. The last exchange was two days later.
fn copies() -> Copies {
    let noon = Some(utc(at(20, 12, 0)));
    let mut vault = Database::new();
    let meta = &mut vault.meta;
    for time in [
        &mut meta.recyclebin_changed,
        &mut meta.settings_changed,
        &mut meta.database_name_changed,
        &mut meta.database_description_changed,
        &mut meta.default_username_changed,
        &mut meta.entry_templates_group_changed,
    ] {
        *time = noon;
    }
    let mut root = vault.root_mut();
    let mut ids = ["Papierkorb", "Haushalt", "Urlaub"].map(|name| {
        let mut folder = root.add_group();
        folder.name = name.into();
        folder.times.last_modification = noon;
        folder.times.location_changed = noon;
        folder.id()
    });
    let [trash, home, _] = &mut ids;
    vault.meta.recyclebin_enabled = Some(true);
    vault.meta.recyclebin_uuid = Some(trash.uuid());
    let mut home = vault.group_mut(*home).expect("the folder");
    let mut entry = home.add_entry();
    entry.set_unprotected(fields::TITLE, "Buchladen");
    entry.set_unprotected(fields::USERNAME, "nora");
    entry.set_unprotected(fields::URL, "https://buch.example/konto");
    entry.set_protected(fields::PASSWORD, format!("{SECRET}-old"));
    entry.times.creation = noon;
    entry.times.last_modification = noon;
    entry.times.location_changed = noon;
    let shop = entry.id();
    Copies {
        here: vault.clone(),
        there: vault,
        known: Known::new(Some(utc(at(22, 12, 0))), []),
        shop,
    }
}

impl Copies {
    fn change(
        &mut self,
        [here, there]: [DateTime<Local>; 2],
        change: impl Fn(&mut EntryMut<'_>, &str),
    ) {
        for (vault, at, side) in [
            (&mut self.here, here, "here"),
            (&mut self.there, there, "there"),
        ] {
            let mut entry = vault.entry_mut(self.shop).expect("the entry");
            append_version(&mut entry);
            change(&mut entry, side);
            entry.times.last_modification = Some(utc(at));
        }
    }

    fn passwords(&mut self, at: [DateTime<Local>; 2]) {
        self.change(at, |entry, side| {
            entry.set_protected(fields::PASSWORD, format!("{SECRET}-{side}"));
        });
    }

    fn put_into(&mut self, names: [&str; 2], at: DateTime<Local>) {
        for (vault, name) in [(&mut self.here, names[0]), (&mut self.there, names[1])] {
            let to = folder_named(vault, name);
            let mut entry = vault.entry_mut(self.shop).expect("the entry");
            entry.move_to(to).expect("the folder");
            entry.times.location_changed = Some(utc(at));
        }
    }

    /// Forever, on one side.
    fn delete(&mut self, there: bool, when: DateTime<Local>) {
        let vault = if there {
            &mut self.there
        } else {
            &mut self.here
        };
        vault.entry_mut(self.shop).expect("the entry").remove();
        let deleted = &mut vault.deleted_objects;
        deleted.insert(self.shop.uuid(), Some(utc(when)));
    }

    fn questions(&self) -> Vec<Question> {
        compare(&self.here, &self.there, &self.known)
            .questions()
            .to_vec()
    }

    #[track_caller]
    fn asked(&self) -> Question {
        let mut questions = self.questions();
        assert_eq!(questions.len(), 1, "one question");
        questions.remove(0)
    }
}

fn folder_named(vault: &Database, name: &str) -> GroupId {
    let mut folders = vault.iter_all_groups();
    let folder = folders.find(|folder| folder.name == name);
    folder.expect("the folder").id()
}

fn add_folder(vault: &mut Database, above: GroupId, name: &str) -> GroupId {
    let mut above = vault.group_mut(above).expect("the folder");
    let mut folder = above.add_group();
    folder.name = name.into();
    folder.id()
}

/// Between this Mac and iCloud Drive, with nothing answered.
pub(crate) fn around() -> Around {
    Around {
        other: ICLOUD,
        now: now(),
        answer: None,
        again: Both {
            here: false,
            there: false,
        },
        then: None,
        open: 1,
        all: 1,
        shared: None,
        stays_here: false,
        next: None,
        outcome: None,
    }
}

/// With usual blanks. Where a line may not end is a test of its own.
fn all(says: &[SharedString]) -> String {
    says.join(" ").replace('\u{a0}', " ")
}

/// What stands below the answers while they count.
fn below(page: &DifferencePage) -> String {
    let says: Vec<_> = page.fate.iter().chain(&page.saved).cloned().collect();
    all(&says)
}

/// Both values of a row, with dots in place of a secret.
fn row(page: &DifferencePage, at: usize) -> [String; 2] {
    page.fields[at]
        .sides
        .each_ref()
        .map(|side| read(&side.value))
}

fn read(value: &Value) -> String {
    match value {
        Value::Words(words) | Value::Lines(words) => words.to_string(),
        Value::Secret => "•••".into(),
        Value::Code => "123456".into(),
    }
}

/// Two passwords from today, which is the usual case.
pub(crate) fn two_passwords() -> Question {
    let mut copies = copies();
    copies.passwords(today());
    copies.asked()
}

/// Only `side` still has a password. The other one has taken it out.
pub(crate) fn one_password(side: Side) -> Question {
    let mut copies = copies();
    let has_it = if side == Side::Local { "here" } else { "there" };
    copies.change(at_once(), |entry, side| {
        let password = if side == has_it { SECRET } else { "" };
        entry.set_protected(fields::PASSWORD, password);
    });
    copies.asked()
}

/// The password and an own secret field.
pub(crate) fn two_secrets() -> Question {
    let mut copies = copies();
    copies.change(at_once(), |entry, side| {
        entry.set_protected(fields::PASSWORD, format!("{SECRET}-{side}"));
        entry.set_protected("PIN", format!("{SECRET} {side}"));
    });
    copies.asked()
}

/// Only what is no secret: "user", "notes" or both.
pub(crate) fn details(what: &[&str]) -> Question {
    let mut copies = copies();
    copies.change(at_once(), |entry, side| {
        for what in what {
            let field = match *what {
                "user" => fields::USERNAME,
                _ => fields::NOTES,
            };
            entry.set_unprotected(field, side);
        }
    });
    copies.asked()
}

/// An entry with a new password that one side has deleted.
pub(crate) fn deleted(there: bool) -> Question {
    let mut copies = copies();
    let [changed, _] = today();
    copies.passwords([changed, changed]);
    copies.delete(there, at(23, 10, 20));
    copies.asked()
}

/// The entry, moved to two folders.
pub(crate) fn two_folders() -> Question {
    let mut copies = copies();
    let root = copies.there.root().id();
    let old = add_folder(&mut copies.there, root, "Alt");
    add_folder(&mut copies.there, old, "Reisen");
    copies.put_into(["Urlaub", "Reisen"], at(23, 9, 15));
    copies.asked()
}

/// A folder with one difference.
pub(crate) fn a_folder(change: impl Fn(&mut GroupMut<'_>, &str)) -> Question {
    let mut copies = copies();
    for (vault, side) in [(&mut copies.here, "here"), (&mut copies.there, "there")] {
        let home = folder_named(vault, "Haushalt");
        let mut home = vault.group_mut(home).expect("the folder");
        change(&mut home, side);
        home.times.last_modification = Some(utc(at(23, 9, 15)));
    }
    copies.asked()
}

/// One setting of the vault, or two.
pub(crate) fn settings(two: bool) -> Question {
    let mut copies = copies();
    copies.here.meta.history_max_items = Some(10);
    copies.there.meta.history_max_items = Some(2_000);
    if two {
        copies.here.meta.maintenance_history_days = Some(1);
        copies.there.meta.maintenance_history_days = Some(30);
    }
    copies.asked()
}

/// A question of every kind, and the vault of this Mac: an entry with two
/// passwords, two systems of one name, an entry each side has deleted, a folder
/// and a setting.
pub(crate) fn one_of_each() -> (VaultDocument, Vec<Question>) {
    let mut copies = copies();
    let noon = at(20, 12, 0);
    let site = |name: &str| new(name).url("https://seite.example").changed(noon);
    let system = || new("NHP 100").server("nhp.example").changed(noon);
    let added = [
        ("Haushalt", system()),
        ("Urlaub", system()),
        ("Haushalt", site("Filme")),
        ("Haushalt", site("Mail")),
    ];
    let added = added.map(|(folder, entry)| {
        let folder = folder_named(&copies.here, folder);
        let mut folder = copies.here.group_mut(folder).expect("the folder");
        entry.password(SECRET).add(&mut folder)
    });
    let [one, two, films, mail] = added.map(|id| {
        let ids: Vec<_> = copies.here.iter_all_entries().map(|it| it.id()).collect();
        let id = ids.into_iter().find(|it| it.to_string() == id);
        let id = id.expect("the entry");
        let mut entry = copies.here.entry_mut(id).expect("the entry");
        entry.times.location_changed = Some(utc(noon));
        id
    });
    copies.there = copies.here.clone();
    let [changed, _] = today();
    for (id, at) in [
        (copies.shop, today()),
        (one, today()),
        (two, today()),
        (films, [changed; 2]),
        (mail, [changed; 2]),
    ] {
        copies.shop = id;
        copies.passwords(at);
    }
    for (vault, id) in [(&mut copies.here, films), (&mut copies.there, mail)] {
        vault.entry_mut(id).expect("the entry").remove();
        let gone = &mut vault.deleted_objects;
        gone.insert(id.uuid(), Some(utc(at(23, 10, 20))));
    }
    for (vault, name) in [
        (&mut copies.here, "Haushalt"),
        (&mut copies.there, "Daheim"),
    ] {
        let home = folder_named(vault, "Haushalt");
        let mut home = vault.group_mut(home).expect("the folder");
        home.name = name.into();
        home.times.last_modification = Some(utc(at(23, 9, 15)));
    }
    copies.here.meta.history_max_items = Some(10);
    copies.there.meta.history_max_items = Some(2_000);
    let questions = copies.questions();
    let snapshot = snapshot_from_database(&copies.here);
    let vault = VaultDocument::new(copies.here, snapshot, "pw".to_string(), None);
    (vault, questions)
}

const TODAY: [(u32, u32, u32); 2] = [(23, 10, 12), (23, 9, 15)];

fn today() -> [DateTime<Local>; 2] {
    TODAY.map(|(day, hour, minute)| at(day, hour, minute))
}

#[test]
fn two_passwords_are_the_usual_case() {
    let mut copies = copies();
    copies.passwords(today());
    let question = copies.asked();
    let [here, there] = today().map(|at| fmt::time(&at));

    let asks = page(&question, &around());
    assert_eq!(asks.name, "Buchladen");
    assert_eq!(asks.what, "Two different passwords");
    assert_eq!(
        all(&asks.why),
        format!(
            "Changed today: here at {here}, in iCloud Drive at {there}. \
             The newer one isn’t always the right one."
        )
    );
    assert_eq!(asks.fields.len(), 1);
    assert_eq!(asks.fields[0].name, "Password");
    let [mac, cloud] = &asks.fields[0].sides;
    assert_eq!([&mac.label, &cloud.label], ["This Mac", "iCloud Drive"]);
    assert!(mac.value == Value::Secret && cloud.value == Value::Secret);
    assert_eq!(mac.show, "Show Password from this Mac");
    assert_eq!(cloud.copy, "Copy Password from iCloud Drive");
    // To try one of them somebody needs these two.
    assert!(asks.is_either_way);
    let once: Vec<_> = asks.once.iter().map(|one| read(&one.value)).collect();
    assert_eq!(once, ["nora", "buch.example"]);
    assert_eq!(asks.question, "Which password should stay?");
    let labels = asks.answers.each_ref().map(|answer| answer.label.clone());
    assert_eq!(labels, ["From this Mac", "From iCloud Drive"]);
    assert_eq!(asks.answers[1].says, "Keep the password from iCloud Drive");
    assert_eq!(
        below(&asks),
        "The other one stays under “Earlier versions”. Your answer will be saved right away."
    );
    assert_eq!(asks.look_first, None);

    in_german(|| {
        let [here, there] = today().map(|at| fmt::time(&at));
        let asks = page(&question, &around());
        assert_eq!(asks.what, "Zwei verschiedene Passwörter");
        assert_eq!(
            all(&asks.why),
            format!(
                "Heute geändert: hier um {here}, in iCloud Drive um {there}. \
                 Die spätere Änderung muss nicht die richtige sein."
            )
        );
        assert_eq!(
            asks.fields[0].sides[0].show,
            "Passwort von diesem Mac zeigen"
        );
        assert_eq!(asks.question, "Welches Passwort soll bleiben?");
        assert_eq!(asks.answers[1].label, "Aus iCloud Drive");
        assert_eq!(
            below(&asks),
            "Das andere bleibt unter „Frühere Versionen“. Deine Antwort wird sofort gesichert."
        );
    });
}

/// Trying a password tells which one works, unless a few wrong ones lock
/// somebody out.
#[test]
fn somebody_unsure_hears_what_helps() {
    let mut copies = copies();
    copies.passwords(today());
    let shared = Around {
        shared: Some("Beratung".into()),
        ..around()
    };
    let doubt = page(&copies.asked(), &shared).doubt.expect("a doubt");
    assert_eq!(doubt.word, "Not sure?");
    assert_eq!(all(&doubt.helps), "Copy one and sign in with it.");
    assert!(doubt.opens_website);

    // Nothing opens what nobody can read.
    let mut dark = self::copies();
    dark.change(at_once(), |entry, _| {
        entry.set_unprotected(fields::URL, "  ")
    });
    dark.passwords(today());
    let doubt = page(&dark.asked(), &around()).doubt.expect("a doubt");
    assert!(!doubt.opens_website);

    let mut system = self::copies();
    system.change(at_once(), |entry, _| {
        entry.set_unprotected("SAP_HOST", "nhp.nordhafen.example");
    });
    system.passwords(today());
    let doubt = page(&system.asked(), &around()).doubt.expect("a doubt");
    let locks = "After several wrong attempts SAP locks the user.";
    assert_eq!(all(&doubt.helps), locks);
    assert!(!doubt.opens_website);
    let doubt = page(&system.asked(), &shared).doubt.expect("a doubt");
    let ask = "Ask the team who changed the password.";
    assert_eq!(all(&doubt.helps), format!("{ask} {locks}"));

    // Two notes nobody has to try.
    let mut notes = self::copies();
    notes.change(at_once(), |entry, side| {
        entry.set_unprotected(fields::NOTES, side);
    });
    assert!(page(&notes.asked(), &around()).doubt.is_none());
}

/// Whoever tries a password needs the user and the website. What else the entry
/// holds would only push the answers down.
#[test]
fn only_what_a_sign_in_needs_stands_below() {
    let mut copies = copies();
    copies.change(at_once(), |entry, _| {
        entry.set_unprotected(fields::NOTES, "Kundenkarte im Auto");
        entry.set_protected("PIN", SECRET);
    });
    copies.passwords(today());
    let asks = page(&copies.asked(), &around());
    let names: Vec<_> = asks.once.iter().map(|one| one.name.clone()).collect();
    assert_eq!(names, ["User name", "Website"]);
}

/// Next to a file nothing is said of a Mac or of iCloud Drive.
#[test]
fn a_file_is_called_a_file() {
    let mut copies = copies();
    copies.passwords(today());
    let question = copies.asked();
    let file = Around {
        other: Other::File,
        ..around()
    };
    let asks = page(&question, &file);
    let labels = asks.fields[0].sides.each_ref().map(|side| &side.label);
    assert_eq!(labels, ["In FerrisPass", "In the file"]);
    let [here, there] = today().map(|at| fmt::time(&at));
    let says = format!("Changed today: here at {here}, in the file at {there}.");
    assert_eq!(all(&asks.why[..1]), says);
    assert_eq!(asks.answers[0].label, "From FerrisPass");
    assert_eq!(asks.answers[1].says, "Keep the password from the file");
    assert_eq!(between(Other::File), "Between FerrisPass and the file");
    assert_eq!(between(ICLOUD), "Between this Mac and iCloud Drive");
    let vault = SharedString::from("Privat");
    assert_eq!(
        waits(ICLOUD, &vault),
        "Until you decide, “Privat” does not sync."
    );
    assert_eq!(
        waits(Other::File, &vault),
        "Until you decide, your changes are not in the file."
    );
}

/// Whoever let FerrisPass put the vault into their own OneDrive may never have
/// heard of SharePoint. One in a library is there.
#[test]
fn the_other_side_has_the_name_somebody_knows() {
    let (_, each) = one_of_each();
    let mut copies = copies();
    copies.passwords(today());
    let two_passwords = copies.asked();
    let [here, there] = today().map(|at| fmt::time(&at));
    for (place, name, never) in [
        (CloudPlace::OneDrive, "OneDrive", "SharePoint"),
        (CloudPlace::SharePoint, "SharePoint", "OneDrive"),
    ] {
        let around = Around {
            other: Other::Cloud(place),
            ..around()
        };
        assert_eq!(
            between(around.other),
            format!("Between this Mac and {name}")
        );
        let asks = page(&two_passwords, &around);
        assert_eq!(asks.fields[0].sides[1].label, name);
        let says = format!("Changed today: here at {here}, in {name} at {there}.");
        assert_eq!(all(&asks.why[..1]), says);
        assert_eq!(asks.answers[1].label, format!("From {name}"));
        for question in &each {
            let asks = || everything_said(&page(question, &around));
            for says in asks().into_iter().chain(in_german(asks)) {
                assert!(!says.contains(never), "{never}");
            }
        }
    }
}

fn because(reason: Reason, here: Option<DateTime<Local>>, there: Option<DateTime<Local>>) -> Why {
    Why {
        reason,
        times: Both {
            here: here.map(utc),
            there: there.map(utc),
        },
    }
}

/// No sentence names a time nobody knows, or a side that is not meant.
#[test]
fn the_reason_says_what_is_known_about_the_time() {
    let mut copies = copies();
    copies.passwords(today());
    let mut question = copies.asked();
    let early = fmt::time(&at(23, 9, 15));
    let far = Local.with_ymd_and_hms(2031, 3, 3, 8, 0, 0).single();
    let far_day = fmt::day_and_year(far.expect("a time").date_naive());
    let some = Some(at(23, 9, 15));
    let two = format!(
        "Changed here yesterday at {early}, in iCloud Drive today at {early}. \
         The newer one isn’t always the right one."
    );
    let none = "FerrisPass can’t tell which one is newer.";
    for (number, why, says) in [
        (
            1,
            because(Reason::SameTime, some, some),
            format!(
                "It was changed on both sides today at {early}. \
                 FerrisPass can’t tell which one is newer."
            ),
        ),
        (
            2,
            because(Reason::NoTime(Which::There), some, None),
            format!(
                "Changed here today at {early}, in iCloud Drive at an unknown time. \
                 FerrisPass can’t tell which one is newer."
            ),
        ),
        (
            3,
            because(Reason::NoTime(Which::Here), None, some),
            format!(
                "Changed in iCloud Drive today at {early}, here at an unknown time. \
                 FerrisPass can’t tell which one is newer."
            ),
        ),
        (
            4,
            because(Reason::NoTime(Which::BothSides), None, None),
            none.into(),
        ),
        (
            5,
            because(Reason::Future(Which::Here), far, some),
            format!(
                "On this Mac the last change is dated {far_day}. \
                 FerrisPass can’t tell which one is newer."
            ),
        ),
        (
            6,
            because(Reason::Future(Which::There), some, far),
            format!(
                "In iCloud Drive the last change is dated {far_day}. \
                 FerrisPass can’t tell which one is newer."
            ),
        ),
        (
            7,
            because(Reason::Future(Which::BothSides), far, far),
            "On both sides the last change is dated in the future. \
             FerrisPass can’t tell which one is newer."
                .into(),
        ),
        (
            8,
            because(Reason::BothChanged, Some(at(22, 9, 15)), some),
            two.clone(),
        ),
        // Somebody was asked before, and by now there are two times.
        (
            9,
            because(Reason::StillOpen, Some(at(22, 9, 15)), some),
            two,
        ),
        (10, because(Reason::StillOpen, None, None), none.into()),
    ] {
        question.content = Some(why);
        assert_eq!(all(&page(&question, &around()).why), says, "case {number}");
    }
    // Before yesterday it is a date.
    question.content = Some(because(Reason::BothChanged, Some(at(20, 9, 15)), some));
    let day = fmt::day(at(20, 9, 15).date_naive());
    let why = all(&page(&question, &around()).why);
    assert!(why.starts_with(&format!("Changed here on {day} at {early}, in ")));
    // The year is said once it is another one.
    let last_year = Local.with_ymd_and_hms(2025, 12, 31, 9, 15, 0).single();
    question.content = Some(because(Reason::BothChanged, last_year, some));
    let day = fmt::day_and_year(last_year.expect("a time").date_naive());
    let why = all(&page(&question, &around()).why);
    assert!(why.starts_with(&format!("Changed here on {day} at {early}, in ")));
}

/// One day for both is said once, and one minute for both is one time. Between
/// "at" and the time no line ends.
#[test]
fn a_day_is_said_once() {
    let mut question = two_passwords();
    let mut first = |here: DateTime<Local>, there: DateTime<Local>| {
        question.content = Some(because(Reason::BothChanged, Some(here), Some(there)));
        let why = page(&question, &around()).why;
        assert_eq!(why.len(), 2);
        why[0].to_string()
    };
    let [early, late] = [(9, 15), (18, 20)];
    let on = |day: u32| [early, late].map(|(hour, minute)| at(day, hour, minute));
    let [then, after] = on(20).map(|at| fmt::time(&at));
    let [early, late] = on(22);
    assert_eq!(
        first(early, late),
        format!("Changed yesterday: here at\u{a0}{then}, in iCloud Drive at\u{a0}{after}.")
    );
    let [early, late] = on(20);
    let day = fmt::day(early.date_naive());
    assert_eq!(
        first(late, early),
        format!("Changed on {day}: here at\u{a0}{after}, in iCloud Drive at\u{a0}{then}.")
    );
    assert_eq!(
        first(early, early + Duration::seconds(20)),
        format!("It was changed on both sides on {day} at\u{a0}{then}.")
    );
    in_german(|| {
        assert_eq!(
            first(late, early),
            format!("Am {day} geändert: hier um\u{a0}{after}, in iCloud Drive um\u{a0}{then}.")
        );
        let [early, _] = on(22);
        let today = at(23, 9, 15);
        assert_eq!(
            first(early, today),
            format!("Geändert hier gestern um\u{a0}{then}, in iCloud Drive heute um\u{a0}{then}.")
        );
    });
}

/// An answer to something that is another one by now does not count any more,
/// and the page says so before anything else but the way it goes on.
#[test]
fn a_new_change_and_the_way_on_come_first() {
    let mut copies = copies();
    copies.passwords(today());
    let question = copies.asked();
    let mut around = around();
    around.again.there = true;
    let says =
        "In iCloud Drive it has changed once more. Your answer was for what was there before.";
    assert_eq!(page(&question, &around).why[0], says);
    around.then = Some(Then::Edit);
    let why = page(&question, &around).why;
    assert_eq!(why[0], "Decide this first. Editing opens right after.");
    assert_eq!(why[1], says);
    around.then = Some(Then::ChangePassword);
    let first = "Decide this first. Then you can change the password.";
    assert_eq!(page(&question, &around).why[0], first);
}

/// What somebody wanted to do goes on after the last answer, and not after this
/// one while others are open. If the answers can't be saved, nothing is left to
/// decide first.
#[test]
fn the_way_on_is_promised_as_it_comes() {
    let mut copies = copies();
    copies.passwords(today());
    let question = copies.asked();
    let not_saved = || Outcome::NotSaved {
        says: "Not saved.".into(),
        again: None,
        trying: false,
    };
    let [at_once, after_all] = [
        [
            "Decide this first. Editing opens right after.",
            "Decide this first. Then you can change the password.",
        ],
        [
            "Decide this first. Editing opens once everything is decided.",
            "Decide this first. You can change the password once everything is decided.",
        ],
    ];
    let (open, answered) = (None, Some(Side::Local));
    let cases = [
        ("the only one", open, 1, None, Some(at_once)),
        ("with another one", open, 2, None, Some(after_all)),
        (
            "answered with another one",
            answered,
            1,
            None,
            Some(after_all),
        ),
        (
            "while it is saved",
            answered,
            0,
            Some(Outcome::Saving),
            Some(at_once),
        ),
        ("not saved", answered, 0, Some(not_saved()), None),
    ];
    for (name, answer, open, outcome, expected) in cases {
        for (at, then) in [Then::Edit, Then::ChangePassword].into_iter().enumerate() {
            let around = Around {
                then: Some(then),
                answer,
                open,
                outcome: outcome.clone(),
                ..around()
            };
            let why = page(&question, &around).why;
            let first = why.first().filter(|why| why.starts_with("Decide"));
            let expected = expected.map(|sentences| sentences[at]);
            assert_eq!(first.map(|why| why.as_ref()), expected, "{name}");
        }
    }
}

/// The one for the side a change is made on.
pub(crate) fn one_of(side: &str, here: &'static str, there: &'static str) -> &'static str {
    if side == "here" { here } else { there }
}

/// The key of the one-time code on each side.
pub(crate) const CODE_KEYS: [&str; 2] = [
    "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP",
    "otpauth://totp/x?secret=KRSXG5CTMVRXEZLU",
];

/// Everything an entry can have, another one on each side.
fn everything(entry: &mut EntryMut<'_>, side: &str) {
    let title = one_of(side, "Buchladen am Markt", "Buchladen am Hafen");
    let host = one_of(side, "buch.example", "laden.example");
    let open = one_of(side, "Abholen bis 18 Uhr", "Abholen bis 20 Uhr");
    entry.set_unprotected(fields::TITLE, title);
    entry.set_unprotected(fields::USERNAME, one_of(side, "nora", "nora.lind"));
    entry.set_unprotected(fields::URL, format!("https://{host}/{SECRET}"));
    entry.set_unprotected(fields::NOTES, format!("Kundenkarte im Auto\n{open}"));
    entry.set_protected(fields::PASSWORD, format!("{SECRET}-{side}"));
    let [here, there] = CODE_KEYS;
    entry.set_protected(fields::OTP, one_of(side, here, there));
    entry.set_protected("PIN", format!("{SECRET} {side}"));
    entry.set_unprotected("Kundennummer", one_of(side, "47 110", "47 211"));
    entry.set_unprotected("API Token", format!("{SECRET}{side}"));
    entry.add_attachment(
        "Rechnung.pdf",
        Kept::unprotected(vec![1; 1_500 * side.len()]),
    );
    entry.override_url = Some(format!("https://{host}/{SECRET}"));
    entry.foreground_color = Some(::keepass::db::Color {
        r: side.len() as u8,
        g: 0,
        b: 255,
    });
    let expires = at(24, 12, side.len() as u32);
    entry.times.expires = Some(true);
    entry.times.expiry = Some(utc(expires));
}

pub(crate) fn all_different() -> Question {
    let mut copies = copies();
    copies.change(at_once(), everything);
    copies.asked()
}

/// The same in a vault that keeps no earlier versions, so that the side nobody
/// takes is gone.
pub(crate) fn all_different_without_versions() -> Question {
    let mut copies = copies();
    copies.here.meta.history_max_items = Some(0);
    copies.there.meta.history_max_items = Some(0);
    copies.change(at_once(), everything);
    copies.asked()
}

/// Another secret for the other side, each as long as the one it had.
pub(crate) const LATER_PASSWORD: (&str, &str) = (fields::PASSWORD, "s3cret-other");
pub(crate) const LATER_CODE_KEY: (&str, &str) =
    (fields::OTP, "otpauth://totp/x?secret=MFRGGZDFMZTWQ2LK");

/// Everything is different and nothing would be kept, and the same question
/// after the other side got one more new secret.
pub(crate) fn a_secret_changes((field, value): (&str, &str)) -> [Question; 2] {
    let mut copies = copies();
    copies.here.meta.history_max_items = Some(0);
    copies.there.meta.history_max_items = Some(0);
    copies.change(at_once(), everything);
    let before = copies.asked();
    copies.change(at_once(), |entry, side| {
        if side == "there" {
            entry.set_protected(field, value);
        }
    });
    [before, copies.asked()]
}

/// The names of up to four fields, and of more the first three.
#[test]
fn the_heading_names_what_differs() {
    let whole = all_different();
    let mut question = whole.clone();
    let with = |what: &[What]| -> Vec<Difference> {
        let of = |what: &What| {
            let mut all = whole.differences.iter();
            all.find(|one| one.what == *what)
                .expect("it differs")
                .clone()
        };
        what.iter().map(of).collect()
    };
    let for_all = "Your answer applies to all";
    for (what, heading, asks, applies, short) in [
        (
            &[What::Notes][..],
            "Different: Notes",
            "What should stay?",
            None,
            "Notes",
        ),
        (
            &[What::Name],
            "Two different names",
            "Which name should stay?",
            None,
            "Name",
        ),
        (
            &[What::User, What::Notes],
            "User name and Notes are different",
            "Which details should stay?",
            Some("Your answer applies to both.".to_string()),
            "User name and Notes",
        ),
        (
            &[What::Password, What::Name, What::User, What::Notes],
            "Password, Name, User name and Notes are different",
            "Which details should stay?",
            Some(format!("{for_all} 4 together.")),
            "Password and 3 more",
        ),
        (
            &[
                What::Password,
                What::Name,
                What::User,
                What::Notes,
                What::Own("PIN".into()),
            ],
            "Password, Name, User name and 2 more are different",
            "Which details should stay?",
            Some(format!("{for_all} 5 together.")),
            "Password and 4 more",
        ),
    ] {
        question.differences = with(what);
        let count = what.len();
        let page = page(&question, &around());
        assert_eq!(page.what, heading, "{count}");
        assert_eq!(page.question, asks, "{count}");
        let last = page.why.last().map(|last| last.to_string());
        match applies {
            Some(applies) => assert_eq!(last, Some(applies), "{count}"),
            None => assert!(
                !last.is_some_and(|last| last.contains("applies")),
                "{count}"
            ),
        }
        assert_eq!(line(&question, None, ICLOUD).what, short, "{count}");
    }
}

/// There are not two of something one side does not have. So the page speaks
/// of what differs, and tells nobody to try one of them.
#[test]
fn one_password_is_not_two() {
    let cannot_tell = "FerrisPass can’t tell which is newer.";
    for side in [Side::Local, Side::Remote] {
        let question = one_password(side);
        let page = page(&question, &around());
        assert_eq!(page.what, "Different: Password");
        assert!(all(&page.why).ends_with(cannot_tell));
        assert_eq!(page.question, "What should stay?");
        assert_eq!(page.answers[0].says, "Keep the details from this Mac");
        assert!(page.doubt.is_none());
        let covered = page.fields[0].sides.iter();
        let covered = covered.filter(|it| it.value == Value::Secret);
        assert!(covered.map(|it| it.side).eq([side]));
    }
    let mut unlimited = copies();
    unlimited.here.meta.history_max_items = Some(10);
    unlimited.there.meta.history_max_items = Some(-1);
    let asks = page(&unlimited.asked(), &around());
    assert_eq!(asks.what, "Different: Earlier versions per entry");
    assert_eq!(asks.question, "What should stay?");
    assert!(all(&asks.why).ends_with(cannot_tell));

    let mut nameless = a_folder(|folder, side| folder.name = side.into());
    assert_eq!(page(&nameless, &around()).what, "Two different names");
    nameless.differences[0].values.there = Shown::NotSet;
    let asks = page(&nameless, &around());
    assert_eq!(asks.what, "Different: Name");
    assert_eq!(asks.question, "What should stay?");
}

/// An own field can be called like a usual one. It still counts.
#[test]
fn a_name_that_comes_twice_is_said_once() {
    let mut copies = copies();
    copies.change(at_once(), |entry, side| {
        entry.set_unprotected(fields::NOTES, side);
        entry.set_unprotected("notes", side);
        entry.set_unprotected("Notes ", side);
    });
    let mut question = copies.asked();
    for difference in &mut question.differences {
        if difference.what != What::Notes {
            difference.what = What::Own("Notes".into());
        }
    }
    let heading = page(&question, &around()).what;
    assert_eq!(heading, "Notes and 2 more are different");
}

/// The line of an answered question says which side it was.
#[test]
fn a_line_says_what_differs_and_what_was_answered() {
    let mut copies = copies();
    copies.passwords(today());
    let question = copies.asked();
    let open = line(&question, None, ICLOUD);
    assert_eq!([&open.name, &open.what], ["Buchladen", "Password"]);
    assert_eq!(open.from, None);
    assert_eq!(open.says, "Buchladen, Password, open");
    let done = line(&question, Some(Side::Remote), ICLOUD);
    assert_eq!(done.from.as_deref(), Some("from iCloud Drive"));
    assert_eq!(
        done.says,
        "Buchladen, Password, from iCloud Drive, not saved yet"
    );
    assert_eq!(answered(3, 3), "All open");
    assert_eq!(answered(2, 3), "1 of 3 answered");
    assert_eq!(answered(3_812, 5_012), "1,200 of 5,012 answered");
    assert_eq!(answered(0, 3), "All answered");
}

/// Only the folder is asked about: the answers name places, nothing is lost,
/// and no sentence says more about the rest of the entry than is known.
#[test]
fn an_entry_in_two_folders_asks_where_it_belongs() {
    let question = two_folders();
    let asks = page(&question, &around());
    assert_eq!(asks.what, "Put in two different folders");
    assert_eq!(row(&asks, 0), ["Urlaub", "Alt / Reisen"]);
    assert_eq!(
        asks.why.last().map(|last| last.to_string()).as_deref(),
        Some("FerrisPass can’t tell which came last.")
    );
    assert_eq!(asks.question, "Where should the entry be?");
    assert!(asks.once.is_empty(), "nobody has to sign in for this");
    let labels = asks.answers.each_ref().map(|answer| answer.label.clone());
    assert_eq!(labels, ["As on this Mac", "As in iCloud Drive"]);
    assert_eq!(
        below(&asks),
        "You can move it at any time. Your answer will be saved right away."
    );
    assert_eq!(asks.look_first, None);
    assert_eq!(line(&question, None, ICLOUD).what, "Folder");
}

/// With the folder something else is asked, and the other folder is written
/// down nowhere.
#[test]
fn a_folder_beside_a_password_is_not_kept() {
    let mut copies = copies();
    copies.passwords(today());
    let root = copies.there.root().id();
    add_folder(&mut copies.there, root, "Bestellungen");
    copies.put_into(["Urlaub", "Bestellungen"], at(23, 9, 15));
    let question = copies.asked();
    let asks = page(&question, &around());
    assert_eq!(asks.what, "Folder and Password are different");
    assert_eq!(
        asks.why.last().map(|last| last.to_string()).as_deref(),
        Some("Your answer applies to both.")
    );
    assert_eq!(
        asks.fate[0],
        "The other details stay under “Earlier versions”, the other folder does not."
    );
    assert_eq!(asks.fate.len(), 1);
    // Without earlier versions the folder is only one more thing that is gone.
    let mut question = question;
    question.other_stays.there = false;
    let asks = page(&question, &around());
    assert_eq!(asks.fate[1], "The other folder is not kept.");
    assert!(asks.look_first.is_some());
}

/// Which version is gone depends on the side somebody takes. As long as
/// nobody has answered, the page speaks of both, or names the one.
#[test]
fn what_becomes_of_the_other_side_is_said_for_each_side() {
    let mut copies = copies();
    copies.passwords(today());
    let mut question = copies.asked();
    let few = "this vault keeps too few earlier versions.";
    let gone = format!("What you don’t take is gone afterwards: {few}");
    for (number, stays, answer, says, loses) in [
        (
            1,
            [true, true],
            None,
            "The other one stays under “Earlier versions”.".to_string(),
            false,
        ),
        (2, [false, false], None, gone.clone(), true),
        (
            3,
            [true, false],
            None,
            format!("What comes from iCloud Drive is gone if you don’t take it: {few}"),
            true,
        ),
        (
            4,
            [false, true],
            None,
            format!("What comes from this Mac is gone if you don’t take it: {few}"),
            true,
        ),
        (
            5,
            [true, false],
            Some(Side::Remote),
            "The one from this Mac stays under “Earlier versions”.".to_string(),
            false,
        ),
        (6, [true, false], Some(Side::Local), gone, true),
    ] {
        question.other_stays = Both {
            here: stays[0],
            there: stays[1],
        };
        let mut around = around();
        around.answer = answer;
        let page = page(&question, &around);
        assert_eq!(all(&page.fate), says, "case {number}");
        assert_eq!(page.loses, loses, "case {number}");
        // The other answer is still there to give.
        let can_lose = stays != [true, true];
        assert_eq!(page.look_first.is_some(), can_lose, "case {number}");
        let chosen = page.answers.each_ref().map(|answer| answer.chosen);
        let expected = [Side::Local, Side::Remote].map(|side| answer == Some(side));
        assert_eq!(chosen, expected, "case {number}");
    }
}

/// When the click saves, and for whom.
#[test]
fn the_page_says_when_it_is_saved() {
    let mut copies = copies();
    copies.passwords(today());
    let question = copies.asked();
    let team = Some(SharedString::from("Haushalt"));
    for (open, all, answer, shared, says) in [
        (1, 1, None, None, "Your answer will be saved right away."),
        (
            1,
            1,
            None,
            team.clone(),
            "Your answer will be saved right away, for everyone in “Haushalt”.",
        ),
        (
            2,
            3,
            None,
            None,
            "All answers are saved after the last one.",
        ),
        (
            1,
            3,
            Some(Side::Local),
            None,
            "All answers are saved after the last one.",
        ),
        (1, 3, None, None, "With this answer FerrisPass saves all 3."),
        (
            1,
            3,
            None,
            team,
            "With this answer FerrisPass saves all 3, for everyone in “Haushalt”.",
        ),
    ] {
        let around = Around {
            open,
            all,
            answer,
            shared,
            ..around()
        };
        let page = page(&question, &around);
        assert_eq!(page.saved.as_deref(), Some(says));
    }
}

/// Deleted for good on one side: the page shows what would go, and the first
/// answer keeps it, on whichever side it is.
#[test]
fn a_deleted_entry_shows_what_it_holds() {
    for deleted_there in [true, false] {
        let [changed, _] = today();
        let mut question = deleted(deleted_there);
        let mut deletion = question.deleted.expect("it is about a deletion");
        // Its own picture stands over the page.
        question.settled.push((What::Icon, Shown::BuiltInIcon(7)));
        let [then, after] = [changed, at(23, 10, 20)].map(|at| fmt::time(&at));
        let asks = page(&question, &around());
        let (heading, why, short, keeps) = if deleted_there {
            (
                "Changed here, deleted in iCloud Drive",
                format!(
                    "Changed here today at {then}, \
                     deleted forever in iCloud Drive at {after}."
                ),
                "Deleted in iCloud Drive",
                Side::Local,
            )
        } else {
            (
                "Deleted here, changed in iCloud Drive",
                format!(
                    "Changed in iCloud Drive today at {then}, \
                     deleted forever here at {after}."
                ),
                "Deleted on this Mac",
                Side::Remote,
            )
        };
        assert_eq!(asks.what, heading);
        assert_eq!(all(&asks.why), why);
        in_german(|| {
            let says = if deleted_there {
                format!(
                    "Geändert hier heute um {then}, \
                     in iCloud Drive um {after} endgültig gelöscht."
                )
            } else {
                format!(
                    "Geändert in iCloud Drive heute um {then}, \
                     hier um {after} endgültig gelöscht."
                )
            };
            assert_eq!(all(&page(&question, &around()).why), says);
        });
        assert_eq!(line(&question, None, ICLOUD).what, short);
        assert!(asks.fields.is_empty() && !asks.is_either_way);
        let holds = asks.once.iter();
        let holds: Vec<_> = holds
            .map(|one| format!("{}: {}", one.name, read(&one.value)))
            .collect();
        assert_eq!(
            holds,
            ["Password: •••", "User name: nora", "Website: buch.example"]
        );
        assert_eq!(asks.question, "Should the entry stay?");
        let labels = asks.answers.each_ref().map(|answer| answer.label.clone());
        assert_eq!(labels, ["Keep the entry", "Move it to the trash"]);
        assert_eq!(asks.answers[0].side, keeps);
        assert_ne!(asks.answers[1].side, keeps);
        assert_eq!(
            below(&asks),
            "You can bring it back from the trash. Your answer will be saved right away."
        );
        assert_eq!(asks.look_first, None);

        // A vault without a trash.
        deletion.to_trash = false;
        question.deleted = Some(deletion);
        let asks = page(&question, &around());
        assert_eq!(asks.answers[1].label, "Delete it forever");
        assert_eq!(asks.fate[0], "This vault has no trash, so it is gone then.");
        assert!(asks.look_first.is_some());

        // Not every program writes down when it was.
        deletion.at = None;
        question.deleted = Some(deletion);
        assert_eq!(
            all(&page(&question, &around()).why),
            "FerrisPass can’t tell which came last."
        );
        // The entries of a folder are counted, and it is called a folder.
        question.thing = Thing::Folder(Uuid::from_u128(7));
        deletion.entries = 3;
        question.deleted = Some(deletion);
        let asks = page(&question, &around());
        assert_eq!(asks.why[1], "There are 3 entries in it.");
        assert_eq!(asks.answers[0].label, "Keep the folder");
        assert_eq!(asks.question, "Should the folder stay?");
        assert!(asks.once.is_empty());
    }
}

/// What is new about it is why somebody is asked. "Changed" would be wrong of
/// an entry that only lies somewhere else, and so would be a time without
/// anything new.
#[test]
fn a_deleted_entry_says_what_is_new_about_it() {
    let [changed, moved, gone] = [at(23, 9, 15), at(23, 9, 40), at(23, 10, 20)];
    let asked = |deleted_there: bool, is_changed: bool, is_moved: bool| {
        let mut copies = copies();
        if is_changed {
            copies.passwords([changed, changed]);
        }
        if is_moved {
            copies.put_into(["Urlaub", "Urlaub"], moved);
        }
        copies.delete(deleted_there, gone);
        copies.asked()
    };
    let [first, second, last] = [changed, moved, gone].map(|at| fmt::time(&at));
    for (is_changed, is_moved, [there, here], [word, when]) in [
        (
            true,
            false,
            [
                "Changed here, deleted in iCloud Drive",
                "Deleted here, changed in iCloud Drive",
            ],
            ["Changed", &first],
        ),
        (
            false,
            true,
            [
                "Moved to another place here, deleted in iCloud Drive",
                "Deleted here, moved to another place in iCloud Drive",
            ],
            ["Moved", &second],
        ),
        (
            true,
            true,
            [
                "Changed here, deleted in iCloud Drive",
                "Deleted here, changed in iCloud Drive",
            ],
            ["Changed", &first],
        ),
    ] {
        let of = page(&asked(true, is_changed, is_moved), &around());
        assert_eq!(of.what, there);
        assert_eq!(
            all(&of.why),
            format!("{word} here today at {when}, deleted forever in iCloud Drive at {last}.")
        );
        let of = page(&asked(false, is_changed, is_moved), &around());
        assert_eq!(of.what, here);
        assert_eq!(
            all(&of.why),
            format!("{word} in iCloud Drive today at {when}, deleted forever here at {last}.")
        );
    }

    // Somebody was asked about it before and has kept it.
    for (deleted_there, heading, why) in [
        (
            true,
            "Still here, deleted in iCloud Drive",
            format!("In iCloud Drive it was deleted forever today at {last}."),
        ),
        (
            false,
            "Deleted here, still in iCloud Drive",
            format!("On this Mac it was deleted forever today at {last}."),
        ),
    ] {
        let mut question = asked(deleted_there, true, false);
        let deletion = question.deleted.as_mut().expect("a deletion");
        deletion.is_changed = false;
        let page = page(&question, &around());
        assert_eq!(page.what, heading);
        assert_eq!(all(&page.why), why);
    }
    in_german(|| {
        let of = page(&asked(true, false, true), &around());
        assert_eq!(
            of.what,
            "Hier an einen anderen Ort verschoben, in iCloud Drive gelöscht"
        );
        assert_eq!(
            all(&of.why),
            format!(
                "Verschoben hier heute um {second}, \
                 in iCloud Drive um {last} endgültig gelöscht."
            )
        );
    });
}

/// A folder passes some of its settings on to what is in it, and has no
/// earlier versions.
#[test]
fn a_folder_says_whom_it_touches() {
    type Change = fn(&mut GroupMut<'_>, &str);
    let name: Change = |folder, side| {
        folder.name = one_of(side, "Haushalt", "Haus und Garten").into();
    };
    let search: Change = |folder, side| folder.enable_searching = Some(side == "here");
    for (number, change, field, says) in [
        (
            1,
            name,
            "Name",
            "The entries in the folder are not affected.",
        ),
        (
            2,
            search,
            "Found by the search",
            "The search also applies to the entries in the folder.",
        ),
    ] {
        let question = a_folder(change);
        let asks = page(&question, &around());
        assert_eq!(asks.fields[0].name, field, "{number}");
        assert_eq!(asks.why.last().map(|last| &**last), Some(says), "{number}");
        assert_eq!(
            all(&asks.fate),
            "What you don’t take is gone afterwards. Folders have no earlier versions."
        );
        assert!(asks.look_first.is_some(), "{number}");
    }
}

#[test]
fn a_setting_is_called_by_its_name() {
    let question = settings(false);
    assert_eq!(
        line(&question, None, ICLOUD).says,
        "Earlier versions per entry, Vault settings, open"
    );
    let asks = page(&question, &around());
    assert_eq!(asks.what, "Two different numbers");
    assert_eq!(row(&asks, 0), ["10 per entry", "2,000 per entry"]);
    assert_eq!(asks.question, "Which number should apply?");
    assert_eq!(
        all(&asks.why),
        "This is how many the vault keeps of each entry. \
         FerrisPass can’t tell which number is newer."
    );
    assert_eq!(
        all(&asks.fate),
        "With 10, FerrisPass deletes the oldest versions of an entry that has more."
    );
    assert!(asks.look_first.is_some());
    assert_eq!(asks.place, None);
    in_german(|| {
        let asks = page(&settings(false), &around());
        assert_eq!(
            all(&asks.why),
            "So viele hebt der Tresor von jedem Eintrag auf. \
             Welche Zahl neuer ist, weiß FerrisPass nicht."
        );
        let says = "Bei 10 löscht FerrisPass die ältesten Versionen, wenn ein Eintrag mehr hat.";
        assert_eq!(all(&asks.fate), says);
    });
    let question = settings(true);
    let asks = page(&question, &around());
    assert_eq!(asks.name, "Vault settings");
    assert_eq!(asks.what, "Two settings are different");
    assert_eq!(row(&asks, 1), ["1 day", "30 days"]);
    assert_eq!(asks.question, "Which settings should stay?");
}

/// A setting can be set again at any time, so nothing warns of the other value.
/// What another program has put into the vault nobody can type in again.
#[test]
fn only_what_is_lost_has_a_warning() {
    let mut question = settings(false);
    let [difference] = &mut question.differences[..] else {
        panic!("one difference");
    };
    difference.what = What::EarlierVersionsDays;
    let asks = page(&question, &around());
    assert!(asks.fate.is_empty() && asks.look_first.is_none());
    assert_eq!(below(&asks), "Your answer will be saved right away.");
    question.thing = Thing::Setting(Setting::OtherProgram("KPXC".into()));
    question.differences[0].what = What::OtherPrograms;
    let asks = page(&question, &around());
    assert_eq!(all(&asks.fate), "What you don’t take is gone afterwards.");
    assert!(asks.look_first.is_some());
}

/// The heading counts settings in letters, whose names would be a sentence of
/// their own.
#[test]
fn a_heading_counts_the_settings() {
    let mut question = settings(true);
    let one = question.differences[0].clone();
    let mut counted = |expected: [&str; 6]| {
        for (count, number) in (2..).zip(expected) {
            question.differences = vec![one.clone(); count];
            let what = page(&question, &around()).what;
            assert_eq!(what.split(' ').next(), Some(number), "{count}");
            assert!(!what.contains("Earlier") && !what.contains("Frühere"));
        }
    };
    counted(["Two", "Three", "Four", "Five", "Six", "Seven"]);
    in_german(|| {
        counted(["Zwei", "Drei", "Vier", "Fünf", "Sechs", "Sieben"]);
        let heading = page(&settings(true), &around()).what;
        assert_eq!(heading, "Zwei Einstellungen unterscheiden sich");
    });
}

/// The head of the page names the folder something is in, but not where the
/// folder is what somebody is asked about.
#[test]
fn the_folder_is_named_unless_it_is_in_question() {
    let of = |question: &Question| page(question, &around()).place;
    assert_eq!(of(&two_passwords()).as_deref(), Some("Haushalt"));
    assert_eq!(of(&two_folders()), None);
    assert_eq!(of(&settings(true)), None);
    let folder = a_folder(|folder, side| folder.name = one_of(side, "Haus", "Garten").into());
    assert_eq!(of(&folder), None, "it stands at the top");
}

/// What each side holds in the words of the page, and never a secret or a
/// part of one, whoever has hidden it.
#[test]
fn the_values_are_said_without_a_secret() {
    let question = all_different();
    let asks = page(&question, &around());
    let rows: Vec<String> = asks
        .fields
        .iter()
        .enumerate()
        .map(|(at, field)| {
            let [here, there] = row(&asks, at);
            format!("{}: {here} | {there}", field.name)
        })
        .collect();
    let [here, there] = [4, 5].map(|minute| fmt::date_time(&at(24, 12, minute)));
    assert_eq!(
        rows,
        [
            "Password: ••• | •••".to_string(),
            "One-time code: 123456 | 123456".into(),
            "PIN: ••• | •••".into(),
            "Name: Buchladen am Markt | Buchladen am Hafen".into(),
            "User name: nora | nora.lind".into(),
            "Website: buch.example | laden.example".into(),
            "Notes: Kundenkarte im Auto\nAbholen bis 18 Uhr | \
             Kundenkarte im Auto\nAbholen bis 20 Uhr"
                .into(),
            format!("Valid until: {here} | {there}"),
            "API Token: ••• | •••".into(),
            "Kundennummer: 47 110 | 47 211".into(),
            "Files: Rechnung.pdf (6 KB) | Rechnung.pdf (8 KB)".into(),
            "Text color: #0400FF | #0500FF".into(),
            "Address to open instead: buch.example | laden.example".into(),
        ]
    );
    assert!(!format!("{asks:?}").contains(SECRET));
    assert!(!format!("{:?}", line(&question, None, ICLOUD)).contains("Buchladen"));
}

/// Two addresses with one host, two notes that differ in a blank, a password
/// that is set on one side only: the rows say that they differ.
#[test]
fn what_reads_the_same_is_said_to_differ() {
    let mut copies = copies();
    copies.change(at_once(), |entry, side| {
        entry.set_unprotected(fields::URL, format!("https://buch.example/{side}"));
        entry.set_unprotected(fields::NOTES, format!("Abholen{}", " ".repeat(side.len())));
    });
    let asks = page(&copies.asked(), &around());
    assert_eq!(
        row(&asks, 0),
        ["buch.example", "buch.example (not the same as on this Mac)"]
    );
    assert_eq!(
        row(&asks, 1),
        ["Abholen", "Abholen (not the same as on this Mac)"]
    );

    let mut copies = self::copies();
    copies.change(today(), |entry, side| {
        if side == "here" {
            entry.set_protected(fields::PASSWORD, "");
        } else {
            entry.set_protected(fields::PASSWORD, SECRET);
        }
    });
    let asks = page(&copies.asked(), &around());
    assert_eq!(row(&asks, 0), ["not set", "•••"]);
}

/// Every kind of difference has a name of its own, in both languages, so two
/// rows of one page are never called the same.
#[test]
fn every_difference_has_a_name_of_its_own() {
    let mut question = all_different();
    let one = question.differences[0].clone();
    let every = [
        What::Folder,
        What::Password,
        What::OneTimeKey,
        What::Passkey,
        What::Name,
        What::User,
        What::Website,
        What::Notes,
        What::Expires,
        What::Tags,
        What::Attachments,
        What::Icon,
        What::TypingOn,
        What::TypingSequence,
        What::TypingWindows,
        What::TypingInTwoWays,
        What::TextColor,
        What::BackgroundColor,
        What::OtherUrl,
        What::PasswordQuality,
        What::Searchable,
        What::OtherPrograms,
        What::Description,
        What::DefaultUser,
        What::TrashOn,
        What::TrashFolder,
        What::TemplatesFolder,
        What::EarlierVersions,
        What::EarlierVersionsSize,
        What::EarlierVersionsDays,
        What::Color,
        What::HiddenFields,
        What::KeyReminderDays,
        What::KeyForcedDays,
    ];
    let with = |what: &What| Difference {
        what: what.clone(),
        ..one.clone()
    };
    question.differences = every.iter().map(with).collect();
    let check = || {
        let page = page(&question, &around());
        let names: std::collections::HashSet<_> =
            page.fields.iter().map(|field| field.name.clone()).collect();
        assert_eq!(names.len(), every.len());
    };
    check();
    in_german(check);
}

/// With many entries the ones with a secret come first, each group in the
/// order it had.
#[test]
fn secrets_come_first_when_there_are_many() {
    let mut secret = copies();
    secret.passwords(today());
    let mut other = copies();
    other.change(at_once(), |entry, side| {
        entry.set_unprotected(fields::NOTES, side)
    });
    let [secret, other] = [secret.asked(), other.asked()];
    let few: Vec<Question> = (0..99)
        .map(|at| if at % 10 == 9 { &secret } else { &other }.clone())
        .collect();
    assert_eq!(order(&few), ((0..99).collect(), None));
    let mut many = few;
    many.push(secret.clone());
    let (at, secrets) = order(&many);
    assert_eq!(secrets, Some(10));
    let first: Vec<usize> = (0..10).map(|ten| ten * 10 + 9).collect();
    assert_eq!(at[..10], first);
    assert!(at[10..].is_sorted());
    // Folders and settings are not what makes a list long.
    let vault = Uuid::from_u128(1);
    for question in &mut many[..50] {
        question.thing = Thing::Folder(vault);
    }
    assert_eq!(order(&many).1, None);
    // Without a secret there is no first group.
    assert_eq!(order(&vec![other; 200]).1, None);
}

/// A damaged file can have any number of fields. The page counts them, shows
/// a part, and is there at once.
#[test]
fn a_page_does_not_grow_without_end() {
    let mut question = all_different();
    let one = question.differences.last().expect("one").clone();
    question.differences = (0..100_000)
        .map(|at| Difference {
            what: What::Own(format!("Feld {at}").into()),
            ..one.clone()
        })
        .collect();
    let started = std::time::Instant::now();
    let asks = page(&question, &around());
    assert_eq!(asks.fields.len(), 200);
    assert_eq!(asks.left_out, 99_800);
    assert!(
        asks.why
            .last()
            .expect("it")
            .contains("all 100,000 together")
    );
    assert!(started.elapsed().as_secs() < 2);
}

/// All the page says, for VoiceOver too.
pub(super) fn everything_said(page: &DifferencePage) -> Vec<SharedString> {
    let side = |side: &SideVm| {
        let value = read(&side.value).into();
        let [label, show] = [&side.label, &side.show].map(Clone::clone);
        [label, value, show, side.hide.clone(), side.copy.clone()]
    };
    let mut says = vec![page.name.clone(), page.what.clone(), page.question.clone()];
    says.extend(page.why.iter().chain(&page.fate).cloned());
    says.extend(page.look_first.iter().chain(&page.saved).cloned());
    says.extend(page.next.iter().map(|next| next.label.clone()));
    for field in &page.fields {
        says.push(field.name.clone());
        says.extend(field.sides.iter().flat_map(side));
    }
    if let Some(doubt) = &page.doubt {
        says.push(doubt.word.clone());
        says.extend(doubt.helps.iter().cloned());
    }
    for one in &page.once {
        says.extend([one.name.clone(), read(&one.value).into()]);
    }
    for answer in &page.answers {
        says.extend([answer.label.clone(), answer.says.clone()]);
    }
    says
}

/// Any part of the fields can differ, for any reason, with any answer.
/// Whatever comes together: no secret is on the page, no two values of a row
/// read the same, every sentence is whole, and what an answer loses is said.
#[test]
fn any_question_is_asked_in_whole_sentences() {
    let whole = all_different();
    let count = whole.differences.len();
    let reasons = [
        Reason::SameTime,
        Reason::NoTime(Which::Here),
        Reason::NoTime(Which::BothSides),
        Reason::Future(Which::There),
        Reason::Future(Which::BothSides),
        Reason::BothChanged,
        Reason::StillOpen,
    ];
    let some_time = || prop_oneof![Just(None), (0..2_000_000i64).prop_map(Some)];
    let some_side = || {
        prop_oneof![
            Just(None),
            Just(Some(Side::Local)),
            Just(Some(Side::Remote))
        ]
    };
    let case = (
        (1..1u32 << count, 0..reasons.len(), some_time(), some_time()),
        (any::<[bool; 2]>(), some_side(), any::<[bool; 2]>()),
        (1..4usize, 0..3usize, any::<bool>(), any::<bool>()),
    );
    let strategy = (case, any::<bool>());
    let mut runner = proptest::test_runner::TestRunner::default();
    let ran = runner.run(&strategy, |((what, whose, rest), german)| {
        let (mask, reason, here, there) = what;
        let (stays, answer, again) = whose;
        let (open, more, is_file, is_shared) = rest;
        let mut question = whole.clone();
        let mut number = 0;
        question.differences.retain(|_| {
            number += 1;
            mask & (1 << (number - 1)) != 0
        });
        let time = |minutes: Option<i64>| minutes.map(|it| now() - Duration::minutes(it));
        question.content = Some(because(reasons[reason], time(here), time(there)));
        question.other_stays = Both {
            here: stays[0],
            there: stays[1],
        };
        let around = Around {
            other: if is_file { Other::File } else { ICLOUD },
            answer,
            again: Both {
                here: again[0],
                there: again[1],
            },
            open,
            all: open + more,
            shared: is_shared.then(|| "Haushalt".into()),
            ..around()
        };
        let page = if german {
            in_german(|| page(&question, &around))
        } else {
            page(&question, &around)
        };
        for says in everything_said(&page) {
            prop_assert!(!says.trim().is_empty());
            prop_assert!(!says.contains(SECRET) && !says.contains("JBSW"));
            let is_whole = !says.contains("%{") && !says.contains("  ");
            prop_assert!(is_whole);
        }
        for sentence in page.why.iter().chain(&page.fate).chain(&page.saved) {
            prop_assert!(sentence.ends_with('.'));
        }
        prop_assert_eq!(page.fields.len(), question.differences.len());
        for field in &page.fields {
            let [here, there] = &field.sides;
            let covered = [Value::Secret, Value::Code];
            prop_assert!(covered.contains(&here.value) || here.value != there.value);
        }
        prop_assert_eq!(
            page.answers.each_ref().map(|it| it.side),
            [Side::Local, Side::Remote]
        );
        // Gone is only what is not taken.
        let is_lost = match answer {
            Some(Side::Local) => !stays[1],
            Some(Side::Remote) => !stays[0],
            None => !(stays[0] && stays[1]),
        };
        prop_assert_eq!(page.loses, is_lost);
        prop_assert_eq!(page.look_first.is_some(), !(stays[0] && stays[1]));
        Ok(())
    });
    if let Err(why) = ran {
        panic!("{why}");
    }
}
