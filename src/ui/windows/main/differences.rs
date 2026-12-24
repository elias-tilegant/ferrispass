//! The page that asks which of two states stays: what differs, both sides of
//! it, the two answers, and what helps somebody who is not sure.
//!
//! It only draws. What a press does is up to whoever shows the page, and a
//! secret is handed over for the frame it is drawn in.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, ScrollHandle, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use zeroize::Zeroizing;

use super::entry::body;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::What;
use crate::ui::ds::components::main_window::{
    Answer, Answers, Doubt, Edge, EitherWay, EntryColumn, EntryShape, EntryTitle, EntryTop,
    FieldLine, FieldName, HeldBlock, MoreBelow, NoteText, QuietVerb, WhyAsked, differ_at,
};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::differences::{DifferencePage, DoubtVm, OnceVm, SideVm, TwoSides, Value};
use crate::{tp, tr};

/// What somebody can press on the page.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Press {
    /// Shows or covers the value of one side.
    Show(What, Side),
    Copy(What, Side),
    Answer(Side),
    OpenWebsite,
    /// Leads to the end of the page, where all of it was on the screen.
    ToTheEnd,
    Later,
}

/// How a line stands on the page.
#[derive(Clone, Copy)]
pub(super) enum Stands {
    /// One of the two sides the page is about.
    AsSide,
    /// Closer: under the name of its field, or below the answers.
    Close,
    /// As in an entry.
    AsField,
}

impl Stands {
    pub fn on(self, line: FieldLine) -> FieldLine {
        match self {
            Self::AsSide => line.side(),
            Self::Close => line.close(),
            Self::AsField => line,
        }
    }
}

type OnPress = Rc<dyn Fn(Press, &ClickEvent, &mut Window, &mut App)>;

type OnSeen = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// The page with what is around it in this frame.
pub(super) struct Asking<'a> {
    pub page: &'a DifferencePage,
    pub shape: EntryShape,
    pub scroll: &'a ScrollHandle,
    pub assistive: bool,
    /// A part of the page was not on the screen yet, and an answer can lose
    /// something.
    pub waits: bool,
    /// The secret of a side while it shows.
    pub shown: &'a dyn Fn(&What, Side) -> Option<Zeroizing<String>>,
    /// Adds what a running copy says to the line it was made from.
    pub says_copy: &'a dyn Fn(FieldLine, &What, Side) -> FieldLine,
    /// The line of a one-time code, which counts down by itself.
    pub code: &'a dyn Fn(ElementId, SharedString, Side, Stands) -> AnyElement,
    pub on_press: OnPress,
    /// Runs with every frame, with how many parts are still hidden below.
    pub on_seen: OnSeen,
}

/// An element by what it stands for. An own field can have any name, so the
/// name itself is not in it.
pub(super) fn id_of(kind: &'static str, what: &What, side: Side) -> ElementId {
    let mut hasher = DefaultHasher::new();
    (what, side == Side::Local).hash(&mut hasher);
    (kind, hasher.finish()).into()
}

impl Asking<'_> {
    /// The page of an entry with this `title`.
    pub fn draw(&self, title: EntryTitle) -> AnyElement {
        let (page, shape) = (self.page, self.shape);
        let edge = Edge::default();
        let later = QuietVerb::new("difference-later", tr!("save.two_versions.later"))
            .keys("escape")
            .edged()
            .on_click(self.on(Press::Later));
        let top = EntryTop::new(title.small(shape.brief()));
        let why = WhyAsked::new("difference-why", shape, page.what.clone(), page.why.clone());
        let is_one = page.fields.len() == 1 && page.left_out == 0;
        let by = |wide: f32, tight: f32| u(if shape.narrow() { tight } else { wide });
        // Over the name of a field is room already.
        let why = div()
            .debug_selector(|| "main-difference-reason".into())
            .pt(by(dimension::SPACE_8, dimension::SPACE_4))
            .when(is_one || page.fields.is_empty(), |this| {
                this.pb(by(dimension::SPACE_12, dimension::SPACE_8))
            })
            .child(why);
        let mut fields: Vec<AnyElement> = Vec::new();
        for field in &page.fields {
            let rows = self.two_sides(field, is_one);
            let rows = edge.watches(div().children(rows));
            fields.push(rows.into_any_element());
            if field.what == What::Password {
                let doubt = page.doubt.as_ref().map(|doubt| self.doubt(doubt));
                fields.extend(doubt.map(IntoElement::into_any_element));
            }
        }
        let (gone, either_way) = if page.is_either_way {
            (Vec::new(), self.the_same(&page.once))
        } else {
            let lines = page
                .once
                .iter()
                .map(|one| edge.watches(self.once(one, Stands::AsField)));
            (lines.collect(), Vec::new())
        };
        let left_out = (page.left_out > 0).then(|| {
            let words = tp!("save.two_versions.fields_left_out", page.left_out);
            NoteText::notes("difference-left-out", shape, "\u{2026}", &words)
        });
        let seen = Rc::clone(&self.on_seen);
        let asks = HeldBlock::new(&edge, shape)
            .child(self.answers(&edge))
            .on_seen(move |hidden, window, cx| seen(hidden, window, cx));
        let column = EntryColumn::new("main-difference", tr!("differences.name"), shape)
            .verbs([later.into_any_element()])
            .scroll(self.scroll)
            .edge(&edge)
            .child(top)
            .child(
                body(shape)
                    .child(why)
                    .children(fields)
                    .children(gone)
                    .children(left_out)
                    .child(asks)
                    .children(either_way),
            );
        column.into_any_element()
    }

    fn on(&self, press: Press) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on_press = Rc::clone(&self.on_press);
        move |click, window, cx| on_press(press.clone(), click, window, cx)
    }

    /// Both values of a field, one below the other. The only field of a page
    /// is large and has its name in the heading.
    fn two_sides(&self, field: &TwoSides, is_one: bool) -> Vec<AnyElement> {
        let both = field.sides.each_ref();
        let shown = both.map(|side| (self.shown)(&field.what, side.side));
        let differs = match &shown {
            [Some(here), Some(there)] => differ_at(here, there),
            _ => None,
        };
        let name = (!is_one).then(|| {
            let id = id_of("difference-name", &field.what, Side::Local);
            FieldName::new(id, self.shape, field.name.clone()).into_any_element()
        });
        let sides = both.into_iter().zip(shown).map(|(side, shown)| {
            let stands = if is_one {
                Stands::AsSide
            } else {
                Stands::Close
            };
            self.side(&field.what, side, shown, stands, differs)
        });
        name.into_iter().chain(sides).collect()
    }

    fn side(
        &self,
        what: &What,
        side: &SideVm,
        shown: Option<Zeroizing<String>>,
        stands: Stands,
        differs: Option<(usize, usize)>,
    ) -> AnyElement {
        let (at, label) = (side.side, side.label.clone());
        let id = id_of("difference-side", what, at);
        let line = match &side.value {
            Value::Words(words) => FieldLine::text(id, self.shape, label, words.clone()),
            Value::Lines(lines) => {
                return NoteText::notes(id, self.shape, label, lines).into_any_element();
            }
            Value::Code => return (self.code)(id, label, at, stands),
            Value::Secret => {
                let says = differs.map(|(_, sign)| tr!("differences.differs_from", at = sign));
                let toggles = if shown.is_some() {
                    side.hide.clone()
                } else {
                    side.show.clone()
                };
                let line = FieldLine::secret(id, self.shape, label)
                    .assistive(self.assistive)
                    .differs_from(differs.map(|(byte, _)| byte))
                    .description(says)
                    .on_reveal(toggles, self.on(Press::Show(what.clone(), at)))
                    .by_its_button()
                    .on_copy(side.copy.clone(), self.on(Press::Copy(what.clone(), at)));
                let line = match shown {
                    Some(secret) => line.revealed(secret),
                    None => line,
                };
                (self.says_copy)(line, what, at)
            }
        };
        stands.on(line).into_any_element()
    }

    /// What holds whichever side somebody takes.
    fn the_same(&self, once: &[OnceVm]) -> Vec<AnyElement> {
        if once.is_empty() {
            return Vec::new();
        }
        let head = EitherWay::new(
            "difference-either-way",
            self.shape,
            tr!("differences.either_way"),
        );
        let lines = once
            .iter()
            .map(|one| self.once(one, Stands::Close).into_any_element());
        [head.into_any_element()].into_iter().chain(lines).collect()
    }

    /// A field there is one value of. Which side it is from, whoever copies
    /// it knows.
    fn once(&self, one: &OnceVm, stands: Stands) -> gpui::Div {
        let (what, label) = (&one.what, one.name.clone());
        let id = id_of("difference-once", what, Side::Local);
        let copy = tr!("main.field.copy", field = one.name);
        let copies = self.on(Press::Copy(what.clone(), Side::Local));
        let line = match &one.value {
            Value::Lines(lines) => {
                return div().child(NoteText::notes(id, self.shape, label, lines));
            }
            Value::Code => return div().child((self.code)(id, label, Side::Local, stands)),
            Value::Words(words) => {
                let line = FieldLine::text(id, self.shape, label, words.clone());
                match what {
                    What::User | What::Website => line.by_its_button().on_copy(copy, copies),
                    _ => line,
                }
            }
            Value::Secret => {
                let shown = (self.shown)(what, Side::Local);
                let toggles = if shown.is_some() {
                    tr!("main.field.hide", field = one.name)
                } else {
                    tr!("main.field.show", field = one.name)
                };
                let line = FieldLine::secret(id, self.shape, label)
                    .assistive(self.assistive)
                    .on_reveal(toggles, self.on(Press::Show(what.clone(), Side::Local)))
                    .by_its_button()
                    .on_copy(copy, copies);
                match shown {
                    Some(secret) => line.revealed(secret),
                    None => line,
                }
            }
        };
        let line = (self.says_copy)(line, what, Side::Local);
        div().child(stands.on(line))
    }

    fn doubt(&self, doubt: &DoubtVm) -> Doubt {
        let drawn = Doubt::new(
            "difference-doubt",
            self.shape,
            doubt.word.clone(),
            doubt.helps.clone(),
        );
        if !doubt.opens_website {
            return drawn;
        }
        let open = tr!("main.action.open_website");
        drawn.verb(
            QuietVerb::new("difference-website", open)
                .leads_out()
                .on_click(self.on(Press::OpenWebsite)),
        )
    }

    fn answers(&self, edge: &Edge) -> Answers {
        let page = self.page;
        let mut at = 0;
        let two = page.answers.each_ref().map(|answer| {
            let id = match answer.side {
                Side::Local => "difference-here",
                Side::Remote => "difference-there",
            };
            let drawn = Answer::new(id, answer.label.clone(), answer.says.clone())
                .chosen(answer.chosen)
                .on_click(self.on(Press::Answer(answer.side)));
            at += 1;
            // The answer that deletes stands beside the one that keeps
            // everything, and is quieter.
            if at == 2 && !page.is_either_way && !answer.chosen {
                drawn.only_a_word()
            } else {
                drawn
            }
        });
        let more = MoreBelow::new(
            edge,
            |count| {
                let all = tp!("differences.more", count);
                (all, tr!("differences.more_in_short", count = count))
            },
            self.on(Press::ToTheEnd),
        );
        let look_first = page.look_first.clone().filter(|_| self.waits);
        Answers::new("difference-answers", self.shape, page.question.clone(), two)
            .more(more)
            .wait(self.waits)
            .loses(page.look_first.is_some())
            .fate(look_first.into_iter().chain(page.fate.iter().cloned()))
    }
}
