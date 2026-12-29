//! When two passwords are settled without a question because the entry is in the
//! trash, and when that would be a guess.

use super::*;

/// Two devices with a password of their own. The first one has thrown a folder
/// away, with the entry in it or put into it before. The other one has moved
/// the folder on, so the entry ends up where everybody can see it.
#[test]
fn a_password_is_asked_about_if_the_folder_leaves_the_trash() {
    for depth in [1, 2] {
        let (mut base, id) = vault();
        let (bin, root) = (trash(&base), base.root().id());
        let work = folder(&base, "Work");
        let mut thrown_away = work;
        for _ in 1..depth {
            let mut above = base.group_mut(root).expect("the top one");
            let above = above.add_group().id();
            relocate_folder(&mut base, thrown_away, 0, above);
            thrown_away = above;
        }
        let live = base.root_mut().add_group().id();
        relocate(&mut base, id, 0, root);
        let (mut ours, mut theirs) = (base.clone(), base);
        relocate(&mut ours, id, 5, work);
        relocate_folder(&mut ours, thrown_away, 10, bin);
        set(&mut ours, id, 20, fields::PASSWORD, "ours");
        set(&mut theirs, id, 15, fields::PASSWORD, "theirs");
        relocate_folder(&mut theirs, thrown_away, 25, live);
        let question = asked(&ours, &theirs, &NOBODY_KNOWS());
        assert_eq!(whats(&question), [What::Password]);
        let merged = answered(&ours, &theirs, &NOBODY_KNOWS(), Side::Remote);
        assert_eq!(value(&merged, id, fields::PASSWORD), "theirs");
        assert!(live_folders([&merged]).contains(&merged.entry(id).expect("it").parent().id()));

        // Both have the folder in the trash: nobody is asked.
        relocate_folder(&mut theirs, thrown_away, 26, bin);
        assert_eq!(diff(&ours, &theirs).questions(), []);
    }
}

/// Three devices, three passwords. Somebody was asked about the first two. The
/// one that was kept is older than the third, and the answer about it is not.
#[test]
fn in_the_trash_an_answer_says_nothing_about_when_a_password_was_set() {
    let (base, id) = vault();
    let bin = trash(&base);
    let [mut first, mut second, mut third] = [base.clone(), base.clone(), base];
    set(&mut first, id, 10, fields::PASSWORD, "first of three");
    set(&mut second, id, 20, fields::PASSWORD, "second of three");
    set(&mut third, id, 25, fields::PASSWORD, "third of three");
    relocate(&mut third, id, 35, bin);
    let answered_at = |minute, one: &Database, two: &Database, side| {
        let _clock = At::minute(minute);
        answered(one, two, &NOBODY_KNOWS(), side)
    };
    let mut kept = answered_at(30, &first, &second, Side::Local);
    let question = asked(&kept, &third, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);
    // Also if something else was changed since then.
    set(&mut kept, id, 31, fields::NOTES, "a note");
    let question = asked(&kept, &third, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);

    // And two opposite answers are not settled by the later one.
    let one = answered_at(30, &first, &second, Side::Remote);
    let mut other = answered_at(35, &second, &first, Side::Remote);
    relocate(&mut other, id, 36, bin);
    let question = asked(&one, &other, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);
}

/// A merge without a person has put a password and a note of two devices
/// together. If the versions that say where the password came from had to make
/// room, it looks as if it had been set only then.
#[test]
fn in_the_trash_a_list_that_has_lost_its_start_says_nothing() {
    for left in [1, 3] {
        let (base, id) = vault();
        let bin = trash(&base);
        let (mut first, mut second) = (base.clone(), base);
        set(&mut first, id, 10, fields::PASSWORD, "replaced");
        let mut third = first.clone();
        set(&mut third, id, 15, fields::PASSWORD, "the last one");
        set(&mut second, id, 20, fields::NOTES, "a note");
        let mut first = without_a_word(&first, &second, id);
        relocate(&mut third, id, 35, bin);

        let mut entry = first.entry_mut(id).expect("it");
        let mut versions = entry.history.take().expect("some").get_entries().clone();
        assert_eq!(versions.len(), 3);
        versions.drain(..3 - left);
        entry.history = Some(history::history_of(versions));
        let report = diff(&first, &third);
        let is_asked = !report.questions().is_empty();
        assert_eq!(is_asked, left == 1, "{left}");
        if !is_asked {
            let merged = without_a_word(&first, &third, id);
            assert_eq!(value(&merged, id, fields::PASSWORD), "the last one");
        }
    }
}

/// Nobody is asked there, and what belongs together still comes from one side:
/// the later password does not get the user name somebody has given to the
/// other one.
#[test]
fn in_the_trash_a_password_keeps_its_user_name() {
    let (mut base, id) = vault();
    set(&mut base, id, 1, fields::USERNAME, "of both");
    let bin = trash(&base);
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut theirs, id, 5, fields::USERNAME, "of theirs");
    set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
    set(&mut ours, id, 8, fields::PASSWORD, "ours");
    relocate(&mut ours, id, 9, bin);
    for (one, two) in [(&ours, &theirs), (&theirs, &ours)] {
        let merged = without_a_word(one, two, id);
        assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
        assert_eq!(value(&merged, id, fields::USERNAME), "of both");
    }
}

/// What somebody has got is what they can find: nothing in the trash, and nothing
/// that is only in another folder.
#[test]
fn what_was_brought_is_new_or_changed_and_not_in_the_trash() {
    let (before, id) = vault();
    let (bin, work) = (trash(&before), folder(&before, "Work"));
    let after = |change: &dyn Fn(&mut Database)| {
        let mut after = before.clone();
        change(&mut after);
        after
    };
    let add = |to: GroupId| {
        after(&|db| {
            db.group_mut(to).expect("a folder").add_entry();
        })
    };
    let moved = |to: GroupId| after(&|db| relocate(db, id, 5, to));
    let changed = after(&|db| set(db, id, 5, fields::PASSWORD, "other"));
    let thrown_away = moved(bin);
    for (n, after, brings) in [
        (0, before.clone(), 0),
        (1, add(work), 1),
        (2, add(bin), 0),
        (3, changed, 1),
        (4, moved(work), 0),
        (5, moved(before.root().id()), 0),
        (6, thrown_away.clone(), 0),
    ] {
        assert_eq!(entries_brought(&before, &after), brings, "{n}");
    }
    // Out of the trash it is there again.
    assert_eq!(entries_brought(&thrown_away, &before), 1);
}
