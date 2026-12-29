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
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    accesskit::Live, div, prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::axis::{Hairline, label, line};
use super::control::QuietVerb;
use super::editor::{INSET, edit_line};
use super::main_action::StateLine;
use super::name::{CutValue, wrapped};
use super::nodes::{announced, spoken};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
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
    reads: Reads,
    before: Option<AnyElement>,
    aside: Option<SharedString>,
    done: Option<Done>,
    verb: Option<QuietVerb>,
    under: Option<StateLine>,
    warns: bool,
}

/// How a value is set, and what a long one loses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads {
    /// Its end.
    Words,
    /// Its middle, in mono.
    Identifier,
    /// Its middle.
    FileName,
    /// It has none: the verb stands in its place.
    Verb,
}

/// What the verb of a fact has done.
struct Done {
    id: ElementId,
    words: SharedString,
    says: SharedString,
}

impl Fact {
    /// A fact people read, such as a date.
    pub fn new(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            reads: Reads::Words,
            before: None,
            aside: None,
            done: None,
            verb: None,
            under: None,
            warns: false,
        }
    }

    /// The value says that something is not as it should be: it has the sign
    /// and the color of that.
    pub fn warns(mut self, warns: bool) -> Self {
        self.warns = warns;
        self
    }

    /// A fact people compare, such as a host: mono, a long one cut in the
    /// middle, with all of it in a tooltip then.
    pub fn identifier(label: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            reads: Reads::Identifier,
            ..Self::new(label, value)
        }
    }

    /// The name of a file. A long one is cut in the middle, because its end
    /// says what kind of file it is.
    pub fn file(label: impl Into<SharedString>, name: impl Into<SharedString>) -> Self {
        Self {
            reads: Reads::FileName,
            ..Self::new(label, name)
        }
    }

    /// Only a verb, where the other rows have their value: it shows more of
    /// them.
    pub fn more(verb: QuietVerb) -> Self {
        Self {
            reads: Reads::Verb,
            verb: Some(verb),
            ..Self::new("", "")
        }
    }

    /// What stands before the value, such as the mark of a vault.
    pub fn before(mut self, element: impl IntoElement) -> Self {
        self.before = Some(element.into_any_element());
        self
    }

    /// A quiet word right after the value, which is never cut: "empty".
    pub fn aside(mut self, words: impl Into<SharedString>) -> Self {
        self.aside = Some(words.into());
        self
    }

    /// What the verb has done, in front of it: "Saved". A narrow entry has a
    /// check there, as in the button that copies. VoiceOver reads out `says`
    /// when it comes up.
    pub fn done(
        mut self,
        id: impl Into<ElementId>,
        words: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        self.done = Some(Done {
            id: id.into(),
            words: words.into(),
            says: says.into(),
        });
        self
    }

    /// A line of its own under the row: why the verb did not work.
    pub fn under(mut self, line: StateLine) -> Self {
        self.under = Some(line);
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

    /// The facts stand under the fields of the editor, which begin before the
    /// axis. So does the hairline over the facts.
    pub fn edited(mut self) -> Self {
        self.edited = true;
        self
    }
}

/// The value of a fact with what stands beside and under it.
fn valued(at: usize, shape: EntryShape, fact: Fact, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let parts = [&fact.label, &fact.value].into_iter().chain(&fact.aside);
    let parts: Vec<&str> = parts
        .map(|it| it.as_ref())
        .filter(|it| !it.is_empty())
        .collect();
    let text = spoken(
        div()
            .id(("fact", at))
            .role(Role::Label)
            .aria_value(parts.join(", "))
            .flex()
            .min_w(px(0.))
            .max_w_full()
            .gap_x(u(dimension::SPACE_8)),
    )
    .font_features(tabular_figures())
    .when(fact.warns, |this| {
        let color = colors.status_attention_text.hsla;
        let sign = glyph(FpIcon::StatusAttention, IconSize::Standard16);
        this.text_color(color)
            .items_center()
            .gap_x(u(6.))
            .child(sign.flex_none().text_color(color))
    })
    .map(|this| match fact.reads {
        Reads::Identifier => this
            .text_style(TextStyle::Identifier)
            .child(CutValue::new(fact.value)),
        Reads::FileName => this.child(CutValue::new(fact.value)),
        Reads::Words | Reads::Verb => this.child(CutValue::at_end(fact.value)),
    })
    .children(fact.aside.map(|words| {
        div()
            .debug_selector(|| "fp-fact-aside".into())
            .flex_none()
            .text_color(colors.text_secondary.hsla)
            .child(words)
    }));
    let done = fact.done.map(|done| {
        let line = div()
            .id(done.id)
            .debug_selector(|| "fp-fact-done".into())
            .flex_none()
            .text_style(TextStyle::Callout)
            .text_color(colors.status_ok_text.hsla)
            .map(|this| {
                if shape.narrow() {
                    this.child(
                        glyph(FpIcon::Check, IconSize::Standard16)
                            .text_color(colors.status_ok_text.hsla),
                    )
                } else {
                    this.child(done.words)
                }
            });
        announced(line, done.says, Live::Polite)
    });
    // The verb of a file has few words. The name gives way to it, and so all
    // files are one row each.
    let gives_way = fact.reads == Reads::FileName;
    let can_wrap = shape.narrow() && !gives_way && fact.verb.is_some();
    let row = div()
        .debug_selector(|| "fp-fact".into())
        .flex()
        .w_full()
        .items_center()
        .min_h(u(ROW))
        .gap_x(u(dimension::SPACE_8))
        // A date and the verb beside it do not always fit into a narrow entry.
        // Then the verb has a line of its own.
        .when(can_wrap, |this| this.flex_wrap())
        .children(fact.before)
        .child(text)
        .children(fact.verb.map(|verb| {
            // The verb is higher than the row and does not make it higher.
            div()
                .flex()
                .h(u(ROW))
                .items_center()
                .min_w(px(0.))
                .when(gives_way, |this| this.flex_shrink_0())
                .max_w_full()
                .ml_auto()
                .mr(u(-dimension::SPACE_8))
                .children(done)
                .child(verb.in_shape(shape).ends_at_edge())
        }));
    div().child(row).children(
        fact.under
            .map(|line| div().pb(u(dimension::SPACE_4)).child(line)),
    )
}

/// A verb whose word starts where the values do.
fn alone(shape: EntryShape, verb: Option<QuietVerb>) -> Div {
    div()
        .debug_selector(|| "fp-fact".into())
        .flex()
        .w_full()
        .h(u(ROW))
        .items_center()
        .children(verb.map(|verb| {
            div()
                .flex()
                .min_w(px(0.))
                .ml(u(-dimension::SPACE_8))
                .child(verb.in_shape(shape))
        }))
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
                let words = fact.label.clone();
                let has_label = !words.is_empty();
                let value = match fact.reads {
                    Reads::Verb => alone(shape, fact.verb),
                    _ => valued(at, shape, fact, cx),
                };
                let first = at == 0;
                let value = div()
                    .when(first && !stacked, |this| this.pt(u(dimension::SPACE_8)))
                    .when(at == last, |this| this.pb(u(10.)))
                    .child(value);
                let label = label(shape, words)
                    .when(!stacked, |this| this.py(u(LEVEL)))
                    .when(stacked && !first, |this| this.pt(u(dimension::SPACE_4)));
                if edited {
                    let top = if first { dimension::SPACE_8 } else { 0. };
                    return edit_line(shape, has_label.then_some(label), top, value, cx);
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
            .when(edited, |this| {
                let hairline = div()
                    .debug_selector(|| "fp-edit-hairline".into())
                    .when(!stacked, |this| this.ml(px(-INSET)))
                    .h(px(1.))
                    .bg(cx.ds().colors.entry_line.hsla);
                this.pt(u(dimension::SPACE_20)).child(edit_line(
                    shape,
                    None,
                    0.,
                    div().child(hairline),
                    cx,
                ))
            })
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
    close: bool,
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
            close: false,
        }
    }

    /// Without a hairline: one of two sides under the name of their field.
    pub fn close(mut self) -> Self {
        self.close = true;
        self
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
            // The hairline takes one of the room.
            if self.close { 13. } else { 14. },
            div().child(value),
            if self.close {
                Hairline::None
            } else {
                Hairline::Above
            },
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::control::VerbSize;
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

    const CONTRACT: &str = "Contract of the household insurance with bicycles and glass.pdf";

    /// The row of a file as the page of an entry has it.
    fn file(name: &'static str) -> Fact {
        let named = format!("Save \u{201c}{name}\u{201d} as\u{2026}");
        let verb = QuietVerb::new("save", named).always_short("Save As\u{2026}");
        Fact::file("Files", name).verb(verb.size(VerbSize::Field))
    }

    #[gpui::test]
    fn a_file_says_its_name_and_what_became_of_it(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let saved = file("Bill.pdf").done("done", "Saved", "Bill.pdf is saved.");
            let files = [
                file("List.txt").aside("empty"),
                saved,
                Fact::more(QuietVerb::new("more", "7 more files")),
            ];
            Facts::new("facts", EntryShape::default(), files).into_any_element()
        });
        let labels = said.iter().filter(|node| node.role == Role::Label);
        let labels = labels.filter(|node| node.live.is_none());
        assert_eq!(
            labels.map(|node| node.value.as_str()).collect::<Vec<_>>(),
            ["Files, List.txt, empty", "Files, Bill.pdf"]
        );
        let verbs = said.iter().filter(|node| node.role == Role::Button);
        assert_eq!(
            verbs.map(|node| node.name.as_str()).collect::<Vec<_>>(),
            [
                "Save \u{201c}List.txt\u{201d} as\u{2026}",
                "Save \u{201c}Bill.pdf\u{201d} as\u{2026}",
                "7 more files"
            ]
        );
        assert_eq!(
            heard::read_out(&said),
            [("Bill.pdf is saved.", Live::Polite)]
        );
    }

    /// Whatever a row says, its verb ends where the others do, and the row is
    /// as high. The verb that shows more starts where the names start.
    #[gpui::test]
    fn the_rows_of_the_files_have_the_same_edges(cx: &mut TestAppContext) {
        let rows: [fn() -> Fact; 4] = [
            || file("Bill.pdf"),
            || file(CONTRACT),
            || file("List.txt").aside("empty"),
            || file(CONTRACT).done("done", "Saved", "It is saved."),
        ];
        for points in [13., 15.] {
            let drawn = |cx: &mut TestAppContext, row: fn() -> Fact| {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(points));
                    let facts = Facts::new("facts", EntryShape::default(), [row()]);
                    div().w(px(600.)).child(facts).into_any_element()
                });
                let mut at = |selector| cx.debug_bounds(selector).expect("it is there");
                (at("fp-fact"), at("fp-quiet-verb"))
            };
            let (first, verb) = drawn(cx, rows[0]);
            assert_eq!(verb.size.height, first.size.height, "none overlaps");
            for row in rows {
                assert_eq!(drawn(cx, row), (first, verb));
            }
            let (row, more) = drawn(cx, || Fact::more(QuietVerb::new("more", "7 more files")));
            assert_eq!(row, first);
            // Half a point is the finest there is.
            let word = more.left() + px(QuietVerb::PADDING * points / 13.);
            assert!((word - first.left()).abs() < px(0.5), "{points}");
        }
    }

    /// The end of a name says what kind of file it is, so it stays, and all of
    /// it is in a tooltip. In a narrow entry the name gives way too, and a
    /// check stands there for the word.
    #[gpui::test]
    fn a_long_name_keeps_its_end(cx: &mut TestAppContext) {
        let marks = [(500., EntryStep::Full), (300., EntryStep::Narrow)].map(|(width, step)| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let saved = file(CONTRACT).done("done", "Saved", "It is saved.");
                let facts = Facts::new("facts", EntryShape::of(step), [saved]);
                div().w(px(width)).child(facts).into_any_element()
            });
            assert!(cx.debug_bounds("fp-value-cut").is_some());
            let row = cx.debug_bounds("fp-fact").expect("the row");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert_eq!(verb.right(), px(width + QuietVerb::PADDING), "{width}");
            assert_eq!((row.top(), row.size.height), (verb.top(), px(ROW)));
            let at = gpui::point(row.left() + px(12.), row.center().y);
            assert!(heard::tooltip_at(cx, at).is_some());
            cx.debug_bounds("fp-fact-done")
                .expect("the mark")
                .size
                .width
        });
        assert!(marks[0] > marks[1] && marks[1] == px(16.), "{marks:?}");
    }

    /// The name gives way to the word beside it.
    #[gpui::test]
    fn the_word_beside_a_long_name_is_whole(cx: &mut TestAppContext) {
        let [short, long] = ["List.txt", CONTRACT].map(|name| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let shape = EntryShape::of(EntryStep::Narrow);
                let facts = Facts::new("facts", shape, [file(name).aside("empty")]);
                div().w(px(300.)).child(facts).into_any_element()
            });
            let word = cx.debug_bounds("fp-fact-aside").expect("the word");
            word.size.width
        });
        assert_eq!(short, long);
    }

    /// The reason has its own line, and the next row starts below it.
    #[gpui::test]
    fn a_refusal_stands_between_two_rows(cx: &mut TestAppContext) {
        let heights = [false, true].map(|refused| {
            let cx = probe::window(cx, move |_, _| {
                let first = file("Bill.pdf");
                let first = if refused {
                    first.under(StateLine::asks("why", "Not saved. There is a vault."))
                } else {
                    first
                };
                let facts = [first, Fact::file("", "List.txt")];
                let facts = Facts::new("facts", EntryShape::default(), facts);
                div().w(px(600.)).child(facts).into_any_element()
            });
            // The last row is the one that is found.
            cx.debug_bounds("fp-fact").expect("the second row").top()
        });
        assert!(heights[1] - heights[0] >= px(TextStyle::Callout.line_height()));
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
