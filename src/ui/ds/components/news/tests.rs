//! What VoiceOver hears of the parts, and where they stand in every shape.

use std::time::Duration;

use gpui::{
    AnyElement, Bounds, IntoElement as _, ParentElement as _, Pixels, Role, ScrollHandle,
    SharedString, Styled as _, TestAppContext, VisualTestContext, div, px,
};

use super::super::copper;
use super::super::main_window::nodes::heard::{self, Heard};
use super::super::main_window::{EntryShape, EntryStep, MainAction, QuietVerb};
use super::super::probe;
use super::super::{FerrisMoment, Holds};
use super::head::in_company;
use super::*;
use crate::app::settings::TextSize;
use crate::ui::ds::text_size_points;
use crate::ui::ds::typography::u;

const SHAPES: [EntryStep; 3] = [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked];

fn verb(id: &'static str, words: &'static str) -> QuietVerb {
    QuietVerb::new(id, words).on_click(|_, _, _| {})
}

fn words(texts: &[&'static str]) -> Vec<SharedString> {
    texts.iter().map(|text| SharedString::from(*text)).collect()
}

fn keys() -> Vec<(Option<SharedString>, SharedString)> {
    let held = [("⇧", "Umschalt"), ("⌘", "Command")];
    let held = held.map(|(sign, name)| (Some(sign.into()), name.into()));
    held.into_iter()
        .chain([(None, "Leertaste".into())])
        .collect()
}

fn install(shape: EntryShape) -> MainAction {
    MainAction::new("act", shape, "Install").on_click(|_, _, _| {})
}

/// Every part there is, on one page.
fn page(shape: EntryShape) -> AnyElement {
    let scroll = ScrollHandle::new();
    NewsColumn::new("page", "New in version 1.0", shape, &scroll)
        .back(verb("back", "Back"))
        .child(NewsHead::new("head", shape, "New in version 1.0").sentence(Some("Better.".into())))
        .child(NewsAct::button(shape, install(shape)))
        .child(
            HoleNotice::new(
                "hole",
                shape,
                false,
                "Security hole closed",
                "A file was open",
            )
            .texts(words(&["Everybody could read it."]))
            .to_do(Some("Change the password.".into())),
        )
        .child(
            KeysChanged::new("changed", shape, "Different")
                .row(
                    words(&["⌘", "C"]),
                    "Copies the user",
                    "Command C, copies the user",
                )
                .row(Vec::new(), "The rest stays", "The rest stays"),
        )
        .child(
            BigThing::new("thing", shape, "Quick Access", "From every app.", &scroll)
                .verb(verb("try", "Try it"))
                .picture(Some(Picture::Keys(keys()))),
        )
        .child(
            NewsRow::new("row", shape, "Trash", "What goes there comes back.")
                .verb(verb("open", "Open"), &scroll),
        )
        .child(
            OlderVersions::new(shape, "Before", &scroll)
                .versions([
                    OlderVersion::new("old", "0.9.6", "Faster")
                        .date(Some("24 December 2026".into()))
                        .texts(words(&["It starts faster."]), true)
                        .on_click(|_, _, _| {}),
                    OlderVersion::new("older", "0.9.5", "Small things"),
                ])
                .all(verb("all", "All versions")),
        )
        .into_any_element()
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).expect(name)
}

fn near(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() < px(1.)
}

fn said(heard: &[Heard]) -> Vec<String> {
    let texts = |node: &Heard| {
        let words = [&node.name, &node.description, &node.value];
        let words = words.into_iter().filter(|words| !words.is_empty());
        words.map(String::as_str).collect::<Vec<_>>().join(" = ")
    };
    heard
        .iter()
        .map(|node| format!("{:?}: {}", node.role, texts(node)))
        .collect()
}

// ---------------------------------------------------------- what is heard --

/// All of its words, each once, and nothing of the pictures.
#[gpui::test]
fn the_page_says_all_of_its_words(cx: &mut TestAppContext) {
    let heard = heard::of(cx, |_, _| page(EntryShape::default()));
    let mut said = said(&heard);
    said.sort();
    let mut expected = [
        "Main: New in version 1.0",
        "Button: Back",
        "Heading: New in version 1.0",
        "Label: Better.",
        "Button: Install",
        "Group: Security hole closed",
        "Heading: A file was open",
        "Label: Everybody could read it.",
        "Label: Change the password.",
        "List: Different",
        "ListItem: Command C, copies the user",
        "ListItem: The rest stays",
        "Heading: Quick Access",
        "Label: From every app.",
        "Button: Try it",
        "Group: Trash",
        "Label: What goes there comes back.",
        "Button: Open",
        "Button: 0.9.6, Faster, 24 December 2026",
        "Label: It starts faster.",
        "Label: 0.9.5, Small things",
        "Button: All versions",
    ];
    expected.sort_unstable();
    assert_eq!(said, expected);
    let of = |role: Role, name: &str| {
        let mut nodes = heard.iter();
        nodes
            .find(|node| node.role == role && node.name == name)
            .expect("the node")
    };
    assert_eq!(of(Role::Heading, "New in version 1.0").level, Some(1));
    assert_eq!(of(Role::Heading, "Quick Access").level, Some(2));
    let old = of(Role::Button, "0.9.6, Faster, 24 December 2026");
    assert_eq!(old.expanded, Some(true));
}

/// Two parts with the same key: VoiceOver would hear of one of them only.
#[gpui::test]
fn no_two_nodes_have_the_same_key(cx: &mut TestAppContext) {
    let heard = heard::of(cx, |_, _| page(EntryShape::default()));
    let keys: Vec<_> = heard.iter().filter_map(|node| node.key.clone()).collect();
    for (number, key) in keys.iter().enumerate() {
        assert!(!keys[number + 1..].contains(key), "node {number}");
    }
}

#[gpui::test]
fn a_download_says_how_far_it_is(cx: &mut TestAppContext) {
    for percent in [None, Some(42)] {
        let heard = heard::of(cx, move |_, _| {
            let shape = EntryShape::default();
            NewsAct::loads("loads", shape, "Loading", percent).into_any_element()
        });
        assert_eq!(said(&heard)[0], "ProgressIndicator: Loading");
    }
}

// ----------------------------------------------------------- where it is --

/// Every part begins on the axis, whatever is on it, and what goes to the end
/// of the column ends in one line.
#[gpui::test]
fn everything_hangs_on_one_axis(cx: &mut TestAppContext) {
    for step in SHAPES {
        for size in [TextSize::Standard, TextSize::Large].map(text_size_points) {
            let shape = EntryShape::of(step);
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(size));
                let page = div().w(px(720.)).h(px(2400.)).child(page(shape));
                page.into_any_element()
            });
            let axis = at(cx, "fp-news-title").left();
            // Without room before the axis the sign of a hole stands in it.
            let hole = ["fp-hole-title", "fp-hole-to-do"].into_iter();
            let hole = hole.filter(|_| step != EntryStep::Stacked);
            for part in hole.chain([
                "fp-news-sentence",
                "fp-main-action",
                "fp-thing-name",
                "fp-thing-text",
                "fp-picture",
                "fp-news-row-text",
            ]) {
                let left = at(cx, part).left();
                assert!(near(left, axis), "{step:?} {size} {part}: {left:?}");
            }
            let side = u(QuietVerb::PADDING).to_pixels(px(size));
            let end = at(cx, "fp-news-zone").right() - side;
            assert!(near(at(cx, "fp-picture").right(), end), "{step:?} {size}");
            assert!(at(cx, "fp-older-date").right() < end, "{step:?} {size}");
        }
    }
}

/// He stands on the line under the head and ends where the labels end. The
/// words do not move for him, and without labels before the axis he is not
/// there.
#[gpui::test]
fn he_stands_on_the_line_and_nothing_moves_for_him(cx: &mut TestAppContext) {
    type Figure = Option<fn() -> FerrisMoment>;
    const FIGURES: [Figure; 4] = [
        None,
        Some(|| FerrisMoment::back_to_where_you_were("him", Holds::Key)),
        Some(|| FerrisMoment::moved_house("him")),
        Some(|| FerrisMoment::swept("him")),
    ];
    for step in SHAPES {
        for size in [TextSize::Standard, TextSize::Large].map(text_size_points) {
            let shape = EntryShape::of(step);
            let mut without = None;
            for figure in FIGURES {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(size));
                    let head = NewsHead::new("head", shape, "New in version 1.0")
                        .sentence(Some("Better.".into()))
                        .figure(figure.map(|figure| figure()));
                    let row = NewsRow::new("row", shape, "Trash", "It comes back.");
                    let page = div().w(px(720.)).pt(px(200.)).child(head).child(row);
                    page.into_any_element()
                });
                let words = ["fp-news-title", "fp-news-sentence", "fp-news-row-text"];
                let words = words.map(|part| at(cx, part));
                assert_eq!(*without.get_or_insert(words), words, "{step:?} {size}");
                let him = cx.debug_bounds("fp-ferris");
                if figure.is_none() || step == EntryStep::Stacked {
                    assert!(him.is_none(), "{step:?} {size}");
                    continue;
                }
                let (him, floor) = (him.expect("he is there"), at(cx, "fp-news-floor"));
                assert!(near(him.bottom(), floor.bottom()), "{step:?} {size}");
                assert!(near(floor.right(), words[0].left()), "{step:?} {size}");
                // Not one foot beside the line, however wide he is.
                assert!(floor.left() < him.left(), "{step:?} {size}");
                let labels = u(shape.label() + shape.gap()).to_pixels(px(size));
                let labels = words[0].left() - labels;
                assert!(floor.left() <= labels + px(0.5), "{step:?} {size}");
                let before = u(shape.gap()).to_pixels(px(size));
                assert!(
                    near(him.right(), words[0].left() - before),
                    "{step:?} {size}"
                );
            }
        }
    }
}

/// The button and the download have the same place.
#[gpui::test]
fn nothing_moves_when_the_download_begins(cx: &mut TestAppContext) {
    for step in SHAPES {
        let [button, loads] = [true, false].map(|is_button| {
            let cx = probe::window(cx, move |_, _| {
                let shape = EntryShape::of(step);
                let act = if is_button {
                    NewsAct::button(shape, install(shape))
                } else {
                    NewsAct::loads("loads", shape, "Loading", Some(5))
                };
                div().w(px(640.)).child(act).into_any_element()
            });
            let inner = if is_button {
                "fp-main-action"
            } else {
                "fp-news-loads"
            };
            (at(cx, "fp-news-act").size, at(cx, inner))
        });
        assert_eq!(button.0, loads.0, "{step:?}");
        assert!(near(button.1.left(), loads.1.left()), "{step:?}");
        assert!(near(button.1.right(), loads.1.right()), "{step:?}");
    }
}

/// As many keys as a shortcut can have, with long names, are less wide than
/// the column at the largest text in the smallest window, which is 374 wide.
#[gpui::test]
fn the_keys_stay_inside_of_the_picture(cx: &mut TestAppContext) {
    let five = || {
        let more = [("⌃", "Control"), ("⌥", "Option")];
        let more = more.map(|(sign, name)| (Some(sign.into()), name.into()));
        more.into_iter().chain(keys()).collect::<Vec<_>>()
    };
    for width in [374., 460.] {
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(text_size_points(TextSize::Standard)));
            let picture = Picture::Keys(five());
            div().w(px(width)).child(picture).into_any_element()
        });
        let ground = at(cx, "fp-picture");
        let (first, last) = (at(cx, "fp-big-key-0"), at(cx, "fp-big-key-4"));
        let before = first.left() - ground.left();
        assert!(before >= px(12.), "{width}: {before:?}");
        let after = ground.right() - last.right();
        assert!(near(before, after), "{width}: {before:?} and {after:?}");
    }
}

/// A hole has its sign before the axis, and the words stay on it.
#[gpui::test]
fn a_hole_has_a_sign(cx: &mut TestAppContext) {
    let cx = probe::window(cx, |_, _| page(EntryShape::default()));
    let sign = at(cx, "fp-mark-sign");
    assert!(sign.right() < at(cx, "fp-hole-title").left());
}

// ------------------------------------------------------------- the rules --

/// Only the button of an update is copper.
#[gpui::test]
fn the_button_of_an_update_is_the_only_copper(cx: &mut TestAppContext) {
    let shape = EntryShape::default();
    let count = |cx: &mut TestAppContext, build: fn(EntryShape) -> AnyElement| {
        let cx = probe::window(cx, move |_, _| build(shape));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            copper::surfaces(window, cx)
        })
    };
    assert_eq!(count(cx, page), 1);
    let again = |shape| NewsAct::button(shape, install(shape).calm(true)).into_any_element();
    assert_eq!(count(cx, again), 0);
}

/// What was unfolded is there, and a version without words of its own is no
/// button.
#[gpui::test]
fn a_version_unfolds_only_if_there_is_something(cx: &mut TestAppContext) {
    for (has_texts, is_open) in [(true, true), (true, false), (false, true)] {
        let cx = probe::window(cx, move |_, _| {
            let texts = if has_texts {
                words(&["Faster."])
            } else {
                Vec::new()
            };
            let version = OlderVersion::new("old", "0.9.6", "Faster")
                .texts(texts, is_open)
                .on_click(|_, _, _| {});
            OlderVersions::new(EntryShape::default(), "Before", &ScrollHandle::new())
                .versions([version])
                .into_any_element()
        });
        let heard = heard::again(cx);
        assert_eq!(heard.iter().any(|node| node.pressable), has_texts);
        let shows = cx.debug_bounds("fp-older-texts").is_some();
        assert_eq!(shows, has_texts && is_open, "{has_texts} {is_open}");
    }
}

#[test]
fn the_last_word_is_not_alone() {
    let of = |text: &'static str| in_company(&text.into()).to_string();
    assert_eq!(
        of("Nobody has to do anything."),
        "Nobody has to do\u{a0}anything."
    );
    assert_eq!(of("Faster"), "Faster");
    let long = "Donaudampfschifffahrt Kapitänsmützenabzeichen";
    assert_eq!(of(long), long, "together they need a line of their own");
}

/// A meter of unknown length passes by, and stands still with Reduce Motion.
#[gpui::test]
fn a_download_of_unknown_size_moves_only_if_it_may(cx: &mut TestAppContext) {
    for still in [false, true] {
        cx.update(|cx| cx.set_reduce_motion(still));
        let cx = probe::window(cx, |_, _| {
            let shape = EntryShape::default();
            NewsAct::loads("loads", shape, "Loading", None).into_any_element()
        });
        let piece = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            at(cx, "fp-meter-done").left()
        };
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let before = piece(cx);
        cx.executor().advance_clock(Duration::from_millis(400));
        assert_eq!(piece(cx) == before, still, "{still}");
    }
}
