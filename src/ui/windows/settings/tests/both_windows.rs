//! The settings beside the main window in its new shape: what a key, a lock
//! and a password field mean while there are two windows.

use std::cell::Cell;

use ::keepass::db::fields;
use gpui::Modifiers;

use super::*;
use crate::app::differences::Answered;
use crate::app::{ConnectFlow, OpenVaultId, Overlay, PasswordChange};
use crate::keepass::merge::Side;
use crate::keepass::{KeePassRepository, SaveTrouble};
use crate::sync::config::{self, SyncConfig, SyncProvider};
use crate::sync::http;
use crate::ui::AppShell;
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::main::tests::unsaved;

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

/// The command for the sync leads to the page of the vault in front.
#[gpui::test]
fn the_sync_is_on_the_page_of_its_vault(cx: &mut TestAppContext) {
    let app = both(cx);
    cx.dispatch_action(app.main, crate::app::actions::OpenSyncSettings);
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(place(cx), Place::Vault(path("Work")));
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
        let said = heard::again(&mut self.main(cx));
        let mut texts = said.iter().flat_map(Heard::texts);
        texts.any(|text| text.contains(words))
    }

    fn overlay(&self, cx: &mut TestAppContext) -> Overlay {
        self.state.read_with(cx, |state, _| state.overlay().clone())
    }

    /// Unlocks a vault in a file of its own, "Harbor", whose entry has just been
    /// changed here and by another program. Nothing says which is newer, so the
    /// next save asks.
    fn unlock_one_that_asks(&self, cx: &mut TestAppContext) -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().expect("a folder for the vault");
        let file = folder.path().join("Harbor.kdbx");
        let write = |database: &Database| {
            let mut bytes = Vec::new();
            let key = ::keepass::DatabaseKey::new().with_password(PASSWORD);
            database.save(&mut bytes, key).expect("the bytes");
            std::fs::write(&file, bytes).expect("the file");
        };
        let mut theirs = Database::with_config(::keepass::config::DatabaseConfig {
            kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        theirs
            .root_mut()
            .add_entry()
            .set_unprotected(fields::TITLE, "Mailbox");
        write(&theirs);
        let document = KeePassRepository::open_with_password(&file, PASSWORD).expect("it opens");
        let id = theirs.iter_all_entries().next().expect("the entry").id();
        let at = self.state.update(cx, |state, cx| {
            state.park_for_test();
            state.remember_for_test(file.clone());
            state.open_for_test(file.clone(), document);
            cx.notify();
            let document = state.document_for_test();
            document
                .change_entry(&id.to_string(), |draft| draft.username = "ours".into())
                .expect("changed");
            let entry = document.database().entry(id).expect("the entry");
            entry.times.last_modification
        });
        let mut entry = theirs.entry_mut(id).expect("the entry");
        crate::keepass::archive(&mut entry);
        entry.set_unprotected(fields::USERNAME, "theirs");
        entry.times.last_modification = at;
        write(&theirs);
        (folder, file)
    }

    /// What the vault is like: any change raises the number.
    fn generation(&self, cx: &mut TestAppContext) -> u64 {
        self.state
            .update(cx, |state, _| state.document_for_test().generation())
    }
}

/// A new master password while another program has changed the same entry. That
/// change does not wait for the answer: it fails, and the page says where to
/// decide first. Then it works.
#[gpui::test]
fn a_new_password_waits_for_no_answer(cx: &mut TestAppContext) {
    const NEW: &str = "harbour quilt seven lantern";
    let app = both(cx);
    let (_folder, file) = app.unlock_one_that_asks(cx);
    app.open(cx, Place::Vault(file.clone()));
    let change = |cx: &mut TestAppContext| {
        let new = zeroize::Zeroizing::new(NEW.to_string());
        let judge = |_: &str, _: &[&str]| Ok::<_, ()>(());
        let begun = app.state.update(cx, |state, cx| {
            state.change_master_password(&file, PASSWORD, new, &[], judge, cx)
        });
        begun.expect("it begins");
        cx.run_until_parked();
        app.state
            .read_with(cx, |state, _| state.password_change(&file))
    };
    let failed = PasswordChange::Failed(SaveTrouble::BothChanged);
    assert_eq!(change(cx), Some(failed));
    assert_eq!(app.overlay(cx), Overlay::None);
    let decide = tr!("vault_settings.new_password.decide");
    assert!(says(cx, &decide) && !says(cx, &tr!("vault_settings.new_password.asks")));

    let answered = app.state.update(cx, |state, cx| {
        let shown = state.open_vault().expect("a vault").id();
        let vault = OpenVaultId::of(shown.session()).expect("a vault");
        let all = state.differences(vault).expect("a question");
        let (thing, stamp) = (all.questions()[0].thing.clone(), all.stamp());
        state.answer_difference(vault, &thing, Side::Local, stamp, cx)
    });
    assert_eq!(answered, Answered::Saves);
    cx.run_until_parked();
    assert!(!says(cx, &decide), "there is nothing to decide any more");
    assert!(matches!(change(cx), Some(PasswordChange::Done { .. })));
    assert!(says(cx, &tr!("vault_settings.new_password.done")));
}

/// "Choose…" brings the vault to the front, and its questions with it.
#[gpui::test]
fn the_settings_lead_to_the_questions(cx: &mut TestAppContext) {
    let app = both(cx);
    let (_folder, file) = app.unlock_one_that_asks(cx);
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    app.state.update(cx, |state, cx| {
        assert!(state.switch_to_unlocked(&path("Work"), cx));
    });
    cx.run_until_parked();
    assert!(app.main_says(cx, "Work"));
    app.open(cx, Place::Vault(file.clone()));
    with(cx, |view, window, cx| {
        view.run(vault_vm::Act::LookAtVersions, &file, window, cx);
    });
    assert!(app.main_is_in_front(cx));
    let heading = tr!("differences.name");
    assert!(app.main_says(cx, "Harbor") && app.main_says(cx, &heading));
    let page = app.main(cx).debug_bounds("fp-answer-0");
    assert!(page.is_some(), "the question is on the page");
}

/// The settings bring another vault to the front while something lies over the
/// one that is there. It goes with its vault.
#[gpui::test]
fn what_lies_over_a_vault_goes_with_it(cx: &mut TestAppContext) {
    let app = both(cx);
    let (_folder, _file) = app.unlock_one_that_asks(cx);
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::NotSaved, cx));
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
    app.open(cx, Place::Vault(path("Work")));
    with(cx, |view, window, cx| {
        view.run(vault_vm::Act::GetIcons, &path("Work"), window, cx);
    });
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.main_says(cx, "Work") && app.main_says(cx, "Mailbox"));
}

/// An entry with something typed in it keeps its vault on the screen until that
/// has its answer (rule 6), and in the list as well.
#[gpui::test]
fn the_form_in_the_main_window_holds_it_up(cx: &mut TestAppContext) {
    use vault_vm::Act;
    let app = both(cx);
    app.state
        .update(cx, |state, _| state.remember_for_test(path("Old")));
    let edits = |cx: &mut TestAppContext| app.main(cx).debug_bounds("fp-edit-bar").is_some();
    let rests = |cx: &mut TestAppContext| cx.executor().advance_clock(QUESTION_RESTS * 2);
    rests(cx);
    for key in ["down", "cmd-e", "x"] {
        app.press_in_main(cx, key);
    }
    assert!(edits(cx));

    app.open(cx, vault("Work"));
    press_on(cx, &Stop::Act(Act::Remove));
    let answer = presses::first_answer(cx);
    see(cx).simulate_click(answer, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(step(cx), None, "somebody said yes");
    assert!(app.is_unlocked(cx, "Work") && edits(cx));
    assert!(says(cx, &tr!("vault_settings.remove.unsaved")));

    let is_asked = |cx: &mut TestAppContext| app.main_says(cx, &tr!("main.edit.discard"));
    let unlocks_the_other = |cx: &mut TestAppContext| {
        app.open(cx, vault("Old"));
        press_on(cx, &Stop::Act(Act::Unlock));
        assert!(app.main_is_in_front(cx));
    };
    unlocks_the_other(cx);
    assert!(is_asked(cx) && app.is_unlocked(cx, "Work"));
    rests(cx);
    app.press_in_main(cx, "escape");
    assert!(edits(cx) && !is_asked(cx));

    unlocks_the_other(cx);
    rests(cx);
    app.press_in_main(cx, "cmd-backspace");
    assert!(!edits(cx));
    let asks_for = app.state.read_with(cx, |state, _| {
        let status = state.vault_status();
        matches!(status, VaultStatus::AwaitingPassword { path: asks, .. } if *asks == path("Old"))
    });
    assert!(asks_for, "it goes on to the vault somebody wanted");
}

/// The dialog of the old window stays while a vault gets its first copy,
/// whichever vault comes to the front. It says which one it is about then.
#[gpui::test]
fn the_connect_dialog_names_a_vault_that_is_not_in_front(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.unlock(cx, "Home");
    let names_it = |cx: &mut TestAppContext| {
        let line = app.main(cx).debug_bounds("connects-another-vault");
        assert_eq!(app.overlay(cx), Overlay::Connect);
        line.is_some()
    };
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::Connect, cx);
        state.begin_connect_flow(cx);
        state.start_icloud_connect(cx);
        // There is no such place. It ends with the next turn.
        state.publish_to_icloud(path("Home"), "/nowhere/Home.kdbx".into(), cx);
    });
    assert!(!names_it(cx));
    app.state.update(cx, |state, cx| {
        assert!(state.switch_to_unlocked(&path("Work"), cx));
    });
    assert!(names_it(cx));
}

/// A sign-in in the old window that did not work is tried again for the same
/// vault, at the same place at Microsoft. Only a new vault goes back to the
/// providers.
#[gpui::test]
fn a_new_sign_in_is_tried_again_for_its_own_vault(cx: &mut TestAppContext) {
    let asked = Rc::new(Cell::new(0));
    let hears = asked.clone();
    let _server = http::fake::serve(move |request| {
        let is_its_own = request.url.contains("/nordhafen.onmicrosoft.com/");
        hears.set(hears.get() + if is_its_own { 1 } else { 100 });
        (400, r#"{"error": "temporarily_unavailable"}"#.into())
    });
    let app = bench(cx);
    let vault = path("Meldet sich neu an");
    app.unlock(cx, "Meldet sich neu an");
    let none = String::new();
    let config = SyncConfig {
        provider: SyncProvider::SharePoint,
        tenant: Some("nordhafen.onmicrosoft.com".into()),
        ..SyncConfig::new_icloud(vault.clone(), vault.clone(), none.clone(), none)
    };
    config::save(&config).expect("on record");
    let failed = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.connect_flow(), Some(ConnectFlow::Failed(_))));
            state.connects_for().map(Path::to_path_buf)
        })
    };
    let press = |cx: &mut TestAppContext| {
        let mut main = app.main(cx);
        let button = main.debug_bounds("connect-again").expect("the button");
        main.simulate_click(button.center(), Modifiers::default());
        cx.run_until_parked();
    };
    app.state
        .update(cx, |state, cx| state.start_sharepoint_reconnect(cx));
    config::delete(&vault).expect("off the record");
    assert_eq!((failed(cx), asked.get()), (Some(vault.clone()), 1));
    press(cx);
    assert_eq!((failed(cx), asked.get()), (Some(vault), 2));

    app.state.update(cx, |state, cx| {
        state.begin_connect_flow(cx);
        state.start_sharepoint_connect(cx);
    });
    assert_eq!((failed(cx), asked.get()), (None, 102));
    press(cx);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(
            state.connect_flow(),
            Some(ConnectFlow::PickProvider)
        ));
    });
    assert_eq!(asked.get(), 102);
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

/// ⌘Q in the settings while an entry in the main window is not saved. Somebody
/// has to see why it does not quit.
#[gpui::test]
fn what_holds_quitting_back_comes_to_the_front(cx: &mut TestAppContext) {
    let app = both(cx);
    unsaved::begin(cx, app.main);
    app.open(cx, None);
    press(cx, "cmd-q");
    assert!(app.main_is_in_front(cx) && unsaved::is_asked_about(cx));
    assert!(!cx.update(actions::quit_from_anywhere), "it still asks");
    cx.run_until_parked();
    unsaved::give_up(cx, app.main);
    assert!(cx.update(actions::quit_from_anywhere));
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
