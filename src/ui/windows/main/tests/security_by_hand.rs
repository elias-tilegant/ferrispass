//! "Security" and "When someone leaves" with quick hands: keys that are held
//! or come one after another, the second half of a double click, and what
//! lies over the page meanwhile.

use super::menu::MenuKind;
use super::security::{click, two_weak_ones};
use super::*;
use crate::ui::vm::main::{Apart, EndDoes};

impl App {
    /// A shared vault with the page "When someone leaves" in front.
    /// The day is kept in a file, so each test has a vault of its own.
    fn someone_leaves(cx: &mut TestAppContext, vault: &str) -> Self {
        AppState::share_for_test(&path(vault));
        let app = open_locked(cx);
        app.unlock(cx, vault, two_weak_ones());
        app.lock_screen_is_gone(cx);
        app.go_to_security(cx);
        app.leave(cx);
        app
    }

    fn leave(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            view.press_end(EndDoes::SomeoneLeaves, &click(), window, cx);
        });
        assert!(self.is_leaving(cx));
    }

    fn is_leaving(&self, cx: &mut TestAppContext) -> bool {
        matches!(self.apart(cx), Some(Apart::Leaving(_)))
    }

    fn calendar_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.view
            .read_with(cx, |view, cx| view.security.day.read(cx).is_open())
    }

    fn open_calendar(&self, cx: &mut TestAppContext) {
        self.click_on(cx, "fp-day-field");
        assert!(self.calendar_is_open(cx));
    }
}

// ----------------------------------------------------------------- Escape --

/// macOS repeats Escape while it is held. That is one press, so it takes back
/// one thing, whichever that is.
#[gpui::test]
fn an_escape_that_is_held_takes_back_one_thing(cx: &mut TestAppContext) {
    let app = App::someone_leaves(cx, "Held");
    app.open_calendar(cx);
    app.hold(cx, "escape", 5);
    assert!(!app.calendar_is_open(cx));
    assert!(app.is_leaving(cx), "the calendar was all it closed");
    app.hold(cx, "escape", 5);
    assert_eq!(app.apart(cx), Some(Apart::Security));

    let mail = app.pick(cx, "Mail");
    app.open_menu(cx, MenuKind::Row);
    app.hold(cx, "escape", 5);
    assert!(!app.menu_is_open(cx));
    assert_eq!(app.shown(cx).as_ref(), Some(&mail));
    app.keys(cx, "cmd-f b a n k");
    app.hold(cx, "escape", 5);
    assert_eq!(
        app.shown(cx).as_ref(),
        Some(&mail),
        "the search, and no more"
    );
    app.hold(cx, "escape", 5);
    assert_eq!(app.shown(cx), None);
    assert_eq!(app.apart(cx), Some(Apart::Security));
}
