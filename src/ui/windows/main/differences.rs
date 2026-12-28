//! The page that asks which of two states stays: what differs, both sides of
//! it, the two answers, and what helps somebody who is not sure.
//!
//! It only draws. What a press does is up to whoever shows the page, and a
//! secret is handed over for the frame it is drawn in.

use std::cell::Cell;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyboardClickEvent, ParentElement as _, ScrollHandle, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use zeroize::Zeroizing;

use super::entry::body;
use crate::app::actions::CopyPassword;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Thing, What};
use crate::platform::key_repeat;
use crate::ui::ds::components::main_window::{
    Answer, Answers, Doubt, Edge, EitherWay, EntryColumn, EntryShape, EntryTile, EntryTitle,
    EntryTop, FieldLine, FieldName, HeldBlock, MainAction, MoreBelow, NoteText,
    Notice as NoticeLine, NoticeTone, QuietVerb, WhyAsked, differ_at,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::differences::{
    DifferencePage, DoubtVm, OnceVm, Outcome, SideVm, TwoSides, Value,
};
use crate::{tp, tr};

/// What somebody can press on the page.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Press {
    /// Shows or covers the value of one side.
    Show(What, Side),
    Copy(What, Side),
    Answer(Side),
    OpenWebsite,
    /// Leads on down the page, until all of it was on the screen.
    ReadOn,
    /// Leads to the next question, once this one has an answer. When the
    /// answers could not be saved, it tries again.
    GoOn,
    Later,
}

/// How a line stands on the page.
#[derive(Clone, Copy)]
enum Stands {
    /// One of the two sides the page is about.
    AsSide,
    /// Closer: under the name of its field, or below the answers.
    Close,
    /// As in an entry.
    AsField,
}

impl Stands {
    fn on(self, line: FieldLine) -> FieldLine {
        match self {
            Self::AsSide => line.side(),
            Self::Close => line.close(),
            Self::AsField => line,
        }
    }
}

type OnPress = Rc<dyn Fn(Press, &ClickEvent, &mut Window, &mut App)>;

/// Runs once nothing is hidden any more.
type OnRead = Rc<dyn Fn(&mut Window, &mut App)>;

/// Whether all of a page was on the screen, as its frames have said. Whoever
/// shows the page keeps one for each question, and takes a new one when
/// something in the question changes.
#[derive(Clone, Default)]
pub(super) struct Reading(Rc<Cell<Read>>);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Read {
    /// No frame has said anything yet. A page that fits never waits, so
    /// neither does this one.
    #[default]
    NotDrawn,
    /// The last frame had something hidden below that nobody has seen.
    GoesOn,
    All,
}

impl Reading {
    /// After a frame with so many parts `hidden` below. Says whether the page
    /// has to be drawn once more. What was on the screen once stays seen.
    fn saw(&self, hidden: usize) -> bool {
        let read = match (self.0.get(), hidden) {
            (Read::All, _) | (_, 0) => Read::All,
            _ => Read::GoesOn,
        };
        let waited = self.goes_on();
        self.0.set(read);
        waited != self.goes_on()
    }

    fn goes_on(&self) -> bool {
        self.0.get() == Read::GoesOn
    }

    /// Whether the answers to `page` do not count yet: one of them can lose
    /// something, and a part of the page was not on the screen.
    pub fn holds_back(&self, page: &DifferencePage) -> bool {
        page.look_first.is_some() && self.goes_on()
    }
}

/// The line of a one-time code. Whoever counts it down draws it with the time
/// that is left, and adds what a running copy says.
#[derive(Clone)]
pub(super) struct CodeLine {
    id: ElementId,
    shape: EntryShape,
    label: SharedString,
    copy: SharedString,
    pub what: What,
    pub side: Side,
    stands: Stands,
    assistive: bool,
    on_press: OnPress,
}

impl CodeLine {
    /// Covered, with its ring, as in the entry.
    pub fn draw(&self, left: Duration, period: Duration) -> FieldLine {
        let (id, label) = (self.id.clone(), self.label.clone());
        let line = FieldLine::code(id, self.shape, label, left, period)
            .assistive(self.assistive)
            .by_its_button()
            .on_copy(self.copy.clone(), {
                let (press, line) = (Press::Copy(self.what.clone(), self.side), self.clone());
                move |click, window, cx| (line.on_press)(press.clone(), click, window, cx)
            });
        self.stands.on(line)
    }
}

/// The page with what is around it in this frame.
pub(super) struct Asking<'a> {
    pub page: &'a DifferencePage,
    pub shape: EntryShape,
    pub scroll: &'a ScrollHandle,
    pub assistive: bool,
    pub reading: &'a Reading,
    /// What the page and its answers know of each other in this frame.
    pub edge: &'a Edge,
    pub stops: &'a Stops,
    /// The picture of the entry in the list. A folder and the vault have
    /// their own.
    pub entry_tile: &'a dyn Fn() -> EntryTile,
    /// The secret of a side while it shows.
    pub shown: &'a dyn Fn(&What, Side) -> Option<Zeroizing<String>>,
    /// Adds what a running copy says to the line it was made from.
    pub says_copy: &'a dyn Fn(FieldLine, &What, Side) -> FieldLine,
    /// Draws the line of a one-time code, which counts down by itself.
    pub code: &'a dyn Fn(CodeLine) -> AnyElement,
    pub on_press: OnPress,
    /// Runs when nothing is hidden any more and the keyboard was on the verb
    /// that led on.
    pub on_read: OnRead,
}

/// The stops for Tab that the keyboard is moved between.
#[derive(Clone)]
pub(super) struct Stops {
    /// The verb that says how much is hidden and leads on.
    pub more: FocusHandle,
    pub first_answer: FocusHandle,
}

impl Stops {
    pub fn new(cx: &App) -> Self {
        Self {
            more: cx.focus_handle(),
            first_answer: cx.focus_handle(),
        }
    }
}

/// An element by what it stands for. An own field can have any name, so the
/// name itself is not in it.
pub(super) fn id_of(kind: &'static str, what: &What, side: Side) -> ElementId {
    let mut hasher = DefaultHasher::new();
    (what, side == Side::Local).hash(&mut hasher);
    (kind, hasher.finish()).into()
}

/// The picture of a folder and of a setting of the vault.
pub(super) fn own_picture(thing: &Thing) -> Option<FpIcon> {
    match thing {
        Thing::Entry(_) => None,
        Thing::Folder(_) => Some(FpIcon::Folder),
        Thing::Setting(_) => Some(FpIcon::Sliders),
    }
}

impl Asking<'_> {
    fn title(&self) -> EntryTitle {
        let page = self.page;
        let own = own_picture(&page.thing);
        let tile = own.map_or_else(self.entry_tile, EntryTile::new);
        let title = EntryTitle::new("difference-title", self.shape, tile, page.name.clone());
        match &page.place {
            Some(place) => title.place(place.clone()),
            None => title,
        }
    }

    pub fn draw(&self) -> AnyElement {
        let (page, shape) = (self.page, self.shape);
        let edge = self.edge;
        let later = QuietVerb::new("difference-later", tr!("save.two_versions.later"))
            .keys("escape")
            .edged()
            .on_click(self.on(Press::Later));
        let top = EntryTop::new(self.title().small(shape.brief()));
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
            let note = NoteText::notes("difference-left-out", shape, "\u{2026}", &words);
            edge.watches(div().child(note))
        });
        let more = MoreBelow::new(
            |count| {
                let all = tp!("differences.more", count);
                (all, tr!("differences.more_in_short", count = count))
            },
            self.on(Press::ReadOn),
        );
        let read = Rc::clone(&self.on_read);
        let more = more.when_gone(self.stops.more.clone(), move |window, cx| read(window, cx));
        let reading = self.reading.clone();
        let asks = HeldBlock::new(edge, shape)
            .child(self.answers())
            .more(more)
            .on_seen(move |hidden, window, cx| {
                if reading.saw(hidden) {
                    window.defer(cx, |window, _| window.refresh());
                }
            });
        let asks = asks
            .when_some(self.not_saved(), |asks, line| asks.child(line))
            .when_some(self.goes_on(), |asks, next| asks.child(next));
        // Nothing waits any more while it saves.
        let later = (page.outcome != Some(Outcome::Saving)).then(|| later.into_any_element());
        let column = EntryColumn::new("main-difference", tr!("differences.name"), shape)
            .verbs(later)
            .scroll(self.scroll)
            .edge(edge)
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
                let notes = NoteText::notes(id, self.shape, label, lines);
                return match stands {
                    Stands::Close => notes.close().into_any_element(),
                    Stands::AsSide | Stands::AsField => notes.into_any_element(),
                };
            }
            Value::Code => {
                let copy = side.copy.clone();
                return (self.code)(self.code_line(id, label, copy, (what, at), stands));
            }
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
        let line = stands.on(line);
        if *what != What::Password {
            return line.into_any_element();
        }
        // The key means the password whose buttons have the keyboard.
        let on_press = Rc::clone(&self.on_press);
        div()
            .w_full()
            .on_action(move |_: &CopyPassword, window, cx| {
                if !key_repeat::is_a_repeat() {
                    let click = ClickEvent::Keyboard(KeyboardClickEvent::default());
                    on_press(Press::Copy(What::Password, at), &click, window, cx);
                }
            })
            .child(line)
            .into_any_element()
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
            Value::Code => {
                let line = self.code_line(id, label, copy, (what, Side::Local), stands);
                return div().child((self.code)(line));
            }
            Value::Words(words) => {
                let line = FieldLine::text(id, self.shape, label, words.clone());
                if self.page.copies(what, Side::Local) {
                    line.by_its_button().on_copy(copy, copies)
                } else {
                    line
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

    fn code_line(
        &self,
        id: ElementId,
        label: SharedString,
        copy: SharedString,
        (what, side): (&What, Side),
        stands: Stands,
    ) -> CodeLine {
        CodeLine {
            id,
            shape: self.shape,
            label,
            copy,
            what: what.clone(),
            side,
            stands,
            assistive: self.assistive,
            on_press: Rc::clone(&self.on_press),
        }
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

    fn answers(&self) -> Answers {
        let page = self.page;
        let waits = self.reading.holds_back(page);
        let mut at = 0;
        let two = page.answers.each_ref().map(|answer| {
            let id = match answer.side {
                Side::Local => "difference-here",
                Side::Remote => "difference-there",
            };
            let drawn = Answer::new(id, answer.label.clone(), answer.says.clone())
                .chosen(answer.chosen)
                .on_click(self.on(if waits {
                    Press::ReadOn
                } else {
                    Press::Answer(answer.side)
                }));
            let drawn = match at {
                0 => drawn.focus_handle(self.stops.first_answer.clone()),
                _ => drawn,
            };
            at += 1;
            // The answer that deletes stands beside the one that keeps
            // everything, and is quieter.
            if at == 2 && !page.is_either_way && !answer.chosen {
                drawn.only_a_word()
            } else {
                drawn
            }
        });
        let look_first = page.look_first.as_ref().filter(|_| waits);
        let saved = page.saved.clone().filter(|_| !waits);
        let is_over = page.outcome.is_some();
        let saving = page.outcome == Some(Outcome::Saving);
        let saving = saving.then(|| tr!("main.edit.on_its_way"));
        let mut says = page.fate.clone();
        // Both are what somebody has to know before anything else.
        if let (Some(look_first), Some(first)) = (look_first, says.first_mut()) {
            *first = format!("{look_first} {first}").into();
        }
        Answers::new("difference-answers", self.shape, page.question.clone(), two)
            .wait(waits || is_over)
            .loses(page.loses)
            .fate(says.into_iter().chain(saved).chain(saving))
    }

    /// Why the answers are not in the file, in the place of what they do.
    fn not_saved(&self) -> Option<gpui::Div> {
        let Some(Outcome::NotSaved { says, .. }) = &self.page.outcome else {
            return None;
        };
        let (tone, icon) = (NoticeTone::Danger, FpIcon::StatusDanger);
        let line = NoticeLine::new("difference-not-saved", self.shape, tone, icon, says.clone());
        Some(div().pt(u(dimension::SPACE_12)).child(line))
    }

    /// What leads on, the one copper thing of the page: to the next question,
    /// or to one more try.
    fn goes_on(&self) -> Option<gpui::Div> {
        let page = self.page;
        let button = if let Some(Outcome::NotSaved { again, trying, .. }) = &page.outcome {
            let why_not = trying.then(|| tr!("main.edit.on_its_way"));
            MainAction::new("difference-again", self.shape, again.clone()?).why_not(why_not)
        } else {
            let next = page.next.as_ref()?;
            MainAction::new("difference-next", self.shape, next.label.clone())
                // The list shows which one is next, so half a name says no more.
                .short(tr!("security.saved.next_short"))
        };
        let button = button.last().on_click(self.on(Press::GoOn));
        let above = if self.shape.brief() {
            dimension::SPACE_12
        } else {
            18.
        };
        Some(div().pt(u(above)).child(button))
    }
}
