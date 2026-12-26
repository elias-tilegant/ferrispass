//! What the shell and the view in it say, and where.

use std::path::Path;

use gpui::TestAppContext;

use super::lock_tests::shell;
use super::*;
use crate::app::settings::ThemeChoice;
use crate::tr;
use crate::ui::ds::components::probe;
use crate::ui::vm::lock::{Ask, Stage};
use crate::ui::vm::settings::general::choose_theme;
use crate::ui::vm::start::no_vault;
use crate::ui::windows::hud;
use crate::ui::windows::main::tests::{consultant, open, unsaved, window_says};

/// Connecting has a window of its own and lies over no other. Whoever asks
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

/// Somebody has seen it type.
#[gpui::test]
fn what_everybody_sees_is_not_said(cx: &mut TestAppContext) {
    use crate::autotype::{ForegroundInfo, Outcome};
    let app = open(cx, consultant());
    let foreground = ForegroundInfo {
        pid: 0,
        app_name: "Safari".into(),
        window_title: "Mail".into(),
        browser: true,
    };
    let says_after = |outcome: Outcome, cx: &mut TestAppContext| {
        shell(app.window, cx, |shell, window, cx| {
            assert!(window.is_window_active(), "or the display says it");
            let run = hud::begin(cx);
            shell.notify_auto_type_outcome(run, outcome, &foreground, window, cx)
        });
        cx.run_until_parked();
        let [answer, slip] = window_says(cx);
        answer.or(slip)
    };
    let entry_title = "Mailbox".to_owned();
    assert_eq!(says_after(Outcome::Typed { entry_title }, cx), None);
    assert!(says_after(Outcome::NoPassword, cx).is_some());
}

/// Two of the three choices look the same, so nobody sees every change.
#[gpui::test]
fn a_change_of_the_look_says_which_one_it_is(cx: &mut TestAppContext) {
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = open(cx, consultant());
    for on_the_lock_screen in [false, true] {
        if on_the_lock_screen {
            app.lock(cx);
        }
        for look in ["Light", "Dark", "System"] {
            app.keys(cx, "cmd-shift-d");
            let words = format!("Appearance: {look}");
            assert_eq!(window_says(cx), [Some(words.into()), None]);
        }
        // Chosen in the settings, so the words are no longer true.
        cx.update(|cx| choose_theme(ThemeChoice::Dark, cx));
        cx.run_until_parked();
        assert_eq!(window_says(cx), [None, None]);
        cx.update(|cx| choose_theme(ThemeChoice::System, cx));
    }
}

/// While the form that is open asks what is to become of it, no other opens.
/// Until one does, the first start goes on waiting for its file.
#[gpui::test]
fn a_new_entry_that_has_to_wait_ends_nothing_else(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    unsaved::begin(cx, app.window);
    let waits = Overlay::Connect;
    app.state
        .update(cx, |state, cx| state.open_overlay(waits.clone(), cx));
    cx.run_until_parked();
    shell(app.window, cx, |shell, window, cx| {
        shell.new_entry_in_the_view(false, window, cx)
    });
    cx.run_until_parked();
    assert!(unsaved::is_asked_about(cx));
    assert_eq!(app.overlay(cx), waits);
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
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::NotSaved, cx));
    cx.run_until_parked();
    assert_eq!(brings(cx).as_ref(), Some(&words));
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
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
    let commands: [&dyn gpui::Action; 5] = [
        &CopyCode,
        &DeleteEntry,
        &PerformAutoTypeForSelected,
        &NewEntry,
        &GeneratePassword,
    ];
    for command in commands {
        shell(app.window, cx, |shell, _, cx| {
            shell.tell("something else", cx)
        });
        app.dispatch(cx, command);
        let said = shell(app.window, cx, |shell, _, _| {
            shell.answer_on_the_lock_screen()
        });
        assert_eq!(said, Some(tr!("typing.unlock_first")), "{command:?}");
    }
}

/// The list of the vaults only offers something, and over the lock screen an answer
/// would stand behind it.
#[gpui::test]
fn the_list_of_the_vaults_makes_room_for_an_answer(cx: &mut TestAppContext) {
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = open(cx, consultant());
    app.lock(cx);
    let unlock_first = tr!("typing.unlock_first");
    // macOS is light in a test, so nobody sees this change.
    let light = SharedString::from("Appearance: Light");
    let commands: [(&dyn gpui::Action, &SharedString); 4] = [
        (&NewEntry, &unlock_first),
        (&GeneratePassword, &unlock_first),
        (&CopyCode, &unlock_first),
        (&ToggleTheme, &light),
    ];
    for (command, words) in commands {
        let name = command.name();
        app.open_dialog(cx);
        assert!(app.at(cx, "vault-switcher").is_some(), "{name}");
        app.dispatch(cx, command);
        assert!(app.at(cx, "vault-switcher").is_none(), "{name}");
        let screen = shell(app.window, cx, |shell, window, cx| {
            shell.lock_screen(window, cx).expect("the lock screen")
        });
        let (Stage::Ask(Ask { error, .. }) | Stage::Unusable { error, .. }) = screen.stage else {
            panic!("{name}: the screen has no place for it");
        };
        assert_eq!(error.as_ref(), Some(words), "{name}");
    }
    // Dark can be seen, and nobody closes a list for that.
    app.open_dialog(cx);
    app.dispatch(cx, &ToggleTheme);
    assert!(app.at(cx, "vault-switcher").is_some());
    assert_eq!(window_says(cx), [None, None]);
}
