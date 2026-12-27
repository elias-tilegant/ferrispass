//! The window for one more vault beside the settings and the main window. What
//! somebody does in one of them is not lost or left lying about in another.

use super::together::*;
use super::*;
use crate::app::actions::in_the_app_menu;
use crate::app::services::menubar;
use crate::app::settings::TextSize;
use crate::app::start::purpose::Way;
use crate::app::{Overlay, with_shared_shell};
use crate::platform::on_display;
use crate::ui::windows::main::tests::unsaved;
use crate::ui::windows::main::tests::window_says;
use crate::ui::windows::settings::tests as options;

const WORK: &str = "/nonexistent/ferrispass-one-more-tests/Work.kdbx";

/// The main window with "Work" in it, and the one for one more vault in front.
fn one_more(cx: &mut TestAppContext, way: Way) -> (Start, AnyWindowHandle) {
    let state = with_all_windows(cx);
    state.update(cx, |state, cx| {
        state.remember_for_test(WORK);
        state.open_for_test(WORK.into(), empty_vault());
        cx.notify();
    });
    let main = open_main(cx);
    let settings = Rc::new(Settings::default());
    cx.update(|cx| {
        window::open_with(state.clone(), Purpose::Another(way), settings.clone(), cx);
    });
    cx.run_until_parked();
    (the_window(cx, state, settings), main)
}

/// Up to the emergency sheet of a new vault.
fn with_a_new_vault(cx: &mut TestAppContext, app: &Start, name: &str) {
    let words = app.name_it_up_to_the_words(cx, name);
    app.type_text(cx, &words);
    app.type_text(cx, " ");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
}

fn on_screen(cx: &mut TestAppContext, app: &Start) -> (Option<PathBuf>, bool) {
    app.state.read_with(cx, |state, _| state.vault_on_screen())
}

fn is_listed(cx: &mut TestAppContext, app: &Start, vault: &Path) -> bool {
    app.state.read_with(cx, |state, _| {
        state.recents().iter().any(|recent| recent.path == vault)
    })
}

// --------------------------------------------- a lock that asks first --

/// Every way to a lock that somebody can choose.
#[derive(Clone, Copy, Debug)]
enum By {
    KeyInTheMainWindow,
    Button,
    KeyInTheSettings,
    KeyInTheNewWindow,
    Chest,
    Menu,
}

/// Somebody locks everything, and the main window asks about an entry that is
/// not saved. What was typed in the other windows is gone by then, and nothing
/// is locked before the answer.
#[gpui::test]
fn a_lock_that_asks_first_leaves_nothing_typed(cx: &mut TestAppContext) {
    for by in [
        By::KeyInTheMainWindow,
        By::Button,
        By::KeyInTheSettings,
        By::KeyInTheNewWindow,
        By::Chest,
        By::Menu,
    ] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (app, main) = one_more(cx, Way::New);
        app.name_it_up_to_the_words(cx, &format!("Gefragt {by:?}"));
        let settings = open_settings(cx, Some(Path::new(WORK)));
        options::begin_to_change_the_password(cx, TYPED);
        assert_eq!(options::typed(cx), TYPED);
        unsaved::begin(cx, main);
        let pages = cx.update(|cx| first_start::running(cx)).unwrap();

        let press = |cx: &mut TestAppContext, window| {
            to_the_front(cx, window);
            cx.simulate_keystrokes(window, "cmd-l");
        };
        match by {
            By::KeyInTheMainWindow => press(cx, main),
            By::KeyInTheSettings => press(cx, settings),
            By::KeyInTheNewWindow => press(cx, app.window),
            By::Chest => cx.update(menubar::lock_all),
            By::Menu => {
                to_the_front(cx, settings);
                let lock = in_the_app_menu(cx, &tr!("menu.app.lock_all"));
                cx.update(|cx| cx.dispatch_action(lock.as_ref()));
            }
            By::Button => {
                to_the_front(cx, main);
                let pressed = main.update(cx, |_, window, cx| {
                    with_shared_shell(cx, |shell, cx| {
                        shell.click_lock_vault(&gpui::ClickEvent::default(), window, cx);
                    })
                });
                pressed.unwrap().expect("its shell");
            }
        }
        cx.run_until_parked();
        assert_eq!(options::typed(cx), "", "{by:?}");
        assert!(!app.is_there(cx), "{by:?}");
        assert!(
            !pages.read_with(cx, |pages, _| pages.flow().holds_a_secret()),
            "{by:?}"
        );
        assert!(!holds(cx), "{by:?}: the keys are free");
        assert!(
            is_unlocked(cx, &app) && unsaved::is_asked_about(cx),
            "{by:?}"
        );
        assert!(is_in_front(cx, main), "{by:?}: it asks");

        unsaved::give_up(cx, main);
        assert!(!is_unlocked(cx, &app), "{by:?}: that was the answer");
    }
}

/// The same with a first start that is still there, on the page with the words
/// to copy down.
#[gpui::test]
fn a_lock_that_asks_first_takes_the_words_of_a_first_start(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.with_a_vault(cx, "Noch abzuschreiben");
    let main = open_main(cx);
    unsaved::begin(cx, main);
    to_the_front(cx, app.window);
    app.keys(cx, "cmd-l");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    assert!(!app.flow(cx, FirstStart::holds_a_secret));
    assert!(is_unlocked(cx, &app) && unsaved::is_asked_about(cx));
    assert!(is_in_front(cx, main));
}

/// A sign-in for a shared vault is over with it as well, wherever somebody is,
/// and nobody waits for the browser any more.
#[gpui::test]
fn a_lock_that_asks_first_ends_a_sign_in(cx: &mut TestAppContext) {
    for is_in in [false, true] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (_keychain, microsoft) = (tokens::fake::empty(), microsoft("Kein Zugang", 200));
        let state = with_all_windows(cx);
        let app = first_start(cx, state);
        app.keys(cx, "3");
        if is_in {
            from_the_link_to_the_facts(cx, &app);
        } else {
            app.type_text(cx, LINK);
            app.keys(cx, "enter enter");
            cx.run_until_parked();
            assert_eq!(app.page(cx), super::Page::Join(JoinPage::Code));
        }
        unlock_another(cx, &app);
        let main = open_main(cx);
        unsaved::begin(cx, main);
        to_the_front(cx, app.window);
        app.keys(cx, "cmd-l");
        cx.run_until_parked();
        assert!(
            is_in_front(cx, main) && unsaved::is_asked_about(cx),
            "it asks"
        );
        assert_eq!(app.page(cx), super::Page::Join(JoinPage::Link), "{is_in}");
        app.view.read_with(cx, |view, cx| {
            let join = view.joins(cx).expect("the pages for it");
            assert!(join.account().is_none() && !join.is_waiting());
        });
        microsoft.asked_for("token");
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        assert_eq!(microsoft.asked_for("token"), 0, "{is_in}");
    }
}

/// Each of the two lock screens has a field of its own, and an empty one says
/// nothing about the other.
#[gpui::test]
fn a_password_goes_from_both_lock_screens(cx: &mut TestAppContext) {
    let _keychain = tokens::fake::empty();
    for (is_in_main, vault) in [(false, "Zwei Felder"), (true, "Noch zwei")] {
        let _microsoft = microsoft(vault, 200);
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (app, main) = one_more(cx, Way::Join);
        from_the_link_to_the_facts(cx, &app);
        app.keys(cx, "enter");
        app.on(cx, Step::Unlock);
        // Not by the lock service, which closes the window at once.
        app.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
            state.request_password(WORK.into(), cx);
        });
        cx.run_until_parked();
        let set = |cx: &mut TestAppContext, text: &str| {
            let typed = main.update(cx, |_, window, cx| {
                let field = with_shared_shell(cx, |shell, _| shell.password_input().clone());
                field.expect("its shell").update(cx, |field, cx| {
                    field.set_value(text.to_owned(), window, cx);
                });
            });
            typed.unwrap();
            cx.run_until_parked();
        };
        let in_main = |cx: &mut TestAppContext| {
            let typed = cx.update(|cx| {
                with_shared_shell(cx, |shell, cx| shell.password_input().read(cx).value())
            });
            typed.expect("a shell").to_string()
        };
        set(cx, TYPED);
        app.type_text(cx, TYPED);
        assert_eq!((in_main(cx).as_str(), &*app.secrets(cx)[2]), (TYPED, TYPED));
        if is_in_main {
            app.keys(cx, "cmd-a backspace");
            assert_eq!(app.secrets(cx)[2], "");
        } else {
            set(cx, "");
        }
        be_away(cx);
        assert_eq!(in_main(cx), "", "{is_in_main}");
        assert!(!app.is_there(cx), "{is_in_main}");
    }
}

/// Nobody is there any more, and the other vaults are locked. What is secret
/// goes with the window. A name is none.
#[gpui::test]
fn nothing_secret_is_left_lying_about_beside_a_locked_vault(cx: &mut TestAppContext) {
    let (_keychain, _microsoft) = (tokens::fake::empty(), microsoft("Niemand hier", 200));
    type Go = fn(&mut TestAppContext, &Start);
    let ways: [(&str, Way, bool, Go); 3] = [
        ("a name", Way::New, true, |cx, app| {
            app.type_text(cx, "Nur ein Name");
        }),
        ("the words", Way::New, false, |cx, app| {
            app.name_it_up_to_the_words(cx, "Und weg");
        }),
        ("a password", Way::Join, false, |cx, app| {
            from_the_link_to_the_facts(cx, app);
            app.keys(cx, "enter");
            app.on(cx, Step::Unlock);
            app.type_text(cx, TYPED);
        }),
    ];
    for (what, way, stays, go) in ways {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (app, _) = one_more(cx, way);
        // Not by the lock service, which closes the window at once.
        app.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        go(cx, &app);
        let pages = cx.update(|cx| first_start::running(cx)).unwrap();
        be_away(cx);
        assert_eq!(app.is_there(cx), stays, "{what}");
        assert!(
            !pages.read_with(cx, |pages, _| pages.flow().holds_a_secret()),
            "{what}"
        );
    }
}

// ------------------------------------------------ the settings beside it --

/// They come up in a window of their own, and stay when the main window goes
/// to the new vault.
#[gpui::test]
fn the_settings_stay_beside_a_new_vault(cx: &mut TestAppContext) {
    let (app, main) = one_more(cx, Way::New);
    with_a_new_vault(cx, &app, "Neben den Einstellungen");
    app.keys(cx, "cmd-,");
    cx.run_until_parked();
    let settings = options::handle(cx);
    assert!(is_in_front(cx, settings));
    app.on(cx, Step::Sheet);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.overlay(), &Overlay::None, "not in the main window");
    });

    to_the_front(cx, app.window);
    app.with(cx, |view, _, cx| view.sheet_done(cx));
    assert!(!app.is_there(cx) && is_in_front(cx, main));
    assert!(cx.update(|cx| cx.windows().contains(&settings)));
    let new = file("Neben den Einstellungen");
    assert_eq!(on_screen(cx, &app), (Some(new), true));
}

/// Somebody has removed the new vault before its last page is done. The words
/// stay until they are left, and the main window does not bring the vault back.
#[gpui::test]
fn a_new_vault_that_was_removed_stays_away(cx: &mut TestAppContext) {
    for closes in [false, true] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (app, main) = one_more(cx, Way::New);
        let name = format!("Nur kurz da {closes}");
        with_a_new_vault(cx, &app, &name);
        app.state.update(cx, |state, cx| {
            state.remove_vault(&file(&name), cx).expect("it goes");
        });
        cx.run_until_parked();
        app.on(cx, Step::Sheet);
        assert!(app.flow(cx, FirstStart::holds_a_secret));
        if closes {
            app.close(cx);
        } else {
            app.with(cx, |view, _, cx| view.sheet_done(cx));
        }
        assert!(!app.is_there(cx) && is_in_front(cx, main));
        assert_eq!(on_screen(cx, &app), (Some(WORK.into()), true));
        assert!(!is_listed(cx, &app, &file(&name)));
        assert_eq!(window_says(cx), [None, None]);
    }
}

/// Somebody removes a vault in the settings while its password is asked for
/// here. Nothing asks for that any more: the vault would be on the list again.
#[gpui::test]
fn a_removed_vault_is_not_asked_for(cx: &mut TestAppContext) {
    let (_keychain, _microsoft) = (tokens::fake::empty(), microsoft("Doch nicht", 200));
    for is_shared in [false, true] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let (app, vault, before) = if is_shared {
            let (app, _) = one_more(cx, Way::Join);
            from_the_link_to_the_facts(cx, &app);
            app.keys(cx, "enter");
            (app, file("Doch nicht"), Step::Join)
        } else {
            // A file that somebody has chosen, and that was opened before.
            let state = with_all_windows(cx);
            let app = first_start(cx, state);
            let vault = home().join("Doch nicht.kdbx");
            fs::write(&vault, b"some vault").unwrap();
            app.state.update(cx, |state, cx| {
                state.remember_for_test(&vault);
                cx.notify();
            });
            app.with(cx, |view, _, cx| view.act(cx, FirstStart::existing_file));
            app.with(cx, |view, _, cx| view.take_file(vault.clone(), cx));
            (app, vault, Step::Open)
        };
        app.on(cx, Step::Unlock);
        assert!(is_listed(cx, &app, &vault), "{before:?}");
        app.type_text(cx, TYPED);
        assert_eq!(app.secrets(cx)[2], TYPED);
        app.state.update(cx, |state, cx| {
            state.remove_vault(&vault, cx).expect("it goes");
        });
        cx.run_until_parked();
        assert_eq!(app.flow(cx, FirstStart::step), before);
        assert_eq!(app.secrets(cx)[2], "", "{before:?}");
        assert!(!is_listed(cx, &app, &vault), "{before:?}");
        app.state.read_with(cx, |state, _| {
            assert_eq!(state.pending_unlock_path(), None, "{before:?}");
        });

        // Somebody takes it once more, and means it.
        let again = |cx: &mut TestAppContext| match is_shared {
            true => app.keys(cx, "enter"),
            false => app.with(cx, |view, _, cx| view.take_file(vault.clone(), cx)),
        };
        again(cx);
        app.type_text(cx, TYPED);
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        app.on(cx, Step::Unlock);
        assert_eq!(app.secrets(cx)[2], TYPED, "{before:?}");
    }
}

/// The same for one that goes from the list before the page has heard anything
/// of it.
#[gpui::test]
fn a_vault_that_goes_at_once_is_not_asked_for(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let vault = home().join("Gleich wieder weg.kdbx");
    fs::write(&vault, b"some vault").unwrap();
    (app.state).update(cx, |state, _| state.remember_for_test(&vault));
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::existing_file));
    app.at_once(cx, |view, _, cx| {
        view.take_file(vault.clone(), cx);
        view.state
            .update(cx, |state, cx| state.remove_recent(&vault, cx));
    });
    cx.run_until_parked();
    app.on(cx, Step::Open);
}

/// It stands beside the main window in the Dock and in the menu "Window", and
/// VoiceOver says the name when it comes to the front. macOS is asked about it
/// by the same name. As the only window it is FerrisPass.
#[gpui::test]
fn it_has_a_name_of_its_own(cx: &mut TestAppContext) {
    let begins_as = |purpose, cx: &mut TestAppContext| {
        let options = cx.update(|cx| window::options_for(purpose, true, cx));
        options.titlebar.and_then(|bar| bar.title)
    };
    let (app, _) = one_more(cx, Way::New);
    for (purpose, name) in [
        (Purpose::First, "FerrisPass"),
        (Purpose::Another(Way::New), "Add vault"),
    ] {
        assert_eq!(begins_as(purpose, cx).as_deref(), Some(name));
    }
    let name = |cx: &mut TestAppContext| app.see(cx).window_title();
    on_display::fake::take_looked_at();
    options::make_the_text(cx, TextSize::Large);
    app.see(cx).run_until_parked();
    assert_eq!(on_display::fake::take_looked_at(), ["Add vault"]);
    let draw = |cx: &mut TestAppContext| {
        app.with(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
    };
    shown_in::with(Language::German, || {
        draw(cx);
        assert_eq!(name(cx).as_deref(), Some("Tresor hinzufügen"));
    });
    draw(cx);
    app.state.update(cx, |state, cx| {
        state.remove_vault(Path::new(WORK), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert_eq!(name(cx).as_deref(), Some("FerrisPass"));
}

/// The vault in the main window goes instead, and it was the only one.
#[gpui::test]
fn one_more_vault_can_become_the_only_one(cx: &mut TestAppContext) {
    let (app, main) = one_more(cx, Way::New);
    let words = app.name_it_up_to_the_words(cx, "Der einzige");
    app.state.update(cx, |state, cx| {
        state.remove_vault(Path::new(WORK), cx).expect("it goes");
    });
    cx.run_until_parked();
    app.on(cx, Step::Confirm);
    app.type_text(cx, &words);
    app.type_text(cx, " ");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    // The main window had nothing to show any more, and comes back with it.
    assert!(!cx.update(|cx| cx.windows()).contains(&main));
    app.with(cx, |view, _, cx| view.sheet_done(cx));
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
    assert_eq!(cx.update(|cx| cx.windows()), [main], "only the new one");
    assert_eq!(on_screen(cx, &app), (Some(file("Der einzige")), true));
}
