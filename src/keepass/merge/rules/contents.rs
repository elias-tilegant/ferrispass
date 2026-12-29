//! What belongs together in one entry, and what nobody has done: a cover some
//! program has left out, a counter that has gone on, a line that reads alike.

use keepass::DatabaseKey;
use keepass::config::KdfConfig;
use keepass::db::{AutoType, AutoTypeAssociation};

use super::*;

const KEY: &str = "HmacOtp-Secret-Base32";
const COUNTER: &str = "HmacOtp-Counter";

fn attach(db: &mut Database, id: EntryId, name: &str, is_hidden: bool) {
    let mut entry = db.entry_mut(id).expect("the entry");
    entry.remove_attachment_by_name(name);
    let data = vec![1, 2, 3];
    let data = if is_hidden {
        Value::protected(data)
    } else {
        Value::unprotected(data)
    };
    entry.add_attachment(name, data);
}

fn is_covered(db: &Database, id: EntryId, name: &str) -> bool {
    let entry = db.entry(id).expect("the entry");
    let attachment = entry
        .attachment_by_name(name)
        .map(|it| it.data.is_protected());
    attachment.unwrap_or_else(|| entry.fields[name].is_protected())
}

/// Both merge, and then nobody has anything left to send.
fn comes_to_rest(ours: &Database, theirs: &Database) -> [Database; 2] {
    let merge = |here: &Database, there: &Database| {
        let report = diff(here, there);
        assert_eq!(report.questions(), []);
        let merged = apply(here, there, &Answers::default(), &report).expect("the merge");
        (merged, report.has_local_contribution())
    };
    let ours = merge(ours, theirs).0;
    let theirs = merge(theirs, &ours).0;
    for (here, there) in [(&ours, &theirs), (&theirs, &ours)] {
        assert!(!merge(here, there).1, "there is something to send");
    }
    [ours, theirs]
}

/// Whatever else has changed, and whichever side is the later one.
#[test]
fn what_is_protected_on_one_side_is_protected() {
    for (minute, is_changed) in [(0, false), (5, false), (5, true)] {
        let (mut ours, id) = vault();
        let mut theirs = ours.clone();
        for (db, covered, open) in [(&mut ours, "a", "b"), (&mut theirs, "b", "a")] {
            attach(db, id, covered, true);
            attach(db, id, open, false);
        }
        let mut entry = ours.entry_mut(id).expect("it");
        entry.set_protected(fields::NOTES, "a note");
        entry.set_unprotected(fields::PASSWORD, "first");
        let mut entry = theirs.entry_mut(id).expect("it");
        entry.set_unprotected(fields::NOTES, "a note");
        if is_changed {
            set(&mut theirs, id, minute, fields::URL, "example.org");
        }
        theirs.entry_mut(id).expect("it").times.last_modification = Some(at(minute));
        for db in comes_to_rest(&ours, &theirs) {
            for name in ["a", "b", fields::NOTES, fields::PASSWORD] {
                assert!(
                    is_covered(&db, id, name),
                    "{name} at {minute}, {is_changed}"
                );
            }
        }
    }
}

/// Some programs write no time for an entry. The library does not move one.
#[test]
fn an_entry_without_a_time_can_be_moved() {
    let (mut ours, id) = vault();
    ours.entry_mut(id).expect("it").times.last_modification = None;
    let mut theirs = ours.clone();
    let root = theirs.root().id();
    let mut entry = theirs.entry_mut(id).expect("it");
    entry.move_to(root).expect("the top");
    entry.times.location_changed = Some(at(5));
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(merged.entry(id).expect("it").parent().id(), root);
}

#[test]
fn a_counter_goes_with_its_key() {
    let (mut base, id) = vault();
    set(&mut base, id, 1, KEY, "OLD");
    set(&mut base, id, 2, COUNTER, "50");
    let with = |minute, key: Option<&str>, counter: Option<&str>| {
        let mut db = base.clone();
        change(&mut db, id, minute, |entry| {
            for (field, value) in [(KEY, key), (COUNTER, counter)] {
                match value {
                    Some(value) => entry.set_unprotected(field, value),
                    None => drop(entry.fields.remove(field)),
                }
            }
        });
        db
    };
    let used = with(6, Some("OLD"), Some("51"));
    let both = |db: &Database| [KEY, COUNTER].map(|field| value(db, id, field));

    // A code of the old key was made after there was a new one, or none.
    let replaced = with(5, Some("NEW"), Some("0"));
    assert_eq!(both(&without_a_word(&replaced, &used, id)), ["NEW", "0"]);
    let removed = with(5, None, None);
    let merged = without_a_word(&removed, &used, id);
    assert!(!merged.entry(id).expect("it").fields.contains_key(COUNTER));

    // Two new keys: each with its own counter.
    let other = with(6, Some("OTHER"), Some("7"));
    for (side, expected) in [(Side::Local, ["NEW", "0"]), (Side::Remote, ["OTHER", "7"])] {
        let merged = answered(&replaced, &other, &Known::default(), side);
        assert_eq!(both(&merged), expected);
    }

    // Codes of one key on two devices. The later one was behind.
    let more = with(5, Some("OLD"), Some("60"));
    assert_eq!(both(&without_a_word(&more, &used, id)), ["OLD", "60"]);
}

/// One side has changed a hidden field, the other one has changed it and taken
/// its cover off.
#[test]
fn the_cover_goes_with_the_answer() {
    let (mut base, id) = vault();
    change(&mut base, id, 1, |entry| entry.set_protected("PIN", "1111"));
    let (mut ours, mut theirs) = (base.clone(), base);
    change(&mut ours, id, 5, |entry| entry.set_protected("PIN", "2222"));
    set(&mut theirs, id, 6, "PIN", "3333");
    for (side, expected) in [
        (Side::Local, ("2222", true)),
        (Side::Remote, ("3333", false)),
    ] {
        let merged = answered(&ours, &theirs, &Known::default(), side);
        let is_hidden = merged.entry(id).expect("it").fields["PIN"].is_protected();
        assert_eq!((value(&merged, id, "PIN").as_str(), is_hidden), expected);
    }
}

/// What a page shows of a sequence and of a window leaves something out. Two
/// that read alike are still asked about, and the page has to say so.
#[test]
fn a_line_that_reads_alike_is_not_the_same() {
    let typing = |sequence: &str, window: &str| AutoType {
        enabled: true,
        default_sequence: Some(sequence.into()),
        data_transfer_obfuscation: None,
        associations: vec![AutoTypeAssociation {
            window: "Browser".into(),
            sequence: window.into(),
        }],
    };
    let first = "{USERNAME}{TAB}pin1{ENTER}";
    for (ours, theirs, expected) in [
        (
            (first, "one"),
            ("{USERNAME}{TAB}pin2{ENTER}", "one"),
            What::TypingSequence,
        ),
        (
            (first, "{PASSWORD}"),
            (first, "{USERNAME}"),
            What::TypingWindows,
        ),
    ] {
        let (base, id) = vault();
        let with = |(sequence, window): (&str, &str)| {
            let mut db = base.clone();
            change(&mut db, id, 5, |entry| {
                entry.autotype = Some(typing(sequence, window));
            });
            db
        };
        let question = asked(&with(ours), &with(theirs), &Known::default());
        assert_eq!(whats(&question), std::slice::from_ref(&expected));
        assert!(question.settled.iter().all(|(what, _)| *what != expected));
        let values = &question.differences[0].values;
        assert!(values.here != values.there);
        for shown in [&values.here, &values.there] {
            assert!(matches!(shown, Shown::Text(text) if text.is_hidden()));
        }
    }
    // The same for a folder.
    let (base, _) = vault();
    let with = |sequence: &str| {
        let mut db = base.clone();
        let work = folder(&db, "Work");
        let mut work = db.group_mut(work).expect("it");
        work.default_autotype_sequence = Some(sequence.into());
        work.times.last_modification = Some(at(5));
        db
    };
    let report = diff(&with(first), &with("{USERNAME}{TAB}pin2{ENTER}"));
    let [question] = report.questions() else {
        panic!("{:?}", report.questions());
    };
    assert_eq!(whats(question), [What::TypingSequence]);
}

/// Somebody has answered about the name. Before anything was merged, it was
/// changed again on the other side.
#[test]
fn an_answer_about_a_setting_counts_for_what_is_asked() {
    let (base, _) = vault();
    let named = |name: &str, minute| {
        let mut db = base.clone();
        db.meta.database_name = Some(name.into());
        db.meta.database_name_changed = Some(at(minute));
        db
    };
    let (ours, theirs) = (named("ours", 5), named("later", 9));
    let mut answers = Answers::default();
    answers.give(Thing::Setting(question::Setting::Name), Side::Local);
    let report = diff(&ours, &theirs);
    assert_eq!(report.questions(), []);
    let merged = apply(&ours, &theirs, &answers, &report).expect("the merge");
    assert_eq!(merged.meta.database_name.as_deref(), Some("later"));
}

/// A file can say that the top folder of the other vault was deleted.
#[test]
fn nobody_is_asked_about_the_top_folder() {
    let (ours, _) = vault();
    let (mut theirs, _) = vault();
    let top = ours.root().id();
    theirs.deleted_objects.insert(top.uuid(), Some(at(9)));
    let record = deleted::Record::of_folder(&ours.root(), at(9));
    deleted::note(&mut theirs, [(top.uuid(), record)]);
    let known = Known::new(Some(at(-5)), []);
    for (here, there) in [(&ours, &theirs), (&theirs, &ours)] {
        let report = compare(here, there, &known);
        let is_top = |question: &Question| question.thing == Thing::Folder(top.uuid());
        assert!(!report.questions().iter().any(is_top));
    }
}

/// The version an older FerrisPass has refused has no time. The limit of the
/// vault has taken it away on one side only.
#[test]
fn a_refused_version_without_a_time_is_not_the_common_one() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(10);
    let mut refused = Entry::clone(&base.entry(id).expect("it"));
    refused.set_protected(fields::PASSWORD, "refused");
    refused.times.last_modification = Some(Times::epoch());
    for minute in 1..=9 {
        set(&mut base, id, minute, fields::URL, &format!("{minute}"));
    }
    set(&mut base, id, 60, fields::PASSWORD, "second");
    let mut entry = base.entry_mut(id).expect("it");
    let mut versions = vec![refused];
    let earlier = entry.history.take().expect("some");
    versions.extend(earlier.get_entries().iter().rev().take(8).rev().cloned());
    entry.history = Some(history::history_of(versions));

    let mut ours = base.clone();
    set(&mut ours, id, 62, fields::PASSWORD, "temp");
    set(&mut ours, id, 65, fields::PASSWORD, "refused");
    history::enforce_limits(&mut ours);
    let mut noted = base.clone();
    set(&mut noted, id, 66, fields::NOTES, "a note");
    let merged = without_a_word(&ours, &noted, id);
    let both = [fields::PASSWORD, fields::NOTES].map(|field| value(&merged, id, field));
    assert_eq!(both, ["refused", "a note"]);
    let mut third = base;
    set(&mut third, id, 66, fields::PASSWORD, "third");
    let question = asked(&ours, &third, &Known::default());
    assert_eq!(whats(&question), [What::Password]);
}

/// Moving an entry makes a version that holds the same. In a short history
/// only that one is left of what both have had, with a time nobody else knows.
/// That proves nothing about a password. The last exchange does, where a
/// version from before it is left: `moves` is how many came after it.
#[test]
fn a_password_that_only_reads_alike_goes_by_the_last_exchange() {
    for (limit, moves, is_left) in [(1, 1, false), (2, 2, false), (10, 10, false), (10, 9, true)] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(limit);
        let mut entry = base.entry_mut(id).expect("it");
        entry.set_protected(fields::PASSWORD, "second");
        entry.times.last_modification = Some(at(5));
        let mut theirs = base.clone();
        let root = theirs.root().id();
        relocate(&mut theirs, id, 7, root);
        // This one has the time of the exchange before it, and is no common one.
        for minute in 20..20 + moves {
            relocate(&mut theirs, id, minute, root);
        }
        let mut entry = theirs.entry_mut(id).expect("it");
        let earlier = entry.history.take().expect("some");
        let mut earlier = earlier.get_entries().clone();
        earlier.retain(|version| version.times.last_modification != Some(at(5)));
        entry.history = Some(history::history_of(earlier));
        set(&mut theirs, id, 40, fields::PASSWORD, "third");
        history::enforce_limits(&mut theirs);

        let question = asked(&base, &theirs, &Known::default());
        assert_eq!(whats(&question), [What::Password], "{limit}");
        let known = Known::new(Some(at(18)), []);
        assert_eq!(compare(&base, &theirs, &known).questions(), [], "{limit}");
        // Nothing from before the exchange is left there to say that the other
        // one has not been changed since. So its time is not enough.
        let report = compare(&theirs, &base, &known);
        assert_eq!(report.questions().is_empty(), is_left, "{limit}, {moves}");
    }
}

/// A file can hold the years 1 to 9999. Whatever has the first or the last
/// second of that, both devices can go on, and what comes out fits into a file
/// again.
#[test]
fn the_first_and_the_last_time_a_file_can_hold() {
    let time = |text: &str| text.parse::<NaiveDateTime>().ok();
    let (first, last) = (time("0001-01-01T00:00:00"), time("9999-12-31T23:59:59"));
    let every = [first, last, None, Some(at(5))];
    for ours_at in every {
        for theirs_at in every {
            for (is_deleted, together) in [(false, first), (false, last), (true, first)] {
                let (base, id) = vault();
                let root = base.root().id();
                let (mut ours, mut theirs) = (base.clone(), base);
                for (db, time, password) in [
                    (&mut ours, ours_at, "ours"),
                    (&mut theirs, theirs_at, "theirs"),
                ] {
                    relocate(db, id, 5, root);
                    set(db, id, 6, fields::PASSWORD, password);
                    let mut entry = db.entry_mut(id).expect("it");
                    entry.times.last_modification = time;
                    entry.times.location_changed = time;
                }
                if is_deleted {
                    let entry = theirs.entry(id).expect("it");
                    let at = theirs_at.unwrap_or(at(9));
                    let record = deleted::Record::of_entry(&entry, at);
                    delete_elsewhere(&mut theirs, id, 9);
                    theirs.deleted_objects.insert(id.uuid(), Some(at));
                    deleted::note(&mut theirs, [(id.uuid(), record)]);
                }
                let known = Known::new(together, [(Thing::Entry(id.uuid()), CONTENT)]);
                for (here, there) in [(&ours, &theirs), (&theirs, &ours)] {
                    for side in [Side::Local, Side::Remote] {
                        let merged = answered(here, there, &known, side);
                        let again = answered(&merged, there, &known, side);
                        let entry = again.entry(id);
                        let versions = entry.iter().flat_map(common::line_of);
                        let times = versions.flat_map(|version| {
                            [
                                version.times.last_modification,
                                version.times.location_changed,
                            ]
                        });
                        let deletions = again.deleted_objects.values().copied();
                        for time in times.collect::<Vec<_>>().into_iter().chain(deletions) {
                            assert!(time.is_none() || (first..=last).contains(&time), "{time:?}");
                        }
                    }
                }
            }
        }
    }
}

/// 0.9.5 leaves the earlier versions the wrong way round. The merge puts them
/// right and then drops what is too much, so what stays has to be counted in
/// that order.
#[test]
fn what_stays_is_counted_in_the_order_the_merge_makes() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 7, fields::PASSWORD, "ours");
    for (minute, password) in [(5, "one"), (8, "two"), (9, "three")] {
        set(&mut theirs, id, minute, fields::PASSWORD, password);
    }
    let bin = trash(&theirs);
    relocate(&mut theirs, id, 10, bin);
    let mut entry = theirs.entry_mut(id).expect("it");
    let mut versions = entry.history.take().expect("some").get_entries().clone();
    // Nothing in common is left.
    versions.remove(0);
    versions.reverse();
    assert_eq!(versions.len(), 3);
    entry.history = Some(history::history_of(versions));
    for db in [&mut ours, &mut theirs] {
        db.meta.history_max_items = Some(2);
    }
    for (here, there, thrown_away) in [
        (&ours, &theirs, Side::Remote),
        (&theirs, &ours, Side::Local),
    ] {
        let question = asked(here, there, &Known::default());
        assert_eq!(whats(&question), [What::Password]);
        // The other password would be gone, so nobody may decide that alone.
        let merged = answered(here, there, &Known::default(), thrown_away);
        assert_eq!(passwords_before(&merged, id), ["three", "two"]);
    }
}

/// Another program has given one copy another time, and its earlier versions are
/// gone. Nothing says who has changed the note, so the time does, and the other
/// one is an earlier version.
#[test]
fn without_a_common_time_a_note_goes_by_the_later_one() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::NOTES, "a new note");
    theirs.entry_mut(id).expect("it").times.last_modification = Some(at(9));
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::NOTES), "");
    let entry = merged.entry(id).expect("it");
    let earlier = history::oldest_first(&entry);
    let mut notes = earlier.iter().map(|version| version.get(fields::NOTES));
    assert!(notes.any(|note| note == Some("a new note")));
}

/// The library refuses two entries that hold the same with one time and are
/// written in two ways. Both devices take the one without empty fields, as it
/// is in the file. The other one would not be there after the next save, and
/// they would never come to rest.
#[test]
fn two_ways_to_write_the_same_become_one() {
    for key in ["AAA", fields::NOTES, "zzz"] {
        let (base, id) = vault();
        let (ours, mut theirs) = (base.clone(), base);
        let mut entry = theirs.entry_mut(id).expect("it");
        entry.set_unprotected(key, "");
        let names = |db: &Database| {
            let entry = db.entry(id).expect("it");
            let names: BTreeSet<String> = entry.fields.keys().cloned().collect();
            names
        };
        assert!(names(&ours) != names(&theirs));
        for (here, there) in [(&ours, &theirs), (&theirs, &ours)] {
            let merged = without_a_word(here, there, id);
            assert_eq!(names(&merged), names(&ours), "{key}");
        }
    }
}

/// The same vault after it was saved and opened again.
fn from_its_file(db: &Database) -> Database {
    let mut db = db.clone();
    db.config.kdf_config = KdfConfig::Aes { rounds: 1 };
    let key = || DatabaseKey::new().with_password("pw");
    let mut bytes = Vec::new();
    db.save(&mut bytes, key()).expect("the file");
    Database::parse(&bytes, key()).expect("the vault")
}

/// Fields of every kind with nothing in them, as a new entry has them in
/// memory, and some that only look like it.
fn leave_empty(entry: &mut Entry) {
    for key in [
        fields::USERNAME,
        fields::URL,
        "TimeOtp-Secret",
        "KPEX_PASSKEY_USERNAME",
        "Own",
    ] {
        entry.set_unprotected(key, "");
    }
    entry.set_unprotected(fields::NOTES, " \n\t");
    for key in [fields::OTP, "KPEX_PASSKEY_PRIVATE_KEY_PEM", "PIN"] {
        entry.set_protected(key, "");
    }
    entry.set_protected("Blanks", "  ");
    entry.set_unprotected("Padded", " x ");
}

/// What the library leaves out of a file is just what counts as nothing here.
#[test]
fn what_is_kept_is_what_the_file_says() {
    let (mut open, id) = vault();
    for minute in [1, 2] {
        change(&mut open, id, minute, leave_empty);
    }
    let file = from_its_file(&open);
    let versions = |db: &Database| {
        let entry = db.entry(id).expect("it");
        let earlier = history::newest_first(&entry).map(|version| version.fields.clone());
        let versions = std::iter::once(entry.fields.clone()).chain(earlier);
        versions.collect::<Vec<_>>()
    };
    let (mut open, file) = (versions(&open), versions(&file));
    assert!(open != file);
    for fields in &mut open {
        fields.retain(|_, value| is_kept(value));
    }
    assert!(open == file);
    assert_eq!(
        file.iter().map(|it| it.len()).collect::<Vec<_>>(),
        [4, 4, 3]
    );
}

/// A new entry has fields nobody has filled in until its file is opened again.
/// Next to its own copy in the cloud they are no difference, whether the entry
/// was changed since or not, and nothing is there to send.
#[test]
fn a_vault_is_the_same_as_its_file() {
    let mut document = VaultDocument::new(
        vault().0,
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = document.database().root().id().to_string();
    let own = |key: &str, protected| CustomField {
        key: key.into(),
        value: String::new(),
        protected,
    };
    let draft = EntryDraft {
        title: "New".into(),
        custom_fields: vec![own("Own", false), own("PIN", true)],
        ..EntryDraft::default()
    };
    let new = document.create_entry(&root, &draft).expect("an entry");
    let changed = document.create_entry(&root, &draft).expect("an entry");
    for user in ["one", "two"] {
        let done = document.change_entry(&changed, |draft| draft.username = user.into());
        done.expect("the entry");
    }
    let open = document.database();
    let file = from_its_file(open);
    let [new, changed] = [new, changed].map(|id| find_entry_id(open, &id).expect("it"));
    assert!(open.entry(new).expect("it").fields != file.entry(new).expect("it").fields);
    assert!(!diff(open, &file).has_local_contribution());
    for (here, there) in [(open, &file), (&file, open)] {
        let report = diff(here, there);
        assert_eq!(report.questions(), []);
        let merged = apply(here, there, &Answers::default(), &report).expect("the merge");
        for id in [new, changed] {
            let versions = history::digests(&merged.entry(id).expect("it"));
            let before = history::digests(&file.entry(id).expect("it"));
            assert!(versions == before, "a version is there twice");
        }
    }

    // The other device goes on from the file.
    let mut theirs = file.clone();
    for id in [new, changed] {
        change(&mut theirs, id, 0, |entry| entry.set_protected("PIN", "1"));
        let mut entry = theirs.entry_mut(id).expect("it");
        let before = open.entry(id).expect("it").times.last_modification;
        entry.times.last_modification = before.map(|at| at + TimeDelta::seconds(1));
    }
    let [here, there] = [(open, &theirs), (&theirs, open)].map(|(here, there)| {
        let report = diff(here, there);
        assert_eq!(report.questions(), []);
        apply(here, there, &Answers::default(), &report).expect("the merge")
    });
    for id in [new, changed] {
        for merged in [&here, &there] {
            let entry = merged.entry(id).expect("it");
            assert_eq!(entry.get("PIN"), Some("1"));
            let expected = history::digests(&theirs.entry(id).expect("it"));
            assert!(history::digests(&entry) == expected);
        }
    }
}

/// A field somebody has made here and left empty, and the other device has it
/// filled in and open. It is not hidden there, so it is not hidden after that,
/// and it is no secret either: nobody is asked if both have no version in
/// common.
#[test]
fn an_empty_field_covers_nothing() {
    for key in ["PIN", fields::URL] {
        for has_versions in [true, false] {
            let (base, id) = vault();
            let (mut ours, mut theirs) = (base.clone(), base);
            change(&mut ours, id, 5, |entry| entry.set_protected(key, ""));
            set(&mut theirs, id, 6, key, "1234");
            if !has_versions {
                for db in [&mut ours, &mut theirs] {
                    db.entry_mut(id).expect("it").history = None;
                }
            }
            let merged = without_a_word(&ours, &theirs, id);
            let entry = merged.entry(id).expect("it");
            let value = entry.fields.get(key).expect("it");
            assert_eq!(
                (value.get().as_str(), value.is_protected()),
                ("1234", false)
            );
        }
    }
}

/// Somebody has emptied a field there, and what is left in memory only looks
/// like something. Whoever takes that has no such field, and not a hidden one
/// with blanks in it that the file would keep. Whoever takes the other side
/// still has it hidden. Both have changed something else as well, so one of the
/// two gets a part of the other.
#[test]
fn what_the_file_does_not_keep_is_not_taken_over() {
    for key in [fields::PASSWORD, "PIN", fields::OTP, "TimeOtp-Secret"] {
        for [here, there] in [[5, 6], [6, 5]] {
            let (mut base, id) = vault();
            change(&mut base, id, 1, |entry| entry.set_protected(key, "1234"));
            let (mut ours, mut theirs) = (base.clone(), base);
            change(&mut ours, id, here, |entry| {
                entry.set_protected(key, "5678");
                entry.set_unprotected(fields::NOTES, "a note");
            });
            change(&mut theirs, id, there, |entry| {
                entry.set_unprotected(key, "  ");
                entry.set_unprotected(fields::URL, "https://bank.example");
            });
            let what = match key {
                fields::PASSWORD => What::Password,
                "PIN" => What::Own("PIN".into()),
                _ => What::OneTimeKey,
            };
            let question = asked(&ours, &theirs, &Known::default());
            let mut rows = question.differences.iter();
            let row = rows.find(|row| row.what == what).expect("the row");
            assert_eq!(row.values.there, Shown::NotSet, "{key}");
            let taken = answered(&ours, &theirs, &Known::default(), Side::Remote);
            let entry = taken.entry(id).expect("it");
            assert!(!entry.fields.get(key).is_some_and(is_kept), "{key}");
            let taken = answered(&ours, &theirs, &Known::default(), Side::Local);
            let entry = taken.entry(id).expect("it");
            let value = entry.fields.get(key).expect("it");
            assert_eq!((value.get().as_str(), value.is_protected()), ("5678", true));
        }
    }
}

/// Somebody has emptied an own field here and hidden it there. Nobody is asked
/// about that, and it does not come back as a hidden one full of blanks.
#[test]
fn an_emptied_field_is_not_hidden() {
    for [here, there] in [[5, 6], [6, 5]] {
        let (mut base, id) = vault();
        change(&mut base, id, 1, |entry| {
            entry.set_unprotected("PIN", "1234")
        });
        let (mut ours, mut theirs) = (base.clone(), base);
        change(&mut ours, id, here, |entry| {
            entry.set_unprotected("PIN", "  ")
        });
        change(&mut theirs, id, there, |entry| {
            entry.set_protected("PIN", "1234")
        });
        for (one, two) in [(&ours, &theirs), (&theirs, &ours)] {
            let merged = answered(one, two, &Known::default(), Side::Local);
            let entry = merged.entry(id).expect("it");
            assert!(!entry.fields.get("PIN").is_some_and(is_kept), "{here}");
        }
    }
}

/// One of two people has given a hidden field something else, and the other one
/// has emptied it. An open vault still has the empty one, and that one is not
/// hidden. What is left of the field is, whoever is asked and whatever they say.
#[test]
fn a_hidden_field_somebody_has_emptied_there_keeps_its_cover() {
    let is_covered = |merged: &Database, id| {
        let entry = merged.entry(id).expect("it");
        let pin = entry.fields.get("PIN").filter(|pin| is_kept(pin));
        assert!(pin.is_none_or(|pin| pin.is_protected()));
        pin.map(|pin| pin.get().clone())
    };
    for (minute, is_in_the_trash) in [(5, false), (10, false), (5, true), (10, true)] {
        let (mut base, id) = vault();
        change(&mut base, id, 1, |entry| entry.set_protected("PIN", "1234"));
        if is_in_the_trash {
            let bin = trash(&base);
            relocate(&mut base, id, 2, bin);
        }
        let (mut ours, mut theirs) = (base.clone(), base);
        change(&mut ours, id, minute, |entry| {
            entry.set_protected("PIN", "5678")
        });
        change(&mut theirs, id, 6, |entry| {
            entry.set_unprotected("PIN", "  ")
        });
        for side in [Side::Local, Side::Remote] {
            for (one, two, taken) in [
                (&ours, &theirs, side),
                (&theirs, &ours, decide::other_side(side)),
            ] {
                let merged = answered(one, two, &Known::default(), taken);
                let pin = is_covered(&merged, id);
                if !is_in_the_trash {
                    let expected = (side == Side::Local).then_some("5678");
                    assert_eq!(pin.as_deref(), expected, "{minute}");
                }
            }
        }
    }
}

/// The same without a question. Two clocks were ahead, and in one second two
/// people have hidden two things in the field. One of them had emptied it
/// before. Somebody has decided between that one and the other thing: it stays
/// empty. That is news about the cover, and what the field holds was changed
/// by somebody who knew the empty one.
#[test]
fn a_cover_does_not_go_with_an_answer_that_is_not_taken() {
    let (mut base, id) = vault();
    change(&mut base, id, 1, |entry| entry.set_protected("PIN", "1234"));
    let (mut emptied, mut other) = (base.clone(), base);
    change(&mut other, id, 60, |entry| {
        entry.set_protected("PIN", "4711")
    });
    change(&mut emptied, id, 6, |entry| {
        entry.set_unprotected("PIN", "  ")
    });
    let there = {
        let _clock = At::minute(20);
        answered(&emptied, &other, &Known::default(), Side::Local)
    };
    let mut here = emptied;
    change(&mut here, id, 60, |entry| {
        entry.set_protected("PIN", "5678")
    });
    for (one, two) in [(&here, &there), (&there, &here)] {
        let merged = without_a_word(one, two, id);
        let entry = merged.entry(id).expect("it");
        let pin = entry.fields.get("PIN").expect("the field");
        assert_eq!(pin.get(), "5678");
        assert!(pin.is_protected());
    }
}

/// Nothing says who has it from whom, so the field is asked about. Whoever takes
/// it takes it hidden.
#[test]
fn a_hidden_field_only_one_side_has_is_asked_about_with_its_cover() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    change(&mut ours, id, 5, |entry| entry.set_protected("PIN", "1234"));
    set(&mut theirs, id, 6, fields::NOTES, "a note");
    for db in [&mut ours, &mut theirs] {
        db.entry_mut(id).expect("it").history = None;
    }
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Own("PIN".into())]);
    let merged = answered(&ours, &theirs, &Known::default(), Side::Local);
    let entry = merged.entry(id).expect("it");
    assert!(entry.fields.get("PIN").expect("it").is_protected());
    let merged = answered(&ours, &theirs, &Known::default(), Side::Remote);
    assert!(merged.entry(id).expect("it").get("PIN").is_none());
}

/// The clock of the first Mac is two minutes ahead. The second one has replaced
/// its password, and another program has gone by the times there: the password
/// that was replaced is the current one. Nothing says which is right.
#[test]
fn two_lists_in_another_order_are_asked_about() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 2, fields::PASSWORD, "replaced");
    set(&mut ours, id, 1, fields::PASSWORD, "new");
    set(&mut theirs, id, 1, fields::PASSWORD, "new");
    set(&mut theirs, id, 2, fields::PASSWORD, "replaced");
    let question = asked(&ours, &theirs, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);
}

/// It was thrown away there, and moved here after that. So it ends up where
/// everybody can see it, and the password is asked about as anywhere else.
#[test]
fn a_password_is_asked_about_if_the_entry_leaves_the_trash() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    let (bin, root) = (trash(&ours), ours.root().id());
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 10, fields::PASSWORD, "theirs");
    let move_to = |db: &mut Database, minute, to| {
        let mut entry = db.entry_mut(id).expect("it");
        entry.move_to(to).expect("a folder");
        entry.times.location_changed = Some(at(minute));
    };
    move_to(&mut theirs, 10, bin);
    move_to(&mut ours, 12, root);
    let question = asked(&ours, &theirs, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);

    // Thrown away after that: nobody is asked.
    move_to(&mut theirs, 14, bin);
    assert_eq!(diff(&ours, &theirs).questions(), []);
}

/// One Mac has thrown the entry away after the other one had set a new
/// password. It ends up in the trash with that password, and its user name
/// comes along.
#[test]
fn in_the_trash_the_password_that_was_set_later_stands() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    let sign_in = |db: &mut Database, minute, name: &str| {
        change(db, id, minute, |entry| {
            entry.set_protected(fields::PASSWORD, name);
            entry.set_unprotected(fields::USERNAME, name);
        });
    };
    sign_in(&mut theirs, 5, "theirs");
    set(&mut theirs, id, 6, fields::NOTES, "a note");
    sign_in(&mut ours, 10, "ours");
    let before = [ours.clone(), theirs.clone()];
    let bin = trash(&theirs);
    relocate(&mut theirs, id, 12, bin);
    let merged = without_a_word(&ours, &theirs, id);
    let is_it = |merged: &Database| {
        assert_eq!(value(merged, id, fields::PASSWORD), "ours");
        assert_eq!(value(merged, id, fields::USERNAME), "ours");
        assert_eq!(value(merged, id, fields::NOTES), "a note");
        assert_eq!(merged.entry(id).expect("it").parent().id(), bin);
        assert!(passwords_before(merged, id).contains(&"theirs".to_string()));
    };
    is_it(&merged);
    // Another Mac has one of the two still, or had both.
    for third in before {
        is_it(&without_a_word(&third, &merged, id));
    }

    // The other way round it is the one of who has thrown it away.
    let (mut ours, mut theirs) = (base.clone(), base);
    sign_in(&mut ours, 5, "ours");
    sign_in(&mut theirs, 10, "theirs");
    relocate(&mut theirs, id, 12, bin);
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "theirs");
}

/// The time of the entry says only when it was thrown away. And who has taken a
/// password back can have set it before or after the other one. So somebody is
/// asked, as about an entry that is not in the trash.
#[test]
fn in_the_trash_a_password_nobody_can_date_is_asked_about() {
    let (base, id) = vault();
    let bin = trash(&base);
    let theirs_at = |minute| {
        let mut theirs = base.clone();
        set(&mut theirs, id, minute, fields::PASSWORD, "theirs");
        relocate(&mut theirs, id, 12, bin);
        theirs
    };
    let two = || {
        let mut ours = base.clone();
        set(&mut ours, id, 10, fields::PASSWORD, "ours");
        (ours, theirs_at(5))
    };
    let is_asked = |ours: &Database, theirs: &Database| {
        let question = asked(ours, theirs, &NOBODY_KNOWS());
        assert_eq!(whats(&question), [What::Password]);
        for (side, password) in [(Side::Local, "ours"), (Side::Remote, "theirs")] {
            let merged = answered(ours, theirs, &NOBODY_KNOWS(), side);
            assert_eq!(value(&merged, id, fields::PASSWORD), password);
            assert_eq!(merged.entry(id).expect("it").parent().id(), bin);
        }
    };
    let (ours, theirs) = two();
    let merged = without_a_word(&ours, &theirs, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
    // The version from before is gone.
    let (mut ours, theirs) = two();
    ours.entry_mut(id).expect("it").history = None;
    is_asked(&ours, &theirs);
    // It has no time, or is later than the one that came after it.
    for time in [None, Some(at(11))] {
        let (mut ours, theirs) = two();
        let mut entry = ours.entry_mut(id).expect("it");
        let mut versions = entry.history.take().expect("some").get_entries().clone();
        versions[0].times.last_modification = time;
        entry.history = Some(history::history_of(versions));
        is_asked(&ours, &theirs);
    }
    // A clock was set back after ours: it can be older than its time.
    let (mut ours, theirs) = (base.clone(), theirs_at(11));
    set(&mut ours, id, 15, fields::PASSWORD, "ours");
    set(&mut ours, id, 10, fields::NOTES, "a note");
    is_asked(&ours, &theirs);
    // Theirs was taken back in between, before ours or after it.
    let (ours, mut theirs) = two();
    set(&mut theirs, id, 13, fields::PASSWORD, "another");
    set(&mut theirs, id, 14, fields::PASSWORD, "theirs");
    is_asked(&ours, &theirs);
}
