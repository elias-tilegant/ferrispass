//! Whatever way text gets into an open vault, the vault has it as its file will
//! have it. What a file cannot hold is in [`crate::domain::as_in_a_file`]. The
//! names of files have a rule of their own, see `files.rs`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use keepass::Database;
use keepass::db::{Entry, fields};
use tempfile::TempDir;
use zeroize::Zeroizing;

use super::{EditOutcome, Editing, EntryDraft, VaultDocument};
use crate::domain::CustomField;
use crate::keepass::KeePassRepository;
use crate::keepass::create::create_vault;

const PASTED: &str = "one\u{b}two\u{c}three\r\nfour\0\u{1}\u{1b}\u{fffe}\u{ffff}";
const WRITTEN: &str = "one\ntwo\nthree\nfour";

/// Every text of an entry with `text` in it.
fn draft(text: &str) -> EntryDraft {
    let extra = |key: &str, protected| CustomField {
        key: format!("{key} {text}"),
        value: text.into(),
        protected,
    };
    EntryDraft {
        title: text.into(),
        username: text.into(),
        password: Zeroizing::new(text.into()),
        url: text.into(),
        notes: text.into(),
        tags: vec![text.into()],
        custom_fields: vec![extra("hidden", true), extra("shown", false)],
        ..EntryDraft::default()
    }
}

/// The same as the vault has it: what is protected keeps every character.
fn written() -> EntryDraft {
    let mut draft = draft(WRITTEN);
    draft.password = Zeroizing::new(PASTED.into());
    draft.custom_fields[0].value = PASTED.into();
    draft
}

fn texts(database: &Database) -> BTreeSet<String> {
    let of_entry = |entry: &Entry| {
        // One that is empty is the same as none.
        let fields = entry.fields.iter();
        let fields = fields.filter(|(_, value)| !value.get().is_empty());
        let fields = fields.map(|(key, value)| format!("{key} = {}", value.get()));
        fields.chain(entry.tags.clone()).collect::<Vec<_>>()
    };
    let entries = database.iter_all_entries().flat_map(|entry| {
        let history = entry.history.iter();
        let earlier = history
            .flat_map(|history| history.get_entries())
            .flat_map(of_entry);
        of_entry(&entry)
            .into_iter()
            .chain(earlier)
            .collect::<Vec<_>>()
    });
    let groups = database.iter_all_groups().map(|group| group.name.clone());
    let name = database.meta.database_name.clone();
    entries.chain(groups).chain(name).collect()
}

struct Vault {
    doc: VaultDocument,
    root: String,
    path: PathBuf,
    _folder: TempDir,
}

fn vault(name: &str) -> Vault {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("Work.kdbx");
    let doc = create_vault(&path, name, Zeroizing::new("pw".into())).expect("a vault");
    Vault {
        root: doc.snapshot().root.id.clone(),
        doc,
        path,
        _folder: folder,
    }
}

impl Vault {
    fn fields(&self, entry: &str) -> EntryDraft {
        let opened = self.doc.open_entry(entry).expect("the entry");
        opened.fields().clone()
    }

    /// The file has what the open vault has.
    fn is_as_in_its_file(&self) {
        let path: &Path = &self.path;
        self.doc.save_payload().save_to(path).expect("it is saved");
        let read = KeePassRepository::open_with_password(path, "pw").expect("it opens");
        assert_eq!(texts(read.database()), texts(self.doc.database()));
    }
}

#[test]
fn a_new_entry_is_as_in_the_file() {
    let mut vault = vault("Work");
    let new = vault.doc.create_entry(&vault.root, &draft(PASTED));
    assert!(vault.fields(&new.expect("an entry")) == written());

    let mut editing = Editing::default();
    let saved = vault
        .doc
        .save_editing(&mut editing, &draft(PASTED), &vault.root, None, false);
    let EditOutcome::Done(done) = saved.expect("it is saved") else {
        panic!("nothing to ask about a new entry");
    };
    let id = done.new_entry.expect("a new one");
    assert!(vault.fields(&id) == written());
    vault.is_as_in_its_file();
}

#[test]
fn a_changed_entry_is_as_in_the_file() {
    let mut vault = vault("Work");
    let ids: Vec<String> = (0..3)
        .map(|_| vault.doc.create_entry(&vault.root, &draft("before")))
        .map(|id| id.expect("an entry"))
        .collect();

    let mut editing = vault.doc.edit_entry(&ids[0]).expect("the entry");
    let root = vault.root.clone();
    let saved = vault
        .doc
        .save_editing(&mut editing, &draft(PASTED), &root, None, false);
    saved.expect("it is saved");

    let opened = vault.doc.open_entry(&ids[1]).expect("the entry");
    let saved = vault.doc.save_edit(&opened, &draft(PASTED), None, None);
    saved.expect("it is saved");

    // The command line comes this way.
    let changed = vault
        .doc
        .change_entry(&ids[2], |fields| *fields = draft(PASTED));
    changed.expect("it is changed");

    for id in &ids {
        assert!(vault.fields(id) == written());
    }
    vault.is_as_in_its_file();
}

/// KeePass can protect any field, and then the file holds what XML cannot. An
/// edit of another field must not touch it.
#[test]
fn a_field_nobody_has_changed_keeps_every_character() {
    let mut vault = vault("Work");
    let ids: Vec<String> = (0..3)
        .map(|_| vault.doc.create_entry(&vault.root, &draft("before")))
        .map(|id| id.expect("an entry"))
        .collect();
    for id in &ids {
        let id = super::find_entry_id(vault.doc.database(), id).expect("the entry");
        let mut entry = vault.doc.database.entry_mut(id).expect("the entry");
        entry.edit(|entry| {
            entry.set_protected(fields::USERNAME, PASTED);
            entry.set_protected(fields::NOTES, PASTED);
        });
    }
    let named = |mut fields: EntryDraft| {
        fields.title = "Mail".into();
        fields
    };

    // Somebody else changes it in the meantime. That is nothing to ask about.
    let opened = vault.doc.open_entry(&ids[0]).expect("the entry");
    let mine = named(opened.fields().clone());
    let id = super::find_entry_id(vault.doc.database(), &ids[0]).expect("the entry");
    let mut entry = vault.doc.database.entry_mut(id).expect("the entry");
    entry.edit(|entry| entry.set_unprotected(fields::NOTES, "theirs"));
    let saved = vault.doc.save_edit(&opened, &mine, None, None);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    let fields = vault.fields(&ids[0]);
    assert_eq!(fields.title, "Mail");
    assert_eq!([&fields.username, &fields.notes], [PASTED, "theirs"]);

    let changed = vault
        .doc
        .change_entry(&ids[1], |fields| fields.title = "Mail".into());
    changed.expect("it is changed");

    let copy = vault.doc.copy_of(&ids[2], "").expect("a copy");
    let mine = named(copy.fields());
    let mut editing = Editing::of_a_copy(copy);
    let root = vault.root.clone();
    let saved = vault
        .doc
        .save_editing(&mut editing, &mine, &root, None, false);
    let Ok(EditOutcome::Done(done)) = saved else {
        panic!("nothing to ask about a new entry");
    };

    let copied = done.new_entry.expect("a new one");
    for id in [&ids[1], &copied] {
        let fields = vault.fields(id);
        assert_eq!(fields.title, "Mail");
        assert_eq!([&fields.username, &fields.notes], [PASTED, PASTED]);
    }
    vault.is_as_in_its_file();
}

/// The way of the command line, which can send every character there is.
#[test]
fn nothing_is_left_of_a_tag_without_a_character() {
    let mut vault = vault("Work");
    let tags = vec!["\u{1}".into(), "kept\u{1}".into()];
    let draft = EntryDraft {
        tags,
        ..draft("Mail")
    };
    let id = vault.doc.create_entry(&vault.root, &draft);
    assert_eq!(vault.fields(&id.expect("an entry")).tags, ["kept"]);
    vault.is_as_in_its_file();
}

#[test]
fn a_copy_is_as_in_the_file() {
    let mut vault = vault("Work");
    let id = vault.doc.create_entry(&vault.root, &draft("before"));
    let copy = vault
        .doc
        .copy_of(&id.expect("an entry"), " copy")
        .expect("a copy");
    let mut editing = Editing::of_a_copy(copy);
    let root = vault.root.clone();
    let saved = vault
        .doc
        .save_editing(&mut editing, &draft(PASTED), &root, None, false);
    let Ok(EditOutcome::Done(done)) = saved else {
        panic!("nothing to ask about a new entry");
    };
    assert!(vault.fields(&done.new_entry.expect("a new one")) == written());
    vault.is_as_in_its_file();
}

#[test]
fn the_names_of_vaults_and_folders_are_as_in_the_file() {
    let mut vault = vault(PASTED);
    let new = vault.doc.create_group(&vault.root, PASTED);
    let old = vault.doc.create_group(&vault.root, "before");
    let renamed = vault.doc.rename_group(&old.expect("a folder"), PASTED);
    renamed.expect("a new name");

    new.expect("a folder");
    let names = vault.doc.database().iter_all_groups();
    let names = names.filter(|group| group.name == WRITTEN).count();
    assert_eq!(names, 3, "the root and two folders");
    vault.is_as_in_its_file();
}
