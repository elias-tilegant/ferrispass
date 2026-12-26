//! The page that asks which of two states stays, drawn without the window
//! around it: each question the comparison can come up with, what a press on
//! it says, and what of it is read out.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{AnyElement, ScrollHandle, VisualTestContext};
use zeroize::Zeroizing;

use super::super::differences::{Asking, CodeLine, Press, Reading, Stops, id_of, own_picture};
use super::*;
use crate::app::read::VaultSession;
use crate::app::settings::TextSize;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, What};
use crate::ui::ds;
use crate::ui::ds::components::main_window::{Edge, EntryShape, EntryTile, heard};
use crate::ui::ds::components::probe;
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::main::EntryKey;
use crate::ui::vm::main::differences::{DifferencePage, Next, page};
use crate::ui::vm::main::tests::differences as asked;

/// What somebody pressed, in order.
type Presses = Rc<RefCell<Vec<Press>>>;

/// How the page is shown in a test.
#[derive(Clone, Copy)]
struct Look {
    width: f32,
    height: f32,
    /// Both sides show their secrets, which are not the same from the sixth
    /// character on.
    shows: bool,
}

const LOOK: Look = Look {
    width: 628.,
    height: 1_400.,
    shows: false,
};

fn text_size() -> Pixels {
    px(ds::text_size_points(TextSize::Standard))
}

struct Drawn<'a> {
    cx: &'a mut VisualTestContext,
    presses: Presses,
    scroll: ScrollHandle,
    /// The height the page has from the next frame on.
    height: Rc<Cell<f32>>,
    /// Whether the answers waited, in each frame so far.
    waited: Rc<RefCell<Vec<bool>>>,
    stops: Stops,
}

fn drawn(cx: &mut TestAppContext, page: DifferencePage, look: Look) -> Drawn<'_> {
    let presses = Presses::default();
    let scroll = ScrollHandle::new();
    let height = Rc::new(Cell::new(look.height));
    let waited = Rc::new(RefCell::new(Vec::new()));
    let reading = Reading::default();
    let stops = cx.update(|cx| Stops {
        more: cx.focus_handle(),
        first_answer: cx.focus_handle(),
    });
    let cx = probe::window(cx, {
        let stops = stops.clone();
        let (presses, scroll) = (presses.clone(), scroll.clone());
        let (height, waited) = (height.clone(), waited.clone());
        move |window, _| {
            window.set_rem_size(text_size());
            let look = Look {
                height: height.get(),
                ..look
            };
            let presses = presses.clone();
            let asks = asking(&page, look, &scroll, (&reading, &stops), presses, &waited);
            div()
                .w(px(look.width))
                .h(px(look.height))
                .child(asks)
                .into_any_element()
        }
    });
    Drawn {
        cx,
        presses,
        scroll,
        height,
        waited,
        stops,
    }
}

fn asking(
    page: &DifferencePage,
    look: Look,
    scroll: &ScrollHandle,
    (reading, stops): (&Reading, &Stops),
    presses: Presses,
    waited: &RefCell<Vec<bool>>,
) -> AnyElement {
    let shape = EntryShape::for_width(px(look.width), text_size());
    let shape = shape.in_height(px(look.height), text_size());
    let shown = |_: &What, side: Side| {
        let secret = match side {
            Side::Local => "Rabe-7",
            Side::Remote => "Rabe-Moor",
        };
        look.shows.then(|| Zeroizing::new(secret.to_string()))
    };
    let code = |line: CodeLine| {
        let [left, period] = [12, 30].map(Duration::from_secs);
        line.draw(left, period).into_any_element()
    };
    let asking = Asking {
        page,
        shape,
        scroll,
        assistive: false,
        reading,
        edge: &Edge::default(),
        stops,
        entry_tile: &|| EntryTile::new(FpIcon::TypeWeb),
        shown: &shown,
        says_copy: &|line, _, _| line,
        code: &code,
        on_press: Rc::new(move |press, _, _, _| presses.borrow_mut().push(press)),
        on_read: Rc::new(|_, _| {}),
    };
    waited.borrow_mut().push(reading.holds_back(page));
    asking.draw()
}

impl Drawn<'_> {
    /// Whether a part of the page is below what is on the screen.
    fn hides_something(&mut self) -> bool {
        self.cx.debug_bounds("fp-more-below").is_some()
    }

    fn draws_again(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn heard(&mut self) -> Vec<heard::Heard> {
        heard::again(self.cx)
    }

    /// Goes through the page with Tab and presses each control once.
    fn press_all(&mut self) -> Vec<Press> {
        self.cx.update(|window, cx| {
            window.blur(cx);
            window.focus_next(cx);
        });
        let mut stops = Vec::new();
        loop {
            let at = self.cx.update(|window, cx| window.focused(cx));
            let at = at.expect("a control has the keyboard");
            if stops.contains(&at) || stops.len() > 60 {
                break;
            }
            stops.push(at);
            heard::press(self.cx, "space");
            self.cx.update(|window, cx| window.focus_next(cx));
        }
        self.presses.take()
    }

    /// Presses both answers, and what says that something is hidden if it is
    /// there. All of them are at the lower edge, so nothing scrolls for it.
    fn press_what_is_held(&mut self) -> Vec<Press> {
        let first = self.stops.first_answer.clone();
        self.cx.update(|window, cx| window.focus(&first, cx));
        heard::press(self.cx, "space");
        self.cx.update(|window, cx| window.focus_next(cx));
        heard::press(self.cx, "space");
        if self.hides_something() {
            let more = self.stops.more.clone();
            self.cx.update(|window, cx| window.focus(&more, cx));
            heard::press(self.cx, "space");
        }
        self.presses.take()
    }
}

/// Questions of every kind.
fn questions() -> Vec<Question> {
    vec![
        asked::two_passwords(),
        asked::all_different(),
        asked::deleted(true),
        asked::deleted(false),
        asked::two_folders(),
        another_name(),
        asked::settings(true),
    ]
}

fn another_name() -> Question {
    asked::a_folder(|folder, side| {
        folder.name = asked::one_of(side, "Haushalt", "Haus und Garten").into();
    })
}

/// The kind of a press, its side, and whether it is about the password.
fn said(press: &Press) -> (&'static str, Option<Side>, bool) {
    match press {
        Press::Show(what, side) => ("show", Some(*side), *what == What::Password),
        Press::Copy(what, side) => ("copy", Some(*side), *what == What::Password),
        Press::Answer(side) => ("answer", Some(*side), false),
        Press::OpenWebsite => ("website", None, false),
        Press::ReadOn => ("on", None, false),
        Press::GoOn => ("next", None, false),
        Press::Later => ("later", None, false),
    }
}

/// Tab goes through the page as it is read, and each control says which side
/// it stands for.
#[gpui::test]
fn a_press_names_its_side(cx: &mut TestAppContext) {
    use Side::{Local, Remote};
    let asks = page(&asked::two_passwords(), &asked::around());
    let mut page = drawn(cx, asks, LOOK);
    let presses = page.press_all();
    let presses: Vec<_> = presses.iter().map(said).collect();
    assert_eq!(
        presses,
        [
            ("later", None, false),
            ("show", Some(Local), true),
            ("copy", Some(Local), true),
            ("show", Some(Remote), true),
            ("copy", Some(Remote), true),
            ("website", None, false),
            ("answer", Some(Local), false),
            ("answer", Some(Remote), false),
            // What holds with either answer: the user and the website.
            ("copy", Some(Local), false),
            ("copy", Some(Local), false),
        ]
    );
}

/// Every question is asked with its reason and both answers, wide and narrow,
/// and no secret is in what is read out.
#[gpui::test]
fn every_question_is_drawn_whole(cx: &mut TestAppContext) {
    for (number, question) in questions().into_iter().enumerate() {
        for width in [628., 360.] {
            let asks = page(&question, &asked::around());
            let mut drawn = drawn(cx, asks.clone(), Look { width, ..LOOK });
            let heard = drawn.heard();
            let names = heard::names(&heard);
            let has = |words: &str| {
                let mut all = heard.iter().flat_map(heard::Heard::texts);
                all.any(|text| text.contains(words))
            };
            for words in [&asks.what, &asks.question].into_iter().chain(&asks.why) {
                assert!(has(words), "question {number}, {width} wide");
            }
            for answer in &asks.answers {
                let buttons = names.iter().filter(|name| **name == &*answer.says);
                assert_eq!(buttons.count(), 1, "question {number}, {width} wide");
            }
            for one in &asks.once {
                assert!(has(&one.name), "question {number}, {width} wide");
            }
            assert!(!has(asked::SECRET), "question {number}: a secret");
            // Fourteen fields are more than the window has room for.
            let hides = drawn.hides_something();
            assert_eq!(hides, asks.fields.len() > 5, "question {number}");
        }
    }
}

/// Where the two begin to differ is said of both while both show, and of none
/// before that. What shows can be covered again, with a button that says so.
#[gpui::test]
fn two_shown_secrets_say_where_they_part(cx: &mut TestAppContext) {
    for (number, question) in [asked::two_passwords(), asked::deleted(true)]
        .into_iter()
        .enumerate()
    {
        let asks = page(&question, &asked::around());
        let of_sides = asks.fields.iter().flat_map(|field| &field.sides);
        let toggles: Vec<[SharedString; 2]> = of_sides
            .map(|side| [side.show.clone(), side.hide.clone()])
            .chain((number == 1).then(|| {
                let field = tr!("editor.label.password");
                [
                    tr!("main.field.show", field = field),
                    tr!("main.field.hide", field = field),
                ]
            }))
            .collect();
        for shows in [false, true] {
            let mut page = drawn(cx, asks.clone(), Look { shows, ..LOOK });
            let heard = page.heard();
            let says = tr!("differences.differs_from", at = 6);
            let parts = heard.iter().filter(|node| node.description == says);
            let expected = if shows { asks.fields.len() * 2 } else { 0 };
            assert_eq!(parts.count(), expected, "question {number}");
            assert!(heard.iter().all(|node| !node.name.contains("Rabe")));
            let names = heard::names(&heard);
            for [show, hide] in &toggles {
                assert_eq!(names.contains(&&**show), !shows, "question {number}");
                assert_eq!(names.contains(&&**hide), shows, "question {number}");
            }
        }
    }
}

/// The one field of a page is large. Several are lower, below their names.
#[gpui::test]
fn one_field_is_larger_than_several(cx: &mut TestAppContext) {
    // Below the large one is its hairline.
    for (two, high) in [(false, 55.), (true, 34.)] {
        let asks = page(&asked::settings(two), &asked::around());
        let page = drawn(cx, asks, LOOK);
        let line = page.cx.debug_bounds("fp-field-line").expect("a side");
        assert_eq!(line.size.height, px(high), "two settings: {two}");
        let name = page.cx.debug_bounds("fp-field-name");
        assert_eq!(name.is_some(), two, "two settings: {two}");
    }
}

/// What helps to try a password stands right under the two, also when more
/// fields differ.
#[gpui::test]
fn who_is_unsure_reads_it_under_the_passwords(cx: &mut TestAppContext) {
    let asks = page(&asked::two_secrets(), &asked::around());
    let mut page = drawn(cx, asks, LOOK);
    let presses = page.press_all();
    let of_password = |press: &Press| said(press).2;
    let last = presses.iter().rposition(of_password).expect("the password");
    assert!(presses[last + 1] == Press::OpenWebsite);
    assert!(matches!(
        &presses[last + 2],
        Press::Show(What::Own(_), Side::Local)
    ));
}

/// The reason keeps its distance from the line over the first value.
#[gpui::test]
fn the_reason_stands_apart_from_the_values(cx: &mut TestAppContext) {
    for (width, apart) in [(628., 12.), (330., 8.)] {
        for question in [asked::two_passwords(), asked::deleted(true)] {
            let asks = page(&question, &asked::around());
            let page = drawn(cx, asks, Look { width, ..LOOK });
            let why = page.cx.debug_bounds("fp-asked-why").expect("the reason");
            let room = page.cx.debug_bounds("main-difference-reason");
            let below = room.expect("its room").bottom() - why.bottom();
            assert!((below - px(apart)).abs() < px(0.5), "{width} wide");
        }
    }
}

/// A line is known by what it stands for and its side: a field with the name
/// of another part of an entry is not taken for that one.
#[test]
fn every_side_has_an_id_of_its_own() {
    let named = |name: &str| What::Own(name.into());
    let whats = [What::Password, What::User, named("Password"), named("PIN")];
    let mut ids = Vec::new();
    for what in &whats {
        for side in [Side::Local, Side::Remote] {
            ids.push(id_of("side", what, side));
            assert_eq!(ids.last(), Some(&id_of("side", what, side)));
        }
    }
    let all = ids.len();
    ids.dedup();
    assert!((1..all).all(|at| !ids[..at].contains(&ids[at])));
    assert_eq!(ids.len(), all);
}

/// An answer that can lose something waits exactly as long as a part of the
/// page was never on the screen, at any height of the window. A page that fits
/// does not wait in any frame, and a press on an answer that waits leads to
/// the rest.
#[gpui::test]
fn only_a_page_that_goes_on_waits(cx: &mut TestAppContext) {
    let around = asked::around();
    let mut seen = [0, 0];
    for (number, question) in [
        another_name(),
        asked::settings(false),
        asked::settings(true),
        asked::all_different_without_versions(),
    ]
    .iter()
    .enumerate()
    {
        let asks = page(question, &around);
        let look_first = asks.look_first.clone().expect("something can be lost");
        for (width, height) in (300..=700)
            .step_by(40)
            .flat_map(|height| [(628., height as f32), (360., height as f32)])
        {
            let at = format!("question {number}, {width} x {height}");
            let look = Look {
                width,
                height,
                ..LOOK
            };
            let mut page = drawn(cx, asks.clone(), look);
            let hides = page.hides_something();
            seen[usize::from(hides)] += 1;
            let waited = page.waited.borrow().clone();
            assert!(!waited[0], "{at}: the first frame knows nothing yet");
            if hides {
                assert_eq!(waited.last(), Some(&true), "{at}");
            } else {
                assert!(!waited.contains(&true), "{at}");
            }
            let heard = page.heard();
            let says = heard.iter().any(|node| node.value.contains(&*look_first));
            assert_eq!(says, hides, "{at}");
            let presses = page.press_what_is_held();
            let kinds: Vec<_> = presses.iter().map(|press| said(press).0).collect();
            let expected = if hides {
                &["on"; 3][..]
            } else {
                &["answer"; 2]
            };
            assert_eq!(kinds, expected, "{at}");
        }
    }
    assert!(seen[0] > 10 && seen[1] > 10, "both were drawn: {seen:?}");
}

/// That there are more fields than the page shows has to be seen as well.
#[gpui::test]
fn what_is_left_out_has_to_be_seen(cx: &mut TestAppContext) {
    let whole = page(&asked::all_different_without_versions(), &asked::around());
    let mut seen = Vec::new();
    for left_out in [0, 3] {
        let mut asks = whole.clone();
        asks.left_out = left_out;
        let low = Look {
            height: 400.,
            ..LOOK
        };
        let mut page = drawn(cx, asks, low);
        let names = page.heard().into_iter().map(|node| node.name);
        let more = names.filter(|name| name.ends_with(" more details"));
        let more: Vec<usize> = more
            .filter_map(|name| name.split(' ').next()?.parse().ok())
            .collect();
        assert_eq!(more.len(), 1);
        seen.extend(more);
    }
    assert_eq!(seen[1], seen[0] + 1);
}

/// Where nothing can be lost, nobody has to look at all of it first.
#[gpui::test]
fn a_page_that_loses_nothing_does_not_wait(cx: &mut TestAppContext) {
    let asks = page(&asked::all_different(), &asked::around());
    assert_eq!(asks.look_first, None);
    let low = Look {
        height: 400.,
        ..LOOK
    };
    let mut page = drawn(cx, asks, low);
    assert!(page.hides_something());
    assert!(!page.waited.borrow().contains(&true));
    let presses = page.press_what_is_held();
    let kinds: Vec<_> = presses.iter().map(|press| said(press).0).collect();
    assert_eq!(kinds, ["answer", "answer", "on"]);
}

/// Somebody who has scrolled to the end, or has made the window larger, has
/// seen all of it. That stays so when the window gets smaller again.
#[gpui::test]
fn what_was_seen_once_does_not_wait_again(cx: &mut TestAppContext) {
    let asks = page(&asked::settings(true), &asked::around());
    let small = Look {
        width: 360.,
        height: 400.,
        ..LOOK
    };
    for grows in [true, false] {
        let mut page = drawn(cx, asks.clone(), small);
        assert!(page.hides_something());
        assert_eq!(page.waited.borrow().last(), Some(&true));
        if grows {
            page.height.set(700.);
        } else {
            let end = page.scroll.max_offset().y;
            page.scroll.set_offset(gpui::point(px(0.), -end));
        }
        page.draws_again();
        assert!(!page.hides_something(), "it grows: {grows}");
        assert_eq!(page.waited.borrow().last(), Some(&false));
        page.height.set(small.height);
        page.scroll.set_offset(gpui::Point::default());
        page.draws_again();
        assert!(page.hides_something(), "it grows: {grows}");
        assert_eq!(page.waited.borrow().last(), Some(&false));
        let presses = page.press_all();
        assert!(presses.contains(&Press::Answer(Side::Remote)));
    }
}

/// What leads on stands below the answers and what becomes of the other side,
/// as wide as the two answers are, once one is given and there is another
/// question. Its name says which one, however short the word on it is.
#[gpui::test]
fn what_leads_on_stands_below_the_answers(cx: &mut TestAppContext) {
    let mut around = asked::around();
    around.next = Some(Next {
        key: EntryKey::of_a_thing(VaultSession::default(), &asked::settings(false).thing),
        label: "Continue with Photo album".into(),
    });
    for (width, height, apart) in [(628., 760., 18.), (360., 760., 12.), (628., 560., 12.)] {
        let look = Look {
            width,
            height,
            ..LOOK
        };
        let at = format!("{width} x {height}");
        around.answer = None;
        let mut open = drawn(cx, page(&asked::two_passwords(), &around), look);
        let heard = open.heard();
        assert!(!heard::names(&heard).contains(&"Continue with Photo album"));
        around.answer = Some(Side::Local);
        let mut page = drawn(cx, page(&asked::two_passwords(), &around), look);
        let answers = page.cx.debug_bounds("fp-answers").expect("the answers");
        let button = page.cx.debug_bounds("fp-main-action").expect("a button");
        assert_eq!(button.top() - answers.bottom(), px(apart), "{at}");
        let first = page.cx.debug_bounds("fp-answer-0").expect("an answer");
        assert_eq!(button.left(), first.left(), "{at}");
        let presses = page.press_all();
        let of = |what: Press| presses.iter().position(|press| *press == what);
        let answer = of(Press::Answer(Side::Remote)).expect("the last answer");
        assert_eq!(of(Press::GoOn), Some(answer + 1), "{at}");
        let heard = page.heard();
        let named = |node: &&heard::Heard| node.name == "Continue with Photo album";
        assert_eq!(heard.iter().filter(named).count(), 1, "{at}");
    }
}

/// While something is below, Tab reaches how much it is right before the
/// answers.
#[gpui::test]
fn how_much_is_hidden_comes_before_the_answers(cx: &mut TestAppContext) {
    let asks = page(&asked::all_different(), &asked::around());
    let look = Look {
        height: 620.,
        ..LOOK
    };
    let mut page = drawn(cx, asks, look);
    let heard = page.heard();
    let names = heard::names(&heard);
    assert!(names.iter().any(|name| name.ends_with(" more details")));
    let (first, more) = (page.stops.first_answer.clone(), page.stops.more.clone());
    let is_before = page.cx.update(|window, cx| {
        window.focus(&first, cx);
        window.focus_prev(cx);
        more.is_focused(window)
    });
    assert!(is_before, "Shift-Tab goes from the first answer to it");
}

/// A one-time code is covered on both sides, with the time it has left, and
/// each has a button that copies it.
#[gpui::test]
fn a_code_stands_as_in_the_entry(cx: &mut TestAppContext) {
    let mut page = drawn(cx, page(&asked::all_different(), &asked::around()), LOOK);
    let heard = page.heard();
    for side in ["This Mac", "iCloud Drive"] {
        let covered = format!("{side}, hidden, ");
        let counts = |name: &&str| name.starts_with(&covered) && name.ends_with(" seconds left");
        assert_eq!(heard::names(&heard).into_iter().filter(counts).count(), 1);
    }
    let copies = |side| Press::Copy(What::OneTimeKey, side);
    let presses = page.press_all();
    for side in [Side::Local, Side::Remote] {
        let of_side = presses.iter().filter(|press| **press == copies(side));
        assert_eq!(of_side.count(), 1);
    }
}

/// Only an entry has the picture it has in the list.
#[gpui::test]
fn a_folder_and_the_vault_have_their_own_picture(_: &mut TestAppContext) {
    let of = |question: Question| own_picture(&question.thing);
    assert_eq!(of(asked::two_passwords()), None);
    assert_eq!(of(another_name()), Some(FpIcon::Folder));
    assert_eq!(of(asked::settings(false)), Some(FpIcon::Sliders));
}

/// Of something deleted the answer that keeps it stands first, and the other
/// one is only a word.
#[gpui::test]
fn deleting_is_the_quieter_answer(cx: &mut TestAppContext) {
    for deleted_there in [true, false] {
        let asks = page(&asked::deleted(deleted_there), &asked::around());
        let keeps = if deleted_there {
            Side::Local
        } else {
            Side::Remote
        };
        let mut page = drawn(cx, asks, LOOK);
        let presses = page.press_all();
        let answers = presses.iter().filter_map(|press| match press {
            Press::Answer(side) => Some(*side),
            _ => None,
        });
        let answers: Vec<_> = answers.collect();
        assert_eq!(answers[0], keeps);
        assert_eq!(answers.len(), 2);
        let edge = page.cx.debug_bounds("fp-answer-edge");
        assert_eq!(edge, page.cx.debug_bounds("fp-answer-0"), "only the first");
    }
    let asks = page(&asked::two_passwords(), &asked::around());
    let page = drawn(cx, asks, LOOK);
    let edge = page.cx.debug_bounds("fp-answer-edge");
    assert_eq!(edge, page.cx.debug_bounds("fp-answer-1"), "both");
}
