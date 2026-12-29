//! Editors for the tests, on entries that exist nowhere.

use std::path::PathBuf;

use zeroize::Zeroizing;

use super::{EditKind, EditSession};
use crate::app::AppState;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::{EntryDraft, VaultDocument};
use crate::launch::sap::{KEY_HOST, KEY_INSTANCE};

pub fn field(key: &str, value: &str) -> CustomField {
    CustomField {
        key: key.into(),
        value: value.into(),
        protected: false,
    }
}

/// An SAP system that can be signed in to.
pub fn system() -> EntryDraft {
    EntryDraft {
        title: "NHP 100".into(),
        username: "nweiss".into(),
        password: Zeroizing::new("in the file".into()),
        custom_fields: vec![
            field(KEY_HOST, "sap.example.com"),
            field(KEY_INSTANCE, "00"),
        ],
        ..EntryDraft::default()
    }
}

pub fn editor(fields: &EntryDraft) -> EditSession {
    let mut document = empty_vault();
    let root = document.database().root().id().to_string();
    let entry = document.create_entry(&root, fields).expect("an entry");
    opened(document).open_editor(&entry).expect("the entry")
}

/// For a copy of this entry.
pub fn copy_editor(fields: &EntryDraft) -> EditSession {
    let mut document = empty_vault();
    let root = document.database().root().id().to_string();
    let entry = document.create_entry(&root, fields).expect("an entry");
    opened(document).open_copy(&entry).expect("a copy")
}

/// For an entry this app would not make.
pub fn editor_in(database: keepass::Database, entry: &str) -> EditSession {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let document = VaultDocument::new(database, snapshot, "pw".into(), None);
    opened(document).open_editor(entry).expect("the entry")
}

pub fn new_editor(kind: EditKind) -> EditSession {
    let document = empty_vault();
    let root = document.database().root().id().to_string();
    let state = opened(document);
    state.open_new_editor(kind, &root).expect("an open vault")
}

fn empty_vault() -> VaultDocument {
    VaultDocument::new(
        keepass::Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    )
}

fn opened(document: VaultDocument) -> AppState {
    let mut state = AppState::default();
    state.open_for_test(PathBuf::from("/nonexistent/editor.kdbx"), document);
    state
}
