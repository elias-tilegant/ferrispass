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
    let (now, mut earlier) = bench.passwords();
    earlier.sort();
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
        let history = entry.history.as_mut().expect("the earlier versions");
        history.add_entry(elsewhere);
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
    for secret in ["never saved", "in the file", "Mail", "Portal"] {
        assert!(!printed.contains(secret), "{secret}: {printed}");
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
/// removed for good, an earlier state of this one may refer to nothing, and is
/// not put back.
#[test]
fn a_file_comes_back_although_another_entry_went() {
    for given_up in [false, true] {
        let mut bench = bench();
        // The earlier version would keep the contents.
        bench.doc.database.meta.history_max_items = Some(0);
        let mut editing = bench.doc.edit_entry(&bench.entry).expect("the entry");
        let contract = [file("Contract.pdf", "one")];
        bench.save_files(&mut editing, &contract);
        let folder = bench.folder.clone();
        let mut other = named("Other", "x");
        other.files = vec![file("Plan.pdf", "three")];
        if given_up {
            let mut new = Editing::default();
            bench.settle(&mut editing);
            bench.save_files(&mut editing, &[]);
            let saved = bench
                .doc
                .save_editing(&mut new, &other, &folder, None, false);
            assert!(matches!(saved, Ok(EditOutcome::Done(_))));
            bench.doc.discard_editing(&mut new).expect("given up");
        } else {
            let other = bench.doc.create_entry(&folder, &other).expect("an entry");
            bench.settle(&mut editing);
            bench.save_files(&mut editing, &[]);
            bench.doc.delete_entry_permanent(&other).expect("removed");
        }
        bench.doc.discard_editing(&mut editing).expect("given up");
        assert_eq!(bench.files(), contract);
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
    assert!(!earlier.contains(&"never saved".to_string()), "{earlier:?}");
    let trash = bench.doc.database.recycle_bin().expect("the Trash").id();
    assert_eq!(bench.group_of_entry(), trash.to_string());
    let in_file = editing.in_file().expect("the entry").fields();
    assert_eq!(in_file.password.as_str(), "in the file");
}

/// A file with other contents is another file, whatever its name is.
#[test]
fn giving_up_brings_a_file_back_next_to_a_new_one_of_that_name() {
    let mut bench = bench();
    let old = file("cert.pem", "old");
    let id = bench.entry.clone();
    let changed = bench
        .doc
        .change_entry(&id, |entry| entry.files = vec![old.clone()]);
    changed.expect("the entry");
    bench.doc.note_in_file(bench.doc.generation());
    let mut editing = bench.doc.edit_entry(&id).expect("the entry");
    bench.save_files(&mut editing, &[]);
    let theirs = file("cert.pem", "theirs");
    let changed = bench
        .doc
        .change_entry(&id, |entry| entry.files = vec![theirs.clone()]);
    changed.expect("the entry");
    bench.give_up(&mut editing);
    let files = bench.files();
    let mut contents: Vec<_> = files.iter().map(EntryFile::size).collect();
    contents.sort_unstable();
    assert_eq!(contents, [old.size(), theirs.size()]);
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
            // The move is a version of its own, as it is without an editor.
            let is_in_file = earlier.iter().all(|it| it == "in the file");
            assert!(is_in_file, "{what}: {earlier:?}");
            assert_eq!(
                earlier.is_empty(),
                is_new || (give_up && what != "move"),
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
    entry.history.get_or_insert_default().add_entry(lost);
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
    // Any folder can play the Trash and one that lies in it.
    let [north, south, west] = ["North", "South", "West"].map(&mut folder);
    let [bin, in_bin] = ["Bin", "In the bin"].map(&mut folder);
    let held = bench.doc.held(&bench.entry).expect("the entry");
    let at = |(group, was_in_trash, previous_group): (Option<GroupId>, _, _)| Held {
        group: group.expect("a folder"),
        was_in_trash,
        previous_group,
        ..held.clone()
    };
    let (here, trash) = (false, true);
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
    ] {
        let edit = Unsaved {
            without: None,
            after: at(after),
            generation: 0,
            only_change: true,
            step: None,
        };
        let place = edit.place_without(&at(before), &at(now), bin);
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
    for chosen in ["nothing", "a number", "a picture"] {
        let mut bench = bench();
        let mut editing = Editing::default();
        let folder = bench.folder.clone();
        bench.try_to_save(&mut editing, &with_icon(Some(37)), &folder);
        let id = editing
            .in_vault()
            .expect("it is there")
            .entry_id()
            .to_string();
        assert_eq!(icon_of(&bench, &id), Some(37));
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
        let before = bench.doc.generation();
        bench.try_to_save(&mut editing, &with_icon(Some(12)), &folder);
        assert_eq!(icon_of(&bench, &id), expected);
        let shown = bench.doc.snapshot().find_entry(&id).expect("the entry");
        assert_eq!(shown.standard_icon, expected);
        if chosen == "nothing" {
            assert_ne!(bench.doc.generation(), before, "it has to be written");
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
