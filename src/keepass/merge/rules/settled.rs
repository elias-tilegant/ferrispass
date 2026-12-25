//! What a question says of everything it does not ask about.

use std::collections::BTreeMap;

use super::*;

/// A password, a note and so on, as somebody reads them.
const TEXTS: [(What, &str); 5] = [
    (What::Name, fields::TITLE),
    (What::User, fields::USERNAME),
    (What::Password, fields::PASSWORD),
    (What::Website, fields::URL),
    (What::Notes, fields::NOTES),
];

/// Whatever somebody answers, the rest is as the question has said.
fn comes_out_as_said(ours: &Database, theirs: &Database, id: EntryId) -> Question {
    let question = asked(ours, theirs, &NOBODY_KNOWS());
    let said: BTreeMap<&What, &Shown> = question
        .settled
        .iter()
        .map(|(what, shown)| (what, shown))
        .collect();
    let is_asked = |what: &What| whats(&question).contains(what);
    for side in [Side::Local, Side::Remote] {
        let merged = answered(ours, theirs, &NOBODY_KNOWS(), side);
        for (what, field) in TEXTS.iter().filter(|(what, _)| !is_asked(what)) {
            let said = said.get(what).map_or("", |shown| text(shown));
            assert_eq!(said, value(&merged, id, field), "{what:?}");
        }
        let count = merged.entry(id).expect("it").attachments().count();
        let said = said.get(&What::Attachments);
        let said = said.map_or(0, |shown| match shown {
            Shown::Attachments { count, .. } => *count,
            other => panic!("{other:?}"),
        });
        assert!(is_asked(&What::Attachments) || said == count, "{said}");
    }
    question
}

/// The later version of the other side replaces this one, and nothing says
/// which of two moves was last.
#[test]
fn what_the_other_side_wins_by_time_is_shown_with_a_question_about_the_folder() {
    let (mut base, id) = vault();
    let homes = ["Home", "Bank"].map(|name| {
        let mut root = base.root_mut();
        let mut folder = root.add_group();
        folder.name = name.into();
        folder.id()
    });
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 1, fields::NOTES, "ours");
    set(&mut theirs, id, 2, fields::TITLE, "theirs");
    set(&mut theirs, id, 3, fields::NOTES, "theirs");
    set(&mut theirs, id, 4, fields::URL, "https://example.com");
    for (db, to) in [&mut ours, &mut theirs].into_iter().zip(homes) {
        let mut entry = db.entry_mut(id).expect("it");
        entry.move_to(to).expect("a folder");
        entry.times.location_changed = Some(at(5));
    }
    for (ours, theirs) in [(&ours, &theirs), (&theirs, &ours)] {
        let question = comes_out_as_said(ours, theirs, id);
        assert_eq!(whats(&question), [What::Folder]);
        // Also the time of the move of the version that was replaced.
        let merged = answered(ours, theirs, &NOBODY_KNOWS(), Side::Local);
        let entry = merged.entry(id).expect("it");
        let mut earlier = history::newest_first(&entry);
        let replaced = earlier.find(|version| version.get(fields::NOTES) == Some("ours"));
        let moved = replaced.expect("the note").times.location_changed;
        assert_eq!(moved, Some(at(5)));
    }
}

/// Attachments of both sides come together, and what one of them has removed
/// goes.
#[test]
fn the_attachments_of_both_sides_are_counted() {
    let (mut base, id) = vault();
    let attach = |db: &mut Database, minute, name: &str| {
        let mut entry = db.entry_mut(id).expect("it");
        history::archive(&mut entry);
        entry.add_attachment(name, Value::unprotected(name.as_bytes().to_vec()));
        entry.times.last_modification = Some(at(minute));
    };
    attach(&mut base, 1, "shared");
    attach(&mut base, 1, "removed");
    let (mut ours, mut theirs) = (base.clone(), base);
    attach(&mut ours, 2, "ours");
    attach(&mut theirs, 2, "theirs");
    attach(&mut theirs, 2, "theirs too");
    change(&mut theirs, id, 3, |_| {});
    let mut entry = theirs.entry_mut(id).expect("it");
    entry.remove_attachment_by_name("removed");
    drop(entry);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    let question = comes_out_as_said(&ours, &theirs, id);
    assert_eq!(whats(&question), [What::Password]);
}

/// Another program has left the time out here, and somebody has answered there
/// in this second. The library takes a time that is missing for the one of now,
/// and refuses two versions of one time.
#[test]
fn a_time_that_is_missing_does_not_stop_the_merge() {
    let (mut ours, id) = vault();
    let mut theirs = ours.clone();
    let mut entry = ours.entry_mut(id).expect("it");
    entry.times.last_modification = None;
    drop(entry);
    let mut entry = theirs.entry_mut(id).expect("it");
    let item = CustomDataItem {
        value: Some(CustomDataValue::String("took 1 against 2".into())),
        last_modification_time: None,
    };
    entry.custom_data.insert("FerrisPass.Answer.3".into(), item);
    drop(entry);
    for ahead in [0, 1, 0, 1] {
        let now = Times::now() + TimeDelta::seconds(ahead);
        let mut entry = theirs.entry_mut(id).expect("it");
        entry.times.last_modification = Some(now);
        drop(entry);
        let report = diff(&ours, &theirs);
        assert_eq!(report.questions(), []);
        let merged = apply(&ours, &theirs, &Answers::default(), &report).expect("the merge");
        assert_eq!(
            merged.entry(id).expect("it").times.last_modification,
            Some(now)
        );
    }
}
