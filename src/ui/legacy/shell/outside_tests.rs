//! Vault files that come from outside: opened in the Finder, or dropped on
//! the main window.
use super::*;
use crate::app::VaultStatus;
use crate::app::services::incoming;
use crate::ui::windows::panel::tests::{entry, open_app, open_app_without_a_window};
use gpui::{ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, point};

const FILE: &str = "/nonexistent/ferrispass-outside-tests/Mitgebracht.kdbx";

fn asks_for(state: &Entity<AppState>, file: &str, cx: &mut TestAppContext) -> bool {
    state.read_with(cx, |state, _| {
        matches!(state.vault_status(), VaultStatus::AwaitingPassword { .. })
            && state.current_vault_path() == Some(PathBuf::from(file))
    })
}

#[gpui::test]
fn a_file_from_the_finder_comes_to_the_lock_screen(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Work")]);
    let (sender, files) = async_channel::unbounded();
    // It was handed over while the app was still starting.
    sender.try_send(PathBuf::from(FILE)).unwrap();
    cx.update(|cx| incoming::install(files, cx));
    cx.run_until_parked();
    assert!(asks_for(&app.state, FILE, cx));
    // The vault that was open stays unlocked behind it.
    app.state
        .read_with(cx, |state, _| assert!(state.has_any_unlocked()));

    let another = "/nonexistent/ferrispass-outside-tests/Noch eine.kdbx";
    sender.try_send(PathBuf::from(another)).unwrap();
    cx.run_until_parked();
    assert!(asks_for(&app.state, another, cx));
}

#[gpui::test]
fn it_brings_the_window_with_it(cx: &mut TestAppContext) {
    let (state, _) = open_app_without_a_window(cx, &[]);
    cx.update(|cx| incoming::open(PathBuf::from(FILE), cx));
    cx.run_until_parked();
    assert!(cx.update(|cx| crate::app::actions::main_window(cx).is_some()));
    assert!(asks_for(&state, FILE, cx));
}

#[gpui::test]
fn an_entry_that_is_not_saved_goes_first(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Work")]);
    cx.dispatch_action(app.main, NewEntry);
    cx.run_until_parked();
    cx.simulate_input(app.main, "Bank");
    cx.run_until_parked();
    cx.update(|cx| incoming::open(PathBuf::from(FILE), cx));
    cx.run_until_parked();
    assert!(!asks_for(&app.state, FILE, cx));
    // The second time somebody means it.
    cx.update(|cx| incoming::open(PathBuf::from(FILE), cx));
    cx.run_until_parked();
    assert!(asks_for(&app.state, FILE, cx));
}

#[gpui::test]
fn a_file_can_be_dropped_on_the_window(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Work")]);
    // Somebody has typed something here before they went to the Finder.
    cx.simulate_keystrokes(app.main, "a");
    let mut window = VisualTestContext::from_window(app.main, cx);
    let position = point(px(400.), px(300.));
    let paths = ExternalPaths([PathBuf::from(FILE)].into_iter().collect());
    window.simulate_event(FileDropEvent::Entered { position, paths });
    window.simulate_event(FileDropEvent::Pending { position });
    assert!(!asks_for(&app.state, FILE, cx), "it is only held there");
    let mut window = VisualTestContext::from_window(app.main, cx);
    window.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
    assert!(asks_for(&app.state, FILE, cx));
}
