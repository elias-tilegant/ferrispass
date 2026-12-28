//! The service without any window: when its tasks run, and what it wipes when
//! nobody asked it to lock.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use gpui::{TestAppContext, WindowVisibility};
use zeroize::Zeroizing;

use super::fake_session_lock::FakeSessionLock;
use super::*;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::change_in_memory;
use crate::app::settings;
use crate::app::state::Held;
use crate::app::time::wall_clock_for_test;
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

/// A vault is on its way to this Mac, and no other one is open. It does not come
/// up behind the locked screen.
#[gpui::test]
fn a_session_lock_ends_a_download_without_a_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state.update(cx, |state, cx| state.fetch_for_test(cx));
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

/// A file of an entry that is being saved to a disk when the vault locks, and
/// when the app ends. Then too only the hook runs, and it waits for the disk.
#[gpui::test]
fn a_file_that_is_half_saved_goes(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_file_that_is_half_saved_goes") {
        return;
    }
    let app = bench(cx);
    let folder = tempfile::tempdir().expect("a folder");
    let files = || std::fs::read_dir(folder.path()).expect("it").count();
    app.unlock("Work", cx);
    cx.update(|cx| save_file::tests::half_written(folder.path(), cx));
    assert_eq!(files(), 1);
    app.session.lock();
    cx.run_until_parked();
    assert_eq!(files(), 0, "a lock leaves a part of it");
    cx.update(|cx| save_file::tests::half_written(folder.path(), cx));
    assert_eq!(files(), 1);
    cx.quit();
    assert_eq!(files(), 0, "quitting leaves a part of it");
}

fn set_clear_time(secs: u64, cx: &mut App) {
    SettingsStore::handle(cx).update(cx, |store, cx| {
        store.update(|settings| settings.clipboard_clear_secs = Some(secs), cx);
    });
}

fn clear_time_on_disk() -> Option<u64> {
    settings::load().clipboard_clear_secs
}

/// The task that writes a change gets no turn once the app ends.
#[gpui::test]
fn a_change_made_right_before_quitting_is_on_disk(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_change_made_right_before_quitting_is_on_disk",
    ) {
        return;
    }
    let _app = bench(cx);
    cx.update(|cx| {
        set_clear_time(17, cx);
        cx.quit();
    });
    assert_ne!(clear_time_on_disk(), Some(17), "the test needs it queued");
    // What the platform does with that. No task runs in between.
    cx.quit();
    assert_eq!(clear_time_on_disk(), Some(17));
}

/// The new process reads the settings as soon as this one is gone.
#[gpui::test]
fn a_change_made_right_before_a_restart_is_on_disk(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_change_made_right_before_a_restart_is_on_disk",
    ) {
        return;
    }
    let _app = bench(cx);
    cx.update(|cx| {
        set_clear_time(17, cx);
        actions::restart(cx);
        assert_eq!(clear_time_on_disk(), Some(17));
    });
}

#[gpui::test]
fn quitting_tries_a_failed_write_once_more(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "quitting_tries_a_failed_write_once_more") {
        return;
    }
    let _app = bench(cx);
    // A folder where the temporary file goes.
    let in_the_way = crate::sync::config::app_support_dir()
        .unwrap()
        .join("settings.json.tmp");
    std::fs::create_dir_all(&in_the_way).unwrap();
    cx.update(|cx| set_clear_time(17, cx));
    cx.run_until_parked();
    assert_ne!(clear_time_on_disk(), Some(17), "the test needs it to fail");

    std::fs::remove_dir(&in_the_way).unwrap();
    cx.quit();
    assert_eq!(clear_time_on_disk(), Some(17));
}

/// Nobody knows what such a file says, so quitting does not put this app's
/// defaults and the user's one change in its place either.
#[gpui::test]
fn quitting_leaves_a_settings_file_nobody_could_read(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "quitting_leaves_a_settings_file_nobody_could_read",
    ) {
        return;
    }
    let folder = crate::sync::config::app_support_dir().unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("settings.json");
    // Not UTF-8.
    let damaged = b"{\"auto_lock_secs\":73,\"note\":\"\xff\"}";
    std::fs::write(&file, damaged).unwrap();
    let _app = bench(cx);
    cx.update(|cx| set_clear_time(17, cx));
    cx.quit();
    assert_eq!(std::fs::read(&file).unwrap(), damaged);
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

/// A master password on a page counts like an unlocked vault, and a sign-in in
/// the browser does not.
#[gpui::test]
fn the_idle_check_is_for_what_is_on_a_page_too(cx: &mut TestAppContext) {
    let app = bench(cx);
    let service = cx.update(|cx| install(&app.state, cx));
    let locks = Rc::new(Cell::new(0));
    let counts = locks.clone();
    cx.update(|cx| {
        cx.subscribe(&service, move |_, _: &Locked, _| {
            counts.set(counts.get() + 1)
        })
        .detach();
    });
    let hold = |held, on, cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.set_held(held, on, cx));
        cx.run_until_parked();
    };
    let be_away = |cx: &mut TestAppContext| {
        activity::reset(SystemTime::now() - LONG_AGO);
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
    };
    for (held, counts) in [
        (Held::SignIn, false),
        (Held::NewPassword, true),
        (Held::Typed, true),
        (Held::TypedInMain, true),
    ] {
        locks.set(0);
        hold(held, true, cx);
        assert_eq!(cx.update(|cx| idle_check_runs(cx)), counts, "{held:?}");
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
        assert_eq!(locks.get(), 0, "{held:?}: somebody is there");
        be_away(cx);
        assert_eq!(locks.get(), usize::from(counts), "{held:?}");
        hold(held, false, cx);
        assert!(!cx.update(|cx| idle_check_runs(cx)), "{held:?}");
    }

    // The page has not let go yet when the next vault is unlocked.
    hold(Held::Typed, true, cx);
    be_away(cx);
    app.unlock("Work", cx);
    hold(Held::Typed, false, cx);
    assert!(!app.is_empty(cx));
    be_away(cx);
    assert!(app.is_empty(cx), "nothing locked this one");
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
/// password that waits to be sent, and a vault that is on its way here.
#[gpui::test]
fn a_wake_up_takes_nothing_from_a_user_who_is_back(cx: &mut TestAppContext) {
    let app = bench(cx);
    wall_clock_for_test::reset();
    app.state.update(cx, |state, cx| state.fetch_for_test(cx));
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

    // A master password that somebody types, for a page or on the lock screen,
    // and a sign-in in the browser.
    for (held, goes) in [
        (Held::NewPassword, true),
        (Held::Typed, true),
        (Held::TypedInMain, true),
        (Held::SignIn, false),
    ] {
        app.state.update(cx, |state, cx| {
            state.request_password(vault("Work"), cx);
            state.set_held(held, true, cx);
        });
        for (later, stays) in [(0, true), (4, true), (4, true), (3600, !goes)] {
            wall_clock_for_test::move_forward(Duration::from_secs(later));
            app.session.wake();
            cx.run_until_parked();
            assert_eq!(app.is_empty(cx), !stays, "{held:?} after {later}");
            // The next letter.
            app.state.update(cx, |state, _| state.held_changed(held));
        }
        app.state
            .update(cx, |state, cx| state.set_held(held, false, cx));
    }

    // An unlock that has just begun, with a password in the other window that
    // was there before the sleep.
    app.state
        .update(cx, |state, cx| state.set_held(Held::Typed, true, cx));
    wall_clock_for_test::move_forward(Duration::from_secs(3600));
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
    wall_clock_for_test::move_forward(Duration::from_secs(3600));
    app.session.wake();
    cx.run_until_parked();
    assert!(app.is_empty(cx));
    wall_clock_for_test::reset();
}

/// The Mac slept while a key was being derived, and the app missed the lock.
/// The vault opens after the Mac woke up and the report comes right behind it:
/// the unlock was started before the sleep, so the vault locks. The same for a
/// vault that was open before and is parked behind one unlocked just now.
#[gpui::test]
fn a_wake_up_locks_what_was_unlocked_before_the_sleep(cx: &mut TestAppContext) {
    const ASLEEP: Duration = Duration::from_secs(3600);
    let app = bench(cx);
    wall_clock_for_test::reset();
    let begin = |name: &str, cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.begin_open(vault(name), cx));
    };
    let finish = |name: &str, cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            assert!(state.finish_open_attempt(vault(name), Ok(document()), cx));
        });
        cx.run_until_parked();
    };

    begin("Work", cx);
    wall_clock_for_test::move_forward(ASLEEP);
    finish("Work", cx);
    app.session.wake();
    cx.run_until_parked();
    assert!(app.is_empty(cx), "the unlock counted from its end");

    begin("Private", cx);
    finish("Private", cx);
    wall_clock_for_test::move_forward(ASLEEP);
    begin("Work", cx);
    finish("Work", cx);
    app.session.wake();
    cx.run_until_parked();
    assert!(app.is_empty(cx), "the new vault covered the old one");
    wall_clock_for_test::reset();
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

/// A lock takes what the windows show, also with no vault open. An unlock takes
/// nothing, and must not put the vault on such a window. Quitting only wipes:
/// the windows go anyway.
#[gpui::test]
fn a_window_out_of_sight_gets_a_new_picture(cx: &mut TestAppContext) {
    let app = bench(cx);
    let window = cx.add_empty_window();
    window.simulate_visibility_change(WindowVisibility::Hidden);
    let asked = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(last_picture::ALL_LOOKS);
        cx.run_until_parked();
        !last_picture::fake::take().is_empty()
    };
    assert!(!asked(cx), "nothing happened");
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    assert!(asked(cx), "a lock");
    cx.update(lock_waits);
    assert!(asked(cx), "a lock that asks first");
    app.unlock("Work", cx);
    assert!(!asked(cx), "an unlock");
    app.unlock("Private", cx);
    assert!(!asked(cx), "another one");
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    assert!(asked(cx), "a lock that did not come through `lock_all`");
    cx.update(wipe);
    assert!(!asked(cx), "as on quitting");
}

/// The Dock keeps the picture a window went there with. Whatever locks, it gets
/// another one, and no unlock brings the old one back.
#[gpui::test]
fn a_window_in_the_dock_shows_no_open_vault_after_a_lock(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock("Work", cx);
    let locks: [fn(&Bench, &mut TestAppContext); 2] = [
        |_, cx| cx.update(|cx| lock_all(LockReason::Idle, cx)),
        |app, cx| {
            app.state.update(cx, |state, cx| {
                let _ = state.lock_vault(cx);
            });
        },
    ];
    let wait = |cx: &mut TestAppContext, secs: u64| {
        cx.executor().advance_clock(Duration::from_secs(secs));
        cx.run_until_parked();
    };
    for lock in locks {
        dock_picture::fake::clear();
        dock_picture::fake::put("main", true);
        wait(cx, 60);
        assert!(dock_picture::fake::covered().is_empty(), "it is open");
        lock(&app, cx);
        assert_eq!(dock_picture::fake::covered(), ["main"], "no time goes by");
        // It says that FerrisPass is locked, and not which vault was open.
        let shows = dock_picture::fake::shown("main").expect("it is covered");
        assert_eq!(shows.title, "FerrisPass is locked");
        assert!(!format!("{shows:?}").contains("Work"));
        app.unlock("Work", cx);
        wait(cx, 60);
        assert_eq!(dock_picture::fake::covered(), ["main"], "it is still there");
    }

    // One that goes there with a vault that was opened after the lock.
    dock_picture::fake::clear();
    dock_picture::fake::put("main", false);
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    wait(cx, 0);
    app.unlock("Work", cx);
    dock_picture::fake::put("main", true);
    wait(cx, 60);
    assert!(dock_picture::fake::covered().is_empty());
}

/// The last unlocked vault is taken off the list while another one waits behind
/// the lock for its save. That is no lock, but nothing of the vault stays.
#[gpui::test]
fn removing_the_last_vault_wipes_too(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "removing_the_last_vault_wipes_too") {
        return;
    }
    let app = bench(cx);
    let folder = tempfile::tempdir().expect("a folder");
    app.unlock("Held", cx);
    // There is no such file, so the save waits.
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    app.state
        .update(cx, |state, cx| assert!(!state.lock_vault(cx)));
    cx.run_until_parked();
    app.unlock("Work", cx);
    let path = app.state.read_with(cx, |state, _| {
        assert_eq!(state.unsaved_vaults().len(), 1);
        state.vault_on_screen().0.expect("it is open")
    });
    copy(cx);
    let launch = launch_in(folder.path(), cx);
    let removed = app
        .state
        .update(cx, |state, cx| state.remove_vault(&path, cx));
    assert_eq!(removed, Ok(()));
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

/// A task that is done leaves the list with the next sign-in. One that still
/// waits owns its file, so taking it off the list would delete that.
#[gpui::test]
fn only_finished_launch_tasks_leave_the_list(cx: &mut TestAppContext) {
    let app = bench(cx);
    let folder = tempfile::tempdir().expect("a folder");
    app.unlock("Work", cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.launch_cleanup_secs = 40));
    let waiting = launch_in(folder.path(), cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.launch_cleanup_secs = 10));
    for _ in 0..3 {
        let done = launch_in(folder.path(), cx);
        cx.executor().advance_clock(Duration::from_secs(11));
        cx.run_until_parked();
        assert!(!done.exists());
        assert!(waiting.exists(), "a file went with its task");
        assert_eq!(cx.update(|cx| launches::listed(cx)), 2);
    }
}
