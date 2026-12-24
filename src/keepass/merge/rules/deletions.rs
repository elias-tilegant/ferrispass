//! What a deletion counts for: the versions it knew and the place it knew. One
//! test for each way in which its time alone does not say it.

use super::*;

/// Three devices that never meet, only through one file. Everyone takes it in,
/// one after the other, until a whole round changes nothing.
fn come_to_rest(mut file: Database, macs: [Database; 3], knows_together: bool) -> Database {
    let mut macs = macs.map(|db| (db, Known::default()));
    for round in 0..8 {
        let mut has_changed = false;
        for (at, (db, known)) in macs.iter_mut().enumerate() {
            let minute = 100 + round * 60 + at as i64 * 15;
            let _clock = At::minute(minute);
            let report = compare(db, &file, known);
            assert_eq!(report.questions(), [], "{round}, {at}");
            let merged = apply(db, &file, &Answers::default(), &report).expect("the merge");
            has_changed |= report.has_local_contribution();
            (*db, file) = (merged.clone(), merged);
            if knows_together {
                known.together = Some(super::at(minute));
            }
        }
        if !has_changed {
            return file;
        }
    }
    panic!("they never come to rest");
}

/// The first device deletes for good what lies in the trash of all three, and
/// has never heard of a note the second one has. The third has only what was
/// deleted.
fn emptied_without_knowing(limit: isize) -> ([Database; 3], EntryId) {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(limit);
    let bin = trash(&base);
    relocate(&mut base, id, 4, bin);
    let (mut second, mut third) = (base.clone(), base);
    set(&mut second, id, 5, fields::NOTES, "never sent");
    set(&mut third, id, 9, fields::NOTES, "sent");
    let mut first = third.clone();
    delete_for_good(&mut first, id, 10);
    ([first, second, third], id)
}

fn notes_that_it_has_stayed(db: &Database, id: EntryId) -> Vec<String> {
    let entry = db.entry(id).expect("the entry");
    let keys = entry.custom_data.keys();
    let mut notes: Vec<String> = keys
        .filter_map(|key| Some(key.strip_prefix("FerrisPass.Stayed.")?.to_string()))
        .collect();
    notes.sort_unstable();
    notes
}

fn stay(db: &mut Database, id: EntryId, minute: i64) {
    let key = format!("FerrisPass.Stayed.{}", at(minute).and_utc().timestamp());
    let item = CustomDataItem {
        value: Some(CustomDataValue::String("in the trash".into())),
        last_modification_time: None,
    };
    let mut entry = db.entry_mut(id).expect("the entry");
    entry.custom_data.insert(key, item);
}

/// The version it did not know can be gone everywhere, if the vault keeps
/// none. So it is written down that the entry has stayed.
#[test]
fn what_a_deletion_never_knew_stays_in_the_trash_and_everybody_comes_to_rest() {
    for limit in [10, 2, 1, 0] {
        for knows_together in [false, true] {
            let ([first, second, third], id) = emptied_without_knowing(limit);
            let file = first.clone();
            let rest = come_to_rest(file, [second, third, first], knows_together);
            let entry = rest.entry(id);
            let above = entry.map(|entry| entry.parent().id());
            assert_eq!(above, Some(trash(&rest)), "{limit}, {knows_together}");
            let times = [at(10).and_utc().timestamp().to_string()];
            assert_eq!(notes_that_it_has_stayed(&rest, id), times);
        }
    }
}

/// Whoever deletes it afterwards has seen what had stayed. That holds for the
/// device that had the unknown version and for the one that never had it.
#[test]
fn what_has_stayed_goes_with_the_next_deletion() {
    for limit in [10, 0] {
        let ([first, second, third], id) = emptied_without_knowing(limit);
        let macs = [first.clone(), second.clone()];
        let rest = come_to_rest(first.clone(), [second, third, first], false);
        let [had_not, had] = macs.map(|mac| without_a_word(&mac, &rest, id));
        for (empties, takes_in) in [(&had, &had_not), (&had_not, &had)] {
            let mut emptied = empties.clone();
            delete_for_good(&mut emptied, id, 2_000);
            let gone = without_a_word(takes_in, &emptied, id);
            assert!(gone.entry(id).is_none(), "{limit}");
        }
    }
}

/// The deletion of that time and no other one, also not an earlier one: a
/// clock can have been ahead.
#[test]
fn what_has_stayed_is_about_one_deletion() {
    for (minute, stays) in [(10, true), (9, false), (11, false), (5_000, false)] {
        let ([first, _, mut third], id) = emptied_without_knowing(10);
        stay(&mut third, id, minute);
        let merged = without_a_word(&third, &first, id);
        assert_eq!(merged.entry(id).is_some(), stays, "{minute}");
    }
}

/// It counts in the trash only. Somebody who has taken it out is asked, and
/// what nobody has touched goes.
#[test]
fn outside_the_trash_nothing_has_stayed() {
    let ([first, _, mut third], id) = emptied_without_knowing(10);
    stay(&mut third, id, 10);
    let root = third.root().id();
    relocate(&mut third, id, 11, root);
    let question = asked(&third, &first, &Known::default());
    assert!(question.deleted.is_some());

    let (mut base, id) = vault();
    let mut ours = base.clone();
    delete_for_good(&mut base, id, 7);
    stay(&mut ours, id, 7);
    assert!(without_a_word(&ours, &base, id).entry(id).is_none());
}

/// They take no place away from the answers, and go with what they are about.
/// Whoever can write the file can only keep something in the trash with them.
#[test]
fn invented_notes_cost_nothing() {
    let ([first, mut second, _], id) = emptied_without_knowing(10);
    let answers = |db: &Database| {
        let entry = db.entry(id).expect("the entry");
        let keys = entry.custom_data.keys();
        let answers = keys.filter(|key| key.starts_with("FerrisPass.Answer."));
        answers.count()
    };
    let mut entry = second.entry_mut(id).expect("the entry");
    let item = |text: &str| CustomDataItem {
        value: Some(CustomDataValue::String(text.into())),
        last_modification_time: None,
    };
    for at in 1..=1_000 {
        let key = format!("FerrisPass.Stayed.{at}");
        entry.custom_data.insert(key, item("gone 1 kept 2 took 3"));
    }
    for at in ["never", "", "-5", "99999999999999999999"] {
        let key = format!("FerrisPass.Stayed.{at}");
        entry.custom_data.insert(key, item("in the trash"));
    }
    let far = format!("FerrisPass.Stayed.{}", i64::MAX);
    entry.custom_data.insert(far, item("in the trash"));
    for at in 1..=5 {
        let key = format!("FerrisPass.Answer.{at}");
        entry.custom_data.insert(key, item("took 1 against 2"));
    }
    let before = value(&second, id, fields::NOTES);
    let merged = without_a_word(&second, &first, id);
    assert_eq!(value(&merged, id, fields::NOTES), before);
    assert_eq!(answers(&merged), 5);
    let times = [at(10).and_utc().timestamp().to_string()];
    assert_eq!(notes_that_it_has_stayed(&merged, id), times);
}

fn relocate_folder(db: &mut Database, id: GroupId, minute: i64, to: GroupId) {
    let mut folder = db.group_mut(id).expect("the folder");
    folder.move_to(to).expect("the move");
    folder.times.location_changed = Some(at(minute));
}

/// The place of an entry is the folder it is in, and where that one is. Two
/// devices have the folder in the trash. One deletes the entry there, and the
/// other one takes the folder out.
#[test]
fn an_entry_whose_folder_was_taken_out_of_the_trash_is_asked_about() {
    let (never_heard, id) = vault();
    let work = folder(&never_heard, "Work");
    let mut base = never_heard.clone();
    let (bin, root) = (trash(&base), base.root().id());
    relocate_folder(&mut base, work, 4, bin);
    let (mut ours, mut gone) = (base.clone(), base);
    relocate_folder(&mut ours, work, 6, root);
    delete_for_good(&mut gone, id, 8);
    let question = asked(&ours, &gone, &Known::default());
    assert_eq!(question.thing, Thing::Entry(id.uuid()));
    let deletion = question.deleted.expect("a deletion");
    assert_eq!((deletion.is_changed, deletion.is_moved), (false, true));
    // Who has never heard of the trash has not taken anything out of it.
    assert!(without_a_word(&never_heard, &gone, id).entry(id).is_none());
}

/// Taken out of the trash on a device that was offline. It is older than the
/// last exchange of the one that deleted it, and arrives after it.
#[test]
fn what_was_taken_out_before_the_last_exchange_and_sent_after_it_is_asked_about() {
    let (mut base, id) = vault();
    let (bin, work) = (trash(&base), folder(&base, "Work"));
    relocate(&mut base, id, 4, bin);
    let (mut ours, mut gone) = (base.clone(), base.clone());
    relocate(&mut ours, id, 20, work);
    delete_for_good(&mut gone, id, 61);
    let known = Known {
        together: Some(at(60)),
        ..Known::default()
    };
    let report = compare(&gone, &ours, &known);
    assert_eq!(report.questions().len(), 1);
    assert!(report.questions()[0].deleted.is_some());
    // Where it was before the trash was known, although no version says so.
    let (mut before, id) = vault();
    let (bin, root) = (trash(&before), before.root().id());
    relocate(&mut before, id, 3, root);
    let mut gone = before.clone();
    relocate(&mut gone, id, 58, bin);
    delete_for_good(&mut gone, id, 61);
    assert_eq!(compare(&gone, &before, &known).questions(), []);
}
