//! The first start beside the settings and the main window. Whichever of them
//! there are, and in whichever order they came, there is one lock, one way to
//! quit and one place for what holds it back.

use std::cell::Cell;
use std::sync::Arc;
use std::time::SystemTime;

use gpui_component::WindowExt as _;

use super::*;
use crate::app::services::hotkeys::Shortcut as Which;
use crate::app::services::settings::{SettingsStore, change_in_memory, keep_in_memory};
use crate::app::services::{activity, lock, shortcuts};
use crate::app::settings::{AppSettings, TextSize};
use crate::app::shortcuts::Combo;
use crate::app::time::wall_clock_for_test;
use crate::app::{PasswordChange, with_shared_shell};
use crate::autotype::hotkey::fake as refuses;
use crate::biometric::{BiometricRegistry, memory::InMemoryBiometricStore};
use crate::keepass::{EntryDraft, VaultDocument};
use crate::platform::keyboard::{Pressed, fake as keyboard};
use crate::platform::{minimized, on_display};
use crate::ui::ds::a11y_prefs::fake::VOICEOVER;
use crate::ui::ds::components::main_window::heard::{self, Heard};
use crate::ui::ds::tokens::{TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};
use crate::ui::screens::drawn;
use crate::ui::vm::settings::Page;
use crate::ui::vm::settings::vault::Act;
use crate::ui::vm::start::sheet_page;
use crate::ui::windows::connect;
use crate::ui::windows::main::tests::unsaved;
use crate::ui::windows::settings::{self, tests as options};

pub(super) const TYPED: &str = "SENTINEL-TYPED";
const ENTRY: &str = "Mailbox";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    FirstStart,
    Settings,
    Main,
}

/// The app as it is with the new main window, before there is a window.
pub(super) fn with_all_windows(cx: &mut TestAppContext) -> Entity<AppState> {
    if cx.update(|cx| cx.try_global::<Prepared>().is_none()) {
        cx.update(keep_in_memory);
        cx.update(|cx| cx.set_global(window::ComesWithTheApp));
        let state = prepare(cx);
        cx.update(actions::bind_main_window_keys);
        cx.update(actions::bind_settings_keys);
        return state;
    }
    prepare(cx)
}

pub(super) fn first_start(cx: &mut TestAppContext, state: Entity<AppState>) -> Start {
    let settings = Rc::new(Settings::default());
    cx.update(|cx| window::open_with(state.clone(), Purpose::First, settings.clone(), cx));
    cx.run_until_parked();
    the_window(cx, state, settings)
}

pub(super) fn open_settings(cx: &mut TestAppContext, vault: Option<&Path>) -> AnyWindowHandle {
    let place = vault.map(|vault| settings::Place::Vault(vault.to_path_buf()));
    cx.update(|cx| settings::open(place, cx));
    cx.run_until_parked();
    options::handle(cx)
}

/// The main window in its new shape, beside whatever is there.
pub(super) fn open_main(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(open_the_main_window);
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
    let shape = main.update(cx, |_, window, cx| {
        with_shared_shell(cx, |shell, cx| {
            shell.use_new_main_view(window, cx);
        })
    });
    shape.expect("the window").expect("its shell");
    cx.run_until_parked();
    main
}

pub(super) fn to_the_front(cx: &mut TestAppContext, window: AnyWindowHandle) {
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window");
    cx.run_until_parked();
}

pub(super) fn is_in_front(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    window
        .update(cx, |_, window, _| window.is_window_active())
        .expect("the window")
}

pub(super) fn notices(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    window
        .update(cx, |_, window, cx| window.notifications(cx).len())
        .expect("the window")
}

pub(super) fn says(cx: &mut TestAppContext, window: AnyWindowHandle, words: &str) -> bool {
    let said = heard::again(&mut VisualTestContext::from_window(window, cx));
    let mut texts = said.iter().flat_map(Heard::texts);
    texts.any(|text| text.contains(words))
}

pub(super) fn is_unlocked(cx: &mut TestAppContext, app: &Start) -> bool {
    app.state.read_with(cx, |state, _| state.has_any_unlocked())
}

pub(super) fn close_all(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        first_start::end(cx);
    });
    cx.run_until_parked();
}

/// Nothing somebody typed and nothing out of a vault is left in any window
/// after a lock, in whichever order they came and whichever of them is in
/// front.
#[gpui::test]
fn a_lock_leaves_nothing_in_any_window(cx: &mut TestAppContext) {
    // A password on the screen is said only then.
    VOICEOVER.set(true);
    let orders = [
        [Kind::FirstStart, Kind::Settings, Kind::Main],
        [Kind::FirstStart, Kind::Main, Kind::Settings],
        [Kind::Settings, Kind::FirstStart, Kind::Main],
    ];
    for (n, order) in orders.into_iter().enumerate() {
        for front in order {
            let case = format!("{order:?}, {front:?} in front");
            let name = format!("Dreierlei {n} {front:?}");
            let state = with_all_windows(cx);
            if order[0] == Kind::Settings {
                open_settings(cx, None);
            }
            let app = first_start(cx, state);
            let words = app.up_to_the_words(cx, &name);
            app.type_text(cx, &words);
            app.type_text(cx, " ");
            cx.run_until_parked();
            app.on(cx, Step::Sheet);
            app.with(cx, |view, _, cx| {
                view.act(cx, |flow| flow.show_secret(true))
            });
            app.state.update(cx, |state, cx| {
                let vault = state.document_for_test();
                let root = vault.snapshot().root.id.clone();
                let draft = EntryDraft {
                    title: ENTRY.into(),
                    ..EntryDraft::default()
                };
                vault.create_entry(&root, &draft).expect("an entry");
                cx.notify();
            });
            let mut windows = [app.window; 3];
            for (at, kind) in order.into_iter().enumerate() {
                windows[at] = match kind {
                    Kind::FirstStart => app.window,
                    Kind::Main => open_main(cx),
                    Kind::Settings => {
                        let window = open_settings(cx, Some(&file(&name)));
                        options::begin_to_change_the_password(cx, TYPED);
                        window
                    }
                };
            }
            let window = |kind| windows[order.iter().position(|other| *other == kind).unwrap()];
            assert_eq!(cx.update(|cx| cx.windows().len()), 3, "{case}");
            assert!(says(cx, app.window, &words), "{case}");
            assert!(says(cx, window(Kind::Main), ENTRY), "{case}");
            assert!(options::holds_something(cx), "{case}");

            to_the_front(cx, window(front));
            cx.simulate_keystrokes(window(front), "cmd-l");
            cx.run_until_parked();
            assert!(!is_unlocked(cx, &app), "{case}");
            assert!(!app.flow(cx, FirstStart::holds_a_secret), "{case}");
            assert_eq!(app.secrets(cx), ["", "", ""], "{case}");
            assert!(!options::holds_something(cx), "{case}");
            for window in windows {
                for (at, secret) in [&*words, ENTRY, TYPED].into_iter().enumerate() {
                    assert!(!says(cx, window, secret), "{case}: number {at}");
                }
            }
            close_all(cx);
        }
    }
}

/// ⌘, as in every other window.
#[gpui::test]
fn the_key_for_the_settings_opens_them(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.keys(cx, "cmd-,");
    cx.run_until_parked();
    let settings = options::handle(cx);
    assert!(is_in_front(cx, settings) && app.is_there(cx));
}

/// ⌘L where there is no vault yet: the words go, as with every other lock.
#[gpui::test]
fn the_key_for_locking_takes_the_words(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.up_to_the_words(cx, "Vor dem Tresor");
    app.keys(cx, "cmd-l");
    app.on(cx, Step::Place);
    assert!(!app.flow(cx, FirstStart::holds_a_secret));
}

/// Without the main window nothing would lock any more, and the settings are
/// no reason to leave a vault open.
#[gpui::test]
fn closing_the_first_start_locks_beside_the_settings(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.with_a_vault(cx, "Nur Einstellungen");
    let settings = open_settings(cx, Some(&file("Nur Einstellungen")));
    options::begin_to_change_the_password(cx, TYPED);
    app.close(cx);
    assert_eq!(cx.update(|cx| cx.windows()), [settings]);
    assert!(!is_unlocked(cx, &app) && !options::holds_something(cx));
}

/// The first start shows no notices, and a second press quits. Somebody has to
/// read what is lost then.
#[gpui::test]
fn what_holds_quitting_back_is_said_in_the_main_window(cx: &mut TestAppContext) {
    for key in ["cmd-q", "cmd-w"] {
        let state = with_all_windows(cx);
        let app = first_start(cx, state);
        app.with_a_vault(cx, key);
        // Somebody takes the file away, so there is nothing to save to.
        fs::remove_file(file(key)).unwrap();
        app.state.update(cx, |state, cx| state.save_async(cx));
        cx.run_until_parked();
        app.keys(cx, key);
        cx.run_until_parked();
        assert!(app.is_there(cx) && is_unlocked(cx, &app), "{key}");
        let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
        assert_ne!(main, app.window, "{key}");
        assert!(is_in_front(cx, main), "{key}");
        assert_eq!(notices(cx, main), 1, "{key}");
        assert!(cx.update(actions::quit_from_anywhere), "{key}: told once");
        close_all(cx);
    }
}

/// ⌘M is for the window in front, also beside the main one.
#[gpui::test]
fn minimize_reaches_the_first_start(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.with_a_vault(cx, "Ins Dock");
    open_main(cx);
    to_the_front(cx, app.window);
    minimized::fake::take();
    app.keys(cx, "cmd-m");
    cx.run_until_parked();
    assert_eq!(minimized::fake::take(), (1, 0));
}

/// The Dock keeps the last picture of a window. There is no word and no
/// password on it, and afterwards all of them are still there.
#[gpui::test]
fn the_picture_in_the_dock_has_no_password(cx: &mut TestAppContext) {
    const OWN: &str = "regen tuba blechdach sieben";
    const TYPED: &str = "flussdiamant";
    // What is on the page is said only then.
    VOICEOVER.set(true);
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let to_the_dock = |cx: &mut TestAppContext| {
        minimized::fake::take();
        app.keys(cx, "cmd-m");
        cx.run_until_parked();
        assert_eq!(minimized::fake::take(), (1, 0), "with a new picture");
    };
    let and_back = |cx: &mut TestAppContext| {
        app.see(cx).deactivate_window();
        to_the_front(cx, app.window);
    };
    let is_covered = |cx: &mut TestAppContext, field: fn(&StartView) -> &Entity<InputState>| {
        let view = app.view.read_with(cx, |view, _| field(view).clone());
        view.read_with(cx, |field, _| field.presentation().is_masked())
    };

    let words = app.up_to_the_words(cx, "Im Dock");
    app.type_text(cx, TYPED);
    assert!(says(cx, app.window, TYPED), "a typed word");
    to_the_dock(cx);
    assert!(!says(cx, app.window, TYPED));
    and_back(cx);
    assert!(says(cx, app.window, TYPED));

    to_the_dock(cx);
    app.with(cx, |view, _, cx| view.back(cx));
    assert!(says(cx, app.window, &words), "the words to read");
    to_the_dock(cx);
    // One of the words alone can also stand in a text of the page.
    let all: Vec<&str> = words.split(' ').collect();
    for two in all.windows(2) {
        assert!(!says(cx, app.window, &two.join(" ")));
    }
    and_back(cx);
    assert!(says(cx, app.window, &words));

    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    app.type_text(cx, OWN);
    assert!(!is_covered(cx, |view| &view.own), "it shows from the start");
    to_the_dock(cx);
    assert!(is_covered(cx, |view| &view.own));
    assert_eq!(app.secrets(cx), [OWN, "", ""]);
    app.keys(cx, "enter");
    app.type_text(cx, OWN);
    app.with(cx, |view, window, cx| {
        (view.again).update(cx, |field, cx| field.set_masked(false, window, cx));
    });
    to_the_dock(cx);
    assert!(is_covered(cx, |view| &view.again));

    app.keys(cx, "enter");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    app.with(cx, |view, _, cx| {
        view.act(cx, |flow| flow.show_secret(true))
    });
    assert!(says(cx, app.window, OWN), "to copy it down");
    to_the_dock(cx);
    assert!(!says(cx, app.window, OWN));
}

/// The settings are open before there is a vault.
#[gpui::test]
fn a_new_vault_is_everywhere_at_once(cx: &mut TestAppContext) {
    const NAME: &str = "Sofort überall";
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let settings = open_settings(cx, None);
    assert!(!says(cx, settings, NAME));
    to_the_front(cx, app.window);
    app.with_a_vault(cx, NAME);
    assert!(says(cx, settings, NAME), "in the sidebar");
    assert_eq!(open_settings(cx, Some(&file(NAME))), settings);
    options::begin_to_change_the_password(cx, TYPED);
    app.state.update(cx, |state, cx| {
        let health = state.vault_health().expect("an open vault");
        assert_eq!(health.vaults.len(), 1);
        assert_eq!(health.locked, [""; 0].map(PathBuf::from));
        // Its owner has just made up the password and types it a few times
        // before Touch ID is offered.
        assert!(!state.may_offer_touch_id(&file(NAME)));
        let root = state.document_for_test().snapshot().root.id.clone();
        let made = state.create_entry(&root, EntryDraft::default(), cx);
        assert!(made.is_ok() && state.shows_first_entry_hint());
    });
    let main = open_main(cx);
    assert!(says(cx, main, NAME));
}

/// Longer than anybody has set for the lock.
pub(super) fn be_away(cx: &mut TestAppContext) {
    activity::reset(SystemTime::now() - Duration::from_secs(600));
    cx.executor()
        .advance_clock(Duration::from_secs(lock::IDLE_CHECK_SECS));
    cx.run_until_parked();
}

/// Nobody is there any more, and no vault is unlocked. The words and what
/// somebody typed are gone all the same.
#[gpui::test]
fn nothing_stays_on_a_page_when_nobody_is_there(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.up_to_the_words(cx, "Niemand da");
    assert!(app.flow(cx, FirstStart::holds_a_secret));
    be_away(cx);
    assert!(!app.flow(cx, FirstStart::holds_a_secret));

    let file = home().join("Auch niemand.kdbx");
    fs::write(&file, b"some vault").unwrap();
    cx.update(|cx| incoming::open(file, cx));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    app.type_text(cx, TYPED);
    assert_eq!(app.secrets(cx)[2], TYPED);
    be_away(cx);
    app.on(cx, Step::Unlock);
    assert_eq!(app.secrets(cx)[2], "");

    // Nothing is left to lock once the window has gone.
    app.type_text(cx, TYPED);
    let holds = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.has_anything_to_lock())
    };
    assert!(holds(cx));
    app.close(cx);
    cx.run_until_parked();
    assert!(!holds(cx));
}

/// The Mac was asleep, and the app heard nothing of it before. What was there
/// by then goes, as an open vault does. Whoever has just begun is back.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_mac_that_wakes_up_finds_nothing_on_a_page(cx: &mut TestAppContext) {
    let macos = cx.update(lock::fake_session_lock::FakeSessionLock::install);
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let file = home().join("Vor dem Schlaf.kdbx");
    fs::write(&file, b"some vault").unwrap();
    for is_new in [true, false] {
        if is_new {
            app.up_to_the_words(cx, "Vor dem Schlaf");
        } else {
            cx.update(|cx| incoming::open(file.clone(), cx));
            cx.run_until_parked();
            app.on(cx, Step::Unlock);
            app.type_text(cx, TYPED);
        }
        let is_there = |cx: &mut TestAppContext| match is_new {
            true => app.flow(cx, FirstStart::holds_a_secret),
            false => app.secrets(cx)[2] == TYPED,
        };
        for since in [0, 3600] {
            wall_clock_for_test::move_forward(Duration::from_secs(since));
            macos.wake();
            cx.run_until_parked();
            assert_eq!(is_there(cx), since == 0, "{is_new}");
        }
    }
}

/// A report that comes late takes nothing from somebody who is typing, however
/// long that takes.
#[cfg(target_os = "macos")]
#[gpui::test]
fn whoever_types_a_password_is_there(cx: &mut TestAppContext) {
    let macos = cx.update(lock::fake_session_lock::FakeSessionLock::install);
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let later = |cx: &mut TestAppContext| {
        wall_clock_for_test::move_forward(Duration::from_secs(4));
        macos.wake();
        cx.run_until_parked();
    };
    app.up_to_the_words(cx, "Langsam");
    for key in ["a", "b", "backspace", "backspace"] {
        app.keys(cx, key);
        later(cx);
        assert!(app.flow(cx, FirstStart::holds_a_secret), "{key}");
        app.on(cx, Step::Confirm);
    }
    app.keys(cx, "escape");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    for (step, field) in [(Step::Own, 0), (Step::Confirm, 1), (Step::Unlock, 2)] {
        if step == Step::Unlock {
            cx.update(|cx| lock::lock_all(lock::LockReason::Key, cx));
            let file = home().join("Langsam geöffnet.kdbx");
            fs::write(&file, b"some vault").unwrap();
            cx.update(|cx| incoming::open(file, cx));
            cx.run_until_parked();
        }
        app.on(cx, step);
        let mut typed = String::new();
        for part in ["regen tuba ", "blechdach ", "sieben"] {
            app.type_text(cx, part);
            typed.push_str(part);
            later(cx);
            assert_eq!(app.secrets(cx)[field], typed, "{step:?}");
        }
        if step == Step::Own {
            app.keys(cx, "enter");
        }
    }
}

/// The words to copy down are the old ones once the settings have changed the
/// master password. Somebody would write them on the sheet.
#[gpui::test]
fn a_changed_password_is_not_there_to_copy_down(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let words = app.up_to_the_words(cx, "Gleich anders");
    app.type_text(cx, &words);
    app.type_text(cx, " ");
    cx.run_until_parked();
    app.with(cx, |view, _, cx| {
        view.act(cx, |flow| flow.show_secret(true))
    });
    let vault = file("Gleich anders");
    let new = zeroize::Zeroizing::new("harbour quilt seven lantern".to_string());
    let judge = |_: &str, _: &[&str]| Ok::<_, ()>(());
    let begun = app.state.update(cx, |state, cx| {
        state.change_master_password(&vault, &words, new, &[], judge, cx)
    });
    begun.expect("it begins");
    assert!(
        app.flow(cx, FirstStart::holds_a_secret),
        "it is not done yet"
    );
    cx.run_until_parked();
    let change = app
        .state
        .read_with(cx, |state, _| state.password_change(&vault));
    assert!(matches!(change, Some(PasswordChange::Done { .. })));
    let why = |cx: &mut TestAppContext| {
        assert!(!app.flow(cx, FirstStart::holds_a_secret));
        app.flow(cx, |flow| sheet_page(flow).expect("the sheet").cleared)
    };
    assert_eq!(why(cx), Some(tr!("start.sheet.changed")));
    app.keys(cx, "cmd-l");
    app.on(cx, Step::Sheet);
    assert_eq!(why(cx), Some(tr!("start.sheet.changed")));
}

/// "All set" about a vault that was removed in the settings is about nothing.
/// The words to copy down stay until somebody leaves them.
#[gpui::test]
fn a_removed_vault_ends_the_pages_about_it(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let ways = [
        (Step::Ready, false),
        (Step::Reach, true),
        (Step::Sheet, false),
        (Step::Sheet, true),
    ];
    for (n, (step, has_another)) in ways.into_iter().enumerate() {
        let what = format!("{step:?}, another vault: {has_another}");
        let app = first_start(cx, state.clone());
        let name = format!("Wieder weg {n}");
        app.with_a_vault(cx, &name);
        if step != Step::Sheet {
            app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
        }
        if step == Step::Reach {
            app.keys(cx, "enter");
        }
        app.on(cx, step);
        let settings = open_settings(cx, Some(&file(&name)));
        cx.update(|cx| lock_all(LockReason::Idle, cx));
        cx.run_until_parked();
        app.on(cx, step);
        app.state.update(cx, |state, cx| {
            if has_another {
                state.remember_for_test("/nonexistent/Another.kdbx");
            }
            state.remove_vault(&file(&name), cx).expect("it goes");
        });
        cx.run_until_parked();
        if step == Step::Sheet {
            app.on(cx, step);
            app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
        }
        assert!(!app.is_there(cx), "{what}");
        let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
        assert_ne!(main, app.window, "{what}");
        // Without a vault everything begins at the welcome.
        let begins_anew = cx.update(|cx| handle(cx)) == Some(main);
        assert_eq!(begins_anew, !has_another, "{what}");
        assert!(cx.update(|cx| cx.windows().contains(&settings)), "{what}");
        assert!(file(&name).exists(), "{what}: the file stays");
        app.state.update(cx, |state, cx| {
            state.remove_recent(Path::new("/nonexistent/Another.kdbx"), cx);
        });
        close_all(cx);
    }
}

/// What a button in the settings leads to is in the main window, which nobody
/// has opened yet.
#[gpui::test]
fn the_settings_open_the_main_window_beside_the_first_start(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.with_a_vault(cx, "Von dort");
    let vault = file("Von dort");
    open_settings(cx, Some(&vault));
    // The first copy has a window of its own, and that needs no main one.
    options::run(cx, Act::SetUpSync, &vault);
    let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
    assert_eq!(main, app.window);
    let copies = cx.update(|cx| connect::shown_for_test(cx));
    assert_eq!(copies, Some((connect::About::Copy, vault.clone())));
    options::run(cx, Act::Unlock, &vault);
    let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
    assert!(app.is_there(cx) && main != app.window && is_in_front(cx, main));
}

/// There is no main window before there is a vault. Whatever asks for it gets
/// the first start, and does so the next time too.
#[gpui::test]
fn without_a_vault_the_first_start_takes_the_place_of_the_main_window(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let settings = open_settings(cx, None);
    for _ in 0..2 {
        to_the_front(cx, settings);
        cx.update(open_the_main_window);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| actions::main_window(cx)), Some(app.window));
        assert!(is_in_front(cx, app.window));
        assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    }
}

/// Somebody unlocks another vault in the main window meanwhile.
pub(super) fn unlock_another(cx: &mut TestAppContext, app: &Start) {
    app.state.update(cx, |state, cx| {
        let other = home().join("Aus dem Finder.kdbx");
        state.request_password(other.clone(), cx);
        state.open_for_test(other, empty_vault());
        cx.notify();
    });
}

pub(super) fn empty_vault() -> VaultDocument {
    let database = ::keepass::Database::new();
    let snapshot = crate::keepass::repository::snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "another".into(), None)
}

/// Up to the page that asks whether the vault behind the link is the right one.
fn up_to_the_shared_vault(cx: &mut TestAppContext, app: &Start) {
    app.keys(cx, "3");
    from_the_link_to_the_facts(cx, app);
}

pub(super) fn from_the_link_to_the_facts(cx: &mut TestAppContext, app: &Start) {
    app.type_text(cx, LINK);
    app.keys(cx, "enter");
    app.keys(cx, "enter");
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }
    assert_eq!(app.page(cx), super::Page::Join(JoinPage::Found));
}

/// The main window is open already, with an entry that nobody has saved. To
/// show another vault would lose it without a word. An entry of the new vault
/// is in nobody's way.
#[gpui::test]
fn the_last_page_waits_for_an_entry_that_is_not_saved(cx: &mut TestAppContext) {
    for of_another in [true, false] {
        let name = format!("Zum Schluss {of_another}");
        let state = with_all_windows(cx);
        let app = first_start(cx, state);
        app.with_a_vault(cx, &name);
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
        if of_another {
            unlock_another(cx, &app);
        }
        let main = open_main(cx);
        unsaved::begin(cx, main);
        to_the_front(cx, app.window);
        app.keys(cx, "enter");
        app.on(cx, Step::Reach);
        app.keys(cx, "enter");
        cx.run_until_parked();
        assert!(is_in_front(cx, main) && unsaved::is_there(cx));
        assert_eq!(app.is_there(cx), of_another);
        assert_eq!(unsaved::is_asked_about(cx), of_another);
        if of_another {
            // With the answer it goes on by itself.
            unsaved::give_up(cx, main);
            assert!(!unsaved::is_there(cx));
        }
        assert_eq!(cx.update(|cx| cx.windows()), [main]);
        let shown = app.state.read_with(cx, |state, _| state.vault_on_screen());
        assert_eq!(shown, (Some(file(&name)), true));
        close_all(cx);
    }
}

/// Somebody goes back from the last page while the main window asks. The answer
/// does not end what they are at, also when they are on the last page again.
#[gpui::test]
fn an_answer_ends_no_page_somebody_went_back_to(cx: &mut TestAppContext) {
    for (name, comes_again) in [("Noch einmal", false), ("Und noch einmal", true)] {
        let state = with_all_windows(cx);
        let app = first_start(cx, state);
        app.with_a_vault(cx, name);
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
        unlock_another(cx, &app);
        let main = open_main(cx);
        unsaved::begin(cx, main);
        to_the_front(cx, app.window);
        app.keys(cx, "enter");
        app.on(cx, Step::Reach);
        app.keys(cx, "enter");
        assert!(unsaved::is_asked_about(cx));
        app.with(cx, |view, _, cx| view.back(cx));
        app.on(cx, Step::Ready);
        if comes_again {
            app.with(cx, |view, _, cx| view.act(cx, FirstStart::ready_done));
        }
        unsaved::give_up(cx, main);
        assert!(!unsaved::is_there(cx) && app.is_there(cx));
        let page = if comes_again {
            Step::Reach
        } else {
            Step::Ready
        };
        app.on(cx, page);
        close_all(cx);
    }
}

/// The same for a file that somebody opens here, however it comes, and for a
/// shared vault. The main window asks about it first, and nothing has changed
/// yet. With the answer it goes on by itself.
#[gpui::test]
fn another_vault_waits_for_an_entry_that_is_not_saved(cx: &mut TestAppContext) {
    type Way = fn(&Start, &Path, &mut TestAppContext);
    let ways: [(&str, Step, Way); 3] = [
        ("chosen", Step::Welcome, |app, file, cx| {
            app.with(cx, |view, _, cx| view.take_file(file.into(), cx));
        }),
        ("the Finder", Step::Open, |_, file, cx| {
            cx.update(|cx| incoming::open(file.into(), cx));
        }),
        ("shared", Step::Join, |app, _, cx| app.keys(cx, "enter")),
    ];
    let vaults = ["Mit Eintrag 1", "Mit Eintrag 2", "Mit Eintrag 3"];
    for (n, (what, step, go)) in ways.into_iter().enumerate() {
        let (microsoft, _keychain) = (microsoft(vaults[n], 200), tokens::fake::empty());
        let file = home().join(format!("Neben dem Eintrag {n}.kdbx"));
        fs::write(&file, b"some vault").unwrap();
        let state = with_all_windows(cx);
        let app = first_start(cx, state);
        match step {
            Step::Open => app.with(cx, |view, _, cx| view.act(cx, FirstStart::existing_file)),
            Step::Join => {
                up_to_the_shared_vault(cx, &app);
            }
            _ => {}
        }
        unlock_another(cx, &app);
        let main = open_main(cx);
        unsaved::begin(cx, main);
        let asks = |cx: &mut TestAppContext| {
            to_the_front(cx, app.window);
            go(&app, &file, cx);
            cx.run_until_parked();
            assert_eq!(app.flow(cx, FirstStart::step), step, "{what}");
            assert!(unsaved::is_there(cx), "{what}");
            assert!(is_in_front(cx, main), "{what}: it asks there");
            assert_eq!(microsoft.asked_for("content"), 0, "{what}");
        };
        asks(cx);
        unsaved::keep(cx, main);
        assert_eq!(app.flow(cx, FirstStart::step), step, "{what}");
        asks(cx);
        unsaved::give_up(cx, main);
        assert_eq!(app.flow(cx, FirstStart::step), Step::Unlock, "{what}");
        assert!(!unsaved::is_there(cx), "{what}");
        close_all(cx);
    }
}

/// The main window asks about an entry, and somebody goes on with the pages for
/// the shared vault instead. The answer does not take them back.
#[gpui::test]
fn an_answer_does_not_follow_whoever_has_gone_on(cx: &mut TestAppContext) {
    let (microsoft, _keychain) = (microsoft("Doch nicht", 200), tokens::fake::empty());
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    up_to_the_shared_vault(cx, &app);
    unlock_another(cx, &app);
    let main = open_main(cx);
    unsaved::begin(cx, main);
    to_the_front(cx, app.window);
    app.keys(cx, "enter");
    assert!(unsaved::is_asked_about(cx));
    app.with(cx, |view, _, cx| view.back(cx));
    let page = app.page(cx);
    assert_ne!(page, super::Page::Join(JoinPage::Found));
    unsaved::give_up(cx, main);
    assert_eq!(app.page(cx), page);
    assert_eq!(microsoft.asked_for("content"), 0);
}

/// A shared vault is on its way, and somebody begins with an entry in the main
/// window. It is asked for when the vault comes, which is not fetched twice.
#[gpui::test]
fn a_vault_that_arrives_waits_for_an_entry_too(cx: &mut TestAppContext) {
    let microsoft = microsoft("Unterwegs", 200);
    let _keychain = tokens::fake::empty();
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    up_to_the_shared_vault(cx, &app);
    unlock_another(cx, &app);
    let main = open_main(cx);
    to_the_front(cx, app.window);
    // Nothing is waited for here, so the vault is still on its way.
    app.window
        .update(cx, |_, window, cx| {
            app.view.update(cx, |view, cx| view.go_on(window, cx));
        })
        .unwrap();
    unsaved::begin(cx, main);
    cx.run_until_parked();
    assert!(is_in_front(cx, main) && unsaved::is_there(cx));
    assert_eq!(app.page(cx), super::Page::Join(JoinPage::Found));

    assert_eq!(microsoft.asked_for("content"), 1);
    unsaved::give_up(cx, main);
    app.on(cx, Step::Unlock);
    assert!(!unsaved::is_there(cx));
    assert_eq!(microsoft.asked_for("content"), 0);
}

/// A file in iCloud Drive is on its way instead. The entry ends that, as
/// everything does that somebody opens over a download, and the page does not
/// wait for ever. Until then the main window shows its vault and no dialog.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_entry_ends_the_wait_for_a_file(cx: &mut TestAppContext) {
    let drive = home().join("Drive neben einem Eintrag");
    fs::create_dir_all(&drive).unwrap();
    crate::sync::icloud::fake_drive::add(&drive);
    let vault = drive.join("Kommt nicht an.kdbx");
    fs::write(&vault, b"some vault").unwrap();
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    unlock_another(cx, &app);
    let main = open_main(cx);
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::existing_file));

    to_the_front(cx, app.window);
    drawn::take();
    app.at_once(cx, |view, _, cx| view.take_file(vault.clone(), cx));
    app.on(cx, Step::Unlock);
    let old = drawn::take();
    assert!(old.is_empty(), "{old:?}");
    app.at_once(cx, |view, window, cx| {
        let is_here = view.service.read(cx).is_here(cx);
        assert!(!is_here && !view.asks_for_password(window, cx), "not yet");
    });
    unsaved::begin(cx, main);
    cx.run_until_parked();
    app.on(cx, Step::Open);
    assert!(unsaved::is_there(cx));

    // The same file once more, first with a question about the entry.
    app.with(cx, |view, _, cx| view.take_file(vault.clone(), cx));
    app.on(cx, Step::Open);
    unsaved::give_up(cx, main);
    app.on(cx, Step::Unlock);
    let waits = app
        .state
        .read_with(cx, |state, _| state.pending_unlock_path());
    assert_eq!(waits, Some(file("Kommt nicht an")));
}

/// Somebody goes on to another vault in the main window. The page is not about
/// that one, and does not wait for its own any more.
#[gpui::test]
fn another_vault_in_the_main_window_ends_the_lock_screen(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::existing_file));
    let vault = home().join("Nicht mehr der.kdbx");
    fs::write(&vault, b"some vault").unwrap();
    for is_open in [false, true] {
        app.with(cx, |view, _, cx| view.take_file(vault.clone(), cx));
        app.type_text(cx, TYPED);
        app.on(cx, Step::Unlock);
        let other = home().join("Lieber der.kdbx");
        if is_open {
            unlock_another(cx, &app);
        } else {
            app.state
                .update(cx, |state, cx| state.request_password(other.clone(), cx));
        }
        cx.run_until_parked();
        app.on(cx, Step::Open);
        assert_eq!(app.secrets(cx)[2], "");
        app.state.read_with(cx, |state, _| {
            let (shown, open) = state.vault_on_screen();
            assert_ne!(shown, Some(vault.clone()));
            assert_eq!(open, is_open);
            assert!(shown.is_some(), "the main window stays with it");
        });
    }
}

/// Another app has the shortcut. The settings have the page for another one,
/// and what is set there can be tried here at once.
#[gpui::test]
fn another_shortcut_is_chosen_in_the_settings(cx: &mut TestAppContext) {
    refuses::reset();
    let state = with_all_windows(cx);
    let usual = cx.update(|cx| {
        let settings = SettingsStore::handle(cx).read(cx).get();
        settings.quick_access_hotkey.clone()
    });
    refuses::refuse(&usual);
    let settings = last_page::from_the_settings();
    cx.update(|cx| window::open_with(state.clone(), Purpose::First, settings, cx));
    cx.run_until_parked();
    let app = the_window(cx, state, Rc::default());
    app.with_a_vault(cx, "Anderes Kürzel");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    app.keys(cx, "enter");
    app.on(cx, Step::Reach);
    let shown = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.service.read(cx).shortcut(cx))
    };
    assert_eq!(shown(cx), Shortcut::NotSetUp);
    app.click(cx, "fp-quiet-verb");
    let window = options::handle(cx);
    assert!(is_in_front(cx, window));
    assert_eq!(options::place(cx), settings::Place::App(Page::Quick));
    options::with(cx, |_, window, cx| {
        shortcuts::listen(Which::QuickAccess, window, cx);
    });
    let combo = Combo::from_setting(&usual.replace('P', "K")).expect("a shortcut");
    keyboard::press(Pressed {
        code: combo.code().expect("a key"),
        held: combo.held(),
        repeats: false,
    });
    cx.simulate_keystrokes(window, "ctrl-alt-cmd-k");
    cx.run_until_parked();
    let Shortcut::Ready { key, worked, .. } = shown(cx) else {
        panic!("another one is set up");
    };
    assert_eq!((key.as_str(), worked), ("K", false));
    keyboard::reset();

    // It is tried with the settings still open, and they are closed then.
    let has_worked = |cx: &mut TestAppContext| match shown(cx) {
        Shortcut::Ready { worked, .. } => worked,
        _ => false,
    };
    assert!(!cx.update(|cx| shortcuts::arrived(Which::QuickAccess, cx)));
    assert!(has_worked(cx));
    assert!(VisualTestContext::from_window(window, cx).simulate_close());
    cx.run_until_parked();
    assert!(has_worked(cx), "the page here still says so");
}

/// What somebody changes in the settings beside this window holds here too.
#[gpui::test]
fn the_last_pages_keep_up_with_the_settings(cx: &mut TestAppContext) {
    refuses::reset();
    with_all_windows(cx);
    let store = Arc::new(InMemoryBiometricStore::available());
    let state = cx.new(|_| AppState::with_biometric(store, BiometricRegistry::new()));
    cx.update(|cx| {
        share_state_for_test(cx, state.clone());
        let settings = last_page::from_the_settings();
        window::open_with(state.clone(), Purpose::First, settings, cx);
    });
    cx.run_until_parked();
    let app = the_window(cx, state, Rc::default());
    let words = app.up_to_the_words(cx, "Umgestellt");
    app.type_text(cx, &words);
    app.type_text(cx, " ");
    cx.run_until_parked();
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    assert!(says(cx, app.window, "Touch ID"), "it is offered later");
    let on = app.state.update(cx, |state, cx| {
        state.turn_on_touch_id(&file("Umgestellt"), &words, cx)
    });
    assert_eq!(on, Ok(()));
    cx.run_until_parked();
    assert!(!says(cx, app.window, "Touch ID"), "it is on");

    app.keys(cx, "enter");
    app.on(cx, Step::Reach);
    let off = tr!("start.reach.no_shortcut");
    let another = tr!("start.reach.other_shortcut");
    let as_well = tr!("start.reach.menu_bar.text");
    let alone = tr!("start.reach.menu_bar.alone");
    let shows = |cx: &mut TestAppContext| {
        [&off, &another, &as_well, &alone].map(|words| says(cx, app.window, words))
    };
    assert_eq!(shows(cx), [false, false, true, false]);
    // What stands on the ground is what the page names first.
    let drawn = |cx: &mut TestAppContext, what: &'static str| app.see(cx).debug_bounds(what);
    let on_the_ground = |cx: &mut TestAppContext| {
        ["fp-big-keys", "fp-big-chest"].map(|what| drawn(cx, what).is_some())
    };
    assert_eq!(on_the_ground(cx), [true, false]);
    let key = drawn(cx, "fp-big-key-0").expect("a key");
    let drawn_again = Rc::new(Cell::new(false));
    let hears = drawn_again.clone();
    let _hears = cx.update(|cx| cx.observe(&app.view, move |_, _| hears.set(true)));
    let change = |cx: &mut TestAppContext, change: fn(&mut AppSettings)| {
        drawn_again.set(false);
        cx.update(|cx| change_in_memory(cx, change));
        cx.run_until_parked();
        assert!(drawn_again.get());
    };
    change(cx, |settings| settings.quick_access_hotkey_enabled = false);
    assert_eq!(shows(cx), [true, true, false, true]);
    assert_eq!(on_the_ground(cx), [false, true]);
    let chest = drawn(cx, "fp-big-chest").expect("the chest");
    let window = drawn(cx, "fp-start-window").expect("the window");
    assert_eq!((chest.top(), chest.size), (key.top(), key.size));
    let beside = chest.center().x - window.center().x;
    assert!(beside.abs() < px(0.5), "in the middle, to the pixel");
    change(cx, |settings| settings.menu_bar_item = false);
    assert_eq!(shows(cx), [true, true, false, false]);
    assert_eq!(on_the_ground(cx), [false, false], "there is no chest");
    let sheet = drawn(cx, "fp-start-sheet").expect("the sheet");
    assert!(sheet.top() < key.top(), "the sheet is there instead");
}

/// Nobody can pull this window larger, so it grows with its text. The main
/// window has the same title and stays where it is.
#[gpui::test]
fn the_window_grows_with_its_text(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    let size = |cx: &mut TestAppContext| {
        app.see(cx).run_until_parked();
        app.window
            .update(cx, |_, window, _| window.bounds().size)
            .expect("the window")
    };
    let usual = size(cx);
    on_display::fake::take_looked_at();
    options::make_the_text(cx, TextSize::Large);
    let large = size(cx);
    let more = TEXT_SIZE_LARGE / TEXT_SIZE_STANDARD;
    assert!(more > 1.);
    assert_eq!(large, usual.map(|length| (length * more).round()));
    assert_eq!(on_display::fake::take_looked_at(), ["FerrisPass"]);
    app.with_a_vault(cx, "Größer");
    open_main(cx);
    options::make_the_text(cx, TextSize::Standard);
    assert_eq!(size(cx), usual);
    assert!(on_display::fake::take_looked_at().is_empty());
}

/// The lock screen of a file, behind the settings.
#[gpui::test]
fn the_keys_are_kept_for_the_first_start_in_front(cx: &mut TestAppContext) {
    let state = with_all_windows(cx);
    let app = first_start(cx, state);
    cx.update(|cx| incoming::open(no_vault("Hinter den Einstellungen"), cx));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    assert!(app.password_has_the_caret(cx) && holds(cx));
    open_settings(cx, None);
    assert!(!holds(cx));
    to_the_front(cx, app.window);
    assert!(holds(cx));
}
