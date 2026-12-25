//! A file from iCloud Drive that is opened while a vault is on the screen: it
//! comes in the window for one more vault, and the main one goes to it.

use super::another::{Another, WORK, ask_for, main_with_a_vault, make_it_real};
use super::together::{self, first_start, says, with_all_windows};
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

/// What somebody has begun in the window for one more vault stays, and so does
/// the emergency sheet of a first one. The main window is in front and says why
/// the file did not come, also with the list of vaults over it.
#[gpui::test]
fn a_file_that_finds_another_vault_there_is_not_forgotten(cx: &mut TestAppContext) {
    type Begin = fn(&mut TestAppContext) -> (Start, Entity<AppState>, AnyWindowHandle);
    let begun: [(&str, Begin); 3] = [
        ("Name angefangen", |cx| {
            let main = main_with_a_vault(cx);
            let start = ask_for(&main, Way::New, cx);
            start.type_name(cx, "Angefangen");
            (start, main.state.clone(), main.window)
        }),
        ("Link angefangen", |cx| {
            let main = main_with_a_vault(cx);
            let start = ask_for(&main, Way::Join, cx);
            start.type_text(cx, "https://example.com/angefangen");
            (start, main.state.clone(), main.window)
        }),
        ("Blatt noch da", |cx| {
            let state = with_all_windows(cx);
            let start = first_start(cx, state.clone());
            start.with_a_vault(cx, "Blatt mit Worten");
            let main = together::open_main(cx);
            (start, state, main)
        }),
    ];
    for (name, begin) in begun {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let vault = in_the_cloud(name);
        let (start, state, main) = begin(cx);
        let page = start.page(cx);
        state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx);
        });
        cx.update(|cx| incoming::open(vault, cx));
        cx.run_until_parked();
        assert_eq!(start.page(cx), page, "{name}");
        assert!(!file(name).exists(), "{name}");
        let words = tr!("start.another.is_busy", file = format!("{name}.kdbx"));
        assert!(says(cx, main, &words), "{name}");
        let overlay = state.read_with(cx, |state, _| state.overlay().clone());
        assert_eq!(overlay, Overlay::None, "{name}");
        let active = cx.update(|cx| cx.active_window());
        assert_eq!(active, Some(main), "{name}");
    }
}

/// A lock that waits for its save comes first. Nothing else changes then,
/// whatever somebody tries, and the screen says what comes first.
#[gpui::test]
fn nothing_comes_while_a_lock_waits(cx: &mut TestAppContext) {
    let vault = in_the_cloud("Zu früh");
    let here = file("Zu früh und hier");
    make_it_real(&here, "Zu früh und hier");
    let main = main_with_a_vault(cx);
    // The vault has no file, so it cannot be saved.
    main.state.update(cx, |state, cx| state.save_async(cx));
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    type Tries<'a> = Box<dyn Fn(&mut TestAppContext) + 'a>;
    let open = |file: PathBuf| -> Tries {
        Box::new(move |cx| cx.update(|cx| incoming::open(file.clone(), cx)))
    };
    let run = |command: Box<dyn gpui::Action>| -> Tries {
        let main = &main;
        Box::new(move |cx| main.dispatch(cx, &*command))
    };
    let tries: [Tries; 6] = [
        open(vault),
        open(here),
        run(Box::new(actions::CreateVault)),
        run(Box::new(actions::AddSharePointVault)),
        run(Box::new(actions::OpenVault)),
        run(Box::new(actions::OpenVaultSwitcher)),
    ];
    for (n, tries) in tries.iter().enumerate() {
        tries(cx);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| handle(cx)), None, "{n}");
        assert!(!cx.did_prompt_for_paths(), "{n}");
        assert_eq!(main.overlay(cx), Overlay::None, "{n}");
        main.state.read_with(cx, |state, _| {
            let waits = matches!(state.vault_status(), VaultStatus::LockedPendingSave);
            assert!(waits, "{n}");
        });
        let said = cx.update(|cx| {
            with_shared_shell(cx, |shell, _| shell.answer_on_the_lock_screen()).flatten()
        });
        assert_eq!(said, Some(tr!("lock.waiting.comes_first")), "{n}");
        // Such as Quit, which has something else to say.
        main.window
            .update(cx, |_, window, cx| {
                with_shared_shell(cx, |shell, cx| shell.tell("something else", window, cx))
            })
            .unwrap();
        cx.run_until_parked();
    }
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
