//! What is asked before something ends, in the row it is about.
//!
//! It says first what will happen, then come the verb for it and the way
//! back. Neither is copper. The keyboard begins on the answer that changes
//! nothing, with its ring, so Return and Escape both take the question back.
//! VoiceOver reads what is asked together with that answer.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::Button;
use super::super::main_window::{QuietVerb, prose, spoken, width_of};
use super::moving::Unfolds;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The corners of the box, in pixels.
const RADIUS: f32 = 10.;

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A question that unfolds under the words of a row.
#[derive(IntoElement)]
pub struct Question {
    id: ElementId,
    focus: FocusHandle,
    says: SharedString,
    compare: Vec<(SharedString, SharedString)>,
    more: Option<SharedString>,
    verb: Option<(SharedString, Handler)>,
    other: Option<(SharedString, Handler)>,
    cancel: Option<(SharedString, Handler)>,
}

impl Question {
    /// `says` is what happens then. The page gives `focus` the focus when it
    /// asks, and takes it back to the verb that asked. It is the focus of the
    /// harmless answer: the way back, or the verb where there is none.
    pub fn new(
        id: impl Into<ElementId>,
        focus: &FocusHandle,
        says: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            focus: focus.clone(),
            says: says.into(),
            compare: Vec::new(),
            more: None,
            verb: None,
            other: None,
            cancel: None,
        }
    }

    /// Two things or more beside each other, each with a word before it.
    pub fn compare(
        mut self,
        lines: impl IntoIterator<Item = (SharedString, SharedString)>,
    ) -> Self {
        self.compare = lines.into_iter().collect();
        self
    }

    /// A quieter sentence after the first.
    pub fn more(mut self, words: impl Into<SharedString>) -> Self {
        self.more = Some(words.into());
        self
    }

    /// The answer with a surface. Without a way back it is the harmless one.
    pub fn verb(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.verb = Some((label.into(), Rc::new(handler)));
        self
    }

    /// Another answer, where both of them change something.
    pub fn other(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.other = Some((label.into(), Rc::new(handler)));
        self
    }

    /// The way back, which Escape takes as well.
    pub fn cancel(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.cancel = Some((label.into(), Rc::new(handler)));
        self
    }

    /// Everything it says, for VoiceOver.
    fn whole(&self) -> SharedString {
        let mut whole = self.says.to_string();
        for (label, words) in &self.compare {
            whole = format!("{whole} {label}: {words}.");
        }
        if let Some(more) = &self.more {
            whole = format!("{whole} {more}");
        }
        whole.into()
    }
}

impl RenderOnce for Question {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let whole = self.whole();
        let secondary = colors.text_secondary.hsla;
        // One column as wide as the longest word, and each text beside its
        // own, however many lines the one over it takes.
        let widest = self.compare.iter().map(|(label, _)| {
            let style = TextStyle::Callout;
            width_of(label, style, style.weight(), window)
        });
        let widest = widest.fold(0., f32::max);
        let lines = self.compare.into_iter().enumerate();
        let lines: Vec<_> = lines
            .map(|(at, (label, words))| {
                let word = div()
                    .debug_selector(move || format!("fp-compare-word-{at}"))
                    .flex_none()
                    .w(u(widest))
                    .text_color(secondary)
                    .child(label);
                let words = prose(words)
                    .debug_selector(move || format!("fp-compare-{at}"))
                    .flex_1()
                    .min_w(px(0.));
                div().flex().gap(u(14.)).child(word).child(words)
            })
            .collect();
        let compare = (!lines.is_empty()).then(|| {
            div()
                .debug_selector(|| "fp-question-compare".into())
                .flex()
                .flex_col()
                .pt(u(9.))
                .pb(u(dimension::SPACE_4))
                .gap(u(3.))
                .text_style(TextStyle::Callout)
                .font_features(tabular_figures())
                .children(lines)
        });
        let more = self.more.map(|words| {
            prose(words)
                .pt(u(if compare.is_some() { 7. } else { 5. }))
                .text_style(TextStyle::Callout)
                .text_color(secondary)
        });
        let part = |name: &'static str| (self.id.clone(), name);
        let run = |handler: Handler| {
            move |event: &ClickEvent, window: &mut Window, cx: &mut App| handler(event, window, cx)
        };
        let verb = self.verb.map(|(label, handler)| {
            let verb = Button::secondary(part("verb"), label).boxed();
            let verb = match self.cancel {
                None => verb.begins_with(&self.focus).description(whole.clone()),
                Some(_) => verb,
            };
            verb.on_click(run(handler))
        });
        let other = self
            .other
            .map(|(label, handler)| QuietVerb::new(part("other"), label).on_click(run(handler)));
        let escape = self.cancel.as_ref().map(|(_, handler)| handler.clone());
        let cancel = self.cancel.map(|(label, handler)| {
            QuietVerb::new(part("cancel"), label)
                .keys("escape")
                .focus_handle(self.focus)
                .rings_for_any_focus()
                .description(whole.clone())
                .on_click(run(handler))
        });
        let answers = div()
            .debug_selector(|| "fp-question-answers".into())
            .flex()
            .flex_wrap()
            .items_center()
            .pt(u(dimension::SPACE_12))
            // The ring stands clear of the answer beside it.
            .gap(u(dimension::SPACE_8))
            .children(verb)
            .children(other)
            .children(cancel);
        let asks = div()
            .id(self.id.clone())
            .debug_selector(|| "fp-question".into())
            .role(Role::Group)
            .aria_label(whole)
            .when_some(escape, |this, cancel| {
                this.on_key_down(move |press: &KeyDownEvent, window, cx| {
                    let key = &press.keystroke;
                    if key.key == "escape" && !key.modifiers.modified() {
                        cx.stop_propagation();
                        // Held, it was meant for what was there before.
                        if !press.is_held {
                            cancel(&ClickEvent::default(), window, cx);
                        }
                    }
                })
            });
        let asks = spoken(asks)
            .relative()
            .flex()
            .flex_col()
            .pt(u(13.))
            .px(u(14.))
            .pb(u(dimension::SPACE_12))
            .rounded(px(RADIUS))
            .bg(colors.bg_window.hsla)
            .text_style(TextStyle::Body)
            .text_color(colors.text_primary.hsla)
            .child(prose(self.says))
            .children(compare)
            .children(more)
            .child(answers)
            // Over the box, so that neither takes room from the words.
            .child(
                div()
                    .debug_selector(|| "fp-question-edge".into())
                    .absolute()
                    .inset_0()
                    .rounded(px(RADIUS))
                    .border_1()
                    .border_color(colors.entry_line.hsla),
            );
        Unfolds::new(self.id, div().pt(u(11.)).child(asks))
    }
}
