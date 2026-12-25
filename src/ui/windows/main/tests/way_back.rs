//! "Back" out of "Security" and the pages beside it: the rows are as far down
//! as they were, and the keyboard is where it was.

use std::collections::HashMap;

use super::*;
use crate::app::actions::OpenWhatsNew;
use crate::ui::vm::main::tests::differences::one_of_each;
use crate::ui::vm::main::{Apart, SidebarItem, Zone};

/// More entries than the window has room for, with passwords that are easy to
/// guess, so that "Security" has a long list too.
fn many() -> VaultDocument {
    vault(|root| {
        for number in 0..120 {
            new(&format!("Entry {number:03}"))
                .login("nora", "monkey12")
                .add(root);
        }
    })
}

impl App {
    /// The upper edge of the row that is selected.
    fn row_is_at(&self, cx: &mut TestAppContext) -> Pixels {
        self.see(cx);
        self.view.read_with(cx, |view, cx| {
            let rows = view.rows_pane.read(cx);
            rows.place_of(view.vm.selected()).0
        })
    }

    fn rows_are_down(&self, cx: &mut TestAppContext) -> Pixels {
        self.see(cx);
        self.view
            .read_with(cx, |view, cx| view.rows_pane.read(cx).top())
    }

    fn rows_go_down(&self, cx: &mut TestAppContext, by: f32) {
        let list = self.at(cx, "fp-entry-list").expect("the list").center();
        self.see(cx).simulate_event(gpui::ScrollWheelEvent {
            position: list,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-by))),
            ..Default::default()
        });
        cx.run_until_parked();
    }

    fn list_is_in_view(&self, cx: &mut TestAppContext) -> bool {
        let list = self.at(cx, "fp-entry-list").expect("the list");
        let row = self.row_is_at(cx);
        list.top() <= row && row < list.bottom()
    }
}

/// The head of the page is higher than that of the place, and the rows make up
/// for it while one of them shows. They are not moved by it on the way back.
#[gpui::test]
fn the_rows_are_where_they_were(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    for query in ["", "entry"] {
        if !query.is_empty() {
            app.keys(cx, "cmd-f e n t r y");
        }
        app.pick(cx, "Entry 071");
        app.keys(cx, "down");
        let picked = app.shown(cx);
        for by in [0., 60., 900.] {
            // Also when somebody has scrolled the row out of view.
            app.rows_go_down(cx, by);
            let before = (app.row_is_at(cx), app.rows_are_down(cx));
            assert!(before.1 > px(0.), "it is scrolled");
            app.go_to_security(cx);
            assert_eq!(app.rows_are_down(cx), px(0.));
            app.rows_go_down(cx, 300.);
            // Escape leaves the search field first.
            app.with(cx, |view, window, cx| view.focus_list(window, cx));
            app.keys(cx, "escape");
            assert_eq!(app.apart(cx), None);
            assert_eq!(app.shown(cx), picked);
            assert_eq!((app.row_is_at(cx), app.rows_are_down(cx)), before, "{by}");
            let typed = app
                .view
                .read_with(cx, |view, cx| view.search.read(cx).value().to_string());
            assert_eq!(typed, query, "and the search is in its field");
        }
    }
}

/// The entry is gone by then. The one next to it is selected, and in view.
#[gpui::test]
fn the_neighbor_of_what_is_gone_is_in_view(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Entry 100");
    app.keys(cx, "up down");
    app.go_to_security(cx);
    app.the_sync_does(cx, |database| {
        for number in 40..=100 {
            change_entry(database, &format!("Entry {number:03}"), |entry| {
                entry.remove();
            });
        }
    });
    app.keys(cx, "escape");
    assert_eq!(app.title(cx).as_deref(), Some("Entry 101"));
    assert!(app.list_is_in_view(cx));
    assert!(app.list_has_the_keys(cx));
}

/// Whoever came with the keyboard has it there again: on the row in the
/// sidebar, in the search field, or in the list.
#[gpui::test]
fn the_keyboard_is_where_it_was(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Entry 003");
    let searches = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.search_has_focus(window, cx))
    };

    app.keys_on(cx, Zone::Foot, "Security");
    app.keys(cx, "enter");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None);
    assert!(app.keys_are_in_the_sidebar(cx));

    app.keys(cx, "cmd-f 0 0 4");
    assert!(searches(cx));
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "escape");
    assert!(searches(cx));
    assert_eq!(app.title(cx).as_deref(), Some("Entry 004"));

    app.keys(cx, "escape");
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.go_to_security(cx);
    app.keys(cx, "escape");
    assert!(app.list_has_the_keys(cx));
}

/// From an entry of the page to its overview nobody goes back to where they
/// came from: the keyboard stays in the list.
#[gpui::test]
fn the_overview_is_no_way_back_for_the_keyboard(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.keys_on(cx, Zone::Foot, "Security");
    app.keys(cx, "enter");
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "down");
    assert!(app.shown(cx).is_some());
    app.keys(cx, "escape");
    assert_eq!(
        (app.apart(cx), app.shown(cx)),
        (Some(Apart::Security), None)
    );
    assert!(app.list_has_the_keys(cx));
    app.keys(cx, "escape");
    assert!(app.keys_are_in_the_sidebar(cx));
}

/// Several steps between two frames. Each list is as far down as it was the
/// last time it was there, and one that is new begins at its top.
#[gpui::test]
fn every_list_has_its_own_place(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.rows_go_down(cx, 900.);
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| {
        let place = SidebarItem::Place(Place::AllItems);
        view.open_row(&place, &ClickEvent::default(), window, cx);
        view.open_security(window, cx);
    });
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None);
    assert_eq!(app.rows_are_down(cx), px(0.), "the place began anew");

    app.rows_go_down(cx, 900.);
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| {
        view.go_back(window, cx);
        view.catch_up(window, cx);
        view.open_security(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(app.apart(cx), Some(Apart::Security));
    assert_eq!(app.rows_are_down(cx), px(0.), "and so does the page");
}

/// There are fewer rows by then than it was scrolled down. The last ones are on
/// the screen, and not the room below them.
#[gpui::test]
fn a_shorter_list_ends_at_its_last_row(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Entry 002");
    app.rows_go_down(cx, 9_000.);
    app.go_to_security(cx);
    app.the_sync_does(cx, |database| {
        for number in 40..120 {
            change_entry(database, &format!("Entry {number:03}"), |entry| {
                entry.remove();
            });
        }
    });
    app.keys(cx, "escape");
    // The first frame has rows already. No other one has to come.
    let list = app.at(cx, "fp-entry-list").expect("the list");
    let row = app.at(cx, "fp-entry-row").expect("a row");
    assert!(list.top() < row.bottom() && row.top() < list.bottom());
    assert_eq!(app.title(cx).as_deref(), Some("Entry 002"));
    let last = app.id(cx, "Entry 039");
    let (top, bottom) = app
        .view
        .read_with(cx, |view, cx| view.rows_pane.read(cx).place_of(Some(&last)));
    assert!(list.top() < top && bottom <= list.bottom());
    assert!(bottom > list.bottom() - px(40.), "and nothing below it");
}

/// What was there before the page about a version is behind it, and what it
/// leads to leads back there.
#[gpui::test]
fn the_page_about_a_version_is_no_step(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Entry 050");
    app.keys(cx, "cmd-f");
    app.dispatch(cx, &OpenWhatsNew);
    app.go_to_security(cx);
    app.keys(cx, "escape");
    app.view
        .read_with(cx, |view, _| assert!(!view.shows_news()));
    assert_eq!(app.apart(cx), None);
    assert_eq!(app.title(cx).as_deref(), Some("Entry 050"));
    let searches = app.with(cx, |view, window, cx| view.search_has_focus(window, cx));
    assert!(searches, "the keyboard was there before both");
}

/// The page can end while nobody presses anything. The keyboard stays in the
/// list then, and the rows are where they were.
#[gpui::test]
fn a_page_that_ends_shows_the_rows_as_they_were(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Entry 071");
    app.keys(cx, "down");
    let before = (app.shown(cx), app.rows_are_down(cx));
    app.is_asked(cx, one_of_each().1, HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    assert_eq!(app.rows_are_down(cx), px(0.));
    app.is_asked(cx, Vec::new(), HashMap::new());
    assert_eq!(app.apart(cx), None);
    assert_eq!((app.shown(cx), app.rows_are_down(cx)), before);
    assert!(app.list_has_the_keys(cx));
    assert!(app.with(cx, |view, _, _| view.security.ways.is_empty()));
}

/// A place ends the way, and so does a lock.
#[gpui::test]
fn a_place_and_a_lock_end_the_way(cx: &mut TestAppContext) {
    let app = open(cx, many());
    app.lock_screen_is_gone(cx);
    let ways = |cx: &mut TestAppContext| app.with(cx, |view, _, _| view.security.ways.len());
    app.go_to_security(cx);
    assert_eq!(ways(cx), 1);
    app.with(cx, |view, window, cx| {
        let place = SidebarItem::Place(Place::Favorites);
        view.open_row(&place, &ClickEvent::default(), window, cx);
    });
    assert_eq!(ways(cx), 0);
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None);
    app.go_to_security(cx);
    app.lock(cx);
    let left = app.view.read_with(cx, |view, _| view.security.ways.len());
    assert_eq!(left, 0);
}
