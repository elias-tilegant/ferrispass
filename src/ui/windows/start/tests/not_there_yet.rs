//! Windows that are asked for and not there yet. GPUI may make a window at once
//! or a few turns later. Whichever it does, there is one window however often
//! somebody asks, one that was called off in between does not come, and what
//! waits for a window finds it.

use std::cell::Cell;

use super::no_vault::{Main, main_window};
use super::together::{close_all, first_start, to_the_front, with_all_windows};
use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::start::purpose::Way;
use crate::app::with_shared_shell;
use crate::ui::vm::hud::{Said, Why};
use crate::ui::vm::settings::Page as SettingsPage;
use crate::ui::windows::in_turn::in_turn;
use crate::ui::windows::settings::{self, tests as options};
use crate::ui::windows::{about, connect, hud, panel};

/// More turns than it takes until a window is there, whoever makes it.
const TURNS: usize = 6;
const VAULT: &str = "Gleich da";

type Ask = fn(&Main, &mut App);

fn one_more_vault(main: &Main, cx: &mut App) {
    let settings = Rc::new(Settings::default());
    let purpose = Purpose::Another(Way::New);
    window::open_with(main.state.clone(), purpose, settings, cx);
}

fn a_copy(_: &Main, cx: &mut App) {
    connect::open(connect::About::Copy, file(VAULT), cx);
}

fn a_display(_: &Main, cx: &mut App) {
    let run = hud::begin(cx);
    hud::say(run, Said::Not(Why::NoneFits), cx);
}

fn a_lock(_: &Main, cx: &mut App) {
    lock_all(LockReason::Session, cx);
}

/// Runs `first`, and `then` after so many turns of the app.
fn one_after_the_other(
    cx: &mut TestAppContext,
    main: &Main,
    turns: usize,
    [first, then]: [Ask; 2],
) {
    cx.update(|cx| first(main, cx));
    for _ in 0..turns {
        cx.executor().tick();
    }
    cx.update(|cx| then(main, cx));
    cx.run_until_parked();
}

/// How many windows there are beside the main one, which close now.
fn close_the_others(cx: &mut TestAppContext, main: &Main) -> usize {
    let there = cx.update(|cx| cx.windows());
    assert!(there.contains(&main.window));
    cx.update(|cx| {
        panel::close(cx);
        hud::close(cx);
        first_start::end(cx);
        for window in cx.windows().iter().filter(|it| **it != main.window) {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    cx.run_until_parked();
    there.len() - 1
}

#[gpui::test]
fn a_window_that_is_asked_for_twice_is_there_once(cx: &mut TestAppContext) {
    let main = main_window(cx, &[VAULT]);
    main.unlock(cx, VAULT);
    let asks: [(&str, Ask); 6] = [
        ("the settings", |_, cx| settings::open(None, cx)),
        ("about", |_, cx| about::open(cx)),
        ("a copy", a_copy),
        ("one more vault", one_more_vault),
        ("quick access", |_, cx| panel::open(cx)),
        ("the display", a_display),
    ];
    for (name, ask) in asks {
        for turns in 0..TURNS {
            one_after_the_other(cx, &main, turns, [ask, ask]);
            let windows = close_the_others(cx, &main);
            assert_eq!(windows, 1, "{name}, {turns} turns later");
        }
    }
}

/// Whoever asks last gets what they asked for.
#[gpui::test]
fn the_last_one_who_asks_is_heard(cx: &mut TestAppContext) {
    let main = main_window(cx, &[VAULT, "Danach"]);
    main.unlock(cx, VAULT);
    for turns in 0..TURNS {
        let ways: [Ask; 2] = [
            |_, cx| settings::open(Some(settings::Place::App(SettingsPage::Locking)), cx),
            |_, cx| settings::open(Some(settings::Place::App(SettingsPage::Quick)), cx),
        ];
        one_after_the_other(cx, &main, turns, ways);
        let place = options::shows(cx);
        assert_eq!(place, settings::Place::App(SettingsPage::Quick), "{turns}");
        close_the_others(cx, &main);

        let ways: [Ask; 2] = [a_copy, |_, cx| {
            connect::open(connect::About::Elsewhere, file("Danach"), cx);
        }];
        one_after_the_other(cx, &main, turns, ways);
        let shown = cx.update(|cx| connect::shown_for_test(cx));
        let last = Some((connect::About::Elsewhere, file("Danach")));
        assert_eq!(shown, last, "{turns}");
        close_the_others(cx, &main);

        let ways: [Ask; 2] = [a_display, |_, cx| {
            let run = hud::begin(cx);
            hud::say(run, Said::Not(Why::Locked), cx);
        }];
        one_after_the_other(cx, &main, turns, ways);
        let said = cx.update(|cx| hud::said_for_test(cx));
        assert_eq!(said, Some(Said::Not(Why::Locked)), "{turns}");
        close_the_others(cx, &main);
    }
}

#[gpui::test]
fn a_window_that_was_called_off_does_not_come(cx: &mut TestAppContext) {
    let main = main_window(cx, &[VAULT]);
    let cases: [(&str, [Ask; 2]); 6] = [
        (
            "quick access",
            [|_, cx| panel::open(cx), |_, cx| panel::toggle(cx)],
        ),
        ("quick access, a lock", [|_, cx| panel::open(cx), a_lock]),
        ("a copy, a lock", [a_copy, a_lock]),
        ("one more vault, a lock", [one_more_vault, a_lock]),
        ("the display", [a_display, |_, cx| hud::close(cx)]),
        ("the display, a lock", [a_display, a_lock]),
    ];
    for (name, ways) in cases {
        for turns in 0..TURNS {
            main.unlock(cx, VAULT);
            one_after_the_other(cx, &main, turns, ways);
            assert!(!panel::tests::panel_is_open(cx), "{name}, {turns}");
            assert_eq!(cx.update(|cx| hud::said_for_test(cx)), None, "{name}");
            let windows = close_the_others(cx, &main);
            assert_eq!(windows, 0, "{name}, called off {turns} turns later");
        }
    }
}

/// GPUI makes the window even if a lock comes while it is on its way. The name
/// of a vault is in its title, so it stays off the screen until that is clear.
/// The platform of the tests does not say what is on the screen, only what is
/// in front.
#[gpui::test]
fn a_window_that_a_lock_was_faster_than_is_never_seen(cx: &mut TestAppContext) {
    let main = main_window(cx, &[VAULT]);
    let options = cx.update(|cx| {
        let copy = window::options_over_the_window_in_front(VAULT.into(), cx);
        let one_more = window::options_for(Purpose::Another(Way::New), true, cx);
        [copy, one_more].map(|options| (options.show, options.focus))
    });
    assert_eq!(options, [(false, false); 2]);
    let first = cx.update(|cx| window::options_for(Purpose::First, true, cx));
    assert!(first.show && first.focus, "nothing is behind that one");

    // Somebody is in another app, and a lock that comes by itself brings
    // nothing of FerrisPass in front of it, the main window included.
    let in_front = |cx: &mut TestAppContext| cx.update(|cx| cx.active_window());
    let asks: [(&str, Ask); 2] = [("a copy", a_copy), ("one more vault", one_more_vault)];
    for (name, ask) in asks {
        let mut off_the_screen = 0;
        for turns in 0..TURNS {
            main.unlock(cx, VAULT);
            to_the_front(cx, main.window);
            VisualTestContext::from_window(main.window, cx).deactivate_window();
            cx.update(|cx| ask(&main, cx));
            for _ in 0..turns {
                cx.executor().tick();
            }
            let came_up = in_front(cx).is_some();
            if !came_up {
                off_the_screen += cx.update(|cx| cx.windows().len()) - 1;
            }
            cx.update(|cx| lock_all(LockReason::Idle, cx));
            while cx.executor().tick() {
                assert!(came_up || in_front(cx).is_none(), "{name}, {turns}");
            }
            cx.run_until_parked();
            assert_eq!(cx.update(|cx| cx.windows()), [main.window], "{name}");
        }
        assert!(off_the_screen > 0, "{name}: no lock came in between");

        main.unlock(cx, VAULT);
        cx.update(|cx| ask(&main, cx));
        cx.run_until_parked();
        let windows = cx.update(|cx| cx.windows());
        let other = windows.into_iter().find(|window| *window != main.window);
        assert_eq!(in_front(cx), other, "{name}: it comes up without a lock");
        close_the_others(cx, &main);
    }
}

/// FerrisPass never has no window at all on the way from the first start to
/// the main window, and back once the last vault is gone. macOS would give the
/// keyboard to another app.
#[gpui::test]
fn the_next_window_is_there_before_the_last_one_goes(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let left = Rc::new(RefCell::new(Vec::new()));
    let noted = left.clone();
    let _closed = cx
        .update(|cx| cx.on_window_closed(move |cx, _| noted.borrow_mut().push(cx.windows().len())));
    let app = first_start(cx, state);
    app.with_a_vault(cx, "Eins nach dem anderen");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    app.on(cx, Step::Ready);
    app.keys(cx, "enter");
    app.on(cx, Step::Reach);
    app.keys(cx, "enter");
    cx.run_until_parked();
    assert!(!app.is_there(cx));
    assert_eq!(left.take(), [1], "to the main window");

    app.state.update(cx, |state, cx| {
        let vault = file("Eins nach dem anderen");
        state.remove_vault(&vault, cx).expect("it goes");
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| handle(cx)).is_some());
    assert_eq!(left.take(), [1], "to the first start");
    close_all(cx);
}

/// What the first start finds in the turn between its window and the end of the
/// main one.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Meanwhile {
    /// The main window asks for the password of another vault.
    AnotherVault,
    /// A file from the Finder. If the first start has it and goes, the main
    /// window asks for its password.
    AFile,
    MainGoes,
    StartGoes,
}

/// The last vault is gone, and the first start is on its way to take the place
/// of the main window. Whatever comes in between: one window is there, it
/// leads to the vault if there is one, and what asks for the main window finds
/// it.
#[gpui::test]
fn the_first_start_looks_again_before_the_main_window_goes(cx: &mut TestAppContext) {
    use Meanwhile::*;
    let there = |cx: &mut TestAppContext| {
        let windows = cx.update(|cx| cx.windows());
        let ways = cx.update(|cx| [handle(cx), actions::main_window(cx)]);
        let [start, main] = ways.map(|way| way.filter(|window| windows.contains(window)));
        (windows, start, main)
    };
    for meanwhile in [AnotherVault, AFile, MainGoes, StartGoes] {
        let mut in_between = 0;
        for turns in 0..3 * TURNS {
            let main = main_window(cx, &["Geht"]);
            main.unlock(cx, "Geht");
            let vault = file("Kommt dazwischen");
            fs::write(&vault, "a vault").unwrap();
            main.state.update(cx, |state, cx| {
                state.remove_vault(&file("Geht"), cx).expect("it goes");
            });
            for _ in 0..turns {
                cx.executor().tick();
            }
            let (windows, start, _) = there(cx);
            let both = windows.contains(&main.window) && start.is_some();
            in_between += usize::from(both);
            match (meanwhile, start) {
                (AnotherVault, _) => (main.state).update(cx, |state, cx| {
                    state.request_password(vault.clone(), cx);
                }),
                (AFile, _) => cx.update(|cx| incoming::open(vault.clone(), cx)),
                (MainGoes, _) => {
                    let _ = (main.window).update(cx, |_, window, _| window.remove_window());
                }
                (StartGoes, Some(start)) => {
                    let _ = start.update(cx, |_, window, _| window.remove_window());
                    cx.update(first_start::end);
                }
                (StartGoes, None) => {}
            }
            cx.run_until_parked();

            let case = format!("{meanwhile:?}, {turns} turns later");
            let (windows, start, the_main_one) = there(cx);
            assert_eq!(the_main_one, windows.first().copied(), "{case}");
            let is_running = cx.update(|cx| first_start::running(cx)).is_some();
            assert_eq!(is_running, start.is_some(), "{case}");
            match meanwhile {
                AnotherVault if both => {
                    assert_eq!(windows, [main.window], "{case}");
                    assert_eq!(main.asks_for(cx), Some(vault), "{case}");
                }
                AFile => {
                    assert_eq!(windows.len(), 1, "{case}");
                    assert_eq!(main.asks_for(cx), Some(vault), "{case}");
                }
                MainGoes if both => assert!(windows.is_empty(), "{case}"),
                StartGoes if both => assert_eq!(windows, [main.window], "{case}"),
                _ => {}
            }
            close_all(cx);
        }
        assert!(in_between > 0, "{meanwhile:?}");
    }
}

/// The very first start of all, and a vault comes before its window is there,
/// or in the turn after that. A file from the Finder goes to the first start.
/// For any other vault the main window comes instead, also if somebody clicks
/// in the Dock meanwhile.
#[gpui::test]
fn a_vault_that_is_faster_than_the_first_start_has_a_window(cx: &mut TestAppContext) {
    let vault = file("Gleich beim Start");
    fs::create_dir_all(vault.parent().expect("a folder")).unwrap();
    for (is_a_file, in_the_dock) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut in_between = 0;
        for turns in 0.. {
            let state = with_all_windows(cx);
            fs::write(&vault, "a vault").unwrap();
            let is_over = Rc::new(Cell::new(false));
            let over = is_over.clone();
            cx.update(|cx| {
                crate::app::open_main_window_for_test(cx, state.clone());
                in_turn(cx, async move |_| over.set(true));
            });
            for _ in 0..turns {
                cx.executor().tick();
            }
            let is_over = is_over.get();
            in_between += usize::from(!is_over && !cx.update(|cx| cx.windows().is_empty()));
            cx.update(|cx| {
                if is_a_file {
                    incoming::open(vault.clone(), cx);
                } else {
                    state.update(cx, |state, cx| state.request_password(vault.clone(), cx));
                }
                if in_the_dock {
                    crate::app::show_main_window(cx);
                }
            });
            let mut comes_up = false;
            while cx.executor().tick() {
                let start = cx.update(|cx| handle(cx));
                comes_up |= start.is_some_and(|start| cx.windows().contains(&start));
            }

            let case = format!("file {is_a_file}, Dock {in_the_dock}, {turns} turns later");
            let windows = cx.update(|cx| cx.windows());
            assert_eq!(windows.len(), 1, "{case}");
            let main = cx.update(|cx| actions::main_window(cx));
            assert_eq!(main, windows.first().copied(), "{case}");
            let asks = state.read_with(cx, |state, _| state.pending_unlock_path());
            assert_eq!(asks, Some(vault.clone()), "{case}");
            let step = cx.update(|cx| {
                first_start::running(cx).map(|running| running.read(cx).flow().step())
            });
            if is_a_file {
                assert_eq!(step, Some(Step::Unlock), "{case}");
            } else if !is_over {
                assert_eq!(step, None, "{case}");
                assert!(turns > 0 || !comes_up, "it was clear from the start");
                assert!(cx.update(|cx| with_shared_shell(cx, |_, _| ())).is_some());
            }
            close_all(cx);
            if is_over {
                break;
            }
        }
        assert!(in_between > 0);
    }
}

/// Without a main window it is made for what somebody wants to see there.
#[gpui::test]
fn what_waits_for_the_main_window_finds_it(cx: &mut TestAppContext) {
    let main = main_window(cx, &[VAULT, "Aus dem Finder"]);
    let gone = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
        });
        cx.run_until_parked();
    };
    gone(cx);
    let finds = Rc::new(Cell::new(false));
    let found = finds.clone();
    cx.update(|cx| {
        window::with_the_main_window(cx, move |cx| {
            let has_the_keyboard = actions::main_window(cx) == cx.active_window();
            let shell = with_shared_shell(cx, |_, _| ());
            found.set(shell.is_some() && has_the_keyboard);
        });
    });
    cx.run_until_parked();
    assert!(finds.get());

    gone(cx);
    cx.update(|cx| incoming::open(file("Aus dem Finder"), cx));
    cx.run_until_parked();
    assert_eq!(main.asks_for(cx), Some(file("Aus dem Finder")));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}
