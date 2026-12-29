//! What FerrisPass asks about the vault that shows: a file that another
//! program has changed, and a copy in the cloud that takes long to unlock.

use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use ::keepass::db::EntryId;

use super::*;
use crate::app::{SaveStatus, SyncQuestion, SyncStatus};
use crate::keepass::KeePassRepository;
use crate::ui::windows::settings::{Place, tests as settings};

/// A vault in a file of its own, unlocked, whose entry has just been changed
/// here and by another program. Nothing says which is newer.
pub(super) fn both_changed(cx: &mut TestAppContext) -> (App, tempfile::TempDir) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("Work.kdbx");
    let write = |database: &Database| {
        let mut bytes = Vec::new();
        let key = DatabaseKey::new().with_password("pw");
        database.save(&mut bytes, key).expect("the bytes");
        std::fs::write(&path, bytes).expect("the file");
    };
    let mut theirs = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    new("Mailbox")
        .login("before", "pw-mail")
        .add(&mut theirs.root_mut());
    write(&theirs);
    let app = open_locked(cx);
    let document = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
    app.state.update(cx, |state, cx| {
        state.open_for_test(path.clone(), document);
        cx.notify();
    });
    cx.run_until_parked();
    let id: EntryId = theirs.iter_all_entries().next().expect("the entry").id();
    let changed = app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let ours = |draft: &mut crate::keepass::EntryDraft| draft.username = "ours".into();
        document
            .change_entry(&id.to_string(), ours)
            .expect("changed");
        let entry = document.database().entry(id).expect("the entry");
        entry.times.last_modification
    });
    let mut entry = theirs.entry_mut(id).expect("the entry");
    crate::keepass::archive(&mut entry);
    entry.set_unprotected(fields::USERNAME, "theirs");
    entry.times.last_modification = changed;
    write(&theirs);
    (app, folder)
}

/// Another window brings another vault to the front while something lies over
/// the one that is there. It goes with its vault: a dialog without one would
/// leave the main window empty.
#[gpui::test]
fn what_lies_over_a_vault_goes_with_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.unlock_as_well(cx, "Home", consultant());
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::NotSaved, cx));
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
    app.state
        .update(cx, |state, cx| state.request_password(path("Work"), cx));
    cx.run_until_parked();
    assert_eq!(app.vault_shown(cx), Some(path("Work")));
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.at(cx, "fp-main-window").is_some());
}

/// What the sync cannot go on without is answered in the settings, and what it
/// waits for stands there. The line at the foot leads to both.
#[gpui::test]
fn a_sync_that_asks_or_waits_leads_to_the_settings(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let question = SyncStatus::Question {
        about: SyncQuestion::OtherPassword,
        revision: "one".into(),
    };
    for status in [question, SyncStatus::Waiting] {
        let said = format!("{status:?}");
        app.state.update(cx, |state, cx| {
            state.set_status_for_test(SaveStatus::Saved, status);
            cx.notify();
        });
        cx.run_until_parked();
        app.click_on(cx, "fp-sync-line");
        assert!(settings::is_open(cx), "{said}");
        let vault = app.vault_shown(cx).expect("a vault");
        assert_eq!(settings::place(cx), Place::Vault(vault), "{said}");
        settings::handle(cx)
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
}
