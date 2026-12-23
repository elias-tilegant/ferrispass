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
    Press, QuietVerb, Tool, Underlay, VerbSize, VerbTone, inside_ring, outside_ring,
};
use super::mark::VaultMark;
use super::name::FadingName;
use super::nodes::{announced, spoken};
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
        let focused = self.state.focus_handle(cx).is_focused(window);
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
        div()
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
                    div().flex_none().mr(u(-dimension::SPACE_8)).child(
                        Tool::new((self.id, "clear"), FpIcon::Close, name)
                            .on(Underlay::List)
                            .on_click(move |event, window, cx| handler(event, window, cx)),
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
        self.press.name = format!("{word} {}", self.count).into();
        let body = div()
            .debug_selector(|| "fp-kind-word".into())
            .relative()
            .flex()
            .flex_none()
            .whitespace_nowrap()
            .text_style(TextStyle::Body)
            .line_height(u(20.))
            .font_features(tabular_figures())
            .rounded(px(dimension::RADIUS_XS))
            .text_color(colors.text_secondary.hsla)
            .hover(|style| style.text_color(colors.text_primary.hsla))
            .child(
                div()
                    .when(self.chosen, |this| {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.text_primary.hsla)
                    })
                    .child(word),
            )
            .child(
                div()
                    .pl(u(dimension::SPACE_4))
                    .when(self.chosen, |this| {
                        this.text_color(colors.text_primary.hsla)
                    })
                    .child(self.count.to_string()),
            );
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
    /// The marks of the vaults with their names and counts.
    Legend(Vec<(VaultMark, SharedString)>),
    /// A sentence, such as "In all open vaults".
    Words(SharedString),
    /// What happened, with what to do about it: "3 new since 9:10" and
    /// "Show". VoiceOver reads it out when it comes up and when it changes.
    News(SharedString, Option<Box<QuietVerb>>),
    /// A copy that counts down, while its own line is not on the screen.
    Copied {
        /// The time it has left: "Password copied, 7 s left".
        words: SharedString,
        /// What VoiceOver reads out, the same for as long as the copy runs:
        /// "Password copied, cleared in 10 seconds".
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
}

impl ListHead {
    /// How high it is, in points, with a second line or without. The rows
    /// begin under it, in a view of their own.
    pub fn height(voice: bool) -> f32 {
        if voice {
            dimension::HEIGHT_LIST_HEAD
        } else {
            dimension::HEIGHT_LIST_HEAD - LINE
        }
    }

    /// The name of the place and how many entries it has.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: Title::Named(name.into(), None),
            pick: None,
            voice: None,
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
        }
    }

    pub fn count(mut self, entries: usize) -> Self {
        if let Title::Named(_, count) = &mut self.title {
            *count = Some(entries.to_string().into());
        }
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
        self
    }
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
            Voice::Legend(marks) => line
                .overflow_hidden()
                .children(marks.into_iter().map(|(mark, words)| {
                    div()
                        .flex()
                        .min_w(px(0.))
                        .items_center()
                        .gap(u(dimension::SPACE_6))
                        .child(mark)
                        .child(FadingName::new(words, surface))
                }))
                .into_any_element(),
            Voice::Words(words) => line
                .child(FadingName::new(words, surface).fill())
                .into_any_element(),
            Voice::News(words, verb) => {
                read_out(line, self.id, words.clone(), words, verb, surface).into_any_element()
            }
            Voice::Copied { words, says, clear } => {
                read_out(line, self.id, words, says, Some(clear), surface).into_any_element()
            }
        }
    }
}

/// `line` with a sentence that VoiceOver reads out as `says`, and its verb.
fn read_out(
    line: Div,
    id: ElementId,
    words: SharedString,
    says: SharedString,
    verb: Option<Box<QuietVerb>>,
    surface: Hsla,
) -> Div {
    let sentence = div()
        .id(id)
        .flex()
        .flex_1()
        .min_w(px(0.))
        .child(FadingName::new(words, surface).fill());
    line.child(announced(sentence, says, Live::Polite))
        .children(verb.map(|verb| {
            div().flex_none().mr(u(-dimension::SPACE_8)).child(
                verb.size(VerbSize::Head)
                    .tone(VerbTone::Primary)
                    .on(Underlay::List),
            )
        }))
}

/// Which of the kinds a head has room for, as places in their row. `widths`
/// has the width of each, `gap` lies between two, and `pick` is what the pick
/// for all of them needs, which shows as soon as one is left out. The last
/// ones go first; the first, which is "All", and the chosen one stay as long
/// as there is any room.
fn kinds_with_room(
    widths: &[Pixels],
    chosen: Option<usize>,
    gap: Pixels,
    pick: Pixels,
    room: Pixels,
) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..widths.len()).collect();
    let wide = |shown: &[usize]| {
        let words = shown.iter().fold(px(0.), |sum, at| sum + widths[*at]);
        words + gap * shown.len().saturating_sub(1) as f32
    };
    if wide(&shown) <= room {
        return shown;
    }
    let room = room - pick;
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
/// pick for all of them at the end when some are left out.
struct KindLine {
    kinds: Vec<AnyElement>,
    chosen: Option<usize>,
    all: AnyElement,
    shown: Vec<usize>,
    picks: bool,
}

impl KindLine {
    fn new(kinds: Vec<KindWord>, all: QuietVerb) -> Self {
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
        self.shown = kinds_with_room(&widths, self.chosen, gap, pick.width, bounds.size.width);
        self.picks = self.shown.len() < self.kinds.len();
        let middle = |height: Pixels| bounds.top() + (bounds.size.height - height) / 2.;
        let mut left = bounds.left();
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
            Title::Named(name, count) => {
                let says: SharedString = match &count {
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
            Title::Kinds(kinds, all) => one.child(KindLine::new(kinds, *all)),
        };
        let height = Self::height(self.voice.is_some());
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

/// How far the head over rows of two lines has gone up when its name stands
/// where the head that sticks has it, in points. There the two change places.
pub const GROUP_HEAD_STICKS: f32 = dimension::SPACE_12 - dimension::SPACE_6;

/// The height of a group head over rows of two lines and over compact rows,
/// in points.
pub const GROUP_HEAD: (f32, f32) = (34., 28.);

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
    /// as wide as the list.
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
            .text_style(TextStyle::Caption)
            .map(|this| {
                if self.sticks {
                    this.absolute()
                        .top(-self.pushed)
                        .left_0()
                        .right_0()
                        .h(u(GROUP_HEAD.0))
                        .pt(u(dimension::SPACE_6))
                        .px(px(TEXT_EDGE))
                        .text_color(colors.text_secondary.hsla)
                        // Solid behind the word, then out.
                        .bg(linear_gradient(
                            0.,
                            linear_color_stop(surface.opacity(0.), 0.),
                            linear_color_stop(surface, 0.34),
                        ))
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

    /// The head says the name with the count and what is new. The marks of
    /// the vaults explain dots, and dots say nothing: the rows name their
    /// vault. A group head says nothing either.
    #[gpui::test]
    fn the_head_says_its_name_and_what_is_new(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            div()
                .child(
                    ListHead::new("one", "Nordhafen AG")
                        .count(10)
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
                (Role::Heading, "Nordhafen AG, 10"),
                (Role::Heading, "All entries"),
                (Role::Label, ""),
                (Role::Button, "Show"),
            ]
        );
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
                        words: format!("Password copied, {left} s left").into(),
                        says: "Password copied, cleared in 10 seconds".into(),
                        clear: Box::new(QuietVerb::new("clear", "Clear now")),
                    },
                )
                .into_any_element()
            });
            assert_eq!(
                heard::read_out(&said),
                [("Password copied, cleared in 10 seconds", Live::Polite)]
            );
            assert_eq!(heard::names(&said), ["", "Clear now"]);
        }
    }

    /// The kinds that have no room are left out from the end, never the first
    /// or the chosen one, and the pick then has room beside the rest.
    #[test]
    fn the_last_kinds_give_way_to_the_pick() {
        let widths = [40., 50., 60., 70.].map(px);
        let shown =
            |room: f32, chosen| kinds_with_room(&widths, chosen, px(10.), px(30.), px(room));
        assert_eq!(shown(250., Some(0)), [0, 1, 2, 3], "exactly the room");
        assert_eq!(shown(249., Some(0)), [0, 1, 2]);
        assert_eq!(shown(200., Some(0)), [0, 1, 2]);
        assert_eq!(shown(199., Some(0)), [0, 1]);
        assert_eq!(shown(199., Some(3)), [0, 3], "the chosen one stays");
        assert_eq!(shown(120., Some(3)), [3], "at last alone");
        assert_eq!(shown(10., None), [0], "never nothing");
        assert!(kinds_with_room(&[], None, px(10.), px(30.), px(0.)).is_empty());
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
