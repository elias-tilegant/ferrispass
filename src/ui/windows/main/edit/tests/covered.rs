//! The question on leaving while something else lies over the window. Nobody
//! can answer what they cannot see, so the dialog goes when the question
//! comes, and while one covers it no key answers it.

use super::*;
use crate::app::actions;
use crate::update::UpdateInfo;

const NAME: EntryField = EntryField::Title;

/// What can lie over the form in the new window.
fn every_overlay() -> [Overlay; 11] {
    let group_id = String::from("a folder");
    [
        Overlay::Settings,
        Overlay::Connect,
        Overlay::Conflict,
        Overlay::FileConflict,
        Overlay::NotSaved,
        Overlay::VaultSwitcher,
        Overlay::AddVault,
        Overlay::About,
        Overlay::WhatsNew {
            info: UpdateInfo {
                version: "0.9.5".into(),
                notes: String::new(),
                pub_date: None,
                candidate_id: None,
            },
        },
        Overlay::AddGroup {
            parent_group_id: group_id.clone(),
        },
        Overlay::RenameGroup { group_id },
    ]
}

/// Whatever lies over the form, and whichever way somebody wants to leave.
#[gpui::test]
fn the_question_comes_to_the_top(cx: &mut TestAppContext) {
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 6] = [
        ("the lock", |app, cx| app.keys(cx, "cmd-l")),
        ("closing the window", |app, cx| app.keys(cx, "cmd-w")),
        ("the end of the app", |_, cx| {
            assert!(!cx.update(actions::quit_from_anywhere));
        }),
        ("a file from the Finder", |app, cx| {
            app.shell(cx, |shell, window, cx| {
                let file = "/nonexistent/ferrispass-main-window-tests/Club.kdbx";
                shell.open_vault_from_outside(file.into(), window, cx);
            });
        }),
        ("a verb of the settings", |app, cx| {
            app.shell(cx, |shell, _, cx| {
                assert!(shell.draft_keeps_the_vault(|_| panic!("nobody has answered"), cx));
            });
        }),
        ("another entry", |app, cx| {
            let alarm = app.id(cx, "Alarm");
            app.state.update(cx, |state, cx| {
                state.select_entry(alarm.as_str().to_string(), cx);
            });
        }),
    ];
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    for overlay in every_overlay() {
        for (name, way) in ways {
            let what = format!("{name} from {overlay:?}");
            app.open_over(cx, &overlay);
            assert!(!app.asks_to_save(cx), "{what}");
            way(&app, cx);
            cx.run_until_parked();
            assert!(app.asks_to_save(cx), "{what}");
            assert_eq!(app.overlay(cx), Overlay::None, "{what}");
            assert!(app.at(cx, "fp-edit-bar").is_some(), "{what}");
            assert!(app.focus_of(cx, |focus| &focus.keep), "{what}");
            app.answers(cx, "escape");
            assert!(app.is_editing(cx) && !app.asks_to_save(cx), "{what}");
            assert_eq!(app.value(cx, NAME), "MailboxX", "{what}");
        }
    }
}

/// Something comes up over the question. It is still there afterwards, and
/// nobody has answered it, whatever they pressed meanwhile.
#[gpui::test]
fn no_key_answers_what_nobody_sees(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| view.pick(&alarm, window, cx));
    let still_asks = |what: &str, cx: &mut TestAppContext| {
        assert!(app.is_editing(cx) && app.asks_to_save(cx), "{what}");
        assert_eq!(app.value(cx, NAME), "MailboxX", "{what}");
        assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"], "{what}");
    };
    for overlay in [Overlay::About, Overlay::Settings, Overlay::NotSaved] {
        for keys in ["cmd-backspace", "cmd-s", "enter", "space", "escape"] {
            app.open_over(cx, &overlay);
            app.wait(cx, QUESTION_RESTS);
            app.keys(cx, keys);
            app.close_dialog(cx);
            still_asks(&format!("{keys} in {overlay:?}"), cx);
        }
    }

    // It has opened, and no frame has shown it yet.
    for (what, answer) in [
        ("Discard", Answer::Discard),
        ("Save", Answer::Save),
        ("Keep editing", Answer::Keep),
    ] {
        app.wait(cx, QUESTION_RESTS);
        app.with(cx, |view, window, cx| {
            let dialog = Overlay::About;
            view.state
                .update(cx, |state, cx| state.open_overlay(dialog, cx));
            view.answer(answer, None, window, cx);
        });
        app.close_dialog(cx);
        still_asks(what, cx);
    }
}

impl App {
    fn open_over(&self, cx: &mut TestAppContext, overlay: &Overlay) {
        self.state
            .update(cx, |state, cx| state.open_overlay(overlay.clone(), cx));
        cx.run_until_parked();
    }
}
