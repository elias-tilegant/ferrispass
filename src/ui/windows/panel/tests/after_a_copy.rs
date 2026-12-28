//! What Escape does once something was copied: the job is done, so one press
//! closes the panel, and the search is there when it opens again, as after
//! Cmd+W. Typing, an empty search and a copy that did not happen leave Escape
//! as it was.

use gpui::{Pixels, Point, VisualTestContext};

use super::apps::{bounds, click, run_command, sales};
use super::*;
use crate::app::services::one_time_code::test_clock;

/// Two entries that the same search finds, the first with everything there is
/// to copy.
fn entries() -> [Fixture; 2] {
    [
        sales(),
        entry("Sales portal").user("nora").password("sp-portal"),
    ]
}

/// The panel with "sales" typed, on the entry that has a code.
fn searched(app: &Harness, cx: &mut TestAppContext) -> AnyWindowHandle {
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    if app.selected_title(cx).as_deref() != Some("Salesforce") {
        keys(cx, panel, "down");
    }
    assert_eq!(app.selected_title(cx).as_deref(), Some("Salesforce"));
    look(cx, panel);
    panel
}

/// The arrow to the entry without a code, wherever the search lists it.
fn to_the_other(app: &Harness, cx: &mut TestAppContext) -> &'static str {
    let at = app.vm(cx).read_with(cx, |vm, _| vm.selection().index());
    if at == Some(0) { "down" } else { "up" }
}

fn click_row(cx: &mut TestAppContext, panel: AnyWindowHandle, at: Point<Pixels>) {
    let mut window = VisualTestContext::from_window(panel, cx);
    window.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
}

fn forget(app: &Harness, cx: &mut TestAppContext) {
    cx.update(close);
    app.vm(cx).update(cx, |vm, _| vm.forget());
    cx.run_until_parked();
}

/// One Escape closes the panel, and the search is still there when it opens
/// again. There Escape is as before: nothing was copied in that opening.
fn assert_escape_closes(app: &Harness, cx: &mut TestAppContext, after: &str) {
    let panel = panel_window(cx).unwrap_or_else(|| panic!("{after} closed the panel"));
    keys_at_once(cx, panel, "escape");
    assert!(!panel_is_open(cx), "{after}: Escape left the panel open");
    let panel = app.open_panel(cx);
    assert_eq!(app.query(cx), "sales", "{after}: the search is gone");
    keys_at_once(cx, panel, "escape");
    assert!(panel_is_open(cx), "{after}: closed without a copy");
    assert_eq!(app.query(cx), "", "{after}");
    forget(app, cx);
}

/// One Escape empties the search, and the next one closes the panel.
fn assert_escape_empties(app: &Harness, cx: &mut TestAppContext, after: &str) {
    let panel = panel_window(cx).unwrap_or_else(|| panic!("{after} closed the panel"));
    assert!(!app.query(cx).is_empty(), "{after}: nothing to empty");
    keys_at_once(cx, panel, "escape");
    assert!(panel_is_open(cx), "{after}: Escape closed the panel");
    assert_eq!(app.query(cx), "", "{after}");
    keys_at_once(cx, panel, "escape");
    assert!(!panel_is_open(cx), "{after}: the second Escape");
    forget(app, cx);
}

/// Every way to copy: the keys, a click on a card, a row of the action list,
/// and text selected in the search, which the field copies itself.
#[gpui::test]
fn after_a_copy_one_escape_closes_and_the_search_stays(cx: &mut TestAppContext) {
    let app = open_app(cx, &entries());
    for way in [
        "cmd-c",
        "cmd-shift-c",
        "alt-cmd-c",
        "cmd-shift-l",
        "a click",
        "the action list",
        "selected text",
    ] {
        let panel = searched(&app, cx);
        cx.update(|cx| test_clock::start_with(Duration::from_secs(20), cx));
        let before = app.copied().0;
        let mut copies = 1;
        match way {
            "a click" => click(cx, panel, "fp-preview-user"),
            "the action list" => {
                keys(cx, panel, "cmd-k");
                run_command(cx, panel, CommandId::ENTRY_COPY_PASSWORD);
            }
            "selected text" => {
                keys_at_once(cx, panel, "cmd-a cmd-c");
                copies = 0;
            }
            key => keys(cx, panel, key),
        }
        assert_eq!(app.copied().0, before + copies, "{way} copied nothing");
        assert_escape_closes(&app, cx, way);
    }
}

/// Return copies where that is the main action.
#[gpui::test]
fn return_that_copies_counts_as_well(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Sales VPN").user("nora").password("sp-vpn")]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    keys(cx, panel, "enter");
    assert_eq!(app.copied(), (1, Some("sp-vpn".to_string())));
    assert_escape_closes(&app, cx, "Return");
}

/// While the panel waits for the next one-time code Escape ends the wait and
/// nothing else, and nothing was copied then. Once the code is there it
/// closes.
#[gpui::test]
fn a_code_counts_once_it_was_copied(cx: &mut TestAppContext) {
    let app = open_app(cx, &entries());
    let ending = |cx: &mut TestAppContext| {
        let panel = searched(&app, cx);
        cx.update(|cx| test_clock::start_with(Duration::from_secs(3), cx));
        keys_at_once(cx, panel, "alt-cmd-c");
        let vm = app.vm(cx);
        assert!(vm.read_with(cx, |vm, _| vm.waiting_code().is_some()));
        panel
    };
    let panel = ending(cx);
    keys_at_once(cx, panel, "escape");
    assert_eq!(app.query(cx), "sales", "the wait first");
    assert_escape_empties(&app, cx, "a wait that was ended");
    assert_eq!(app.copied().0, 0);

    ending(cx);
    cx.executor().advance_clock(Duration::from_millis(3_100));
    cx.run_until_parked();
    assert_eq!(app.copied().0, 1, "the next code");
    assert_escape_closes(&app, cx, "the code that was waited for");
}

/// Looking at another entry, opening the action list and the end of the copy
/// on the clipboard do not take the copy back: it was what somebody came for.
/// What lies on top still goes first.
#[gpui::test]
fn another_entry_does_not_end_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &entries());
    for then in ["down up", "up down", "cmd-2", "cmd-1", "a click", "cleared"] {
        let panel = searched(&app, cx);
        keys(cx, panel, "cmd-shift-c");
        match then {
            "a click" => {
                let row = bounds(cx, panel, "fp-row");
                click_row(cx, panel, row.center());
            }
            "cleared" => {
                cx.executor().advance_clock(Duration::from_secs(120));
                cx.run_until_parked();
                assert_eq!(app.copied().1, None, "the test needs a cleared copy");
            }
            pressed => keys_at_once(cx, panel, pressed),
        }
        assert_escape_closes(&app, cx, then);
    }

    let panel = searched(&app, cx);
    keys(cx, panel, "cmd-shift-c cmd-k escape");
    assert!(panel_is_open(cx), "the action list first");
    assert_escape_closes(&app, cx, "the action list");
}

/// Whoever types on goes on searching, and an empty search was emptied by
/// somebody who stays.
#[gpui::test]
fn typing_ends_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &entries());
    let panel = searched(&app, cx);
    keys(cx, panel, "cmd-shift-c");
    type_into(cx, panel, "f");
    assert_escape_empties(&app, cx, "one letter more");

    let panel = searched(&app, cx);
    keys(cx, panel, "cmd-shift-c backspace");
    assert_escape_empties(&app, cx, "one letter less");

    let panel = searched(&app, cx);
    keys(cx, panel, "cmd-shift-c cmd-a backspace");
    assert_eq!(app.query(cx), "");
    type_into(cx, panel, "sales");
    assert_escape_empties(&app, cx, "the same search again");
}

/// Nothing was copied, so nothing is done: a key that came too early, one for
/// a value the entry does not have, and a clipboard that refused. That holds
/// after a copy that worked too, for the last try is the one somebody waits
/// for.
#[gpui::test]
fn a_copy_that_did_not_happen_leaves_escape_as_it_was(cx: &mut TestAppContext) {
    let app = open_app(cx, &entries());
    for (first, refused) in [
        ("", "too early"),
        ("", "no such value"),
        ("", "the clipboard"),
        ("cmd-c", "too early"),
        ("cmd-c", "no such value"),
        ("cmd-c", "the clipboard"),
    ] {
        let panel = searched(&app, cx);
        if !first.is_empty() {
            keys(cx, panel, first);
        }
        let before = app.copied().0;
        match refused {
            "too early" => {
                let arrow = to_the_other(&app, cx);
                keys_at_once(cx, panel, &format!("{arrow} cmd-shift-c"));
            }
            "no such value" => {
                let arrow = to_the_other(&app, cx);
                keys_at_once(cx, panel, arrow);
                assert_eq!(app.selected_title(cx).as_deref(), Some("Sales portal"));
                keys(cx, panel, "cmd-shift-l");
            }
            _ => {
                app.pasteboard.fail_writes(true);
                keys(cx, panel, "cmd-shift-c");
                app.pasteboard.fail_writes(false);
            }
        }
        assert_eq!(app.copied().0, before, "{refused}: the test needs none");
        assert_escape_empties(&app, cx, &format!("{first} {refused}"));
    }
}

/// The same with a press that came too early and was for no copy: whoever
/// wanted more than the copy is not done.
#[gpui::test]
fn a_press_that_came_too_early_leaves_escape_as_it_was(cx: &mut TestAppContext) {
    let system = entry("Sales NHD 200")
        .user("NWEISS_DEV")
        .password("sp-nhd")
        .field("SAP_HOST", "nhd.example")
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", "200");
    let app = open_app(cx, &[sales(), system]);
    let panel = searched(&app, cx);
    keys(cx, panel, "cmd-shift-c");
    let arrow = to_the_other(&app, cx);
    keys_at_once(cx, panel, &format!("{arrow} enter"));
    assert_eq!(app.selected_title(cx).as_deref(), Some("Sales NHD 200"));
    assert_eq!(status(cx), Some(tr!("quick.footer.press_again")));
    assert!(launches().is_empty());
    assert_escape_empties(&app, cx, "Return that came too early");
}

/// Before a production system the bar asks. The question goes first, and
/// nothing was copied by it.
#[gpui::test]
fn a_question_is_no_copy(cx: &mut TestAppContext) {
    let production = entry("NHP 100")
        .user("N.WEISS")
        .password("sp-prd")
        .field("SAP_HOST", "nhp.example")
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", "100");
    let app = open_app(cx, &[production.clone(), production]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    keys(cx, panel, "cmd-shift-c");
    assert!(asked(cx).is_some(), "the test needs a question");
    keys_at_once(cx, panel, "escape");
    assert!(panel_is_open(cx), "the question first");
    assert_eq!(app.copied().0, 0);
}
