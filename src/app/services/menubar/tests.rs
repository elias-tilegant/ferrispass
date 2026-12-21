use super::*;
use crate::platform::{
    activation::fake as windows,
    status_item::fake::{self, Step},
};
use crate::ui::windows::panel::tests::{Harness, entry, open_app};
use gpui::{AnyWindowHandle, AppContext, TestAppContext};
use std::time::{Duration, SystemTime};

fn setup(cx: &mut TestAppContext) -> Harness {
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
fn a_click_over_a_hidden_app_opens_the_panel_and_keeps_the_item(cx: &mut TestAppContext) {
    let _app = setup(cx);
    windows::hide_for_test();
    windows::delay_visibility_for_test();
    click(cx);
    assert!(opened(cx));
    assert!(fake::item_on_screen());
    assert_eq!(
        windows::on_screen(),
        [crate::platform::status_item::window_number().unwrap()]
    );
    assert_eq!(
        windows::steps(),
        [windows::Step::Unhide, windows::Step::OrderOut]
    );
}

fn dismiss_while_hide_is_pending(cx: &mut TestAppContext) -> Harness {
    let app = setup(cx);
    windows::hide_for_test();
    click(cx);
    assert!(opened(cx));
    windows::delay_hide_for_test(0.75);
    cx.update(panel::close);
    cx.run_until_parked();
    assert!(!opened(cx));
    assert_eq!(windows::alpha(), 0.);
    app
}

#[gpui::test]
fn open_restores_opacity_after_panel_dismissal(cx: &mut TestAppContext) {
    let app = dismiss_while_hide_is_pending(cx);
    choose(cx, CommandId::APP_OPEN);
    assert_eq!(windows::alpha(), 0.75);
    assert!(is_active(cx, app.main));
}

#[gpui::test]
fn settings_restores_opacity_after_panel_dismissal(cx: &mut TestAppContext) {
    let app = dismiss_while_hide_is_pending(cx);
    choose(cx, CommandId::APP_QUICK_ACCESS);
    assert!(opened(cx));
    assert_eq!(windows::alpha(), 0.);
    choose(cx, CommandId::APP_SETTINGS);
    assert_eq!(windows::alpha(), 0.75);
    assert!(is_active(cx, app.main));
}

#[gpui::test]
fn a_successful_menu_lock_does_not_restore_opacity_during_hide(cx: &mut TestAppContext) {
    let app = dismiss_while_hide_is_pending(cx);
    choose(cx, CommandId::APP_LOCK_ALL);
    assert!(app.state.read_with(cx, |state, _| is_locked(state)));
    assert_eq!(windows::alpha(), 0.);
    windows::finish_hide();
    cx.executor().advance_clock(Duration::from_millis(32));
    cx.run_until_parked();
    assert_eq!(windows::alpha(), 0.75);
    assert!(!windows::on_screen().contains(&windows::MAIN_WINDOW));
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
    assert!(status_item::menu_is_open());
    let app = open_app(cx, &[]);
    assert!(!status_item::menu_is_open());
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
            Step::SetImage { locked } => Some(locked),
            _ => None,
        })
        .collect();
    assert_eq!(images, [true, false, true]);
    assert!(!fake::misuse());
}

thread_local! {
    pub(super) static SHOWS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn choose(cx: &mut TestAppContext, command: CommandId) {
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

#[test]
fn the_menu_lists_the_status_menu_commands_in_table_order() {
    let context = CommandCtx {
        locked: false,
        selection: None,
        query_empty: true,
    };
    let expected: Vec<_> = registry::for_surface(Surface::StatusMenu, &context)
        .map(|(spec, _)| (spec.id, (spec.label)().to_string()))
        .collect();
    let items = rows(false);
    assert_eq!(items.len(), 5);
    assert_eq!(
        items
            .iter()
            .map(|(cmd, row)| (*cmd, row.label.clone()))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        items.iter().map(|(_, r)| r.key).collect::<Vec<_>>(),
        [None, None, Some('l'), Some(','), Some('q')]
    );
    for (command, row) in items {
        assert_eq!(command_for(row.id), Some(command));
    }
    assert_eq!(command_for(0), None);
    assert_eq!(command_for(u32::MAX), None);
}

#[test]
fn lock_everything_is_missing_while_everything_is_locked() {
    let items = rows(true);
    assert_eq!(items.len(), 4);
    assert!(!items.iter().any(|(id, _)| *id == CommandId::APP_LOCK_ALL));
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
    assert_eq!(SHOWS.get(), 2);
    assert!(app.state.read_with(cx, |state, _| matches!(
        state.overlay(),
        crate::app::Overlay::Settings
    )));
    app.state.update(cx, |state, cx| state.close_overlay(cx));
    cx.run_until_parked();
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
    assert!(app.state.read_with(cx, |state, _| matches!(
        state.overlay(),
        crate::app::Overlay::Settings
    )));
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
    refresh(false);
    assert!(idle() >= IDLE);
}

#[gpui::test]
fn the_observer_leaves_the_clock_alone_on_unlock(cx: &mut TestAppContext) {
    // The main window starts the auto-lock clock on unlock. Leave it out
    // here so the only observer of the new vault is the menu bar item.
    let state = cx.new(|_| AppState::default());
    fake::enable();
    cx.update(|cx| install(state.clone(), cx));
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
            Step::SetMenu { rows } => Some(rows),
            _ => None,
        })
        .collect::<Vec<_>>();
    let expected = |locked| {
        rows(locked)
            .into_iter()
            .map(|(_, row)| row)
            .collect::<Vec<_>>()
    };
    assert_eq!(changes, [expected(true), expected(false), expected(true)]);
}

#[gpui::test]
fn nothing_from_a_vault_reaches_the_item(cx: &mut TestAppContext) {
    let app = locked_start(cx);
    unlock(&app.state, cx);
    lock(&app, cx);
    let labels = fake::labels();
    let locked = tr!("menubar.state.locked").to_string();
    assert_eq!(
        labels,
        [
            locked.clone(),
            tr!("menubar.state.unlocked").to_string(),
            locked
        ]
    );
    let mut texts = labels;
    for step in fake::steps() {
        if let Step::SetMenu { rows } = step {
            texts.extend(rows.into_iter().map(|r| r.label));
        }
    }
    assert_eq!(texts.len(), 3 + 4 + 5 + 4);
    for text in texts {
        for marker in [
            "SENTINEL-TITLE-7Qx",
            "SENTINEL-USER-7Qx",
            "sentinel-7qx.invalid",
            "SENTINEL-VAULT-7Qx",
        ] {
            assert!(!text.contains(marker));
        }
    }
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
        if file == dir.join("tests.rs") {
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

fn remove_focus(cx: &mut TestAppContext, app: &Harness) {
    app.main
        .update(cx, |_, window, cx| window.blur(cx))
        .unwrap();
    cx.run_until_parked();
    assert!(
        app.main
            .update(cx, |_, window, cx| window.focused(cx).is_none())
            .unwrap()
    );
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
    assert!(app.state.read_with(cx, |state, _| matches!(
        state.overlay(),
        crate::app::Overlay::Settings
    )));
}

fn dirty_editor(cx: &mut TestAppContext) -> Harness {
    let app = setup(cx);
    cx.dispatch_action(app.main, actions::NewEntry);
    cx.run_until_parked();
    cx.simulate_input(app.main, "Bank");
    cx.run_until_parked();
    SHOWS.set(0);
    windows::hide_for_test();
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
    assert!(
        !windows::steps()
            .iter()
            .any(|s| matches!(s, windows::Step::Hide { .. }))
    );
    choose(cx, CommandId::APP_LOCK_ALL);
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
    assert!(
        !windows::steps()
            .iter()
            .any(|s| matches!(s, windows::Step::Hide { .. }))
    );
}

#[gpui::test]
fn menu_handoff_restores_hidden_windows_without_hiding_again(cx: &mut TestAppContext) {
    let app = setup(cx);
    for command in [CommandId::APP_OPEN, CommandId::APP_SETTINGS] {
        windows::hide_for_test();
        let panel = app.open_panel(cx);
        activate(cx, panel);
        SHOWS.set(0);
        choose(cx, command);
        assert!(!opened(cx));
        assert_eq!(SHOWS.get(), 1);
        assert!(is_active(cx, app.main));
        assert_eq!(windows::steps().last(), Some(&windows::Step::OrderFront));
        assert!(
            !windows::steps()
                .iter()
                .any(|s| matches!(s, windows::Step::Hide { .. }))
        );
    }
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
fn menu_choice_after_panel_focus_loss_still_reaches_main(cx: &mut TestAppContext) {
    let app = setup(cx);
    windows::hide_for_test();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    fake::right_click();
    cx.run_until_parked();
    gpui::VisualTestContext::from_window(panel, cx).deactivate_window();
    cx.run_until_parked();
    assert!(!opened(cx));
    assert_menu_held();
    fake::choose(3);
    cx.run_until_parked();
    assert!(is_active(cx, app.main));
    assert!(app.state.read_with(cx, |state, _| matches!(
        state.overlay(),
        crate::app::Overlay::Settings
    )));
}

fn assert_menu_held() {
    assert!(fake::shown_menu().is_some());
    assert!(!windows::on_screen().contains(&windows::MAIN_WINDOW));
    assert!(
        !windows::steps()
            .iter()
            .any(|s| matches!(s, windows::Step::Hide { .. } | windows::Step::OrderFront))
    );
}

fn hidden_panel_loses_focus(app: &Harness, cx: &mut TestAppContext) {
    windows::hide_for_test();
    windows::delay_visibility_for_test();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    fake::right_click();
    gpui::VisualTestContext::from_window(panel, cx).deactivate_window();
    cx.run_until_parked();
    assert!(!opened(cx));
}

#[gpui::test]
fn cancel_menu_restores_hidden_app_after_tracking(cx: &mut TestAppContext) {
    let app = setup(cx);
    hidden_panel_loses_focus(&app, cx);
    assert_menu_held();
    fake::dismiss_menu();
    cx.run_until_parked();
    assert!(crate::platform::activation::app_is_hidden());
    windows::unhide_for_test();
    assert!(windows::on_screen().contains(&windows::MAIN_WINDOW));
}

#[gpui::test]
fn menu_reopened_panel_inherits_hidden_app(cx: &mut TestAppContext) {
    let app = setup(cx);
    hidden_panel_loses_focus(&app, cx);
    assert_menu_held();
    fake::choose(0);
    cx.run_until_parked();
    assert!(opened(cx));
    assert!(!windows::on_screen().contains(&windows::MAIN_WINDOW));
    cx.update(panel::close);
    assert!(crate::platform::activation::app_is_hidden());
}

fn overdue_choice(cx: &mut TestAppContext, command: CommandId) -> Harness {
    let app = setup(cx);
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
    app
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
    let app = overdue_choice(cx, CommandId::APP_SETTINGS);
    assert!(app.state.read_with(cx, |state, _| matches!(
        state.overlay(),
        crate::app::Overlay::Settings
    )));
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
    windows::hide_for_test();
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
    assert!(!windows::on_screen().contains(&windows::MAIN_WINDOW));
    cx.update(panel::close);
    assert!(crate::platform::activation::app_is_hidden());
}

#[gpui::test]
fn overdue_menu_choice_replaces_an_open_search_with_the_locked_panel(cx: &mut TestAppContext) {
    search_before_deadline(cx, false);
}

#[gpui::test]
fn overdue_menu_choice_forgets_a_search_that_already_lost_focus(cx: &mut TestAppContext) {
    search_before_deadline(cx, true);
}

#[gpui::test]
fn menu_cannot_show_an_open_vault_if_the_lock_check_is_unavailable(cx: &mut TestAppContext) {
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
    assert!(!opened(cx));
}
