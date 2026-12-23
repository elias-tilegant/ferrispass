//! A vault with a copy in a cloud that still has the old password.
//!
//! The binding is one of iCloud Drive whose bookmark is not one, so a push
//! ends before it asks macOS for anything. That it fails is how a test sees
//! that something was to be sent.

use super::*;
use crate::sync::config::{SyncProvider, local_revision};

fn bind(app: &Bench, file: &File, cx: &mut TestAppContext) {
    let mut config = SyncConfig::new_icloud(
        file.path.clone(),
        "/nowhere/personal.kdbx".into(),
        "not a bookmark".into(),
        local_revision(&fs::read(&file.path).expect("the file")),
    );
    config.last_etag = "etag-0".into();
    assert_eq!(config.provider, SyncProvider::ICloudDrive);
    app.state.update(cx, |state, _| {
        state.sync = Some(SyncBinding {
            config,
            access_token: AccessToken::provider_placeholder(),
        });
        state.sync_status = SyncStatus::Idle;
    });
}

/// Hands the cloud copy to the merge, as a sync does that finds it changed.
fn merge(app: &Bench, file: &File, copy: Vec<u8>, cx: &mut TestAppContext) {
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("unlocked");
        state.handle_remote_conflict_for(&file.path, session, copy, "etag-1".into(), true, cx);
    });
    cx.run_until_parked();
}

/// The copy after another device added an entry to it, still with `password`.
fn with_theirs(copy: &[u8], password: &str) -> Vec<u8> {
    let key = || DatabaseKey::new().with_password(password);
    let mut database = Database::parse(copy, key()).expect("the copy opens");
    let mut root = database.root_mut();
    root.add_entry().set_unprotected(fields::TITLE, "Theirs");
    let mut bytes = Vec::new();
    database.save(&mut bytes, key()).expect("its bytes");
    bytes
}

fn entries(file: &File, password: &str) -> usize {
    let document = file.opened_with(password).expect("the password fits");
    document.snapshot().entry_count
}

/// The last sync had something to send, and that is as far as a test goes.
fn wanted_to_send(app: &Bench, cx: &TestAppContext) -> bool {
    app.state
        .read_with(cx, |state, _| match state.sync_status() {
            SyncStatus::Failed(error) => {
                assert!(error.contains("bookmark"), "{error}");
                true
            }
            SyncStatus::Synced { .. } => false,
            status => panic!("{status:?}"),
        })
}

/// What another device put into the copy with the old password comes in, and
/// the copy gets the new password, also if there is nothing else to send.
#[gpui::test]
fn the_copy_is_merged_with_the_old_password_and_gets_the_new_one(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    let copy = fs::read(&file.path).expect("the file");

    // As it is without a change: only pulling sends nothing back.
    merge(&app, &file, with_theirs(&copy, OLD), cx);
    assert!(!wanted_to_send(&app, cx));
    assert_eq!(entries(&file, OLD), 2);

    let copy = fs::read(&file.path).expect("the file");
    app.change(&file, cx);
    assert!(wanted_to_send(&app, cx), "the change itself goes out");
    merge(&app, &file, with_theirs(&copy, OLD), cx);
    assert!(wanted_to_send(&app, cx));
    assert!(file.opened_with(OLD).is_none());
    assert_eq!(entries(&file, NEW), 3, "their entry is in");
    assert!(app.is_settled(cx));
}

/// It was worked out before the vault had the new password, so it does not
/// know that the copy still needs it.
#[gpui::test]
fn a_merge_from_before_the_change_is_worked_out_again(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    let copy = with_theirs(&fs::read(&file.path).expect("the file"), OLD);
    let key = DatabaseKey::new().with_password(OLD);
    let remote = Database::parse(&copy, key).expect("the copy opens");
    let (ours, generation) = app.state.read_with(cx, |state, _| {
        let session = state.vault_session_id_for(&file.path).expect("unlocked");
        let document = state.document_for_session(&file.path, session);
        let document = document.expect("unlocked");
        (document.database().clone(), document.generation())
    });
    app.change(&file, cx);
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("unlocked");
        state.continue_remote_conflict_for(
            &file.path,
            session,
            Ok((remote, 0)),
            ours,
            generation,
            "etag-1".into(),
            true,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(wanted_to_send(&app, cx), "the copy is not taken for synced");
    assert!(file.opened_with(NEW).is_some());
}

/// The file has the merge, so a change that fails behind it leaves nothing
/// unsaved.
#[gpui::test]
fn a_change_behind_a_merge_fails_alone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    let copy = with_theirs(&fs::read(&file.path).expect("the file"), OLD);
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("unlocked");
        state.handle_remote_conflict_for(&file.path, session, copy, "etag-1".into(), true, cx);
    });
    let writes = |cx: &TestAppContext, change_waits: bool| {
        app.state.read_with(cx, |state, _| {
            let slot = state.saves_in_flight.get(&file.path);
            slot.is_some_and(|slot| slot.pending_session.is_some() == change_waits)
        })
    };
    while !writes(cx, false) {
        assert!(cx.executor().tick(), "the merge ended without a save");
    }
    app.start(&file, OLD, NEW, cx).expect("it begins");
    assert!(writes(cx, true));
    while !writes(cx, false) {
        assert!(cx.executor().tick(), "the change did not follow");
    }
    file.break_it();
    cx.run_until_parked();
    file.mend();
    let failed = PasswordChange::Failed(SaveTrouble::Other);
    assert_eq!(app.result(&file, cx), Some(failed));
    assert_eq!(entries(&file, OLD), 2);
    assert!(app.is_settled(cx));
}

/// Nothing was sent for a change that did not happen.
#[gpui::test]
fn a_failed_change_leaves_a_vault_in_sync_alone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    // A second name for the file, which no save takes away.
    fs::hard_link(&file.path, file.away()).expect("a second name");
    let failed = app.change(&file, cx);
    assert!(matches!(failed, Some(PasswordChange::Failed(_))));
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.sync_status(), SyncStatus::Idle));
    });
    assert!(app.is_settled(cx));
}

/// Once the cloud has the file with the new password, the old one is out. A
/// copy that comes back with it is not let in.
#[gpui::test]
fn the_old_password_ends_when_the_cloud_has_the_new_one(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    let copy = fs::read(&file.path).expect("the file");
    app.change(&file, cx);
    let former = |cx: &TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let session = state.vault_session_id_for(&file.path).expect("unlocked");
            let document = state.document_for_session(&file.path, session);
            document.expect("unlocked").former_key_count()
        })
    };
    assert_eq!(former(cx), 1);
    app.state.update(cx, |state, _| {
        let session = state.sync_session_for(&file.path).expect("unlocked");
        let revision = local_revision(&fs::read(&file.path).expect("the file"));
        state.record_upload_baseline(&file.path, session, "etag-1".into(), revision);
    });
    assert_eq!(former(cx), 0);

    let before = fs::read(&file.path).expect("the file");
    merge(&app, &file, with_theirs(&copy, OLD), cx);
    assert_eq!(fs::read(&file.path).expect("the file"), before);
    let question = app
        .state
        .read_with(cx, |state, _| state.sync_question(&file.path));
    assert_eq!(question, Some(SyncQuestion::OtherPassword));
}

/// The save before the change left its push to the change. When that fails,
/// the edit still goes out.
#[gpui::test]
fn an_edit_goes_out_although_the_change_behind_it_failed(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    app.start_edit(&file, "first", cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    while app.state.read_with(cx, |state, _| {
        state.saves_in_flight[&file.path].pending_session.is_some()
    }) {
        assert!(cx.executor().tick(), "the change did not follow");
    }
    // Their file is a vault too, so that a push could read it.
    let theirs = with_theirs(&fs::read(&file.path).expect("the file"), OLD);
    fs::write(&file.path, theirs).expect("the other program");
    cx.run_until_parked();
    let failed = PasswordChange::Failed(SaveTrouble::ChangedElsewhere);
    assert_eq!(app.result(&file, cx), Some(failed));
    app.state.read_with(cx, |state, _| {
        assert!(
            matches!(state.sync_status(), SyncStatus::Failed(_)),
            "{:?}",
            state.sync_status()
        );
    });
    assert!(app.is_settled(cx));
}

/// The other device: the copy has a new password already, and the vault here
/// still the old one. The same change here lets the two find each other.
#[gpui::test]
fn the_same_change_on_the_other_device_lets_it_sync_again(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    let key = |password: &str| DatabaseKey::new().with_password(password);
    let ours = fs::read(&file.path).expect("the file");
    let ours = Database::parse(&ours, key(OLD)).expect("it opens");
    let mut copy = Vec::new();
    ours.save(&mut copy, key(NEW)).expect("its bytes");
    let copy = with_theirs(&copy, NEW);

    merge(&app, &file, copy.clone(), cx);
    let question = |cx: &TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.sync_question(&file.path))
    };
    assert_eq!(question(cx), Some(SyncQuestion::OtherPassword));
    // A change to yet another one does not help, and one that fails neither.
    file.break_it();
    app.change(&file, cx);
    file.mend();
    assert_eq!(question(cx), Some(SyncQuestion::OtherPassword));
    assert_eq!(entries(&file, OLD), 1);

    app.change(&file, cx);
    assert!(wanted_to_send(&app, cx), "the copy may open now");
    merge(&app, &file, copy, cx);
    assert!(!wanted_to_send(&app, cx), "both have everything");
    assert_eq!(entries(&file, NEW), 2);
    assert!(app.is_settled(cx));
}

/// Without a copy there is nothing the old password would still be good for.
#[gpui::test]
fn the_old_password_ends_with_the_sync(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    app.change(&file, cx);
    let kept = |cx: &TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let session = state.vault_session_id_for(&file.path).expect("unlocked");
            let document = state.document_for_session(&file.path, session);
            document.expect("unlocked").former_key_count()
        })
    };
    assert_eq!(kept(cx), 1);
    app.state
        .update(cx, |state, cx| state.disconnect_sync_for(&file.path, cx));
    cx.run_until_parked();
    assert_eq!(kept(cx), 0);
}
