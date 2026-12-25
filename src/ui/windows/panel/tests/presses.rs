//! One press does one thing: a held key, a double click, a click whose row
//! has changed, and Return while the keyboard is on a card or a button. And
//! where the keyboard is afterwards.

use std::time::Duration;

use gpui::{
    ClickEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    VisualTestContext,
};

use super::apps::{OTP, SENTINEL, bounds, click, click_at_once, drawn, sales};
use super::question::two_systems;
use super::*;
use crate::app::Overlay;
use crate::ui::vm::panel::Value;

/// A system that signs in without a question.
fn system() -> Fixture {
    sample()[0].clone()
}

/// A login with few enough actions that the list leaves room over it.
fn vpn() -> Fixture {
    entry("Nordhafen VPN").user("nweiss").password("sp-vpn")
}

/// The key goes down and stays down.
fn press(cx: &mut TestAppContext, panel: AnyWindowHandle, key: &str) {
    cx.simulate_keystrokes(panel, key);
    cx.run_until_parked();
}

/// The click at `position` that macOS counts as number `click_count`.
fn click_as(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
) {
    mouse_down(cx, panel, position, click_count);
    mouse_up(cx, panel, position, click_count);
}

fn mouse_down(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
) {
    let mut window = VisualTestContext::from_window(panel, cx);
    window.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count,
        first_mouse: false,
    });
    window.run_until_parked();
}

fn mouse_up(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    position: gpui::Point<gpui::Pixels>,
    click_count: usize,
) {
    let mut window = VisualTestContext::from_window(panel, cx);
    window.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count,
    });
    window.run_until_parked();
}

fn list_is_open(app: &Harness, cx: &mut TestAppContext) -> bool {
    app.vm(cx).read_with(cx, |vm, _| vm.actions().is_some())
}

fn in_the_search(cx: &mut TestAppContext, panel: AnyWindowHandle) -> bool {
    let view = cx.update(|cx| view_for_test(cx)).expect("the view");
    panel
        .update(cx, |_, window, cx| {
            view.read(cx).is_in_the_search(window, cx)
        })
        .expect("the panel")
}

/// Moves the keyboard with `key`, Tab or Shift+Tab, `times` over.
fn tab(cx: &mut TestAppContext, panel: AnyWindowHandle, key: &str, times: usize) {
    activate(cx, panel);
    for _ in 0..times {
        keys_at_once(cx, panel, key);
    }
    assert!(!in_the_search(cx, panel), "{key} left the keyboard there");
}

// ------------------------------------------------------------ held keys --

/// Return on a row of the action list closes the list, and the same key
/// still held means the main action, here signing in to a system. So it runs
/// nothing until it was let go and pressed again.
#[gpui::test]
fn a_held_return_runs_one_row_and_nothing_after_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &[system()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "down cmd-k down");
    look(cx, panel);
    press(cx, panel, "enter");
    assert_eq!(app.copied(), (1, Some("N.WEISS".to_string())));
    assert!(!list_is_open(&app, cx), "the row has run");

    hold(cx, panel, "enter", 40);
    assert!(launches().is_empty(), "the held key signed in");
    assert_eq!(app.copied().0, 1);
    assert!(panel_is_open(cx));

    let_go(cx, panel, "enter");
    press(cx, panel, "enter");
    assert_eq!(launches().len(), 1, "pressed again it signs in");
}

/// Return held from the search on runs the main action once: a copy does not
/// start its time over and over.
#[gpui::test]
fn a_held_return_copies_once(cx: &mut TestAppContext) {
    let app = open_app(cx, &[vpn()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "vpn");
    look(cx, panel);
    press(cx, panel, "enter");
    hold(cx, panel, "enter", 40);
    assert_eq!(app.copied(), (1, Some("sp-vpn".to_string())));
}

/// Escape held down takes away one layer and no more, whichever is on top,
/// and the next press takes the next.
#[gpui::test]
fn a_held_escape_takes_one_layer(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    keys(cx, panel, "cmd-k");
    let layers = |cx: &mut TestAppContext| {
        (
            list_is_open(&app, cx),
            !app.query(cx).is_empty(),
            panel_is_open(cx),
        )
    };
    assert_eq!(layers(cx), (true, true, true));
    for left in [(false, true, true), (false, false, true)] {
        press(cx, panel, "escape");
        assert_eq!(layers(cx), left);
        hold(cx, panel, "escape", 40);
        assert_eq!(layers(cx), left, "the held key went on");
        let_go(cx, panel, "escape");
    }
    press(cx, panel, "escape");
    assert!(!panel_is_open(cx), "the panel last");
}

/// The end of a press can go unheard, when the Touch ID dialog has the
/// keyboard. Any other key, and a pause longer than macOS leaves between two
/// repeats, make the next one a new press.
#[gpui::test]
fn a_press_whose_end_went_unheard_does_not_block_the_key(cx: &mut TestAppContext) {
    let app = open_app(cx, &[system()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    keys(cx, panel, "cmd-k down");
    look(cx, panel);
    press(cx, panel, "enter");
    assert_eq!(app.copied().0, 1);
    press(cx, panel, "cmd-k");
    press(cx, panel, "down");
    press(cx, panel, "enter");
    assert_eq!(app.copied().0, 2, "another key came in between");

    cx.executor().advance_clock(Duration::from_millis(1_900));
    press(cx, panel, "enter");
    assert!(launches().is_empty(), "the slowest repeat of macOS");
    cx.executor().advance_clock(Duration::from_secs(2));
    press(cx, panel, "enter");
    assert_eq!(launches().len(), 1);
}

// --------------------------------------------------------------- clicks --

/// A double click on a row of the action list runs the row. The list goes
/// with the first click, and the second one lands on the card that is there
/// then, which copies nothing.
#[gpui::test]
fn a_double_click_on_a_row_copies_what_the_row_says(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    let mut over_a_card = 0;
    for (at, value) in [
        (1, "petra.engel@example.com"),
        (2, SENTINEL),
        (4, "https://login.salesforce.com"),
    ] {
        keys(cx, panel, "cmd-k");
        look(cx, panel);
        let row: &'static str = Box::leak(format!("fp-action-{at}").into_boxed_str());
        let position = bounds(cx, panel, row).center();
        let before = app.copied().0;
        for click_count in [1, 2] {
            click_as(cx, panel, position, click_count);
        }
        assert_eq!(app.copied(), (before + 1, Some(value.to_string())));
        assert!(!list_is_open(&app, cx));
        over_a_card += [
            "fp-preview-user",
            "fp-preview-password",
            "fp-preview-code",
            "fp-preview-address",
        ]
        .into_iter()
        .filter(|card| bounds(cx, panel, card).contains(&position))
        .count();
    }
    assert!(
        over_a_card > 0,
        "no row lay over a card, so this shows nothing"
    );
}

/// A click on a row of the action list means the entry the list was drawn
/// for. Once another entry is in its place, or the list is gone, it runs
/// nothing.
#[gpui::test]
fn a_click_on_a_row_means_the_entry_it_was_drawn_for(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), vpn()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    let (shown, other) = (app.id(cx, "Salesforce"), app.id(cx, "Nordhafen VPN"));
    let click_row = |cx: &mut TestAppContext, drawn_for: &str| {
        let view = cx.update(|cx| view_for_test(cx)).expect("the view");
        panel
            .update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    let copy = CommandId::ENTRY_COPY_PASSWORD;
                    view.click_row(copy, Some(drawn_for), &ClickEvent::default(), window, cx);
                });
            })
            .expect("the panel");
        cx.run_until_parked();
    };
    keys(cx, panel, "cmd-k");
    look(cx, panel);
    click_row(cx, &other);
    assert_eq!(app.copied().0, 0, "a row of another entry");
    click_row(cx, &shown);
    assert_eq!(app.copied(), (1, Some(SENTINEL.to_string())));
    assert!(!list_is_open(&app, cx));
    click_row(cx, &shown);
    assert_eq!(app.copied().0, 1, "a row of a list that is gone");
}

/// The press that closes the action list copies nothing, also where a card
/// stands when the list is closed, and neither does the second half of a
/// double click. The next click there copies.
#[gpui::test]
fn the_click_that_closes_the_list_copies_nothing(cx: &mut TestAppContext) {
    let app = open_app(cx, &[vpn()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "vpn");
    look(cx, panel);
    let card = bounds(cx, panel, "fp-preview-user").center();
    keys(cx, panel, "cmd-k");
    look(cx, panel);
    assert!(
        !drawn(cx, panel, "fp-preview-user"),
        "no cards under the list"
    );
    assert!(
        !bounds(cx, panel, "fp-action-list").contains(&card),
        "the test needs a card beside the list"
    );
    for (click_count, copies) in [(1, 0), (2, 0), (1, 1)] {
        click_as(cx, panel, card, click_count);
        assert!(!list_is_open(&app, cx));
        assert_eq!(app.copied().0, copies, "click {click_count}");
    }
}

/// The same press on "Clear now" or on the thread closes the list and clears
/// nothing, a double click neither. The next one clears.
#[gpui::test]
fn the_click_that_closes_the_list_keeps_the_copy(cx: &mut TestAppContext) {
    let app = open_app(cx, &[vpn()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "vpn");
    for thread in [false, true] {
        keys(cx, panel, "cmd-shift-c cmd-k");
        assert!(bar(cx).clear, "the test needs the button");
        let click_clear = |cx: &mut TestAppContext, click_count: usize| {
            look(cx, panel);
            let position = if thread {
                bounds(cx, panel, "fp-copy-thread").center()
            } else {
                let buttons = bounds(cx, panel, "fp-action-bar-buttons");
                gpui::point(buttons.left() + px(12.), buttons.center().y)
            };
            click_as(cx, panel, position, click_count);
        };
        for click_count in [1, 2] {
            click_clear(cx, click_count);
            assert!(!list_is_open(&app, cx), "thread: {thread}");
            let kept = app.copied().1;
            assert_eq!(kept.as_deref(), Some("sp-vpn"), "thread: {thread}");
        }
        click_clear(cx, 1);
        assert_eq!(app.copied().1, None, "thread: {thread}");
    }
}

/// A click that came too early is told to come again, and the next one counts
/// however fast it comes: macOS calls it the second of a double click.
#[gpui::test]
fn the_second_click_copies_when_the_first_came_too_early(cx: &mut TestAppContext) {
    let app = open_app(cx, &[vpn()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "vpn");
    let position = bounds(cx, panel, "fp-preview-password").center();
    for (click_count, copies) in [(1, 0), (2, 1)] {
        click_as(cx, panel, position, click_count);
        assert_eq!(app.copied().0, copies, "click {click_count}");
        if copies == 0 {
            assert_eq!(status(cx), Some(tr!("quick.footer.nothing_copied.again")));
        }
        look(cx, panel);
    }
}

/// A click counts from when the button went down, on a card and on a row of
/// the action list: held down since before the question had been on the screen
/// for 300 ms, letting go of it answers nothing. The right button, pressed
/// meanwhile, makes no click and begins none.
#[gpui::test]
fn a_click_counts_from_when_the_button_went_down(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let asks = Some(tr!("quick.question.click"));
    for (copies, in_the_list) in [false, true].into_iter().enumerate() {
        let panel = app.open_panel(cx);
        look(cx, panel);
        let target = if in_the_list {
            keys(cx, panel, "cmd-k");
            "fp-action-2"
        } else {
            "fp-preview-password"
        };
        let place = bounds(cx, panel, target).center();
        click(cx, panel, target);
        assert_eq!(question(cx), asks, "{target}: the test needs it");
        cx.executor().advance_clock(Duration::from_millis(299));
        mouse_down(cx, panel, place, 1);
        cx.executor().advance_clock(Duration::from_secs(1));
        VisualTestContext::from_window(panel, cx).simulate_event(MouseDownEvent {
            position: place,
            button: MouseButton::Right,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        mouse_up(cx, panel, place, 1);
        assert_eq!(app.copied().0, copies, "{target}: 299 ms");
        assert_eq!(question(cx), asks, "{target}: it still asks");
        mouse_down(cx, panel, place, 1);
        mouse_up(cx, panel, place, 1);
        let password = Some("sp-prd".to_string());
        assert_eq!(app.copied(), (copies + 1, password), "{target}");
        cx.update(close);
    }
}

/// VoiceOver presses without a key and without the mouse, so its press counts
/// from when it comes, however long ago either of them was. It can answer a
/// question that it asked, and Return, which goes elsewhere, cannot.
#[gpui::test]
fn a_press_by_voiceover_counts_from_when_it_comes(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    let voiceover = |cx: &mut TestAppContext, in_the_list: bool| {
        let view = cx.update(|cx| view_for_test(cx)).expect("the view");
        let shown = app
            .vm(cx)
            .read_with(cx, |vm, _| vm.selected().expect("a row").entry_id.clone());
        let press = ClickEvent::default();
        panel
            .update(cx, |_, window, cx| {
                view.update(cx, |view, cx| {
                    if in_the_list {
                        let copy = CommandId::ENTRY_COPY_PASSWORD;
                        view.click_row(copy, Some(&shown), &press, window, cx);
                    } else {
                        view.click_card(&shown, Value::Password, &press, window, cx);
                    }
                });
            })
            .expect("the panel");
        cx.run_until_parked();
    };
    // A key and the mouse, both before the row is there.
    let search = bounds(cx, panel, "fp-search-line-text").center();
    click_as(cx, panel, search, 1);
    keys_at_once(cx, panel, "n backspace");
    look(cx, panel);
    voiceover(cx, false);
    assert_eq!(question(cx), Some(tr!("quick.question.click")));
    voiceover(cx, false);
    assert_eq!(app.copied().0, 0, "at once it answers nothing");
    look(cx, panel);
    voiceover(cx, false);
    assert_eq!(app.copied().0, 1, "a card");

    // Picked by the answer, the row asks no more.
    voiceover(cx, false);
    assert_eq!(app.copied().0, 2, "without a question");
    keys(cx, panel, "cmd-k");
    look(cx, panel);
    voiceover(cx, true);
    assert_eq!(app.copied().0, 3, "a row of the action list");
}

/// Holding Return on something that fails leaves the bar saying so: the
/// repeats of the key do not count as the key that comes after reading it.
#[gpui::test]
fn a_held_return_leaves_what_failed_in_the_bar(cx: &mut TestAppContext) {
    let app = open_app(cx, &[vpn()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "vpn");
    look(cx, panel);
    app.pasteboard.fail_writes(true);
    press(cx, panel, "enter");
    let failed = |cx: &mut TestAppContext| app.vm(cx).read_with(cx, |vm, _| vm.error());
    assert!(failed(cx).is_some(), "the test needs a failure");
    hold(cx, panel, "enter", 40);
    assert!(failed(cx).is_some(), "a repeat cleared it");
    let_go(cx, panel, "enter");
    press(cx, panel, "down");
    assert_eq!(failed(cx), None, "the next key");
}

// --------------------------------------------- Return on a card or button --

/// Tab takes the keyboard to the cards and the buttons. Return and Space
/// press the one it is on, not the entry's main action, and the bar promises
/// no other action meanwhile. The keyboard stays on a card it pressed: the
/// next Return would mean the entry's main action otherwise.
#[gpui::test]
fn return_presses_the_card_or_button_that_has_the_keyboard(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    look(cx, panel);
    let promised = words(cx);
    assert!(promised.is_some());

    // The cards come in their order: the user name, then the password.
    tab(cx, panel, "tab", 2);
    assert_eq!(words(cx), None, "Return does something else here");
    keys_at_once(cx, panel, "enter");
    assert_eq!(app.copied(), (1, Some(SENTINEL.to_string())));
    assert_eq!(cx.opened_url(), None, "and not the website");
    assert!(panel_is_open(cx));
    assert!(!in_the_search(cx, panel), "pressed, the card keeps it");
    keys_at_once(cx, panel, "enter");
    assert_eq!(app.copied(), (2, Some(SENTINEL.to_string())), "again");
    assert_eq!(cx.opened_url(), None);
    keys_at_once(cx, panel, "space");
    assert_eq!(app.copied().0, 3, "Space too");

    // From the search backwards: "Actions", then "Clear now".
    click(cx, panel, "fp-search-line-text");
    assert!(in_the_search(cx, panel));
    assert_eq!(words(cx), promised);
    tab(cx, panel, "shift-tab", 1);
    keys_at_once(cx, panel, "enter");
    assert!(list_is_open(&app, cx), "Actions");
    assert_eq!(app.copied().0, 3);
    keys_at_once(cx, panel, "escape");
    click(cx, panel, "fp-search-line-text");
    tab(cx, panel, "shift-tab", 2);
    keys_at_once(cx, panel, "enter");
    assert_eq!(app.copied().1, None, "Clear now");
    assert_eq!(cx.opened_url(), None);
}

/// Return on a card that may not copy yet leaves the keyboard on the card, so
/// that the next Return means the card as well, and not the entry's main
/// action. Tab moves the keyboard while the bar says what failed, and what
/// changes in the vault meanwhile does not move it.
#[gpui::test]
fn the_keyboard_stays_on_a_card_whatever_the_panel_says(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    tab(cx, panel, "tab", 2);
    keys_at_once(cx, panel, "enter");
    assert_eq!(
        app.copied().0,
        0,
        "the test needs a press that came too early"
    );
    assert_eq!(status(cx), Some(tr!("quick.footer.nothing_copied.again")));
    assert!(!in_the_search(cx, panel), "the card lost the keyboard");
    look(cx, panel);
    keys_at_once(cx, panel, "enter");
    assert_eq!(app.copied(), (1, Some(SENTINEL.to_string())));
    assert_eq!(cx.opened_url(), None, "Return opened the website instead");

    // A sync, and the end of the flash and of the copy's time.
    app.state.update(cx, |_, cx| cx.notify());
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!in_the_search(cx, panel), "a sync took the keyboard away");

    // What failed is read with the key that moves on, and that key works.
    click(cx, panel, "fp-search-line-text");
    app.pasteboard.fail_writes(true);
    keys(cx, panel, "cmd-shift-c");
    assert!(app.vm(cx).read_with(cx, |vm, _| vm.error()).is_some());
    keys_at_once(cx, panel, "tab");
    assert!(!in_the_search(cx, panel), "Tab was swallowed");
}

/// The keys that move the selection and open the action list bring the
/// keyboard back to the search: Return is for the row they go to.
#[gpui::test]
fn the_keys_that_select_bring_the_keyboard_back(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Presales wiki").user("nora")]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    for key in ["down", "up", "cmd-2", "cmd-1", "cmd-k"] {
        tab(cx, panel, "tab", 1);
        keys_at_once(cx, panel, key);
        assert!(in_the_search(cx, panel), "{key}");
    }
    assert!(list_is_open(&app, cx));
}

/// The ring around the card with the keyboard is drawn whole, on every card.
#[gpui::test]
fn the_focus_ring_of_a_card_is_not_cut_off(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    let room = bounds(cx, panel, "fp-preview-cards");
    for (card, tabs) in [
        ("fp-preview-user", 1),
        ("fp-preview-password", 1),
        ("fp-preview-code", 1),
        ("fp-preview-address", 1),
    ] {
        tab(cx, panel, "tab", tabs);
        let ring = bounds(cx, panel, "fp-focus-ring");
        assert_eq!(ring.center(), bounds(cx, panel, card).center(), "{card}");
        assert_eq!(ring.intersect(&room), ring, "{card}: cut off");
    }
}

/// The buttons on the page of a search without a match have a line around
/// them, or in the light look nobody would see that they are buttons.
#[gpui::test]
fn the_buttons_of_an_empty_page_have_a_line(cx: &mut TestAppContext, empty: &mut TestAppContext) {
    for (cx, entries, search) in [(cx, vec![sales()], "zzz"), (empty, Vec::new(), "")] {
        let app = open_app(cx, &entries);
        let panel = app.open_panel(cx);
        assert!(!drawn(cx, panel, "fp-button-edge") || entries.is_empty());
        if !search.is_empty() {
            type_into(cx, panel, search);
        }
        let buttons = bounds(cx, panel, "fp-panel-page-buttons");
        let edge = bounds(cx, panel, "fp-button-edge");
        assert_eq!(edge.intersect(&buttons), edge);
    }
}

/// While the action list is open, the page behind it shows none of its
/// buttons, which are rows of the list: "New entry" stands there once. The
/// page does not move, and the keyboard, which may have been on a button, is
/// in the search field.
#[gpui::test]
fn an_empty_page_hides_its_buttons_behind_the_action_list(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "zzz");
    let title = bounds(cx, panel, "fp-panel-page-title");
    tab(cx, panel, "tab", 1);
    keys(cx, panel, "cmd-k");
    assert!(list_is_open(&app, cx));
    assert!(!drawn(cx, panel, "fp-button-edge"), "a button and its row");
    assert_eq!(bounds(cx, panel, "fp-panel-page-title"), title);
    assert!(in_the_search(cx, panel));
    keys(cx, panel, "escape");
    assert!(!list_is_open(&app, cx));
    assert!(drawn(cx, panel, "fp-button-edge"), "the button is back");
}

/// The keys of the panel work from a card too: the arrows and Cmd with a
/// number select, Cmd+C copies the user name, and Cmd+W closes the panel and
/// not the main window behind it.
#[gpui::test]
fn the_panels_keys_work_from_a_card(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Presales wiki").user("nora")]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    look(cx, panel);
    let first = app.selected_title(cx);
    tab(cx, panel, "tab", 1);
    keys_at_once(cx, panel, "down");
    let second = app.selected_title(cx);
    assert_ne!(second, first, "down");
    keys_at_once(cx, panel, "up");
    assert_eq!(app.selected_title(cx), first, "up");
    keys_at_once(cx, panel, "cmd-2");
    assert_eq!(app.selected_title(cx), second, "Cmd+2");
    keys_at_once(cx, panel, "cmd-1");
    look(cx, panel);
    if in_the_search(cx, panel) {
        tab(cx, panel, "tab", 1);
    }
    keys_at_once(cx, panel, "cmd-c");
    assert_eq!(
        app.copied(),
        (1, Some("petra.engel@example.com".to_string()))
    );
    if in_the_search(cx, panel) {
        tab(cx, panel, "tab", 1);
    }
    keys_at_once(cx, panel, "cmd-w");
    assert!(!panel_is_open(cx), "Cmd+W");
    assert!(
        cx.update(|cx| actions::main_window(cx)).is_some(),
        "it closed the main window"
    );
}

// ------------------------------------------------- where the keyboard is --

/// "Clear now" goes when there is nothing left to clear: after its time,
/// after another app copied something, and after it was pressed. The
/// keyboard goes back to the search then, and the panel still hears Escape.
/// The flash of the copy is over before Tab moves the keyboard: its end
/// changes the model, which gives the keyboard back by itself.
#[gpui::test]
fn the_keyboard_comes_back_when_clear_now_goes(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    for end in ["its time", "another app", "Return on it"] {
        keys(cx, panel, "cmd-shift-c");
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        tab(cx, panel, "shift-tab", 2);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(bar(cx).clear, "{end}: the test needs the button");
        assert!(!in_the_search(cx, panel), "{end}: it moved too early");
        match end {
            "its time" => cx.executor().advance_clock(Duration::from_secs(8)),
            "another app" => {
                app.pasteboard.foreign_write("theirs");
                cx.executor().advance_clock(Duration::from_secs(1));
            }
            _ => keys_at_once(cx, panel, "enter"),
        }
        cx.run_until_parked();
        assert!(!bar(cx).clear, "{end}: the test needs the button gone");
        assert!(in_the_search(cx, panel), "{end}");
        type_into(cx, panel, "f");
        assert_eq!(app.query(cx), "salesf", "{end}");
        keys(cx, panel, "backspace");
    }
    keys_at_once(cx, panel, "escape");
    assert_eq!(app.query(cx), "", "Escape");
}

/// A press on a card takes the keyboard along. It comes back to the search
/// when the mouse is let go, also when that is somewhere else.
#[gpui::test]
fn the_keyboard_comes_back_after_a_drag_off_a_card(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sale");
    look(cx, panel);
    let from = bounds(cx, panel, "fp-preview-password").center();
    let to = bounds(cx, panel, "fp-preview-title").center();
    let mut window = VisualTestContext::from_window(panel, cx);
    window.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    window.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    window.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(app.copied().0, 0, "let go beside the card");
    assert!(in_the_search(cx, panel));
    click_at_once(cx, panel, "fp-preview-password");
    assert_eq!(app.copied().0, 1);
    type_into(cx, panel, "s");
    assert_eq!(app.query(cx), "sales");
}

// ------------------------------------------------ the actions of the app --

/// The rows for the app: a new entry, a password from the generator in one,
/// and the main window as it was. Each closes the panel and shows FerrisPass.
#[gpui::test]
fn the_rows_for_the_app_hand_over_to_the_main_window(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales().field("otp", OTP)]);
    let password = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            crate::app::with_shared_shell(cx, |shell, cx| {
                shell
                    .new_entry_password_input()
                    .read(cx)
                    .value()
                    .to_string()
            })
        })
        .expect("the main window")
    };
    let overlay =
        |cx: &mut TestAppContext| app.state.read_with(cx, |state, _| state.overlay().clone());

    let panel = app.open_panel(cx);
    super::apps::run_command(cx, panel, CommandId::APP_OPEN);
    assert!(!panel_is_open(cx), "Open FerrisPass");
    assert_eq!(overlay(cx), Overlay::None);

    // Where nothing is selected.
    let panel = app.open_panel(cx);
    type_into(cx, panel, "zzz");
    super::apps::run_command(cx, panel, CommandId::APP_NEW_ENTRY);
    assert!(!panel_is_open(cx), "New entry");
    assert_eq!(overlay(cx), Overlay::AddEntry);
    assert_eq!(password(cx), "", "an empty form");

    // By its row, and by the keys that stand on it.
    let mut made = Vec::new();
    for by_key in [false, true] {
        let app = &app;
        app.state.update(cx, |state, cx| state.close_overlay(cx));
        cx.run_until_parked();
        let panel = app.open_panel(cx);
        if by_key {
            keys(cx, panel, "alt-cmd-g");
        } else {
            super::apps::run_command(cx, panel, CommandId::APP_GENERATE_PASSWORD);
        }
        assert!(!panel_is_open(cx), "Roll a new password");
        assert_eq!(overlay(cx), Overlay::AddEntry);
        made.push(password(cx));
    }
    assert!(made.iter().all(|password| password.len() >= 8));
    assert_ne!(made[0], made[1], "a new one each time");
    assert_eq!(app.copied().0, 0, "nothing goes to the clipboard");

    // What is in the form by now is a draft, and it stays.
    let panel = app.open_panel(cx);
    keys(cx, panel, "alt-cmd-g");
    assert_eq!(password(cx), made[1], "the draft was replaced");
}
