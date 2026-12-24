//! What is hidden, and what is typed over it.

use gpui::EntityInputHandler as _;

use super::*;
use crate::ui::vm::main::SHOWN_BY_BUTTON;

const PASSWORD: EntryField = EntryField::Password;

impl App {
    fn eye(&self, cx: &mut TestAppContext, key: impl Into<Key>) {
        let key = key.into();
        self.with(cx, |view, window, cx| view.toggle_eye(&key, window, cx));
    }

    /// Runs `f` on the input of a field, as macOS does while two keys make a
    /// letter.
    fn compose(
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

/// The key for one-time codes can be seen while it is typed. Once it is one,
/// it goes under dots.
#[gpui::test]
fn a_key_for_codes_is_hidden_once_it_is_one(cx: &mut TestAppContext) {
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
    assert_eq!(app.input(cx, code.clone()), "482913", "it can be put right");

    app.go(cx, code.clone());
    app.keys(cx, "cmd-a");
    app.typed(cx, "JBSWY3DPEHPK3PXP");
    assert!(!app.form(cx, judged), "it is right with the last letter");
    app.go(cx, EntryField::Notes);
    assert_eq!(app.input(cx, code.clone()), "");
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
