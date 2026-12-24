//! The window next to quick access, which works on the same vault, and the
//! window that is closed while something locks.

use super::*;
use crate::ui::windows::panel;
use crate::ui::windows::panel::tests::{keys as panel_keys, panel_is_open};

impl App {
    fn asks_about_production(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.vm.asks())
    }

    fn quick_access(&self, cx: &mut TestAppContext, keys: &str) -> AnyWindowHandle {
        cx.update(panel::open);
        cx.run_until_parked();
        let window = cx
            .update(|cx| panel::for_test(cx).0)
            .expect("the panel opened");
        panel_keys(cx, window, keys);
        window
    }

    fn quick_access_asks(&self, cx: &mut TestAppContext) -> bool {
        let vm = cx.update(|cx| panel::for_test(cx).1).expect("its model");
        vm.read_with(cx, |vm, _| vm.asks())
    }

    /// The main window is in front again.
    fn back(&self, cx: &mut TestAppContext) {
        self.window
            .update(cx, |_, window, _| window.activate_window())
            .expect("the window");
        cx.run_until_parked();
    }

    /// What closing the window does, but for hiding the app, which the test
    /// platform cannot do.
    fn close_the_window(&self, cx: &mut TestAppContext) {
        cx.update(|cx| lock_all(LockReason::WindowClosed, cx));
        self.see(cx).deactivate_window();
        cx.run_until_parked();
    }

    fn holds_nothing(&self, cx: &mut TestAppContext) {
        assert!(!self.is_open(cx), "it is locked");
        self.view.read_with(cx, |view, _| {
            assert_eq!(view.vm.query(), "");
            assert!(view.vm.page().is_none() && view.vm.list().is_none());
            assert!(view.vm.sidebar().is_none() && view.vm.selected().is_none());
            assert!(!view.vm.asks() && view.vm.next_end().is_none());
            assert!(view.told.is_none() && view.news.is_none() && view.menu.is_none());
        });
        assert!(self.at(cx, "fp-main-window").is_none(), "the lock screen");
    }
}

/// The window asks about a system, and somebody signs in to it in quick
/// access. The window asks no more, and Return signs in there as well.
#[gpui::test]
fn a_yes_in_quick_access_counts_in_the_window(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    assert!(app.asks_about_production(cx));

    app.quick_access(cx, "n h p enter");
    assert!(app.quick_access_asks(cx), "each asks for itself");
    assert!(app.asks_about_production(cx), "nobody has answered");
    app.wait(cx, Duration::from_millis(300));
    let window = cx.update(|cx| panel::for_test(cx).0).expect("still open");
    panel_keys(cx, window, "enter");
    assert_eq!(launches().len(), 1, "yes");
    assert!(!panel_is_open(cx));
    assert!(!app.asks_about_production(cx), "it was answered");
    let drawn = app.view.read_with(cx, |view, _| {
        let page = view.vm.page().and_then(Page::entry).expect("the page");
        page.question.is_some()
    });
    assert!(!drawn, "nor does the page say it");

    app.back(cx);
    app.wait(cx, Duration::from_millis(300));
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 2, "once per system");
}

/// The other way round.
#[gpui::test]
fn a_yes_in_the_window_counts_in_quick_access(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    app.wait(cx, Duration::from_millis(300));
    let window = app.quick_access(cx, "n h p enter");
    assert!(app.quick_access_asks(cx));

    // The large button of the window, while the panel still stands there.
    app.with(cx, |view, window, cx| {
        let now = cx.background_executor().now();
        view.press(crate::ui::vm::main::PressedBy::Click, now, window, cx);
    });
    assert_eq!(launches().len(), 1, "yes");
    assert!(!app.quick_access_asks(cx), "it was answered");
    panel_keys(cx, window, "enter");
    assert_eq!(launches().len(), 2, "once per system");

    // Both ask again after a lock.
    app.lock(cx);
    app.unlock(cx, "Work", consultant());
    app.quick_access(cx, "n h p enter");
    assert!(app.quick_access_asks(cx));
    cx.update(panel::close);
    app.back(cx);
    app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    assert!(app.asks_about_production(cx));
    assert_eq!(launches().len(), 2);
}

/// Command-O in quick access shows the entry in the window: in the folder
/// that is open, in another one, and behind a search.
#[gpui::test]
fn quick_access_shows_its_entry_in_the_window(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let portal = app.id(cx, "Ticket portal");
    let mailbox = app.id(cx, "Mailbox");
    let folder = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let folder = vault.snapshot().find_entry_group_id(portal.as_str());
        folder.expect("the folder of the portal")
    });
    let in_the_list = |cx: &mut TestAppContext, key: &EntryKey| {
        app.view.read_with(cx, |view, _| {
            view.vm.list().is_some_and(|list| list.row(key).is_some())
        })
    };

    app.with(cx, |view, window, cx| {
        view.go_to(Place::Group(folder.clone()), window, cx);
    });
    app.quick_access(cx, "t i c k e t cmd-o");
    assert_eq!(app.shown(cx).as_ref(), Some(&portal), "in this folder");
    let place = app.view.read_with(cx, |view, _| view.vm.place().clone());
    assert_eq!(place, Place::Group(folder), "which stays open");

    // The search from a moment ago is still there.
    app.quick_access(cx, "cmd-a m a i l cmd-o");
    assert_eq!(app.shown(cx).as_ref(), Some(&mailbox), "in another one");
    assert!(in_the_list(cx, &mailbox));

    app.back(cx);
    app.keys(cx, "cmd-f n h q");
    app.quick_access(cx, "cmd-a t i c k e t cmd-o");
    assert_eq!(app.shown(cx).as_ref(), Some(&portal), "behind a search");
    assert!(in_the_list(cx, &portal));
    let query = app
        .view
        .read_with(cx, |view, _| view.vm.query().to_string());
    assert_eq!(query, "", "which has ended");
}

/// Everything is locked from quick access while the window is open behind it.
#[gpui::test]
fn a_lock_from_quick_access_leaves_the_window_empty(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h p enter");
    assert!(app.asks_about_production(cx));
    app.quick_access(cx, "cmd-l");
    assert!(!panel_is_open(cx));
    app.holds_nothing(cx);
}

/// The window is closed, or there is none any more, when something locks:
/// its view keeps nothing for the moment it comes back.
#[gpui::test]
fn a_lock_behind_a_closed_window_leaves_nothing_in_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h q");
    app.keys(cx, "cmd-y");
    app.see(cx).deactivate_window();
    app.lock(cx);
    app.holds_nothing(cx);

    app.unlock(cx, "Work", consultant());
    app.pick(cx, "NHQ 100");
    let App {
        state,
        view,
        window,
        ..
    } = app;
    let view = {
        let kept = view.downgrade();
        drop(view);
        kept
    };
    window
        .update(cx, |_, window, _| window.remove_window())
        .expect("the window");
    cx.run_until_parked();
    assert!(view.upgrade().is_none(), "the view goes with its window");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert!(!state.has_any_unlocked(), "it locks without a window");
    });
}

/// Closing the window during the question is no answer, and it does not
/// stand there when the window comes back.
#[gpui::test]
fn the_question_goes_when_the_window_closes(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    assert!(app.asks_about_production(cx));
    app.close_the_window(cx);
    app.holds_nothing(cx);

    app.back(cx);
    app.unlock(cx, "Work", consultant());
    app.pick(cx, "NHP 100");
    app.wait(cx, Duration::from_secs(1));
    assert!(!app.asks_about_production(cx));
    app.keys(cx, "enter");
    assert!(app.asks_about_production(cx), "it asks from the start");
    assert!(launches().is_empty());
}

/// The window comes back after a lock as a window that was just opened: no
/// search, no entry, and the yes from before the lock is gone.
#[gpui::test]
fn after_a_lock_the_window_starts_anew(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    app.wait(cx, Duration::from_millis(300));
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1);
    app.keys(cx, "cmd-f t i c");
    app.close_the_window(cx);
    app.holds_nothing(cx);

    app.back(cx);
    app.unlock(cx, "Work", consultant());
    assert_eq!(app.shown(cx), None);
    let (query, rows) = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("the list");
        (view.vm.query().to_string(), list.head.count)
    });
    assert_eq!((query.as_str(), rows), ("", 5));
    app.lock_screen_is_gone(cx);
    app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    assert!(app.asks_about_production(cx), "the lock took the yes");
    assert_eq!(launches().len(), 1);
}
