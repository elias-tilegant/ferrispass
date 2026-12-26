use gpui::accesskit::Live;
use gpui::{AnyElement, Bounds, Pixels, TestAppContext, VisualTestContext};

#[cfg(debug_assertions)]
use super::super::copper;
use super::super::main_window::nodes::heard;
use super::super::probe;
use super::*;
use crate::ui::ds::tokens::{TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};

const WHAT: &str = "Nothing was typed.";
const HELPS: &str = "Try again.";

fn failure(what: &'static str, buttons: &[&'static str]) -> Hud {
    let hud = Hud::new("hud", HudSign::Failed, what).helps(Some(HELPS.into()));
    let buttons = buttons.iter().map(|name| Button::secondary(*name, *name));
    buttons.fold(hud, Hud::button)
}

/// The display in a window with more room than it takes, at both text sizes.
/// The last argument of `look` is one point of the design.
fn at_both_sizes(
    cx: &mut TestAppContext,
    build: fn() -> Hud,
    look: impl Fn(&mut VisualTestContext, Pixels),
) {
    for text_size in [TEXT_SIZE_STANDARD, TEXT_SIZE_LARGE] {
        let cx = probe::window(cx, move |window, _| -> AnyElement {
            window.set_rem_size(px(text_size));
            div().flex().items_start().child(build()).into_any_element()
        });
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        look(cx, u(1.).to_pixels(px(text_size)));
    }
}

fn at(cx: &mut VisualTestContext, part: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("{part} is not drawn"))
}

fn same(a: Pixels, b: Pixels) {
    assert!((a - b).abs() < px(0.6), "{a:?} and {b:?}");
}

/// The room above and below the words is the same, the sign stands on the
/// first line, and the buttons stand in the middle.
#[gpui::test]
fn a_failure_has_equal_edges(cx: &mut TestAppContext) {
    let build = || failure(WHAT, &["Help", "OK"]);
    at_both_sizes(cx, build, |cx, point| {
        let [hud, sign, words, buttons] =
            ["fp-hud", "fp-hud-sign", "fp-hud-words", "fp-hud-buttons"].map(|part| at(cx, part));
        same(words.top() - hud.top(), point * 12.);
        same(hud.bottom() - words.bottom(), point * 12.);
        same(sign.left() - hud.left(), point * 16.);
        same(words.left() - sign.right(), point * 12.);
        same(sign.top(), at(cx, "fp-hud-what").top());
        same(hud.right() - buttons.right(), point * 12.);
        same(buttons.left() - words.right(), point * 24.);
        same(buttons.center().y, hud.center().y);
        same(buttons.size.height, point * dimension::HEIGHT_CONTROL);
    });
}

/// One line has no button. The words end as far from the edge as the sign
/// begins.
#[gpui::test]
fn one_line_has_equal_edges(cx: &mut TestAppContext) {
    at_both_sizes(
        cx,
        || Hud::new("hud", HudSign::Done, WHAT),
        |cx, point| {
            let [hud, sign, words] =
                ["fp-hud", "fp-hud-sign", "fp-hud-words"].map(|part| at(cx, part));
            same(sign.left() - hud.left(), point * 14.);
            same(hud.right() - words.right(), point * 14.);
            same(sign.center().y, words.center().y);
            same(hud.size.height, point * 38.);
        },
    );
}

/// A long sentence wraps, so that the display stays narrower than the quick
/// access panel.
#[gpui::test]
fn long_words_wrap(cx: &mut TestAppContext) {
    let build = || failure(Box::leak("typed ".repeat(40).into_boxed_str()), &["OK"]);
    at_both_sizes(cx, build, |cx, point| {
        let words = at(cx, "fp-hud-words");
        same(words.size.width, point * dimension::WIDTH_HUD_MAX);
        assert!(at(cx, "fp-hud").size.width < point * dimension::WIDTH_PANEL);
        assert!(at(cx, "fp-hud-what").size.height > point * 30.);
        same(at(cx, "fp-hud-sign").top(), words.top());
    });
}

/// It is an alert or a status by its whole sentence, and VoiceOver is told the
/// words by themselves, a failure at once. A countdown is told as it began.
#[gpui::test]
fn it_says_all_of_it(cx: &mut TestAppContext) {
    let failed = heard::of(cx, |_, _| failure(WHAT, &["OK"]).into_any_element());
    let all = format!("{WHAT} {HELPS}");
    let first = &failed[0];
    assert_eq!((first.role, &first.name), (Role::Alert, &all));
    assert_eq!(heard::read_out(&failed), [(WHAT, Live::Assertive)]);

    let counts = heard::of(cx, |_, _| {
        let hud = Hud::new("hud", HudSign::Types, "In 1 second.");
        hud.says("In 3 seconds.").into_any_element()
    });
    let first = &counts[0];
    assert_eq!((first.role, &*first.name), (Role::Status, "In 1 second."));
    assert_eq!(heard::read_out(&counts), [("In 3 seconds.", Live::Polite)]);
}

/// Nothing in it asks for anything.
#[cfg(debug_assertions)]
#[gpui::test]
fn nothing_in_it_is_copper(cx: &mut TestAppContext) {
    at_both_sizes(
        cx,
        || failure(WHAT, &["Help", "OK"]),
        |cx, _| assert_eq!(cx.update(|window, cx| copper::surfaces(window, cx)), 0),
    );
}
