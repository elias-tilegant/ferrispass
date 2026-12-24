//! One more vault: the window in front of the main one, which has a vault
//! open and goes on with whatever somebody does there.

use std::time::{Duration, SystemTime};

use super::*;
use crate::app::actions::{AddSharePointVault, CreateVault, NewEntry, main_window};
use crate::app::services::activity;
use crate::app::start::purpose::Way;
use crate::app::{Overlay, SaveStatus};
use crate::keepass::create::{CreateError, create_vault};
use crate::ui::windows::main::tests::{App as Main, consultant, open as open_main};
use crate::ui::windows::panel;
use crate::ui::windows::settings::tests as options;

/// The main window with "Work" in it, and the start window in front.
struct Another {
    main: Main,
    start: Start,
}

const WORK: &str = "/nonexistent/ferrispass-main-window-tests/Work.kdbx";

fn main_with_a_vault(cx: &mut TestAppContext) -> Main {
    fs::create_dir_all(home()).unwrap();
    let main = open_main(cx, consultant());
    cx.update(|cx| {
        secure_input::fake::install(cx, FakeApi::new());
        cx.set_global(Prepared);
        actions::bind_settings_keys(cx);
    });
    main
}

fn another(way: Way, cx: &mut TestAppContext) -> Another {
    let main = main_with_a_vault(cx);
    let start = ask_for(&main, way, cx);
    Another { main, start }
}

fn ask_for(main: &Main, way: Way, cx: &mut TestAppContext) -> Start {
    let was_there = cx.update(|cx| handle(cx)).is_some();
    match way {
        Way::New => main.dispatch(cx, &CreateVault),
        Way::Join => main.dispatch(cx, &AddSharePointVault),
    }
    cx.run_until_parked();
    // macOS puts a new window in front by itself, the platform of the tests
    // does not.
    if was_there {
        let window = cx.update(|cx| handle(cx));
        assert_eq!(cx.update(|cx| cx.active_window()), window, "it is in front");
    }
    the_window(cx, main.state.clone(), Rc::new(Settings::default()))
}

fn bring_forward(window: AnyWindowHandle, cx: &mut TestAppContext) {
    window
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
}

const LINK_PAGE: Page = Page::Join(JoinPage::Link);

impl Another {
    fn on_screen(&self, cx: &mut TestAppContext) -> (Option<PathBuf>, bool) {
        self.main
            .state
            .read_with(cx, |state, _| state.vault_on_screen())
    }

    /// The start window is gone, and the main one has the keyboard.
    #[track_caller]
    fn is_over(&self, cx: &mut TestAppContext) {
        assert!(!self.start.is_there(cx), "the window is closed");
        assert!(cx.update(|cx| handle(cx)).is_none());
        assert!(cx.update(|cx| first_start::running(cx)).is_none());
        assert_eq!(cx.update(|cx| main_window(cx)), Some(self.main.window));
        assert_eq!(cx.update(|cx| cx.windows()), [self.main.window]);
        let active = cx.update(|cx| cx.active_window());
        assert_eq!(active, Some(self.main.window), "it has the keyboard");
    }

    #[track_caller]
    fn nothing_changed(&self, cx: &mut TestAppContext) {
        assert_eq!(self.on_screen(cx), (Some(WORK.into()), true));
        assert_eq!(self.main.overlay(cx), Overlay::None);
    }

    fn is_unlocked(&self, cx: &mut TestAppContext, file: &Path) -> bool {
        self.main
            .state
            .read_with(cx, |state, _| state.is_unlocked_path(file))
    }

    /// Up to the emergency sheet of a new vault.
    fn with_a_vault(&self, cx: &mut TestAppContext, name: &str) {
        let words = self.start.name_it_up_to_the_words(cx, name);
        self.start.type_text(cx, &words);
        self.start.type_text(cx, " ");
        cx.run_until_parked();
        self.start.on(cx, Step::Sheet);
    }

    /// What the notice of the main window says about `vault`.
    fn how_to_get_to(&self, cx: &mut TestAppContext, vault: &Path) -> Option<SharedString> {
        cx.update(|cx| {
            crate::app::with_shared_shell(cx, |shell, cx| shell.how_to_get_to(vault, cx))
        })
        .unwrap()
    }

    fn notices(&self, cx: &mut TestAppContext) -> usize {
        self.notices_in(self.main.window, cx)
    }

    fn notices_in(&self, window: AnyWindowHandle, cx: &mut TestAppContext) -> usize {
        window
            .update(cx, |_, window, cx| {
                use gpui_component::WindowExt as _;
                window.notifications(cx).len()
            })
            .unwrap()
    }
}

/// Everything from its place to the vault in the main window, by keyboard.
#[gpui::test]
fn a_new_vault_ends_in_the_main_window(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.start.on(cx, Step::Place);
    assert!(app.start.with(cx, |view, _, cx| view.leads_out(cx)));
    app.with_a_vault(cx, "Ein zweiter");
    let new = file("Ein zweiter");
    app.nothing_changed(cx);
    assert!(app.is_unlocked(cx, &new), "it is ready behind it");
    // There is a vault now, and no way back from here.
    app.start.keys(cx, "escape");
    app.start.on(cx, Step::Sheet);

    app.start.with(cx, |view, _, cx| view.sheet_done(cx));
    app.is_over(cx);
    assert_eq!(app.on_screen(cx), (Some(new.clone()), true));
    assert!(app.is_unlocked(cx, Path::new(WORK)), "the other one stays");
    assert_eq!(app.main.overlay(cx), Overlay::None);
    app.main.state.read_with(cx, |state, _| {
        assert_eq!(state.recents()[0].path, new);
    });
    assert_eq!(app.notices(cx), 0);
}

/// It opens in the middle of the main window, and as a whole on the display
/// that window is on.
#[gpui::test]
fn it_opens_over_the_main_window(cx: &mut TestAppContext) {
    let main = main_with_a_vault(cx);
    // Not where a window goes by itself.
    main.see(cx).simulate_resize(size(px(900.), px(620.)));
    let app = Another {
        start: ask_for(&main, Way::New, cx),
        main,
    };
    let bounds = |window: AnyWindowHandle, cx: &mut TestAppContext| {
        window.update(cx, |_, window, _| window.bounds()).unwrap()
    };
    let (main, start) = (bounds(app.main.window, cx), bounds(app.start.window, cx));
    assert_eq!(start.size, size(px(460.), px(580.)));
    assert_eq!(start.center(), main.center());

    let room = gpui::Bounds::new(point(px(1000.), px(25.)), size(px(1200.), px(700.)));
    let inside = |x: f32, y: f32| {
        let window = gpui::Bounds::centered_at(point(px(x), px(y)), start.size);
        window::within(room, window).origin
    };
    assert_eq!(inside(1600., 375.), point(px(1370.), px(85.)), "it fits");
    assert_eq!(inside(1010., 30.), point(px(1000.), px(25.)));
    assert_eq!(inside(2190., 720.), point(px(1740.), px(145.)));
    // Where it does not fit, its title bar is there.
    let low = gpui::Bounds::new(point(px(0.), px(25.)), size(px(1024.), px(500.)));
    let window = gpui::Bounds::centered_at(point(px(512.), px(275.)), start.size);
    assert_eq!(window::within(low, window).origin.y, px(25.));
}

/// The first page has nothing before it but the main window.
#[gpui::test]
fn the_way_back_from_the_first_page_is_the_main_window(cx: &mut TestAppContext) {
    let main = main_with_a_vault(cx);
    let mut app = Another {
        start: ask_for(&main, Way::New, cx),
        main,
    };
    for (n, way) in [
        Way::New,
        Way::Join,
        Way::New,
        Way::Join,
        Way::New,
        Way::Join,
    ]
    .into_iter()
    .enumerate()
    {
        if n > 0 {
            app.start = ask_for(&app.main, way, cx);
        }
        let first = match way {
            Way::New => Page::Step(Step::Place),
            Way::Join => LINK_PAGE,
        };
        assert_eq!(app.start.page(cx), first);
        assert!(app.start.with(cx, |view, _, cx| view.goes_back(cx)));
        match n / 2 {
            0 => app.start.keys(cx, "escape"),
            1 => app.start.click(cx, BACK),
            _ => {
                app.start.keys(cx, "cmd-w");
                cx.run_until_parked();
            }
        }
        app.is_over(cx);
        app.nothing_changed(cx);
    }
}

/// One page back is one page back, also here, and the words go with the page
/// of the place.
#[gpui::test]
fn back_goes_page_by_page_and_then_out(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.start.name_it_up_to_the_words(cx, "Doch nicht");
    app.start.keys(cx, "escape");
    app.start.on(cx, Step::Words);
    app.start.keys(cx, "escape");
    app.start.on(cx, Step::Place);
    app.start.keys(cx, "escape");
    app.is_over(cx);
    app.nothing_changed(cx);
    assert!(!file("Doch nicht").exists());
}

// --------------------------------------------------------------- a lock --

/// Every page that somebody can be on goes with a lock, and what was typed.
#[gpui::test]
fn a_lock_wipes_and_closes_every_page(cx: &mut TestAppContext) {
    let main = main_with_a_vault(cx);
    let mut app = Another {
        start: ask_for(&main, Way::New, cx),
        main,
    };
    type Go = fn(&Another, &mut TestAppContext);
    let pages: [(Way, Go); 6] = [
        (Way::New, |_, _| {}),
        (Way::New, |app, cx| {
            app.start.name_it_up_to_the_words(cx, "Gesperrt A");
        }),
        (Way::New, |app, cx| {
            let words = app.start.name_it_up_to_the_words(cx, "Gesperrt B");
            app.start.type_text(cx, &words);
        }),
        (Way::New, |app, cx| {
            app.start.name_it_up_to_the_words(cx, "Gesperrt C");
            app.start.keys(cx, "escape");
            app.start
                .with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
            app.start.type_text(cx, "Regen tuba blechdach sieben");
        }),
        (Way::New, |app, cx| app.with_a_vault(cx, "Gesperrt D")),
        (Way::Join, |app, cx| app.start.type_text(cx, LINK)),
    ];
    let reasons = [LockReason::Idle, LockReason::Session, LockReason::Menu];
    for (n, ((way, go), why)) in (pages.into_iter().zip(reasons.into_iter().cycle())).enumerate() {
        if n > 0 {
            app.main.unlock(cx, "Work", consultant());
            app.start = ask_for(&app.main, way, cx);
        }
        go(&app, cx);
        // The view outlives its window here, and has to be empty by then.
        let service = cx.update(|cx| first_start::running(cx)).unwrap();
        cx.update(|cx| lock_all(why, cx));
        cx.run_until_parked();
        app.is_over(cx);
        assert_eq!(app.start.secrets(cx), [""; 3], "page {n}");
        service.read_with(cx, |service, _| {
            assert!(!service.flow().holds_a_secret(), "page {n}");
            assert!(service.to_show().is_none(), "page {n}");
        });
        assert!(!holds(cx));
        let shown = app.main.state.read_with(cx, |state, _| {
            assert!(!state.has_any_unlocked());
            state.pending_unlock_path()
        });
        assert_eq!(shown, Some(WORK.into()), "it asks for the one in front");
    }
    assert!(file("Gesperrt D").exists(), "that one was made");
    app.main.state.read_with(cx, |state, _| {
        let known = |path: &Path| state.recents().iter().any(|recent| recent.path == path);
        assert!(known(&file("Gesperrt D")));
    });
}

/// Command+L does here what it does in the main window. That asks for an entry
/// that is not saved, wherever the lock was asked for, and this window does not
/// wait for the answer: what is on it is not to be read meanwhile.
#[gpui::test]
fn command_l_locks_from_this_window_as_well(cx: &mut TestAppContext) {
    let mut app = another(Way::New, cx);
    type Lock = fn(&Another, &mut TestAppContext);
    let ways: [Lock; 4] = [
        |app, cx| app.start.keys(cx, "cmd-l"),
        |app, cx| {
            bring_forward(app.main.window, cx);
            cx.simulate_keystrokes(app.main.window, "cmd-l");
        },
        |app, cx| {
            bring_forward(app.main.window, cx);
            let lock = |window: &mut Window, cx: &mut App| {
                crate::app::with_shared_shell(cx, |shell, cx| {
                    shell.click_lock_vault(&gpui::ClickEvent::default(), window, cx);
                })
            };
            let there = app.main.window.update(cx, |_, window, cx| lock(window, cx));
            assert!(there.unwrap().is_some());
        },
        |_, cx| cx.update(menubar::lock_all),
    ];
    for (n, lock) in ways.into_iter().enumerate() {
        if n > 0 {
            app.main.unlock(cx, "Work", consultant());
            app.start = ask_for(&app.main, Way::New, cx);
        }
        app.start
            .name_it_up_to_the_words(cx, &format!("Mit der Taste {n}"));
        write_an_entry(&app, cx);
        bring_forward(app.start.window, cx);
        let service = cx.update(|cx| first_start::running(cx)).unwrap();
        lock(&app, cx);
        cx.run_until_parked();
        app.is_over(cx);
        assert!(!service.read_with(cx, |service, _| service.flow().holds_a_secret()));
        assert!(app.is_unlocked(cx, Path::new(WORK)), "way {n} asks first");
        assert!(has_a_draft(&app, cx));

        cx.simulate_keystrokes(app.main.window, "cmd-l");
        cx.run_until_parked();
        assert!(!app.is_unlocked(cx, Path::new(WORK)));
    }
}

/// The window takes a moment to open. A lock in between was meant for it as
/// well, and with one that waits for a save it does not open at all.
#[gpui::test]
fn a_lock_before_the_window_is_there_keeps_it_away(cx: &mut TestAppContext) {
    let main = main_with_a_vault(cx);
    let asks = |cx: &mut App| window::open_another(main.state.clone(), Way::New, cx);
    let is_there = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update(|cx| handle(cx).is_some() || first_start::running(cx).is_some())
    };
    cx.update(|cx| {
        asks(cx);
        lock_all(LockReason::Session, cx);
    });
    assert!(!is_there(cx));
    cx.update(asks);
    assert!(is_there(cx), "from the lock screen it does open");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    assert!(!is_there(cx));

    main.unlock(cx, "Work", consultant());
    main.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    cx.update(|cx| {
        asks(cx);
        main.state
            .update(cx, |state, cx| assert!(!state.lock_vault(cx)));
    });
    assert!(!is_there(cx));
}

/// The main window asks about an entry before it locks. The window that was on
/// its way does not come up over the question.
#[gpui::test]
fn a_lock_that_asks_first_keeps_it_away_as_well(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.start.keys(cx, "escape");
    app.is_over(cx);
    write_an_entry(&app, cx);
    cx.update(|cx| {
        window::open_another(app.main.state.clone(), Way::New, cx);
        menubar::lock_all(cx);
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| handle(cx)).is_none());
    assert!(cx.update(|cx| first_start::running(cx)).is_none());
    assert!(has_a_draft(&app, cx) && app.is_unlocked(cx, Path::new(WORK)));
}

/// Closing the main window hides FerrisPass. It does not come back because this
/// window goes with it.
#[gpui::test]
fn the_main_window_stays_closed(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    let active = cx.update(|cx| cx.active_window());
    assert_eq!(active, Some(app.start.window));
    cx.update(|cx| lock_all(LockReason::WindowClosed, cx));
    cx.run_until_parked();
    assert!(!app.start.is_there(cx));
    assert_ne!(cx.update(|cx| cx.active_window()), Some(app.main.window));
}

impl Another {
    /// The main window is gone and not only hidden.
    fn without_the_main_window(&self, cx: &mut TestAppContext) {
        let main = self.main.window;
        main.update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows()), [self.start.window]);
    }
}

/// A lock that comes by itself opens no window over another app.
#[gpui::test]
fn a_lock_by_itself_opens_no_main_window(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.without_the_main_window(cx);
    app.start.see(cx).deactivate_window();
    cx.run_until_parked();
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), []);
}

/// The new vault is what a new main window begins with.
#[gpui::test]
fn a_vault_made_without_the_main_window_is_shown_in_a_new_one(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.with_a_vault(cx, "Ohne Hauptfenster");
    app.without_the_main_window(cx);
    app.start.with(cx, |view, _, cx| view.sheet_done(cx));
    assert!(!app.start.is_there(cx));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    let vault = file("Ohne Hauptfenster");
    assert_eq!(app.on_screen(cx), (Some(vault), true));
}

/// A lock that comes by itself while somebody works in another app closes the
/// window, and leaves the keyboard where it is.
#[gpui::test]
fn a_lock_by_itself_stays_behind_the_other_app(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.start.see(cx).deactivate_window();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), None);
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert!(!app.start.is_there(cx));
    assert_eq!(cx.update(|cx| cx.active_window()), None);
}

/// A change in the main window that could not be saved is asked about there.
/// This window closes without a word, by hand and with a lock that waits.
#[gpui::test]
fn a_save_that_fails_is_for_the_main_window(cx: &mut TestAppContext) {
    let mut app = another(Way::New, cx);
    app.main.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    app.main.state.read_with(cx, |state, _| {
        assert!(matches!(state.save_status(), SaveStatus::Failed(_)));
    });
    app.start.keys(cx, "cmd-w");
    cx.run_until_parked();
    app.is_over(cx);

    app.start = ask_for(&app.main, Way::New, cx);
    app.start.name_it_up_to_the_words(cx, "Hinter der Sperre");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    app.is_over(cx);
    app.main.state.read_with(cx, |state, _| {
        assert!(matches!(
            state.vault_status(),
            VaultStatus::LockedPendingSave
        ));
    });
}

/// The key of the new vault takes a second. A lock in between leaves it on
/// the list, and locked.
#[gpui::test]
fn a_lock_while_the_vault_is_made_loses_nothing(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    let words = app.start.name_it_up_to_the_words(cx, "Unterwegs");
    app.start.at_once(cx, |view, window, cx| {
        view.act(cx, |flow| {
            flow.recall_mut().unwrap().type_text(&words);
        });
        view.check(window, cx);
        assert!(view.flow(cx).is_making());
    });
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.is_over(cx);
    assert!(file("Unterwegs").exists());
    app.main.state.read_with(cx, |state, _| {
        assert!(!state.has_any_unlocked(), "nobody finds it open");
        assert_eq!(state.pending_unlock_path(), Some(WORK.into()));
        let known: Vec<&Path> = state.recents().iter().map(|r| r.path.as_path()).collect();
        assert!(known.contains(&file("Unterwegs").as_path()));
    });
}

/// Somebody who types the words does not touch the main window, and is there
/// all the same.
#[gpui::test]
fn typing_in_this_window_keeps_the_vaults_open(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    let now = SystemTime::now;
    activity::reset(now() - Duration::from_secs(500));
    app.start.keys(cx, "a");
    assert!(activity::idle_for(now()) < Duration::from_secs(60));
}

// ------------------------------------------------ what is there already --

/// A second request leads to the same window. What was typed stays, and only
/// a page that nobody has touched makes room for the other way.
#[gpui::test]
fn a_second_request_begins_nothing_anew(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    let asked_again = |way, cx: &mut TestAppContext| {
        bring_forward(app.main.window, cx);
        let start = ask_for(&app.main, way, cx);
        assert_eq!(start.window, app.start.window, "the same window");
        assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    };
    asked_again(Way::New, cx);
    app.start.on(cx, Step::Place);
    asked_again(Way::Join, cx);
    assert_eq!(app.start.page(cx), LINK_PAGE);
    app.start.type_text(cx, LINK);
    asked_again(Way::New, cx);
    assert_eq!(app.start.page(cx), LINK_PAGE, "a link was pasted");
    let link = app.start.view.read_with(cx, |view, cx| {
        view.joins(cx).map(|join| join.typed().to_owned())
    });
    assert_eq!(link.as_deref(), Some(LINK));
    app.start.keys(cx, "cmd-a backspace");
    asked_again(Way::New, cx);
    app.start.on(cx, Step::Place);

    app.start.type_name(cx, "Haus");
    asked_again(Way::Join, cx);
    app.start.on(cx, Step::Place);
    assert_eq!(
        app.start.flow(cx, |flow| flow.typed_name().to_owned()),
        "Haus"
    );
    let words = app.start.name_it_up_to_the_words(cx, "Zweimal gefragt");
    for way in [Way::Join, Way::New] {
        asked_again(way, cx);
        app.start.on(cx, Step::Confirm);
    }
    app.start.keys(cx, "escape");
    let now = app
        .start
        .flow(cx, |flow| flow.words().unwrap().password().to_owned());
    assert_eq!(now, words);
}

/// A new vault cannot take the file of another one, nor the place of one that
/// is open and has lost its file.
#[gpui::test]
fn a_name_that_is_taken_is_refused(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    let folder = file("x").parent().unwrap().to_path_buf();
    fs::create_dir_all(&folder).unwrap();
    fs::write(file("Schon da"), "something").unwrap();
    let gone = file("Offen ohne Datei");
    app.main.state.update(cx, |state, cx| {
        state.park_for_test();
        state.open_for_test(gone.clone(), consultant());
        cx.notify();
    });
    let refused = |name: &str, cx: &mut TestAppContext| {
        app.start.type_name(cx, name);
        app.start.keys(cx, "enter");
        app.start.on(cx, Step::Place);
        app.start.flow(cx, FirstStart::failure)
    };
    assert_eq!(refused("Schon da", cx), Some(CreateError::NameTaken));
    assert_eq!(refused("offen ohne datei", cx), Some(CreateError::IsOpen));
    assert_eq!(fs::read(file("Schon da")).unwrap(), b"something");
    assert!(app.is_unlocked(cx, &gone));

    // The same at the end, if the main window opened it in between.
    let words = app.start.name_it_up_to_the_words(cx, "Knapp");
    app.main.state.update(cx, |state, cx| {
        state.park_for_test();
        state.open_for_test(file("Knapp"), consultant());
        cx.notify();
    });
    app.start.type_text(cx, &words);
    app.start.type_text(cx, " ");
    cx.run_until_parked();
    app.start.on(cx, Step::Place);
    let why = app.start.flow(cx, FirstStart::failure);
    assert_eq!(why, Some(CreateError::IsOpen));
    assert!(!file("Knapp").exists());
}

// -------------------------------------- the main window goes on meanwhile --

/// Types into a new entry and leaves it there.
fn write_an_entry(app: &Another, cx: &mut TestAppContext) {
    app.main.dispatch(cx, &NewEntry);
    cx.run_until_parked();
    cx.simulate_input(app.main.window, "Halb fertig");
    cx.run_until_parked();
    assert!(has_a_draft(app, cx));
}

fn has_a_draft(app: &Another, cx: &mut TestAppContext) -> bool {
    app.main
        .window
        .update(cx, |_, _, cx| {
            crate::app::with_shared_shell(cx, |shell, cx| shell.entry_form_is_dirty(cx))
        })
        .unwrap()
        .unwrap()
}

/// An entry that is not saved yet, or a question that waits for an answer,
/// stays on screen. The new vault waits behind it, and a notice says so.
#[gpui::test]
fn what_somebody_is_doing_there_stays(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    write_an_entry(&app, cx);
    app.with_a_vault(cx, "Wartet dahinter");
    app.start.with(cx, |view, _, cx| view.sheet_done(cx));
    app.is_over(cx);
    assert_eq!(app.on_screen(cx), (Some(WORK.into()), true));
    assert_eq!(app.main.overlay(cx), Overlay::AddEntry);
    assert!(has_a_draft(&app, cx));
    assert!(app.is_unlocked(cx, &file("Wartet dahinter")));
    assert_eq!(app.notices(cx), 1);
    let ready = app.how_to_get_to(cx, &file("Wartet dahinter"));
    assert_eq!(
        ready.as_deref(),
        Some("“Wartet dahinter” is ready. Press ⌘O to go to it.")
    );
}

/// A shared vault that is on this Mac already may be locked, or not on the
/// list any more. The notice does not call it ready, and the list has it.
#[gpui::test]
fn a_notice_says_no_more_than_what_is_so(cx: &mut TestAppContext) {
    let _microsoft = microsoft("Schon hier", 500);
    let copy = joined_before("Schon hier");
    let app = another(Way::Join, cx);
    write_an_entry(&app, cx);
    bring_forward(app.start.window, cx);
    up_to_the_password(&app, cx);
    app.is_over(cx);
    assert!(has_a_draft(&app, cx));
    assert_eq!(app.notices(cx), 1);
    let listed = app.main.state.read_with(cx, |state, _| {
        let mut listed = state.recents().iter();
        listed.any(|recent| recent.path == copy)
    });
    assert!(listed, "that is where the notice leads");
    let locked = app.how_to_get_to(cx, &copy);
    assert_eq!(
        locked.as_deref(),
        Some("“Schon hier” is already on this Mac. Press ⌘O to find it.")
    );

    // While a lock waits for a save, Command+O leads nowhere.
    let main = &app.main;
    main.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    main.state.update(cx, |state, cx| {
        assert!(!state.lock_vault(cx));
    });
    cx.run_until_parked();
    assert_eq!(app.how_to_get_to(cx, &copy), None);
}

/// Somebody joins the vault that is on the screen already. They are there, so
/// nothing has to be said.
#[gpui::test]
fn the_vault_in_front_needs_no_notice(cx: &mut TestAppContext) {
    let _microsoft = microsoft("Schon vorn", 500);
    let copy = joined_before("Schon vorn");
    let app = another(Way::Join, cx);
    app.main.state.update(cx, |state, cx| {
        state.park_for_test();
        state.open_for_test(copy.clone(), consultant());
        cx.notify();
    });
    write_an_entry(&app, cx);
    bring_forward(app.start.window, cx);
    up_to_the_password(&app, cx);
    app.is_over(cx);
    assert!(has_a_draft(&app, cx));
    assert_eq!(app.on_screen(cx), (Some(copy), true));
    assert_eq!(app.notices(cx), 0);
    assert!(app.how_to_get_to(cx, Path::new(WORK)).is_some());
}

#[gpui::test]
fn a_question_that_came_up_meanwhile_stays(cx: &mut TestAppContext) {
    for (n, question) in [Overlay::Conflict, Overlay::FileConflict, Overlay::NotSaved]
        .into_iter()
        .enumerate()
    {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let app = another(Way::New, cx);
        let name = format!("Frage {n}");
        app.with_a_vault(cx, &name);
        app.main.state.update(cx, |state, cx| {
            state.open_overlay(question.clone(), cx);
        });
        cx.run_until_parked();
        app.start.on(cx, Step::Sheet);
        app.start.with(cx, |view, _, cx| view.sheet_done(cx));
        app.is_over(cx);
        assert_eq!(app.main.overlay(cx), question);
        assert_eq!(app.on_screen(cx), (Some(WORK.into()), true));
        assert_eq!(app.notices(cx), 1);
    }
}

/// What nobody has touched gives way to the new vault.
#[gpui::test]
fn an_open_page_of_the_main_window_makes_room(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.with_a_vault(cx, "Macht Platz");
    // Somebody has begun an entry there and written nothing yet.
    app.main.dispatch(cx, &NewEntry);
    cx.run_until_parked();
    assert_eq!(app.main.overlay(cx), Overlay::AddEntry);
    app.start.on(cx, Step::Sheet);
    bring_forward(app.start.window, cx);
    app.start.with(cx, |view, _, cx| view.sheet_done(cx));
    app.is_over(cx);
    assert_eq!(app.main.overlay(cx), Overlay::None);
    assert_eq!(app.on_screen(cx), (Some(file("Macht Platz")), true));
}

/// Whoever closes the window with the sheet in it has a vault all the same.
#[gpui::test]
fn closing_the_sheet_leads_to_the_vault_as_well(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.with_a_vault(cx, "Blatt zu");
    app.start.close(cx);
    app.is_over(cx);
    assert_eq!(app.on_screen(cx), (Some(file("Blatt zu")), true));
}

/// Quitting asks the main window, and that comes forward with its answer.
#[gpui::test]
fn quitting_waits_for_an_entry_in_the_main_window(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.start.name_it_up_to_the_words(cx, "Beenden");
    for (key, action) in [("cmd-q", false), ("", true)] {
        write_an_entry(&app, cx);
        bring_forward(app.start.window, cx);
        if action {
            cx.update(|cx| cx.dispatch_action(&actions::RestartToUpdate));
        } else {
            app.start.keys(cx, key);
        }
        cx.run_until_parked();
        let active = cx.update(|cx| cx.active_window());
        assert_eq!(active, Some(app.main.window));
        assert!(app.notices(cx) > 0);
        assert_eq!(
            app.notices_in(app.start.window, cx),
            0,
            "nobody sees it there"
        );
        assert!(has_a_draft(&app, cx));
        app.start.on(cx, Step::Confirm);
        // Settled for the next round.
        app.main
            .window
            .update(cx, |_, window, cx| {
                crate::app::with_shared_shell(cx, |shell, cx| shell.clear_entry_form(window, cx))
            })
            .unwrap();
        app.main.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        cx.run_until_parked();
    }
}

/// The panel comes and goes over both windows, and its lock is one for all.
#[gpui::test]
fn the_panel_over_it_changes_nothing(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    let words = app.start.name_it_up_to_the_words(cx, "Mit Panel");
    app.start.type_text(cx, &words);
    cx.update(panel::open);
    cx.run_until_parked();
    assert!(cx.update(|cx| panel::is_open(cx)));
    app.start.on(cx, Step::Confirm);
    cx.update(panel::close);
    cx.run_until_parked();
    app.start.on(cx, Step::Confirm);
    app.start.type_text(cx, " ");
    cx.run_until_parked();
    app.start.on(cx, Step::Sheet);
    assert!(app.is_unlocked(cx, &file("Mit Panel")));
}

/// A file is for the main window, wherever it lands.
#[gpui::test]
fn a_file_on_either_window_opens_in_the_main_one(cx: &mut TestAppContext) {
    let app = another(Way::New, cx);
    app.start.type_name(cx, "Bleibt stehen");
    let drop_on = |window: AnyWindowHandle, file: &Path, cx: &mut TestAppContext| {
        let mut window = VisualTestContext::from_window(window, cx);
        let position = point(px(200.), px(200.));
        let paths = gpui::ExternalPaths([file.to_path_buf()].into_iter().collect());
        window.simulate_event(FileDropEvent::Entered { position, paths });
        window.simulate_event(FileDropEvent::Pending { position });
        window.run_until_parked();
        window.simulate_event(FileDropEvent::Submit { position });
        window.run_until_parked();
    };
    type Comes<'a> = &'a dyn Fn(&Path, &mut TestAppContext);
    let ways: [Comes; 3] = [
        &|file, cx| drop_on(app.start.window, file, cx),
        &|file, cx| drop_on(app.main.window, file, cx),
        &|file, cx| cx.update(|cx| incoming::open(file.to_path_buf(), cx)),
    ];
    for (n, comes) in ways.into_iter().enumerate() {
        let vault = home().join(format!("Von aussen {n}.kdbx"));
        fs::write(&vault, "a vault").unwrap();
        comes(&vault, cx);
        cx.run_until_parked();
        assert_eq!(app.on_screen(cx), (Some(vault), false), "way {n}");
        assert_eq!(app.main.overlay(cx), Overlay::None);
        app.start.on(cx, Step::Place);
        let name = app.start.flow(cx, |flow| flow.typed_name().to_owned());
        assert_eq!(name, "Bleibt stehen");
    }
    assert!(app.is_unlocked(cx, Path::new(WORK)));
}

// ------------------------------------------------------- a shared vault --

/// From the link to the page that asks for the master password.
fn up_to_the_password(app: &Another, cx: &mut TestAppContext) {
    app.start.type_text(cx, LINK);
    app.start.keys(cx, "enter");
    app.start.keys(cx, "enter");
    for _ in 0..4 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(5));
    }
    cx.run_until_parked();
    assert_eq!(app.start.page(cx), Page::Join(JoinPage::Found));
    app.start.keys(cx, "enter");
    cx.run_until_parked();
}

/// A real vault in place of what the server of the test sends.
fn make_it_real(copy: &Path, name: &str) {
    let real = home().join(format!("{name} echt.kdbx"));
    let vault = create_vault(&real, name, String::from("ihr Passwort").into());
    drop(vault.expect("a vault"));
    fs::copy(&real, copy).unwrap();
}

#[gpui::test]
fn a_shared_vault_is_unlocked_here_and_shown_there(cx: &mut TestAppContext) {
    let _keychain = tokens::fake::empty();
    let _microsoft = microsoft("Daneben geteilt", 200);
    let app = another(Way::Join, cx);
    assert_eq!(app.start.page(cx), LINK_PAGE);
    up_to_the_password(&app, cx);
    app.start.on(cx, Step::Unlock);
    app.nothing_changed(cx);
    let copy = file("Daneben geteilt");
    make_it_real(&copy, "Daneben geteilt");
    assert!(app.start.password_has_the_caret(cx) && holds(cx));

    app.start.type_text(cx, "falsch");
    app.start.keys(cx, "enter");
    cx.run_until_parked();
    app.start.on(cx, Step::Unlock);
    app.nothing_changed(cx);
    assert!(app.start.with(cx, |view, _, cx| view.went_wrong(cx)));
    app.start
        .with(cx, |view, _, _| assert_eq!(view.lock.wrong_passwords, 1));

    app.start.type_text(cx, "ihr Passwort");
    app.start.keys(cx, "enter");
    cx.run_until_parked();
    app.is_over(cx);
    assert!(!holds(cx));
    assert_eq!(app.on_screen(cx), (Some(copy), true));
    assert!(app.is_unlocked(cx, Path::new(WORK)));
}

/// Somebody types its password into the main window instead.
#[gpui::test]
fn the_main_window_may_be_faster(cx: &mut TestAppContext) {
    let _keychain = tokens::fake::empty();
    let _microsoft = microsoft("Schneller", 200);
    let app = another(Way::Join, cx);
    up_to_the_password(&app, cx);
    let copy = file("Schneller");
    make_it_real(&copy, "Schneller");
    app.start.type_text(cx, "ihr Pass");
    app.main.state.update(cx, |state, cx| {
        assert!(state.recents().iter().any(|recent| recent.path == copy));
        state.park_for_test();
        state.open_for_test(copy.clone(), consultant());
        cx.notify();
    });
    cx.run_until_parked();
    app.is_over(cx);
    assert_eq!(app.start.secrets(cx), [""; 3]);
    assert_eq!(app.on_screen(cx), (Some(copy), true));
}

/// It is on this Mac already. If it is unlocked it is shown, and otherwise the
/// main window asks for its password, as for any other on the list.
#[gpui::test]
fn a_vault_that_was_joined_before_just_opens(cx: &mut TestAppContext) {
    let _microsoft = microsoft("Laengst da", 500);
    let copy = joined_before("Laengst da");
    let app = another(Way::Join, cx);
    up_to_the_password(&app, cx);
    app.is_over(cx);
    assert_eq!(app.on_screen(cx), (Some(copy.clone()), false));
    assert!(app.is_unlocked(cx, Path::new(WORK)));

    app.main.state.update(cx, |state, cx| {
        state.open_for_test(copy.clone(), consultant());
        cx.notify();
    });
    let _microsoft = microsoft("Laengst da", 500);
    let app = Another {
        start: ask_for(&app.main, Way::Join, cx),
        main: app.main,
    };
    up_to_the_password(&app, cx);
    app.is_over(cx);
    assert_eq!(app.on_screen(cx), (Some(copy), true));
}

/// Back from its password, and out: the main window never heard of it, and
/// the vault is on the list.
#[gpui::test]
fn back_from_a_shared_vault_leaves_the_main_window_alone(cx: &mut TestAppContext) {
    let _keychain = tokens::fake::empty();
    let _microsoft = microsoft("Doch lieber nicht", 200);
    let app = another(Way::Join, cx);
    up_to_the_password(&app, cx);
    app.start.on(cx, Step::Unlock);
    app.start.type_text(cx, "halb");
    app.start.keys(cx, "escape");
    assert!(matches!(app.start.page(cx), Page::Join(_)));
    assert_eq!(app.start.secrets(cx), [""; 3]);
    assert!(!holds(cx));
    app.nothing_changed(cx);
    app.start.close(cx);
    app.is_over(cx);
    app.nothing_changed(cx);
    app.main.state.read_with(cx, |state, _| {
        let listed: Vec<&Path> = state.recents().iter().map(|r| r.path.as_path()).collect();
        assert!(listed.contains(&file("Doch lieber nicht").as_path()));
    });
}

/// The field for the password is gone while the vault is opened, and for good
/// if the file turns out to be none. The keys of the window work all the same.
#[gpui::test]
fn the_keyboard_is_never_nowhere(cx: &mut TestAppContext) {
    let cases = [
        ("Taste A", true, "escape"),
        ("Taste B", true, "cmd-l"),
        ("Taste C", false, "escape"),
        ("Taste D", false, "cmd-l"),
        ("Taste E", false, "cmd-,"),
    ];
    for (name, opens, key) in cases {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let _keychain = tokens::fake::empty();
        let _microsoft = microsoft(name, 200);
        let app = another(Way::Join, cx);
        up_to_the_password(&app, cx);
        let copy = file(name);
        if opens {
            make_it_real(&copy, name);
        } else {
            fs::write(&copy, "a text ".repeat(40)).unwrap();
        }
        app.start.type_text(cx, "ihr Passwort");
        // Nothing waits here, so the key is still to be made after this.
        app.start
            .at_once(cx, |view, window, cx| view.unlock(window, cx));
        if !opens {
            cx.run_until_parked();
        }
        let now = app.start.at_once(cx, |view, window, cx| {
            let is_opening = view.service.read(cx).is_opening(cx);
            let has_the_keys = view.focus.is_focused(window);
            (is_opening, view.went_wrong(cx), has_the_keys)
        });
        assert_eq!(now, (opens, !opens, true), "{name}");
        let heard = app.start.window.update(cx, |_, window, cx| {
            window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx)
        });
        assert!(heard.unwrap(), "{name}");
        cx.run_until_parked();
        assert!(!app.is_unlocked(cx, &copy), "{name}");
        match key {
            "escape" => assert!(matches!(app.start.page(cx), Page::Join(_)), "{name}"),
            "cmd-l" => {
                app.is_over(cx);
                assert!(!app.is_unlocked(cx, Path::new(WORK)), "{name}");
            }
            _ => {
                let settings = options::handle(cx);
                assert_eq!(cx.update(|cx| cx.active_window()), Some(settings));
            }
        }
    }
}
