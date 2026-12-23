//! The main action of an entry: one capsule, a second verb beside it, and one
//! line under it for what became of it or what it still needs.
//!
//! The capsule is the one copper surface of the window at rest. When Return
//! must not reach it yet, or when it cannot do what it says, it is calm: a
//! neutral surface without the Return key, and the line under it says why. It
//! is not grayed out, and a press still explains itself.
//!
//! The line has its room whether it says something or not, so that nothing
//! moves when it does. Only a narrow entry, where the second verb stands
//! under the capsule, gives the room up.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit::Live, canvas, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::keycap::{Keycap, keys_text, parse_keys};
use super::EntryShape;
use super::axis::{Hairline, line, thirds};
use super::control::{Press, QuietVerb, outside_ring};
use super::name::CutValue;
use super::nodes::{announced, spoken};
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};
use crate::ui::ds::{ActiveTokens as _, Mode};

/// The line under the main action.
#[derive(IntoElement)]
pub struct StateLine {
    id: ElementId,
    kind: StateKind,
    words: SharedString,
    seen: Option<Seen>,
}

/// Hears with every frame whether the line can be read in it.
type Seen = Box<dyn Fn(bool, &mut Window, &mut App)>;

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

    fn of(id: impl Into<ElementId>, kind: StateKind, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            kind,
            words: words.into(),
            seen: None,
        }
    }

    /// Runs `seen` with every frame that has the line in it, and says whether
    /// the line is on the screen as a whole. A page that is scrolled past it
    /// still has it.
    pub fn on_seen(mut self, seen: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.seen = Some(Box::new(seen));
        self
    }
}

impl RenderOnce for StateLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let line = div()
            .id(self.id)
            .debug_selector(|| "fp-state-line".into())
            .relative()
            .flex()
            .w_full()
            .min_h(u(16.))
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(colors.text_secondary.hsla)
            .when(self.kind.has_sign(), |this| {
                let sign = glyph(FpIcon::StatusAttention, IconSize::Standard16);
                this.child(sign.text_color(colors.status_attention_text.hsla))
            })
            .child(div().flex_1().min_w(px(0.)).child(self.words.clone()))
            .children(self.seen.map(|seen| {
                canvas(
                    |_, _, _| {},
                    move |line, (), window, cx| {
                        let shown = window.content_mask().bounds;
                        let whole = line.top() >= shown.top() && line.bottom() <= shown.bottom();
                        seen(whole, window, cx);
                    },
                )
                .absolute()
                .inset_0()
            }));
        match self.kind {
            StateKind::Told => announced(line, self.words, Live::Polite).into_any_element(),
            StateKind::Asks => announced(line, self.words, Live::Assertive).into_any_element(),
            StateKind::Needs | StateKind::Plain => {
                spoken(line.role(Role::Status).aria_label(self.words)).into_any_element()
            }
        }
    }
}

/// The main action with everything that belongs to it.
#[derive(IntoElement)]
pub struct MainAction {
    press: Press,
    shape: EntryShape,
    keys: &'static str,
    calm: bool,
    alone: bool,
    second: Option<QuietVerb>,
    state: Option<AnyElement>,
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
            calm: false,
            alone: false,
            second: None,
            state: None,
        }
    }

    /// The keys on the cap, a GPUI key string. Return if nothing else is set.
    pub fn keys(mut self, keys: &'static str) -> Self {
        self.keys = keys;
        self
    }

    /// Return does not reach the action yet, or it cannot run. The state line
    /// has to say why.
    pub fn calm(mut self, calm: bool) -> Self {
        self.calm = calm;
        self
    }

    /// The one button of a page that has no fields: it fills the width it
    /// gets and not a part of an entry's line. It has neither a second way
    /// nor a line under it.
    pub fn alone(mut self) -> Self {
        self.alone = true;
        self
    }

    /// The other way to do it, or the way out of the question.
    pub fn second(mut self, verb: QuietVerb) -> Self {
        self.second = Some(verb);
        self
    }

    /// The line under the action. VoiceOver reads it with the action too.
    pub fn state(mut self, line: StateLine) -> Self {
        self.press.description = Some(line.words.clone());
        self.state = Some(line.into_any_element());
        self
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
        let edged = self.calm && matches!(ds.mode, Mode::Dark | Mode::DarkHc);
        let keys = parse_keys(self.keys);
        let label = self.press.name.clone();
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
            // The name of a system can be longer than the capsule.
            .child(CutValue::at_end(label))
            .when(!self.calm, |this| {
                this.children(keys.iter().map(|key| Keycap::new(key).on_accent(true)))
            })
            .when(edged, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_full()
                        .border_1()
                        .border_color(colors.border_separator.hsla),
                )
            });
        let (capsule, ringed) = self.press.make(capsule, window, cx);
        let second = self.second.map(|second| second.in_shape(self.shape));
        let calm = self.calm;
        let capsule = spoken(
            capsule
                .active(|style| style.opacity(PRESSED_OPACITY))
                .when(!calm, |this| this.aria_keyshortcuts(keys_text(&keys))),
        )
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, None)));
        if self.alone {
            return div().w_full().child(capsule);
        }
        let value = if narrow {
            div()
                .flex()
                .flex_col()
                .child(capsule)
                .children(second.map(|second| {
                    div()
                        .flex()
                        .mt(u(dimension::SPACE_4))
                        .ml(u(-dimension::SPACE_8))
                        .child(second)
                }))
                .children(
                    self.state
                        .map(|state| div().py(u(dimension::SPACE_6)).child(state)),
                )
        } else {
            div()
                .child(thirds(capsule, second.map(IntoElement::into_any_element)))
                .child(
                    div()
                        .min_h(u(16.))
                        .mt(u(dimension::SPACE_8))
                        .children(self.state),
                )
        };
        div().child(line(self.shape, None, 0., value, Hairline::None, cx))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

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

    /// The line under the button has its room at rest too, so that nothing
    /// moves when it appears.
    #[gpui::test]
    fn the_state_line_moves_nothing(cx: &mut TestAppContext) {
        let mut heights = [false, true].map(|told| {
            let cx = probe::window(cx, move |_, _| {
                let action = action(false);
                let action = if told {
                    action.state(StateLine::told("told", "Handed over."))
                } else {
                    action
                };
                div()
                    .w(px(580.))
                    .child(div().debug_selector(|| "whole".into()).child(action))
                    .into_any_element()
            });
            cx.debug_bounds("whole").expect("the action").size.height
        });
        heights.sort_by(|a, b| a.partial_cmp(b).expect("a height"));
        assert_eq!(heights[0], heights[1]);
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
