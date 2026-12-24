use keepass::Database;
use keepass::db::fields;
use zeroize::Zeroizing;

use super::*;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::KeePassRepository;
use crate::keepass::document::{DecodedDatabase, EntryField, EntryFile};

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
            .save_editing(editing, &named("Mail", password), &folder, None)
            .expect("it is saved")
    }

    fn entry(&self) -> Entry {
        self.doc
            .held_entry(&self.entry)
            .expect("the entry")
            .entry
            .as_ref()
            .clone()
    }

    /// The password and those of the earlier versions.
    fn passwords(&self) -> (String, Vec<String>) {
        let entry = self.entry();
        let password = |entry: &Entry| entry.get_password().unwrap_or_default().to_string();
        let earlier = entry.history.as_ref().map(|history| {
            let versions = history.get_entries().iter();
            versions.map(password).collect()
        });
        (password(&entry), earlier.unwrap_or_default())
    }

    fn star(&mut self) {
        self.doc.toggle_starred(&self.entry).expect("the entry");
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
    assert_eq!(earlier, ["in the file", "third try"]);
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
    let moved = bench.doc.save_editing(&mut editing, &mine, &root, None);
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
            let saved = bench.doc.save_editing(&mut editing, &mine, &folder, None);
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

/// The numbers of files and icons can mean something else in a merged vault.
#[test]
fn nothing_is_put_back_into_a_merged_vault() {
    let mut bench = bench();
    let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
    bench.save(&mut editing, "first try");
    let merged = DecodedDatabase::new(bench.doc.database.clone(), bench.doc.known_icons());
    bench.doc.replace_database(merged);
    bench.save(&mut editing, "second try");
    assert_eq!(bench.passwords().1.len(), 2);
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
    let refused = bench.doc.save_editing(&mut editing, &twice, &folder, None);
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
    let asked = bench.doc.save_editing(&mut editing, &mine, &folder, None);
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
        .save_editing(&mut editing, &mine, &folder, Some(deleted));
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
    for (at, secret) in ["never saved", "in the file", "Mail", "Portal"]
        .into_iter()
        .enumerate()
    {
        assert!(!printed.contains(secret), "number {at}");
    }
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
        let saved = self.doc.save_editing(editing, &mine, &folder, None);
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
    let saved = bench.doc.save_editing(&mut editing, &mine, &folder, None);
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
    for way in ["removed", "given up", "with its folder"] {
        let mut bench = bench();
        // The earlier version would keep the contents.
        bench.doc.database.meta.history_max_items = Some(0);
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let contract = [file("Contract.pdf", "one")];
        bench.save_files(&mut editing, &contract);
        let folder = bench.folder.clone();
        let mut other = named("Other", "x");
        other.files = vec![file("Plan.pdf", "three")];
        if way == "given up" {
            let mut new = Editing::default();
            bench.settle(&mut editing);
            bench.save_files(&mut editing, &[]);
            let saved = bench.doc.save_editing(&mut new, &other, &folder, None);
            assert!(matches!(saved, Ok(EditOutcome::Done(_))));
            bench.doc.discard_editing(&mut new).expect("given up");
        } else {
            let root = bench.doc.database.root().id().to_string();
            let old = bench.doc.create_group(&root, "Old").expect("a folder");
            let other = bench.doc.create_entry(&old, &other).expect("an entry");
            bench.settle(&mut editing);
            bench.save_files(&mut editing, &[]);
            if way == "removed" {
                bench.doc.delete_entry_permanent(&other).expect("removed");
            } else {
                bench.doc.delete_group(&old).expect("into the trash");
                bench.doc.delete_group_permanent(&old).expect("removed");
            }
        }
        bench.doc.discard_editing(&mut editing).expect("given up");
        assert_eq!(bench.files(), contract, "{way}");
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
    let saved = bench.doc.save_editing(&mut editing, &mine, &folder, answer);
    let Ok(EditOutcome::Done(done)) = saved else {
        panic!("it comes back");
    };
    bench.entry = done.new_entry.expect("a new entry");
    assert_eq!(bench.files(), contract);
}
