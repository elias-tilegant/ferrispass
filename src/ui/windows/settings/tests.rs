//! The settings window as the app shows it: beside the main window, with
//! vaults that are nowhere on the disk, driven by keys.

mod both_windows;
mod passwords;
mod presses;

use std::sync::Arc;

use ::keepass::Database;
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::steps::Pressed;
use super::*;
use crate::app::actions;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::emergency_sheet::system::{PRINTED, answer_the_dialog};
use crate::app::services::hotkeys::Shortcut;
use crate::app::services::settings::{change_in_memory, keep_in_memory};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::app::{SyncStatus, VaultStatus};
use crate::biometric::BiometricRegistry;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::keepass::VaultDocument;
use crate::platform::secure_input::OsStatus;
use crate::platform::secure_input::fake::{self as secure_input, Fake, FakeApi};
use crate::platform::{activation, finder, login_item};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::heard::{self, Heard};
use crate::ui::ds::tokens::TEXT_SIZE_LARGE;
use crate::ui::vm::settings::new_password::{self, Field};
use crate::ui::vm::settings::quick::OrderChoice;
use crate::ui::vm::settings::touch_id;
use crate::ui::windows::connect;
use crate::ui::windows::main::tests::unsaved;
use crate::ui::windows::panel::tests::run_in_own_home;
use crate::{tp, tr};

const PASSWORD: &str = "SENTINEL-MASTER";

struct Bench {
    state: Entity<AppState>,
    main: AnyWindowHandle,
    keychain: Arc<InMemoryBiometricStore>,
    keys: Fake,
}

/// The app with the main window. Nothing of it reaches the keychain, the
/// clipboard, the file with the settings or macOS.
fn bench(cx: &mut TestAppContext) -> Bench {
    crate::autotype::hotkey::fake::reset();
    crate::autotype::typer::fake::take_typed();
    crate::platform::activation::fake::reset();
    minimized::fake::put(None);
    minimized::fake::take();
    on_display::fake::take_looked_at();
    crate::platform::status_item::fake::reset();
    login_item::fake::reset();
    crate::app::services::system_state::fake::reset();
    crate::app::services::terminal_command::fake::reset(Default::default());
    finder::shown::take();
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    let keys = cx.update(|cx| {
        gpui_component::init(cx);
        keep_in_memory(cx);
        actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard));
        secure_input::install(cx, FakeApi::new())
    });
    let keychain = Arc::new(InMemoryBiometricStore::available());
    let store = keychain.clone();
    let state = cx.new(|_| AppState::with_biometric(store, BiometricRegistry::new()));
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx));
    Bench {
        state,
        main: main.expect("the main window"),
        keychain,
        keys,
    }
}

fn path(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-settings-tests/{name}.kdbx").into()
}

fn vault(name: &str) -> Place {
    Place::Vault(path(name))
}

impl Bench {
    /// Unlocks a vault, in front of those that are unlocked already.
    fn unlock(&self, cx: &mut TestAppContext, name: &str) {
        self.state.update(cx, |state, cx| {
            state.park_for_test();
            let database = Database::new();
            let snapshot = crate::keepass::repository::snapshot_from_database(&database);
            let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
            state.remember_for_test(path(name));
            state.open_for_test(path(name), document);
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn open(&self, cx: &mut TestAppContext, place: impl Into<Option<Place>>) {
        let place = place.into();
        cx.update(|cx| open(place, cx));
        cx.run_until_parked();
    }

    fn is_unlocked(&self, cx: &mut TestAppContext, name: &str) -> bool {
        self.state
            .read_with(cx, |state, _| state.is_unlocked_path(&path(name)))
    }

    /// Whether the main window is the one in front.
    fn main_is_in_front(&self, cx: &mut TestAppContext) -> bool {
        self.main
            .update(cx, |_, window, _| window.is_window_active())
            .expect("the main window")
    }

    fn uses_touch_id(&self, cx: &mut TestAppContext, name: &str) -> bool {
        self.state
            .read_with(cx, |state, _| state.uses_touch_id(&path(name)))
    }
}

pub(crate) fn is_open(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.has_global::<SettingsWindow>())
}

/// The page that is shown.
pub(crate) fn shows(cx: &mut TestAppContext) -> Place {
    with(cx, |view, _, _| view.place.clone())
}

pub(crate) fn handle(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(|cx| cx.global::<SettingsWindow>().handle)
}

/// Runs `f` in the view, as a handler of one of its elements does.
pub(crate) fn with<R>(
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut SettingsView, &mut Window, &mut Context<SettingsView>) -> R,
) -> R {
    let handle = handle(cx);
    let result = handle.update(cx, |_, window, cx| {
        let view = cx.global::<SettingsWindow>().view.upgrade();
        view.expect("the view")
            .update(cx, |view, cx| f(view, window, cx))
    });
    cx.run_until_parked();
    result.expect("the window")
}

fn see(cx: &mut TestAppContext) -> VisualTestContext {
    let handle = handle(cx);
    VisualTestContext::from_window(handle, cx)
}

fn press(cx: &mut TestAppContext, key: &str) {
    heard::press(&mut see(cx), key);
    cx.run_until_parked();
}

fn write(cx: &mut TestAppContext, text: &str) {
    see(cx).simulate_input(text);
    cx.run_until_parked();
}

pub(crate) fn place(cx: &mut TestAppContext) -> Place {
    with(cx, |view, _, _| view.place.clone())
}

fn step(cx: &mut TestAppContext) -> Option<Step> {
    with(cx, |view, _, _| view.step.clone())
}

/// Puts the keyboard on what unfolds something and presses it.
fn press_on(cx: &mut TestAppContext, stop: &Stop) {
    // A key first, so that the focus comes from the keyboard.
    press(cx, "tab");
    with(cx, |view, window, cx| {
        assert!(view.is_there(stop, cx), "{stop:?} is on the page");
        let focus = view.stop(stop.clone(), cx);
        window.focus(&focus, cx);
    });
    press(cx, "space");
}

fn has_focus(cx: &mut TestAppContext, stop: &Stop) -> bool {
    with(cx, |view, window, cx| {
        view.stop(stop.clone(), cx).is_focused(window)
    })
}

/// What is in the password fields.
pub(crate) fn typed(cx: &mut TestAppContext) -> String {
    with(cx, |view, _, cx| {
        [Field::Current, Field::New, Field::Again]
            .map(|field| view.fields.typed(field, cx).to_string())
            .concat()
    })
}

/// Everything VoiceOver gets of the next frame.
fn said(cx: &mut TestAppContext) -> Vec<Heard> {
    heard::again(&mut see(cx))
}

fn says(cx: &mut TestAppContext, words: &str) -> bool {
    let said = said(cx);
    let mut texts = said.iter().flat_map(Heard::texts);
    texts.any(|text| text.contains(words))
}

// For the tests of the windows beside this one.

pub(crate) fn begin_to_change_the_password(cx: &mut TestAppContext, current: &str) {
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    write(cx, current);
}

pub(crate) fn make_the_text(cx: &mut TestAppContext, text_size: TextSize) {
    cx.update(|cx| {
        change_in_memory(cx, |settings| settings.text_size = text_size);
        general::redraw(cx);
    });
}

/// Whether anything is typed or unfolded here, or was read out of a vault.
pub(crate) fn holds_something(cx: &mut TestAppContext) -> bool {
    let has_read = with(cx, |view, _, _| {
        let facts = view.vault.as_ref();
        facts.is_some_and(|facts| facts.open.is_some())
    });
    has_read || !typed(cx).is_empty() || step(cx).is_some()
}

pub(crate) fn run(cx: &mut TestAppContext, act: vault_vm::Act, vault: &Path) {
    with(cx, |view, window, cx| view.run(act, vault, window, cx));
}

fn touch_id_of(name: &str) -> Stop {
    Stop::TouchId(path(name))
}

/// Two rings say to the eye that others get to a vault. VoiceOver hears it at its
/// switch, on the row that asks for its password, and on its own page.
#[gpui::test]
fn a_shared_vault_says_so_on_every_page(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_shared_vault_says_so_on_every_page") {
        return;
    }
    let app = bench(cx);
    crate::app::AppState::share_for_test(&path("Choir"));
    for name in ["Home", "Choir"] {
        app.unlock(cx, name);
    }
    let shared = tr!("main.place.vault_shared");
    app.open(cx, Place::App(Page::Locking));
    let switch = |vault: &str| tr!("vault_settings.touch_id.switch", vault = vault);
    let names: Vec<_> = said(cx).into_iter().map(|node| node.name).collect();
    assert!(names.iter().any(|name| *name == switch("Home")));
    let choir = switch(&format!("Choir, {shared}"));
    assert!(names.iter().any(|name| *name == choir), "{names:?}");
    press_on(cx, &touch_id_of("Choir"));
    let choir = format!("Choir, {shared}");
    let asks = said(cx)
        .into_iter()
        .any(|node| node.value.starts_with(&choir));
    assert!(asks, "the row of the step");
    for (name, says) in [("Choir", true), ("Home", false)] {
        app.open(cx, vault(name));
        let entries = tp!("vault_settings.entries", 0);
        let expected = match says {
            true => format!("{entries}, {shared}"),
            false => entries.to_string(),
        };
        let found = said(cx).into_iter().any(|node| node.value == expected);
        assert!(found, "{name}: {expected}");
    }
}

// ----------------------------------------------------------- the window --

/// Rule 1: asked for again, it comes to the front, on the page that was asked
/// for or on the one it had.
#[gpui::test]
fn there_is_one_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, None);
    assert_eq!(cx.windows().len(), 2);
    assert_eq!(place(cx), Place::App(Page::General));
    let first = handle(cx);
    app.open(cx, vault("Work"));
    assert_eq!(place(cx), vault("Work"));
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.run_until_parked();
    assert!(app.main_is_in_front(cx));
    app.open(cx, None);
    assert!(!app.main_is_in_front(cx));
    assert_eq!(place(cx), vault("Work"), "nobody asked for another page");
    assert_eq!((cx.windows().len(), handle(cx)), (2, first));
}

/// The titles of what a print dialog came up for since the last look. Each
/// has to be on this window.
fn printed(cx: &mut TestAppContext) -> Vec<String> {
    let here = handle(cx);
    let printed = PRINTED.take().into_iter();
    printed
        .map(|(title, on)| {
            assert_eq!(on, here);
            title
        })
        .collect()
}

/// Rule 2: ⌘W and the red button close it, and it alone. The next ⌘W is about
/// the main window again, and that one locks.
#[gpui::test]
fn closing_it_locks_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, None);
    let own = handle(cx);
    cx.simulate_keystrokes(own, "cmd-w");
    cx.run_until_parked();
    assert!(!is_open(cx));
    assert_eq!(cx.windows(), [app.main]);
    assert!(app.is_unlocked(cx, "Work"));

    app.open(cx, None);
    let own = handle(cx);
    assert!(see(cx).simulate_close(), "nothing holds it");
    assert!(!is_open(cx));
    // What macOS does then.
    own.update(cx, |_, window, _| window.remove_window())
        .expect("the window");
    assert!(app.is_unlocked(cx, "Work"));

    app.open(cx, None);
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.run_until_parked();
    assert!(!cx.update(close_in_front), "the main window is in front");
    assert!(is_open(cx));
}

/// ⌘L locks as it does in the main window, and the window stays.
#[gpui::test]
fn it_locks_like_the_main_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    assert!(says(cx, "0 entries"));
    press(cx, "cmd-l");
    assert!(!app.is_unlocked(cx, "Work"));
    assert_eq!(place(cx), vault("Work"));
    assert!(says(cx, "Locked") && !says(cx, "0 entries"));
}

/// The size follows the text, so a page breaks its lines in the same places.
#[gpui::test]
fn it_is_as_large_as_its_text(cx: &mut TestAppContext) {
    let app = bench(cx);
    on_display::fake::take_looked_at();
    app.open(cx, None);
    let bounds = |cx: &mut TestAppContext| see(cx).update(|window, _| window.bounds().size);
    assert_eq!(bounds(cx), size(px(800.), px(660.)));
    assert!(on_display::fake::take_looked_at().is_empty());
    make_the_text(cx, TextSize::Large);
    said(cx);
    cx.run_until_parked();
    assert_eq!(bounds(cx), size_for(TEXT_SIZE_LARGE, None));
    assert_eq!(bounds(cx), size(px(924.), px(762.)));
    assert_eq!(on_display::fake::take_looked_at(), [title().to_string()]);
}

/// Nobody can make it smaller, so on a small display it takes what is there.
#[test]
fn it_is_no_larger_than_the_display() {
    let small = size(px(1024.), px(603.));
    let whole = size_for(TEXT_SIZE_LARGE, None);
    assert_eq!(
        size_for(TEXT_SIZE_LARGE, Some(small)),
        size(whole.width, small.height)
    );
    let large = size(px(1920.), px(1055.));
    assert_eq!(size_for(TEXT_SIZE_LARGE, Some(large)), whole);
}

// ------------------------------------------------------------ the pages --

/// The sidebar has the keyboard first. The arrows go from page to page, and
/// ⌘1 to ⌘9 to the one with the number, wherever the keyboard is.
#[gpui::test]
fn the_keys_go_through_the_pages(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.unlock(cx, "Home");
    app.open(cx, None);
    let places = with(cx, |view, _, cx| view.places(cx));
    assert_eq!(places.len(), 5);
    assert_eq!(places[..3], Page::ALL.map(Place::App));
    for place_below in &places[1..] {
        press(cx, "down");
        assert_eq!(place(cx), *place_below);
    }
    press(cx, "home");
    assert_eq!(place(cx), places[0]);
    for (at, numbered) in places.iter().enumerate().rev() {
        press(cx, "tab");
        press(cx, &format!("cmd-{}", at + 1));
        assert_eq!(place(cx), *numbered);
    }
    press(cx, "cmd-9");
    assert_eq!(place(cx), places[0], "there is no ninth");
}

/// The vaults stand where they do in the main window, by name, in the sidebar
/// and under Touch ID, also when another one was used last or is unlocked. So
/// ⌘4 stays the same page.
#[gpui::test]
fn the_vaults_stand_by_name(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state.update(cx, |state, _| {
        for name in ["Work", "archive"] {
            state.remember_for_test(path(name));
        }
    });
    app.unlock(cx, "Home");
    app.open(cx, None);
    let by_name = ["archive", "Home", "Work"];
    let places = with(cx, |view, _, cx| view.places(cx));
    assert_eq!(places[3..], by_name.map(vault));
    let said = said(cx);
    let rows = said.iter().filter(|node| node.role == gpui::Role::TreeItem);
    let rows: Vec<&str> = rows.map(|node| &*node.name).skip(3).collect();
    assert_eq!(rows, ["archive, locked", "Home", "Work, locked"]);
    let switches = cx.update(|cx| touch_id::Facts::read(&app.state, cx).vaults);
    let switches: Vec<&str> = switches.iter().map(|vault| &*vault.name).collect();
    assert_eq!(switches, by_name);
}

/// Every page says what it is, and nothing on it that takes a press is
/// without a name.
#[gpui::test]
fn every_page_speaks(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.state.update(cx, |state, cx| {
        state.sync_for_test(&path("Work"), SyncStatus::Idle, cx);
    });
    app.open(cx, None);
    for to in with(cx, |view, _, cx| view.places(cx)) {
        app.open(cx, to.clone());
        let said = said(cx);
        let title = match &to {
            Place::App(page) => page.title(),
            Place::Vault(_) => "Work".into(),
        };
        let heading = said.iter().find(|node| node.role == gpui::Role::Heading);
        assert_eq!(heading.expect("a title").name, title);
        for node in &said {
            let what = format!("{to:?}: {node:?}");
            assert!(!node.pressable || !node.name.is_empty(), "{what}");
            let same = said.iter().filter(|other| other.key == node.key);
            assert!(node.key.is_none() || same.count() == 1, "twice, {what}");
        }
    }
}

/// The page of a vault goes with the vault, whoever took it away.
#[gpui::test]
fn a_vault_that_goes_takes_its_page_along(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.unlock(cx, "Home");
    app.open(cx, vault("Work"));
    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Work"), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert_eq!(place(cx), Place::App(Page::General));
}

/// A change that did not reach the disk is said on every page, until one did.
#[gpui::test]
fn it_says_when_a_change_was_not_saved(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.open(cx, None);
    let words = "Your last change could not be saved.";
    assert!(!says(cx, words));
    let settings = cx.update(SettingsStore::handle);
    settings.update(cx, |_, cx| {
        cx.emit(SettingsEvent::NotSaved {
            error: "SENTINEL-DETAIL".into(),
        });
    });
    cx.run_until_parked();
    assert!(says(cx, words));
    assert!(!says(cx, "SENTINEL"), "nor what macOS says about it");
    press(cx, "cmd-3");
    assert!(says(cx, words));
}

// ------------------------------------------------------ what unfolds --

/// Rule 3, with the question that ends something. The keyboard begins on the way
/// back, so a second Return ends nothing.
#[gpui::test]
fn a_question_folds_and_gives_the_focus_back(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    let remove = Stop::Act(vault_vm::Act::Remove);
    press_on(cx, &remove);
    assert_eq!(step(cx), Some(Step::Remove(path("Work"))));
    for way_back in ["enter", "escape"] {
        press(cx, way_back);
        assert_eq!(step(cx), None, "{way_back}");
        assert!(has_focus(cx, &remove), "{way_back}");
        let is_there = |state: &AppState, _: &App| state.recents().len() == 1;
        assert!(app.state.read_with(cx, is_there), "{way_back}");
        press_on(cx, &remove);
    }
    press(cx, "escape");
    press(cx, "escape");
    assert!(is_open(cx), "Escape never closes the window");

    press_on(cx, &remove);
    press(cx, "shift-tab");
    press(cx, "enter");
    assert_eq!(place(cx), Place::App(Page::General));
    let left = app.state.read_with(cx, |state, _| state.recents().len());
    assert_eq!(left, 0);
}

/// One thing at a time, and another page folds it.
#[gpui::test]
fn one_thing_is_unfolded_at_a_time(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.unlock(cx, "Home");
    app.open(cx, Place::App(Page::Locking));
    press_on(cx, &touch_id_of("Work"));
    write(cx, "secret");
    press_on(cx, &touch_id_of("Home"));
    assert_eq!(step(cx), Some(Step::TouchId(path("Home"))));
    assert_eq!(typed(cx), "", "what was typed for the other one is gone");
    press(cx, "cmd-1");
    press(cx, "cmd-2");
    assert_eq!(step(cx), None);
}

/// A question about something that is no longer so goes, and the keyboard is
/// not left on nothing.
#[gpui::test]
fn a_question_goes_with_its_reason(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.state.update(cx, |state, cx| {
        state.sync_for_test(&path("Work"), SyncStatus::Idle, cx);
    });
    app.open(cx, vault("Work"));
    press_on(cx, &Stop::Act(vault_vm::Act::Disconnect));
    assert_eq!(step(cx), Some(Step::Disconnect(path("Work"))));
    cx.update(|cx| {
        crate::app::services::lock::lock_all(crate::app::services::lock::LockReason::Menu, cx);
    });
    cx.run_until_parked();
    assert_eq!(step(cx), None);
    assert!(with(cx, |view, window, _| view
        .places_focus
        .is_focused(window)));
}

/// The vault is locked or taken off the list from elsewhere while something is
/// unfolded on its page. Nobody has to click before the keys work again.
#[gpui::test]
fn the_keys_outlive_what_was_unfolded(cx: &mut TestAppContext) {
    use vault_vm::Act;
    let _keychain = crate::sync::tokens::fake::empty();
    let app = bench(cx);
    type Way = fn(&mut AppState, &mut Context<AppState>);
    let ways: [(&str, Way); 2] = [
        ("locked", |state, cx| {
            let _ = state.lock_vault(cx);
        }),
        ("removed", |state, cx| {
            let _ = state.remove_vault(&path("Work"), cx);
        }),
    ];
    for (way, go) in ways {
        for act in [Act::Disconnect, Act::Remove, Act::ChangePassword] {
            app.unlock(cx, "Work");
            app.state.update(cx, |state, cx| {
                state.sync_for_test(&path("Work"), SyncStatus::Idle, cx);
            });
            app.open(cx, vault("Work"));
            press_on(cx, &Stop::Act(act));
            assert!(step(cx).is_some(), "{way}, {act:?}");
            app.state.update(cx, |state, cx| {
                go(state, cx);
                cx.notify();
            });
            cx.run_until_parked();
            let about = format!("{way}, {act:?}: {:?}", step(cx));
            assert!(!app.is_unlocked(cx, "Work"), "{about}");
            let is_gone = !app.state.read_with(cx, |state, _| {
                (state.recents().iter()).any(|recent| recent.path == path("Work"))
            });
            assert_eq!(is_gone, way == "removed", "{about}");
            // A vault can be removed while it is locked, so that question stays.
            if step(cx).is_some() {
                assert_eq!((way, act), ("locked", Act::Remove));
                press(cx, "enter");
                assert_eq!(step(cx), None, "{about}");
                press(cx, "cmd-1");
            } else {
                let (from, key, to) = match is_gone {
                    true => (Place::App(Page::General), "down", Page::Locking),
                    false => (vault("Work"), "up", Page::Quick),
                };
                assert_eq!(place(cx), from, "{about}");
                press(cx, key);
                assert_eq!(place(cx), Place::App(to), "{about}");
            }
        }
    }
}

// ---------------------------------------------------------- Touch ID --

/// A wrong password says so and is selected, so the next key begins anew. The
/// right one goes to the keychain, and the switch has the keyboard again.
#[gpui::test]
fn touch_id_asks_for_the_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, Place::App(Page::Locking));
    let switch = touch_id_of("Work");
    press_on(cx, &switch);
    write(cx, "wrong");
    press(cx, "enter");
    assert!(says(cx, "doesn’t match"), "it says what is wrong");
    assert!(!app.uses_touch_id(cx, "Work"));
    write(cx, PASSWORD);
    assert_eq!(typed(cx), PASSWORD, "in the place of the wrong one");
    press(cx, "enter");
    assert_eq!(step(cx), None);
    assert!(app.uses_touch_id(cx, "Work"));
    assert!(has_focus(cx, &switch));
    assert_eq!(app.keychain.entry_count(), 1);

    press(cx, "space");
    assert!(!app.uses_touch_id(cx, "Work"), "off without a question");
    assert_eq!(app.keychain.entry_count(), 0);
}

/// What is wrong stands at its field, and nothing happens until all of it is
/// right. Return goes through the fields and sends the last one.
#[gpui::test]
fn a_new_master_password_is_checked_in_its_row(cx: &mut TestAppContext) {
    const GOOD: &str = "harbour quilt seven lantern";
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    let change = Stop::Act(vault_vm::Act::ChangePassword);
    press_on(cx, &change);
    assert_eq!(step(cx), Some(Step::NewPassword(path("Work"))));
    for typed in ["not this one", GOOD, GOOD] {
        let nothing_wrong = with(cx, |view, _, _| view.wrong.is_none());
        assert!(nothing_wrong, "sent before all of it was there");
        write(cx, typed);
        press(cx, "enter");
    }
    let wrong = |cx: &mut TestAppContext| {
        with(cx, |view, _, _| {
            let wrong = view.wrong.as_ref().expect("something is wrong");
            (wrong.field, wrong.words.to_string())
        })
    };
    assert_eq!(wrong(cx).0, Some(Field::Current));
    // What was typed there is selected.
    write(cx, PASSWORD);
    let send = |cx: &mut TestAppContext, new: &str, again: &str| {
        with(cx, |view, window, cx| {
            for (field, text) in [(Field::New, new), (Field::Again, again)] {
                let input = view.fields.password(field).clone();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
            view.send(Pressed::Button, window, cx);
        });
    };
    send(cx, GOOD, "harbour quilt seven lamps");
    assert_eq!(wrong(cx).0, Some(Field::Again));
    send(cx, PASSWORD, PASSWORD);
    assert_eq!(wrong(cx).0, Some(Field::New));
    // The second one is easy to guess only for whoever knows the person.
    for easy in ["password1", "Zwiebelkuchen Anna 4711"] {
        send(cx, easy, easy);
        let (field, words) = wrong(cx);
        assert_eq!(field, Some(Field::New), "{easy}");
        assert!(
            words.ends_with("words that do not belong together."),
            "{words}"
        );
        assert!(says(cx, &words));
    }
    let change_of = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.password_change(&path("Work")))
    };
    assert_eq!(change_of(cx), None, "nothing has happened so far");
    send(cx, GOOD, GOOD);
    assert_eq!((step(cx), typed(cx)), (None, String::new()));
    assert!(has_focus(cx, &change));
    // The file of this vault is nowhere, so this says that it stays as it was.
    let outcome = change_of(cx).expect("it was tried");
    let said_so = new_password::outcome(outcome, &Default::default());
    assert!(says(cx, &said_so.text), "{said_so:?}");
}

/// A main button that cannot do anything yet is not copper, and a press on it
/// says at the field what is missing. That is so for both steps with a password.
#[gpui::test]
fn a_button_waits_for_its_fields(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    let steps = [
        (
            vault("Work"),
            Stop::Act(vault_vm::Act::ChangePassword),
            vec![
                (Field::Current, "Enter the current password."),
                (Field::New, "Enter a new password."),
                (Field::Again, "Enter the new password again here."),
            ],
        ),
        (
            Place::App(Page::Locking),
            touch_id_of("Work"),
            vec![(Field::Current, "Enter the master password.")],
        ),
    ];
    for (page, stop, fields) in steps {
        app.open(cx, page);
        press_on(cx, &stop);
        for (at, (field, words)) in fields.iter().enumerate() {
            assert!(!is_ready(cx), "{field:?}");
            // Return in the empty field, and a press on the button.
            for on_the_button in [false, true] {
                if on_the_button {
                    with(cx, |view, window, cx| {
                        window.focus(&view.focus, cx);
                        view.send(Pressed::Button, window, cx);
                    });
                } else {
                    press(cx, "enter");
                }
                assert!(says(cx, words), "{field:?}, {on_the_button}");
                let wrong = with(cx, |view, _, _| view.wrong.take());
                assert_eq!(wrong.and_then(|wrong| wrong.field), Some(*field));
            }
            // The field has the keyboard again.
            write(cx, "something");
            if at + 1 < fields.len() {
                press(cx, "enter");
                assert!(with(cx, |view, _, _| view.wrong.is_none()), "it goes on");
            }
        }
        assert!(is_ready(cx), "all of them have something");
        press(cx, "escape");
    }
}

/// VoiceOver presses the button and leaves the keyboard in the field, where
/// Return goes on without a word. The button says what is missing all the same.
#[gpui::test]
fn the_button_answers_wherever_the_keyboard_is(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    write(cx, "something");
    for (empty, words) in [
        (Field::New, "Enter a new password."),
        (Field::Again, "Enter the new password again here."),
    ] {
        assert!(!types_in(cx, empty), "{empty:?}");
        assert!(with(cx, |view, window, cx| view.types_a_password(window, cx)));
        with(cx, |view, window, cx| {
            view.send(Pressed::Button, window, cx)
        });
        assert!(says(cx, words), "{empty:?}");
        assert!(types_in(cx, empty), "{empty:?}");
        write(cx, "something");
    }
}

/// Return in a field with something in it goes on to the next empty one, and
/// from the last to one before it.
#[gpui::test]
fn return_goes_on_from_a_filled_field(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    begin_in(cx, Field::New);
    write(cx, "something");
    for next in [Field::Again, Field::Current] {
        press(cx, "enter");
        assert!(types_in(cx, next), "{next:?}");
        assert!(with(cx, |view, _, _| view.wrong.is_none()), "{next:?}");
        write(cx, "something");
    }
}

/// In an empty field it says what is missing, also when that is something above
/// it.
#[gpui::test]
fn return_in_an_empty_field_says_what_is_missing(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    for empty in [Field::New, Field::Again] {
        begin_in(cx, empty);
        press(cx, "enter");
        assert!(says(cx, "Enter the current password."), "{empty:?}");
        assert!(types_in(cx, Field::Current), "{empty:?}");
        press(cx, "escape");
    }
}

/// Unfolds the form for a new password and puts the keyboard into `field`.
fn begin_in(cx: &mut TestAppContext, field: Field) {
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    with(cx, |view, window, cx| {
        let input = view.fields.password(field).clone();
        input.update(cx, |input, cx| input.focus(window, cx));
    });
}

fn types_in(cx: &mut TestAppContext, field: Field) -> bool {
    with(cx, |view, window, cx| {
        view.fields.has_focus(field, window, cx)
    })
}

/// Whether the one main button of the page is copper.
fn is_ready(cx: &mut TestAppContext) -> bool {
    let mut cx = see(cx);
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let copper = cx.ds().colors.button_primary_bg.hsla;
        let quads = window.painted_quads();
        let mut surfaces = quads.iter().filter_map(|quad| quad.background.as_solid());
        surfaces.any(|surface| surface == copper)
    })
}

/// The emergency sheet is where the first start says it is, for this vault and
/// for a locked one as well. The new master password is not on the sheet
/// somebody may have, and that is said over it.
#[gpui::test]
fn a_new_password_wants_a_new_sheet(cx: &mut TestAppContext) {
    const NEW: &str = "harbour quilt seven lantern";
    let print = Stop::Act(vault_vm::Act::PrintSheet);
    let app = bench(cx);
    let folder = tempfile::tempdir().expect("a folder for the vault");
    let file = folder.path().join("Work.kdbx");
    let database = Database::with_config(::keepass::config::DatabaseConfig {
        kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let mut bytes = Vec::new();
    let key = ::keepass::DatabaseKey::new().with_password(PASSWORD);
    database.save(&mut bytes, key).expect("the vault's bytes");
    std::fs::write(&file, bytes).expect("the vault file");
    let document = crate::keepass::KeePassRepository::open_with_password(&file, PASSWORD);
    app.state.update(cx, |state, cx| {
        state.begin_open(file.clone(), cx);
        assert!(state.finish_open_attempt(file.clone(), Ok(document.expect("it opens")), cx));
    });
    app.open(cx, Place::Vault(file));
    let is_there = |cx: &mut TestAppContext| with(cx, |view, _, cx| view.is_there(&print, cx));
    let old = tr!("vault_settings.new_password.old_sheet");
    assert!(is_there(cx) && !says(cx, &old), "nothing has changed yet");
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    with(cx, |view, window, cx| {
        for (field, text) in [
            (Field::Current, PASSWORD),
            (Field::New, NEW),
            (Field::Again, NEW),
        ] {
            let input = view.fields.password(field).clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
        view.send(Pressed::Button, window, cx);
    });
    assert!(says(cx, &old));
    assert!(PRINTED.take().is_empty(), "nobody has asked for one");
    press_on(cx, &print);
    assert_eq!(printed(cx), ["Emergency sheet Work"]);
    answer_the_dialog(true);
    cx.run_until_parked();
    // It has been said once the page is left. The sheet stays, also when the
    // vault is locked.
    let page = place(cx);
    app.open(cx, Place::App(Page::Locking));
    app.open(cx, page);
    assert!(is_there(cx) && !says(cx, &old));
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    press_on(cx, &print);
    assert_eq!(printed(cx), ["Emergency sheet Work"]);
}

/// The dialog comes up a moment later. By then the page can be another one, the
/// window behind another one or in the Dock, or everything locked.
#[gpui::test]
fn a_print_dialog_comes_up_only_where_it_is_wanted(cx: &mut TestAppContext) {
    type Between = fn(&mut SettingsView, &mut Window, &mut Context<SettingsView>);
    let app = bench(cx);
    app.unlock(cx, "Work");
    let print_and = |between: Between, cx: &mut TestAppContext| {
        app.unlock(cx, "Work");
        app.open(cx, vault("Work"));
        with(cx, |view, window, cx| {
            view.run(vault_vm::Act::PrintSheet, &path("Work"), window, cx);
            between(view, window, cx);
        });
        let printed = printed(cx).len();
        assert_eq!(with(cx, |view, _, _| view.prints), printed == 1);
        printed
    };
    let ways: [(&str, Between); 2] = [
        ("another page", |view, window, cx| {
            view.go_to(Place::App(Page::General), window, cx);
        }),
        ("a lock", |_, _, cx| {
            cx.defer(|cx| lock::lock_all(lock::LockReason::Idle, cx));
        }),
    ];
    for (what, between) in ways {
        assert_eq!(print_and(between, cx), 0, "{what}");
    }
    let front = |_, window: &mut Window, _: &mut App| window.activate_window();
    app.main.update(cx, front).expect("the main window");
    cx.run_until_parked();
    with(cx, |view, window, cx| {
        view.run(vault_vm::Act::PrintSheet, &path("Work"), window, cx);
    });
    assert_eq!(printed(cx).len(), 0, "another window");
    // Pressed twice, there is one.
    let twice: Between = |view, window, cx| {
        view.run(vault_vm::Act::PrintSheet, &path("Work"), window, cx);
    };
    assert_eq!(print_and(twice, cx), 1);
    answer_the_dialog(false);
    cx.run_until_parked();
    assert_eq!(print_and(|_, _, _| {}, cx), 1);
    answer_the_dialog(false);
}

/// Rule 4: whichever way the field goes, nothing that was typed stays, and
/// the keys are kept from other programs for as long as it has them.
#[gpui::test]
fn no_password_outlives_its_field(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type Way = fn(&Bench, &mut TestAppContext);
    let ways: [(&str, Way); 4] = [
        ("Escape", |_, cx| press(cx, "escape")),
        ("another page", |_, cx| press(cx, "cmd-1")),
        ("the end of the vault", |app, cx| {
            app.state.update(cx, |state, cx| {
                let _ = state.lock_vault(cx);
            });
            cx.run_until_parked();
        }),
        ("closing", |_, cx| {
            with(cx, |view, window, cx| view.leave(window, cx));
        }),
    ];
    for (what, go) in ways {
        app.unlock(cx, "Work");
        app.open(cx, Place::App(Page::Locking));
        assert!(!app.keys.held(), "{what}");
        press_on(cx, &touch_id_of("Work"));
        write(cx, PASSWORD);
        assert_eq!(typed(cx), PASSWORD);
        assert!(app.keys.held(), "{what}");
        go(&app, cx);
        assert_eq!(typed(cx), "", "{what}");
        assert!(!app.keys.held(), "{what}");
        press(cx, "cmd-1");
    }
}

/// Closing is a way out of a step like any other.
#[gpui::test]
fn closing_it_forgets_what_was_typed(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    for red_button in [false, true] {
        app.open(cx, Place::App(Page::Locking));
        press_on(cx, &touch_id_of("Work"));
        write(cx, PASSWORD);
        let field = with(cx, |view, _, _| {
            view.fields.password(Field::Current).clone()
        });
        let own = handle(cx);
        if red_button {
            assert!(see(cx).simulate_close());
        } else {
            cx.simulate_keystrokes(own, "cmd-w");
        }
        cx.run_until_parked();
        assert!(!is_open(cx));
        let left = field.read_with(cx, |field, _| field.value().to_string());
        assert_eq!(left, "", "red button: {red_button}");
        assert!(!app.keys.held());
    }
}

/// macOS keeps the keys only for the window in front, and a refusal is said.
#[gpui::test]
fn the_keys_are_kept_from_other_programs(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, Place::App(Page::Locking));
    press_on(cx, &touch_id_of("Work"));
    assert!(app.keys.held());
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.run_until_parked();
    assert!(!app.keys.held(), "another window is in front");
    let refused = tr!("lock.secure_input_refused");
    assert!(!says(cx, &refused));
    app.keys.api.refuse_enables(OsStatus(-1));
    app.open(cx, None);
    assert!(says(cx, &refused));
}

// ------------------------------------------------------------ the pages --

/// An option applies at once, in both windows.
#[gpui::test]
fn the_look_changes_at_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.open(cx, None);
    let is_dark = |cx: &mut TestAppContext| cx.update(|cx| cx.ds().mode.is_dark());
    for (theme, dark) in [(ThemeChoice::Dark, true), (ThemeChoice::Light, false)] {
        with(cx, |_, _, cx| {
            vm::general::choose_theme(theme, cx);
            general::redraw(cx);
        });
        assert_eq!(is_dark(cx), dark);
    }
}

/// A field that listens for a shortcut stops with its page and with the
/// window. A shortcut is not taken by something nobody sees.
#[gpui::test]
fn a_shortcut_field_listens_on_its_page_only(cx: &mut TestAppContext) {
    let app = bench(cx);
    let listens = |cx: &mut TestAppContext| cx.update(|cx| shortcuts::is_listening(cx));
    let listen = |cx: &mut TestAppContext| {
        with(cx, |_, window, cx| {
            shortcuts::listen(Shortcut::QuickAccess, window, cx);
        });
    };
    app.open(cx, Place::App(Page::Quick));
    listen(cx);
    assert!(listens(cx));
    press(cx, "escape");
    assert!(!listens(cx) && is_open(cx));
    listen(cx);
    app.open(cx, Place::App(Page::General));
    assert!(!listens(cx));
    app.open(cx, Place::App(Page::Quick));
    listen(cx);
    see(cx).simulate_close();
    assert!(!listens(cx));
}

/// The orders unfold under their row. An own one is written with Return and
/// by leaving the field, and one that makes no sense is refused there.
#[gpui::test]
fn an_order_of_ones_own_is_written_in_its_row(cx: &mut TestAppContext) {
    let app = bench(cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_type_enabled = true));
    app.open(cx, Place::App(Page::Quick));
    let order = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let settings = SettingsStore::handle(cx).read(cx).get();
            settings.auto_type_sequence.clone()
        })
    };
    let before = order(cx);
    press_on(cx, &Stop::Order);
    assert_eq!(step(cx), Some(Step::Order { own: false }));
    with(cx, |view, window, cx| {
        view.choose_order(OrderChoice::Own, window, cx);
    });
    assert_eq!(step(cx), Some(Step::Order { own: true }));
    assert_eq!(order(cx), before, "nothing yet");
    with(cx, |view, window, cx| {
        view.fields.order.update(cx, |input, cx| {
            input.set_value("{NOPE}", window, cx);
        });
    });
    press(cx, "enter");
    assert_eq!(order(cx), before);
    assert!(with(cx, |view, _, _| view.wrong.is_some()));
    with(cx, |view, window, cx| {
        view.fields.order.update(cx, |input, cx| {
            input.set_value("{PASSWORD}{ENTER}", window, cx);
        });
    });
    press(cx, "enter");
    assert_eq!(order(cx), "{PASSWORD}{ENTER}");
    press(cx, "escape");
    assert_eq!(step(cx), None);
    assert!(has_focus(cx, &Stop::Order));
}

// -------------------------------------------------- the page of a vault --

/// Every button that is on the page does what it says.
#[gpui::test]
fn the_buttons_of_a_vault_do_something(cx: &mut TestAppContext) {
    use vault_vm::Act;
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.unlock(cx, "Home");
    app.open(cx, vault("Work"));
    with(cx, |view, window, cx| {
        view.run(Act::ShowFile, &path("Work"), window, cx)
    });
    assert_eq!(finder::shown::take(), [path("Work")]);

    // The way to a sync has a window of its own, and the vault stays where it is.
    with(cx, |view, window, cx| {
        view.run(Act::SetUpSync, &path("Work"), window, cx)
    });
    let shown = cx.update(|cx| connect::shown_for_test(cx));
    assert_eq!(shown, Some((connect::About::Copy, path("Work"))));
    app.state.read_with(cx, |state, _| {
        assert!(
            matches!(state.vault_status(), VaultStatus::Open { path: own, .. }
            if *own == path("Home"))
        );
        assert_eq!(*state.overlay(), crate::app::Overlay::None);
    });
}

/// "Unlock …" shows the lock screen of the main window for this vault.
#[gpui::test]
fn a_locked_vault_is_unlocked_in_the_main_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    press(cx, "cmd-l");
    press_on(cx, &Stop::Act(vault_vm::Act::Unlock));
    assert!(app.main_is_in_front(cx));
    let asks = app
        .state
        .read_with(cx, |state, _| match state.vault_status() {
            VaultStatus::AwaitingPassword { path, .. } => Some(path.clone()),
            _ => None,
        });
    assert_eq!(asks, Some(path("Work")));
}

/// The window can be asked for with the vault open and be there after a lock.
/// Then its page says no more than that of any locked vault.
#[gpui::test]
fn a_lock_on_the_way_leaves_the_page_of_a_locked_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    let lock = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let reason = crate::app::services::lock::LockReason::Idle;
            crate::app::services::lock::lock_all(reason, cx);
        });
    };
    let close = |cx: &mut TestAppContext| {
        assert!(cx.update(close_in_front));
        cx.run_until_parked();
    };
    // More turns than it takes until the window is there.
    for (turns, name) in ["A", "B", "C", "D", "E", "F"].into_iter().enumerate() {
        app.unlock(cx, name);
        cx.update(|cx| super::open(Some(vault(name)), cx));
        for _ in 0..turns {
            cx.executor().tick();
        }
        lock(cx);
        cx.run_until_parked();
        assert!(!app.is_unlocked(cx, name));
        assert_eq!(shows(cx), vault(name));
        let on_the_way = said(cx);
        close(cx);
        app.open(cx, vault(name));
        assert!(said(cx) == on_the_way, "locked {turns} turns later");
        close(cx);
    }
}

/// ⌘Q comes from the settings while the main window lies behind them. The entry
/// there goes at the second try, so the first one brings its question to the
/// front.
#[gpui::test]
fn a_question_of_the_main_window_comes_to_the_front(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    unsaved::begin(cx, app.main);
    app.open(cx, None);
    assert!(!app.main_is_in_front(cx));
    activation::fake::came_forward();
    let own = handle(cx);
    cx.dispatch_action(own, actions::Quit);
    cx.run_until_parked();
    assert!(app.main_is_in_front(cx));
    assert!(activation::fake::came_forward(), "also of another app");
    assert!(app.is_unlocked(cx, "Work"));
}

/// Rule 6: an entry that is not saved holds it up, as it does with every other
/// way out of the vault on screen.
#[gpui::test]
fn an_unsaved_entry_holds_it_up(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.state
        .update(cx, |state, _| state.remember_for_test(path("Old")));
    unsaved::begin(cx, app.main);
    let asks = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::AwaitingPassword { .. })
        })
    };
    app.open(cx, vault("Old"));
    press_on(cx, &Stop::Act(vault_vm::Act::Unlock));
    assert!(app.main_is_in_front(cx));
    assert!(!asks(cx));
    unsaved::give_up(cx, app.main);
    assert!(asks(cx));
}
