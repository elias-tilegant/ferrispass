//! One press does one thing: to what was on the screen when it began.

use gpui::{MouseButton, MouseClickEvent, MouseDownEvent, MouseUpEvent};

use super::menu::MenuKind;
use super::sign_in::Button;
use super::*;
use crate::app::actions::{EditEntry, MainPrimary, RenameGroupOp};
use crate::ui::vm::main::PressedBy;

/// A production system with more notes than the page has room for.
fn with_long_notes() -> VaultDocument {
    vault(|root| {
        new("NHP 100")
            .login("N.WEISS", "pw")
            .system("nhp.example", "100")
            .notes(&"One more line of notes.\n".repeat(120))
            .add(root);
    })
}

const A_MOMENT: Duration = Duration::from_millis(400);

impl App {
    /// Whether the question stands in the part of the page that shows.
    fn question_is_in_view(&self, cx: &mut TestAppContext) -> bool {
        let page = self.at(cx, "fp-sheet-entry").expect("the page");
        self.at(cx, "fp-state-line")
            .is_some_and(|line| line.top() > page.top() && line.bottom() < page.bottom())
    }

    /// Tab, until the large button has the keyboard.
    pub(super) fn tab_to_the_button(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| view.take_focus(window, cx));
        for _ in 0..20 {
            self.keys(cx, "tab");
            let on_a_line = self.with(cx, |view, window, cx| {
                let pane = view.page_pane.read(cx);
                let user = pane.line_focus(&FieldId::User).expect("the line");
                user.is_focused(window)
            });
            if on_a_line {
                self.keys(cx, "shift-tab");
                return;
            }
        }
        panic!("Tab does not come to the entry");
    }

    fn sync_removes_the_entry(&self, cx: &mut TestAppContext) {
        let key = self.shown(cx).expect("an entry");
        self.state.update(cx, |state, cx| {
            state
                .delete_entry_permanent(key.as_str(), cx)
                .expect("the sync removes it");
        });
        cx.run_until_parked();
    }

    /// One click of the mouse, the `count`th in a row on the same place.
    fn press_mouse(&self, cx: &mut TestAppContext, selector: &'static str, count: usize) {
        let at = self.at(cx, selector).expect("on the screen").center();
        self.see(cx).simulate_event(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..MouseDownEvent::default()
        });
        self.see(cx).simulate_event(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..MouseUpEvent::default()
        });
        cx.run_until_parked();
    }
}

// ------------------------------------------------------ a key held down --

/// Return held down asks and must not answer itself.
#[gpui::test]
fn a_held_return_never_signs_in_to_production(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.hold(cx, "enter", 12);
    assert_eq!(launches().len(), 0, "one press is a question, no answer");
    assert!(app.asks(cx), "the question still stands");
}

#[gpui::test]
fn a_held_return_signs_in_once(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.hold(cx, "enter", 5);
    assert_eq!(launches().len(), 1);
}

/// Return held down in a menu runs the row and nothing after it.
#[gpui::test]
fn a_held_return_in_a_menu_does_one_thing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.open_menu(cx, MenuKind::Kinds);
    app.hold(cx, "enter", 3);
    assert!(!app.menu_is_open(cx), "a kind was chosen");
    assert_eq!(launches().len(), 0, "and no system");
}

/// The Return that closed a dialog is still down. It signs in to nothing, and
/// it does not press the button that has the keyboard now.
#[gpui::test]
fn a_return_from_a_dialog_ends_with_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.open_dialog(cx);
    app.down(cx, "enter");
    app.close_dialog(cx);
    app.repeat(cx, "enter", 5);
    app.up(cx, "enter");
    assert_eq!(launches().len(), 0);

    // The page of a new vault has one button, and the keyboard is on it.
    app.unlock(cx, "New", vault(|_| {}));
    app.open_dialog(cx);
    app.down(cx, "enter");
    app.close_dialog(cx);
    let on_the_button = app.with(cx, |view, window, _| view.start_focus.is_focused(window));
    assert!(on_the_button);
    app.repeat(cx, "enter", 5);
    app.up(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::None, "no entry was begun");
    app.tap(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::AddEntry, "a new press begins one");
}

/// A key that is held down never answers the question it has asked, whichever
/// key it is and wherever the keyboard is. A button is pressed when its key
/// comes up, and that is once.
#[gpui::test]
fn a_held_key_never_confirms(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    for on_the_button in [false, true] {
        for key in ["enter", "space"] {
            app.with(cx, |view, window, cx| view.take_focus(window, cx));
            if on_the_button {
                app.tab_to_the_button(cx);
            }
            app.hold(cx, key, 40);
            app.wait(cx, A_MOMENT);
            assert_eq!(launches().len(), 0, "{key}, on the button: {on_the_button}");
            assert_eq!(app.asks(cx), on_the_button || key == "enter", "{key}");
            app.keys(cx, "escape");
        }
    }
    // Two presses of the space bar are a question and its answer.
    app.tab_to_the_button(cx);
    app.tap(cx, "space");
    app.wait(cx, A_MOMENT);
    app.tap(cx, "space");
    assert_eq!(launches().len(), 1);
}

// ------------------------------------------------- a key on the button --

/// Return on the large button is a Return and no click. The second one comes
/// as soon as the first and answers nothing, and what counts is when it went
/// down and not when it came up.
#[gpui::test]
fn return_on_the_button_waits_until_the_question_was_read(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.tab_to_the_button(cx);
    app.hold(cx, "enter", 6);
    assert!(app.asks(cx) && launches().is_empty(), "one press asks");
    app.tap(cx, "enter");
    assert!(app.asks(cx) && launches().is_empty(), "too soon");
    app.down(cx, "enter");
    app.wait(cx, Duration::from_secs(1));
    app.up(cx, "enter");
    assert!(app.asks(cx) && launches().is_empty(), "it began too soon");
    app.tap(cx, "enter");
    assert_eq!(launches().len(), 1, "that was the answer");
}

/// A sync takes the entry away under the hand. A press that began before, or
/// so soon after that nobody can have seen the next one, does nothing.
#[gpui::test]
fn a_press_means_nothing_right_after_a_sync(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.tab_to_the_button(cx);
    app.down(cx, "enter");
    app.sync_removes_the_entry(cx);
    app.wait(cx, Duration::from_secs(1));
    app.up(cx, "enter");
    assert_eq!(launches().len(), 0, "it went down on the one that is gone");
    app.tap(cx, "enter");
    assert_eq!(launches().len(), 1, "the next press means what is there");

    // The keys of the list, and ⌘⌫ above all.
    app.pick(cx, "NHQ 100");
    app.with(cx, |view, window, cx| view.take_focus(window, cx));
    app.sync_removes_the_entry(cx);
    let next = app.shown(cx).expect("the next one");
    app.wait(cx, Duration::from_millis(299));
    app.keys(cx, "cmd-shift-c cmd-y cmd-d enter cmd-backspace");
    assert_eq!(app.copied(), None);
    assert_eq!(launches().len(), 1);
    assert_eq!(app.in_trash(cx, &next), Some(false));
    app.wait(cx, Duration::from_millis(1));
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &next), Some(true));
}

// ------------------------------------------------ a question out of sight --

/// Return asks at the top of the page. When that is scrolled away, the page
/// comes back to it, and the answer counts from there on.
#[gpui::test]
fn asking_brings_the_question_into_view(cx: &mut TestAppContext) {
    let app = open(cx, with_long_notes());
    app.pick(cx, "NHP 100");
    app.scroll_page(cx, 1_500.);
    let page = app.at(cx, "fp-sheet-entry").expect("the page");
    let button = app.at(cx, "fp-main-action").expect("the button");
    assert!(button.bottom() < page.top(), "it is scrolled away");
    app.tap(cx, "enter");
    assert!(app.asks(cx) && app.question_is_in_view(cx));
    app.wait(cx, A_MOMENT);
    app.tap(cx, "enter");
    assert_eq!(launches().len(), 1, "it was there to be read");
}

/// Somebody scrolled past the question, so Return answers nothing: it brings
/// the question back, and its time begins anew.
#[gpui::test]
fn a_question_out_of_sight_takes_no_answer(cx: &mut TestAppContext) {
    let app = open(cx, with_long_notes());
    app.pick(cx, "NHP 100");
    app.tap(cx, "enter");
    app.wait(cx, A_MOMENT);
    app.scroll_page(cx, 1_500.);
    assert!(app.asks(cx) && !app.question_is_in_view(cx));
    app.wait(cx, A_MOMENT);
    app.tap(cx, "enter");
    assert!(app.asks(cx) && launches().is_empty(), "nobody saw it");
    assert!(app.question_is_in_view(cx), "it is back");
    app.tap(cx, "enter");
    assert!(launches().is_empty(), "too soon");
    app.wait(cx, A_MOMENT);
    app.tap(cx, "enter");
    assert_eq!(launches().len(), 1);
}

/// The question whether to delete an entry for good goes by the same rule.
#[gpui::test]
fn deleting_for_good_waits_until_the_question_was_read(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&key, window, cx);
    });
    let press = |cx: &mut TestAppContext, button| {
        app.with(cx, |view, window, cx| {
            view.pressed_with(&ClickEvent::default(), &key, button, window, cx);
        });
    };
    press(cx, Button::Second);
    press(cx, Button::DeleteForever);
    assert_eq!(app.in_trash(cx, &key), Some(true), "too soon");
    app.wait(cx, A_MOMENT);
    // What the button was drawn as counts, not what stands there now.
    press(cx, Button::Main);
    assert_eq!(app.in_trash(cx, &key), Some(true), "that is no answer");
    press(cx, Button::DeleteForever);
    assert_eq!(app.in_trash(cx, &key), None, "it is gone");
}

// ------------------------------------------- a change nobody has seen yet --

/// The vault changed, and the press comes before the change is drawn. It
/// meant what was on the screen, so it does nothing to what is there now.
#[gpui::test]
fn return_does_nothing_to_what_nobody_has_seen(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHD 200");
    let other = app.id(cx, "NHQ 100");
    app.with(cx, |view, window, cx| {
        view.vm.pick(&other);
        let now = cx.background_executor().now();
        view.press(PressedBy::Return, now, window, cx);
        assert_eq!(view.shown(), Some(&other), "it is there now");
    });
    assert_eq!(launches().len(), 0);

    // The same with the answer to a question that is over by then.
    let asked = app.pick(cx, "NHP 100");
    app.dispatch(cx, &MainPrimary);
    app.wait(cx, A_MOMENT);
    assert!(app.asks(cx));
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, cx| {
            state
                .toggle_starred(asked.as_str(), cx)
                .expect("the sync changes it");
        });
        let now = cx.background_executor().now();
        view.press(PressedBy::Return, now, window, cx);
    });
    assert_eq!(launches().len(), 0);
    assert!(!app.asks(cx), "and it does not ask again by itself");
}

/// The other buttons of a page mean its entry as well.
#[gpui::test]
fn no_button_means_an_entry_it_was_not_drawn_for(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.pick(cx, "NHQ 100");
    let other = app.id(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        let click = ClickEvent::default();
        view.vm.pick(&other);
        assert!(!view.means_what_shows(&click, &first, window, cx));
        assert!(!view.means_what_shows(&click, &other, window, cx));
    });
    app.wait(cx, A_MOMENT);
    app.with(cx, |view, window, cx| {
        let click = ClickEvent::default();
        assert!(!view.means_what_shows(&click, &first, window, cx));
        assert!(view.means_what_shows(&click, &other, window, cx), "drawn");
    });
}

// ---------------------------------- the keyboard on a line of the entry --

/// The keyboard is on the line of the password when the entry goes. Return
/// must not copy the password of the next one before anybody has seen it.
#[gpui::test]
fn the_line_of_the_neighbor_is_not_copied_after_a_sync(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.focus_line(cx, FieldId::Password);
    app.sync_removes_the_entry(cx);
    assert_ne!(app.shown(cx).expect("the next one"), key);
    app.focus_line(cx, FieldId::Password);
    app.tap(cx, "enter");
    assert_eq!(app.copied(), None);
    app.wait(cx, Duration::from_millis(300));
    app.tap(cx, "enter");
    assert_eq!(app.copied().as_deref(), Some("pw-nhp"));
}

/// The mouse went down on the sign of one entry and comes up on that of the
/// next, which stands in the same place.
#[gpui::test]
fn a_click_that_began_on_another_entry_copies_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    let click = ClickEvent::Mouse(MouseClickEvent::default());
    app.with(cx, |view, _, cx| {
        let down = MouseDownEvent {
            click_count: 1,
            ..MouseDownEvent::default()
        };
        view.presses
            .mouse_down(&down, cx.background_executor().now(), None);
    });
    app.wait(cx, Duration::from_millis(50));
    let next = app.pick(cx, "NHQ 100");
    let means = app.with(cx, |view, window, cx| {
        view.means_what_shows(&click, &next, window, cx)
    });
    assert!(!means);
}

// ------------------------------------------------------ after an answer --

/// The button that gave the answer is gone, so the keyboard is in the list
/// again and not nowhere.
#[gpui::test]
fn the_list_has_the_keyboard_after_an_answer(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let listed = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, _| view.list_focus.is_focused(window))
    };
    let asked = app.pick(cx, "NHP 100");
    let no: [fn(&App, &mut TestAppContext, &EntryKey); 2] = [
        |app, cx, _| app.keys(cx, "escape"),
        |app, cx, key| {
            app.with(cx, |view, window, cx| {
                let click = ClickEvent::default();
                view.pressed_with(&click, key, Button::Second, window, cx);
            });
        },
    ];
    for answer in no {
        app.tab_to_the_button(cx);
        app.tap(cx, "enter");
        assert!(app.asks(cx) && !listed(cx));
        answer(&app, cx, &asked);
        assert!(!app.asks(cx) && listed(cx));
    }

    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&asked, window, cx);
    });
    for button in [Button::KeepIt, Button::DeleteForever] {
        // A click right after another one would be half of a double click.
        app.wait(cx, A_MOMENT);
        app.tab_to_the_button(cx);
        app.with(cx, |view, window, cx| {
            view.pressed_with(&ClickEvent::default(), &asked, Button::Second, window, cx);
        });
        app.wait(cx, A_MOMENT);
        assert!(!listed(cx));
        app.with(cx, |view, window, cx| {
            view.pressed_with(&ClickEvent::default(), &asked, button, window, cx);
        });
        assert!(listed(cx), "{button:?}");
    }
    assert_eq!(app.in_trash(cx, &asked), None);
}

/// A form comes up while Return is still down, with the keyboard in its first
/// field. That Return does not save what nobody has looked at yet.
#[gpui::test]
fn a_held_return_saves_no_form(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHD 200");
    let group_id = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        vault.snapshot().root.groups[0].id.clone()
    });
    let entry = Overlay::EditEntry {
        entry_id: key.as_str().to_string(),
    };
    app.open_dialog(cx);
    app.down(cx, "enter");
    app.close_dialog(cx);
    app.dispatch(cx, &EditEntry);
    app.repeat(cx, "enter", 5);
    app.up(cx, "enter");
    assert_eq!(app.overlay(cx), entry);
    app.tap(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::None, "a new press saves it");

    app.open_dialog(cx);
    app.down(cx, "enter");
    app.close_dialog(cx);
    app.dispatch(
        cx,
        &RenameGroupOp {
            group_id: group_id.clone(),
        },
    );
    app.repeat(cx, "enter", 5);
    app.up(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::RenameGroup { group_id });
    app.tap(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::None, "a new press saves it");
}

// ------------------------------------------------- the button of a menu --

/// The press that closes a menu does not open it again, and neither does the
/// second half of a double click. Every later click does.
#[gpui::test]
fn the_button_of_a_menu_opens_and_closes_it(cx: &mut TestAppContext) {
    const BUTTON: &str = "fp-menu-button";
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.press_mouse(cx, BUTTON, 1);
    assert!(app.menu_is_open(cx));
    app.press_mouse(cx, BUTTON, 1);
    assert!(!app.menu_is_open(cx), "the button closes it");
    app.press_mouse(cx, BUTTON, 1);
    assert!(app.menu_is_open(cx), "and opens it again");
    app.press_mouse(cx, "fp-entry-title", 1);
    assert!(!app.menu_is_open(cx), "a click elsewhere closes it");
    app.press_mouse(cx, BUTTON, 1);
    assert!(app.menu_is_open(cx), "the first click after it opens it");
    app.press_mouse(cx, BUTTON, 1);
    app.press_mouse(cx, BUTTON, 2);
    assert!(!app.menu_is_open(cx), "a double click is one press");
}
