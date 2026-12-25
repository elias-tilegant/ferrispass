//! What VoiceOver hears of the parts of the small window, and where they are.

use gpui::{
    AnyElement, App, Bounds, IntoElement as _, ParentElement as _, Pixels, Role, ScrollHandle,
    SharedString, Styled as _, TestAppContext, VisualTestContext, div, px,
};

use super::super::main_window::nodes::heard;
use super::super::{copper, probe};
use super::*;
use crate::app::settings::TextSize;
use crate::ui::ds::text_size_points;
use crate::ui::ds::typography::u;

type Page = fn(bool, &App) -> AnyElement;

fn first_page(copied: bool, cx: &App) -> AnyElement {
    let version = VersionButton::new("version", "Version 1.0", "Copies it")
        .copied(copied.then(|| "Copied".into()))
        .on_click(|_, _, _| {});
    let rows = [
        AboutRow::new("new", "What is new").on_click(|_, _, _| {}),
        AboutRow::new("source", "Source code")
            .leads_out("GitHub", "Opens the browser")
            .on_click(|_, _, _| {}),
    ];
    AboutPage::new("page", "FerrisPass", &ScrollHandle::new())
        .under_ferris(version)
        .lead("Your passwords in an encrypted\nfile.")
        .child(div().children(between_hairlines(rows, cx)))
        .foot("Free software")
        .into_any_element()
}

fn report(copied: bool, cx: &App) -> AnyElement {
    let line = VersionLine::new("line", "FerrisPass 1.0, macOS 27.2", "Helps.", "Copy")
        .copied(copied.then(|| "Copied".into()))
        .on_click(|_, _, _| {});
    let way = ReportWay::new("way", "Something is wrong", "GitHub", "Opens the browser")
        .says(["You need an account.", "Everyone can read it."].map(SharedString::from))
        .on_click(|_, _, _| {});
    let row = AboutRow::new("row", "Licenses").under("GPL 3");
    AboutPage::new("page", "Report a problem", &ScrollHandle::new())
        .lead("Nothing is sent by itself.")
        .child(line)
        .child(div().children(between_hairlines([way], cx)))
        .child(row.on_click(|_, _, _| {}))
        .into_any_element()
}

fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name).expect(name)
}

fn near(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() < px(1.)
}

/// A sheet as wide as in the window, at both text sizes.
fn on_a_sheet(
    cx: &mut TestAppContext,
    content: Page,
    mut look: impl FnMut(&mut VisualTestContext, Pixels),
) {
    for size in [TextSize::Standard, TextSize::Large].map(text_size_points) {
        let cx = probe::window(cx, move |window, cx| {
            window.set_rem_size(px(size));
            let sheet = div()
                .w(u(WINDOW.0 - 16.))
                .h(u(400.))
                .child(content(false, cx));
            sheet.into_any_element()
        });
        look(cx, u(1.).to_pixels(px(size)));
    }
}

/// The words, each once. The line break in the sentence is for the eye, and a
/// row that leads out says so before it is pressed.
#[gpui::test]
fn the_parts_say_what_they_are(cx: &mut TestAppContext) {
    let first = heard::of(cx, |_, cx| first_page(false, cx));
    let one = |name: &str| first.iter().find(|one| one.name == name).expect("it");
    assert_eq!(one("FerrisPass").role, Role::Heading);
    assert_eq!(one("Version 1.0").role, Role::Button);
    assert_eq!(one("Version 1.0").description, "Copies it");
    assert_eq!(one("What is new").role, Role::Button);
    assert_eq!(one("Source code, GitHub").role, Role::Link);
    assert_eq!(one("Source code, GitHub").description, "Opens the browser");
    let mut values = first.iter().map(|one| one.value.as_str());
    assert!(values.any(|words| words == "Your passwords in an encrypted file."));

    let second = heard::of(cx, |_, cx| report(false, cx));
    let way = second
        .iter()
        .find(|one| one.role == Role::Link)
        .expect("it");
    assert_eq!(way.name, "Something is wrong, GitHub");
    assert_eq!(
        way.description,
        "You need an account. Everyone can read it. Opens the browser"
    );
    let row = second.iter().find(|one| one.name.starts_with("Licenses"));
    assert!(
        row.expect("it")
            .texts()
            .into_iter()
            .any(|words| words.contains("GPL 3"))
    );
}

/// Title, sentence, hairlines and the words of the rows begin on one axis and
/// what stands at the end ends on another. The surface of a row stands out by
/// as much on both sides.
#[gpui::test]
fn everything_hangs_on_one_axis(cx: &mut TestAppContext) {
    on_a_sheet(cx, report, |cx, point| {
        let axis = at(cx, "fp-about-title").left();
        for part in [
            "fp-about-lead",
            "fp-about-version-line",
            "fp-about-row-title",
        ] {
            assert!(near(at(cx, part).left(), axis), "{part}");
        }
        let line = at(cx, "fp-about-hairline");
        assert!(near(line.left(), axis));
        let end = line.right();
        let bleed = point * BLEED;
        for surface in ["fp-about-row", "fp-about-way"] {
            assert!(near(at(cx, surface).left(), axis - bleed), "{surface}");
            assert!(near(at(cx, surface).right(), end + bleed), "{surface}");
        }
    });
}

/// On the first page all words stand in the middle, and the foot is the last
/// line of the sheet.
#[gpui::test]
fn the_first_page_stands_in_the_middle(cx: &mut TestAppContext) {
    on_a_sheet(cx, first_page, |cx, point| {
        let page = at(cx, "fp-about-page");
        for part in ["fp-about-title", "fp-about-version"] {
            let middle = at(cx, part).center().x;
            assert!(near(middle, page.center().x), "{part}");
        }
        let foot = at(cx, "fp-about-foot");
        assert!(near(foot.bottom(), page.bottom()));
        assert!(at(cx, "fp-about-row").bottom() + point * 10. <= foot.bottom());
    });
}

/// "Copied" is as high as what it stands for, and nothing under it moves.
#[gpui::test]
fn nothing_moves_when_it_is_copied(cx: &mut TestAppContext) {
    for (page, under) in [
        (first_page as Page, "fp-about-lead"),
        (report, "fp-about-way"),
    ] {
        let [before, after] = [false, true].map(|copied| {
            let cx = probe::window(cx, move |_, cx| {
                let sheet = div().w(px(364.)).h(px(460.)).child(page(copied, cx));
                sheet.into_any_element()
            });
            at(cx, under)
        });
        assert_eq!(before, after, "{under}");
    }
}

/// The rows of the long list are equally high, and the line is over a row and
/// not on it, where it would cut the ring.
#[gpui::test]
fn the_line_lies_beside_a_library(cx: &mut TestAppContext) {
    let [first, next] = [false, true].map(|line| {
        let cx = probe::window(cx, move |_, _| {
            let row = AboutRow::new("row", "aes").under("0.9.3, MIT");
            let row = LibraryRow::new(row.on_click(|_, _, _| {}), line);
            div().w(px(380.)).child(row).into_any_element()
        });
        let over = cx.debug_bounds("fp-about-hairline");
        (at(cx, "fp-about-row"), over)
    });
    assert_eq!(first.0, next.0);
    assert_eq!(first.1, None, "nothing over the first");
    let line = next.1.expect("a line");
    assert_eq!(line.bottom(), next.0.top());
}

/// There is nothing the window wants from anybody.
#[gpui::test]
fn nothing_is_copper(cx: &mut TestAppContext) {
    for page in [first_page as Page, report] {
        let cx = probe::window(cx, move |_, cx| page(false, cx));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(copper::surfaces(window, cx), 0);
        });
    }
}
