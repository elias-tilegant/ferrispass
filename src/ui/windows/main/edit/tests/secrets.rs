//! What is hidden, and what is typed over it.

use gpui::EntityInputHandler as _;

use super::super::lists::OwnVerb;
use super::*;
use crate::platform::minimized;
use crate::ui::vm::main::SHOWN_BY_BUTTON;

const PASSWORD: EntryField = EntryField::Password;

impl App {
    pub(super) fn eye(&self, cx: &mut TestAppContext, key: impl Into<Key>) {
        let key = key.into();
        self.with(cx, |view, window, cx| view.toggle_eye(&key, window, cx));
    }

    /// Runs `f` on the input of a field, as macOS does while two keys make a
    /// letter.
    pub(super) fn compose(
        &self,
        cx: &mut TestAppContext,
        key: impl Into<Key>,
        f: impl FnOnce(&mut InputState, &mut Window, &mut Context<InputState>),
    ) {
        let key = key.into();
        let state = self.form(cx, |form| form.at(&key).and_then(|it| it.line()).cloned());
        let state = state.expect("a line");
        self.window
            .update(cx, |_, window, cx| {
                state.update(cx, |state, cx| f(state, window, cx));
            })
            .expect("the window");
        cx.run_until_parked();
    }
}

/// The input of a password is empty until somebody types, and whoever only
/// passes through changes nothing.
#[gpui::test]
fn a_password_is_not_in_its_input(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    assert_eq!(app.input(cx, PASSWORD), "");
    app.go(cx, PASSWORD);
    assert_eq!(app.input(cx, PASSWORD), "");
    assert!(app.is_masked(cx, PASSWORD));
    app.keys(cx, "enter shift-tab tab");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank");
    assert!(app.form(cx, |form| form.changes().is_empty()));

    app.go(cx, PASSWORD);
    app.typed(cx, "new");
    assert_eq!(app.value(cx, PASSWORD), "new");
    assert!(app.is_masked(cx, PASSWORD));
    app.go(cx, EntryField::Notes);
    assert_eq!(app.input(cx, PASSWORD), "", "it is out of the input again");
    assert_eq!(app.value(cx, PASSWORD), "new");
}

/// An input hears with the next frame that it has the keyboard. Whoever is out
/// of the field again by then was never in it, and the secret goes all the
/// same.
#[gpui::test]
fn a_secret_does_not_stay_behind_in_passing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.eye(cx, PASSWORD);
    app.with(cx, |view, window, cx| {
        view.go_to_field(&PASSWORD.into(), window, cx);
        view.go_to_field(&Editor::name(), window, cx);
    });
    assert!(app.input(cx, PASSWORD).is_empty());
    assert!(app.form(cx, |form| form.changes().is_empty()));

    // The first half of a letter is not lost either.
    app.with(cx, |view, window, cx| {
        view.go_to_field(&PASSWORD.into(), window, cx);
        let editor = view.editor.as_ref().expect("the form");
        let line = editor.at(&PASSWORD.into()).and_then(|field| field.line());
        line.expect("a line").clone().update(cx, |state, cx| {
            state.replace_and_mark_text_in_range(None, "^", None, window, cx);
        });
        view.go_to_field(&Editor::name(), window, cx);
    });
    assert!(app.input(cx, PASSWORD).is_empty());
    assert_eq!(app.value(cx, PASSWORD), "pw-mail^");
    assert_eq!(app.form(cx, |form| form.changes().len()), 1);
}

/// With the eye open somebody can change what is there. It is hidden again
/// after a while, but not while they are at it.
#[gpui::test]
fn the_eye_opens_a_password_for_a_change(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.eye(cx, PASSWORD);
    assert_eq!(app.input(cx, PASSWORD), "pw-bank");
    assert!(!app.is_masked(cx, PASSWORD));
    app.typed(cx, "7");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank7");
    app.wait(cx, SHOWN_BY_BUTTON * 3);
    assert!(!app.is_masked(cx, PASSWORD), "somebody is at it");
    // The cursor stays where it is when the eye closes and opens.
    app.keys(cx, "left");
    app.eye(cx, PASSWORD);
    app.eye(cx, PASSWORD);
    app.typed(cx, "x");
    assert_eq!(app.value(cx, PASSWORD), "pw-bankx7");
    app.go(cx, EntryField::Notes);
    assert_eq!(app.input(cx, PASSWORD), "");
    app.wait(cx, SHOWN_BY_BUTTON);
    assert!(app.form(cx, |form| form.shown.is_none()));
}

/// Nothing is copied out of a secret, whether it shows or not.
#[gpui::test]
fn a_secret_is_not_copied_from_its_input(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.typed(cx, "new");
    for _ in 0..2 {
        app.keys(cx, "cmd-a cmd-c cmd-x");
        assert_eq!(app.copied(), None);
        assert!(cx.read_from_clipboard().is_none());
        assert_eq!(app.value(cx, PASSWORD), "new");
        app.eye(cx, PASSWORD);
    }
    app.go(cx, EntryField::Username);
    app.keys(cx, "cmd-a cmd-c");
    let copied = cx.read_from_clipboard().and_then(|copied| copied.text());
    assert_eq!(copied.as_deref(), Some("4711"), "a user is no secret");
}

/// Another window in front, or a dialog over this one: nothing shows.
#[gpui::test]
fn nothing_shows_behind_another_window(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.eye(cx, PASSWORD);
    app.open_dialog(cx);
    assert!(app.form(cx, |form| form.shown.is_none()));
    app.close_dialog(cx);
    app.go(cx, PASSWORD);
    app.typed(cx, "new");
    app.eye(cx, PASSWORD);
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(app.form(cx, |form| form.shown.is_none()));
    assert_eq!(app.value(cx, PASSWORD), "new");
}

/// On a German keyboard an accent is a key of its own that waits for the next
/// one. Over a hidden password it replaces it as every other letter does, and
/// one that waits in vain is not lost.
#[gpui::test]
fn an_accent_replaces_a_hidden_password(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.compose(cx, PASSWORD, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "\u{b4}", None, window, cx);
    });
    assert!(app.is_masked(cx, PASSWORD), "it is under a dot at once");
    app.compose(cx, PASSWORD, |state, window, cx| {
        state.replace_text_in_range(None, "\u{e9}", window, cx);
    });
    assert_eq!(app.value(cx, PASSWORD), "\u{e9}");
    app.typed(cx, "x");
    assert_eq!(app.value(cx, PASSWORD), "\u{e9}x");

    for leave in ["the next field", "the save"] {
        app.go(cx, EntryField::Notes);
        app.go(cx, PASSWORD);
        app.compose(cx, PASSWORD, |state, window, cx| {
            state.replace_and_mark_text_in_range(None, "^", None, window, cx);
        });
        if leave == "the save" {
            app.keys(cx, "cmd-s");
        } else {
            app.go(cx, EntryField::Notes);
        }
        assert_eq!(app.value(cx, PASSWORD), "^", "{leave}");
    }
}

/// ⌘Z takes back what was typed over a hidden password, and with the last
/// letter the old one is there again.
#[gpui::test]
fn undo_brings_a_hidden_password_back(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.typed(cx, "new");
    app.keys(cx, "cmd-z cmd-z cmd-z cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank");
    assert!(app.form(cx, |form| form.changes().is_empty()));
}

/// Only what was typed is taken back. Somebody types the password that was
/// there anyway, and with the save another one comes from elsewhere. That one
/// stays.
#[gpui::test]
fn undo_leaves_the_value_from_elsewhere(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let was = app.value(cx, PASSWORD);
    app.go(cx, PASSWORD);
    app.typed(cx, &was);
    assert_eq!(app.value(cx, PASSWORD), was);
    app.edit(cx, &key, |mine| {
        mine.password = "elsewhere".to_string().into();
    });
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Save, None, window, cx);
        view.editor.as_mut().expect("open").touched = true;
    });
    assert!(app.cursor_is_in(cx, PASSWORD));
    assert_eq!(app.value(cx, PASSWORD), "elsewhere");
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "elsewhere");
}

/// Nobody deletes a letter of what they do not see: all of it goes, and ⌘Z
/// brings it back.
#[gpui::test]
fn deleting_a_hidden_password_takes_all_of_it(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.keys(cx, "backspace");
    assert_eq!(app.value(cx, PASSWORD), "");
    assert_eq!(app.form(cx, |form| form.changes().len()), 1);
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank");
}

/// Several throws of the die are one step back.
#[gpui::test]
fn undo_takes_the_throws_of_the_die_back(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    for _ in 0..3 {
        app.with(cx, |view, window, cx| view.roll(window, cx));
        assert!(app.focus_of(cx, |focus| &focus.die), "Return throws again");
        assert!(app.form(cx, |form| form.shown.is_none()));
        assert_ne!(app.value(cx, PASSWORD), "pw-bank");
    }
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank");
    assert!(app.form(cx, |form| form.changes().is_empty()));

    // What was typed after it is taken back first.
    app.with(cx, |view, window, cx| view.roll(window, cx));
    let rolled = app.value(cx, PASSWORD);
    app.go(cx, EntryField::Username);
    app.typed(cx, "5");
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, EntryField::Username), "4711");
    assert_eq!(app.value(cx, PASSWORD), rolled);
}

/// The key for one-time codes can be seen while it is typed. Once somebody
/// leaves it, it goes under dots, also when it is not right yet. Then its eye
/// opens it for a change.
#[gpui::test]
fn a_key_for_codes_is_hidden_once_somebody_left_it(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(crate::app::editor::Addition::OneTimeCode, window, cx);
    });
    let code = EntryField::OneTimeCode;
    assert!(app.cursor_is_in(cx, code.clone()));
    app.typed(cx, "482913");
    assert!(!app.is_masked(cx, code.clone()));
    app.keys(cx, "cmd-a cmd-c cmd-x");
    assert!(cx.read_from_clipboard().is_none(), "no copy of it stays");
    assert_eq!(app.input(cx, code.clone()), "482913");
    assert!(app.form(cx, |form| form.judged.is_empty()), "not yet");
    app.go(cx, EntryField::Notes);
    let judged = |form: &Editor| form.judged.contains(&EntryField::OneTimeCode.into());
    assert!(app.form(cx, judged), "a code is no key");
    assert_eq!(app.input(cx, code.clone()), "");
    assert!(app.is_masked(cx, code.clone()));
    let shows = |form: &Editor| form.shows(&EntryField::OneTimeCode.into());
    assert!(!app.form(cx, shows), "nobody has opened its eye");

    app.eye(cx, code.clone());
    app.go(cx, code.clone());
    assert_eq!(app.input(cx, code.clone()), "482913", "it can be put right");
    app.keys(cx, "cmd-a");
    app.typed(cx, "JBSWY3DPEHPK3PXP");
    assert!(!app.form(cx, judged), "it is right with the last letter");
    app.go(cx, EntryField::Notes);
    assert_eq!(app.input(cx, code.clone()), "");
    app.eye(cx, code.clone());
    assert!(app.is_masked(cx, code));
}

/// A key that is hidden stays hidden, and keeps the cursor, when the form is
/// laid out anew around it.
#[gpui::test]
fn a_hidden_key_stays_hidden_when_the_form_changes(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let code = EntryField::OneTimeCode;
    app.go(cx, code.clone());
    app.with(cx, |view, window, cx| view.lay_out_form(window, cx));
    assert_eq!(app.input(cx, code.clone()), "");
    assert!(app.is_masked(cx, code.clone()));
    assert!(app.cursor_is_in(cx, code));
}

/// A value of several lines shows as a text, which an input of one line could
/// not hold. Nothing that is typed gets into it unseen.
#[gpui::test]
fn several_lines_are_shown_and_not_typed_into(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").secret("Spare codes", "one\ntwo").add(root);
        }),
    );
    app.edit_entry(cx, "Mailbox");
    let codes = app.form(cx, |form| Key::OwnValue(form.own[0].number));
    let value = |cx: &mut TestAppContext| app.form(cx, |form| form.text(&codes).to_string());
    app.eye(cx, codes.clone());
    app.with(cx, |view, window, cx| view.go_to_field(&codes, window, cx));
    app.typed(cx, "x");
    assert_eq!(value(cx), "one\ntwo");
    assert!(app.is_focused(cx, |view| {
        let editor = view.editor.as_ref().expect("open");
        editor.at(&codes).expect("the field").text.clone()
    }));
    // Under the dots it is a secret like any other.
    app.eye(cx, codes.clone());
    app.go(cx, codes.clone());
    app.typed(cx, "x");
    assert_eq!(value(cx), "x");
    app.keys(cx, "cmd-z");
    assert_eq!(value(cx), "one\ntwo");
}

/// While the second key of an accent is still to come, the first one is in
/// the input and nobody is told. Whatever happens in between, it is not lost.
#[gpui::test]
fn half_a_letter_is_not_lost(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let half = |app: &App, cx: &mut TestAppContext, field: EntryField| {
        app.go(cx, field.clone());
        app.compose(cx, field, |state, window, cx| {
            state.replace_and_mark_text_in_range(None, "\u{b4}", None, window, cx);
        });
    };
    let whole = |app: &App, cx: &mut TestAppContext, field: EntryField| {
        app.compose(cx, field, |state, window, cx| {
            state.replace_text_in_range(None, "\u{e9}", window, cx);
        });
    };
    app.go(cx, PASSWORD);
    app.wait(cx, QUESTION_RESTS);
    assert!(app.at(cx, "fp-edit-picked").is_some(), "the dots");
    half(&app, cx, PASSWORD);
    assert!(app.at(cx, "fp-edit-picked").is_none(), "the dots are gone");
    app.eye(cx, PASSWORD);
    app.eye(cx, PASSWORD);
    app.with(cx, |view, window, cx| view.lay_out_form(window, cx));
    whole(&app, cx, PASSWORD);
    assert_eq!(app.value(cx, PASSWORD), "\u{e9}");

    half(&app, cx, EntryField::Username);
    app.with(cx, |view, window, cx| view.lay_out_form(window, cx));
    assert_eq!(app.input(cx, EntryField::Username), "4711\u{b4}");
    whole(&app, cx, EntryField::Username);
    assert_eq!(app.value(cx, EntryField::Username), "4711\u{e9}");
}

/// Nor when somebody leaves: that is asked about as every other letter is.
#[gpui::test]
fn half_a_letter_is_asked_about(cx: &mut TestAppContext) {
    let app = open(cx, family());
    type Leaves = fn(&App, &mut TestAppContext);
    let ways: [(&str, Leaves); 5] = [
        ("Escape", |app, cx| app.keys(cx, "escape")),
        ("the lock", |app, cx| app.keys(cx, "cmd-l")),
        ("closing the window", |app, cx| app.keys(cx, "cmd-w")),
        ("the other vaults", |app, cx| {
            app.dispatch(cx, &crate::app::actions::OpenVaultSwitcher);
        }),
        ("Quit", |_, cx| {
            assert!(!cx.update(crate::app::actions::quit_from_anywhere));
            cx.run_until_parked();
        }),
    ];
    for (name, leaves) in ways {
        app.edit_entry(cx, "Savings");
        app.go(cx, PASSWORD);
        app.compose(cx, PASSWORD, |state, window, cx| {
            state.replace_and_mark_text_in_range(None, "^", None, window, cx);
        });
        leaves(&app, cx);
        assert!(app.is_open(cx) && app.asks_to_save(cx), "{name}");
        assert_eq!(app.value(cx, PASSWORD), "^", "{name}");
        // Nobody goes that way in the end: a test can hide no window.
        app.answers(cx, "escape");
        assert!(app.is_editing(cx) && !app.asks_to_save(cx), "{name}");
        app.leave_the_editor(cx);
    }
}

/// The number of a card has no eye, and neither has a key for codes while it is
/// typed. Behind a dialog or another window they are under dots like everything
/// else.
#[gpui::test]
fn what_has_no_eye_is_covered_as_well(cx: &mut TestAppContext) {
    use crate::app::kinds::{KEY_CVV, KEY_NUMBER};
    let app = open(
        cx,
        vault(|root| {
            new("Bank card")
                .secret(KEY_NUMBER, "4111111111111111")
                .secret(KEY_CVV, "123")
                .add(root);
            new("Mailbox").login("nora", "pw-mail").add(root);
        }),
    );
    let number = EntryField::Extra(KEY_NUMBER.into());
    let shows = |app: &App, cx: &mut TestAppContext, key: &EntryField| {
        let key = key.clone().into();
        app.form(cx, |form| form.shows(&key))
    };
    app.edit_entry(cx, "Bank card");
    assert!(shows(&app, cx, &number));
    app.open_dialog(cx);
    assert!(!shows(&app, cx, &number));
    app.close_dialog(cx);
    assert!(shows(&app, cx, &number));
    app.go(cx, number.clone());
    app.typed(cx, "1");
    assert!(!app.is_masked(cx, number.clone()));
    app.open_dialog(cx);
    assert!(app.is_masked(cx, number.clone()));
    app.close_dialog(cx);
    assert!(!app.is_masked(cx, number.clone()));
    assert!(app.cursor_is_in(cx, number.clone()));
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(app.is_masked(cx, number));
    app.leave_the_editor(cx);

    app.window
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window");
    cx.run_until_parked();
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(crate::app::editor::Addition::OneTimeCode, window, cx);
    });
    app.typed(cx, "482913");
    let code = EntryField::OneTimeCode;
    assert_eq!(app.input(cx, code.clone()), "482913");
    assert!(!app.is_masked(cx, code.clone()));
    app.open_dialog(cx);
    assert!(app.is_masked(cx, code.clone()));
    // The keyboard was in the dialog, so somebody has left the field.
    app.close_dialog(cx);
    assert!(app.is_masked(cx, code));
}

/// An eye is open for the field it was opened for, and for no longer than it
/// stands there.
#[gpui::test]
fn an_eye_does_not_outlive_its_field(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let pin = app.form(cx, |form| {
        let own = form.own.iter().find(|own| own.name == "Phone PIN");
        own.expect("the PIN").number
    });
    let shown = |cx: &mut TestAppContext| app.form(cx, |form| form.shown.is_some());
    let hides = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.run_own(pin, OwnVerb::Hide, window, cx);
        });
    };
    app.eye(cx, Key::OwnValue(pin));
    assert!(shown(cx));
    hides(cx);
    hides(cx);
    assert!(!shown(cx), "somebody has just hidden it");

    // The field goes, and another one stands in its row. It may have the
    // number of the one before.
    app.eye(cx, Key::OwnValue(pin));
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        let row = editor.row(pin).expect("the row");
        let mut other = editor.session.fields().custom_fields[row].clone();
        other.key = "Door".into();
        editor.session.set_extra(row, other);
        view.lay_out_form(window, cx);
    });
    assert!(!shown(cx), "nobody has opened this one");

    app.eye(cx, Key::OwnValue(pin));
    app.with(cx, |view, window, cx| {
        view.remove_field(&Key::OwnValue(pin), window, cx);
    });
    assert!(!shown(cx));

    // One that comes back has its dots again.
    let code = EntryField::OneTimeCode;
    app.wait(cx, QUESTION_RESTS);
    app.eye(cx, code.clone());
    assert!(shown(cx));
    app.with(cx, |view, window, cx| {
        view.remove_field(&code.clone().into(), window, cx);
    });
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.take_change_back(&code.into(), window, cx);
    });
    assert!(!shown(cx));
}

/// The eye of the value from elsewhere closes by itself, also while somebody
/// is changing their own.
#[gpui::test]
fn the_other_value_is_hidden_after_a_while(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.go(cx, PASSWORD);
    app.typed(cx, "mine");
    app.edit(cx, &key, |mine| {
        mine.password = "theirs".to_string().into();
    });
    app.keys(cx, "cmd-s");
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.toggle_the_other(&PASSWORD, window, cx);
    });
    app.go(cx, PASSWORD);
    app.eye(cx, PASSWORD);
    assert!(app.form(cx, |form| form.other_shown.is_some()));
    app.goes_out_of_sight(cx);
    app.wait(cx, SHOWN_BY_BUTTON);
    assert!(app.form(cx, |form| form.other_shown.is_none()));
    assert!(app.form(cx, |form| form.shown.is_some()), "at it");
    assert!(
        app.has_a_new_picture(cx),
        "macOS keeps no picture with the other one"
    );
}

#[gpui::test]
fn a_secret_that_had_its_time_leaves_no_picture(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.eye(cx, PASSWORD);
    app.go(cx, EntryField::Notes);
    app.goes_out_of_sight(cx);
    assert!(!app.is_masked(cx, PASSWORD) && !app.has_a_new_picture(cx));
    app.wait(cx, SHOWN_BY_BUTTON);
    assert!(app.form(cx, |form| form.shown.is_none()));
    assert!(app.has_a_new_picture(cx));
}

/// The frame on the screen holds the inputs until the next one is drawn, and a
/// window in the Dock draws none. So they are empty once the form goes,
/// whichever way it does.
#[gpui::test]
fn a_form_that_goes_leaves_nothing_in_its_inputs(cx: &mut TestAppContext) {
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 3] = [
        ("discard", |app, cx| app.leave_the_editor(cx)),
        ("save", |app, cx| app.keys(cx, "cmd-s")),
        ("lock", |app, cx| {
            app.with(cx, |view, window, cx| {
                view.open_places(window, cx);
                let search = view.editor.as_ref().expect("open").folder_search.clone();
                search.update(cx, |search, cx| search.set_value("Bank", window, cx));
            });
            app.lock(cx);
        }),
    ];
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    for (name, goes) in ways {
        app.edit_entry(cx, "Mailbox");
        app.go(cx, EntryField::Notes);
        app.typed(cx, "a note");
        app.go(cx, PASSWORD);
        app.typed(cx, "secret");
        let (lines, notes, search) = app.form(cx, |form| {
            let lines = form.boxes.iter().filter_map(|field| field.line().cloned());
            let notes = form.boxes.iter().find_map(|field| match &field.body {
                boxes::Body::Area(state) => Some(state.clone()),
                _ => None,
            });
            (lines.collect::<Vec<_>>(), notes, form.folder_search.clone())
        });
        let notes = notes.expect("the notes");
        let left = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let lines = lines.iter().chain([&search]);
                let mut left: Vec<_> = lines.map(|it| it.read(cx).value()).collect();
                left.push(notes.read(cx).value());
                left.retain(|text| !text.is_empty());
                left
            })
        };
        let there = left(cx);
        assert!(there.iter().any(|text| text == "secret"), "{name}");
        assert!(there.iter().any(|text| text.contains("a note")), "{name}");
        goes(app, cx);
        assert!(app.view.read_with(cx, |view, _| !view.is_editing()));
        assert_eq!(left(cx), Vec::<SharedString>::new(), "{name}");
    }
}

/// A field can get another input while the form stays: a key for one-time codes
/// gets dots once somebody has left it, and so does a field that is hidden.
/// The old input has the text in the clear and is held by the frame on the
/// screen. It is emptied, and the form keeps what was typed.
#[gpui::test]
fn an_input_that_is_replaced_is_left_empty(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let branch = app.form(cx, |form| {
        let own = form.own.iter().find(|own| own.name == "Branch");
        own.expect("the branch").number
    });
    let line = |cx: &mut TestAppContext, key: Key| {
        let line = app.form(cx, |form| form.at(&key).and_then(|it| it.line()).cloned());
        line.expect("a line")
    };
    let stands_in = |cx: &mut TestAppContext, line: &Entity<InputState>| {
        line.read_with(cx, |line, _| line.value().to_string())
    };
    let before = line(cx, Key::OwnValue(branch));
    assert_eq!(stands_in(cx, &before), "Harbor");
    app.with(cx, |view, window, cx| {
        view.run_own(branch, OwnVerb::Hide, window, cx);
    });
    assert_ne!(line(cx, Key::OwnValue(branch)), before);
    assert_eq!(stands_in(cx, &before), "");
    let text = |form: &Editor| form.text(&Key::OwnValue(branch)).to_string();
    assert_eq!(app.form(cx, text), "Harbor");
    app.leave_the_editor(cx);

    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(crate::app::editor::Addition::OneTimeCode, window, cx);
    });
    let code = EntryField::OneTimeCode;
    app.typed(cx, "JBSWY3DPEHPK3PXP");
    let before = line(cx, code.clone().into());
    assert_eq!(stands_in(cx, &before), "JBSWY3DPEHPK3PXP");
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert_ne!(line(cx, code.clone().into()), before);
    assert_eq!(stands_in(cx, &before), "");
    assert_eq!(app.value(cx, code), "JBSWY3DPEHPK3PXP");
}

/// The next form can open in the same step, and its inputs have the numbers of
/// the old ones. Emptying those does not reach it.
#[gpui::test]
fn emptying_a_form_does_not_reach_the_next_one(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.go(cx, PASSWORD);
    app.typed(cx, "secret");
    let numbers = |form: &Editor| form.boxes.iter().map(|it| it.id).collect::<Vec<_>>();
    let before = app.form(cx, numbers);
    let savings = app.id(cx, "Savings");
    app.with(cx, |view, window, cx| {
        view.close_editor(window, cx);
        let session = view.state.read(cx).open_editor(savings.as_str());
        view.begin(session.expect("the entry"), window, cx);
    });
    let now = app.form(cx, numbers);
    assert!(before.iter().any(|number| now.contains(number)));
    app.form(cx, |form| {
        assert!(!form.touched && !form.session.has_changes());
        assert_eq!(*form.session.text(EntryField::Username), *"4711");
        assert_eq!(*form.session.text(PASSWORD), *"pw-bank");
    });
    assert_eq!(app.input(cx, EntryField::Username), "4711");
}

/// The Dock shows the picture the window goes there with.
#[gpui::test]
fn a_password_in_the_form_does_not_go_to_the_dock(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.eye(cx, PASSWORD);
    minimized::fake::take();
    app.keys(cx, "cmd-m");
    assert!(app.form(cx, |form| form.shown.is_none()));
    assert_eq!(minimized::fake::take(), (1, 0), "with a new picture");
}
