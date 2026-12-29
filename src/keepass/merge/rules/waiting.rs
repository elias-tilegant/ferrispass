//! Answers that wait here, because another question is still open. The vault
//! does not have them yet, and says nothing of them. What somebody has decided
//! on another Mac meanwhile does not go over them without a word, as it would
//! not if the vault had them.

use super::answers::{NEITHER, THERE, answered_at, rename_folder, two_passwords};
use super::deletions::delete_folder_for_good;
use super::*;

/// One question that has its answer.
struct Waiting {
    thing: Thing,
    before: Question,
    known: Known,
}

fn about(report: &ConflictReport, thing: &Thing) -> Option<Question> {
    let mut questions = report.questions().iter();
    questions.find(|one| one.thing == *thing).cloned()
}

impl Waiting {
    fn answer(ours: &Database, theirs: &Database, thing: &Thing, side: Side) -> Self {
        let mut known = NOBODY_KNOWS();
        let report = compare(ours, theirs, &known);
        let mut answers = Answers::default();
        answers.give(thing.clone(), side);
        known.keep(&report, &answers);
        Self {
            thing: thing.clone(),
            before: about(&report, thing).expect("a question"),
            known,
        }
    }

    /// The two are compared once more, and what is asked then gets this answer
    /// or none.
    fn look(&mut self, ours: &Database, there: &Database, side: Option<Side>) {
        let report = compare(ours, there, &self.known);
        let mut answers = Answers::default();
        for question in side.and(Some(report.questions())).into_iter().flatten() {
            answers.give(question.thing.clone(), side.expect("a side"));
        }
        self.known.keep(&report, &answers);
    }

    fn take_back(&mut self, ours: &Database, there: &Database) {
        let mut report = compare(ours, there, &self.known);
        report.forget_the_answer(&self.thing);
        self.known.keep(&report, &Answers::default());
    }

    /// What is asked about it by now, and which side has changed since then.
    fn again(&self, ours: &Database, there: &Database) -> Option<(Question, Both<bool>)> {
        let question = about(&compare(ours, there, &self.known), &self.thing)?;
        let changed = question.changed_since(&self.before);
        Some((question, changed))
    }
}

fn new_folder(db: &mut Database, name: &str) -> GroupId {
    let mut root = db.root_mut();
    let mut folder = root.add_group();
    folder.name = name.into();
    folder.times.last_modification = Some(at(0));
    folder.times.location_changed = Some(at(0));
    folder.id()
}

/// What comes out if nobody is asked anything. It still goes by an answer, so
/// that has to get into the vault.
fn merged_without_a_question(ours: &Database, there: &Database, known: &Known) -> Database {
    let report = compare(ours, there, known);
    assert_eq!(report.questions(), []);
    assert!(report.needs_the_window(), "it goes by an answer");
    let _clock = At::minute(60);
    apply(ours, there, &Answers::default(), &report).expect("the merge")
}

/// Whether somebody is asked about it who has answered nothing yet.
fn is_asked(ours: &Database, there: &Database, thing: &Thing) -> bool {
    about(&diff(ours, there), thing).is_some()
}

#[test]
fn another_answer_does_not_go_over_one_that_waits() {
    for limit in [0, 1, 10] {
        let (ours, theirs, id) = two_passwords(Some(limit));
        let thing = Thing::Entry(id.uuid());
        let there = answered_at(30, &theirs, &ours, Side::Local);
        // Nobody has said anything here, so it is settled.
        assert!(!is_asked(&ours, &there, &thing));

        let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
        let (question, changed) = waiting.again(&ours, &there).expect("the question");
        assert_eq!(whats(&question), [What::Password], "{limit}");
        assert_eq!(changed, THERE);
        // It stays a question for as long as nobody answers it.
        for _ in 0..3 {
            waiting.look(&ours, &there, None);
            assert!(waiting.again(&ours, &there).is_some(), "{limit}");
        }
        // Nobody was asked where it is.
        let mut moved = there.clone();
        let root = moved.root().id();
        relocate(&mut moved, id, 35, root);
        let (question, _) = waiting.again(&ours, &moved).expect("the question");
        assert_eq!(whats(&question), [What::Password], "{limit}");
        // The two say the same.
        let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
        assert!(waiting.again(&ours, &there).is_none());
    }
}

/// The same with a picture and an attachment. Both have a number that says
/// something in one vault only.
#[test]
fn a_picture_and_an_attachment_somebody_has_taken_are_not_replaced() {
    let (mut base, id) = vault();
    let another = Value::unprotected(vec![0]);
    base.root_mut()
        .add_entry()
        .add_attachment("other.pem", another);
    let [ours, theirs] = [1, 2].map(|content| {
        let mut db = base.clone();
        let mut entry = db.entry_mut(id).expect("the entry");
        entry.set_icon_custom_new(vec![content]);
        entry.add_attachment("key.pem", Value::unprotected(vec![content]));
        entry.times.last_modification = Some(at(5));
        db
    });
    let thing = Thing::Entry(id.uuid());
    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    let there = answered_at(30, &theirs, &ours, Side::Local);
    let report = compare(&ours, &there, &waiting.known);
    let question = about(&report, &thing).expect("the question");
    assert_eq!(whats(&question), [What::Attachments, What::Icon]);
}

/// A Mac that asks nobody has put the two together by the time. Nothing has
/// changed since the answer, so that one counts.
#[test]
fn a_merge_nobody_was_asked_about_does_not_take_an_answer_away() {
    let (ours, theirs, id) = two_passwords(None);
    let thing = Thing::Entry(id.uuid());
    let mut there = ours.clone();
    set(&mut there, id, 6, fields::PASSWORD, "theirs");
    assert!(!is_asked(&ours, &there, &thing));

    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    let (_, changed) = waiting.again(&ours, &there).expect("the question");
    assert_eq!(changed, NEITHER);
    let merged = answered(&ours, &there, &waiting.known, Side::Local);
    assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
}

/// An entry and a folder, each moved to two places in one second.
fn moved_to_two_places() -> ([Database; 2], EntryId, GroupId, [GroupId; 2]) {
    let (mut base, id) = vault();
    let work = folder(&base, "Work");
    let [one, two] = ["Home", "Office"].map(|name| new_folder(&mut base, name));
    let sides = [one, two].map(|to| {
        let mut db = base.clone();
        relocate(&mut db, id, 5, to);
        relocate_folder(&mut db, work, 5, to);
        db
    });
    (sides, id, work, [one, two])
}

#[test]
fn another_answer_about_a_folder_does_not_go_over_one_that_waits() {
    let ([ours, theirs], id, work, _) = moved_to_two_places();
    let there = answered_at(30, &theirs, &ours, Side::Local);
    for thing in [Thing::Entry(id.uuid()), Thing::Folder(work.uuid())] {
        assert!(!is_asked(&ours, &there, &thing));
        let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
        let (question, changed) = waiting.again(&ours, &there).expect("the question");
        assert_eq!(whats(&question), [What::Folder]);
        assert_eq!(changed, THERE);
        let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
        assert!(waiting.again(&ours, &there).is_none());
    }
}

/// Somebody there has taken what is here, so what was said here has come true.
/// What happens there after that is something new.
#[test]
fn an_answer_ends_when_both_hold_the_same() {
    let (ours, theirs, id) = two_passwords(None);
    let thing = Thing::Entry(id.uuid());
    let mut there = answered_at(30, &theirs, &ours, Side::Remote);
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    waiting.look(&ours, &there, None);
    set(&mut there, id, 40, fields::PASSWORD, "new");
    assert!(waiting.again(&ours, &there).is_none());

    let ([ours, theirs], id, _, [_, two]) = moved_to_two_places();
    let thing = Thing::Entry(id.uuid());
    let mut there = answered_at(30, &theirs, &ours, Side::Remote);
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    waiting.look(&ours, &there, None);
    relocate(&mut there, id, 40, two);
    assert!(waiting.again(&ours, &there).is_none());

    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let mut there = answered_at(30, &gone, &ours, Side::Remote);
    let mut waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    waiting.look(&ours, &there, None);
    let bin = trash(&there);
    relocate(&mut there, id, 40, bin);
    assert!(waiting.again(&ours, &there).is_none());
}

/// Somebody has kept an entry, and then says which password it has. That does
/// not end the first answer.
#[test]
fn an_answer_about_something_else_leaves_the_first_one() {
    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let mut there = answered_at(30, &ours, &gone, Side::Local);
    let root = there.root().id();
    relocate(&mut there, id, 35, root);
    set(&mut there, id, 36, fields::PASSWORD, "theirs");
    let mut waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    set(&mut ours, id, 37, fields::PASSWORD, "ours too");
    let (question, _) = waiting.again(&ours, &there).expect("the question");
    assert_eq!(whats(&question), [What::Password]);
    waiting.look(&ours, &there, Some(Side::Local));
    let bin = trash(&there);
    relocate(&mut there, id, 40, bin);
    let (question, _) = waiting.again(&ours, &there).expect("the question");
    assert!(whats(&question).contains(&What::Folder));
}

/// Somebody says which password an entry has, and there it is in the trash for a
/// while. Another Mac has got the vault from here and deletes the entry, and
/// that one knew this password.
#[test]
fn what_somebody_has_decided_about_is_not_deleted_without_a_question() {
    let (ours, theirs, id) = two_passwords(None);
    let thing = Thing::Entry(id.uuid());
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    let mut thrown_away = theirs.clone();
    let bin = trash(&thrown_away);
    relocate(&mut thrown_away, id, 30, bin);
    assert!(waiting.again(&ours, &thrown_away).is_none());
    waiting.look(&ours, &thrown_away, None);

    let mut there = ours.clone();
    delete_for_good(&mut there, id, 40);
    assert!(!is_asked(&ours, &there, &thing));
    let (question, _) = waiting.again(&ours, &there).expect("the question");
    assert!(question.deleted.is_some());
}

/// Changed here and deleted there. Somebody here keeps it, and somebody else
/// lets it go. It is in the trash there, or the trash was emptied since.
#[test]
fn what_somebody_wants_to_keep_is_not_thrown_away_by_another_answer() {
    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let thrown_away = answered_at(30, &ours, &gone, Side::Remote);
    let mut deleted = thrown_away.clone();
    delete_for_good(&mut deleted, id, 35);
    let waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    // It is still the same question, and says the same.
    let (question, _) = waiting.again(&ours, &gone).expect("the question");
    assert_eq!(question, waiting.before);
    // Somebody there keeps it as well, and has put it somewhere else since.
    let mut moved = answered_at(30, &ours, &gone, Side::Local);
    let root = moved.root().id();
    relocate(&mut moved, id, 35, root);
    assert!(waiting.again(&ours, &moved).is_none());
    for (there, expected) in [(&thrown_away, vec![What::Folder]), (&deleted, Vec::new())] {
        assert!(!is_asked(&ours, there, &thing));
        let (question, changed) = waiting.again(&ours, there).expect("the question");
        assert_eq!(whats(&question), expected);
        assert_eq!(question.deleted.is_some(), expected.is_empty());
        assert_eq!(changed, THERE);
        let _clock = At::minute(40);
        let kept = answered(&ours, there, &waiting.known, Side::Local);
        assert_eq!(value(&kept, id, fields::PASSWORD), "ours");
        assert!(kept.entry(id).expect("it").parent().id() != trash(&kept));
        assert_eq!(diff(&kept, there).questions(), []);
    }
}

/// Deleted here and changed there. Somebody here lets it go, and somebody else
/// has kept it.
#[test]
fn what_somebody_lets_go_does_not_come_back_by_another_answer() {
    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_for_good(&mut ours, id, 8);
    set(&mut theirs, id, 5, fields::PASSWORD, "theirs");
    let there = answered_at(30, &theirs, &ours, Side::Local);
    assert!(!is_asked(&ours, &there, &thing));

    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    let (question, changed) = waiting.again(&ours, &there).expect("the question");
    let deletion = question.deleted.expect("a deletion");
    assert_eq!((deletion.is_changed, deletion.is_moved), (false, false));
    assert_eq!(changed, THERE);
    let gone = {
        let _clock = At::minute(40);
        answered(&ours, &there, &waiting.known, Side::Local)
    };
    assert_eq!(gone.entry(id).expect("it").parent().id(), trash(&gone));
    assert_eq!(diff(&gone, &there).questions(), []);

    // It is in the trash there by now, where somebody here wanted it.
    let mut thrown_away = there.clone();
    let bin = trash(&there);
    relocate(&mut thrown_away, id, 35, bin);
    assert!(waiting.again(&ours, &thrown_away).is_none());

    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
    assert!(waiting.again(&ours, &there).is_none());
}

/// The same for a folder somebody has taken out of the trash, while somebody
/// else has emptied it: kept here and thrown away there, or the other way
/// round.
#[test]
fn a_folder_goes_or_stays_by_no_other_answer_than_the_one_that_waits() {
    let (mut base, _) = vault();
    let work = folder(&base, "Work");
    let thing = Thing::Folder(work.uuid());
    let (bin, root) = (trash(&base), base.root().id());
    relocate_folder(&mut base, work, 4, bin);
    let (mut has_it, mut gone) = (base.clone(), base);
    relocate_folder(&mut has_it, work, 6, root);
    delete_folder_for_good(&mut gone, work, 8);

    let there = answered_at(30, &has_it, &gone, Side::Remote);
    assert!(!is_asked(&has_it, &there, &thing));
    let waiting = Waiting::answer(&has_it, &gone, &thing, Side::Local);
    let (question, _) = waiting.again(&has_it, &there).expect("the question");
    assert_eq!(whats(&question), [What::Folder]);

    let there = answered_at(30, &has_it, &gone, Side::Local);
    assert!(!is_asked(&gone, &there, &thing));
    let waiting = Waiting::answer(&gone, &has_it, &thing, Side::Local);
    let (question, changed) = waiting.again(&gone, &there).expect("the question");
    assert!(question.deleted.is_some());
    assert_eq!(changed, THERE);
}

/// Deleted here and moved there. Somebody here wants it back, and somebody else
/// has thrown it away meanwhile. Nobody is asked about something in the trash,
/// but it stays there.
#[test]
fn what_somebody_wants_back_is_not_deleted_for_good() {
    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_for_good(&mut ours, id, 8);
    let root = theirs.root().id();
    relocate(&mut theirs, id, 5, root);
    let there = answered_at(30, &theirs, &ours, Side::Remote);
    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
    for (known, is_there) in [(&NOBODY_KNOWS(), false), (&waiting.known, true)] {
        let report = compare(&ours, &there, known);
        assert_eq!(report.questions(), []);
        let merged = apply(&ours, &there, &Answers::default(), &report).expect("the merge");
        assert_eq!(merged.entry(id).is_some(), is_there);
    }
}

/// The same, and it comes back as a question about its folder. Whoever says
/// once more that it stays does not find it in the trash.
#[test]
fn what_somebody_wants_to_keep_can_be_asked_about_again_and_again() {
    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let there = answered_at(30, &ours, &gone, Side::Remote);
    let mut waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    for answer in [None, Some(Side::Local), None, Some(Side::Local)] {
        waiting.look(&ours, &there, answer);
        let (question, _) = waiting.again(&ours, &there).expect("the question");
        assert_eq!(whats(&question), [What::Folder]);
    }
    // Somebody there throws it away once more.
    let mut again = there.clone();
    let (root, bin) = (again.root().id(), trash(&again));
    relocate(&mut again, id, 40, root);
    relocate(&mut again, id, 41, bin);
    assert!(waiting.again(&ours, &again).is_some());
    // Whoever says now that it can go is not asked once more.
    waiting.look(&ours, &again, Some(Side::Remote));
    assert!(waiting.again(&ours, &again).is_none());
    let _clock = At::minute(50);
    let merged = answered(&ours, &again, &waiting.known, Side::Remote);
    assert_eq!(merged.entry(id).expect("it").parent().id(), bin);
}

/// Somebody here lets an entry go that was deleted there, and somebody else has
/// kept it and put it into another folder. So it is asked where it is. If it is
/// in the trash on both sides, there is nothing to ask.
#[test]
fn what_was_to_go_and_is_in_two_folders_is_asked_about() {
    let (base, id) = vault();
    let work = folder(&base, "Work");
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let kept = answered_at(30, &ours, &gone, Side::Local);
    let mut moved = kept.clone();
    let (root, bin) = (moved.root().id(), trash(&moved));
    relocate(&mut moved, id, 35, root);
    assert!(!is_asked(&ours, &moved, &thing));
    let waiting = Waiting::answer(&ours, &gone, &thing, Side::Remote);
    let (question, _) = waiting.again(&ours, &moved).expect("the question");
    assert_eq!(whats(&question), [What::Folder]);

    let mut there = kept;
    relocate_folder(&mut there, work, 35, bin);
    for side in [Side::Local, Side::Remote] {
        let waiting = Waiting::answer(&ours, &gone, &thing, side);
        let mut ours = ours.clone();
        relocate(&mut ours, id, 40, bin);
        assert!(waiting.again(&ours, &there).is_none());
    }
}

/// An entry is moved in one second to two folders. Somebody takes the one from
/// here, and it is in the trash there by now.
#[test]
fn what_somebody_has_put_somewhere_does_not_go_into_the_trash() {
    let (mut base, id) = vault();
    let home = base.root_mut().add_group().id();
    let thing = Thing::Entry(id.uuid());
    let root = base.root().id();
    let [ours, theirs] = [root, home].map(|to| {
        let mut db = base.clone();
        relocate(&mut db, id, 5, to);
        db
    });
    let mut there = answered_at(30, &theirs, &ours, Side::Local);
    let bin = trash(&there);
    relocate(&mut there, id, 35, bin);
    assert!(!is_asked(&ours, &there, &thing));
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    for _ in 0..3 {
        let (question, _) = waiting.again(&ours, &there).expect("the question");
        assert_eq!(whats(&question), [What::Folder]);
        waiting.look(&ours, &there, None);
    }
}

/// A folder that was deleted here and taken out of the trash there, with an
/// entry nobody has changed. The clock was right here, or a day ahead.
fn a_folder_taken_out(emptied: i64) -> (Database, Database, GroupId, EntryId) {
    let (mut base, id) = vault();
    let work = folder(&base, "Work");
    let (bin, root) = (trash(&base), base.root().id());
    relocate_folder(&mut base, work, 4, bin);
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_folder_for_good(&mut ours, work, emptied);
    relocate_folder(&mut theirs, work, 6, root);
    (ours, theirs, work, id)
}

/// Somebody here wants it back, and somebody there has agreed to the deletion.
/// All of it stays in the trash, also what has not been changed.
#[test]
fn what_is_in_a_folder_stays_with_it() {
    for (emptied, stays_by_itself) in [(8, true), (FAR_AHEAD, false)] {
        let (ours, theirs, work, id) = a_folder_taken_out(emptied);
        let thing = Thing::Folder(work.uuid());
        let there = answered_at(30, &theirs, &ours, Side::Remote);
        let holds = |db: &Database| [db.group(work).is_some(), db.entry(id).is_some()];
        let report = diff(&ours, &there);
        assert_eq!(report.questions(), []);
        let without = apply(&ours, &there, &Answers::default(), &report);
        let without = holds(&without.expect("the merge"));
        assert_eq!(without, [stays_by_itself; 2], "{emptied}");

        let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
        for _ in 0..3 {
            let merged = merged_without_a_question(&ours, &there, &waiting.known);
            assert_eq!(holds(&merged), [true; 2], "{emptied}");
            waiting.look(&ours, &there, None);
        }
    }
}

/// The folder was kept there, and only the entry in it was thrown away. Then
/// the answer that waits has nothing to say.
#[test]
fn what_is_in_a_folder_that_was_kept_can_be_in_the_trash() {
    let (ours, theirs, work, id) = a_folder_taken_out(FAR_AHEAD);
    let thing = Thing::Folder(work.uuid());
    let mut there = answered_at(30, &theirs, &ours, Side::Local);
    let bin = trash(&there);
    relocate(&mut there, id, 35, bin);
    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
    let report = compare(&ours, &there, &waiting.known);
    assert_eq!(report.questions(), []);
    let _clock = At::minute(60);
    let merged = apply(&ours, &there, &Answers::default(), &report).expect("the merge");
    assert_eq!(merged.entry(id).expect("it").parent().id(), bin);
}

/// Somebody lets an entry go that was deleted here. Its folder is in the trash
/// there by now, and here it was moved later. Or nobody can tell which was
/// later, and somebody is asked about both.
#[test]
fn what_was_to_go_does_not_stay_with_its_folder() {
    let (mut base, id) = vault();
    let work = folder(&base, "Work");
    let thing = Thing::Entry(id.uuid());
    let home = base.root_mut().add_group().id();
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_for_good(&mut ours, id, 8);
    set(&mut theirs, id, 5, fields::PASSWORD, "theirs");
    relocate_folder(&mut ours, work, 20, home);
    for (thrown_away, folder_is_asked) in [(15, false), (FAR_AHEAD, true)] {
        let mut there = theirs.clone();
        let bin = trash(&there);
        relocate_folder(&mut there, work, thrown_away, bin);
        let by_itself = diff(&ours, &there);
        assert!(about(&by_itself, &thing).is_none());
        let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
        let report = compare(&ours, &there, &waiting.known);
        let question = about(&report, &thing).expect("a question");
        assert!(question.deleted.is_some());
        let folder = about(&report, &Thing::Folder(work.uuid()));
        assert_eq!(folder.is_some(), folder_is_asked);

        let _clock = At::minute(40);
        let merged = answered(&ours, &there, &waiting.known, Side::Local);
        let entry = merged.entry(id);
        assert!(entry.is_none_or(|entry| entry.parent().id() == bin));
        let folder = merged.group(work).expect("the folder");
        assert_eq!(folder.parent().expect("one").id(), home);
    }
}

/// Somebody keeps an entry, and its folder is thrown away there. The question
/// is about that folder, and whoever answers it has decided about the entry.
#[test]
fn what_somebody_wants_to_keep_does_not_go_with_its_folder() {
    let (base, id) = vault();
    let work = folder(&base, "Work");
    let [thing, above] = [Thing::Entry(id.uuid()), Thing::Folder(work.uuid())];
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let mut there = gone.clone();
    let bin = trash(&there);
    relocate_folder(&mut there, work, 30, bin);
    let kept = answered_at(35, &there, &ours, Side::Remote);
    for there in [&there, &kept] {
        let mut waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
        // The entry is still asked about, or both have it by now.
        waiting.look(&ours, there, Some(Side::Local));
        let report = compare(&ours, there, &waiting.known);
        let question = about(&report, &above).expect("the question about the folder");
        assert_eq!(whats(&question), [What::Folder]);
        for side in [Side::Local, Side::Remote] {
            let mut waiting = Waiting {
                known: waiting.known.clone(),
                thing: above.clone(),
                before: question.clone(),
            };
            waiting.look(&ours, there, Some(side));
            waiting.look(&ours, there, Some(side));
            let _clock = At::minute(50);
            let merged = answered(&ours, there, &waiting.known, side);
            let is_away = thrown_away(&merged, work);
            assert_eq!(is_away, side == Side::Remote);
            assert!(merged.entry(id).is_some());
        }
    }
}

/// Somebody wants to have a folder, and both have thrown away the one it is in.
/// It stays there, also when a third Mac comes that has deleted it.
#[test]
fn a_folder_that_has_stayed_in_the_trash_is_not_deleted_by_a_third_mac() {
    let (mut base, _) = vault();
    let work = folder(&base, "Work");
    let bin = trash(&base);
    let home = new_folder(&mut base, "Home");
    let (mut ours, mut gone) = (base.clone(), base);
    relocate_folder(&mut ours, home, 5, work);
    delete_folder_for_good(&mut gone, home, 8);
    let waiting = Waiting::answer(&ours, &gone, &Thing::Folder(home.uuid()), Side::Local);
    let mut there = gone.clone();
    for db in [&mut ours, &mut there] {
        relocate_folder(db, work, 30, bin);
    }
    let merged = merged_without_a_question(&ours, &there, &waiting.known);
    assert!(merged.group(home).is_some());

    let once_more = |there: &Database| {
        let report = diff(&merged, there);
        assert_eq!(report.questions(), []);
        let _clock = At::minute(80);
        let merged = apply(&merged, there, &Answers::default(), &report);
        merged.expect("the merge").group(home).is_some()
    };
    assert!(once_more(&gone));
    // Another deletion is not the one somebody has decided against.
    let mut emptied = merged.clone();
    delete_folder_for_good(&mut emptied, home, 70);
    assert!(!once_more(&emptied));
}

/// Somebody lets a folder go that was deleted here, with the one in it. The
/// outer one is back by now, and the inner one has got another name there. That
/// alone would keep it.
#[test]
fn what_was_to_go_does_not_stay_for_its_new_name() {
    let (mut base, _) = vault();
    let [outer, inner, home] = ["Outer", "Inner", "Home"].map(|name| new_folder(&mut base, name));
    relocate_folder(&mut base, inner, 1, outer);
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_folder_for_good(&mut ours, inner, 8);
    let mut back = ours.clone();
    delete_folder_for_good(&mut ours, outer, 9);
    relocate_folder(&mut theirs, outer, 5, home);
    let waiting = Waiting::answer(&ours, &theirs, &Thing::Folder(outer.uuid()), Side::Local);

    relocate_folder(&mut back, outer, 5, home);
    rename_folder(&mut theirs, inner, 35, "Another");
    let thing = Thing::Folder(inner.uuid());
    assert!(!is_asked(&back, &theirs, &thing));
    let report = compare(&back, &theirs, &waiting.known);
    let question = about(&report, &thing).expect("the question");
    assert!(question.deleted.is_some());
}

/// Somebody lets a folder go that was moved here. It was in the trash since, and
/// came out again. There it was deleted once more by somebody who knew all of
/// that. Only an entry that was added here after it would keep the folder.
#[test]
fn what_was_to_go_does_not_stay_for_a_new_entry() {
    let (mut base, _) = vault();
    let home = new_folder(&mut base, "Home");
    let (work, bin) = (folder(&base, "Work"), trash(&base));
    let thing = Thing::Folder(work.uuid());
    let (mut here, mut gone) = (base.clone(), base);
    relocate_folder(&mut here, work, 5, home);
    delete_folder_for_good(&mut gone, work, 8);
    let mut waiting = Waiting::answer(&here, &gone, &thing, Side::Remote);
    relocate_folder(&mut here, work, 10, bin);
    waiting.look(&here, &gone, None);
    relocate_folder(&mut here, work, 20, home);
    let mut there = here.clone();
    delete_folder_for_good(&mut there, work, 30);
    assert!(waiting.again(&here, &there).is_none(), "it goes");

    let mut folder = here.group_mut(work).expect("the folder");
    let mut new = folder.add_entry();
    new.times.last_modification = Some(at(35));
    new.times.location_changed = Some(at(35));
    assert!(!is_asked(&here, &there, &thing));
    assert!(waiting.again(&here, &there).is_some());
}

/// The copy that has deleted it does not say so any more. Then it would simply
/// come back.
#[test]
fn what_was_to_go_does_not_come_back_when_nothing_says_it_was_deleted() {
    let (base, id) = vault();
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut theirs) = (base.clone(), base);
    delete_for_good(&mut ours, id, 8);
    set(&mut theirs, id, 5, fields::PASSWORD, "theirs");
    let mut silent = ours.clone();
    silent.deleted_objects.remove(&id.uuid());
    assert!(!is_asked(&silent, &theirs, &thing));

    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    for _ in 0..3 {
        let (question, _) = waiting.again(&silent, &theirs).expect("the question");
        assert!(question.deleted.is_some());
        waiting.look(&silent, &theirs, None);
    }
    let _clock = At::minute(40);
    let merged = answered(&silent, &theirs, &waiting.known, Side::Local);
    let entry = merged.entry(id);
    assert!(entry.is_none_or(|entry| entry.parent().id() == trash(&merged)));

    // Nothing takes it away from whoever wants to have it.
    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
    let report = compare(&silent, &theirs, &waiting.known);
    assert_eq!(report.questions(), []);
    assert!(!report.needs_the_window());
}

/// Somebody lets an entry go, and it is in another folder there by now. That
/// one was moved on both sides in one second, so it is asked about as well.
#[test]
fn what_was_to_go_is_asked_about_beside_the_folder_it_is_in() {
    let (mut base, id) = vault();
    let [home, one, two] = ["Home", "One", "Two"].map(|name| new_folder(&mut base, name));
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let waiting = Waiting::answer(&ours, &gone, &thing, Side::Remote);
    let mut there = ours.clone();
    relocate(&mut there, id, 35, home);
    relocate_folder(&mut ours, home, 20, one);
    relocate_folder(&mut there, home, 20, two);
    let by_itself = diff(&ours, &there);
    assert!(about(&by_itself, &thing).is_none());
    assert!(about(&by_itself, &Thing::Folder(home.uuid())).is_some());
    let (question, _) = waiting.again(&ours, &there).expect("the question");
    assert_eq!(whats(&question), [What::Folder]);
}

/// Somebody keeps an entry. There it is in another folder by now, and that one
/// was thrown away. Here that folder is empty, so a question about it would say
/// nothing of the entry.
#[test]
fn what_somebody_wants_to_keep_does_not_go_with_a_folder_it_was_not_in() {
    let (mut base, id) = vault();
    let home = new_folder(&mut base, "Home");
    let (work, bin) = (folder(&base, "Work"), trash(&base));
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    let mut there = ours.clone();
    relocate(&mut there, id, 30, home);
    relocate_folder(&mut there, home, 31, bin);
    assert!(!is_asked(&ours, &there, &thing));

    let report = compare(&ours, &there, &waiting.known);
    let question = about(&report, &thing).expect("the question");
    assert_eq!(whats(&question), [What::Folder]);
    assert!(about(&report, &Thing::Folder(home.uuid())).is_none());
    let _clock = At::minute(40);
    let merged = answered(&ours, &there, &waiting.known, Side::Local);
    assert_eq!(merged.entry(id).expect("it").parent().id(), work);
    assert!(thrown_away(&merged, home));
}

/// Somebody is asked whether a folder goes, and something was moved into it
/// there. Here nobody can see that it goes with it, so that is asked about too:
/// the folder of an entry that was to stay, or an entry that was to go and
/// would stay with the folder.
#[test]
fn what_was_moved_into_a_folder_that_can_go_is_asked_about() {
    let (mut base, id) = vault();
    let [home, office] = ["Home", "Office"].map(|name| new_folder(&mut base, name));
    let (work, bin) = (folder(&base, "Work"), trash(&base));
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let mut there = ours.clone();
    relocate_folder(&mut there, office, 6, home);
    let mut here = ours.clone();
    delete_folder_for_good(&mut here, office, 8);
    for side in [Side::Local, Side::Remote] {
        let waiting = Waiting::answer(&ours, &gone, &thing, side);
        let mut there = there.clone();
        let mut asked = vec![thing.clone(), Thing::Folder(office.uuid())];
        if side == Side::Local {
            relocate_folder(&mut there, work, 20, office);
            relocate(&mut there, id, 30, bin);
            asked.push(Thing::Folder(work.uuid()));
        } else {
            relocate(&mut there, id, 30, office);
        }
        let report = compare(&here, &there, &waiting.known);
        assert_eq!(report.questions().len(), asked.len());
        assert!(asked.iter().all(|one| about(&report, one).is_some()));
    }
}

/// Somebody keeps an entry. There it is in another folder by now, and that one
/// was moved on both sides in one second: there into the trash, or here into a
/// folder that can go. Whoever is asked about a folder sees that, but not that
/// the entry is in it.
#[test]
fn what_is_in_a_folder_that_is_asked_about_is_asked_about_too() {
    let (mut base, id) = vault();
    let [home, office] = ["Home", "Office"].map(|name| new_folder(&mut base, name));
    let (work, bin) = (folder(&base, "Work"), trash(&base));
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    for is_in_trash in [true, false] {
        let (mut here, mut there) = (ours.clone(), ours.clone());
        relocate_folder(&mut here, home, 20, office);
        relocate_folder(&mut there, home, 20, if is_in_trash { bin } else { work });
        relocate(&mut there, id, 30, home);
        let mut asked = vec![home];
        if !is_in_trash {
            delete_folder_for_good(&mut there, office, 10);
            relocate_folder(&mut here, office, 25, work);
            asked.push(office);
        }
        let asked = asked.iter().map(|id| Thing::Folder(id.uuid()));
        let asked: Vec<Thing> = asked.collect();
        let before = compare(&here, &there, &Known::default());
        assert_eq!(before.questions().len(), asked.len());

        let report = compare(&here, &there, &waiting.known);
        assert!(asked.iter().all(|one| about(&report, one).is_some()));
        let question = about(&report, &thing).expect("the question");
        assert_eq!(whats(&question), [What::Folder]);
    }
}

/// Somebody keeps an entry, and it was moved on both sides in one second. Here
/// it is in a new folder in one that can go. There it is in a folder that is
/// going to be in the same new one, and only that has not been asked about.
#[test]
fn both_ways_to_a_folder_that_can_go_are_looked_at() {
    let (mut base, id) = vault();
    let [home, office] = ["Home", "Office"].map(|name| new_folder(&mut base, name));
    let work = folder(&base, "Work");
    let thing = Thing::Entry(id.uuid());
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "ours");
    delete_for_good(&mut gone, id, 8);
    let waiting = Waiting::answer(&ours, &gone, &thing, Side::Local);
    let (mut here, mut there) = (ours.clone(), ours);
    delete_folder_for_good(&mut there, home, 10);
    relocate(&mut there, id, 20, office);
    let inner = new_folder(&mut here, "Inner");
    relocate_folder(&mut here, inner, 15, home);
    relocate(&mut here, id, 20, inner);
    relocate_folder(&mut here, home, 25, work);
    relocate_folder(&mut here, office, 30, inner);
    let [home, office] = [home, office].map(|id| Thing::Folder(id.uuid()));
    for thing in [&thing, &home] {
        assert!(is_asked(&here, &there, thing));
    }
    assert!(!is_asked(&here, &there, &office));

    let report = compare(&here, &there, &waiting.known);
    assert!(about(&report, &office).is_some());
}

/// As long as the question is the same, it is asked because it is open and not
/// because of the answer. A file that cannot be put together with this one in
/// between takes no answer away.
#[test]
fn a_question_that_is_still_open_goes_by_no_answer() {
    let ([ours, theirs], id, work, _) = moved_to_two_places();
    let (one, two, secret) = two_passwords(None);
    let mut gone = two.clone();
    delete_for_good(&mut gone, secret, 8);
    for (ours, theirs, thing) in [
        (&ours, &theirs, Thing::Entry(id.uuid())),
        (&ours, &theirs, Thing::Folder(work.uuid())),
        (&one, &two, Thing::Entry(secret.uuid())),
        (&one, &gone, Thing::Entry(secret.uuid())),
    ] {
        for side in [Side::Local, Side::Remote] {
            let mut waiting = Waiting::answer(ours, theirs, &thing, side);
            assert!(!compare(ours, theirs, &waiting.known).plan.goes_by_answers);
            waiting.look(ours, &Database::new(), None);
            let report = compare(ours, theirs, &waiting.known);
            assert!(report.plan.waiting.contains_key(&thing));
        }
    }
}

fn thrown_away(db: &Database, id: GroupId) -> bool {
    let folder = db.group(id).expect("the folder");
    let above = folder.parent().expect("a folder").id();
    above == trash(db)
}

/// Nobody is asked in the trash as long as what loses stays there. What
/// somebody has said counts there too.
#[test]
fn in_the_trash_it_comes_out_as_somebody_has_said() {
    let (ours, theirs, id) = two_passwords(None);
    let thing = Thing::Entry(id.uuid());
    let mut there = answered_at(30, &theirs, &ours, Side::Local);
    let bin = trash(&there);
    relocate(&mut there, id, 35, bin);
    let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    let merged = merged_without_a_question(&ours, &there, &waiting.known);
    assert_eq!(merged.entry(id).expect("it").parent().id(), bin);
    assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
    assert!(passwords_before(&merged, id).contains(&"theirs".to_string()));
}

/// Somebody takes the answer back, and with it what it said about everything in
/// the folder.
#[test]
fn an_answer_somebody_has_taken_back_does_not_wait() {
    let (ours, theirs, work, id) = a_folder_taken_out(FAR_AHEAD);
    let thing = Thing::Folder(work.uuid());
    let there = answered_at(30, &theirs, &ours, Side::Remote);
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
    waiting.take_back(&ours, &theirs);
    let report = compare(&ours, &there, &waiting.known);
    assert!(!report.needs_the_window());
    let merged = apply(&ours, &there, &Answers::default(), &report).expect("the merge");
    assert!(merged.entry(id).is_none());

    // Only what the folder is called. The entry in it is in the trash by now,
    // and nobody is asked about it.
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Remote);
    let (mut back, mut there) = (theirs.clone(), theirs);
    delete_for_good(&mut back, id, FAR_AHEAD);
    let bin = trash(&there);
    relocate(&mut there, id, 35, bin);
    rename_folder(&mut back, work, 20, "One");
    rename_folder(&mut there, work, 20, "Two");
    let stays = |waiting: &Waiting| {
        let merged = answered(&back, &there, &waiting.known, Side::Local);
        merged.entry(id).is_some()
    };
    assert!(stays(&waiting));
    waiting.take_back(&back, &there);
    assert!(stays(&waiting));

    let ([ours, theirs], id, _, _) = moved_to_two_places();
    let thing = Thing::Entry(id.uuid());
    let there = answered_at(30, &theirs, &ours, Side::Local);
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    waiting.take_back(&ours, &theirs);
    assert!(waiting.again(&ours, &there).is_none());

    let (ours, theirs, id) = two_passwords(None);
    let thing = Thing::Entry(id.uuid());
    let there = answered_at(30, &theirs, &ours, Side::Local);
    let mut waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
    assert!(waiting.again(&ours, &there).is_some());
    waiting.take_back(&ours, &there);
    assert!(waiting.again(&ours, &there).is_none());
}
