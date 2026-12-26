//! A text that is pasted into the form, and the edit keys where a field has
//! nothing for them to do.

use gpui::ClipboardItem;

use super::*;
use crate::app::kinds::{KEY_NUMBER, KEY_PIN};
use crate::keepass::OneTimeKey;
use crate::tr;
use crate::ui::ds::components::main_window::heard;

const PASSWORD: EntryField = EntryField::Password;
const CODE: EntryField = EntryField::OneTimeCode;

const EDITS: [&str; 4] = ["cmd-c", "cmd-x", "cmd-z", "cmd-shift-z"];

fn paste(app: &App, cx: &mut TestAppContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    app.keys(cx, "cmd-v");
}

/// What the form says about a paste, for everybody to see.
fn says(app: &App, cx: &mut TestAppContext) -> Vec<String> {
    let sentences = [
        tr!("common.pasted.lines"),
        tr!("common.pasted.single_line"),
        tr!("common.pasted.too_much"),
    ];
    let heard = heard::again(&mut app.see(cx));
    let said = heard.into_iter().map(|node| node.value);
    said.filter(|said| sentences.iter().any(|sentence| **sentence == **said))
        .collect()
}

impl App {
    /// Whether the keyboard is on a secret that shows as a text.
    fn is_on_the_text(&self, cx: &mut TestAppContext, key: &Key) -> bool {
        let text = self.form(cx, |form| form.at(key).map(|field| field.text.clone()));
        let text = text.expect("the field");
        self.with(cx, |_, window, _| text.is_focused(window))
    }
}

/// Every field of the form that somebody types in.
fn fields(app: &App, cx: &mut TestAppContext) -> Vec<Key> {
    app.form(cx, |form| {
        let typed = form.boxes.iter();
        let typed = typed.filter(|field| !matches!(field.body, boxes::Body::Pick(_)));
        typed.map(|field| field.key.clone()).collect()
    })
}

/// Behind the form are the entry it belongs to and the last deletion. A key
/// that finds nothing to do in a field gets to neither.
#[gpui::test]
fn a_key_with_nothing_to_do_in_a_field_does_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let deleted = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &deleted), Some(true));
    cx.write_to_clipboard(ClipboardItem::new_string("from elsewhere".into()));
    for new_one in [false, true] {
        if new_one {
            app.wait(cx, QUESTION_RESTS);
            app.keys(cx, "cmd-n");
        } else {
            app.edit_entry(cx, "Savings");
        }
        let fields = fields(&app, cx);
        assert!(fields.len() > 3);
        for (number, field) in fields.into_iter().enumerate() {
            app.go(cx, field.clone());
            for key in EDITS {
                app.keys(cx, key);
                let case = (new_one, number, key);
                assert_eq!(app.in_trash(cx, &deleted), Some(true), "{case:?}");
                assert!(app.copied().is_none(), "{case:?}");
                let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
                let is_the_same = clipboard.as_deref() == Some("from elsewhere");
                assert!(is_the_same, "{case:?}");
                assert!(app.cursor_is_in(cx, field.clone()), "{case:?}");
            }
        }
        assert!(app.form(cx, |form| form.changes().is_empty()));
        app.keys(cx, "escape");
        assert!(!app.is_editing(cx));
    }
}

/// The search for a folder is a field as well.
#[gpui::test]
fn a_key_with_nothing_to_do_in_the_search_for_a_folder(cx: &mut TestAppContext) {
    // Only a list of many folders has a search.
    let vault = vault(|root| {
        new("Mailbox").add(root);
        new("Savings").add(root);
        for number in 0..12 {
            folder(root, &format!("Bank {number}"), |_| {});
        }
    });
    let app = open(cx, vault);
    let deleted = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace");
    app.edit_entry(cx, "Savings");
    app.with(cx, |view, window, cx| view.open_places(window, cx));
    for key in EDITS {
        app.keys(cx, key);
        assert_eq!(app.in_trash(cx, &deleted), Some(true), "{key}");
        assert!(app.copied().is_none(), "{key}");
        assert!(app.chooses_a_place(cx), "{key}");
    }
    paste(&app, cx, "Ba\nnk\n");
    let searched = app.view.read_with(cx, |view, cx| {
        let editor = view.editor.as_ref().expect("open");
        editor.folder_search.read(cx).value()
    });
    assert_eq!(searched, "Ba nk");
}

/// A name keeps its words apart, and nothing is said about it.
#[gpui::test]
fn words_of_two_lines_are_one_line(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, EntryField::Username);
    app.keys(cx, "cmd-a");
    paste(&app, cx, "nora\r\nweiss\r\n");
    assert!(app.value(cx, EntryField::Username) == "nora weiss");
    assert_eq!(says(&app, cx), [""; 0]);
}

/// A mail wraps a long address, which is one all the same.
#[gpui::test]
fn a_wrapped_address_is_one_again(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, EntryField::Url);
    app.keys(cx, "cmd-a");
    paste(&app, cx, "https://bank.example/lo\r\ngin\r\n");
    assert!(app.value(cx, EntryField::Url) == "https://bank.example/login");
    assert_eq!(says(&app, cx), [""; 0]);
}

/// A password is taken as it is or not at all, and what was there stays.
#[gpui::test]
fn a_password_of_two_lines_is_not_taken(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    paste(&app, cx, "one\r\ntwo");
    assert!(app.value(cx, PASSWORD) == "pw-bank", "the old one stays");
    assert_eq!(says(&app, cx), [tr!("common.pasted.lines")]);

    // The line that ends in a break is a password.
    paste(&app, cx, " new one \r\n");
    assert!(app.value(cx, PASSWORD) == " new one ");
    assert_eq!(says(&app, cx), [""; 0]);

    // Not even what is selected goes.
    app.keys(cx, "cmd-a");
    paste(&app, cx, "one\ttwo");
    assert!(app.value(cx, PASSWORD) == " new one ");
    assert_eq!(says(&app, cx), [tr!("common.pasted.too_much")]);
    app.keys(cx, "backspace");
    assert_eq!(says(&app, cx), [""; 0]);
}

/// The hint is about the last thing somebody did in the field, and goes with
/// the next one, however that comes.
#[gpui::test]
fn the_hint_about_a_paste_goes(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 6] = [
        // Nobody has typed in the field yet, so all of the old one goes.
        ("all of it deleted", |app, cx| {
            app.keys(cx, "backspace");
            assert!(app.value(cx, PASSWORD).is_empty());
        }),
        ("a letter", |app, cx| app.typed(cx, "x")),
        ("another field", |app, cx| app.go(cx, EntryField::Notes)),
        ("the die", |app, cx| {
            app.with(cx, |view, window, cx| view.roll(window, cx));
        }),
        ("the die, taken back", |app, cx| app.keys(cx, "cmd-z")),
        ("the arrow", |app, cx| {
            app.with(cx, |view, window, cx| {
                view.take_change_back(&PASSWORD.into(), window, cx);
            });
        }),
    ];
    for (what, go) in ways {
        app.wait(cx, QUESTION_RESTS);
        app.go(cx, PASSWORD);
        paste(&app, cx, "one\ntwo");
        assert_eq!(says(&app, cx).len(), 1, "before {what}");
        go(&app, cx);
        assert_eq!(says(&app, cx).len(), 0, "after {what}");
    }

    app.go(cx, PASSWORD);
    paste(&app, cx, "one\ntwo");
    app.lock(cx);
    app.unlock(cx, "Home", family());
    app.edit_entry(cx, "Savings");
    app.go(cx, PASSWORD);
    assert_eq!(says(&app, cx).len(), 0, "after a lock");
}

/// A key for one-time codes that is not there yet has no dots, and its field
/// is not emptied when somebody leaves it.
#[gpui::test]
fn the_hint_under_an_empty_field_goes(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.add(cx, crate::app::editor::Addition::OneTimeCode);
    app.go(cx, CODE);
    assert!(!app.is_masked(cx, CODE));
    paste(&app, cx, "otpauth://totp/Mail?secret=JBSWY3DP\nEHPK3PXP");
    assert_eq!(says(&app, cx).len(), 1);
    app.go(cx, EntryField::Title);
    assert_eq!(says(&app, cx), [""; 0]);
}

/// Somebody may have hidden a list there, and then all of it belongs in the
/// field. With a PIN it does not.
#[gpui::test]
fn a_hidden_field_says_that_it_holds_one_line(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").secret("Spare codes", "one").add(root);
            new("Card")
                .secret(KEY_NUMBER, "4111")
                .secret(KEY_PIN, "0815")
                .add(root);
        }),
    );
    app.edit_entry(cx, "Mailbox");
    let codes = app.form(cx, |form| Key::OwnValue(form.own[0].number));
    app.go(cx, codes.clone());
    paste(&app, cx, "one\ntwo\nthree");
    assert!(app.form(cx, |form| *form.text(&codes) == "one"));
    assert_eq!(says(&app, cx), [tr!("common.pasted.single_line")]);
    paste(&app, cx, "one\ttwo");
    assert_eq!(says(&app, cx), [tr!("common.pasted.too_much")]);
    app.leave_the_editor(cx);

    app.edit_entry(cx, "Card");
    let pin = EntryField::Extra(KEY_PIN.into());
    app.go(cx, pin.clone());
    paste(&app, cx, "0815\n4711");
    assert!(app.value(cx, pin) == "0815");
    assert_eq!(says(&app, cx), [tr!("common.pasted.too_much")]);
}

/// A key on two lines is one key, the first one in the open and another one
/// under the dots. A link on two lines is none that anybody can mend.
#[gpui::test]
fn a_key_for_codes_comes_in_groups(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.add(cx, crate::app::editor::Addition::OneTimeCode);
    for hidden in [false, true] {
        app.go(cx, CODE);
        assert_eq!(app.is_masked(cx, CODE), hidden);
        let before = app.value(cx, CODE);
        let link = "otpauth://totp/Mail?secret=JBSWY3DP\nEHPK3PXP";
        paste(&app, cx, link);
        assert!(app.value(cx, CODE) == before, "hidden: {hidden}");
        assert_eq!(says(&app, cx), [tr!("common.pasted.too_much")]);

        paste(&app, cx, "JBSW Y3DP\r\nEHPK\t3PXP\r\n");
        assert!(app.value(cx, CODE) == "JBSW Y3DP EHPK 3PXP");
        let read = crate::keepass::check_one_time_key(&app.value(cx, CODE));
        assert_eq!(read, Some(OneTimeKey::Usable));
        assert_eq!(says(&app, cx), [""; 0]);
        app.go(cx, EntryField::Notes);
    }
}

/// Another program may keep a password with a line break in it. It stays as it
/// is until somebody types another one.
#[gpui::test]
fn a_password_of_two_lines_stays_with_a_new_title(cx: &mut TestAppContext) {
    const ODD: &str = "two\r\nlines\tand a tab\n";
    let entry = vault(|root| {
        new("Odd")
            .login("nora", ODD)
            .secret("Spare codes", "one\ntwo")
            .add(root);
    });
    let saved = Saved::open(cx, entry);
    let app = &saved.app;
    app.edit_entry(cx, "Odd");
    app.keys(cx, "cmd-a");
    app.typed(cx, "Even");
    // Whoever looks at it on the way changes nothing either.
    app.eye(cx, PASSWORD);
    app.with(cx, |view, window, cx| {
        view.go_to_field(&PASSWORD.into(), window, cx);
    });
    app.go(cx, EntryField::Username);
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    let file = saved.in_file();
    let entries = file.snapshot().live_entries();
    let id = entries[0].id.clone();
    assert_eq!(entries[0].title, "Even");
    assert!(entries[0].custom_fields[0].value == "one\ntwo");
    let opened = file.open_entry(&id).expect("the entry");
    assert!(*opened.fields().password == ODD);
}

/// What an input of one line may lose, or shows nothing of, does not go into
/// one. The secret shows as a text then, and a letter changes nothing.
#[gpui::test]
fn a_shown_secret_with_more_in_it_is_not_typed_in(cx: &mut TestAppContext) {
    let odd = [
        '\t', '\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    let secret = |odd: char| format!("sec{odd}ret");
    let app = open(
        cx,
        vault(|root| {
            for (number, odd) in odd.into_iter().enumerate() {
                new(&format!("Odd {number}"))
                    .login("nora", &secret(odd))
                    .secret("Spare codes", &secret(odd))
                    .add(root);
            }
        }),
    );
    for (number, odd) in odd.into_iter().enumerate() {
        app.edit_entry(cx, &format!("Odd {number}"));
        let codes = app.form(cx, |form| Key::OwnValue(form.own[0].number));
        for key in [Key::from(PASSWORD), codes] {
            let case = (number, key == PASSWORD.into());
            app.eye(cx, key.clone());
            app.with(cx, |view, window, cx| {
                view.go_to_field(&key, window, cx);
            });
            assert!(app.is_on_the_text(cx, &key), "{case:?}");
            app.typed(cx, "x");
            app.keys(cx, "backspace");
            assert!(app.is_on_the_text(cx, &key), "{case:?}");
            let stays = app.form(cx, |form| *form.text(&key) == secret(odd));
            assert!(stays, "{case:?}");
        }
        assert!(app.form(cx, |form| form.changes().is_empty()), "{number}");
        app.keys(cx, "escape");
        assert!(!app.is_editing(cx), "{number}");
    }
}

/// Behind it are the entry and the last deletion, as behind any field.
#[gpui::test]
fn a_key_with_nothing_to_do_on_a_shown_secret(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw-mail").add(root);
            new("Odd").login("nora", "one\ntwo").add(root);
        }),
    );
    let deleted = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &deleted), Some(true));
    app.edit_entry(cx, "Odd");
    app.eye(cx, PASSWORD);
    app.with(cx, |view, window, cx| {
        view.go_to_field(&PASSWORD.into(), window, cx);
    });
    for key in EDITS {
        app.keys(cx, key);
        assert_eq!(app.in_trash(cx, &deleted), Some(true), "{key}");
        assert!(app.copied().is_none(), "{key}");
        assert!(app.is_on_the_text(cx, &PASSWORD.into()), "{key}");
    }
}

/// An input of one line would lose a break or a tab with the next letter.
#[gpui::test]
fn a_break_or_a_tab_makes_a_field_of_several_lines(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Odd")
                .field("Plain", "a b")
                .field("Tab", "a\tb")
                .field("Break", "a\nb")
                .add(root);
        }),
    );
    app.edit_entry(cx, "Odd");
    for (name, has_one_line) in [("Plain", true), ("Tab", false), ("Break", false)] {
        let line = app.form(cx, |form| {
            let own = form.own.iter().find(|own| own.name == name);
            let key = Key::OwnValue(own.expect("the field").number);
            form.at(&key).expect("its input").line().cloned()
        });
        assert_eq!(line.is_some(), has_one_line, "{name}");
    }
}
