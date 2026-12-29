//! What the time of the last exchange says, and where it cannot be right. It
//! comes from the clock of this device. That can have been ahead then.

use super::*;

fn known(minute: i64) -> Known {
    Known::new(Some(at(minute)), [])
}

/// One version with two times. Two devices have made it of the same two, each
/// by its own clock.
fn one_version_with_two_times() -> ([Database; 2], EntryId) {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(1);
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 44, fields::NOTES, "the same");
    set(&mut theirs, id, 30, fields::NOTES, "the same");
    ([ours, theirs], id)
}

fn is_asked_about_its_password(ours: &Database, theirs: &Database, minute: i64) {
    let report = compare(ours, theirs, &known(minute));
    let asked: Vec<_> = report.questions().iter().map(whats).collect();
    assert_eq!(asked, [[What::Password]]);
}

/// The clock of this device is ahead, so everything from elsewhere looks older
/// than the last exchange. But then this side would have had it.
#[test]
fn a_password_from_a_right_clock_is_not_old_because_this_one_is_ahead() {
    let ([mut ours, mut theirs], id) = one_version_with_two_times();
    set(&mut ours, id, 110, fields::NOTES, "a note");
    set(&mut theirs, id, 50, fields::PASSWORD, "theirs");
    is_asked_about_its_password(&ours, &theirs, 100);
    // Nothing was changed there since. This side still has what it was.
    let ([mut ours, theirs], id) = one_version_with_two_times();
    set(&mut ours, id, 110, fields::PASSWORD, "ours");
    assert_eq!(compare(&ours, &theirs, &known(100)).questions(), []);
}

/// The clock of this device was ahead at the last exchange, and is right now.
#[test]
fn a_password_of_this_device_is_not_old_because_its_clock_was_ahead() {
    let ([mut ours, mut theirs], id) = one_version_with_two_times();
    set(&mut ours, id, 50, fields::PASSWORD, "ours");
    set(&mut theirs, id, 120, fields::NOTES, "a note");
    is_asked_about_its_password(&ours, &theirs, 100);
}

/// Two people have decided the opposite. Neither answer is from before the
/// last exchange, or the other side would know it.
#[test]
fn an_answer_nobody_here_has_heard_of_is_new() {
    let (base, id) = vault();
    let (mut one, mut two) = (base.clone(), base);
    set(&mut one, id, 5, fields::PASSWORD, "one");
    set(&mut two, id, 6, fields::PASSWORD, "two");
    let decided = |minute, ours: &Database, theirs: &Database| {
        let _clock = At::minute(minute);
        answered(ours, theirs, &Known::default(), Side::Remote)
    };
    let (ours, theirs) = (decided(101, &one, &two), decided(50, &two, &one));
    is_asked_about_its_password(&ours, &theirs, 100);
}

/// As above, and it was deleted elsewhere. The deletion says which versions it
/// knew, and this one is not among them. The time of the last exchange does not
/// make up for that.
#[test]
fn a_deletion_knows_a_change_only_if_it_names_it() {
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::NOTES, "a note");
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 50, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 120);
    let report = compare(&ours, &gone, &known(100));
    assert_eq!(report.questions().len(), 1);
    // The vault keeps no versions, and the note was changed before the deletion.
    // So it names that note and not the one from before.
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(0);
    set(&mut base, id, 50, fields::NOTES, "a note");
    let (ours, mut gone) = (base.clone(), base);
    set(&mut gone, id, 110, fields::NOTES, "another one");
    delete_for_good(&mut gone, id, 120);
    let report = compare(&ours, &gone, &known(100));
    assert_eq!(report.questions().len(), 1);
}

/// It is in the trash there, moved by a clock that is far ahead. That move
/// stays as a version of its own, and takes the last place of the password.
#[test]
fn a_password_that_makes_room_for_a_move_is_asked_about() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(2);
    let (bin, root) = (trash(&base), base.root().id());
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    relocate(&mut ours, id, 6, root);
    set(&mut ours, id, 7, fields::NOTES, "a note");
    relocate(&mut theirs, id, FAR_AHEAD, bin);
    set(&mut theirs, id, FAR_AHEAD + 1, fields::NOTES, "another one");
    for (here, there) in [(&ours, &theirs), (&theirs, &ours)] {
        let report = diff(here, there);
        if report.questions().is_empty() {
            let merged = apply(here, there, &Answers::default(), &report).expect("the merge");
            assert!(passwords_before(&merged, id).contains(&"ours".to_string()));
        }
    }
}
