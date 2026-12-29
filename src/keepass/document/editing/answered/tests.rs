use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{Entry, Times};

use super::super::random::{self, Look};
use super::super::tests::{Bench, bench, picks};
use super::super::{EditOutcome, Editing};
use super::*;
use crate::keepass::document::EntryDraft;
use crate::keepass::history;
use crate::keepass::merge::{apply_picks, diff};

/// A password and when it was set, in seconds from the same start. `None` is
/// a version without a time.
type State = (&'static str, Option<i64>);

/// What an entry was when the file was written, what somebody has typed since,
/// and what another device has by then. The oldest version comes first.
struct Case {
    what: &'static str,
    limit: isize,
    ours: &'static [State],
    tries: &'static [(&'static str, i64)],
    theirs: &'static [State],
    side: Side,
}

const CASES: [Case; 17] = {
    const PLAIN: Case = Case {
        what: "",
        limit: 10,
        ours: &[("old", Some(100))],
        tries: &[("mine", 200)],
        theirs: &[("old", Some(100)), ("theirs", Some(300))],
        side: Side::Local,
    };
    [
        Case {
            what: "the password of an older version is typed, and theirs is later",
            ours: &[("mine", Some(10)), ("old", Some(100))],
            theirs: &[
                ("mine", Some(10)),
                ("old", Some(100)),
                ("theirs", Some(300)),
            ],
            ..PLAIN
        },
        Case {
            what: "both set the same password, theirs is later",
            theirs: &[("old", Some(100)), ("mine", Some(300))],
            ..PLAIN
        },
        Case {
            what: "both set the same password, theirs is earlier",
            theirs: &[("old", Some(100)), ("mine", Some(150))],
            ..PLAIN
        },
        Case {
            what: "both set the same password in the same second",
            theirs: &[("old", Some(100)), ("mine", Some(200))],
            ..PLAIN
        },
        Case {
            what: "theirs is later, and there is room for two",
            limit: 2,
            ours: &[("a", Some(10)), ("b", Some(20)), ("old", Some(100))],
            theirs: &[("b", Some(20)), ("old", Some(100)), ("theirs", Some(300))],
            ..PLAIN
        },
        Case {
            what: "theirs is later, and there is room for one",
            limit: 1,
            ours: &[("b", Some(20)), ("old", Some(100))],
            ..PLAIN
        },
        Case {
            what: "an entry without a time",
            ours: &[("old", None)],
            theirs: &[("a", Some(5)), ("old", None)],
            ..PLAIN
        },
        Case {
            what: "a version without a time, and the list is full",
            limit: 2,
            ours: &[("a", None), ("old", Some(100))],
            theirs: &[("a", None), ("old", Some(100))],
            ..PLAIN
        },
        Case {
            what: "a version without a time, and theirs is later",
            ours: &[("a", None), ("old", Some(100))],
            theirs: &[("a", None), ("old", Some(100)), ("theirs", Some(300))],
            ..PLAIN
        },
        Case {
            what: "theirs is earlier than the try",
            theirs: &[("old", Some(100)), ("theirs", Some(150))],
            ..PLAIN
        },
        Case {
            what: "theirs is earlier than the try, and there is room for one",
            limit: 1,
            theirs: &[("old", Some(100)), ("theirs", Some(150))],
            ..PLAIN
        },
        Case {
            what: "the same second, and somebody takes ours",
            theirs: &[("old", Some(100)), ("theirs", Some(200))],
            ..PLAIN
        },
        Case {
            what: "the same second, and somebody takes theirs",
            theirs: &[("old", Some(100)), ("theirs", Some(200))],
            side: Side::Remote,
            ..PLAIN
        },
        Case {
            what: "a version without a time says what was typed",
            theirs: &[("mine", None), ("old", Some(100))],
            ..PLAIN
        },
        Case {
            what: "an older version says what was typed",
            theirs: &[("mine", Some(50)), ("old", Some(100))],
            ..PLAIN
        },
        Case {
            what: "a version of the same second says what was typed",
            theirs: &[("mine", Some(200)), ("old", Some(210))],
            ..PLAIN
        },
        Case {
            what: "theirs is between two tries",
            tries: &[("mine", 200), ("more", 220)],
            theirs: &[("old", Some(100)), ("theirs", Some(210))],
            ..PLAIN
        },
    ]
};

/// The entry is the last of these states, and the others are its versions.
fn set(vault: &mut VaultDocument, id: &str, start: NaiveDateTime, states: &[State]) {
    let id = vault.entry_id(id).expect("the entry");
    let mut entry = vault.database.entry_mut(id).expect("the entry");
    entry.history = None;
    let mut versions: Vec<Entry> = Vec::new();
    for (password, at) in states {
        entry.set_protected("Password", *password);
        entry.times.last_modification = at.map(|at| start + TimeDelta::seconds(at));
        versions.push(Entry::clone(&entry));
    }
    versions.pop();
    entry.history = Some(history::history_of(versions));
    vault.refresh_snapshot();
}

impl Case {
    /// The vault with every try in it, and the copy of the other device.
    fn begins(&self) -> (Bench, Editing, VaultDocument) {
        // Far enough back that no time in it is ahead of the clock.
        let start = Times::now() - TimeDelta::seconds(4000);
        let mut bench = bench();
        bench.doc.database.meta.history_max_items = Some(self.limit);
        let entry = bench.entry.clone();
        set(&mut bench.doc, &entry, start, self.ours);
        bench.doc.note_in_file(bench.doc.generation());
        let mut theirs = bench.doc.copy_without_unsaved_edits();
        set(&mut theirs, &entry, start, self.theirs);
        let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
        for (password, at) in self.tries {
            bench.save(&mut editing, password);
            let time = Some(start + TimeDelta::seconds(*at));
            let id = bench.doc.entry_id(&entry).expect("the entry");
            let mut now = bench.doc.database.entry_mut(id).expect("the entry");
            now.times.last_modification = time;
            bench.doc.database.is_seen();
            let edit = bench.doc.unsaved.get_mut(&entry).expect("the edit");
            edit.with.times.last_modification = time;
        }
        (bench, editing, theirs)
    }
}

/// Another try, and whoever is asked keeps what they have typed.
fn save_anyway(bench: &mut Bench, editing: &mut Editing, password: &str) {
    while let EditOutcome::Ask(questions) = bench.save(editing, password) {
        for question in questions {
            editing.answered(&question, false);
        }
    }
}

fn merge(vault: &VaultDocument, theirs: &VaultDocument, side: Side) -> (DecodedDatabase, bool) {
    let (ours, theirs) = (&vault.database, &theirs.database);
    let report = diff(ours, theirs);
    let picks = picks(&report, side);
    let merged = apply_picks(ours, theirs, &picks, &report).expect("a merge");
    let merged = {
        let (answers, icons) = (picks.answers(&report), vault.known_icons());
        vault.answered(merged, theirs, &answers, &Default::default(), icons)
    };
    (merged, report.needs_a_decision())
}

/// Whatever another device has done meanwhile: giving up leaves what the sync
/// would have made of the entry if nobody had touched it here. Another try has
/// that as its earlier versions, and nothing else.
#[test]
fn a_sync_does_the_same_to_the_entry_without_the_edit() {
    let mut wrong = Vec::new();
    for case in &CASES {
        for tries_again in [false, true] {
            let (mut bench, mut editing, theirs) = case.begins();
            let entry = bench.entry.clone();
            let mut plain = bench.doc.copy_without_unsaved_edits();
            let (merged, _) = merge(&plain, &theirs, case.side);
            plain.replace_database(merged);
            let (merged, is_asked) = merge(&bench.doc, &theirs, case.side);
            bench.doc.replace_database(merged);
            if tries_again {
                save_anyway(&mut bench, &mut editing, "again");
                let id = plain.entry_id(&entry).expect("the entry");
                let mut now = plain.database.entry_mut(id).expect("the entry");
                history::archive(&mut now);
            } else {
                bench.give_up(&mut editing);
            }
            let looks = |vault: &VaultDocument| -> Vec<Look> {
                let looks = random::looks(vault, &entry).into_iter();
                let looks = looks.skip(usize::from(tries_again));
                // An answer is dated with the time it was given at.
                looks
                    .map(|look| if is_asked { look.without_times() } else { look })
                    .collect()
            };
            if looks(&bench.doc) != looks(&plain) {
                wrong.push((case.what, tries_again));
            }
        }
    }
    assert_eq!(wrong, []);
}

/// The other device has changed the entry in the very second of the last
/// change in the file. With the edit there is no question, because that says
/// the same as theirs, or somebody takes the edit. What there was before it is
/// a question of its own, and nobody was asked that one. So theirs stands, and
/// ours is an earlier version if the vault keeps any.
#[test]
fn what_nobody_was_asked_goes_to_the_other_side() {
    const THEIRS: &[State] = &[("older", Some(50)), ("theirs", Some(100))];
    const THE_SAME: &[State] = &[("older", Some(50)), ("mine", Some(100))];
    for (theirs, limit) in [(THEIRS, 10), (THE_SAME, 10), (THEIRS, 0)] {
        for tries_again in [false, true] {
            let case = Case {
                what: "",
                limit,
                ours: &[("older", Some(50)), ("old", Some(100))],
                tries: &[("mine", 200)],
                theirs,
                side: Side::Local,
            };
            let (mut bench, mut editing, theirs_vault) = case.begins();
            let (merged, is_asked) = merge(&bench.doc, &theirs_vault, case.side);
            assert_eq!(is_asked, theirs[1].0 != "mine");
            bench.doc.replace_database(merged);
            let mut expected = vec![theirs[1].0, "old", "older"];
            if tries_again {
                save_anyway(&mut bench, &mut editing, "again");
                expected.insert(0, "again");
            } else {
                bench.give_up(&mut editing);
            }
            expected.truncate(if limit == 0 { 1 } else { expected.len() });
            let (password, earlier) = bench.passwords();
            let is: Vec<String> = std::iter::once(password).chain(earlier).collect();
            assert_eq!(is, expected, "room for {limit}");
        }
    }
}

/// Deleted for good elsewhere, and the edit is newer, so the entry stays. It
/// keeps its earlier versions however many tries it takes. Once the edit is
/// given up it is in the Trash, says what it did before, and goes back to the
/// folder it was in then.
#[test]
fn an_entry_that_is_gone_elsewhere_keeps_its_versions() {
    for (tries, limit) in [(1, 10), (2, 10), (1, 0), (2, 0)] {
        let mut bench = bench();
        let entry = bench.entry.clone();
        let root = bench.doc.database.root().id().to_string();
        let other = bench.doc.create_group(&root, "Other").expect("a folder");
        bench.doc.database.meta.history_max_items = Some(limit);
        let newer = |it: &mut EntryDraft| it.password = "newer".to_string().into();
        bench.doc.change_entry(&entry, newer).expect("the entry");
        bench.doc.note_in_file(bench.doc.generation());
        let folder = bench.doc.held(&entry).expect("the entry").group;
        let mut theirs = bench.doc.copy_without_unsaved_edits();
        theirs.delete_entry_permanent(&entry).expect("it goes");
        let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
        // More than one, so that the last one is later than the deletion.
        bench.folder = other;
        for password in ["a", "b", "c"] {
            bench.save(&mut editing, password);
        }
        let (merged, _) = merge(&bench.doc, &theirs, Side::Local);
        bench.doc.replace_database(merged);
        let without = bench.doc.copy_without_unsaved_edits();
        assert!(without.entry_id(&entry).is_none());
        if tries == 2 {
            save_anyway(&mut bench, &mut editing, "again");
        }
        let versions: &[&str] = &["newer", "in the file"][..if limit == 0 { 0 } else { 2 }];
        assert_eq!(bench.passwords().1, versions, "after {tries}");
        bench.give_up(&mut editing);
        let (password, earlier) = bench.passwords();
        assert_eq!(password, "newer", "room for {limit}, {tries} tries");
        assert_eq!(earlier, versions.get(1..).unwrap_or_default());
        let held = bench.doc.held(&entry).expect("the entry");
        assert!(held.was_in_trash, "somebody else wanted to be rid of it");
        assert_eq!(held.previous_group, Some(folder));
    }
}

/// The entry was starred after the edit, so it was changed in the same second
/// with the edit and without it, and theirs is of that second too. Somebody
/// takes their own password, but the one from before that is theirs alone to
/// change. So once the edit is given up, theirs stands, with the star. The
/// other device has never had the two together, so what it had is an earlier
/// version.
#[test]
fn an_answer_about_the_edit_is_none_about_the_entry_without_it() {
    for (limit, versions) in [(10, &["old", "old", "theirs"][..]), (0, &[])] {
        let case = Case {
            what: "",
            limit,
            ours: &[("old", Some(100))],
            tries: &[("mine", 200)],
            theirs: &[("old", Some(100))],
            side: Side::Local,
        };
        let (mut bench, mut editing, mut theirs) = case.begins();
        let entry = bench.entry.clone();
        bench.doc.toggle_starred(&entry).expect("the entry");
        let time = bench.doc.held(&entry).expect("the entry").times;
        let id = theirs.entry_id(&entry).expect("the entry");
        let mut other = theirs.database.entry_mut(id).expect("the entry");
        history::archive(&mut other);
        other.set_protected("Password", "theirs");
        other.times.last_modification = time.last_modification;
        theirs.refresh_snapshot();
        let (merged, is_asked) = merge(&bench.doc, &theirs, case.side);
        assert!(is_asked);
        bench.doc.replace_database(merged);
        assert_eq!(bench.passwords().0, "mine");
        bench.give_up(&mut editing);
        let (password, mut earlier) = bench.passwords();
        assert_eq!(password, "theirs", "room for {limit}");
        // Two of them are of one second.
        earlier.sort_unstable();
        assert_eq!(earlier, versions);
    }
}

/// Deleted for good elsewhere, and changed here since, before the edit. That
/// question is the same one without the edit, and so is its answer.
#[test]
fn an_answer_about_a_deletion_is_one_without_the_edit_too() {
    for (side, is_in_trash) in [(Side::Local, false), (Side::Remote, true)] {
        let case = Case {
            what: "",
            limit: 10,
            ours: &[("old", Some(100)), ("newer", Some(300))],
            tries: &[("mine", 400)],
            theirs: &[("old", Some(100))],
            side,
        };
        let (mut bench, mut editing, mut theirs) = case.begins();
        let entry = bench.entry.clone();
        let id = bench.doc.entry_id(&entry).expect("the entry");
        let at = theirs.held(&entry).expect("it").times.last_modification;
        theirs.delete_entry_permanent(&entry).expect("it goes");
        let at = at.map(|at| at + TimeDelta::seconds(100));
        theirs.database.deleted_objects.insert(id.uuid(), at);

        let known = Known::default();
        let report = compare(&bench.doc.database, &theirs.database, &known);
        let mut answers = Answers::default();
        answers.give(Thing::Entry(id.uuid()), side);
        let merged = apply(&bench.doc.database, &theirs.database, &answers, &report);
        let merged = merged.expect("a merge");
        let icons = bench.doc.known_icons();
        let merged = bench
            .doc
            .answered(merged, &theirs.database, &answers, &known, icons);
        bench.doc.replace_database(merged);
        bench.give_up(&mut editing);
        assert_eq!(bench.passwords().0, "newer", "{side:?}");
        let held = bench.doc.held(&entry).expect("the entry");
        assert_eq!(held.was_in_trash, is_in_trash, "{side:?}");
    }
}

/// Deleted for good here after an edit, and changed elsewhere. Only an edit can
/// be given up, and the deletion was none. So the answer about it stands: the
/// entry is in the trash or where the other device has it, with their version.
#[test]
fn a_deletion_is_nothing_to_give_up() {
    for (side, is_in_trash) in [(Side::Local, true), (Side::Remote, false)] {
        let case = Case {
            what: "",
            limit: 10,
            ours: &[("old", Some(100))],
            tries: &[("mine", 200)],
            theirs: &[("old", Some(100)), ("theirs", Some(300))],
            side,
        };
        let (mut bench, mut editing, theirs) = case.begins();
        let entry = bench.entry.clone();
        let id = bench.doc.entry_id(&entry).expect("the entry").uuid();
        bench.doc.delete_entry_permanent(&entry).expect("it goes");
        let known = Known::default();
        let report = compare(&bench.doc.database, &theirs.database, &known);
        assert_eq!(report.questions().len(), 1);
        let mut answers = Answers::default();
        answers.give(Thing::Entry(id), side);
        let merged = apply(&bench.doc.database, &theirs.database, &answers, &report);
        let merged = merged.expect("a merge");
        let icons = bench.doc.known_icons();
        let merged = bench
            .doc
            .answered(merged, &theirs.database, &answers, &known, icons);
        bench.doc.replace_database(merged);
        let holds = |bench: &Bench| {
            let held = bench.doc.held(&entry).expect("the entry");
            (bench.passwords().0, held.was_in_trash)
        };
        assert_eq!(holds(&bench), ("theirs".to_string(), is_in_trash));
        bench.give_up(&mut editing);
        assert_eq!(holds(&bench), ("theirs".to_string(), is_in_trash));
        assert!(bench.doc.unsaved.is_empty());
    }
}

/// What the merge makes of the vault, if it fails without the edits.
fn merge_alone(vault: &VaultDocument, theirs: &VaultDocument, side: Side) -> DecodedDatabase {
    let (merged, _) = merge(vault, theirs, side);
    DecodedDatabase {
        without: Some(Err(ApplyError::DifferentRoots)),
        ..merged
    }
}

/// The merge fails without the edit. If theirs has won against that, it stands
/// as it is and is not taken apart, and what the file had is an earlier version,
/// also if the vault has no room for that with the edit. Nothing that was typed
/// is left, whoever has won.
#[test]
fn nothing_is_lost_if_a_merge_fails_without_the_edit() {
    const LATER: &[State] = &[("old", Some(100)), ("theirs", Some(300))];
    const UNKNOWN: &[State] = &[("between", Some(250)), ("theirs", Some(300))];
    const THE_SAME: &[State] = &[("old", Some(100)), ("theirs", Some(200))];
    for (theirs, side, limit, expected) in [
        (LATER, Side::Remote, 10, ["theirs", "old"].as_slice()),
        (UNKNOWN, Side::Remote, 2, &["theirs", "between", "old"]),
        (THE_SAME, Side::Remote, 10, &["theirs", "old"]),
        (THE_SAME, Side::Local, 10, &["old", "theirs", "old"]),
    ] {
        let case = Case {
            what: "",
            limit,
            ours: &[("old", Some(100))],
            tries: &[],
            theirs,
            side,
        };
        let (mut bench, mut editing, mut theirs) = case.begins();
        let entry = bench.entry.clone();
        let mut mine = editing.in_vault().expect("opened").fields().clone();
        mine.password = "mine".to_string().into();
        mine.username = "the new name".into();
        let folder = bench.folder.clone();
        let saved = bench
            .doc
            .save_editing(&mut editing, &mine, &folder, None, false);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))), "{saved:?}");
        let id = theirs.entry_id(&entry).expect("the entry");
        let mut other = theirs.database.entry_mut(id).expect("the entry");
        // Both sides have set the same name.
        other.set_unprotected("UserName", "the new name");
        let start = other.times.last_modification.expect("a time");
        let at = TimeDelta::seconds(200 - case.theirs[1].1.expect("a time"));
        theirs.refresh_snapshot();
        let time = Some(start + at);
        let mut now = bench.doc.database.entry_mut(id).expect("the entry");
        now.times.last_modification = time;
        bench.doc.database.is_seen();
        let edit = bench.doc.unsaved.get_mut(&entry).expect("the edit");
        edit.with.times.last_modification = time;

        let merged = merge_alone(&bench.doc, &theirs, side);
        bench.doc.replace_database(merged);
        bench.give_up(&mut editing);
        let (password, earlier) = bench.passwords();
        let is: Vec<String> = std::iter::once(password).chain(earlier).collect();
        assert_eq!(is, expected);
        let name = bench.doc.open_entry(&entry).expect("the entry");
        let name = name.fields().username == "the new name";
        assert_eq!(name, expected[0] == "theirs", "theirs is one thing");
    }
}

/// The edit has pushed a version with a picture out of the list, and a merge
/// drops a picture that nothing in the vault has. Both are there again once the
/// edit is given up.
#[test]
fn a_picture_comes_back_with_its_version() {
    for (is_gone_elsewhere, fails) in [(false, false), (false, true), (true, false)] {
        let mut bench = bench();
        let entry = bench.entry.clone();
        bench.doc.database.meta.history_max_items = Some(1);
        for picture in ["one", "two"] {
            let set = bench.doc.set_entry_custom_icon(&entry, picture.into());
            set.expect("the entry");
        }
        bench.doc.note_in_file(bench.doc.generation());
        let before = random::looks(&bench.doc, &entry);
        assert_eq!(before.len(), 2);
        let mut theirs = bench.doc.copy_without_unsaved_edits();
        if is_gone_elsewhere {
            theirs.delete_entry_permanent(&entry).expect("it goes");
        } else {
            // Or the merge finds the picture there.
            let id = theirs.entry_id(&entry).expect("the entry");
            theirs.database.entry_mut(id).expect("the entry").history = None;
            theirs.refresh_snapshot();
        }
        let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
        for password in ["a", "b", "c"] {
            bench.save(&mut editing, password);
        }
        let merged = if fails {
            merge_alone(&bench.doc, &theirs, Side::Local)
        } else {
            merge(&bench.doc, &theirs, Side::Local).0
        };
        bench.doc.replace_database(merged);
        bench.give_up(&mut editing);
        let after = random::looks(&bench.doc, &entry);
        let what = format!("gone elsewhere: {is_gone_elsewhere}, fails: {fails}");
        assert_eq!(after.len(), 2, "{what}");
        for (after, before) in after.into_iter().zip(before) {
            let (after, before) = (after.without_times(), before.without_times());
            assert_eq!(after.differs_in(&before), [""; 0], "{what}");
        }
    }
}

/// Something else has put the old password back, so nothing is left of the
/// edit. The next one starts from what the entry would be without it, and not
/// from the list with the tries in it: that one lacks what the entry was
/// without them. The tries stay, because this editor has never shown them.
#[test]
fn the_next_edit_starts_from_the_entry_without_the_last_one() {
    let mut bench = bench();
    let entry = bench.entry.clone();
    let mut first = bench.doc.edit_entry(&entry).expect("the entry");
    bench.save(&mut first, "mine");
    bench.doc.toggle_starred(&entry).expect("the entry");
    let notes = |it: &mut EntryDraft| it.notes = "a note".into();
    bench.doc.change_entry(&entry, notes).expect("the entry");
    let old = |it: &mut EntryDraft| it.password = "in the file".to_string().into();
    bench.doc.change_entry(&entry, old).expect("the entry");
    let versions = ["mine", "mine", "mine", "in the file"];
    assert_eq!(bench.passwords().1, versions);
    let mut second = bench.doc.edit_entry(&entry).expect("the entry");
    assert!(!second.is_unsaved(), "something is left of the edit");
    bench.save(&mut second, "another");
    let (_, versions) = bench.passwords();
    let count = |password| versions.iter().filter(|it| *it == password).count();
    assert_eq!([count("mine"), count("in the file")], [3, 3]);
}

/// Theirs is earlier than the try and so becomes a version of the entry with
/// the edit, if the vault keeps any. What no editor shows is in it as well, and
/// all of that is there again once the edit is given up.
#[test]
fn what_no_editor_shows_comes_from_the_other_side_too() {
    let theirs = [("old", Some(100)), ("theirs", Some(150))];
    let case = CASES.iter().find(|case| case.theirs == theirs);
    let case = case.expect("the case");
    for limit in [10, 0] {
        let (mut bench, mut editing, mut theirs) = Case { limit, ..*case }.begins();
        let entry = bench.entry.clone();
        let id = theirs.entry_id(&entry).expect("the entry");
        let mut other = theirs.database.entry_mut(id).expect("the entry");
        other.set_icon_custom_new(b"a picture".to_vec());
        other.override_url = Some("cmd://theirs".into());
        theirs.refresh_snapshot();
        let expected = &random::looks(&theirs, &entry)[0];
        let (merged, _) = merge(&bench.doc, &theirs, Side::Local);
        bench.doc.replace_database(merged);
        assert!(random::looks(&bench.doc, &entry)[0] != *expected);
        // Nor does any other change in between take it away.
        let root = theirs.database.root().id().to_string();
        bench.doc.create_group(&root, "Other").expect("a folder");
        bench.give_up(&mut editing);
        let is = &random::looks(&bench.doc, &entry)[0];
        assert_eq!(is.differs_in(expected), [""; 0], "room for {limit}");
    }
}

/// The entry went into the Trash in the very second it was changed elsewhere,
/// and the edit has brought it back since. The merge with the edit comes in,
/// also if the one without it should fail. Then the entry stays what it was
/// without the edit, and theirs is an earlier version, also after another try.
#[test]
fn a_merge_that_only_fails_without_the_edit_comes_in() {
    let mut bench = bench();
    let entry = bench.entry.clone();
    let opened = bench.doc.open_entry(&entry).expect("the entry");
    let folder = opened.group_id().to_string();
    let mut theirs = bench.doc.copy_without_unsaved_edits();
    bench.doc.delete_entry(&entry).expect("into the Trash");
    bench.doc.note_in_file(bench.doc.generation());
    let id = bench.doc.entry_id(&entry).expect("the entry");
    let deleted_at = bench
        .doc
        .database
        .entry(id)
        .expect("the entry")
        .times
        .clone();
    let mut other = theirs.database.entry_mut(id).expect("the entry");
    history::archive(&mut other);
    other.set_protected("Password", "theirs");
    other.times.last_modification = deleted_at.last_modification;
    theirs.refresh_snapshot();

    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    let seen = editing.in_vault().expect("opened").fields();
    let mine = EntryDraft {
        password: zeroize::Zeroizing::new("mine".into()),
        ..seen.clone()
    };
    let mut deleted = None;
    for _ in 0..2 {
        let doc = &mut bench.doc;
        let saved = doc.save_editing(&mut editing, &mine, &folder, deleted.take(), false);
        if let Ok(EditOutcome::Deleted(it)) = saved {
            deleted = Some(it);
        }
    }
    assert_eq!(bench.passwords().0, "mine");
    let merged = merge_alone(&bench.doc, &theirs, Side::Local);
    bench.doc.replace_database(merged);
    let has_theirs = |bench: &Bench, password: &str| {
        let (now, mut versions) = bench.passwords();
        versions.sort();
        versions.dedup();
        assert_eq!(now, password);
        assert_eq!(versions, ["in the file", "theirs"]);
    };
    has_theirs(&bench, "mine");
    save_anyway(&mut bench, &mut editing, "again");
    has_theirs(&bench, "again");

    bench.give_up(&mut editing);
    has_theirs(&bench, "in the file");
    let id = bench.doc.entry_id(&entry).expect("the entry");
    let parent = bench
        .doc
        .database
        .entry(id)
        .expect("the entry")
        .parent()
        .id();
    assert!(bench.doc.is_in_trash(parent), "it was there before");
}
