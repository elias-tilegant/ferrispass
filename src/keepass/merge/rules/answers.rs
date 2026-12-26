//! What an answer counts for. It is never replaced by another one without a
//! question, and nobody is asked the same twice. One test for each way in
//! which the versions alone do not say it.

use super::answered::seconds;
use super::common::told;
use super::*;
use crate::keepass::document::BroughtBack;

/// "ours" at 5, "theirs" at 6.
pub(super) fn two_passwords(limit: Option<isize>) -> (Database, Database, EntryId) {
    let (mut base, id) = vault();
    if let Some(limit) = limit {
        base.meta.history_max_items = Some(limit);
    }
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    (ours, theirs, id)
}

/// What comes out if somebody answers this at that minute.
pub(super) fn answered_at(minute: i64, one: &Database, two: &Database, side: Side) -> Database {
    let _clock = At::minute(minute);
    answered(one, two, &NOBODY_KNOWS(), side)
}

fn is_asked_about_its_password(one: &Database, two: &Database, id: EntryId, when: &str) {
    let question = asked(one, two, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password], "{when}");
    // Whatever is said now, the two agree afterwards.
    for side in [Side::Local, Side::Remote] {
        let merged = answered(one, two, &NOBODY_KNOWS(), side);
        let password = value(&merged, id, fields::PASSWORD);
        for before in [one, two] {
            let again = diff(before, &merged);
            let again: Vec<_> = again.questions().iter().map(whats).collect();
            let is_first = std::ptr::eq(before, one);
            assert!(again.is_empty(), "{when}: {side:?}, {is_first}: {again:?}");
            let there = without_a_word(before, &merged, id);
            assert_eq!(value(&there, id, fields::PASSWORD), password, "{when}");
        }
    }
}

/// However many versions the vault keeps, and whatever else has been done on
/// one of the two devices before and after it.
#[test]
fn an_answer_is_not_replaced_by_another_one_without_a_question() {
    for limit in [0, 1, 2, 10] {
        let (ours, theirs, id) = two_passwords(Some(limit));
        let here = answered_at(20, &ours, &theirs, Side::Local);
        let there = answered_at(30, &ours, &theirs, Side::Remote);
        is_asked_about_its_password(&here, &there, id, &format!("{limit}"));

        // Two changes before, or a tag and a field afterwards.
        let mut earlier = ours.clone();
        set(&mut earlier, id, 7, fields::PASSWORD, "once more");
        let here = answered_at(20, &earlier, &theirs, Side::Local);
        is_asked_about_its_password(&here, &there, id, &format!("{limit}, two before"));
        let mut here = answered_at(20, &ours, &theirs, Side::Local);
        change(&mut here, id, 40, |entry| {
            entry.tags.push("Favorite".into())
        });
        set(&mut here, id, 41, fields::NOTES, "");
        is_asked_about_its_password(&here, &there, id, &format!("{limit}, a tag"));
    }
}

pub(super) const NEITHER: Both<bool> = Both {
    here: false,
    there: false,
};
pub(super) const THERE: Both<bool> = Both {
    here: false,
    there: true,
};

/// Both sides hold what they held when somebody has answered here. But it is
/// what somebody else has decided on there by now, or has gone back to. The
/// answer from before does not count against that. With a star since the change
/// only the answer itself says that there was one.
#[test]
fn an_answer_does_not_go_over_one_given_since_then() {
    let with_a_star = |db: &Database, id: EntryId, minute: i64| {
        let mut db = db.clone();
        change(&mut db, id, minute, |entry| {
            entry.tags.push("Favorite".into());
        });
        db
    };
    for (limit, has_a_star) in [(0, false), (1, false), (10, false), (10, true)] {
        let (ours, mut theirs, id) = two_passwords(Some(limit));
        if has_a_star {
            theirs = with_a_star(&theirs, id, 7);
        }
        let before = asked(&ours, &theirs, &NOBODY_KNOWS());
        let here = answered_at(20, &ours, &theirs, Side::Local);
        let decided = answered_at(30, &theirs, &ours, Side::Local);
        let mut gone_back = theirs.clone();
        set(&mut gone_back, id, 30, fields::PASSWORD, "tried");
        set(&mut gone_back, id, 31, fields::PASSWORD, "theirs");
        for there in [&decided, &gone_back] {
            assert_eq!(value(there, id, fields::PASSWORD), "theirs");
            let now = asked(&here, there, &NOBODY_KNOWS());
            let changed = now.changed_since_the_answer(&before, Side::Local);
            assert_eq!(changed, THERE, "{limit} {has_a_star}");
        }
        // Nothing was decided there, and nobody has answered here yet.
        let now = asked(&ours, &with_a_star(&theirs, id, 30), &NOBODY_KNOWS());
        // Without earlier versions the star looks like another one.
        let expected = if limit == 0 { THERE } else { NEITHER };
        assert_eq!(now.changed_since(&before), expected, "{limit}");
    }
}

/// A folder and the vault itself have no earlier versions, so what is asked
/// about them stays open until somebody answers it here. The other side has
/// the names it had, and by now somebody has decided on them there.
#[test]
fn a_name_somebody_has_decided_on_there_is_asked_about_once_more() {
    let (ours, theirs, _) = two_names();
    let mut known = NOBODY_KNOWS();
    let before = compare(&ours, &theirs, &known);
    known.keep(&before, &Answers::default());
    let decided = answered_at(30, &theirs, &ours, Side::Local);
    for (there, expected) in [(&theirs, NEITHER), (&decided, THERE)] {
        let now = compare(&ours, there, &known);
        assert_eq!(now.questions().len(), 2);
        for (now, before) in now.questions().iter().zip(before.questions()) {
            assert_eq!(now.differences, before.differences);
            assert_eq!(now.changed_since(before), expected, "{now:?}");
        }
    }
}

/// The folder and the vault are called "ours" and "theirs", since the same
/// second.
fn two_names() -> (Database, Database, GroupId) {
    let (ours, _) = vault();
    let folder = folder(&ours, "Work");
    let [ours, theirs] = ["ours", "theirs"].map(|name| {
        let mut db = ours.clone();
        db.meta.database_name = Some(name.into());
        db.meta.database_name_changed = Some(at(5));
        rename_folder(&mut db, folder, 5, name);
        db
    });
    (ours, theirs, folder)
}

pub(super) fn rename_folder(db: &mut Database, id: GroupId, minute: i64, name: &str) {
    let mut folder = db.group_mut(id).expect("the folder");
    folder.name = name.into();
    folder.times.last_modification = Some(at(minute));
}

/// Two people are asked what a folder is called, and answer it in two ways.
/// The later of the two does not win without a word.
#[test]
fn two_names_given_to_a_folder_are_asked_about_once_more() {
    let (ours, theirs, id) = two_names();
    let name = |db: &Database| db.group(id).expect("the folder").name.clone();
    let about_the_folder = |one: &Database, two: &Database| -> Vec<Question> {
        let report = diff(one, two);
        let questions = report.questions().iter();
        let of_folder = questions.filter(|it| it.thing == Thing::Folder(id.uuid()));
        of_folder.cloned().collect()
    };
    let settled = |one: &Database, two: &Database| {
        assert_eq!(about_the_folder(one, two), []);
        name(&answered(one, two, &NOBODY_KNOWS(), Side::Local))
    };
    let here = answered_at(20, &ours, &theirs, Side::Local);
    let there = answered_at(30, &ours, &theirs, Side::Remote);
    for (one, two) in [(&here, &there), (&there, &here)] {
        let question = &about_the_folder(one, two)[0];
        assert_eq!(whats(question), [What::Name]);
        let why = question.content.expect("a reason");
        assert_eq!(why.reason, Reason::BothChanged);
        // Whatever is said now, both agree afterwards.
        for side in [Side::Local, Side::Remote] {
            let merged = answered_at(40, one, two, side);
            for before in [one, two] {
                assert_eq!(settled(before, &merged), name(&merged), "{side:?}");
            }
        }
    }
    // An answer counts against what it was given about, and the same answer
    // twice is one.
    for before in [&ours, &theirs] {
        assert_eq!(settled(before, &here), "ours");
        assert_eq!(settled(before, &there), "theirs");
    }
    let again = answered_at(50, &theirs, &ours, Side::Local);
    assert_eq!(settled(&there, &again), "theirs");
    // Somebody has given it another name since. That is the later one.
    let mut renamed = here.clone();
    rename_folder(&mut renamed, id, 60, "renamed");
    assert_eq!(settled(&renamed, &there), "renamed");
}

/// A folder keeps the last five answers. The one that has decided about the
/// name from there still says so when that answer has no room here.
#[test]
fn a_name_that_was_decided_on_is_not_asked_about_for_ever() {
    let (ours, theirs, id) = two_names();
    let there = answered_at(30, &ours, &theirs, Side::Remote);
    let mut here = ours;
    for minute in [40, 50, 60, 70, 80] {
        let mut other = here.clone();
        other.group_mut(id).expect("the folder").name = "other".into();
        here = answered_at(minute, &here, &other, Side::Local);
    }
    let is_asked = |one: &Database, two: &Database| {
        let report = diff(one, two);
        let mut questions = report.questions().iter();
        questions.any(|question| question.thing == Thing::Folder(id.uuid()))
    };
    assert!(is_asked(&here, &there));
    let merged = answered_at(90, &here, &there, Side::Local);
    assert!(!is_asked(&merged, &there));
    assert!(!is_asked(&there, &merged));
}

/// Two people have decided about two other pairs of names, and the versions of
/// one pair are from the second in which the other pair was decided. Neither
/// has heard of the other decision.
#[test]
fn an_answer_about_the_same_second_does_not_hide_a_decision() {
    let (base, _) = vault();
    let id = folder(&base, "Work");
    let decided = |minute, names: [&str; 2], time| {
        let [one, two] = names.map(|name| {
            let mut db = base.clone();
            rename_folder(&mut db, id, 0, name);
            let mut folder = db.group_mut(id).expect("the folder");
            folder.times.last_modification = time;
            db
        });
        answered_at(minute, &one, &two, Side::Local)
    };
    let here = decided(30, ["A1", "A2"], Some(at(5)));
    let folder = here.group(id).expect("the folder");
    let there = decided(40, ["B1", "B2"], folder.times.last_modification);
    for (one, two) in [(&here, &there), (&there, &here)] {
        let report = diff(one, two);
        let asked: Vec<_> = report.questions().iter().map(whats).collect();
        assert_eq!(asked, [[What::Name]]);
    }
}

/// A clock was ahead there once, so its times do not say when it got what it
/// holds. A password that was changed and taken back is a decision all the
/// same.
#[test]
fn a_change_after_a_clock_was_ahead_is_not_missed() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 60, fields::NOTES, "by a fast clock");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    let before = asked(&ours, &theirs, &NOBODY_KNOWS());
    let here = answered_at(10, &ours, &theirs, Side::Local);
    let mut gone_back = theirs.clone();
    set(&mut gone_back, id, 20, fields::PASSWORD, "tried");
    set(&mut gone_back, id, 21, fields::PASSWORD, "theirs");
    for (there, expected) in [(&theirs, NEITHER), (&gone_back, THERE)] {
        let now = asked(&ours, there, &NOBODY_KNOWS());
        assert_eq!(now.changed_since(&before), expected);
    }
    let now = asked(&here, &gone_back, &NOBODY_KNOWS());
    assert_eq!(now.changed_since_the_answer(&before, Side::Local), THERE);
}

/// An answer gets the time after the later one of the two. That can be the
/// second after a version, or one another device has used as well.
#[test]
fn the_second_an_answer_was_given_in_says_nothing() {
    for limit in [0, 1, 10] {
        let (ours, theirs, id) = two_passwords(Some(limit));
        // Both one second after the version at 6.
        let [here, there] =
            [Side::Local, Side::Remote].map(|side| answered_at(6, &ours, &theirs, side));
        let time = |db: &Database| db.entry(id).expect("it").times.last_modification;
        assert_eq!(time(&here), time(&there));
        is_asked_about_its_password(&here, &there, id, &format!("{limit}"));

        // Asked again, and in one second again. Then the marker of both says
        // that a version of one second was taken against another one.
        let [here, there] =
            [Side::Local, Side::Remote].map(|side| answered_at(6, &here, &there, side));
        is_asked_about_its_password(&here, &there, id, &format!("{limit}, twice"));
        if limit < 2 {
            // Not both are there any more, so nothing says which of the two
            // the note was added to. That is one more question.
            continue;
        }
        let mut here = here;
        set(&mut here, id, 9, fields::NOTES, "a note");
        is_asked_about_its_password(&here, &there, id, &format!("{limit}, and a note"));
    }
}

/// Two people who have said the same hold the same, and nobody is asked. Their
/// two versions have two times. So a change to one of them, before they have
/// come together, is asked about once more.
#[test]
fn the_same_answer_twice_is_one() {
    for limit in [0, 1, 10] {
        let (ours, theirs, id) = two_passwords(Some(limit));
        let here = answered_at(20, &ours, &theirs, Side::Local);
        let there = answered_at(30, &ours, &theirs, Side::Local);
        let merged = without_a_word(&here, &there, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
        for (one, two) in [(&here, &there), (&there, &here)] {
            let mut one = one.clone();
            set(&mut one, id, 40, fields::PASSWORD, "newer");
            is_asked_about_its_password(&one, two, id, &format!("{limit}"));
            let merged = answered(&one, two, &NOBODY_KNOWS(), Side::Local);
            assert_eq!(value(&merged, id, fields::PASSWORD), "newer", "{limit}");
        }
    }
}

/// Somebody who has not heard of the answer goes on from the version that was
/// taken, also if that was the earlier one of the two. That is a change like
/// any other. From the version that was refused it is not.
#[test]
fn a_change_to_what_was_taken_is_newer_than_the_answer() {
    let (ours, theirs, id) = two_passwords(None);
    let decided = answered_at(20, &ours, &theirs, Side::Local);
    let mut taken = ours.clone();
    set(&mut taken, id, 40, fields::PASSWORD, "newer");
    let merged = without_a_word(&decided, &taken, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "newer");
    let mut refused = theirs.clone();
    set(&mut refused, id, 40, fields::PASSWORD, "newer");
    is_asked_about_its_password(&decided, &refused, id, "refused");
}

/// Two people, two answers, and one of them has been asked about something else
/// since. What was asked first still counts.
#[test]
fn an_answer_counts_through_a_later_one_about_something_else() {
    let (ours, theirs, id) = two_passwords(None);
    let here = answered_at(20, &ours, &theirs, Side::Local);
    let there = answered_at(21, &ours, &theirs, Side::Remote);
    let (mut one, mut two) = (here.clone(), here);
    for (db, minute, key) in [(&mut one, 30, "one"), (&mut two, 31, "two")] {
        change(db, id, minute, |entry| entry.set_protected("PIN", key));
    }
    let question = asked(&one, &two, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Own("PIN".into())]);
    let here = answered_at(32, &one, &two, Side::Local);
    let question = asked(&here, &there, &NOBODY_KNOWS());
    assert!(whats(&question).contains(&What::Password));
}

/// The version an answer has made can lose its time: by a merge that gives the
/// entry a later one. The marker still says that it was there.
#[test]
fn an_answer_that_has_lost_its_version_is_still_known() {
    let (ours, theirs, id) = two_passwords(None);
    let decided = answered_at(20, &ours, &theirs, Side::Local);
    let mut changed = decided.clone();
    set(&mut changed, id, 40, fields::PASSWORD, "newer");
    let mut moved = decided.clone();
    // As a merge leaves it, that settles the rest by a later time.
    let mut entry = moved.entry_mut(id).expect("it");
    entry.times.last_modification = Some(at(50));
    entry.set_unprotected(fields::NOTES, "a note");
    let merged = without_a_word(&changed, &moved, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "newer");
    assert_eq!(value(&merged, id, fields::NOTES), "a note");
}

/// Its own clock is exact. The one of the other device can be behind by as much
/// as is believed when it is ahead.
#[test]
fn the_time_of_the_last_exchange_is_held_against_two_clocks() {
    let questions = |ours: &Database, theirs: &Database, together| {
        let known = Known::new(Some(at(together)), []);
        compare(ours, theirs, &known).questions().len()
    };
    // The move has made a version with a time the other side does not know.
    // It is all that is left of what both had.
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(1);
    set(&mut base, id, 5, fields::PASSWORD, "second");
    let mut changed = base.clone();
    let root = changed.root().id();
    relocate(&mut changed, id, 8, root);
    set(&mut changed, id, 40, fields::PASSWORD, "third");
    history::enforce_limits(&mut changed);
    // Not changed here since then, so the other one is newer.
    assert_eq!(questions(&base, &changed, 5), 1);
    assert_eq!(questions(&base, &changed, 6), 0);
    // Not changed there, by a clock that is a few minutes behind perhaps.
    assert_eq!(questions(&changed, &base, 15), 1);
    assert_eq!(questions(&changed, &base, 16), 0);
}

/// The other side says by its time alone that it has not changed since the last
/// exchange. A third device can have sent an older change after it, and a clock
/// can have been wrong. If nothing from before that is left here to say so, a
/// password would go without a word. That is so in a vault that keeps no
/// versions, whatever the time is.
#[test]
fn a_time_nothing_confirms_does_not_replace_a_password() {
    let (ours, theirs, id) = two_passwords(Some(0));
    let mut later = theirs;
    set(&mut later, id, 20, fields::PASSWORD, "theirs");
    for minute in [6, 16, 19] {
        let known = Known::new(Some(at(minute)), []);
        let report = compare(&later, &ours, &known);
        assert_eq!(report.questions().len(), 1, "{minute}");
        // What is here has come from here. If that is older, it was not changed.
        assert_eq!(compare(&ours, &later, &known).questions(), [], "{minute}");
    }
    // A note goes by its time.
    let (mut ours, id) = vault();
    ours.meta.history_max_items = Some(0);
    let theirs = ours.clone();
    set(&mut ours, id, 20, fields::NOTES, "a note");
    let report = compare(&ours, &theirs, &Known::new(Some(at(16)), []));
    assert_eq!(report.questions(), []);
}

/// 0.9.6 brings the marker along and can leave out the version. A question too
/// many, and the answer is not lost.
#[test]
fn an_answer_stands_with_the_entry_and_in_none_of_its_versions() {
    let (ours, theirs, id) = two_passwords(None);
    let mut decided = answered_at(20, &ours, &theirs, Side::Local);
    set(&mut decided, id, 30, fields::NOTES, "a note");
    let markers = |entry: &Entry| {
        let keys = entry.custom_data.keys();
        keys.filter(|key| key.starts_with("FerrisPass.Answer."))
            .count()
    };
    let entry = decided.entry(id).expect("it");
    assert_eq!(markers(&entry), 1);
    let earlier = entry.history.as_ref().expect("a history");
    assert!(
        earlier
            .get_entries()
            .iter()
            .all(|version| markers(version) == 0)
    );
    let item = entry.custom_data.values().next().expect("the marker");
    let told = format!("{:?}", item.value);
    let seconds = |minute| at(minute).and_utc().timestamp();
    let text = format!("took {} against {}", seconds(5), seconds(6));
    assert!(told.contains(&text), "{told}");
}

/// It stays as well if somebody brings back one of the versions it was about,
/// or the one before both. Both devices get what has come back, and nobody is
/// asked again.
#[test]
fn an_answer_stays_if_an_earlier_version_comes_back() {
    let (ours, theirs, id) = two_passwords(None);
    let decided = answered_at(20, &ours, &theirs, Side::Local);
    let markers = |db: &Database| {
        let entry = db.entry(id).expect("it");
        let mut keys: Vec<String> = entry.custom_data.keys().cloned().collect();
        keys.retain(|key| key.starts_with("FerrisPass.Answer."));
        keys
    };
    let password = |db: &Database| value(db, id, fields::PASSWORD);
    let mut seen = Vec::new();
    for number in [0, 1] {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut document = VaultDocument::new(decided.clone(), snapshot, "pw".into(), None);
        let list = document.versions(&id.to_string(), 2).expect("the versions");
        let came = document.bring_back(&id.to_string(), number, list.seen, false);
        assert_eq!(came.expect("the version"), BroughtBack::Done);
        let back = document.database();
        assert_eq!(markers(back), markers(&decided));
        assert_eq!(markers(back).len(), 1);
        for other in [&ours, &theirs] {
            let merged = without_a_word(other, back, id);
            assert_eq!(password(&merged), password(back));
        }
        seen.push(password(back));
    }
    assert_eq!(seen, ["theirs", "first"]);
}

/// Two folders. The answer holds against any clock and is asked about again only
/// if somebody else has given another one.
#[test]
fn an_answer_about_a_folder_holds_as_well() {
    let (mut base, id) = vault();
    let [one, two, work] = ["One", "Two", "Work"].map(|name| {
        let folder = base.root_mut().add_group().id();
        let mut it = base.group_mut(folder).expect("it");
        it.name = name.into();
        it.times.last_modification = Some(at(0));
        it.times.location_changed = Some(at(0));
        folder
    });
    for ahead in [5, FAR_AHEAD] {
        let (mut ours, mut theirs) = (base.clone(), base.clone());
        for (db, minute, to) in [(&mut ours, 5, one), (&mut theirs, ahead, two)] {
            relocate(db, id, minute, to);
            let mut folder = db.group_mut(work).expect("it");
            folder.move_to(to).expect("a folder");
            folder.times.location_changed = Some(at(minute));
        }
        let places = |db: &Database| {
            let entry = db.entry(id).expect("it").parent().id();
            (
                entry,
                db.group(work).expect("it").parent().expect("one").id(),
            )
        };
        let report = compare(&ours, &theirs, &NOBODY_KNOWS());
        assert_eq!(report.questions().len(), 2, "{ahead}");
        let here = answered_at(20, &ours, &theirs, Side::Local);
        let there = answered_at(30, &ours, &theirs, Side::Remote);
        assert_eq!(places(&here), (one, one));
        assert_eq!(places(&there), (two, two));
        for minute in [40, FAR_AHEAD + 1] {
            let _clock = At::minute(minute);
            for (decided, place) in [(&here, one), (&there, two)] {
                for before in [&ours, &theirs] {
                    let report = diff(before, decided);
                    assert_eq!(report.questions(), [], "{ahead}, {minute}");
                    let merged = apply(before, decided, &Answers::default(), &report);
                    assert_eq!(places(&merged.expect("the merge")), (place, place));
                }
            }
            let now = diff(&here, &there);
            assert_eq!(now.questions().len(), 2, "{ahead}, {minute}");
            // Both stand where they stood when it was answered here.
            for (now, before) in now.questions().iter().zip(report.questions()) {
                let changed = now.changed_since_the_answer(before, Side::Local);
                assert_eq!(changed, THERE, "{ahead}, {minute}");
            }
        }
    }
}

/// Two people have answered one question in two ways. One of them has got the
/// same content from another device since, with the time it was given there. An
/// earlier answer has that time, and everybody knows it.
#[test]
fn an_answer_counts_although_its_version_has_another_time_now() {
    let (ours, theirs, id) = two_passwords(Some(0));
    let mut third = theirs.clone();
    set(&mut third, id, 7, fields::PASSWORD, "third");
    // The same answer to the first question, given twice.
    let [first, again] = [20, 60].map(|at| answered_at(at, &ours, &theirs, Side::Local));
    let one = answered_at(50, &third, &first, Side::Local);
    let two = answered_at(55, &first, &third, Side::Local);
    let two = without_a_word(&two, &again, id);
    let time = |db: &Database| db.entry(id).expect("it").times.last_modification;
    assert_eq!(time(&two), time(&again));
    is_asked_about_its_password(&one, &two, id, "two answers");
    // Not by the time of the last exchange either.
    for minute in [52, 57, 58, 65] {
        let known = Known::new(Some(at(minute)), []);
        for (here, there) in [(&one, &two), (&two, &one)] {
            let report = compare(here, there, &known);
            assert_eq!(report.questions().len(), 1, "{minute}");
        }
    }
}

/// Two answers of one second have made two versions of one time. When the next
/// question is answered in two ways, that time says nothing about what it was.
#[test]
fn two_answers_to_what_two_answers_of_one_second_have_made_are_asked_about() {
    let (mut ours, mut theirs, id) = two_passwords(Some(1));
    for (db, minute, pin) in [(&mut ours, 5, "1234"), (&mut theirs, 6, "5678")] {
        change(db, id, minute, |entry| entry.set_protected("PIN", pin));
    }
    let [mut one, two] =
        [Side::Local, Side::Remote].map(|side| answered_at(6, &ours, &theirs, side));
    set(&mut one, id, 9, fields::PASSWORD, "newer");
    let here = answered_at(20, &one, &two, Side::Local);
    let there = answered_at(30, &one, &two, Side::Remote);
    for (here, there) in [(&here, &there), (&there, &here)] {
        let question = asked(here, there, &NOBODY_KNOWS());
        let both = [What::Password, What::Own("PIN".into())];
        assert_eq!(whats(&question), both);
    }
}

/// The vault keeps no versions, so an answer is known by its time only. Somebody
/// who has not heard of it changes the password in the same second.
#[test]
fn a_change_in_the_second_of_an_answer_is_not_that_answer() {
    let (ours, theirs, id) = two_passwords(Some(0));
    let mut decided = answered_at(20, &ours, &theirs, Side::Local);
    let that_second = decided.entry(id).expect("it").times.last_modification;
    let root = decided.root().id();
    relocate(&mut decided, id, 21, root);
    let mut changed = theirs;
    set(&mut changed, id, 20, fields::PASSWORD, "new");
    let mut entry = changed.entry_mut(id).expect("it");
    entry.times.last_modification = that_second;
    let question = asked(&decided, &changed, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);
    // Nothing says which of the two of that second was meant. So the other
    // device can be asked once more, and then it is settled.
    for side in [Side::Local, Side::Remote] {
        let merged = answered_at(40, &decided, &changed, side);
        let last = answered_at(50, &changed, &merged, Side::Remote);
        assert_eq!(diff(&merged, &last).questions(), []);
        let password = |db| value(db, id, fields::PASSWORD);
        assert_eq!(password(&last), password(&merged));
    }
}

/// The other copy with an answer nobody has given.
fn with_an_invented_answer(theirs: &Database, id: EntryId, text: String) -> Database {
    let mut theirs = theirs.clone();
    let item = CustomDataItem {
        value: Some(CustomDataValue::String(text)),
        last_modification_time: None,
    };
    let key = format!("FerrisPass.Answer.{}", seconds(Some(at(7))));
    let mut entry = theirs.entry_mut(id).expect("it");
    entry.custom_data.insert(key, item);
    theirs
}

/// No version has such a time, so nobody can have decided about it.
#[test]
fn an_answer_with_a_time_no_version_can_have_says_nothing() {
    let (ours, theirs, id) = two_passwords(Some(0));
    let here = seconds(told(ours.entry(id).expect("it").times.last_modification));
    for time in [i64::MIN, -1, 253_402_300_800, i64::MAX] {
        for text in [
            format!("took {time} against {here}"),
            format!("took 1 against 2 took {time} against {here}"),
        ] {
            let theirs = with_an_invented_answer(&theirs, id, text.clone());
            is_asked_about_its_password(&ours, &theirs, id, &text);
        }
    }
}

/// Whoever can write into the vault can say that somebody has decided, and
/// nothing tells that from a real answer. What it replaces stays among the
/// earlier versions. A vault that keeps none has nothing left of it.
#[test]
fn an_invented_answer_that_could_be_real_counts_as_one() {
    for (limit, stays) in [(10, true), (0, false)] {
        let (ours, theirs, id) = two_passwords(Some(limit));
        let [here, there] = [&ours, &theirs]
            .map(|db| seconds(told(db.entry(id).expect("it").times.last_modification)));
        let password = value(&ours, id, fields::PASSWORD);
        let text = format!("took {there} against {here}");
        let theirs = with_an_invented_answer(&theirs, id, text);
        let merged = without_a_word(&ours, &theirs, id);
        assert_ne!(value(&merged, id, fields::PASSWORD), password);
        assert_eq!(passwords_before(&merged, id).contains(&password), stays);
    }
}

/// Two copies with different damage in the plugin data. They settle it once
/// and have nothing to write after that.
#[test]
fn what_nobody_can_read_does_not_go_back_and_forth() {
    let damaged = |db: &Database, id, word: &str| {
        let mut db = with_an_invented_answer(db, id, format!("took -1 {word}"));
        // In an earlier version as well, as KeePassXC leaves it.
        let mut entry = db.entry_mut(id).expect("it");
        let of_now = entry.custom_data.clone();
        history::archive(&mut entry);
        let earlier = entry.history.take().expect("a version");
        let mut versions = earlier.get_entries().clone();
        for version in &mut versions {
            version.custom_data.clone_from(&of_now);
        }
        entry.history = Some(history::history_of(versions));
        db
    };
    let (base, id) = vault();
    let (one, two) = (damaged(&base, id, "one"), damaged(&base, id, "two"));
    let first = [
        without_a_word(&one, &two, id),
        without_a_word(&two, &one, id),
    ];
    let second = [
        without_a_word(&first[0], &first[1], id),
        without_a_word(&first[1], &first[0], id),
    ];
    assert!(first == second, "each has written the damage of the other");
    let entry = first[0].entry(id).expect("it");
    let versions = common::line_of(&entry).into_iter();
    let mut keys = versions.flat_map(|version| version.custom_data.clone().into_keys());
    assert_eq!(keys.find(|key| key.starts_with("FerrisPass.")), None);
}

/// Two people have answered a question about the password in two ways. What only
/// one of them has changed since is no part of that.
#[test]
fn what_two_answers_have_in_common_is_not_asked_about() {
    let (ours, theirs, id) = two_passwords(None);
    let here = answered_at(20, &ours, &theirs, Side::Local);
    let mut there = answered_at(30, &ours, &theirs, Side::Remote);
    change(&mut there, id, 40, |entry| {
        entry.set_protected("PIN", "1234")
    });
    for (one, two) in [(&here, &there), (&there, &here)] {
        let question = asked(one, two, &NOBODY_KNOWS());
        assert_eq!(whats(&question), [What::Password]);
    }
}

/// Two answers about the password that are not about the same two. The code was
/// the same in all of what the one had to choose from, so it is no answer about
/// that.
#[test]
fn an_answer_says_nothing_about_what_was_the_same() {
    let (mut base, id) = vault();
    let mut entry = base.entry_mut(id).expect("it");
    entry.set_protected("PIN", "1234");
    let [mut one, mut two, mut three] = [base.clone(), base.clone(), base];
    set(&mut one, id, 5, fields::PASSWORD, "one");
    change(&mut two, id, 10, |entry| {
        entry.set_protected(fields::PASSWORD, "two");
        entry.set_protected("PIN", "5678");
    });
    set(&mut three, id, 4, fields::PASSWORD, "three");
    let here = answered_at(20, &one, &three, Side::Local);
    let there = answered_at(30, &two, &three, Side::Local);
    for (one, two) in [(&here, &there), (&there, &here)] {
        let question = asked(one, two, &NOBODY_KNOWS());
        assert_eq!(whats(&question), [What::Password]);
    }
}

/// Two versions of one second, and somebody has taken one of them on each of
/// two devices. Both answers sound the same, and there are two versions of the
/// next second. Who decides between those has decided against both.
#[test]
fn an_answer_about_two_versions_of_one_second_counts_when_one_has_made_room() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(1);
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    set(&mut theirs, id, 5, fields::PASSWORD, "theirs");
    let here = answered_at(20, &ours, &theirs, Side::Local);
    let there = answered_at(30, &ours, &theirs, Side::Remote);
    for side in [Side::Local, Side::Remote] {
        let last = answered_at(40, &here, &there, side);
        for before in [&here, &there] {
            for (one, two) in [(&last, before), (before, &last)] {
                assert_eq!(diff(one, two).questions(), [], "{side:?}");
            }
            let there = without_a_word(before, &last, id);
            let password = |db: &Database| value(db, id, fields::PASSWORD);
            assert_eq!(password(&there), password(&last));
        }
    }
}

/// Somebody has taken a password here, and this vault keeps no versions. So only
/// the answer still names what the other side has gone on from. The new one from
/// there can have been here since, and somebody can have gone back.
#[test]
fn a_password_an_answer_only_names_is_no_proof() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 10, fields::PASSWORD, "taken");
    set(&mut theirs, id, 5, fields::PASSWORD, "refused");
    let mut theirs = answered_at(15, &theirs, &ours, Side::Remote);
    change(&mut theirs, id, 30, |entry| {
        entry.tags.push("Favorite".into())
    });
    theirs.entry_mut(id).expect("it").history = None;
    set(&mut ours, id, 20, fields::PASSWORD, "newer");
    let question = asked(&ours, &theirs, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);
}

/// Two people have answered in two ways, and one of them has seen an older
/// version of the password they both had. So the two answers are not about the
/// same pair. Somebody is asked, or nothing is lost.
#[test]
fn two_answers_about_two_versions_of_one_password_do_not_lose_one() {
    let answers = |in_trash: bool, limit, ahead| {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(limit);
        let (mut ours, mut theirs) = (base.clone(), base);
        set(&mut ours, id, 5, fields::PASSWORD, "ours");
        set(&mut theirs, id, ahead + 6, fields::PASSWORD, "theirs");
        if in_trash {
            let bin = trash(&ours);
            relocate(&mut ours, id, 7, bin);
            relocate(&mut theirs, id, ahead + 8, bin);
        }
        let mut starred = ours.clone();
        change(&mut starred, id, 15, |entry| {
            entry.tags = vec!["star".into()]
        });
        let there = answered_at(20, &ours, &theirs, Side::Remote);
        let here = answered_at(30, &starred, &theirs, Side::Local);
        (here, there, id)
    };
    const A_DAY: i64 = 1_440;
    for (in_trash, limit) in [false, true]
        .into_iter()
        .flat_map(|in_trash| [0, 1, 2, 10].map(|limit| (in_trash, limit)))
    {
        for ahead in [0, A_DAY] {
            let (here, there, id) = answers(in_trash, limit, ahead);
            for (one, two) in [(&here, &there), (&there, &here)] {
                let report = diff(one, two);
                if !report.questions().is_empty() {
                    continue;
                }
                let case = format!("trash {in_trash}, limit {limit}, ahead {ahead}");
                assert!(in_trash, "nobody was asked: {case}");
                let merged = apply(one, two, &Answers::default(), &report).expect("the merge");
                let mut left = passwords_before(&merged, id);
                left.push(value(&merged, id, fields::PASSWORD));
                for password in ["ours", "theirs"] {
                    assert!(left.iter().any(|it| it == password), "{password}: {case}");
                }
            }
        }
    }
}
