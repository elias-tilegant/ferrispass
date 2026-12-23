//! What there is to know about an entry and nobody copies all day: a few
//! lines of 24 without a line between them, the notes, and the last row with
//! the date and the earlier versions.
//!
//! A fact that has no source is left out by the caller. There is no row with
//! nothing in it, no zero and no guess.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::axis::{Hairline, line};
use super::control::QuietVerb;
use super::name::CutValue;
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The height of a fact, in points.
const ROW: f32 = 24.;

/// What a fact is called and what it is.
pub struct Fact {
    label: SharedString,
    value: SharedString,
    identifier: bool,
    before: Option<AnyElement>,
    verb: Option<QuietVerb>,
}

impl Fact {
    /// A fact people read, such as a date.
    pub fn new(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            identifier: false,
            before: None,
            verb: None,
        }
    }

    /// A fact people compare, such as a host: mono, a long one cut in the
    /// middle, with all of it in a tooltip then.
    pub fn identifier(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            identifier: true,
            ..Self::new(label, value)
        }
    }

    /// What stands before the value, such as the mark of a vault.
    pub fn before(mut self, element: impl IntoElement) -> Self {
        self.before = Some(element.into_any_element());
        self
    }

    /// What to do from here, at the end of the row: the earlier versions.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verb = Some(verb);
        self
    }
}

/// A group of facts under one hairline.
#[derive(IntoElement)]
pub struct Facts {
    id: ElementId,
    shape: EntryShape,
    facts: Vec<Fact>,
}

impl Facts {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        facts: impl IntoIterator<Item = Fact>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            facts: facts.into_iter().collect(),
        }
    }
}

impl RenderOnce for Facts {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let stacked = shape.stacked();
        let last = self.facts.len().saturating_sub(1);
        let rows: Vec<_> = self
            .facts
            .into_iter()
            .enumerate()
            .map(|(at, fact)| {
                let name = if fact.label.is_empty() {
                    fact.value.to_string()
                } else {
                    format!("{}, {}", fact.label, fact.value)
                };
                let has_label = !fact.label.is_empty();
                let text = spoken(
                    div()
                        .id(("fact", at))
                        .role(Role::Label)
                        .aria_value(name)
                        .min_w(px(0.)),
                )
                .font_features(tabular_figures())
                .map(|this| {
                    if fact.identifier {
                        this.flex()
                            .text_style(TextStyle::Identifier)
                            .child(CutValue::new(fact.value))
                    } else {
                        this.truncate().child(fact.value)
                    }
                });
                let value = div()
                    .debug_selector(|| "fp-fact".into())
                    .flex()
                    .w_full()
                    .items_center()
                    .h(u(ROW))
                    .gap(u(dimension::SPACE_8))
                    .children(fact.before)
                    .child(text)
                    .children(fact.verb.map(|verb| {
                        div()
                            .flex_none()
                            .ml_auto()
                            .mr(u(-dimension::SPACE_8))
                            .child(verb.in_shape(shape))
                    }));
                let first = at == 0;
                let value = div()
                    .when(first && !stacked, |this| this.pt(u(dimension::SPACE_8)))
                    .when(at == last, |this| this.pb(u(10.)))
                    .child(value);
                let label = div()
                    .flex()
                    .items_center()
                    .when(!stacked, |this| this.h(u(ROW)))
                    .when(stacked && !first, |this| this.pt(u(dimension::SPACE_4)))
                    .child(fact.label);
                line(
                    shape,
                    has_label.then_some(label),
                    if first { 9. } else { 0. },
                    value,
                    if first {
                        Hairline::Above
                    } else {
                        Hairline::None
                    },
                    cx,
                )
            })
            .collect();
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .w_full()
            .text_style(TextStyle::Body)
            .children(rows)
    }
}

/// The notes of an entry, or the text of a secure note.
#[derive(IntoElement)]
pub struct NoteText {
    id: ElementId,
    shape: EntryShape,
    label: Option<SharedString>,
    paragraphs: Vec<SharedString>,
}

impl NoteText {
    /// Notes beside what else there is, under `label`.
    pub fn notes(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        text: &str,
    ) -> Self {
        Self::of(id, shape, Some(label.into()), text)
    }

    /// The text of a secure note, which is the entry itself: without a label,
    /// with more room between its lines and its paragraphs.
    pub fn secure(id: impl Into<ElementId>, shape: EntryShape, text: &str) -> Self {
        Self::of(id, shape, None, text)
    }

    fn of(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: Option<SharedString>,
        text: &str,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            label,
            paragraphs: paragraphs(text),
        }
    }
}

/// The paragraphs of `text`: what blank lines set apart. A single line break
/// stays where it is.
fn paragraphs(text: &str) -> Vec<SharedString> {
    let mut all: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            open = false;
        } else if let Some(last) = all.last_mut().filter(|_| open) {
            last.push('\n');
            last.push_str(line);
        } else {
            all.push(line.to_string());
            open = true;
        }
    }
    all.into_iter().map(Into::into).collect()
}

impl RenderOnce for NoteText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let secure = self.label.is_none();
        let shape = self.shape;
        let stacked = shape.stacked();
        let whole = self
            .paragraphs
            .iter()
            .map(SharedString::as_ref)
            .collect::<Vec<_>>()
            .join("\n");
        let says = match &self.label {
            Some(label) => format!("{label}, {whole}"),
            None => whole,
        };
        let value = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-note".into())
                .role(Role::Label)
                .aria_value(says)
                .flex()
                .flex_col()
                .gap(u(9.))
                .map(|this| {
                    if stacked {
                        this.pt(u(dimension::SPACE_4)).pb(u(10.))
                    } else {
                        this.py(u(dimension::SPACE_12))
                    }
                }),
        )
        .text_style(TextStyle::Body)
        .when(secure, |this| this.line_height(u(20.)))
        .text_color(cx.ds().colors.text_primary.hsla)
        .children(self.paragraphs.into_iter().map(|text| div().child(text)));
        line(
            shape,
            self.label.map(|label| div().child(label)),
            14.,
            div().child(value),
            Hairline::Above,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::nodes::heard;
    use super::*;

    #[test]
    fn blank_lines_set_paragraphs_apart() {
        assert_eq!(paragraphs(""), Vec::<SharedString>::new());
        assert_eq!(paragraphs("\n \n"), Vec::<SharedString>::new());
        assert_eq!(paragraphs("a\nb"), ["a\nb"]);
        assert_eq!(paragraphs("a\r\n\r\n\nb\n\nc\n"), ["a", "b", "c"]);
    }

    /// A fact and a note are texts with their label. A verb beside a fact is
    /// a button of its own.
    #[gpui::test]
    fn facts_and_notes_say_their_label(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let shape = EntryShape::default();
            div()
                .child(Facts::new(
                    "facts",
                    shape,
                    [
                        Fact::new("Language", "DE"),
                        Fact::new("Changed", "today").verb(QuietVerb::new("old", "Versions")),
                    ],
                ))
                .child(NoteText::notes("notes", shape, "Notes", "One.\n\nTwo."))
                .child(NoteText::secure("text", shape, "Three."))
                .into_any_element()
        });
        let labels: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::Label)
            .map(|node| node.value.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "Language, DE",
                "Changed, today",
                "Notes, One.\nTwo.",
                "Three."
            ]
        );
        let verbs = said.iter().filter(|node| node.role == Role::Button);
        assert_eq!(
            verbs.map(|node| node.name.as_str()).collect::<Vec<_>>(),
            ["Versions"]
        );
    }
}
