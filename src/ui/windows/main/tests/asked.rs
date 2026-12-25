//! What FerrisPass asks about the vault that shows: a file that another
//! program has changed, and a copy in the cloud that takes long to unlock.

use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use ::keepass::db::EntryId;

use super::*;
use crate::app::{SaveStatus, SyncQuestion, SyncStatus};
use crate::keepass::{KeePassRepository, SaveTrouble};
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

/// The switcher takes the place of the question. The changes stay in memory,
/// the window goes on saying that they are not saved, and the question is one
/// press away again. In another vault nothing of it is there.
#[gpui::test]
fn the_question_waits_behind_the_switcher(cx: &mut TestAppContext) {
    let (app, folder) = both_changed(cx);
    let work = folder.path().join("Work.kdbx");
    let changed = app.id(cx, "Mailbox");
    let ask_again = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            assert_eq!(state.save_trouble(), Some(SaveTrouble::BothChanged));
            let entry = changed.in_vault().and_then(|key| state.entry_in(&key));
            assert_eq!(entry.expect("the entry").username, "ours");
        });
        let line = app.at(cx, "fp-list-voice").expect("it says what is wrong");
        app.click(cx, point(line.right() - px(16.), line.center().y));
        assert_eq!(app.overlay(cx), Overlay::FileConflict);
    };
    app.state.update(cx, |state, cx| {
        state.remember_for_test(work.clone());
        state.remember_for_test(path("Home"));
        state.save_on_request(cx);
    });
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::FileConflict);
    for keys in ["cmd-o escape", "cmd-o cmd-o"] {
        app.keys(cx, "cmd-o");
        assert_eq!(app.overlay(cx), Overlay::VaultSwitcher);
        app.keys(cx, "escape");
        app.keys(cx, keys);
        assert_eq!(app.overlay(cx), Overlay::None);
        ask_again(cx);
    }

    // To the vault that is still locked, and back to the first one.
    app.keys(cx, "cmd-o enter");
    app.state.read_with(cx, |state, _| {
        let status = state.vault_status();
        let VaultStatus::AwaitingPassword { path: asked, .. } = status else {
            panic!("another vault");
        };
        assert_eq!(*asked, path("Home"));
    });
    assert_eq!(app.overlay(cx), Overlay::None);
    app.unlock(cx, "Home", consultant());
    assert!(app.at(cx, "fp-main-window").is_some());
    app.keys(cx, "cmd-o enter");
    assert_eq!(app.vault_shown(cx), Some(work));
    ask_again(cx);
}

/// Another window brings another vault to the front while something lies over
/// the one that is there. It goes with its vault: a question without one would
/// leave the main window empty.
#[gpui::test]
fn what_lies_over_a_vault_goes_with_it(cx: &mut TestAppContext) {
    let (app, folder) = both_changed(cx);
    let work = folder.path().join("Work.kdbx");
    app.unlock_as_well(cx, "Home", consultant());
    let bring = |cx: &mut TestAppContext, vault: &PathBuf| {
        app.state
            .update(cx, |state, cx| state.request_password(vault.clone(), cx));
        cx.run_until_parked();
        assert_eq!(app.vault_shown(cx).as_ref(), Some(vault));
    };
    bring(cx, &work);
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::FileConflict);
    bring(cx, &path("Home"));
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.at(cx, "fp-main-window").is_some());

    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::NotSaved, cx));
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
    bring(cx, &work);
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
