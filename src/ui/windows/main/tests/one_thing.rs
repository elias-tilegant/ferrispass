//! One key does one thing, and what is over leaves nothing behind: no wait,
//! no question and no keyboard on a button that is gone.

use gpui_component::input;

use super::menu::MenuKind;
use super::trash::without_a_trash;
use super::*;
use crate::app::actions::{DeleteEntry, MainMoveDown, MainMoveUp};
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::one_time_code::test_clock;
use crate::ui::vm::main::ListKind;

const A_MOMENT: Duration = Duration::from_millis(400);

impl App {
    fn waits(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.waits_for_code())
    }

    /// Asks for the code of the entry that is shown in its last seconds.
    fn wait_for_the_code(&self, cx: &mut TestAppContext) {
        cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
        self.keys(cx, "alt-cmd-c");
        assert!(self.waits(cx));
    }

    fn searched_for(&self, cx: &mut TestAppContext) -> String {
        self.view
            .read_with(cx, |view, cx| view.search.read(cx).value().to_string())
    }

    /// Whether the arrow keys move in the list.
    fn arrows_work(&self, cx: &mut TestAppContext) -> bool {
        let first = self.shown(cx);
        self.dispatch(cx, &MainMoveDown);
        let second = self.shown(cx);
        self.dispatch(cx, &MainMoveUp);
        first != second || self.shown(cx) != second
    }
}

/// Escape closes what was opened last. A menu or a question over the page
/// came after the wait for a code, unless it was there when that began.
#[gpui::test]
fn escape_closes_what_came_last_first(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.wait_for_the_code(cx);
    app.open_menu(cx, MenuKind::Entry);
    app.keys(cx, "escape");
    assert!(!app.menu_is_open(cx) && app.waits(cx), "the menu first");
    app.keys(cx, "enter");
    assert!(app.asks(cx) && app.waits(cx));
    app.keys(cx, "escape");
    assert!(!app.asks(cx) && app.waits(cx), "the question first");
    app.keys(cx, "escape");
    assert!(!app.waits(cx));

    // The other way round: the question was there before.
    app.keys(cx, "enter");
    app.wait_for_the_code(cx);
    assert!(app.asks(cx));
    app.keys(cx, "escape");
    assert!(app.asks(cx) && !app.waits(cx), "the wait first");
    app.keys(cx, "escape");
    assert!(!app.asks(cx));

    // One was there before, and another one opened after it.
    app.keys(cx, "enter");
    app.wait_for_the_code(cx);
    for kind in [MenuKind::Entry, MenuKind::Row] {
        app.open_menu(cx, kind);
        app.keys(cx, "escape");
        assert!(!app.menu_is_open(cx) && app.waits(cx), "the menu first");
    }
    app.keys(cx, "cmd-shift-n");
    assert!(app.naming(cx).is_some());
    app.keys(cx, "escape");
    assert!(app.naming(cx).is_none() && app.waits(cx), "the name first");
}

/// The question whether to delete takes the place of the one that was there
/// when the wait began.
#[gpui::test]
fn escape_closes_a_question_that_came_after_another(cx: &mut TestAppContext) {
    let app = open(cx, without_a_trash());
    let key = app.pick(cx, "NHP 100");
    app.keys(cx, "enter");
    assert!(app.asks(cx));
    app.wait_for_the_code(cx);
    app.keys(cx, "cmd-backspace");
    let asks_to_delete =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.asks_to_delete(&key));
    assert!(asks_to_delete(cx) && !app.asks(cx) && app.waits(cx));
    app.keys(cx, "escape");
    assert!(!asks_to_delete(cx) && app.waits(cx), "the question first");
    app.keys(cx, "escape");
    assert!(!app.waits(cx));
}

/// Whoever edits the entry does not wait for its code any more, and nothing
/// arrives on the clipboard meanwhile.
#[gpui::test]
fn the_editor_ends_the_wait(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.wait_for_the_code(cx);
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx) && !app.waits(cx));
    let before = app.copied();
    app.wait(cx, Duration::from_secs(10));
    assert_eq!(app.copied(), before);
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx) && !app.waits(cx));
}

/// A copy from quick access takes the place of the code that would come. The
/// window does not go on to say that it waits for one.
#[gpui::test]
fn a_copy_elsewhere_ends_the_wait_at_once(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.wait_for_the_code(cx);
    cx.update(|cx| {
        ClipboardService::handle(cx).update(cx, |service, cx| {
            let value = zeroize::Zeroizing::new("from quick access".to_string());
            service.write_secret(value, None, cx).expect("a copy");
        });
    });
    cx.run_until_parked();
    assert!(!app.waits(cx));
    app.wait(cx, Duration::from_secs(10));
    assert_eq!(app.copied().as_deref(), Some("from quick access"));
}

/// ⌘Z in the search field takes an entry back, and held down it does nothing
/// else: neither another entry nor the text follows. Held down in the text it
/// goes on with the text.
#[gpui::test]
fn a_held_undo_does_one_thing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h");
    let mut gone = Vec::new();
    for _ in 0..2 {
        gone.extend(app.shown(cx));
        app.dispatch(cx, &DeleteEntry);
    }
    let in_trash = |cx: &mut TestAppContext| {
        let gone = gone.iter();
        gone.map(|key| app.in_trash(cx, key) == Some(true))
            .collect::<Vec<_>>()
    };
    assert_eq!(in_trash(cx), [true, true]);
    app.keys(cx, "cmd-f");
    app.hold(cx, "cmd-z", 4);
    assert_eq!(in_trash(cx), [true, false], "the last one is back");
    assert_eq!(app.searched_for(cx), "nh", "and the text is as it was");

    app.keys(cx, "cmd-f");
    app.hold(cx, "cmd-z", 4);
    assert_eq!(in_trash(cx), [false, false], "a new press, the next one");
    assert_eq!(app.searched_for(cx), "nh");
    app.keys(cx, "cmd-f");
    app.hold(cx, "cmd-z", 4);
    assert_eq!(app.searched_for(cx), "", "now it means the text");
}

/// The window makes the search field empty itself, after Escape and at a
/// lock. That is no typing: ⌘Z still means the entry, and after a lock there
/// is nothing to look after.
#[gpui::test]
fn an_emptied_search_is_no_typing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f t i c");
    let key = app.shown(cx).expect("the portal");
    app.dispatch(cx, &DeleteEntry);
    app.keys(cx, "escape");
    assert_eq!(app.searched_for(cx), "");
    app.keys(cx, "cmd-f");
    app.dispatch(cx, &input::Undo);
    assert_eq!(app.in_trash(cx, &key), Some(false));

    app.keys(cx, "cmd-f t i c");
    app.wait(cx, Duration::from_secs(1));
    app.lock(cx);
    app.view.read_with(cx, |view, cx| {
        assert!(!view.typed_since_deleting && view.rested);
        assert!(view._rest.is_none(), "nothing waits for the typing to rest");
        assert_eq!(view.search.read(cx).value().as_ref(), "");
    });
}

/// A dialog lies over the entry from the moment it opens, not from its first
/// frame.
#[gpui::test]
fn a_dialog_covers_the_entry_at_once(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "Mailbox");
    app.wait(cx, A_MOMENT);
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
        view.delete_by_key(window, cx);
    });
    assert_eq!(app.in_trash(cx, &key), Some(false));
}

/// A menu without a row is not drawn, so it does not keep the keyboard and is
/// closed.
#[gpui::test]
fn a_menu_that_has_nothing_left_is_closed(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.with(cx, |view, window, cx| {
        view.toggle_menu(MenuKind::Kinds, &ClickEvent::default(), window, cx);
        assert!(view.menu_is_open(MenuKind::Kinds));
    });
    app.state.update(cx, |state, cx| {
        let entries = state.document_for_test().snapshot().entries_recursive();
        let ids: Vec<_> = entries.iter().map(|entry| entry.id.clone()).collect();
        for id in ids {
            state.delete_entry_permanent(&id, cx).expect("it goes");
        }
    });
    cx.run_until_parked();
    app.with(cx, |view, window, cx| {
        assert!(!view.menu_is_open(MenuKind::Kinds));
        assert!(!view.menu_focus.is_focused(window));
        assert!(window.focused(cx).is_some(), "the keyboard is somewhere");
    });
}

/// The next entry of the trash comes up under the mouse once one is back. The
/// second half of a double click does not mean that one.
#[gpui::test]
fn a_double_click_puts_one_entry_back(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let [first, ..] = ["Mailbox", "NHD 200", "Ticket portal"].map(|title| {
        let key = app.pick(cx, title);
        app.keys(cx, "cmd-backspace");
        key
    });
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&first, window, cx);
    });
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-main-action");
    app.wait(cx, Duration::from_millis(150));
    let second = app.shown(cx).expect("the next one");
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.in_trash(cx, &first), Some(false));
    assert_eq!(app.in_trash(cx, &second), Some(true));
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.in_trash(cx, &second), Some(false));
}

/// A button that did its work can be gone, and a line of the page as well.
/// The keyboard is back where the arrow keys and Return mean the list.
#[gpui::test]
fn the_keyboard_stays_on_nothing_that_is_gone(cx: &mut TestAppContext) {
    // "Restore" on the page of an entry in the trash.
    let app = open(cx, consultant());
    let keys = ["Mailbox", "NHD 200", "Ticket portal"].map(|title| {
        let key = app.pick(cx, title);
        app.keys(cx, "cmd-backspace");
        key
    });
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&keys[0], window, cx);
    });
    app.wait(cx, A_MOMENT);
    app.tab_to_the_button(cx);
    // "Delete for good" is the last button before the lines, and the one that
    // puts the entry back comes before it.
    app.keys(cx, "shift-tab");
    app.tap(cx, "enter");
    assert_eq!(app.in_trash(cx, &keys[0]), Some(false));
    let in_the_list = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, _| view.list_focus.is_focused(window))
    };
    assert!(in_the_list(cx), "what is there now has buttons of its own");
    assert!(app.arrows_work(cx));

    // "Take back" in the head of the list goes while the mouse is down on it.
    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx);
        view.pick(&keys[0], window, cx);
    });
    app.keys(cx, "cmd-backspace");
    let undo = app.at(cx, "fp-quiet-verb").expect("the button").center();
    app.see(cx)
        .simulate_mouse_down(undo, gpui::MouseButton::Left, Modifiers::default());
    assert!(!in_the_list(cx), "the button has the keyboard");
    app.wait(cx, Duration::from_secs(9));
    app.see(cx)
        .simulate_mouse_up(undo, gpui::MouseButton::Left, Modifiers::default());
    assert_eq!(app.in_trash(cx, &keys[0]), Some(true), "it was too late");
    assert!(in_the_list(cx) && app.arrows_work(cx));
}

/// A sync takes the user off the page while the copy of it counts down.
/// "Clear now" gives the keyboard to no line that is gone.
#[gpui::test]
fn clearing_a_copy_keeps_the_keyboard(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-c");
    app.edit(cx, &key, |draft| draft.username.clear());
    app.focus_line(cx, FieldId::Password);
    app.with(cx, |view, window, cx| {
        let lines = view.page_pane.read(cx);
        assert!(lines.line_focus(&FieldId::User).is_none(), "it is gone");
        view.clear_copy(window, cx);
        assert!(view.list_focus.is_focused(window));
    });
    assert!(app.arrows_work(cx));
}

/// The question whether to delete an entry for good belongs to the list it
/// was asked in, also when another one shows the same entry.
#[gpui::test]
fn another_list_ends_the_question_whether_to_delete(cx: &mut TestAppContext) {
    let mut database = consultant().database().clone();
    database.meta.recyclebin_enabled = Some(false);
    let snapshot = snapshot_from_database(&database);
    let document = VaultDocument::new(database, snapshot, "pw".to_string(), None);
    let app = open(cx, document);
    let key = app.pick(cx, "Ticket portal");
    let asks = |cx: &mut TestAppContext| {
        assert_eq!(app.shown(cx).as_ref(), Some(&key));
        app.view.read_with(cx, |view, _| view.asks_to_delete(&key))
    };
    type Change = fn(&mut MainView, &mut Window, &mut Context<MainView>);
    let changes: [(&str, Change); 2] = [
        ("a place", |view, window, cx| {
            view.go_to(Place::Favorites, window, cx);
        }),
        ("a kind", |view, window, cx| {
            view.narrow(None, window, cx);
            view.go_to(Place::AllItems, window, cx);
            view.narrow(Some(Narrow::Kind(ListKind::Web)), window, cx);
        }),
    ];
    for (what, change) in changes {
        app.keys(cx, "cmd-backspace");
        assert!(asks(cx), "before {what}");
        app.with(cx, change);
        assert!(!asks(cx), "{what} ends it");
    }
    app.keys(cx, "cmd-backspace");
    assert!(asks(cx));
    app.keys(cx, "cmd-f t i c");
    assert!(!asks(cx), "a search ends it");
}

/// Only the list hears that there is something to say. The room of the head
/// above it is the window's to give, and it is there with the same frame.
#[gpui::test]
fn the_head_makes_room_for_what_it_says(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    let rows = app.at(cx, "fp-entry-list").expect("the list");
    app.with(cx, |view, _, cx| view.say("That did not work.", cx));
    let lower = app.at(cx, "fp-entry-list").expect("the list");
    assert!(lower.top() > rows.top());
    app.keys(cx, "down");
    let again = app.at(cx, "fp-entry-list").expect("the list");
    assert_eq!(again.top(), rows.top());
}
