use super::menu::{self, row_id};
use super::*;
use crate::app::services::clipboard::ClipboardService;
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::platform::status_item::fake::{self, Step};
use crate::tr;
use crate::ui::windows::main::tests::unsaved;
use crate::ui::windows::panel::tests::{Harness, entry, open_app};
use crate::ui::windows::settings::tests::is_open as settings_are_open;
use gpui::{AnyWindowHandle, AppContext, TestAppContext};
use std::time::{Duration, SystemTime};

pub(super) fn setup(cx: &mut TestAppContext) -> Harness {
    let app = open_app(cx, &[entry("Work")]);
    fake::enable();
    cx.update(|cx| install(app.state.clone(), cx));
    cx.run_until_parked();
    app
}

fn activate(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    handle
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
}

fn is_active(cx: &mut TestAppContext, handle: AnyWindowHandle) -> bool {
    handle
        .update(cx, |_, window, _| window.is_window_active())
        .unwrap()
}

fn opened(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| panel::is_open(cx))
}

fn click(cx: &mut TestAppContext) {
    fake::click();
    cx.run_until_parked();
}

fn is_locked(state: &AppState) -> bool {
    // A different vault may still be open behind an unlock prompt.
    !state.has_any_unlocked()
}

const IDLE: Duration = Duration::from_secs(600);

fn idle() -> Duration {
    activity::idle_for(SystemTime::now())
}

#[gpui::test]
fn a_click_opens_the_panel_and_counts_as_activity(cx: &mut TestAppContext) {
    let _app = setup(cx);
    activity::reset(SystemTime::now() - IDLE);
    click(cx);
    assert!(opened(cx));
    assert!(idle() < Duration::from_secs(1));
}

#[gpui::test]
fn a_click_on_the_item_closes_an_open_panel_in_either_order(cx: &mut TestAppContext) {
    let app = setup(cx);
    let window = app.open_panel(cx);
    activate(cx, window);
    click(cx);
    assert!(!opened(cx));

    let window = app.open_panel(cx);
    activate(cx, window);
    activate(cx, app.main);
    assert!(!opened(cx));
    cx.executor().advance_clock(Duration::from_millis(50));
    click(cx);
    assert!(!opened(cx));
    // After the grace period the next event opens the panel again.
    // The native source test checks which mouse event sends the action.
    cx.executor().advance_clock(Duration::from_millis(450));
    cx.run_until_parked();
    assert!(!opened(cx));
    click(cx);
    assert!(opened(cx));
}

#[gpui::test]
fn installing_twice_starts_one_listener(cx: &mut TestAppContext) {
    let app = setup(cx);
    let before = fake::steps();
    cx.update(|cx| install(app.state.clone(), cx));
    click(cx);
    assert_eq!(fake::steps(), before);
    assert!(opened(cx));
    assert!(!fake::misuse());
}

#[gpui::test]
fn the_service_does_nothing_without_an_item(cx: &mut TestAppContext) {
    // Simulate a previous fixture that left its menu open on this thread.
    fake::enable();
    let _previous = status_item::install().unwrap();
    fake::right_click();
    assert!(fake::shown_menu().is_some());
    let app = open_app(cx, &[]);
    assert!(fake::shown_menu().is_none());
    cx.update(|cx| {
        install(app.state.clone(), cx);
        assert!(!cx.has_global::<Listener>());
    });
    click(cx);
    assert!(!opened(cx));
    assert!(fake::steps().is_empty());
    assert!(!fake::misuse());
}

fn lock(app: &Harness, cx: &mut TestAppContext) {
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
}

fn unlock(state: &Entity<AppState>, cx: &mut TestAppContext) {
    use crate::keepass::{VaultDocument, repository::snapshot_from_database};
    use ::keepass::db::{Database, fields};
    let mut db = Database::new();
    {
        let mut root = db.root_mut();
        let mut hit = root.add_entry();
        hit.set_unprotected(fields::TITLE, "SENTINEL-TITLE-7Qx");
        hit.set_unprotected(fields::USERNAME, "SENTINEL-USER-7Qx");
        hit.set_unprotected(fields::URL, "https://sentinel-7qx.invalid");
    }
    let snapshot = snapshot_from_database(&db);
    let document = VaultDocument::new(db, snapshot, "pw".into(), None);
    state.update(cx, |state, cx| {
        state.open_for_test(
            "/nonexistent/ferrispass-panel-tests/SENTINEL-VAULT-7Qx.kdbx".into(),
            document,
        );
        cx.notify();
    });
    cx.run_until_parked();
}

fn locked_start(cx: &mut TestAppContext) -> Harness {
    let app = open_app(cx, &[entry("Work")]);
    lock(&app, cx);
    fake::enable();
    cx.update(|cx| install(app.state.clone(), cx));
    cx.run_until_parked();
    app
}

#[gpui::test]
fn the_image_follows_lock_and_unlock(cx: &mut TestAppContext) {
    let app = locked_start(cx);
    unlock(&app.state, cx);
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    lock(&app, cx);
    let images: Vec<_> = fake::steps()
        .into_iter()
        .filter_map(|s| match s {
            Step::SetImage { locked, .. } => Some(locked),
            _ => None,
        })
        .collect();
    assert_eq!(images, [true, false, true]);
    assert!(!fake::misuse());
}

thread_local! {
    pub(super) static SHOWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn choose(cx: &mut TestAppContext, command: CommandId) {
    fake::right_click();
    cx.run_until_parked();
    let index = fake::shown_menu()
        .unwrap()
        .iter()
        .position(|row| row.id == row_id(command))
        .unwrap();
    fake::choose(index);
    cx.run_until_parked();
}

#[gpui::test]
fn each_menu_row_runs_its_command(cx: &mut TestAppContext) {
    let app = setup(cx);
    SHOWS.set(0);
    choose(cx, CommandId::APP_QUICK_ACCESS);
    assert!(opened(cx));
    choose(cx, CommandId::APP_OPEN);
    assert!(!opened(cx));
    assert_eq!(SHOWS.get(), 1);
    choose(cx, CommandId::APP_SETTINGS);
    assert!(settings_are_open(cx));
    assert_eq!(SHOWS.get(), 1, "they have a window of their own");
    app.open_panel(cx);
    choose(cx, CommandId::APP_LOCK_ALL);
    assert!(!opened(cx));
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
    actions::stored_geometry::take();
    choose(cx, CommandId::APP_QUIT);
    assert_eq!(actions::stored_geometry::take(), [app.main]);
}

#[gpui::test]
fn a_choice_runs_the_row_that_was_shown(cx: &mut TestAppContext) {
    let app = setup(cx);
    actions::stored_geometry::take();
    fake::right_click();
    cx.run_until_parked();
    let shown = fake::shown_menu().unwrap();
    assert_eq!(shown.len(), 5);
    assert_eq!(shown[3].id, row_id(CommandId::APP_SETTINGS));
    lock(&app, cx);
    assert_eq!(fake::configured_menu()[3].id, row_id(CommandId::APP_QUIT));
    assert_eq!(fake::shown_menu(), Some(shown));
    fake::choose(3);
    cx.run_until_parked();
    assert!(actions::stored_geometry::take().is_empty());
    assert!(settings_are_open(cx));
}

#[gpui::test]
fn only_clicks_on_the_item_count_as_activity(cx: &mut TestAppContext) {
    activity::reset(SystemTime::now() - IDLE);
    let app = setup(cx);
    assert!(idle() >= IDLE);
    click(cx);
    assert!(idle() < Duration::from_secs(1));
    activity::reset(SystemTime::now() - IDLE);
    fake::right_click();
    cx.run_until_parked();
    assert!(idle() < Duration::from_secs(1));
    activity::reset(SystemTime::now() - IDLE);
    fake::choose(1);
    cx.run_until_parked();
    assert!(idle() >= IDLE);
    lock(&app, cx);
    assert!(idle() >= IDLE);
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(idle() >= IDLE);
}

#[gpui::test]
fn the_observer_leaves_the_clock_alone_on_unlock(cx: &mut TestAppContext) {
    // The main window starts the auto-lock clock on unlock. Leave it out
    // here so the only observer of the new vault is the menu bar item.
    let state = cx.new(|_| AppState::default());
    fake::enable();
    cx.update(|cx| {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        ClipboardService::install_for_test(cx, Box::new(pasteboard));
        install(state.clone(), cx);
    });
    activity::reset(SystemTime::now() - IDLE);
    unlock(&state, cx);
    assert_eq!(fake::configured_menu().len(), 5);
    assert!(idle() >= IDLE);
}

#[gpui::test]
fn a_parked_vault_can_still_be_locked_from_the_menu(cx: &mut TestAppContext) {
    let app = setup(cx);
    app.state.update(cx, |state, cx| {
        state.request_password(
            "/nonexistent/ferrispass-panel-tests/another.kdbx".into(),
            cx,
        );
        assert!(matches!(
            state.vault_status(),
            crate::app::VaultStatus::AwaitingPassword { .. }
        ));
        assert!(state.has_any_unlocked());
    });
    cx.run_until_parked();
    assert_eq!(fake::labels(), [tr!("menubar.state.unlocked").to_string()]);
    choose(cx, CommandId::APP_LOCK_ALL);
    assert!(!app.state.read_with(cx, |state, _| state.has_any_unlocked()));
    assert_eq!(fake::configured_menu().len(), 4);
    assert_eq!(
        fake::labels().last().unwrap(),
        &tr!("menubar.state.locked").to_string()
    );
}

#[gpui::test]
fn the_menu_rows_follow_lock_and_unlock(cx: &mut TestAppContext) {
    let app = locked_start(cx);
    unlock(&app.state, cx);
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    fake::right_click();
    assert_eq!(fake::shown_menu().unwrap().len(), 5);
    fake::dismiss_menu();
    lock(&app, cx);
    let changes = fake::steps()
        .into_iter()
        .filter_map(|s| match s {
            Step::SetMenu(menu) => Some(menu),
            _ => None,
        })
        .collect::<Vec<_>>();
    let expected = |unlocked| {
        let facts = menu::Facts {
            unlocked,
            ..Default::default()
        };
        menu::build(&facts, std::time::Instant::now(), chrono::Local::now())
    };
    assert_eq!(changes, [expected(0), expected(1), expected(0)]);
}

#[test]
fn the_menu_bar_item_writes_no_log_line() {
    use crate::ui::ds::components::probe;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("src/app/services/menubar");
    let mut files = vec![root.join("src/platform/status_item.rs")];
    probe::rust_files(&dir, &mut files);
    assert!(files.contains(&dir.join("mod.rs")) && files.contains(&dir.join("compose.rs")));
    for file in files {
        if file == dir.join("tests.rs") || file == dir.join("status_tests.rs") {
            continue;
        }
        let source = probe::code_only(&std::fs::read_to_string(&file).unwrap());
        let code: String = source.split_whitespace().collect();
        for pattern in [
            "log::",
            "eprintln!",
            "println!",
            "dbg!",
            "eprint!",
            "print!(",
            "stderr(",
        ] {
            assert!(!code.contains(pattern), "{file:?} contains {pattern}");
        }
    }
}

/// The window gives it back to the list with the next frame, so the command
/// comes at once.
fn remove_focus(cx: &mut TestAppContext, app: &Harness) {
    app.main
        .update(cx, |_, window, cx| window.blur(cx))
        .unwrap();
}

#[gpui::test]
fn menu_lock_reaches_a_window_without_focus(cx: &mut TestAppContext) {
    let app = setup(cx);
    remove_focus(cx, &app);
    SHOWS.set(0);
    choose(cx, CommandId::APP_LOCK_ALL);
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
    assert_eq!(SHOWS.get(), 0, "a completed lock stays in the background");
}

#[gpui::test]
fn menu_settings_reaches_a_window_without_focus(cx: &mut TestAppContext) {
    let app = setup(cx);
    remove_focus(cx, &app);
    choose(cx, CommandId::APP_SETTINGS);
    assert!(settings_are_open(cx));
}

fn dirty_editor(cx: &mut TestAppContext) -> Harness {
    let app = setup(cx);
    unsaved::begin(cx, app.main);
    SHOWS.set(0);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    app
}

#[gpui::test]
fn menu_lock_shows_the_editor_if_a_draft_blocks_it(cx: &mut TestAppContext) {
    let app = dirty_editor(cx);
    choose(cx, CommandId::APP_LOCK_ALL);
    assert!(is_active(cx, app.main));
    assert!(!opened(cx));
    assert!(!app.state.read_with(cx, |state, _| is_locked(state)));
    assert_eq!(SHOWS.get(), 1);
    unsaved::give_up(cx, app.main);
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
}

#[gpui::test]
fn menu_quit_shows_the_editor_if_a_draft_blocks_it(cx: &mut TestAppContext) {
    let app = dirty_editor(cx);
    choose(cx, CommandId::APP_QUIT);
    assert!(is_active(cx, app.main));
    assert!(!opened(cx));
    assert!(!app.state.read_with(cx, |state, _| is_locked(state)));
    assert_eq!(SHOWS.get(), 1);
}

#[gpui::test]
fn menu_handoff_closes_the_panel_and_shows_the_main_window(cx: &mut TestAppContext) {
    let app = setup(cx);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    SHOWS.set(0);
    choose(cx, CommandId::APP_OPEN);
    assert!(!opened(cx));
    assert_eq!(SHOWS.get(), 1);
    assert!(is_active(cx, app.main));
}

#[gpui::test]
fn menu_new_panel_clears_the_previous_close_time(cx: &mut TestAppContext) {
    let app = setup(cx);
    let handle = app.open_panel(cx);
    activate(cx, handle);
    activate(cx, app.main);
    assert!(!opened(cx));
    assert!(cx.update(|cx| panel::closed_itself_just_now(cx)));
    cx.update(panel::toggle);
    cx.run_until_parked();
    assert!(opened(cx));
    cx.update(panel::toggle);
    assert!(!opened(cx));
    click(cx);
    assert!(opened(cx));
}

#[gpui::test]
fn a_late_menu_event_cannot_extend_the_lock_deadline(cx: &mut TestAppContext) {
    let _app = setup(cx);
    let at = SystemTime::now() - Duration::from_secs(65);
    activity::reset(at - IDLE);
    fake::right_click_at(at);
    cx.run_until_parked();
    assert_eq!(activity::idle_for(at), Duration::ZERO);
    assert!(activity::lock_is_due(idle(), Some(Duration::from_secs(60))));
    fake::choose(1);
    cx.run_until_parked();
    assert!(idle() >= Duration::from_secs(65));
}

#[gpui::test]
fn a_late_menu_event_preserves_newer_input(cx: &mut TestAppContext) {
    let _app = setup(cx);
    let newer = SystemTime::now() - Duration::from_secs(3);
    activity::reset(newer);
    fake::right_click_at(newer - IDLE);
    cx.run_until_parked();
    assert_eq!(activity::idle_for(newer), Duration::ZERO);
}

#[gpui::test]
fn menu_open_requests_the_main_window_itself(cx: &mut TestAppContext) {
    let app = setup(cx);
    activate(cx, app.main);
    gpui::VisualTestContext::from_window(app.main, cx).deactivate_window();
    cx.run_until_parked();
    assert!(!is_active(cx, app.main));
    choose(cx, CommandId::APP_OPEN);
    assert!(is_active(cx, app.main));
}

#[gpui::test]
fn menu_quick_access_keeps_a_focused_panel(cx: &mut TestAppContext) {
    let app = setup(cx);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    choose(cx, CommandId::APP_QUICK_ACCESS);
    assert!(opened(cx));
    assert!(is_active(cx, panel));
}

#[gpui::test]
fn a_menu_choice_after_the_panel_lost_the_focus_still_counts(cx: &mut TestAppContext) {
    let app = setup(cx);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    fake::right_click();
    cx.run_until_parked();
    gpui::VisualTestContext::from_window(panel, cx).deactivate_window();
    cx.run_until_parked();
    assert!(!opened(cx));
    assert!(fake::shown_menu().is_some());
    fake::choose(3);
    cx.run_until_parked();
    assert!(settings_are_open(cx));
}

fn panel_loses_focus_to_the_menu(app: &Harness, cx: &mut TestAppContext) {
    let panel = app.open_panel(cx);
    activate(cx, panel);
    fake::right_click();
    gpui::VisualTestContext::from_window(panel, cx).deactivate_window();
    cx.run_until_parked();
    assert!(!opened(cx));
    assert!(fake::shown_menu().is_some());
    SHOWS.set(0);
}

#[gpui::test]
fn cancelling_the_menu_after_the_panel_closed_shows_nothing(cx: &mut TestAppContext) {
    let app = setup(cx);
    panel_loses_focus_to_the_menu(&app, cx);
    fake::dismiss_menu();
    cx.run_until_parked();
    assert!(!opened(cx));
    assert_eq!(SHOWS.get(), 0);
}

#[gpui::test]
fn the_menu_reopens_a_panel_that_closed_under_it(cx: &mut TestAppContext) {
    let app = setup(cx);
    panel_loses_focus_to_the_menu(&app, cx);
    fake::choose(0);
    cx.run_until_parked();
    assert!(opened(cx));
    assert_eq!(SHOWS.get(), 0);
}

fn overdue_choice(cx: &mut TestAppContext, command: CommandId) -> Harness {
    let app = setup(cx);
    choose_when_overdue(&app, command, cx);
    app
}

fn choose_when_overdue(app: &Harness, command: CommandId, cx: &mut TestAppContext) {
    fake::right_click();
    cx.run_until_parked();
    let index = fake::shown_menu()
        .unwrap()
        .iter()
        .position(|row| row.id == row_id(command))
        .unwrap();
    // Simulate a menu that held up the timer. Do not advance the executor.
    activity::reset(SystemTime::now() - IDLE);
    assert!(!app.state.read_with(cx, |state, _| is_locked(state)));
    fake::choose(index);
    cx.run_until_parked();
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
}

#[gpui::test]
fn menu_locks_before_opening_main_when_the_tick_is_delayed(cx: &mut TestAppContext) {
    let app = overdue_choice(cx, CommandId::APP_OPEN);
    assert!(is_active(cx, app.main));
}

#[gpui::test]
fn menu_locks_before_opening_quick_access_when_the_tick_is_delayed(cx: &mut TestAppContext) {
    overdue_choice(cx, CommandId::APP_QUICK_ACCESS);
    assert!(opened(cx));
}

#[gpui::test]
fn menu_locks_before_settings_when_the_tick_is_delayed(cx: &mut TestAppContext) {
    overdue_choice(cx, CommandId::APP_SETTINGS);
    assert!(settings_are_open(cx));
}

/// The lock took the unsaved entry with it, so nothing is left that could
/// hold the command back, although the editor's fields are only cleared once
/// the command has run.
#[gpui::test]
fn menu_quits_after_an_overdue_lock_took_the_draft(cx: &mut TestAppContext) {
    let app = dirty_editor(cx);
    choose_when_overdue(&app, CommandId::APP_QUIT, cx);
    assert_eq!(SHOWS.get(), 0, "the draft that is gone held Quit back");
}

#[gpui::test]
fn menu_opens_settings_after_an_overdue_lock_took_the_draft(cx: &mut TestAppContext) {
    let app = dirty_editor(cx);
    choose_when_overdue(&app, CommandId::APP_SETTINGS, cx);
    assert!(settings_are_open(cx));
}

/// Whoever comes back to an open menu and moves the pointer over a window first
/// has set the clock to nothing. The command still finds the vaults locked.
#[gpui::test]
fn a_fresh_input_does_not_hide_an_overdue_lock_from_the_menu(cx: &mut TestAppContext) {
    let app = setup(cx);
    for (held_up, locks) in [(230, false), (240, true)] {
        activity::reset(SystemTime::now());
        assert!(!cx.update(lock::lock_if_overdue));
        fake::right_click();
        cx.run_until_parked();
        activity::time_passes(Duration::from_secs(held_up));
        activity::touch(ActivitySource::WindowInput);
        fake::dismiss_menu();
        cx.run_until_parked();
        let is_locked = app.state.read_with(cx, |state, _| is_locked(state));
        assert_eq!(is_locked, locks, "after {held_up} s");
    }
}

/// The click on the item can wait until the pointer has moved over a window. It
/// counts for when it was, so whoever was back in time stays.
#[gpui::test]
fn a_click_on_the_item_that_waited_is_not_forgotten(cx: &mut TestAppContext) {
    let app = setup(cx);
    let seconds = Duration::from_secs;
    for (clicked_before, locks) in [(18, false), (2, true)] {
        // Ten seconds less than the time in the settings, and twenty more.
        activity::reset(SystemTime::now() - seconds(230));
        assert!(!cx.update(lock::lock_if_overdue));
        activity::time_passes(seconds(20));
        activity::touch(ActivitySource::WindowInput);
        fake::right_click_at(SystemTime::now() - seconds(clicked_before));
        fake::dismiss_menu();
        cx.run_until_parked();
        let is_locked = app.state.read_with(cx, |state, _| is_locked(state));
        assert_eq!(is_locked, locks, "{clicked_before} s before");
    }
}

/// The menu of the app holds up the timer as well. An entry that is not saved does
/// not keep a vault open whose time is over, and nothing is locked twice.
#[gpui::test]
fn the_menu_of_the_app_also_observes_an_overdue_lock(cx: &mut TestAppContext) {
    let app = dirty_editor(cx);
    let item = actions::in_the_app_menu(cx, &tr!("menu.app.lock_all"));
    let locks = cx.update(|cx| lock::locks(cx));
    activity::reset(SystemTime::now() - IDLE);
    cx.update(|cx| cx.dispatch_action(item.as_ref()));
    cx.run_until_parked();
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
    assert_eq!(cx.update(|cx| lock::locks(cx)), locks + 1);
    assert_eq!(SHOWS.get(), 0, "the draft that is gone held the lock back");
    assert!(!unsaved::is_asked_about(cx));
}

#[gpui::test]
fn menu_dismissal_also_observes_an_overdue_lock(cx: &mut TestAppContext) {
    let app = setup(cx);
    fake::right_click();
    cx.run_until_parked();
    activity::reset(SystemTime::now() - IDLE);
    fake::dismiss_menu();
    cx.run_until_parked();
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
}

fn search_before_deadline(cx: &mut TestAppContext, lose_focus: bool) {
    let app = setup(cx);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    cx.simulate_input(panel, "Work");
    cx.run_until_parked();
    let vm = cx.update(|cx| panel::for_test(cx).1.unwrap());
    vm.read_with(cx, |vm, _| {
        assert_eq!(vm.query(), "Work");
        assert!(!vm.results().is_empty());
    });
    fake::right_click();
    cx.run_until_parked();
    if lose_focus {
        gpui::VisualTestContext::from_window(panel, cx).deactivate_window();
        cx.run_until_parked();
    }
    activity::reset(SystemTime::now() - IDLE);
    fake::choose(0);
    cx.run_until_parked();
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
    vm.read_with(cx, |vm, _| {
        assert!(vm.results().is_empty());
        assert!(vm.query().is_empty());
    });
    assert!(opened(cx));
}

#[gpui::test]
fn overdue_menu_choice_replaces_an_open_search_with_the_locked_panel(cx: &mut TestAppContext) {
    search_before_deadline(cx, false);
}

#[gpui::test]
fn overdue_menu_choice_forgets_a_search_that_already_lost_focus(cx: &mut TestAppContext) {
    search_before_deadline(cx, true);
}

/// The check for an overdue lock needs no main window. Before that, the menu
/// refused to do anything here and the vault stayed open.
#[gpui::test]
fn menu_locks_an_overdue_vault_without_a_main_window(cx: &mut TestAppContext) {
    let app = setup(cx);
    fake::right_click();
    cx.run_until_parked();
    app.main
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    activity::reset(SystemTime::now() - IDLE);
    fake::choose(0);
    cx.run_until_parked();
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
    assert!(opened(cx), "Quick Access opens, locked");
    let vm = cx.update(|cx| panel::for_test(cx).1.unwrap());
    vm.read_with(cx, |vm, _| assert_eq!(vm.vault_name(), None));
}

/// The overdue lock runs before the command. If that command is Lock
/// everything, it is done already. A lock that waits for a save still brings
/// the main window forward, as after a lock from the menu.
#[gpui::test]
fn lock_everything_adds_nothing_to_an_overdue_lock(cx: &mut TestAppContext) {
    let app = setup(cx);
    let reasons = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let service = cx.update(|cx| lock::install(&app.state, cx));
    cx.update(|cx| {
        let reasons = reasons.clone();
        cx.subscribe(&service, move |_, event: &lock::Locked, _| {
            reasons.borrow_mut().push(event.reason);
        })
        .detach();
    });
    for save_fails in [false, true] {
        unlock(&app.state, cx);
        if save_fails {
            // Its folder does not exist.
            app.state.update(cx, |state, cx| state.save_async(cx));
            cx.run_until_parked();
        }
        SHOWS.set(0);
        choose_when_overdue(&app, CommandId::APP_LOCK_ALL, cx);
        assert_eq!(reasons.take(), [LockReason::Idle], "{save_fails}");
        assert_eq!(SHOWS.get(), usize::from(save_fails));
    }
}

/// Off the menu bar at once and back at once, with the image and the menu of
/// that moment.
#[gpui::test]
fn the_settings_take_the_item_off_the_menu_bar(cx: &mut TestAppContext) {
    use crate::app::services::settings::{change_in_memory, keep_in_memory};

    cx.update(keep_in_memory);
    let app = open_app(cx, &[entry("Work")]);
    fake::enable();
    // macOS remembers what an earlier run did. The settings decide.
    fake::hide_as_macos_remembers();
    cx.update(|cx| install(app.state.clone(), cx));
    cx.run_until_parked();
    assert!(fake::is_visible());

    let show = |on: bool, cx: &mut TestAppContext| {
        cx.update(|cx| change_in_memory(cx, |settings| settings.menu_bar_item = on));
        cx.run_until_parked();
    };
    show(false, cx);
    assert!(!fake::is_visible());
    click(cx);
    assert!(!opened(cx), "a click on an item that is not there");
    cx.update(|cx| lock::lock_all(LockReason::Menu, cx));
    cx.run_until_parked();
    show(true, cx);
    assert!(fake::is_visible());
    assert!(
        matches!(
            fake::steps()
                .iter()
                .rfind(|step| matches!(step, Step::SetImage { .. })),
            Some(Step::SetImage { locked: true, .. })
        ),
        "the item came back with the image from before the lock"
    );
    assert!(!fake::misuse());
}

/// The hint says the item may be behind the notch. One that is switched off
/// is nowhere.
#[gpui::test]
fn an_item_that_is_off_is_not_behind_the_notch(cx: &mut TestAppContext) {
    use crate::app::services::hotkeys;
    use crate::app::services::settings::{change_in_memory, keep_in_memory};

    cx.update(keep_in_memory);
    let _app = setup(cx);
    fake::set_item_screen_has_notch(true);
    cx.update(hotkeys::follow_the_settings);
    assert!(cx.update(notch_hint_due));
    cx.update(|cx| change_in_memory(cx, |settings| settings.menu_bar_item = false));
    assert!(!cx.update(notch_hint_due));
}
