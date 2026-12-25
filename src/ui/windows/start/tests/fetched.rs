//! A file from iCloud Drive that is opened while a vault is on the screen: it
//! comes in the window for one more vault, and the main one goes to it.

use super::another::{Another, WORK, ask_for, main_with_a_vault, make_it_real};
use super::together::says;
use super::*;
use crate::app::start::Folders;
use crate::app::start::purpose::Way;
use crate::app::{Overlay, with_shared_shell};
use crate::sync::test_cloud::TestCloud;
use crate::tr;
use crate::ui::windows::main::tests::{App as Main, unsaved};

/// A real vault in a folder of what is iCloud Drive for this test.
fn in_the_cloud(name: &str) -> PathBuf {
    let drive = Folders::here().icloud_drive().join(name);
    fs::create_dir_all(&drive).unwrap();
    crate::sync::icloud::fake_drive::add(&drive);
    let vault = drive.join(format!("{name}.kdbx"));
    make_it_real(&vault, name);
    vault
}

fn the_start(main: Main, cx: &mut TestAppContext) -> Another {
    let start = the_window(cx, main.state.clone(), Rc::new(Settings::default()));
    Another { main, start }
}

/// From the Finder, dropped on the window, or chosen in the switcher.
#[gpui::test]
fn every_way_leads_to_the_window_for_one_more_vault(cx: &mut TestAppContext) {
    type Comes = fn(&Main, PathBuf, &mut TestAppContext);
    let ways: [(&str, Comes); 3] = [
        ("Vom Finder", |_, vault, cx| {
            cx.update(|cx| crate::app::services::incoming::open(vault, cx));
        }),
        ("Fallen gelassen", |main, vault, cx| {
            main.window
                .update(cx, |_, window, cx| {
                    with_shared_shell(cx, |shell, cx| {
                        shell.open_vault_from_outside(vault, window, cx);
                    })
                })
                .unwrap();
        }),
        ("Ausgesucht", |main, vault, cx| {
            main.state.update(cx, |state, cx| {
                state.open_overlay(Overlay::VaultSwitcher, cx)
            });
            main.window
                .update(cx, |_, window, cx| {
                    with_shared_shell(cx, |shell, cx| shell.prompt_for_vault_path(window, cx))
                })
                .unwrap();
            cx.run_until_parked();
            cx.simulate_path_prompt_response(|_| Some(vec![vault]));
        }),
    ];
    for (name, comes) in ways {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let vault = in_the_cloud(name);
        let main = main_with_a_vault(cx);
        comes(&main, vault, cx);
        cx.run_until_parked();
        let app = the_start(main, cx);
        app.start.on(cx, Step::Unlock);
        app.nothing_changed(cx);
        assert!(app.start.password_has_the_caret(cx), "{name}");

        app.start.type_text(cx, "ihr Passwort");
        app.start.keys(cx, "enter");
        cx.run_until_parked();
        app.is_over(cx);
        assert_eq!(app.on_screen(cx), (Some(file(name)), true), "{name}");
        assert_eq!(app.main.overlay(cx), Overlay::None, "{name}");
        assert!(app.is_unlocked(cx, Path::new(WORK)), "{name}");
    }
}

/// An entry that is not saved yet stays where it is, and nobody is asked about
/// it: nothing in the main window changes.
#[gpui::test]
fn an_unsaved_entry_may_wait(cx: &mut TestAppContext) {
    let vault = in_the_cloud("Neben dem Eintrag");
    let main = main_with_a_vault(cx);
    unsaved::begin(cx, main.window);
    cx.update(|cx| crate::app::services::incoming::open(vault, cx));
    cx.run_until_parked();
    assert!(unsaved::is_there(cx));
    let app = the_start(main, cx);
    app.start.on(cx, Step::Unlock);
    app.start.keys(cx, "escape");
    app.is_over(cx);
    assert!(unsaved::is_there(cx));
    assert_eq!(app.on_screen(cx), (Some(WORK.into()), true));
}

/// A lock that waits for its save comes first. The file changes nothing then.
#[gpui::test]
fn nothing_comes_while_a_lock_waits(cx: &mut TestAppContext) {
    let vault = in_the_cloud("Zu früh");
    let main = main_with_a_vault(cx);
    // The vault has no file, so it cannot be saved.
    main.state.update(cx, |state, cx| state.save_async(cx));
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    cx.update(|cx| crate::app::services::incoming::open(vault, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| handle(cx)), None);
    main.state.read_with(cx, |state, _| {
        assert!(matches!(
            state.vault_status(),
            VaultStatus::LockedPendingSave
        ));
    });
}

/// The page for a file that did not come offers another one, and nothing that
/// belongs to the first start.
#[gpui::test]
fn one_that_does_not_come_says_so(cx: &mut TestAppContext) {
    let vault = in_the_cloud("Kommt nicht");
    let cloud = TestCloud::with(Vec::new());
    cloud.go_online(false);
    let main = main_with_a_vault(cx);
    cx.update(|cx| crate::app::services::incoming::open(vault, cx));
    cx.run_until_parked();
    let app = the_start(main, cx);
    app.start.on(cx, Step::Open);
    assert!(app.start.with(cx, |view, _, cx| view.went_wrong(cx)));
    let window = app.start.window;
    assert!(says(cx, window, &tr!("start.existing.not_fetched")));
    assert!(says(cx, window, &tr!("start.existing.choose")));
    assert!(!says(cx, window, &tr!("start.existing.not_here")));
    app.nothing_changed(cx);
    // Nothing on it would be lost, so it gives way to another wish.
    let again = ask_for(&app.main, Way::New, cx);
    again.on(cx, Step::Place);
    app.start.keys(cx, "escape");
    app.is_over(cx);
}
