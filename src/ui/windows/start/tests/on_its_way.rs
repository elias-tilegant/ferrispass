//! The main window while the first start waits for a file from iCloud Drive.
//! That can take minutes, and nothing in the main window shows it.

use super::another::make_it_real;
use super::together::{first_start, open_main, to_the_front, with_all_windows};
use super::*;
use crate::app::services::clipboard::ClipboardService;
use crate::app::with_shared_shell;
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::ui::windows::main::tests::{consultant, unsaved};

/// Somebody has chosen a file in iCloud Drive in the first start and is back in
/// the main window. The file is on its way, and stays that until something runs
/// in the background.
fn waits_for_a_file(cx: &mut TestAppContext, app: &Start, main: AnyWindowHandle, name: &str) {
    let drive = home().join(format!("Drive {name}"));
    fs::create_dir_all(&drive).unwrap();
    crate::sync::icloud::fake_drive::add(&drive);
    let vault = drive.join(format!("{name}.kdbx"));
    make_it_real(&vault, name);
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::existing_file));
    to_the_front(cx, main);
    app.at_once(cx, |view, _, cx| view.take_file(vault, cx));
    app.on(cx, Step::Unlock);
    assert!(is_on_its_way(cx, app));
}

fn is_on_its_way(cx: &mut TestAppContext, app: &Start) -> bool {
    app.state.read_with(cx, |state, _| state.is_fetching())
}

/// Presses keys in the window, with nothing running in the background.
fn press(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &str) {
    for key in keys.split(' ') {
        let key = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
        window
            .update(cx, |_, window, cx| window.dispatch_keystroke(key, cx))
            .expect("the window");
    }
}

/// The first start, and beside it the main window with a vault that has
/// entries.
fn beside_a_vault(cx: &mut TestAppContext, name: &str) -> (Start, AnyWindowHandle) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.state.update(cx, |state, cx| {
        state.open_for_test(home().join(format!("Neben {name}.kdbx")), consultant());
        cx.notify();
    });
    let main = open_main(cx);
    (app, main)
}

fn title(cx: &mut TestAppContext) -> Option<String> {
    let view = unsaved::view(cx);
    view.read_with(cx, |view, _| {
        view.shown_title().map(|title| title.to_string())
    })
}

/// That can take minutes, and nothing in the main window shows that the first
/// start waits. So everything there goes on.
#[gpui::test]
fn the_main_window_goes_on_while_a_file_is_on_its_way(cx: &mut TestAppContext) {
    let name = "Kommt noch";
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    let theirs = pasteboard.clone();
    cx.update(|cx| ClipboardService::install_for_test(cx, Box::new(theirs)));
    let (app, main) = beside_a_vault(cx, name);
    waits_for_a_file(cx, &app, main, name);

    press(cx, main, "down");
    let first = title(cx).expect("an entry");
    press(cx, main, "down");
    assert_ne!(title(cx).expect("the next one"), first);
    press(cx, main, "cmd-f n h q");
    assert_eq!(title(cx).as_deref(), Some("NHQ 100"));
    press(cx, main, "cmd-c");
    assert_eq!(pasteboard.ledger().text.as_deref(), Some("NWEISS_TEST"));
    // There is nothing to close, whatever Escape is for otherwise.
    press(cx, main, "escape escape escape escape");
    main.update(cx, |_, window, cx| {
        with_shared_shell(cx, |shell, cx| {
            shell.open_vault_from_outside("/nonexistent/Rechnung.pdf".into(), window, cx);
        });
    })
    .expect("the main window");
    assert!(is_on_its_way(cx, &app), "nothing of that ends the wait");
    let answers = app.state.read_with(cx, |state, _| state.notice().is_none());
    assert!(answers, "in place, as nothing lies over the list");
    main.update(cx, |_, window, cx| {
        window.dispatch_action(Box::new(actions::OpenWhatsNew), cx);
    })
    .expect("the main window");
    let page = VisualTestContext::from_window(main, cx).debug_bounds("fp-news");
    assert!(page.is_some(), "and it does not have to end first");
    assert!(is_on_its_way(cx, &app));

    cx.run_until_parked();
    let waits = app
        .state
        .read_with(cx, |state, _| state.pending_unlock_path());
    assert_eq!(waits, Some(file(name)));
    app.on(cx, Step::Unlock);
    let asks = app.with(cx, |view, window, cx| view.asks_for_password(window, cx));
    assert!(asks, "it is here");
}

/// So does the lock screen of another vault.
#[gpui::test]
fn the_lock_screen_goes_on_while_a_file_is_on_its_way(cx: &mut TestAppContext) {
    let name = "Kommt neben dem Schloss";
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let other = home().join("Hinter dem Schloss.kdbx");
    make_it_real(&other, "Hinter dem Schloss");
    app.state
        .update(cx, |state, cx| state.request_password(other.clone(), cx));
    let main = open_main(cx);
    waits_for_a_file(cx, &app, main, name);
    press(cx, main, "x y enter");
    app.state.read_with(cx, |state, _| {
        let opens = matches!(state.vault_status(), VaultStatus::Opening { .. });
        assert!(opens, "Return has sent the password");
        assert_eq!(state.current_vault_path(), Some(other));
    });
    assert!(is_on_its_way(cx, &app));
}

/// Somebody picks something in the main window that is no vault. That window
/// goes on to the next one it knows, but not before the wait is over: the
/// first start would not hear any more that the file did not come.
#[gpui::test]
fn a_file_that_does_not_come_is_said_whatever_was_picked(cx: &mut TestAppContext) {
    let name = "Kommt nicht an";
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let known = home().join("Wäre an der Reihe.kdbx");
    make_it_real(&known, "Wäre an der Reihe");
    app.state.update(cx, |state, cx| {
        state.remember_for_test(known.clone());
        state.request_password(known, cx);
    });
    let main = open_main(cx);
    waits_for_a_file(cx, &app, main, name);
    app.state.update(cx, |state, cx| {
        let picked = home().join("Einkaufszettel.txt");
        state.fail_vault_selection(Some(picked), "This is no vault.", cx);
    });
    assert!(is_on_its_way(cx, &app));
    let remote = home().join(format!("Drive {name}/{name}.kdbx"));
    fs::remove_file(remote).unwrap();
    cx.run_until_parked();
    app.on(cx, Step::Open);
    assert!(app.flow(cx, |flow| flow.file_trouble().is_some()));
}

/// Its lock screen would take the place of the form.
#[gpui::test]
fn a_form_that_opens_ends_the_wait_for_a_file(cx: &mut TestAppContext) {
    let name = "Kommt nicht mehr";
    let (app, main) = beside_a_vault(cx, name);
    waits_for_a_file(cx, &app, main, name);
    press(cx, main, "down cmd-e");
    let is_open = |cx: &mut TestAppContext| {
        let view = unsaved::view(cx);
        view.read_with(cx, |view, _| view.is_editing())
    };
    assert!(is_open(cx) && !is_on_its_way(cx, &app));
    cx.run_until_parked();
    app.on(cx, Step::Open);
    assert!(is_open(cx));
}

/// One that was open already goes on. What somebody has typed into it by the
/// time the file is here stays, and the file is in the list.
#[gpui::test]
fn a_file_that_arrives_leaves_a_form_with_changes(cx: &mut TestAppContext) {
    let name = "Kommt in die Liste";
    let (app, main) = beside_a_vault(cx, name);
    press(cx, main, "down cmd-e");
    waits_for_a_file(cx, &app, main, name);
    press(cx, main, "x");
    assert!(unsaved::is_there(cx) && is_on_its_way(cx, &app));
    cx.run_until_parked();
    assert!(unsaved::is_there(cx));
    app.on(cx, Step::Open);
    app.state.read_with(cx, |state, _| {
        let mut listed = state.recents().iter().map(|recent| recent.path.as_path());
        assert!(listed.any(|vault| vault == file(name)));
        assert!(state.notice().is_some(), "and somebody hears of it");
    });
}
