//! What there is to know about an entry and nobody copies all day: a few
//! lines of 24 without a line between them, the notes, and the last row with
//! the date and the earlier versions.
//!
//! A fact that has no source is left out by the caller. There is no row with
//! nothing in it, no zero and no guess.
//!
//! The text of a secure note is what the entry keeps secret. It reaches the
//! accessibility tree only while assistive technology is running, which the
//! caller says through [`NoteText::assistive`]. Notes beside other fields are
//! in the tree as a user or a host is.

use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::axis::{Hairline, label, line};
use super::control::QuietVerb;
use super::editor::edit_line;
use super::name::{CutValue, wrapped};
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The height of a fact, in points.
const ROW: f32 = 24.;

/// The room over and under the first line of a label, so that it stands level
/// with the value beside it.
const LEVEL: f32 = (ROW - TextStyle::Callout.line_height()) / 2.;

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
    edited: bool,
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
            edited: false,
        }
    }

    /// The facts stand under the fields of the editor, whose edges part them
    /// already: there is no hairline over them.
    pub fn edited(mut self) -> Self {
        self.edited = true;
        self
    }
}

impl RenderOnce for Facts {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let stacked = shape.stacked();
        let edited = self.edited;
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
                        .flex()
                        .min_w(px(0.))
                        .max_w_full(),
                )
                .font_features(tabular_figures())
                .map(|this| {
                    if fact.identifier {
                        this.text_style(TextStyle::Identifier)
                            .child(CutValue::new(fact.value))
                    } else {
                        this.child(CutValue::at_end(fact.value))
                    }
                });
                let value = div()
                    .debug_selector(|| "fp-fact".into())
                    .flex()
                    .w_full()
                    .items_center()
                    .min_h(u(ROW))
                    .gap_x(u(dimension::SPACE_8))
                    // A date and the verb beside it do not always fit into a
                    // narrow entry. Then the verb has a line of its own.
                    .when(shape.narrow() && fact.verb.is_some(), |this| {
                        this.flex_wrap()
                    })
                    .children(fact.before)
                    .child(text)
                    .children(fact.verb.map(|verb| {
                        // The verb is higher than the row and does not
                        // make it higher.
                        div()
                            .flex()
                            .h(u(ROW))
                            .items_center()
                            .min_w(px(0.))
                            .max_w_full()
                            .ml_auto()
                            .mr(u(-dimension::SPACE_8))
                            .child(verb.in_shape(shape))
                    }));
                let first = at == 0;
                let value = div()
                    .when(first && !stacked && !edited, |this| {
                        this.pt(u(dimension::SPACE_8))
                    })
                    .when(at == last, |this| this.pb(u(10.)))
                    .child(value);
                let label = label(shape, fact.label)
                    .when(!stacked, |this| this.py(u(LEVEL)))
                    .when(stacked && !first, |this| this.pt(u(dimension::SPACE_4)));
                if edited {
                    return edit_line(shape, has_label.then_some(label), 0., value, cx);
                }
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
            .when(edited, |this| this.pt(u(dimension::SPACE_8)))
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
    assistive: bool,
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
            assistive: false,
        }
    }

    /// Whether assistive technology such as VoiceOver is running. Only then
    /// does the text of a secure note go into the tree.
    pub fn assistive(mut self, assistive: bool) -> Self {
        self.assistive = assistive;
        self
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
            Some(label) => Some(format!("{label}, {whole}")),
            None => self.assistive.then_some(whole),
        };
        let value = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-note".into())
                .role(Role::Label)
                .when_some(says, |this, says| this.aria_value(says))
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
        // Each line by itself: they may be read from different sides.
        .children(
            self.paragraphs
                .into_iter()
                .map(|text| div().children(text.lines().map(|line| wrapped(line.to_string())))),
        );
        line(
            shape,
            self.label.map(|words| label(shape, words)),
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

    use super::super::super::probe;
    use super::super::EntryStep;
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
                        // On the screen its end is missing.
                        Fact::new("Number of the household insurance with bicycles", "7"),
                        Fact::new("Changed", "today").verb(QuietVerb::new("old", "Versions")),
                    ],
                ))
                .child(NoteText::notes("notes", shape, "Notes", "One.\n\nTwo."))
                .child(NoteText::secure("text", shape, "Three.").assistive(true))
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
                "Number of the household insurance with bicycles, 7",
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

    /// The text of a secure note is a secret: it is on the screen, and in the
    /// tree only for somebody who cannot see it.
    #[gpui::test]
    fn the_tree_gets_a_secure_note_only_for_assistive_technology(cx: &mut TestAppContext) {
        for assistive in [false, true] {
            let said = heard::of(cx, move |_, _| {
                NoteText::secure("text", EntryShape::default(), "Safe: 48 11 02")
                    .assistive(assistive)
                    .into_any_element()
            });
            let told = said
                .iter()
                .filter(|node| node.texts().iter().any(|text| text.contains("48 11")))
                .count();
            assert_eq!(told, usize::from(assistive), "assistive {assistive}");
        }
    }

    /// Whatever is cut in a fact has a tooltip, also when it is no
    /// identifier. In a narrow entry a verb goes to a line of its own before
    /// the value beside it is cut.
    #[gpui::test]
    fn a_fact_can_be_read_whole(cx: &mut TestAppContext) {
        const LONG: &str = "Musterhandel Verwaltungsgesellschaft mbH und Co. KG Nordwest";
        for (value, tips) in [("today", false), (LONG, true)] {
            let cx = probe::window(cx, move |_, _| {
                let facts = Facts::new("facts", EntryShape::default(), [Fact::new("", value)]);
                div().w(px(400.)).child(facts).into_any_element()
            });
            let fact = cx.debug_bounds("fp-fact").expect("the fact");
            let at = gpui::point(fact.left() + px(12.), fact.center().y);
            assert_eq!(heard::tooltip_at(cx, at).is_some(), tips, "{value}");
        }
        let shape = EntryShape::of(EntryStep::Narrow);
        let cx = probe::window(cx, move |_, _| {
            let verb = QuietVerb::new("old", "124 earlier versions");
            let fact = Fact::new("Changed", "December 23, 2026, 15:31").verb(verb);
            div()
                .w(px(420.))
                .child(Facts::new("facts", shape, [fact]))
                .into_any_element()
        });
        let fact = cx.debug_bounds("fp-fact").expect("the fact");
        let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
        assert!(verb.top() > fact.top() + px(12.), "{verb:?} in {fact:?}");
        let at = gpui::point(fact.left() + px(12.), fact.top() + px(12.));
        assert_eq!(heard::tooltip_at(cx, at), None, "all of the date shows");
    }

    /// A verb is higher than the row it stands in, and the row stays as high
    /// as one without.
    #[gpui::test]
    fn a_verb_makes_no_fact_higher(cx: &mut TestAppContext) {
        let heights = [false, true].map(|verb| {
            let cx = probe::window(cx, move |_, _| {
                let fact = Fact::new("Changed", "October 2");
                let fact = if verb {
                    fact.verb(QuietVerb::new("old", "4 earlier versions"))
                } else {
                    fact
                };
                let facts = Facts::new("facts", EntryShape::default(), [fact]);
                div().w(px(600.)).child(facts).into_any_element()
            });
            cx.debug_bounds("fp-fact").expect("the fact").size.height
        });
        assert_eq!(heights[0], heights[1]);
    }
    /// Under the fields of the editor the facts have no hairline: the edge of
    /// the last field is one already.
    #[gpui::test]
    fn facts_in_the_editor_have_no_hairline(cx: &mut TestAppContext) {
        let lines = [false, true].map(|edited| {
            let cx = probe::window(cx, move |_, _| {
                let facts = Facts::new(
                    "facts",
                    EntryShape::default(),
                    [Fact::new("Changed", "October 2")],
                );
                let facts = if edited { facts.edited() } else { facts };
                div().w(px(600.)).child(facts).into_any_element()
            });
            let hairline = crate::ui::ds::tokens::LIGHT.border_separator.hsla;
            cx.update(|window, _| {
                window
                    .painted_quads()
                    .iter()
                    .any(|quad| quad.border_color == hairline)
            })
        });
        assert_eq!(lines, [true, false]);
    }
}
