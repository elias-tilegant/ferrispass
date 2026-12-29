//! What an entry is, as the editor says it under the name.
//!
//! A new entry has the kinds as words, the one it is set in bold: nobody is
//! asked before they can type. "More" opens the rest. A narrow entry has room
//! for one word, and so has one that exists; that word opens a list of all of
//! them.
//!
//! The part knows no kind. It shows the ones it is given, in their order, and
//! the first of them as words; which ones somebody has use for is up to the
//! caller.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::control::{keep_press, outside_ring};
use super::drop_list::{
    BY_TILE, DropList, DropRow, End, Hands, HangRoom, Hangs, Sign, Speaks, Typed, hang,
};
use super::edit_words::Word;
use super::editor::{Change, width_of};
use super::nodes::spoken;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The width of the list under a word, in points, and in a narrow entry.
const LIST: f32 = 240.;
const LIST_NARROW: f32 = 220.;
/// The width of the list under "More", which holds a longer sentence.
const MORE: f32 = 290.;

/// The room between two kinds, in points, and where all of them would reach
/// further than the fields below.
const APART: f32 = 18.;
const APART_LESS: f32 = 13.;

/// What the chevron behind "More" takes, with the room before it, in points.
const CHEVRON: f32 = 17.;

/// How far below the line of the kinds a list hangs, in points.
const BELOW: f32 = 26.;

/// The keys that fill an entry in from a message. The binding lives with the
/// window.
const FROM_MESSAGE: &str = "shift-cmd-v";

/// A kind of entry as it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct KindChoice {
    pub icon: FpIcon,
    pub words: SharedString,
}

impl KindChoice {
    pub fn new(icon: FpIcon, words: impl Into<SharedString>) -> Self {
        Self {
            icon,
            words: words.into(),
        }
    }
}

/// What somebody takes among the kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindPick {
    /// The kind at this place of the ones that were given.
    Kind(usize),
    /// Fill the entry in from a message. That is no kind.
    FromMessage,
    /// The rest of the kinds, in the same list. The list stays open.
    More,
}

/// The open list of the kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KindsOpen {
    /// The row the mark is on.
    pub at: usize,
    /// Whether the rest of the kinds is in the list.
    pub all: bool,
}

type PickHandler = Rc<dyn Fn(KindPick, &mut Window, &mut App)>;
type OpenHandler = Rc<dyn Fn(Option<usize>, &mut Window, &mut App)>;

/// The kinds under the name of an entry.
#[derive(IntoElement)]
pub struct KindWords {
    id: ElementId,
    shape: EntryShape,
    kinds: Vec<KindChoice>,
    first: usize,
    chosen: usize,
    exists: bool,
    message: bool,
    change: Change,
    open: Option<KindsOpen>,
    ringed: bool,
    room: Option<HangRoom>,
    /// The room between two kinds, or none where one word stands for them.
    apart: Option<f32>,
    focus: Option<FocusHandle>,
    list_focus: Option<FocusHandle>,
    on_pick: Option<PickHandler>,
    on_open: Option<OpenHandler>,
    hands: Hands,
}

impl KindWords {
    /// The kinds of a new entry: the first `first` of `kinds` as words, and
    /// the rest behind "More". The one that is chosen is always among the
    /// words. Panics without a kind at `chosen`, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        kinds: impl IntoIterator<Item = KindChoice>,
        first: usize,
        chosen: usize,
    ) -> Self {
        let kinds: Vec<_> = kinds.into_iter().collect();
        assert!(chosen < kinds.len(), "an entry is of one of the kinds");
        Self {
            id: id.into(),
            shape,
            kinds,
            first: first.max(1),
            chosen,
            exists: false,
            message: false,
            change: Change::None,
            open: None,
            ringed: false,
            room: None,
            apart: None,
            focus: None,
            list_focus: None,
            on_pick: None,
            on_open: None,
            hands: Hands::default(),
        }
    }

    /// The kind of an entry that exists, which is one word at every width.
    pub fn of_entry(mut self) -> Self {
        self.exists = true;
        self
    }

    /// The lists of a new entry begin with "Fill in from a message".
    pub fn from_message(mut self) -> Self {
        self.message = true;
        self
    }

    /// The entry is of another kind than the saved one. `handler` takes that
    /// back.
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }

    /// The list, while it is open.
    pub fn open(mut self, open: Option<KindsOpen>) -> Self {
        self.open = open;
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// The room the list may take under the entry. See [`HangRoom`].
    pub fn hangs_in(mut self, room: &HangRoom) -> Self {
        self.room = Some(room.clone());
        self
    }

    /// The focus handle of the word that opens the list. It gets the focus
    /// back when the list closes.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The focus handle of the list, which gets the focus when it opens.
    pub fn list_focus(mut self, focus: FocusHandle) -> Self {
        self.list_focus = Some(focus);
        self
    }

    /// Runs for a kind that is taken, among the words or in a list, and for
    /// the other rows of a list.
    pub fn on_pick(mut self, handler: impl Fn(KindPick, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// Runs when the list is to open, with the row its mark starts on, and
    /// with nothing when it is to close.
    pub fn on_open(
        mut self,
        handler: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    /// Runs when the mark goes to another row.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.hands.on_move = Some(Rc::new(handler));
        self
    }

    /// The places of the kinds that stand as words, and those of the rest.
    fn parted(&self) -> (Vec<usize>, Vec<usize>) {
        let first = self.first.min(self.kinds.len());
        let mut words: Vec<_> = (0..first).collect();
        if self.chosen >= first {
            words.pop();
            words.insert(0, self.chosen);
        }
        let rest = (0..self.kinds.len())
            .filter(|at| !words.contains(at))
            .collect();
        (words, rest)
    }

    /// Whether the kinds stand beside each other, or one word opens them.
    fn in_words(&self) -> bool {
        self.apart.is_some()
    }

    /// How far apart the kinds stand, so that they end with the fields below
    /// them. They have words in every language, so nothing but measuring
    /// tells whether they fit.
    fn apart(&self, window: &Window) -> Option<f32> {
        if self.exists || self.shape.narrow() {
            return None;
        }
        let (words, rest) = self.parted();
        let width = |words: &str, weight| width_of(words, TextStyle::Body, weight, window);
        let mut all: f32 = words
            .iter()
            .map(|at| {
                let weight = if *at == self.chosen {
                    TextStyle::Headline.weight()
                } else {
                    TextStyle::Body.weight()
                };
                width(&self.kinds[*at].words, weight)
            })
            .sum();
        let mut gaps = words.len() as f32 - 1.;
        if !rest.is_empty() || self.message {
            all += width(&tr!("main.edit.more_kinds"), TextStyle::Body.weight()) + CHEVRON;
            gaps += 1.;
        }
        let room = self.shape.value_room();
        [APART, APART_LESS]
            .into_iter()
            .find(|apart| all + gaps * apart <= room)
    }

    /// The rows of the list, with what each is.
    fn rows(&self, all: bool) -> Vec<(DropRow, KindPick)> {
        let (words, rest) = self.parted();
        let mut rows = Vec::new();
        if self.message && !self.exists {
            let label = tr!("main.edit.from_message");
            let keys = if self.shape.narrow() {
                End::KeysUnseen(FROM_MESSAGE)
            } else {
                End::Keys(FROM_MESSAGE)
            };
            let row = DropRow::new(Sign::Glyph(FpIcon::Message), label).end(keys);
            rows.push((row, KindPick::FromMessage));
        }
        let mut digit = 0;
        let mut group = |kinds: &[usize], rows: &mut Vec<(DropRow, KindPick)>| {
            for (at, kind) in kinds.iter().enumerate() {
                digit += 1;
                let choice = &self.kinds[*kind];
                let key = if digit < 10 {
                    End::Digit(digit)
                } else {
                    End::Nothing
                };
                let row = DropRow::new(Sign::Glyph(choice.icon), choice.words.clone())
                    .chosen(*kind == self.chosen)
                    .end(key)
                    .parted(at == 0 && !rows.is_empty());
                rows.push((row, KindPick::Kind(*kind)));
            }
            digit
        };
        if self.in_words() {
            group(&rest, &mut rows);
            return rows;
        }
        let shown = group(&words, &mut rows);
        if all {
            group(&rest, &mut rows);
        } else if !rest.is_empty() {
            let row = DropRow::new(Sign::Room, tr!("main.edit.more_kinds"))
                .end(End::Digit(shown + 1))
                .parted(true);
            rows.push((row, KindPick::More));
        }
        rows
    }

    /// The list hung under the line, while it is open.
    fn list(&mut self, window: &mut Window, cx: &mut App) -> Option<gpui::Div> {
        let open = self.open?;
        let (rows, picks): (Vec<_>, Vec<_>) = self.rows(open.all).into_iter().unzip();
        let (width, hangs) = match (self.in_words(), self.shape.narrow()) {
            (true, _) => (MORE, Hangs::Right(10.)),
            (false, true) => (LIST_NARROW, Hangs::Left(14.)),
            (false, false) if self.message && !self.exists => (MORE, Hangs::Left(14.)),
            (false, false) => (LIST, Hangs::Left(14.)),
        };
        // Stacked, the tile stands right before the word.
        let hangs = if self.shape.stacked() {
            Hangs::Left(BY_TILE)
        } else {
            hangs
        };
        let mut hands = self.hands.clone();
        if let Some(handler) = self.on_pick.clone() {
            hands.on_pick = Some(Rc::new(move |at, window, cx| {
                if let Some(pick) = picks.get(at) {
                    handler(*pick, window, cx);
                }
            }));
        }
        if let Some(handler) = self.on_open.clone() {
            hands.on_close = Some(Rc::new(move |window, cx| handler(None, window, cx)));
        }
        let list = DropList {
            id: (self.id.clone(), "list").into(),
            name: tr!("main.edit.kind"),
            width,
            style: TextStyle::Body,
            rows,
            at: open.at,
            typed: Typed::Digits,
            speaks: Speaks::Menu,
            focus: self.list_focus.clone(),
            hands,
            room: self.room.clone(),
        };
        let list = list.build(window, cx);
        Some(hang(list, hangs, BELOW, self.room.as_ref()))
    }

    /// The word that opens the list: the kind, or "More".
    fn opener(&self) -> Word {
        let (name, words) = if self.in_words() {
            let more = tr!("main.edit.more_kinds");
            (tr!("main.edit.more_kinds_name"), more)
        } else {
            let kind = self.kinds[self.chosen].words.clone();
            let name = format!("{}, {kind}", tr!("main.edit.kind"));
            (name.into(), kind)
        };
        let mut word = Word::new((self.id.clone(), "word"), name, words);
        word.open = Some(self.open.is_some());
        word.change = self.change.clone();
        word.press.focus = self.focus.clone();
        let is_open = self.open.is_some();
        let start = self
            .rows(false)
            .iter()
            .position(|(row, _)| row.chosen == Some(true))
            .unwrap_or(0);
        if let Some(handler) = self.on_open.clone() {
            word.press.handler = Some(Rc::new(move |_, window, cx| {
                handler((!is_open).then_some(start), window, cx)
            }));
        }
        word
    }

    fn radio_focus(&self, window: &mut Window, cx: &mut App) -> FocusHandle {
        window
            .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
    }

    /// The kinds beside each other. They are one stop for Tab, and the arrow
    /// keys go on to the next one.
    fn radios(&self, apart: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let colors = cx.ds().colors;
        let (words, _) = self.parted();
        let focus = self.radio_focus(window, cx);
        let ringed = self.ringed || (focus.is_focused(window) && window.last_input_was_keyboard());
        let of = words.len();
        let at = words.iter().position(|kind| *kind == self.chosen);
        let keys = self.on_pick.clone().map(|handler| {
            let words = words.clone();
            move |press: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let Some(at) = at else { return };
                let held = press.keystroke.modifiers;
                let to = match press.keystroke.key.as_str() {
                    _ if held.modified() => return,
                    "left" | "up" => at.checked_sub(1),
                    "right" | "down" => Some(at + 1),
                    _ => return,
                };
                cx.stop_propagation();
                if let Some(kind) = to.and_then(|to| words.get(to)) {
                    handler(KindPick::Kind(*kind), window, cx);
                }
            }
        });
        let words = words.into_iter().enumerate().map(|(place, kind)| {
            let chosen = kind == self.chosen;
            let name = self.kinds[kind].words.clone();
            let over = colors.text_primary.hsla;
            let word = div()
                .id((self.id.clone(), format!("kind-{kind}")))
                .debug_selector(move || format!("fp-kind-{kind}"))
                .role(Role::RadioButton)
                .aria_label(name.clone())
                .aria_position_in_set(place + 1)
                .aria_size_of_set(of)
                .aria_toggled(if chosen {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                })
                .when(chosen, |this| this.aria_active_descendant())
                .when_some(self.on_pick.clone(), |this, handler| {
                    let says = handler.clone();
                    let pick = KindPick::Kind(kind);
                    keep_press(this, focus.clone())
                        .cursor_pointer()
                        .on_aid_action(accesskit::Action::Click, move |window, cx| {
                            says(pick, window, cx)
                        })
                        .on_click(move |_, window, cx| handler(pick, window, cx))
                });
            spoken(word)
                .relative()
                .flex_none()
                .whitespace_nowrap()
                .text_style(TextStyle::Body)
                .map(|this| {
                    if chosen {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.text_primary.hsla)
                    } else {
                        this.text_color(colors.text_secondary.hsla)
                            .hover(move |style| style.text_color(over))
                    }
                })
                .child(name)
                .children(
                    (chosen && ringed)
                        .then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))),
                )
        });
        spoken(
            div()
                .id((self.id.clone(), "kinds"))
                .role(Role::RadioGroup)
                .aria_label(tr!("main.edit.kind"))
                .track_focus(&focus.clone().tab_stop(self.on_pick.is_some())),
        )
        .when_some(keys, |this, keys| this.on_key_down(keys))
        .debug_selector(|| "fp-kinds".into())
        .flex()
        .flex_none()
        .items_center()
        .gap(u(apart))
        .children(words)
        .into_any_element()
    }
}

impl RenderOnce for KindWords {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.apart = self.apart(window);
        let list = self.list(window, cx);
        let height = u(TextStyle::Body.line_height());
        let line = div().relative().flex().items_center().h(height);
        let all = div()
            .debug_selector(|| "fp-edit-kind".into())
            .relative()
            .flex()
            .w_full()
            .h(height)
            .items_center();
        if let Some(apart) = self.apart {
            let (_, rest) = self.parted();
            let more = (!rest.is_empty() || self.message).then(|| self.opener().alone(window, cx));
            let line = line
                .gap(u(apart))
                .child(self.radios(apart, window, cx))
                .children(more);
            // The list belongs to "More", the last word.
            all.child(line.children(list))
        } else {
            // A longer kind is chosen, or the window is narrower: whoever was
            // on the words is on the one that stands for them.
            let gone = self.radio_focus(window, cx);
            if gone.is_focused(window)
                && let Some(focus) = self.focus.clone()
            {
                window.defer(cx, move |window, cx| {
                    if gone.is_focused(window) {
                        window.focus(&focus, cx);
                    }
                });
            }
            let mut word = self.opener();
            word.ringed = self.ringed;
            let line = line.min_w(px(0.)).child(word.with_undo(window, cx));
            all.child(line).children(list)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;

    const KINDS: [(FpIcon, &str); 6] = [
        (FpIcon::TypeWeb, "Web login"),
        (FpIcon::TypeNote, "Note"),
        (FpIcon::TypeWifi, "Wi-Fi"),
        (FpIcon::TypeCard, "Card"),
        (FpIcon::TypeServer, "Server"),
        (FpIcon::TypeRemote, "Remote access"),
    ];

    fn words(step: EntryStep, chosen: usize) -> KindWords {
        let kinds = KINDS.map(|(icon, words)| KindChoice::new(icon, words));
        KindWords::new("kind", EntryShape::of(step), kinds, 4, chosen)
    }

    fn labels(words: &KindWords, all: bool) -> Vec<(String, KindPick)> {
        words
            .rows(all)
            .into_iter()
            .map(|(row, pick)| (row.label.to_string(), pick))
            .collect()
    }

    /// The kind that is set is always among the words, however rare it is, and
    /// no kind is lost or there twice.
    #[test]
    fn the_kind_that_is_set_is_a_word() {
        for chosen in 0..KINDS.len() {
            let (words, rest) = words(EntryStep::Full, chosen).parted();
            assert_eq!(words.len(), 4);
            assert!(words.contains(&chosen), "{chosen}: {words:?}");
            let mut all = [words, rest].concat();
            all.sort_unstable();
            assert_eq!(all, (0..KINDS.len()).collect::<Vec<_>>());
        }
        // The others keep their order.
        assert_eq!(words(EntryStep::Full, 5).parted().0, [5, 0, 1, 2]);
        assert_eq!(words(EntryStep::Full, 2).parted().0, [0, 1, 2, 3]);
    }

    /// Beside the words "More" opens the rest, and "from a message" stands
    /// first. That is no kind, so it has no digit.
    #[test]
    fn more_opens_the_rest() {
        let mut words = words(EntryStep::Full, 0).from_message();
        words.apart = Some(APART);
        let rows = labels(&words, false);
        assert_eq!(
            rows,
            [
                ("Fill in from a message".into(), KindPick::FromMessage),
                ("Server".into(), KindPick::Kind(4)),
                ("Remote access".into(), KindPick::Kind(5)),
            ]
        );
        let ends: Vec<_> = words
            .rows(false)
            .into_iter()
            .map(|(row, _)| row.end)
            .collect();
        assert_eq!(
            ends,
            [End::Keys("shift-cmd-v"), End::Digit(1), End::Digit(2)]
        );
    }

    /// One word opens all of the kinds in a narrow entry: first the usual
    /// ones, and the rest behind "More" in the same list, with digits that go
    /// on.
    #[test]
    fn one_word_opens_all_of_them() {
        let narrow = words(EntryStep::Narrow, 0).from_message();
        let first = labels(&narrow, false);
        assert_eq!(first[0].1, KindPick::FromMessage);
        assert_eq!(first.len(), 6);
        assert_eq!(first[5], ("More".into(), KindPick::More));
        let all: Vec<_> = narrow.rows(true);
        let digits: Vec<_> = all.iter().map(|(row, _)| row.end.clone()).collect();
        assert_eq!(digits[0], End::KeysUnseen("shift-cmd-v"));
        assert_eq!(digits[1..], [1, 2, 3, 4, 5, 6].map(End::Digit));
        // An entry that exists is one word at every width, and a message would
        // write over what is in it.
        let entry = words(EntryStep::Full, 1).from_message().of_entry();
        assert!(
            labels(&entry, true)
                .iter()
                .all(|(_, pick)| *pick != KindPick::FromMessage)
        );
    }

    /// Only one digit can be pressed.
    #[test]
    fn a_tenth_kind_has_no_digit() {
        let kinds = (0..11).map(|at| KindChoice::new(FpIcon::TypeNote, format!("Kind {at}")));
        let words = KindWords::new("kind", EntryShape::of(EntryStep::Narrow), kinds, 11, 0);
        let ends: Vec<_> = words
            .rows(true)
            .into_iter()
            .map(|(row, _)| row.end)
            .collect();
        assert_eq!(ends[8], End::Digit(9));
        assert_eq!(ends[9..], [End::Nothing, End::Nothing]);
    }

    /// Whoever is on the words when one takes their place, because a longer
    /// kind is chosen or the window is narrower, is on that one.
    #[gpui::test]
    fn the_keyboard_goes_to_the_word_that_is_left(cx: &mut TestAppContext) {
        let step = Rc::new(std::cell::Cell::new(EntryStep::Full));
        let (now, focus) = (step.clone(), cx.update(|cx| cx.focus_handle()));
        let word = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            words(now.get(), 1)
                .on_pick(|_, _, _| {})
                .on_open(|_, _, _| {})
                .focus_handle(word.clone())
                .into_any_element()
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        };
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
        assert!(!cx.update(|window, _| focus.is_focused(window)));
        step.set(EntryStep::Narrow);
        draw(cx);
        assert!(cx.update(|window, _| focus.is_focused(window)));
        // Nobody who is elsewhere is taken there.
        step.set(EntryStep::Full);
        draw(cx);
        cx.update(|window, cx| window.blur(cx));
        step.set(EntryStep::Narrow);
        draw(cx);
        assert!(!cx.update(|window, _| focus.is_focused(window)));
    }

    /// The words end with the fields below them: they stand closer where that
    /// helps, and one word stands for all of them where it does not.
    #[gpui::test]
    fn the_words_end_with_the_fields(cx: &mut TestAppContext) {
        let mut seen = Vec::new();
        for width in (521..=628).step_by(3) {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let mut kinds = KINDS.map(|(icon, words)| KindChoice::new(icon, words));
                kinds[3].words = "Credit card".into();
                let shape = EntryShape::for_width(px(width as f32), px(13.));
                let words = KindWords::new("kind", shape, kinds, 5, 0).on_pick(|_, _, _| {});
                let words = words.on_open(|_, _, _| {});
                div().w(px(600.)).child(words).into_any_element()
            });
            let room = EntryShape::for_width(px(width as f32), px(13.)).value_room();
            let Some(first) = cx.debug_bounds("fp-kind-0") else {
                seen.push(None);
                continue;
            };
            let next = cx.debug_bounds("fp-kind-1").expect("the second");
            let more = cx.debug_bounds("fp-word").expect("the last word");
            let end = more.right() - px(dimension::SPACE_6);
            assert!(end <= px(room + 1.), "{width}: {end:?} of {room}");
            seen.push(Some(f32::from(next.left() - first.right()).round() as i32));
        }
        seen.dedup();
        assert_eq!(seen, [None, Some(13), Some(18)]);
    }

    /// Without kinds behind the words there is no "More".
    #[gpui::test]
    fn a_few_kinds_need_no_more(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let kinds = KINDS[..2]
                .iter()
                .map(|(icon, words)| KindChoice::new(*icon, *words));
            KindWords::new("kind", EntryShape::default(), kinds, 4, 0)
                .on_pick(|_, _, _| {})
                .into_any_element()
        });
        let names: Vec<_> = said
            .iter()
            .filter(|node| node.role != Role::RadioGroup)
            .map(|node| node.name.as_str())
            .collect();
        assert_eq!(names, ["Web login", "Note"]);
    }

    type Picked = Rc<RefCell<Vec<KindPick>>>;
    type Opened = Rc<RefCell<Vec<Option<usize>>>>;

    fn window(
        cx: &mut TestAppContext,
        step: EntryStep,
        chosen: usize,
        open: Option<KindsOpen>,
    ) -> (Picked, Opened, &mut VisualTestContext) {
        let (picked, opened) = (Picked::default(), Opened::default());
        let (picks, opens) = (picked.clone(), opened.clone());
        let cx = probe::window(cx, move |_, _| {
            let (picks, opens) = (picks.clone(), opens.clone());
            let words = words(step, chosen)
                .from_message()
                .open(open)
                .on_pick(move |pick, _, _| picks.borrow_mut().push(pick))
                .on_open(move |at, _, _| opens.borrow_mut().push(at));
            div()
                .p(px(40.))
                .w(px(640.))
                .h(px(500.))
                .child(words)
                .into_any_element()
        });
        (picked, opened, cx)
    }

    /// The words are one stop for Tab. The arrow keys choose the next one and
    /// stop at the ends, and so does a press.
    #[gpui::test]
    fn the_words_are_a_choice(cx: &mut TestAppContext) {
        let (picked, opened, cx) = window(cx, EntryStep::Full, 1, None);
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("right left");
        assert_eq!(picked.take(), [KindPick::Kind(2), KindPick::Kind(0)]);
        cx.simulate_keystrokes("cmd-right");
        assert_eq!(picked.take(), []);
        let note = cx.debug_bounds("fp-kind-3").expect("the last word");
        cx.simulate_click(note.center(), Modifiers::default());
        assert_eq!(picked.take(), [KindPick::Kind(3)]);
        // The next stop is "More".
        cx.update(|window, cx| window.focus_next(cx));
        heard::press(cx, "enter");
        assert_eq!(opened.take(), [Some(0)]);

        let (picked, _, cx) = window(cx, EntryStep::Full, 0, None);
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("left");
        assert_eq!(picked.take(), [], "it stops at the first");
    }

    /// The list of a narrow entry opens with its mark on the kind that is set.
    #[gpui::test]
    fn a_list_opens_on_the_kind(cx: &mut TestAppContext) {
        let (_, opened, cx) = window(cx, EntryStep::Narrow, 2, None);
        cx.update(|window, cx| window.focus_next(cx));
        heard::press(cx, "enter");
        // "From a message" is before the first kind.
        assert_eq!(opened.take(), [Some(3)]);
    }

    /// A row of the open list says what is taken, by its digit or a press.
    #[gpui::test]
    fn a_row_takes_its_kind(cx: &mut TestAppContext) {
        let open = Some(KindsOpen { at: 0, all: false });
        let (picked, opened, cx) = window(cx, EntryStep::Full, 0, open);
        let row = cx.debug_bounds("fp-drop-row-1").expect("the first kind");
        cx.simulate_click(row.center(), Modifiers::default());
        let message = cx.debug_bounds("fp-drop-row-0").expect("the first row");
        cx.simulate_click(message.center(), Modifiers::default());
        assert_eq!(picked.take(), [KindPick::Kind(4), KindPick::FromMessage]);
        assert_eq!(opened.take(), [], "the caller closes the list");
    }

    /// The words are radio buttons in a group, and the one that is set says so.
    #[gpui::test]
    fn the_words_say_what_they_are(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            words(EntryStep::Full, 1)
                .on_pick(|_, _, _| {})
                .on_open(|_, _, _| {})
                .into_any_element()
        });
        let radios: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::RadioButton)
            .map(|node| (&*node.name, node.toggled, node.place))
            .collect();
        let (on, off) = (accesskit::Toggled::True, accesskit::Toggled::False);
        assert_eq!(
            radios,
            [
                ("Web login", Some(off), Some((1, 4))),
                ("Note", Some(on), Some((2, 4))),
                ("Wi-Fi", Some(off), Some((3, 4))),
                ("Card", Some(off), Some((4, 4))),
            ]
        );
        let group = said.iter().find(|node| node.role == Role::RadioGroup);
        assert_eq!(group.expect("the group").name, "Kind");
        let more = said.iter().find(|node| node.role == Role::Button);
        assert_eq!(more.expect("More").expanded, Some(false));
    }
}
