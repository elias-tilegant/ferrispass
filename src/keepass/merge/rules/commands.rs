//! What a command does to a question that is open. The star, the icon, a move
//! and the trash just happen meanwhile, and none of them is what the question
//! is about. One test for each command, and the rules they need.

use super::*;

/// The ways to ask about one entry.
#[derive(Clone, Copy, Debug, PartialEq)]
enum About {
    /// Both have a new password, at different times.
    Password,
    /// One time for both, and the website differs too.
    OneTime,
    /// The vault keeps no earlier versions.
    NoVersions,
    /// The other one has a time nobody believes.
    Future,
    /// The other one has deleted it for good.
    Deleted,
}

const EVERY: [About; 5] = [
    About::Password,
    About::OneTime,
    About::NoVersions,
    About::Future,
    About::Deleted,
];

struct StillOpen {
    ours: Database,
    theirs: Database,
    id: EntryId,
    known: Known,
    first: Question,
}

impl StillOpen {
    fn new(ours: Database, theirs: Database, id: EntryId) -> Self {
        let mut known = Known {
            together: Some(at(2)),
            ..Known::default()
        };
        let first = asked(&ours, &theirs, &known);
        known.keep(&compare(&ours, &theirs, &known));
        Self {
            ours,
            theirs,
            id,
            known,
            first,
        }
    }

    fn about(about: About) -> Self {
        let (mut base, id) = vault();
        if about == About::NoVersions {
            base.meta.history_max_items = Some(0);
        }
        let (mut ours, mut theirs) = (base.clone(), base);
        let there = match about {
            About::Password | About::NoVersions | About::Deleted => 6,
            About::OneTime => 5,
            About::Future => FAR_AHEAD,
        };
        set(&mut ours, id, 5, fields::PASSWORD, "ours");
        if about == About::Deleted {
            delete_for_good(&mut theirs, id, there);
        } else {
            set(&mut theirs, id, there, fields::PASSWORD, "theirs");
        }
        if about == About::OneTime {
            for (db, value) in [(&mut ours, "ours"), (&mut theirs, "theirs")] {
                db.entry_mut(id)
                    .expect("it")
                    .set_unprotected(fields::URL, value);
            }
        }
        Self::new(ours, theirs, id)
    }

    fn now(&self) -> Question {
        asked(&self.ours, &self.theirs, &self.known)
    }

    /// The question is the same one, and an answer to it still counts.
    fn is_as_before(&self, what: &str) {
        let now = self.now();
        assert_eq!(whats(&now), whats(&self.first), "{what}");
        assert_eq!(
            now.deleted.is_some(),
            self.first.deleted.is_some(),
            "{what}"
        );
        assert_eq!(now.changed_since(&self.first), Both::default(), "{what}");
    }

    fn answered(&self, side: Side) -> Database {
        answered(&self.ours, &self.theirs, &self.known, side)
    }

    /// Nothing is asked any more. What comes out, and the other Mac takes it.
    fn is_settled(&self) -> Database {
        let report = compare(&self.ours, &self.theirs, &self.known);
        assert_eq!(report.questions(), []);
        let merged = apply(&self.ours, &self.theirs, &Answers::default(), &report);
        let merged = merged.expect("the merge");
        let there = without_a_word(&self.theirs, &merged, self.id);
        let folder = |db: &Database| db.entry(self.id).map(|it| it.parent().id());
        assert_eq!(folder(&there), folder(&merged));
        merged
    }
}

fn folder_of(db: &Database, id: EntryId) -> GroupId {
    db.entry(id).expect("the entry").parent().id()
}

/// A folder at the top, both sides have it.
fn add_folder(db: &mut Database, name: &str) -> GroupId {
    let id = db.root_mut().add_group().id();
    let mut folder = db.group_mut(id).expect("it");
    folder.name = name.into();
    folder.times.last_modification = Some(at(0));
    folder.times.location_changed = Some(at(0));
    id
}

fn star(db: &mut Database, id: EntryId, minute: i64) {
    change(db, id, minute, |entry| entry.tags.push("Favorite".into()));
}

fn give_icon(db: &mut Database, id: EntryId, minute: i64) {
    change(db, id, minute, |_| {});
    db.entry_mut(id).expect("it").set_icon_builtin(7);
}

fn icon_of(db: &Database, id: EntryId) -> Option<Icon> {
    db.entry(id).expect("the entry").icon().cloned()
}

#[test]
fn a_star_is_not_what_is_asked_about() {
    for about in EVERY {
        let mut open = StillOpen::about(about);
        star(&mut open.ours, open.id, 10);
        open.is_as_before(&format!("{about:?}"));
        for side in [Side::Local, Side::Remote] {
            let merged = open.answered(side);
            let entry = merged.entry(open.id).expect("it");
            assert_eq!(entry.tags, ["Favorite"], "{about:?}, {side:?}");
            if about != About::Deleted {
                let password = if side == Side::Local {
                    "ours"
                } else {
                    "theirs"
                };
                assert_eq!(entry.get(fields::PASSWORD), Some(password));
            }
        }
        // And taken away again.
        change(&mut open.ours, open.id, 12, |entry| entry.tags.clear());
        open.is_as_before(&format!("{about:?}, without a star"));
    }
}

#[test]
fn an_icon_is_not_what_is_asked_about() {
    for about in EVERY {
        let mut open = StillOpen::about(about);
        give_icon(&mut open.ours, open.id, 10);
        open.is_as_before(&format!("{about:?}"));
        for side in [Side::Local, Side::Remote] {
            let icon = icon_of(&open.answered(side), open.id);
            assert_eq!(icon, Some(Icon::BuiltIn(7)), "{about:?}, {side:?}");
        }
    }
}

/// Only the ids are left of what was asked. What a star changes does not
/// become a part of the question then either.
#[test]
fn a_star_is_not_asked_about_after_a_start_of_the_app() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    set(&mut ours, id, 5, fields::URL, "ours");
    set(&mut theirs, id, 5, fields::URL, "theirs");
    star(&mut ours, id, 10);
    let known = Known::new(None, [(Thing::Entry(id.uuid()), CONTENT)]);
    assert_eq!(diff(&ours, &theirs).questions(), []);
    let question = asked(&ours, &theirs, &known);
    assert_eq!(whats(&question), [What::Website]);
    assert_eq!(
        question.content.expect("a reason").reason,
        Reason::StillOpen
    );
}

/// Two people have put an entry into two folders in one second. While that is
/// open, one of them writes a note, and one of them moves it on.
#[test]
fn a_note_does_not_close_a_question_about_the_folder() {
    let (mut base, id) = vault();
    let [one, two, three] = ["One", "Two", "Three"].map(|name| {
        let mut root = base.root_mut();
        let mut folder = root.add_group();
        folder.name = name.into();
        folder.times.last_modification = Some(at(0));
        folder.times.location_changed = Some(at(0));
        folder.id()
    });
    let (mut ours, mut theirs) = (base.clone(), base);
    relocate(&mut ours, id, 5, one);
    relocate(&mut theirs, id, 5, two);
    assert_eq!(
        whats(&asked(&ours, &theirs, &Known::default())),
        [What::Folder]
    );
    relocate(&mut theirs, id, 8, three);
    assert_eq!(diff(&ours, &theirs).questions(), []);

    let known = Known::new(None, [(Thing::Entry(id.uuid()), PLACE)]);
    for is_here in [true, false] {
        let (mut ours, mut theirs) = (ours.clone(), theirs.clone());
        let noted = if is_here { &mut ours } else { &mut theirs };
        set(noted, id, 9, fields::NOTES, "a note");
        assert_eq!(whats(&asked(&ours, &theirs, &known)), [What::Folder]);
        let merged = answered(&ours, &theirs, &known, Side::Local);
        assert_eq!(merged.entry(id).expect("it").parent().id(), one);
        assert_eq!(value(&merged, id, fields::NOTES), "a note");
    }
}

/// All that differs is one question where no common version is left, and the
/// icon is a part of it only if there is nothing else.
#[test]
fn an_icon_is_asked_about_on_its_own() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(0);
    let (mut ours, mut theirs) = (base.clone(), base);
    give_icon(&mut ours, id, 5);
    change(&mut theirs, id, 5, |_| {});
    theirs.entry_mut(id).expect("it").set_icon_builtin(8);
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Icon]);

    // With another one on each side, and no time that tells.
    for db in [&mut ours, &mut theirs] {
        let mut entry = db.entry_mut(id).expect("it");
        entry.times.last_modification = Some(at(5));
    }
    set(&mut ours, id, 5, fields::NOTES, "ours");
    let question = asked(&ours, &theirs, &Known::default());
    assert_eq!(whats(&question), [What::Notes, What::Icon]);
    let [here, there] = [
        (&ours, &theirs, Side::Local),
        (&theirs, &ours, Side::Remote),
    ]
    .map(|(one, two, side)| icon_of(&answered(one, two, &Known::default(), side), id));
    assert_eq!(here, there, "the two devices differ");
}

#[test]
fn a_move_is_not_what_is_asked_about() {
    for about in EVERY {
        let mut open = StillOpen::about(about);
        let to = open.ours.root().id();
        relocate(&mut open.ours, open.id, 10, to);
        // Nobody asks about the folder, so this is no answer to anything.
        open.known.moved_here(&open.first);
        open.is_as_before(&format!("{about:?}"));
        let merged = open.answered(Side::Local);
        assert_eq!(folder_of(&merged, open.id), to, "{about:?}");
        if about != About::Deleted {
            let merged = open.answered(Side::Remote);
            assert_eq!(folder_of(&merged, open.id), to, "{about:?}");
            assert_eq!(value(&merged, open.id, fields::PASSWORD), "theirs");
        }
    }
}

/// Two folders for one entry. The time of the other one is the same, one that
/// nobody believes, none, or a known one.
fn two_folders(there: Option<i64>, with_a_password: bool) -> (StillOpen, GroupId) {
    let (mut base, id) = vault();
    let (home, bank) = (add_folder(&mut base, "Home"), add_folder(&mut base, "Bank"));
    let to = add_folder(&mut base, "Later");
    let (mut ours, mut theirs) = (base.clone(), base);
    relocate(&mut ours, id, 5, home);
    relocate(&mut theirs, id, 5, bank);
    let mut entry = theirs.entry_mut(id).expect("it");
    entry.times.location_changed = there.map(at);
    if with_a_password {
        set(&mut ours, id, 6, fields::PASSWORD, "ours");
        set(&mut theirs, id, 7, fields::PASSWORD, "theirs");
    }
    (StillOpen::new(ours, theirs, id), to)
}

#[test]
fn moving_what_only_its_folder_is_asked_about_is_the_answer() {
    for there in [Some(5), Some(FAR_AHEAD), None] {
        let (mut open, to) = two_folders(there, false);
        assert_eq!(whats(&open.first), [What::Folder]);
        relocate(&mut open.ours, open.id, 10, to);
        open.known.moved_here(&open.first);
        // Also when something else is compared in between.
        open.known
            .keep(&compare(&open.ours, &open.theirs, &open.known));
        let merged = open.is_settled();
        assert_eq!(folder_of(&merged, open.id), to, "{there:?}");

        // The other side has moved it once more since. That is news.
        let mut later = open.theirs.clone();
        let root = later.root().id();
        relocate(&mut later, open.id, 5, root);
        later.entry_mut(open.id).expect("it").times.location_changed = there.map(at);
        if there != Some(5) {
            let question = asked(&open.ours, &later, &open.known);
            assert_eq!(whats(&question), [What::Folder], "{there:?}");
        }
    }
}

#[test]
fn a_move_answers_only_the_part_about_the_folder() {
    for there in [Some(5), Some(FAR_AHEAD), None] {
        let (mut open, to) = two_folders(there, true);
        assert_eq!(whats(&open.first), [What::Folder, What::Password]);
        relocate(&mut open.ours, open.id, 10, to);
        open.known.moved_here(&open.first);
        // Only on this Mac. The other one has not heard of it.
        let report = compare(&open.ours, &open.theirs, &open.known);
        let [question] = report.questions() else {
            panic!("{there:?}: {:?}", report.questions());
        };
        assert_eq!(whats(question), [What::Password], "{there:?}");
        // An answer from before was about the folder too.
        let changed = question.changed_since(&open.first);
        assert_eq!((changed.here, changed.there), (true, false), "{there:?}");
        open.known
            .keep(&compare(&open.ours, &open.theirs, &open.known));
        let merged = open.answered(Side::Remote);
        assert_eq!(value(&merged, open.id, fields::PASSWORD), "theirs");
        assert_eq!(folder_of(&merged, open.id), to, "{there:?}");
    }
}

/// A star does not settle a question about the folder either.
#[test]
fn a_question_about_the_folder_stays_one() {
    let (mut open, to) = two_folders(Some(5), false);
    star(&mut open.ours, open.id, 10);
    open.is_as_before("a star");
    // The other side moves it again. The time tells by now.
    relocate(&mut open.theirs, open.id, 11, to);
    let question = open.now();
    assert_eq!(whats(&question), [What::Folder]);
    let changed = question.changed_since(&open.first);
    assert_eq!((changed.here, changed.there), (false, true));
}

fn throw_away(db: &mut Database, id: EntryId, minute: i64) {
    let bin = trash(db);
    relocate(db, id, minute, bin);
}

#[test]
fn an_open_question_ends_in_the_trash_if_nothing_is_lost() {
    for about in EVERY {
        let mut open = StillOpen::about(about);
        throw_away(&mut open.ours, open.id, 10);
        if about == About::NoVersions {
            continue;
        }
        let merged = open.is_settled();
        let bin = trash(&merged);
        assert_eq!(folder_of(&merged, open.id), bin, "{about:?}");
        if about != About::Deleted {
            let mut every = passwords_before(&merged, open.id);
            every.push(value(&merged, open.id, fields::PASSWORD));
            let has = |password: &str| every.iter().any(|it| it == password);
            assert!(has("ours") && has("theirs"), "{about:?}");
        }
    }
    // Whose folder is asked about is moved by it, and that is the answer.
    let (mut open, _) = two_folders(Some(FAR_AHEAD), false);
    throw_away(&mut open.ours, open.id, 10);
    open.known.moved_here(&open.first);
    let merged = open.is_settled();
    assert_eq!(folder_of(&merged, open.id), trash(&merged));
}

/// The vault keeps none, or just one, and that is the other one.
#[test]
fn a_question_stays_open_in_the_trash_if_the_other_version_would_be_gone() {
    for limit in [0, 1] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(limit);
        let (mut ours, mut theirs) = (base.clone(), base);
        set(&mut ours, id, 5, fields::PASSWORD, "ours");
        set(&mut theirs, id, 6, fields::PASSWORD, "theirs");
        let mut open = StillOpen::new(ours, theirs, id);
        throw_away(&mut open.ours, id, 10);
        if limit == 1 {
            let merged = open.is_settled();
            assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
            assert_eq!(passwords_before(&merged, id), ["theirs"]);
            continue;
        }
        open.is_as_before(&format!("{limit}"));
        for (side, password) in [(Side::Local, "ours"), (Side::Remote, "theirs")] {
            let merged = open.answered(side);
            assert_eq!(value(&merged, id, fields::PASSWORD), password);
            assert_eq!(folder_of(&merged, id), trash(&merged));
        }
    }
}

/// The same where nobody was asked before. One Mac enters a new password, the
/// other one throws the entry away.
#[test]
fn in_the_trash_a_password_that_would_be_gone_is_asked_about() {
    for limit in [0, 1, 10] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(limit);
        let (mut ours, mut theirs) = (base.clone(), base);
        set(&mut ours, id, 5, fields::PASSWORD, "ours");
        if limit > 0 {
            // Or its own version from before would be the common one.
            set(&mut theirs, id, 4, fields::PASSWORD, "theirs");
        }
        throw_away(&mut theirs, id, 6);
        let known = Known::new(Some(at(2)), []);
        if limit > 0 {
            assert_eq!(compare(&ours, &theirs, &known).questions(), []);
            let merged = without_a_word(&ours, &theirs, id);
            assert!(passwords_before(&merged, id).contains(&"ours".into()));
            continue;
        }
        let question = asked(&ours, &theirs, &known);
        assert_eq!(whats(&question), [What::Password], "{limit}");
        assert_eq!(question.place, None);
        assert!(!question.other_stays.here, "{limit}");
        let folder = question
            .settled
            .iter()
            .find(|(what, _)| *what == What::Folder);
        let bin = theirs.recycle_bin().expect("a trash").name.clone();
        assert!(folder.is_some_and(|(_, shown)| *shown == Shown::Folder(vec![bin])));
        let merged = answered(&ours, &theirs, &known, Side::Local);
        assert_eq!(value(&merged, id, fields::PASSWORD), "ours");
        assert_eq!(folder_of(&merged, id), trash(&merged));
        assert_eq!(compare(&merged, &theirs, &known).questions(), []);
    }
}

#[test]
fn deleting_for_good_asks_about_the_deletion() {
    for about in EVERY {
        let mut open = StillOpen::about(about);
        delete_for_good(&mut open.ours, open.id, 10);
        if about == About::Deleted {
            // Gone on both sides.
            let report = compare(&open.ours, &open.theirs, &open.known);
            assert_eq!(report.questions(), []);
            continue;
        }
        let question = open.now();
        let deletion = question.deleted.expect("a deletion");
        assert_eq!(deletion.on, Side::Local, "{about:?}");
        // An answer from before was about something else.
        let changed = question.changed_since(&open.first);
        assert_eq!((changed.here, changed.there), (true, false), "{about:?}");
        let merged = open.answered(Side::Remote);
        assert_eq!(value(&merged, open.id, fields::PASSWORD), "theirs");
    }
}

/// Only then an answer is dropped, and the question says which side it was.
#[test]
fn a_change_to_what_is_asked_drops_the_answer() {
    for about in EVERY {
        let changed = |open: &StillOpen| {
            let changed = open.now().changed_since(&open.first);
            (changed.here, changed.there)
        };
        let mut open = StillOpen::about(about);
        set(&mut open.ours, open.id, 10, fields::PASSWORD, "another");
        assert_eq!(changed(&open), (true, false), "{about:?}");
        if about != About::Deleted {
            let mut open = StillOpen::about(about);
            set(&mut open.theirs, open.id, 10, fields::PASSWORD, "another");
            assert_eq!(changed(&open), (false, true), "{about:?}");
        }
    }
    // Something that differs since then, and no time that tells.
    let mut open = StillOpen::about(About::OneTime);
    for (db, value) in [(&mut open.ours, "ours"), (&mut open.theirs, "theirs")] {
        set(db, open.id, 10, fields::NOTES, value);
    }
    let question = open.now();
    assert_eq!(
        whats(&question),
        [What::Password, What::Website, What::Notes]
    );
    let changed = question.changed_since(&open.first);
    assert_eq!((changed.here, changed.there), (true, true));
}

/// A folder has no earlier versions, so its name, its icon and the rest are
/// one answer. Where it is is another matter.
#[test]
fn a_folder_that_is_moved_or_renamed_meanwhile() {
    for there in [Some(5), Some(FAR_AHEAD), None] {
        let (mut base, _) = vault();
        let id = folder(&base, "Work");
        let (home, bank) = (add_folder(&mut base, "Home"), add_folder(&mut base, "Bank"));
        let to = add_folder(&mut base, "Later");
        let (mut ours, mut theirs) = (base.clone(), base);
        for (db, above, moved) in [(&mut ours, home, Some(5)), (&mut theirs, bank, there)] {
            let mut folder = db.group_mut(id).expect("it");
            folder.move_to(above).expect("a folder");
            folder.times.location_changed = moved.map(at);
        }
        let mut known = Known::default();
        let first = asked(&ours, &theirs, &known);
        assert_eq!(whats(&first), [What::Folder]);
        known.keep(&compare(&ours, &theirs, &known));

        let mut work = ours.group_mut(id).expect("it");
        work.name = "Office".into();
        work.times.last_modification = Some(at(9));
        let now = asked(&ours, &theirs, &known);
        assert_eq!(whats(&now), [What::Folder], "{there:?}");
        assert_eq!(now.changed_since(&first), Both::default(), "{there:?}");

        let mut work = ours.group_mut(id).expect("it");
        work.move_to(to).expect("a folder");
        work.times.location_changed = Some(at(10));
        known.moved_here(&first);
        let report = compare(&ours, &theirs, &known);
        assert_eq!(report.questions(), [], "{there:?}");
        let merged = apply(&ours, &theirs, &Answers::default(), &report).expect("the merge");
        for db in [&merged, &apply_diff(&theirs, &merged)] {
            let work = db.group(id).expect("it");
            assert_eq!(work.name, "Office", "{there:?}");
            assert_eq!(work.parent().expect("one").id(), to, "{there:?}");
        }
    }
}

fn apply_diff(ours: &Database, theirs: &Database) -> Database {
    let report = diff(ours, theirs);
    assert_eq!(report.questions(), []);
    apply(ours, theirs, &Answers::default(), &report).expect("the merge")
}

/// What a time has settled is not asked about, because something else is.
#[test]
fn a_note_that_time_has_settled_is_not_asked_about_with_the_password() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    for (db, minute, value) in [(&mut ours, 5, "ours"), (&mut theirs, 6, "theirs")] {
        change(db, id, minute, |entry| {
            entry.set_protected(fields::PASSWORD, value);
            entry.set_unprotected(fields::NOTES, value);
        });
    }
    let open = StillOpen::new(ours, theirs, id);
    assert_eq!(whats(&open.first), [What::Password]);
    open.is_as_before("with a note");
}

/// Of a question nobody has answered only the id is written down. An icon is
/// not worth a question then either.
#[test]
fn an_icon_is_not_asked_about_after_a_start_of_the_app() {
    let (base, id) = vault();
    let (mut ours, mut theirs) = (base.clone(), base);
    for (db, minute, value, icon) in [(&mut ours, 5, "ours", 3), (&mut theirs, 6, "theirs", 4)] {
        set(db, id, minute, fields::URL, value);
        db.entry_mut(id).expect("it").set_icon_builtin(icon);
    }
    let known = Known::new(None, [(Thing::Entry(id.uuid()), CONTENT)]);
    let question = asked(&ours, &theirs, &known);
    assert_eq!(whats(&question), [What::Website]);
}
