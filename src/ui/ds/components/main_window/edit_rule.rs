//! The rule new passwords are rolled by, as a list under the password field.
//!
//! Each kind of password stands there with an example. Below the line is only
//! what fits the kind that is chosen: how long, and for a mixed one whether
//! symbols are in it and look-alikes stay out. The last line says how strong the password is that was
//! just rolled: every pick rolls a new one, and the list stays open.
//!
//! "For SAP GUI" is there for the entry of an SAP system only,
//! [`RuleList::sap_gui`]. Nobody else ever sees it.

use std::rc::Rc;

use gpui::{
    App, ElementId, FocusHandle, HighlightStyle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, StyledText, Window,
    accesskit::{self, Live},
    div, px,
};

use super::super::Switch;
use super::control::{Press, Tool, outside_ring};
use super::drop_list::{
    Act, CloseHandler, DropRow, End, Hands, Sign, Speaks, Typed, act, only_closes, own_presses,
    parting, raised, rows,
};
use super::nodes::{announced, spoken};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// The width of the list, in points.
pub(super) const LIST: f32 = 340.;

/// What stands under the line starts below the words over it, in points.
const INDENT: f32 = 34.;

/// How a new password is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    /// Mixed, without the two characters a launch file for SAP GUI cannot
    /// carry.
    SapGui,
    Mixed,
    /// Letters and digits nobody takes for each other, in groups.
    EasyToType,
    Words,
    Digits,
}

impl RuleKind {
    /// What it is called.
    fn name(self) -> SharedString {
        match self {
            Self::SapGui => tr!("main.password.sap_gui"),
            Self::Mixed => tr!("main.password.mixed"),
            Self::EasyToType => tr!("main.password.easy_to_type"),
            Self::Words => tr!("main.password.words"),
            Self::Digits => tr!("main.password.digits"),
        }
    }

    /// What comes out of it. Nobody has one of these: they are always the
    /// same.
    fn sample(self) -> End {
        match self {
            Self::SapGui => End::Words(tr!("main.password.sap_gui_without")),
            Self::Mixed => End::Sample("kR7-mq2_Tz".into()),
            Self::EasyToType => End::Sample("hkma 7wpe".into()),
            Self::Words => End::Sample(tr!("main.password.words_sample")),
            Self::Digits => End::Sample("471902".into()),
        }
    }

    /// What its length counts.
    fn counts(self) -> SharedString {
        match self {
            Self::Words => tr!("main.password.count_words"),
            Self::Digits => tr!("main.password.count_digits"),
            _ => tr!("main.password.count_characters"),
        }
    }
}

/// What somebody changes in the rule. Each rolls a new password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulePick {
    Kind(RuleKind),
    /// So many characters, words or digits.
    Length(usize),
    /// Whether there are symbols in it.
    Symbols(bool),
    /// Whether what looks alike stays out of it, such as 0 and O.
    NoLookAlikes(bool),
}

/// The open list with the rule.
pub struct RuleList {
    chosen: RuleKind,
    sap_gui: bool,
    at: usize,
    length: usize,
    least: usize,
    most: usize,
    symbols: Option<bool>,
    no_look_alikes: Option<bool>,
    says: SharedString,
}

impl RuleList {
    /// The kind that is chosen, and how long the password is. `at` is the row
    /// the mark is on; [`Self::start`] says where it begins.
    pub fn new(chosen: RuleKind, length: usize, at: usize) -> Self {
        Self {
            chosen,
            sap_gui: chosen == RuleKind::SapGui,
            at,
            length,
            least: 1,
            most: usize::MAX,
            symbols: None,
            no_look_alikes: None,
            says: SharedString::default(),
        }
    }

    /// The row of `chosen`, where the mark is when the list opens. `sap_gui`
    /// says whether the entry is an SAP system.
    pub fn start(chosen: RuleKind, sap_gui: bool) -> usize {
        kinds(sap_gui)
            .iter()
            .position(|kind| *kind == chosen)
            .unwrap_or(0)
    }

    /// The entry is an SAP system, and "For SAP GUI" stands first.
    pub fn sap_gui(mut self, sap_gui: bool) -> Self {
        self.sap_gui = sap_gui;
        self
    }

    /// How short and how long it may be. A tool that would go beyond does
    /// nothing.
    pub fn between(mut self, least: usize, most: usize) -> Self {
        (self.least, self.most) = (least, most);
        self
    }

    /// Whether there are symbols in it. Without this the rule has none to
    /// choose, such as for words.
    pub fn symbols(mut self, on: bool) -> Self {
        self.symbols = Some(on);
        self
    }

    /// Whether look-alikes stay out of it. Without this the rule leaves no
    /// choice, such as for words.
    pub fn no_look_alikes(mut self, on: bool) -> Self {
        self.no_look_alikes = Some(on);
        self
    }

    /// How hard the password is to guess that was just rolled, "Hard to guess,
    /// 20 characters, mixed." The first sentence is the loud one; what there is
    /// to know about it can follow. VoiceOver reads all of it out.
    pub fn says(mut self, words: impl Into<SharedString>) -> Self {
        self.says = words.into();
        self
    }
}

/// The kinds in the order of the list.
fn kinds(sap_gui: bool) -> Vec<RuleKind> {
    let mut kinds = vec![
        RuleKind::Mixed,
        RuleKind::EasyToType,
        RuleKind::Words,
        RuleKind::Digits,
    ];
    if sap_gui {
        kinds.insert(0, RuleKind::SapGui);
    }
    kinds
}

pub(super) type RuleHandler = Rc<dyn Fn(RulePick, &mut Window, &mut App)>;

/// What the list needs from the field it hangs under.
pub(super) struct Hung {
    pub id: ElementId,
    pub focus: Option<FocusHandle>,
    pub on_pick: Option<RuleHandler>,
    /// Moves the mark and closes the list.
    pub hands: Hands,
}

impl RuleList {
    pub(super) fn build(
        self,
        hung: Hung,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<gpui::Div> {
        let colors = cx.ds().colors;
        let Hung {
            id,
            focus,
            on_pick,
            mut hands,
        } = hung;
        let focus = focus.unwrap_or_else(|| {
            window
                .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let kinds = kinds(self.sap_gui);
        let list: Vec<DropRow> = kinds
            .iter()
            .map(|kind| {
                DropRow::new(Sign::Check, kind.name())
                    .end(kind.sample())
                    .chosen(*kind == self.chosen)
            })
            .collect();
        if let Some(handler) = on_pick.clone() {
            let focus = focus.clone();
            hands.on_pick = Some(Rc::new(move |at, window, cx| {
                if let Some(kind) = kinds.get(at) {
                    // The switch may have it, and not every kind has one.
                    window.focus(&focus, cx);
                    handler(RulePick::Kind(*kind), window, cx);
                }
            }));
        }
        let away = hands.clone();
        let closes = hands.clone();
        // Whoever leaves the list with Tab closes it: nothing under it can be
        // read.
        let frame = window.use_keyed_state((id.clone(), "frame"), cx, |_, cx| {
            (cx.focus_handle(), false)
        });
        let (inside, had_focus) = frame.read(cx).clone();
        // The list was not there yet when it got the focus.
        let has_focus = focus.is_focused(window) || inside.contains_focused(window, cx);
        if has_focus != had_focus {
            frame.update(cx, |frame, _| frame.1 = has_focus);
            if had_focus && window.is_window_active() {
                let leaves = hands.clone();
                window.defer(cx, move |window, cx| leaves.close(window, cx));
            }
        }
        let at = self.at;
        let drawn = rows(&id, &list, at, Speaks::Radios, &hands, cx);
        let radios = spoken(
            div()
                .id((id.clone(), "kinds"))
                .role(Role::RadioGroup)
                .aria_label(tr!("main.password.rule"))
                .track_focus(&focus.clone().tab_stop(true)),
        )
        .flex()
        .flex_col()
        .on_key_down(move |press: &KeyDownEvent, window, cx| {
            // Escape closes from everywhere in the list, and Tab goes on to the
            // length.
            if let Some(act) = act(&press.keystroke, &list, at, Typed::Nothing)
                && act != Act::Close
            {
                cx.stop_propagation();
                hands.act(act, window, cx);
            }
        })
        .children(drawn);
        let switch = |part: &'static str, name, on: Option<bool>, pick: fn(bool) -> RulePick| {
            let on = on?;
            let switch = Switch::new((id.clone(), part), name)
                .checked(on)
                .at_the_end();
            let switch = match on_pick.clone() {
                Some(handler) => {
                    switch.on_change(move |on, window, cx| handler(pick(*on), window, cx))
                }
                None => switch,
            };
            let row = setting(div().flex_1().min_w(px(0.)).child(switch));
            Some(row.debug_selector(move || format!("fp-rule-{part}")))
        };
        let switches = [
            switch(
                "symbols",
                tr!("main.password.symbols"),
                self.symbols,
                RulePick::Symbols,
            ),
            switch(
                "no-look-alikes",
                tr!("main.password.no_look_alikes"),
                self.no_look_alikes,
                RulePick::NoLookAlikes,
            ),
        ];
        let says = self.says.clone();
        let first = says.find(". ").map_or(says.len(), |end| end + 1);
        let length = Length {
            id: (id.clone(), "length").into(),
            name: self.chosen.counts(),
            value: self.length,
            least: self.least,
            most: self.most,
            on_pick,
        };
        let length = length.build(window, cx);
        let loud = HighlightStyle {
            color: Some(colors.text_primary.hsla),
            font_weight: Some(MEDIUM),
            ..HighlightStyle::default()
        };
        let verdict = div()
            .id("says")
            .debug_selector(|| "fp-rule-says".into())
            .pt(u(dimension::SPACE_2))
            .pb(u(dimension::SPACE_6))
            .pl(u(INDENT))
            .pr(u(dimension::SPACE_8))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(colors.text_secondary.hsla)
            .child(StyledText::new(says.clone()).with_highlights([(0..first, loud)]));
        let verdict = (!says.is_empty()).then(|| announced(verdict, says, Live::Polite));
        let own_presses = own_presses(&id, window, cx);
        spoken(
            raised(LIST, cx)
                .id(id)
                .role(Role::Dialog)
                .aria_label(tr!("main.password.rule"))
                .track_focus(&inside),
        )
        .on_key_down(move |press: &KeyDownEvent, window, cx| {
            if press.keystroke.key == "escape" && !press.keystroke.modifiers.modified() {
                cx.stop_propagation();
                closes.close(window, cx);
            }
        })
        .on_mouse_down_out(move |_, window, cx| only_closes(&away, window, cx))
        .capture_any_mouse_down(own_presses)
        .child(radios)
        .child(parting(cx))
        .child(length)
        .children(switches.into_iter().flatten())
        .children(verdict)
    }
}

/// A line under the line.
fn setting(inside: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .min_h(u(INDENT))
        .pl(u(INDENT))
        .pr(u(dimension::SPACE_8))
        .child(inside)
}

/// How long the password is, with a tool for one less and one more. The arrow
/// keys do the same.
struct Length {
    id: ElementId,
    name: SharedString,
    value: usize,
    least: usize,
    most: usize,
    on_pick: Option<RuleHandler>,
}

impl Length {
    fn build(self, window: &mut Window, cx: &mut App) -> gpui::Div {
        let colors = cx.ds().colors;
        let (value, least, most) = (self.value, self.least, self.most);
        let goes = |to: Option<usize>| -> CloseHandler {
            let to = to.filter(|to| (least..=most).contains(to));
            let handler = self.on_pick.clone();
            Rc::new(move |window, cx| {
                if let (Some(to), Some(handler)) = (to, &handler) {
                    handler(RulePick::Length(to), window, cx);
                }
            })
        };
        let (less, more) = (value.checked_sub(1), value.checked_add(1));
        let tool = |part: &'static str, icon, name, to| {
            let go = goes(to);
            Tool::new((self.id.clone(), part), icon, name)
                .on_click(move |_, window, cx| go(window, cx))
        };
        let (down, up) = (goes(less), goes(more));
        let (says_down, says_up) = (down.clone(), up.clone());
        let number = div()
            .debug_selector(|| "fp-rule-length".into())
            .relative()
            .flex()
            .justify_center()
            .min_w(u(30.))
            .rounded(px(dimension::RADIUS_XS))
            .font_weight(MEDIUM)
            .font_features(tabular_figures())
            .child(value.to_string());
        let mut press =
            Press::new((self.id.clone(), "value"), self.name.clone()).acts_as(Role::SpinButton);
        // It takes the arrow keys, and nothing to press.
        press.handler = Some(Rc::new(|_, _, _| {}));
        let (number, ringed) = press.make(number, window, cx);
        let number = spoken(
            number
                .cursor_default()
                .aria_numeric_value(value as f64)
                .aria_min_numeric_value(least as f64)
                .aria_max_numeric_value(most.min(u32::MAX as usize) as f64)
                .on_aid_action(accesskit::Action::Decrement, move |window, cx| {
                    says_down(window, cx)
                })
                .on_aid_action(accesskit::Action::Increment, move |window, cx| {
                    says_up(window, cx)
                }),
        )
        .on_key_down(move |press: &KeyDownEvent, window, cx| {
            match press.keystroke.key.as_str() {
                _ if press.keystroke.modifiers.modified() => return,
                "up" | "right" => up(window, cx),
                "down" | "left" => down(window, cx),
                _ => return,
            }
            cx.stop_propagation();
        })
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))));
        setting(
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_between()
                .child(self.name.clone())
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(u(dimension::SPACE_2))
                        .child(tool(
                            "less",
                            FpIcon::Minus,
                            tr!("main.password.shorter"),
                            less,
                        ))
                        .child(number)
                        .child(tool(
                            "more",
                            FpIcon::Plus,
                            tr!("main.password.longer"),
                            more,
                        )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    /// "For SAP GUI" is there for an SAP system only, and stands first. The
    /// others keep their order.
    #[test]
    fn sap_gui_is_for_sap_systems() {
        let usual = [
            RuleKind::Mixed,
            RuleKind::EasyToType,
            RuleKind::Words,
            RuleKind::Digits,
        ];
        assert_eq!(kinds(false), usual);
        assert_eq!(kinds(true)[0], RuleKind::SapGui);
        assert_eq!(kinds(true)[1..], usual);
        assert_eq!(RuleList::start(RuleKind::Words, false), 2);
        assert_eq!(RuleList::start(RuleKind::Words, true), 3);
        // What was chosen for a system is gone from the list of a website.
        assert_eq!(RuleList::start(RuleKind::SapGui, false), 0);
    }

    /// What the list asked for.
    #[derive(Default)]
    struct Did {
        picks: Vec<RulePick>,
        moves: Vec<usize>,
        closed: usize,
    }

    fn window(
        cx: &mut TestAppContext,
        list: impl Fn() -> RuleList + 'static,
    ) -> (Rc<RefCell<Did>>, FocusHandle, &mut VisualTestContext) {
        let did = Rc::new(RefCell::new(Did::default()));
        let focus = cx.update(|cx| cx.focus_handle());
        let (kept, handle) = (did.clone(), focus.clone());
        let cx = probe::window(cx, move |window, cx| {
            let [picks, moves, closes] = std::array::from_fn(|_| kept.clone());
            let hung = Hung {
                id: "rule".into(),
                focus: Some(handle.clone()),
                on_pick: Some(Rc::new(move |pick, _, _| {
                    picks.borrow_mut().picks.push(pick)
                })),
                hands: Hands {
                    on_move: Some(Rc::new(move |at, _, _| moves.borrow_mut().moves.push(at))),
                    on_pick: None,
                    on_close: Some(Rc::new(move |_, _| closes.borrow_mut().closed += 1)),
                },
            };
            let list = list().build(hung, window, cx);
            let after = div()
                .id("after")
                .track_focus(&cx.focus_handle().tab_stop(true));
            div()
                .p(px(20.))
                .w(px(600.))
                .h(px(600.))
                .child(list)
                .child(after)
                .into_any_element()
        });
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&focus, cx);
        });
        draw(cx);
        (did, focus, cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    /// The arrow keys move the mark and Return takes the kind, as in every
    /// list. Taking one leaves the list open.
    #[gpui::test]
    fn a_kind_is_taken(cx: &mut TestAppContext) {
        let list = || RuleList::new(RuleKind::SapGui, 16, 1).symbols(true);
        let (did, _, cx) = window(cx, list);
        cx.simulate_keystrokes("down up enter");
        let words = cx.debug_bounds("fp-drop-row-3").expect("the fourth row");
        cx.simulate_click(words.center(), Modifiers::default());
        let did = did.borrow();
        assert_eq!(did.moves[..2], [2, 0]);
        assert_eq!(
            did.picks,
            [
                RulePick::Kind(RuleKind::Mixed),
                RulePick::Kind(RuleKind::Words)
            ]
        );
        assert_eq!(did.closed, 0);
    }

    /// Whoever leaves the list with Shift-Tab right after it opened closes it,
    /// as from everywhere else in it.
    #[gpui::test]
    fn leaving_the_list_closes_it(cx: &mut TestAppContext) {
        let list = || RuleList::new(RuleKind::Mixed, 20, 0).symbols(true);
        let did = Rc::new(RefCell::new(Did::default()));
        let [focus, before] = cx.update(|cx| [cx.focus_handle(), cx.focus_handle()]);
        let (kept, handle, first) = (did.clone(), focus.clone(), before.clone());
        let opens = Rc::new(std::cell::Cell::new(false));
        let is_open = opens.clone();
        let cx = probe::window(cx, move |window, cx| {
            let closes = kept.clone();
            let hung = Hung {
                id: "rule".into(),
                focus: Some(handle.clone()),
                on_pick: Some(Rc::new(|_, _, _| {})),
                hands: Hands {
                    on_close: Some(Rc::new(move |_, _| closes.borrow_mut().closed += 1)),
                    ..Hands::default()
                },
            };
            // It gets the focus before it is there, as in the window.
            let list = is_open.get().then(|| list().build(hung, window, cx));
            let before = div()
                .id("before")
                .track_focus(&first.clone().tab_stop(true));
            div().child(before).children(list).into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        draw(cx);
        // Shift-Tab comes after the first frame that has the list.
        cx.update(|window, cx| {
            opens.set(true);
            window.focus(&focus, cx);
            window.refresh();
            window.draw(cx).clear(cx);
            assert_eq!(did.borrow().closed, 0);
            window.focus(&before, cx);
        });
        draw(cx);
        assert_eq!(did.borrow().closed, 1);
    }

    /// Not every kind has the switch, and whoever was on it is in the list
    /// all the same once it is gone.
    #[gpui::test]
    fn a_press_on_a_kind_keeps_the_keyboard_in_the_list(cx: &mut TestAppContext) {
        let (_, focus, cx) = window(cx, || RuleList::new(RuleKind::Mixed, 20, 0).symbols(true));
        cx.update(|window, cx| {
            for _ in 0..4 {
                window.focus_next(cx);
            }
        });
        draw(cx);
        assert!(!cx.update(|window, _| focus.is_focused(window)));
        let words = cx.debug_bounds("fp-drop-row-2").expect("words");
        cx.simulate_click(words.center(), Modifiers::default());
        assert!(cx.update(|window, _| focus.is_focused(window)));
    }

    /// The length has a tool for one less and one more, and takes the arrow
    /// keys. At its ends it does nothing.
    #[gpui::test]
    fn the_length_stops_at_its_ends(cx: &mut TestAppContext) {
        for (length, goes) in [
            (20, vec![19, 21, 21, 19]),
            (8, vec![9, 9]),
            (40, vec![39, 39]),
        ] {
            let list = move || RuleList::new(RuleKind::Mixed, length, 0).between(8, 40);
            let (did, focus, cx) = window(cx, list);
            let number = cx.debug_bounds("fp-rule-length").expect("the number");
            let beside = |by: f32| gpui::point(number.center().x + px(by), number.center().y);
            cx.simulate_click(beside(-34.), Modifiers::default());
            cx.simulate_click(beside(34.), Modifiers::default());
            // The number is the second stop after the kinds, and shows it.
            cx.simulate_keystrokes("a");
            cx.update(|window, cx| {
                window.focus(&focus, cx);
                window.focus_next(cx);
                window.focus_next(cx);
            });
            draw(cx);
            let ring = cx.debug_bounds("fp-focus-ring").expect("the ring");
            assert!(ring.contains(&number.center()), "{ring:?}");
            cx.simulate_keystrokes("up down cmd-up alt-left");
            let goes: Vec<_> = goes.into_iter().map(RulePick::Length).collect();
            assert_eq!(did.borrow().picks, goes, "from {length}");
        }
    }

    /// The switches are there where the rule has symbols and look-alikes to
    /// choose.
    #[gpui::test]
    fn words_have_no_switches(cx: &mut TestAppContext) {
        let list = || {
            RuleList::new(RuleKind::Mixed, 20, 0)
                .symbols(true)
                .no_look_alikes(false)
        };
        let (did, _, cx) = window(cx, list);
        for row in ["fp-rule-symbols", "fp-rule-no-look-alikes"] {
            let row = cx.debug_bounds(row).expect("the switch");
            let end = gpui::point(row.right() - px(20.), row.center().y);
            cx.simulate_click(end, Modifiers::default());
        }
        assert_eq!(
            did.borrow().picks,
            [RulePick::Symbols(false), RulePick::NoLookAlikes(true)]
        );
        let (_, _, cx) = window(cx, || RuleList::new(RuleKind::Words, 5, 2));
        assert_eq!(cx.debug_bounds("fp-switch-track"), None);
    }

    fn heard_in(cx: &mut TestAppContext, list: fn() -> RuleList) -> Vec<heard::Heard> {
        heard::of(cx, move |window, cx| {
            let hung = Hung {
                id: "rule".into(),
                focus: None,
                on_pick: Some(Rc::new(|_, _, _| {})),
                hands: Hands::default(),
            };
            list().build(hung, window, cx).into_any_element()
        })
    }

    /// The kinds are a choice, the length is a number with its ends, and how
    /// strong the password is waits until VoiceOver is done.
    #[gpui::test]
    fn the_rule_says_what_it_is(cx: &mut TestAppContext) {
        let said = heard_in(cx, || {
            RuleList::new(RuleKind::Digits, 6, 3)
                .between(4, 12)
                .says("Weak, 6 digits. Enough only where a few wrong tries lock the account.")
        });
        let radios: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::RadioButton)
            .map(|node| {
                (
                    &*node.name,
                    node.toggled == Some(gpui::accesskit::Toggled::True),
                )
            })
            .collect();
        assert_eq!(
            radios,
            [
                ("Mixed", false),
                ("Easy to type", false),
                ("Words", false),
                ("Digits only", true)
            ]
        );
        assert_eq!(
            heard::read_out(&said),
            [(
                "Weak, 6 digits. Enough only where a few wrong tries lock the account.",
                Live::Polite
            )]
        );
        let number = said.iter().find(|node| node.role == Role::SpinButton);
        assert_eq!(number.expect("the length").name, "Digits");
        for name in ["Shorter", "Longer"] {
            assert!(heard::names(&said).contains(&name), "{name}");
        }
    }

    /// Escape closes from everywhere, and so does leaving the list with Tab:
    /// nothing under it can be read.
    #[gpui::test]
    fn leaving_closes_the_rule(cx: &mut TestAppContext) {
        let (did, _, cx) = window(cx, || RuleList::new(RuleKind::Mixed, 20, 0));
        cx.simulate_keystrokes("escape");
        assert_eq!(did.borrow().closed, 1);
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
        assert_eq!(did.borrow().closed, 1, "still in the list");
        cx.simulate_keystrokes("escape");
        assert_eq!(did.borrow().closed, 2, "from the length, too");
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        draw(cx);
        assert_eq!(did.borrow().closed, 3);
    }
}
