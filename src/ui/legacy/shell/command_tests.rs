//! A command that is about an entry does nothing while a dialog hides which
//! one that is, whatever command it is and whoever adds the next one.
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

use gpui::TestAppContext;

use super::*;
use crate::app::{VaultStatus, with_shared_shell};
use crate::ui::windows::main::tests::{App as Opened, consultant, open};
use crate::update::UpdateInfo;

thread_local! {
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

/// A handler wanted to know which entry is selected.
pub(super) fn note_the_entry_was_asked_for() {
    ASKED.set(ASKED.get() + 1);
}

/// The commands the test does not run, and why it need not: none of them
/// knows an entry. A new command is not in here, so it is run.
pub(super) const LEFT_OUT: [(&str, &str); 19] = [
    ("OpenVault", "a dialog of macOS"),
    ("OpenConnect", "the network"),
    ("OpenReconnect", "the network"),
    ("AddSharePointVault", "the network"),
    ("InstallUpdate", "the network"),
    ("RestartToUpdate", "ends the app"),
    ("InstallTerminalCommand", "macOS asks for a password"),
    ("DownloadFavicons", "the network"),
    ("SyncNow", "the network"),
    ("SaveVault", "writes a file"),
    ("ForgetBiometric", "the keychain"),
    ("SubmitBiometricUnlock", "the keychain"),
    ("LockVault", "closes the vault"),
    ("Quit", "ends the app"),
    ("CloseWindow", "hides the window"),
    ("MinimizeWindow", "hides the window"),
    ("ShowWindow", "brings the window back"),
    ("ToggleTheme", "a setting"),
    (
        "PerformAutoType",
        "types the entry that fits another app's window",
    ),
];

/// What an entry command would change: every entry with where it is and what
/// it is called, and what was copied.
#[derive(Debug, PartialEq)]
struct Entries(Vec<(String, String, bool, bool)>, Option<String>);

fn entries(app: &Opened, cx: &mut TestAppContext) -> Entries {
    let mut all = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let snapshot = vault.snapshot();
        let live = snapshot.live_entries().into_iter();
        live.chain(snapshot.trashed_entries())
            .map(|entry| {
                let (id, title) = (entry.id.clone(), entry.title.clone());
                (id, title, entry.starred, entry.in_recycle_bin)
            })
            .collect::<Vec<_>>()
    });
    all.sort();
    Entries(all, app.copied())
}

/// The old code has the mailbox selected, and NHQ 100 is on the screen.
fn open_with_another_one_selected(cx: &mut TestAppContext) -> Opened {
    let app = open(cx, consultant());
    let other = app.id(cx, "Mailbox");
    app.state
        .update(cx, |state, cx| state.select_entry(other.as_str(), cx));
    cx.run_until_parked();
    app.pick(cx, "NHQ 100");
    app
}

#[gpui::test]
fn no_command_acts_on_an_entry_under_a_dialog(cx: &mut TestAppContext) {
    let app = open_with_another_one_selected(cx);
    app.open_dialog(cx);
    let commands = app
        .window
        .update(cx, |_, window, cx| window.available_actions(cx))
        .expect("the window");
    let before = entries(&app, cx);
    let mut left_out: BTreeSet<_> = LEFT_OUT.iter().map(|(name, _)| *name).collect();
    let mut ran = BTreeSet::new();
    for command in commands {
        let Some(name) = command.name().strip_prefix("ferrispass::") else {
            continue;
        };
        if left_out.remove(name) || LEFT_OUT.iter().any(|(left_out, _)| *left_out == name) {
            continue;
        }
        app.close_dialog(cx);
        app.open_dialog(cx);
        ASKED.set(0);
        app.dispatch(cx, &*command);
        assert_eq!(ASKED.get(), 0, "{name} looks up the entry nobody sees");
        assert_eq!(entries(&app, cx), before, "{name}");
        let overlay = app.overlay(cx);
        let old_editor = matches!(overlay, Overlay::AddEntry | Overlay::EditEntry { .. });
        assert!(!old_editor, "{name}");
        // A new entry can be begun from everywhere. The one under the dialog
        // is not edited.
        let edits = app.is_editing(cx);
        assert!(
            !edits || ["NewEntry", "GeneratePassword"].contains(&name),
            "{name}"
        );
        app.leave_the_editor(cx);
        if name == "OpenWhatsNew" {
            // The dialog made room for its page. That hides the entry too, and
            // the commands after it are to meet the dialog alone.
            app.keys(cx, "escape");
        }
        ran.insert(name.to_string());
    }
    for name in [
        "CopyUsername",
        "CopyUsernameFormerKey",
        "CopyUrl",
        "CopyPassword",
        "CopyCode",
        "EditEntry",
        "DeleteEntry",
        "DuplicateEntry",
        "MoveEntryToGroup",
        "PerformAutoTypeForSelected",
    ] {
        assert!(ran.contains(name), "{name} was not run: {ran:?}");
    }
    assert!(left_out.is_empty(), "no longer a command: {left_out:?}");

    // Without the dialog the same commands reach the entry on the screen.
    app.close_dialog(cx);
    app.dispatch(cx, &DeleteEntry);
    assert_ne!(entries(&app, cx), before);
}

/// The root of the window gets its commands in one place, where each says
/// what it is about.
#[test]
fn the_root_gets_its_commands_in_one_place() {
    let shell = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui/legacy/shell");
    let mut handling = Vec::new();
    let mut folders = vec![std::path::PathBuf::from(shell)];
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).expect("a folder of the shell") {
            let path = file.expect("a file").path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let source = std::fs::read_to_string(&path).expect("a source file");
            if !name.ends_with("tests.rs") && source.contains(".on_action(") {
                handling.push(name.into_owned());
            }
        }
    }
    assert_eq!(handling, ["commands.rs"]);
}

fn every_overlay(app: &Opened, cx: &mut TestAppContext) -> Vec<Overlay> {
    let entry_id = app.id(cx, "NHQ 100").as_str().to_string();
    let root = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        vault.snapshot().root.id.clone()
    });
    overlays(entry_id, root)
}

pub(super) fn overlays(entry_id: String, root: String) -> Vec<Overlay> {
    vec![
        Overlay::None,
        Overlay::Connect,
        Overlay::Settings,
        Overlay::AddEntry,
        Overlay::EditEntry { entry_id },
        Overlay::AddGroup {
            parent_group_id: root.clone(),
        },
        Overlay::RenameGroup { group_id: root },
        Overlay::Conflict,
        Overlay::FileConflict,
        Overlay::NotSaved,
        Overlay::VaultSwitcher,
        Overlay::AddVault,
        Overlay::WhatsNew {
            info: UpdateInfo {
                version: "0.9.5".into(),
                notes: String::new(),
                pub_date: None,
                candidate_id: None,
                news: Vec::new(),
            },
        },
        Overlay::About,
    ]
}

/// Whether the shell gives the window's commands to the new view, and whether
/// the view thinks that it shows. They look at different things and must come
/// to the same answer.
fn both_say(app: &Opened, cx: &mut TestAppContext) -> (bool, bool) {
    let shell = app
        .window
        .update(cx, |_, window, cx| {
            with_shared_shell(cx, |shell, cx| shell.shown_main_view(window, cx).is_some())
        })
        .expect("the window")
        .expect("its shell");
    (shell, app.view.read_with(cx, |view, _| view.is_shown()))
}

#[gpui::test]
fn the_shell_and_the_view_agree_on_whether_it_shows(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    for overlay in every_overlay(&app, cx) {
        let name = format!("{overlay:?}");
        app.state
            .update(cx, |state, cx| state.open_overlay(overlay, cx));
        cx.run_until_parked();
        // A dialog of the old window goes at once.
        let shows = !app.overlay(cx).is_active();
        assert_eq!(both_say(&app, cx), (shows, shows), "{name}");
        app.close_dialog(cx);
    }
    app.lock(cx);
    assert_eq!(both_say(&app, cx), (false, false), "the lock screen");
    app.state.update(cx, |state, _| {
        assert!(!matches!(state.vault_status(), VaultStatus::Open { .. }));
    });
}

/// Return is bound for the whole window, and the binding comes before the
/// element with the keyboard. In a dialog the shell lets it go on to that
/// element, once for each time the key goes down. A field has taken it
/// already.
#[gpui::test]
fn return_in_a_dialog_goes_on_to_what_has_the_keyboard(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let went_on = Rc::new(Cell::new(0));
    let count = went_on.clone();
    // The app itself hears a command that nobody in the window stopped.
    cx.update(|cx| {
        cx.on_action(move |_: &SubmitPassword, _| count.set(count.get() + 1));
    });

    app.open_dialog(cx);
    app.hold(cx, "enter", 3);
    assert_eq!(went_on.take(), 1);

    app.close_dialog(cx);
    app.keys(cx, "cmd-o");
    assert_eq!(app.overlay(cx), Overlay::VaultSwitcher);
    app.tap(cx, "enter");
    assert_eq!(went_on.take(), 0, "the field of the dialog has it");
}
