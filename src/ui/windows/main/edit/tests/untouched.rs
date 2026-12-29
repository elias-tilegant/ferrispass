//! Whoever only looks changes nothing. An input shows a value in its own way:
//! one of a single line has no breaks, and a card has a month and no time of
//! the day. What is saved is the value and not how it looked.

use super::random::Dice;
use super::*;
use crate::app::kinds::{KEY_CVV, KEY_HOLDER, KEY_LINE, KEY_NUMBER, KEY_PIN, KEY_ROLE, KEY_SID};
use crate::app::kinds::{KEY_REMOTE_CLIENT, KEY_SSID};
use crate::keepass::EntryDraft;
use crate::ui::windows::main::tests::New;

const RUNS: u64 = 12;
const STEPS: usize = 40;

/// What another program may have written.
const PIECES: [&str; 20] = [
    "a",
    "Zz 9",
    " ",
    "\r\n",
    "\r",
    "\n",
    "\t",
    "\u{7}",
    "\u{2028}",
    "\u{feff}",
    "e\u{301}",
    "\u{1f511}",
    "0815",
    ",",
    ";",
    "/",
    ":",
    "%20",
    "\\",
    "\"",
];

fn text(dice: &mut Dice) -> String {
    let mut text: String = (0..dice.below(6)).map(|_| dice.of(&PIECES)).collect();
    if dice.below(12) == 0 {
        text.push_str(&"long \r\nand ".repeat(400));
    }
    text
}

/// An entry with anything in it, of the kind `kind` stands for.
fn odd(dice: &mut Dice, kind: usize) -> New {
    let mut entry = new(&format!("Odd{}", text(dice)))
        .login(&text(dice), &text(dice))
        .notes(&text(dice));
    let keys: &[(&str, bool)] = match kind {
        0 => &[
            (KEY_NUMBER, true),
            (KEY_CVV, true),
            (KEY_PIN, true),
            (KEY_HOLDER, false),
        ],
        1 => &[(KEY_SSID, false)],
        2 => &[
            (KEY_SID, false),
            (KEY_ROLE, false),
            (KEY_LINE, false),
            ("SAP_HOST", false),
        ],
        3 => &[(KEY_REMOTE_CLIENT, false)],
        _ => &[],
    };
    for (key, secret) in keys {
        let value = match *key {
            KEY_ROLE => dice.of(&["prd", "QAS ", "Sandbox"]).to_string(),
            KEY_SID => dice.of(&["nhp", "NHP", " nhp\n"]).to_string(),
            KEY_NUMBER => dice
                .of(&["4111 1111\r\n1111 1111", "4111-1111", "41"])
                .to_string(),
            _ => format!("v{}", text(dice)),
        };
        entry = if *secret {
            entry.secret(key, &value)
        } else {
            entry.field(key, &value)
        };
    }
    entry = match kind {
        4 => entry.url(dice.of(&[
            "ssh://box.example:0022",
            "ssh://box.example:22/ x\r\n",
            "sftp://nora@box:",
        ])),
        _ => entry.url(&text(dice)),
    };
    if dice.below(2) == 0 {
        entry = entry
            .field("Plain", &text(dice))
            .secret("Hidden", &text(dice));
    }
    if dice.below(3) == 0 {
        entry = entry.code();
    }
    entry
}

fn stored(app: &App, cx: &mut TestAppContext, key: &EntryKey) -> (EntryDraft, u64) {
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let opened = document.open_entry(key.as_str()).expect("the entry");
        (opened.fields().clone(), document.generation())
    })
}

#[gpui::test]
fn what_nobody_touched_stays_as_it_is(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    for number in 0..RUNS {
        let mut dice = Dice(number);
        let mut entry = odd(&mut dice, number as usize % 6).tags(&["b", "a c", "A"]);
        if dice.below(3) > 0 {
            let day = chrono::NaiveDate::from_ymd_opt(2029, 11, 1 + dice.below(30) as u32);
            entry = entry.expires(day.and_then(|day| day.and_hms_opt(9, 41, 7)));
        }
        let document = vault(|root| {
            entry.add(root);
        });
        app.unlock(cx, "Odd", document);
        let key = app.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let entry = vault.snapshot().live_entries()[0];
            EntryKey::new(vault.id().session(), &entry.id)
        });
        app.with(cx, |view, window, cx| view.pick(&key, window, cx));
        app.with(cx, |view, window, cx| {
            view.edit_shown(Begin::Name, window, cx)
        });
        let before = stored(&app, cx, &key);
        let mut done = vec![format!("run {number}")];
        for _ in 0..STEPS {
            let step = dice.below(9);
            done.push(step.to_string());
            match step {
                0..=4 => app.keys(cx, "tab"),
                5 => app.keys(cx, dice.of(&["shift-tab", "cmd-a", "right", "left", "end"])),
                6 => {
                    let keys = app.form(cx, |form| {
                        let secret = form.boxes.iter().filter(|field| field.secret);
                        secret.map(|field| field.key.clone()).collect::<Vec<_>>()
                    });
                    if !keys.is_empty() {
                        let key = dice.of(&keys);
                        app.with(cx, |view, window, cx| view.toggle_eye(&key, window, cx));
                    }
                }
                7 => {
                    let keys = app.form(cx, |form| {
                        form.boxes
                            .iter()
                            .map(|field| field.key.clone())
                            .collect::<Vec<_>>()
                    });
                    let key = dice.of(&keys);
                    app.with(cx, |view, window, cx| view.go_to_field(&key, window, cx));
                }
                _ => {
                    app.open_dialog(cx);
                    app.close_dialog(cx);
                }
            }
            let changes = app.form(cx, |form| form.changes().len());
            assert_eq!(changes, 0, "{done:?}");
        }
        app.keys(cx, "cmd-s");
        assert!(app.is_editing(cx), "there is nothing to save: {done:?}");
        // The cursor may be where the button leads to.
        app.with(cx, |view, window, cx| view.leave_editor(window, cx));
        assert!(!app.is_editing(cx), "nor to lose: {done:?}");
        assert!(
            stored(&app, cx, &key) == before,
            "it is another one: {done:?}"
        );
    }
}

/// A value with a tab or a break in it, and somebody types behind it.
#[gpui::test]
fn a_letter_puts_no_words_together(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Odd\tone")
                .login("Maria\tVogt", "pw")
                .url("https://box.example/a\nb")
                .field("Tab", "x\ty")
                .field("Break", "x\u{2028}y")
                .add(root);
        }),
    );
    let key = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        EntryKey::new(vault.id().session(), &vault.snapshot().live_entries()[0].id)
    });
    app.with(cx, |view, window, cx| view.pick(&key, window, cx));
    app.with(cx, |view, window, cx| {
        view.edit_shown(Begin::Name, window, cx)
    });
    let [tab, line_end] = app.form(cx, |form| {
        ["Tab", "Break"].map(|name| {
            let own = form.own.iter().find(|own| own.name == name);
            Key::OwnValue(own.expect("the field").number)
        })
    });
    let wanted = [
        (Key::from(EntryField::Title), "Odd one7"),
        (EntryField::Username.into(), "Maria Vogt7"),
        (EntryField::Url.into(), "https://box.example/ab7"),
        (tab, "x\ty7"),
        (line_end, "x\u{2028}y7"),
    ];
    for (number, (key, wanted)) in wanted.into_iter().enumerate() {
        app.go(cx, key.clone());
        app.keys(cx, "cmd-down");
        app.typed(cx, "7");
        let is = app.form(cx, |form| form.text(&key).to_string());
        assert!(is == wanted, "{number}");
    }
}

/// Letters that are typed and taken away again leave the value as it was, down
/// to what the input does not show.
#[gpui::test]
fn a_letter_that_is_gone_again_is_no_change(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Odd\r\none")
                .login("nora\nw", "pw\r\nmail")
                .notes("one\r\ntwo\rthree")
                .field("Plain", "x\ry")
                .add(root);
        }),
    );
    let key = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        EntryKey::new(vault.id().session(), &vault.snapshot().live_entries()[0].id)
    });
    app.with(cx, |view, window, cx| view.pick(&key, window, cx));
    app.with(cx, |view, window, cx| {
        view.edit_shown(Begin::Name, window, cx)
    });
    for field in [EntryField::Title, EntryField::Username, EntryField::Notes] {
        app.go(cx, field.clone());
        app.typed(cx, "7");
        assert!(app.form(cx, |form| form.changes() == [field.clone().into()]));
        app.keys(cx, "backspace");
        assert!(app.form(cx, |form| form.changes().is_empty()));
    }
}
