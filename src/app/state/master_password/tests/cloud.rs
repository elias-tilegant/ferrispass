//! A vault with a copy in a cloud that still has the old password.
//!
//! The binding is one of iCloud Drive whose bookmark is not one, so a push
//! ends before it asks macOS for anything. That it fails is how a test sees
//! that something was to be sent. Where the answer matters, a cloud in memory
//! gives it.

use super::*;
use crate::sync::config::{SyncProvider, local_revision};
use crate::sync::test_cloud::TestCloud;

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

/// The same with a cloud that answers. It has the file as it is now.
pub(super) fn bind_to(app: &Bench, file: &File, cx: &mut TestAppContext) -> TestCloud {
    bind(app, file, cx);
    let copy = fs::read(&file.path).expect("the file");
    app.state.update(cx, |state, _| {
        let binding = state.sync.as_mut().expect("just bound");
        binding.config.last_etag = local_revision(&copy);
        // So that the next unlock finds it too.
        crate::sync::config::save(&binding.config).expect("it is written");
    });
    TestCloud::with(copy)
}

/// Hands the cloud copy to the merge, as a sync does that finds it changed.
fn merge(app: &Bench, file: &File, copy: Vec<u8>, cx: &mut TestAppContext) {
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("unlocked");
        state.handle_remote_conflict_for(&file.path, session, copy, "etag-1".into(), true, cx);
    });
    cx.run_until_parked();
}

/// The copy after another device has changed it, still with `password`.
fn changed(copy: &[u8], password: &str, change: impl FnOnce(&mut Database)) -> Vec<u8> {
    let key = || DatabaseKey::new().with_password(password);
    let mut database = Database::parse(copy, key()).expect("the copy opens");
    change(&mut database);
    let mut bytes = Vec::new();
    database.save(&mut bytes, key()).expect("its bytes");
    bytes
}

pub(super) fn with_entry(copy: &[u8], password: &str, title: &str) -> Vec<u8> {
    changed(copy, password, |database| {
        let mut root = database.root_mut();
        root.add_entry().set_unprotected(fields::TITLE, title);
    })
}

/// With another username for an entry, changed at `at`.
pub(super) fn with_username(
    copy: &[u8],
    password: &str,
    entry: &str,
    username: &str,
    at: chrono::NaiveDateTime,
) -> Vec<u8> {
    changed(copy, password, |database| {
        let id = database.iter_all_entries().map(|entry| entry.id());
        let id = id.into_iter().find(|id| id.to_string() == entry);
        let mut entry = database
            .entry_mut(id.expect("it is there"))
            .expect("it is there");
        entry.set_unprotected(fields::USERNAME, username);
        entry.times.last_modification = Some(at);
    })
}

fn with_theirs(copy: &[u8], password: &str) -> Vec<u8> {
    with_entry(copy, password, "Theirs")
}

fn former_keys(app: &Bench, file: &File, cx: &TestAppContext) -> usize {
    app.state.read_with(cx, |state, _| {
        let session = state.vault_session_id_for(&file.path).expect("unlocked");
        let document = state.document_for_session(&file.path, session);
        document.expect("unlocked").former_key_count()
    })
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

/// The change begins while the merge is written, and then another session of
/// the file asks for a save. The change still has its turn, whether or not the
/// merge got into the file, and behind the lock too.
#[gpui::test]
fn a_change_behind_a_merge_keeps_its_turn(cx: &mut TestAppContext) {
    let app = bench(cx);
    for (works, locks) in [(true, false), (true, true), (false, false)] {
        let file = app.open(&format!("{works}-{locks}.kdbx"), cx);
        bind(&app, &file, cx);
        let again = KeePassRepository::open_with_password(&file.path, OLD).expect("it opens");
        let copy = with_theirs(&fs::read(&file.path).expect("the file"), OLD);
        app.state.update(cx, |state, cx| {
            let session = state.sync_session_for(&file.path).expect("unlocked");
            state.handle_remote_conflict_for(&file.path, session, copy, "etag-1".into(), true, cx);
        });
        let writer = |cx: &TestAppContext| {
            app.state.read_with(cx, |state, _| {
                let slot = state.saves_in_flight.get(&file.path);
                slot.map(|slot| slot.owner)
            })
        };
        while writer(cx).is_none() {
            assert!(cx.executor().tick(), "the merge ended without a save");
        }
        if !works {
            file.break_it();
        }
        app.start(&file, OLD, NEW, cx).expect("it begins");
        let other = app.state.update(cx, |state, cx| {
            let other = VaultSessionId::next();
            let held = DeferredSaveSession {
                path: file.path.clone(),
                document: Box::new(again),
                save_status: SaveStatus::Idle,
            };
            state.deferred_lock_sessions.insert(other, held);
            state.start_save(file.path.clone(), other, false, cx);
            if locks {
                assert!(!state.lock_vault(cx), "it waits");
            }
            other
        });
        while writer(cx) != Some(other) {
            assert!(cx.executor().tick(), "the other one had no turn");
        }
        if !works {
            file.mend();
        }
        cx.run_until_parked();
        let result = app.result(&file, cx);
        assert!(
            matches!(result, Some(PasswordChange::Done { .. })),
            "{result:?}"
        );
        assert!(file.opened_with(NEW).is_some());
        app.state.update(cx, |state, _| {
            assert!(state.key_changes.is_empty());
            // A file with a new password is closed to it.
            state.mark_vault_session_persisted(other);
            state.finish_deferred_lock_if_ready();
            assert_eq!(matches!(state.vault, VaultStatus::Empty), locks);
        });
    }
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
    assert_eq!(former_keys(&app, &file, cx), 1);
    let cloud = TestCloud::with(copy.clone());
    app.state.update(cx, |state, cx| {
        state.sync.as_mut().expect("bound").config.last_etag = local_revision(&copy);
        state.sync_now(cx);
    });
    cx.run_until_parked();
    assert_eq!(cloud.copy(), fs::read(&file.path).expect("the file"));
    assert_eq!(former_keys(&app, &file, cx), 0);

    let before = fs::read(&file.path).expect("the file");
    merge(&app, &file, with_theirs(&copy, OLD), cx);
    assert_eq!(fs::read(&file.path).expect("the file"), before);
    let question = app
        .state
        .read_with(cx, |state, _| state.sync_question(&file.path));
    assert_eq!(question, Some(SyncQuestion::OtherPassword));
}

/// The same with an edit while the upload runs. The file on this Mac is ahead
/// of the cloud again, but the cloud has the new password, and that counts.
#[gpui::test]
fn an_edit_during_the_upload_does_not_keep_the_old_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let cloud = bind_to(&app, &file, cx);
    let copy = cloud.copy();
    app.start(&file, OLD, NEW, cx).expect("it begins");
    while cloud.copy() == copy {
        assert!(cx.executor().tick(), "nothing was sent");
    }
    assert_eq!(
        former_keys(&app, &file, cx),
        1,
        "nobody has heard of it yet"
    );
    app.start_edit(&file, "after", cx);
    cloud.go_online(false);
    cx.run_until_parked();
    assert_ne!(cloud.copy(), fs::read(&file.path).expect("the file"));
    assert_eq!(former_keys(&app, &file, cx), 0);

    cloud.go_online(true);
    cloud.put(with_theirs(&copy, OLD));
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    let question = app
        .state
        .read_with(cx, |state, _| state.sync_question(&file.path));
    assert_eq!(question, Some(SyncQuestion::OtherPassword));
    assert_eq!(entries(&file, NEW), 1);
}

/// An upload from before the change ends after it. The cloud still has the old
/// password then, and somebody may change the copy with it.
#[gpui::test]
fn an_upload_from_before_the_change_keeps_the_old_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let cloud = bind_to(&app, &file, cx);
    let revision = local_revision(&cloud.copy());
    let before = app.state.read_with(cx, |state, _| {
        let session = state.vault_session_id_for(&file.path).expect("unlocked");
        let document = state.document_for_session(&file.path, session);
        document.expect("unlocked").key_number()
    });
    cloud.go_online(false);
    app.change(&file, cx);
    app.state.update(cx, |state, _| {
        let session = state.sync_session_for(&file.path).expect("unlocked");
        state.record_upload_baseline(&file.path, session, revision.clone(), revision, before);
    });
    assert_eq!(former_keys(&app, &file, cx), 1);
    cloud.go_online(true);
    cloud.put(with_theirs(&cloud.copy(), OLD));
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    assert_eq!(entries(&file, NEW), 2, "their entry is in");
    assert_eq!(cloud.copy(), fs::read(&file.path).expect("the file"));
    assert_eq!(former_keys(&app, &file, cx), 0);
}

/// A sync that begins while the change is on its way reads the file from before
/// it or the one after it. The vault knows which one that was.
#[gpui::test(iterations = 24)]
fn a_sync_during_the_change_knows_which_file_it_sent(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let cloud = bind_to(&app, &file, cx);
    app.start_edit(&file, "before", cx);
    cx.run_until_parked();
    app.start(&file, OLD, NEW, cx).expect("it begins");
    app.state.update(cx, |state, cx| state.sync_now(cx));
    loop {
        let more = cx.executor().tick();
        let sent = app.state.read_with(cx, |state, _| {
            let binding = state.sync_binding().expect("bound");
            binding.config.uploaded_local_revision.clone()
        });
        let copy = cloud.copy();
        let is_done = app.result(&file, cx) != Some(PasswordChange::Running);
        if is_done && sent == Some(local_revision(&copy)) {
            let key = DatabaseKey::new().with_password(NEW);
            let is_new = Database::parse(&copy, key).is_ok();
            assert_eq!(former_keys(&app, &file, cx), usize::from(!is_new));
        }
        if !more {
            break;
        }
    }
    assert_eq!(former_keys(&app, &file, cx), 0);
}

/// The change is made while a copy that somebody else has changed is being
/// opened. What comes of that is from before the change, so it is worked out
/// again: the old key stays until the copy has the new one.
#[gpui::test(iterations = 24)]
fn a_change_while_the_copy_is_opened_keeps_the_old_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let cloud = bind_to(&app, &file, cx);
    cloud.put(with_theirs(&cloud.copy(), OLD));
    app.state.update(cx, |state, cx| state.sync_now(cx));
    while app
        .state
        .read_with(cx, |state, _| state.remote_merges_in_flight.is_empty())
    {
        assert!(cx.executor().tick(), "the copy is not opened");
    }
    app.start(&file, OLD, NEW, cx).expect("it begins");
    loop {
        let more = cx.executor().tick();
        let is_done = app.result(&file, cx) != Some(PasswordChange::Running);
        let key = DatabaseKey::new().with_password(OLD);
        if is_done && Database::parse(&cloud.copy(), key).is_ok() {
            assert_eq!(
                former_keys(&app, &file, cx),
                1,
                "nothing else opens the copy"
            );
        }
        if !more {
            break;
        }
    }
    assert_eq!(entries(&file, NEW), 2, "their entry is in");
    assert_eq!(cloud.copy(), fs::read(&file.path).expect("the file"));
    assert_eq!(former_keys(&app, &file, cx), 0);
}

/// Both have changed the same entry in the same second, and theirs is taken
/// for everything. Nothing of this Mac is in the result, but the copy still
/// has the old password, so it gets the file all the same.
#[gpui::test]
fn a_conflict_that_they_win_still_gives_the_copy_the_new_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let cloud = bind_to(&app, &file, cx);
    cloud.go_online(false);
    app.start_edit(&file, "ours", cx);
    cx.run_until_parked();
    app.change(&file, cx);
    let at = file.changed_at(NEW);
    cloud.put(with_username(&cloud.copy(), OLD, &file.entry, "theirs", at));
    cloud.go_online(true);
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    app.state.update(cx, |state, cx| {
        assert!(matches!(state.sync_status(), SyncStatus::Conflict(_)));
        state.set_all_conflict_picks(Side::Remote, cx);
        state.apply_conflict_resolution(cx);
    });
    cx.run_until_parked();
    assert_eq!(file.username(NEW).as_deref(), Some("theirs"));
    assert_eq!(cloud.copy(), fs::read(&file.path).expect("the file"));
    assert_eq!(former_keys(&app, &file, cx), 0);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.sync_status(), SyncStatus::Synced { .. }));
    });
}

/// Lets the change follow the save that runs.
fn until_the_change_follows(app: &Bench, file: &File, cx: &mut TestAppContext) {
    while app.state.read_with(cx, |state, _| {
        state.saves_in_flight[&file.path].pending_session.is_some()
    }) {
        assert!(cx.executor().tick(), "the change did not follow");
    }
}

/// The change fails, and the file is the one FerrisPass has written: it gets a
/// second name, and no save takes that away.
fn the_change_fails_alone(app: &Bench, file: &File, cx: &mut TestAppContext) {
    fs::hard_link(&file.path, file.away()).expect("a second name");
    cx.run_until_parked();
    let failed = PasswordChange::Failed(SaveTrouble::SecondName);
    assert_eq!(app.result(file, cx), Some(failed));
    assert!(app.is_settled(cx));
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
    until_the_change_follows(&app, &file, cx);
    the_change_fails_alone(&app, &file, cx);
    assert!(wanted_to_send(&app, cx));
}

/// The same for what a merge has brought in from the file, although nobody
/// asked for a push. The change begins at every step of the merge.
#[gpui::test]
fn what_a_merge_brought_in_goes_out_without_the_change_behind_it(cx: &mut TestAppContext) {
    let app = bench(cx);
    let mut behind_a_merge = 0;
    for step in 0.. {
        let file = app.open(&format!("{step}.kdbx"), cx);
        bind(&app, &file, cx);
        let theirs = with_theirs(&fs::read(&file.path).expect("the file"), OLD);
        fs::write(&file.path, &theirs).expect("the other program");
        app.state
            .update(cx, |state, cx| state.save_async_local_only(cx));
        for _ in 0..step {
            cx.executor().tick();
        }
        let is_over = app
            .state
            .read_with(cx, |state, _| state.saves_in_flight.is_empty());
        if is_over {
            cx.run_until_parked();
            assert!(wanted_to_send(&app, cx), "without a change as well");
            break;
        }
        app.start(&file, OLD, NEW, cx).expect("it begins");
        until_the_change_follows(&app, &file, cx);
        if fs::read(&file.path).expect("the file") == theirs {
            // It goes along with the merge.
            cx.run_until_parked();
            continue;
        }
        behind_a_merge += 1;
        the_change_fails_alone(&app, &file, cx);
        assert_eq!(entries(&file, OLD), 2);
        assert!(wanted_to_send(&app, cx), "{step}");
    }
    assert!(behind_a_merge > 0);
}

/// If the file is another program's by then, a push would find only that. It
/// waits for the next save, and that is what the sync says.
#[gpui::test]
fn an_edit_waits_if_the_file_has_changed_behind_it(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    app.start_edit(&file, "first", cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    until_the_change_follows(&app, &file, cx);
    // Their file is a vault too, so that a push could read it. It changed the
    // same entry in the same second, and here is nobody to ask.
    let ours = fs::read(&file.path).expect("the file");
    let at = file.changed_at(OLD);
    let theirs = with_username(&ours, OLD, &file.entry, "theirs", at);
    fs::write(&file.path, theirs).expect("the other program");
    cx.run_until_parked();
    let failed = PasswordChange::Failed(SaveTrouble::BothChanged);
    assert_eq!(app.result(&file, cx), Some(failed));
    app.state.read_with(cx, |state, _| {
        let status = state.sync_status();
        assert!(matches!(status, SyncStatus::Waiting), "{status:?}");
        let session = state.active_vault_session_id.expect("it is open");
        assert!(state.owes_a_push(session), "the next save sends it");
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
    // The question goes with a sync, and does not only go.
    assert_eq!(question(cx), None);
    assert!(wanted_to_send(&app, cx), "the copy may open now");
    merge(&app, &file, copy, cx);
    assert!(!wanted_to_send(&app, cx), "both have everything");
    assert_eq!(entries(&file, NEW), 2);
    assert!(app.is_settled(cx));
}

/// An upload from before the vault was connected anew says nothing about the
/// copy it has now.
#[gpui::test]
fn an_answer_of_a_former_copy_ends_no_key(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    drop(bind_to(&app, &file, cx));
    let before = app.state.read_with(cx, |state, _| {
        state.sync_session_for(&file.path).expect("unlocked")
    });
    let ended = app
        .state
        .update(cx, |state, cx| state.disconnect_sync_for(&file.path, cx));
    assert!(ended.is_ok());
    cx.run_until_parked();
    let cloud = bind_to(&app, &file, cx);
    cloud.go_online(false);
    app.change(&file, cx);
    assert_eq!(former_keys(&app, &file, cx), 1);
    app.state.update(cx, |state, _| {
        let session = state.vault_session_id_for(&file.path).expect("unlocked");
        let document = state.document_for_session(&file.path, session);
        let key = document.expect("unlocked").key_number();
        let etag = || "etag".to_string();
        assert!(
            state
                .record_upload_baseline(&file.path, before, etag(), etag(), key)
                .is_none()
        );
        assert!(
            state
                .adopt_fast_forward_baseline(&file.path, before, etag(), b"", key)
                .is_none()
        );
    });
    assert_eq!(former_keys(&app, &file, cx), 1);
}

/// Without a copy there is nothing the old password would still be good for.
#[gpui::test]
fn the_old_password_ends_with_the_sync(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    bind(&app, &file, cx);
    app.change(&file, cx);
    assert_eq!(former_keys(&app, &file, cx), 1);
    let ended = app
        .state
        .update(cx, |state, cx| state.disconnect_sync_for(&file.path, cx));
    assert!(ended.is_ok());
    cx.run_until_parked();
    assert_eq!(former_keys(&app, &file, cx), 0);
}

/// A vault gets its first copy while its password changes. Whichever comes
/// first: as long as the copy opens with the old password alone, the vault
/// keeps the key for it, and not for longer.
#[gpui::test(iterations = 40)]
fn a_first_copy_has_the_key_that_was_sent(cx: &mut TestAppContext) {
    for copy_first in [true, false] {
        let app = bench(cx);
        let file = app.open("personal.kdbx", cx);
        let cloud = TestCloud::with(Vec::new());
        let publish = |cx: &mut TestAppContext| {
            app.state.update(cx, |state, cx| {
                let remote = "/nowhere/personal.kdbx".into();
                state.publish_to_icloud(file.path.clone(), remote, cx);
                assert!(state.is_being_connected(&file.path));
            });
        };
        if copy_first {
            publish(cx);
        }
        app.start(&file, OLD, NEW, cx).expect("it begins");
        if !copy_first {
            publish(cx);
        }
        cx.run_until_parked();
        assert!(app.session_has(&file, NEW, cx));
        assert!(app.state.read_with(cx, |state, _| {
            state.has_sync_binding_for(&file.path) && state.connecting.is_none()
        }));
        let opens = |password| {
            Database::parse(&cloud.copy(), DatabaseKey::new().with_password(password)).is_ok()
        };
        assert_ne!(opens(OLD), opens(NEW));
        assert_eq!(former_keys(&app, &file, cx), usize::from(opens(OLD)));

        // Another device can still write to it, and the next sync ends that.
        let theirs = if opens(OLD) { OLD } else { NEW };
        cloud.put(with_theirs(&cloud.copy(), theirs));
        app.state.update(cx, |state, cx| state.sync_now(cx));
        cx.run_until_parked();
        assert_eq!(former_keys(&app, &file, cx), 0);
        assert_eq!(entries(&file, NEW), 2);
    }
}

/// A first copy that was given up or did not work leaves no old key behind.
#[gpui::test]
fn no_first_copy_leaves_no_old_key(cx: &mut TestAppContext) {
    // Also at the second try, after one that has failed.
    for (cancelled, was_there, before) in [
        (true, false, SyncStatus::Disconnected),
        (false, false, SyncStatus::Disconnected),
        (true, false, SyncStatus::Failed("no".into())),
        (false, false, SyncStatus::Failed("no".into())),
        (true, true, SyncStatus::Disconnected),
    ] {
        let app = bench(cx);
        let file = app.open("personal.kdbx", cx);
        let (session, operation) = app.state.update(cx, |state, _| {
            state.sync_status = before;
            let operation = state.connect_operations.advance();
            state.connecting = Some((file.path.clone(), operation));
            (state.sync_session_for(&file.path), operation)
        });
        app.change(&file, cx);
        assert_eq!(former_keys(&app, &file, cx), 1, "it may be there");
        app.state.update(cx, |state, cx| {
            if cancelled {
                state.unwind_connect_flow();
            }
            let error = crate::sync::service::ServiceError::LocalVault("no".into());
            let none = String::new();
            let binding = SyncBinding {
                config: SyncConfig::new_icloud(file.path.clone(), "/".into(), none.clone(), none),
                access_token: AccessToken::provider_placeholder(),
            };
            let made = match was_there {
                true => Ok(Some((binding, KeyNumber::default()))),
                false => Err(error.into()),
            };
            let session = session.expect("unlocked");
            if let Copied::TooLate(made) = state.copy_came(&file.path, session, operation, made) {
                state.cancel_the_copy(&file.path, Some(made), cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(former_keys(&app, &file, cx), 0, "cancelled: {cancelled}");
    }
}

/// A copy that opens with none of the vault's keys has a password of its own,
/// so nobody says that it has the old one. The key stays all the same: whoever
/// put this copy there can put the one from before back.
#[gpui::test]
fn a_copy_with_its_own_password_ends_no_key(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let cloud = bind_to(&app, &file, cx);
    let before = cloud.copy();
    let mut database =
        Database::parse(&before, DatabaseKey::new().with_password(OLD)).expect("the copy opens");
    let mut foreign = Vec::new();
    database.root_mut().add_entry();
    database
        .save(
            &mut foreign,
            DatabaseKey::new().with_password("SENTINEL-THIRD"),
        )
        .expect("its bytes");
    cloud.put(foreign);
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    let question = |cx: &TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.sync_question(&file.path))
    };
    let says_it_has_the_old = |cx: &TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let vault = state.unlocked_vault(&file.path).expect("unlocked");
            vault.sync.expect("it is synced").old_password
        })
    };
    assert_eq!(question(cx), Some(SyncQuestion::OtherPassword));

    // Also not while the sync after the change has not come far.
    cloud.go_online(false);
    app.change(&file, cx);
    assert_eq!(question(cx), None, "the next sync finds out");
    assert!(!says_it_has_the_old(cx));
    assert_eq!(former_keys(&app, &file, cx), 1);
    cloud.go_online(true);
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    assert_eq!(question(cx), Some(SyncQuestion::OtherPassword));
    assert!(!says_it_has_the_old(cx));

    cloud.put(with_theirs(&before, OLD));
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    assert_eq!(question(cx), None);
    assert_eq!(entries(&file, NEW), 2, "it opened and is merged");
    assert_eq!(former_keys(&app, &file, cx), 0);
}
