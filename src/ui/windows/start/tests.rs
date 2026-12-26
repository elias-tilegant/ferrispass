//! The first window as somebody uses it: by keys, by the mouse and with files
//! from the Finder, against the real first start with files in a folder of the
//! test process.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use gpui::{
    AnyWindowHandle, ClipboardItem, FileDropEvent, KeyDownEvent, Keystroke, Modifiers,
    TestAppContext, VisualTestContext, point, px, size,
};
use rand::rngs::StdRng;
use rand::{Rng as _, SeedableRng as _};

use super::*;
use crate::app::actions;
use crate::app::services::first_start::Shortcut;
use crate::app::services::incoming;
use crate::app::services::join::tests::{LINK, joined_before, microsoft};
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::start::home;
use crate::app::start::recall::Mark;
use crate::app::{VaultStatus, share_state_for_test};
use crate::i18n::{Language, shown_in};
use crate::platform::secure_input::{self, fake::FakeApi};
use crate::sync::shared_vault::{Account, Stop};
use crate::sync::{http, tokens};
use crate::ui::ds::components::start::BACK;

mod another;
#[cfg(target_os = "macos")]
mod fetched;
mod keys;
mod no_vault;
mod not_there_yet;
#[cfg(target_os = "macos")]
mod on_its_way;
mod one_more;
mod outside;
mod pasted;
mod room;
mod secret_keys;
mod together;
mod unlocking;

/// The settings, as far as the last page knows them.
#[derive(Default)]
struct Settings {
    at_login: Cell<Option<bool>>,
}

impl LastPage for Settings {
    fn shortcut(&self, _: &App) -> Shortcut {
        Shortcut::Ready {
            held: vec!["Control".into(), "Option".into(), "Command".into()],
            key: "P".into(),
            signs: "⌃⌥⌘".into(),
            worked: false,
        }
    }

    fn has_menu_bar_icon(&self, _: &App) -> bool {
        true
    }

    fn on_page(&self, _: bool, _: &mut App) {}

    fn can_open_at_login(&self) -> bool {
        true
    }

    fn open_at_login(&self, on: bool, _: &mut App) {
        self.at_login.set(Some(on));
    }
}

struct Start {
    state: Entity<AppState>,
    view: Entity<StartView>,
    window: AnyWindowHandle,
    settings: Rc<Settings>,
}

/// What is there once for the whole app, however often the window comes.
struct Prepared;

impl gpui::Global for Prepared {}

fn start(cx: &mut TestAppContext) -> Start {
    let state = prepare(cx);
    let settings = Rc::new(Settings::default());
    cx.update(|cx| window::open_with(state.clone(), Purpose::First, settings.clone(), cx));
    cx.run_until_parked();
    the_window(cx, state, settings)
}

/// The app as it is before there is a window.
fn prepare(cx: &mut TestAppContext) -> Entity<AppState> {
    fs::create_dir_all(home()).unwrap();
    let state = cx.new(|_| AppState::default());
    cx.update(|cx| {
        if cx.try_global::<Prepared>().is_none() {
            cx.set_global(Prepared);
            gpui_component::init(cx);
            actions::init(cx);
            secure_input::fake::install(cx, FakeApi::new());
        }
        share_state_for_test(cx, state.clone());
    });
    state
}

/// The window that is there, in front.
fn the_window(cx: &mut TestAppContext, state: Entity<AppState>, settings: Rc<Settings>) -> Start {
    let window = cx.update(|cx| handle(cx)).expect("the window");
    let view = window
        .update(cx, |root, window, cx| {
            window.activate_window();
            let root = root.downcast::<gpui_component::Root>().expect("a root");
            root.read(cx).view().clone().downcast::<StartView>()
        })
        .expect("the window")
        .expect("its view");
    cx.run_until_parked();
    Start {
        state,
        view,
        window,
        settings,
    }
}

/// It can be the only window there is, so the menus at the top of the screen
/// hear of another language from here.
#[gpui::test]
fn the_menus_go_with_the_language(cx: &mut TestAppContext) {
    let app = start(cx);
    assert_eq!(actions::menu_titles(cx)[1], "File");
    shown_in::with(Language::German, || {
        app.with(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(actions::menu_titles(cx)[1], "Ablage");
    });
}

impl Start {
    fn see(&self, cx: &mut TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.window, cx)
    }

    fn keys(&self, cx: &mut TestAppContext, keys: &str) {
        cx.simulate_keystrokes(self.window, keys);
    }

    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        cx.simulate_input(self.window, text);
    }

    fn click(&self, cx: &mut TestAppContext, selector: &'static str) {
        let mut cx = self.see(cx);
        let bounds = cx.debug_bounds(selector);
        let bounds = bounds.unwrap_or_else(|| panic!("{selector} is drawn"));
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn with<R>(
        &self,
        cx: &mut TestAppContext,
        what: impl FnOnce(&mut StartView, &mut Window, &mut Context<StartView>) -> R,
    ) -> R {
        let result = self
            .window
            .update(cx, |_, window, cx| {
                self.view.update(cx, |view, cx| what(view, window, cx))
            })
            .expect("the window");
        cx.run_until_parked();
        result
    }

    fn page(&self, cx: &mut TestAppContext) -> Page {
        self.view.read_with(cx, |view, _| view.page)
    }

    #[track_caller]
    fn on(&self, cx: &mut TestAppContext, step: Step) {
        assert_eq!(self.page(cx), Page::Step(step));
    }

    fn flow<R>(&self, cx: &mut TestAppContext, read: impl FnOnce(&FirstStart) -> R) -> R {
        self.view.read_with(cx, |view, cx| read(view.flow(cx)))
    }

    /// What stands in the fields that hold a secret.
    fn secrets(&self, cx: &mut TestAppContext) -> [String; 3] {
        self.view.read_with(cx, |view, cx| {
            [&view.own, &view.again, &view.lock.password]
                .map(|field| field.read(cx).value().to_string())
        })
    }

    /// Up to the page where the words are typed. Every test needs a name of
    /// its own, they share a home folder.
    fn up_to_the_words(&self, cx: &mut TestAppContext, name: &str) -> String {
        self.keys(cx, "1");
        self.name_it_up_to_the_words(cx, name)
    }

    fn type_name(&self, cx: &mut TestAppContext, name: &str) {
        self.with(cx, |view, window, cx| {
            view.name
                .update(cx, |field, cx| field.set_value("", window, cx));
            view.focus_field(&view.name.clone(), window, cx);
        });
        self.type_text(cx, name);
    }

    fn name_it_up_to_the_words(&self, cx: &mut TestAppContext, name: &str) -> String {
        self.type_name(cx, name);
        self.keys(cx, "enter");
        self.on(cx, Step::Words);
        let words = self.flow(cx, |flow| flow.words().unwrap().password().to_owned());
        self.keys(cx, "enter");
        self.on(cx, Step::Confirm);
        words
    }

    fn with_a_vault(&self, cx: &mut TestAppContext, name: &str) {
        let words = self.up_to_the_words(cx, name);
        self.type_text(cx, &words);
        self.type_text(cx, " ");
        cx.run_until_parked();
        assert_eq!(self.flow(cx, FirstStart::failure), None);
        self.on(cx, Step::Sheet);
    }

    fn is_there(&self, cx: &mut TestAppContext) -> bool {
        cx.update(|cx| cx.windows().contains(&self.window))
    }

    fn close(&self, cx: &mut TestAppContext) {
        self.window
            .update(cx, |_, window, cx| {
                actions::request_window_close(window, cx);
            })
            .unwrap();
        cx.run_until_parked();
    }

    /// Does something without waiting for what it starts.
    fn at_once<R>(
        &self,
        cx: &mut TestAppContext,
        what: impl FnOnce(&mut StartView, &mut Window, &mut Context<StartView>) -> R,
    ) -> R {
        self.window
            .update(cx, |_, window, cx| {
                self.view.update(cx, |view, cx| what(view, window, cx))
            })
            .expect("the window")
    }

    /// Whether what has the focus is something somebody sees.
    fn focus_is_seen(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| {
            view.focus.contains_focused(window, cx)
        })
    }

    fn key_file(&self, cx: &mut TestAppContext) -> Option<PathBuf> {
        self.view.read_with(cx, |view, cx| view.key_file(cx))
    }

    fn password_has_the_caret(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| {
            StartView::is_focused(&view.lock.password, window, cx)
        })
    }

    /// Chooses an own password and goes to the page that asks for it again.
    fn up_to_the_own_one(&self, cx: &mut TestAppContext, name: &str, own: &str) {
        self.up_to_the_words(cx, name);
        self.keys(cx, "escape");
        self.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
        self.type_text(cx, own);
        self.keys(cx, "enter");
        self.on(cx, Step::Confirm);
    }
}

/// Something that ends in .kdbx and is no vault.
fn no_vault(name: &str) -> PathBuf {
    fs::create_dir_all(home()).unwrap();
    let file = home().join(format!("{name}.kdbx"));
    fs::write(&file, "a text ".repeat(40)).unwrap();
    file
}

fn holds(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| secure_input::held(cx))
}

fn file(name: &str) -> PathBuf {
    home().join("FerrisPass").join(format!("{name}.kdbx"))
}

// ------------------------------------------------- a vault by the keyboard --

#[gpui::test]
fn the_keyboard_alone_leads_to_a_vault(cx: &mut TestAppContext) {
    let app = start(cx);
    app.on(cx, Step::Welcome);
    // Nothing is chosen on the welcome, and there is nothing before it.
    app.keys(cx, "enter escape");
    app.on(cx, Step::Welcome);

    let words = app.up_to_the_words(cx, "Tastatur");
    assert!(!file("Tastatur").exists(), "nobody has typed them yet");
    let (first, rest) = words.split_once(' ').unwrap();
    // The space goes on to the next field.
    app.type_text(cx, first);
    app.type_text(cx, " ");
    assert_eq!(app.flow(cx, |flow| flow.recall().at()), 1);
    let at = |cx: &mut TestAppContext| app.with(cx, |view, window, _| view.slots.focused(window));
    assert_eq!(at(cx), Some(1), "the caret is where the text goes");
    app.type_text(cx, rest);
    app.on(cx, Step::Confirm);
    // After the fifth word the space is the button.
    app.type_text(cx, " ");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    assert!(file("Tastatur").exists());

    // There is a vault now, and no way back from here.
    app.keys(cx, "escape");
    app.on(cx, Step::Sheet);
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    app.on(cx, Step::Ready);
    app.keys(cx, "escape");
    app.on(cx, Step::Ready);
    app.keys(cx, "enter");
    app.on(cx, Step::Reach);
    app.keys(cx, "enter");
    cx.run_until_parked();

    assert!(!app.is_there(cx), "the window made room");
    assert!(cx.update(|cx| handle(cx)).is_none());
    assert!(cx.update(|cx| first_start::running(cx)).is_none());
    let main = cx.update(|cx| actions::main_window(cx));
    assert!(main.is_some_and(|main| main != app.window));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    assert_eq!(app.settings.at_login.get(), Some(true));
    let open = app.state.read_with(cx, |state, _| {
        matches!(state.vault_status(), VaultStatus::Open { .. })
    });
    assert!(open, "and what was made is open in it");
}

/// Escape is the way back, and one press is one step.
#[gpui::test]
fn one_press_is_one_page(cx: &mut TestAppContext) {
    let app = start(cx);
    app.up_to_the_words(cx, "Zurueck");
    let held = |cx: &mut TestAppContext, key: &str| {
        app.see(cx).simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    };
    held(cx, "escape");
    app.on(cx, Step::Confirm);
    app.keys(cx, "escape");
    app.on(cx, Step::Words);
    held(cx, "enter");
    app.on(cx, Step::Words);
    app.keys(cx, "escape");
    app.on(cx, Step::Place);
    app.click(cx, BACK);
    app.on(cx, Step::Welcome);
    assert_eq!(app.see(cx).debug_bounds(BACK), None);
}

/// The arrows choose among the places and never open the dialog.
#[gpui::test]
fn the_arrows_choose_a_place(cx: &mut TestAppContext) {
    let app = start(cx);
    app.keys(cx, "1");
    app.on(cx, Step::Place);
    let before = app.flow(cx, |flow| flow.place().clone());
    for _ in 0..4 {
        app.keys(cx, "down");
    }
    assert!(!cx.did_prompt_for_paths());
    for _ in 0..4 {
        app.keys(cx, "up");
    }
    assert_eq!(app.flow(cx, |flow| flow.place().clone()), before);
    // The last one asks macOS for a folder.
    let last = app.with(cx, |view, _, cx| {
        crate::ui::vm::start::place_page(view.flow(cx))
            .choices
            .len()
    });
    let row: &'static str = ["", "fp-choice-0", "fp-choice-1", "fp-choice-2"][last];
    app.click(cx, row);
    assert!(cx.did_prompt_for_paths());
    let folder = home().join("Anderswo");
    fs::create_dir_all(&folder).unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![folder.clone()])
    });
    cx.run_until_parked();
    let file = app.flow(cx, FirstStart::new_file).expect("a place");
    assert_eq!(file.parent(), Some(folder.as_path()));
}

// ------------------------------------------------------- the typed words --

#[gpui::test]
fn a_wrong_word_gets_the_caret(cx: &mut TestAppContext) {
    let app = start(cx);
    let words = app.up_to_the_words(cx, "Falsch");
    let mut typed: Vec<&str> = words.split(' ').collect();
    typed[2] = "quatsch";
    app.type_text(cx, &typed.join(" "));
    app.keys(cx, "enter");
    app.on(cx, Step::Confirm);
    let marks = app.flow(cx, |flow| [0, 1, 2, 3, 4].map(|n| flow.recall().mark(n)));
    assert_eq!(
        marks,
        [
            Mark::Right,
            Mark::Right,
            Mark::Wrong,
            Mark::Right,
            Mark::Right
        ]
    );
    let at = |cx: &mut TestAppContext| app.with(cx, |view, window, _| view.slots.focused(window));
    assert_eq!(at(cx), Some(2));
    // Option and Backspace take the word, and the right one goes in.
    app.keys(cx, "alt-backspace");
    assert_eq!(app.flow(cx, |flow| flow.recall().word(2).to_owned()), "");
    let right = words.split(' ').nth(2).unwrap();
    app.type_text(cx, right);
    app.keys(cx, "enter");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
}

/// The fields are not those of the Kit: a click and Tab move between them,
/// accents are put together, and nothing comes out of them or in by pasting.
#[gpui::test]
fn the_fields_for_the_words_take_only_typing(cx: &mut TestAppContext) {
    let app = start(cx);
    app.up_to_the_words(cx, "Tippen");
    app.type_text(cx, "a");
    app.click(cx, "fp-slot-3");
    app.type_text(cx, "b");
    app.keys(cx, "tab");
    app.type_text(cx, "cd");
    app.keys(cx, "backspace");
    let words = app.flow(cx, |flow| {
        [0, 1, 2, 3, 4].map(|n| flow.recall().word(n).to_owned())
    });
    assert_eq!(words, ["a", "", "", "b", "c"]);

    app.click(cx, "fp-slot-1");
    app.with(cx, |view, window, cx| {
        use gpui::EntityInputHandler as _;
        view.replace_and_mark_text_in_range(None, "´", None, window, cx);
        assert_eq!(view.slots.waiting(1, 1), "´");
        assert_eq!(view.marked_text_range(window, cx), Some(0..1));
        view.replace_text_in_range(None, "é", window, cx);
        assert_eq!(view.marked_text_range(window, cx), None);
        view.paste(gpui::ClipboardItem::new_string("nope".into()), window, cx);
        assert_eq!(view.text_for_range(0..1, &mut None, window, cx), None);
    });
    let word = app.flow(cx, |flow| flow.recall().word(1).to_owned());
    assert_eq!(word, "é");
    app.keys(cx, "cmd-v");
    assert_eq!(app.flow(cx, |flow| flow.recall().word(1).to_owned()), "é");
}

/// A password is in a field only while its page is on the screen.
#[gpui::test]
fn the_fields_are_empty_on_every_other_page(cx: &mut TestAppContext) {
    let app = start(cx);
    app.up_to_the_words(cx, "Eigenes");
    app.keys(cx, "escape");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    app.on(cx, Step::Own);
    let own = "regen tuba blechdach sieben";
    app.type_text(cx, own);
    assert_eq!(app.secrets(cx), [own, "", ""]);
    app.keys(cx, "enter");
    app.on(cx, Step::Confirm);
    assert_eq!(app.secrets(cx), ["", "", ""]);
    // A wrong one is gone, and the caret stays in the field.
    app.type_text(cx, "regen tuba");
    app.keys(cx, "enter");
    app.on(cx, Step::Confirm);
    assert_eq!(app.secrets(cx), ["", "", ""]);
    app.type_text(cx, own);
    assert_eq!(app.secrets(cx), ["", own, ""]);
    // Back to look at it: it is there, and nowhere else.
    app.keys(cx, "escape");
    app.on(cx, Step::Own);
    assert_eq!(app.secrets(cx), [own, "", ""]);
    // A lock leaves nothing at all.
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert_eq!(app.secrets(cx), ["", "", ""]);
}

// ---------------------------------------------- closing and other files --

/// Closing on any page ends the first start, and the next window begins anew.
#[gpui::test]
fn a_closed_window_leaves_nothing(cx: &mut TestAppContext) {
    for steps in 0..4 {
        let app = start(cx);
        app.on(cx, Step::Welcome);
        if steps > 0 {
            app.keys(cx, "1");
        }
        for _ in 1..steps {
            app.keys(cx, "enter");
        }
        app.window
            .update(cx, |_, window, cx| {
                assert!(!actions::request_window_close(window, cx));
            })
            .unwrap();
        cx.run_until_parked();
        assert!(!app.is_there(cx), "after {steps} steps");
        cx.update(|cx| {
            assert!(handle(cx).is_none());
            assert!(actions::main_window(cx).is_none());
            assert!(first_start::running(cx).is_none());
        });
    }
}

/// With a vault that is open behind the page, closing locks it.
#[gpui::test]
fn closing_locks_the_new_vault(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Fenster zu");
    app.window
        .update(cx, |_, window, cx| {
            actions::request_window_close(window, cx);
        })
        .unwrap();
    cx.run_until_parked();
    let open = app.state.read_with(cx, |state, _| {
        matches!(state.vault_status(), VaultStatus::Open { .. })
    });
    assert!(!open);
    assert!(file("Fenster zu").exists());
}

/// A file from the Finder that is not for the first start any more opens the
/// main window beside it. The pages stay until somebody has read them.
#[gpui::test]
fn another_file_opens_beside_the_last_pages(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Daneben");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
    app.on(cx, Step::Ready);
    let other = home().join("Aus dem Finder.kdbx");
    fs::write(&other, b"some vault").unwrap();
    let main_window = |cx: &mut TestAppContext| cx.update(|cx| actions::real_main_window(cx));
    assert!(main_window(cx).is_none(), "the pages are no main window");
    cx.update(|cx| incoming::open(other.clone(), cx));
    cx.run_until_parked();
    assert!(app.is_there(cx));
    let main = main_window(cx).expect("beside it");
    assert_ne!(main, app.window);
    app.keys(cx, "enter enter");
    cx.run_until_parked();
    assert!(!app.is_there(cx));
    assert_eq!(cx.update(|cx| cx.windows()), [main]);
}

/// A file that is held over the window has a place to go, on the pages that
/// take one.
#[gpui::test]
fn a_file_can_be_dropped_on_the_window(cx: &mut TestAppContext) {
    let app = start(cx);
    let vault = home().join("Gezogen.kdbx");
    fs::write(&vault, b"some vault").unwrap();
    let position = point(px(200.), px(300.));
    let enter = |app: &Start, cx: &mut TestAppContext| {
        let paths = ExternalPaths([vault.clone()].into_iter().collect());
        let mut cx = app.see(cx);
        cx.simulate_event(FileDropEvent::Entered { position, paths });
        cx.simulate_event(FileDropEvent::Pending { position });
        cx.run_until_parked();
        cx.debug_bounds("fp-drop-area").is_some()
    };
    assert!(enter(&app, cx), "the welcome takes a file");
    app.see(cx).simulate_event(FileDropEvent::Exited);
    cx.run_until_parked();
    app.with(cx, |_, _, cx| cx.notify());
    assert!(app.see(cx).debug_bounds("fp-drop-area").is_none());
    app.on(cx, Step::Welcome);

    assert!(enter(&app, cx));
    app.see(cx)
        .simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    assert_eq!(
        app.flow(cx, |flow| flow.chosen().map(PathBuf::from)),
        Some(vault)
    );
}

// ------------------------------------------------- a vault that is there --

#[gpui::test]
fn a_vault_that_is_there_opens_with_its_password(cx: &mut TestAppContext) {
    // Made here first, by another start.
    let app = start(cx);
    let words = app.up_to_the_words(cx, "Vorhanden");
    app.type_text(cx, &words);
    app.keys(cx, "enter");
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    app.window
        .update(cx, |_, window, cx| {
            actions::request_window_close(window, cx);
        })
        .unwrap();
    cx.run_until_parked();

    let app = start(cx);
    app.keys(cx, "2");
    app.on(cx, Step::Open);
    app.keys(cx, "enter");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![file("Vorhanden")]));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    let holds = |cx: &mut TestAppContext| cx.update(|cx| secure_input::held(cx));
    assert!(holds(cx), "no other program sees the password");

    app.type_text(cx, "not this one");
    app.keys(cx, "enter");
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    assert_eq!(app.secrets(cx), ["", "", ""]);
    assert!(app.see(cx).debug_bounds("fp-text-field-error").is_some());
    assert!(holds(cx), "the caret is back in the field");

    app.type_text(cx, &words);
    app.keys(cx, "enter");
    cx.run_until_parked();
    app.on(cx, Step::Ready);
    assert!(!holds(cx));
    assert_eq!(app.secrets(cx), ["", "", ""]);
}

// ------------------------------------------------------- a shared vault --

/// From the link to the browser: it opens once, with the page Microsoft
/// names, and only after somebody pressed the button that says so.
#[gpui::test]
fn the_browser_opens_once(cx: &mut TestAppContext) {
    let _microsoft = microsoft("Fenster", 200);
    let app = start(cx);
    app.keys(cx, "3");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Link));
    app.type_text(cx, LINK);
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::SignIn));
    assert_eq!(cx.opened_url(), None);
    app.keys(cx, "enter");
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::Join(JoinPage::Code));
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://microsoft.com/devicelogin")
    );
    cx.update(|cx| cx.open_url("https://example.org/not-again"));

    // Return copies the code, and the button says so for a moment.
    app.keys(cx, "enter");
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("KTRW4HPQ"));
    let says_so = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.copied.is_some());
    assert!(says_so(cx));
    cx.executor()
        .advance_clock(COPIED + Duration::from_millis(1));
    cx.run_until_parked();
    assert!(!says_so(cx));

    // The person signs in, and the page goes on by itself.
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }
    assert_eq!(app.page(cx), Page::Join(JoinPage::Found));
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.org/not-again"),
        "the browser opened a second time"
    );
    assert!(app.view.read_with(cx, |view, _| view.clock.is_none()));
}

/// What the browser gets on the way to a sign-in at `address`, as JSON has it.
fn sign_in_opens(cx: &mut TestAppContext, address: &'static str) -> Option<String> {
    let _server = http::fake::serve(move |request| {
        if request.url.contains("devicecode") {
            let code = r#"{"user_code": "KTRW4HPQ", "device_code": "d", "interval": 5,
                "expires_in": 900, "verification_uri": "ADDRESS"}"#;
            return (200, code.replace("ADDRESS", address));
        }
        (400, r#"{"error": "authorization_pending"}"#.into())
    });
    let app = start(cx);
    app.keys(cx, "3");
    app.with(cx, |view, _, cx| view.join_act(cx, Join::no_link));
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Code));
    cx.opened_url()
}

/// macOS reads this one as an address at `evil.example`, a browser does not.
#[gpui::test]
fn the_sign_in_opens_as_the_app_has_read_it(cx: &mut TestAppContext) {
    let opens = sign_in_opens(cx, r"https://microsoft.com\\@evil.example");
    assert_eq!(
        opens.as_deref(),
        Some("https://microsoft.com/@evil.example")
    );
}

#[gpui::test]
fn a_sign_in_without_https_does_not_open(cx: &mut TestAppContext) {
    assert_eq!(sign_in_opens(cx, "http://microsoft.com/devicelogin"), None);
}

/// Between the browser and the vault there is a page of its own, and Return
/// asks once more on it.
#[gpui::test]
fn the_search_for_the_vault_can_be_tried_again(cx: &mut TestAppContext) {
    let microsoft = microsoft("Suche", 200);
    microsoft.is_busy.set(true);
    let app = start(cx);
    app.keys(cx, "3");
    app.type_text(cx, LINK);
    app.keys(cx, "enter");
    app.keys(cx, "enter");
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }
    assert_eq!(app.page(cx), Page::Join(JoinPage::Looking));
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Looking));
    microsoft.is_busy.set(false);
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Found));
}

/// An account that may not search cannot do so on the next try either. Return
/// leads to the link, which works without a search. For any other refusal it
/// asks once more.
#[gpui::test]
fn whoever_may_not_search_is_led_to_the_link(cx: &mut TestAppContext) {
    let _microsoft = microsoft("Suchen", 200);
    let app = start(cx);
    let refused = |cx: &mut TestAppContext, with_link: bool| {
        app.with(cx, |view, _, cx| {
            view.join_act(cx, |join| {
                if with_link {
                    join.type_link(LINK);
                    join.link_done();
                } else {
                    join.no_link();
                }
                join.sign_in();
                join.signed_in(Account {
                    address: "nora@example.org".into(),
                    is_guest: false,
                    one_drive: None,
                });
                join.failed(Stop::NoAccess);
                None
            });
        });
        assert_eq!(app.page(cx), Page::Join(JoinPage::NoAccess));
    };
    app.keys(cx, "3");
    refused(cx, false);
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Link));
    refused(cx, true);
    app.keys(cx, "enter");
    assert_ne!(app.page(cx), Page::Join(JoinPage::Link));
}

/// While a link is being looked at, the button for somebody without one leads on.
#[gpui::test]
fn whoever_has_no_link_does_not_wait_for_the_look(cx: &mut TestAppContext) {
    let app = start(cx);
    app.keys(cx, "3");
    app.with(cx, |view, _, cx| {
        view.join_act(cx, |join| {
            join.type_link(LINK);
            join.link_done();
            join.sign_in();
            join.signed_in(Account {
                address: "nora@example.org".into(),
                is_guest: false,
                one_drive: None,
            });
            join.back();
            assert!(join.link_done().is_some(), "it is looked at");
            None
        });
    });
    assert_eq!(app.page(cx), Page::Join(JoinPage::Link));
    app.click(cx, "fp-quiet-verb");
    assert_ne!(app.page(cx), Page::Join(JoinPage::Link));
}

/// Without a link and an account nobody knows of an organization. So the page
/// has no text for an IT, and Return signs in once more.
#[gpui::test]
fn a_refusal_without_an_organization_has_nothing_to_copy(cx: &mut TestAppContext) {
    let _server = http::fake::serve(|request| {
        if request.url.contains("devicecode") {
            let code = r#"{"user_code": "KTRW4HPQ", "device_code": "d", "interval": 5,
                "expires_in": 900, "verification_uri": "https://microsoft.com/devicelogin"}"#;
            return (200, code.into());
        }
        (400, r#"{"error": "authorization_pending"}"#.into())
    });
    let app = start(cx);
    app.keys(cx, "3");
    app.with(cx, |view, _, cx| view.join_act(cx, Join::no_link));
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Code));
    app.with(cx, |view, _, cx| {
        view.join_act(cx, |join| {
            join.browser_says_no();
            None
        });
    });
    assert_eq!(app.page(cx), Page::Join(JoinPage::Blocked));
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
    app.keys(cx, "enter");
    assert_eq!(app.page(cx), Page::Join(JoinPage::SignIn));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("before"));
}

// --------------------------------------------------- whatever is pressed --

/// Presses keys and locks at random. There is one window and it stays, the
/// page is the one of the first start, something that is on it always has the
/// keyboard, no secret is in a field of another page or after a lock, and
/// other programs cannot listen while the caret is in a field for a secret.
#[gpui::test]
fn whatever_is_pressed_the_window_keeps_its_promises(cx: &mut TestAppContext) {
    const KEYS: [&str; 17] = [
        "enter",
        "enter",
        "enter",
        "escape",
        "tab",
        "shift-tab",
        "space",
        "1",
        "2",
        "3",
        "up",
        "down",
        "a",
        "backspace",
        "alt-backspace",
        "cmd-v",
        "cmd-a",
    ];
    const OWN: &str = "regen tuba blechdach sieben";
    /// What somebody types who knows what the page is for.
    fn what_fits(app: &Start, cx: &mut TestAppContext) -> String {
        let words = app.flow(cx, |flow| {
            let words = flow.words().filter(|_| !flow.takes_own());
            words.map(|words| words.password().to_owned())
        });
        match app.page(cx) {
            Page::Join(_) => LINK.into(),
            Page::Step(Step::Confirm) => words.unwrap_or_else(|| OWN.into()),
            _ => OWN.into(),
        }
    }
    let _microsoft = microsoft("Zufall", 200);
    let _keychain = tokens::fake::empty();
    let files = ["Zufall eins", "Zufall zwei"].map(no_vault);
    let reached = RefCell::new(Vec::new());
    for seed in 0..24 {
        let mut random = StdRng::seed_from_u64(seed);
        let app = start(cx);
        let mut done = Vec::new();
        for _ in 0..90 {
            let mut is_locked = false;
            match random.random_range(0..14) {
                0 | 3 => {
                    let text = what_fits(&app, cx);
                    app.type_text(cx, &text);
                    done.push("text".to_string());
                }
                4 => {
                    let text = what_fits(&app, cx);
                    app.type_text(cx, &text);
                    app.keys(cx, "enter");
                    done.push("text and enter".to_string());
                }
                1 if random.random_ratio(1, 3) => {
                    cx.update(|cx| lock_all(LockReason::Idle, cx));
                    is_locked = true;
                    done.push("lock".to_string());
                }
                2 => {
                    cx.executor().advance_clock(Duration::from_secs(3));
                    done.push("wait".to_string());
                }
                5 if random.random_ratio(1, 8) => {
                    let file = files[random.random_range(0..2)].clone();
                    cx.update(|cx| incoming::open(file, cx));
                    done.push("a file".to_string());
                }
                6 => {
                    app.see(cx).deactivate_window();
                    cx.run_until_parked();
                    assert!(!holds(cx), "{seed}: {done:?}");
                    if app.is_there(cx) {
                        app.with(cx, |_, window, _| window.activate_window());
                    }
                    done.push("another app".to_string());
                }
                _ => {
                    let key = KEYS[random.random_range(0..KEYS.len())];
                    app.keys(cx, key);
                    done.push(key.to_string());
                }
            }
            cx.run_until_parked();
            if !app.is_there(cx) {
                // Somebody went the whole way.
                let main = cx.update(|cx| actions::main_window(cx));
                assert!(main.is_some(), "{seed}: {done:?}");
                assert!(cx.update(|cx| first_start::running(cx)).is_none());
                break;
            }
            let page = app.page(cx);
            if !reached.borrow().contains(&page) {
                reached.borrow_mut().push(page);
            }
            let now = app.view.read_with(cx, |view, cx| view.page_now(cx));
            assert_eq!(page, now, "{seed}: {done:?}");
            let [own, again, unlock] = app.secrets(cx);
            if is_locked {
                assert_eq!([&own, &again, &unlock], ["", "", ""], "{seed}: {done:?}");
            }
            let step = |step| page == Page::Step(step);
            assert!(own.is_empty() || step(Step::Own), "{seed}: {done:?}");
            assert!(again.is_empty() || step(Step::Confirm), "{seed}: {done:?}");
            assert!(unlock.is_empty() || step(Step::Unlock), "{seed}: {done:?}");
            assert_eq!(cx.update(|cx| cx.windows().len()), 1, "{seed}: {done:?}");
            assert!(
                app.focus_is_seen(cx),
                "nothing has the keyboard, {seed}: {done:?}"
            );
            let types_a_secret = app.with(cx, |view, window, cx| {
                let is_in = |field| StartView::is_focused(field, window, cx);
                (step(Step::Unlock) && is_in(&view.lock.password))
                    || (step(Step::Own) && is_in(&view.own))
                    || (step(Step::Confirm) && is_in(&view.again))
                    || view.slots.focused(window).is_some()
            });
            assert_eq!(holds(cx), types_a_secret, "{seed}: {done:?}");
        }
        cx.update(|cx| {
            for window in cx.windows() {
                let _ = window.update(cx, |_, window, cx| {
                    actions::request_window_close(window, cx);
                });
            }
        });
        cx.run_until_parked();
    }
    let reached = reached.into_inner();
    assert!(reached.len() >= 10, "only {reached:?}");
}

/// The large keys are the ones that are set, each with its own sign.
#[gpui::test]
fn the_last_page_names_the_shortcut_from_the_settings(cx: &mut TestAppContext) {
    let _app = start(cx);
    let shortcut = cx.update(|cx| last_page::from_the_settings().shortcut(cx));
    let Shortcut::Ready {
        held,
        key,
        signs,
        worked,
    } = shortcut
    else {
        panic!("Quick Access has a shortcut from the start");
    };
    assert_eq!(held, ["Control", "Option", "Command"]);
    assert_eq!((key.as_str(), signs.as_str()), ("P", "⌃⌥⌘P"));
    assert!(!worked);
}
