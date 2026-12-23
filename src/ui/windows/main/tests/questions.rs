//! What a question is about is the entry that is shown, or the question goes.

use super::sign_in::Button;
use super::*;
use crate::app::actions::MainPrimary;
use crate::app::services::one_time_code::test_clock;
use crate::platform::key_repeat;

impl App {
    fn asks_to_delete(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.deleting.is_some())
    }

    /// Shows `title` in the trash and presses "Delete for good".
    fn ask_to_delete(&self, cx: &mut TestAppContext, key: &EntryKey) {
        self.with(cx, |view, window, cx| {
            view.go_to(Place::Trash, window, cx);
            view.pick(key, window, cx);
            view.run(key, crate::ui::vm::main::Does::DeleteForever, window, cx);
        });
        assert!(self.asks_to_delete(cx), "it asks first");
    }

    fn to_the_trash(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        let key = self.pick(cx, title);
        self.keys(cx, "cmd-backspace");
        assert_eq!(self.in_trash(cx, &key), Some(true));
        key
    }

    /// "Show in FerrisPass" in the quick access panel.
    fn request(&self, cx: &mut TestAppContext, key: &EntryKey) {
        self.state
            .update(cx, |state, cx| state.select_entry(key.as_str(), cx));
        cx.run_until_parked();
    }
}

/// The question was about one entry and another took its place. The button
/// under the pointer is where "Delete for good" was, and it deletes nothing.
#[gpui::test]
fn another_entry_ends_the_question_whether_to_delete_one(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.to_the_trash(cx, "NHD 200");
    let second = app.to_the_trash(cx, "Ticket portal");

    app.ask_to_delete(cx, &first);
    let button = app.at(cx, "fp-main-action").expect("the button").center();
    app.request(cx, &second);
    assert_eq!(app.shown(cx).as_ref(), Some(&second));
    assert!(!app.asks_to_delete(cx), "the question went with its entry");
    app.click(cx, button);
    assert_eq!(app.in_trash(cx, &first), Some(true), "the first is there");
    assert!(app.in_trash(cx, &second).is_some(), "the second as well");
}

/// The same with a click that was made on the page of the first entry and
/// arrives when the second is shown.
#[gpui::test]
fn a_late_answer_deletes_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.to_the_trash(cx, "NHD 200");
    let second = app.to_the_trash(cx, "Ticket portal");
    app.ask_to_delete(cx, &first);
    app.with(cx, |view, window, cx| {
        // The model has moved on and no frame was drawn since.
        view.vm.pick(&second);
        view.pressed_with(
            &ClickEvent::default(),
            &first,
            Button::DeleteForever,
            window,
            cx,
        );
    });
    assert_eq!(app.in_trash(cx, &first), Some(true));
    assert_eq!(app.in_trash(cx, &second), Some(true));
}

/// The question before a production system takes an answer once it has been
/// on the screen for a moment, and a second Return that was on its way
/// already is none.
#[gpui::test]
fn a_production_system_waits_until_the_question_was_seen(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    let asks = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.vm.asks());
    app.keys(cx, "enter enter");
    assert!(asks(cx) && launches().is_empty(), "it asks");
    app.wait(cx, Duration::from_millis(200));
    app.keys(cx, "enter");
    assert!(asks(cx) && launches().is_empty(), "too soon for an answer");
    app.wait(cx, Duration::from_millis(1_200));
    app.keys(cx, "enter");
    assert!(!asks(cx));
    assert_eq!(launches().len(), 1, "that was the answer");
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 2, "once until the lock");
}

/// The first match of a search takes Return like any other entry: it asks,
/// and the next Return signs in. The focus stays in the search field, so
/// typing on goes into the text and takes the question back.
#[gpui::test]
fn return_after_a_search_asks_and_typing_on_takes_it_back(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let asks = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.vm.asks());
    app.keys(cx, "cmd-f n h p enter");
    assert!(asks(cx) && launches().is_empty(), "one Return only asks");
    app.wait(cx, Duration::from_millis(400));
    app.keys(cx, "space");
    assert!(!asks(cx), "typing on is no answer");
    app.keys(cx, "enter");
    assert!(asks(cx) && launches().is_empty(), "it asks again");
    app.wait(cx, Duration::from_millis(400));
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1);
}

/// A Return that is held down repeats for longer than the question rests. It
/// is one press however long it takes, so it asks and answers nothing; and
/// where nothing is asked it signs in once.
#[gpui::test]
fn a_return_that_is_held_down_is_one_press(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let hold = |cx: &mut TestAppContext| {
        app.keys(cx, "enter");
        key_repeat::fake::set_held(true);
        for _ in 0..20 {
            app.wait(cx, Duration::from_millis(100));
            app.keys(cx, "enter");
        }
        key_repeat::fake::set_held(false);
    };
    app.keys(cx, "cmd-f n h p");
    hold(cx);
    let asks = app.view.read_with(cx, |view, _| view.vm.asks());
    assert!(asks && launches().is_empty(), "it asks and waits");
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1, "a press of its own is the answer");

    app.pick(cx, "NHQ 100");
    hold(cx);
    assert_eq!(launches().len(), 2, "one press, one sign-in");
}

/// The large button signs in to the system it was drawn for or to none.
#[gpui::test]
fn a_late_click_signs_in_nowhere(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.pick(cx, "NHD 200");
    let second = app.id(cx, "NHQ 100");
    app.with(cx, |view, window, cx| {
        // The page of the second is ready, and the first is on the screen.
        view.vm.pick(&second);
        view.settle(window, cx);
        assert_eq!(view.shown(), Some(&second));
        view.pressed_with(&ClickEvent::default(), &first, Button::Main, window, cx);
    });
    assert_eq!(launches().len(), 0);
}

/// ⌘Z shows the entry it takes back, so it ends a question about another.
#[gpui::test]
fn taking_an_entry_back_ends_the_question_about_another(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.to_the_trash(cx, "NHD 200");
    let second = app.to_the_trash(cx, "Ticket portal");
    app.ask_to_delete(cx, &first);
    app.keys(cx, "cmd-z");
    assert_eq!(app.shown(cx).as_ref(), Some(&second), "it is back");
    assert!(!app.asks_to_delete(cx));
    app.with(cx, |view, window, cx| {
        let now = cx.background_executor().now();
        view.press(crate::ui::vm::main::PressedBy::Click, now, window, cx);
    });
    assert_eq!(app.in_trash(cx, &first), Some(true), "the first is there");
}

/// The answer deletes the entry it was about, once somebody clicks it.
/// Return is not that answer.
#[gpui::test]
fn only_a_click_deletes_for_good(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.to_the_trash(cx, "NHD 200");
    app.ask_to_delete(cx, &key);
    app.dispatch(cx, &MainPrimary);
    assert_eq!(app.in_trash(cx, &key), Some(true), "Return deletes nothing");
    assert!(app.asks_to_delete(cx));
    app.wait(cx, Duration::from_millis(400));
    app.with(cx, |view, window, cx| {
        view.pressed_with(
            &ClickEvent::default(),
            &key,
            Button::DeleteForever,
            window,
            cx,
        );
    });
    assert_eq!(app.in_trash(cx, &key), None, "it is gone");
}

/// A copy that waits for the next code is about the entry it was asked for.
#[gpui::test]
fn another_entry_ends_the_wait_for_a_code(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    // In the last seconds of a code a copy waits for the next one.
    cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
    app.pick(cx, "NHQ 100");
    app.keys(cx, "alt-cmd-c");
    assert!(app.view.read_with(cx, |view, _| view.waits_for_code()));
    let writes = app.pasteboard.ledger().writes;
    let other = app.id(cx, "Ticket portal");
    app.request(cx, &other);
    assert!(!app.view.read_with(cx, |view, _| view.waits_for_code()));
    app.wait(cx, Duration::from_secs(10));
    assert_eq!(app.pasteboard.ledger().writes, writes, "nothing came later");
}

/// The question about a production system is about that one only.
#[gpui::test]
fn another_entry_ends_the_question_about_production(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.dispatch(cx, &MainPrimary);
    assert!(app.view.read_with(cx, |view, _| view.vm.asks()));
    let test = app.id(cx, "NHQ 100");
    app.request(cx, &test);
    assert!(!app.view.read_with(cx, |view, _| view.vm.asks()));
    app.pick(cx, "NHP 100");
    assert!(
        !app.view.read_with(cx, |view, _| view.vm.asks()),
        "it does not come back with its entry"
    );
    assert_eq!(launches().len(), 0);
}

/// What a dialog covers is not answered: the menu closes and secrets hide.
#[gpui::test]
fn a_dialog_closes_the_menu_and_hides_the_password(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-y");
    app.with(cx, |view, window, cx| {
        view.toggle_menu(menu::MenuKind::Entry, &ClickEvent::default(), window, cx);
    });
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::About, cx));
    cx.run_until_parked();
    let (menu, secret) = app.view.read_with(cx, |view, cx| {
        let now = cx.background_executor().now();
        (view.menu.is_some(), view.vm.revealed(now).is_some())
    });
    assert!(!menu && !secret);
    app.state.update(cx, |state, cx| {
        state.close_overlay(cx);
    });
    cx.run_until_parked();
    let shown = app.view.read_with(cx, |view, cx| {
        view.revealed_value(&key, &FieldId::Password, cx)
    });
    assert!(shown.is_none(), "it does not come back");
}
