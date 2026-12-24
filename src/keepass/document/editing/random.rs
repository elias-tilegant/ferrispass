//! Anything can happen between two tries of one edit, in any order. So this
//! does it at random, and compares the vault with a second one that everything
//! happens to except the edits the file never got.

use std::collections::BTreeMap;

use keepass::Database;
use keepass::db::{EntryRef, Icon};
use zeroize::Zeroizing;

use super::*;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::EntryField;
use crate::keepass::document::{DecodedDatabase, find_group_id};
use crate::keepass::merge::{self, Resolutions, Side};

const RUNS: u64 = 400;
const STEPS: usize = 40;

/// Not yet: a merge moves a version from one vault into the other and leaves
/// its files behind. Until it takes them along, a run with real merges has no
/// files.
const A_MERGE_KEEPS_FILES: bool = false;

/// Always the same numbers for the same run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }
}

struct World {
    dice: Dice,
    vault: VaultDocument,
    /// The vault as it would be without the edits that are not in the file.
    plain: VaultDocument,
    file: VaultDocument,
    /// The copy another device has. It starts as the file was last written.
    remote: VaultDocument,
    folders: Vec<String>,
    /// Whether this run has real merges.
    syncs: bool,
    editing: Editing,
    /// The entry the editor is about, once it has one.
    entry: Option<String>,
    /// Counts the values, so that each is there once.
    values: usize,
    /// Passwords the editor saved into the open vault and that no file ever
    /// had.
    never_saved: Vec<String>,
    saved: Vec<String>,
    /// Something else happened since the file was written.
    is_disturbed: bool,
    folders_were_moved: bool,
    /// The vault was merged with the other copy since then. Which side of an
    /// entry wins depends on its times, so the two vaults can differ.
    is_synced: bool,
    /// Whether the entry in the file has an open step.
    step_in_file: bool,
    done: Vec<&'static str>,
}

fn document(database: Database) -> VaultDocument {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let mut document = VaultDocument::new(database, snapshot, "pw".into(), None);
    document.refresh_snapshot();
    document.note_in_file(document.generation());
    document
}

fn a_draft(password: &str) -> EntryDraft {
    EntryDraft {
        title: "Mail".into(),
        password: Zeroizing::new(password.into()),
        ..EntryDraft::default()
    }
}

fn passwords(document: &VaultDocument, entry: &str) -> Vec<String> {
    let id = document.entry_id(entry).expect("the entry");
    let entry = document.database.entry(id).expect("the entry");
    let earlier = entry.history.iter().flat_map(|it| it.get_entries());
    let password = |entry: &Entry| entry.get_password().unwrap_or_default().to_string();
    earlier.map(password).collect()
}

/// One state of an entry, with its files by their contents: the number a file
/// has can differ between two vaults.
#[derive(PartialEq)]
struct Look {
    written: Written,
    times: Times,
    files: BTreeMap<String, Vec<u8>>,
    icon: Option<Vec<u8>>,
}

fn look(entry: &EntryRef<'_>) -> Look {
    let files = entry
        .named_attachments()
        .map(|(name, file)| (name.to_string(), file.data.get().clone()));
    Look {
        written: Written::of(entry),
        times: entry.times.clone(),
        files: files.collect(),
        icon: entry.custom_icon().map(|icon| icon.data.clone()),
    }
}

/// The entry as it is, and its earlier versions behind that.
fn looks(document: &VaultDocument, entry: &str) -> Vec<Look> {
    let Some(id) = document.entry_id(entry) else {
        return Vec::new();
    };
    let entry = document.database.entry(id).expect("the entry");
    let mut looks = vec![look(&entry)];
    let earlier = (0..).map_while(|at| entry.historical(at));
    looks.extend(earlier.map(|version| look(&version)));
    looks
}

fn names(held: &Held) -> Vec<&str> {
    held.files.iter().map(EntryFile::name).collect()
}

impl Unsaved {
    fn has_been_in(&self, folder: &str) -> bool {
        let folders = [Some(self.after.group), self.after.previous_group];
        folders.iter().flatten().any(|it| it.to_string() == folder)
    }

    fn has_restored(&self) -> bool {
        let was_in_trash = self.without.as_ref().is_some_and(|it| it.was_in_trash);
        was_in_trash && !self.after.was_in_trash
    }
}

impl World {
    fn new(run: u64) -> Self {
        let mut vault = document(Database::new());
        let root = vault.database.root().id().to_string();
        let mut folders = vec![root.clone()];
        for name in ["North", "South", "West"] {
            folders.push(vault.create_group(&root, name).expect("a folder"));
        }
        let entry = vault.create_entry(&folders[1], &a_draft("the first one"));
        let entry = entry.expect("an entry");
        let bin = vault.create_entry(&root, &a_draft("in the Trash"));
        vault
            .delete_entry(&bin.expect("an entry"))
            .expect("it goes into the Trash");
        vault.note_in_file(vault.generation());
        Self {
            dice: Dice(run),
            plain: document(vault.database.clone()),
            file: document(vault.database.clone()),
            remote: document(vault.database.clone()),
            editing: vault.edit_entry(&entry).expect("the entry"),
            entry: Some(entry),
            vault,
            folders,
            syncs: run % 2 == 1,
            values: 0,
            never_saved: Vec::new(),
            saved: Vec::new(),
            is_disturbed: false,
            folders_were_moved: false,
            is_synced: false,
            step_in_file: false,
            done: Vec::new(),
        }
    }

    fn value(&mut self, whose: &str) -> String {
        self.values += 1;
        format!("{whose} {}", self.values)
    }

    fn has_files(&self) -> bool {
        A_MERGE_KEEPS_FILES || !self.syncs
    }

    fn a_file(&mut self, whose: &str) -> EntryFile {
        let name = self.value(whose);
        let contents = Zeroizing::new(name.clone().into_bytes());
        EntryFile::new(&name, contents).expect("it is small")
    }

    /// Happens to both vaults, or to none if the one with the edit is that way
    /// already. An entry only one of them has is no error.
    fn elsewhere(&mut self, what: &'static str, change: impl Fn(&mut VaultDocument, &str)) {
        self.done.push(what);
        self.is_disturbed = true;
        let entry = self.entry.clone().unwrap_or_default();
        let generation = self.vault.generation();
        change(&mut self.vault, &entry);
        if self.vault.generation() != generation {
            change(&mut self.plain, &entry);
        }
    }

    fn the_edit(&self) -> Option<&Unsaved> {
        self.vault.unsaved.get(self.entry.as_ref()?)
    }

    /// The edit has taken the entry out of the Trash itself, or it has put it
    /// into the topmost folder, where an entry also goes from the Trash if
    /// nobody knows where it was.
    fn restoring_looks_like_the_edit(&self) -> bool {
        let Some(edit) = self.the_edit() else {
            return false;
        };
        let was_at = |folder: &str| {
            let now = self.entry.as_deref().and_then(|id| self.vault.held(id));
            let previous = now.and_then(|now| now.previous_group);
            previous.is_some_and(|it| it.to_string() == folder)
        };
        let top = &self.folders[0];
        edit.has_restored() || edit.has_been_in(top) && !was_at(top)
    }

    fn something_elsewhere(&mut self) {
        let folder = self.folders[self.dice.below(self.folders.len())].clone();
        match self.dice.below(12) {
            0 | 1 => self.elsewhere("star", |vault, entry| {
                let _ = vault.toggle_starred(entry);
            }),
            // What lies where the edit has put it counts as moved by the edit,
            // whoever else moved it there too. So nobody else does.
            2 if self.the_edit().is_none_or(|it| !it.has_been_in(&folder)) => {
                self.elsewhere("move", move |vault, entry| {
                    let _ = vault.move_entry(entry, &folder);
                });
            }
            3 => {
                let icon = self.value("icon").into_bytes();
                self.elsewhere("icon", move |vault, entry| {
                    let _ = vault.set_entry_custom_icon(entry, icon.clone());
                });
            }
            4 => self.elsewhere("into the Trash", |vault, entry| {
                let _ = vault.delete_entry(entry);
            }),
            5 if !self.restoring_looks_like_the_edit() => {
                self.elsewhere("out of the Trash", |vault, entry| {
                    let _ = vault.restore_entry(entry);
                });
            }
            6 => {
                let (value, file) = (self.value("theirs"), self.a_file("theirs"));
                let which = self.dice.below(if self.has_files() { 5 } else { 4 });
                self.elsewhere("another value", move |vault, entry| {
                    let _ = vault.change_entry(entry, |fields| match which {
                        0 => fields.password = Zeroizing::new(value.clone()),
                        1 => fields.notes = value.clone(),
                        2 => {
                            let portal = EntryField::Extra("Portal".into());
                            fields.put(&portal, None);
                        }
                        3 => {
                            for field in &mut fields.custom_fields {
                                field.protected = true;
                            }
                        }
                        _ => fields.files.push(file.clone()),
                    });
                });
            }
            7 => self.elsewhere("another entry goes for good", |vault, _| {
                let root = vault.database.root().id().to_string();
                let other = vault.create_entry(&root, &a_draft("other"));
                let gone = vault.delete_entry_permanent(&other.expect("an entry"));
                gone.expect("it goes");
            }),
            8 => {
                self.folders_were_moved = true;
                self.elsewhere("a folder goes or comes back", move |vault, _| {
                    let id = find_group_id(&vault.database, &folder);
                    let is_gone = id.is_none_or(|id| vault.is_in_trash(id));
                    let _ = if is_gone {
                        vault.restore_group(&folder)
                    } else {
                        vault.delete_group(&folder)
                    };
                });
            }
            9 if self.dice.one_in(3) => self.elsewhere("for good", |vault, entry| {
                let _ = vault.delete_entry_permanent(entry);
            }),
            // Not together with a real one: the version it adds has the time of
            // another, and a merge can't rank those.
            _ if self.syncs => self.sync(),
            _ => {
                let remote = self.value("remote");
                self.elsewhere("a merge", move |vault, entry| {
                    let mut merged = vault.database.clone();
                    if let Some(id) = vault.entry_id(entry) {
                        let mut entry = merged.entry_mut(id).expect("the entry");
                        let mut version = Entry::clone(&entry);
                        version.set_protected("Password", remote.clone());
                        entry.history.get_or_insert_default().add_entry(version);
                        entry.set_unprotected("UserName", remote.clone());
                    }
                    let merged = DecodedDatabase::new(merged, vault.known_icons());
                    vault.replace_database(merged);
                });
            }
        }
    }

    /// The other device changes something, and then the copies are merged. The
    /// file does not get the result yet.
    fn sync(&mut self) {
        self.done.push("sync");
        let value = self.value("remote");
        let folder = self.folders[self.dice.below(self.folders.len())].clone();
        let entry = self.entry.clone().unwrap_or_default();
        for _ in 0..=self.dice.below(2) {
            let remote = &mut self.remote;
            let _ = match self.dice.below(6) {
                0 => remote.toggle_starred(&entry).map(|_| ()),
                1 => remote.move_entry(&entry, &folder),
                2 => remote.delete_entry(&entry),
                3 => remote.delete_entry_permanent(&entry),
                4 => remote.change_entry(&entry, |fields| fields.username = value.clone()),
                _ => remote.change_entry(&entry, |fields| {
                    fields.password = Zeroizing::new(value.clone());
                }),
            };
        }
        let side = if self.dice.one_in(2) {
            Side::Local
        } else {
            Side::Remote
        };
        let merge = |vault: &VaultDocument| {
            let report = merge::diff(&vault.database, &self.remote.database);
            let conflicts = report.conflicts.iter();
            let picks = conflicts.map(|conflict| (conflict.id.clone(), side));
            let picks = Resolutions::for_entries(picks.collect());
            let merged =
                merge::apply_picks(&vault.database, &self.remote.database, &picks, &report);
            match merged {
                Ok(merged) => Some(DecodedDatabase::new(merged, vault.known_icons())),
                Err(error) => {
                    let error = error.to_string();
                    // Deleted here and changed there in the same second.
                    assert!(error.contains("the same modification time"), "{error}");
                    None
                }
            }
        };
        let (Some(vault), Some(plain)) = (merge(&self.vault), merge(&self.plain)) else {
            return;
        };
        self.vault.replace_database(vault);
        self.plain.replace_database(plain);
        self.is_disturbed = true;
        self.is_synced = true;
    }

    /// What somebody has typed next, on top of what the form shows.
    fn typed(&mut self) -> EntryDraft {
        let mut mine = match self.editing.in_vault() {
            Some(entry) => entry.fields().clone(),
            None => a_draft(""),
        };
        for _ in 0..=self.dice.below(3) {
            match self.dice.below(7) {
                0 | 1 => mine.password = Zeroizing::new(self.value("mine")),
                2 => mine.notes = self.value("mine"),
                3 => {
                    let field = CustomField {
                        key: "Portal".into(),
                        value: self.value("mine"),
                        protected: self.dice.one_in(2),
                    };
                    mine.custom_fields.retain(|it| it.key != field.key);
                    mine.custom_fields.push(field);
                }
                4 if self.has_files() => {
                    if mine.files.is_empty() || self.dice.one_in(2) {
                        mine.files.push(self.a_file("mine"));
                    } else {
                        mine.files.remove(0);
                    }
                }
                5 => {
                    if mine.tags.iter().any(|tag| tag == "a") {
                        mine.tags.retain(|tag| tag != "a");
                    } else {
                        mine.tags.push("a".into());
                    }
                }
                _ => {
                    // Back to what the file has.
                    if let Some(in_file) = self.editing.in_file() {
                        mine = in_file.fields().clone();
                    }
                }
            }
        }
        mine
    }

    fn save(&mut self) {
        self.done.push("save");
        let mut mine = self.typed();
        let mut folder = match self.editing.in_vault() {
            Some(entry) => entry.group_id().to_string(),
            None => self.folders[0].clone(),
        };
        if self.dice.one_in(3) {
            folder.clone_from(&self.folders[self.dice.below(self.folders.len())]);
        }
        let is_wrong = self.dice.one_in(8);
        if is_wrong {
            let twice = CustomField {
                key: "Twice".into(),
                value: "x".into(),
                protected: false,
            };
            mine.custom_fields.extend([twice.clone(), twice]);
        }
        let mut bring_back = None;
        for _ in 0..20 {
            let generation = self.vault.generation();
            let vault = self.vault.database.clone();
            let is_in_file = self.vault.is_in_file();
            let was_unsaved = self.editing.is_unsaved();
            let in_file = self.editing.in_file().map(|it| it.fields().clone());
            let replaces_one = in_file.as_ref().is_some_and(|it| !it.password.is_empty());
            let replaced = self.entry.as_ref();
            let replaced = replaced.and_then(|entry| self.vault.password_for_entry(entry));
            let saved = self.vault.save_editing(
                &mut self.editing,
                &mine,
                &folder,
                bring_back.take(),
                replaces_one,
            );
            if !matches!(saved, Ok(EditOutcome::Done(_))) {
                assert!(self.vault.database == vault, "a refused save wrote");
                assert_eq!(self.vault.generation(), generation);
                assert_eq!(self.vault.is_in_file(), is_in_file);
                assert_eq!(self.editing.is_unsaved(), was_unsaved);
            }
            match saved {
                Err(error) => {
                    let reason = matches!(
                        error,
                        MutationError::FieldNameTwice
                            | MutationError::GroupInRecycleBin
                            | MutationError::GroupNotFound
                    );
                    assert!(reason, "{error:?}");
                    return;
                }
                Ok(EditOutcome::Ask(questions)) => {
                    assert!(!is_wrong);
                    for question in questions {
                        let take_other = self.dice.one_in(2);
                        self.editing.answered(&question, take_other);
                        if !take_other {
                            continue;
                        }
                        if question.field == EntryField::Folder {
                            let other = question.theirs.expect("a folder");
                            folder = other.text.to_string();
                        } else {
                            mine.put(&question.field, question.theirs);
                        }
                    }
                }
                Ok(EditOutcome::Deleted(deleted)) => {
                    if self.dice.one_in(2) {
                        return;
                    }
                    bring_back = Some(deleted);
                }
                Ok(EditOutcome::Done(done)) => {
                    assert!(!is_wrong, "two fields of one name");
                    self.after_a_save(&mine, &done);
                    self.the_edit_is_in_the_vault(&mine, &in_file.unwrap_or_default());
                    if done.new_entry.is_none() && self.editing.in_file().is_some() {
                        self.it_is_an_earlier_one(replaced.as_deref());
                    }
                    return;
                }
            }
        }
        panic!("it never stops asking");
    }

    fn after_a_save(&mut self, mine: &EntryDraft, done: &EditDone) {
        let entry = self.editing.in_vault().expect("the entry").entry_id();
        let entry = entry.to_string();
        if done.new_entry.is_none() {
            assert_eq!(self.entry.as_ref(), Some(&entry));
        }
        let password = mine.password.to_string();
        if self.editing.is_unsaved() && password.starts_with("mine") && self.is_new(&password) {
            self.never_saved.push(password);
        }
        let is_there = self.plain.entry_id(&entry).is_some();
        self.entry = Some(entry.clone());
        self.there_are_as_many_entries(usize::from(!is_there));
        self.the_versions_were_saved();
        assert!(self.is_synced || is_there == self.editing.in_file().is_some());
        if !self.editing.is_unsaved() {
            self.it_is_as_without_the_edit();
        }
        if self.editing.is_unsaved() && is_there && !self.is_disturbed {
            // One earlier version more: the one the file has.
            let mut expected = looks(&self.plain, &entry);
            expected.truncate(10);
            let looks = looks(&self.vault, &entry);
            assert!(looks[1..] == expected[..], "not one version more");
        }
    }

    /// Everything that counted as changed was saved.
    fn the_edit_is_in_the_vault(&self, mine: &EntryDraft, in_file: &EntryDraft) {
        use EntryField::{Extra, Notes, Password};

        let saved = self.editing.in_vault().expect("the entry").fields();
        fn text(draft: &EntryDraft, field: &EntryField) -> Option<Zeroizing<String>> {
            Some(draft.value(field)?.text)
        }
        for field in [Password, Notes, Extra("Portal".into())] {
            let typed = text(mine, &field);
            // The form also shows what came from elsewhere after the last try.
            let shown = ["theirs", "remote"];
            let is_shown = |text: &Zeroizing<String>| shown.iter().any(|it| text.starts_with(it));
            if typed != text(in_file, &field) && !typed.as_ref().is_some_and(is_shown) {
                assert!(text(saved, &field) == typed, "{field:?} was typed");
            }
        }
        for file in mine.files.iter().filter(|it| !in_file.files.contains(it)) {
            let mut files = saved.files.iter();
            assert!(files.any(|it| it.value() == file.value()), "a file is lost");
        }
        let has = |draft: &EntryDraft| draft.tags.iter().any(|tag| tag == "a");
        assert!(
            has(mine) == has(in_file) || has(saved) == has(mine),
            "a tag"
        );
    }

    /// What a save has replaced can be looked up, unless it was only ever a
    /// try.
    fn it_is_an_earlier_one(&self, password: Option<&String>) {
        let entry = self.entry.as_deref().expect("the entry");
        let now = self.vault.password_for_entry(entry);
        let Some(password) = password.filter(|it| now.as_deref() != Some(it)) else {
            return;
        };
        if !self.never_saved.contains(password) {
            let versions = passwords(&self.vault, entry);
            assert!(versions.contains(password), "{password}: {versions:?}");
        }
    }

    fn give_up(&mut self) {
        self.done.push("give up");
        let was_unsaved = self.editing.is_unsaved();
        let was_new = self.editing.in_file().is_none();
        let before = self.vault.snapshot().entries_recursive().len();
        let given_up = self.vault.discard_editing(&mut self.editing);
        let given_up = given_up.expect("nothing stands in the way");
        self.the_versions_were_saved();
        let Some(entry) = self.entry.clone() else {
            return;
        };
        if was_new && was_unsaved {
            assert!(self.editing.in_vault().is_none() && self.editing.in_file().is_none());
            if self.vault.entry_id(&entry).is_some() {
                // In the Trash, because something else changed it.
                assert!(self.is_disturbed);
                assert_eq!(passwords(&self.vault, &entry), [""; 0]);
                assert!(self.vault.held(&entry).expect("the entry").was_in_trash);
                let removed = self.vault.delete_entry_permanent(&entry);
                removed.expect("it goes");
                self.vault.database.deleted_objects = self.plain.database.deleted_objects.clone();
            } else if !self.is_disturbed {
                assert!(self.vault.is_in_file());
            }
            self.entry = None;
            self.there_are_as_many_entries(0);
            return;
        }
        assert_eq!(self.editing.is_unsaved(), given_up == GivenUp::ButTheFolder);
        self.there_are_as_many_entries(0);
        assert_eq!(self.vault.snapshot().entries_recursive().len(), before);
        if given_up == GivenUp::ButTheFolder {
            assert!(self.folders_were_moved && !self.vault.is_in_file());
            return;
        }
        self.it_is_as_without_the_edit();
        if !self.is_disturbed {
            assert!(self.vault.is_in_file(), "nothing is left to be saved");
            let step = self.vault.has_open_step(&entry);
            assert_eq!(step, self.step_in_file, "the open step");
        }
    }

    fn write_the_file(&mut self) {
        self.done.push("the file is written");
        self.vault.note_in_file(self.vault.generation());
        self.vault.settle_editing(&mut self.editing);
        self.plain = document(self.vault.database.clone());
        self.file = document(self.vault.database.clone());
        self.remote = document(self.vault.database.clone());
        self.is_synced = false;
        self.is_disturbed = false;
        self.folders_were_moved = false;
        self.never_saved.clear();
        assert!(!self.editing.is_unsaved());
        let entry = self.entry.as_deref();
        if let Some(entry) = entry.filter(|it| self.vault.entry_id(it).is_some()) {
            let password = self.vault.password_for_entry(entry);
            self.saved.extend(password.map(|it| it.to_string()));
            self.saved.extend(passwords(&self.vault, entry));
        }
        self.step_in_file = entry.is_some_and(|entry| self.vault.has_open_step(entry));
        if self.dice.one_in(4)
            && let Some(entry) = entry
        {
            self.vault.finish_step(entry);
            self.step_in_file = false;
        }
    }

    fn open_again(&mut self) {
        self.done.push("open again");
        let entry = self.entry.as_deref();
        if let Some(editing) = entry.and_then(|entry| self.vault.edit_entry(entry)) {
            let was_unsaved = self.editing.is_unsaved();
            self.editing = editing;
            assert_eq!(self.editing.is_unsaved(), was_unsaved);
        } else {
            self.editing = Editing::default();
            self.entry = None;
        }
    }

    /// Whether no file ever had this password.
    fn is_new(&self, password: &str) -> bool {
        !self.saved.iter().any(|saved| saved == password)
    }

    /// No earlier password was only ever in the open vault. The one the entry
    /// has now is none, even if a version has it too.
    fn the_versions_were_saved(&self) {
        let Some(entry) = self.entry.as_deref() else {
            return;
        };
        if self.vault.entry_id(entry).is_none() {
            return;
        }
        let now = self.vault.password_for_entry(entry).unwrap_or_default();
        let versions = passwords(&self.vault, entry);
        let mut earlier = versions.iter().filter(|it| **it != *now);
        let wrong = earlier.find(|it| self.never_saved.contains(it));
        assert_eq!(wrong, None, "no file ever had it: {versions:?}");
    }

    fn there_are_as_many_entries(&self, and: usize) {
        if self.is_synced {
            let known = [&self.plain, &self.file, &self.remote];
            for entry in self.vault.snapshot().entries_recursive() {
                let is_known = known.iter().any(|it| it.entry_id(&entry.id).is_some());
                assert!(is_known || self.entry.as_ref() == Some(&entry.id));
            }
            return;
        }
        let entries = |vault: &VaultDocument| vault.snapshot().entries_recursive().len();
        assert_eq!(entries(&self.vault), entries(&self.plain) + and);
    }

    fn it_is_as_without_the_edit(&self) {
        let entry = self.entry.as_deref().unwrap_or_default();
        if self.is_synced {
            // Nothing of this editor is left that nobody else has.
            let others = [&self.plain, &self.file, &self.remote];
            let others = others.map(|it| it.held(entry));
            let Some(now) = self.vault.held(entry) else {
                return;
            };
            for (key, value) in &now.written.fields {
                let mut others = others.iter().flatten();
                let text = value.get();
                let has = |it: &Held| it.written.fields.get(key).map(|it| it.get()) == Some(text);
                assert!(others.any(has) || !text.starts_with("mine"), "{key}");
            }
            return;
        }
        // Tags have no order.
        let (Some(now), Some(plain)) = (self.vault.held(entry), self.plain.held(entry)) else {
            assert_eq!(self.vault.entry_id(entry), self.plain.entry_id(entry));
            return;
        };
        for (key, value) in &plain.written.fields {
            let now = now.written.fields.get(key).map(|value| value.get());
            assert_eq!(now, Some(value.get()), "{key}");
        }
        let sorted = |held: &Held| {
            let mut written = held.written.clone();
            written.tags.sort();
            written
        };
        assert!(sorted(&now) == sorted(&plain), "protection, tags or expiry");
        assert_eq!(names(&now), names(&plain));
        if !self.folders_were_moved {
            assert_eq!(now.group, plain.group);
            // Where it goes when it leaves the Trash. Elsewhere nobody asks.
            if plain.was_in_trash {
                assert_eq!(now.previous_group, plain.previous_group);
            }
        }
        if !self.is_disturbed {
            let (now, plain) = (looks(&self.vault, entry), looks(&self.plain, entry));
            assert!(now[0] == plain[0], "its times or its icon");
            assert_eq!(now.len(), plain.len());
            assert!(now == plain, "its versions");
        }
    }

    /// Every entry and earlier version has the icon it points to. Without it a
    /// merge would end the app.
    fn every_icon_is_there(&self) {
        let vaults = [
            ("vault", &self.vault),
            ("plain", &self.plain),
            ("file", &self.file),
            ("remote", &self.remote),
        ];
        for (name, vault) in vaults {
            let has = |entry: &EntryRef<'_>| match entry.icon() {
                Some(Icon::Custom(icon)) => vault.database.custom_icon(*icon).is_some(),
                _ => true,
            };
            for entry in vault.database.iter_all_entries() {
                let mut versions = (0..).map_while(|at| entry.historical(at));
                let lost = versions.position(|it| !has(&it));
                let is_there = has(&entry);
                assert!(is_there && lost.is_none(), "{name}: {is_there} {lost:?}");
            }
        }
    }

    /// Whatever has happened: what is said to be in the file is there.
    fn the_file_has_what_is_said(&self) {
        let Some(entry) = self.entry.as_deref() else {
            return;
        };
        let in_file = self.file.held(entry);
        if self.vault.is_in_file() {
            let is_there = looks(&self.vault, entry) == looks(&self.file, entry);
            assert!(is_there, "it is not in the file");
        }
        if self.vault.has_open_step(entry) {
            let password = |held: &Held| held.written.fields["Password"].get().clone();
            let password = in_file.as_ref().map(password).unwrap_or_default();
            assert!(password.starts_with("mine"), "the file has {password}");
        }
        if let Some(said) = self.editing.in_file()
            && self.editing.is_unsaved()
            && !self.is_disturbed
        {
            let in_file = in_file.expect("the entry").opened(entry);
            assert!(said.fields() == in_file.fields(), "not what the file has");
            assert_eq!(said.group_id(), in_file.group_id());
        }
    }
}

#[test]
fn whatever_happens_the_file_and_the_editor_agree() {
    for run in 0..RUNS {
        let mut world = World::new(run);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for _ in 0..STEPS {
                match world.dice.below(10) {
                    0..=2 => world.something_elsewhere(),
                    3..=6 => world.save(),
                    7 => world.give_up(),
                    8 => world.write_the_file(),
                    _ => world.open_again(),
                }
                world.the_file_has_what_is_said();
                world.every_icon_is_there();
            }
        }));
        if let Err(panic) = result {
            eprintln!("run {run}: {:?}", world.done);
            std::panic::resume_unwind(panic);
        }
    }
}
