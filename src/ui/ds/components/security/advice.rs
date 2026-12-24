//! The notice above the fields of an entry: what is wrong with it, why that
//! matters, and what to do, in the order in which nothing is lost.
//!
//! [`Notice`](super::super::main_window::Notice) of the main window is one
//! sentence with one verb. This one has a headline, up to a few numbered
//! steps and the main action, which takes the place the entry's own has
//! elsewhere.

use gpui::{
    App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, accesskit::Live, div,
};

use super::super::main_window::axis::Hairline;
use super::super::main_window::name::wrapped;
use super::super::main_window::nodes::{announced, spoken};
use super::super::main_window::{EntryShape, FirstStep, MainAction, QuietVerb};
use super::hang::{Room, hang, number, sentence, sign, title, words};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The room over the headline, in points, and in a narrow entry.
const ABOVE: (f32, f32) = (20., 16.);

/// Over what has to happen before the steps, in points, and in a narrow
/// entry. Its line is as high as a control, so it begins below that.
const BEFORE: (f32, f32) = (20., 14.);

/// Over the first step and over each other one, in points.
const STEPS: f32 = 16.;
const STEP: f32 = 9.;

/// What a notice is about, which sets its sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdviceTone {
    /// A date: a clock.
    Date,
    /// Anything else somebody should see to.
    Attention,
    /// It is being saved or checked. It has no sign, so that none has to
    /// change when it is through and nothing looks done before it is.
    Underway,
    /// It is done: a check mark.
    Done,
}

impl AdviceTone {
    pub const ALL: [Self; 4] = [Self::Date, Self::Attention, Self::Underway, Self::Done];
}

/// One of the numbered steps.
pub struct AdviceStep {
    id: ElementId,
    number: usize,
    title: SharedString,
    why: Option<SharedString>,
    says: SharedString,
    verbs: Vec<QuietVerb>,
}

impl AdviceStep {
    /// `spoken` is what VoiceOver reads for number and title, such as "Step 1
    /// of 2: Change it on the website".
    pub fn new(
        id: impl Into<ElementId>,
        number: usize,
        title: impl Into<SharedString>,
        spoken: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            number,
            title: title.into(),
            why: None,
            says: spoken.into(),
            verbs: Vec::new(),
        }
    }

    pub fn why(mut self, why: impl Into<SharedString>) -> Self {
        self.why = Some(why.into());
        self
    }

    /// What helps with this step. The last one is the closest to it.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verbs.push(verb);
        self
    }
}

#[derive(IntoElement)]
pub struct Advice {
    id: ElementId,
    shape: EntryShape,
    tone: AdviceTone,
    headline: SharedString,
    why: Vec<SharedString>,
    first: Option<FirstStep>,
    steps: Vec<AdviceStep>,
    action: Option<MainAction>,
    news: bool,
}

impl Advice {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        tone: AdviceTone,
        headline: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            tone,
            headline: headline.into(),
            why: Vec::new(),
            first: None,
            steps: Vec::new(),
            action: None,
            news: false,
        }
    }

    /// Why it matters, in a sentence. A second one is something else that is
    /// wrong with the entry.
    pub fn why(mut self, why: impl Into<SharedString>) -> Self {
        self.why.push(why.into());
        self
    }

    /// What has to happen before the steps can: "Connect first".
    pub fn first(mut self, first: FirstStep) -> Self {
        self.first = Some(first);
        self
    }

    pub fn step(mut self, step: AdviceStep) -> Self {
        self.steps.push(step);
        self
    }

    pub fn action(mut self, action: MainAction) -> Self {
        self.action = Some(action);
        self
    }

    /// The headline came up by itself, such as "New password saved" after the
    /// file was written. VoiceOver reads it out then.
    pub fn news(mut self, news: bool) -> Self {
        self.news = news;
        self
    }

    fn sign(&self, cx: &App) -> Option<gpui::AnyElement> {
        let colors = cx.ds().colors;
        let (icon, ink) = match self.tone {
            AdviceTone::Date => (FpIcon::Clock, colors.status_attention_text.hsla),
            AdviceTone::Attention => (FpIcon::StatusAttention, colors.status_attention_text.hsla),
            AdviceTone::Underway => return None,
            AdviceTone::Done => (FpIcon::Check, colors.status_ok_text.hsla),
        };
        Some(sign(icon, ink))
    }
}

impl RenderOnce for Advice {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let mark = self.sign(cx);
        let headline = div()
            .id(self.id.clone())
            .debug_selector(|| "fp-advice".into())
            .text_style(TextStyle::Headline)
            .line_height(u(TextStyle::Body.line_height()))
            .text_color(cx.ds().colors.text_primary.hsla)
            .child(wrapped(self.headline.clone()));
        let headline = if self.news {
            announced(headline, self.headline, Live::Polite).into_any_element()
        } else {
            let heading = headline.role(Role::Heading).aria_level(2);
            spoken(heading.aria_label(self.headline)).into_any_element()
        };
        let why = self.why.into_iter().enumerate().map(|(at, why)| {
            // Each sentence is a stop of its own: the second one is another
            // matter.
            spoken(
                div()
                    .id((self.id.clone(), format!("why-{at}")))
                    .role(Role::Label)
                    .aria_value(why.clone())
                    .pt(u(if at == 0 { 2. } else { dimension::SPACE_8 })),
            )
            .child(sentence(why, cx))
        });
        let says = div().child(headline).children(why);
        let says = hang(shape, mark, Room::default(), says, Hairline::None, cx);
        let first_step_is_first = self.first.is_none();
        let steps = self.steps.into_iter().enumerate().map(|(at, step)| {
            let says = match &step.why {
                Some(why) => format!("{}. {why}", step.says),
                None => step.says.to_string(),
            };
            let head = title(step.id, step.title, says, cx);
            let words = words(shape, head, step.why, step.verbs, cx);
            let over = if at == 0 && first_step_is_first {
                STEPS
            } else {
                STEP
            };
            let room = Room {
                over,
                ..Room::default()
            };
            let number = number(step.number, cx);
            hang(shape, Some(number), room, words, Hairline::None, cx)
        });
        let steps: Vec<Div> = steps.collect();
        let room = |(wide, narrow)| u(if shape.narrow() { narrow } else { wide });
        let first = self.first;
        div()
            .w_full()
            .pt(room(ABOVE))
            .child(says)
            .children(first.map(|first| div().pt(room(BEFORE)).child(first)))
            .children(steps)
            .children(
                self.action
                    .map(|action| div().pt(u(dimension::SPACE_16)).child(action)),
            )
    }
}
