//! What gives way on a page that is higher than its room, and in which order:
//! the ground, the air over the title, the air between the parts, the tiles of
//! the five words. Only then the page scrolls. It is there in one frame.

use gpui::{Bounds, Pixels, point};

use super::*;
use crate::ui::ds::components::start::frame::WINDOW;

/// Where something is, in points at text size 13.
#[derive(Clone, Copy, Debug, PartialEq)]
struct At {
    top: f32,
    bottom: f32,
}

impl At {
    fn height(self) -> f32 {
        self.bottom - self.top
    }
}

/// A page with a part that is as high as `Cell` says.
struct Shown<'a> {
    cx: &'a mut VisualTestContext,
    higher: Rc<Cell<f32>>,
}

const FIRST: f32 = 60.;

impl<'a> Shown<'a> {
    fn new(
        cx: &'a mut TestAppContext,
        stage: Rc<Cell<Stage>>,
        page: impl Fn(StartPage) -> StartPage + 'static,
    ) -> Self {
        let higher = Rc::new(Cell::new(10.));
        let last = higher.clone();
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(TEXT_SIZE_STANDARD));
            let part = |name: &'static str, high: f32| {
                div()
                    .debug_selector(move || name.into())
                    .flex_none()
                    .h(px(high))
            };
            let page = page(StartPage::new("Title").child(part("first", FIRST)));
            let page = page.below(20., part("last", last.get())).action(go());
            let frame = StartFrame::new(stage.get(), page);
            let frame = match stage.get() {
                Stage::Welcome => frame.scene(part("ferris", 100.)),
                Stage::Slip => frame.scene(Slip::new("Sheet", "Vault", "By hand")),
                Stage::Keys => frame.scene(BigChest),
                Stage::Code => frame.scene(CodeKeys::new("Code", "H7KM-2QWP")),
                Stage::Way | Stage::Rest => {
                    let way = Route::new("The way", "This Mac", Leg::Open).place("There", false);
                    frame.scene(way.others(Leg::Open, "Other Macs"))
                }
                _ => frame,
            };
            frame.into_any_element()
        });
        cx.simulate_resize(size(px(WINDOW.0), px(WINDOW.1)));
        Self { cx, higher }
    }

    fn draw(&mut self) {
        self.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn at(&mut self, part: &'static str) -> At {
        let bounds: Bounds<Pixels> = self
            .cx
            .debug_bounds(part)
            .unwrap_or_else(|| panic!("{part}"));
        At {
            top: bounds.top().into(),
            bottom: bounds.bottom().into(),
        }
    }

    /// Makes the page `over` points higher than its room, and draws it once.
    fn is_over(&mut self, over: f32) {
        self.higher.set(10.);
        self.draw();
        let free = self.at("fp-start-middle").bottom - self.at("fp-start-end").bottom;
        assert!(free > 0., "{free}");
        self.higher.set(10. + free + over);
        self.draw();
    }

    /// The air over the title, above the first part, and between the two.
    fn air(&mut self) -> [f32; 3] {
        let [page, title, middle, first, last] = [
            "fp-start-page",
            "fp-start-title",
            "fp-start-middle",
            "first",
            "last",
        ]
        .map(|part| self.at(part));
        [
            title.top - page.top,
            first.top - middle.top,
            last.top - first.bottom,
        ]
    }

    fn scrolls(&mut self) -> bool {
        self.at("fp-start-end").bottom > self.at("fp-start-middle").bottom + 1.
    }
}

fn resting(stage: Stage) -> Rc<Cell<Stage>> {
    Rc::new(Cell::new(stage))
}

#[track_caller]
fn is_near(is: f32, should: f32, what: &str) {
    assert!((is - should).abs() < 0.6, "{what}: {is} and not {should}");
}

/// First the air over the title, then the air between the parts, and only then
/// the page scrolls. The foot stays where it is.
#[gpui::test]
fn the_air_goes_before_a_page_scrolls(cx: &mut TestAppContext) {
    let mut page = Shown::new(cx, resting(Stage::Low), |page| page);
    page.is_over(0.);
    let foot = page.at("fp-start-foot");
    // What is over, and what is left: 28 to 14, 22 to 12.1, 20 to 10.7.
    for (over, air, scrolls) in [
        (0., [28., 22., 20.], false),
        (6., [22., 22., 20.], false),
        (14., [14., 22., 20.], false),
        (14. + 8.4, [14., 17.6, 16.], false),
        (14. + 19.2, [14., 12.1, 10.7], false),
        (14. + 19.2 + 30., [14., 12.1, 10.7], true),
    ] {
        page.is_over(over);
        for (is, should) in page.air().into_iter().zip(air) {
            is_near(is, should, &format!("{over} over"));
        }
        assert_eq!(page.scrolls(), scrolls, "{over} over");
        assert_eq!(page.at("fp-start-foot"), foot, "{over} over");
    }
}

/// What a picture is asked for is the height at which the page begins to scroll,
/// and not a line more or less.
#[gpui::test]
fn a_picture_has_room_until_the_page_would_scroll(cx: &mut TestAppContext) {
    let answers = Rc::new(Cell::new(None));
    let asked = answers.clone();
    let high = Rc::new(Cell::new(0.));
    let last = high.clone();
    let cx = probe::window(cx, move |window, cx| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let page = || {
            let part = div().flex_none().h(px(last.get()));
            let page = StartPage::new("Title").lead("What it is about");
            let page = page
                .with_steps()
                .steps(Steps::new().step("One").step("Two"));
            page.below(20., part).action(go())
        };
        asked.set(Some(Stage::Way.has_room_over(page(), window, cx)));
        let way = Route::new("The way", "This Mac", Leg::Open).place("There", false);
        let frame = StartFrame::new(Stage::Way, page());
        let frame = frame.scene(way.others(Leg::Open, "Other Macs"));
        frame.into_any_element()
    });
    let mut seen = [0; 2];
    for height in [WINDOW.1, 530.] {
        cx.simulate_resize(size(px(WINDOW.0), px(height)));
        for higher in 0..200 {
            high.set(higher as f32);
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let [end, middle] = ["fp-start-end", "fp-start-middle"]
                .map(|part| cx.debug_bounds(part).expect(part).bottom());
            let scrolls = end > middle + px(0.6);
            assert_eq!(answers.get(), Some(!scrolls), "{higher} in {height}");
            seen[usize::from(scrolls)] += 1;
        }
    }
    assert!(seen.iter().all(|seen| *seen > 20), "{seen:?}");
}

/// The five words are the last to give way, and they do not get lower than one
/// can read them in.
#[gpui::test]
fn the_tiles_give_way_after_the_air(cx: &mut TestAppContext) {
    let mut page = Shown::new(cx, resting(Stage::Low), |page| {
        let side = SideCell::roll("roll", "Roll again", |_, _, _| {});
        page.child_that_gives(WordTiles::new("Password", secrets(&WORDS), side))
    });
    // 14 over the title, and 19.2 between the parts.
    let air = 14. + 19.2;
    for (over, tiles, scrolls) in [
        (0., 152., false),
        (air, 152., false),
        (air + 12., 140., false),
        (air + 24., 128., false),
        (air + 40., 128., true),
    ] {
        page.is_over(over);
        is_near(
            page.at("fp-word-tiles").height(),
            tiles,
            &format!("{over} over"),
        );
        assert_eq!(page.scrolls(), scrolls, "{over} over");
        // All five have the same share of it.
        let [first, last] = ["fp-word-0", "fp-word-4"].map(|word| page.at(word).height());
        is_near(first, (tiles - 8.) / 2., "the first word");
        is_near(last, first, "the last word");
    }
}

/// Facts and steps stand on the page line by line, and the air around each
/// line gives way as well.
#[gpui::test]
fn the_air_between_lines_gives_way(cx: &mut TestAppContext) {
    for (of_steps, lines, usual, least) in [
        (false, ["fp-start-fact-0", "fp-start-fact-1"], 23., 9.8),
        (true, ["fp-step-0", "fp-step-1"], 8., 4.),
    ] {
        let mut page = Shown::new(cx, resting(Stage::Low), move |page| match of_steps {
            true => page.steps(Steps::new().step("One").step("Two")),
            false => page.facts(StartFacts::new().fact("Here", "One").fact("There", "Two")),
        });
        for (over, air) in [(0., usual), (200., least)] {
            page.is_over(over);
            let [first, second] = lines.map(|line| page.at(line));
            is_near(second.top - first.bottom, air, lines[0]);
        }
    }
}

/// The ground comes before all of that, and what stands on it keeps a little
/// air on both sides. A page that has room leaves it as it is.
#[gpui::test]
fn the_ground_gives_way_first(cx: &mut TestAppContext) {
    for (stage, picture, least, air) in [
        (Stage::Way, "fp-route", 132., [4., 10.]),
        (Stage::Keys, "fp-big-chest", 134., [8., 10.]),
        (Stage::Code, "fp-code-keys", 118., [8., 10.]),
    ] {
        let what = format!("{stage:?}");
        let mut page = Shown::new(cx, resting(stage), |page| page);
        page.draw();
        assert_eq!(page.at("fp-start-sheet").top, stage.height(), "{what}");
        let gives = stage.height() - least;
        for (over, edge, title) in [
            (0., stage.height(), 28.),
            (gives / 2., stage.height() - gives / 2., 28.),
            (gives, least, 28.),
            (gives + 8., least, 20.),
            (gives + 200., least, 14.),
        ] {
            page.is_over(over);
            is_near(page.at("fp-start-sheet").top, edge, &what);
            is_near(page.air()[0], title, &what);
            let (picture, sheet) = (page.at(picture), page.at("fp-start-sheet"));
            assert!(picture.top >= 44. + air[0] - 0.5, "{what}, {over} over");
            assert!(
                sheet.top - picture.bottom >= air[1] - 0.5,
                "{what}, {over} over"
            );
        }
    }
}

/// In a low window the air goes from above the picture. A page that has room
/// there has the picture where it stood in a high one, seen from the sheet.
#[gpui::test]
fn a_low_window_leaves_the_air_below_the_picture(cx: &mut TestAppContext) {
    for (stage, picture, below) in [
        (Stage::Keys, "fp-big-chest", 44.),
        (Stage::Code, "fp-code-keys", 52.),
    ] {
        let mut page = Shown::new(cx, resting(stage), |page| page);
        for (height, edge) in [(WINDOW.1, 212.), (570., 202.), (530., 198.)] {
            page.cx.simulate_resize(size(px(WINDOW.0), px(height)));
            page.draw();
            let (picture, sheet) = (page.at(picture), page.at("fp-start-sheet"));
            is_near(sheet.top, edge, &format!("{stage:?} at {height}"));
            is_near(sheet.top - picture.bottom, below, "below the picture");
        }
    }
}

/// On the welcome nothing is above Ferris, so he goes up with the sheet and
/// stands on it as before.
#[gpui::test]
fn ferris_goes_up_with_his_sheet(cx: &mut TestAppContext) {
    let mut page = Shown::new(cx, resting(Stage::Welcome), |page| page);
    for (height, usual) in [(WINDOW.1, 212.), (530., 198.)] {
        page.cx.simulate_resize(size(px(WINDOW.0), px(height)));
        for (over, edge, title) in [
            (0., usual, 28.),
            (10., usual - 10., 28.),
            (28., usual - 28., 28.),
            (34., usual - 28., 22.),
        ] {
            page.is_over(over);
            let (ferris, sheet) = (page.at("ferris"), page.at("fp-start-sheet"));
            is_near(sheet.top, edge, "the sheet");
            is_near(ferris.bottom, edge, "Ferris");
            is_near(page.air()[0], title, "the title");
        }
    }
}

/// The emergency sheet stays where it is, and the page goes up over it. Only in
/// a very low window all of the empty box is behind the page.
#[gpui::test]
fn the_page_goes_up_over_the_emergency_sheet(cx: &mut TestAppContext) {
    let mut page = Shown::new(cx, resting(Stage::Slip), |page| page);
    for (height, usual, gives) in [(WINDOW.1, 212., 22.), (530., 198., 22.), (495., 198., 52.)] {
        page.cx.simulate_resize(size(px(WINDOW.0), px(height)));
        for (over, edge, title) in [
            (0., usual, 28.),
            (gives, usual - gives, 28.),
            (gives + 8., usual - gives, 20.),
        ] {
            page.is_over(over);
            is_near(page.at("fp-start-sheet").top, edge, "the page");
            is_near(page.at("fp-slip").top, usual - 160., "the emergency sheet");
            is_near(page.air()[0], title, "the title");
        }
    }
}

/// In a very low window a page can keep the air over its title. In others it
/// gives that away like all of them.
#[gpui::test]
fn a_title_that_stays(cx: &mut TestAppContext) {
    let mut page = Shown::new(cx, resting(Stage::Low), StartPage::keeps_its_title);
    for (height, least) in [(WINDOW.1, 14.), (530., 14.), (459., 28.)] {
        page.cx.simulate_resize(size(px(WINDOW.0), px(height)));
        for (over, title) in [(0., 28.), (200., least)] {
            page.is_over(over);
            is_near(page.air()[0], title, &format!("{over} over at {height}"));
        }
    }
}

/// A sheet that is as high as what is on it goes as far up.
#[gpui::test]
fn a_sheet_without_a_foot_takes_the_same_room(cx: &mut TestAppContext) {
    let higher = Rc::new(Cell::new(0.));
    let high = higher.clone();
    let cx = probe::window(cx, move |window, _| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let page = StartPage::new("Title")
            .child(div().flex_none().h(px(high.get())))
            .ends_with_its_words();
        let way = Route::new("The way", "This Mac", Leg::Open).place("There", false);
        StartFrame::new(Stage::Rest, page)
            .scene(way)
            .into_any_element()
    });
    cx.simulate_resize(size(px(WINDOW.0), px(WINDOW.1)));
    let mut edge = |high: f32| {
        higher.set(high);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let [sheet, title] = ["fp-start-sheet", "fp-start-title"]
            .map(|part| f32::from(cx.debug_bounds(part).expect(part).top()));
        (sheet, title - sheet)
    };
    let (low, _) = edge(100.);
    // As high as the ground is on a page with a foot, and then on to its least.
    is_near(edge(100. + low - 156.).0, 156., "it has room");
    is_near(
        edge(100. + low - 140.).0,
        140.,
        "it takes some of the ground",
    );
    let (top, title) = edge(100. + low - 132. + 9.);
    is_near(top, 132., "all there is");
    is_near(title, 28. - 9., "and then the air");
    is_near(edge(900.).0, 132., "no more than that");
}

/// Nothing is put right in the next frame: not when something comes on the page
/// or goes, not in another window, and not with larger text.
#[gpui::test]
fn a_page_is_right_in_its_first_frame(cx: &mut TestAppContext) {
    const PARTS: [&str; 7] = [
        "fp-start-sheet",
        "fp-start-title",
        "fp-start-middle",
        "fp-start-end",
        "fp-start-foot",
        "first",
        "last",
    ];
    for stage in [Stage::Low, Stage::Way, Stage::Keys, Stage::Code] {
        let mut page = Shown::new(cx, resting(stage), |page| page);
        page.draw();
        for (step, (higher, window)) in [
            (200., WINDOW.1),
            (330., WINDOW.1),
            (150., WINDOW.1),
            (150., 458.),
            (260., 458.),
            (10., 530.),
        ]
        .into_iter()
        .enumerate()
        {
            page.higher.set(higher);
            page.cx.simulate_resize(size(px(WINDOW.0), px(window)));
            page.draw();
            let first = PARTS.map(|part| page.at(part));
            page.draw();
            assert_eq!(first, PARTS.map(|part| page.at(part)), "{stage:?} {step}");
        }
    }
}

/// A sheet slides from where the last one was, also from one that has taken
/// some of the ground, and ends where it stays.
#[gpui::test]
fn a_sheet_slides_to_where_it_stays(cx: &mut TestAppContext) {
    let stage = resting(Stage::Low);
    let mut page = Shown::new(cx, stage.clone(), |page| page);
    page.cx.update(|window, _| window.activate_window());
    page.cx
        .simulate_click(point(px(5.), px(5.)), Modifiers::default());
    page.higher.set(300.);
    page.draw();
    let frame = Duration::from_millis(10);
    for (next, ends) in [
        (Stage::Code, 118.),
        (Stage::Low, 44.),
        (Stage::Keys, 134.),
        (Stage::Way, 132.),
        (Stage::Low, 44.),
    ] {
        let from = page.at("fp-start-sheet").top;
        stage.set(next);
        page.draw();
        is_near(page.at("fp-start-sheet").top, from, "it begins there");
        let mut last = from;
        for _ in 0..60 {
            page.cx.executor().advance_clock(frame);
            page.draw();
            let now = page.at("fp-start-sheet").top;
            assert!((now - last).abs() < 22., "{next:?}: {last} and then {now}");
            assert!((now - last) * (ends - from) >= -0.01, "{next:?} turns");
            last = now;
        }
        is_near(last, ends, &format!("{next:?}"));
    }
}
