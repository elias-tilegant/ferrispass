//! Answers that wait here, because another question is still open. The vault
//! does not have them yet, and says nothing of them. What somebody has decided
//! on another Mac meanwhile does not go over them without a word, as it would
//! not if the vault had them.

use super::answers::{NEITHER, THERE, answered_at, two_passwords};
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

    /// What is asked about it by now, and which side has changed since then.
    fn again(&self, ours: &Database, there: &Database) -> Option<(Question, Both<bool>)> {
        let question = about(&compare(ours, there, &self.known), &self.thing)?;
        let changed = question.changed_since(&self.before);
        Some((question, changed))
    }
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

        let waiting = Waiting::answer(&ours, &theirs, &thing, Side::Local);
        let (question, changed) = waiting.again(&ours, &there).expect("the question");
        assert_eq!(whats(&question), [What::Password], "{limit}");
        assert_eq!(changed, THERE);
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
#[test]
fn another_answer_about_a_folder_does_not_go_over_one_that_waits() {
    let (mut base, id) = vault();
    let work = folder(&base, "Work");
    let [one, two] = ["Home", "Office"].map(|name| {
        let folder = base.root_mut().add_group().id();
        let mut it = base.group_mut(folder).expect("the folder");
        it.name = name.into();
        it.times.last_modification = Some(at(0));
        it.times.location_changed = Some(at(0));
        folder
    });
    let [ours, theirs] = [one, two].map(|to| {
        let mut db = base.clone();
        relocate(&mut db, id, 5, to);
        relocate_folder(&mut db, work, 5, to);
        db
    });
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
