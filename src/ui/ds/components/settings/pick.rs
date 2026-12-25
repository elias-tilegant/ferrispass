//! One of several values: a word on a small field, and the list under it.
//!
//! The list keeps to itself whether it is open and where its mark is. It hangs
//! over the page and stays inside the window, wherever its word stands.

use std::rc::Rc;

use gpui::{
    Anchor, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, anchored, deferred, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::main_window::{
    DropList, DropRow, Hands, Press, Sign, Speaks, Typed, cover, ring_instead_of_edge, spoken,
    width_of,
};
use super::choices::ChooseHandler;
use super::described;
use super::row::OptionControl;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// Between the field and its list, in points.
const UNDER: f32 = dimension::SPACE_4;

/// What a row of the list has beside its words, in points: the check, and
/// the space around both.
const BESIDE: f32 = 2. * dimension::SPACE_6 + dimension::SPACE_8 + 16. + 10. + dimension::SPACE_12;

/// The list of a pick.
struct Opened {
    /// The row with the mark, while the list is open.
    mark: Option<usize>,
    list: FocusHandle,
}

/// A value to choose from a list.
#[derive(IntoElement)]
pub struct Pick {
    press: Press,
    named: bool,
    labels: Vec<SharedString>,
    chosen: usize,
    ringed: bool,
    /// The list hangs from its left edge, as under a word in a sentence.
    from_the_left: bool,
    on_choose: Option<ChooseHandler>,
}

impl Pick {
    /// `labels` in their order, and the place of the one that holds.
    pub fn new(
        id: impl Into<ElementId>,
        labels: impl IntoIterator<Item = SharedString>,
        chosen: usize,
    ) -> Self {
        let labels: Vec<_> = labels.into_iter().collect();
        // Its row gives it a name; until then it has the value.
        let name = labels.get(chosen).cloned().expect("one of them holds");
        Self {
            press: Press::new(id, name).acts_as(Role::ComboBox),
            named: false,
            labels,
            chosen,
            ringed: false,
            from_the_left: false,
            on_choose: None,
        }
    }

    /// What is chosen here, where the row does not say it: "Time until
    /// locking" for a word in a sentence.
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.press.name = name.into();
        self.named = true;
        self
    }

    /// See [`Toggle::focus_handle`](super::Toggle::focus_handle).
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.press = self.press.identified(id);
        self
    }

    /// Runs with the place of the value somebody takes, also when that holds
    /// already. Without it the pick is off.
    pub fn on_choose(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Rc::new(handler));
        self
    }
}

impl OptionControl for Pick {
    const LINE: f32 = dimension::HEIGHT_CONTROL;

    fn called(mut self, name: &SharedString, about: Option<&SharedString>) -> Self {
        if !self.named {
            self.press.name = name.clone();
        }
        self.press.description = about.cloned();
        self
    }
}

impl RenderOnce for Pick {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let mut press = self.press;
        let (id, name) = (press.id.clone(), press.name.clone());
        let word = press.focus_or_own(window, cx);
        let opened = window.use_keyed_state((id.clone(), "list"), cx, |_, cx| Opened {
            mark: None,
            list: cx.focus_handle(),
        });
        let (mark, list) = opened.read_with(cx, |opened, _| (opened.mark, opened.list.clone()));
        let works = self.on_choose.is_some();
        press.description = described(press.description.take(), works);
        // Switched off, it closes for good: a list that comes back by itself
        // would lie over the page without the focus.
        if !works && mark.is_some() {
            opened.update(cx, |opened, _| opened.mark = None);
            if list.is_focused(window) {
                window.focus(&word, cx);
            }
        }
        let last = self.labels.len() - 1;
        let mark = mark.filter(|_| works).map(|at| at.min(last));
        let chosen = self.chosen;
        let open = {
            let (opened, list) = (opened.clone(), list.clone());
            move |window: &mut Window, cx: &mut App| {
                opened.update(cx, |opened, cx| {
                    opened.mark = Some(chosen);
                    cx.notify();
                });
                window.focus(&list, cx);
            }
        };
        press.handler = works.then(|| {
            let open = open.clone();
            Rc::new(move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| open(window, cx))
                as super::super::button::ClickHandler
        });
        let hover = colors.bg_entry_hover.hsla;
        let ink = if works {
            colors.text_primary.hsla
        } else {
            colors.text_tertiary.hsla
        };
        let field = div()
            .debug_selector(|| "fp-pick".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(u(dimension::HEIGHT_CONTROL))
            .pl(u(10.))
            .pr(u(7.))
            .gap(u(dimension::SPACE_6))
            .rounded(px(dimension::RADIUS_MD))
            .border_1()
            .border_color(colors.border_control.hsla)
            .bg(if mark.is_some() {
                hover
            } else {
                colors.bg_entry.hsla
            })
            .when(works, |this| this.hover(move |style| style.bg(hover)))
            .whitespace_nowrap()
            .text_style(TextStyle::Body)
            .font_weight(MEDIUM)
            .text_color(ink)
            .child(self.labels[chosen].clone())
            .child(
                glyph(FpIcon::ChevronDown, IconSize::Chip12)
                    .flex_none()
                    .text_color(colors.text_secondary.hsla),
            );
        let (field, ringed) = press.make(field, window, cx);
        let field = spoken(
            field
                .aria_value(self.labels[chosen].clone())
                .aria_expanded(mark.is_some()),
        )
        .when(works, |this| {
            this.active(|style| style.opacity(PRESSED_OPACITY))
                // The key that took a row of the list may still be down. The
                // word has the focus again, and would open when it comes up.
                .capture_key_down(|press, _, cx| {
                    let key = press.keystroke.key.as_str();
                    if press.is_held && matches!(key, "enter" | "space") {
                        cx.stop_propagation();
                    }
                })
                .on_key_down(move |press: &KeyDownEvent, window, cx| {
                    let key = &press.keystroke;
                    if matches!(key.key.as_str(), "up" | "down") && !key.modifiers.modified() {
                        cx.stop_propagation();
                        if !press.is_held {
                            open(window, cx);
                        }
                    }
                })
        })
        .children(
            (ringed || self.ringed)
                .then(|| ring_instead_of_edge(colors.focus_ring.hsla, dimension::RADIUS_MD)),
        );
        let hangs = mark.map(|at| {
            let close = {
                let (opened, list) = (opened.clone(), list.clone());
                move |window: &mut Window, cx: &mut App| {
                    opened.update(cx, |opened, cx| {
                        opened.mark = None;
                        cx.notify();
                    });
                    // Unless somebody is at something else by now.
                    if list.is_focused(window) {
                        window.focus(&word, cx);
                    }
                }
            };
            let goes = opened.clone();
            let closes = close.clone();
            let choose = self.on_choose.clone();
            let hands = Hands {
                on_move: Some(Rc::new(move |to, _, cx| {
                    goes.update(cx, |opened, cx| {
                        opened.mark = Some(to);
                        cx.notify();
                    })
                })),
                on_pick: Some(Rc::new(move |at, window, cx| {
                    closes(window, cx);
                    if let Some(choose) = choose.clone() {
                        choose(at, window, cx);
                    }
                })),
                on_close: Some(Rc::new(close)),
            };
            let widest = self
                .labels
                .iter()
                .map(|label| {
                    let weight = TextStyle::Headline.weight();
                    width_of(label, TextStyle::Body, weight, window)
                })
                .fold(0., f32::max);
            let rows = self.labels.iter().enumerate().map(|(place, label)| {
                DropRow::new(Sign::Check, label.clone()).chosen(place == chosen)
            });
            let list = DropList {
                id: (id, "rows").into(),
                name,
                width: widest + BESIDE,
                style: TextStyle::Body,
                rows: rows.collect(),
                at,
                typed: Typed::Letters,
                speaks: Speaks::Menu,
                focus: Some(list),
                hands,
                room: None,
            }
            .build(window, cx);
            let (side, corner) = if self.from_the_left {
                (div().left_0(), Anchor::TopLeft)
            } else {
                (div().right_0(), Anchor::TopRight)
            };
            let margin = px(dimension::SPACE_8);
            side.absolute()
                .top(u(dimension::HEIGHT_CONTROL + UNDER))
                .child(
                    deferred(
                        anchored()
                            .anchor(corner)
                            .snap_to_window_with_margin(margin)
                            .child(list),
                    )
                    .with_priority(1),
                )
        });
        let covered = hangs.is_some();
        div()
            .relative()
            .flex_none()
            .child(field)
            .children(covered.then(cover))
            .children(hangs)
    }
}

/// A part of a sentence.
enum Part {
    Words(SharedString),
    Pick(Pick),
}

/// A sentence with words to choose in it: "After 4 minutes without input in
/// FerrisPass". It goes to the next line where it has to.
#[derive(IntoElement, Default)]
pub struct PickSentence {
    parts: Vec<Part>,
}

impl PickSentence {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn words(mut self, words: impl Into<SharedString>) -> Self {
        self.parts.push(Part::Words(words.into()));
        self
    }

    /// A word to choose. It needs a [`Pick::name`], since the sentence is in
    /// pieces for VoiceOver.
    pub fn pick(mut self, mut pick: Pick) -> Self {
        assert!(pick.named, "a pick in a sentence needs a name");
        pick.from_the_left = true;
        self.parts.push(Part::Pick(pick));
        self
    }
}

impl RenderOnce for PickSentence {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .debug_selector(|| "fp-pick-sentence".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .children(self.parts.into_iter().map(|part| match part {
                Part::Words(words) => div().child(words).into_any_element(),
                Part::Pick(pick) => pick.into_any_element(),
            }))
    }
}
