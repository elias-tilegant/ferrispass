//! Steps in a row: those somebody does, and those FerrisPass does.

use gpui::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, Window, accesskit::Live, div,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::QuietVerb;
use super::super::main_window::nodes::{announced, spoken};
use super::super::main_window::prose::{in_company, with_its_place};
use super::page::{Part, find, in_one_line};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{Family, MEDIUM, TextStyle, TextStyled as _, u};

#[derive(IntoElement)]
struct Step {
    /// Counted from the first one.
    place: usize,
    says: SharedString,
    file: Option<SharedString>,
    second: Option<SharedString>,
    verb: Option<QuietVerb>,
}

/// What somebody does, one after the other, with a number each, for
/// [`StartPage::steps`](super::StartPage::steps).
#[derive(Default)]
pub struct Steps(Vec<Step>);

impl Steps {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn step(mut self, says: impl Into<SharedString>) -> Self {
        self.0.push(Step {
            place: self.0.len(),
            says: says.into(),
            file: None,
            second: None,
            verb: None,
        });
        self
    }

    /// The name of a file in the last one, which is set like all of them.
    pub fn file(mut self, name: impl Into<SharedString>) -> Self {
        if let Some(step) = self.0.last_mut() {
            step.file = Some(name.into());
        }
        self
    }

    /// A quieter line under the last one.
    pub fn second(mut self, words: impl Into<SharedString>) -> Self {
        if let Some(step) = self.0.last_mut() {
            step.second = Some(words.into());
        }
        self
    }

    /// What does the last one, at its end.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        if let Some(step) = self.0.last_mut() {
            step.verb = Some(verb);
        }
        self
    }

    /// The steps with the air between them.
    pub(super) fn parts(self) -> Vec<Part> {
        let mut parts = Vec::new();
        for step in self.0 {
            if step.place > 0 {
                parts.push(Part::Air(dimension::SPACE_8));
            }
            parts.push(Part::Whole(step.into_any_element()));
        }
        parts
    }
}

const NUMBER: f32 = 12.;

impl RenderOnce for Step {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (n, step) = (self.place, self);
        let number = (n + 1).to_string();
        let mut says = in_one_line(&step.says).to_string();
        if let Some(second) = &step.second {
            says = format!("{says} {second}");
        }
        let file = step.file.and_then(|file| find(&step.says, &file));
        let mono: SharedString = Family::Mono.name().into();
        let (words, file) = with_its_place(&step.says, file);
        let words =
            StyledText::new(words).with_font_family_overrides(file.map(|file| (file, mono)));
        div()
            .debug_selector(move || format!("fp-step-{n}"))
            .text_style(TextStyle::Body)
            .flex()
            .gap(u(dimension::SPACE_12))
            .child(
                div()
                    .flex_none()
                    .w(u(NUMBER))
                    .text_right()
                    .font_weight(MEDIUM)
                    .text_color(colors.text_tertiary.hsla)
                    .child(number.clone()),
            )
            .child(
                spoken(
                    div()
                        .id(("start-step-of", n))
                        .role(Role::Label)
                        .aria_label(number)
                        .aria_value(says),
                )
                .flex_1()
                .min_w(px(0.))
                .child(words)
                .children(step.second.map(|second| {
                    div()
                        .text_style(TextStyle::Callout)
                        .text_color(colors.text_secondary.hsla)
                        .child(in_company(&second))
                })),
            )
            .children(step.verb.map(|verb| {
                // Its word ends where the column does, and its surface does
                // not make the line higher.
                div()
                    .flex_none()
                    .mr(u(-QuietVerb::PADDING))
                    .my(u((TextStyle::Body.line_height()
                        - dimension::HEIGHT_CONTROL)
                        / 2.))
                    .child(verb.ends_at_edge())
            }))
    }
}

/// The line over what belongs to it on a page: what somebody chooses, or what
/// the steps are for.
#[derive(IntoElement)]
pub struct Heading(SharedString);

impl Heading {
    pub fn new(words: impl Into<SharedString>) -> Self {
        Self(words.into())
    }
}

impl RenderOnce for Heading {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let words = self.0;
        spoken(
            div()
                .id("start-heading")
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(words.clone()),
        )
        .debug_selector(|| "fp-start-heading".into())
        .flex_none()
        .w_full()
        .pb(u(dimension::SPACE_8))
        .text_style(TextStyle::Headline)
        .child(words)
    }
}

/// What FerrisPass does, and how many of these are done. VoiceOver reads the
/// one that has just begun.
#[derive(IntoElement)]
pub struct Doing {
    steps: Vec<SharedString>,
    done: usize,
}

const LINE_PADDING: f32 = 11.;
const DOT: f32 = 8.;

impl Doing {
    pub fn new(steps: impl IntoIterator<Item = SharedString>, done: usize) -> Self {
        Self {
            steps: steps.into_iter().collect(),
            done,
        }
    }
}

impl RenderOnce for Doing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let now = self.steps.get(self.done).cloned().unwrap_or_default();
        let done = self.done;
        let lines = (self.steps.into_iter().enumerate()).map(|(n, words)| {
            let (ink, sign) = if n < done {
                let check = glyph(FpIcon::Check, IconSize::Standard16);
                let check = check.text_color(colors.status_ok_text.hsla);
                (colors.text_secondary.hsla, check.into_any_element())
            } else {
                let dot = div().size(u(DOT)).rounded_full();
                let quiet = colors.text_tertiary.hsla;
                if n == done {
                    let ink = colors.text_primary.hsla;
                    (ink, dot.bg(ink).into_any_element())
                } else {
                    let dot = dot.border(px(1.5)).border_color(quiet);
                    (quiet, dot.into_any_element())
                }
            };
            div()
                .debug_selector(move || format!("fp-doing-{n}"))
                .flex()
                .items_center()
                .gap(u(dimension::SPACE_12))
                .py(u(LINE_PADDING))
                .border_b_1()
                .border_color(colors.entry_line.hsla)
                .text_color(ink)
                .when(n == done, |this| this.font_weight(MEDIUM))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(u(16.))
                        .child(sign),
                )
                .child(div().flex_1().min_w(px(0.)).child(words))
        });
        announced(
            div()
                .id("start-doing")
                .debug_selector(|| "fp-doing".into())
                .flex_none()
                .w_full()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(colors.entry_line.hsla)
                .text_style(TextStyle::Body)
                .children(lines),
            now,
            Live::Polite,
        )
    }
}
