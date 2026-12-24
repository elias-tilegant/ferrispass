//! The window for one more vault beside the settings and the main window. What
//! somebody does in one of them is not lost or left lying about in another.

use super::together::*;
use super::*;
use crate::app::actions::LockVault;
use crate::app::services::menubar;
use crate::app::start::purpose::Way;
use crate::app::{Overlay, with_shared_shell};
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

fn has_a_draft(cx: &mut TestAppContext) -> bool {
    let is_dirty = |cx: &mut App| {
        with_shared_shell(cx, |shell, cx| shell.entry_form_is_dirty(cx)).expect("a shell")
    };
    cx.update(is_dirty)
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
        options::begin_an_entry(cx, &app.state, main);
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
                cx.update(|cx| cx.dispatch_action(&LockVault));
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
        assert!(is_unlocked(cx, &app) && has_a_draft(cx), "{by:?}");
        assert!(is_in_front(cx, main), "{by:?}: it asks");

        cx.simulate_keystrokes(main, "cmd-l");
        cx.run_until_parked();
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
    options::begin_an_entry(cx, &app.state, main);
    to_the_front(cx, app.window);
    app.keys(cx, "cmd-l");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    assert!(!app.flow(cx, FirstStart::holds_a_secret));
    assert!(is_unlocked(cx, &app) && has_a_draft(cx));
    assert!(is_in_front(cx, main));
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
        assert_eq!(notices(cx, main), 0);
    }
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
    app.with(cx, |view, _, cx| view.sheet_done(cx));
    assert!(!app.is_there(cx) && is_in_front(cx, main));
    assert_eq!(on_screen(cx, &app), (Some(file("Der einzige")), true));
}
