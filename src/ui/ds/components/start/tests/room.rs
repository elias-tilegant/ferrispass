//! What does not fit: the page goes where the keyboard is and where the news
//! are.

use gpui::{Bounds, Pixels, ScrollDelta, ScrollWheelEvent, point};

use super::*;

fn bounds(cx: &mut VisualTestContext, what: &'static str) -> Bounds<Pixels> {
    // The frame that scrolls, and the one after it.
    for _ in 0..2 {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
    cx.debug_bounds(what).unwrap_or_else(|| panic!("{what}"))
}

fn is_in_view(cx: &mut VisualTestContext, what: &'static str) -> bool {
    let what = bounds(cx, what);
    let middle = bounds(cx, "fp-start-middle");
    what.top() >= middle.top() && what.bottom() <= middle.bottom()
}

/// By a hand on the trackpad.
fn scroll(cx: &mut VisualTestContext, by: f32) {
    let position = bounds(cx, "fp-start-middle").center();
    let delta = ScrollDelta::Pixels(point(px(0.), px(by)));
    cx.simulate_event(ScrollWheelEvent {
        position,
        delta,
        ..Default::default()
    });
}

fn part(name: &'static str, height: f32) -> gpui::Div {
    div()
        .debug_selector(move || name.into())
        .flex_none()
        .h(px(height))
}

fn button() -> gpui::Div {
    part("button", 40.).child(QuietVerb::new("look", "Look").on_click(|_, _, _| {}))
}

fn low(
    cx: &mut TestAppContext,
    page: impl Fn(&mut Window, &mut App) -> StartPage + 'static,
) -> &mut VisualTestContext {
    let cx = probe::window(cx, move |window, cx| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let page = page(window, cx).action(go());
        StartFrame::new(Stage::Low, page).into_any_element()
    });
    cx.simulate_resize(size(px(460.), px(400.)));
    cx
}

/// The red ring of something wrong stays when the keyboard goes on. The page
/// does not go there for it.
#[gpui::test]
fn the_page_goes_only_to_what_has_the_keyboard(cx: &mut TestAppContext) {
    for has_words in [false, true] {
        let cx = low(cx, move |window, cx| {
            let wrong = if has_words {
                let side = SideCell::words("Five words");
                WordSlots::new(fields(window, cx), side, |_, _, _, _| {}).into_any_element()
            } else {
                LargeField::new("Name", div())
                    .error(true)
                    .into_any_element()
            };
            StartPage::new("Title")
                .child(button())
                .child(part("between", 400.))
                .child(wrong)
        });
        assert!(is_in_view(cx, "button"));
        cx.simulate_keystrokes("tab");
        assert!(is_in_view(cx, "button"), "words: {has_words}");
    }
}

/// An arrow moves the choice and the keyboard stays where it was, in the
/// group. The page goes along all the same, and stays where somebody scrolls.
#[gpui::test]
fn the_page_goes_along_with_an_arrow(cx: &mut TestAppContext) {
    let chosen = Rc::new(Cell::new(0));
    let now = chosen.clone();
    let cx = low(cx, move |window, cx| {
        let focus = window.use_keyed_state("group", cx, |_, cx| cx.focus_handle());
        let focus = focus.read(cx).clone();
        let choices = Choices::new("Place", focus, Some(now.get()), |_, _, _| {});
        let choices = (0..8).fold(choices, |choices, n| {
            choices.choice(FpIcon::Mac, format!("Place {n}"), "Somewhere")
        });
        StartPage::new("Title").child(choices)
    });
    let arrow_to = |cx: &mut VisualTestContext, n| {
        cx.simulate_keystrokes("down");
        chosen.set(n);
    };
    cx.update(|window, cx| window.focus_next(cx));
    assert!(is_in_view(cx, "fp-choice-0") && !is_in_view(cx, "fp-choice-6"));
    arrow_to(cx, 6);
    assert!(is_in_view(cx, "fp-choice-6"));
    scroll(cx, 500.);
    assert!(is_in_view(cx, "fp-choice-0") && !is_in_view(cx, "fp-choice-6"));
    arrow_to(cx, 5);
    assert!(is_in_view(cx, "fp-choice-5"));
}

/// Often the keyboard goes back to the field at the same moment.
#[gpui::test]
fn what_went_wrong_comes_before_the_keyboard(cx: &mut TestAppContext) {
    let wrong = Rc::new(Cell::new(None::<&str>));
    let says = wrong.clone();
    let cx = low(cx, move |_, _| {
        StartPage::new("Title")
            .child(button())
            .child(part("between", 400.))
            .child(part("ends", 30.))
            .went_wrong(says.get().map(Into::into))
    });
    assert!(!is_in_view(cx, "ends"));
    // From the main action back to the top of the page.
    cx.simulate_keystrokes("tab tab");
    wrong.set(Some("No room"));
    cx.update(|window, cx| window.focus_prev(cx));
    assert!(is_in_view(cx, "ends"));
}
