//! The main action of an entry: one capsule, a second verb beside it, and one
//! line under it for what became of it or what it still needs.
//!
//! The capsule is the one copper surface of the window at rest. When Return
//! must not reach it yet, or when it cannot do what it says, it is calm: a
//! neutral surface without the Return key, and the line under it says why. It
//! is not grayed out, and a press still explains itself.
//!
//! The line has its room whether it says something or not, so that nothing
//! moves when it does. In a narrow entry the second verb stands under the
//! capsule, and the room is the one for both. The question before a
//! production system fits into it: its first word stands where labels do.
//! Only in the narrowest entry, which large text reaches, can its sentence
//! take a second line, and what is below moves down by it.
//!
//! The question before something is gone for good is the other way round
//! ([`MainAction::asks_first`]): it stands where the buttons were, and its
//! answers stand below it. Whoever presses twice hits the question or the way
//! out, and never the answer.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit::Live, canvas, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::keycap::{Keycap, keys_text, parse_keys};
use super::EntryShape;
use super::axis::{Hairline, line, thirds};
use super::control::{Press, QuietVerb, VerbTone, outside_ring};
use super::name::{CutValue, Fitting, tip, wrapped};
use super::nodes::{announced, spoken};
use super::prose::prose;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};
use crate::ui::ds::{ActiveTokens as _, Mode};

/// The room for one line under the capsule, in points, and between the two.
const LINE: f32 = 16.;
const LINE_TOP: f32 = dimension::SPACE_8;

/// The room under a narrow capsule: two lines, or a line and a verb.
const NARROW_ROOM: f32 = 40.;
const NARROW_TOP: f32 = dimension::SPACE_6;

/// How wide the button is in a tight entry, in points. The yes to a production
/// system, "Trotzdem in NHP 100 anmelden", is longer than the label it takes the
/// place of, and it is not cut. "Abbrechen" still fits beside it.
const TIGHT_WIDTH: f32 = 250.;

/// The line under the main action.
#[derive(IntoElement)]
pub struct StateLine {
    id: ElementId,
    kind: StateKind,
    words: SharedString,
    /// What VoiceOver reads, where that is more than the line shows.
    says: Option<SharedString>,
    question: Option<Question>,
    /// The sentence of a question alone: no sign, and as wide as its words
    /// where there is room for them.
    bare: bool,
    seen: Option<Seen>,
}

/// What a question has around its sentence.
struct Question {
    word: SharedString,
    about: SharedString,
}

/// Hears with every frame whether the line can be read in it, and how far below
/// the edge of the page it ends.
type Seen = Box<dyn Fn(bool, Pixels, &mut Window, &mut App)>;

/// Why the line is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StateKind {
    Told,
    Needs,
    Plain,
    Asks,
}

impl StateKind {
    /// Whether it begins with the sign for attention.
    fn has_sign(self) -> bool {
        matches!(self, Self::Needs | Self::Asks)
    }
}

impl StateLine {
    /// What became of the action: "Handed to SAP GUI, 10:44." VoiceOver reads
    /// it out when it comes up and when it changes, so no seconds run in it.
    pub fn told(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, StateKind::Told, words)
    }

    /// What it needs, or what to know before it runs. With the sign for
    /// attention. It stands there from the start, so it is not read out:
    /// VoiceOver has it with the action.
    pub fn needs(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, StateKind::Needs, words)
    }

    /// The same without the sign, for an entry whose notice has one already.
    pub fn plain(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, StateKind::Plain, words)
    }

    /// The question somebody has to answer before the action runs, with the
    /// same sign. It comes up after a press, so VoiceOver reads it out at
    /// once.
    pub fn asks(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, StateKind::Asks, words)
    }

    /// The question before a production system. `word` is what the sentence
    /// begins with, "Production:", and stands where labels do; `about` is the
    /// system and the user. A line that is too short cuts `about` at its end.
    /// VoiceOver reads `says` instead of the three.
    pub fn confirms(
        id: impl Into<ElementId>,
        word: impl Into<SharedString>,
        asks: impl Into<SharedString>,
        about: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        Self {
            says: Some(says.into()),
            question: Some(Question {
                word: word.into(),
                about: about.into(),
            }),
            ..Self::of(id, StateKind::Asks, asks)
        }
    }

    fn of(id: impl Into<ElementId>, kind: StateKind, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            kind,
            words: words.into(),
            says: None,
            question: None,
            bare: false,
            seen: None,
        }
    }

    fn says(&self) -> SharedString {
        self.says.clone().unwrap_or_else(|| self.words.clone())
    }

    /// Runs `seen` with every frame that has the line in it, and says whether
    /// the line is on the screen as a whole, and how far below the lower edge
    /// it ends, less than nothing where it ends above it. A page that is
    /// scrolled past it still has it.
    pub fn on_seen(mut self, seen: impl Fn(bool, Pixels, &mut Window, &mut App) + 'static) -> Self {
        self.seen = Some(Box::new(seen));
        self
    }
}

/// The sign for attention before a line.
fn sign(cx: &App) -> impl IntoElement + use<> {
    let color = cx.ds().colors.status_attention_text.hsla;
    glyph(FpIcon::StatusAttention, IconSize::Standard16)
        .flex_none()
        .text_color(color)
}

/// Tells `seen` with every frame whether what it lies over is on the screen
/// as a whole, and how far below the edge it ends.
fn watch(seen: Seen) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |line, (), window, cx| {
            let shown = window.content_mask().bounds;
            let whole = line.top() >= shown.top() && line.bottom() <= shown.bottom();
            seen(whole, line.bottom() - shown.bottom(), window, cx);
        },
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for StateLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let says = self.says();
        let signed = self.kind.has_sign() && !self.bare;
        let bare = self.bare;
        let line = div()
            .id(self.id)
            .debug_selector(|| "fp-state-line".into())
            .relative()
            .flex()
            .map(|this| {
                if bare {
                    this.min_w(px(0.))
                } else {
                    this.w_full()
                }
            })
            .min_h(u(LINE))
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(match self.kind {
                // Somebody has to read it before the next press.
                StateKind::Asks => colors.text_primary.hsla,
                _ => colors.text_secondary.hsla,
            })
            .when(signed, |this| this.child(sign(cx)))
            .child(
                div()
                    .min_w(px(0.))
                    .when(!bare, |this| this.flex_1())
                    .child(prose(self.words)),
            )
            .children(self.seen.map(watch));
        match self.kind {
            StateKind::Told => announced(line, says, Live::Polite).into_any_element(),
            StateKind::Asks => announced(line, says, Live::Assertive).into_any_element(),
            StateKind::Needs | StateKind::Plain => {
                spoken(line.role(Role::Status).aria_label(says)).into_any_element()
            }
        }
    }
}

/// The question before a production system under a capsule of `shape`: one
/// line, or two in a narrow entry, where the way out stands at the end of the
/// second. The sentence is never cut: where it is longer than its line, it
/// goes on below itself.
fn question(
    shape: EntryShape,
    mut asks: StateLine,
    Question { word, about }: Question,
    no: Option<QuietVerb>,
    cx: &App,
) -> Div {
    let colors = cx.ds().colors;
    let seen = asks.seen.take();
    // Its sign stands with the first word.
    asks.bare = true;
    let word = wrapped(word)
        .debug_selector(|| "fp-question-word".into())
        .flex_none()
        .when(!shape.stacked(), |this| this.ends_at_edge())
        .text_color(colors.status_attention_text.hsla);
    let about = div()
        .debug_selector(|| "fp-question-about".into())
        .flex()
        .flex_1()
        .min_w(px(0.))
        .text_color(colors.text_primary.hsla)
        .child(CutValue::at_end(about));
    let label = div()
        .flex()
        .flex_none()
        .items_center()
        .h(u(LINE))
        .gap(u(dimension::SPACE_4))
        .child(sign(cx))
        .child(word);
    let first = div().flex().w_full();
    let (label, first) = if shape.stacked() {
        let first = first.gap(u(dimension::SPACE_4)).child(label).child(asks);
        (None, first)
    } else {
        (Some(label), first.child(asks))
    };
    let value = if shape.narrow() {
        div()
            .flex()
            .flex_col()
            .gap(u(NARROW_ROOM - NARROW_TOP - 2. * LINE))
            .child(first)
            .child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .h(u(LINE))
                    .gap(u(dimension::SPACE_8))
                    .child(about)
                    .children(no.map(|no| {
                        // Its box is higher than the line, and its word ends
                        // where the column does.
                        div()
                            .flex_none()
                            .mr(u(-dimension::SPACE_8))
                            .child(no.ends_at_edge())
                    })),
            )
    } else {
        first.gap(u(dimension::SPACE_12)).child(about)
    };
    line(shape, label, 0., value, Hairline::None, cx)
        .relative()
        .text_style(TextStyle::Callout)
        .children(seen.map(watch))
}

/// The main action with everything that belongs to it.
#[derive(IntoElement)]
pub struct MainAction {
    press: Press,
    shape: EntryShape,
    keys: &'static str,
    short: Option<SharedString>,
    calm: bool,
    edged: bool,
    why_not: Option<SharedString>,
    alone: bool,
    last: bool,
    second: Option<QuietVerb>,
    state: Option<StateLine>,
    asks_first: bool,
}

impl MainAction {
    /// `label` says what the action does and to what: "Sign in to NHP 100".
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, label),
            shape,
            keys: "enter",
            short: None,
            calm: false,
            edged: false,
            why_not: None,
            alone: false,
            last: false,
            second: None,
            state: None,
            asks_first: false,
        }
    }

    /// The keys on the cap, a GPUI key string. Return if nothing else is set.
    pub fn keys(mut self, keys: &'static str) -> Self {
        self.keys = keys;
        self
    }

    /// Fewer words for where the label has no room. The tooltip and VoiceOver
    /// have all of it.
    pub fn short(mut self, words: impl Into<SharedString>) -> Self {
        self.short = Some(words.into());
        self
    }

    /// Return does not reach the action yet, or it cannot run. The state line
    /// has to say why.
    pub fn calm(mut self, calm: bool) -> Self {
        self.calm = calm;
        self
    }

    /// It is the answer to a question, and calm because Return must not give it.
    /// It has the edge of the two in [`Answers`](super::Answers), so that nobody
    /// takes it for a button that waits. One that cannot run has none.
    pub fn as_an_answer(mut self) -> Self {
        self.calm = true;
        self.edged = true;
        self
    }

    /// It cannot run yet, and `why` is what VoiceOver and the tooltip say
    /// about that. It is calm then.
    pub fn why_not(mut self, why: Option<impl Into<SharedString>>) -> Self {
        if let Some(why) = why {
            let why = why.into();
            self.press.description = Some(why.clone());
            self.why_not = Some(why);
            self.calm = true;
        }
        self
    }

    /// The one button of a page that has no fields: it fills the width it
    /// gets and not a part of an entry's line. It has neither a second way
    /// nor a line under it.
    pub fn alone(mut self) -> Self {
        self.alone = true;
        self
    }

    /// Nothing is ever said under it, so there is no room for that.
    pub fn last(mut self) -> Self {
        self.last = true;
        self
    }

    /// The other way to do it, or the way out of the question.
    pub fn second(mut self, verb: QuietVerb) -> Self {
        self.second = Some(verb);
        self
    }

    /// The line under the action. VoiceOver reads it with the action too.
    pub fn state(mut self, line: StateLine) -> Self {
        self.press.description = Some(line.says());
        self.state = Some(line);
        self
    }

    /// The button is the way out of `question`, which stands over it, and
    /// `for_good` is the answer that nothing takes back: a word beside the
    /// button, in the color of what is lost.
    pub fn asks_first(self, question: StateLine, for_good: QuietVerb) -> Self {
        let for_good = for_good.tone(VerbTone::Danger).description(question.says());
        Self {
            asks_first: true,
            ..self.as_an_answer().second(for_good).state(question)
        }
    }

    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.press = self.press.identified(id);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MainAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The count is there in debug builds only.
        #[cfg(debug_assertions)]
        if !self.calm {
            super::super::copper::note(window, cx);
        }
        let ds = cx.ds();
        let colors = ds.colors;
        let narrow = self.shape.narrow();
        let (surface, hover, ink) = if self.calm {
            (
                colors.bg_entry_hover.hsla,
                colors.bg_entry_hover.hsla,
                colors.text_primary.hsla,
            )
        } else {
            (
                colors.button_primary_bg.hsla,
                colors.button_primary_hover.hsla,
                colors.button_primary_text.hsla,
            )
        };
        // A neutral surface in the dark is close to the entry behind it.
        let is_dark = matches!(ds.mode, Mode::Dark | Mode::DarkHc);
        let answers = self.edged && self.why_not.is_none();
        let edge = match (answers, self.calm && is_dark) {
            (true, _) => Some(colors.border_control.hsla),
            (false, true) => Some(colors.border_separator.hsla),
            (false, false) => None,
        };
        let keys = parse_keys(self.keys);
        let label = self.press.name.clone();
        let caps = || {
            let keys = keys.iter().filter(|_| !self.calm);
            let keys = keys.map(|key| Keycap::new(key).on_accent(true));
            keys.collect::<Vec<_>>()
        };
        let capsule = div()
            .debug_selector(|| "fp-main-action".into())
            .relative()
            .flex()
            .w_full()
            .items_center()
            .justify_center()
            .h(u(dimension::HEIGHT_CAPSULE))
            .px(u(if narrow {
                dimension::SPACE_12
            } else {
                dimension::SPACE_16
            }))
            .gap(u(dimension::SPACE_12))
            .rounded_full()
            .bg(surface)
            .text_style(TextStyle::Headline)
            .text_color(ink)
            .hover(move |style| style.bg(hover))
            .map(|this| match self.short {
                // The name of a system can be longer than the capsule.
                None => this.child(CutValue::at_end(label)).children(caps()),
                Some(short) => {
                    let wording = |(at, words): (usize, SharedString)| {
                        div()
                            .debug_selector(move || format!("fp-action-words-{at}"))
                            .flex()
                            .h(u(dimension::HEIGHT_CAPSULE))
                            .items_center()
                            .gap(u(dimension::SPACE_12))
                            .whitespace_nowrap()
                            .child(words)
                            .children(caps())
                    };
                    let wordings = [label.clone(), short].into_iter().enumerate().map(wording);
                    let height = u(dimension::HEIGHT_CAPSULE);
                    this.child(Fitting::of(wordings, label, height).in_the_middle())
                }
            })
            .when_some(edge, |this, edge| {
                this.child(
                    div()
                        .debug_selector(|| "fp-action-edge".into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_full()
                        .border_1()
                        .border_color(edge),
                )
            });
        let (capsule, ringed) = self.press.make(capsule, window, cx);
        let second = self.second.map(|second| second.in_shape(self.shape));
        let calm = self.calm;
        let capsule = spoken(
            capsule
                .active(|style| style.opacity(PRESSED_OPACITY))
                .when(!calm, |this| this.aria_keyshortcuts(keys_text(&keys)))
                .when_some(self.why_not, |this, why| this.tooltip(tip(why))),
        )
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, None)));
        if self.alone {
            return div().w_full().child(capsule);
        }
        let shape = self.shape;
        if self.last {
            // Under two answers, which have all of a narrow entry.
            return if narrow {
                div().w_full().child(capsule)
            } else {
                let button = in_its_width(shape, capsule, None);
                line(shape, None, 0., button, Hairline::None, cx)
            };
        }
        let mut state = self.state;
        let hangs = |value: Div| line(shape, None, 0., value, Hairline::None, cx);
        if self.asks_first {
            // The question and both answers are read together.
            let seen = state.as_mut().and_then(|state| state.seen.take());
            let for_good =
                second.map(|verb| div().debug_selector(|| "fp-for-good".into()).child(verb));
            // As high as the buttons that asked, so none of them is under the
            // pointer still.
            let question = div()
                .flex()
                .items_center()
                .min_h(u(dimension::HEIGHT_CAPSULE))
                .children(state);
            let answers = if narrow {
                let for_good = for_good.map(|verb| {
                    let verb = verb.mt(u(dimension::SPACE_8)).ml(u(-dimension::SPACE_8));
                    div().flex().child(verb)
                });
                div().child(capsule).children(for_good)
            } else {
                let for_good = for_good.map(IntoElement::into_any_element);
                in_its_width(shape, capsule, for_good)
            };
            return div()
                .debug_selector(|| "fp-action-room".into())
                .relative()
                // The answers stand apart from what is on the page below.
                .pb(u(dimension::SPACE_12))
                .child(hangs(question))
                .child(hangs(answers.mt(u(dimension::SPACE_8))))
                .children(seen.map(watch));
        }
        let asked = state.as_mut().and_then(|state| state.question.take());
        let room = |points: f32| {
            div()
                .debug_selector(|| "fp-action-room".into())
                .min_h(u(points))
        };
        if !narrow {
            let under = match (state, asked) {
                (Some(asks), Some(asked)) => question(shape, asks, asked, None, cx),
                (state, _) => hangs(div().children(state)),
            };
            let second = second.map(|verb| {
                div()
                    .debug_selector(|| "fp-second-verb".into())
                    .flex()
                    .min_w(px(0.))
                    .child(verb)
                    .into_any_element()
            });
            let row = in_its_width(shape, capsule, second);
            return div()
                .child(hangs(row))
                .child(room(LINE_TOP + LINE).pt(u(LINE_TOP)).child(under));
        }
        let under = match (state, asked) {
            (Some(asks), Some(asked)) => {
                let asks = question(shape, asks, asked, second, cx);
                div().pt(u(NARROW_TOP)).child(asks)
            }
            (state, _) => {
                // What became of the action comes up later, and the verb
                // stays where it is. Anything else is read before the verb.
                let last = state
                    .as_ref()
                    .is_some_and(|state| state.kind == StateKind::Told);
                let verb = second.map(|second| {
                    let verb = div()
                        .debug_selector(|| "fp-second-verb".into())
                        .flex()
                        .min_w(px(0.))
                        .child(second);
                    div()
                        .flex()
                        .mt(u(dimension::SPACE_4))
                        .ml(u(-dimension::SPACE_8))
                        .child(verb)
                });
                let state = state.map(|state| div().pt(u(NARROW_TOP)).child(state));
                let parts = if last { [verb, state] } else { [state, verb] };
                hangs(
                    div()
                        .flex()
                        .flex_col()
                        .children(parts.into_iter().flatten()),
                )
            }
        };
        div()
            .child(hangs(div().child(capsule)))
            .child(room(NARROW_ROOM).child(under))
    }
}

/// The button as wide as it is in an entry that is not narrow, with the verb
/// beside it.
pub(in crate::ui::ds::components) fn in_its_width(
    shape: EntryShape,
    button: impl IntoElement,
    verb: Option<AnyElement>,
) -> Div {
    thirds(button, verb, shape.tight().then_some(TIGHT_WIDTH))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;
    use crate::ui::ds::tokens::LIGHT;

    fn action(calm: bool) -> MainAction {
        MainAction::new("act", EntryShape::default(), "Sign in to NHP 100")
            .calm(calm)
            .second(
                QuietVerb::new("type", "Type in")
                    .keys("shift-enter")
                    .on_click(|_, _, _| {}),
            )
    }

    /// The button says what it does and why not or what then, from the line
    /// under it. A calm one has no key.
    #[gpui::test]
    fn the_button_has_the_line_under_it_as_its_description(cx: &mut TestAppContext) {
        for (calm, keys) in [(false, "\u{23ce}"), (true, "")] {
            let said = heard::of(cx, move |_, _| {
                action(calm)
                    .state(StateLine::needs("why", "SAP GUI is missing."))
                    .into_any_element()
            });
            let button = said
                .iter()
                .find(|node| node.name == "Sign in to NHP 100")
                .expect("the button");
            assert_eq!(button.role, Role::Button);
            assert_eq!(button.description, "SAP GUI is missing.");
            assert_eq!(button.keys, keys);
        }
    }

    /// What became of the action is read out politely and its question at
    /// once. What it still needs stands there from the start and is not.
    #[gpui::test]
    fn the_line_under_the_button_is_read_out_when_it_comes_up(cx: &mut TestAppContext) {
        type State = fn() -> StateLine;
        let lines: [(State, Option<(&str, Live)>); 4] = [
            (
                || StateLine::told("line", "Handed over, 10:44."),
                Some(("Handed over, 10:44.", Live::Polite)),
            ),
            (
                || StateLine::asks("line", "Sign in to production?"),
                Some(("Sign in to production?", Live::Assertive)),
            ),
            (|| StateLine::needs("line", "SAP GUI is missing."), None),
            (|| StateLine::plain("line", "Takes the new password."), None),
        ];
        for (state, read) in lines {
            let said = heard::of(cx, move |_, _| {
                action(false).state(state()).into_any_element()
            });
            assert_eq!(heard::read_out(&said), Vec::from_iter(read));
        }
    }

    /// What cannot be taken back is asked where the buttons were, and the
    /// answers are below that. The verb that asked had its place in the row of
    /// the button or, in a narrow entry, right under it: there is the question
    /// now, or the way out.
    #[gpui::test]
    fn a_second_press_never_reaches_the_answer(cx: &mut TestAppContext) {
        for step in [
            EntryStep::Full,
            EntryStep::NoCopiedDots,
            EntryStep::Narrow,
            EntryStep::Stacked,
        ] {
            let shape = EntryShape::of(step);
            let page = |asks: bool| {
                move || {
                    if asks {
                        MainAction::new("no", shape, "Cancel").asks_first(
                            StateLine::asks("asks", "Delete “Bank” for good?"),
                            QuietVerb::new("yes", "Delete for good").on_click(|_, _, _| {}),
                        )
                    } else {
                        MainAction::new("back", shape, "Restore")
                            .second(QuietVerb::new("ask", "Delete for good").on_click(|_, _, _| {}))
                    }
                }
            };
            let mut drawn = |asks: bool, parts: &[&'static str]| {
                let page = page(asks);
                let cx = probe::window(cx, move |_, _| {
                    div().w(px(520.)).child(page()).into_any_element()
                });
                let found = parts.iter().map(|part| cx.debug_bounds(part).expect(part));
                found.collect::<Vec<_>>()
            };
            let before = drawn(false, &["fp-main-action", "fp-quiet-verb"]);
            let now = drawn(true, &["fp-main-action", "fp-for-good", "fp-state-line"]);
            let [cancel, for_good, question] = now[..] else {
                panic!("three parts");
            };
            assert!(
                question.bottom() <= cancel.top(),
                "{step:?}: it is read first"
            );
            for button in before {
                assert!(!for_good.intersects(&button), "{step:?}: {for_good:?}");
            }
            assert!(!for_good.intersects(&cancel), "{step:?}: {for_good:?}");
        }
    }

    /// The answer that nothing takes back is in the color of what is lost, and
    /// the way out has the edge. VoiceOver reads the question once, at once,
    /// and with either answer.
    #[gpui::test]
    fn what_cannot_be_taken_back_looks_like_it(cx: &mut TestAppContext) {
        const ASKS: &str = "Delete “Bank” for good?";
        let page = || {
            MainAction::new("no", EntryShape::default(), "Cancel").asks_first(
                StateLine::asks("asks", ASKS),
                QuietVerb::new("yes", "Delete for good").on_click(|_, _, _| {}),
            )
        };
        let window = probe::window(cx, move |_, _| {
            div().underline().child(page()).into_any_element()
        });
        let edge = window.debug_bounds("fp-action-edge");
        assert!(edge.is_some());
        assert_eq!(edge, window.debug_bounds("fp-main-action"));
        let red = LIGHT.status_danger_text.hsla;
        let lines = probe::painted_lines(window);
        let of_it = lines.iter().filter(|(_, color)| *color == red).count();
        assert_eq!(of_it, 1, "one of the two: {lines:?}");

        let said = heard::of(cx, move |_, _| page().into_any_element());
        assert_eq!(heard::read_out(&said), [(ASKS, Live::Assertive)]);
        for name in ["Cancel", "Delete for good"] {
            let button = said.iter().find(|node| node.name == name).expect(name);
            assert_eq!(button.description, ASKS, "{name}");
            assert_eq!(button.keys, "", "{name}: Return is no answer");
        }
    }

    /// A question is read before the next press, so it has the ink of a text.
    /// Its answer has an edge. A calm button without a question has none, and
    /// neither has an answer that nobody can give now.
    #[gpui::test]
    fn a_question_and_its_answer_stand_out(cx: &mut TestAppContext) {
        type State = fn() -> StateLine;
        let quiet = LIGHT.text_secondary.hsla;
        let lines: [(State, gpui::Hsla); 4] = [
            (|| StateLine::asks("line", "?"), LIGHT.text_primary.hsla),
            (|| StateLine::told("line", "?"), quiet),
            (|| StateLine::needs("line", "?"), quiet),
            (|| StateLine::plain("line", "?"), quiet),
        ];
        for (at, (state, ink)) in lines.into_iter().enumerate() {
            let cx = probe::window(cx, move |_, _| {
                div().underline().child(state()).into_any_element()
            });
            let lines = probe::painted_lines(cx);
            assert!(!lines.is_empty(), "{at}");
            assert!(lines.iter().all(|(_, color)| *color == ink), "{at}");
        }
        for (answers, waits) in [(false, false), (true, false), (true, true), (false, true)] {
            let cx = probe::window(cx, move |_, _| {
                let button = action(true).why_not(waits.then_some("Not yet."));
                let button = match answers {
                    true => button.as_an_answer(),
                    false => button,
                };
                button.into_any_element()
            });
            let has_an_edge = answers && !waits;
            let edge = cx.debug_bounds("fp-action-edge");
            assert_eq!(edge.is_some(), has_an_edge);
            let line = LIGHT.border_control.hsla;
            let quads = cx.update(|window, _| window.painted_quads());
            let drawn = quads.iter().any(|quad| quad.border_color == line);
            assert_eq!(drawn, has_an_edge);
        }
    }

    /// The main action is the one copper surface of a window, and none while
    /// it cannot be used.
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn only_an_action_that_can_run_is_copper(cx: &mut TestAppContext) {
        for (calm, surfaces) in [(false, 1), (true, 0)] {
            let cx = probe::window(cx, move |_, _| action(calm).into_any_element());
            assert_eq!(
                cx.update(|window, cx| super::super::super::copper::surfaces(window, cx)),
                surfaces
            );
        }
    }

    /// The letters of a test are wider than those of a window, so the
    /// sentences here are shorter than the ones they stand for.
    fn confirms() -> StateLine {
        StateLine::confirms(
            "asks",
            "Produktion:",
            "noch einmal \u{23ce} drücken",
            "NHP 100 als maria.magdalena.weissenberger@nordhafen.example",
            "Du meldest dich in einem Produktivsystem an.",
        )
    }

    /// `action` in an entry `width` points wide.
    fn drawn(
        cx: &mut TestAppContext,
        width: f32,
        action: fn(EntryShape) -> MainAction,
    ) -> &mut gpui::VisualTestContext {
        probe::window(cx, move |_, _| {
            let shape = EntryShape::for_width(px(width), px(13.));
            div()
                .flex()
                .flex_col()
                .w(u(width - 2. * shape.margin()))
                .child(div().debug_selector(|| "whole".into()).child(action(shape)))
                .into_any_element()
        })
    }

    /// The question before production, and what became of the action, have
    /// their room at rest too: nothing moves when they appear, at any width.
    #[gpui::test]
    fn what_stands_under_the_button_moves_nothing(cx: &mut TestAppContext) {
        const HANDED_OVER: &str = "An SAP GUI übergeben, 10:44. Startdatei in 30 s gelöscht.";
        fn sign_in(shape: EntryShape) -> MainAction {
            MainAction::new("act", shape, "In NHP 100 anmelden")
        }
        let states: [fn(EntryShape) -> MainAction; 3] = [
            sign_in,
            |shape| sign_in(shape).state(StateLine::told("told", HANDED_OVER)),
            |shape| {
                sign_in(shape)
                    .state(confirms())
                    .second(QuietVerb::new("no", "Abbrechen"))
            },
        ];
        for width in [312., 340., 360., 520., 521., 600., 628., 700.] {
            let [rest, told, asks] = states.map(|state| {
                let cx = drawn(cx, width, state);
                cx.debug_bounds("whole").expect("the action").size.height
            });
            assert_eq!(rest, asks, "{width}");
            // Just above the border one line is a little short for this one.
            if width <= 520. || width >= 600. {
                assert_eq!(rest, told, "{width}");
            }
        }
    }

    /// Just above the border to the narrow entry two thirds are not enough for
    /// the yes. The button is wider there, at rest too, and gives some of its
    /// width to a verb with long words.
    #[gpui::test]
    fn the_button_has_room_for_the_yes(cx: &mut TestAppContext) {
        let width = 521.;
        let mut of = |action: fn(EntryShape) -> MainAction| {
            let cx = drawn(cx, width, action);
            let whole = cx.debug_bounds("whole").expect("the action");
            let button = cx.debug_bounds("fp-main-action").expect("the button");
            (button.size.width, whole.right() - button.left())
        };
        fn sign_in(shape: EntryShape) -> MainAction {
            MainAction::new("act", shape, "Anmelden")
        }
        let (rest, room) = of(sign_in);
        let (asks, _) = of(|shape| sign_in(shape).second(QuietVerb::new("no", "Nein")));
        let (crowded, _) = of(|shape| {
            sign_in(shape).second(QuietVerb::new("no", "Im Browser öffnen und dort eintippen"))
        });
        // A test draws text of 16 pixels, and a point is a thirteenth of it.
        let points = |points: f32| px(points * 16. / 13.);
        let share = room * (2. / 3.) - points(dimension::SPACE_16);
        assert!(share + points(20.) < rest, "{share:?} {rest:?}");
        assert_eq!(rest, asks);
        assert!((rest - points(TIGHT_WIDTH)).abs() < px(1.), "{rest:?}");
        assert!(crowded < share, "{crowded:?} {share:?}");
        assert!(crowded > room / 2., "{crowded:?} {room:?}");
    }

    /// Where the label has no room there are fewer words, in the middle of the
    /// button like the label. VoiceOver reads the label.
    #[gpui::test]
    fn a_long_label_has_fewer_words(cx: &mut TestAppContext) {
        const LONG: &str = "Weiter mit Eigentümergemeinschaft Hafenstraße";
        fn goes_on(shape: EntryShape) -> MainAction {
            MainAction::new("act", shape, LONG).short("Weiter")
        }
        for (width, shown) in [(312., 1), (1200., 0)] {
            let cx = drawn(cx, width, goes_on);
            let words = ["fp-action-words-0", "fp-action-words-1"];
            let words = words.map(|words| cx.debug_bounds(words));
            assert!(words[1 - shown].is_none(), "{width}");
            let words = words[shown].expect("the words");
            let button = cx.debug_bounds("fp-main-action").expect("the button");
            let off = words.center().x - button.center().x;
            assert!(off.abs() < px(1.), "{width}: {off:?}");
            assert!(words.left() > button.left(), "{width}");
        }
        let said = heard::of(cx, |_, _| goes_on(EntryShape::default()).into_any_element());
        assert_eq!(heard::names(&said), [LONG]);
    }

    /// The first word of the question stands where labels do, its sentence
    /// is there as a whole, and a long user name ends before the way out.
    #[gpui::test]
    fn the_question_has_its_room(cx: &mut TestAppContext) {
        for width in [312., 340., 360., 520., 521., 600., 628., 700.] {
            let cx = drawn(cx, width, |shape| {
                MainAction::new("act", shape, "Trotzdem in NHP 100 anmelden")
                    .state(confirms())
                    .second(QuietVerb::new("no", "Abbrechen"))
            });
            let of = |cx: &mut gpui::VisualTestContext, name: &'static str| {
                cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}"))
            };
            let whole = of(cx, "whole");
            let button = of(cx, "fp-main-action");
            let word = of(cx, "fp-question-word");
            let line = of(cx, "fp-state-line");
            let about = of(cx, "fp-question-about");
            let no = of(cx, "fp-quiet-verb");
            assert!(word.left() >= whole.left(), "{width}: {word:?}");
            assert!(word.right() < line.left(), "{width}: {word:?} {line:?}");
            assert!(word.top() >= button.bottom(), "{width}: {word:?}");
            assert!(line.size.height < px(LINE * 1.5), "{width}: {line:?}");
            assert!(about.right() <= whole.right(), "{width}: {about:?}");
            if EntryShape::for_width(px(width), px(13.)).narrow() {
                assert!(about.top() >= line.bottom(), "{width}");
                assert!(about.right() <= no.left(), "{width}: {about:?} {no:?}");
                assert!(no.top() >= button.bottom(), "{width}");
            } else {
                assert!(about.left() >= line.right(), "{width}: {about:?}");
                assert!(about.size.width > px(60.), "{width}: {about:?}");
            }
        }
    }

    /// VoiceOver hears the question in one piece, with whose system it is.
    #[gpui::test]
    fn the_question_is_read_out_whole(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            action(false).state(confirms()).into_any_element()
        });
        let whole = "Du meldest dich in einem Produktivsystem an.";
        assert_eq!(heard::read_out(&said), [(whole, Live::Assertive)]);
        assert!(
            !heard::names(&said)
                .iter()
                .any(|name| name.contains("noch einmal"))
        );
        let button = said.iter().find(|node| node.role == Role::Button);
        assert_eq!(button.expect("the button").description, whole);
    }

    /// A label that is longer than the button is cut, and a tooltip has all of
    /// it: the name of the system is at its end. The second verb stays in its
    /// place beside or under the button, however long it is.
    #[gpui::test]
    fn long_words_stay_in_the_button_and_beside_it(cx: &mut TestAppContext) {
        let long = "Bei Produktionssystem Buchhaltung Nordhafen AG anmelden";
        for width in [320., 350., 521., 551., 601., 644.] {
            for (label, second, tips) in [
                ("Anmelden", "Eintippen", false),
                (long, "Im Browser öffnen und dort eintippen", true),
            ] {
                let shape = EntryShape::for_width(px(width), px(13.));
                let cx = probe::window(cx, move |_, _| {
                    let second = QuietVerb::new("type", second).keys("shift-enter");
                    let action = MainAction::new("act", shape, label).second(second);
                    div()
                        .debug_selector(|| "whole".into())
                        .w(u(width - 2. * shape.margin()))
                        .child(action)
                        .into_any_element()
                });
                let whole = cx.debug_bounds("whole").expect("the action");
                let button = cx.debug_bounds("fp-main-action").expect("the button");
                let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
                assert!(verb.right() <= whole.right() + px(0.5), "{width}: {verb:?}");
                assert!(!verb.intersects(&button), "{width}: {verb:?} {button:?}");
                let tip = heard::tooltip_at(cx, button.center());
                assert_eq!(tip.is_some(), tips, "{width}, {label}");
            }
        }
    }

    #[gpui::test]
    fn the_ring_and_a_click(cx: &mut TestAppContext) {
        let clicks = Rc::new(Cell::new(0));
        let count = clicks.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            div()
                .p(px(20.))
                .w(px(580.))
                .child(action(false).on_click(move |_, _, _| count.set(count.get() + 1)))
                .into_any_element()
        });
        let button = probe::assert_keyboard_focus_ring(cx, "fp-main-action");
        let before = clicks.get();
        cx.simulate_click(button.center(), Modifiers::default());
        assert_eq!(clicks.get(), before + 1);
    }
    /// What the action needs and what it asks begin with the sign for
    /// attention. A plain line has none: the notice over it has one.
    #[test]
    fn a_plain_line_has_no_sign() {
        let signs = [
            StateLine::told("line", "Handed over."),
            StateLine::plain("line", "Takes the new password."),
            StateLine::needs("line", "SAP GUI is missing."),
            StateLine::asks("line", "Sign in?"),
        ]
        .map(|line| line.kind.has_sign());
        assert_eq!(signs, [false, false, true, true]);
    }
}
