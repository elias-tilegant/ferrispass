//! The settings beside the main window in its new shape: what a key, a lock
//! and a password field mean while there are two windows.

use ::keepass::db::fields;

use super::*;
use crate::app::Overlay;

const OF_THE_ENTRY: &str = "SENTINEL-ENTRY";

/// The app with a main window in the new shape and a vault with one entry.
fn both(cx: &mut TestAppContext) -> Bench {
    let app = bench(cx);
    cx.update(actions::bind_main_window_keys);
    let made = app.main.update(cx, |_, window, cx| {
        window.activate_window();
        let shape = |shell: &mut AppShell, cx: &mut Context<AppShell>| {
            shell.use_new_main_view(window, cx);
        };
        crate::app::with_shared_shell(cx, shape)
    });
    made.expect("the main window").expect("its shell");
    let mut database = Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected(fields::TITLE, "Mailbox");
    entry.set_protected(fields::PASSWORD, OF_THE_ENTRY);
    app.state.update(cx, |state, cx| {
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
        state.remember_for_test(path("Work"));
        state.open_for_test(path("Work"), document);
        cx.notify();
    });
    cx.run_until_parked();
    app
}

impl Bench {
    fn main(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.main, cx)
    }

    fn press_in_main(&self, cx: &mut TestAppContext, key: &str) {
        heard::press(&mut self.main(cx), key);
        cx.run_until_parked();
    }

    fn bring_main_to_the_front(&self, cx: &mut TestAppContext) {
        self.main
            .update(cx, |_, window, _| window.activate_window())
            .expect("the main window");
        cx.run_until_parked();
    }

    fn main_shows_a_password(&self, cx: &mut TestAppContext) -> bool {
        self.main(cx).debug_bounds("fp-field-secret").is_some()
    }

    fn main_says(&self, cx: &mut TestAppContext, words: &str) -> bool {
        let said = heard::in_a_frame(&mut self.main(cx));
        let mut texts = said.iter().flat_map(Heard::texts);
        texts.any(|text| text.contains(words))
    }

    fn overlay(&self, cx: &mut TestAppContext) -> Overlay {
        self.state.read_with(cx, |state, _| state.overlay().clone())
    }

    /// What the vault is like: any change raises the number.
    fn generation(&self, cx: &mut TestAppContext) -> u64 {
        self.state
            .update(cx, |state, _| state.document_for_test().generation())
    }
}

/// ⌘L with the settings in front is about everything: what is typed there,
/// what the main window shows behind them, and every vault.
#[gpui::test]
fn a_lock_wipes_both_windows(cx: &mut TestAppContext) {
    let app = both(cx);
    app.press_in_main(cx, "down");
    app.press_in_main(cx, "cmd-y");
    assert!(app.main_shows_a_password(cx));
    app.open(cx, vault("Work"));
    assert!(!app.main_shows_a_password(cx), "another window is in front");
    assert!(app.main_says(cx, "Mailbox"));
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    write(cx, PASSWORD);
    assert_eq!(typed(cx), PASSWORD);

    press(cx, "cmd-l");
    assert!(!app.is_unlocked(cx, "Work"));
    assert_eq!((typed(cx), step(cx)), (String::new(), None));
    assert!(says(cx, "Locked"));
    assert!(!says(cx, "Mailbox") && !app.main_says(cx, "Mailbox"));
}

/// The keys are kept from other programs for the field in the window in front
/// and for no other. The lock screen behind the settings has its caret in a
/// field too.
#[gpui::test]
fn the_keys_are_kept_for_the_window_in_front(cx: &mut TestAppContext) {
    let app = both(cx);
    // The lock screen has a field only for a file that is there.
    let folder = tempfile::tempdir().expect("a folder for the vault");
    let file = folder.path().join("Harbor.kdbx");
    std::fs::write(&file, b"stands for a vault").expect("the file");
    app.state.update(cx, |state, cx| {
        state.park_for_test();
        let database = Database::new();
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
        state.remember_for_test(&file);
        state.open_for_test(file.clone(), document);
        cx.notify();
    });
    cx.run_until_parked();
    app.open(cx, Place::Vault(file));
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    write(cx, PASSWORD);
    assert!(app.keys.held());
    press(cx, "cmd-l");
    assert!(!app.keys.held(), "nobody types a password now");
    app.bring_main_to_the_front(cx);
    assert!(app.keys.held(), "the lock screen asks for one");
    app.open(cx, None);
    assert!(!app.keys.held(), "nor behind the settings");
    app.bring_main_to_the_front(cx);
    assert!(app.keys.held());
}

/// The keys of the main window change something in the vault. With the settings
/// in front they do nothing over there, where nobody would see it.
#[gpui::test]
fn no_key_reaches_the_window_behind(cx: &mut TestAppContext) {
    let app = both(cx);
    app.press_in_main(cx, "down");
    let before = app.generation(cx);
    app.open(cx, None);
    for key in [
        "cmd-d",
        "cmd-backspace",
        "cmd-z",
        "cmd-n",
        "cmd-shift-n",
        "cmd-e",
        "cmd-y",
        "enter",
    ] {
        press(cx, key);
        assert_eq!(app.generation(cx), before, "{key}");
        assert_eq!(app.overlay(cx), Overlay::None, "{key}");
        assert!(!app.main_shows_a_password(cx), "{key}");
        assert!(is_open(cx) && !app.main_is_in_front(cx), "{key}");
    }
    // They still do what they say in their own window.
    app.bring_main_to_the_front(cx);
    app.press_in_main(cx, "cmd-d");
    assert!(app.generation(cx) > before);
}
