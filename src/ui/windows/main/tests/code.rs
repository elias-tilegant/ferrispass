//! The one-time code of the entry that is shown: when it is copied, what ends
//! the wait for the next one, and how long a copy of it stays.

use super::*;
use crate::app::services::one_time_code::{self, test_clock};
use crate::app::services::settings::change_in_memory;

/// How often something was copied, and what is there now.
fn copies(app: &App) -> (usize, Option<String>) {
    let ledger = app.pasteboard.ledger();
    (ledger.writes, ledger.text.clone())
}

/// The digits of the code of `key` at this moment.
fn code(app: &App, cx: &mut TestAppContext, key: &EntryKey) -> String {
    let now = cx.update(|cx| one_time_code::now(cx));
    app.state.read_with(cx, |state, _| {
        let code = state.totp_for_entry(key.as_str(), now).expect("a code");
        code.code.chars().filter(char::is_ascii_digit).collect()
    })
}

fn ends_in(cx: &mut TestAppContext, seconds: u64) {
    cx.update(|cx| test_clock::start_with(Duration::from_secs(seconds), cx));
}

fn is_waited_for(app: &App, cx: &mut TestAppContext) -> bool {
    app.view.read_with(cx, |view, _| view.waits_for_code())
}

/// The page has no digits, and its line copies them.
#[gpui::test]
fn the_line_of_the_code_copies_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    ends_in(cx, 20);
    let digits = code(&app, cx, &key);
    let page = app
        .view
        .read_with(cx, |view, _| format!("{:?}", view.vm.page()));
    assert!(!page.contains(&digits));
    app.focus_line(cx, FieldId::Code);
    app.tap(cx, "enter");
    assert_eq!(copies(&app), (1, Some(digits)));
}

/// With five seconds left it is copied. After that the next one is, and only
/// when it starts.
#[gpui::test]
fn the_next_code_is_copied_when_it_starts(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    ends_in(cx, 5);
    let old = code(&app, cx, &key);
    app.keys(cx, "alt-cmd-c");
    assert_eq!(copies(&app), (1, Some(old.clone())));

    app.wait(cx, Duration::from_millis(2_500));
    app.keys(cx, "alt-cmd-c");
    assert!(is_waited_for(&app, cx));
    app.wait(cx, Duration::from_millis(2_400));
    assert_eq!(copies(&app).0, 1, "0.1 s before the next code");
    app.wait(cx, Duration::from_millis(200));
    let new = code(&app, cx, &key);
    assert_ne!(new, old, "the test needs two codes");
    assert_eq!(copies(&app), (2, Some(new)));
    assert!(!is_waited_for(&app, cx));
}

/// Whatever ends the wait, no code is copied after that.
#[gpui::test]
fn nothing_is_copied_once_the_wait_is_over(cx: &mut TestAppContext) {
    type End = fn(&App, &mut TestAppContext);
    let ends: [(&str, usize, End); 5] = [
        ("escape", 0, |app, cx| app.keys(cx, "escape")),
        ("another copy", 1, |app, cx| app.keys(cx, "cmd-c")),
        ("a copy in another app", 0, |app, cx| {
            app.pasteboard.foreign_write("a note");
            app.wait(cx, Duration::from_millis(300));
        }),
        ("a dialog", 0, |app, cx| {
            app.open_dialog(cx);
            app.close_dialog(cx);
        }),
        ("a lock", 0, |app, cx| app.lock(cx)),
    ];
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    for (name, copied, end) in ends {
        ends_in(cx, 3);
        let before = copies(&app).0;
        app.keys(cx, "alt-cmd-c");
        assert!(is_waited_for(&app, cx), "{name}: the test needs a wait");
        end(&app, cx);
        assert!(!is_waited_for(&app, cx), "{name}");
        app.wait(cx, Duration::from_secs(5));
        assert_eq!(copies(&app).0, before + copied, "{name}");
    }
}

/// A password copied before is cleared when its time is over. Nobody copied
/// anything then, so the wait goes on.
#[gpui::test]
fn clearing_an_earlier_copy_does_not_end_the_wait(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    cx.update(|cx| change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(10)));
    ends_in(cx, 12);
    app.keys(cx, "cmd-shift-c");
    app.wait(cx, Duration::from_secs(9));
    app.keys(cx, "alt-cmd-c");
    app.wait(cx, Duration::from_millis(1_300));
    assert_eq!(copies(&app), (1, None), "the password is cleared");
    assert!(is_waited_for(&app, cx));
    app.wait(cx, Duration::from_millis(1_800));
    let new = code(&app, cx, &key);
    assert_eq!(copies(&app), (2, Some(new)));
}

/// A copied code goes when it ends, before the time from the settings and also
/// with "Never". A password keeps that time.
#[gpui::test]
fn a_copied_code_does_not_outlive_itself(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    for setting in [Some(10), None] {
        cx.update(|cx| change_in_memory(cx, |settings| settings.clipboard_clear_secs = setting));
        ends_in(cx, 8);
        app.keys(cx, "alt-cmd-c");
        app.wait(cx, Duration::from_millis(7_900));
        assert!(copies(&app).1.is_some(), "{setting:?}: cleared early");
        app.wait(cx, Duration::from_millis(100));
        assert_eq!(copies(&app).1, None, "{setting:?}: outlived its time");
    }
    app.keys(cx, "cmd-shift-c");
    app.wait(cx, Duration::from_secs(60));
    assert_eq!(app.copied().as_deref(), Some("pw-nhq"), "with Never");
}
