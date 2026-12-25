//! What stands above the rows of the list: the title zone with the search and
//! the plus, the head with the name of the list, and the heads of its groups.
//!
//! The head has up to two lines. The first says what the list shows and how much of
//! it, and may offer the pick for one kind; while someone searches, the kinds
//! stand there as words with their counts, and those that have no room in a
//! pick at the end. The second is the voice of the list. At rest it explains
//! the marks of the vaults, otherwise it says what is new or that a copy
//! counts down, with one verb. There are no toasts: what concerns the list is
//! said here, and only here. With nothing to say, as with a single vault, the
//! line is not there and the first group starts right below the first line.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Div, Element, ElementId, Entity,
    Focusable as _, GlobalElementId, Hsla, InspectorElementId, InteractiveElement as _,
    IntoElement, LayoutId, ParentElement as _, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Style, Styled as _, Window,
    accesskit::{self, Live},
    div, linear_color_stop, linear_gradient, point,
    prelude::FluentBuilder as _,
    px, size,
};
use gpui_component::FocusableExt as _;
use gpui_component::input::{Input, InputState};

use super::super::AccessibilityId;
use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::super::copy_thread::{CopyThread, ThreadState};
use super::super::keycap::{keys_text, parse_keys};
use super::control::{
    Press, QuietVerb, Tool, Underlay, VerbSize, VerbTone, inside_ring, keep_press, outside_ring,
};
use super::mark::VaultMark;
use super::name::{CutValue, FadingName, Fitting, Yielding, wrapped};
use super::nodes::{announced, spoken};
use crate::i18n::fmt;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The title zone of the list and of the entry, in points.
pub(super) const ZONE: f32 = 52.;

/// The two lines of the head, in points.
const LINE: f32 = 22.;

/// The text of a list starts this far from its edge, in pixels: a row stands
/// 8 from the edge and keeps 8 inside.
pub(super) const TEXT_EDGE: f32 = dimension::SPACE_16;

/// The search field of the list: a capsule that fills the title zone up to
/// the plus.
#[derive(IntoElement)]
pub struct SearchCapsule {
    id: ElementId,
    name: SharedString,
    state: Entity<InputState>,
    keys: Option<&'static str>,
    clear: Option<(SharedString, ClickHandler)>,
    accessibility_id: Option<AccessibilityId>,
}

impl SearchCapsule {
    /// `name` is what VoiceOver reads; the placeholder of `state` says it on
    /// the screen. Panics on an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        state: &Entity<InputState>,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a search field needs a name");
        Self {
            id: id.into(),
            name,
            state: state.clone(),
            keys: None,
            clear: None,
            accessibility_id: None,
        }
    }

    /// The keys that lead here, shown at the end while the field is empty.
    pub fn keys(mut self, keys: &'static str) -> Self {
        self.keys = Some(keys);
        self
    }

    /// The button that empties the field, there while it has text.
    pub fn on_clear(
        mut self,
        name: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.clear = Some((name.into(), Rc::new(handler)));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }
}

impl RenderOnce for SearchCapsule {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let focus = self.state.focus_handle(cx);
        let focused = focus.is_focused(window);
        let empty = self.state.read(cx).value().is_empty();
        let on = focused || !empty;
        let input = Input::new(&self.state)
            .id((self.id.clone(), "input"))
            .aria_label(self.name)
            .appearance(false)
            .focus_ring(false)
            .when_some(self.accessibility_id.as_ref(), |input, id| {
                id.apply_to_input(input)
            });
        let input = input.px_0().text_style(TextStyle::Body);
        // All of the capsule is the field: the glyph, the keys and the edge.
        keep_press(div(), focus.clone())
            .cursor_text()
            .debug_selector(|| "fp-search-capsule".into())
            .relative()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .gap(u(dimension::SPACE_8))
            .h(u(32.))
            .pl(u(10.))
            .pr(u(dimension::SPACE_12))
            .rounded_full()
            .bg(if on {
                colors.bg_entry.hsla
            } else {
                colors.bg_hover.hsla
            })
            .child(
                glyph(FpIcon::Search, IconSize::Standard16).text_color(if on {
                    colors.text_secondary.hsla
                } else {
                    colors.text_tertiary.hsla
                }),
            )
            .child(div().flex_1().min_w(px(0.)).child(input))
            .when(empty && !focused, |this| {
                this.children(self.keys.map(|keys| {
                    div()
                        .flex_none()
                        .text_style(TextStyle::Caption)
                        .text_color(colors.text_tertiary.hsla)
                        .child(keys_text(&parse_keys(keys)))
                }))
            })
            .when(!empty, |this| {
                this.children(self.clear.map(|(name, handler)| {
                    div().flex_none().mr(u(-dimension::SPACE_6)).child(
                        Tool::new((self.id, "clear"), FpIcon::Close, name)
                            .in_field()
                            .on(Underlay::Entry)
                            .on_click(move |event, window, cx| {
                                // The button goes with the text, so the focus
                                // goes to the field, unless the caller moves
                                // it on.
                                window.focus(&focus, cx);
                                handler(event, window, cx)
                            }),
                    )
                }))
            })
            .children(focused.then(|| inside_ring(colors.focus_ring.hsla, None)))
    }
}

/// The thread of a copy as the window shows it: what has run out stays as a
/// quiet line in patina under the copper.
#[derive(IntoElement)]
pub struct WindowThread {
    id: ElementId,
    state: ThreadState,
    on_clear: Option<ClickHandler>,
}

impl WindowThread {
    pub fn new(id: impl Into<ElementId>, state: ThreadState) -> Self {
        Self {
            id: id.into(),
            state,
            on_clear: None,
        }
    }

    /// Runs for a click on the running thread. The handler clears the copy.
    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for WindowThread {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let running = matches!(self.state, ThreadState::Running { .. });
        let thread = CopyThread::new(self.id, self.state);
        let thread = match self.on_clear {
            Some(clear) => thread.on_clear(move |event, window, cx| clear(event, window, cx)),
            None => thread,
        };
        div()
            .debug_selector(|| "fp-window-thread".into())
            .w_full()
            .rounded(px(1.))
            .when(running, |this| this.bg(colors.clipboard_thread_rest.hsla))
            .child(thread)
    }
}

/// The title zone of the list: the search, the plus, and the thread along its
/// lower edge.
#[derive(IntoElement)]
pub struct ListZone {
    search: SearchCapsule,
    leading: Option<AnyElement>,
    plus: Option<Tool>,
    thread: Option<AnyElement>,
}

impl ListZone {
    /// How high it is, in points.
    pub const HEIGHT: f32 = ZONE;

    pub fn new(search: SearchCapsule) -> Self {
        Self {
            search,
            leading: None,
            plus: None,
            thread: None,
        }
    }

    /// What stands before the search while the sidebar is hidden: room for the
    /// buttons of the window and the button that shows the sidebar.
    pub fn leading(mut self, element: impl IntoElement) -> Self {
        self.leading = Some(element.into_any_element());
        self
    }

    /// The button that makes a new entry.
    pub fn plus(mut self, tool: Tool) -> Self {
        self.plus = Some(tool.on(Underlay::List));
        self
    }

    /// The [`WindowThread`], or a view that draws one.
    pub fn thread(mut self, thread: impl IntoElement) -> Self {
        self.thread = Some(thread.into_any_element());
        self
    }
}

impl RenderOnce for ListZone {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .debug_selector(|| "fp-list-zone".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_4))
            .h(u(ZONE))
            .pl(px(if self.leading.is_some() {
                dimension::SPACE_12
            } else {
                dimension::SPACE_8
            }))
            .pr(u(10.))
            .children(self.leading)
            .child(self.search)
            .children(self.plus)
            .children(self.thread.map(|thread| {
                div()
                    .absolute()
                    .left(px(TEXT_EDGE))
                    .right(px(TEXT_EDGE))
                    .bottom(u(1.))
                    .child(thread)
            }))
    }
}

/// One kind to look at alone: a word with a count. Used while searching.
#[derive(IntoElement)]
pub struct KindWord {
    press: Press,
    count: usize,
    chosen: bool,
}

impl KindWord {
    pub fn new(id: impl Into<ElementId>, word: impl Into<SharedString>, count: usize) -> Self {
        Self {
            press: Press::new(id, word),
            count,
            chosen: false,
        }
    }

    /// Whether the list shows this kind alone, or all of them for the word
    /// "All".
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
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

impl RenderOnce for KindWord {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let word = self.press.name.clone();
        let count = fmt::count(self.count);
        self.press.name = format!("{word} {count}").into();
        let body = div()
            .debug_selector(|| "fp-kind-word".into())
            .relative()
            .flex()
            .max_w_full()
            .whitespace_nowrap()
            .text_style(TextStyle::Body)
            .line_height(u(20.))
            .font_features(tabular_figures())
            .rounded(px(dimension::RADIUS_XS))
            .text_color(colors.text_secondary.hsla)
            .hover(|style| style.text_color(colors.text_primary.hsla))
            .child(
                div()
                    .flex()
                    .min_w(px(0.))
                    .when(self.chosen, |this| {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.text_primary.hsla)
                    })
                    .child(CutValue::at_end(word)),
            )
            // The word says more than the count, which is part of the name
            // for VoiceOver.
            .child(Yielding::new(
                div()
                    .pl(u(dimension::SPACE_4))
                    .when(self.chosen, |this| {
                        this.text_color(colors.text_primary.hsla)
                    })
                    .child(count),
            ));
        let (button, ringed) = self.press.make(body, window, cx);
        spoken(
            button
                .active(|style| style.opacity(PRESSED_OPACITY))
                .aria_toggled(if self.chosen {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                }),
        )
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))))
    }
}

/// What the first line of the head says.
enum Title {
    Named(SharedString, Option<SharedString>),
    Kinds(Vec<KindWord>, Box<QuietVerb>),
}

/// What the list has to say, on the second line of its head.
pub enum Voice {
    /// The marks of the vaults with their names and counts. Those that have no
    /// room are left out from the end, with how many they are and a tooltip
    /// with all of them.
    Legend(Vec<(VaultMark, SharedString)>),
    /// A sentence, such as "In all open vaults".
    Words(SharedString),
    /// A sentence with a way from here: "115 old, 42 new" and "Back". It is
    /// not news, so VoiceOver does not read it out by itself. Where the first
    /// wording has no room beside the verb it is the second.
    Leads([SharedString; 2], Box<QuietVerb>),
    /// What happened, with what to do about it: "3 new since 9:10" and
    /// "Show". VoiceOver reads it out when it comes up and when it changes.
    News(SharedString, Option<Box<QuietVerb>>),
    /// Why nothing happened. Nothing else says it, so all of `words` shows, in
    /// as many lines as [`ListHead::lines_of`] counts. VoiceOver reads out
    /// `says`, where a long name is not cut.
    Refusal {
        words: SharedString,
        says: SharedString,
    },
    /// What is wrong, in a few words, and stays so until somebody does
    /// something: "Not saved: disk full" and "What to do". Where that has no
    /// room it is the second wording, "Not saved".
    Trouble {
        words: [SharedString; 2],
        /// What VoiceOver reads out, which has room for all of it.
        says: SharedString,
        verb: Box<QuietVerb>,
    },
    /// A copy that counts down, while its own line is not on the screen.
    Copied {
        /// The time it has left: "Password copied, 7 s left". Where that has
        /// no room it is the second wording, "Copied, 7 s left".
        words: [SharedString; 2],
        /// What VoiceOver reads out, the same for as long as the copy runs:
        /// "Password copied, on the clipboard for 10 seconds".
        says: SharedString,
        /// "Clear now".
        clear: Box<QuietVerb>,
    },
}

/// The head of the list, 58 high, or a line less while the list has nothing
/// to say.
#[derive(IntoElement)]
pub struct ListHead {
    id: ElementId,
    title: Title,
    pick: Option<QuietVerb>,
    voice: Option<AnyElement>,
    lines: usize,
    offers_more: bool,
}

impl ListHead {
    /// How many lines `words` take in a list `wide` pixels wide.
    pub fn lines_of(words: &SharedString, wide: Pixels, window: &Window) -> usize {
        let run = window.text_style().to_run(words.len());
        let size = u(TextStyle::Callout.size()).to_pixels(window.rem_size());
        let room = Some(wide - px(2. * TEXT_EDGE));
        let text = window.text_system();
        let lines = text.shape_text(words.clone(), size, &[run], room, None);
        lines.map_or(1, |lines| {
            lines.iter().map(|it| it.wrap_boundaries().len() + 1).sum()
        })
    }

    /// How high it is, in points, with what it has to say in `lines`. The rows
    /// begin under it, in a view of their own. The head of a group brings the
    /// room over its rows with it. Rows without one (`grouped` is false) would
    /// stand right under the name of the list, so they begin a little lower.
    pub fn height(lines: usize, grouped: bool) -> f32 {
        let one = dimension::HEIGHT_LIST_HEAD - LINE;
        match (lines, grouped) {
            (0, true) => one,
            (0, false) => one + dimension::SPACE_8,
            (lines, _) => one + voice_height(lines),
        }
    }

    /// The name of the place and how many entries it has.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: Title::Named(name.into(), None),
            pick: None,
            voice: None,
            lines: 0,
            offers_more: false,
        }
    }

    /// The kinds with their counts, for a list that shows what was found, the
    /// word for all of them first. A search in a large vault finds more kinds
    /// than the list has room for. Then the last ones are left out and `all`
    /// stands at the end, the verb that opens a pick with every kind. The
    /// chosen kind stays.
    pub fn kinds(
        id: impl Into<ElementId>,
        kinds: impl IntoIterator<Item = KindWord>,
        all: QuietVerb,
    ) -> Self {
        Self {
            id: id.into(),
            title: Title::Kinds(kinds.into_iter().collect(), Box::new(all)),
            pick: None,
            voice: None,
            lines: 0,
            offers_more: false,
        }
    }

    pub fn count(mut self, entries: usize) -> Self {
        if let Title::Named(_, count) = &mut self.title {
            *count = Some(fmt::count(entries).into());
        }
        self
    }

    /// The pick has choices beside the kinds. Its verb stands behind the
    /// kinds then, also when each of them has room.
    pub fn offers_more(mut self, more: bool) -> Self {
        self.offers_more = more;
        self
    }

    /// The verb that opens the pick for one kind. Only for a list with more
    /// than one.
    pub fn pick(mut self, verb: QuietVerb) -> Self {
        self.pick = Some(verb.size(VerbSize::Head).on(Underlay::List));
        self
    }

    pub fn voice(self, voice: Voice) -> Self {
        let line = VoiceLine {
            id: (self.id.clone(), "voice").into(),
            voice,
        };
        self.voice_view(line)
    }

    /// The voice drawn by a view of its own, for a sentence that counts down:
    /// a [`LiveLine`](super::LiveLine) around a [`VoiceLine`].
    pub fn voice_view(mut self, view: impl IntoElement) -> Self {
        self.voice = Some(view.into_any_element());
        self.lines = self.lines.max(1);
        self
    }

    /// How many lines a [`Voice::Refusal`] takes.
    pub fn lines(mut self, lines: usize) -> Self {
        self.lines = lines;
        self
    }
}

/// How high `lines` of the voice are, in points.
fn voice_height(lines: usize) -> f32 {
    LINE + lines.saturating_sub(1) as f32 * TextStyle::Callout.line_height()
}

/// The second line of the head on its own.
#[derive(IntoElement)]
pub struct VoiceLine {
    id: ElementId,
    voice: Voice,
}

impl VoiceLine {
    pub fn new(id: impl Into<ElementId>, voice: Voice) -> Self {
        Self {
            id: id.into(),
            voice,
        }
    }
}

impl RenderOnce for VoiceLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let surface = colors.bg_window.hsla;
        let line = div()
            .debug_selector(|| "fp-list-voice".into())
            .flex()
            .items_center()
            .w_full()
            .h(u(LINE))
            .gap(u(dimension::SPACE_16))
            .whitespace_nowrap()
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(colors.text_secondary.hsla);
        match self.voice {
            Voice::Legend(marks) => {
                let marks: Vec<_> = marks
                    .into_iter()
                    .filter(|(_, words)| !words.is_empty())
                    .collect();
                let words: Vec<&str> = marks.iter().map(|(_, words)| words.as_ref()).collect();
                let whole: SharedString = words.join(", ").into();
                spoken(line.id(self.id).role(Role::Label).aria_value(whole.clone()))
                    .child(legend(&marks, whole, surface))
                    .into_any_element()
            }
            Voice::Words(words) => {
                spoken(line.id(self.id).role(Role::Label).aria_value(words.clone()))
                    .child(FadingName::new(words, surface).fill())
                    .into_any_element()
            }
            Voice::Leads(words, verb) => {
                let high = u(TextStyle::Callout.line_height());
                let sentence = div()
                    .id(self.id)
                    .role(Role::Label)
                    .aria_value(words[0].clone())
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .child(Fitting::new(words, high).saying_less());
                line.child(spoken(sentence))
                    .child(at_the_end(verb))
                    .into_any_element()
            }
            Voice::Refusal { words, says } => {
                let above = (LINE - TextStyle::Callout.line_height()) / 2.;
                let drawn = wrapped(words)
                    .debug_selector(|| "fp-list-refusal".into())
                    .min_w(px(0.));
                let line = line.h_auto().py(u(above)).whitespace_normal();
                read_out(line, self.id, drawn, says, None).into_any_element()
            }
            Voice::News(words, verb) => {
                let drawn = FadingName::new(words.clone(), surface).fill();
                read_out(line, self.id, drawn, words, verb).into_any_element()
            }
            Voice::Trouble { words, says, verb } => {
                let sign = glyph(FpIcon::StatusDanger, IconSize::Chip12)
                    .flex_none()
                    .mr(u(dimension::SPACE_6 - dimension::SPACE_16))
                    .text_color(colors.status_danger_text.hsla);
                let line = line.text_color(colors.text_primary.hsla).child(sign);
                let drawn = Fitting::new(words, u(TextStyle::Callout.line_height())).saying_less();
                read_out(line, self.id, drawn, says, Some(verb)).into_any_element()
            }
            Voice::Copied { words, says, clear } => {
                let drawn = Fitting::new(words, u(TextStyle::Callout.line_height())).saying_less();
                read_out(line, self.id, drawn, says, Some(clear)).into_any_element()
            }
        }
    }
}

/// The most vaults a legend is tried with. A list is never wide enough for
/// more.
const LEGEND_MAX: usize = 10;

/// The vaults of `marks`, as many as there is room for from the first on, and
/// how many are left out. The last one left fades.
fn legend(marks: &[(VaultMark, SharedString)], whole: SharedString, surface: Hsla) -> Fitting {
    let most = marks.len().min(LEGEND_MAX);
    let first = |shown: usize| {
        let rest = marks.len() - shown;
        div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_16))
            .children(marks[..shown].iter().map(|(mark, words)| {
                div()
                    .debug_selector(|| "fp-legend-vault".into())
                    .flex()
                    .min_w(px(0.))
                    .items_center()
                    .gap(u(dimension::SPACE_6))
                    .child(*mark)
                    .child(FadingName::new(words.clone(), surface))
            }))
            .when(rest > 0, |this| {
                this.child(div().flex_none().child(format!("+{rest}")))
            })
    };
    let height = u(TextStyle::Callout.line_height());
    Fitting::of((1..=most).rev().map(first), whole, height)
}

/// `line` with a sentence that VoiceOver reads out as `says`, and its verb.
fn read_out(
    line: Div,
    id: ElementId,
    drawn: impl IntoElement,
    says: SharedString,
    verb: Option<Box<QuietVerb>>,
) -> Div {
    let sentence = div().id(id).flex().flex_1().min_w(px(0.)).child(drawn);
    line.child(announced(sentence, says, Live::Polite))
        .children(verb.map(at_the_end))
}

/// The verb of the second line. Its word ends where the line does.
fn at_the_end(verb: Box<QuietVerb>) -> Div {
    div().flex_none().mr(u(-dimension::SPACE_8)).child(
        verb.size(VerbSize::Head)
            .tone(VerbTone::Primary)
            .on(Underlay::List),
    )
}

/// Which of the kinds a head has room for, as places in their row. `widths`
/// has the width of each, `gap` lies between two, and `pick` is what the pick
/// for all of them needs, which shows as soon as one is left out, or
/// `always`. The last
/// ones go first; the first, which is "All", and the chosen one stay as long
/// as there is any room.
fn kinds_with_room(
    widths: &[Pixels],
    chosen: Option<usize>,
    gap: Pixels,
    pick: Pixels,
    always: bool,
    room: Pixels,
) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..widths.len()).collect();
    let wide = |shown: &[usize]| {
        let words = shown.iter().fold(px(0.), |sum, at| sum + widths[*at]);
        words + gap * shown.len().saturating_sub(1) as f32
    };
    let beside_the_pick = room - pick;
    if wide(&shown) <= if always { beside_the_pick } else { room } {
        return shown;
    }
    let room = beside_the_pick;
    while shown.len() > 1 && wide(&shown) > room {
        let last = shown
            .iter()
            .rposition(|at| *at != 0 && Some(*at) != chosen)
            .unwrap_or(0);
        shown.remove(last);
    }
    shown
}

/// The kinds of a head in one line: as many as there is room for, and the
/// pick for all of them at the end when some are left out. The last one left
/// is cut before it reaches the pick.
struct KindLine {
    kinds: Vec<AnyElement>,
    chosen: Option<usize>,
    all: AnyElement,
    shown: Vec<usize>,
    /// The pick has something the line has not.
    offers_more: bool,
    picks: bool,
}

impl KindLine {
    fn new(kinds: Vec<KindWord>, all: QuietVerb, offers_more: bool) -> Self {
        Self {
            chosen: kinds.iter().position(|kind| kind.chosen),
            kinds: kinds
                .into_iter()
                .map(|kind| kind.into_any_element())
                .collect(),
            all: all
                .size(VerbSize::Head)
                .on(Underlay::List)
                .into_any_element(),
            shown: Vec::new(),
            offers_more,
            picks: false,
        }
    }
}

impl IntoElement for KindLine {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for KindLine {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style {
            flex_grow: 1.,
            flex_basis: px(0.).into(),
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        style.size.height = u(LINE).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let sizes: Vec<_> = self
            .kinds
            .iter_mut()
            .map(|kind| kind.layout_as_root(free, window, cx))
            .collect();
        let widths: Vec<_> = sizes.iter().map(|size| size.width).collect();
        let pick = self.all.layout_as_root(free, window, cx);
        let gap = u(dimension::SPACE_16).to_pixels(window.rem_size());
        self.shown = kinds_with_room(
            &widths,
            self.chosen,
            gap,
            pick.width,
            self.offers_more,
            bounds.size.width,
        );
        self.picks = self.offers_more || self.shown.len() < self.kinds.len();
        let middle = |height: Pixels| bounds.top() + (bounds.size.height - height) / 2.;
        let mut left = bounds.left();
        if let [only] = self.shown[..] {
            // Alone it may still be too long, and then its word is cut.
            let room = bounds.size.width - if self.picks { pick.width } else { px(0.) };
            if widths[only] > room {
                let room = size(AvailableSpace::Definite(room.max(px(0.))), free.height);
                self.kinds[only].layout_as_root(room, window, cx);
            }
        }
        for at in &self.shown {
            let origin = point(left, middle(sizes[*at].height));
            self.kinds[*at].prepaint_at(origin, window, cx);
            left += widths[*at] + gap;
        }
        if self.picks {
            // The word of the pick ends where the head ends.
            let inset = u(dimension::SPACE_8).to_pixels(window.rem_size());
            let origin = point(bounds.right() + inset - pick.width, middle(pick.height));
            self.all.prepaint_at(origin, window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        for at in &self.shown {
            self.kinds[*at].paint(window, cx);
        }
        if self.picks {
            self.all.paint(window, cx);
        }
    }
}

impl RenderOnce for ListHead {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let one = div()
            .debug_selector(|| "fp-list-title".into())
            .flex()
            .items_center()
            .h(u(LINE));
        let one = match self.title {
            // Nothing to show is nothing to read out.
            Title::Named(name, None) if name.is_empty() => one,
            Title::Named(name, count) => {
                let says: SharedString = match &count {
                    Some(count) if name.is_empty() => count.clone(),
                    Some(count) => format!("{name}, {count}").into(),
                    None => name.clone(),
                };
                one.child(
                    spoken(
                        div()
                            .id(self.id)
                            .role(Role::Heading)
                            .aria_label(says)
                            .flex()
                            .min_w(px(0.)),
                    )
                    .text_style(TextStyle::Title3)
                    .child(FadingName::new(name, colors.bg_window.hsla)),
                )
                .children(count.map(|count| {
                    div()
                        .flex_none()
                        .pl(u(dimension::SPACE_6))
                        .pt(u(1.))
                        .text_style(TextStyle::Body)
                        .line_height(u(20.))
                        .font_features(tabular_figures())
                        .text_color(colors.text_secondary.hsla)
                        .child(count)
                }))
            }
            Title::Kinds(kinds, all) => one.child(KindLine::new(kinds, *all, self.offers_more)),
        };
        let height = Self::height(self.lines, true);
        div()
            .debug_selector(|| "fp-list-head".into())
            .flex_none()
            .h(u(height))
            .pt(u(dimension::SPACE_8))
            .px(px(TEXT_EDGE))
            .text_color(colors.text_primary.hsla)
            .child(one.children(self.pick.map(|verb| {
                div()
                    .flex_none()
                    .ml_auto()
                    .mr(u(-dimension::SPACE_8))
                    .child(verb)
            })))
            .children(self.voice)
    }
}

/// The head of a group of rows. It writes no node: the names of the rows say
/// what the group says.
#[derive(IntoElement)]
pub struct GroupHead {
    name: SharedString,
    compact: bool,
    sticks: bool,
    pushed: Pixels,
}

/// How far a head has gone up when its name stands where the head that sticks
/// has it, in points: over rows of two lines and over compact ones. There the
/// two change places.
pub const GROUP_HEAD_STICKS: (f32, f32) = (
    dimension::SPACE_12 - dimension::SPACE_6,
    dimension::SPACE_8 - dimension::SPACE_6,
);

/// The height of a group head over rows of two lines and over compact rows,
/// in points.
pub const GROUP_HEAD: (f32, f32) = (34., 28.);

/// How far down a head that sticks hides the rows under it, in points. Below
/// it fades.
const SOLID: f32 = 22.44;

impl GroupHead {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            compact: false,
            sticks: false,
            pushed: px(0.),
        }
    }

    /// Over rows of one line.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// The head as it stands at the top of the rows while its group is under
    /// it: over a short fade, in the color of a label. It lies over the rows,
    /// as wide as the list, and a press on it is not one on the row it hides.
    pub fn sticks(mut self) -> Self {
        self.sticks = true;
        self
    }

    /// How far the next head has pushed the one that sticks up and out.
    pub fn pushed(mut self, by: Pixels) -> Self {
        self.pushed = by;
        self
    }
}

impl RenderOnce for GroupHead {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let surface = colors.bg_window.hsla;
        let (height, top) = if self.compact {
            (GROUP_HEAD.1, dimension::SPACE_8)
        } else {
            (GROUP_HEAD.0, dimension::SPACE_12)
        };
        div()
            .debug_selector(|| "fp-group-head".into())
            .flex()
            .flex_none()
            // The fade of a long name is as high as the name and no higher.
            .items_start()
            .text_style(TextStyle::Caption)
            .map(|this| {
                if self.sticks {
                    this.absolute()
                        .top(-self.pushed)
                        .left_0()
                        .right_0()
                        .h(u(height))
                        .pt(u(dimension::SPACE_6))
                        .px(px(TEXT_EDGE))
                        .text_color(colors.text_secondary.hsla)
                        // Solid behind the word, then out.
                        .bg(linear_gradient(
                            0.,
                            linear_color_stop(surface.opacity(0.), 0.),
                            linear_color_stop(surface, 1. - SOLID / height),
                        ))
                        // The wheel still scrolls the rows.
                        .child(
                            div()
                                .debug_selector(|| "fp-group-band".into())
                                .absolute()
                                .top_0()
                                .left_0()
                                .w_full()
                                .h(u(SOLID))
                                .block_mouse_except_scroll(),
                        )
                } else {
                    this.w_full()
                        .h(u(height))
                        .pt(u(top))
                        .px(px(dimension::SPACE_8))
                        .text_color(colors.text_tertiary.hsla)
                }
            })
            .child(FadingName::new(self.name, surface).fill())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, TestAppContext, point};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    /// The head says the name with the count and what is new, and a legend the
    /// names and counts it shows: the dots say nothing. A group head says
    /// nothing either, since the rows say what the group does.
    #[gpui::test]
    fn the_head_says_its_name_and_what_is_new(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            div()
                .child(
                    ListHead::new("one", "Nordhafen AG")
                        .count(1_210)
                        .voice(Voice::Legend(vec![(VaultMark::own(), "Personal 1".into())])),
                )
                .child(ListHead::new("two", "All entries").voice(Voice::News(
                    "3 new since 9:10".into(),
                    Some(Box::new(QuietVerb::new("show", "Show"))),
                )))
                .child(GroupHead::new("EWM"))
                .child(GroupHead::new("EWM").sticks())
                .into_any_element()
        });
        assert_eq!(
            heard::read_out(&said),
            [("3 new since 9:10", Live::Polite)],
            "what is new is read out"
        );
        let said: Vec<_> = said
            .iter()
            .map(|node| (node.role, node.name.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (Role::Heading, "Nordhafen AG, 1,210"),
                (Role::Label, ""),
                (Role::Heading, "All entries"),
                (Role::Label, ""),
                (Role::Button, "Show"),
            ]
        );
    }

    /// The second line is there for VoiceOver too, whatever it says, and only
    /// what happens is read out by itself. A name that is missing leaves no
    /// comma behind.
    #[gpui::test]
    fn the_second_line_is_heard(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let legend = ["Personal 1", "", "Team Hafen 8"];
            let legend = legend.map(|words| (VaultMark::own(), words.into()));
            div()
                .child(VoiceLine::new("legend", Voice::Legend(legend.into())))
                .child(VoiceLine::new(
                    "words",
                    Voice::Words("In all open vaults".into()),
                ))
                .child(VoiceLine::new(
                    "leads",
                    Voice::Leads(
                        ["13 old, 3 new".into(), "13 old".into()],
                        Box::new(QuietVerb::new("back", "Back")),
                    ),
                ))
                .child(ListHead::new("head", "").count(12))
                .child(ListHead::new("none", ""))
                .into_any_element()
        });
        let values: Vec<_> = said.iter().map(|node| node.value.as_str()).collect();
        assert_eq!(
            values,
            [
                "Personal 1, Team Hafen 8",
                "In all open vaults",
                "13 old, 3 new",
                "",
                ""
            ]
        );
        assert!(said[..3].iter().all(|node| node.role == Role::Label));
        let last = [&said[3], &said[4]].map(|node| node.name.as_str());
        assert_eq!(last, ["Back", "12"]);
        assert_eq!(heard::read_out(&said), []);
    }

    /// Beside the verb the sentence says less before it is cut.
    #[gpui::test]
    fn a_line_that_leads_says_less_without_room(cx: &mut TestAppContext) {
        for (wide, short) in [(400., false), (240., true)] {
            let cx = probe::window(cx, move |_, _| {
                let words = ["13 of 5,012 answered".into(), "13 done".into()];
                let verb = Box::new(QuietVerb::new("all", "All at once"));
                let line = VoiceLine::new("leads", Voice::Leads(words, verb));
                div().w(px(wide)).child(line).into_any_element()
            });
            let whole = cx.debug_bounds("fp-wording-0").is_some();
            let less = cx.debug_bounds("fp-wording-last");
            assert_eq!((whole, less.is_some()), (!short, short), "{wide}");
            if let Some(less) = less {
                assert!(less.size.width < px(70.), "all of it");
            }
        }
    }

    /// A legend shows whole names, as many as there is room for, and says how
    /// many are left out. All of them are in the tooltip. One vault with a
    /// long name fades.
    #[gpui::test]
    fn a_legend_leaves_vaults_out_and_crushes_none(cx: &mut TestAppContext) {
        let names = ["Privat 12", "Team Beratung 148", "Familie 9", "Verein 31"];
        let long = "Gemeinschaftstresor Hauptverwaltung Nord 1204";
        for (vaults, width, tips) in [
            (names.to_vec(), 600., false),
            (names.to_vec(), 300., true),
            (names.repeat(4), 300., true),
            (names.repeat(4), 90., true),
            (vec![long], 160., true),
            (vec![long, long], 160., true),
        ] {
            let count = vaults.len();
            let cx = probe::window(cx, move |_, _| {
                let marks = vaults.iter().map(|name| (VaultMark::own(), (*name).into()));
                let voice = Voice::Legend(marks.collect());
                div()
                    .w(px(width))
                    .child(VoiceLine::new("legend", voice))
                    .into_any_element()
            });
            let last = cx.debug_bounds("fp-legend-vault").expect("a vault");
            assert!(last.right() <= px(width), "{count} in {width}: {last:?}");
            assert!(last.size.width > px(40.), "{count} in {width}: {last:?}");
            let line = cx.debug_bounds("fp-list-voice").expect("the line");
            let at = point(px(20.), line.center().y);
            let tip = heard::tooltip_at(cx, at);
            assert_eq!(tip.is_some(), tips, "{count} in {width}");
        }
    }

    /// A press anywhere in the capsule is one in the field, and the button
    /// that empties it gives the focus back to it, also from the keyboard.
    #[gpui::test]
    fn the_search_keeps_the_focus(cx: &mut TestAppContext) {
        type Kept = Rc<std::cell::RefCell<Option<Entity<InputState>>>>;
        let kept: Kept = Rc::default();
        let slot = kept.clone();
        let cx = probe::window(cx, move |window, cx| {
            let search = window.use_keyed_state("search", cx, InputState::new);
            slot.replace(Some(search.clone()));
            let state = search.clone();
            div()
                .w(px(320.))
                .child(
                    SearchCapsule::new("search", "Search", &search)
                        .keys("cmd-f")
                        .on_clear("Clear", move |_, window, cx| {
                            state.update(cx, |state, cx| state.set_value("", window, cx));
                        }),
                )
                .into_any_element()
        });
        let state = kept.borrow().clone().expect("the field");
        let focused = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| state.focus_handle(cx).is_focused(window))
        };
        let capsule = cx.debug_bounds("fp-search-capsule").expect("the field");
        for x in [capsule.left() + px(4.), capsule.right() - px(4.)] {
            cx.update(|window, cx| window.blur(cx));
            cx.simulate_click(point(x, capsule.center().y), Modifiers::default());
            assert!(focused(cx), "at {x:?}");
        }
        cx.simulate_input("ewm");
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let clear = cx.debug_bounds("fp-tool").expect("the button");
        let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
        assert!(clear.size.height <= unit * 24.5, "it fits the capsule");
        cx.update(|window, cx| window.focus_next(cx));
        assert!(!focused(cx), "the button is a stop");
        heard::press(cx, "enter");
        assert!(focused(cx), "back in the field");
        assert!(cx.update(|_, cx| state.read(cx).value().is_empty()));
    }

    /// A copy that counts down in the head is read out once. The seconds only
    /// show.
    #[gpui::test]
    fn a_copy_in_the_head_is_read_out_once(cx: &mut TestAppContext) {
        for left in [9, 8] {
            let said = heard::of(cx, move |_, _| {
                VoiceLine::new(
                    "voice",
                    Voice::Copied {
                        words: ["Password copied", "Copied"]
                            .map(|copied| format!("{copied}, {left} s left").into()),
                        says: "Password copied, on the clipboard for 10 seconds".into(),
                        clear: Box::new(QuietVerb::new("clear", "Clear now")),
                    },
                )
                .into_any_element()
            });
            assert_eq!(
                heard::read_out(&said),
                [(
                    "Password copied, on the clipboard for 10 seconds",
                    Live::Polite
                )]
            );
            assert_eq!(heard::names(&said), ["", "Clear now"]);
        }
    }

    /// How long a copy is there is never cut: a long field gives way to it, and
    /// stands in the tooltip.
    #[gpui::test]
    fn the_seconds_of_a_copy_have_room(cx: &mut TestAppContext) {
        const LONG: &str = "Voriges Passwort kopiert, noch 12 s";
        for (width, short) in [(500., false), (276., true)] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(15.));
                let voice = Voice::Copied {
                    words: [LONG.into(), "Kopiert, noch 12 s".into()],
                    says: "".into(),
                    clear: Box::new(QuietVerb::new("clear", "Jetzt leeren")),
                };
                div()
                    .w(px(width))
                    .child(VoiceLine::new("voice", voice))
                    .into_any_element()
            });
            let words = if short {
                "fp-wording-last"
            } else {
                "fp-wording-0"
            };
            let words = cx.debug_bounds(words).expect("the words");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(words.right() <= verb.left(), "{width}: {words:?} {verb:?}");
            let tip = heard::tooltip_at(cx, words.center());
            assert_eq!(tip.is_some(), short, "{width}");
        }
    }

    /// The kinds that have no room are left out from the end, never the first
    /// or the chosen one, and the pick then has room beside the rest.
    #[test]
    fn the_last_kinds_give_way_to_the_pick() {
        let widths = [40., 50., 60., 70.].map(px);
        let shown =
            |room: f32, chosen| kinds_with_room(&widths, chosen, px(10.), px(30.), false, px(room));
        assert_eq!(shown(250., Some(0)), [0, 1, 2, 3], "exactly the room");
        assert_eq!(shown(249., Some(0)), [0, 1, 2]);
        assert_eq!(shown(200., Some(0)), [0, 1, 2]);
        assert_eq!(shown(199., Some(0)), [0, 1]);
        assert_eq!(shown(199., Some(3)), [0, 3], "the chosen one stays");
        assert_eq!(shown(120., Some(3)), [3], "at last alone");
        assert_eq!(shown(10., None), [0], "never nothing");
        assert!(kinds_with_room(&[], None, px(10.), px(30.), false, px(0.)).is_empty());
    }

    /// Every kind there is, in the narrowest list and in large text: nothing
    /// sticks out of the head, and the pick stands at its end.
    #[gpui::test]
    fn many_kinds_stay_inside_the_head(cx: &mut TestAppContext) {
        let words = [
            "Alle",
            "SAP",
            "Web",
            "Server",
            "Datenbank",
            "Fernzugang",
            "Notizen",
        ];
        for (width, chosen) in [(300., 0), (300., 6), (345., 5), (900., 0)] {
            let cx = probe::window(cx, move |_, _| {
                let kinds = words.into_iter().enumerate().map(|(at, word)| {
                    KindWord::new(("kind", at), word, 100 + at).chosen(at == chosen)
                });
                let all = QuietVerb::new("all-kinds", "Weitere").opens(false);
                div()
                    .debug_selector(|| "list".into())
                    .w(px(width))
                    .child(ListHead::kinds("kinds", kinds, all))
                    .into_any_element()
            });
            let list = cx.debug_bounds("list").expect("the list");
            let pick = cx.debug_bounds("fp-quiet-verb");
            // The last kind that is drawn is the rightmost one.
            let last = cx.debug_bounds("fp-kind-word").expect("a kind");
            assert_eq!(pick.is_some(), width < 900., "{width}, {chosen}");
            let end = pick.map_or(list.right() - px(TEXT_EDGE), |pick| pick.left());
            assert!(last.right() <= end, "{width}, {chosen}: {last:?} {pick:?}");
            if let Some(pick) = pick {
                assert!(pick.right() <= list.right(), "{width}, {chosen}: {pick:?}");
            }
        }
    }

    /// The last kind left never lies under the pick, however long its word
    /// is. Then it is cut, with a tooltip.
    #[gpui::test]
    fn a_long_kind_keeps_off_the_pick(cx: &mut TestAppContext) {
        for (count, width) in [(1_usize, 160.), (2, 220.), (3, 180.)] {
            let cx = probe::window(cx, move |_, _| {
                let kinds = (0..count).map(|at| {
                    KindWord::new(("kind", at), "Zugangsdaten und Zertifikate", 10_000)
                        .chosen(at == 0)
                });
                let all = QuietVerb::new("all-kinds", "Alle Typen").opens(false);
                div()
                    .w(px(width))
                    .child(ListHead::kinds("kinds", kinds, all))
                    .into_any_element()
            });
            let kind = cx.debug_bounds("fp-kind-word").expect("a kind");
            let end = match cx.debug_bounds("fp-quiet-verb") {
                Some(pick) => pick.left(),
                None => px(width - TEXT_EDGE),
            };
            assert!(
                kind.right() <= end + px(0.5),
                "{count} in {width}: {kind:?}"
            );
            let at = point(kind.left() + px(8.), kind.center().y);
            assert!(heard::tooltip_at(cx, at).is_some(), "{count} in {width}");
        }
    }

    /// A kind is a button with its count that says whether it is chosen.
    #[gpui::test]
    fn a_kind_says_its_count_and_whether_it_is_chosen(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            ListHead::kinds(
                "kinds",
                [
                    KindWord::new("all", "All", 5).chosen(true),
                    KindWord::new("sap", "SAP", 3),
                ],
                QuietVerb::new("all-kinds", "More"),
            )
            .into_any_element()
        });
        let said: Vec<_> = said
            .iter()
            .filter(|node| node.name != "More")
            .map(|node| (node.name.as_str(), node.toggled))
            .collect();
        assert_eq!(
            said,
            [
                ("All 5", Some(accesskit::Toggled::True)),
                ("SAP 3", Some(accesskit::Toggled::False)),
            ]
        );
    }

    /// The heights of the design, which the rows below count on.
    #[gpui::test]
    fn the_heads_have_their_heights(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |window, cx| {
            let search = window.use_keyed_state("search", cx, InputState::new);
            div()
                .w(px(320.))
                .child(ListZone::new(SearchCapsule::new(
                    "search", "Search", &search,
                )))
                .child(
                    ListHead::new("head", "All entries")
                        .count(3)
                        .voice(Voice::Words("In all unlocked vaults".into())),
                )
                .child(GroupHead::new("EWM"))
                .into_any_element()
        });
        let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
        for (part, points) in [
            ("fp-list-zone", ZONE),
            ("fp-list-head", 58.),
            ("fp-group-head", GROUP_HEAD.0),
        ] {
            let height = cx.debug_bounds(part).expect(part).size.height;
            assert!(
                (height - unit * points).abs() < px(1.),
                "{part}: {height:?}"
            );
        }
    }

    /// With nothing to say the head keeps no empty line: what follows starts
    /// one line higher.
    #[gpui::test]
    fn a_head_without_a_voice_is_a_line_shorter(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            div()
                .w(px(320.))
                .child(ListHead::new("head", "All entries").count(3))
                .child(GroupHead::new("EWM"))
                .into_any_element()
        });
        let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
        let head = cx.debug_bounds("fp-list-head").expect("the head");
        let group = cx.debug_bounds("fp-group-head").expect("the group");
        assert!((head.size.height - unit * 36.).abs() < px(1.), "{head:?}");
        assert_eq!(group.top(), head.bottom());
    }

    /// The search field shows its ring inside its edge, after a click too: a
    /// text field always says where the letters go.
    #[gpui::test]
    fn the_search_shows_its_ring_inside(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |window, cx| {
            let search = window.use_keyed_state("search", cx, InputState::new);
            div()
                .w(px(320.))
                .child(ListZone::new(SearchCapsule::new(
                    "search", "Search", &search,
                )))
                .into_any_element()
        });
        assert_eq!(cx.debug_bounds("fp-focus-ring-inside"), None);
        let capsule = cx.debug_bounds("fp-search-capsule").expect("the field");
        cx.simulate_click(capsule.center(), Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
        assert_eq!(ring, capsule);
    }

    /// A click on the running thread clears the copy; the cleared one takes
    /// none. It says nothing to VoiceOver by itself, the voice does.
    #[gpui::test]
    fn a_click_on_the_running_thread_clears(cx: &mut TestAppContext) {
        let running = ThreadState::Running {
            share: 0.5,
            seconds: 5,
        };
        for (state, clicks) in [(running, 1), (ThreadState::Cleared, 0)] {
            let cleared = Rc::new(Cell::new(0));
            let count = cleared.clone();
            let cx = probe::window(cx, move |_, _| {
                let count = count.clone();
                div()
                    .w(px(320.))
                    .pt(px(20.))
                    .child(
                        WindowThread::new("thread", state)
                            .on_clear(move |_, _, _| count.set(count.get() + 1)),
                    )
                    .into_any_element()
            });
            let thread = cx.debug_bounds("fp-window-thread").expect("the thread");
            assert_eq!(thread.size.height, px(2.), "2 high");
            cx.simulate_click(thread.origin + point(px(10.), px(1.)), Modifiers::default());
            assert_eq!(cleared.get(), clicks, "{state:?}");
        }
    }
}
