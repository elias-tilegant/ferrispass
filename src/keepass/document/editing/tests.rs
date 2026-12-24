use keepass::Database;
use keepass::db::{Entry, Times, fields};
use zeroize::Zeroizing;

use super::*;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::document::files::tests::one_file_under;
use crate::keepass::document::{DecodedDatabase, EntryField, EntryFile, FAVORITE_TAG};
use crate::keepass::merge::{self, Resolutions};
use crate::keepass::{BroughtBack, KeePassRepository};

fn named(title: &str, password: &str) -> EntryDraft {
    EntryDraft {
        title: title.into(),
        password: Zeroizing::new(password.into()),
        ..EntryDraft::default()
    }
}

struct Bench {
    doc: VaultDocument,
    folder: String,
    entry: String,
    /// Where its file is, once it has one.
    disk: tempfile::TempDir,
}

/// A vault that is in its file, with one entry in a folder.
fn bench() -> Bench {
    let mut doc = VaultDocument::new(
        Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = doc.database.root().id().to_string();
    let folder = doc.create_group(&root, "Work").expect("a folder");
    let entry = doc
        .create_entry(&folder, &named("Mail", "in the file"))
        .expect("an entry");
    doc.note_in_file(doc.generation());
    let disk = tempfile::tempdir().expect("a folder");
    Bench {
        doc,
        folder,
        entry,
        disk,
    }
}

impl Bench {
    fn save(&mut self, editing: &mut Editing, password: &str) -> EditOutcome {
        let folder = self.folder.clone();
        self.doc
            .save_editing(editing, &named("Mail", password), &folder, None, false)
            .expect("it is saved")
    }

    fn entry(&self) -> Entry {
        let id = self.doc.entry_id(&self.entry).expect("the entry");
        let entry = self.doc.database.entry(id).expect("the entry");
        Entry::clone(&entry)
    }

    /// The password and those of the earlier versions.
    fn passwords(&self) -> (String, Vec<String>) {
        let entry = self.entry();
        let password = |entry: &Entry| entry.get_password().unwrap_or_default().to_string();
        let earlier = random::versions(&entry.history).map(password);
        (password(&entry), earlier.collect())
    }

    fn star(&mut self) {
        self.doc.toggle_starred(&self.entry).expect("the entry");
    }

    /// The newest version with this password comes back.
    fn brings_back(&mut self, password: &str) {
        let versions = self.passwords().1;
        let number = versions.iter().position(|it| it == password);
        self.brings_back_number(number.expect("the version"));
    }

    fn brings_back_number(&mut self, number: usize) {
        let seen = self.doc.versions(&self.entry, 0).expect("the entry").seen;
        let came = self.doc.bring_back(&self.entry, number, seen, false);
        assert_eq!(came.expect("the entry"), BroughtBack::Done);
    }

    /// The picture of the entry and those of its versions.
    fn pictures(&self) -> Vec<Option<u8>> {
        let looks = random::looks(&self.doc, &self.entry).into_iter();
        looks.map(|look| look.picture().map(|it| it[0])).collect()
    }
}

#[test]
fn the_file_gets_one_earlier_version_however_many_tries_it_takes() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    for password in ["first try", "second try", "third try"] {
        assert!(matches!(
            bench.save(&mut editing, password),
            EditOutcome::Done(_)
        ));
        assert_eq!(
            bench.passwords(),
            (password.into(), vec!["in the file".into()]),
            "an earlier version nobody ever had"
        );
        let in_file = editing.in_file().expect("it is in the file").fields();
        assert_eq!(in_file.password.as_str(), "in the file");
        assert!(editing.is_unsaved());
    }

    // The last one got there. What comes now is another edit.
    bench.doc.note_in_file(bench.doc.generation());
    bench.save(&mut editing, "later");
    let (now, earlier) = bench.passwords();
    assert_eq!(now, "later");
    assert_eq!(earlier, ["third try", "in the file"]);
    let in_file = editing.in_file().expect("it is in the file").fields();
    assert_eq!(in_file.password.as_str(), "third try");
}

#[test]
fn giving_up_leaves_the_entry_as_the_file_has_it() {
    let mut bench = bench();
    let before = bench.entry();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let root = bench.doc.database.root().id().to_string();
    let mine = named("Mail", "never saved");
    let moved = bench
        .doc
        .save_editing(&mut editing, &mine, &root, None, false);
    assert!(matches!(moved, Ok(EditOutcome::Done(done)) if done.moved_to.is_some()));
    assert!(!bench.doc.is_in_file());

    bench.doc.discard_editing(&mut editing).expect("it works");
    assert!(bench.entry() == before, "not even its times have changed");
    let opened = editing.in_vault().expect("the entry");
    assert_eq!(opened.group_id(), bench.folder);
    assert_eq!(opened.fields().password.as_str(), "in the file");
    assert!(!editing.is_unsaved());
    assert!(bench.doc.is_in_file(), "nothing is left to be saved");
    let shown = bench.doc.snapshot().find_entry_group_id(&bench.entry);
    assert_eq!(shown.as_deref(), Some(bench.folder.as_str()));
}

/// Typed back to what the file has and saved: that is the same as giving up.
#[test]
fn a_try_that_is_typed_back_leaves_nothing_to_save() {
    let mut bench = bench();
    let before = bench.entry();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "never saved");
    let outcome = bench.save(&mut editing, "in the file");
    assert!(matches!(outcome, EditOutcome::Done(done) if !done.wrote()));
    assert!(bench.entry() == before);
    bench.doc.discard_editing(&mut editing).expect("it works");
    assert!(editing.in_vault().is_some(), "there was nothing to give up");
    assert!(bench.doc.is_in_file());
    assert!(!editing.is_unsaved());
}

/// Something else that waits for the file goes on waiting, whether it came
/// before the edit or after it.
#[test]
fn giving_up_gives_up_nothing_else() {
    for star_first in [true, false] {
        let mut bench = bench();
        let other = bench
            .doc
            .create_entry(&bench.folder, &named("Other", ""))
            .expect("an entry");
        bench.doc.note_in_file(bench.doc.generation());
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        if star_first {
            bench.doc.toggle_starred(&other).expect("the entry");
        }
        bench.save(&mut editing, "never saved");
        if !star_first {
            bench.doc.toggle_starred(&other).expect("the entry");
        }
        bench.doc.discard_editing(&mut editing).expect("it works");
        assert_eq!(bench.passwords(), ("in the file".into(), vec![]));
        assert!(!bench.doc.is_in_file(), "the star is not saved");
    }
}

/// An entry that was changed by something else after the save is not put back
/// as a whole: that change would go with it.
#[test]
fn a_change_from_elsewhere_survives_the_next_try_and_giving_up() {
    for give_up in [true, false] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "first try");
        bench.star();
        let tags = |bench: &Bench| bench.entry().tags.clone();
        let starred = tags(&bench);
        assert_eq!(starred.len(), 1);
        if give_up {
            bench.doc.discard_editing(&mut editing).expect("it works");
            assert_eq!(bench.passwords().0, "in the file");
        } else {
            let mut mine = named("Mail", "second try");
            mine.tags.clone_from(&starred);
            let folder = bench.folder.clone();
            let saved = bench
                .doc
                .save_editing(&mut editing, &mine, &folder, None, false);
            assert!(matches!(saved, Ok(EditOutcome::Done(_))));
            assert_eq!(bench.passwords().0, "second try");
            bench.doc.discard_editing(&mut editing).expect("it works");
            assert_eq!(bench.passwords().0, "in the file");
        }
        assert_eq!(tags(&bench), starred, "the star is gone");
        let in_file = editing.in_file().expect("the entry").fields();
        assert_eq!(
            in_file.tags, starred,
            "the star is no change of this editor"
        );
    }
}

/// The save of a merge can fail too, and the open vault takes it all the same.
/// The versions it brought from elsewhere stay, and the try that failed is
/// still none.
#[test]
fn a_merge_that_is_not_saved_keeps_its_versions() {
    for give_up in [true, false] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "first try");
        let mut merged = bench.doc.database.clone();
        let entry = bench.doc.entry_id(&bench.entry).expect("the entry");
        let mut entry = merged.entry_mut(entry).expect("the entry");
        let mut elsewhere = Entry::clone(&entry);
        elsewhere.set_protected(fields::PASSWORD, "elsewhere");
        random::add_version(&mut entry.history, elsewhere);
        entry.set_unprotected(fields::USERNAME, "alice");
        let merged = DecodedDatabase::new(merged, bench.doc.known_icons());
        bench.doc.replace_database(merged);
        bench.star();

        let expected = if give_up {
            bench.give_up(&mut editing);
            "in the file"
        } else {
            bench.save(&mut editing, "second try");
            "second try"
        };
        let (password, mut earlier) = bench.passwords();
        earlier.sort();
        earlier.dedup();
        assert_eq!(password, expected);
        assert_eq!(earlier, ["elsewhere", "in the file"]);
        assert_eq!(bench.entry().get(fields::USERNAME), Some("alice"));
    }
}

/// The vault keeps ten versions, so a try pushes the oldest one out. With the
/// try it comes back, and so does the icon only that one has.
#[test]
fn giving_up_brings_the_oldest_version_back() {
    let mut bench = bench();
    let icons = |bench: &Bench| {
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let entry = bench.doc.database.entry(id).expect("the entry");
        let versions = (0..bench.versions()).filter_map(|at| entry.historical(at));
        versions
            .map(|version| Some(version.custom_icon()?.data.clone()))
            .collect::<Vec<_>>()
    };
    for icon in 0..11 {
        let set = bench.doc.set_entry_custom_icon(&bench.entry, vec![icon]);
        set.expect("the entry");
    }
    bench.doc.note_in_file(bench.doc.generation());
    let before = (bench.entry(), icons(&bench));
    assert_eq!(before.1.len(), 10);
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    for password in ["first try", "second try"] {
        bench.save(&mut editing, password);
        assert_eq!(bench.versions(), 10);
    }
    let kept = |doc: &VaultDocument| doc.database.iter_all_custom_icons().count();
    assert_eq!(kept(&bench.doc), 11);
    let path = bench.disk.path().join("work.kdbx");
    let saved = bench.doc.save_payload().save_to(&path);
    saved.expect("it is saved");
    let file = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
    assert_eq!(kept(&file), 10, "the file does not need it");

    bench.give_up(&mut editing);
    assert!((bench.entry(), icons(&bench)) == before);
    bench.star();
    assert_eq!(kept(&bench.doc), 10, "nobody needs it any more");
}

/// An earlier version comes back while an edit waits for its file. Without the
/// edit the entry has all of that one too, also what the edit had made like it
/// already. And in a full list that version makes room, not the oldest one.
#[test]
fn a_version_comes_back_whole_without_the_edit() {
    let mut bench = bench();
    bench.doc.database.meta.history_max_items = Some(2);
    for (password, tags) in [("second", vec![]), ("third", vec!["bills".to_string()])] {
        bench.elsewhere(|fields| {
            fields.password = Zeroizing::new(password.into());
            fields.tags = tags;
        });
    }
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let (mut mine, folder) = (named("Mail", "third"), bench.folder.clone());
    mine.notes = "typed".into();
    bench.try_to_save(&mut editing, &mine, &folder);
    bench.brings_back("second");

    bench.give_up(&mut editing);
    let earlier = ["third", "in the file"].map(str::to_string).to_vec();
    assert!(bench.passwords() == ("second".to_string(), earlier));
    let fields = bench.doc.fields_of(&bench.entry).expect("the entry");
    assert!(fields.tags.is_empty() && fields.notes.is_empty());
}

/// A sync has put another password over one that no file has yet, and somebody
/// brings that one back. It still waits for the file.
#[test]
fn a_try_that_comes_back_still_waits_for_its_file() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    bench.elsewhere(|fields| fields.password = Zeroizing::new("theirs".into()));
    bench.brings_back("mine");
    bench.doc.settle_editing(&mut editing);
    let in_file = editing.in_file().expect("the entry").fields();
    assert!(*in_file.password != *"mine", "no file has it");
    assert!(!bench.doc.unsaved[&bench.entry].is_gone());

    bench.give_up(&mut editing);
    assert!(bench.passwords().0 == "theirs");
}

/// No editor changes the picture. So it comes back without the edit as well, as
/// one change with a version, whether a file has the version or not.
#[test]
fn a_picture_comes_back_without_the_edit_too() {
    for is_a_try in [false, true] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        if is_a_try {
            bench.save(&mut editing, "mine");
        }
        for picture in [1, 2] {
            let set = bench.doc.set_entry_custom_icon(&bench.entry, vec![picture]);
            set.expect("the entry");
        }
        if !is_a_try {
            bench.doc.note_in_file(bench.doc.generation());
            bench.doc.settle_editing(&mut editing);
            bench.save(&mut editing, "mine");
        }
        assert_eq!(bench.pictures()[0], Some(2));
        bench.brings_back_number(if is_a_try { 0 } else { 1 });
        assert_eq!(bench.pictures()[0], Some(1));

        bench.give_up(&mut editing);
        assert_eq!(bench.pictures(), [Some(1), Some(2), Some(1), None]);
        assert!(bench.passwords().0 == "in the file");
        bench.no_two_states_have_one_time();
    }
}

/// Its editor was closed, and the save goes on failing. Whoever opens the
/// entry again finds the same edit.
#[test]
fn an_unsaved_edit_outlives_its_editor() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "first try");
    drop(editing);
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    assert!(editing.is_unsaved());
    let in_file = editing.in_file().expect("the entry").fields();
    assert_eq!(in_file.password.as_str(), "in the file");
    bench.save(&mut editing, "second try");
    assert_eq!(
        bench.passwords(),
        ("second try".into(), vec!["in the file".into()])
    );
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.give_up(&mut editing);
    assert_eq!(bench.passwords(), ("in the file".into(), vec![]));
    assert!(bench.doc.is_in_file());
}

#[test]
fn a_new_entry_has_no_earlier_version_and_leaves_nothing_behind() {
    let mut bench = bench();
    let entries = bench.doc.snapshot().entries_recursive().len();
    let mut editing = Editing::default();
    let EditOutcome::Done(done) = bench.save(&mut editing, "first try") else {
        panic!("it is saved");
    };
    let id = done.new_entry.expect("a new entry");
    assert_eq!(done.moved_to.as_deref(), Some(bench.folder.as_str()));
    let again = bench.save(&mut editing, "second try");
    assert!(matches!(again, EditOutcome::Done(done) if done.new_entry.is_none()));
    assert!(editing.in_file().is_none(), "the file does not know it");
    bench.entry.clone_from(&id);
    assert_eq!(bench.passwords(), ("second try".into(), vec![]));

    bench.doc.discard_editing(&mut editing).expect("it works");
    assert!(bench.doc.open_entry(&id).is_none());
    assert_eq!(bench.doc.snapshot().entries_recursive().len(), entries);
    assert!(bench.doc.database.deleted_objects.is_empty());
    assert!(bench.doc.is_in_file());
    assert!(editing.in_vault().is_none());

    // Once it is in the file it is an entry like any other.
    bench.save(&mut editing, "third try");
    bench.doc.note_in_file(bench.doc.generation());
    bench.doc.settle_editing(&mut editing);
    let in_file = editing.in_file().expect("it is in the file");
    bench.entry = in_file.entry_id().to_string();
    bench.save(&mut editing, "later");
    assert_eq!(
        bench.passwords(),
        ("later".into(), vec!["third try".into()])
    );
}

/// A new entry something else has changed since goes to the Trash, where that
/// change can still be found.
#[test]
fn a_new_entry_changed_elsewhere_is_given_up_into_the_trash() {
    let mut bench = bench();
    let mut editing = Editing::default();
    bench.save(&mut editing, "first try");
    bench.entry = editing.in_vault().expect("saved").entry_id().to_string();
    bench.star();
    bench.doc.discard_editing(&mut editing).expect("it works");
    let entry = bench.doc.open_entry(&bench.entry).expect("in the Trash");
    let group = entry.group_id().to_string();
    let trash = bench.doc.database.recycle_bin().expect("the Trash").id();
    assert_eq!(group, trash.to_string());
}

/// As long as a save asks something or cannot be made, the vault keeps the one
/// before it.
#[test]
fn a_try_that_is_not_made_leaves_the_last_one_in_place() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "first try");
    let kept = bench.entry();
    let mut twice = named("Mail", "second try");
    twice.custom_fields = vec![
        crate::domain::CustomField {
            key: "Note".into(),
            value: String::new(),
            protected: false,
        };
        2
    ];
    let folder = bench.folder.clone();
    let refused = bench
        .doc
        .save_editing(&mut editing, &twice, &folder, None, false);
    assert!(matches!(refused, Err(MutationError::FieldNameTwice)));
    assert!(bench.entry() == kept);
    assert!(editing.is_unsaved());
    let shown = bench.doc.snapshot().find_entry(&bench.entry);
    assert!(shown.is_some());

    bench.save(&mut editing, "third try");
    assert_eq!(
        bench.passwords(),
        ("third try".into(), vec!["in the file".into()])
    );
}

/// Changed in the vault while the editor was open, and then saved without
/// success: the file has the other change already, so it is none of this
/// editor's.
#[test]
fn what_was_changed_elsewhere_counts_as_in_the_file() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let id = bench.entry.clone();
    bench
        .doc
        .change_entry(&id, |entry| {
            entry.username = "alice".into();
            entry.password = Zeroizing::new("theirs".into());
        })
        .expect("the entry");
    bench.doc.note_in_file(bench.doc.generation());

    let EditOutcome::Ask(questions) = bench.save(&mut editing, "mine") else {
        panic!("both changed the password");
    };
    editing.answered(&questions[0], false);
    let in_file = editing.in_file().expect("the entry").fields();
    assert_eq!(in_file.password.as_str(), "theirs");
    assert!(matches!(
        bench.save(&mut editing, "mine"),
        EditOutcome::Done(_)
    ));
    let in_file = editing.in_file().expect("the entry").fields();
    assert_eq!(in_file.username, "alice");
    let in_vault = editing.in_vault().expect("the entry").fields();
    assert_eq!(in_vault.username, "alice", "the form shows it from now on");

    bench.doc.discard_editing(&mut editing).expect("it works");
    let entry = bench.entry();
    assert_eq!(entry.get(fields::USERNAME), Some("alice"));
    assert_eq!(entry.get_password(), Some("theirs"));
}

/// The file has the other value with everything about it, also when mine is
/// kept.
#[test]
fn an_answer_settles_what_is_in_the_file() {
    let mut bench = bench();
    let id = bench.entry.clone();
    let portal = |value: &str, protected| crate::domain::CustomField {
        key: "Portal".into(),
        value: value.into(),
        protected,
    };
    let change = |bench: &mut Bench, value: &str, protected| {
        let changed = bench.doc.change_entry(&id, |entry| {
            entry.custom_fields = vec![portal(value, protected)];
        });
        changed.expect("the entry");
    };
    change(&mut bench, "north", false);
    let mut editing = bench.doc.edit_entry(&id).expect("the entry");
    change(&mut bench, "theirs", true);
    let mut mine = named("Mail", "in the file");
    mine.custom_fields = vec![portal("mine", false)];
    let folder = bench.folder.clone();
    let asked = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, false);
    let Ok(EditOutcome::Ask(questions)) = asked else {
        panic!("both changed it");
    };
    editing.answered(&questions[0], false);
    let in_file = editing.in_file().expect("the entry").fields();
    assert_eq!(in_file.custom_fields, [portal("theirs", true)]);
}

/// Brought back from the Trash without reaching the file: it stays wanted on
/// the next try, and giving up leaves it where it was.
#[test]
fn an_entry_brought_back_stays_so_until_it_is_given_up() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.doc.delete_entry(&bench.entry).expect("it works");
    bench.doc.note_in_file(bench.doc.generation());
    let EditOutcome::Deleted(deleted) = bench.save(&mut editing, "mine") else {
        panic!("it is in the Trash");
    };
    let folder = bench.folder.clone();
    let mine = named("Mail", "mine");
    let saved = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, Some(deleted), false);
    assert!(matches!(saved, Ok(EditOutcome::Done(done)) if done.brought_back));
    let again = bench.save(&mut editing, "mine too");
    assert!(matches!(again, EditOutcome::Done(_)));
    let group = |bench: &Bench| {
        let entry = bench.doc.open_entry(&bench.entry).expect("the entry");
        entry.group_id().to_string()
    };
    assert_eq!(group(&bench), folder);
    bench.doc.discard_editing(&mut editing).expect("it works");
    let trash = bench.doc.database.recycle_bin().expect("the Trash").id();
    assert_eq!(group(&bench), trash.to_string());
}

#[test]
fn an_editing_prints_no_value() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "never saved");
    let printed = format!("{editing:?} {:?}", EntryField::Extra("Portal".into()));
    let secrets = ["never saved", "in the file", "Mail", "Portal"];
    for (number, secret) in secrets.into_iter().enumerate() {
        assert!(!printed.contains(secret), "number {number}");
    }
}

/// The vault can have one file under a hundred thousand names, and an entry
/// with an unsaved edit is put together again with every change of it. Ten
/// times the names take ten times as long and not a hundred times.
#[test]
fn an_edit_looks_for_no_file_in_the_whole_list() {
    let time_for = |names: usize| {
        let (mut doc, entry) = one_file_under(names, 10);
        let id = doc.entry_id(&entry).expect("the entry");
        let files = doc.held_files(id);
        let rounds = (0..5).map(|_| {
            let start = std::time::Instant::now();
            doc.put_files(id, &files);
            let writes = unsaved::take_out_of_files(&files, &files, &files);
            assert!(writes.is_empty());
            start.elapsed()
        });
        rounds.min().expect("five rounds")
    };
    let (many, more) = (time_for(1_000), time_for(10_000));
    assert!(more < 40 * many, "{more:?} after {many:?}");
}

fn file(name: &str, contents: &str) -> EntryFile {
    let contents = Zeroizing::new(contents.as_bytes().to_vec());
    EntryFile::new(name, contents).expect("it is small")
}

fn names(files: &[EntryFile]) -> Vec<&str> {
    files.iter().map(EntryFile::name).collect()
}

impl Bench {
    /// Saves the fields the editor holds, with these files.
    fn save_files(&mut self, editing: &mut Editing, files: &[EntryFile]) {
        let folder = self.folder.clone();
        let mut mine = editing.in_vault().expect("opened").fields().clone();
        mine.files = files.to_vec();
        let saved = self.doc.save_editing(editing, &mine, &folder, None, false);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    }

    /// The file has everything from here on.
    fn settle(&mut self, editing: &mut Editing) {
        self.doc.note_in_file(self.doc.generation());
        self.doc.settle_editing(editing);
    }

    fn files(&self) -> Vec<EntryFile> {
        let opened = self.doc.open_entry(&self.entry).expect("the entry");
        opened.fields().files.clone()
    }

    /// Opens a vault in which the version at `which` is at `place` once more,
    /// counted from the oldest one. There can be more than it keeps.
    fn has_twice(&mut self, which: usize, place: usize) {
        let mut database = Database::clone(&self.doc.database);
        let id = self.doc.entry_id(&self.entry).expect("the entry");
        let mut entry = database.entry_mut(id).expect("the entry");
        let mut all: Vec<Entry> = random::versions(&entry.history).rev().cloned().collect();
        all.insert(place, all[which].clone());
        entry.history = Some(history::history_of(all));
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        self.doc = VaultDocument::new(database, snapshot, "pw".into(), None);
    }

    fn versions(&self) -> usize {
        self.entry()
            .history
            .map_or(0, |history| history.get_entries().len())
    }

    /// The vault as it comes out of its file.
    fn through_the_file(&mut self) {
        let path = self.disk.path().join("work.kdbx");
        let saved = self.doc.save_payload().save_to(&path);
        saved.expect("it is saved");
        self.doc = KeePassRepository::open_with_password(path, "pw").expect("it opens");
    }
}

#[test]
fn files_go_into_the_vault_with_the_rest_of_the_edit() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let folder = bench.folder.clone();
    let mine = EntryDraft {
        files: vec![file("Contract.pdf", "one"), file("key.pem", "two")],
        ..named("Mail", "new")
    };
    let saved = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(done)) if done.wrote()));
    bench.through_the_file();
    assert_eq!(bench.files(), mine.files);
    assert_eq!(bench.versions(), 1, "one step for both");

    // An editor that shows no files leaves them alone.
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let before = bench.versions();
    bench
        .doc
        .change_entry(&bench.entry, |fields| fields.notes = "x".into())
        .expect("changed");
    assert_eq!(bench.files(), mine.files);
    assert_eq!(bench.versions(), before + 1);
    let saved = bench.doc.save_edit(&opened, opened.fields(), None, None);
    assert!(matches!(saved, Ok(EditOutcome::Done(done)) if !done.wrote()));
    let mut held = bench.doc.database.iter_all_attachments();
    assert!(held.all(|contents| contents.data.is_protected()));
}

#[test]
fn a_removed_file_stays_in_the_earlier_version() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let (contract, key) = (file("Contract.pdf", "one"), file("key.pem", "two"));
    bench.save_files(&mut editing, &[contract.clone(), key.clone()]);
    bench.through_the_file();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save_files(&mut editing, std::slice::from_ref(&key));
    bench.through_the_file();
    assert_eq!(bench.files(), [key]);
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let entry = bench.doc.database.entry(id).expect("the entry");
    let held: Vec<_> = (0..bench.versions())
        .filter_map(|at| {
            let version = entry.historical(at)?;
            let kept = version.attachment_by_name("Contract.pdf")?;
            Some(kept.data.get().clone())
        })
        .collect();
    assert_eq!(held, [b"one"]);
}

/// The next try takes the place of the one that failed, with its files.
#[test]
fn a_file_waits_for_the_try_that_works() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let (contract, key) = (file("Contract.pdf", "one"), file("key.pem", "two"));
    bench.save_files(&mut editing, std::slice::from_ref(&contract));
    assert!(editing.in_file().expect("opened").fields().files.is_empty());
    let both = [contract.clone(), key.clone()];
    bench.save_files(&mut editing, &both);
    assert_eq!(bench.versions(), 1);
    assert_eq!(bench.files(), both);
    bench.settle(&mut editing);
    assert_eq!(editing.in_file().expect("saved").fields().files, both);

    bench.save_files(&mut editing, std::slice::from_ref(&key));
    assert_eq!(names(&bench.files()), ["key.pem"]);
    bench.doc.discard_editing(&mut editing).expect("given up");
    assert_eq!(bench.files(), both, "the file still has both");
    bench.through_the_file();
    assert_eq!(bench.files(), both);
}

/// Contents go with the last entry that has them. So when another entry is
/// removed for good, alone or with its folder, an earlier state of this one may
/// refer to nothing, and is not put back.
#[test]
fn a_file_comes_back_although_another_entry_went() {
    for goes in ["given up", "for good", "with its folder"] {
        let mut bench = bench();
        // The earlier version would keep the contents.
        bench.doc.database.meta.history_max_items = Some(0);
        bench.doc.refresh_snapshot();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let contract = [file("Contract.pdf", "one")];
        bench.save_files(&mut editing, &contract);
        let folder = bench.folder.clone();
        let mut other = named("Other", "x");
        other.files = vec![file("Plan.pdf", "three")];
        if goes == "given up" {
            let mut new = Editing::default();
            bench.settle(&mut editing);
            bench.save_files(&mut editing, &[]);
            let saved = bench
                .doc
                .save_editing(&mut new, &other, &folder, None, false);
            assert!(matches!(saved, Ok(EditOutcome::Done(_))));
            bench.doc.discard_editing(&mut new).expect("given up");
        } else {
            let plans = bench.doc.create_group(&folder, "Plans").expect("a folder");
            let other = bench.doc.create_entry(&plans, &other).expect("an entry");
            bench.settle(&mut editing);
            bench.save_files(&mut editing, &[]);
            if goes == "for good" {
                bench.doc.delete_entry_permanent(&other).expect("removed");
            } else {
                bench.doc.delete_group(&plans).expect("in the trash");
                bench.doc.delete_group_permanent(&plans).expect("removed");
            }
        }
        bench.doc.discard_editing(&mut editing).expect("given up");
        assert_eq!(bench.files(), contract, "{goes}");
    }
}

/// An earlier version can be out of the vault and only in the entry without
/// its edit. Its files go with the next entry that is removed for good, and it
/// does not come back without them.
#[test]
fn no_version_comes_back_without_its_files() {
    for with_its_folder in [false, true] {
        let mut bench = bench();
        bench.doc.database.meta.history_max_items = Some(1);
        bench.doc.refresh_snapshot();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        for files in [&[file("Contract.pdf", "one")][..], &[]] {
            bench.save_files(&mut editing, files);
            bench.settle(&mut editing);
        }
        let before = random::looks(&bench.doc, &bench.entry);
        assert_eq!(before.len(), 2, "one version, with the contract");
        let folder = bench.folder.clone();
        let plans = bench.doc.create_group(&folder, "Plans").expect("a folder");
        let mut other = named("Other", "x");
        other.files = vec![file("Plan.pdf", "three")];
        let other = bench.doc.create_entry(&plans, &other).expect("an entry");
        bench.settle(&mut editing);

        bench.save(&mut editing, "not in the file");
        if with_its_folder {
            bench.doc.delete_group(&plans).expect("in the trash");
            bench.doc.delete_group_permanent(&plans).expect("removed");
        } else {
            bench.doc.delete_entry_permanent(&other).expect("removed");
        }
        bench.doc.discard_editing(&mut editing).expect("given up");
        let after = random::looks(&bench.doc, &bench.entry);
        assert!(
            random::are_among(&after, &before),
            "folder: {with_its_folder}"
        );
        bench.through_the_file();
        assert_eq!(bench.passwords().0, "in the file");
    }
}

/// What was changed elsewhere stays, and counts as in the file.
#[test]
fn files_from_elsewhere_stay_next_to_those_from_here() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let (contract, key) = (file("Contract.pdf", "one"), file("key.pem", "two"));
    bench
        .doc
        .change_entry(&bench.entry, |fields| fields.files.push(key.clone()))
        .expect("changed elsewhere");
    bench.save_files(&mut editing, std::slice::from_ref(&contract));
    assert_eq!(bench.files(), [contract, key]);
    let in_file = editing.in_file().expect("opened").fields();
    assert_eq!(names(&in_file.files), ["key.pem"]);
}

#[test]
fn an_entry_deleted_for_good_comes_back_with_its_files() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let contract = [file("Contract.pdf", "one")];
    bench.save_files(&mut editing, &contract);
    bench.doc.note_in_file(bench.doc.generation());
    let id = bench.entry.clone();
    bench.doc.delete_entry_permanent(&id).expect("removed");
    let folder = bench.folder.clone();
    let mine = editing.in_vault().expect("opened").fields().clone();
    let answer = Some(Deleted::ForGood);
    let saved = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, answer, false);
    let Ok(EditOutcome::Done(done)) = saved else {
        panic!("it comes back");
    };
    bench.entry = done.new_entry.expect("a new entry");
    assert_eq!(bench.files(), contract);
}

impl Bench {
    fn group_of_entry(&self) -> String {
        let entry = self.doc.open_entry(&self.entry).expect("the entry");
        entry.group_id().to_string()
    }

    fn give_up(&mut self, editing: &mut Editing) {
        let given_up = self.doc.discard_editing(editing).expect("it works");
        assert_eq!(given_up, GivenUp::All);
    }

    fn folder_called(&mut self, name: &str) -> String {
        let root = self.doc.database.root().id().to_string();
        self.doc.create_group(&root, name).expect("a folder")
    }

    /// Saves `mine` into `folder`, and the file does not get it.
    fn try_to_save(&mut self, editing: &mut Editing, mine: &EntryDraft, folder: &str) {
        let saved = self.doc.save_editing(editing, mine, folder, None, false);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))), "{saved:?}");
    }
}

/// The folder an entry was in can be gone by the time its save is given up.
/// The entry then stays where the editor put it, and nobody says that the file
/// has it there.
#[test]
fn an_entry_whose_folder_is_gone_stays_where_it_is() {
    for in_trash in [true, false] {
        let mut bench = bench();
        let north = bench.folder_called("North");
        bench.doc.note_in_file(bench.doc.generation());
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let mine = named("Mail", "never saved");
        bench.try_to_save(&mut editing, &mine, &north);
        if in_trash {
            bench.doc.delete_group(&bench.folder).expect("it works");
        } else {
            let old = crate::keepass::document::find_group_id(&bench.doc.database, &bench.folder);
            let old = bench.doc.database.group_mut(old.expect("the folder"));
            old.expect("the folder").remove();
            bench.doc.refresh_snapshot();
        }
        let entries = bench.doc.snapshot().entries_recursive().len();

        // The next try finds the entry where it is.
        bench.try_to_save(&mut editing, &named("Mail", "second try"), &north);
        assert!(editing.is_unsaved(), "the file has it somewhere else");
        assert_eq!(bench.group_of_entry(), north);

        let given_up = bench.doc.discard_editing(&mut editing);
        assert!(matches!(given_up, Ok(GivenUp::ButTheFolder)));
        assert_eq!(bench.group_of_entry(), north, "in the Trash: {in_trash}");
        // The version before the move, as after every move.
        let password = "in the file".to_string();
        assert_eq!(bench.passwords(), (password.clone(), vec![password]));
        bench.no_two_states_have_one_time();
        assert!(editing.is_unsaved(), "the file has it somewhere else");
        assert!(!bench.doc.is_in_file());

        bench.try_to_save(&mut editing, &named("Mail", "third try"), &north);
        let now = bench.doc.snapshot().entries_recursive().len();
        assert_eq!(now, entries, "the entry is there twice");
    }
}

/// Giving up has no question to ask: an entry that went into the Trash
/// meanwhile stays there, and it is the one the file has.
#[test]
fn giving_up_works_in_the_trash_too() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "never saved");
    bench.doc.delete_entry(&bench.entry).expect("it works");
    bench.give_up(&mut editing);
    assert_eq!(bench.passwords().0, "in the file");
    let earlier = bench.passwords().1;
    assert!(!earlier.contains(&"never saved".to_string()));
    let trash = bench.doc.database.recycle_bin().expect("the Trash").id();
    assert_eq!(bench.group_of_entry(), trash.to_string());
    let in_file = editing.in_file().expect("the entry").fields();
    assert_eq!(in_file.password.as_str(), "in the file");
}

/// The edit has removed a file, and another one has come under that name. Only a
/// merge can bring one, and there it has replaced the first. So there is one
/// file without the edit too, and the first one is in the version before.
#[test]
fn giving_up_brings_no_file_back_that_was_replaced_elsewhere() {
    let mut bench = bench();
    let (old, theirs) = (file("cert.pem", "old"), file("cert.pem", "theirs"));
    bench.elsewhere(|it| it.files = vec![old.clone()]);
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save_files(&mut editing, &[]);
    bench.elsewhere(|it| it.files = vec![theirs.clone()]);
    bench.give_up(&mut editing);
    assert_eq!(bench.files(), [theirs]);
    let looks = random::looks(&bench.doc, &bench.entry);
    assert!(looks[1].has_file("cert.pem", b"old"));
}

/// Text and protection of a field are two things, here as everywhere.
#[test]
fn a_field_protected_elsewhere_gives_its_unsaved_text_up() {
    let mut bench = bench();
    let id = bench.entry.clone();
    let portal = |value: &str, protected| crate::domain::CustomField {
        key: "Portal".into(),
        value: value.into(),
        protected,
    };
    let change = |bench: &mut Bench, field| {
        let changed = bench
            .doc
            .change_entry(&id, |entry| entry.custom_fields = vec![field]);
        changed.expect("the entry");
    };
    change(&mut bench, portal("old", false));
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&id).expect("the entry");
    let mut mine = named("Mail", "in the file");
    mine.custom_fields = vec![portal("never saved", false)];
    let folder = bench.folder.clone();
    bench.try_to_save(&mut editing, &mine, &folder);
    change(&mut bench, portal("never saved", true));
    bench.give_up(&mut editing);
    let entry = bench.doc.open_entry(&id).expect("the entry");
    assert_eq!(entry.fields().custom_fields, [portal("old", true)]);
}

/// Other programs keep blanks around the name of a field.
#[test]
fn a_field_with_blanks_around_its_name_is_not_doubled() {
    let mut bench = bench();
    let id = bench.entry.clone();
    let mut editing = bench.doc.edit_entry(&id).expect("the entry");
    bench.save(&mut editing, "never saved");
    let entry = bench.doc.entry_id(&id).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(entry).expect("the entry");
    entry.set_unprotected(" key ", "value");
    bench.doc.refresh_snapshot();
    bench.give_up(&mut editing);
    let entry = bench.entry();
    assert_eq!(entry.get(" key "), Some("value"));
    assert_eq!(entry.get("key"), None);
}

/// Whatever else happens in the vault: a password that never was in the file
/// is no earlier password, and nobody may be told to use it.
#[test]
fn a_password_that_was_never_saved_is_no_earlier_one() {
    type Between = fn(&mut Bench);
    let another_goes: Between = |bench| {
        let folder = bench.folder.clone();
        let other = bench.doc.create_entry(&folder, &named("Other", "x"));
        let other = other.expect("an entry");
        bench.doc.delete_entry_permanent(&other).expect("it goes");
    };
    let new_icon: Between = |bench| {
        let icon = vec![1, 2, 3];
        let set = bench.doc.set_entry_custom_icon(&bench.entry, icon);
        set.expect("the entry");
    };
    let starred_twice: Between = |bench| {
        bench.star();
        bench.star();
    };
    let moved: Between = |bench| {
        let there = bench.folder_called("North");
        bench
            .doc
            .move_entry(&bench.entry, &there)
            .expect("it moves");
    };
    for (what, between) in [
        ("another", another_goes),
        ("icon", new_icon),
        ("star", starred_twice),
        ("move", moved),
    ] {
        for (is_new, give_up) in [(false, false), (false, true), (true, false)] {
            let mut bench = bench();
            let mut editing = Editing::default();
            if !is_new {
                editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
            }
            bench.save(&mut editing, "first try");
            if let Some(saved) = editing.in_vault() {
                bench.entry = saved.entry_id().to_string();
            }
            between(&mut bench);
            let now = if give_up {
                bench.give_up(&mut editing);
                "in the file"
            } else {
                let there = bench.group_of_entry();
                bench.try_to_save(&mut editing, &named("Mail", "second try"), &there);
                "second try"
            };
            let (password, earlier) = bench.passwords();
            assert_eq!(password, now, "{what}");
            let is_in_file = earlier.iter().all(|it| it == "in the file");
            assert!(is_in_file, "{what}: the versions");
            // Each of these changes makes a version, with or without an editor.
            assert_eq!(
                earlier.is_empty(),
                is_new || (give_up && what == "another"),
                "{what}"
            );
        }
    }
}

/// The editor of an entry that is open in the vault, with a step that is open
/// as well.
fn with_an_open_step(bench: &mut Bench) -> Editing {
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    roll(bench, &mut editing, "rolled");
    bench.doc.note_in_file(bench.doc.generation());
    assert!(bench.doc.has_open_step(&bench.entry));
    bench.doc.settle_editing(&mut editing);
    editing
}

fn roll(bench: &mut Bench, editing: &mut Editing, password: &str) {
    let (mine, folder) = (named("Mail", password), bench.folder.clone());
    let saved = bench.doc.save_editing(editing, &mine, &folder, None, true);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
}

/// Another device has set another password meanwhile. Nothing is to be done
/// for the one that was made here.
#[test]
fn a_step_ends_with_its_password() {
    let mut bench = bench();
    with_an_open_step(&mut bench);
    let elsewhere = |bench: &mut Bench, password: &str| {
        let changed = bench.doc.change_entry(&bench.entry, |fields| {
            fields.password = Zeroizing::new(password.into());
        });
        changed.expect("the entry");
    };
    elsewhere(&mut bench, "theirs");
    assert!(!bench.doc.has_open_step(&bench.entry));
}

/// It was marked while a save of the notes kept failing.
#[test]
fn a_step_that_is_done_stays_done() {
    for give_up in [true, false] {
        let mut bench = bench();
        let mut editing = with_an_open_step(&mut bench);
        let (mut mine, folder) = (named("Mail", "rolled"), bench.folder.clone());
        for notes in ["first try", "second try"] {
            mine.notes = notes.into();
            let saved = bench
                .doc
                .save_editing(&mut editing, &mine, &folder, None, false);
            assert!(matches!(saved, Ok(EditOutcome::Done(_))));
            assert_eq!(bench.doc.has_open_step(&bench.entry), notes == "first try");
            bench.doc.finish_step(&bench.entry);
        }
        if give_up {
            bench.give_up(&mut editing);
        }
        bench.doc.note_in_file(bench.doc.generation());
        assert!(!bench.doc.has_open_step(&bench.entry));
    }
}

/// The entry was deleted elsewhere for good and is a new one now. Its password
/// is still one that was made here and is nowhere else.
#[test]
fn a_step_stays_with_an_entry_that_is_brought_back() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let (mut mine, folder) = (named("Mail", "rolled"), bench.folder.clone());
    // A first try that did not get to the file before it was deleted.
    bench.try_to_save(&mut editing, &named("Mail", "typed"), &folder);
    let gone = bench.doc.delete_entry_permanent(&bench.entry);
    gone.expect("it goes");
    let asked = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, true);
    let Ok(EditOutcome::Deleted(deleted)) = asked else {
        panic!("it is gone");
    };
    let saved = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, Some(deleted), true);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    let waiting: Vec<&String> = bench.doc.unsaved.keys().collect();
    let new = editing.in_vault().expect("the entry").entry_id();
    assert_eq!(waiting, [new], "nothing is kept of the one that is gone");
    mine.notes = "second try".into();
    let saved = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    let entry = editing.in_vault().expect("the entry").entry_id();
    assert!(!bench.doc.has_open_step(entry), "it is not in the file yet");
    bench.doc.note_in_file(bench.doc.generation());
    assert!(bench.doc.has_open_step(entry));
}

/// A sync has put the old password back while the new one was waiting for the
/// file: the other copy was changed later. The form still shows the new one as
/// a change, so the next try saves it.
#[test]
fn a_try_that_was_overwritten_is_saved_again() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let (mut mine, folder) = (named("Mail", "mine"), bench.folder.clone());
    mine.notes = "mine".into();
    mine.tags = vec!["a".into()];
    let contents = Zeroizing::new(b"mine".to_vec());
    mine.files = vec![EntryFile::new("mine.txt", contents).expect("it is small")];
    let mut save = |bench: &mut Bench| {
        let saved = bench
            .doc
            .save_editing(&mut editing, &mine, &folder, None, false);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))), "{saved:?}");
    };
    save(&mut bench);
    let overwritten = bench.doc.change_entry(&bench.entry, |fields| {
        *fields = named("Mail", "in the file");
        fields.username = "theirs".into();
    });
    overwritten.expect("the entry");
    save(&mut bench);
    let saved = bench.doc.fields_of(&bench.entry).expect("the entry");
    assert_eq!(*saved.password, "mine");
    assert_eq!(saved.notes, "mine");
    assert_eq!(saved.username, "theirs");
    assert_eq!(saved.tags, ["a"]);
    assert_eq!(bench.files(), mine.files);
}

/// Another password came from elsewhere over the one that was waiting. That is
/// a question, and what the answer replaces is an earlier version.
#[test]
fn what_replaced_a_try_is_asked_about_and_kept() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    let changed = bench.doc.change_entry(&bench.entry, |fields| {
        fields.password = Zeroizing::new("theirs".into());
    });
    changed.expect("the entry");
    let EditOutcome::Ask(questions) = bench.save(&mut editing, "mine") else {
        panic!("both changed it");
    };
    editing.answered(&questions[0], false);
    let saved = bench.save(&mut editing, "mine");
    assert!(matches!(saved, EditOutcome::Done(_)));
    let earlier = ["theirs", "in the file"].map(String::from);
    assert_eq!(bench.passwords(), ("mine".into(), earlier.to_vec()));

    bench.give_up(&mut editing);
    let earlier = vec!["in the file".into()];
    assert_eq!(bench.passwords(), ("theirs".into(), earlier));
}

/// Deleted for good here and changed on another device since: a merge brings
/// it back. No other device has seen the edit, so it is not in there.
#[test]
fn an_entry_a_merge_brings_back_is_without_the_edit() {
    for give_up in [true, false] {
        let mut bench = bench();
        let mut elsewhere = bench.doc.database.clone();
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let mut entry = elsewhere.entry_mut(id).expect("the entry");
        entry.set_unprotected(fields::USERNAME, "alice");
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "mine");
        let deleted = bench.doc.delete_entry_permanent(&bench.entry);
        deleted.expect("the entry");
        let elsewhere = DecodedDatabase::new(elsewhere, bench.doc.known_icons());
        bench.doc.replace_database(elsewhere);

        let expected = if give_up {
            bench.give_up(&mut editing);
            ("in the file".to_string(), vec![])
        } else {
            bench.save(&mut editing, "mine");
            ("mine".to_string(), vec!["in the file".to_string()])
        };
        assert_eq!(bench.passwords(), expected);
        assert_eq!(bench.entry().get(fields::USERNAME), Some("alice"));
    }
}

/// A merge that somebody had to decide dates the losing side back to the
/// beginning of time. That side is still the try nobody saved.
#[test]
fn a_try_that_lost_a_merge_is_no_earlier_version() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    let mut merged = bench.doc.database.clone();
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let mut entry = merged.entry_mut(id).expect("the entry");
    let mut lost = Entry::clone(&entry);
    lost.history = None;
    lost.times.last_modification = Some(Times::epoch());
    random::add_version(&mut entry.history, lost);
    entry.set_protected(fields::PASSWORD, "theirs");
    let merged = DecodedDatabase::new(merged, bench.doc.known_icons());
    bench.doc.replace_database(merged);
    bench.give_up(&mut editing);
    let earlier = vec!["in the file".into()];
    assert_eq!(bench.passwords(), ("theirs".into(), earlier));
}

/// The entry is new and something else has changed it before its editor was
/// opened again. That value is the one in the form, so there is no question.
#[test]
fn what_the_editor_shows_is_not_asked_about() {
    let mut bench = bench();
    let mut editing = Editing::default();
    bench.save(&mut editing, "mine");
    let id = editing
        .in_vault()
        .expect("the entry")
        .entry_id()
        .to_string();
    let changed = bench.doc.change_entry(&id, |fields| {
        fields.password = Zeroizing::new("theirs".into());
    });
    changed.expect("the entry");
    let mut editing = bench.doc.edit_entry(&id).expect("the entry");
    let saved = bench.save(&mut editing, "another one");
    assert!(matches!(saved, EditOutcome::Done(_)), "{saved:?}");
}

/// Whatever else moves, deletes or restores the entry: without the edit it is
/// where that would have put it. The rules are apart here, because most of
/// them need several devices to come up.
#[test]
fn an_entry_goes_where_it_would_be_without_the_edit() {
    let mut bench = bench();
    let root = bench.doc.database.root().id().to_string();
    let mut folder = |name: &str| {
        let id = bench.doc.create_group(&root, name).expect("a folder");
        let is_it = |group: &GroupId| group.to_string() == id;
        let mut groups = bench.doc.database.iter_all_groups();
        groups.find_map(|group| Some(group.id()).filter(is_it))
    };
    let [north, south, west] = ["North", "South", "West"].map(&mut folder);
    let [bin, in_bin] = ["Bin", "In the bin"].map(&mut folder);
    let mut moved = bench.doc.database.group_mut(in_bin.expect("a folder"));
    let moved = moved.as_mut().expect("a folder").move_to(bin.expect("it"));
    moved.expect("it moves");
    bench.doc.database.meta.recyclebin_uuid = bin.map(|bin| bin.uuid());
    let held = bench.doc.held(&bench.entry).expect("the entry");
    let at = |(group, was_in_trash, previous_group): (Option<GroupId>, _, _)| Held {
        group: group.expect("a folder"),
        was_in_trash,
        previous_group,
        ..held.clone()
    };
    let (here, trash) = (false, true);
    let top = Some(bench.doc.database.root().id());
    for (what, before, after, now, expected) in [
        (
            "the edit left it where it was, and somebody deleted it",
            (north, here, None),
            (north, here, None),
            (bin, trash, north),
            (bin, trash, north),
        ),
        (
            "the same, and somebody moved it away and back",
            (north, here, None),
            (north, here, None),
            (north, here, west),
            (north, here, west),
        ),
        (
            "nobody else touched it",
            (north, here, None),
            (south, here, None),
            (south, here, None),
            (north, here, None),
        ),
        (
            "somebody moved it on",
            (north, here, None),
            (south, here, None),
            (west, here, None),
            (west, here, None),
        ),
        (
            "deleted, and it goes back to its old folder from there",
            (north, here, None),
            (south, here, None),
            (bin, trash, south),
            (bin, trash, north),
        ),
        (
            "moved into a deleted folder, which says nothing about before",
            (north, here, south),
            (south, here, south),
            (in_bin, trash, south),
            (in_bin, trash, south),
        ),
        (
            "taken out of the Trash by the edit and deleted again",
            (bin, trash, north),
            (south, here, None),
            (bin, trash, south),
            (bin, trash, north),
        ),
        (
            "the same, out of a folder that was deleted with it",
            (in_bin, trash, north),
            (south, here, None),
            (bin, trash, south),
            (in_bin, trash, north),
        ),
        (
            "taken out of the Trash, deleted again and moved within it since",
            (bin, trash, west),
            (south, here, None),
            (in_bin, trash, south),
            (in_bin, trash, west),
        ),
        (
            "put back where it was before the Trash with the edit in it",
            (bin, trash, north),
            (bin, trash, south),
            (south, here, None),
            (north, here, None),
        ),
        (
            "the same, and the folder it was in is gone, so it goes to the top",
            (bin, trash, north),
            (bin, trash, in_bin),
            (top, here, None),
            (north, here, None),
        ),
        (
            "the folder the edit had put it into was deleted, and it came out",
            (north, here, None),
            (in_bin, trash, None),
            (top, here, None),
            (north, here, None),
        ),
    ] {
        let edit = Unsaved::new(0, 1, at(after));
        let place = edit.place_without(&at(before), &at(now), &bench.doc);
        assert_eq!(place, at(expected).place(), "{what}");
    }
}

/// What becomes of an entry can change between two tries, and its icon with it.
/// One that somebody has chosen in between stays.
#[test]
fn a_new_entry_has_the_icon_of_what_it_is_now() {
    let icon_of = |bench: &Bench, id: &str| {
        let id = bench.doc.entry_id(id).expect("the entry");
        standard_icon(&bench.doc.database.entry(id).expect("the entry"))
    };
    let with_icon = |icon| EntryDraft {
        standard_icon: icon,
        ..named("Library", "x")
    };
    for (first, chosen) in [
        (Some(37), "nothing"),
        (Some(37), "a number"),
        (Some(37), "a picture"),
        (None, "a picture"),
    ] {
        let mut bench = bench();
        let mut editing = Editing::default();
        let folder = bench.folder.clone();
        bench.try_to_save(&mut editing, &with_icon(first), &folder);
        let id = editing
            .in_vault()
            .expect("it is there")
            .entry_id()
            .to_string();
        assert_eq!(icon_of(&bench, &id), first);
        let expected = match chosen {
            "nothing" => Some(12),
            "a number" => {
                let entry = bench.doc.entry_id(&id).expect("the entry");
                let mut entry = bench.doc.database.entry_mut(entry).expect("the entry");
                entry.set_icon_builtin(5);
                bench.doc.refresh_snapshot();
                Some(5)
            }
            _ => {
                let picture = b"the person's own".to_vec();
                let set = bench.doc.set_entry_custom_icon(&id, picture);
                set.expect("a picture");
                None
            }
        };
        bench.try_to_save(&mut editing, &with_icon(Some(12)), &folder);
        assert_eq!(icon_of(&bench, &id), expected);
        let shown = bench.doc.snapshot().find_entry(&id).expect("the entry");
        assert_eq!(shown.standard_icon, expected);
        if chosen == "nothing" {
            bench.try_to_save(&mut editing, &with_icon(None), &folder);
            assert_eq!(icon_of(&bench, &id), None, "and one that needs none");
        }
        bench.give_up(&mut editing);
        assert!(bench.doc.entry_id(&id).is_none());
    }
}

/// An entry the file has keeps its icon, whatever kind it is made into, and so
/// does one that comes back after it was deleted for good.
#[test]
fn an_edit_leaves_the_icon_of_an_entry_alone() {
    let mut bench = bench();
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry.set_icon_builtin(5);
    bench.doc.refresh_snapshot();
    let icon = |bench: &Bench| standard_icon(&bench.entry());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let opened = editing.in_vault().expect("opened").fields().clone();
    assert_eq!(opened.standard_icon, Some(5));
    let folder = bench.folder.clone();
    let mine = EntryDraft {
        standard_icon: Some(37),
        username: "alice".into(),
        ..opened.clone()
    };
    for _ in 0..2 {
        bench.try_to_save(&mut editing, &mine, &folder);
        assert_eq!(icon(&bench), Some(5));
        assert_eq!(
            editing.in_file().expect("it is").fields().standard_icon,
            Some(5)
        );
    }

    bench.doc.note_in_file(bench.doc.generation());
    let id = bench.entry.clone();
    bench.doc.delete_entry_permanent(&id).expect("removed");
    let answer = Some(Deleted::ForGood);
    let saved = bench
        .doc
        .save_editing(&mut editing, &opened, &folder, answer, false);
    let Ok(EditOutcome::Done(done)) = saved else {
        panic!("it comes back");
    };
    bench.entry = done.new_entry.expect("a new entry");
    assert_eq!(icon(&bench), Some(5));
}

fn portal(value: &str, protected: bool) -> crate::domain::CustomField {
    crate::domain::CustomField {
        key: "Portal".into(),
        value: value.into(),
        protected,
    }
}

impl Bench {
    /// Somebody else changes the entry, one version more for it.
    fn elsewhere(&mut self, change: impl FnOnce(&mut EntryDraft)) {
        let changed = self.doc.change_entry(&self.entry, change);
        changed.expect("the entry");
    }

    /// A merge can't tell which of two is the later one, and drops one.
    fn no_two_states_have_one_time(&self) {
        let entry = self.entry();
        let times = random::versions(&entry.history).map(|it| it.times.last_modification);
        let mut newest_first = vec![entry.times.last_modification];
        newest_first.extend(times);
        let is_older = |pair: &[_]| pair[1] < pair[0];
        assert!(newest_first.windows(2).all(is_older), "{newest_first:?}");
    }

    /// The entry with one own field, which the file has.
    fn with_portal(value: &str, protected: bool) -> (Self, Editing, EntryDraft) {
        let mut bench = bench();
        bench.elsewhere(|fields| fields.custom_fields = vec![portal(value, protected)]);
        bench.doc.note_in_file(bench.doc.generation());
        let editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let mine = editing.in_vault().expect("opened").fields().clone();
        (bench, editing, mine)
    }

    fn portal(&self) -> Vec<(String, bool)> {
        let fields = self.doc.fields_of(&self.entry).expect("the entry");
        let fields = fields.custom_fields.iter();
        fields.map(|it| (it.value.clone(), it.protected)).collect()
    }

    /// Another copy of the vault comes in with this change to the entry, which
    /// is later than what is here.
    fn merge(&mut self, change: impl FnOnce(&mut Entry)) {
        let mut merged = self.doc.database.clone();
        let id = self.doc.entry_id(&self.entry).expect("the entry");
        let mut entry = merged.entry_mut(id).expect("the entry");
        let mut lost = Entry::clone(&entry);
        lost.history = None;
        random::add_version(&mut entry.history, lost);
        let later = entry.times.last_modification.expect("a time") + chrono::TimeDelta::hours(1);
        change(&mut entry);
        entry.times.last_modification = Some(later);
        let merged = DecodedDatabase::new(merged, self.doc.known_icons());
        self.doc.replace_database(merged);
    }
}

/// The save never reached the file, and then a sync put something else over
/// it. That the vault is in its file says nothing about the edit.
#[test]
fn an_edit_that_was_overwritten_is_not_in_the_file() {
    for theirs in ["in the file", "theirs"] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "mine");
        bench.elsewhere(|fields| {
            fields.password = Zeroizing::new(theirs.into());
            fields.notes = "theirs".into();
        });
        bench.settle(&mut editing);
        let in_file = editing.in_file().expect("the entry").fields();
        assert_ne!(in_file.password.as_str(), "mine", "no file has it");
        assert!(editing.is_replaced());

        let mut mine = named("Mail", "mine");
        mine.username = "alice".into();
        let folder = bench.folder.clone();
        let saved = bench
            .doc
            .save_editing(&mut editing, &mine, &folder, None, false);
        if theirs == "theirs" {
            assert!(matches!(saved, Ok(EditOutcome::Ask(_))), "{saved:?}");
        } else {
            assert!(matches!(saved, Ok(EditOutcome::Done(_))), "{saved:?}");
            assert_eq!(bench.passwords().0, "mine");
        }
    }
}

/// Another editor saves something of its own then. That is not what was typed
/// in the first one, so there is nothing for it to wait for.
#[test]
fn what_was_overwritten_does_not_wait_for_the_save_of_another_editor() {
    let mut bench = bench();
    let mut first = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut first, "mine");
    bench.elsewhere(|fields| fields.password = Zeroizing::new("theirs".into()));
    let mut second = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let folder = bench.folder.clone();
    bench.try_to_save(&mut second, &named("New", "theirs"), &folder);
    assert!(second.is_unsaved());
    bench.doc.settle_editing(&mut first);
    assert!(first.is_replaced());
}

/// The other editor saves the very text that was overwritten, and that does
/// not reach the file either. Finding it in the vault says nothing about the
/// file then.
#[test]
fn what_another_editor_has_saved_is_not_in_the_file() {
    let mut bench = bench();
    let (entry, folder) = (bench.entry.clone(), bench.folder.clone());
    let mut first = bench.doc.edit_entry(&entry).expect("the entry");
    let mut mine = named("Mail", "in the file");
    mine.notes = "mine".into();
    bench.try_to_save(&mut first, &mine, &folder);
    bench.elsewhere(|fields| fields.notes = "theirs".into());
    let mut second = bench.doc.edit_entry(&entry).expect("the entry");
    bench.try_to_save(&mut second, &mine, &folder);

    bench.doc.settle_editing(&mut first);
    let in_file = first.in_file().expect("the entry").fields();
    assert_ne!(in_file.notes, "mine");
    assert!(first.is_replaced());
    // Nothing is asked, as it is what the vault has.
    bench.try_to_save(&mut first, &mine, &folder);
    assert!(first.is_unsaved());
    let in_file = first.in_file().expect("the entry").fields();
    assert_eq!(in_file.notes, "theirs");
}

/// A question can be about what another editor has saved and the file does not
/// have. Whatever the answer is, that value is not in the file by it.
#[test]
fn an_answer_does_not_say_that_the_file_has_the_other_value() {
    for take_other in [true, false] {
        let mut bench = bench();
        let (entry, folder) = (bench.entry.clone(), bench.folder.clone());
        let mut first = bench.doc.edit_entry(&entry).expect("the entry");
        let mut second = bench.doc.edit_entry(&entry).expect("the entry");
        let mut theirs = named("Mail", "in the file");
        theirs.notes = "theirs".into();
        bench.try_to_save(&mut second, &theirs, &folder);
        let mut mine = named("Mail", "in the file");
        mine.notes = "mine".into();
        let saved = bench
            .doc
            .save_editing(&mut first, &mine, &folder, None, false);
        let Ok(EditOutcome::Ask(questions)) = saved else {
            panic!("both have changed it: {saved:?}");
        };
        first.answered(&questions[0], take_other);
        let in_file = first.in_file().expect("the entry").fields();
        assert_eq!(in_file.notes, "");
        if take_other {
            mine.notes = "theirs".into();
        }
        bench.try_to_save(&mut first, &mine, &folder);
        let now = bench.doc.open_entry(&entry).expect("the entry");
        assert_eq!(now.fields().notes, mine.notes);
    }
}

/// The file has what the first editor saved before the second one changes it
/// again. Then that is an ordinary change by somebody else, also if the first
/// editor only looks afterwards.
#[test]
fn what_is_in_the_file_is_not_asked_about_again() {
    let mut bench = bench();
    let (entry, folder) = (bench.entry.clone(), bench.folder.clone());
    let mut first = bench.doc.edit_entry(&entry).expect("the entry");
    let mut mine = named("Mail", "in the file");
    mine.notes = "mine".into();
    bench.try_to_save(&mut first, &mine, &folder);
    bench.doc.note_in_file(bench.doc.generation());
    let mut second = bench.doc.edit_entry(&entry).expect("the entry");
    let mut theirs = mine.clone();
    theirs.notes = "theirs".into();
    bench.try_to_save(&mut second, &theirs, &folder);

    bench.doc.settle_editing(&mut first);
    assert!(!first.is_replaced());
    let in_file = first.in_file().expect("the entry").fields();
    assert_eq!(in_file.notes, "mine");
    // Fails if there is a question.
    mine.username = "mine too".into();
    bench.try_to_save(&mut first, &mine, &folder);
    let now = bench.doc.open_entry(&entry).expect("the entry");
    assert_eq!(now.fields().notes, "theirs");
    assert_eq!(now.fields().username, "mine too");
}

/// The same when it was given up by another editor of the entry, or went with
/// the entry.
#[test]
fn an_edit_that_somebody_else_ended_is_not_in_the_file() {
    for (is_new, is_deleted) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut bench = bench();
        let mut editing = Editing::default();
        if !is_new {
            editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        }
        bench.save(&mut editing, "mine");
        let id = editing.in_vault().expect("saved").entry_id().to_string();
        if is_deleted {
            bench.doc.delete_entry_permanent(&id).expect("it goes");
            bench.doc.note_in_file(bench.doc.generation());
        } else {
            let mut other = bench.doc.edit_entry(&id).expect("the entry");
            bench.give_up(&mut other);
        }
        bench.doc.settle_editing(&mut editing);
        let in_file = editing.in_file().map(|it| it.fields().password.to_string());
        assert_eq!(in_file, (!is_new).then(|| "in the file".to_string()));
        let saved = bench.save(&mut editing, "mine");
        let is_asked = matches!(saved, EditOutcome::Deleted(Deleted::ForGood));
        assert_eq!(is_asked, is_new || is_deleted, "{saved:?}");
        if !is_asked {
            assert_eq!(bench.passwords().0, "mine");
        }
    }
}

/// Whoever keeps their own text keeps what they made of the protection too.
#[test]
fn an_answer_keeps_the_protection_that_waited() {
    for protects in [true, false] {
        let (mut bench, mut editing, mut mine) = Bench::with_portal("old", !protects);
        mine.custom_fields = vec![portal("mine", protects)];
        let folder = bench.folder.clone();
        bench.try_to_save(&mut editing, &mine, &folder);
        bench.elsewhere(|fields| fields.custom_fields = vec![portal("theirs", !protects)]);
        let asked = bench
            .doc
            .save_editing(&mut editing, &mine, &folder, None, false);
        let Ok(EditOutcome::Ask(questions)) = asked else {
            panic!("both changed it: {asked:?}");
        };
        editing.answered(&questions[0], false);
        bench.try_to_save(&mut editing, &mine, &folder);
        assert_eq!(bench.portal(), [("mine".to_string(), protects)]);
    }
}

/// Protecting a field is a change like any other, also if a sync undoes it
/// before the file has it.
#[test]
fn a_protection_that_was_overwritten_is_saved_again() {
    for protects in [true, false] {
        let (mut bench, mut editing, mut mine) = Bench::with_portal("text", !protects);
        mine.custom_fields = vec![portal("text", protects)];
        let folder = bench.folder.clone();
        bench.try_to_save(&mut editing, &mine, &folder);
        bench.elsewhere(|fields| {
            fields.custom_fields = vec![portal("text", !protects)];
            fields.notes = "theirs".into();
        });
        bench.try_to_save(&mut editing, &mine, &folder);
        assert_eq!(bench.portal(), [("text".to_string(), protects)]);
    }
}

/// Somebody else has changed only the text of the field.
#[test]
fn giving_up_takes_the_protection_out_of_another_text() {
    for protects in [true, false] {
        let (mut bench, mut editing, mut mine) = Bench::with_portal("text", !protects);
        mine.custom_fields = vec![portal("text", protects)];
        let folder = bench.folder.clone();
        bench.try_to_save(&mut editing, &mine, &folder);
        bench.elsewhere(|fields| fields.custom_fields = vec![portal("theirs", protects)]);
        bench.give_up(&mut editing);
        assert_eq!(bench.portal(), [("theirs".to_string(), !protects)]);
    }
}

/// The edit took the entry out of the Trash, and somebody has moved it on.
/// Once its title is back as well, nothing of the edit is left.
#[test]
fn nothing_waits_for_the_file_once_the_folder_is_settled() {
    let mut bench = bench();
    let [north, south] = ["North", "South"].map(|name| bench.folder_called(name));
    bench.doc.delete_entry(&bench.entry).expect("it goes");
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.try_to_save(&mut editing, &named("New", "in the file"), &north);
    bench
        .doc
        .move_entry(&bench.entry, &south)
        .expect("it moves");
    let mine = named("Mail", "in the file");
    let asked = bench
        .doc
        .save_editing(&mut editing, &mine, &north, None, false);
    let Ok(EditOutcome::Ask(questions)) = asked else {
        panic!("both moved it: {asked:?}");
    };
    editing.answered(&questions[0], true);
    bench.try_to_save(&mut editing, &mine, &south);
    assert!(!editing.is_unsaved());
    assert_eq!(bench.group_of_entry(), south);
}

/// Two syncs, and no save got through in between. What the first one brought
/// is an earlier version by then.
#[test]
fn a_version_from_the_sync_before_stays() {
    for (is_starred, give_up) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let folder = bench.folder.clone();
        bench.try_to_save(&mut editing, &named("mine", "in the file"), &folder);
        for password in ["first sync", "second sync"] {
            bench.merge(|entry| {
                entry.set_unprotected(fields::TITLE, "Mail");
                entry.set_protected(fields::PASSWORD, password);
            });
            if is_starred {
                bench.star();
            }
        }
        if give_up {
            bench.give_up(&mut editing);
        } else {
            let mut mine = named("mine", "second sync");
            mine.tags = bench.entry().tags;
            bench.try_to_save(&mut editing, &mine, &folder);
        }
        let (now, earlier) = bench.passwords();
        assert_eq!(now, "second sync");
        let has_it = earlier.contains(&"first sync".to_string());
        assert!(has_it, "star: {is_starred}, given up: {give_up}");
    }
}

/// The entry was deleted for good, and a merge has brought it back without the
/// edit. What happens to it after that is none of the edit's business.
#[test]
fn an_edit_that_is_gone_takes_nothing_with_it() {
    let mut bench = bench();
    bench.elsewhere(|fields| fields.notes = "old".into());
    bench.doc.note_in_file(bench.doc.generation());
    let mut elsewhere = bench.doc.database.clone();
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let mut entry = elsewhere.entry_mut(id).expect("the entry");
    entry.set_unprotected(fields::NOTES, "theirs");
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let mut mine = named("mine", "in the file");
    mine.notes = "old".into();
    let folder = bench.folder.clone();
    bench.try_to_save(&mut editing, &mine, &folder);
    let deleted = bench.doc.delete_entry_permanent(&bench.entry);
    deleted.expect("the entry");
    let elsewhere = DecodedDatabase::new(elsewhere, bench.doc.known_icons());
    bench.doc.replace_database(elsewhere);
    bench.elsewhere(|fields| fields.notes = "old".into());
    bench.give_up(&mut editing);
    let notes = &bench.doc.fields_of(&bench.entry).expect("the entry").notes;
    assert_eq!(notes, "old", "nobody has given that up");
}

/// The step of an edit that is given up is that of the entry before, also if
/// the entry is not there at that moment.
#[test]
fn a_step_comes_back_with_a_deleted_entry_and_the_edit_does_not() {
    for is_rolled in [true, false] {
        let mut bench = bench();
        let mut editing = if is_rolled {
            bench.doc.edit_entry(&bench.entry).expect("the entry")
        } else {
            with_an_open_step(&mut bench)
        };
        let before = if is_rolled { "in the file" } else { "rolled" };
        let folder = bench.folder.clone();
        let mine = named("Mail", "never saved");
        let saved = bench
            .doc
            .save_editing(&mut editing, &mine, &folder, None, is_rolled);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))));
        let gone = bench.doc.delete_entry_permanent(&bench.entry);
        gone.expect("it goes");
        bench.give_up(&mut editing);
        let mut steps = bench.doc.open_steps.values();
        let is_kept = steps.any(|step| *step.password == "never saved");
        assert!(!is_kept, "a password that was given up");
        let answer = Some(Deleted::ForGood);
        let mine = named("Mail", before);
        let saved = bench
            .doc
            .save_editing(&mut editing, &mine, &folder, answer, false);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))));
        bench.doc.note_in_file(bench.doc.generation());
        let entry = editing.in_vault().expect("the entry").entry_id();
        assert_eq!(bench.doc.has_open_step(entry), !is_rolled);
    }
}

/// The new password was overwritten by a sync, and whoever made it took the
/// other one. If it is typed again later, nobody has made it here.
#[test]
fn a_step_goes_with_the_password_that_was_overwritten() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    roll(&mut bench, &mut editing, "rolled");
    bench.elsewhere(|fields| fields.password = Zeroizing::new("theirs".into()));
    let folder = bench.folder.clone();
    let mine = named("Mail", "rolled");
    let asked = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, true);
    let Ok(EditOutcome::Ask(questions)) = asked else {
        panic!("both changed it");
    };
    editing.answered(&questions[0], true);
    bench.save(&mut editing, "theirs");
    assert!(bench.doc.open_steps.is_empty(), "it keeps the password");
    bench.settle(&mut editing);
    bench.save(&mut editing, "rolled");
    assert!(!bench.doc.has_open_step(&bench.entry), "no file has it");
}

/// The step an entry has in the file ends with a change of its password
/// elsewhere. It does not come back with that password, also not for whoever
/// gives up an edit that was made before.
#[test]
fn a_step_that_ended_elsewhere_does_not_come_back() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    roll(&mut bench, &mut editing, "rolled");
    bench.settle(&mut editing);
    assert!(bench.doc.has_open_step(&bench.entry));
    bench.save(&mut editing, "mine");
    for password in ["theirs", "rolled"] {
        bench.elsewhere(|fields| fields.password = Zeroizing::new(password.into()));
    }
    bench.give_up(&mut editing);
    assert_eq!(bench.passwords().0, "rolled");
    assert!(bench.doc.open_steps.is_empty());
}

/// Only the kind of a new entry was changed, and with it the icon.
#[test]
fn another_icon_alone_is_a_save() {
    let mut bench = bench();
    let mut editing = Editing::default();
    let folder = bench.folder.clone();
    let with_icon = |icon| EntryDraft {
        standard_icon: Some(icon),
        ..named("Library", "x")
    };
    bench.try_to_save(&mut editing, &with_icon(37), &folder);
    let first = bench.doc.generation();
    let saved = bench
        .doc
        .save_editing(&mut editing, &with_icon(12), &folder, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(done)) if done.wrote()));
    bench.doc.note_in_file(first);
    bench.doc.settle_editing(&mut editing);
    assert!(editing.is_unsaved(), "the file has the other icon");
}

/// Two editors of one entry. What one of them saved is not the other's to give
/// up: nobody has asked for that, and its password would be gone.
#[test]
fn an_editor_gives_up_only_its_own_edit() {
    let mut bench = bench();
    let mut first = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let mut second = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut second, "mine");
    let generation = bench.doc.generation();
    bench.give_up(&mut first);
    assert_eq!(bench.passwords().0, "mine");
    assert_eq!(bench.doc.generation(), generation, "nothing was changed");
    let shown = first.in_vault().expect("the entry").fields();
    assert_eq!(shown.password.as_str(), "mine");
    assert!(first.is_unsaved(), "it shows what the file does not have");
    assert!(second.is_unsaved());
    bench.give_up(&mut second);
    assert_eq!(bench.passwords().0, "in the file");
}

/// The editor was closed after a save that never reached the file, and a sync
/// brought a later change. Whoever opens the entry next has never seen what
/// was typed, so the earlier version is the only place that still has it.
#[test]
fn what_a_closed_editor_lost_to_a_sync_stays_an_earlier_version() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    drop(editing);
    bench.merge(|entry| entry.set_protected(fields::PASSWORD, "in the file"));
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    assert!(!editing.is_unsaved(), "nothing of the edit is left");
    let folder = bench.folder.clone();
    bench.try_to_save(&mut editing, &named("New", "in the file"), &folder);
    assert!(bench.passwords().1.contains(&"mine".to_string()));
    bench.give_up(&mut editing);
    assert!(bench.passwords().1.contains(&"mine".to_string()));
}

/// Part of an edit was overwritten and part of it is still there. An editor
/// that takes it up now has never shown what is gone, nor has one that was
/// open all along while another one made the last try. So neither can clear
/// that away: the earlier version is the only place that still has it.
#[test]
fn an_editor_clears_away_only_what_it_has_shown() {
    for (is_new, was_open, gives_up) in [
        (false, false, false),
        (false, false, true),
        (false, true, false),
        (false, true, true),
        (true, false, false),
        (true, false, true),
    ] {
        let what = format!("new {is_new}, was open {was_open}, gives up {gives_up}");
        let mut bench = bench();
        let folder = bench.folder.clone();
        let mut open = if is_new {
            Editing::default()
        } else {
            bench.doc.edit_entry(&bench.entry).expect("the entry")
        };
        bench.try_to_save(&mut open, &named("New", "first"), &folder);
        bench.entry = open.in_vault().expect("saved").entry_id().to_string();
        let mut other = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.try_to_save(&mut other, &named("New", "second"), &folder);
        bench.elsewhere(|fields| fields.password = Zeroizing::new("theirs".into()));
        if !was_open {
            open = bench.doc.edit_entry(&bench.entry).expect("the entry");
        }
        assert!(open.is_unsaved(), "the title is not in the file, {what}");
        if gives_up {
            bench.give_up(&mut open);
        } else {
            let folder = bench.folder.clone();
            bench.try_to_save(&mut open, &named("Newer", "theirs"), &folder);
        }
        let earlier = bench.passwords().1;
        assert!(earlier.contains(&"second".into()), "{what}");
        assert!(!earlier.contains(&"first".into()), "{what}");
    }
}

/// Two editors have a part in one edit. The one that did not make the last
/// try has never shown it, so giving up there does not throw it away: it shows
/// what there is, and can then be told once more.
#[test]
fn an_editor_gives_up_only_what_it_has_shown() {
    let mut bench = bench();
    let mut first = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut first, "first");
    let mut second = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut second, "second");
    bench.give_up(&mut first);
    assert_eq!(bench.passwords().0, "second");
    assert!(first.is_unsaved());
    let shown = first.in_vault().expect("the entry").fields();
    assert_eq!(shown.password.as_str(), "second");
    bench.give_up(&mut first);
    assert_eq!(bench.passwords(), ("in the file".into(), vec![]));
}

/// An edit has moved the entry and added a file, and something else moves the
/// entry back. Its versions with the file say the same as those without, but
/// they are no versions of what is left once the edit is given up.
#[test]
fn a_file_that_was_given_up_is_in_no_version() {
    let mut bench = bench();
    let (work, entry) = (bench.folder.clone(), bench.entry.clone());
    let south = bench.folder_called("South");
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    let mut mine = named("Mail", "in the file");
    mine.files.push(file("mine.txt", "mine"));
    bench.try_to_save(&mut editing, &mine, &south);
    let icon = bench.doc.set_entry_custom_icon(&entry, b"icon".to_vec());
    icon.expect("the entry");
    bench.doc.move_entry(&entry, &work).expect("the entry");
    bench.elsewhere(|it| it.notes = "theirs".into());
    bench.give_up(&mut editing);
    let looks = random::looks(&bench.doc, &entry);
    assert!(looks.len() > 1);
    let has_none = |look: &random::Look| look.has_no_file("mine.txt");
    assert!(looks.iter().all(has_none));
}

/// An edit that only added a file leaves a version that says the same with the
/// file and without it. Another entry goes for good, so all versions are taken
/// anew, and the right one still counts.
#[test]
fn the_version_before_a_file_was_added_is_not_mixed_up() {
    let mut bench = bench();
    let entry = bench.entry.clone();
    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    bench.save_files(&mut editing, &[file("mine.txt", "mine")]);
    let other = bench.doc.create_entry(&bench.folder, &named("Other", ""));
    let gone = bench.doc.delete_entry_permanent(&other.expect("an entry"));
    gone.expect("it goes");
    bench.elsewhere(|it| it.notes = "theirs".into());
    bench.give_up(&mut editing);
    let looks = random::looks(&bench.doc, &entry);
    assert_eq!(looks.len(), 2, "how it is, and how it was");
    assert!(looks.iter().all(|look| look.has_no_file("mine.txt")));
}

/// Changes made within a few seconds can bring back the time an entry had
/// before, see `next_change_time`. Then it is once more what it was before the
/// edit, and still that is a version of its own.
#[test]
fn a_version_counts_once_although_another_one_is_the_same() {
    for by_a_merge in [false, true] {
        let mut bench = bench();
        let entry = bench.entry.clone();
        let id = bench.doc.entry_id(&entry).expect("the entry");
        let time = bench.entry().times.last_modification;
        let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
        bench.save(&mut editing, "mine");
        if by_a_merge {
            bench.merge(|it| it.tags.push(FAVORITE_TAG.into()));
        } else {
            bench.star();
        }
        bench.star();
        let mut now = bench.doc.database.entry_mut(id).expect("the entry");
        now.times.last_modification = time;
        bench.doc.refresh_snapshot();
        bench.star();
        let other = bench.doc.create_entry(&bench.folder, &named("Other", ""));
        let gone = bench.doc.delete_entry_permanent(&other.expect("an entry"));
        gone.expect("it goes");
        bench.give_up(&mut editing);
        assert_eq!(bench.versions(), 3, "by a merge: {by_a_merge}");
    }
}

/// The entry goes for good and comes back with an older copy of the vault. That
/// one may lack an icon the entry had, so none of the versions from before can
/// be put into it.
#[test]
fn an_entry_that_comes_back_has_only_the_versions_it_comes_with() {
    let mut bench = bench();
    let entry = bench.entry.clone();
    let id = bench.doc.entry_id(&entry).expect("the entry");
    let copy = Database::clone(&bench.doc.database);
    let time = bench.entry().times.last_modification;
    let icon = bench.doc.set_entry_custom_icon(&entry, b"icon".to_vec());
    icon.expect("the entry");
    let mut now = bench.doc.database.entry_mut(id).expect("the entry");
    now.times.last_modification = time;
    bench.doc.refresh_snapshot();
    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    bench.save(&mut editing, "mine");

    let gone = bench.doc.delete_entry_permanent(&entry);
    gone.expect("it goes");
    let copy = DecodedDatabase::new(copy, bench.doc.known_icons());
    bench.doc.replace_database(copy);
    bench.star();
    let edit = bench.doc.unsaved.get(&entry).expect("the edit");
    let without = edit.without.clone().expect("the entry");
    let earlier = edit.earlier();
    bench.doc.put(&entry, &without, &earlier);
    bench.doc.refresh_snapshot();
    let looks = random::looks(&bench.doc, &entry);
    assert_eq!(looks.len(), 2);
}

/// An edit has only added a file, and then a merge brings a version that has
/// it.
#[test]
fn a_merge_brings_no_version_with_a_file_that_was_given_up() {
    let mut bench = bench();
    let entry = bench.entry.clone();
    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    bench.save_files(&mut editing, &[file("mine.txt", "mine")]);
    let icon = bench.doc.set_entry_custom_icon(&entry, b"icon".to_vec());
    icon.expect("the entry");

    bench.merge(|it| it.set_unprotected(fields::NOTES, "theirs"));
    bench.give_up(&mut editing);
    let looks = random::looks(&bench.doc, &entry);
    assert!(looks.iter().all(|look| look.has_no_file("mine.txt")));
}

/// Something else has taken the typed password back to what it was, and
/// another editor goes on. What was typed stays an earlier version, and so
/// does the entry without the edit, once.
#[test]
fn a_version_that_stays_leaves_the_others_as_they_are() {
    let mut bench = bench();
    let folder = bench.folder.clone();
    let mut first = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let mut second = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let mut mine = named("Mail", "mine");
    mine.notes = "mine".into();
    bench.try_to_save(&mut first, &mine, &folder);
    bench.elsewhere(|it| it.password = Zeroizing::new("in the file".into()));
    bench.try_to_save(&mut second, &named("New", "in the file"), &folder);
    let (_, mut earlier) = bench.passwords();
    earlier.sort();
    assert_eq!(earlier, ["in the file", "mine"]);
}

/// The folder of an entry was deleted, the editor saves the entry into another
/// one, and then the folder comes back. Without the edit the entry would have
/// come back with it, so that is where it goes from then on.
#[test]
fn an_entry_comes_back_with_its_folder_also_without_the_edit() {
    let mut bench = bench();
    let north = bench.folder_called("North");
    let (work, entry) = (bench.folder.clone(), bench.entry.clone());
    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    bench.doc.delete_group(&work).expect("the folder");
    bench.doc.note_in_file(bench.doc.generation());
    let mine = named("Mail", "mine");
    let mut save = |deleted: Option<Deleted>| {
        let saved = bench
            .doc
            .save_editing(&mut editing, &mine, &north, deleted, false);
        saved.expect("it is saved")
    };
    let EditOutcome::Deleted(deleted) = save(None) else {
        panic!("it is in the Trash");
    };
    assert!(matches!(save(Some(deleted)), EditOutcome::Done(_)));

    bench.doc.restore_group(&work).expect("the folder");
    let without = |bench: &Bench| {
        let edit = bench.doc.unsaved.get(&entry).expect("the edit");
        let without = edit.without.as_ref().expect("the entry");
        (without.group.to_string(), without.was_in_trash)
    };
    assert_eq!(without(&bench), (work.clone(), false));
    bench.doc.delete_entry(&entry).expect("the entry");
    bench.doc.restore_entry(&entry).expect("the entry");
    assert_eq!(without(&bench), (work.clone(), false));
    bench.give_up(&mut editing);
    let opened = bench.doc.open_entry(&entry).expect("the entry");
    assert_eq!(opened.group_id(), work);
}

type Edit = (&'static str, fn(&mut EntryDraft));

/// Every value an edit can change, and one change of it. A field that
/// [`EntryDraft`] gets one day doesn't compile here before it has a line.
fn every_edit() -> Vec<Edit> {
    let EntryDraft {
        title: _,
        username: _,
        password: _,
        url: _,
        notes: _,
        tags: _,
        otp: _,
        expires: _,
        custom_fields: _,
        files: _,
        // Only written for a new entry.
        standard_icon: _,
    } = &EntryDraft::default();
    vec![
        ("title", |it| it.title = "mine".into()),
        ("user", |it| it.username = "mine".into()),
        ("password", |it| it.password = Zeroizing::new("mine".into())),
        ("website", |it| it.url = "https://mine.example".into()),
        ("notes", |it| it.notes = "mine".into()),
        ("tags", |it| it.tags.push("mine".into())),
        ("one-time code", |it| {
            it.otp = Zeroizing::new("JBSWY3DPEHPK3PXP".into())
        }),
        ("expiry", |it| {
            it.expires = Some(Times::epoch() + chrono::Days::new(30_000))
        }),
        ("own field", |it| it.custom_fields[0].value = "mine".into()),
        ("protection", |it| it.custom_fields[0].protected = true),
        ("new field", |it| it.custom_fields.push(own("New", "mine"))),
        ("one field less", |it| it.custom_fields.clear()),
        ("new file", |it| it.files.push(file("mine.txt", "mine"))),
        ("one file less", |it| it.files.clear()),
    ]
}

fn own(key: &str, value: &str) -> crate::domain::CustomField {
    let mut field = portal(value, false);
    field.key = key.into();
    field
}

type Other = (&'static str, fn(&mut VaultDocument, &str, &str));

/// What else can happen to an entry in the vault: it, its id, and another
/// folder.
const EVERYTHING_ELSE: [Other; 15] = [
    ("nothing", |_, _, _| {}),
    ("star", |vault, entry, _| {
        vault.toggle_starred(entry).expect("the entry");
    }),
    ("move", |vault, entry, other| {
        vault.move_entry(entry, other).expect("the entry");
    }),
    ("Trash", |vault, entry, _| {
        vault.delete_entry(entry).expect("the entry");
    }),
    ("Trash and back", |vault, entry, _| {
        vault.delete_entry(entry).expect("the entry");
        vault.restore_entry(entry).expect("the entry");
    }),
    ("icon", |vault, entry, _| {
        let icon = vault.set_entry_custom_icon(entry, b"icon".to_vec());
        icon.expect("the entry");
    }),
    ("another user", |vault, entry, _| {
        let changed = vault.change_entry(entry, |it| it.username = "theirs".into());
        changed.expect("the entry");
    }),
    ("another protection", |vault, entry, _| {
        let changed = vault.change_entry(entry, |it| {
            for field in &mut it.custom_fields {
                field.protected = true;
            }
        });
        changed.expect("the entry");
    }),
    ("another file", |vault, entry, _| {
        let changed = vault.change_entry(entry, |it| it.files.push(file("theirs.txt", "theirs")));
        changed.expect("the entry");
    }),
    ("its folder goes", |vault, _, _| {
        let folder = work(vault);
        vault.delete_group(&folder).expect("the folder");
    }),
    ("its folder goes and comes back", |vault, _, _| {
        let folder = work(vault);
        vault.delete_group(&folder).expect("the folder");
        vault.restore_group(&folder).expect("the folder");
    }),
    ("another entry goes for good", |vault, _, other| {
        let gone = vault.create_entry(other, &named("Gone", "gone"));
        let gone = vault.delete_entry_permanent(&gone.expect("an entry"));
        gone.expect("the entry");
    }),
    ("a later change in a sync", |vault, entry, _| {
        a_sync_comes(vault, |theirs| {
            theirs.change_entry_later(entry, |it| it.username = "theirs".into());
        });
    }),
    ("changed and changed back in a sync", |vault, entry, _| {
        a_sync_comes(vault, |theirs| {
            theirs.change_entry_later(entry, |it| it.notes = "theirs".into());
            theirs.change_entry_later(entry, |it| it.notes.clear());
        });
    }),
    ("for good, and back in a sync", |vault, entry, _| {
        let copy = vault.copy_without_unsaved_edits();
        vault.delete_entry_permanent(entry).expect("the entry");
        let copy = DecodedDatabase::new(copy.database().clone(), vault.known_icons());
        vault.replace_database(copy);
    }),
];

fn work(vault: &VaultDocument) -> String {
    let folders = &vault.snapshot().root.groups;
    let folder = folders.iter().find(|folder| folder.name == "Work");
    folder.expect("the folder").id.clone()
}

/// A real merge with the copy another device has of the vault.
fn a_sync_comes(vault: &mut VaultDocument, change: impl FnOnce(&mut VaultDocument)) {
    let mut theirs = vault.copy_without_unsaved_edits();
    change(&mut theirs);
    let (ours, theirs) = (vault.database(), theirs.database());
    let report = merge::diff(ours, theirs);
    assert!(!report.needs_a_decision());
    let merged = merge::apply_picks(ours, theirs, &Resolutions::default(), &report);
    let merged = DecodedDatabase::new(merged.expect("a merge"), vault.known_icons());
    vault.replace_database(merged);
}

/// The vault keeps of the entry what it would be without the edit. So with
/// each change of it and everything else that can happen, there is at the end
/// what would be there if nobody had edited it: as the entry once the edit is
/// given up, and as its one earlier version after the next try.
#[test]
fn everything_else_happens_to_the_entry_without_the_edit_too() {
    with_everything_else(|edit| !edit.contains("file"));
}

/// The same for its files.
#[test]
fn everything_else_happens_to_its_files_without_the_edit_too() {
    with_everything_else(|edit| edit.contains("file"));
}

fn with_everything_else(is_tested: impl Fn(&str) -> bool) {
    let mut wrong = Vec::new();
    for edit in every_edit().into_iter().filter(|(edit, _)| is_tested(edit)) {
        for other in EVERYTHING_ELSE {
            // A merge leaves the files of earlier versions behind for now.
            if edit.0.contains("file") && other.0.contains("sync") {
                continue;
            }
            // The edit has done the same, or taken the field away, so there is
            // nothing to see of the other change.
            let has_none = ["protection", "one field less"].contains(&edit.0);
            if has_none && other.0 == "another protection" {
                continue;
            }
            for tries_again in [false, true] {
                let it_works = || it_happens_to_both(edit, other, tries_again);
                if std::panic::catch_unwind(it_works).is_err() {
                    wrong.push((edit.0, other.0, tries_again));
                }
            }
        }
    }
    assert_eq!(wrong, []);
}

fn it_happens_to_both((edit_name, change): Edit, (other, happens): Other, tries_again: bool) {
    let what = format!("{edit_name} and {other}");
    let mut bench = bench();
    let folder = bench.folder_called("Other");
    // Otherwise each of the two vaults makes a Trash of its own.
    let bin = bench.doc.create_entry(&folder, &named("Gone", "gone"));
    let deleted = bench.doc.delete_entry(&bin.expect("an entry"));
    deleted.expect("the entry");
    bench.elsewhere(|it| {
        it.custom_fields.push(portal("in the file", false));
        if !other.contains("sync") {
            it.files.push(file("old.txt", "old"));
        }
    });
    bench.doc.note_in_file(bench.doc.generation());
    let mut plain = bench.doc.copy_without_unsaved_edits();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.type_and_save(&mut editing, change);

    happens(&mut bench.doc, &bench.entry, &folder);
    happens(&mut plain, &bench.entry, &folder);
    let entry = bench.entry.clone();
    let mut expected = plain.held(&entry).expect("the entry");
    let edit = bench.doc.unsaved.get(&entry);
    if let Some(without) = edit.and_then(|edit| edit.without.as_ref()) {
        random::assert_same(without, &expected, &what);
    }
    let same_versions = |doc: &VaultDocument, plain: &VaultDocument, from: usize| {
        let versions = |doc: &VaultDocument, from: usize| {
            let looks = random::looks(doc, &entry).into_iter();
            looks.skip(from).collect::<Vec<_>>()
        };
        // A merge can put a version in front that is in the list already. The
        // entry with the edit has each of them once, in its place.
        let mut once = Vec::new();
        for version in versions(plain, from).into_iter().rev() {
            if !once.contains(&version) {
                once.push(version);
            }
        }
        once.reverse();
        let without_times = |looks: Vec<random::Look>| {
            let looks = looks.into_iter().map(random::Look::without_times);
            looks.collect::<Vec<_>>()
        };
        let (now, expected) = (without_times(versions(doc, 1)), without_times(once));
        assert_eq!(now.len(), expected.len(), "{what}: how many versions");
        for (now, expected) in now.iter().zip(&expected) {
            assert_eq!(now.differs_in(expected), [""; 0], "{what}: a version");
        }
    };
    // In the Trash nothing can be changed.
    if tries_again && !expected.was_in_trash {
        bench.type_and_save(&mut editing, |it| it.notes = "again".into());
        same_versions(&bench.doc, &plain, 0);
        // And something else happens after that. A merge leaves the files of
        // earlier versions behind for now.
        if !edit_name.contains("file") && !other.contains("sync") {
            for vault in [&mut bench.doc, &mut plain] {
                a_sync_comes(vault, |theirs| {
                    theirs.change_entry_later(&entry, |it| it.url = "https://theirs".into());
                });
            }
            expected = plain.held(&entry).expect("the entry");
        }
    }
    bench.doc.discard_editing(&mut editing).expect("it works");
    assert!(bench.doc.unsaved.is_empty(), "{what}: a copy is left");
    let now = bench.doc.held(&entry).expect("the entry");
    random::assert_same(&now, &expected, &what);
    same_versions(&bench.doc, &plain, 1);
}

impl Bench {
    /// The editor shows the entry as the vault has it, somebody changes that,
    /// and it gets into the vault and not into the file.
    fn type_and_save(&mut self, editing: &mut Editing, change: impl FnOnce(&mut EntryDraft)) {
        let opened = self.doc.open_entry(&self.entry).expect("the entry");
        let mut mine = opened.fields().clone();
        change(&mut mine);
        let folder = opened.group_id();
        let saved = self.doc.save_editing(editing, &mine, folder, None, false);
        let saved = saved.expect("it can be saved");
        assert!(matches!(saved, EditOutcome::Done(_)), "{saved:?}");
    }
}

impl VaultDocument {
    /// The copy of the vault on another device: it has everything but the
    /// edits that are not in the file.
    pub(crate) fn copy_without_unsaved_edits(&self) -> VaultDocument {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut copy = VaultDocument::new(self.database.clone(), snapshot, "pw".into(), None);
        for (id, edit) in &self.unsaved {
            match &edit.without {
                Some(without) => copy.put(id, without, &edit.earlier()),
                None => copy.remove_entry(id),
            }
        }
        copy.refresh_snapshot();
        copy
    }

    /// Somebody changes the entry there, ten seconds after its last change
    /// here. A merge does not believe a time that is much later.
    pub(crate) fn change_entry_later(
        &mut self,
        entry_id: &str,
        change: impl FnOnce(&mut EntryDraft),
    ) {
        let id = self.entry_id(entry_id).expect("the entry");
        let time = |document: &Self| {
            let entry = document.database.entry(id).expect("the entry");
            entry.times.last_modification.expect("a time")
        };
        let before = time(self);
        self.change_entry(entry_id, change).expect("the entry");
        let later = before.max(time(self)) + chrono::TimeDelta::seconds(10);
        let mut entry = self.database.entry_mut(id).expect("the entry");
        entry.times.last_modification = Some(later);
        self.refresh_snapshot();
    }
}

impl Bench {
    /// The entry has had these passwords, each for a while, and the vault keeps
    /// this many versions.
    fn with_versions(passwords: &[&str], limit: isize) -> Self {
        let mut bench = bench();
        bench.doc.database.meta.history_max_items = Some(limit);
        bench.doc.refresh_snapshot();
        for password in passwords {
            bench.elsewhere(|it| it.password = Zeroizing::new((*password).into()));
        }
        bench.doc.note_in_file(bench.doc.generation());
        bench
    }

    fn earlier(&self) -> Vec<String> {
        self.passwords().1
    }

    fn delete_version(&mut self, password: &str) {
        let id = self.doc.entry_id(&self.entry).expect("the entry");
        let mut entry = self.doc.database.entry_mut(id).expect("the entry");
        let versions: Vec<Entry> = random::versions(&entry.history).cloned().collect();
        entry.history = None;
        for version in versions.into_iter().rev() {
            if version.get_password() != Some(password) {
                random::add_version(&mut entry.history, version);
            }
        }
        self.doc.refresh_snapshot();
    }
}

/// The vault has no room for the oldest version while there is one more because
/// of an edit. An edit that never happened costs none.
#[test]
fn a_version_only_the_edit_has_pushed_out_comes_back() {
    let mut bench = Bench::with_versions(&["b", "c", "d"], 3);
    let before = (bench.entry(), bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    for password in ["first", "second"] {
        bench.save(&mut editing, password);
        assert_eq!(bench.earlier(), ["d", "c", "b"]);
    }
    bench.give_up(&mut editing);
    assert_eq!(bench.earlier(), ["c", "b", "in the file"]);
    assert!(before == (bench.entry(), bench.doc.generation()));
    assert!(bench.doc.is_in_file());
}

/// The same edit, and then something happens to the entry that would have
/// pushed that version out as well.
#[test]
fn a_version_the_vault_has_no_room_for_stays_away() {
    let star: fn(&mut Bench) = Bench::star;
    let merge: fn(&mut Bench) = |bench| bench.merge(|it| it.tags.push("theirs".into()));
    let move_it: fn(&mut Bench) = |bench| {
        let other = bench.folder_called("Other");
        bench
            .doc
            .move_entry(&bench.entry, &other)
            .expect("the entry");
    };
    for happens in [star, merge, move_it] {
        let mut bench = Bench::with_versions(&["b", "c", "d"], 3);
        let numbers = bench.doc.generation();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "mine");
        happens(&mut bench);
        bench.give_up(&mut editing);
        assert_eq!(bench.earlier(), ["d", "c", "b"]);
        assert!(bench.doc.generation() > numbers, "that state is a new one");
        assert!(!bench.doc.is_in_file());
    }
}

/// The oldest one is not there twice when there is room for it again.
#[test]
fn a_version_that_was_pushed_out_comes_back_once() {
    for is_tried_again in [true, false] {
        let mut bench = Bench::with_versions(&["b", "c"], 2);
        let oldest = random::versions(&bench.entry().history).last().cloned();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "mine");
        assert_eq!(bench.earlier(), ["c", "b"]);
        if is_tried_again {
            bench.doc.database.meta.history_max_items = Some(9);
            bench.doc.refresh_snapshot();
            bench.save(&mut editing, "again");
        } else {
            let mut merged = Database::clone(&bench.doc.database);
            merged.meta.history_max_items = Some(9);
            let id = bench.doc.entry_id(&bench.entry).expect("the entry");
            let mut entry = merged.entry_mut(id).expect("the entry");
            let others: Vec<Entry> = random::versions(&entry.history).cloned().collect();
            entry.history = None;
            random::add_version(&mut entry.history, oldest.expect("a version"));
            for version in others.into_iter().rev() {
                random::add_version(&mut entry.history, version);
            }
            let merged = DecodedDatabase::new(merged, bench.doc.known_icons());
            bench.doc.replace_database(merged);
        }
        bench.give_up(&mut editing);
        let earlier = bench.earlier();
        assert_eq!(
            earlier,
            ["b", "in the file"],
            "tried again: {is_tried_again}"
        );
    }
}

/// A file and an icon tell two versions of the same second apart.
#[test]
fn versions_of_one_second_can_differ_in_a_file_or_the_icon() {
    let bench = Bench::with_versions(&["b"], 5);
    let looked_at = bench.doc.look_at(&bench.entry, &mut Contents::default());
    let (_, versions) = looked_at.expect("the entry");
    let one = versions[0].clone();
    assert!(one == versions[0]);
    let mut with_file = one.clone();
    with_file.files.push(file("key.pem", "key"));
    assert!(one != with_file);
    let mut with_icon = one.clone();
    let mut database = Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_icon_builtin(30);
    with_icon.entry = with_icon.with_the_numbers_of(Entry::clone(&entry));
    assert!(one != with_icon);
}

/// Another device keeps fewer versions, or somebody has deleted one there.
#[test]
fn giving_up_brings_back_no_version_that_is_gone_anyway() {
    let mut bench = Bench::with_versions(&["b", "c", "d"], 5);
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    assert_eq!(bench.earlier(), ["d", "c", "b", "in the file"]);
    bench.delete_version("c");
    bench.doc.database.meta.history_max_items = Some(2);
    bench.doc.refresh_snapshot();
    bench.give_up(&mut editing);
    assert_eq!(bench.earlier(), ["b", "in the file"]);
    assert!(!bench.doc.is_in_file());
}

/// The version a try has made is one that something else would have made by
/// now. So it is gone as well once somebody has deleted it.
#[test]
fn a_version_of_a_try_can_be_deleted_too() {
    let mut bench = Bench::with_versions(&["b"], 5);
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    bench.star();
    assert_eq!(bench.earlier(), ["mine", "b", "in the file"]);
    bench.delete_version("b");
    bench.give_up(&mut editing);
    assert_eq!(bench.earlier(), ["in the file"]);
}

/// Other programs move an entry and keep no version of how it was.
#[test]
fn what_makes_no_version_makes_none_without_the_edit() {
    let mut bench = Bench::with_versions(&["b"], 5);
    let other = bench.folder_called("Other");
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let folder = crate::keepass::document::find_group_id(&bench.doc.database, &other);
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry
        .move_to(folder.expect("the folder"))
        .expect("it is there");
    let later = entry.times.location_changed;
    entry.times.location_changed = later.map(|it| it + chrono::TimeDelta::seconds(9));
    bench.doc.refresh_snapshot();
    bench.give_up(&mut editing);
    assert_eq!(bench.earlier(), ["in the file"]);
    assert_eq!(bench.group_of_entry(), other);
}

/// The edit has moved the entry as well, and something else was put over what
/// was typed. The next version says the same with the edit and without it, and
/// for an editor that has never shown what was typed it stays, but once.
#[test]
fn a_version_does_not_stay_twice_because_the_edit_has_moved_the_entry() {
    for is_deleted in [false, true] {
        let mut bench = bench();
        let mut stay = vec!["theirs", "mine", "in the file"];
        let other = bench.folder_called("Other");
        let mut first = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.try_to_save(&mut first, &named("Mail", "mine"), &other);
        if is_deleted {
            // It comes from another folder then, and there is one more version
            // with the edit and one without it.
            bench.doc.delete_entry(&bench.entry).expect("it goes");
            stay.extend(["mine", "in the file"]);
        }
        bench.elsewhere(|it| it.password = Zeroizing::new("theirs".into()));
        bench.star();
        let mut second = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.give_up(&mut second);
        let (_, versions) = bench.passwords();
        assert_eq!(versions, stay);
    }
}

/// The list is full, and the version that the try has made leaves no room for the
/// oldest one. That is not lost, whenever the vault looks at its limit.
#[test]
fn a_try_keeps_the_version_there_was_no_room_for() {
    let mut bench = bench();
    bench.star();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    let mut edit = bench.doc.unsaved[&bench.entry].clone();
    let earlier = edit.earlier();
    assert_eq!(earlier.len(), 1);
    let looked_at = bench.doc.look_at(&bench.entry, &mut Contents::default());
    let (with, mut versions) = looked_at.expect("the entry");
    versions.truncate(1);
    edit.is_tried_again(edit.generation, with, versions);
    assert!(edit.earlier() == earlier, "it comes back with giving up");
}

/// Another device moves the entry into the folder where the edit has put it.
/// Its time tells the one move from the other.
#[test]
fn a_move_into_the_folder_of_the_edit_stays_when_that_is_given_up() {
    let mut bench = bench();
    let other = bench.folder_called("Other");
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.try_to_save(&mut editing, &named("Mail", "in the file"), &other);
    bench.merge(|it| {
        let moved = it.times.location_changed;
        it.times.location_changed = moved.map(|it| it + chrono::TimeDelta::hours(1));
        it.tags.push("theirs".into());
    });
    bench.give_up(&mut editing);
    assert_eq!(bench.group_of_entry(), other);
}

/// The first change of an entry trims it if it has more versions than the vault
/// keeps. That is no part of the edit, so giving up is no way back. Nobody looks
/// at another entry.
#[test]
fn an_entry_that_is_trimmed_makes_a_new_state() {
    for is_this_one in [true, false] {
        an_entry_is_trimmed(is_this_one);
    }
}

fn an_entry_is_trimmed(is_this_one: bool) {
    let mut bench = bench();
    let other = bench.doc.create_entry(&bench.folder, &named("Other", ""));
    let mut other = other.expect("an entry");
    if is_this_one {
        other.clone_from(&bench.entry);
    }
    for notes in ["a", "b", "c"] {
        let changed = bench.doc.change_entry(&other, |it| it.notes = notes.into());
        changed.expect("the entry");
    }
    let mut database = Database::clone(&bench.doc.database);
    database.meta.history_max_items = Some(2);
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    bench.doc = VaultDocument::new(database, snapshot, "pw".into(), None);
    assert!(bench.doc.is_in_file());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    bench.give_up(&mut editing);
    let has_all = random::looks(&bench.doc, &other).len() == 4;
    assert_eq!(has_all, !is_this_one);
    assert_eq!(bench.doc.is_in_file(), has_all);
}

/// An edit is given up while a save writes it, and the next one is made before
/// that save ends. The file has the first one then, whatever the vault says.
#[test]
fn a_save_says_only_what_it_has_written() {
    for is_typed_back in [false, true] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let before = bench.doc.generation();
        bench.save(&mut editing, "first");
        let (written, payload) = (bench.doc.generation(), bench.doc.save_payload());
        if is_typed_back {
            bench.save(&mut editing, "in the file");
        } else {
            bench.give_up(&mut editing);
        }
        assert_eq!(bench.doc.generation(), before, "it is what it was");
        assert!(bench.doc.is_in_file(), "until the save ends");
        bench.save(&mut editing, "second");
        let path = bench.disk.path().join("work.kdbx");
        payload.save_to(&path).expect("it is saved");
        bench.doc.note_in_file(written);
        bench.doc.settle_editing(&mut editing);
        assert!(!bench.doc.is_in_file(), "the file has the first one");
        assert!(editing.is_unsaved());
        bench.give_up(&mut editing);
        assert!(!bench.doc.is_in_file(), "it still has the first one");
        let file = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
        let password = file.password_for_entry(&bench.entry).expect("a password");
        assert_eq!(password.as_str(), "first");
        bench.doc.note_in_file(bench.doc.generation());
        assert!(bench.doc.is_in_file(), "until it is written once more");
    }
}

/// A sync gives the files other numbers, and by then the number of one that
/// only a pushed out version has belongs to the file of another entry.
#[test]
fn a_version_keeps_its_own_file() {
    let mut bench = Bench::with_versions(&[], 1);
    let entry = bench.entry.clone();
    let mut editing = bench.doc.edit_entry(&entry).expect("the entry");
    bench.save_files(&mut editing, &[file("old.txt", "old")]);
    bench.settle(&mut editing);
    bench.save_files(&mut editing, &[]);
    bench.settle(&mut editing);
    assert_eq!(bench.versions(), 1);
    bench.save(&mut editing, "mine");
    let other = named("Other", "");
    let other = EntryDraft {
        files: vec![file("other.txt", "other")],
        ..other
    };
    let numbers = random::with_other_numbers(Database::clone(&bench.doc.database));
    let numbers = DecodedDatabase::new(numbers, bench.doc.known_icons());
    bench.doc.replace_database(numbers);
    let created = bench.doc.create_entry(&bench.folder, &other);
    created.expect("an entry");
    bench.give_up(&mut editing);
    let looks = random::looks(&bench.doc, &entry);
    assert_eq!(looks.len(), 2);
    assert!(looks[0].has_no_file("old.txt"));
    assert!(looks[1].has_file("old.txt", b"old"));
}

/// Two devices change the entry in the same second, here with an edit no file
/// has. Without the edit it is the change of the other one, with its time, or
/// a third copy that is older would win over it later.
#[test]
fn a_change_of_the_same_second_keeps_its_time() {
    // The other one can have the entry as it was here before the edit.
    for theirs in ["theirs", "in the file"] {
        let mut bench = bench();
        let other = bench.folder_called("Other");
        let folder = bench.group_of_entry();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.try_to_save(&mut editing, &named("Mail", "mine"), &other);
        let times = bench.entry().times;
        let mut merged = Database::clone(&bench.doc.database);
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let mut entry = merged.entry_mut(id).expect("the entry");
        let mut lost = Entry::clone(&entry);
        lost.history = None;
        lost.times.last_modification = Some(Times::epoch());
        random::add_version(&mut entry.history, lost);
        entry.set_protected(fields::PASSWORD, theirs);
        let home = crate::keepass::document::find_group_id(&bench.doc.database, &folder);
        entry
            .move_to(home.expect("the folder"))
            .expect("it is there");
        let merged = DecodedDatabase::new(merged, bench.doc.known_icons());
        bench.doc.replace_database(merged);
        bench.give_up(&mut editing);
        assert_eq!(bench.passwords().0, theirs);
        assert_eq!(bench.group_of_entry(), folder);
        assert!(bench.entry().times == times);
    }
}

/// The entry is changed outside the editor, and then a sync is put over it.
/// What it was in between is an earlier version also without the edit.
#[test]
fn what_a_sync_was_put_over_stays_a_version() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    bench.elsewhere(|it| it.notes = "here".into());
    bench.merge(|it| it.set_unprotected(fields::NOTES, "theirs"));
    bench.give_up(&mut editing);
    let entry = bench.entry();
    let notes = |entry: &Entry| entry.get(fields::NOTES).unwrap_or_default().to_string();
    let earlier: Vec<_> = random::versions(&entry.history).map(notes).collect();
    assert_eq!(notes(&entry), "theirs");
    assert_eq!(earlier, ["here", ""]);
}

/// The save has got through, but by then something else has moved the entry or
/// replaced one of its files. The editor says so instead of "in the file".
#[test]
fn a_folder_or_a_file_that_was_replaced_is_not_in_the_file() {
    for is_moved in [true, false] {
        let mut bench = bench();
        let other = bench.folder_called("Other");
        let mut editing = Editing::default();
        let folder = bench.folder.clone();
        let mut mine = named("New", "mine");
        mine.files = vec![file("key.pem", "mine")];
        bench.try_to_save(&mut editing, &mine, &folder);
        let entry = editing.in_vault().expect("the entry").entry_id();
        let entry = entry.to_string();
        if is_moved {
            bench.doc.move_entry(&entry, &other).expect("the entry");
        } else {
            let theirs = file("key.pem", "theirs");
            let changed = bench.doc.change_entry(&entry, |it| it.files = vec![theirs]);
            changed.expect("the entry");
        }
        bench.settle(&mut editing);
        assert!(!editing.is_unsaved());
        assert!(editing.is_replaced(), "is moved: {is_moved}");
    }
}

/// The same with a file that was in the file before: this editor has taken it
/// away or replaced it, and then somebody else does the other.
#[test]
fn a_file_that_two_have_changed_is_not_in_the_file() {
    let (mine, old) = (file("key.pem", "mine"), file("key.pem", "old"));
    for (mine, theirs) in [(None, Some(file("key.pem", "theirs"))), (Some(mine), None)] {
        let mut bench = bench();
        bench.elsewhere(|it| it.files = vec![old.clone()]);
        bench.doc.note_in_file(bench.doc.generation());
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save_files(&mut editing, &Vec::from_iter(mine));
        bench.elsewhere(|it| it.files = Vec::from_iter(theirs));
        bench.settle(&mut editing);
        assert!(!editing.is_unsaved());
        assert!(editing.is_replaced());
        // So what was done about it counts as a change again.
        let counts = editing.in_file().expect("the entry").fields();
        assert!(counts.files == [old.clone()]);
    }
}

/// All the versions of an entry can have the same large file. It is in memory
/// once for all of them.
#[test]
fn the_same_contents_are_held_once() {
    let mut bench = Bench::with_versions(&["b"], 100);
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let large = file("large.bin", "large");
    bench.save_files(&mut editing, std::slice::from_ref(&large));
    bench.settle(&mut editing);
    for password in ["c", "d"] {
        bench.elsewhere(|it| it.password = Zeroizing::new(password.into()));
    }
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save_files(&mut editing, &[]);
    bench.star();
    bench.save_files(&mut editing, &[large, file("small.txt", "small")]);
    bench.star();
    let edit = bench.doc.unsaved.get(&bench.entry).expect("the edit");
    assert!(edit.files().count() > 6);
    let places: std::collections::BTreeSet<_> = edit.files().map(EntryFile::place).collect();
    assert_eq!(places.len(), 2, "two contents");
}

/// Something else changes the entry between two tries, and the second try has
/// nothing new to write. The version without the edit is then as old as that
/// change, and the entry has to be newer.
#[test]
fn an_entry_is_newer_than_its_version_without_the_edit() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    bench.star();
    bench.save(&mut editing, "mine");
    // One from before the star.
    let earlier = vec!["in the file".into(); 2];
    assert_eq!(bench.passwords(), ("mine".into(), earlier));
    bench.no_two_states_have_one_time();
}

/// Two devices, and the clock of the other one is ahead: by the time of the
/// last change, or by that of the last move.
const AHEAD: [(i64, i64); 3] = [(300, 5), (5, 300), (300, 300)];

type When = (Option<chrono::NaiveDateTime>, Option<chrono::NaiveDateTime>);

/// Of the two times a move writes both and a change the first. A merge drops
/// what is older than another copy without a question, so neither goes back.
fn assert_dated_after(before: &(String, When), now: &(String, When), what: &str) {
    let ((was_in, was), (is_in, is)) = (before, now);
    assert!(
        is.0 > was.0,
        "{what}: the change is older than the last one"
    );
    assert!(is.1 >= was.1, "{what}: the last move goes back");
    if was_in != is_in {
        assert!(is.1 > was.1, "{what}: the move is older than the last one");
    }
}

fn put_ahead(times: &mut Times, change: i64, moved: i64) {
    let ahead = |seconds| Some(Times::now() + chrono::TimeDelta::seconds(seconds));
    times.last_modification = ahead(change);
    times.location_changed = ahead(moved);
}

impl Bench {
    /// The other device has changed and moved the entry, and that is in the
    /// file here.
    fn entry_is_ahead(&mut self, change: i64, moved: i64) {
        let id = self.doc.entry_id(&self.entry).expect("the entry");
        let mut entry = self.doc.database.entry_mut(id).expect("the entry");
        put_ahead(&mut entry.times, change, moved);
        self.doc.refresh_snapshot();
        self.doc.note_in_file(self.doc.generation());
    }
}

#[test]
fn every_change_of_an_entry_is_later_than_the_one_before() {
    let when = |bench: &Bench| {
        let times = bench.entry().times;
        let when = (times.last_modification, times.location_changed);
        (bench.group_of_entry(), when)
    };
    let of_the_entry = |name: &str| {
        let is_none =
            name == "nothing" || name.contains("folder") || name.contains("another entry");
        !is_none && !name.contains("sync")
    };
    let elsewhere = EVERYTHING_ELSE.into_iter().filter(|it| of_the_entry(it.0));
    let more: [Other; 4] = [
        ("back from the Trash", |vault, entry, _| {
            vault.restore_entry(entry).expect("the entry");
        }),
        ("an edit", |vault, entry, _| {
            save_as(vault, entry, "mine", None);
        }),
        ("an edit with another folder", |vault, entry, other| {
            save_as(vault, entry, "mine", Some(other));
        }),
        (
            "an edit that is given up but for its folder",
            |vault, entry, other| {
                let mut editing = save_as(vault, entry, "mine", Some(other));
                let folder = work(vault);
                vault.delete_group(&folder).expect("the folder");
                let given_up = vault.discard_editing(&mut editing);
                assert!(matches!(given_up, Ok(GivenUp::ButTheFolder)));
            },
        ),
    ];
    for (name, happens) in elsewhere.chain(more) {
        for (change, moved) in AHEAD {
            let mut bench = bench();
            let other = bench.folder_called("Other");
            bench.elsewhere(|it| it.custom_fields.push(portal("in the file", false)));
            if name.starts_with("back from") {
                bench.doc.delete_entry(&bench.entry).expect("the entry");
            }
            bench.entry_is_ahead(change, moved);
            let before = when(&bench);
            happens(&mut bench.doc, &bench.entry, &other);
            let what = format!("{name}, {change} and {moved} seconds ahead");
            assert_dated_after(&before, &when(&bench), &what);
        }
    }
}

fn save_as(
    vault: &mut VaultDocument,
    entry: &str,
    password: &str,
    folder: Option<&str>,
) -> Editing {
    let mut editing = vault.edit_entry(entry).expect("the entry");
    let folder = folder.map_or_else(|| work(vault), String::from);
    let saved = vault.save_editing(&mut editing, &named("Mail", password), &folder, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    editing
}

/// All that stays of the entry is this time.
#[test]
fn an_entry_goes_for_good_later_than_it_was_changed_or_moved() {
    for (change, moved) in AHEAD {
        let mut bench = bench();
        bench.entry_is_ahead(change, moved);
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let times = bench.entry().times;
        let gone = bench.doc.delete_entry_permanent(&bench.entry);
        gone.expect("the entry");
        let deleted = bench.doc.database.deleted_objects[&id.uuid()];
        assert!(deleted > times.last_modification.max(times.location_changed));
    }
}

#[test]
fn every_change_of_a_folder_is_later_than_the_one_before() {
    let changes: [Other; 4] = [
        ("a name", |vault, folder, _| {
            vault.rename_group(folder, "Home").expect("the folder");
        }),
        ("a move", |vault, folder, other| {
            vault.move_group(folder, other).expect("the folder");
        }),
        ("into the Trash", |vault, folder, _| {
            vault.delete_group(folder).expect("the folder");
        }),
        ("back from the Trash", |vault, folder, _| {
            vault.restore_group(folder).expect("the folder");
        }),
    ];
    for (name, happens) in changes {
        for (change, moved) in AHEAD {
            let mut bench = bench();
            let other = bench.folder_called("Other");
            let id = crate::keepass::document::find_group_id(&bench.doc.database, &bench.folder);
            let id = id.expect("the folder");
            let when = |bench: &Bench| {
                let folder = bench.doc.database.group(id).expect("the folder");
                let parent = folder.parent().expect("a folder above").id().to_string();
                let times = &folder.times;
                (parent, (times.last_modification, times.location_changed))
            };
            if name.starts_with("back from") {
                bench.doc.delete_group(&bench.folder).expect("the folder");
            }
            let mut folder = bench.doc.database.group_mut(id).expect("the folder");
            put_ahead(&mut folder.times, change, moved);
            bench.doc.refresh_snapshot();
            let before = when(&bench);
            happens(&mut bench.doc, &bench.folder, &other);
            let what = format!("{name}, {change} and {moved} seconds ahead");
            assert_dated_after(&before, &when(&bench), &what);
        }
    }
}

/// A merge up to 0.9.5 could leave a version in the list twice. When the vault
/// has no room for one more, a second copy goes and not the oldest version, so
/// what an edit pushes out is somewhere in the middle. It goes back there, or
/// the vault would be another one than the file has.
#[test]
fn a_second_copy_that_was_pushed_out_comes_back_to_its_place() {
    let past = ["in the file", "b", "c", "d"];
    for (twice, place) in [(1, 1), (1, 3), (0, 2), (2, 0)] {
        for (tries, changes) in [(1, 0), (2, 0), (1, 1)] {
            let mut bench = Bench::with_versions(&past[1..], 4);
            bench.has_twice(twice, place);
            let without = Database::clone(&bench.doc.database);
            assert!(bench.doc.is_in_file());

            let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
            for number in 0..tries {
                bench.save(&mut editing, &format!("mine {number}"));
            }
            for _ in 0..changes {
                bench.star();
            }
            bench.give_up(&mut editing);

            let snapshot = VaultSnapshot::new(VaultGroup::default());
            let mut plain = VaultDocument::new(without, snapshot, "pw".into(), None);
            for _ in 0..changes {
                plain.toggle_starred(&bench.entry).expect("the entry");
            }
            let looks = |doc: &VaultDocument| -> Vec<random::Look> {
                let looks = random::looks(doc, &bench.entry).into_iter();
                looks.map(random::Look::without_times).collect()
            };
            let (now, expected) = (looks(&bench.doc), looks(&plain));
            assert!(now == expected, "{twice} at {place}, {tries} tries");
            assert_eq!(bench.doc.is_in_file(), changes == 0);
        }
    }
}

/// KeePass leaves files unprotected. One that comes back when the edit is given
/// up is as it was: a merge takes the two for different files.
#[test]
fn a_file_that_comes_back_is_no_more_protected_than_it_was() {
    for is_typed_back in [true, false] {
        let mut bench = bench();
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        let contents = keepass::db::Value::unprotected(b"hers".to_vec());
        entry.add_attachment("hers.txt", contents);
        bench.doc.refresh_snapshot();
        bench.elsewhere(|it| it.notes = "one version".into());
        bench.doc.note_in_file(bench.doc.generation());
        let before = random::looks(&bench.doc, &bench.entry);

        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save_files(&mut editing, &[]);
        // The same one is chosen from the disk, and is a new file.
        bench.save_files(&mut editing, &[file("hers.txt", "hers")]);
        if !is_typed_back {
            bench.save_files(&mut editing, &[file("other.txt", "other")]);
            bench.give_up(&mut editing);
        }
        assert!(bench.doc.is_in_file(), "typed back: {is_typed_back}");
        assert!(random::looks(&bench.doc, &bench.entry) == before);
    }
}

/// Another program has written the vault, and left the files unprotected. The
/// edit has not touched them, so giving it up doesn't either.
#[test]
fn a_file_the_edit_has_not_touched_stays_as_it_is() {
    let mut bench = bench();
    bench.elsewhere(|it| it.files = vec![file("hers.txt", "hers")]);
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    let mut mine = editing.in_vault().expect("opened").fields().clone();
    mine.password = Zeroizing::new("mine".into());
    let folder = bench.folder.clone();
    let saved = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    let is_protected = |bench: &Bench| {
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let entry = bench.doc.database.entry(id).expect("the entry");
        let file = entry.attachment_by_name("hers.txt").expect("the file");
        file.data.is_protected()
    };
    assert!(is_protected(&bench));

    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry.remove_attachment_by_name("hers.txt");
    let contents = keepass::db::Value::unprotected(b"hers".to_vec());
    entry.add_attachment("hers.txt", contents);
    bench.doc.refresh_snapshot();
    bench.give_up(&mut editing);
    assert_eq!(bench.passwords().0, "in the file");
    assert!(!is_protected(&bench));
}

/// The version there was no room for comes back with its own file, and not with
/// the same one that is protected.
#[test]
fn a_version_comes_back_with_its_file_unprotected() {
    let mut bench = bench();
    bench.doc.database.meta.history_max_items = Some(1);
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    let contents = keepass::db::Value::unprotected(b"hers".to_vec());
    entry.add_attachment("hers.txt", contents);
    bench.doc.refresh_snapshot();
    bench.elsewhere(|it| it.files.clear());
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    let contents = keepass::db::Value::protected(b"hers".to_vec());
    entry.add_attachment("hers.txt", contents);
    bench.doc.refresh_snapshot();
    bench.doc.note_in_file(bench.doc.generation());
    let before = random::looks(&bench.doc, &bench.entry);
    assert_eq!(before.len(), 2);

    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    assert_eq!(bench.versions(), 1, "there is room for one");
    bench.give_up(&mut editing);
    assert!(random::looks(&bench.doc, &bench.entry) == before);
    assert!(bench.doc.is_in_file());
}

/// Of a version that is in the list twice, the vault keeps the newer place. So
/// that is the one that is gone when somebody has deleted it.
#[test]
fn a_version_there_was_twice_can_be_deleted_too() {
    let mut bench = Bench::with_versions(&["b", "c", "d"], 3);
    bench.has_twice(2, 2);
    assert_eq!(bench.earlier(), ["c", "c", "b", "in the file"]);
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    assert_eq!(bench.earlier(), ["d", "c", "b"]);
    bench.delete_version("c");
    bench.give_up(&mut editing);
    assert_eq!(bench.earlier(), ["b", "in the file"]);
}

/// A merge that somebody had to decide has left a version that says what the
/// entry does and has the time zero. If the entry becomes a version once more,
/// that is another one.
#[test]
fn a_version_there_was_already_is_none_of_the_entry_now() {
    let mut bench = bench();
    let id = bench.doc.entry_id(&bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    let mut lost = Entry::clone(&entry);
    lost.times.last_modification = Some(Times::epoch());
    entry.history = Some(history::history_of(vec![lost.clone()]));
    bench.doc.refresh_snapshot();
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "mine");
    assert_eq!(bench.versions(), 2);
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry.history = Some(history::history_of(vec![lost]));
    bench.doc.refresh_snapshot();
    bench.star();
    bench.give_up(&mut editing);
    assert_eq!(bench.earlier(), ["in the file", "in the file"]);
    bench.no_two_states_have_one_time();
}

/// The vault gets its number back only if the entry is what it was, to the
/// last version. Two versions that have changed places are as many as before.
#[test]
fn a_number_comes_back_only_for_the_very_same_entry() {
    type Change = fn(&mut EntryMut<'_>);
    let swap: Change = |entry| {
        let mut all: Vec<Entry> = random::versions(&entry.history).rev().cloned().collect();
        all.swap(0, 1);
        entry.history = Some(history::history_of(all));
    };
    let lose_one: Change = |entry| {
        let mut all: Vec<Entry> = random::versions(&entry.history).rev().cloned().collect();
        all.remove(0);
        entry.history = Some(history::history_of(all));
    };
    let protect_the_file: Change = |entry| {
        entry.remove_attachment_by_name("hers.txt");
        let contents = keepass::db::Value::protected(b"hers".to_vec());
        entry.add_attachment("hers.txt", contents);
    };
    let nothing: Change = |_| {};
    for (what, change) in [
        ("nothing", nothing),
        ("swapped", swap),
        ("one less", lose_one),
        ("a file is protected", protect_the_file),
    ] {
        let mut bench = Bench::with_versions(&["b", "c"], 9);
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        let contents = keepass::db::Value::unprotected(b"hers".to_vec());
        entry.add_attachment("hers.txt", contents);
        bench.doc.refresh_snapshot();
        let before = bench.doc.generation();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let hers = [file("hers.txt", "hers"), file("mine.txt", "mine")];
        bench.save_files(&mut editing, &hers);
        let edit = bench.doc.unsaved[&bench.entry].clone();
        let state = edit.state_before_it(bench.doc.generation());
        let without = edit.without.clone().expect("the entry");
        bench.doc.put(&bench.entry, &without, &edit.earlier());
        change(&mut bench.doc.database.entry_mut(id).expect("the entry"));
        bench.doc.unsaved.clear();
        bench.doc.refresh_snapshot();
        let mut contents = Contents::default();
        bench.doc.can_be_back_in(&bench.entry, state, &mut contents);
        let is_back = bench.doc.generation() == before;
        assert_eq!(is_back, what == "nothing", "{what}");
    }
}

/// The limit for the list without the edit has to drop the version the vault
/// drops. So both have to agree about what a second copy is, for every part of
/// a version.
#[test]
fn a_second_copy_is_one_for_the_vault_as_well() {
    type Change = fn(&mut EntryMut<'_>);
    fn other(entry: &mut EntryMut<'_>, change: impl Fn(&mut Entry)) {
        change(&mut *entry);
    }
    let changes: [(&str, Change); 21] = [
        ("nothing", |_| {}),
        ("a field", |it| it.set_unprotected("Notes", "other")),
        ("its protection", |it| it.set_protected("Notes", "notes")),
        ("the order of the tags", |it| it.tags.reverse()),
        ("a tag", |it| it.tags.push("c".into())),
        ("the time", |it| {
            it.times.last_modification = Some(Times::epoch() + chrono::TimeDelta::days(1));
        }),
        ("no time", |it| it.times.last_modification = None),
        ("made", |it| it.times.creation = None),
        ("moved", |it| it.times.location_changed = None),
        ("looked at", |it| it.times.last_access = None),
        ("used", |it| it.times.usage_count = Some(3)),
        ("a date that is not in force", |it| {
            it.times.expiry = Some(Times::epoch());
        }),
        ("it expires", |it| {
            it.times.expires = Some(true);
            it.times.expiry = Some(Times::epoch());
        }),
        ("the icon is written out", |it| it.set_icon_builtin(0)),
        ("another icon", |it| it.set_icon_builtin(1)),
        ("a file", |it| {
            it.add_attachment("more", keepass::db::Value::unprotected(vec![1]));
        }),
        ("a protected file", |it| {
            it.remove_attachment_by_name("file");
            it.add_attachment("file", keepass::db::Value::protected(vec![1]));
        }),
        ("no address", |it| it.override_url = Some(String::new())),
        ("an address", |it| it.override_url = Some("cmd://x".into())),
        ("where it was before", |it| {
            it.previous_parent_group = Some(it.as_ref().parent().id());
        }),
        ("the quality", |it| it.quality_check = Some(false)),
    ];
    for (what, change) in changes {
        let mut bench = bench();
        bench.doc.database.meta.history_max_items = Some(2);
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        other(&mut entry, |it| it.set_unprotected("Notes", "oldest"));
        history::append(&mut entry);
        entry.set_unprotected("Notes", "notes");
        entry.tags = vec!["a".into(), "b".into()];
        entry.times.last_modification = Some(Times::epoch());
        entry.add_attachment("file", keepass::db::Value::unprotected(vec![1]));
        history::append(&mut entry);
        change(&mut entry);
        history::append(&mut entry);
        let looked_at = bench.doc.look_at(&bench.entry, &mut Contents::default());
        let (_, versions) = looked_at.expect("the entry");
        let is_a_copy = versions[1].is_a_copy_of(&versions[0]);
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        history::enforce_limit(&mut entry);
        // The oldest one stays if one of the two others was a second copy.
        let oldest = random::versions(&entry.history).last();
        let stays = oldest.and_then(|it| it.get("Notes")) == Some("oldest");
        assert_eq!(is_a_copy, stays, "{what}");
    }
}

/// Files count by their names, as extra fields do. An editor that finds another
/// file under the name of its own gives that one another name. Here nobody has
/// a file to add: there is what the entry would have without the edit.
#[test]
fn a_file_put_over_that_of_an_edit_is_all_there_is_without_it() {
    let doc = |contents: &str| file("doc.pdf", contents);
    let other = || file("other.txt", "other");
    for (was, mine, now, without) in [
        (
            vec![doc("1")],
            vec![doc("2")],
            vec![doc("3")],
            vec![doc("3")],
        ),
        (vec![doc("1")], vec![doc("2")], vec![], vec![]),
        (vec![doc("1")], vec![], vec![doc("3")], vec![doc("3")]),
        (vec![], vec![doc("2")], vec![doc("3")], vec![doc("3")]),
        (
            vec![doc("1")],
            vec![doc("2")],
            vec![doc("2"), other()],
            vec![doc("1"), other()],
        ),
    ] {
        let mut bench = bench();
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save_files(&mut editing, &was);
        bench.settle(&mut editing);
        bench.save_files(&mut editing, &mine);
        bench.elsewhere(|it| it.files.clone_from(&now));
        let is_gone = bench.doc.unsaved[&bench.entry].is_gone();
        assert_eq!(is_gone, now == without);
        bench.give_up(&mut editing);
        assert_eq!(bench.files(), without, "{was:?} {mine:?} {now:?}");
    }
}

/// A merge that somebody had to decide dates the side that has lost back to the
/// beginning of time. If a version from then says the same as the try that has
/// lost now, the two are equal, and the entry without the edit becomes a version
/// all the same.
#[test]
fn a_try_can_become_a_version_there_was_already() {
    for limit in [9, 2] {
        let mut bench = Bench::with_versions(&[], limit);
        let id = bench.doc.entry_id(&bench.entry).expect("the entry");
        let lose = |entry: &mut EntryMut<'_>| {
            let mut lost = Entry::clone(entry);
            lost.times.last_modification = Some(Times::epoch());
            random::add_version(&mut entry.history, lost);
        };
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        entry.set_protected(fields::PASSWORD, "mine");
        lose(&mut entry);
        entry.set_protected(fields::PASSWORD, "in the file");
        bench.doc.refresh_snapshot();

        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        bench.save(&mut editing, "mine");
        let mut merged = Database::clone(&bench.doc.database);
        let mut entry = merged.entry_mut(id).expect("the entry");
        lose(&mut entry);
        entry.set_protected(fields::PASSWORD, "theirs");
        history::enforce_limits(&mut merged);
        let merged = DecodedDatabase::new(merged, bench.doc.known_icons());
        bench.doc.replace_database(merged);
        bench.give_up(&mut editing);
        let (password, earlier) = bench.passwords();
        assert_eq!(password, "theirs");
        assert_eq!(earlier, ["in the file", "mine"], "of {limit}");
    }
}

/// An editor says that its save is not in the file yet only as long as the open
/// vault has what it saved. Another editor of the same entry can have put
/// something else there, also by going on with an edit nothing was left of.
#[test]
fn an_editor_that_another_one_has_saved_over_says_so() {
    let has = |title: &str, password: &str| {
        let mine = named(title, password);
        move |bench: &mut Bench, editing: &mut Editing| {
            let folder = bench.folder.clone();
            bench.try_to_save(editing, &mine, &folder);
        }
    };
    for (is_taken_back, title, password, is_there) in [
        (false, "Mail", "other", false),
        (false, "Other", "mine", true),
        (true, "Other", "in the file", false),
    ] {
        let mut bench = bench();
        let mut one = bench.doc.edit_entry(&bench.entry).expect("the entry");
        has("Mail", "mine")(&mut bench, &mut one);
        if is_taken_back {
            bench.elsewhere(|it| it.password = Zeroizing::new("in the file".into()));
        }
        let mut other = bench.doc.edit_entry(&bench.entry).expect("the entry");
        has(title, password)(&mut bench, &mut other);
        bench.doc.settle_editing(&mut one);
        assert_eq!(one.is_unsaved(), is_there, "taken back: {is_taken_back}");
        assert_eq!(one.is_replaced(), !is_there, "taken back: {is_taken_back}");
        bench.doc.settle_editing(&mut other);
        assert!(other.is_unsaved() && !other.is_replaced());
    }
}
