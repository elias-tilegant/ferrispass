//! What is left of the old window in the new one.

use std::collections::BTreeSet;
use std::path::Path;

use gpui::TestAppContext;

use super::command_tests::{LEFT_OUT, overlays};
use super::lock_tests::{bench, document, lock_over_a_save_that_fails, shell, vault};
use super::*;
use crate::app::VaultStatus;
use crate::tr;
use crate::ui::ds::components::probe;
use crate::ui::screens::drawn;
use crate::ui::vm::start::no_vault;
use crate::ui::windows::main::tests::{consultant, open};

/// Connecting lies over the old window and not over the new one. Whoever asks
/// only whether there is a dialog forgets that, and the keyboard goes where
/// nothing is drawn.
#[test]
fn one_place_knows_what_lies_over_the_window() {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui");
    let mut files = Vec::new();
    for folder in ["legacy/shell", "windows"] {
        probe::rust_files(&ui.join(folder), &mut files);
    }
    let mut asks = Vec::new();
    for file in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if name.ends_with("tests.rs") || file.components().any(|it| it.as_os_str() == "tests") {
            continue;
        }
        let code = std::fs::read_to_string(&file).expect("a source file");
        let code: String = code.split_whitespace().collect();
        let times = code.matches("overlay().is_active()").count();
        asks.extend(vec![name.into_owned(); times]);
    }
    // The window would ask for a vault by itself, and that ends every wait.
    assert_eq!(asks, ["lock_screen.rs"]);
}

/// Each has a page of its own that is on its way.
const STILL_THERE: [&str; 2] = ["conflict", "file_conflict"];

const OLD: [&str; 12] = [
    "about",
    "add_entry",
    "add_group",
    "add_vault",
    "clipboard_pill",
    "conflict",
    "connect",
    "file_conflict",
    "settings",
    "vault",
    "welcome",
    "whats_new",
];

/// What the window can be about.
#[derive(Clone, Copy, Debug)]
enum Shows {
    Nothing,
    NoVaultFile,
    Locked,
    Opening,
    Open,
    LockThatWaits,
}

impl Shows {
    fn is(self, status: &VaultStatus) -> bool {
        match self {
            Self::Nothing => matches!(status, VaultStatus::Empty),
            Self::NoVaultFile => matches!(status, VaultStatus::Error { .. }),
            Self::Locked => matches!(status, VaultStatus::AwaitingPassword { .. }),
            Self::Opening => matches!(status, VaultStatus::Opening { .. }),
            Self::Open => matches!(status, VaultStatus::Open { .. }),
            Self::LockThatWaits => matches!(status, VaultStatus::LockedPendingSave),
        }
    }
}

/// Into the pasteboard of the test.
fn copy_that_is_cleared(cx: &mut App) {
    ClipboardService::handle(cx).update(cx, |service, cx| {
        let clear_after = Some(Duration::from_secs(60));
        service
            .write_secret(Zeroizing::new("hunter2".into()), clear_after, cx)
            .expect("the fake takes every copy")
    });
}

/// The old screens that show in a window, whatever it is about, with every
/// dialog over it, and while a copy waits to be cleared.
fn old_screens(is_new: bool, cx: &mut TestAppContext) -> BTreeSet<&'static str> {
    let app = bench(cx);
    let main = app.open_window(cx);
    let root = app.state.update(cx, |state, _| {
        state.remember_for_test(vault("Work"));
        let vault = state.open_vault().expect("an open vault");
        vault.snapshot().root.id.clone()
    });
    if is_new {
        shell(main, cx, |shell, window, cx| {
            shell.use_new_main_view(window, cx);
        });
    }
    let mut overlays = overlays("entry-Work".into(), root);
    overlays.push(Overlay::News(crate::news::About::Running));
    drawn::take();
    let mut seen = BTreeSet::new();
    let mut look = |cx: &mut TestAppContext, what: String| {
        cx.run_until_parked();
        cx.update(copy_that_is_cleared);
        main.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        let drawn = drawn::take();
        if is_new {
            let old = drawn.iter().filter(|name| !STILL_THERE.contains(name));
            assert_eq!(old.count(), 0, "{what}: {drawn:?}");
        }
        seen.extend(drawn);
    };
    // The lock that waits comes last: nothing leads out of it.
    for about in [
        Shows::Open,
        Shows::Locked,
        Shows::Opening,
        Shows::Nothing,
        Shows::NoVaultFile,
        Shows::LockThatWaits,
    ] {
        for overlay in &overlays {
            // Or it goes back to the lock screen of the vault before.
            shell(main, cx, |shell, _, _| shell.leave_lock_screen());
            app.state.update(cx, |state, cx| {
                if matches!(state.vault_status(), VaultStatus::LockedPendingSave) {
                    return;
                }
                let _ = state.lock_vault(cx);
                state.remove_recent(&vault("Work"), cx);
                match about {
                    Shows::Nothing => {}
                    Shows::NoVaultFile => state.fail_vault_selection(None, "no vault", cx),
                    Shows::Locked => state.request_password(vault("Work"), cx),
                    Shows::Opening => state.begin_open(vault("Work"), cx),
                    Shows::Open | Shows::LockThatWaits => {
                        state.open_for_test(vault("Work"), document());
                    }
                }
                cx.notify();
            });
            let waits = |cx: &TestAppContext| {
                app.state.read_with(cx, |state, _| {
                    matches!(state.vault_status(), VaultStatus::LockedPendingSave)
                })
            };
            if matches!(about, Shows::LockThatWaits) && !waits(cx) {
                lock_over_a_save_that_fails(&app, cx);
            }
            cx.run_until_parked();
            app.state.read_with(cx, |state, _| {
                assert!(about.is(state.vault_status()), "{about:?}")
            });
            app.state
                .update(cx, |state, cx| state.open_overlay(overlay.clone(), cx));
            look(cx, format!("{about:?} under {overlay:?}"));
            app.state.update(cx, |state, cx| {
                state.close_overlay(cx);
            });
            look(cx, format!("{about:?} after {overlay:?}"));
        }
    }
    seen
}

#[gpui::test]
fn the_new_window_draws_nothing_of_the_old_one(cx: &mut TestAppContext) {
    let seen = old_screens(true, cx);
    assert_eq!(seen, BTreeSet::from(STILL_THERE), "or strike it out above");
}

/// Or the test above would look for something that nobody notes.
#[gpui::test]
fn the_old_window_draws_all_of_it(cx: &mut TestAppContext) {
    assert_eq!(old_screens(false, cx), BTreeSet::from(OLD));
}

/// What still says something in the corner of the window: Auto-Type, which
/// somebody has started in another program.
const IN_THE_CORNER: [&str; 1] = ["PerformAutoTypeForSelected"];

/// The new window says in place what became of a command, or keeps it on the
/// slip. Nothing comes up in its corner.
#[gpui::test]
fn no_command_leaves_a_toast(cx: &mut TestAppContext) {
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = open(cx, consultant());
    let mut in_the_corner = BTreeSet::new();
    for state in ["nothing selected", "an entry", "under a dialog", "locked"] {
        let begin = |cx: &mut TestAppContext| {
            app.close_dialog(cx);
            app.leave_the_editor(cx);
            match state {
                "an entry" => {
                    // One of the commands has put it into the trash.
                    app.state.update(cx, |state, cx| {
                        let snapshot = state.open_vault().expect("an open vault").snapshot();
                        let mut trashed = snapshot.trashed_entries().into_iter();
                        let entry = trashed.find(|entry| entry.title == "Mailbox");
                        if let Some(id) = entry.map(|entry| entry.id.clone()) {
                            state.restore_entry(&id, cx).expect("it comes back");
                        }
                    });
                    app.pick(cx, "Mailbox");
                }
                "under a dialog" => app.open_dialog(cx),
                _ => {}
            }
        };
        if state == "locked" {
            app.close_dialog(cx);
            cx.dispatch_action(app.window, LockVault);
            cx.run_until_parked();
        }
        begin(cx);
        let commands = (app.window)
            .update(cx, |_, window, cx| window.available_actions(cx))
            .expect("the window");
        for command in commands {
            let Some(name) = command.name().strip_prefix("ferrispass::") else {
                continue;
            };
            if LEFT_OUT.iter().any(|(left_out, _)| *left_out == name) {
                continue;
            }
            begin(cx);
            app.dispatch(cx, &*command);
            let toasts = (app.window)
                .update(cx, |_, window, cx| {
                    let there = window.notifications(cx).len();
                    window.clear_notifications(cx);
                    there
                })
                .unwrap();
            if IN_THE_CORNER.contains(&name) {
                // It counts down first, and says once more what became of it.
                app.wait(cx, Duration::from_secs(10));
                app.see(cx)
                    .update(|window, cx| window.clear_notifications(cx));
                in_the_corner.extend((toasts > 0).then(|| name.to_owned()));
            } else {
                assert_eq!(toasts, 0, "{name} with {state}");
            }
        }
    }
    assert_eq!(
        in_the_corner,
        BTreeSet::from(IN_THE_CORNER.map(String::from))
    );
}

/// The old window says both in its corner.
#[gpui::test]
fn what_everybody_sees_is_not_said(cx: &mut TestAppContext) {
    use crate::autotype::{ForegroundInfo, Outcome};
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = open(cx, consultant());
    let foreground = ForegroundInfo {
        pid: 0,
        app_name: "Safari".into(),
        window_title: "Mail".into(),
        browser: true,
    };
    let toasts_after = |outcome: Option<Outcome>, cx: &mut TestAppContext| {
        shell(app.window, cx, |shell, window, cx| {
            window.clear_notifications(cx);
            match outcome {
                Some(outcome) => shell.notify_auto_type_outcome(outcome, &foreground, window, cx),
                None => shell.on_action_toggle_theme(&ToggleTheme, window, cx),
            }
            window.notifications(cx).len()
        })
    };
    let entry_title = "Mailbox".to_owned();
    assert_eq!(toasts_after(None, cx), 0);
    assert_eq!(toasts_after(Some(Outcome::Typed { entry_title }), cx), 0);
    assert_eq!(toasts_after(Some(Outcome::NoPassword), cx), 1);
}

/// A page that somebody decides something on stays, and nobody would see an
/// answer behind it. So it waits on the slip.
#[gpui::test]
fn an_answer_about_a_file_waits_for_what_is_decided(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let words = no_vault("Foto.png");
    let brings = |cx: &mut TestAppContext| {
        shell(app.window, cx, |shell, window, cx| {
            shell.open_vault_from_outside("/nonexistent/Foto.png".into(), window, cx);
        });
        cx.run_until_parked();
        app.state.update(cx, |state, cx| {
            let notice = state.notice().map(|(notice, _)| notice.clone());
            if let Some(notice) = &notice {
                state.close_notice(notice.number, cx);
            }
            notice.map(|notice| notice.text)
        })
    };
    for overlay in [Overlay::Conflict, Overlay::FileConflict] {
        app.state
            .update(cx, |state, cx| state.open_overlay(overlay.clone(), cx));
        cx.run_until_parked();
        assert_eq!(brings(cx).as_ref(), Some(&words), "{overlay:?}");
        assert_eq!(app.overlay(cx), overlay);
    }
    // The list only offers something, and the answer stands where answers do.
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::VaultSwitcher, cx);
    });
    assert_eq!(brings(cx), None);
    assert_eq!(app.overlay(cx), Overlay::None);
}

/// macOS shows this word on the button of its dialog.
#[gpui::test]
fn the_file_dialog_has_a_word_on_its_button(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.dispatch(cx, &OpenVault);
    cx.simulate_path_prompt_response(|options| {
        assert_eq!(options.prompt, Some(tr!("start.existing.open")));
        None
    });
}

/// The menu bar has these commands on the lock screen as well.
#[gpui::test]
fn a_command_for_an_entry_says_that_the_vault_is_locked(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    cx.dispatch_action(app.window, LockVault);
    cx.run_until_parked();
    let commands: [&dyn gpui::Action; 3] = [&CopyCode, &DeleteEntry, &PerformAutoTypeForSelected];
    for command in commands {
        shell(app.window, cx, |shell, window, cx| {
            shell.tell("something else", window, cx)
        });
        app.dispatch(cx, command);
        let said = shell(app.window, cx, |shell, _, _| {
            shell.answer_on_the_lock_screen()
        });
        assert_eq!(said, Some(tr!("typing.unlock_first")), "{command:?}");
    }
}
