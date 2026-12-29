//! No message prints a value of an entry.

use std::path::PathBuf;

use chrono::DateTime;
use tempfile::TempDir;

use super::*;
use crate::keepass::KeePassRepository;
use crate::keepass::create::create_vault;

const FOLDER: &str = "Imported from Firefox";

struct Vault {
    doc: VaultDocument,
    path: PathBuf,
    _folder: TempDir,
}

fn vault() -> Vault {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("Work.kdbx");
    let doc = create_vault(&path, "Work", "pw".to_string().into()).expect("a vault");
    Vault {
        doc,
        path,
        _folder: folder,
    }
}

impl Vault {
    fn saved_and_opened(&self) -> VaultDocument {
        self.doc
            .save_payload()
            .save_to(&self.path)
            .expect("it is saved");
        KeePassRepository::open_with_password(&self.path, "pw").expect("it opens")
    }
}

fn day(number: i64) -> NaiveDateTime {
    let day = DateTime::from_timestamp(1_500_000_000 + number * 86_400, 0);
    day.expect("a day").naive_utc()
}

fn new(title: &str) -> NewEntry {
    NewEntry {
        draft: EntryDraft {
            title: title.into(),
            username: "nora".into(),
            password: format!("pw of {title}").into(),
            url: format!("https://{title}.example"),
            ..EntryDraft::default()
        },
        created: None,
        changed: None,
    }
}

fn titles(doc: &VaultDocument, folder: &str) -> Vec<String> {
    let id = find_group_id(doc.database(), folder).expect("an id");
    let folder = doc.database().group(id).expect("the folder");
    let title = |entry: keepass::db::EntryRef<'_>| entry.get(fields::TITLE).map(str::to_string);
    let titles = folder.entries().map(title);
    let mut titles: Vec<String> = titles.map(|title| title.expect("a title")).collect();
    titles.sort();
    titles
}

/// Below the top, all but the Trash.
fn folders(doc: &VaultDocument) -> Vec<String> {
    let root = doc.database().root();
    let names = root.groups().map(|group| group.name.clone());
    let mut names: Vec<String> = names.filter(|name| name != RECYCLE_BIN).collect();
    names.sort();
    names
}

#[test]
fn all_of_them_come_in_one_step() {
    let mut vault = vault();
    let entries = ["bank", "mail", "shop"].map(new);
    let before = vault.doc.generation();

    let folder = vault.doc.add_entries(Some(FOLDER), &entries);

    let folder = folder.expect("they are added");
    assert_eq!(vault.doc.generation() - before, 1);
    assert_eq!(titles(&vault.doc, &folder), ["bank", "mail", "shop"]);
    assert_eq!(folders(&vault.doc), [FOLDER]);
    assert_eq!(vault.doc.snapshot().live_entries().len(), 3);
    let opened = vault.saved_and_opened();
    assert_eq!(titles(&opened, &folder), ["bank", "mail", "shop"]);
}

#[test]
fn they_go_to_the_top_without_a_folder() {
    let mut vault = vault();
    let folder = vault.doc.add_entries(None, &[new("bank")]);
    let folder = folder.expect("it is added");
    assert_eq!(folder, vault.doc.snapshot().root.id);
    assert_eq!(titles(&vault.doc, &folder), ["bank"]);
    assert!(folders(&vault.doc).is_empty());
}

#[test]
fn a_folder_of_the_same_name_is_left_alone() {
    let mut vault = vault();
    for name in ["bank", "mail", "shop"] {
        let added = vault.doc.add_entries(Some(FOLDER), &[new(name)]);
        let folder = added.expect("it is added");
        assert_eq!(titles(&vault.doc, &folder), [name]);
    }
    let numbered = ["", " 2", " 3"].map(|number| format!("{FOLDER}{number}"));
    assert_eq!(folders(&vault.doc), numbered);
}

#[test]
fn one_that_cannot_be_added_keeps_all_of_them_out() {
    let mut vault = vault();
    let mut broken = new("mail");
    broken.draft.custom_fields.push(CustomField {
        key: "Password".into(),
        value: "another".into(),
        protected: true,
    });
    let before = vault.doc.generation();

    let added = vault
        .doc
        .add_entries(Some(FOLDER), &[new("bank"), broken, new("shop")]);

    assert!(matches!(added, Err(MutationError::BuiltInFieldName(_))));
    assert!(folders(&vault.doc).is_empty());
    assert_eq!(vault.doc.database().iter_all_entries().count(), 0);
    assert_eq!(vault.doc.generation(), before);
}

#[test]
fn an_old_password_stays_old() {
    let mut vault = vault();
    let dated = NewEntry {
        created: Some(day(0)),
        changed: Some(day(90)),
        ..new("bank")
    };
    let added = vault.doc.add_entries(None, &[dated, new("mail")]);
    added.expect("they are added");

    for doc in [&vault.doc, &vault.saved_and_opened()] {
        let times = |title: &str| {
            let mut all = doc.database().iter_all_entries();
            let entry = all.find(|entry| entry.get(fields::TITLE) == Some(title));
            entry.expect("the entry").times.clone()
        };
        let known = times("bank");
        assert_eq!(known.creation, Some(day(0)));
        assert_eq!(known.last_modification, Some(day(90)));
        // Nobody knows since when this one has its password.
        let unknown = times("mail");
        assert_eq!(unknown.creation, None);
        assert!(unknown.last_modification > Some(day(90)));
    }
}

#[test]
fn a_text_is_as_in_the_file() {
    let mut vault = vault();
    let mut entry = new("bank");
    entry.draft.notes = "one\u{b}two\r\nthree\u{1}".into();
    let folder = vault.doc.add_entries(Some("From\u{1} here "), &[entry]);
    folder.expect("it is added");
    assert_eq!(folders(&vault.doc), ["From here"]);
    let entry = vault.doc.database().iter_all_entries().next();
    let entry = entry.expect("the entry");
    assert!(entry.get(fields::NOTES) == Some("one\ntwo\nthree"));
}
