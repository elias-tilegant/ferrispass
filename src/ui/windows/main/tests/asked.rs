//! What FerrisPass asks about the vault that shows: a file that another
//! program has changed, and a copy in the cloud that takes long to unlock.

use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use ::keepass::db::EntryId;

use super::*;
use crate::app::{SaveStatus, SyncQuestion, SyncStatus};
use crate::keepass::{KeePassRepository, SaveTrouble};

/// A vault in a file of its own, unlocked, whose entry has just been changed
/// here and by another program. Nothing says which is newer.
fn both_changed(cx: &mut TestAppContext) -> (App, tempfile::TempDir) {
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

/// The question stands in the place of the vault, as the one about a copy in
/// the cloud does. Put off, it is one press away.
#[gpui::test]
fn the_question_about_a_changed_file_can_be_seen(cx: &mut TestAppContext) {
    let (app, _folder) = both_changed(cx);
    let vault_shows = |cx: &mut TestAppContext| app.at(cx, "fp-main-window").is_some();
    assert!(vault_shows(cx));
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::FileConflict);
    assert!(!vault_shows(cx), "the question is in its place");

    app.close_dialog(cx);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.save_trouble(), Some(SaveTrouble::BothChanged));
    });
    assert!(vault_shows(cx));
    // The button is at the end of the line.
    let line = app.at(cx, "fp-list-voice").expect("it says what is wrong");
    app.click(cx, point(line.right() - px(16.), line.center().y));
    assert_eq!(app.overlay(cx), Overlay::FileConflict);
    assert!(!vault_shows(cx));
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
        assert_eq!(app.overlay(cx), Overlay::Settings, "{said}");
        app.close_dialog(cx);
    }
}
