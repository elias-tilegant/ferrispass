//! The page that asks which of two states stays, drawn without the window
//! around it: each question the comparison can come up with, what a press on
//! it says, and what of it is read out.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{AnyElement, ScrollHandle, VisualTestContext};
use zeroize::Zeroizing;

use super::super::differences::{Asking, Press, Stands, id_of};
use super::*;
use crate::app::settings::TextSize;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, What};
use crate::tp;
use crate::ui::ds;
use crate::ui::ds::components::main_window::{EntryShape, EntryTile, EntryTitle, FieldLine, heard};
use crate::ui::ds::components::probe;
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::main::differences::{DifferencePage, page};
use crate::ui::vm::main::tests::differences as asked;

/// What somebody pressed, in order.
type Presses = Rc<RefCell<Vec<Press>>>;

/// How the page is shown in a test.
#[derive(Clone, Copy)]
struct Look {
    width: f32,
    height: f32,
    waits: bool,
    /// Both sides show their secrets, which are not the same from the sixth
    /// character on.
    shows: bool,
}

const LOOK: Look = Look {
    width: 628.,
    height: 1_400.,
    waits: false,
    shows: false,
};

fn text_size() -> Pixels {
    px(ds::text_size_points(TextSize::Standard))
}

struct Drawn<'a> {
    cx: &'a mut VisualTestContext,
    presses: Presses,
    hidden: Rc<Cell<Option<usize>>>,
}

fn drawn(cx: &mut TestAppContext, page: DifferencePage, look: Look) -> Drawn<'_> {
    let presses = Presses::default();
    let hidden = Rc::new(Cell::new(None));
    let scroll = ScrollHandle::new();
    let cx = probe::window(cx, {
        let (presses, hidden) = (presses.clone(), hidden.clone());
        move |window, _| {
            window.set_rem_size(text_size());
            let (presses, hidden) = (presses.clone(), hidden.clone());
            div()
                .w(px(look.width))
                .h(px(look.height))
                .child(asking(&page, look, &scroll, presses, hidden))
                .into_any_element()
        }
    });
    Drawn {
        cx,
        presses,
        hidden,
    }
}

fn asking(
    page: &DifferencePage,
    look: Look,
    scroll: &ScrollHandle,
    presses: Presses,
    hidden: Rc<Cell<Option<usize>>>,
) -> AnyElement {
    let shape = EntryShape::for_width(px(look.width), text_size());
    let shape = shape.in_height(px(look.height), text_size());
    let tile = EntryTile::new(FpIcon::TypeWeb);
    let shown = |_: &What, side: Side| {
        let secret = match side {
            Side::Local => "Rabe-7",
            Side::Remote => "Rabe-Moor",
        };
        look.shows.then(|| Zeroizing::new(secret.to_string()))
    };
    let code = move |id, label, _: Side, stands: Stands| {
        let line = FieldLine::text(id, shape, label, "123 456");
        stands.on(line).into_any_element()
    };
    Asking {
        page,
        shape,
        scroll,
        assistive: false,
        waits: look.waits,
        shown: &shown,
        says_copy: &|line, _, _| line,
        code: &code,
        on_press: Rc::new(move |press, _, _, _| presses.borrow_mut().push(press)),
        on_seen: Rc::new(move |count, _, _| hidden.set(Some(count))),
    }
    .draw(EntryTitle::new("title", shape, tile, page.name.clone()))
}

impl Drawn<'_> {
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
}

/// Questions of every kind.
fn questions() -> Vec<Question> {
    vec![
        asked::two_passwords(),
        asked::all_different(),
        asked::deleted(true),
        asked::deleted(false),
        asked::two_folders(),
        asked::a_folder(|folder, side| folder.name = format!("Haus {side}")),
        asked::settings(true),
    ]
}

/// The kind of a press, its side, and whether it is about the password.
fn said(press: &Press) -> (&'static str, Option<Side>, bool) {
    match press {
        Press::Show(what, side) => ("show", Some(*side), *what == What::Password),
        Press::Copy(what, side) => ("copy", Some(*side), *what == What::Password),
        Press::Answer(side) => ("answer", Some(*side), false),
        Press::OpenWebsite => ("website", None, false),
        Press::ToTheEnd => ("end", None, false),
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
            let hidden = drawn.hidden.get().expect("a frame has said it");
            assert_eq!(hidden > 0, asks.fields.len() > 5, "question {number}");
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
                let field = tr!("main.field.password");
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

/// What is hidden below is counted and led to, and an answer that can lose
/// something says first that all of it wants to be seen.
#[gpui::test]
fn what_is_hidden_is_said_before_an_answer(cx: &mut TestAppContext) {
    let asks = page(&asked::all_different_without_versions(), &asked::around());
    let look_first = asks.look_first.clone().expect("something can be lost");
    for waits in [true, false] {
        let look = Look {
            height: 620.,
            waits,
            ..LOOK
        };
        let mut page = drawn(cx, asks.clone(), look);
        let heard = page.heard();
        let hidden = page.hidden.get().expect("a frame has said it");
        assert!(hidden > 0);
        let more = tp!("differences.more", hidden);
        assert!(heard::names(&heard).contains(&&*more));
        let fate = heard
            .iter()
            .find(|node| node.value.contains(&*asks.fate[0]));
        let fate = &fate.expect("what becomes of the other side").value;
        assert_eq!(fate.contains(&*look_first), waits);
        assert!(fate.starts_with(&*tr!("a11y.attention")));
        if waits {
            assert!(fate.find(&*look_first) < fate.find(&*asks.fate[0]));
        }
        let presses = page.press_all();
        assert!(presses.contains(&Press::ToTheEnd));
    }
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
