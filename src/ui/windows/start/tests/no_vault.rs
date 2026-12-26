//! The main window without a vault to show. It has no page for that: it keeps
//! the lock screen, goes on to another vault, or the first start takes its
//! place.

use super::together::{
    TYPED, empty_vault, first_start, is_in_front, open_main, open_settings, to_the_front,
    with_all_windows,
};
use super::*;
use crate::app::start::purpose::Way;
use crate::app::{Held, Overlay};

const NAMES: [&str; 3] = ["Haushalt", "Verein", "Reisen"];

pub(super) struct Main {
    pub state: Entity<AppState>,
    pub window: AnyWindowHandle,
    /// Every vault the window has asked for, in order.
    asked: Rc<RefCell<Vec<PathBuf>>>,
}

/// The main window on the lock screen of the first of these vaults, as after a
/// launch.
pub(super) fn main_window(cx: &mut TestAppContext, names: &[&str]) -> Main {
    let state = with_all_windows(cx);
    fs::create_dir_all(file(names[0]).parent().unwrap()).unwrap();
    state.update(cx, |state, cx| {
        for name in names {
            fs::write(file(name), "a vault").unwrap();
            state.remember_for_test(file(name));
        }
        state.request_password(file(names[0]), cx);
    });
    let asked = Rc::new(RefCell::new(Vec::new()));
    let heard = asked.clone();
    cx.update(|cx| {
        cx.observe(&state, move |state, cx| {
            let VaultStatus::AwaitingPassword { path, .. } = state.read(cx).vault_status() else {
                return;
            };
            let mut heard = heard.borrow_mut();
            if heard.last() != Some(path) {
                heard.push(path.clone());
            }
        })
        .detach();
    });
    let window = open_main(cx);
    to_the_front(cx, window);
    Main {
        state,
        window,
        asked,
    }
}

impl Main {
    fn keys(&self, cx: &mut TestAppContext, keys: &str) {
        cx.simulate_keystrokes(self.window, keys);
        cx.run_until_parked();
    }

    pub fn unlock(&self, cx: &mut TestAppContext, name: &str) {
        self.state.update(cx, |state, cx| {
            state.request_password(file(name), cx);
            state.open_for_test(file(name), empty_vault());
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn remove(&self, cx: &mut TestAppContext, name: &str) {
        self.state.update(cx, |state, cx| {
            state.remove_vault(&file(name), cx).expect("it goes");
        });
        cx.run_until_parked();
    }

    fn listed(&self, cx: &TestAppContext) -> Vec<PathBuf> {
        self.state.read_with(cx, |state, _| {
            let recents = state.recents().iter();
            recents.map(|recent| recent.path.clone()).collect()
        })
    }

    /// Whose lock screen it is.
    pub fn asks_for(&self, cx: &TestAppContext) -> Option<PathBuf> {
        self.state
            .read_with(cx, |state, _| state.pending_unlock_path())
    }

    fn overlay(&self, cx: &TestAppContext) -> Overlay {
        self.state.read_with(cx, |state, _| state.overlay().clone())
    }

    /// Whether something stands in the password field.
    fn has_typed(&self, cx: &TestAppContext) -> bool {
        (self.state).read_with(cx, |state, _| state.is_held(Held::TypedInMain))
    }
}

/// Nothing else is open, so there is nothing to go back to. The lock screen
/// stays, and the vaults to choose from lie over it, as the button says.
#[gpui::test]
fn escape_offers_the_other_vaults_over_the_lock_screen(cx: &mut TestAppContext) {
    let main = main_window(cx, &["Erster", "Zweiter"]);
    cx.simulate_input(main.window, TYPED);
    assert!(main.has_typed(cx));
    main.keys(cx, "escape");
    assert_eq!(main.overlay(cx), Overlay::VaultSwitcher);
    assert_eq!(main.asks_for(cx), Some(file("Erster")));
    assert!(!main.has_typed(cx));

    // The next one closes what lies on top, and somebody can type at once.
    main.keys(cx, "escape");
    assert_eq!(main.overlay(cx), Overlay::None);
    assert_eq!(main.asks_for(cx), Some(file("Erster")));
    cx.simulate_input(main.window, TYPED);
    assert!(main.has_typed(cx));

    main.keys(cx, "escape");
    main.keys(cx, "down enter");
    assert_eq!(main.asks_for(cx), Some(file("Zweiter")));
    assert!(!main.has_typed(cx));
}

/// A vault that is still open is what Escape goes back to.
#[gpui::test]
fn escape_goes_back_to_an_open_vault(cx: &mut TestAppContext) {
    let main = main_window(cx, &["Offen", "Gefragt"]);
    main.unlock(cx, "Offen");
    main.state
        .update(cx, |state, cx| state.request_password(file("Gefragt"), cx));
    cx.run_until_parked();
    main.keys(cx, "escape");
    assert_eq!(main.overlay(cx), Overlay::None);
    main.state.read_with(cx, |state, _| {
        assert_eq!(state.vault_on_screen(), (Some(file("Offen")), true));
    });
}

/// Whether the vault was open or waited for its password: the window goes on
/// to the next one, and never asks for the one that somebody has just removed.
#[gpui::test]
fn after_a_removal_the_next_vault_is_asked_for(cx: &mut TestAppContext) {
    for is_open in [true, false] {
        let main = main_window(cx, &["Geht", "Bleibt"]);
        if is_open {
            main.unlock(cx, "Geht");
        }
        main.asked.borrow_mut().clear();
        main.remove(cx, "Geht");
        assert_eq!(main.asks_for(cx), Some(file("Bleibt")), "open: {is_open}");
        assert!(!main.asked.borrow().contains(&file("Geht")), "{is_open}");
        main.state.update(cx, |state, cx| {
            state.remove_recent(&file("Bleibt"), cx);
        });
        super::together::close_all(cx);
    }
}

/// Something comes over the window while the vault is being removed, and by the
/// time it is closed the vault is off the list. Whoever typed its password then
/// would have it back there.
#[gpui::test]
fn a_page_over_the_window_leads_to_no_removed_vault(cx: &mut TestAppContext) {
    for over in [
        Overlay::VaultSwitcher,
        Overlay::News(crate::news::About::Running),
    ] {
        let main = main_window(cx, &["Entfernt", "Noch da"]);
        main.state.update(cx, |state, cx| {
            state.remove_vault(&file("Entfernt"), cx).expect("it goes");
            state.open_overlay(over.clone(), cx);
        });
        cx.run_until_parked();
        assert_eq!(main.overlay(cx), over);
        assert_eq!(main.listed(cx), [file("Noch da")], "{over:?}");
        main.asked.borrow_mut().clear();
        main.keys(cx, "escape");
        assert_eq!(main.overlay(cx), Overlay::None);
        assert_eq!(*main.asked.borrow(), [file("Noch da")], "{over:?}");
        main.state.update(cx, |state, cx| {
            state.remove_recent(&file("Noch da"), cx);
        });
        super::together::close_all(cx);
    }
}

/// Without any vault everything begins anew. The settings, where somebody has
/// removed the last one, stay in front.
#[gpui::test]
fn after_the_last_vault_the_first_start_takes_the_place(cx: &mut TestAppContext) {
    for from_the_settings in [true, false] {
        let main = main_window(cx, &["Der letzte"]);
        main.unlock(cx, "Der letzte");
        let settings = from_the_settings.then(|| open_settings(cx, Some(&file("Der letzte"))));
        main.asked.borrow_mut().clear();
        main.remove(cx, "Der letzte");
        assert!(main.asked.borrow().is_empty(), "{from_the_settings}");
        let windows = cx.update(|cx| cx.windows());
        assert!(!windows.contains(&main.window), "{from_the_settings}");
        let start = cx.update(|cx| handle(cx)).expect("the first start");
        assert_eq!(cx.update(|cx| actions::main_window(cx)), Some(start));
        assert_eq!(windows.len(), 1 + usize::from(from_the_settings));
        if let Some(settings) = settings {
            assert!(is_in_front(cx, settings), "whoever is at work there stays");
        }
        super::together::close_all(cx);
    }
}

/// The first start is there already, in front of a main window that somebody
/// needed for something else. It takes the keyboard from nobody either.
#[gpui::test]
fn the_first_start_that_is_there_already_goes_on(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.with_a_vault(cx, "Kommt wieder weg");
    let main = open_main(cx);
    let settings = open_settings(cx, Some(&file("Kommt wieder weg")));
    to_the_front(cx, settings);
    app.state.update(cx, |state, cx| {
        state
            .remove_vault(&file("Kommt wieder weg"), cx)
            .expect("it goes");
    });
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    assert!(!windows.contains(&main) && windows.contains(&app.window));
    assert_eq!(cx.update(|cx| actions::main_window(cx)), Some(app.window));
    assert!(is_in_front(cx, settings), "whoever is at work there stays");
}

/// So does the window for one more vault, with what somebody has typed there.
/// It is the only one left then: the way back leads to the welcome, and a file
/// from the Finder opens in it.
#[gpui::test]
fn the_window_for_one_more_vault_becomes_the_first_start(cx: &mut TestAppContext) {
    for way in [Way::New, Way::Join] {
        let main = main_window(cx, &["Bisher der einzige"]);
        main.unlock(cx, "Bisher der einzige");
        let settings = Rc::new(Settings::default());
        cx.update(|cx| {
            let purpose = Purpose::Another(way);
            window::open_with(main.state.clone(), purpose, settings.clone(), cx);
        });
        cx.run_until_parked();
        let app = the_window(cx, main.state.clone(), settings);
        let typed = |cx: &mut TestAppContext| {
            app.view.read_with(cx, |view, cx| {
                [&view.name, &view.link].map(|field| field.read(cx).value().to_string())
            })
        };
        match way {
            Way::New => app.type_name(cx, "Angefangen"),
            _ => app.type_text(cx, "https://example.com/angefangen"),
        }
        assert!(app.with(cx, |view, _, cx| view.leads_out(cx)));
        let (page, before) = (app.page(cx), typed(cx));
        assert!(before.iter().any(|field| field.ends_with("ngefangen")));

        main.remove(cx, "Bisher der einzige");
        assert_eq!(cx.update(|cx| cx.windows()), [app.window], "{way:?}");
        assert_eq!(cx.update(|cx| actions::main_window(cx)), Some(app.window));
        assert_eq!((app.page(cx), typed(cx)), (page, before), "{way:?}");
        assert!(!app.with(cx, |view, _, cx| view.leads_out(cx)), "{way:?}");
        app.with(cx, |view, _, cx| view.back(cx));
        app.on(cx, Step::Welcome);
        assert_eq!(cx.update(|cx| cx.windows()), [app.window], "{way:?}");

        let vault = file("Aus dem Finder");
        fs::write(&vault, "a vault").unwrap();
        cx.update(|cx| incoming::open(vault.clone(), cx));
        cx.run_until_parked();
        app.on(cx, Step::Unlock);
        assert_eq!(main.asks_for(cx), Some(vault), "{way:?}");
        super::together::close_all(cx);
    }
}

/// The old window has a page that says so. This one has the lock screen of a
/// vault that opens.
#[gpui::test]
fn one_that_cannot_be_chosen_leads_back_to_the_list(cx: &mut TestAppContext) {
    let main = main_window(cx, &["Gemeint", "Daneben"]);
    main.state.update(cx, |state, cx| {
        state.fail_vault_selection(None, "no vault", cx);
    });
    cx.run_until_parked();
    assert_eq!(main.asks_for(cx), Some(file("Gemeint")));
}

/// Whatever somebody does with a few vaults, in whichever order: a window is
/// always there, and it is the first start exactly when there is no vault, also
/// if it was there for one more until then. The main one is on a vault of the
/// list, and it never asks for one that somebody has removed, not even for a
/// moment or when what lay over it is closed.
#[gpui::test]
fn there_is_always_a_vault_or_the_first_start(cx: &mut TestAppContext) {
    let (mut starts, mut removals) = (0, 0);
    for number in 0..40 {
        let mut dice = StdRng::seed_from_u64(number);
        let known = dice.random_range(1..=NAMES.len());
        let main = main_window(cx, &NAMES[..known]);
        let mut done = vec![format!("run {number}, {known} vaults")];
        let mut gone: Vec<PathBuf> = Vec::new();
        for _ in 0..10 {
            let listed: Vec<PathBuf> = main.listed(cx);
            let name = NAMES[dice.random_range(0..NAMES.len())];
            let vault = file(name);
            let is_listed = listed.contains(&vault);
            main.asked.borrow_mut().clear();
            let removed = match dice.random_range(0..9) {
                0..=2 if is_listed => {
                    done.push(format!("{name} goes"));
                    main.remove(cx, name);
                    removals += 1;
                    Some(vault)
                }
                3 => {
                    done.push(format!("{name} opens"));
                    gone.retain(|it| *it != vault);
                    main.unlock(cx, name);
                    (main.state).update(cx, |state, _| {
                        if !is_listed {
                            state.remember_for_test(&vault);
                        }
                    });
                    None
                }
                4 => {
                    done.push(format!("{name} comes from outside"));
                    fs::write(&vault, "a vault").unwrap();
                    gone.retain(|it| *it != vault);
                    cx.update(|cx| incoming::open(vault, cx));
                    None
                }
                5 => {
                    done.push("escape".into());
                    main.keys(cx, "escape");
                    None
                }
                6 => {
                    done.push("a lock".into());
                    cx.update(|cx| lock_all(LockReason::Menu, cx));
                    None
                }
                7 => {
                    done.push("one more vault".into());
                    let settings = Rc::new(Settings::default());
                    let purpose = Purpose::Another(Way::New);
                    cx.update(|cx| window::open_with(main.state.clone(), purpose, settings, cx));
                    None
                }
                _ => {
                    done.push("down enter".into());
                    main.keys(cx, "down enter");
                    None
                }
            };
            cx.run_until_parked();
            gone.extend(removed.clone());
            let asked = main.asked.borrow().clone();
            let is_gone = |it: &PathBuf| gone.contains(it);
            assert!(!asked.iter().any(is_gone), "for a removed one: {done:?}");

            // The window for one more vault may be there beside the main one.
            let windows = cx.update(|cx| cx.windows());
            let start = cx.update(|cx| handle(cx));
            let is_start = |it: &AnyWindowHandle| Some(*it) == start;
            let is_main = |it: &AnyWindowHandle| *it == main.window;
            let known = windows.iter().all(|it| is_start(it) || is_main(it));
            assert!(known && !windows.is_empty(), "{done:?}");
            let has_main = windows.iter().any(is_main);
            let on_screen = main
                .state
                .read_with(cx, |state, _| state.vault_on_screen().0);
            assert_eq!(on_screen.is_some(), has_main, "{done:?}");
            if !has_main {
                assert!(main.listed(cx).is_empty(), "{done:?}");
                assert_eq!(cx.update(|cx| actions::main_window(cx)), start, "{done:?}");
                let pages = cx.update(|cx| first_start::running(cx)).expect("the pages");
                let purpose = pages.read_with(cx, |pages, _| pages.flow().purpose());
                assert_eq!(purpose, Purpose::First, "{done:?}");
                starts += 1;
                break;
            }
            let on_screen = on_screen.expect("a vault");
            assert!(removed.as_ref() != Some(&on_screen), "{done:?}");
        }
        main.state.update(cx, |state, cx| {
            for name in NAMES {
                state.remove_recent(&file(name), cx);
            }
        });
        super::together::close_all(cx);
    }
    assert!(starts > 3 && removals > 30, "{starts} and {removals}");
}
