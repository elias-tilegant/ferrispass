//! The sheet about a vault that is not saved: what it says, and that the mouse,
//! the keyboard and VoiceOver get to all of it.

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use super::*;
use crate::app::SaveStatus;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::keepass::{KeePassRepository, SaveTrouble};
use crate::platform::key_repeat;
use crate::platform::secure_input::fake::FakeApi;
use crate::tr;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm;
use crate::ui::windows::panel::tests::open_app_without_a_window;
use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use ::keepass::db::{Database, fields};
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
use gpui_base::test_support::ElementSnapshot;

mod copy;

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
            keystroke: gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
                .expect("a key"),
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

    /// Whether the line above the list has the button that leads to the sheet.
    /// The parts of the vault's own view are not among the `snapshots`.
    fn offers_help(&self, cx: &mut TestAppContext) -> bool {
        let help = tr!("save.what_to_do");
        let said = heard::again(&mut VisualTestContext::from_window(self.main, cx));
        let mut buttons = said.iter().filter(|node| node.role == gpui::Role::Button);
        buttons.any(|node| *help == node.name)
    }

    /// Presses it, at the end of that line.
    fn press_help(&self, cx: &mut TestAppContext) {
        assert!(self.offers_help(cx));
        let line = self.bounds("fp-list-voice", cx).expect("the line");
        let mut window = VisualTestContext::from_window(self.main, cx);
        let at = gpui::point(line.right() - px(16.), line.center().y);
        window.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        assert!(self.is_open(cx));
    }

    fn pretend(&self, trouble: SaveTrouble, cx: &mut TestAppContext) {
        self.state
            .update(cx, |state, cx| state.pretend_the_reason_is(trouble, cx));
        cx.run_until_parked();
    }
}

/// The mouse and the keyboard open the sheet, and VoiceOver finds the button
/// by its name. Escape, a click next to the sheet and its button close it.
#[gpui::test]
fn the_sheet_is_a_press_away(cx: &mut TestAppContext) {
    let app = bench(cx);
    let close = tr!("action.close.label");
    app.press_help(cx);
    app.key("escape", cx);
    assert!(!app.is_open(cx));

    app.press_help(cx);
    app.press(&close, cx);
    assert!(!app.is_open(cx));

    app.press_help(cx);
    let mut window = VisualTestContext::from_window(app.main, cx);
    window.simulate_click(gpui::point(px(20.), px(20.)), Modifiers::none());
    cx.run_until_parked();
    assert!(!app.is_open(cx));

    for key in ["enter", "space"] {
        // The list has the keyboard, and the button is the stop before it.
        app.key("shift-tab", cx);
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
    app.press_help(cx);
    for trouble in vm::save::tests::ALL {
        app.pretend(trouble, cx);
        let sheet = app.state.read_with(cx, |state, _| {
            let copy = vm::save::AboutTheCopy::default();
            vm::save::sheet(state.save_advice().expect("it failed"), &copy)
        });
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
/// one: it saves again where that can help, and asks for the place of a copy
/// where only that does.
#[gpui::test]
fn the_keyboard_stays_in_the_sheet(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press_help(cx);
    // From the top and from left to right, and round again.
    let all = [
        tr!("save.copy.button"),
        tr!("action.close.label"),
        tr!("save.create_again"),
        tr!("save.again"),
    ];
    for stop in all.iter().chain(&all) {
        app.key("tab", cx);
        for name in &all {
            let button = app.button(name, cx).expect("a button");
            assert_eq!(button.focused() == Some(true), name == stop, "{name}");
        }
    }
    app.key("escape", cx);

    app.file_is_back();
    app.press_help(cx);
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
    app.press_help(cx);
    app.key("enter", cx);
    let asks = crate::app::services::save_file::system::panel();
    asks.expect("it asks for a place").answer(None);
    cx.run_until_parked();
    assert!(app.is_open(cx), "nothing has come of it");
    assert_eq!(failure(cx), before, "a save was tried that can't work");
    app.key("escape", cx);

    // With the focus on a button, Return is a click on that one.
    app.pretend(SaveTrouble::Missing, cx);
    app.press_help(cx);
    let close = tr!("action.close.label");
    while app.button(&close, cx).expect("the button").focused() != Some(true) {
        app.key("tab", cx);
    }
    let before = failure(cx);
    app.key("enter", cx);
    assert!(!app.is_open(cx));
    assert_eq!(failure(cx), before);
}

/// The titles and usernames in the file, as another program reads them.
fn read(file: &std::path::Path) -> Vec<(String, String)> {
    let bytes = fs::read(file).expect("the file");
    let database =
        Database::parse(&bytes, DatabaseKey::new().with_password("pw")).expect("it opens");
    let mut all: Vec<_> = database
        .iter_all_entries()
        .map(|entry| {
            let of = |field| entry.get(field).unwrap_or_default().to_string();
            (of(fields::TITLE), of(fields::USERNAME))
        })
        .collect();
    all.sort();
    all
}

fn one(title: &str, username: &str) -> (String, String) {
    (title.to_string(), username.to_string())
}

/// A press makes the file again in its old place, with all of the vault and
/// for nobody else to read. After that nothing is unsaved, and the next change
/// goes into that file. Where the old file was moved to, it stays as it was.
#[gpui::test]
fn a_press_makes_the_file_again(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = bench(cx);
    app.press_help(cx);
    app.press(&tr!("save.create_again"), cx);
    assert!(!app.is_open(cx));
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert_eq!(app.trouble(cx), None);
    assert!(!app.offers_help(cx));
    assert!(app.state.read_with(cx, |state, _| {
        state.unsaved_vaults().is_empty() && state.save_advice().is_none()
    }));
    assert_eq!(read(&app.path), [one("Bank", "ours")]);
    let rights = fs::metadata(&app.path).unwrap().permissions().mode();
    assert_eq!(rights & 0o777, 0o600);
    assert_eq!(read(&app.away), [one("Bank", "")]);

    app.edit("again", cx);
    app.key("cmd-s", cx);
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert_eq!(read(&app.path), [one("Bank", "again")]);
}

/// The file may only have been moved, so nothing but that button makes it
/// again: no try by itself, no Return, no "Save again", and no save after a
/// press that did not work.
#[gpui::test]
fn nothing_but_the_press_makes_the_file_again(cx: &mut TestAppContext) {
    let app = bench(cx);
    for _ in 0..3 {
        app.state
            .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
        cx.run_until_parked();
        app.press_help(cx);
        app.key("enter", cx);
        app.press_help(cx);
        app.press(&tr!("save.again"), cx);
        app.edit("more", cx);
        app.key("cmd-s", cx);
        assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
        assert!(!app.path.exists());
    }

    // The folder goes while somebody reads.
    app.press_help(cx);
    let folder = app.path.parent().unwrap().to_path_buf();
    let gone = folder.with_extension("gone");
    fs::rename(&folder, &gone).expect("the folder goes");
    app.press(&tr!("save.create_again"), cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    assert!(!folder.exists(), "nobody makes the folder");
    fs::rename(&gone, &folder).expect("the folder comes back");
    app.key("cmd-s", cx);
    assert!(!app.path.exists(), "the press was for one save");
}

/// Without its folder, or where nobody may write to it, the sheet says to put
/// the file back or to connect the disk, and has no button that can't work.
/// The next try finds out about it.
#[gpui::test]
fn there_is_no_button_where_the_file_cannot_be_made(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = bench(cx);
    let folder = app.path.parent().unwrap().to_path_buf();
    let gone = folder.with_extension("gone");
    let allow = |mode| {
        fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).expect("the rights");
    };
    let offers = |cx: &mut TestAppContext| {
        app.key("cmd-s", cx);
        assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
        app.press_help(cx);
        let offers = app.button(&tr!("save.create_again"), cx).is_some();
        let says = |words: SharedString, cx: &mut TestAppContext| {
            app.snapshots(cx)
                .iter()
                .any(|node| node.value() == Some(&words))
        };
        assert_eq!(says(tr!("save.next.only_the_file"), cx), offers);
        assert_eq!(says(tr!("save.next.missing"), cx), !offers);
        app.key("escape", cx);
        offers
    };
    assert!(offers(cx));
    fs::rename(&folder, &gone).expect("the disk goes");
    assert!(!offers(cx), "the folder is gone");
    fs::rename(&gone, &folder).expect("the disk comes back");
    assert!(offers(cx), "it came back without the file");
    allow(0o500);
    let locked = offers(cx);
    allow(0o700);
    assert!(!locked, "nobody may write there");
    // A link to a file that is gone still has the name.
    std::os::unix::fs::symlink(folder.join("nowhere"), &app.path).expect("a link");
    assert!(!offers(cx), "the name is taken");
}

/// The disk comes back without the file, or goes, while nothing is tried. The
/// sheet looks again as it opens, and does not wait for the next try, which can
/// be minutes away.
#[gpui::test]
fn the_sheet_looks_at_the_folder_as_it_opens(cx: &mut TestAppContext) {
    let app = bench(cx);
    let folder = app.path.parent().unwrap().to_path_buf();
    let gone = folder.with_extension("gone");
    let failure = |cx: &mut TestAppContext| {
        let failed = |state: &AppState| state.unsaved_vaults().first().copied();
        app.state.read_with(cx, |state, _| failed(state))
    };
    let before = failure(cx);
    let offers = |cx: &mut TestAppContext| {
        app.press_help(cx);
        let offers = app.button(&tr!("save.create_again"), cx).is_some();
        app.key("escape", cx);
        offers
    };
    fs::rename(&folder, &gone).expect("the disk goes");
    assert!(!offers(cx), "the folder is gone");
    fs::rename(&gone, &folder).expect("the disk comes back");
    assert!(offers(cx), "it came back without the file");
    app.file_is_back();
    assert!(!offers(cx), "the file is there");
    assert_eq!(failure(cx), before, "a save was tried");
}

/// The folder is a link by now and leads somewhere else. That is not where the
/// vault was, so nothing would be made there.
#[gpui::test]
fn there_is_no_button_where_the_name_leads_elsewhere(cx: &mut TestAppContext) {
    let app = bench(cx);
    let folder = app.path.parent().unwrap().to_path_buf();
    let elsewhere = folder.with_extension("elsewhere");
    fs::rename(&folder, &elsewhere).expect("the folder moves");
    std::os::unix::fs::symlink(&elsewhere, &folder).expect("a link");
    app.key("cmd-s", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    app.press_help(cx);
    let offers = app.button(&tr!("save.create_again"), cx).is_some();
    fs::remove_file(&folder).expect("the link goes");
    fs::rename(&elsewhere, &folder).expect("the folder comes back");
    assert!(!offers);
}

/// The file comes back between the look and the press, with something in it
/// that the vault does not have. It is compared as always, and nothing of it
/// goes.
#[gpui::test]
fn a_file_that_is_there_again_is_not_replaced(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press_help(cx);
    let mut theirs = Database::parse(
        &fs::read(&app.away).unwrap(),
        DatabaseKey::new().with_password("pw"),
    )
    .expect("it opens");
    let mut root = theirs.root_mut();
    root.add_entry().set_unprotected(fields::TITLE, "Boat");
    let mut bytes = Vec::new();
    theirs
        .save(&mut bytes, DatabaseKey::new().with_password("pw"))
        .expect("the bytes");
    fs::write(&app.path, bytes).expect("a file appears");

    app.press(&tr!("save.create_again"), cx);
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert_eq!(read(&app.path), [one("Bank", "ours"), one("Boat", "")]);
}

/// A try of its own is running when somebody presses the button. That one can
/// only fail, and the save after it makes the file.
#[gpui::test]
fn a_press_while_a_try_runs_is_not_lost(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state.update(cx, |state, cx| {
        state.retry_unpersisted_vault_saves(cx);
        assert_eq!(*state.save_status(), SaveStatus::Saving);
        state.make_the_file_again(cx);
    });
    cx.run_until_parked();
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert_eq!(read(&app.path), [one("Bank", "ours")]);
}

/// Whether the folder takes a file is only known a moment after a try. Until
/// then the button stays, or it would blink with every one.
#[gpui::test]
fn the_button_does_not_blink_with_every_try(cx: &mut TestAppContext) {
    let app = bench(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sees = seen.clone();
    let _watch = cx.update(|cx| {
        cx.observe(&app.state, move |state, cx| {
            let advice = state.read(cx).save_advice();
            sees.borrow_mut()
                .push(advice.is_some_and(crate::app::NotWritten::the_file_can_be_made_again));
        })
    });
    app.state
        .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
    cx.run_until_parked();
    let seen = seen.take();
    assert!(seen.len() > 1 && seen.iter().all(|it| *it), "{seen:?}");
}

/// Nothing of the vault is unsaved, and its file is gone all the same. "Save"
/// finds out, and the way to the file is the same.
#[gpui::test]
fn a_vault_without_changes_gets_its_file_again_too(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.file_is_back();
    app.key("cmd-s", cx);
    assert_eq!(app.status(cx), SaveStatus::Saved);
    fs::remove_file(&app.path).expect("the file goes");
    app.key("cmd-s", cx);
    app.press_help(cx);
    app.press(&tr!("save.create_again"), cx);
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert_eq!(read(&app.path), [one("Bank", "ours")]);
}

/// FerrisPass tries again while somebody reads, and that must not take the
/// text away. Once the vault is saved the sheet goes by itself.
#[gpui::test]
fn the_sheet_stays_until_the_vault_is_saved(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press_help(cx);
    let again = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
        assert_eq!(app.status(cx), SaveStatus::Saving);
    };
    again(cx);
    let mut window = VisualTestContext::from_window(app.main, cx);
    window.update(|window, cx| window.draw(cx).clear(cx));
    assert!(app.is_open(cx), "it went while the save was tried");
    let create_again = tr!("save.create_again");
    assert!(app.button(&create_again, cx).is_some(), "a button went");
    cx.run_until_parked();
    assert!(app.is_open(cx));

    app.file_is_back();
    again(cx);
    cx.run_until_parked();
    assert_eq!(app.status(cx), SaveStatus::Saved);
    assert!(!app.is_open(cx));
}

/// It is about the vault in front, so it goes with it.
#[gpui::test]
fn the_sheet_goes_with_its_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press_help(cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert!(!app.is_open(cx));
    // The screen says all of it there.
    assert!(app.bounds("locked-waiting", cx).is_some());
    assert!(!app.offers_help(cx));
}

/// Another vault in front has nothing to do with it either, and going back to
/// this one does not bring the sheet up unasked.
#[gpui::test]
fn the_sheet_is_not_left_over_another_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.press_help(cx);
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
    app.press_help(cx);
    let held = |cx: &mut TestAppContext| {
        key_repeat::fake::set_held(true);
        app.key("enter", cx);
        key_repeat::fake::set_held(false);
        app.is_open(cx)
    };
    assert!(held(cx));
    let asks = crate::app::services::save_file::system::one_came_up();
    assert!(!asks, "the default button asks for a place");
    app.key("tab", cx);
    assert!(held(cx), "the button with the keyboard");
    app.key("enter", cx);
    assert!(!app.is_open(cx), "a press of its own");
}
