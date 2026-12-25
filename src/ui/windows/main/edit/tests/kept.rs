//! What somebody typed is not lost on the way, and nothing shows that nobody
//! has opened.

use super::super::lists::OwnVerb;
use super::*;
use crate::app::editor::{Addition, EditKind};
use crate::ui::ds::components::main_window::{KindPick, PlacePick, RuleKind as RuleRow, RulePick};
use crate::ui::vm::main::SHOWN_BY_BUTTON;

const PASSWORD: EntryField = EntryField::Password;

impl App {
    /// The first half of a letter of two keys, in a field.
    fn half_a_letter(&self, cx: &mut TestAppContext, field: EntryField) {
        use gpui::EntityInputHandler as _;
        self.go(cx, field.clone());
        self.compose(cx, field, |state, window, cx| {
            state.replace_and_mark_text_in_range(None, "\u{b4}", None, window, cx);
        });
    }

    fn password_shows(&self, cx: &mut TestAppContext) -> bool {
        self.form(cx, |form| form.shows(&PASSWORD.into()))
    }
}

/// Somebody deletes all of a secret, types a letter and wants the old one
/// back: one step for the letter, and one for the rest.
#[gpui::test]
fn undo_brings_back_what_was_deleted_in_the_open(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.eye(cx, PASSWORD);
    app.go(cx, PASSWORD);
    app.keys(cx, "cmd-a backspace");
    app.typed(cx, "x");
    assert_eq!(app.value(cx, PASSWORD), "x");
    app.keys(cx, "cmd-z cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank");
    assert!(app.form(cx, |form| form.changes().is_empty()));
    app.leave_the_editor(cx);

    // The same in a field that was empty, where nothing was replaced.
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-n");
    app.go(cx, PASSWORD);
    app.typed(cx, "new");
    app.keys(cx, "cmd-a backspace");
    app.typed(cx, "x");
    app.keys(cx, "cmd-z cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "new");
}

/// A hidden password is back, and somebody has opened the eye meanwhile. They
/// go on typing at its end.
#[gpui::test]
fn what_undo_brings_back_can_be_typed_on(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    app.typed(cx, "a");
    app.eye(cx, PASSWORD);
    app.keys(cx, "cmd-z cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank");
    assert_eq!(app.input(cx, PASSWORD), "pw-bank");
    app.typed(cx, "7");
    assert_eq!(app.value(cx, PASSWORD), "pw-bank7");
}

/// Another secret came into a field that somebody had emptied. It is newer
/// than the one ⌘Z would bring back.
#[gpui::test]
fn undo_does_not_write_over_a_newer_secret(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let comes = |cx: &mut TestAppContext, secret: &str| {
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_mut().expect("open");
            editor.session.set_text(PASSWORD, secret);
            view.lay_out_form(window, cx);
        });
    };
    app.go(cx, PASSWORD);
    app.keys(cx, "backspace");
    comes(cx, "newer");
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "newer");

    // Whoever replaces that one gets that one back.
    app.keys(cx, "backspace");
    comes(cx, "newest");
    app.typed(cx, "x");
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, PASSWORD), "newest");
}

/// A verb changes the form while a letter waits for its second key in a field.
/// The verb takes the keyboard, and the letter stays.
#[gpui::test]
fn no_verb_loses_half_a_letter(cx: &mut TestAppContext) {
    type Verb = fn(&mut MainView, &mut Window, &mut Context<MainView>);
    let verbs: [(&str, Verb); 11] = [
        ("the die", |view, window, cx| view.roll(window, cx)),
        ("a rule", |view, window, cx| {
            view.pick_rule(RulePick::Kind(RuleRow::Digits), window, cx);
        }),
        ("no expiry", |view, window, cx| {
            view.expire_no_more(window, cx);
        }),
        ("a kind", |view, window, cx| {
            let kinds = view.editor.as_ref().expect("open").kinds().0;
            let at = kinds.iter().position(|kind| *kind == EditKind::Remote);
            view.pick_kind(KindPick::Kind(at.expect("offered")), window, cx);
        }),
        ("a place", |view, window, cx| {
            view.open_places(window, cx);
            view.pick_place(PlacePick::Place(0), window, cx);
        }),
        ("a new folder", |view, window, cx| {
            view.open_places(window, cx);
            let search = view.editor.as_ref().expect("open").folder_search.clone();
            search.update(cx, |search, cx| search.set_value("Cards", window, cx));
            view.new_folder(window, cx);
        }),
        ("another field", |view, window, cx| {
            view.add_field(Addition::Tags, window, cx);
        }),
        ("the cross", |view, window, cx| {
            view.remove_field(&EntryField::OneTimeCode.into(), window, cx);
        }),
        ("the menu of a field", |view, window, cx| {
            let own = &view.editor.as_ref().expect("open").own;
            let branch = own.iter().find(|own| own.name == "Branch");
            let branch = branch.expect("it").number;
            view.run_own(branch, OwnVerb::Hide, window, cx);
        }),
        ("an arrow", |view, window, cx| {
            view.take_change_back(&EntryField::Title.into(), window, cx);
        }),
        ("the other version", |view, window, cx| {
            view.take_the_other(&EntryField::Title, window, cx);
        }),
    ];
    let app = open(cx, family());
    for (name, verb) in verbs {
        let key = app.edit_entry(cx, "Savings");
        app.typed(cx, "!");
        if name == "the other version" {
            app.edit(cx, &key, |mine| mine.title = "Elsewhere".into());
            app.keys(cx, "cmd-s");
            assert_eq!(app.form(cx, |form| form.questions.len()), 1);
        }
        app.half_a_letter(cx, EntryField::Username);
        app.with(cx, verb);
        let user = app.value(cx, EntryField::Username);
        assert_eq!(user, "4711\u{b4}", "{name}");
        app.leave_the_editor(cx);
    }
}

/// The list of the rule shows what it has just made. Once it is closed that is
/// a password like any other, also when the list opens again, and a press on
/// the eye hides it at once.
#[gpui::test]
fn a_rolled_password_shows_for_its_list_only(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    let opens = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.open_rule(Some(0), window, cx));
    };
    opens(cx);
    app.keys(cx, "enter");
    assert!(app.at(cx, "fp-edit-secret").is_some());
    app.keys(cx, "escape");
    assert!(app.at(cx, "fp-edit-secret").is_none());
    opens(cx);
    assert!(app.at(cx, "fp-edit-secret").is_none(), "nobody rolled yet");

    app.keys(cx, "enter");
    app.eye(cx, PASSWORD);
    assert!(app.at(cx, "fp-edit-secret").is_none(), "the eye is closed");
    app.eye(cx, PASSWORD);
    assert!(app.at(cx, "fp-edit-secret").is_some());
    app.eye(cx, PASSWORD);

    app.keys(cx, "enter");
    assert!(app.password_shows(cx));
    app.wait(cx, SHOWN_BY_BUTTON);
    assert!(!app.password_shows(cx), "nobody looks any more");
    assert!(app.view.read_with(cx, |view, _| view.list_is_open()));

    app.keys(cx, "enter");
    assert!(app.password_shows(cx));
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!app.password_shows(cx));
    assert!(app.at(cx, "fp-edit-secret").is_none());
}

/// Two own fields can have one name until the save. The eye of one shows
/// nothing of the other, whichever goes, and stays open while its own field is
/// there.
#[gpui::test]
fn an_eye_stays_with_its_own_field(cx: &mut TestAppContext) {
    const PIN: &str = "Phone PIN";
    // Which one goes, whether with its cross, whether the eye of the new one
    // is open, and what can be seen then.
    let cases: [(&str, bool, bool, &[&str]); 4] = [
        ("Branch", true, false, &["0000"]),
        (PIN, true, false, &[]),
        (PIN, true, true, &["9999"]),
        ("Branch", false, false, &[]),
    ];
    let app = open(cx, family());
    for (goes, removed_here, opens_the_new, expected) in cases {
        app.edit_entry(cx, "Savings");
        app.add(cx, Addition::OwnField);
        app.typed(cx, PIN);
        app.keys(cx, "enter");
        app.typed(cx, "9999");
        let pins = app.form(cx, |form| {
            let pins = form.own.iter().filter(|own| own.name == PIN);
            pins.map(|own| own.number).collect::<Vec<_>>()
        });
        let [old, new] = pins[..] else {
            panic!("two of them: {}", pins.len());
        };
        app.with(cx, |view, window, cx| {
            view.run_own(new, OwnVerb::Hide, window, cx);
        });
        app.eye(cx, Key::OwnValue(if opens_the_new { new } else { old }));
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_mut().expect("open");
            let own = editor.own.iter().find(|own| own.name == goes);
            let key = Key::OwnValue(own.expect("it").number);
            if removed_here {
                view.remove_field(&key, window, cx);
                return;
            }
            // Something else than the cross has taken the row away.
            let row = editor.row(own.expect("it").number);
            let mut slots = editor.lines.iter().flatten();
            let slot = slots.find(|shown| shown.slot.own == row).expect("its line");
            let slot = slot.slot.clone();
            editor.session.remove(&slot);
            view.lay_out_form(window, cx);
        });
        let seen: Vec<String> = app.form(cx, |form| {
            let keys = form.own.iter().map(|own| Key::OwnValue(own.number));
            let seen = keys.filter(|key| form.shows(key));
            seen.map(|key| form.text(&key).to_string()).collect()
        });
        assert_eq!(seen, expected, "{goes}, with its cross: {removed_here}");
        app.leave_the_editor(cx);
    }
}

/// A secret of several lines hides itself while somebody is on it. The
/// keyboard is in the field all the same, and the page knows which one it is.
#[gpui::test]
fn the_keyboard_stays_when_a_secret_hides(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox")
                .login("nora", "pw-mail")
                .secret("Spare codes", "one\ntwo")
                .add(root);
        }),
    );
    app.edit_entry(cx, "Mailbox");
    let codes = app.form(cx, |form| Key::OwnValue(form.own[0].number));
    app.eye(cx, codes.clone());
    app.with(cx, |view, window, cx| {
        view.go_to_field(&codes, window, cx);
    });
    assert!(app.form(cx, |form| form.last.as_ref() == Some(&codes)));
    app.wait(cx, SHOWN_BY_BUTTON);
    assert!(app.form(cx, |form| !form.shows(&codes)));
    assert!(app.cursor_is_in(cx, codes.clone()));
    app.keys(cx, "enter");
    assert!(
        app.cursor_is_in(cx, EntryField::Notes),
        "it goes on from there"
    );
}

/// The arrow at the name leaves the cursor there.
#[gpui::test]
fn the_name_that_is_back_has_the_cursor(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.typed(cx, "!");
    app.go(cx, EntryField::Notes);
    app.with(cx, |view, window, cx| {
        view.take_change_back(&EntryField::Title.into(), window, cx);
    });
    assert_eq!(app.value(cx, EntryField::Title), "Savings");
    assert!(app.cursor_is_in(cx, EntryField::Title));
    // Nothing moved, so the next one can go at once.
    app.with(cx, |view, window, cx| {
        view.remove_field(&EntryField::OneTimeCode.into(), window, cx);
    });
    assert_eq!(app.value(cx, EntryField::OneTimeCode), "");
}
