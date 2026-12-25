//! The status bar and the sheet of a vault that is not saved: what they say,
//! and that the mouse, the keyboard and VoiceOver get to all of it.

use std::fs;

use super::characterization_tests::take_error_notice;
use super::*;
use crate::app::SaveStatus;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::{KeePassRepository, SaveTrouble};
use crate::platform::key_repeat;
use crate::platform::secure_input::fake::FakeApi;
use crate::tr;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm;
use crate::ui::windows::panel::tests::open_app_without_a_window;
use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use ::keepass::db::{Database, fields};
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, size};
use gpui_base::test_support::ElementSnapshot;

struct Bench {
    state: Entity<AppState>,
    main: AnyWindowHandle,
    /// The vault's file, and where it is while the save can't find it.
    path: PathBuf,
    away: PathBuf,
    entry: String,
    _session: FakeSessionLock,
    _folder: tempfile::TempDir,
}

/// A window over a vault with a change that did not reach its file, because
/// that is not where it was.
fn bench(cx: &mut TestAppContext) -> Bench {
    OLD_SHAPE.set(true);
    let session = cx.update(FakeSessionLock::install);
    cx.update(|cx| secure_input::fake::install(cx, FakeApi::new()));
    let (state, _) = open_app_without_a_window(cx, &[]);
    let folder = tempfile::tempdir().expect("a folder for the vault");
    let path = folder.path().join("Work.kdbx");
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let entry = {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Bank");
        entry.id().to_string()
    };
    let mut bytes = Vec::new();
    database
        .save(&mut bytes, DatabaseKey::new().with_password("pw"))
        .expect("the bytes");
    fs::write(&path, bytes).expect("the vault file");
    let document = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
    state.update(cx, |state, cx| {
        state.open_for_test(path.clone(), document);
        cx.notify();
    });
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let main = cx
        .update(|cx| crate::app::actions::main_window(cx))
        .expect("the main window");
    main.update(cx, |_, window, _| window.activate_window())
        .unwrap();
    let away = path.with_extension("away");
    fs::rename(&path, &away).expect("the file moves");
    let app = Bench {
        state,
        main,
        path,
        away,
        entry,
        _session: session,
        _folder: folder,
    };
    app.edit("ours", cx);
    app.key("cmd-s", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    app
}

impl Bench {
    fn edit(&self, username: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, _| {
            state
                .document_for_test()
                .change_entry(&self.entry, |draft| draft.username = username.to_string())
                .expect("the entry is there");
        });
    }

    fn file_is_back(&self) {
        fs::rename(&self.away, &self.path).expect("the file comes back");
    }

    fn trouble(&self, cx: &mut TestAppContext) -> Option<SaveTrouble> {
        self.state.read_with(cx, |state, _| state.save_trouble())
    }

    fn status(&self, cx: &mut TestAppContext) -> SaveStatus {
        self.state
            .read_with(cx, |state, _| state.save_status().clone())
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        let over_the_vault = self
            .state
            .read_with(cx, |state, _| *state.overlay() == Overlay::NotSaved);
        assert_eq!(self.bounds("not-saved", cx).is_some(), over_the_vault);
        over_the_vault
    }

    fn bounds(&self, id: &'static str, cx: &mut TestAppContext) -> Option<Bounds<Pixels>> {
        VisualTestContext::from_window(self.main, cx).debug_bounds(id)
    }

    /// Presses a key and lets it go, which is when a button takes it.
    fn key(&self, key: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.main, key);
        VisualTestContext::from_window(self.main, cx).simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).expect("a key"),
        });
        cx.run_until_parked();
    }

    fn snapshots(&self, cx: &mut TestAppContext) -> Vec<ElementSnapshot> {
        VisualTestContext::from_window(self.main, cx)
            .update(|window, _| gpui_base::test_support::snapshots(window))
    }

    /// The button that VoiceOver reads as `name`.
    fn button(&self, name: &str, cx: &mut TestAppContext) -> Option<ElementSnapshot> {
        let is_a_button = |role| matches!(role, gpui::Role::Button | gpui::Role::DefaultButton);
        self.snapshots(cx)
            .into_iter()
            .filter(|node| node.role().is_some_and(is_a_button))
            .find(|node| node.label() == Some(name))
    }

    fn press(&self, name: &str, cx: &mut TestAppContext) {
        let button = self.button(name, cx);
        let button = button.unwrap_or_else(|| panic!("no button {name}"));
        let mut window = VisualTestContext::from_window(self.main, cx);
        window.simulate_click(button.bounds().center(), Modifiers::none());
        cx.run_until_parked();
    }

    fn pretend(&self, trouble: SaveTrouble, cx: &mut TestAppContext) {
        self.state
            .update(cx, |state, cx| state.pretend_the_reason_is(trouble, cx));
        cx.run_until_parked();
    }
}

fn dress(cx: &mut TestAppContext, text: TextSize) {
    cx.update(|cx| {
        ds::apply(
            cx,
            Appearance {
                choice: ThemeChoice::Light,
                prefs: A11yPrefs::default(),
                text_size: ds::text_size_points(text),
            },
        );
        cx.refresh_windows();
    });
    cx.run_until_parked();
}

/// In the narrowest window, at both text sizes and in both languages, the bar
/// shows the whole reason and the whole button for every failure.
#[gpui::test]
fn nothing_of_a_reason_is_cut_off(cx: &mut TestAppContext) {
    let _mode = ds::tests::lock_mode();
    let app = bench(cx);
    for text in [TextSize::Standard, TextSize::Large] {
        dress(cx, text);
        for language in Language::ALL {
            shown_in::with(language, || {
                for trouble in vm::save::tests::ALL {
                    app.pretend(trouble, cx);
                    let window = VisualTestContext::from_window(app.main, cx);
                    // The vault has one entry. "10000 entries · 1000 groups"
                    // takes that much more room.
                    let width = ds::tokens::dimension::WIDTH_WINDOW_MIN - 90.;
                    window.simulate_resize(size(px(width), px(600.)));
                    cx.run_until_parked();
                    let when = format!("{trouble:?}, {language:?}, {text:?}");
                    let before = app.bounds("status-lock", cx).expect("the lock state");
                    let reason = app.bounds("status-save-failed", cx).expect("the reason");
                    let button = app.bounds("status-save-help", cx).expect("the button");
                    assert!(before.right() < reason.left(), "{when}: {reason:?}");
                    assert!(reason.right() < button.left(), "{when}: {button:?}");
                    assert!(button.right() < px(width), "{when}: {button:?}");
                }
            });
        }
    }
}

/// The mouse and the keyboard open the sheet, and VoiceOver finds the button
/// by its name. Escape, a click next to the sheet and its button close it.
#[gpui::test]
fn the_sheet_is_a_press_away(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (help, close) = (tr!("save.what_to_do"), tr!("action.close.label"));
    app.press(&help, cx);
    assert!(app.is_open(cx));
    app.key("escape", cx);
    assert!(!app.is_open(cx));

    app.press(&help, cx);
    app.press(&close, cx);
    assert!(!app.is_open(cx));

    app.press(&help, cx);
    let mut window = VisualTestContext::from_window(app.main, cx);
    window.simulate_click(gpui::point(px(20.), px(20.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!app.is_open(cx));

    for key in ["enter", "space"] {
        // From one stop to the next until the button has the keyboard.
        let reached = (0..40).any(|_| {
            app.key("tab", cx);
            let button = app.button(&help, cx).expect("the button");
            button.focused() == Some(true)
        });
        assert!(reached, "Tab does not get there");
        app.key(key, cx);
        assert!(app.is_open(cx), "{key}");
        app.key("escape", cx);
        assert!(!app.is_open(cx));
    }
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
}

/// The sheet says all there is to say, each sentence as a node of its own, and
/// offers to save again where that can help.
#[gpui::test]
fn the_sheet_says_all_of_it(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (again, close) = (tr!("save.again"), tr!("action.close.label"));
    app.press(&tr!("save.what_to_do"), cx);
    for trouble in vm::save::tests::ALL {
        app.pretend(trouble, cx);
        let message = "the words of the system";
        let message = app.state.update(cx, |state, _| {
            let (_, exactly) = state.save_advice().expect("it failed");
            assert_ne!(exactly, message);
            exactly.to_string()
        });
        let sheet = vm::save::sheet(trouble, &message);
        let read: Vec<String> = app
            .snapshots(cx)
            .iter()
            .filter_map(|node| node.value().map(str::to_string))
            .collect();
        let expected = sheet.sentences.iter().chain(&sheet.exactly);
        for sentence in expected.chain([&sheet.title]) {
            assert!(read.iter().any(|it| **sentence == **it), "{sentence}");
        }
        assert!(app.button(&close, cx).is_some());
        let helps = trouble.remedy().saving_again_helps();
        assert_eq!(app.button(&again, cx).is_some(), helps, "{trouble:?}");
        assert_eq!(sheet.exactly.is_some(), trouble == SaveTrouble::Other);
    }
}

/// Tab stays among the buttons of the sheet, and Return presses the default
/// one: it saves again where that can help, and closes the sheet elsewhere.
#[gpui::test]
fn the_keyboard_stays_in_the_sheet(cx: &mut TestAppContext) {
    let app = bench(cx);
    let help = tr!("save.what_to_do");
    app.press(&help, cx);
    for _ in 0..6 {
        app.key("tab", cx);
        let [again, close] = [tr!("save.again"), tr!("action.close.label")]
            .map(|name| app.button(&name, cx).expect("a button").focused() == Some(true));
        assert!(again != close, "one of the two has the keyboard");
    }
    app.key("escape", cx);

    app.file_is_back();
    app.press(&help, cx);
    app.key("enter", cx);
    assert!(!app.is_open(cx));
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert_eq!(app.trouble(cx), None);

    fs::rename(&app.path, &app.away).expect("the file moves");
    app.edit("again", cx);
    app.key("cmd-s", cx);
    app.pretend(SaveTrouble::OtherKey, cx);
    let failure = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.unsaved_vaults().first().copied())
    };
    let before = failure(cx);
    app.press(&help, cx);
    app.key("enter", cx);
    assert!(!app.is_open(cx));
    assert_eq!(failure(cx), before, "a save was tried that can't work");

    // With the focus on a button, Return is a click on that one.
    app.pretend(SaveTrouble::Missing, cx);
    app.press(&help, cx);
    let close = tr!("action.close.label");
    while app.button(&close, cx).expect("the button").focused() != Some(true) {
        app.key("tab", cx);
    }
    let before = failure(cx);
    app.key("enter", cx);
    assert!(!app.is_open(cx));
    assert_eq!(failure(cx), before);
}

/// FerrisPass tries again while somebody reads, and that must not take the
/// text away. Once the vault is saved the sheet goes by itself.
#[gpui::test]
fn the_sheet_stays_until_the_vault_is_saved(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press(&tr!("save.what_to_do"), cx);
    let again = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
        assert_eq!(app.status(cx), SaveStatus::Saving);
    };
    again(cx);
    let mut window = VisualTestContext::from_window(app.main, cx);
    window.update(|window, cx| window.draw(cx).clear(cx));
    assert!(app.is_open(cx), "it went while the save was tried");
    cx.run_until_parked();
    assert!(app.is_open(cx));

    app.file_is_back();
    again(cx);
    cx.run_until_parked();
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert!(!app.is_open(cx));
    take_error_notice();
}

/// It is about the vault in front, so it goes with it.
#[gpui::test]
fn the_sheet_goes_with_its_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press(&tr!("save.what_to_do"), cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert!(!app.is_open(cx));
    // The screen says all of it there.
    assert!(app.bounds("locked-waiting", cx).is_some());
    assert!(app.bounds("status-save-failed", cx).is_none());
    assert!(app.bounds("status-save-help", cx).is_none());
    assert!(app.button(&tr!("save.what_to_do"), cx).is_none());
}

/// Another vault in front has nothing to do with it either, and going back to
/// this one does not bring the sheet up unasked.
#[gpui::test]
fn the_sheet_is_not_left_over_another_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press(&tr!("save.what_to_do"), cx);
    app.state.update(cx, |state, cx| {
        state.park_for_test();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!app.is_open(cx));
    let path = app.path.clone();
    let there = app
        .state
        .update(cx, |state, cx| state.switch_to_unlocked(&path, cx));
    assert!(there);
    cx.run_until_parked();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    assert!(!app.is_open(cx));
}

/// A Return that is still held from the press that opened the sheet presses
/// nothing in it, neither its default button nor the one with the keyboard.
#[gpui::test]
fn a_held_return_presses_nothing_in_the_sheet(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.pretend(SaveTrouble::OtherKey, cx);
    app.press(&tr!("save.what_to_do"), cx);
    let held = |cx: &mut TestAppContext| {
        key_repeat::fake::set_held(true);
        app.key("enter", cx);
        key_repeat::fake::set_held(false);
        app.is_open(cx)
    };
    assert!(held(cx), "the default button closes it");
    app.key("tab", cx);
    assert!(held(cx), "the button with the keyboard");
    app.key("enter", cx);
    assert!(!app.is_open(cx), "a press of its own");
}
