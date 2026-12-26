//! What VoiceOver hears of the parts, and where they stand in every shape.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::accesskit::Live;
use gpui::{
    AnyElement, Bounds, InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels,
    Styled as _, TestAppContext, VisualTestContext, div, px,
};

use super::super::main_window::nodes::heard;
use super::super::main_window::{
    EntryShape, EntryStep, EntryTile, FirstStep, MainAction, QuietVerb,
};
use super::super::probe;
use super::*;
use crate::app::settings::TextSize;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::text_size_points;
use crate::ui::ds::typography::u;

fn act(shape: EntryShape) -> MainAction {
    MainAction::new("act", shape, "Change password").on_click(|_, _, _| {})
}

fn verb(id: &'static str, words: &'static str) -> QuietVerb {
    QuietVerb::new(id, words).on_click(|_, _, _| {})
}

fn notice(shape: EntryShape) -> Advice {
    Advice::new("notice", shape, AdviceTone::Date, "Expired 3 days ago")
        .why("This affects everyone in the team.")
        .why("The same password in two places")
        .step(
            AdviceStep::new("one", 1, "Change it in BRQ 200", "Step 1 of 2, Change it")
                .verb(verb("type", "Type in…"))
                .verb(verb("sign-in", "Sign in")),
        )
        .step(
            AdviceStep::new("two", 2, "Enter the new one here", "Step 2 of 2, Enter it")
                .why("Save it only once BRQ 200 has accepted it."),
        )
        .action(act(shape))
}

/// Checks everything that is said, with its role. The tests hear the parts in
/// the order they are built in, which is not the one on the page: a part
/// inside another one is built after what is around it.
fn says<const N: usize>(
    cx: &mut TestAppContext,
    build: impl Fn() -> AnyElement + 'static,
    mut expected: [&str; N],
) {
    let said = heard::of(cx, move |_, _| build());
    let mut said: Vec<String> = said
        .iter()
        .map(|node| {
            let words = [&node.name, &node.value];
            let words: Vec<&str> = words
                .into_iter()
                .filter(|words| !words.is_empty())
                .map(|words| &**words)
                .collect();
            format!("{:?}: {}", node.role, words.join(" = "))
        })
        .collect();
    said.sort();
    expected.sort_unstable();
    assert_eq!(said, expected);
}

// ------------------------------------------------------------ the notice --

#[gpui::test]
fn a_notice_says_all_of_its_words(cx: &mut TestAppContext) {
    says(
        cx,
        || notice(EntryShape::default()).into_any_element(),
        [
            "Heading: Expired 3 days ago",
            "Label: This affects everyone in the team.",
            "Label: The same password in two places",
            "Label: Step 1 of 2, Change it",
            "Button: Type in…",
            "Button: Sign in",
            "Label: Step 2 of 2, Enter it. Save it only once BRQ 200 has accepted it.",
            "Button: Change password",
        ],
    );
}

/// "New password saved" comes up while the person looks somewhere else.
#[gpui::test]
fn only_news_are_read_out(cx: &mut TestAppContext) {
    for news in [false, true] {
        let said = heard::of(cx, move |_, _| {
            let shape = EntryShape::default();
            Advice::new("notice", shape, AdviceTone::Done, "New password saved")
                .news(news)
                .into_any_element()
        });
        let expected: &[_] = if news {
            &[("New password saved", Live::Polite)]
        } else {
            &[]
        };
        assert_eq!(heard::read_out(&said), expected);
    }
}

/// Nothing looks done before it is: a notice that waits has no sign.
#[gpui::test]
fn a_notice_that_waits_has_no_sign(cx: &mut TestAppContext) {
    for tone in AdviceTone::ALL {
        let cx = probe::window(cx, move |_, _| {
            Advice::new("notice", EntryShape::default(), tone, "Words").into_any_element()
        });
        let sign = cx.debug_bounds("fp-mark-sign").is_some();
        assert_eq!(sign, tone != AdviceTone::Underway, "{tone:?}");
    }
}

// ----------------------------------------------------- the other parts --

#[gpui::test]
fn the_overview_reads_as_sentences(cx: &mut TestAppContext) {
    let page = || {
        let shape = EntryShape::default();
        let tile = EntryTile::new(FpIcon::Key);
        let act = MainAction::new("act", shape, "Start here").on_click(|_, _, _| {});
        div()
            .child(PageHead::new("page", shape, "Things to do").text("7 of 48 entries."))
            .child(First::new(
                "first",
                shape,
                "First",
                tile,
                "Library",
                "Expired 3 days ago",
                act,
            ))
            .child(Tallies::new(
                "counts",
                shape,
                [
                    Tally::new(1_200, "Expired", "The date has passed."),
                    Tally::new(1, "Reused", "It opens the others too."),
                ],
            ))
            .child(
                MarkedRow::new(
                    "locked",
                    shape,
                    RowMark::Sign(FpIcon::ChestShut),
                    "Family is locked",
                    "Its entries are not checked.",
                )
                .verb(verb("unlock", "Unlock…")),
            )
            .child(
                MarkedRow::new("done", shape, RowMark::Done, "Master password", "Changed.")
                    .says("Step 2 of 4, done, Master password"),
            )
            .child(ThinBar::new("bar", 42, 171, "42 of 171"))
            .child(SideNote::new("not", shape, "Not checked", "Stolen ones."))
            .into_any_element()
    };
    says(
        cx,
        page,
        [
            "Heading: Things to do",
            "Label: 7 of 48 entries.",
            "Label: First, Library. Expired 3 days ago",
            "Button: Start here",
            "Label: Expired, 1,200. The date has passed.",
            "Label: Reused, 1. It opens the others too.",
            "Label: Family is locked. Its entries are not checked.",
            "Button: Unlock…",
            "Label: Step 2 of 4, done, Master password. Changed.",
            "ProgressIndicator: 42 of 171",
            "Label: Not checked. Stolen ones.",
        ],
    );
}

/// The first one that is new shows, and a bar that looks full is full.
#[gpui::test]
fn a_bar_neither_hides_a_start_nor_claims_the_end(cx: &mut TestAppContext) {
    for (done, all) in [(0, 171), (1, 1000), (42, 171), (999, 1000), (7, 7), (9, 7)] {
        let cx = probe::window(cx, move |_, _| {
            div()
                .w(px(440.))
                .child(ThinBar::new("bar", done, all, "a bar"))
                .into_any_element()
        });
        let bar = cx.debug_bounds("fp-thin-bar").expect("the bar");
        let filled = cx.debug_bounds("fp-thin-bar-done");
        assert_eq!(filled.is_some(), done > 0, "{done} of {all}");
        let Some(filled) = filled else { continue };
        assert!(filled.size.width >= bar.size.height, "{done} of {all}");
        let full = filled.right() >= bar.right() - px(2.);
        assert_eq!(full, done >= all, "{done} of {all}: {filled:?}");
    }
}

/// The parts at the widths where an entry gives something up, and in large
/// text. Words begin on the axis, end inside the entry, and stand over each
/// other and not in each other.
#[gpui::test]
fn the_words_stand_on_the_axis_in_every_shape(cx: &mut TestAppContext) {
    let long = "Passwörter der Einträge ändern, die noch aus der Zeit davor sind";
    let why = "Die älteren Dateien dort lassen sich weiter mit dem alten Master-Passwort öffnen.";
    for width in [300., 340., 360., 520., 521., 600., 628., 700.] {
        for text_size in [TextSize::Standard, TextSize::Large].map(text_size_points) {
            let shape = EntryShape::for_width(px(width), px(text_size));
            let cx = probe::window(cx, move |_, _| {
                let row = MarkedRow::new("row", shape, RowMark::Number(3), long, why)
                    .verb(verb("open", "In SharePoint öffnen").leads_out())
                    .bar(ThinBar::new("bar", 42, 171, "a bar"));
                div()
                    .debug_selector(|| "entry".into())
                    .w(px(width - 2. * shape.margin()))
                    .child(row)
                    .into_any_element()
            });
            let of = |cx: &mut VisualTestContext, name| -> Bounds<Pixels> {
                cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}"))
            };
            // The room a verb has around its word, and what is lost in
            // rounding.
            let rem = cx.update(|window, _| window.rem_size());
            let [side, over] = [8., 5.].map(|room| u(room).to_pixels(rem));
            let near = |one: Pixels, other: Pixels| (one - other).abs() < px(1.);
            let entry = of(cx, "entry");
            let mark = of(cx, "fp-mark-number");
            let title = of(cx, "fp-line-title");
            let sentence = of(cx, "fp-line-sentence");
            let button = of(cx, "fp-quiet-verb");
            let bar = of(cx, "fp-thin-bar");
            assert!(mark.right() < title.left(), "{width}: {mark:?} {title:?}");
            assert!(near(mark.top(), title.top()), "{width}");
            assert!(near(title.left(), sentence.left()), "{width}");
            assert!(near(title.left(), bar.left()), "{width}");
            assert!(sentence.top() >= title.bottom(), "{width}");
            assert!(bar.top() >= sentence.bottom(), "{width}");
            assert!(bar.right() <= entry.right() + px(0.1), "{width}");
            // The word of the verb, without the room its surface has.
            let word = button.right() - side;
            assert!(word <= entry.right() + px(1.), "{width}: {button:?}");
            if shape.narrow() {
                assert!(near(button.left() + side, title.left()), "{width}");
                assert!(button.top() + over >= sentence.bottom(), "{width}");
                assert!(bar.top() >= button.bottom() - over, "{width}: {button:?}");
            } else {
                assert!(button.left() >= title.right(), "{width}: {button:?}");
                let first_line = title.top() + u(9.).to_pixels(rem);
                assert!(near(button.center().y, first_line), "{width}");
            }
        }
    }
}

/// One of the numbers can have four digits and the next one a single one. The
/// names and the sentences stand below each other all the same.
#[gpui::test]
fn a_long_number_moves_no_other_line(cx: &mut TestAppContext) {
    for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
        let shape = EntryShape::of(step);
        let [short, long] = [4, 5_008].map(|number| {
            let cx = probe::window(cx, move |_, _| {
                let tally = Tally::new(number, "Passwords", "They differ.");
                let tallies = Tallies::new("counts", shape, [tally]);
                div().w(px(500.)).child(tallies).into_any_element()
            });
            ["fp-mark-number", "fp-line-title", "fp-line-sentence"]
                .map(|part| cx.debug_bounds(part).expect(part))
        });
        for [mark, title, sentence] in [short, long] {
            assert!(mark.right() < title.left(), "{step:?}");
            // The hairline over the words is lost in rounding.
            assert!((mark.top() - title.top()).abs() < px(1.), "{step:?}");
            assert_eq!(sentence.left(), short[2].left(), "{step:?}");
            if step == EntryStep::Stacked {
                assert_eq!(mark.left(), sentence.left(), "{step:?}");
            } else {
                assert_eq!(title.left(), short[1].left(), "{step:?}");
            }
        }
    }
}

/// A verb is higher than its line, and the line does not get higher for it.
#[gpui::test]
fn a_verb_beside_a_title_moves_nothing(cx: &mut TestAppContext) {
    let shape = EntryShape::default();
    let [with, without] = [true, false].map(|with| {
        let cx = probe::window(cx, move |_, _| {
            let row = MarkedRow::new("row", shape, RowMark::Done, "Title", "Sentence");
            let row = if with {
                row.verb(verb("a", "Show"))
            } else {
                row
            };
            let row = div().debug_selector(|| "row".into()).child(row);
            div().child(row).into_any_element()
        });
        cx.debug_bounds("row").expect("the row").size.height
    });
    assert!((with - without).abs() < px(1.), "{with} and {without}");
}

/// "Connect first" stands between the reason and the steps.
#[gpui::test]
fn what_comes_first_stands_over_the_steps(cx: &mut TestAppContext) {
    for shape in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked].map(EntryShape::of) {
        let cx = probe::window(cx, move |_, _| {
            let first = FirstStep::new("vpn", shape, "First", "Nordhafen GP", "Open Nordhafen GP");
            let first = first.on_open(|_, _, _| {});
            Advice::new("notice", shape, AdviceTone::Date, "Expired")
                .first(first)
                .step(AdviceStep::new("one", 1, "Change it", "Step 1, Change it"))
                .into_any_element()
        });
        let of = |cx: &mut VisualTestContext, name| cx.debug_bounds(name).expect(name);
        let headline = of(cx, "fp-advice");
        let first = of(cx, "fp-first-step");
        let step = of(cx, "fp-mark-number");
        assert!(headline.bottom() < first.top(), "{shape:?}");
        assert!(first.bottom() < step.top(), "{shape:?}");
    }
}

/// The rows that end a list say what they do, and their words begin where
/// those of an entry's row do. The first one is as high as it claims.
#[gpui::test]
fn what_ends_a_list_is_a_button_as_wide_as_a_row(cx: &mut TestAppContext) {
    let ends = || {
        let shows = ListEnd::new("hidden", "1 hidden")
            .verb("Show")
            .ruled(true)
            .on_click(|_, _, _| {});
        let leads = ListEnd::new("leaves", "When someone leaves").on_click(|_, _, _| {});
        [shows, leads]
    };
    says(
        cx,
        move || div().children(ends()).into_any_element(),
        ["Button: 1 hidden, Show", "Button: When someone leaves"],
    );
    let cx = probe::window(cx, move |_, _| {
        let [first, second] = ends();
        div()
            .w(px(300.))
            .child(div().debug_selector(|| "first".into()).child(first))
            .child(div().debug_selector(|| "second".into()).child(second))
            .into_any_element()
    });
    let rem = cx.update(|window, _| window.rem_size());
    let high = |points: f32| u(points).to_pixels(rem);
    let of = |cx: &mut VisualTestContext, name| cx.debug_bounds(name).expect(name);
    let (first, second) = (of(cx, "first"), of(cx, "second"));
    assert!((first.size.height - high(LIST_END.0 + LIST_END.1)).abs() < px(1.5));
    assert!((second.size.height - high(LIST_END.0)).abs() < px(0.5));
    let line = of(cx, "fp-list-end-line");
    assert_eq!(line.left(), first.left() + px(8.));
    assert_eq!(line.right(), first.right() - px(8.));
    // The ring is inside: the list cuts off what stands over the edge.
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| window.focus_next(cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let ring = of(cx, "fp-focus-ring-inside");
    assert!(ring.top() > line.bottom() && ring.bottom() <= of(cx, "first").bottom());
}

/// The button under what comes first is as wide as the one of an entry, so it
/// stays where it is when it is pressed and the entry comes up.
#[gpui::test]
fn the_button_is_as_wide_as_in_an_entry(cx: &mut TestAppContext) {
    for shape in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked].map(EntryShape::of) {
        let [overview, entry] = [true, false].map(|overview| {
            let cx = probe::window(cx, move |_, _| {
                let button = act(shape);
                let part = if overview {
                    let tile = EntryTile::new(FpIcon::Key);
                    First::new("first", shape, "First", tile, "Library", "Old", button)
                        .into_any_element()
                } else {
                    button.into_any_element()
                };
                div().w(px(480.)).child(part).into_any_element()
            });
            let button = cx.debug_bounds("fp-main-action").expect("a button");
            (button.left(), button.size.width)
        });
        assert_eq!(overview, entry, "{shape:?}");
    }
}

/// Tab reaches the rows behind the entries, and Return runs them.
#[gpui::test]
fn the_rows_behind_the_entries_are_reached_with_the_keyboard(cx: &mut TestAppContext) {
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let cx = probe::window(cx, {
        let pressed = pressed.clone();
        move |_, _| {
            let end = |name: &'static str| {
                let pressed = pressed.clone();
                ListEnd::new(name, name).on_click(move |_, _, _| pressed.borrow_mut().push(name))
            };
            div()
                .w(px(300.))
                .child(end("hidden"))
                .child(end("leaves"))
                .into_any_element()
        }
    });
    for _ in 0..2 {
        cx.update(|window, cx| window.focus_next(cx));
        heard::press(cx, "enter");
    }
    assert_eq!(*pressed.borrow(), ["hidden", "leaves"]);
}
