//! What is pasted into the fields of the first start, and the edit keys where
//! a field has nothing for them to do.

use super::*;
use crate::sync::link::FileLink;
use crate::ui::ds::components::main_window::heard::{self, Heard};

const EDITS: [&str; 4] = ["cmd-c", "cmd-x", "cmd-z", "cmd-shift-z"];

fn paste(app: &Start, cx: &mut TestAppContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    app.keys(cx, "cmd-v");
    cx.run_until_parked();
}

/// Whether the page says that it did not take a paste of several lines, and
/// whether VoiceOver reads that out by itself.
fn says(app: &Start, cx: &mut TestAppContext) -> (bool, bool) {
    let sentence = tr!("common.pasted.lines");
    let heard = heard::again(&mut app.see(cx));
    let said: Vec<&Heard> = heard
        .iter()
        .filter(|node| node.texts().contains(&&*sentence))
        .collect();
    (
        !said.is_empty(),
        said.iter().any(|node| node.live.is_some()),
    )
}

/// Nothing is made up in a password: one with a line break in the middle is
/// not taken, on none of the pages with a field for one, and what stood there
/// stays.
#[gpui::test]
fn a_password_of_two_lines_is_not_taken(cx: &mut TestAppContext) {
    let app = start(cx);
    app.up_to_the_words(cx, "Aus einer Mail");
    app.keys(cx, "escape");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    for (step, field) in [(Step::Own, 0), (Step::Confirm, 1), (Step::Unlock, 2)] {
        if step == Step::Unlock {
            cx.update(|cx| lock_all(LockReason::Key, cx));
            let file = no_vault("Aus einer Mail, aber anders");
            cx.update(|cx| incoming::open(file, cx));
            cx.run_until_parked();
        }
        app.on(cx, step);
        let stands = |cx: &mut TestAppContext, text: &str| app.secrets(cx)[field] == text;
        app.type_text(cx, "before");
        paste(&app, cx, "one\r\ntwo");
        assert!(stands(cx, "before"), "{step:?}");
        assert_eq!(says(&app, cx), (true, true), "{step:?}");
        app.type_text(cx, "x");
        assert_eq!(says(&app, cx), (false, false), "{step:?}");

        app.keys(cx, "cmd-a");
        paste(&app, cx, "regen tuba blechdach sieben\r\n");
        assert!(stands(cx, "regen tuba blechdach sieben"), "{step:?}");
        // It goes with the page.
        paste(&app, cx, "one\ntwo");
        assert_eq!(says(&app, cx), (true, true), "{step:?}");
        if step == Step::Own {
            app.keys(cx, "enter");
            assert_eq!(says(&app, cx), (false, false), "on the next page");
        }
    }
    cx.update(|cx| lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    assert_eq!(says(&app, cx), (false, false), "after a lock");
}

/// The repetition was another one and is gone, and the hint with it.
#[gpui::test]
fn a_hint_goes_with_a_wrong_repetition(cx: &mut TestAppContext) {
    let app = start(cx);
    app.up_to_the_own_one(cx, "Zweimal anders", "regen tuba blechdach sieben");
    app.type_text(cx, "regen");
    paste(&app, cx, "one\ntwo");
    assert!(says(&app, cx).0);
    app.keys(cx, "enter");
    app.on(cx, Step::Confirm);
    assert_eq!(app.secrets(cx)[1], "");
    assert!(!says(&app, cx).0);
}

/// The names keep the words of two lines apart, and a mail around a link is a
/// mail.
#[gpui::test]
fn other_fields_take_the_words(cx: &mut TestAppContext) {
    let app = start(cx);
    app.keys(cx, "1");
    app.type_name(cx, "");
    paste(&app, cx, "Our\r\nHome\r\n");
    let name = app
        .view
        .read_with(cx, |view, cx| view.name.read(cx).value());
    assert_eq!(name, "Our Home");
    app.keys(cx, "escape");
    app.keys(cx, "3");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Link));
    paste(&app, cx, &format!("Here it is:\r\n{LINK}\r\nBye\r\n"));
    let found = app.with(cx, |view, _, cx| {
        let join = view.joins(cx).expect("the way to a shared vault");
        join.link().is_some()
    });
    assert!(found);
}

/// The link to a shared vault comes in a mail, and mails wrap long lines.
#[gpui::test]
fn a_wrapped_link_is_one_again(cx: &mut TestAppContext) {
    let app = start(cx);
    app.keys(cx, "3");
    assert_eq!(app.page(cx), Page::Join(JoinPage::Link));
    let (front, rest) = LINK.split_at(LINK.len() - 6);
    paste(&app, cx, &format!("{front}\r\n{rest}\r\n"));
    let whole = FileLink::from_pasted(LINK);
    let is_whole = app.with(cx, |view, _, cx| {
        let join = view.joins(cx).expect("the way to a shared vault");
        join.link().is_some() && join.link() == whole.as_ref()
    });
    assert!(is_whole);
}

/// Behind the first start there is nothing a key could reach, and it stays so.
#[gpui::test]
fn a_key_with_nothing_to_do_in_a_field_does_nothing(cx: &mut TestAppContext) {
    let app = start(cx);
    let try_all = |cx: &mut TestAppContext| {
        cx.write_to_clipboard(ClipboardItem::new_string("from elsewhere".into()));
        let page = app.page(cx);
        for key in EDITS {
            app.keys(cx, key);
            let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
            let is_the_same = clipboard.as_deref() == Some("from elsewhere");
            assert!(is_the_same, "{page:?} {key}");
            assert_eq!(app.page(cx), page, "{key}");
        }
    };
    app.keys(cx, "3");
    try_all(cx);
    app.keys(cx, "escape");
    app.keys(cx, "1");
    app.type_name(cx, "");
    try_all(cx);
    app.keys(cx, "escape");
    app.up_to_the_words(cx, "Nichts zu tun");
    app.keys(cx, "escape");
    app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
    app.on(cx, Step::Own);
    try_all(cx);
    app.type_text(cx, "regen tuba blechdach sieben");
    app.keys(cx, "enter");
    app.on(cx, Step::Confirm);
    try_all(cx);
}
