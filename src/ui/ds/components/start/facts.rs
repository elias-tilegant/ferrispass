//! What a page has to say in several lines: names on the left, what they
//! stand for on the right, with a hairline under the right side only. Each line
//! is a part of the page, and the air around it gives way as all air does.
//!
//! It is the same shape for the facts about a vault that was found, for the
//! ways a file gets to this Mac, and for what a sign-in means. VoiceOver reads
//! each line as one text with a name.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::nodes::spoken;
use super::super::main_window::prose::in_company;
use super::page::{Part, in_one_line};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

const LABEL: f32 = 96.;
const GAP: f32 = dimension::SPACE_16;
const LINE_PADDING: f32 = 11.;
/// How much higher they begin where there are many.
const MANY: f32 = 7.;

/// A fact as it is drawn. If it is a sentence, its last word is not left alone.
/// A name stays as it is.
fn drawn(fact: &SharedString) -> SharedString {
    if fact.ends_with('.') {
        in_company(fact)
    } else {
        fact.clone()
    }
}

#[derive(IntoElement)]
struct Line {
    /// Counted from the first one.
    place: usize,
    name: SharedString,
    fact: SharedString,
    is_a_file: bool,
    second: Option<(SharedString, bool)>,
    verb: Option<AnyElement>,
}

/// The lines, for [`StartPage::facts`](super::StartPage::facts). A line break
/// in a name puts two names one above the other.
#[derive(Default)]
pub struct StartFacts {
    lines: Vec<Line>,
    many: bool,
}

impl StartFacts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn fact(mut self, name: impl Into<SharedString>, fact: impl Into<SharedString>) -> Self {
        self.lines.push(Line {
            place: self.lines.len(),
            name: name.into(),
            fact: fact.into(),
            is_a_file: false,
            second: None,
            verb: None,
        });
        self
    }

    /// The last fact is the name of a file, which is set like all of them.
    pub fn is_a_file(mut self) -> Self {
        if let Some(line) = self.lines.last_mut() {
            line.is_a_file = true;
        }
        self
    }

    /// They fill the page, so they begin a little higher.
    pub fn many(mut self) -> Self {
        self.many = true;
        self
    }

    /// A quieter line under the last fact.
    pub fn second(mut self, words: impl Into<SharedString>) -> Self {
        if let Some(line) = self.lines.last_mut() {
            line.second = Some((words.into(), false));
        }
        self
    }

    /// The same with the sign to look twice.
    pub fn attention(mut self, words: impl Into<SharedString>) -> Self {
        if let Some(line) = self.lines.last_mut() {
            line.second = Some((words.into(), true));
        }
        self
    }

    /// What can be done about the last fact.
    pub fn verb(mut self, verb: impl IntoElement) -> Self {
        if let Some(line) = self.lines.last_mut() {
            line.verb = Some(verb.into_any_element());
        }
        self
    }

    /// The lines with the air around them and what is between two of them.
    pub(super) fn parts(self) -> Vec<Part> {
        let first = if self.many {
            LINE_PADDING - MANY
        } else {
            LINE_PADDING
        };
        let mut parts = Vec::new();
        for line in self.lines {
            if line.place == 0 {
                parts.push(Part::Air(first));
            } else {
                let hairline = Part::Whole(Hairline.into_any_element());
                parts.extend([Part::Air(LINE_PADDING), hairline, Part::Air(LINE_PADDING)]);
            }
            parts.push(Part::Whole(line.into_any_element()));
        }
        parts.push(Part::Air(LINE_PADDING));
        parts
    }
}

/// Under the right side of a line.
#[derive(IntoElement)]
struct Hairline;

impl RenderOnce for Hairline {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .ml(u(LABEL + GAP))
            .h(px(1.))
            .bg(cx.ds().colors.entry_line.hsla)
    }
}

impl RenderOnce for Line {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (n, line) = (self.place, self);
        let colors = cx.ds().colors;
        let quiet = colors.text_secondary.hsla;
        let says: SharedString = match &line.second {
            Some((second, _)) => format!("{}. {second}", line.fact).into(),
            None => line.fact.clone(),
        };
        let node = spoken(
            div()
                .id(("start-fact", n))
                .role(Role::Label)
                .aria_label(in_one_line(&line.name))
                .aria_value(says),
        )
        .absolute()
        .inset_0();
        div()
            .debug_selector(move || format!("fp-start-fact-{n}"))
            .relative()
            .flex()
            .gap(u(GAP))
            .child(node)
            .child(
                div()
                    .debug_selector(move || format!("fp-start-name-{n}"))
                    .flex_none()
                    .w(u(LABEL))
                    .text_style(TextStyle::Callout)
                    // The first line of both has one baseline.
                    .line_height(u(TextStyle::Body.line_height()))
                    .text_color(quiet)
                    .child(line.name),
            )
            .child(
                div()
                    .debug_selector(move || format!("fp-start-says-{n}"))
                    .flex_1()
                    .min_w(px(0.))
                    .text_style(TextStyle::Body)
                    .child(
                        div()
                            .when(line.is_a_file, |fact| {
                                fact.text_style(TextStyle::Identifier)
                            })
                            .child(drawn(&line.fact)),
                    )
                    .children(line.second.map(|(second, looks_twice)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(u(dimension::SPACE_4))
                            .text_style(TextStyle::Callout)
                            .text_color(if looks_twice {
                                colors.text_primary.hsla
                            } else {
                                quiet
                            })
                            .children(looks_twice.then(|| {
                                glyph(FpIcon::StatusDecision, IconSize::Chip12)
                                    .text_color(colors.status_attention_text.hsla)
                            }))
                            .child(div().flex_1().min_w(px(0.)).child(drawn(&second)))
                    }))
                    .children(line.verb.map(|verb| {
                        div()
                            .flex()
                            .mt(u(dimension::SPACE_2))
                            .ml(u(-dimension::SPACE_8))
                            .mb(u(-dimension::SPACE_6))
                            .child(verb)
                    })),
            )
    }
}

/// A text for somebody else, which the main action of the page copies as a
/// whole.
#[derive(IntoElement)]
pub struct Letter {
    title: SharedString,
    text: SharedString,
    facts: Vec<(SharedString, SharedString)>,
}

impl Letter {
    pub fn new(
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        facts: impl IntoIterator<Item = (SharedString, SharedString)>,
    ) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            facts: facts.into_iter().collect(),
        }
    }
}

impl Letter {
    /// What the names stand for begins at one edge, behind the longest name.
    fn beside(&self, window: &Window) -> Pixels {
        let size = u(TextStyle::Callout.size()).to_pixels(window.rem_size());
        let widths = self.facts.iter().map(|(name, _)| {
            let run = window.text_style().to_run(name.len());
            let line = (window.text_system()).shape_line(name.clone(), size, &[run], None);
            line.width().ceil()
        });
        widths.fold(px(0.), Pixels::max)
    }
}

impl RenderOnce for Letter {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let beside = self.beside(window);
        let colors = cx.ds().colors;
        let quiet = colors.text_secondary.hsla;
        let mut says = self.text.to_string();
        for (name, fact) in &self.facts {
            says.push_str(&format!(" {name}: {fact}."));
        }
        let facts = (self.facts.into_iter().enumerate()).map(|(n, (name, fact))| {
            div()
                .flex()
                .gap(u(dimension::SPACE_12))
                .child(
                    div()
                        .flex_none()
                        .min_w(u(48.))
                        .w(beside)
                        .whitespace_nowrap()
                        .text_style(TextStyle::Callout)
                        .text_color(quiet)
                        .child(name),
                )
                .child(
                    div()
                        .debug_selector(move || format!("fp-letter-fact-{n}"))
                        .flex_1()
                        .min_w(px(0.))
                        .text_style(TextStyle::Monogram)
                        .font_weight(TextStyle::Identifier.weight())
                        .line_height(u(TextStyle::Callout.line_height()))
                        .child(fact),
                )
        });
        spoken(
            div()
                .id("start-letter")
                .role(Role::Label)
                .aria_label(self.title.clone())
                .aria_value(says),
        )
        .debug_selector(|| "fp-start-letter".into())
        .flex_none()
        .w_full()
        .px(u(dimension::SPACE_16))
        .py(u(14.))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_entry_hover.hsla)
        .child(
            div()
                .text_style(TextStyle::Caption)
                .text_color(quiet)
                .child(self.title),
        )
        .child(
            div()
                .mt(u(dimension::SPACE_4))
                .text_style(TextStyle::Body)
                .child(self.text),
        )
        .child(
            div()
                .mt(u(10.))
                .flex()
                .flex_col()
                .gap(u(dimension::SPACE_4))
                .children(facts),
        )
    }
}
