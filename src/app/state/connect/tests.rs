//! A vault that comes to this Mac, a first copy and a new sign-in are each about
//! one vault. Another one can be in front meanwhile, and what is said and closed
//! at the end is never about that one.

use std::cell::Cell;
use std::task::{Poll, Waker};

use ::keepass::Database;
use gpui::{Entity, TestAppContext};

use super::*;
use crate::app::read::VaultSession;
use crate::i18n::{Language, shown_in};
use crate::sync::config::SyncProvider;
use crate::sync::http::fake;
use crate::sync::icloud::fake_drive;
use crate::sync::service::{NotCopied, ServiceError};
use crate::ui::windows::panel::tests::run_in_own_home;

fn path(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-connect-tests/{name}.kdbx").into()
}

fn open(state: &mut AppState, path: PathBuf) {
    state.park_active();
    let database = Database::new();
    let snapshot = crate::keepass::repository::snapshot_from_database(&database);
    let document = VaultDocument::new(database, snapshot, "pw".into(), None);
    state.open_for_test(path, document);
}

/// "Mine", and "Other" in front of it, with an error of its own.
fn mine_behind_another(cx: &mut TestAppContext) -> Entity<AppState> {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, _| {
        open(state, path("Mine"));
        open(state, path("Other"));
        state.sync_status = SyncStatus::Failed(SyncFailure::Offline.into());
    });
    state
}

fn status(state: &AppState, name: &str) -> String {
    format!(
        "{:?}",
        state.sync_status_for(&path(name)).expect("unlocked")
    )
}

fn notice(state: &mut AppState) -> String {
    state.take_pending_notice().unwrap_or_default()
}

/// The new sign-in of a vault, as far as the state knows it. It leads nowhere.
fn sign_in(vault: PathBuf) -> SyncConfig {
    let none = String::new();
    SyncConfig::new_icloud(vault.clone(), vault, none.clone(), none)
}

/// The vault is getting its first copy, as far as the state knows.
fn publish(state: &mut AppState, vault: PathBuf) -> CopyNumber {
    state.a_copy_begins(&vault).0
}

/// A first copy of the vault is there. It leads nowhere, like [`sign_in`].
fn made(vault: PathBuf) -> Result<Option<(SyncBinding, KeyNumber)>, NotCopied> {
    let binding = SyncBinding {
        config: sign_in(vault),
        access_token: AccessToken::provider_placeholder(),
    };
    Ok(Some((binding, KeyNumber::default())))
}

const CONNECTING: &str = "Connecting";
const DISCONNECTED: &str = "Disconnected";
const FAILED: &str = "Failed(NotSynced { why: Offline, exactly: None, restores: None })";

/// Whoever goes on to something else does not wait for the vault any more that
/// is on its way here, and no page does. A first copy is not a part of that.
#[gpui::test]
fn whoever_goes_on_waits_for_no_vault(cx: &mut TestAppContext) {
    type Goes = fn(&mut AppState, &mut Context<AppState>);
    fn opens(name: &str, state: &mut AppState, cx: &mut Context<AppState>) {
        state.open_vault_file(path(name), Path::new("/nonexistent/copies"), cx);
    }
    let ways: [Goes; 6] = [
        |state, cx| assert!(state.close_overlay(cx)),
        |state, cx| state.open_overlay(Overlay::VaultSwitcher, cx),
        |state, cx| state.leave_lock_screen(cx),
        |state, cx| opens("Locked", state, cx),
        // These two are unlocked, behind the other one and in front.
        |state, cx| opens("Mine", state, cx),
        |state, cx| opens("Other", state, cx),
    ];
    let steps = [
        ConnectFlow::Downloading,
        ConnectFlow::FromICloudDrive,
        ConnectFlow::Failed,
    ];
    for (way, goes) in ways.into_iter().enumerate() {
        for step in steps {
            let state = mine_behind_another(cx);
            let heard = Rc::new(Cell::new(false));
            let hears = heard.clone();
            cx.update(|cx| cx.observe(&state, move |_, _| hears.set(true)).detach());
            state.update(cx, |state, cx| {
                publish(state, path("Mine"));
                state.overlay = Overlay::Connect;
                state.connect_flow = Some(step);
                let operation = state.connect_operations.advance();
                assert!(state.connects_another());
                goes(state, cx);
                assert!(!state.connects_another(), "{way} {step:?}");
                assert_ne!(state.overlay, Overlay::Connect);
                assert_eq!(state.connect_flow, None);
                assert!(!state.connect_operations.is_current(operation));
                assert_eq!(status(state, "Mine"), CONNECTING);
                assert_eq!(status(state, "Other"), FAILED);
                assert_eq!(notice(state), "", "whoever cancels knows it");
            });
            cx.run_until_parked();
            assert!(
                heard.get(),
                "the page that waits hears of it: {way} {step:?}"
            );
        }
    }
}

/// A shared vault can be fetched and given up in a window of its own. No page
/// goes on waiting for a file from iCloud Drive then.
#[gpui::test]
fn a_shared_vault_ends_the_wait_for_another_one(cx: &mut TestAppContext) {
    let state = mine_behind_another(cx);
    state.update(cx, |state, cx| {
        state.overlay = Overlay::Connect;
        state.connect_flow = Some(ConnectFlow::FromICloudDrive);
        let token = AccessToken::provider_placeholder();
        let file = DriveItemHit {
            item_id: "item".into(),
            site_id: "site".into(),
            drive_id: "drive".into(),
            name: "New.kdbx".into(),
            web_url: "https://example.sharepoint.com/New.kdbx".into(),
            path: "/drives/drive/root:".into(),
            last_modified: "2026-01-02T03:04:05Z".into(),
        };
        let fetched = state.fetch_shared_vault(file, token, None, path("New"), cx);
        assert_eq!(state.connect_flow, Some(ConnectFlow::Downloading));
        assert_eq!(state.overlay, Overlay::None);
        state.stop_fetching(cx);
        assert!(!state.connects_another());
        drop(fetched);
    });
}

/// Another vault comes to the front while the first copy is made. What comes of
/// it is about its own vault, also what is said.
#[gpui::test]
fn a_first_copy_says_so_at_its_own_vault(cx: &mut TestAppContext) {
    for has_worked in [true, false] {
        mine_behind_another(cx).update(cx, |state, cx| {
            let copy = publish(state, path("Mine"));
            state.overlay = Overlay::NotSaved;
            assert_eq!(status(state, "Mine"), CONNECTING);
            assert_eq!(status(state, "Other"), FAILED);
            let session = state.vault_session_id_for(&path("Mine")).expect("unlocked");
            let made = match has_worked {
                true => made(path("Mine")),
                false => Err(ServiceError::LocalVault("no".into()).into()),
            };
            let copied = state.copy_came(copy, session, made, cx);
            assert_eq!(matches!(copied, Copied::Tied), has_worked);
            assert_eq!(matches!(copied, Copied::Not(_)), !has_worked);
            // The first sync begins at once.
            let expected = [DISCONNECTED, "Syncing"][usize::from(has_worked)];
            assert_eq!(status(state, "Mine"), expected);
            assert_eq!(status(state, "Other"), FAILED);
            assert_eq!(state.overlay, Overlay::NotSaved);
        });
    }
}

/// What is saved while a copy is being made goes out with its first sync. Until
/// then it waits nowhere else, where it would come later and be older.
#[gpui::test]
fn a_save_during_a_copy_waits_for_its_first_sync(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = path("Mine");
        open(state, vault.clone());
        let before = state.sync_session_for(&vault).expect("it is open");
        publish(state, vault.clone());
        for something_is_sent in [false, true] {
            if something_is_sent {
                // By the sync that the vault had before.
                let push = QueuedSync::new(before);
                state.syncs_in_flight.insert(vault.clone(), push);
            }
            state.sync_now_for_path(&vault, cx);
            assert!(state.pushes_awaiting_restore.is_empty());
            let mut pushes = state.syncs_in_flight.values();
            assert!(pushes.all(|push| push.pending.is_none()));
            assert_eq!(status(state, "Mine"), CONNECTING);
        }
    });
}

/// A push from before a disconnect is still on its way when somebody saves. The
/// vault has no sync any more, so it waits for nothing and does not say that it
/// syncs.
#[gpui::test]
fn a_vault_without_a_sync_waits_for_no_old_push(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = path("Mine");
        open(state, vault.clone());
        let before = state.sync_session_for(&vault).expect("it is open");
        state.unbind(&vault);
        let push = QueuedSync::new(before);
        state.syncs_in_flight.insert(vault.clone(), push);
        state.sync_now_for_path(&vault, cx);
        assert_eq!(status(state, "Mine"), DISCONNECTED);
        assert!(state.pushes_awaiting_restore.is_empty());
        assert!(state.syncs_in_flight[&vault].pending.is_none());
    });
}

/// A lock came before the copy had begun. That there is none is only said if the
/// vault has no other: one that could not be taken back is still its copy.
#[gpui::test]
fn a_copy_that_never_began_is_only_missed_if_there_is_no_other(cx: &mut TestAppContext) {
    use crate::sync::config;
    for has_another in [false, true] {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let vault = path("Never begun");
            open(state, vault.clone());
            if has_another {
                config::save(&sign_in(vault.clone())).expect("they are written");
            }
            let session = state.vault_session_id_for(&vault).expect("it is open");
            let copy = publish(state, vault.clone());
            state.no_copy_begins_any_more();
            let came = state.copy_came(copy, session, Ok(None), cx);
            assert_eq!(matches!(came, Copied::LockedBefore), !has_another);
        });
        config::delete(&path("Never begun")).expect("they are gone");
    }
}

/// Two copies of one vault can be on their way, one of them behind the other. A
/// disconnect ends both.
#[gpui::test]
fn a_disconnect_ends_every_copy_of_the_vault(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let (mine, other) = (path("Mine"), path("Other"));
        let [first, second] = [(); 2].map(|()| state.a_copy_begins(&mine).1);
        let (_, others) = state.a_copy_begins(&other);
        state.disconnect_the_copy(&mine, cx);
        let may_begin = [first, second, others].map(|copy| copy.load(Ordering::Acquire));
        assert_eq!(may_begin, [false, false, true]);
    });
}

/// The window of a copy can still be open when the first sync finds a change of
/// another Mac. Closing it changes nothing then.
#[gpui::test]
fn a_copy_with_a_change_of_another_mac_cannot_be_cancelled(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = path("Mine");
        open(state, vault.clone());
        let session = state.vault_session_id_for(&vault).expect("it is open");
        let copy = publish(state, vault.clone());
        let _ = state.copy_came(copy, session, made(vault.clone()), cx);
        state.their_change_comes(&vault, cx);
        state.cancel_the_copy(copy, cx);
        assert!(state.is_tied_to_the_new(copy));
        assert!(state.has_sync_binding_for(&vault));
    });
}

/// The window of a copy closes with a lock, and so does the time to cancel it. What
/// is still being made is remembered.
#[gpui::test]
fn a_lock_ends_the_time_to_cancel_a_copy(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let (mine, other) = (path("Mine"), path("Other"));
        open(state, mine.clone());
        let session = state.vault_session_id_for(&mine).expect("it is open");
        let copy = publish(state, mine.clone());
        publish(state, other.clone());
        let _ = state.copy_came(copy, session, made(mine), cx);
        assert!(state.is_tied_to_the_new(copy));
        assert!(state.lock_vault(cx));
        assert!(!state.is_tied_to_the_new(copy));
        assert!(state.settings_are_in_doubt(&other));
    });
}

/// A copy is there before anybody has heard that the one before it is gone. Until
/// then its sync waits, and that end begins it.
#[gpui::test]
fn the_end_of_an_older_copy_begins_the_first_sync(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = path("Mine");
        open(state, vault.clone());
        let session = state.vault_session_id_for(&vault).expect("it is open");
        let older = publish(state, vault.clone());
        state.cancel_the_copy(older, cx);
        let copy = publish(state, vault.clone());
        let _ = state.copy_came(copy, session, made(vault.clone()), cx);
        assert!(!state.syncs_in_flight.contains_key(&vault));
        let _ = state.copy_came(older, session, Ok(None), cx);
        assert!(state.syncs_in_flight.contains_key(&vault));
    });
}

/// A vault is on its way to this Mac, and two others get their first copy.
/// Nothing ends anything else, and "Cancel" ends only its own copy.
#[gpui::test]
fn two_vaults_can_get_a_copy_at_once(cx: &mut TestAppContext) {
    mine_behind_another(cx).update(cx, |state, cx| {
        let operation = state.connect_operations.advance();
        state.connect_flow = Some(ConnectFlow::Downloading);
        let make = |_: &Path, _: &Arc<Vec<u8>>| -> Result<Made, NotCopied> {
            Err(ServiceError::LocalVault("no".into()).into())
        };
        let copies = ["Mine", "Other"].map(|name| {
            let copy = state.copy_to_a_cloud(&path(name), make, cx);
            copy.expect("it has none")
        });
        assert!(state.copy_to_a_cloud(&path("Mine"), make, cx).is_none());
        for name in ["Mine", "Other"] {
            assert_eq!(status(state, name), CONNECTING);
        }
        state.cancel_the_copy(copies[1].0, cx);
        assert_eq!(status(state, "Mine"), CONNECTING);
        assert_eq!(status(state, "Other"), DISCONNECTED);
        assert!(state.connect_operations.is_current(operation));
        assert_eq!(state.connect_flow, Some(ConnectFlow::Downloading));
        assert_eq!(notice(state), "");
    });
}

/// Somebody opens a file in iCloud Drive and asks for another vault before it
/// has come. If it goes away meanwhile, no page waits for it, so a notice says
/// what became of it, in words and not with the error.
#[gpui::test]
fn a_file_that_nobody_waits_for_any_more_is_named(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let drive = folder.path().join("drive");
    std::fs::create_dir(&drive).expect("a folder");
    fake_drive::add(&drive);
    for (language, says) in [
        (
            Language::English,
            "“Gone.kdbx” did not arrive from iCloud Drive. Try again.",
        ),
        (
            Language::German,
            "iCloud Drive hat „Gone.kdbx“ nicht geliefert. Versuch es noch einmal.",
        ),
    ] {
        let state = mine_behind_another(cx);
        let file = drive.join("Gone.kdbx");
        std::fs::write(&file, "a vault").expect("a file");
        shown_in::with(language, || {
            state.update(cx, |state, cx| {
                state.open_vault_file(file.clone(), &folder.path().join("copies"), cx);
                assert!(state.is_fetching());
                std::fs::remove_file(&file).expect("it was there");
                state.request_password(path("New"), cx);
                assert_eq!(notice(state), "");
            });
            cx.run_until_parked();
        });
        state.update(cx, |state, _| {
            assert_eq!(notice(state), says);
            assert!(state.connect_flow.is_none());
            assert_eq!(state.pending_unlock_path(), Some(path("New")));
        });
    }
}

/// No vault comes to a place that belongs to an open one, or into iCloud Drive,
/// where it would be its own copy.
#[gpui::test]
fn a_vault_does_not_come_to_a_place_that_cannot_be(cx: &mut TestAppContext) {
    let drive = tempfile::tempdir().expect("a folder");
    fake_drive::add(drive.path());
    for place in [path("Mine"), drive.path().join("New.kdbx")] {
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            state.overlay = Overlay::Connect;
            state.connect_icloud_existing("/nowhere/New.kdbx".into(), place.clone(), cx);
            assert!(state.fetching_failed());
        });
        cx.run_until_parked();
        state.update(cx, |state, _| {
            assert!(state.fetching_failed());
            assert_eq!(notice(state), "", "the page says it that asked");
            assert_eq!(status(state, "Other"), FAILED);
        });
    }
}

/// A vault comes out of iCloud Drive while somebody writes an entry. It does
/// not take its place, and it is not lost either.
#[gpui::test]
fn a_vault_that_arrives_leaves_an_editor_alone(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_vault_that_arrives_leaves_an_editor_alone",
    ) {
        return;
    }
    let folder = tempfile::tempdir().expect("a folder");
    let drive = folder.path().join("drive");
    std::fs::create_dir(&drive).expect("a folder");
    fake_drive::add(&drive);
    let there = drive.join("New.kdbx");
    let config = ::keepass::config::DatabaseConfig {
        kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    };
    let mut bytes = Vec::new();
    let key = ::keepass::DatabaseKey::new().with_password("pw");
    let database = Database::with_config(config);
    database.save(&mut bytes, key).expect("the vault's bytes");
    std::fs::write(&there, bytes).expect("a file");
    for is_edited in [true, false] {
        let copy = folder.path().join(format!("Copy {is_edited}.kdbx"));
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            let form = state.vault_session_id_for(&path("Other"));
            let form = form.filter(|_| is_edited).map(|id| VaultSession(Some(id)));
            state.ask_for_an_unsaved_form(move |_| form);
            state.overlay = Overlay::Connect;
            state.connect_icloud_existing(there.clone(), copy.clone(), cx);
        });
        cx.run_until_parked();
        assert!(copy.exists(), "it was fetched");
        state.update(cx, |state, _| {
            let said = notice(state);
            assert_eq!(said.contains("is on this Mac now"), is_edited);
            assert_eq!(state.is_active_vault(&path("Other")), is_edited);
            assert_eq!(state.overlay, Overlay::None);
            let is_listed = state.recents().iter().any(|recent| recent.path == copy);
            assert_eq!(is_listed, is_edited);
            assert_eq!(state.pending_unlock_path() == Some(copy), !is_edited);
            assert!(state.connect_flow.is_none());
        });
    }
}

/// Whoever has cancelled does not have to hear that nothing came of it, but
/// that something can be there.
#[gpui::test]
fn a_cancelled_copy_only_says_what_is_there(cx: &mut TestAppContext) {
    let nothing = || NotCopied::from(ServiceError::LocalVault("no".into()));
    let stays = || NotCopied::CopyStays {
        why: Box::new(ServiceError::SettingsChanged),
        place: "/drive/Mine.kdbx".into(),
    };
    for (cancelled, why, is_said) in [
        (true, nothing(), false),
        (true, stays(), true),
        (false, nothing(), true),
        (false, stays(), true),
    ] {
        mine_behind_another(cx).update(cx, |state, cx| {
            let copy = publish(state, path("Mine"));
            if cancelled {
                state.cancel_the_copy(copy, cx);
            }
            let session = state.vault_session_id_for(&path("Mine")).expect("unlocked");
            let copied = state.copy_came(copy, session, Err(why), cx);
            assert_eq!(matches!(copied, Copied::Not(_)), is_said);
            assert_eq!(status(state, "Mine"), DISCONNECTED);
        });
    }
}

/// What was written is what the vault goes on with: the settings as they are
/// on disk by then, and the account that signed in.
#[gpui::test]
fn a_new_sign_in_arrives_in_the_vault(cx: &mut TestAppContext) {
    use crate::sync::{config, service, tokens};
    let keychain = tokens::fake::empty();
    let _microsoft = fake::serve(|asked| {
        let path = asked.url.split('?').next().unwrap_or_default();
        let answer = match path.rsplit('/').next() {
            Some("me") => r#"{"id": "arrives", "mail": "arrives@example.invalid"}"#,
            Some("token") => r#"{"access_token": "a", "refresh_token": "new", "expires_in": 3600}"#,
            _ => r#"{"id": "file", "eTag": "e", "name": "vault.kdbx"}"#,
        };
        (200, answer.into())
    });
    let state = cx.new(|_| AppState::default());
    let vault = path("a new sign-in arrives");
    let mut old = sign_in(vault.clone());
    old.provider = SyncProvider::SharePoint;
    old.account_email = "Arrives@example.invalid".into();
    config::save(&old).unwrap();
    let token = AccessToken {
        refresh_token: "new".into(),
        ..AccessToken::provider_placeholder()
    };
    state.update(cx, |state, cx| {
        open(state, vault.clone());
        state.sync_status = SyncStatus::Reconnect;
        let (settings, token) = service::sign_in_again(old, token).expect("it is stored");
        state.signed_in_again(settings, token, cx);
    });
    cx.run_until_parked();
    let written = config::load(&vault).unwrap().expect("settings");
    assert_eq!(written.account_id, config::AccountId::new("arrives"));
    assert_eq!(written.account_email, "arrives@example.invalid");
    state.read_with(cx, |state, _| {
        let bound = state.sync_binding().expect("it syncs again");
        assert_eq!(bound.config, written);
    });
    assert_eq!(keychain.entries(), [("arrives".into(), "new".into())]);
    service::disconnect(&vault).unwrap();
}

/// One sign-in is enough for all vaults of an account, wherever they are. One of
/// another account still asks for its own, and one that syncs is left alone.
#[gpui::test]
fn a_new_sign_in_is_good_for_every_vault_of_the_account(cx: &mut TestAppContext) {
    use crate::sync::{config, tokens};
    tokens::fake::empty().put("one-for-all", "new");
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = asked.clone();
    let _microsoft = fake::serve(move |asked| {
        let address = asked.url.split('?').next().unwrap();
        if address.ends_with("/token") {
            assert!(asked.body.contains("refresh_token=new"), "the new one");
            let token = r#"{"access_token": "a", "refresh_token": "new", "expires_in": 3600}"#;
            return (200, token.into());
        }
        if address.ends_with("/me/drive") {
            return (404, String::new());
        }
        let file = address.split("/items/").nth(1).expect("a file");
        let file = file.trim_end_matches("/content").to_owned();
        log.borrow_mut().push(file.clone());
        (
            200,
            format!(r#"{{"id": "{file}", "eTag": "same", "name": "v.kdbx"}}"#),
        )
    });
    let folder = tempfile::tempdir().expect("a folder");
    let vault = |name: &str| folder.path().join(format!("{name}.kdbx"));
    let settings = |name: &str, account| {
        let settings = SyncConfig {
            provider: SyncProvider::SharePoint,
            account_id: config::AccountId::new(account),
            account_email: "one@for-all.invalid".into(),
            drive_id: "drive".into(),
            item_id: name.into(),
            // Nothing is new, here or there.
            last_etag: "same".into(),
            uploaded_local_revision: Some(AppState::make_file_for_test(&vault(name))),
            last_exchange: Default::default(),
            remote_bookmark: None,
            ..sign_in(vault(name))
        };
        config::save(&settings).unwrap();
        settings
    };
    let mine = settings("mine", "one-for-all");
    // Of the same account, and not open.
    settings("closed", "one-for-all");
    let needed = || SyncStatus::Reconnect;
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        for (name, account, status, is_bound) in [
            ("mine", "one-for-all", needed(), false),
            // Its sign-in ran out while it was open, and before that.
            ("was bound", "one-for-all", needed(), true),
            ("never bound", "one-for-all", needed(), false),
            ("syncs", "one-for-all", SyncStatus::Idle, true),
            // Somebody is connecting it with something else.
            ("connects", "one-for-all", SyncStatus::Connecting, false),
            ("another", "not-this-one", needed(), true),
        ] {
            let config = match name {
                "mine" => mine.clone(),
                _ => settings(name, account),
            };
            state.open_file_for_test(&vault(name));
            state.sync = is_bound.then(|| SyncBinding {
                config,
                access_token: AccessToken {
                    expires_at: std::time::SystemTime::UNIX_EPOCH,
                    ..AccessToken::provider_placeholder()
                },
            });
            state.sync_status = status;
        }
        assert!(state.is_active_vault(&vault("another")));
        let token = AccessToken::provider_placeholder();
        state.signed_in_again(mine, token, cx);
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        let has_synced = |name| {
            let status = state.sync_status_for(&vault(name));
            matches!(status, Some(SyncStatus::Synced { .. }))
        };
        let status = |name| format!("{:?}", state.sync_status_for(&vault(name)).unwrap());
        for name in ["mine", "was bound", "never bound"] {
            assert!(has_synced(name), "{name}");
        }
        assert_eq!(status("syncs"), "Idle");
        assert_eq!(status("connects"), CONNECTING);
        assert_eq!(status("another"), "Reconnect");
        assert!(state.sync_status_for(&vault("closed")).is_none());
        assert!(state.is_active_vault(&vault("another")), "still in front");
    });
    let mut asked = asked.take();
    asked.sort_unstable();
    asked.dedup();
    assert_eq!(asked, ["mine", "never%20bound", "was%20bound"]);
}

/// Somebody disconnects the vault while the new sign-in is being stored, or
/// connects it with another file. The one from before does not come back.
#[gpui::test]
fn a_new_sign_in_is_only_good_for_the_file_it_was_for(cx: &mut TestAppContext) {
    use crate::sync::config;
    let _server = fake::serve(|asked| panic!("{} {}", asked.method, asked.url));
    let file = |item: &str| SyncConfig {
        provider: SyncProvider::SharePoint,
        item_id: item.into(),
        remote_bookmark: None,
        ..sign_in(path("Mine"))
    };
    let failed = SyncStatus::Failed(SyncFailure::Offline.into());
    let has_failed = format!("{failed:?}");
    for (expected, next) in [
        (DISCONNECTED, None),
        (CONNECTING, None),
        ("Idle", Some((file("next"), SyncStatus::Idle))),
        (&has_failed, Some((file("next"), failed))),
    ] {
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            bind(state, file("before"));
            state.route_sync_status(&path("Mine"), SyncStatus::Reconnect);
            assert!(state.unbind(&path("Mine")));
            if expected == CONNECTING {
                publish(state, path("Mine"));
            }
            if let Some((next, status)) = &next {
                bind(state, next.clone());
                state.route_sync_status(&path("Mine"), status.clone());
            }
            let token = AccessToken::provider_placeholder();
            let signed_in = SyncConfig {
                authenticated_at: Some(7),
                ..file("before")
            };
            state.signed_in_again(signed_in, token, cx);
        });
        cx.run_until_parked();
        state.update(cx, |state, _| {
            assert_eq!(status(state, "Mine"), expected);
            assert_eq!(settings(state, "Mine"), next.map(|(next, _)| next));
            assert_eq!(status(state, "Other"), FAILED);
        });
        assert_eq!(config::load(&path("Mine")).unwrap(), None);
    }
}

/// A vault from 0.9.6 has no id in its settings, and its entry in the keychain
/// goes with the new sign-in. So the ones in memory have to change, whatever the
/// vault does at that moment, or the next upload writes the old ones again.
#[gpui::test]
fn a_new_sign_in_is_known_to_a_vault_that_does_not_wait_for_it(cx: &mut TestAppContext) {
    use crate::sync::config::AccountId;
    let before = SyncConfig {
        provider: SyncProvider::SharePoint,
        account_email: "me@before.invalid".into(),
        item_id: "file".into(),
        remote_bookmark: None,
        last_etag: "newer than on disk".into(),
        ..sign_in(path("Mine"))
    };
    let signed_in = SyncConfig {
        account_id: AccountId::new("me"),
        tenant: Some("nordhafen.onmicrosoft.com".into()),
        authenticated_at: Some(7),
        last_etag: "older".into(),
        ..before.clone()
    };
    let now = SyncConfig {
        last_etag: before.last_etag.clone(),
        ..signed_in.clone()
    };
    // The account has got a new address meanwhile, which only the id says.
    let had_another_address = SyncConfig {
        account_id: signed_in.account_id.clone(),
        account_email: "me@long-ago.invalid".into(),
        ..before.clone()
    };
    let another = SyncConfig {
        account_id: AccountId::new("another"),
        ..before.clone()
    };
    let perhaps_another = SyncConfig {
        account_email: "somebody@before.invalid".into(),
        ..before.clone()
    };
    for (known, expected) in [
        (&before, now.clone()),
        (&had_another_address, now),
        (&another, another.clone()),
        (&perhaps_another, perhaps_another.clone()),
    ] {
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            bind(state, known.clone());
            state.route_sync_status(&path("Mine"), SyncStatus::Syncing);
            let token = AccessToken::provider_placeholder();
            state.signed_in_again(signed_in.clone(), token, cx);
            assert_eq!(settings(state, "Mine"), Some(expected));
            assert_eq!(status(state, "Mine"), "Syncing");
        });
    }
}

/// Its last sync has failed for another reason, and nothing would tell somebody
/// that the vault is still not in step. A question to somebody stays.
#[gpui::test]
fn a_new_sign_in_tries_again_what_has_failed(cx: &mut TestAppContext) {
    let vault = Synced::new("failed-before");
    let failed = SyncStatus::Failed(SyncFailure::Offline.into());
    for (before, expected) in [(failed, "Synced"), (SyncStatus::Waiting, "Waiting")] {
        let state = vault.open(before, cx);
        state.update(cx, |state, cx| {
            state.signed_in_again(vault.settings.clone(), run_out(), cx);
        });
        cx.run_until_parked();
        assert_eq!(vault.status(&state, cx), expected);
    }
}

/// Microsoft has refused the old sign-in, and before anybody hears of it somebody
/// has signed in again. The page says "done", so nobody may be asked once more.
/// Either of the two can be heard first, so it runs several times.
#[gpui::test(iterations = 8)]
fn a_refusal_that_was_on_its_way_counts_for_nothing(cx: &mut TestAppContext) {
    type Begin = fn(&mut AppState, &Synced, &mut Context<AppState>);
    let work: [Begin; 4] = [
        |state, vault, cx| {
            state.unbind(&vault.settings.local_path);
            state.try_restore_sync_binding(vault.settings.local_path.clone(), cx);
        },
        |state, vault, cx| {
            state.sync_now_for_path(&vault.settings.local_path, cx);
        },
        |state, _, cx| state.auto_sync_all(cx),
        // The upload after both versions came together.
        |state, vault, cx| {
            let target = &vault.settings.local_path;
            let session = state.sync_session_for(target).expect("open");
            let (theirs, etag) = (vault.from_before.clone(), "same".to_owned());
            state.handle_remote_conflict_for(target, session, theirs, etag, cx);
        },
    ];
    for (number, begin) in work.into_iter().enumerate() {
        for signs_in in [true, false] {
            let vault = Synced::new(&format!("on-its-way-{number}-{signs_in}"));
            let state = vault.open(SyncStatus::Idle, cx);
            vault.microsoft.refuses.set(true);
            let (microsoft, settings) = (vault.microsoft.clone(), vault.settings.clone());
            state.update(cx, |_, cx| {
                cx.spawn(async move |state, cx| {
                    std::future::poll_fn(|cx| microsoft.has_refused(cx)).await;
                    if signs_in {
                        let _ = state.update(cx, |state, cx| {
                            state.signed_in_again(settings, run_out(), cx);
                        });
                    }
                })
                .detach();
            });
            // It waits before anything else begins, so it hears of it first.
            cx.run_until_parked();
            state.update(cx, |state, cx| begin(state, &vault, cx));
            cx.run_until_parked();
            let status = vault.status(&state, cx);
            // One that is only restored has not looked at any file yet.
            let is_ready = status == "Synced" || number == 0 && status == "Idle";
            assert_eq!(is_ready, signs_in, "{number}: {status}");
            assert!(is_ready || status == "Reconnect", "{number}: {status}");
        }
    }
}

/// The merged vault is written before it is sent, and somebody signs in again
/// while that takes its time. What is sent then goes with the new sign-in, and
/// nobody asks with the old one.
#[gpui::test(iterations = 8)]
fn a_new_sign_in_counts_while_a_merge_is_written(cx: &mut TestAppContext) {
    let vault = Synced::new("while-it-is-written");
    let state = vault.open(SyncStatus::Idle, cx);
    let place = &vault.settings.local_path;
    vault.microsoft.refuses.set(true);
    state.update(cx, |state, cx| {
        let session = state.sync_session_for(place).expect("open");
        let (theirs, etag) = (vault.from_before.clone(), "same".to_owned());
        state.handle_remote_conflict_for(place, session, theirs, etag, cx);
    });
    let is_written = |cx: &TestAppContext| {
        state.read_with(cx, |state, _| state.saves_in_flight.contains_key(place))
    };
    while !is_written(cx) {
        assert!(cx.executor().tick(), "nothing was written");
    }
    state.update(cx, |state, cx| {
        let token = AccessToken {
            expires_at: std::time::SystemTime::now() + std::time::Duration::from_secs(3600),
            ..run_out()
        };
        state.signed_in_again(vault.settings.clone(), token, cx);
    });
    assert!(is_written(cx), "somebody signs in before that is done");
    cx.run_until_parked();
    assert_eq!(vault.status(&state, cx), "Synced");
    assert!(vault.microsoft.refuses.get(), "it was not asked");
}

/// Somebody disconnects the vault from Terminal while it is being restored, and
/// signs in again for another one. It does not go on being restored for ever.
#[gpui::test]
fn a_vault_without_settings_is_not_restored_for_ever(cx: &mut TestAppContext) {
    let vault = Synced::new("not-for-ever");
    let state = vault.open(SyncStatus::Idle, cx);
    let place = &vault.settings.local_path;
    state.update(cx, |state, cx| {
        state.unbind(place);
        state.try_restore_sync_binding(place.clone(), cx);
        crate::sync::config::delete(place).expect("gone");
        state.sign_ins += 1;
    });
    assert_eq!(vault.status(&state, cx), "Restoring");
    cx.run_until_parked();
    assert_eq!(vault.status(&state, cx), "Disconnected");
}

/// A token that is only good for asking for the next one.
fn run_out() -> AccessToken {
    AccessToken {
        expires_at: std::time::SystemTime::UNIX_EPOCH,
        ..AccessToken::provider_placeholder()
    }
}

fn bind(state: &mut AppState, config: SyncConfig) {
    let vault = config.local_path.clone();
    let session = state.sync_session_for(&vault).expect("unlocked");
    let binding = SyncBinding {
        config,
        access_token: run_out(),
    };
    assert!(state.rebind_sync_for_session(&vault, session, binding));
}

/// The settings of its sync in memory.
fn settings(state: &AppState, name: &str) -> Option<SyncConfig> {
    let (settings, _) = state.snapshot_sync_inputs(&path(name))?;
    Some(settings)
}

/// A vault that syncs with Microsoft, and nothing is new there.
struct Synced {
    settings: SyncConfig,
    /// The vault without its last entry.
    from_before: Vec<u8>,
    microsoft: Rc<Microsoft>,
    _folder: tempfile::TempDir,
    _server: fake::Serving,
}

#[derive(Default)]
struct Microsoft {
    /// Refuses the next sign-in.
    refuses: Cell<bool>,
    has_refused: Cell<bool>,
    waits_for_that: Cell<Option<Waker>>,
}

impl Microsoft {
    fn answer(&self, asked: &fake::Asked) -> (u16, String) {
        if !asked.url.ends_with("/token") {
            let file = r#"{"id": "file", "eTag": "same", "name": "v.kdbx"}"#;
            return (200, file.into());
        }
        if self.refuses.take() {
            self.has_refused.set(true);
            self.waits_for_that.take().expect("somebody waits").wake();
            return (400, r#"{"error": "invalid_grant"}"#.into());
        }
        let token = r#"{"access_token": "a", "refresh_token": "same", "expires_in": 3600}"#;
        (200, token.into())
    }

    fn has_refused(&self, cx: &std::task::Context<'_>) -> Poll<()> {
        self.waits_for_that.set(Some(cx.waker().clone()));
        match self.has_refused.get() {
            true => Poll::Ready(()),
            false => Poll::Pending,
        }
    }
}

impl Synced {
    /// `account` is for this test alone. All of a process have one folder.
    fn new(account: &str) -> Self {
        use crate::sync::{config, tokens};
        tokens::fake::empty().put(account, "same");
        let microsoft = Rc::new(Microsoft::default());
        let here = microsoft.clone();
        let server = fake::serve(move |asked| here.answer(asked));
        let folder = tempfile::tempdir().expect("a folder");
        let vault = folder.path().join("v.kdbx");
        let mut database = Database::with_config(::keepass::config::DatabaseConfig {
            kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let bytes_of = |database: &Database| {
            let mut bytes = Vec::new();
            let key = DatabaseKey::new().with_password("pw");
            database.save(&mut bytes, key).expect("its bytes");
            bytes
        };
        let from_before = bytes_of(&database);
        database.root_mut().add_entry();
        let bytes = bytes_of(&database);
        std::fs::write(&vault, &bytes).expect("the vault file");
        let settings = SyncConfig {
            provider: SyncProvider::SharePoint,
            account_id: config::AccountId::new(account),
            drive_id: "drive".into(),
            item_id: "file".into(),
            last_etag: "same".into(),
            uploaded_local_revision: Some(config::local_revision(&bytes)),
            last_exchange: Default::default(),
            remote_bookmark: None,
            ..sign_in(vault)
        };
        config::save(&settings).expect("its settings");
        Self {
            settings,
            from_before,
            microsoft,
            _folder: folder,
            _server: server,
        }
    }

    /// Opens it with a token that has run out.
    fn open(&self, status: SyncStatus, cx: &mut TestAppContext) -> Entity<AppState> {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, _| {
            state.open_file_for_test(&self.settings.local_path);
            bind(state, self.settings.clone());
            state.sync_status = status;
        });
        state
    }

    /// Without what it says besides.
    fn status(&self, state: &Entity<AppState>, cx: &mut TestAppContext) -> String {
        state.read_with(cx, |state, _| {
            let status = state.sync_status_for(&self.settings.local_path);
            let status = format!("{:?}", status.expect("unlocked"));
            let name = status.split([' ', '(']).next();
            name.unwrap_or_default().to_owned()
        })
    }
}

impl Drop for Synced {
    fn drop(&mut self) {
        let _ = crate::sync::config::delete(&self.settings.local_path);
    }
}
