//! How many entries there are for each reason: small numbers, since the list
//! beside them names every one.

use gpui::{
    App, ElementId, IntoElement, ParentElement as _, RenderOnce, SharedString, Styled as _, Window,
    div,
};

use super::super::main_window::axis::Hairline;
use super::super::main_window::{Edge, EntryShape};
use super::hang::{Room, hang, number, sentence, title};
use crate::i18n::fmt;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// How wide the names are, in points. Longer ones take a second line.
const NAME: f32 = 124.;

/// Over and under one line, and over the first and under the last besides,
/// in points.
const LINE: f32 = 5.;
const GROUP: f32 = 9.;

/// One reason with its number.
pub struct Tally {
    number: usize,
    name: SharedString,
    why: SharedString,
}

impl Tally {
    pub fn new(number: usize, name: impl Into<SharedString>, why: impl Into<SharedString>) -> Self {
        Self {
            number,
            name: name.into(),
            why: why.into(),
        }
    }
}

/// All of them under one hairline.
#[derive(IntoElement)]
pub struct Tallies {
    id: ElementId,
    shape: EntryShape,
    tallies: Vec<Tally>,
    edge: Option<Edge>,
}

impl Tallies {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        tallies: impl IntoIterator<Item = Tally>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            tallies: tallies.into_iter().collect(),
            edge: None,
        }
    }

    /// They have to be read before somebody answers. The room under a line
    /// does not count.
    pub fn edge(mut self, edge: &Edge) -> Self {
        self.edge = Some(edge.clone());
        self
    }
}

impl RenderOnce for Tallies {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let last = self.tallies.len().saturating_sub(1);
        let id = self.id;
        let lines: Vec<_> = self
            .tallies
            .into_iter()
            .enumerate()
            .map(|(at, tally)| {
                let number_of = fmt::count(tally.number);
                let says = format!("{}, {number_of}. {}", tally.name, tally.why);
                let name = title((id.clone(), at.to_string()), tally.name, says, cx);
                let why = sentence(tally.why, cx).pt(u(1.));
                let number = number(tally.number, cx);
                let (mark, words) = if shape.stacked() {
                    // There is no axis for the numbers here, and one of them
                    // can be long. So each begins its line, and all sentences
                    // stand below each other.
                    let line = div().flex().gap(u(dimension::SPACE_8));
                    let line = line.child(div().flex_none().child(number)).child(name);
                    (None, div().child(line).child(why))
                } else if shape.narrow() {
                    (Some(number), div().child(name).child(why))
                } else {
                    // The sentence is smaller and stands on the baseline of
                    // the name.
                    let line = div().flex().gap(u(dimension::SPACE_12));
                    let line = line.child(name.flex_none().w(u(NAME)));
                    (Some(number), line.child(why.flex_1().min_w(u(0.))))
                };
                let words = match &self.edge {
                    Some(edge) => edge.watches(words),
                    None => words,
                };
                let beyond = |outer: bool| LINE + if outer { GROUP } else { 0. };
                let room = Room {
                    over: beyond(at == 0),
                    under: beyond(at == last),
                    mark: 0.,
                };
                let hairline = if at == 0 {
                    Hairline::Above
                } else {
                    Hairline::None
                };
                hang(shape, mark, room, words, hairline, cx)
            })
            .collect();
        div().w_full().children(lines)
    }
}
