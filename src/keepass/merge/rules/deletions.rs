//! What a deletion counts for: the versions it knew and the place it knew. One
//! test for each way in which its time alone does not say it.

use super::*;

/// Three devices that never meet, only through one file. Everyone takes it in,
/// one after the other, until a whole round changes nothing.
pub(super) fn come_to_rest(
    mut file: Database,
    macs: [Database; 3],
    knows_together: bool,
) -> Database {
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

pub(super) fn notes_that_it_has_stayed(db: &Database, id: EntryId) -> Vec<String> {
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

/// The same, moved before by a clock that was ahead. The device that deletes
/// it does not believe that time and has kept its own. One of its versions has
/// the other one.
#[test]
fn an_entry_moved_by_a_clock_ahead_is_asked_about_if_its_folder_was_taken_out() {
    let (mut never_heard, id) = vault();
    let work = folder(&never_heard, "Work");
    let moved_at = |db: &mut Database, minute| {
        let mut entry = db.entry_mut(id).expect("it");
        entry.times.location_changed = Some(at(minute));
    };
    moved_at(&mut never_heard, FAR_AHEAD);
    set(&mut never_heard, id, 3, fields::NOTES, "a note");
    let mut base = never_heard.clone();
    let (bin, root) = (trash(&base), base.root().id());
    relocate_folder(&mut base, work, 4, bin);
    let (mut ours, mut gone) = (base.clone(), base);
    relocate_folder(&mut ours, work, 6, root);
    moved_at(&mut gone, 1);
    delete_for_good(&mut gone, id, 8);
    let question = asked(&ours, &gone, &Known::default());
    assert!(question.deleted.is_some_and(|deletion| deletion.is_moved));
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

/// A folder with everything in it, as the vault does it.
pub(super) fn delete_folder_for_good(db: &mut Database, id: GroupId, minute: i64) {
    let folder = db.group(id).expect("the folder");
    let mut records = vec![(id.uuid(), deleted::Record::of_folder(&folder, at(minute)))];
    let entries: Vec<EntryId> = folder.entries().map(|entry| entry.id()).collect();
    for entry in entries {
        let record = deleted::Record::of_entry(&db.entry(entry).expect("it"), at(minute));
        records.push((entry.uuid(), record.with_its_folder()));
        delete_elsewhere(db, entry, minute);
    }
    db.group_mut(id).expect("the folder").remove();
    db.deleted_objects.insert(id.uuid(), Some(at(minute)));
    deleted::note(db, records);
}

/// Two devices have a folder in the trash. One empties the trash, and the other
/// one has taken the folder out. Also if a clock that was ahead has thrown it
/// away, so that the time of that is later than the one of the rescue: that
/// time has not come yet, or it has and the deletion has an earlier one.
#[test]
fn a_folder_that_was_taken_out_does_not_go_when_the_trash_is_emptied() {
    for (thrown_away, emptied, now) in [
        (4, 8, 20),
        (FAR_AHEAD, 8, 20),
        (FAR_AHEAD, FAR_AHEAD + 2, 20),
        (FAR_AHEAD, 8, 2 * FAR_AHEAD),
    ] {
        let _clock = At::minute(now);
        let (mut base, id) = vault();
        let work = folder(&base, "Work");
        let (bin, root) = (trash(&base), base.root().id());
        relocate_folder(&mut base, work, thrown_away, bin);
        let (mut ours, mut gone) = (base.clone(), base);
        relocate_folder(&mut ours, work, 6, root);
        delete_folder_for_good(&mut gone, work, emptied);
        let question = asked(&ours, &gone, &NOBODY_KNOWS());
        assert_eq!(question.thing, Thing::Folder(work.uuid()));
        let deletion = question.deleted.expect("a deletion");
        assert!(deletion.is_moved && deletion.entries == 1);
        let merged = answered(&ours, &gone, &NOBODY_KNOWS(), Side::Local);
        let above = |id| merged.group(id).expect("it").parent().map(|it| it.id());
        assert_eq!(merged.entry(id).expect("it").parent().id(), work);
        assert_eq!(above(work), Some(root));
    }
}

/// A clock that is far ahead has thrown a folder away there, and somebody here
/// has said that it stays where it is. An entry that was deleted there together
/// with the folder is in one that stays, also once that time has come.
#[test]
fn an_entry_in_a_folder_somebody_has_kept_is_asked_about() {
    let (ours, id) = vault();
    let (work, bin) = (folder(&ours, "Work"), trash(&ours));
    let mut gone = ours.clone();
    relocate_folder(&mut gone, work, FAR_AHEAD, bin);
    let kept = {
        let _clock = At::minute(10);
        answered(&ours, &gone, &NOBODY_KNOWS(), Side::Local)
    };
    let record = deleted::Record::of_entry(&gone.entry(id).expect("it"), at(20));
    delete_elsewhere(&mut gone, id, 20);
    deleted::note(&mut gone, [(id.uuid(), record.with_its_folder())]);
    let _clock = At::minute(2 * FAR_AHEAD);
    assert!(asked(&kept, &gone, &NOBODY_KNOWS()).deleted.is_some());
}

/// Taken out of a folder by a program that does not date a move. The folder was
/// deleted for good without the trash. Or it was thrown away and taken out
/// again as well, and there is nothing in the trash any more.
#[test]
fn what_was_taken_out_of_a_folder_does_not_go_with_it() {
    for is_thrown_away in [false, true] {
        let (mut base, id) = vault();
        let (bin, root, work) = (trash(&base), base.root().id(), folder(&base, "Work"));
        if is_thrown_away {
            relocate_folder(&mut base, work, 4, bin);
        }
        let (mut ours, mut gone) = (base.clone(), base);
        ours.entry_mut(id).expect("it").move_to(root).expect("it");
        if is_thrown_away {
            relocate_folder(&mut ours, work, 5, root);
            set(&mut ours, id, 6, fields::PASSWORD, "first");
        }
        delete_folder_for_good(&mut gone, work, 8);
        let report = diff(&ours, &gone);
        let questions = report.questions().iter();
        let about_it: Vec<_> = questions
            .filter(|question| question.thing == Thing::Entry(id.uuid()))
            .collect();
        assert_eq!(about_it.len(), 1, "{is_thrown_away}");
        assert!(about_it[0].deleted.expect("a deletion").is_moved);
        let kept = answered(&ours, &gone, &Known::default(), Side::Local);
        assert_eq!(kept.entry(id).expect("it").parent().id(), root);
    }
}

/// One has decided to keep it and one that it goes, each on a device of its
/// own. Neither wins by its clock, and nothing is in the trash of a vault that
/// has none.
#[test]
fn to_keep_it_and_to_delete_it_are_asked_about() {
    for has_a_trash in [true, false] {
        for keeps_first in [true, false] {
            let (mut base, id) = vault();
            base.meta.recyclebin_enabled = Some(has_a_trash);
            let mut gone = base.clone();
            set(&mut base, id, 5, fields::PASSWORD, "second");
            delete_for_good(&mut gone, id, 8);
            let (first, second) = if keeps_first {
                (Side::Local, Side::Remote)
            } else {
                (Side::Remote, Side::Local)
            };
            let decided = [(20, first), (30, second)].map(|(minute, side)| {
                let _clock = At::minute(minute);
                (side, answered(&base, &gone, &Known::default(), side))
            });
            let of = |wanted: Side| {
                let mut every = decided.iter();
                &every.find(|(side, _)| *side == wanted).expect("one").1
            };
            let (kept, went) = (of(Side::Local), of(Side::Remote));
            let _clock = At::minute(40);
            let question = asked(kept, went, &Known::default());
            assert_eq!(question.deleted.is_some(), !has_a_trash);
            for side in [Side::Local, Side::Remote] {
                let _clock = At::minute(50);
                let merged = answered(kept, went, &Known::default(), side);
                for before in [kept, went] {
                    assert_eq!(diff(&merged, before).questions(), [], "{side:?}");
                }
                let is_there = merged.entry(id).is_some();
                assert_eq!(is_there, has_a_trash || side == Side::Local);
            }
        }
    }
}

/// The other side has turned the trash off. The question says what happens
/// then, and that is what happens.
#[test]
fn a_question_says_whether_it_goes_to_the_trash_or_for_good() {
    for (turned, is_on_here) in [(5, true), (5, false), (-5, true)] {
        let (mut ours, id) = vault();
        let mut gone = ours.clone();
        ours.meta.recyclebin_enabled = Some(is_on_here);
        gone.meta.recyclebin_enabled = Some(!is_on_here);
        gone.meta.recyclebin_changed = Some(at(turned));
        set(&mut ours, id, 6, fields::PASSWORD, "second");
        delete_for_good(&mut gone, id, 8);
        let question = asked(&ours, &gone, &Known::default());
        let deletion = question.deleted.expect("a deletion");
        let merged = answered(&ours, &gone, &Known::default(), Side::Remote);
        assert_eq!(deletion.to_trash, merged.entry(id).is_some(), "{turned}");
        assert_eq!(deletion.to_trash, is_on_here == (turned < 0));
    }
}

/// Moved by a device whose clock is a day ahead, and deleted by one that knew
/// where it was. The later time does not bring it back.
#[test]
fn a_move_the_deletion_knew_does_not_save_an_entry() {
    let ahead = 5 * 24 * 60;
    for changed in [0, ahead] {
        let (mut base, id) = vault();
        let root = base.root().id();
        let mut entry = base.entry_mut(id).expect("it");
        entry.move_to(root).expect("it");
        entry.times.last_modification = Some(at(changed));
        entry.times.location_changed = Some(at(ahead + 5));
        let mut gone = base.clone();
        delete_for_good(&mut gone, id, 10);
        assert!(without_a_word(&base, &gone, id).entry(id).is_none());
    }
}

/// Everything up to the epoch says nothing. So nobody has the later one of two
/// such times, and a password is asked about.
#[test]
fn times_up_to_the_epoch_say_nothing() {
    let time = |seconds| chrono::DateTime::from_timestamp(seconds, 0).map(|it| it.naive_utc());
    let years = 365 * 24 * 60 * 60;
    for [before, after] in [[-2 * years, -years], [-years, 0], [0, 0]] {
        let (mut base, id) = vault();
        base.entry_mut(id).expect("it").times.last_modification = time(before);
        let mut ours = base.clone();
        set(&mut ours, id, 0, fields::PASSWORD, "second");
        ours.entry_mut(id).expect("it").times.last_modification = time(after);
        for (here, there, side) in [(&ours, &base, Side::Local), (&base, &ours, Side::Remote)] {
            let report = diff(here, there);
            assert_eq!(report.questions().len(), 1, "{before} {after}");
            let merged = answered(here, there, &Known::default(), side);
            assert_eq!(value(&merged, id, fields::PASSWORD), "second");
            let changed = merged.entry(id).expect("it").times.last_modification;
            assert!(changed > time(0), "it has a time now");
        }
    }
}

/// Somebody agrees that a folder goes for good. Each thing in it is deleted
/// after all times it has, or a device with the later time brings it back. A
/// time nobody believes does not hide one that is a few minutes ahead.
#[test]
fn everything_in_a_folder_is_deleted_after_its_own_times() {
    for has_a_trash in [false, true] {
        let (mut base, id) = vault();
        base.meta.recyclebin_enabled = Some(has_a_trash);
        let work = folder(&base, "Work");
        let inner = base.group_mut(work).expect("it").add_group().id();
        let (now, soon) = (4 * 24 * 60, 4 * 24 * 60 + 5);
        let _clock = At::minute(now);
        let mut gone = base.clone();
        gone.group_mut(work).expect("it").remove();
        for id in [id.uuid(), work.uuid(), inner.uuid()] {
            gone.deleted_objects.insert(id, Some(at(10)));
        }
        base.group_mut(inner).expect("it").times.location_changed = Some(at(soon));
        base.group_mut(inner).expect("it").times.last_modification = Some(at(soon));
        let mut outer = base.group_mut(work).expect("it");
        outer.times.last_modification = Some(at(now + 24 * 60));
        outer.times.location_changed = Some(at(soon));
        set(&mut base, id, soon, fields::NOTES, "a note");
        let known = Known::new(Some(at(3)), []);
        let merged = answered(&base, &gone, &known, Side::Remote);
        if has_a_trash {
            let above = merged.group(work).expect("it");
            assert!(above.times.location_changed > Some(at(soon)));
            assert_eq!(above.parent().expect("a folder").id(), trash(&merged));
        } else {
            for id in [id.uuid(), work.uuid(), inner.uuid()] {
                let deleted = merged.deleted_objects.get(&id).copied().flatten();
                assert!(deleted > Some(at(soon)), "{deleted:?}");
            }
        }
        // Who still has it as it was takes that over.
        let report = compare(&base, &merged, &known);
        assert_eq!(report.questions(), []);
        let there = apply(&base, &merged, &Answers::default(), &report).expect("the merge");
        let above = there.entry(id).map(|entry| entry.parent().id());
        assert_eq!(above, has_a_trash.then_some(work));
        let is_away = there.group(work).is_none_or(|folder| {
            let above = folder.parent().map(|above| above.id());
            above == Some(trash(&there))
        });
        assert!(is_away);
    }
}

/// Taken out of the trash long before, and thrown away again. Both sides know of
/// the first, so nobody has to be asked.
#[test]
fn what_the_deletion_knew_is_not_asked_about() {
    let (mut base, id) = vault();
    let (bin, root) = (trash(&base), base.root().id());
    relocate(&mut base, id, 1, bin);
    relocate(&mut base, id, 2, root);
    for is_thrown_away in [false, true] {
        let mut gone = base.clone();
        if is_thrown_away {
            relocate(&mut gone, id, 7, bin);
        }
        delete_for_good(&mut gone, id, 8);
        assert!(without_a_word(&base, &gone, id).entry(id).is_none());
    }
}

/// A deletion names what it knew. Whatever it does not name is asked about, also
/// if it is older than the last exchange: another program can have put a file
/// there since that has never heard of it.
#[test]
fn what_a_deletion_does_not_name_is_asked_about() {
    let is_asked = |ours: &Database, gone: &Database| {
        for together in [None, Some(at(9))] {
            let known = Known {
                together,
                ..Known::default()
            };
            for (here, there) in [(ours, gone), (gone, ours)] {
                assert!(asked(here, there, &known).deleted.is_some());
            }
        }
    };
    // In the trash on both sides, and taken out of it by that program.
    let (mut base, id) = vault();
    let (bin, root) = (trash(&base), base.root().id());
    relocate(&mut base, id, 1, bin);
    let (mut ours, mut gone) = (base.clone(), base);
    relocate(&mut ours, id, 5, root);
    delete_for_good(&mut gone, id, 8);
    is_asked(&ours, &gone);
    // KeePassXC dates a move and leaves no version of it. So nothing says any
    // more where the entry was before that.
    let (base, id) = vault();
    let mut gone = base.clone();
    let mut entry = gone.entry_mut(id).expect("it");
    entry.move_to(trash(&base)).expect("the trash");
    entry.times.location_changed = Some(at(5));
    delete_for_good(&mut gone, id, 8);
    is_asked(&base, &gone);
}

/// The vault keeps ten versions. Entries were changed more often than that and
/// deleted, all between two syncs. No version is left there that the other Mac
/// has, and it is asked about each of them.
#[test]
fn an_entry_that_was_changed_very_often_before_it_was_deleted_is_asked_about() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(10);
    let (work, bin) = (folder(&base, "Work"), trash(&base));
    let mut entries = vec![id];
    for _ in 0..4 {
        let mut folder = base.group_mut(work).expect("the folder");
        let mut entry = folder.add_entry();
        entry.times.last_modification = Some(at(0));
        entry.times.location_changed = Some(at(0));
        entries.push(entry.id());
    }
    for (changes, questions) in [(9, 0), (11, 1)] {
        let change = |db: &mut Database, id| {
            for minute in 1..=changes {
                set(db, id, minute, fields::NOTES, &format!("note {minute}"));
            }
        };
        let mut gone = base.clone();
        change(&mut gone, id);
        relocate(&mut gone, id, 20, bin);
        delete_for_good(&mut gone, id, 21);
        let known = Known::new(Some(at(0)), []);
        assert_eq!(compare(&base, &gone, &known).questions().len(), questions);

        // With their folder. That one is known, so nobody is asked about it.
        let mut gone = base.clone();
        for id in &entries {
            change(&mut gone, *id);
        }
        relocate_folder(&mut gone, work, 20, bin);
        delete_folder_for_good(&mut gone, work, 21);
        let report = compare(&base, &gone, &known);
        let is_entry = |one: &&Question| matches!(one.thing, Thing::Entry(_));
        let about_entries = report.questions().iter().filter(is_entry).count();
        assert_eq!(about_entries, questions * entries.len());
        assert_eq!(about_entries, report.questions().len());
    }
}

/// The other device had both passwords, took one and deleted the entry then. It
/// says so by a time. If both were made in one second, that is the time of its
/// own as well, and it can have never seen this one.
#[test]
fn what_is_open_here_is_asked_about_although_the_deletion_names_it() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    let mut known = Known::default();
    known.keep(&compare(&ours, &theirs, &known), &Answers::default());
    let mut gone = answered(&theirs, &ours, &Known::default(), Side::Local);
    delete_for_good(&mut gone, id, 30);
    assert_eq!(diff(&ours, &gone).questions(), []);
    assert!(asked(&ours, &gone, &known).deleted.is_some());
}

/// Another program has deleted it, after somebody else has only moved it.
#[test]
fn a_move_since_the_last_exchange_is_asked_about_when_nothing_says_what_was_known() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    let root = ours.root().id();
    let mut entry = ours.entry_mut(id).expect("it");
    entry.move_to(root).expect("a folder");
    entry.times.location_changed = Some(at(5));
    delete_elsewhere(&mut theirs, id, 7);
    let known = |minute| Known {
        together: Some(at(minute)),
        ..Known::default()
    };
    assert!(asked(&ours, &theirs, &known(2)).deleted.is_some());
    assert_eq!(compare(&ours, &theirs, &known(6)).questions(), []);

    // Moved after it was deleted: it stays where it is now.
    let mut entry = ours.entry_mut(id).expect("it");
    entry.times.location_changed = Some(at(9));
    for known in [Known::default(), known(10)] {
        let report = compare(&ours, &theirs, &known);
        assert_eq!(report.questions(), []);
        let merged = apply(&ours, &theirs, &Answers::default(), &report).expect("the merge");
        assert_eq!(merged.entry(id).expect("it").parent().id(), root);
        assert!(report.has_local_contribution(), "it goes back there");
    }
}

/// The clock of the Mac that has changed it can be behind the one that dated
/// the last exchange.
#[test]
fn a_change_by_a_clock_that_is_behind_is_not_deleted_without_a_word() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_elsewhere(&mut ours, id, 40);
    set(&mut theirs, id, 25, fields::PASSWORD, "new");
    let known = |minute| Known {
        together: Some(at(minute)),
        ..Known::default()
    };
    let is_asked = |known: Known| {
        let report = compare(&ours, &theirs, &known);
        !report.questions().is_empty()
    };
    assert!(is_asked(known(30)));
    assert!(!is_asked(known(36)));
}

/// They would push all the others out.
#[test]
fn a_record_with_a_time_no_calendar_has_counts_for_nothing() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    delete_for_good(&mut theirs, id, 7);
    for at in 0..1_000 {
        let key = format!("FerrisPass.Deleted.{}.{}", id.uuid(), i64::MAX - at);
        let item = CustomDataItem {
            value: Some(CustomDataValue::String("version 1 moved 1".into())),
            last_modification_time: None,
        };
        theirs.meta.custom_data.insert(key, item);
    }
    let merged = answered(&ours, &theirs, &Known::default(), Side::Local);
    let real = format!(
        "FerrisPass.Deleted.{}.{}",
        id.uuid(),
        at(7).and_utc().timestamp()
    );
    assert!(merged.meta.custom_data.contains_key(&real));
}

/// One has kept a folder that was deleted elsewhere, another one has agreed to
/// that. Those are two opposite answers, as with an entry.
#[test]
fn to_keep_a_folder_and_to_delete_it_are_asked_about() {
    let (mut base, id) = vault();
    let (bin, work, root) = (trash(&base), folder(&base, "Work"), base.root().id());
    base.entry_mut(id).expect("it").move_to(root).expect("it");
    let to = base.root_mut().add_group().id();
    let mut it = base.group_mut(to).expect("it");
    it.times.last_modification = Some(at(0));
    it.times.location_changed = Some(at(0));
    let mut gone = base.clone();
    let record = deleted::Record::of_folder(&gone.group(work).expect("it"), at(8));
    gone.group_mut(work).expect("it").remove();
    gone.deleted_objects.insert(work.uuid(), Some(at(8)));
    deleted::note(&mut gone, [(work.uuid(), record)]);
    let mut folder = base.group_mut(work).expect("it");
    folder.move_to(to).expect("it");
    folder.times.location_changed = Some(at(5));
    let question = asked(&base, &gone, &Known::default());
    assert!(question.deleted.is_some());
    let [kept, went] = [(20, Side::Local), (30, Side::Remote)].map(|(minute, side)| {
        let _clock = At::minute(minute);
        answered(&base, &gone, &Known::default(), side)
    });
    let above = |db: &Database| {
        let folder = db.group(work).expect("the folder");
        folder.parent().expect("a folder").id()
    };
    assert_eq!([above(&kept), above(&went)], [to, bin]);
    let _clock = At::minute(40);
    let question = asked(&kept, &went, &Known::default());
    assert_eq!(question.thing, Thing::Folder(work.uuid()));
}

/// Not the same as something the deletion knew, only because the last version
/// before it holds the same. That one can have been made here as well.
#[test]
fn an_entry_without_a_time_is_never_one_the_deletion_knew() {
    let (mut base, id) = vault();
    base.entry_mut(id).expect("it").times.last_modification = None;
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    for _ in 0..2 {
        change(&mut ours, id, 6, |_| {});
        ours.entry_mut(id).expect("it").times.last_modification = None;
    }
    delete_for_good(&mut theirs, id, 10);
    assert!(diff(&ours, &theirs).questions()[0].deleted.is_some());
}

/// Nobody believes the time of the deletion, and nobody knows when the two were
/// last the same. So nothing says that the new password was known there.
#[test]
fn a_deletion_with_a_time_far_ahead_and_no_record_is_asked_about() {
    let _clock = At::minute(20);
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    delete_elsewhere(&mut theirs, id, 40);
    assert!(asked(&ours, &theirs, &NOBODY_KNOWS()).deleted.is_some());

    let known = |minute| Known {
        together: Some(at(minute)),
        ..Known::default()
    };
    assert!(asked(&ours, &theirs, &known(4)).deleted.is_some());
    let report = compare(&ours, &theirs, &known(6));
    assert_eq!(report.questions(), []);
    let merged = apply(&ours, &theirs, &Answers::default(), &report).expect("the merge");
    assert!(merged.entry(id).is_none(), "it was known at the exchange");
}

fn only_entry(db: &Database) -> EntryId {
    db.iter_all_entries().next().expect("an entry").id()
}

/// As KeePassXC does it: only the move has a time.
fn only_move(db: &mut Database, id: EntryId, minute: i64, to: GroupId) {
    let mut entry = db.entry_mut(id).expect("the entry");
    entry.move_to(to).expect("a folder");
    entry.times.location_changed = Some(at(minute));
}

/// The deletion knew a move of that second and no change, or the other way
/// round.
#[test]
fn a_change_in_the_second_of_a_move_there_is_not_known() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    let bin = trash(&theirs);
    only_move(&mut theirs, id, 5, bin);
    delete_for_good(&mut theirs, id, 10);
    assert!(asked(&ours, &theirs, &NOBODY_KNOWS()).deleted.is_some());

    let (mut ours, mut theirs) = (base.clone(), base);
    let root = ours.root().id();
    only_move(&mut ours, id, 5, root);
    set(&mut theirs, id, 5, fields::PASSWORD, "second");
    delete_for_good(&mut theirs, id, 10);
    assert!(asked(&ours, &theirs, &NOBODY_KNOWS()).deleted.is_some());
}

/// This app makes a version of a move, so its second is that of a version too.
/// A password that was changed here in it is not the one the deletion knew,
/// also if something was changed or moved there after that.
#[test]
fn a_password_from_the_second_of_a_move_there_is_not_known() {
    let (base, id) = vault();
    let (work, root, bin) = (folder(&base, "Work"), base.root().id(), trash(&base));
    let mut ours = base.clone();
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    let mut moved = base.clone();
    relocate(&mut moved, id, 5, root);
    let mut thrown = base.clone();
    relocate(&mut thrown, id, 5, bin);
    let mut noted = moved.clone();
    set(&mut noted, id, 6, fields::NOTES, "later");
    let mut moved_on = moved.clone();
    relocate(&mut moved_on, id, 6, work);
    // Also at once: this app dates a deletion a second later, and another one
    // may give it the time of the move.
    for (there, minute) in [
        (&moved, 5),
        (&moved, 8),
        (&thrown, 5),
        (&thrown, 8),
        (&noted, 8),
        (&moved_on, 8),
    ] {
        let mut gone = there.clone();
        delete_for_good(&mut gone, id, minute);
        assert!(asked(&ours, &gone, &NOBODY_KNOWS()).deleted.is_some());
        // Without that password it goes, from where it was and from where it
        // has been moved to.
        for knew in [&base, there] {
            assert!(without_a_word(knew, &gone, id).entry(id).is_none());
        }
    }
}

/// The same if it has been thrown away here since. Nobody is asked about that,
/// and the password stays.
#[test]
fn a_password_from_the_second_of_a_move_there_stays_in_the_trash() {
    let (base, id) = vault();
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    let bin = trash(&ours);
    relocate(&mut ours, id, 6, bin);
    let root = gone.root().id();
    relocate(&mut gone, id, 5, root);
    delete_for_good(&mut gone, id, 8);
    let merged = without_a_word(&ours, &gone, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "second");
    assert_eq!(merged.entry(id).expect("it").parent().id(), bin);
}

/// KeePassXC dates a move and makes no version of it. So a version that came
/// from a move of this app has a later place after that, and so has an entry
/// nobody has changed since it was made. Both are still what the deletion knew:
/// it goes out of the trash, and a question says that it was only moved.
#[test]
fn a_version_from_a_move_is_known_after_the_next_move() {
    let (made, id) = vault();
    let (work, root, bin) = (folder(&made, "Work"), made.root().id(), trash(&made));
    let mut moved = made.clone();
    relocate(&mut moved, id, 5, root);
    for limit in [10, 0] {
        for (base, to) in [(&made, root), (&moved, work)] {
            let mut base = base.clone();
            base.meta.history_max_items = Some(limit);
            if limit == 0 {
                base.entry_mut(id).expect("it").history = None;
            }
            let mut gone = base.clone();
            delete_for_good(&mut gone, id, 8);
            let mut thrown = base.clone();
            only_move(&mut thrown, id, 7, bin);
            assert!(without_a_word(&thrown, &gone, id).entry(id).is_none());
            let mut ours = base;
            only_move(&mut ours, id, 7, to);
            let question = asked(&ours, &gone, &NOBODY_KNOWS());
            let deleted = question.deleted.expect("a deletion");
            assert!(deleted.is_moved && !deleted.is_changed);
        }
    }
}

/// The clock that made the version both had was two minutes ahead. Put in order
/// by time, the password from here stands before it.
#[test]
fn a_password_that_stands_before_what_the_deletion_knew_counts() {
    for has_earlier in [false, true] {
        let (mut base, id) = vault();
        if has_earlier {
            set(&mut base, id, 2, fields::PASSWORD, "both");
        } else {
            base.entry_mut(id).expect("it").times.last_modification = Some(at(2));
        }
        let both = value(&base, id, fields::PASSWORD);
        let (mut ours, mut theirs) = (base.clone(), base);
        set(&mut ours, id, 1, fields::PASSWORD, "only here");
        set(&mut ours, id, 3, fields::PASSWORD, &both);
        delete_for_good(&mut theirs, id, 4);
        let is_asked = !diff(&ours, &theirs).questions().is_empty();
        assert!(is_asked, "has an earlier version: {has_earlier}");
    }
}

/// Two devices have a folder in the trash. One of them deletes an entry in it,
/// and the other one takes the folder out. Whoever is asked about the folder,
/// because its times do not say which move was last, is asked about the entry
/// as well.
#[test]
fn an_entry_does_not_go_while_its_folder_is_asked_about() {
    for (thrown_away, taken_out) in [
        (Some(4), Some(4)),
        (Some(FAR_AHEAD), Some(6)),
        (None, Some(6)),
        (Some(4), None),
        (Some(4), Some(6)),
    ] {
        let (mut base, id) = vault();
        let (bin, root, work) = (trash(&base), base.root().id(), folder(&base, "Work"));
        let move_to = |db: &mut Database, minute: Option<i64>, to| {
            relocate_folder(db, work, 0, to);
            let mut folder = db.group_mut(work).expect("the folder");
            folder.times.location_changed = minute.map(at);
        };
        move_to(&mut base, thrown_away, bin);
        let (mut ours, mut gone) = (base.clone(), base);
        move_to(&mut ours, taken_out, root);
        delete_for_good(&mut gone, id, 8);
        let when = format!("{thrown_away:?}, {taken_out:?}");
        let report = diff(&ours, &gone);
        let mut questions = report.questions().iter();
        let about_it = questions.find(|question| question.thing == Thing::Entry(id.uuid()));
        assert!(about_it.is_some_and(|it| it.deleted.is_some()), "{when}");
        let merged = answered(&ours, &gone, &NOBODY_KNOWS(), Side::Local);
        assert_eq!(merged.entry(id).expect("it").parent().id(), work);
        assert!(live_folders([&merged]).contains(&work), "{when}");
    }
}

/// Somebody has kept a folder that was deleted elsewhere. The record of that
/// deletion stays, and says nothing about what is deleted later. Neither if the
/// folder has been moved since, whatever the clock said that has deleted it.
#[test]
fn a_folder_somebody_has_kept_is_not_gone_for_good() {
    for (depth, deleted) in [(1, 10), (2, 10), (1, FAR_AHEAD)] {
        let (mut base, _) = vault();
        let (bin, root, work) = (trash(&base), base.root().id(), folder(&base, "Work"));
        let live = base.root_mut().add_group().id();
        let mut thrown_away = work;
        if depth == 2 {
            thrown_away = base.root_mut().add_group().id();
            relocate_folder(&mut base, work, 0, thrown_away);
        }
        let mut gone = base.clone();
        relocate_folder(&mut base, thrown_away, 15, live);
        set(&mut base, only_entry(&gone), 16, fields::NOTES, "a note");
        delete_folder_for_good(&mut gone, work, deleted);
        let mut kept = {
            let _clock = At::minute(20);
            answered(&base, &gone, &NOBODY_KNOWS(), Side::Local)
        };
        let mut folder = kept.group_mut(work).expect("somebody has kept it");
        let mut entry = folder.add_entry();
        entry.set_protected(fields::PASSWORD, "new");
        entry.times.last_modification = Some(at(30));
        entry.times.location_changed = Some(at(30));
        let id = entry.id();
        relocate_folder(&mut kept, thrown_away, 40, bin);
        let (mut ours, mut gone) = (kept.clone(), kept);
        relocate_folder(&mut ours, thrown_away, 45, root);
        delete_for_good(&mut gone, id, 46);
        let question = asked(&ours, &gone, &NOBODY_KNOWS());
        assert_eq!(question.thing, Thing::Entry(id.uuid()));
        assert!(question.deleted.is_some_and(|deletion| deletion.is_moved));
    }
}

/// A folder with two entries is deleted for good. One of them was changed here,
/// and somebody keeps it, so the folder stays as well. Nobody is asked about the
/// other one after that.
#[test]
fn what_went_with_a_folder_stays_gone_if_the_folder_is_kept_for_something_else() {
    let (mut base, id) = vault();
    let work = folder(&base, "Work");
    let mut folder = base.group_mut(work).expect("the folder");
    let mut other = folder.add_entry();
    other.set_protected(fields::PASSWORD, "other");
    other.times.last_modification = Some(at(0));
    other.times.location_changed = Some(at(0));
    let other = other.id();
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "second");
    let bin = trash(&gone);
    relocate_folder(&mut gone, work, 6, bin);
    delete_folder_for_good(&mut gone, work, 8);
    assert_eq!(
        asked(&ours, &gone, &NOBODY_KNOWS()).thing,
        Thing::Entry(id.uuid())
    );
    let kept = answered(&ours, &gone, &NOBODY_KNOWS(), Side::Local);
    assert!(kept.entry(id).is_some() && kept.entry(other).is_none());
    for before in [&ours, &gone] {
        assert_eq!(diff(before, &kept).questions(), []);
        assert_eq!(diff(&kept, before).questions(), []);
    }

    // Of the folder too, no more records are read than this app writes.
    for (made_up, is_asked) in [(199, false), (200, true)] {
        let mut kept = kept.clone();
        for minute in 100..100 + made_up {
            let time = at(minute).and_utc().timestamp();
            let item = CustomDataItem {
                value: Some(CustomDataValue::String("version 0 moved 1".into())),
                last_modification_time: None,
            };
            let key = format!("FerrisPass.Deleted.{}.{time}", work.uuid());
            kept.meta.custom_data.insert(key, item);
        }
        let report = diff(&ours, &kept);
        let mut questions = report.questions().iter();
        let about_it = questions.any(|question| question.thing == Thing::Entry(other.uuid()));
        assert_eq!(about_it, is_asked, "{made_up}");
    }
}

/// Thrown away by a clock that is ahead, and moved by another device after
/// that. The trash has the later time, so the first one leaves the entry there.
/// The deletion knows the other place, but it does not say which came last.
#[test]
fn a_place_from_before_a_clock_ahead_is_not_known() {
    let (mut ours, id) = vault();
    let (bin, root) = (trash(&ours), ours.root().id());
    relocate(&mut ours, id, 5, root);
    let mut gone = ours.clone();
    relocate(&mut gone, id, FAR_AHEAD, bin);
    for (emptied, now) in [(8, 20), (FAR_AHEAD + 2, 20), (8, 2 * FAR_AHEAD)] {
        let _clock = At::minute(now);
        let mut gone = gone.clone();
        delete_for_good(&mut gone, id, emptied);
        let question = asked(&ours, &gone, &NOBODY_KNOWS());
        assert!(question.deleted.is_some_and(|deletion| deletion.is_moved));
    }
}

/// The deletion names only versions of a clock that was ahead. That one of now
/// is older than all of them does not mean that it had to make room.
#[test]
fn a_clock_ahead_does_not_make_a_password_look_pushed_out() {
    let (mut base, id) = vault();
    let mut entry = base.entry_mut(id).expect("it");
    entry.times.last_modification = Some(at(FAR_AHEAD));
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 16, fields::PASSWORD, "for two minutes");
    set(&mut ours, id, 18, fields::PASSWORD, "first");
    // As a merge with another device puts them in order.
    let mut entry = ours.entry_mut(id).expect("it");
    let mut versions = entry.history.take().expect("some").get_entries().clone();
    versions.sort_by_key(|version| version.times.last_modification);
    entry.history = Some(history::history_of(versions));
    set(&mut gone, id, FAR_AHEAD + 5, fields::NOTES, "a note");
    delete_for_good(&mut gone, id, FAR_AHEAD + 10);
    let question = asked(&ours, &gone, &NOBODY_KNOWS());
    let deletion = question.deleted.expect("a deletion");
    assert_eq!((deletion.is_changed, deletion.is_moved), (true, false));
}

/// Somebody was asked about a folder that a clock ahead has thrown away, and has
/// kept it where it is. That holds on the Mac with that clock too. An entry
/// that was deleted there in the trash does not go without a word.
#[test]
fn an_entry_does_not_go_if_an_answer_has_kept_its_folder() {
    let (mut ours, id) = vault();
    let (bin, work) = (trash(&ours), folder(&ours, "Work"));
    let live = ours.root_mut().add_group().id();
    let mut gone = ours.clone();
    relocate_folder(&mut gone, work, 2_000, bin);
    relocate_folder(&mut ours, work, 3, live);
    let kept = {
        let _clock = At::minute(10);
        answered(&ours, &gone, &NOBODY_KNOWS(), Side::Local)
    };
    delete_for_good(&mut gone, id, 2_005);
    for now in [20, 2_010] {
        let _clock = At::minute(now);
        let question = asked(&kept, &gone, &NOBODY_KNOWS());
        assert_eq!(question.thing, Thing::Entry(id.uuid()));
        assert!(question.deleted.is_some_and(|deletion| deletion.is_moved));
        for (one, two) in [(&kept, &gone), (&gone, &kept)] {
            let merged = answered(one, two, &NOBODY_KNOWS(), Side::Local);
            let above = merged.group(work).expect("it").parent().map(|it| it.id());
            assert_eq!(above, Some(live), "{now}");
        }
    }
}
