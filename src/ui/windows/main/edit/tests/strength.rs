//! How hard a password is to guess, on the page of its entry and in the form.

use std::time::Duration;

use super::*;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::{ListItem, Place};

const HARD: &str = "vT4-hq9_Rw7mLc2+Zx8d";

/// What the page says about the password of the entry with this title.
fn strength(app: &App, cx: &mut TestAppContext, title: &str) -> Option<String> {
    app.pick(cx, title);
    let heard = heard::again(&mut app.see(cx));
    let mut said = heard.iter().map(|node| node.value.as_str());
    let line = said.find_map(|value| value.strip_prefix("Strength, "))?;
    Some(line.to_string())
}

#[gpui::test]
fn the_page_says_how_hard_a_password_is_to_guess(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Easy").login("nora", "sommer2026").add(root);
            new("Between").login("nora", "kqzvbnwpd").add(root);
            new("Hard").login("nora", HARD).add(root);
            new("None").login("nora", "").add(root);
            new("Door").login("", "7249").add(root);
            let reference = "{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}";
            new("Another one's").login("nora", reference).add(root);
            let card = new("Card").login("", "7249").field("Number", "4000");
            card.field("PIN", "7249").add(root);
            new("Code alone").code().add(root);
        }),
    );
    for (title, says) in [
        ("Easy", Some("Easy to guess")),
        ("Between", Some("Could be stronger")),
        ("Hard", Some("Hard to guess")),
        ("None", None),
        ("Door", None),
        ("Another one's", None),
        ("Card", None),
        ("Code alone", None),
    ] {
        assert_eq!(strength(&app, cx, title).as_deref(), says, "{title}");
    }
}

/// The page and the form say the same about a password, and "Security" lists
/// the ones that both call easy. The form does not know better because the
/// user's name is in the password: "Security" would contradict it.
#[gpui::test]
fn page_form_and_security_have_one_judge(cx: &mut TestAppContext) {
    let passwords = [
        "nora",
        "Nora2026",
        "sommer",
        "Sommer!2026",
        "correcthorse",
        "kqzvbnwp",
        "nora-kqzvbnwp",
        "qwertzuiop",
        "2f9k",
        "2f9kd7xw",
        "kqzvbnwpd",
        "2f9kd7xwq1",
        "72491605",
        HARD,
    ];
    let app = open(
        cx,
        vault(|root| {
            for (at, password) in passwords.iter().enumerate() {
                let entry = new(&format!("Entry {at}")).login("nora", password);
                entry.add(root);
            }
            new("Typed").login("nora", "").add(root);
        }),
    );
    let said: Vec<String> = (0..passwords.len())
        .map(|at| strength(&app, cx, &format!("Entry {at}")).expect("it has a password"))
        .collect();
    let three: std::collections::BTreeSet<&str> = said.iter().map(|it| it.as_str()).collect();
    assert_eq!(three.len(), 3, "the test sees all three: {three:?}");

    app.go_to_security(cx);
    app.wait(cx, Duration::from_secs(2));
    let easy: Vec<String> = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("a list");
        let titles = list.items.iter().filter_map(|item| match item {
            ListItem::Entry(row) => Some(row.title.to_string()),
            _ => None,
        });
        titles.collect()
    });
    for (at, said) in said.iter().enumerate() {
        let title = format!("Entry {at}");
        assert_eq!(said == "Easy to guess", easy.contains(&title), "{title}");
    }

    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx);
    });
    for (at, password) in passwords.iter().enumerate() {
        app.edit_entry(cx, "Typed");
        app.go(cx, EntryField::Password);
        app.typed(cx, password);
        app.go(cx, EntryField::Title);
        let heard = heard::again(&mut app.see(cx));
        let is_said = heard.iter().any(|node| {
            let texts = node.texts();
            texts
                .iter()
                .any(|text| text.starts_with(&format!("{}, ", said[at])))
        });
        assert!(is_said, "the form says something else about Entry {at}");
        app.leave_the_editor(cx);
    }
}
