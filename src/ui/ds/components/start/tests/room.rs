//! What does not fit: the page goes where the keyboard is and where the news
//! are, and a long password can be read to the end.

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

/// By key, or there would be no ring.
fn go_on(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("down");
    cx.update(|window, cx| {
        window.focus_next(cx);
        assert!(window.focused(cx).is_some() && window.last_input_was_keyboard());
    });
    cx.run_until_parked();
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
        go_on(cx);
        assert!(is_in_view(cx, "button"), "words: {has_words}");
    }
}

/// What has no room is below, and a hand on the trackpad gets there: past
/// everything a page is made of, alone and after something else.
#[gpui::test]
fn the_end_of_a_page_comes_into_view(cx: &mut TestAppContext) {
    let long = "A sentence that somebody has to read, with a few more words. ".repeat(12);
    for first in PARTS {
        for then in PARTS.into_iter().map(Some).chain([None]) {
            let long = long.clone();
            let cx = low(cx, move |_, cx| {
                let page = StartPage::new("Title").lead("A sentence.");
                let page = with_a_tall_one(page, first, &long, cx);
                match then {
                    Some(then) => with_a_tall_one(page, then, &long, cx),
                    None => page,
                }
            });
            let about = format!("{first}, {then:?}");
            assert!(!is_in_view(cx, "fp-start-end"), "{about}");
            scroll(cx, -9000.);
            assert!(is_in_view(cx, "fp-start-end"), "{about}");
            // The page ends where its last part does, but for the air below a
            // fact.
            let mut part = |n| cx.debug_bounds(format!("fp-start-part-{n}").leak());
            let last = (0..100).rev().find_map(&mut part).expect("a part");
            let gap = bounds(cx, "fp-start-end").top() - last.bottom();
            assert!(gap > px(-0.5) && gap < px(7.), "{about}: {gap:?}");
        }
    }
}

/// What a page can be made of.
const PARTS: [&str; 6] = ["facts", "many facts", "steps", "choices", "doing", "hint"];

/// `page` with one of them, higher than a low window.
fn with_a_tall_one(page: StartPage, what: &str, long: &str, cx: &mut App) -> StartPage {
    let numbered = |n: usize| -> SharedString { format!("Number {n}").into() };
    let facts = || (0..12).fold(StartFacts::new(), |all, n| all.fact(numbered(n), "It is"));
    match what {
        "facts" => page.facts(facts()),
        "many facts" => page.facts(facts().many()),
        "steps" => page.steps((0..14).fold(Steps::new(), |all, n| all.step(numbered(n)))),
        "choices" => {
            let focus = cx.focus_handle();
            let choices = Choices::new("Place", focus, Some(0), |_, _, _| {});
            page.child((0..10).fold(choices, |all, n| {
                all.choice(FpIcon::Mac, numbered(n), "Somewhere")
            }))
        }
        "doing" => page.child(Doing::new((0..20).map(numbered), 3)),
        _ => page.child(Hint::attention("hint", long.to_owned())),
    }
}

/// The way back and the main action are not in what scrolls. Whoever goes
/// there with the keyboard finds the page where it was.
#[gpui::test]
fn the_page_stays_when_the_keyboard_leaves_it(cx: &mut TestAppContext) {
    let cx = probe::window(cx, |window, _| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let page = StartPage::new("Title")
            .child(button())
            .child(part("between", 700.))
            .action(go());
        StartFrame::new(Stage::Low, page)
            .back("Back", |_, _, _| {})
            .into_any_element()
    });
    cx.simulate_resize(size(px(460.), px(400.)));
    let ring_is_in = |cx: &mut VisualTestContext, part: &'static str| {
        let part = bounds(cx, part);
        part.contains(&bounds(cx, "fp-focus-ring").center())
    };
    let half_down = |cx: &mut VisualTestContext| {
        scroll(cx, -9000.);
        scroll(cx, 200.);
        bounds(cx, "between").top()
    };
    go_on(cx);
    assert!(ring_is_in(cx, "button"));
    let before = half_down(cx);
    cx.update(|window, cx| window.focus_prev(cx));
    assert!(ring_is_in(cx, super::super::frame::BACK));
    assert_eq!(bounds(cx, "between").top(), before, "back");

    go_on(cx);
    assert!(ring_is_in(cx, "button"));
    assert!(is_in_view(cx, "button"), "the page goes along again");
    let before = half_down(cx);
    go_on(cx);
    assert!(ring_is_in(cx, "fp-main-action"));
    assert_eq!(bounds(cx, "between").top(), before, "the main action");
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
    go_on(cx);
    go_on(cx);
    wrong.set(Some("No room"));
    cx.update(|window, cx| window.focus_prev(cx));
    assert!(is_in_view(cx, "ends"));
}

/// Somebody copies it by hand, so all of it can be read, and nothing of it is
/// behind the way back and the dots.
#[gpui::test]
fn a_long_password_stays_below_the_bar(cx: &mut TestAppContext) {
    let sentence = "Donnerstags radelt Uropa quer durchs Moor und pfeift dabei laut. ";
    for (width, text_size) in [(460., TEXT_SIZE_STANDARD), (531., TEXT_SIZE_LARGE)] {
        for letters in [40, 80, 81, 100, 200, 600] {
            let own: String = sentence.chars().cycle().take(letters).collect();
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(text_size));
                let own = WrittenPassword::new("Master password", Zeroizing::new(own.clone()));
                StartFrame::new(Stage::High, StartPage::new("Title").action(go()))
                    .scene(own)
                    .step(4, "Step 4 of 4")
                    .into_any_element()
            });
            cx.simulate_resize(size(px(width), px(530.)));
            let bar = px(44. * text_size / TEXT_SIZE_STANDARD);
            let own = bounds(cx, "fp-written-password");
            assert!(own.top() >= bar, "{letters} at {width}: {own:?}");
            assert!(own.bottom() < bounds(cx, "fp-start-sheet").top());
            let text = bounds(cx, "fp-written-text");
            assert!(text.top() > own.top());
            assert_eq!(
                text.bottom() < own.bottom(),
                letters <= 200,
                "{letters} at {width}"
            );
            cx.simulate_event(ScrollWheelEvent {
                position: own.center(),
                delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
                ..Default::default()
            });
            assert!(bounds(cx, "fp-written-text").bottom() < own.bottom());
        }
    }
}

/// Two words in one field, because somebody forgot the space. They stay in
/// it, and the end with the caret is what one sees.
#[gpui::test]
fn a_long_word_stays_in_its_field(cx: &mut TestAppContext) {
    let cx = probe::window(cx, |window, cx| {
        let mut slots = fields(window, cx);
        slots[2].word = Zeroizing::new("blechdach".repeat(6));
        let side = SideCell::words("Five words");
        WordSlots::new(slots, side, |_, _, _, _| {}).into_any_element()
    });
    for _ in 0..3 {
        cx.update(|window, cx| window.focus_next(cx));
    }
    let slot = bounds(cx, "fp-slot-2");
    let caret = bounds(cx, "fp-slot-caret");
    assert!(caret.left() > slot.center().x && caret.right() < slot.right());
    // The beginning is cut off inside the edge.
    let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
    let (slot, caret) = (slot.scale(scale), caret.scale(scale));
    let caret = quads.iter().find(|quad| quad.bounds == caret);
    let seen = caret.expect("a caret").content_mask.bounds;
    assert!(seen.left() > slot.left() && seen.right() < slot.right());

    // A short one begins where the others do.
    let first = bounds(cx, "fp-slot-0");
    let word = bounds(cx, "fp-slot-text-0");
    assert!(
        word.left() - first.left() < px(20.),
        "{word:?} in {first:?}"
    );
}
