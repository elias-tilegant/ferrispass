//! The service without any window: when its tasks run, and what it wipes when
//! nobody asked it to lock.

use std::path::Path;

use gpui::TestAppContext;
use zeroize::Zeroizing;

use super::fake_session_lock::FakeSessionLock;
use super::*;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::change_in_memory;
use crate::app::{VaultStatus, share_state_for_test};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::keepass::{VaultDocument, repository::snapshot_from_database};
use crate::launch::{LaunchHandle, TempLaunchFile};
use crate::ui::windows::panel::tests::run_in_own_home;

const TICK: Duration = Duration::from_secs(IDLE_CHECK_SECS);
const LONG_AGO: Duration = Duration::from_secs(600);

struct Bench {
    state: Entity<AppState>,
    pasteboard: FakePasteboard,
    session: FakeSessionLock,
}

/// The app as it starts, with no vault and no window, and an idle time of
/// four minutes.
fn bench(cx: &mut TestAppContext) -> Bench {
    let state = cx.new(|_| AppState::default());
    start(state, cx)
}

/// The same with `state` as the app finds it at the start.
fn start(state: Entity<AppState>, cx: &mut TestAppContext) -> Bench {
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    let session = cx.update(|cx| {
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
        change_in_memory(cx, |settings| {
            settings.auto_lock_secs = Some(240);
            settings.mac_idle_lock_secs = None;
        });
        let session = FakeSessionLock::install(cx);
        share_state_for_test(cx, state.clone());
        session
    });
    cx.run_until_parked();
    Bench {
        state,
        pasteboard,
        session,
    }
}

fn vault(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-lock-tests/{name}.kdbx").into()
}

fn document() -> VaultDocument {
    let database = ::keepass::db::Database::new();
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".into(), None)
}

impl Bench {
    fn unlock(&self, name: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.open_for_test(vault(name), document());
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn is_empty(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::Empty) && !state.has_any_unlocked()
        })
    }
}

fn copy(cx: &mut TestAppContext) {
    cx.update(|cx| {
        ClipboardService::handle(cx).update(cx, |service, cx| {
            service
                .write_secret(Zeroizing::new("hunter2".into()), None, cx)
                .expect("the fake takes every copy")
        });
    });
}

/// A launch file in `folder`, which a purge of the shared folder misses, so
/// that only its owner can delete it.
fn launch_in(folder: &Path, cx: &mut TestAppContext) -> PathBuf {
    let file = TempLaunchFile::create_in(folder, "sapc", b"x").expect("a launch file");
    let path = file.path().to_path_buf();
    cx.update(|cx| {
        let handle = LaunchHandle {
            temp_file: Some(file),
            launcher_id: "test",
        };
        launches::keep(handle, cx);
    });
    path
}

#[gpui::test]
fn the_tasks_run_once_and_only_while_there_is_something_to_lock(cx: &mut TestAppContext) {
    let app = bench(cx);
    assert_eq!(app.session.watches(), (0, 0), "no vault, no watch");
    assert!(!cx.update(|cx| idle_check_runs(cx)));

    app.state
        .update(cx, |state, cx| state.request_password(vault("Work"), cx));
    cx.run_until_parked();
    assert_eq!(app.session.watches(), (1, 1), "a password may be typed");
    assert!(
        !cx.update(|cx| idle_check_runs(cx)),
        "nothing is unlocked, so there is no timer"
    );

    app.unlock("Work", cx);
    assert!(cx.update(|cx| idle_check_runs(cx)));
    let service = cx.update(|cx| install(&app.state, cx));
    for _ in 0..3 {
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| install(&app.state, cx)), service);
    }
    assert_eq!(app.session.watches(), (1, 1), "a second watch was started");

    activity::reset(SystemTime::now() - LONG_AGO);
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
    assert!(app.is_empty(cx));
    assert!(!cx.update(|cx| idle_check_runs(cx)));
    assert_eq!(app.session.watches(), (1, 0), "the watch outlived the lock");

    // And from the start with the next vault, idle time included.
    app.unlock("Private", cx);
    assert!(cx.update(|cx| idle_check_runs(cx)));
    assert_eq!(app.session.watches(), (2, 1));
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
    assert!(!app.is_empty(cx), "locked for the time before the unlock");
    app.session.lock();
    cx.run_until_parked();
    assert!(app.is_empty(cx));
    assert_eq!(app.session.watches(), (2, 0));
}

/// The app often starts on the unlock screen of the last vault. The watch is
/// there from the start and not from the first change after it.
#[gpui::test]
fn the_watch_starts_with_an_app_that_waits_for_a_password(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| state.request_password(vault("Work"), cx));
    cx.run_until_parked();
    let app = start(state, cx);
    assert_eq!(app.session.watches(), (1, 1));
}

/// A sign-in to SharePoint started from the welcome screen, with no vault.
/// Its codes and tokens don't wait behind the locked screen.
#[gpui::test]
fn a_session_lock_ends_a_sign_in_without_a_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state
        .update(cx, |state, cx| state.begin_connect_flow(cx));
    cx.run_until_parked();
    app.session.lock();
    cx.run_until_parked();
    app.state
        .read_with(cx, |state, _| assert!(state.connect_flow().is_none()));
    assert_eq!(app.session.watches(), (1, 0));
}

/// Quit in the Dock, logging out and shutting down go past the Quit command.
/// Only the hook runs then, and no task gets another turn, so the file has to
/// be in the folder the app uses.
#[gpui::test]
fn a_quit_that_asked_nobody_wipes_too(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_quit_that_asked_nobody_wipes_too") {
        return;
    }
    let app = bench(cx);
    app.unlock("Work", cx);
    copy(cx);
    let folder = crate::launch::launch_dir().expect("the launch folder");
    let launch = launch_in(&folder, cx);
    assert!(launch.exists());
    cx.quit();
    assert!(!launch.exists(), "the sign-in stays on disk");
    assert_eq!(app.pasteboard.ledger().text, None);
}

#[gpui::test]
fn the_idle_check_follows_the_settings_while_a_vault_is_open(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock("Work", cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_lock_secs = None));
    cx.run_until_parked();
    assert!(!cx.update(|cx| idle_check_runs(cx)), "both times are off");
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_lock_secs = Some(60)));
    cx.run_until_parked();
    assert!(cx.update(|cx| idle_check_runs(cx)));

    activity::reset(SystemTime::now() - Duration::from_secs(61));
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
    assert!(app.is_empty(cx), "the new time has to count");
}

/// The Mac was locked while the key was still being derived. The vault must
/// not open behind the locked screen.
#[gpui::test]
fn a_session_lock_ends_an_unlock_under_way(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state
        .update(cx, |state, cx| state.begin_open(vault("Work"), cx));
    cx.run_until_parked();
    app.session.lock();
    cx.run_until_parked();
    let opened = app.state.update(cx, |state, cx| {
        state.finish_open_attempt(vault("Work"), Ok(document()), cx)
    });
    assert!(!opened);
    assert!(app.is_empty(cx));
}

#[gpui::test]
fn a_wake_up_locks_unless_the_user_is_already_back(cx: &mut TestAppContext) {
    let app = bench(cx);
    // Put there without an unlock, so not unlocked just now.
    app.unlock("Private", cx);
    app.session.wake();
    cx.run_until_parked();
    assert!(app.is_empty(cx));

    app.state.update(cx, |state, cx| {
        state.begin_open(vault("Work"), cx);
        assert!(state.finish_open_attempt(vault("Work"), Ok(document()), cx));
    });
    cx.run_until_parked();
    app.session.wake();
    cx.run_until_parked();
    assert!(!app.is_empty(cx), "a vault unlocked just now was locked");
    app.session.lock();
    cx.run_until_parked();
    assert!(app.is_empty(cx), "a lock has no such grace");
}

/// Reports from macOS trail in seconds after the user is back. What they have
/// begun since stays, and so does what a lock would only take from them: a
/// password that waits to be sent, and a sign-in to SharePoint.
#[gpui::test]
fn a_wake_up_takes_nothing_from_a_user_who_is_back(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state
        .update(cx, |state, cx| state.begin_connect_flow(cx));
    cx.run_until_parked();
    app.session.wake();
    cx.run_until_parked();
    app.state
        .read_with(cx, |state, _| assert!(state.connect_flow().is_some()));

    app.state
        .update(cx, |state, cx| state.request_password(vault("Work"), cx));
    cx.run_until_parked();
    app.session.wake();
    cx.run_until_parked();
    app.state
        .read_with(cx, |state, _| assert!(state.unlock_prompt().is_some()));

    app.state
        .update(cx, |state, cx| state.begin_open(vault("Work"), cx));
    cx.run_until_parked();
    app.session.wake();
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault_status(), VaultStatus::Opening { .. }));
    });

    // The same unlock, but begun before the Mac went to sleep: the vault must
    // not open behind the locked screen.
    app.state
        .update(cx, |state, _| state.assume_unlocked_long_ago());
    app.session.wake();
    cx.run_until_parked();
    assert!(app.is_empty(cx));
}

/// Another vault in front, or a lock that did not come through `lock_all`:
/// the copy and the launch file belong to what is no longer there.
#[gpui::test]
fn a_change_of_the_open_vault_wipes_without_a_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    let folder = tempfile::tempdir().expect("a folder");
    app.unlock("Work", cx);

    copy(cx);
    let launch = launch_in(folder.path(), cx);
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(app.pasteboard.ledger().text.is_some());
    assert!(launch.exists());

    app.unlock("Private", cx);
    assert_eq!(app.pasteboard.ledger().text, None);
    assert!(!launch.exists());

    copy(cx);
    let launch = launch_in(folder.path(), cx);
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    assert_eq!(app.pasteboard.ledger().text, None);
    assert!(!launch.exists());
}

/// The cleanup time is the user's own, also without a main window, and each
/// file has its own.
#[gpui::test]
fn a_launch_file_is_kept_for_the_time_the_settings_give(cx: &mut TestAppContext) {
    let app = bench(cx);
    let folder = tempfile::tempdir().expect("a folder");
    app.unlock("Work", cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.launch_cleanup_secs = 40));
    let first = launch_in(folder.path(), cx);
    cx.executor().advance_clock(Duration::from_secs(20));
    cx.update(|cx| change_in_memory(cx, |settings| settings.launch_cleanup_secs = 10));
    let second = launch_in(folder.path(), cx);

    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    assert!(first.exists() && second.exists());
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(first.exists(), "taken away early by the second one's time");
    assert!(!second.exists());
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    assert!(!first.exists());
}
