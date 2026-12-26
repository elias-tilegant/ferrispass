//! One test for each rule about what is a difference and what is asked.

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{
    CustomDataItem, CustomDataValue, Database, Entry, EntryId, GroupId, Times, Value, fields,
};

use super::*;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::document::{EntryDraft, VaultDocument};
use crate::keepass::history;
use crate::keepass::repository::find_entry_id;

mod answers;
mod commands;
mod contents;
mod deletions;
mod records;
mod settled;
mod together;
mod trash;
mod unseen;
mod waiting;

fn at(minute: i64) -> NaiveDateTime {
    static START: std::sync::OnceLock<NaiveDateTime> = std::sync::OnceLock::new();
    *START.get_or_init(|| Times::now() - TimeDelta::days(3)) + TimeDelta::minutes(minute)
}

/// A vault with a trash, a folder and one entry in it, as it was at minute 0.
fn vault() -> (Database, EntryId) {
    let mut db = Database::new();
    for time in [
        &mut db.meta.recyclebin_changed,
        &mut db.meta.settings_changed,
        &mut db.meta.database_name_changed,
        &mut db.meta.database_description_changed,
        &mut db.meta.default_username_changed,
        &mut db.meta.entry_templates_group_changed,
    ] {
        *time = Some(at(0));
    }
    let bin = crate::keepass::document::ensure_recycle_bin(&mut db);
    db.meta.recyclebin_changed = Some(at(0));
    let mut root = db.root_mut();
    let mut work = root.add_group();
    work.name = "Work".into();
    let work = work.id();
    for folder in [bin, work] {
        let mut folder = db.group_mut(folder).expect("the folder");
        folder.times.last_modification = Some(at(0));
        folder.times.location_changed = Some(at(0));
    }
    let mut work = db.group_mut(work).expect("the folder");
    let mut entry = work.add_entry();
    entry.set_unprotected(fields::TITLE, "Bank");
    entry.set_unprotected(fields::USERNAME, "me");
    entry.set_protected(fields::PASSWORD, "first");
    entry.times.creation = Some(at(0));
    entry.times.last_modification = Some(at(0));
    entry.times.location_changed = Some(at(0));
    let id = entry.id();
    (db, id)
}

fn change(db: &mut Database, id: EntryId, minute: i64, change: impl FnOnce(&mut Entry)) {
    let mut entry = db.entry_mut(id).expect("the entry");
    history::archive(&mut entry);
    change(&mut entry);
    entry.times.last_modification = Some(at(minute));
}

const FAR_AHEAD: i64 = 400 * 24 * 60;

fn set(db: &mut Database, id: EntryId, minute: i64, field: &str, value: &str) {
    change(db, id, minute, |entry| {
        if field == fields::PASSWORD {
            entry.set_protected(field, value);
        } else {
            entry.set_unprotected(field, value);
        }
    });
}

fn relocate(db: &mut Database, id: EntryId, minute: i64, to: GroupId) {
    let mut entry = db.entry_mut(id).expect("the entry");
    let from = entry.as_ref().parent().id();
    history::archive(&mut entry);
    entry.move_to(to).expect("a folder");
    entry.previous_parent_group = Some(from);
    entry.times.last_modification = Some(at(minute));
    entry.times.location_changed = Some(at(minute));
}

fn relocate_folder(db: &mut Database, id: GroupId, minute: i64, to: GroupId) {
    let mut folder = db.group_mut(id).expect("the folder");
    folder.move_to(to).expect("the move");
    folder.times.location_changed = Some(at(minute));
}

fn trash(db: &Database) -> GroupId {
    db.recycle_bin().expect("a trash").id()
}

fn folder(db: &Database, name: &str) -> GroupId {
    db.iter_all_groups()
        .find(|folder| folder.name == name)
        .expect("the folder")
        .id()
}

/// As the vault does it: with a marker that says what was known.
fn delete_for_good(db: &mut Database, id: EntryId, minute: i64) {
    let record = deleted::Record::of_entry(&db.entry(id).expect("the entry"), at(minute));
    delete_elsewhere(db, id, minute);
    deleted::note(db, [(id.uuid(), record)]);
}

const NOBODY_KNOWS: fn() -> Known = Known::default;

/// What a question was about that nobody has answered.
const CONTENT: Open = Open {
    content: true,
    place: false,
    deletion: false,
};
const PLACE: Open = Open {
    content: false,
    place: true,
    deletion: false,
};
const DELETION: Open = Open {
    content: false,
    place: false,
    deletion: true,
};

/// As another program does it.
fn delete_elsewhere(db: &mut Database, id: EntryId, minute: i64) {
    history::delete(db.entry_mut(id).expect("the entry"));
    db.deleted_objects.insert(id.uuid(), Some(at(minute)));
}

fn value(db: &Database, id: EntryId, field: &str) -> String {
    let entry = db.entry(id).expect("the entry");
    entry.get(field).unwrap_or_default().to_string()
}

fn passwords_before(db: &Database, id: EntryId) -> Vec<String> {
    let entry = db.entry(id).expect("the entry");
    let earlier = history::newest_first(&entry);
    let passwords = earlier.filter_map(|version| version.get(fields::PASSWORD));
    passwords.map(str::to_string).collect()
}

/// Both devices merge, each its own copy first, and nobody is asked. Gives
/// back what comes out, which has to be the same on both.
fn without_a_word(ours: &Database, theirs: &Database, id: EntryId) -> Database {
    let [merged, there] = [(ours, theirs), (theirs, ours)].map(|(here, there)| {
        let report = diff(here, there);
        assert_eq!(report.questions(), []);
        apply(here, there, &Answers::default(), &report).expect("the merge")
    });
    let held = |db: &Database| {
        let entry = db.entry(id);
        entry.map(|entry| {
            let fields: BTreeMap<_, _> = entry.fields.clone().into_iter().collect();
            let times = (entry.times.last_modification, entry.times.location_changed);
            (fields, entry.tags.clone(), entry.parent().id(), times)
        })
    };
    assert!(held(&merged) == held(&there), "the two devices differ");
    merged
}

/// The only question about these two, asked on both devices.
fn asked(ours: &Database, theirs: &Database, known: &Known) -> Question {
    let one = |here, there| {
        let report = compare(here, there, known);
        assert_eq!(report.questions().len(), 1, "{:?}", report.questions());
        assert!(matches!(
            apply(here, there, &Answers::default(), &report),
            Err(ApplyError::Unanswered { missing }) if missing.len() == 1
        ));
        report.questions()[0].clone()
    };
    let there = one(theirs, ours);
    let here = one(ours, theirs);
    let what = |question: &Question| -> Vec<What> {
        let differences = question.differences.iter();
        differences.map(|one| one.what.clone()).collect()
    };
    assert_eq!(what(&here), what(&there));
    here
}

fn answered(ours: &Database, theirs: &Database, known: &Known, side: Side) -> Database {
    let report = compare(ours, theirs, known);
    let mut answers = Answers::default();
    for question in report.questions() {
        answers.give(question.thing.clone(), side);
    }
    apply(ours, theirs, &answers, &report).expect("the merge")
}

fn whats(question: &Question) -> Vec<What> {
    let differences = question.differences.iter();
    differences.map(|one| one.what.clone()).collect()
}

fn text(shown: &Shown) -> &str {
    match shown {
        Shown::Text(text) => text.reveal(),
        other => panic!("{other:?} is no text"),
    }
}

/// The clock of the first Mac is ahead. The second one had its password,
/// changed it again, and has the earlier time.
#[test]
fn who_knows_the_other_version_wins_against_any_clock() {
    for ahead in [1, 9, 24 * 60, 365 * 24 * 60] {
        let (mut ours, id) = vault();
        set(&mut ours, id, 5 + ahead, fields::PASSWORD, "second");
        let mut theirs = ours.clone();
        set(&mut theirs, id, 6, fields::PASSWORD, "third");

        let merged = without_a_word(&ours, &theirs, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "third");
        assert_eq!(passwords_before(&merged, id), ["second", "first"]);
        // Later than what it replaces, for whoever goes by the time alone.
        let time = merged.entry(id).expect("it").times.last_modification;
        if at(5 + ahead) < Times::now() {
            assert!(time > Some(at(5 + ahead)), "{ahead} minutes ahead");
        }
        assert!(time < Some(Times::now()), "a time nobody believes");
        if at(5 + ahead) > Times::now() {
            assert_eq!(time, Some(at(6)), "the time it was made at stays");
        }
    }
}

/// One clock is behind, so the two lists have two versions in another order.
/// Both Macs have to go on from the same one.
#[test]
fn two_lists_in_a_different_order_are_read_the_same_way() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::URL, "one");
    set(&mut ours, id, 3, fields::URL, "two");
    set(&mut ours, id, 7, fields::NOTES, "a note");
    set(&mut theirs, id, 3, fields::URL, "two");
    set(&mut theirs, id, 5, fields::URL, "one");
    set(&mut theirs, id, 8, "Customer", "4711");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::URL), "one");
    assert_eq!(value(&merged, id, fields::NOTES), "a note");
    assert_eq!(value(&merged, id, "Customer"), "4711");
}

#[test]
fn tags_of_both_sides_are_brought_together() {
    let (mut base, id) = vault();
    let tags = |tags: &[&str]| tags.iter().map(|tag| tag.to_string()).collect::<Vec<_>>();
    base.entry_mut(id).expect("it").tags = tags(&["bank", "old"]);
    let (mut ours, mut theirs) = (base.clone(), base);
    change(&mut ours, id, 5, |entry| {
        entry.tags = tags(&["bank", "here"])
    });
    change(&mut theirs, id, 6, |entry| {
        entry.tags = tags(&["bank", "old", "there"])
    });
    let mut merged = without_a_word(&ours, &theirs, id);
    let mut held = merged.entry_mut(id).expect("it").tags.clone();
    held.sort_unstable();
    assert_eq!(held, ["bank", "here", "there"]);
}

/// One side has removed a hidden field, the other one has changed it. Whoever
/// takes the value takes its cover with it.
#[test]
fn a_hidden_field_comes_back_hidden() {
    let (mut base, id) = vault();
    let mut entry = base.entry_mut(id).expect("it");
    entry.set_protected("Code", "1111");
    let (mut ours, mut theirs) = (base.clone(), base);
    change(&mut ours, id, 5, |entry| {
        entry.fields.remove("Code");
    });
    change(&mut theirs, id, 6, |entry| {
        entry.set_protected("Code", "2222")
    });
    let known = Known::default();
    let question = asked(&ours, &theirs, &known);
    let code = What::Own("Code".into());
    assert_eq!(whats(&question), std::slice::from_ref(&code));
    assert!(question.settled.iter().all(|(what, _)| *what != code));
    for (here, there, side) in [
        (&ours, &theirs, Side::Remote),
        (&theirs, &ours, Side::Local),
    ] {
        let merged = answered(here, there, &known, side);
        let entry = merged.entry(id).expect("it");
        let code = entry.fields.get("Code").expect("the field");
        assert_eq!(code.get(), "2222");
        assert!(code.is_protected());
        // Taken as it is, and not put together from both.
        assert_eq!(passwords_before(&merged, id).len(), 2);
    }
}

#[test]
fn what_each_side_has_changed_is_kept_field_by_field() {
    let (base, id) = vault();
    for (first, second) in [(5, 6), (6, 5), (5, 5)] {
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        set(&mut ours, id, first, fields::PASSWORD, "ours");
        set(&mut theirs, id, second, fields::NOTES, "theirs");

        let merged = without_a_word(&ours, &theirs, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
        assert_eq!(value(&merged, id, fields::NOTES), "theirs");
        // Each version as it was is among the earlier ones.
        let entry = merged.entry(id).expect("it");
        let earlier: Vec<_> = history::newest_first(&entry)
            .map(|it| (it.get(fields::PASSWORD), it.get(fields::NOTES)))
            .collect();
        assert!(earlier.contains(&(Some("ours"), None)));
        assert!(earlier.contains(&(Some("first"), Some("theirs"))));
        assert!(entry.times.last_modification > Some(at(first.max(second))));
        // Neither of the two is asked about it again.
        for before in [&ours, &theirs] {
            without_a_word(&merged, before, id);
        }
    }
}

#[test]
fn two_passwords_are_asked_about_although_the_times_are_known() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    set(&mut theirs, id, 7, fields::NOTES, "a note");

    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password]);
    assert_eq!(question.kind(), Kind::Secret);
    assert_eq!(question.later(), Some(Side::Remote));
    assert_eq!(question.place, None);
    let why = question.content.expect("a reason");
    assert_eq!(why.reason, Reason::BothChanged);
    assert_eq!(why.times.here, Some(at(5)));
    assert_eq!(why.times.there, Some(at(7)));
    assert_eq!(text(&question.differences[0].values.here), "ours");
    assert_eq!(text(&question.differences[0].values.there), "theirs");
    assert_eq!(
        question.other_stays,
        Both {
            here: true,
            there: true
        }
    );
    // The note is only theirs. It is there with either answer.
    let settled = |what: &What| {
        let settled = question.settled.iter().find(|(it, _)| it == what);
        settled.map(|(_, shown)| text(shown).to_string())
    };
    assert_eq!(settled(&What::Notes).as_deref(), Some("a note"));
    assert_eq!(settled(&What::User).as_deref(), Some("me"));
    for (side, stays, goes) in [
        (Side::Local, "ours", "theirs"),
        (Side::Remote, "theirs", "ours"),
    ] {
        let merged = answered(&ours, &theirs, &Known::default(), side);
        assert_eq!(value(&merged, id, fields::PASSWORD), stays);
        assert_eq!(value(&merged, id, fields::NOTES), "a note");
        assert!(passwords_before(&merged, id).contains(&goes.to_string()));
        for before in [&ours, &theirs] {
            without_a_word(&merged, before, id);
        }
    }
}

/// The two belong together: an answer picks one way to sign in.
#[test]
fn a_user_name_goes_with_its_password() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    set(&mut theirs, id, 7, fields::USERNAME, "somebody else");

    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password, What::User]);
    let merged = answered(&ours, &theirs, &Known::default(), Side::Local);
    assert_eq!(value(&merged, id, fields::USERNAME), "me");
    let merged = answered(&ours, &theirs, &Known::default(), Side::Remote);
    assert_eq!(value(&merged, id, fields::USERNAME), "somebody else");
}

/// Somebody has tried another password and taken the first one again. The
/// other Mac has replaced it in the meantime.
#[test]
fn a_secret_that_went_away_and_came_back_was_changed() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    set(&mut ours, id, 6, fields::PASSWORD, "first");
    set(&mut theirs, id, 7, fields::PASSWORD, "third");
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password]);

    // Both have it back: nothing to ask.
    set(&mut theirs, id, 8, fields::PASSWORD, "first");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "first");
    let before = passwords_before(&merged, id);
    assert!(before.contains(&"second".into()) && before.contains(&"third".into()));
}

#[test]
fn every_hidden_field_and_the_one_time_key_are_secrets() {
    for (field, what, is_hidden) in [
        ("PIN", What::Own("PIN".into()), true),
        (fields::OTP, What::OneTimeKey, false),
        ("TimeOtp-Secret-Base32", What::OneTimeKey, false),
        ("KPEX_PASSKEY_PRIVATE_KEY_PEM", What::Passkey, false),
    ] {
        let (base, id) = vault();
        let with = |minute, text: &str| {
            let mut db = base.clone();
            change(&mut db, id, minute, |entry| {
                let value = if is_hidden {
                    Value::protected(text)
                } else {
                    Value::unprotected(text)
                };
                entry.fields.insert(field.into(), value);
            });
            db
        };
        let question = asked(&with(5, "one"), &with(6, "two"), &Known::default());
        assert_eq!(whats(&question), [what], "{field}");
        assert_eq!(question.kind(), Kind::Secret, "{field}");
    }
    // A field anybody can see goes by the time, as before.
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, "Room", "one");
    set(&mut theirs, id, 6, "Room", "two");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, "Room"), "two");
}

/// The secret of one and the settings of the other make wrong codes.
#[test]
fn a_one_time_key_is_never_put_together_from_two() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, "TOTP Seed", "ONE");
    set(&mut theirs, id, 6, "TOTP Settings", "60;8");
    let merged = answered(&ours, &theirs, &Known::default(), Side::Local);
    assert_eq!(value(&merged, id, "TOTP Seed"), "ONE");
    assert_eq!(value(&merged, id, "TOTP Settings"), "");
}

/// One side takes a hidden field out, the other one changes it. With either
/// answer it is hidden or gone.
#[test]
fn a_hidden_field_never_comes_back_without_its_cover() {
    let (mut base, id) = vault();
    change(&mut base, id, 1, |entry| entry.set_protected("PIN", "1234"));
    let (mut ours, mut theirs) = (base.clone(), base);
    change(&mut ours, id, 5, |entry| {
        entry.fields.remove("PIN");
    });
    change(&mut theirs, id, 6, |entry| {
        entry.set_protected("PIN", "5678")
    });

    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Own("PIN".into())]);
    let merged = answered(&ours, &theirs, &Known::default(), Side::Remote);
    let entry = merged.entry(id).expect("it");
    assert!(entry.fields["PIN"].is_protected());
    let merged = answered(&ours, &theirs, &Known::default(), Side::Local);
    assert!(!merged.entry(id).expect("it").fields.contains_key("PIN"));
}

/// The versions say which value of a hidden field is the later one, and nothing
/// says that of its cover. A question would show the two values, and no answer
/// would change which one comes.
#[test]
fn nobody_is_asked_about_the_cover_of_a_value_that_is_settled() {
    use super::common::Story;
    use super::parts::{Part, parts, weigh};
    let (mut ours, id) = vault();
    let mut theirs = ours.clone();
    change(&mut ours, id, 5, |entry| {
        entry.set_unprotected("PIN", "1234")
    });
    change(&mut theirs, id, 6, |entry| {
        entry.set_protected("PIN", "5678")
    });
    let entries = [&ours, &theirs].map(|db| db.entry(id).expect("it"));
    let mut contents = Contents::default();
    let [here, there] = [&entries[0], &entries[1]].map(|entry| parts(entry, &mut contents));
    let [value, cover] = [Part::Field("PIN"), Part::Hidden("PIN")];
    for (settled, asked) in [(true, vec![]), (false, vec![value, cover])] {
        let weighed = weigh([&here, &there], (None, None), &|_| true, |part, _| {
            let ahead = (settled && part == value).then_some(Side::Remote);
            ahead.map(|side| Story {
                ahead: Some(side),
                had: None,
            })
        });
        assert_eq!(weighed.asked.iter().copied().collect::<Vec<_>>(), asked);
        let from = weighed.mix.picks.get(&cover).copied();
        assert_eq!(from, settled.then_some(Side::Remote));
    }
}

/// Without earlier versions only the time of the last exchange says that
/// both sides have changed something.
#[test]
fn without_a_common_version_two_new_passwords_are_asked_about() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(0);
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    let known = |minute| Known {
        together: Some(at(minute)),
        ..Known::default()
    };

    let question = asked(&ours, &theirs, &known(2));
    let why = question.content.expect("a reason");
    assert_eq!(why.reason, Reason::BothChanged);
    // It says so too: without earlier versions the other one is gone.
    assert_eq!(question.other_stays, Both::default());

    // Only one of them is newer than that.
    let report = compare(&ours, &theirs, &known(6));
    assert_eq!(report.questions(), []);
    let merged = apply(&ours, &theirs, &Answers::default(), &report).expect("the merge");
    assert_eq!(value(&merged, id, fields::PASSWORD), "theirs");
    // Nobody knows.
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password]);
    // And no question about what is no secret.
    set(&mut ours, id, 7, fields::PASSWORD, "theirs");
    set(&mut ours, id, 7, fields::NOTES, "a note");
    assert_eq!(compare(&ours, &theirs, &known(2)).questions(), []);
}

/// A vault that was synced before the time of the last exchange was kept, or a
/// file that was there already. What the versions tell is not asked about, and
/// everything else once.
#[test]
fn the_first_exchange_asks_only_what_the_versions_do_not_tell() {
    let (base, id) = vault();
    let mut changed = base.clone();
    set(&mut changed, id, 5, fields::PASSWORD, "changed");
    let merged = without_a_word(&base, &changed, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "changed");

    let (mut base, id) = vault();
    base.meta.history_max_items = Some(0);
    let mut changed = base.clone();
    set(&mut changed, id, 5, fields::PASSWORD, "changed");
    let nothing = Known::default();
    for side in [Side::Local, Side::Remote] {
        let question = asked(&base, &changed, &nothing);
        assert_eq!(whats(&question), [What::Password]);
        let merged = answered(&base, &changed, &nothing, side);
        // The time can be gone the next time as well.
        for before in [&base, &changed] {
            let again = without_a_word(&merged, before, id);
            let password = value(&again, id, fields::PASSWORD);
            assert_eq!(password, value(&merged, id, fields::PASSWORD));
        }
        // And what somebody changes afterwards is no question either.
        let mut later = merged.clone();
        set(&mut later, id, 60, fields::PASSWORD, "later");
        let again = without_a_word(&merged, &later, id);
        assert_eq!(value(&again, id, fields::PASSWORD), "later");
    }
}

#[test]
fn the_common_version_is_found_in_histories_of_any_kind() {
    let (base, id) = vault();
    let reversed = |db: &mut Database| {
        // As this app wrote it up to 0.9.5: the newest one in front.
        let mut entry = db.entry_mut(id).expect("the entry");
        let list = entry.history.take().expect("a history");
        let mut upside_down = keepass::db::History::default();
        for version in list.get_entries().iter() {
            upside_down.add_entry(version.clone());
        }
        entry.history = Some(upside_down);
    };
    let trimmed = |db: &mut Database| {
        db.meta.history_max_items = Some(1);
        history::enforce_limits(db);
        // The setting itself is the same on both sides.
        db.meta.history_max_items = Some(10);
    };
    let untouched = |_: &mut Database| {};
    type Way<'a> = (&'a str, &'a dyn Fn(&mut Database));
    let ways: [Way<'_>; 3] = [
        ("reversed", &reversed),
        ("trimmed", &trimmed),
        ("as it is", &untouched),
    ];
    for (name, way) in ways {
        let mut both_had = base.clone();
        for minute in 1..4 {
            let password = format!("version {minute}");
            set(&mut both_had, id, minute, fields::PASSWORD, &password);
        }
        let (mut ours, mut theirs) = (both_had.clone(), both_had);
        set(&mut ours, id, 60, fields::NOTES, "a note");
        set(&mut theirs, id, 50, fields::PASSWORD, "theirs");
        way(&mut ours);
        let merged = without_a_word(&ours, &theirs, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "theirs", "{name}");
        assert_eq!(value(&merged, id, fields::NOTES), "a note", "{name}");
    }
}

/// Going back to what an entry held before is a change, although the other
/// side knows that content too.
#[test]
fn an_older_password_somebody_went_back_to_is_the_newer_one() {
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::PASSWORD, "second");
    let (mut ours, theirs) = (base.clone(), base);
    set(&mut ours, id, 6, fields::PASSWORD, "first");
    // Whatever the clock of that Mac says.
    for minute in [6, 4] {
        let entry = &mut ours.entry_mut(id).expect("it");
        entry.times.last_modification = Some(at(minute));
        let merged = without_a_word(&ours, &theirs, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "first", "{minute}");
    }
}

/// Two people are asked the same and answer it differently. Neither answer
/// goes without a word, also when one of them had less to decide.
#[test]
fn two_answers_to_one_question_are_asked_about() {
    let (base, id) = vault();
    for has_a_note in [false, true] {
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        set(&mut ours, id, 5, fields::PASSWORD, "ours");
        set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
        if has_a_note {
            set(&mut ours, id, 7, fields::NOTES, "a note");
        }
        let here = answered(&ours, &theirs, &Known::default(), Side::Local);
        let there = answered(&ours, &theirs, &Known::default(), Side::Remote);
        for (one, two) in [(&here, &there), (&there, &here)] {
            let question = asked(one, two, &Known::default());
            assert_eq!(whats(&question), [What::Password], "{has_a_note}");
        }
        // Somebody who has not heard of the answer yet changes the password it
        // was given for. That one is newer.
        set(&mut theirs, id, 90, fields::PASSWORD, "newer");
        let merged = without_a_word(&there, &theirs, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "newer");
    }
}

/// The refused version and the version of the answer hold the same password
/// here, and the refused one claims the later time. The answer keeps its own.
#[test]
fn an_answer_keeps_its_time_against_the_same_content() {
    let (mut base, id) = vault();
    set(&mut base, id, 60 * 24, fields::PASSWORD, "second");
    let mut theirs = base.clone();
    set(&mut theirs, id, 7, fields::PASSWORD, "third");
    set(&mut theirs, id, 8, fields::PASSWORD, "second");
    for (one, two) in [(&theirs, &base), (&base, &theirs)] {
        let merged = without_a_word(one, two, id);
        let entry = merged.entry(id).expect("the entry");
        assert_eq!(entry.times.last_modification, Some(at(8)));
    }
}

/// The password somebody went back to stands in an earlier version on both
/// sides. That is not the version of today with a new time.
#[test]
fn going_back_is_not_an_answer() {
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::NOTES, "a note");
    let (mut ours, mut theirs) = (base.clone(), base);
    let elsewhere = ours.root().id();
    // It holds the same once more, behind the common version.
    relocate(&mut ours, id, 6, elsewhere);
    set(&mut ours, id, 9, fields::PASSWORD, "ours");
    set(&mut theirs, id, 7, fields::PASSWORD, "tried");
    set(&mut theirs, id, 8, fields::PASSWORD, "first");
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password]);
}

/// Both have thrown it away, each at another time. One empties the trash, the
/// other one has taken it out.
#[test]
fn an_entry_both_have_thrown_away_is_asked_about_when_one_took_it_back() {
    let (base, id) = vault();
    let bin = trash(&base);
    let work = folder(&base, "Work");
    let (mut ours, mut theirs) = (base.clone(), base);
    relocate(&mut ours, id, 6, bin);
    relocate(&mut theirs, id, 5, bin);
    relocate(&mut ours, id, 7, work);
    // As this app takes it out of the trash.
    ours.entry_mut(id).expect("it").previous_parent_group = None;
    delete_for_good(&mut theirs, id, 8);
    let question = asked(&ours, &theirs, &Known::default());
    assert!(question.deleted.is_some());
}

/// What was settled without a person is no answer either, also when it was moved
/// afterwards. Somebody has replaced that password since.
#[test]
fn what_was_settled_and_then_moved_is_not_an_answer() {
    let (mut base, id) = vault();
    let work = folder(&base, "Work");
    let root = base.root().id();
    set(&mut base, id, 5, fields::PASSWORD, "second");
    let (mut ours, mut moved) = (base.clone(), base);
    set(&mut ours, id, 8, fields::PASSWORD, "third");
    set(&mut ours, id, 10, fields::NOTES, "a note");
    relocate(&mut moved, id, 11, root);
    let mut theirs = without_a_word(&ours, &moved, id);
    set(&mut ours, id, 13, fields::PASSWORD, "second");
    relocate(&mut theirs, id, 14, work);
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "second");
}

/// The later move counts, on whichever side it is known. Otherwise a third
/// device that has the folder somewhere else never agrees with both.
#[test]
fn a_folder_that_stands_in_one_place_has_one_time() {
    let (base, _) = vault();
    let work = folder(&base, "Work");
    let [ours, theirs] = [5, 9].map(|minute| {
        let mut db = base.clone();
        let mut folder = db.group_mut(work).expect("the folder");
        folder.times.location_changed = Some(at(minute));
        db
    });
    for (one, two, is_sent) in [(&ours, &theirs, false), (&theirs, &ours, true)] {
        let report = diff(one, two);
        assert_eq!(report.has_local_contribution(), is_sent);
        let merged = apply(one, two, &Answers::default(), &report).expect("the merge");
        let folder = merged.group(work).expect("the folder");
        assert_eq!(folder.times.location_changed, Some(at(9)));
    }
    let mut ahead = theirs;
    let mut folder = ahead.group_mut(work).expect("the folder");
    folder.times.location_changed = Some(at(60 * 24 * 4));
    let report = diff(&ours, &ahead);
    let merged = apply(&ours, &ahead, &Answers::default(), &report).expect("the merge");
    let folder = merged.group(work).expect("the folder");
    assert_eq!(folder.times.location_changed, Some(at(5)));
}

/// The same for an earlier version of an entry.
#[test]
fn an_earlier_version_has_one_time_of_its_move() {
    let (base, id) = vault();
    let [ours, theirs] = [0, 3].map(|minute| {
        let mut db = base.clone();
        db.entry_mut(id).expect("it").times.location_changed = Some(at(minute));
        set(&mut db, id, 8, fields::PASSWORD, "second");
        db.entry_mut(id).expect("it").times.location_changed = Some(at(3));
        db
    });
    let merged = without_a_word(&ours, &theirs, id);
    let entry = merged.entry(id).expect("the entry");
    let earlier = history::oldest_first(&entry);
    let moved: Vec<_> = earlier
        .iter()
        .map(|one| one.times.location_changed)
        .collect();
    assert_eq!(moved, [Some(at(3))]);
}

/// Two changes that go together, both dated a day ahead. The result is later
/// than both of them, and not as old as the last time that is believed.
#[test]
fn two_changes_nobody_believes_make_a_later_one() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    let ahead = 60 * 24 * 4;
    set(&mut ours, id, ahead, fields::PASSWORD, "second");
    set(&mut theirs, id, ahead + 1, fields::NOTES, "a note");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "second");
    assert_eq!(value(&merged, id, fields::NOTES), "a note");
    let entry = merged.entry(id).expect("the entry");
    let after = at(ahead + 1) + TimeDelta::seconds(1);
    assert_eq!(entry.times.last_modification, Some(after));
}

/// The deletion knew this very version. Its time is a day ahead all the same.
#[test]
fn a_deletion_counts_against_the_time_of_a_fast_clock() {
    let (mut base, id) = vault();
    set(&mut base, id, 60 * 24 * 4, fields::PASSWORD, "second");
    let ours = base.clone();
    delete_for_good(&mut base, id, 60);
    assert!(without_a_word(&ours, &base, id).entry(id).is_none());
}

/// Somebody has entered a password after the deletion and taken it back. The
/// entry holds what it held, and it is in use.
#[test]
fn what_was_entered_and_taken_back_is_not_deleted_without_a_word() {
    let (mut base, id) = vault();
    let mut ours = base.clone();
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    set(&mut ours, id, 6, fields::PASSWORD, "first");
    delete_for_good(&mut base, id, 7);
    let question = asked(&ours, &base, &Known::default());
    assert!(question.deleted.is_some());
}

/// The clock of the other Mac is a day ahead. Its list has the first version
/// behind the second one, because of its time. This side went back to the first
/// password and not to that version. If that Mac has put the two together, its
/// list contradicts the one here, and somebody is asked about the password.
#[test]
fn an_old_version_with_a_time_far_ahead_is_not_an_answer() {
    let ahead = 60 * 24 * 4;
    // The other Mac brings both together by its own clock, or by the right one.
    let clocks = [None, Some(at(ahead + 3))];
    let cases = clocks
        .into_iter()
        .flat_map(|clock| [(false, clock), (true, clock)]);
    for (is_moved, clock) in cases {
        let (mut base, id) = vault();
        base.entry_mut(id).expect("it").times.last_modification = Some(at(ahead));
        let (mut ours, mut theirs) = (base.clone(), base);
        set(&mut ours, id, 10, fields::PASSWORD, "second");
        if is_moved {
            let root = theirs.root().id();
            relocate(&mut theirs, id, ahead + 1, root);
        }
        set(&mut theirs, id, ahead + 2, fields::NOTES, "a note");
        CLOCK.set(clock);
        let theirs = without_a_word(&theirs, &ours, id);
        CLOCK.set(None);
        set(&mut ours, id, 20, fields::PASSWORD, "first");
        let questions = diff(&ours, &theirs);
        let is_sorted_by_it = usize::from(clock.is_some());
        assert_eq!(questions.questions().len(), is_sorted_by_it, "{is_moved}");
        for question in questions.questions() {
            assert_eq!(whats(question), [What::Password], "{is_moved}");
        }
        let merged = answered(&ours, &theirs, &NOBODY_KNOWS(), Side::Local);
        assert_eq!(value(&merged, id, fields::PASSWORD), "first", "{is_moved}");
        assert_eq!(value(&merged, id, fields::NOTES), "a note", "{is_moved}");
    }
}

/// Somebody keeps a folder, and somebody else throws it away afterwards. The
/// deletion from before is still in a third copy. It does not count any more.
#[test]
fn a_folder_that_was_kept_stays_in_the_trash() {
    for is_marked in [true, false] {
        a_folder_was_kept(is_marked);
    }
}

fn a_folder_was_kept(is_marked: bool) {
    let (mut base, id) = vault();
    let (bin, work) = (trash(&base), folder(&base, "Work"));
    // With nothing in it, so that nothing else holds it.
    let root = base.root().id();
    base.entry_mut(id).expect("it").move_to(root).expect("it");
    let mut gone = base.clone();
    let record = deleted::Record::of_folder(&gone.group(work).expect("it"), at(8));
    gone.group_mut(work).expect("it").remove();
    gone.deleted_objects.insert(work.uuid(), Some(at(8)));
    if is_marked {
        deleted::note(&mut gone, [(work.uuid(), record)]);
    }
    let known = Known {
        open: [(Thing::Folder(work.uuid()), DELETION)].into(),
        ..Known::default()
    };
    let report = compare(&base, &gone, &known);
    let mut answers = Answers::default();
    answers.give(Thing::Folder(work.uuid()), Side::Local);
    let mut kept = apply(&base, &gone, &answers, &report).expect("the merge");
    let mut folder = kept.group_mut(work).expect("the folder");
    folder.move_to(bin).expect("into the trash");
    // By a clock that is behind.
    folder.times.location_changed = Some(at(7));
    folder.times.last_modification = Some(at(7));
    for (one, two) in [(&kept, &gone), (&gone, &kept)] {
        let report = diff(one, two);
        let merged = apply(one, two, &Answers::default(), &report).expect("the merge");
        assert!(merged.group(work).is_some());
    }
}

/// It was deleted together with its folder. Before that a program that does
/// not date a move has put it somewhere else here. It can have been without
/// that time from the start.
#[test]
fn an_entry_taken_out_of_a_deleted_folder_is_asked_about() {
    for has_a_time in [true, false] {
        let (mut base, id) = vault();
        if !has_a_time {
            base.entry_mut(id).expect("it").times.location_changed = None;
        }
        let (bin, work) = (trash(&base), folder(&base, "Work"));
        base.group_mut(work).expect("it").move_to(bin).expect("it");
        let mut gone = base.clone();
        delete_for_good(&mut gone, id, 8);
        let record = deleted::Record::of_folder(&gone.group(work).expect("it"), at(8));
        gone.group_mut(work).expect("it").remove();
        gone.deleted_objects.insert(work.uuid(), Some(at(8)));
        deleted::note(&mut gone, [(work.uuid(), record)]);
        // Here the folder has not gone yet: nothing to ask.
        let mut ours = base.clone();
        let root = ours.root().id();
        ours.group_mut(work).expect("it").move_to(root).expect("it");
        let about_it = |question: &Question| question.thing == Thing::Entry(id.uuid());
        assert!(!diff(&ours, &gone).questions().iter().any(about_it));
        // Or it was kept there afterwards, for something else that is in it.
        let mut kept = gone.clone();
        kept.deleted_objects.remove(&work.uuid());
        assert!(!diff(&ours, &kept).questions().iter().any(about_it));

        let mut ours = base;
        ours.entry_mut(id).expect("it").move_to(root).expect("it");
        assert!(asked(&ours, &gone, &Known::default()).deleted.is_some());
    }
}

/// Somebody has put it into another folder, and somebody else has deleted it
/// without knowing that. The question says what is new.
#[test]
fn an_entry_moved_here_and_deleted_there_is_asked_about() {
    for is_thrown_away_first in [false, true] {
        let (base, id) = vault();
        let (mut ours, mut gone) = (base.clone(), base);
        let root = ours.root().id();
        relocate(&mut ours, id, 5, root);
        if is_thrown_away_first {
            let bin = trash(&gone);
            relocate(&mut gone, id, 6, bin);
        }
        delete_for_good(&mut gone, id, 8);
        let question = asked(&ours, &gone, &Known::default());
        let deletion = question.deleted.expect("a deletion");
        assert_eq!((deletion.is_changed, deletion.is_moved), (false, true));
        assert_eq!(deletion.changed, Some(at(5)));
        let kept = answered(&ours, &gone, &Known::default(), Side::Local);
        assert_eq!(kept.entry(id).expect("it").parent().id(), root);
        assert_eq!(diff(&kept, &gone).questions(), []);
    }
}

/// Nothing has changed since another program deleted it, so the time would
/// settle it. But the question was put before.
#[test]
fn a_question_about_a_deletion_stays_open() {
    let (ours, id) = vault();
    let mut gone = ours.clone();
    delete_elsewhere(&mut gone, id, 8);
    assert_eq!(diff(&ours, &gone).questions(), []);
    let known = Known {
        open: [(Thing::Entry(id.uuid()), DELETION)].into(),
        ..Known::default()
    };
    assert!(asked(&ours, &gone, &known).deleted.is_some());
}

/// Moved there by a clock that is far ahead, and changed after that. So the
/// time is among the earlier versions too. Nobody has known of the move here.
#[test]
fn a_move_with_a_time_far_ahead_is_asked_about() {
    let (mut base, id) = vault();
    let [one, two, three] = [(); 3].map(|()| {
        let folder = base.root_mut().add_group().id();
        let mut it = base.group_mut(folder).expect("it");
        it.times.last_modification = Some(at(0));
        it.times.location_changed = Some(at(0));
        folder
    });
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    relocate(&mut ours, id, 10, one);
    relocate(&mut theirs, id, FAR_AHEAD, two);
    set(&mut theirs, id, FAR_AHEAD + 1, fields::NOTES, "a note");
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Folder]);
    // But whoever knows of a move can say where it belongs, by any clock.
    relocate(&mut ours, id, 3, three);
    set(&mut ours, id, 4, fields::NOTES, "another note");
    let mut theirs = base;
    relocate(&mut theirs, id, 10, one);
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(merged.entry(id).expect("it").parent().id(), three);
}

/// Both know the move of the other one. The one that has gone on from there has
/// the last word, also if its clock is behind.
#[test]
fn who_has_moved_it_once_more_wins_with_a_clock_that_is_behind() {
    let (mut base, id) = vault();
    let root = base.root().id();
    let other = base.root_mut().add_group().id();
    let mut it = base.group_mut(other).expect("it");
    it.times.last_modification = Some(at(0));
    it.times.location_changed = Some(at(0));
    let mut theirs = base;
    relocate(&mut theirs, id, 5, other);
    relocate(&mut theirs, id, 8, root);
    let mut ours = theirs.clone();
    relocate(&mut ours, id, 5, other);
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(merged.entry(id).expect("it").parent().id(), other);
}

/// A move nobody believes has lost against one that can be seen. When that day
/// has come it does not come back.
#[test]
fn a_move_that_has_lost_does_not_win_when_its_day_has_come() {
    let (base, id) = vault();
    let root = base.root().id();
    let (mut ours, mut theirs) = (base.clone(), base);
    let bin = trash(&ours);
    relocate(&mut ours, id, FAR_AHEAD, bin);
    relocate(&mut theirs, id, 5, root);
    let place = |db: &Database| db.entry(id).expect("it").parent().id();
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(place(&merged), root);
    let _clock = At::minute(FAR_AHEAD + 20);
    assert_eq!(place(&without_a_word(&ours, &merged, id)), root);
}

/// Thrown away here, moved there, and nothing says which was last.
#[test]
fn what_one_side_can_see_stays_where_it_can_be_seen() {
    let (mut base, id) = vault();
    let root = base.root().id();
    base.entry_mut(id).expect("it").times.location_changed = None;
    let (mut ours, mut theirs) = (base.clone(), base);
    let bin = trash(&ours);
    relocate(&mut ours, id, 5, bin);
    relocate(&mut theirs, id, 4, root);
    theirs.entry_mut(id).expect("it").times.location_changed = None;
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(merged.entry(id).expect("it").parent().id(), root);
}

#[test]
fn a_move_with_a_time_far_ahead_does_not_give_that_time_away() {
    let (base, id) = vault();
    let root = base.root().id();
    let (mut ours, mut theirs) = (base.clone(), base);
    let ahead = 60 * 24 * 4;
    relocate(&mut ours, id, 3, root);
    relocate(&mut theirs, id, ahead, root);
    for (here, there, minute) in [(&ours, &theirs, 3), (&theirs, &ours, ahead)] {
        let merged = apply(here, there, &Answers::default(), &diff(here, there));
        let merged = merged.expect("the merge");
        let time = merged.entry(id).expect("it").times.location_changed;
        assert_eq!(time, Some(at(minute)));
    }
}

/// Both have changed it, one of them in the second of the last exchange. No
/// earlier version says so.
#[test]
fn a_change_in_the_second_of_the_last_exchange_counts() {
    let (base, id) = vault();
    let [mut ours, mut theirs] = [(8, "ours"), (9, "theirs")].map(|(minute, password)| {
        let mut db = base.clone();
        set(&mut db, id, minute, fields::PASSWORD, password);
        db.entry_mut(id).expect("it").history = None;
        db
    });
    let known = Known {
        together: Some(at(8)),
        ..Known::default()
    };
    asked(&ours, &theirs, &known);
    delete_elsewhere(&mut theirs, id, 20);
    assert!(asked(&ours, &theirs, &known).deleted.is_some());
    ours.entry_mut(id).expect("it").times.last_modification = Some(at(7));
    assert_eq!(compare(&ours, &theirs, &known).questions(), []);
}

/// A move makes a version that holds the same. It is not an answer.
#[test]
fn a_move_does_not_decide_about_a_password() {
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::PASSWORD, "second");
    let (mut ours, mut theirs) = (base.clone(), base);
    let elsewhere = ours.root().id();
    relocate(&mut ours, id, 6, elsewhere);
    set(&mut theirs, id, 7, fields::PASSWORD, "first");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "first");
}

/// Two changes made without knowing of each other, brought together by a
/// merge. The older password one of them still had was not entered again.
#[test]
fn what_a_merge_brings_along_was_not_entered_again() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    set(&mut theirs, id, 6, fields::NOTES, "a note");
    let both = without_a_word(&theirs, &ours, id);
    set(&mut ours, id, 7, fields::PASSWORD, "third");
    let merged = without_a_word(&ours, &both, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "third");
    assert_eq!(value(&merged, id, fields::NOTES), "a note");
}

/// Sets the clock of the Mac that merges, for this test alone.
struct At;

impl At {
    fn minute(minute: i64) -> Self {
        CLOCK.set(Some(at(minute)));
        Self
    }
}

impl Drop for At {
    fn drop(&mut self) {
        CLOCK.set(None);
    }
}

/// Somebody decides against a version dated ahead, and later that time is no
/// longer ahead. The Mac with the fast clock believed it all the time.
#[test]
fn a_decision_against_a_time_nobody_believes_holds() {
    let (base, id) = vault();
    let day = 24 * 60;
    for has_history in [true, false] {
        for keeps_its_time in [true, false] {
            let _clock = At::minute(10);
            let (mut ours, mut theirs) = (base.clone(), base.clone());
            set(&mut ours, id, 9, fields::PASSWORD, "ours");
            set(&mut theirs, id, 10 + day, fields::PASSWORD, "theirs");
            if !has_history {
                for db in [&mut ours, &mut theirs] {
                    db.entry_mut(id).expect("it").history = None;
                }
            }
            let mut decided = answered(&ours, &theirs, &Known::default(), Side::Local);
            assert_eq!(value(&decided, id, fields::PASSWORD), "ours");
            assert!(passwords_before(&decided, id).contains(&"theirs".into()));
            if !keeps_its_time {
                // As a merge up to 0.9.6 can leave it: without its time, and
                // in front of the versions that are older.
                let mut entry = decided.entry_mut(id).expect("it");
                let history = entry.history.take().expect("a history");
                let mut versions = history.get_entries().clone();
                for version in &mut versions {
                    if version.get(fields::PASSWORD) == Some("theirs") {
                        version.times.last_modification = Some(Times::epoch());
                    }
                }
                versions.sort_by_key(|version| version.times.last_modification);
                let mut sorted = keepass::db::History::default();
                for version in versions.into_iter().rev() {
                    sorted.add_entry(version);
                }
                entry.history = Some(sorted);
            }
            for minute in [11, 10 + day, 20 + day, 3 * day] {
                let _clock = At::minute(minute);
                let merged = without_a_word(&decided, &theirs, id);
                assert_eq!(value(&merged, id, fields::PASSWORD), "ours", "{minute}");
            }
            // The next change on that Mac is one like any other.
            let _clock = At::minute(20 + day);
            let mut changed = without_a_word(&decided, &theirs, id);
            set(&mut changed, id, 30 + day, fields::PASSWORD, "newer");
            let merged = without_a_word(&changed, &theirs, id);
            assert_eq!(value(&merged, id, fields::PASSWORD), "newer");
        }
    }
}

/// The version somebody decided against has lost its time. Somebody who takes
/// that password again later has changed it, and it is asked about if the other
/// side has a new one by then.
#[test]
fn going_back_to_a_refused_password_is_a_change() {
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::PASSWORD, "refused");
    set(&mut base, id, 6, fields::PASSWORD, "second");
    let mut entry = base.entry_mut(id).expect("it");
    let mut history = keepass::db::History::default();
    for version in entry
        .history
        .take()
        .expect("a history")
        .get_entries()
        .iter()
        .rev()
    {
        let mut version = version.clone();
        if version.get(fields::PASSWORD) == Some("refused") {
            version.times.last_modification = Some(Times::epoch());
        }
        history.add_entry(version);
    }
    entry.history = Some(history);

    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 7, fields::PASSWORD, "refused");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "refused");
    set(&mut theirs, id, 8, fields::PASSWORD, "third");
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password]);
}

/// The other side has the content too, with the time it had then. That does
/// not make it the version this side has now.
#[test]
fn content_with_another_time_is_not_the_same_version() {
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::PASSWORD, "second");
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 6, fields::PASSWORD, "first");
    set(&mut theirs, id, 7, fields::PASSWORD, "third");
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Password]);
}

/// The same for a folder. A move that was refused stays refused.
#[test]
fn a_decision_about_the_folder_holds_against_a_fast_clock() {
    let (base, id) = vault();
    let day = 24 * 60;
    let _clock = At::minute(10);
    let (mut ours, mut theirs) = (base.clone(), base);
    let [here, there] = [&mut ours, &mut theirs].map(|db| db.root().id());
    let bin = trash(&theirs);
    relocate(&mut ours, id, 9, here);
    // Not into the trash itself: there nothing is asked.
    let below = theirs.group_mut(there).expect("it").add_group().id();
    assert_ne!(below, bin);
    let mut folder = theirs.group_mut(below).expect("it");
    folder.times.last_modification = Some(at(8));
    folder.times.location_changed = Some(at(8));
    relocate(&mut theirs, id, 10 + day, below);

    let decided = answered(&ours, &theirs, &Known::default(), Side::Local);
    assert_eq!(decided.entry(id).expect("it").parent().id(), here);
    for minute in [11, 10 + day, 20 + day, 3 * day] {
        let _clock = At::minute(minute);
        let merged = without_a_word(&decided, &theirs, id);
        let folder = merged.entry(id).expect("it").parent().id();
        assert_eq!(folder, here, "{minute}");
    }
}

/// Two versions of one second, one of them in the earlier versions of both.
#[test]
fn equal_times_do_not_hide_the_common_version() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    set(&mut theirs, id, 5, fields::NOTES, "a note");
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "second");
    assert_eq!(value(&merged, id, fields::NOTES), "a note");
}

#[test]
fn a_tie_says_why_it_is_asked() {
    let (base, id) = vault();
    let day = 24 * 60;
    for (ours_at, theirs_at, reason) in [
        (Some(at(5)), Some(at(5)), Reason::SameTime),
        (None, Some(at(5)), Reason::NoTime(Which::Here)),
        (Some(at(5)), None, Reason::NoTime(Which::There)),
        (None, None, Reason::NoTime(Which::BothSides)),
        (Some(at(9 * day)), Some(at(5)), Reason::Future(Which::Here)),
        (Some(at(5)), Some(at(9 * day)), Reason::Future(Which::There)),
        (
            Some(at(9 * day)),
            Some(at(8 * day)),
            Reason::Future(Which::BothSides),
        ),
    ] {
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        set(&mut ours, id, 5, fields::NOTES, "ours");
        set(&mut theirs, id, 5, fields::NOTES, "theirs");
        ours.entry_mut(id).expect("it").times.last_modification = ours_at;
        theirs.entry_mut(id).expect("it").times.last_modification = theirs_at;
        let question = compare(&ours, &theirs, &Known::default()).questions()[0].clone();
        assert_eq!(question.content.expect("a reason").reason, reason);
        assert_eq!(question.kind(), Kind::Other);
        let merged = answered(&ours, &theirs, &Known::default(), Side::Remote);
        assert_eq!(value(&merged, id, fields::NOTES), "theirs", "{reason:?}");
    }
}

/// What a program writes by itself is no change of anybody's.
#[test]
fn a_protected_attachment_is_the_same_attachment() {
    let (mut base, id) = vault();
    let mut entry = base.entry_mut(id).expect("the entry");
    entry.add_attachment("key.pem", Value::unprotected(vec![1, 2, 3]));
    for theirs_at in [Some(at(0)), None, Some(at(3))] {
        let mut theirs = base.clone();
        let mut entry = theirs.entry_mut(id).expect("the entry");
        entry.remove_attachment_by_name("key.pem");
        entry.add_attachment("key.pem", Value::protected(vec![1, 2, 3]));
        entry.set_unprotected(fields::TITLE, "Bank");
        entry.times.last_modification = theirs_at;
        let merged = without_a_word(&base, &theirs, id);
        let entry = merged.entry(id).expect("the entry");
        let attachment = entry.attachment_by_name("key.pem").expect("it");
        assert!(attachment.data.is_protected(), "{theirs_at:?}");
        assert_eq!(entry.attachments().count(), 1);
    }
}

#[test]
fn only_the_folder_is_asked_about_when_only_the_folder_is_tied() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    for (db, name) in [(&mut ours, "Here"), (&mut theirs, "There")] {
        let to = db.root_mut().add_group().id();
        let mut folder = db.group_mut(to).expect("it");
        folder.name = name.into();
        folder.times.last_modification = Some(at(4));
        relocate(db, id, 5, to);
    }
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");

    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Folder]);
    assert_eq!(question.content, None);
    let why = question.place.expect("a reason");
    assert_eq!(why.reason, Reason::SameTime);
    assert_eq!(why.times.here, Some(at(5)));
    assert!(question.differences[0].values.here == Shown::Folder(vec!["Here".into()]));
    // The password is settled whoever keeps the folder.
    for (side, name) in [(Side::Local, "Here"), (Side::Remote, "There")] {
        let merged = answered(&ours, &theirs, &Known::default(), side);
        assert_eq!(value(&merged, id, fields::PASSWORD), "theirs");
        let folder_now = merged.entry(id).expect("it").parent().id();
        assert_eq!(folder_now, folder(&merged, name));
    }
}

/// An earlier version knows when the entry was moved last.
#[test]
fn a_move_the_other_side_knew_of_does_not_win_by_its_clock() {
    let (mut base, id) = vault();
    let home = base.root_mut().add_group().id();
    base.group_mut(home).expect("it").name = "Home".into();
    base.group_mut(home).expect("it").times.last_modification = Some(at(0));
    let work = folder(&base, "Work");
    // A clock that is ahead by a quarter of an hour has moved it.
    relocate(&mut base, id, 20, home);
    let (ours, mut theirs) = (base.clone(), base);
    relocate(&mut theirs, id, 6, work);
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(merged.entry(id).expect("it").parent().id(), work);
}

#[test]
fn a_changed_entry_is_not_deleted_without_a_word() {
    let (mut base, id) = vault();
    let bin = trash(&base);
    let mut ours = base.clone();
    set(&mut ours, id, 5, fields::PASSWORD, "new");
    // Thrown away and deleted later than that, by somebody who did not know.
    relocate(&mut base, id, 6, bin);
    delete_for_good(&mut base, id, 7);

    let question = asked(&ours, &base, &Known::default());
    assert_eq!(question.thing, Thing::Entry(id.uuid()));
    assert_eq!(question.name, "Bank");
    assert_eq!(
        question.deleted,
        Some(Deletion {
            on: Side::Remote,
            at: Some(at(7)),
            is_changed: true,
            is_moved: false,
            changed: Some(at(5)),
            to_trash: true,
            entries: 1,
        })
    );
    // The window up to 0.9 cannot ask that. It keeps the entry, and does not
    // say that somebody has decided so.
    let report = diff(&ours, &base);
    assert!(!report.needs_a_decision());
    let merged = apply_picks(&ours, &base, &Resolutions::default(), &report);
    let merged = merged.expect("the merge");
    assert_eq!(value(&merged, id, fields::PASSWORD), "new");
    let entry = merged.entry(id).expect("the entry");
    assert_eq!(entry.custom_data.keys().count(), 0);

    for (here, there, keep, delete) in [
        (&ours, &base, Side::Local, Side::Remote),
        (&base, &ours, Side::Remote, Side::Local),
    ] {
        let kept = answered(here, there, &Known::default(), keep);
        assert_eq!(value(&kept, id, fields::PASSWORD), "new");
        assert_eq!(kept.entry(id).expect("it").parent().name, "Work");
        // A third Mac that has the deletion too is not asked again, and
        // neither is one that still has the entry.
        for before in [&ours, &base] {
            assert_eq!(diff(before, &kept).questions(), []);
            let merged = without_a_word(before, &kept, id);
            assert_eq!(value(&merged, id, fields::PASSWORD), "new");
        }

        let gone = answered(here, there, &Known::default(), delete);
        let entry = gone.entry(id).expect("in the trash");
        assert_eq!(entry.parent().id(), trash(&gone));
        assert_eq!(value(&gone, id, fields::PASSWORD), "new");
        for before in [&ours, &base] {
            let merged = without_a_word(before, &gone, id);
            assert_eq!(merged.entry(id).expect("it").parent().id(), trash(&merged));
        }
    }

    // A vault whose trash is off has no other way than for good.
    for db in [&mut ours, &mut base] {
        db.meta.recyclebin_enabled = Some(false);
    }
    let question = asked(&ours, &base, &Known::default());
    assert!(!question.deleted.expect("a deletion").to_trash);
    let gone = answered(&ours, &base, &Known::default(), Side::Remote);
    assert!(gone.entry(id).is_none());
    assert_eq!(diff(&gone, &ours).questions(), []);
}

#[test]
fn an_entry_nobody_has_changed_is_deleted_without_a_question() {
    let (mut base, id) = vault();
    let ours = base.clone();
    let bin = trash(&base);
    relocate(&mut base, id, 6, bin);
    let in_the_trash = base.clone();
    delete_for_good(&mut base, id, 7);
    for before in [&ours, &in_the_trash] {
        assert_eq!(diff(before, &base).questions(), []);
        let merged = without_a_word(before, &base, id);
        assert!(merged.entry(id).is_none());
    }
    // Changed, and then thrown away here as well.
    let mut thrown = ours;
    set(&mut thrown, id, 8, fields::PASSWORD, "new");
    relocate(&mut thrown, id, 9, bin);
    assert_eq!(diff(&thrown, &base).questions(), []);
}

/// The second Mac takes it out of the trash, and a minute later the first one
/// empties its own.
#[test]
fn an_entry_taken_out_of_the_trash_is_asked_about() {
    let (mut base, id) = vault();
    let bin = trash(&base);
    let work = folder(&base, "Work");
    relocate(&mut base, id, 5, bin);
    let mut ours = base.clone();
    relocate(&mut ours, id, 6, work);
    delete_for_good(&mut base, id, 7);
    let question = asked(&ours, &base, &Known::default());
    assert!(question.deleted.is_some());
    let kept = answered(&ours, &base, &Known::default(), Side::Local);
    assert_eq!(kept.entry(id).expect("it").parent().id(), work);
}

#[test]
fn a_folder_taken_out_of_the_trash_is_one_question() {
    let (mut base, id) = vault();
    let (bin, work, root) = (trash(&base), folder(&base, "Work"), base.root().id());
    let mut folder = base.group_mut(work).expect("it");
    folder.move_to(bin).expect("the trash");
    folder.times.location_changed = Some(at(5));
    let mut ours = base.clone();
    let mut folder = ours.group_mut(work).expect("it");
    folder.move_to(root).expect("out of the trash");
    folder.times.location_changed = Some(at(6));

    // Emptied by somebody who did not know that.
    let record = deleted::Record::of_folder(&base.group(work).expect("it"), at(8));
    delete_for_good(&mut base, id, 7);
    base.group_mut(work).expect("it").remove();
    base.deleted_objects.insert(work.uuid(), Some(at(8)));
    deleted::note(&mut base, [(work.uuid(), record)]);

    let question = asked(&ours, &base, &Known::default());
    assert_eq!(question.thing, Thing::Folder(work.uuid()));
    assert_eq!(question.name, "Work");
    assert_eq!(question.deleted.expect("a deletion").entries, 1);
    let kept = answered(&ours, &base, &Known::default(), Side::Local);
    assert_eq!(kept.entry(id).expect("it").parent().id(), work);
    // Other programs go by these times.
    assert!(kept.entry(id).expect("it").times.last_modification > Some(at(7)));
    assert!(kept.group(work).expect("it").times.last_modification > Some(at(8)));
    assert_eq!(
        kept.group(work).expect("it").parent().expect("it").id(),
        root
    );
    for before in [&ours, &base] {
        assert_eq!(diff(before, &kept).questions(), []);
        assert!(without_a_word(before, &kept, id).entry(id).is_some());
    }
    let gone = answered(&ours, &base, &Known::default(), Side::Remote);
    assert_eq!(
        gone.group(work).expect("it").parent().expect("it").id(),
        bin
    );
    assert!(gone.entry(id).is_some());
}

/// KeePassXC and FerrisPass up to 0.9 leave a time and nothing else.
#[test]
fn a_deletion_that_says_nothing_goes_by_the_last_exchange() {
    let (mut base, id) = vault();
    let mut ours = base.clone();
    set(&mut ours, id, 5, fields::PASSWORD, "new");
    delete_elsewhere(&mut base, id, 7);
    let known = |minute| Known {
        together: Some(at(minute)),
        ..Known::default()
    };
    assert!(asked(&ours, &base, &known(2)).deleted.is_some());
    assert_eq!(compare(&ours, &base, &known(6)).questions(), []);
    assert_eq!(diff(&ours, &base).questions(), []);
    // Changed after it was deleted: no need to know anything else. The two can
    // have been the same since, and then the file of the program that has
    // deleted it has replaced one of them.
    set(&mut ours, id, 9, fields::PASSWORD, "newer");
    for known in [Known::default(), known(10)] {
        assert!(asked(&ours, &base, &known).deleted.is_some());
    }
}

/// Only the latest ones stay. One that comes back through a copy an older
/// version has written says what was true, and nothing else.
#[test]
fn markers_stay_few_and_an_old_one_that_comes_back_does_no_harm() {
    let (mut base, id) = vault();
    let before = base.clone();
    let bin = trash(&base);
    relocate(&mut base, id, 5, bin);
    delete_for_good(&mut base, id, 6);
    let old = base.clone();
    let markers = |db: &Database| {
        let keys = db.meta.custom_data.keys();
        keys.filter(|key| key.starts_with("FerrisPass.Deleted."))
            .count()
    };
    let mut root = base.root_mut();
    let ids: Vec<EntryId> = (0..250)
        .map(|_| {
            let mut entry = root.add_entry();
            entry.times.last_modification = Some(at(7));
            entry.id()
        })
        .collect();
    for (minute, id) in (10..).zip(ids) {
        delete_for_good(&mut base, id, minute);
    }
    assert_eq!(markers(&base), 200);
    let is_named = |db: &Database| {
        let key = format!("FerrisPass.Deleted.{}.", id.uuid());
        db.meta.custom_data.keys().any(|it| it.starts_with(&key))
    };
    assert!(!is_named(&base));

    // As 0.9.5 does it: every key either copy has.
    let mut merged = base.clone();
    carry_markers(&mut merged, &base, &old);
    assert!(is_named(&merged));
    assert!(merged.entry(id).is_none());
    for copy in [&before, &old] {
        assert_eq!(diff(&merged, copy).questions(), []);
        assert!(without_a_word(&merged, copy, id).entry(id).is_none());
    }
    // Two that come from both sides are few again after a merge.
    assert!(markers(&without_a_word(&merged, &base, id)) <= 200);
}

/// The one time says which deletion the marker is about. A second one is a
/// deletion like any other.
#[test]
fn keeping_an_entry_once_does_not_keep_it_for_ever() {
    let (mut base, id) = vault();
    let mut ours = base.clone();
    set(&mut ours, id, 5, fields::PASSWORD, "new");
    delete_for_good(&mut base, id, 7);
    let mut kept = answered(&ours, &base, &Known::default(), Side::Local);
    let third = kept.clone();
    let bin = trash(&kept);
    relocate(&mut kept, id, 20, bin);
    delete_for_good(&mut kept, id, 21);
    assert_eq!(diff(&third, &kept).questions(), []);
    assert!(without_a_word(&third, &kept, id).entry(id).is_none());
}

#[test]
fn in_the_trash_nothing_is_asked() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    let bin = trash(&ours);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 5, fields::PASSWORD, "theirs");
    relocate(&mut theirs, id, 6, bin);
    // One time for both, which the library would refuse to merge.
    ours.entry_mut(id).expect("it").times.last_modification = Some(at(6));
    let merged = without_a_word(&ours, &theirs, id);
    let mut every = passwords_before(&merged, id);
    every.push(value(&merged, id, fields::PASSWORD));
    assert!(every.contains(&"ours".into()) && every.contains(&"theirs".into()));
}

/// Until both sides hold the same, or one of them knows the other.
#[test]
fn an_open_question_stays_one() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::NOTES, "ours");
    set(&mut theirs, id, 5, fields::NOTES, "theirs");
    let first = asked(&ours, &theirs, &Known::default());
    let open = Known {
        open: [(Thing::Entry(id.uuid()), CONTENT)].into(),
        ..Known::default()
    };
    set(&mut ours, id, 8, fields::NOTES, "ours once more");
    assert_eq!(diff(&ours, &theirs).questions(), []);
    let now = asked(&ours, &theirs, &open);
    assert_eq!(now.content.expect("a reason").reason, Reason::StillOpen);
    assert_eq!(
        now.changed_since(&first),
        Both {
            here: true,
            there: false
        }
    );
    // Somebody has answered it on the other Mac.
    let settled = answered(&ours, &theirs, &open, Side::Remote);
    assert_eq!(compare(&ours, &settled, &open).questions(), []);
}

/// Each on a clock of its own, and each with an answer of its own.
#[test]
fn every_setting_has_its_own_answer() {
    let (mut ours, _) = vault();
    let mut theirs = ours.clone();
    for (db, name) in [(&mut ours, "ours"), (&mut theirs, "theirs")] {
        db.meta.database_name = Some(name.into());
        db.meta.database_description = Some(name.into());
        db.meta.maintenance_history_days = Some(name.len());
        db.meta.history_max_items = Some(name.len() as isize);
    }
    let report = diff(&ours, &theirs);
    let settings = [
        question::Setting::Name,
        question::Setting::Description,
        question::Setting::Rest,
    ];
    let things: Vec<Thing> = report
        .questions()
        .iter()
        .map(|it| it.thing.clone())
        .collect();
    assert_eq!(things, settings.clone().map(Thing::Setting));
    assert_eq!(
        whats(&report.questions()[2]),
        [What::EarlierVersions, What::EarlierVersionsDays]
    );
    let why = report.questions()[0].content.expect("a reason");
    assert_eq!(
        (why.reason, why.times.here),
        (Reason::SameTime, Some(at(0)))
    );

    let mut answers = Answers::default();
    answers.give(things[0].clone(), Side::Remote);
    answers.give(things[2].clone(), Side::Local);
    assert_eq!(answers.missing(&report), [things[1].clone()]);
    assert!(apply(&ours, &theirs, &answers, &report).is_err());
    answers.give(things[1].clone(), Side::Local);
    let merged = apply(&ours, &theirs, &answers, &report).expect("the merge");
    assert_eq!(merged.meta.database_name.as_deref(), Some("theirs"));
    assert_eq!(merged.meta.database_description.as_deref(), Some("ours"));
    assert_eq!(merged.meta.history_max_items, Some(4));
}

#[test]
fn a_folder_is_asked_about_with_its_times() {
    let (mut ours, _) = vault();
    let mut theirs = ours.clone();
    let id = folder(&ours, "Work");
    for (db, name) in [(&mut ours, "Office"), (&mut theirs, "Company")] {
        let mut folder = db.group_mut(id).expect("it");
        folder.name = name.into();
        folder.times.last_modification = Some(at(5));
    }
    // Moved on one side only, with a time that settles it.
    let root = theirs.root().id();
    let home = theirs.group_mut(root).expect("it").add_group().id();
    let mut moved = theirs.group_mut(id).expect("it");
    moved.move_to(home).expect("a folder");
    moved.times.location_changed = Some(at(6));

    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Name]);
    assert_eq!(question.place, None);
    let why = question.content.expect("a reason");
    assert_eq!(
        (why.reason, why.times.there),
        (Reason::SameTime, Some(at(5)))
    );
    let merged = answered(&ours, &theirs, &Known::default(), Side::Local);
    let folder = merged.group(id).expect("it");
    assert_eq!(folder.name, "Office");
    assert_eq!(folder.parent().expect("it").id(), home);
}

/// Nothing here may say what is in a vault, or how long it is.
#[test]
fn nothing_prints_what_a_vault_holds() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "hush-ours");
    set(
        &mut theirs,
        id,
        6,
        fields::PASSWORD,
        "hush-theirs-and-longer",
    );
    let printed = |ours: &Database, theirs: &Database| {
        let report = diff(ours, theirs);
        let question = &report.questions()[0];
        format!(
            "{question:?} {:?} {:?} {:?} {:?}",
            question.differences,
            question.differences[0].values,
            question.settled,
            (&report.plan, &report.questions)
        )
    };
    let one = printed(&ours, &theirs);
    assert!(!one.contains("hush") && !one.contains("Bank"), "{one}");
    set(&mut theirs, id, 6, fields::PASSWORD, "hush");
    assert_eq!(printed(&ours, &theirs), one, "it tells the length");
}

/// Not what somebody has called a field either, or another program its value.
#[test]
fn nothing_prints_a_name_out_of_a_vault() {
    let (base, id) = vault();
    let [ours, theirs] = [5, 6].map(|minute| {
        let mut db = base.clone();
        change(&mut db, id, minute, |entry| {
            entry.set_protected("hush-field", format!("hush-{minute}"));
        });
        let value = CustomDataValue::String(format!("hush-{minute}"));
        let item = CustomDataItem {
            value: Some(value),
            last_modification_time: Some(at(5)),
        };
        db.meta.custom_data.insert("hush-program".into(), item);
        db
    });
    let report = diff(&ours, &theirs);
    let [entry, setting] = report.questions() else {
        panic!("{} questions", report.questions().len());
    };
    let what = What::Own("hush-field".into());
    assert_eq!(whats(entry), [what]);
    let thing = question::Setting::OtherProgram("hush-program".into());
    assert_eq!(setting.thing, Thing::Setting(thing));
    let mut answers = Answers::default();
    let mut known = Known::default();
    known.keep(&report, &Answers::default());
    let mut printed = String::new();
    for one in [entry, setting] {
        answers.give(one.thing.clone(), Side::Local);
        let (thing, values, settled) = (&one.thing, &one.differences, &one.settled);
        printed += &format!(
            "{one:?} {thing:?} {values:?} {settled:?} {}",
            one.name.len()
        );
        printed += &format!(
            "{:?} {:?} {:?}",
            whats(one),
            one.kind(),
            one.loses_nothing()
        );
    }
    printed += &format!("{answers:?} {known:?} {:?}", answers.missing(&report));
    assert!(!printed.contains("hush"), "{printed}");
    assert!(printed.contains("Own") && printed.contains("OtherProgram"));
}

/// The command every vault runs. It leaves the marker the next merge needs.
#[test]
fn deleting_for_good_says_what_was_known() {
    let mut document = VaultDocument::new(
        Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = document.database().root().id().to_string();
    let folder = document.create_group(&root, "Work").expect("a folder");
    let mut ids = Vec::new();
    for parent in [&root, &folder] {
        let draft = EntryDraft {
            title: "Bank".into(),
            password: "first".to_string().into(),
            ..EntryDraft::default()
        };
        ids.push(document.create_entry(parent, &draft).expect("an entry"));
    }
    let mut elsewhere = document.database().clone();
    document.delete_entry(&ids[0]).expect("into the trash");
    document.delete_entry_permanent(&ids[0]).expect("for good");
    document.delete_group(&folder).expect("into the trash");
    document.delete_group_permanent(&folder).expect("for good");
    assert_eq!(diff(&elsewhere, document.database()).questions(), []);

    let ids: Vec<EntryId> = ids
        .iter()
        .filter_map(|id| find_entry_id(&elsewhere, id))
        .collect();
    for id in &ids {
        let mut entry = elsewhere.entry_mut(*id).expect("the entry");
        history::archive(&mut entry);
        entry.set_protected(fields::PASSWORD, "second");
        // By a slow clock, so the time says that this was long before it was
        // deleted.
        let made = entry.times.last_modification.expect("a time");
        entry.times.last_modification = Some(made - TimeDelta::seconds(10));
    }
    let report = diff(&elsewhere, document.database());
    assert_eq!(report.questions().len(), 2, "{:?}", report.questions());
}
