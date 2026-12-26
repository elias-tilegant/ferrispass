//! A name that fades out where its place ends.
//!
//! Names of places, entries and folders are never cut with an ellipsis:
//! when one is longer than its place, its last 24 points fade into the
//! surface it lies on, and a tooltip has the whole name. A short name shows
//! neither.
//!
//! GPUI has no mask, so the fade is a gradient into the color behind the
//! name, and the part that draws the surface says which one that is, also
//! for the pointer. Whether a name is too long is known once it is laid out,
//! so this is an element of its own rather than a `div`.
//!
//! The name writes no node: the row or the button around it says it in full.
//!
//! A host or an address says something at both of its ends, so it loses its
//! middle instead, [`CutValue`]; a sentence loses its end, and a title what
//! goes beyond its lines. And where there are shorter words for the same,
//! [`Fitting`] takes them before anything is cut.
//!
//! Whatever is cut has the same tooltip with all of it, and only then. It
//! belongs to the place the text is painted at, so the same name twice has
//! two, and nobody has to think of an id.
//!
//! What only helps, such as a verb beside a long secret, is not cut at all: it
//! is there or it is not, [`Yielding`].
//!
//! A name in Arabic or Hebrew begins at the right. Where it is too long, the
//! right end is what shows, and the left fades. GPUI breaks a line of such a
//! text at the wrong end, so where it takes several lines, [`wrapped`] sets it
//! word by word.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;

use gpui::{
    AnyElement, AnyView, App, AvailableSpace, Background, Bounds, ContentMask, Display, Div,
    Element, ElementId, GlobalElementId, HighlightStyle, Hsla, InspectorElementId,
    InteractiveElement as _, IntoElement, LayoutId, Overflow, ParentElement as _, Pixels, Point,
    Position, Rems, SharedString, StatefulInteractiveElement as _, Style, Styled as _, StyledText,
    Window, div, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px,
    relative, size,
};
use gpui_component::tooltip::Tooltip;

use crate::ui::ds::typography::u;

/// How much of a long name fades, in points.
pub(super) const FADE: f32 = 24.;

/// A name wider than its place by less than this still fits: layout rounds.
const SLACK: f32 = 0.5;

/// The widest a tooltip with a whole name gets, in points. A longer one goes
/// on in the next line.
const TIP: f32 = 360.;

/// How much sooner a name gives up its room than what stands beside it: a
/// verb or a count only gets narrower once the name has nothing left. With
/// less, what stands beside it would lose a part of a pixel too, and then its
/// last word goes to the next line.
const YIELDS: f32 = 1e9;

/// How much sooner a part goes that shows whole or not at all. It is gone
/// before anything beside it is cut, so no room stays empty beside a cut word.
const GOES: f32 = 1e12;

/// `element` gives up its room before what stands beside it.
pub(super) fn yields(mut element: Div) -> Div {
    element.style().flex_shrink = Some(YIELDS);
    element
}

/// Whether `c` is a letter that is read from the right: Hebrew, Arabic and
/// the scripts beside them.
fn is_from_the_right(c: char) -> bool {
    c.is_alphabetic()
        && matches!(
            u32::from(c),
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF
                | 0x1E800..=0x1EFFF
        )
}

/// Whether `text` is read from the right. Its first letter decides, as it does
/// for macOS; a text without letters is read from the left.
fn reads_from_the_right(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(is_from_the_right)
}

/// Whether `c` belongs to the character before it: an accent of its own, as
/// macOS writes file names, a variant of an emoji or a tone of skin.
pub(super) fn joins(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2
            | 0x05C4..=0x05C5 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC
            | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x200D | 0x20D0..=0x20FF | 0x3099..=0x309A
            | 0xFE00..=0xFE0F | 0xFE20..=0xFE2F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE01EF
    )
}

/// Where each character of `text` starts, as somebody sees them. A family of
/// four is one, and so is a letter with its accent.
pub(in crate::ui::ds::components) fn starts(text: &str) -> impl Iterator<Item = usize> {
    let mut joined = false;
    text.char_indices().filter_map(move |(at, c)| {
        let own = !joins(c) && !joined;
        joined = c == '\u{200D}';
        own.then_some(at)
    })
}

/// How many characters somebody sees in `text`.
pub(super) fn seen(text: &str) -> usize {
    starts(text).count()
}

/// The words of `text` in their order, those that follow each other in the
/// other direction than `from_right` as one, with whether they are such.
fn runs(text: &str, from_right: bool) -> Vec<(String, bool)> {
    let mut runs: Vec<(String, bool)> = Vec::new();
    for word in text.split_whitespace() {
        let turned = word
            .chars()
            .find(|c| c.is_alphabetic())
            .map(|c| is_from_the_right(c) != from_right);
        match runs.last_mut() {
            // A number goes with the words before it.
            Some((run, true)) if turned.unwrap_or(true) => {
                run.push(' ');
                run.push_str(word);
            }
            _ => runs.push((word.to_string(), turned.unwrap_or(false))),
        }
    }
    runs
}

/// `text` in as many lines as it takes. One with letters that are read from
/// the right is set word by word, each a text of its own: the words follow
/// each other from the side the text begins at, and words of the other
/// direction that belong together stay together.
pub(in crate::ui::ds::components) fn wrapped(text: impl Into<SharedString>) -> Div {
    let text = text.into();
    if !text.chars().any(is_from_the_right) {
        return div().child(text);
    }
    let from_right = reads_from_the_right(&text);
    let words = runs(&text, from_right).into_iter().enumerate();
    div()
        .flex()
        .flex_wrap()
        .when(from_right, |this| this.flex_row_reverse())
        .children(words.map(|(at, (run, turned))| {
            // The space after a word is part of its text. In words of the
            // other direction the end is at the other side, so it goes before
            // them.
            let run = if turned {
                format!(" {run}")
            } else {
                format!("{run} ")
            };
            div()
                .debug_selector(move || format!("fp-run-{at}"))
                .max_w_full()
                .child(run)
        }))
}

/// What a fade looks like while something is dragged over its row.
type Dragged = Box<dyn FnOnce(Div) -> Div>;

/// A name on one line that fades at the end of its place.
pub struct FadingName {
    name: SharedString,
    surface: Hsla,
    hover: Option<(SharedString, Hsla)>,
    marked: Vec<(Range<usize>, HighlightStyle)>,
    dragged: Option<Dragged>,
    fills: bool,
}

impl FadingName {
    /// `surface` is the color behind the name.
    pub fn new(name: impl Into<SharedString>, surface: Hsla) -> Self {
        Self {
            name: name.into(),
            surface,
            hover: None,
            marked: Vec::new(),
            dragged: None,
            fills: false,
        }
    }

    /// Sets parts of the name apart, such as the letters that were searched.
    /// The ranges are bytes of the name, in order. One that is not, that ends
    /// after the name or inside a character is left out: it was found in
    /// another text.
    pub fn marked(
        mut self,
        parts: impl IntoIterator<Item = Range<usize>>,
        style: HighlightStyle,
    ) -> Self {
        let mut from = 0;
        self.marked = parts
            .into_iter()
            .filter(|part| {
                let fits = part.start >= from
                    && part.start < part.end
                    && self.name.get(part.clone()).is_some();
                if fits {
                    from = part.end;
                }
                fits
            })
            .map(|part| (part, style))
            .collect();
        self
    }

    /// The color behind the name while the pointer is over the element that
    /// carries `group` through GPUI's `group()`.
    pub fn hover(mut self, group: impl Into<SharedString>, surface: Hsla) -> Self {
        self.hover = Some((group.into(), surface));
        self
    }

    /// The color behind the name while a `T` is dragged over the element that
    /// carries `group`.
    pub(super) fn dragged_over<T: 'static>(
        mut self,
        group: impl Into<SharedString>,
        surface: Hsla,
    ) -> Self {
        let (group, gradient) = (group.into(), self.gradient());
        self.dragged = Some(Box::new(move |fade| {
            fade.group_drag_over::<T>(group, move |style| style.bg(gradient(surface)))
        }));
        self
    }

    /// The gradient at the end of the name, which is on the left for one that
    /// begins at the right.
    fn gradient(&self) -> fn(Hsla) -> Background {
        if reads_from_the_right(&self.name) {
            fade_left
        } else {
            fade_right
        }
    }

    /// The name takes all the room its line has left. Without it the name is
    /// as wide as it is, and what follows stands right behind it.
    pub fn fill(mut self) -> Self {
        self.fills = true;
        self
    }
}

/// A gradient into `surface`, from nothing on the left.
pub(super) fn fade_right(surface: Hsla) -> Background {
    linear_gradient(
        90.,
        linear_color_stop(surface.opacity(0.), 0.),
        linear_color_stop(surface, 1.),
    )
}

/// The same to the left, for a name that begins at the right.
fn fade_left(surface: Hsla) -> Background {
    linear_gradient(
        270.,
        linear_color_stop(surface.opacity(0.), 0.),
        linear_color_stop(surface, 1.),
    )
}

/// A gradient into `surface`, from nothing at the top.
pub(super) fn fade_down(surface: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(surface.opacity(0.), 0.),
        linear_color_stop(surface, 1.),
    )
}

/// The same from the top: `surface`, and nothing below.
pub(super) fn fade_up(surface: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(surface, 0.),
        linear_color_stop(surface.opacity(0.), 1.),
    )
}

/// The tooltip with all of `whole`.
pub(in crate::ui::ds::components) fn tip(
    whole: SharedString,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let whole = whole.clone();
        Tooltip::element(move |_, _| {
            div()
                .debug_selector(|| "fp-whole-text".into())
                .max_w(u(TIP))
                .child(wrapped(whole.clone()))
        })
        .build(window, cx)
    }
}

/// The id of what carries the tooltip of `name` at `place`. Two names need one
/// each, or they share a tooltip that closes at once, and two that are the
/// same still stand at different places. It holds no name.
fn tooltip_id(name: &str, place: Point<Pixels>) -> ElementId {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    for at in [place.x, place.y] {
        f32::from(at).to_bits().hash(&mut hasher);
    }
    ElementId::from(("whole-name", hasher.finish()))
}

/// What lies over a text that is cut: the tooltip with all of it.
struct Whole {
    text: SharedString,
    over: Option<AnyElement>,
}

impl Whole {
    fn new(text: SharedString) -> Self {
        Self { text, over: None }
    }

    /// Lies over `bounds` from now on, with `fade` on top.
    fn cover(
        &mut self,
        bounds: Bounds<Pixels>,
        fade: Option<Div>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut over = div()
            .id(tooltip_id(&self.text, bounds.origin))
            .relative()
            .w(bounds.size.width)
            .h(bounds.size.height)
            .tooltip(tip(self.text.clone()))
            .children(fade)
            .into_any_element();
        let free = AvailableSpace::MaxContent;
        over.prepaint_as_root(bounds.origin, size(free, free), window, cx);
        self.over = Some(over);
    }

    fn paint(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(over) = &mut self.over {
            over.paint(window, cx);
        }
    }
}

impl IntoElement for FadingName {
    type Element = FadingLine;

    fn into_element(self) -> FadingLine {
        let from_right = reads_from_the_right(&self.name);
        let gradient = self.gradient();
        let fade = div()
            .debug_selector(|| "fp-name-fade".into())
            .absolute()
            .top_0()
            .map(|this| {
                if from_right {
                    this.left_0()
                } else {
                    this.right_0()
                }
            })
            .h_full()
            .w(u(FADE))
            .max_w(relative(1.))
            .bg(gradient(self.surface))
            .when_some(self.hover, |this, (group, surface)| {
                this.group_hover(group, move |style| style.bg(gradient(surface)))
            })
            .when_some(self.dragged, |this, dragged| dragged(this));
        FadingLine {
            whole: Whole::new(self.name.clone()),
            text: div()
                .debug_selector(|| "fp-name-text".into())
                .flex_none()
                .whitespace_nowrap()
                .map(|this| {
                    if self.marked.is_empty() {
                        this.child(self.name)
                    } else {
                        this.child(StyledText::new(self.name).with_highlights(self.marked))
                    }
                })
                .into_any_element(),
            fade: Some(fade),
            fills: self.fills,
            from_right,
        }
    }
}

/// What [`FadingName`] draws: the text at its full width and, only when that
/// is wider than the place, the fade with the tooltip.
pub struct FadingLine {
    text: AnyElement,
    fade: Option<Div>,
    whole: Whole,
    fills: bool,
    from_right: bool,
}

impl IntoElement for FadingLine {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for FadingLine {
    /// The layout of the text, which is as wide as the whole name.
    type RequestLayoutState = LayoutId;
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
    ) -> (LayoutId, LayoutId) {
        let text = self.text.request_layout(window, cx);
        let mut style = Style {
            display: Display::Flex,
            position: Position::Relative,
            flex_shrink: YIELDS,
            ..Style::default()
        };
        style.overflow.x = Overflow::Hidden;
        style.overflow.y = Overflow::Hidden;
        style.min_size.width = px(0.).into();
        if self.fills {
            style.flex_grow = 1.;
            style.flex_basis = px(0.).into();
        }
        (window.request_layout(style, [text], cx), text)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        text: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = window.layout_bounds(*text).size.width;
        let long = width > bounds.size.width + px(SLACK);
        let begins = if long && self.from_right {
            bounds.size.width - width
        } else {
            px(0.)
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_element_offset(point(begins, px(0.)), |window| {
                self.text.prepaint(window, cx);
            });
            if long {
                self.whole.cover(bounds, self.fade.take(), window, cx);
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.text.paint(window, cx);
            self.whole.paint(window, cx);
        });
    }
}

/// A text that is cut with an ellipsis when it is longer than its place. The
/// tooltip with all of it is there only then. For what everybody may see: a
/// secret and a code are never handed to it.
pub(super) struct CutValue {
    text: AnyElement,
    /// All of it, drawn where it fits. GPUI cuts by the widths of single
    /// characters, and an emoji made of several is narrower than they are.
    all: AnyElement,
    /// Fewer words, drawn in place of what would be cut.
    fewer: Option<AnyElement>,
    /// What is cut in the middle, see [`without_the_middle`].
    middle: Option<SharedString>,
    whole: Whole,
    /// Several lines are cut at their height, one line at its width.
    lines: bool,
}

impl CutValue {
    /// One line that loses its middle, for what says something at both ends:
    /// a user, a host, an address.
    pub fn new(value: impl Into<SharedString>) -> Self {
        let value = value.into();
        Self {
            middle: Some(value.clone()),
            ..Self::one_line(value, div().truncate())
        }
    }

    /// One line that loses its end, for words.
    pub fn at_end(value: impl Into<SharedString>) -> Self {
        Self::one_line(value.into(), div().truncate())
    }

    fn one_line(value: SharedString, text: Div) -> Self {
        Self {
            text: text.min_w(px(0.)).child(value.clone()).into_any_element(),
            all: div()
                .debug_selector(|| "fp-value-whole".into())
                .whitespace_nowrap()
                .child(value.clone())
                .into_any_element(),
            fewer: None,
            middle: None,
            whole: Whole::new(value),
            lines: false,
        }
    }

    /// Shows `words` where not all of the value fits, before anything of it
    /// is cut. They are cut in turn if even they do not fit.
    pub fn or(mut self, words: Option<SharedString>) -> Self {
        self.fewer = words.map(|words| div().truncate().child(words).into_any_element());
        self
    }

    /// `lines` lines, each `height` high, for a title.
    pub fn in_lines(value: impl Into<SharedString>, lines: usize, height: Rems) -> Self {
        let value = value.into();
        let text = if value.chars().any(is_from_the_right) {
            wrapped(value.clone())
                .overflow_hidden()
                .max_h(height * lines as f32)
        } else {
            div().line_clamp(lines).text_ellipsis().child(value.clone())
        };
        Self {
            text: text.min_w(px(0.)).into_any_element(),
            all: wrapped(value.clone())
                .debug_selector(|| "fp-value-whole".into())
                .into_any_element(),
            fewer: None,
            middle: None,
            whole: Whole::new(value),
            lines: true,
        }
    }
}

/// `name` with at most `most` of its characters, for a sentence. The end stays,
/// since that of a file says what kind it is.
pub fn in_a_sentence(name: &SharedString, most: usize) -> SharedString {
    if seen(name) <= most {
        name.clone()
    } else {
        without_the_middle(name, most)
    }
}

/// `value` with `keep` of its characters, as somebody sees them, and an
/// ellipsis for the others in the middle. A dot, a hyphen, an underscore or a
/// space next to the ellipsis goes as well: "sap-router ... .example" would
/// read like four dots.
fn without_the_middle(value: &str, keep: usize) -> SharedString {
    let starts: Vec<usize> = starts(value).collect();
    let keep = keep.min(starts.len());
    let place = |seen: usize| starts.get(seen).copied().unwrap_or(value.len());
    let tail = keep / 2;
    let beside = |c: char| matches!(c, '.' | '-' | '_' | '\u{2026}') || c.is_whitespace();
    let before = value[..place(keep - tail)].trim_end_matches(beside);
    let after = value[place(starts.len() - tail)..].trim_start_matches(beside);
    format!("{before}\u{2026}{after}").into()
}

/// The most of `value` that fits `room` without its middle, laid out.
fn cut_in_the_middle(value: &str, room: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
    let free = AvailableSpace::MaxContent;
    let mut laid_out = |keep: usize| {
        let words = without_the_middle(value, keep);
        let mut words = div()
            .debug_selector(|| "fp-value-cut".into())
            .whitespace_nowrap()
            .child(words)
            .into_any_element();
        let width = words.layout_as_root(size(free, free), window, cx).width;
        (words, width <= room + px(SLACK))
    };
    let (mut fits, mut too_many) = (0, seen(value).max(1));
    let mut best = laid_out(0).0;
    while too_many - fits > 1 {
        let keep = fits + (too_many - fits) / 2;
        let (words, fit) = laid_out(keep);
        if fit {
            (fits, best) = (keep, words);
        } else {
            too_many = keep;
        }
    }
    best
}

impl IntoElement for CutValue {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for CutValue {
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
        let text = self.text.request_layout(window, cx);
        let mut style = Style {
            display: Display::Flex,
            position: Position::Relative,
            flex_shrink: 1.,
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        (window.request_layout(style, [text], cx), ())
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
        let free = AvailableSpace::MaxContent;
        let cut = if self.lines {
            let room = size(AvailableSpace::Definite(bounds.size.width), free);
            let all = self.all.layout_as_root(room, window, cx).height;
            all > bounds.size.height + px(SLACK)
        } else {
            let all = self.all.layout_as_root(size(free, free), window, cx).width;
            all > bounds.size.width + px(SLACK)
        };
        match &mut self.fewer {
            Some(fewer) if cut => {
                let room = size(AvailableSpace::Definite(bounds.size.width), free);
                fewer.prepaint_as_root(bounds.origin, room, window, cx);
                std::mem::swap(&mut self.text, fewer);
            }
            _ if cut => {
                if let Some(value) = self.middle.take() {
                    self.text = cut_in_the_middle(&value, bounds.size.width, window, cx);
                    self.text.prepaint_at(bounds.origin, window, cx);
                } else {
                    self.text.prepaint(window, cx);
                }
            }
            _ => {
                self.all.prepaint_at(bounds.origin, window, cx);
                std::mem::swap(&mut self.text, &mut self.all);
            }
        }
        if cut {
            self.whole.cover(bounds, None, window, cx);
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
        self.text.paint(window, cx);
        self.whole.paint(window, cx);
    }
}

/// One of several wordings for the same, the longest first: the first that
/// fits the room its line has left. If even the last is too long, it is cut
/// and a tooltip has the longest. It writes no node; what is around it says
/// the longest. A wording may be more than words, [`Self::of`].
pub(super) struct Fitting {
    wordings: Vec<AnyElement>,
    whole: Whole,
    height: Rems,
    /// The longest wording, to ask for its room. It is never drawn.
    asks: Option<AnyElement>,
    /// How far the words stand from what is before them, for words that are
    /// left out where not even the last wording fits.
    after: Option<Rems>,
    /// Whether every wording but the longest leaves something out, which the
    /// tooltip then has.
    leaves_out: bool,
    /// Whether a shorter wording stands where the longest would end.
    at_the_end: bool,
    /// Whether a wording stands in the middle of its room.
    in_the_middle: bool,
    shown: Option<usize>,
}

impl Fitting {
    /// The first of `drawn` that fits, or the last in the room there is.
    /// `whole` is what the first of them says.
    pub fn of(
        drawn: impl IntoIterator<Item = Div>,
        whole: impl Into<SharedString>,
        height: Rems,
    ) -> Self {
        let mut fitting = Self::new([], height);
        // A share of the room, which it only has when it is cut.
        let drawn = drawn
            .into_iter()
            .map(|drawn| drawn.max_w_full().into_any_element());
        fitting.wordings = drawn.collect();
        fitting.whole = Whole::new(whole.into());
        fitting.leaves_out = true;
        fitting
    }

    /// `height` is the height of the line the words are set in.
    pub fn new(wordings: impl IntoIterator<Item = SharedString>, height: Rems) -> Self {
        let mut wordings: Vec<_> = wordings.into_iter().collect();
        let longest = wordings.first().cloned().unwrap_or_default();
        let last = wordings.pop();
        let line = |words: SharedString| div().whitespace_nowrap().child(words);
        Self {
            wordings: wordings
                .into_iter()
                .enumerate()
                .map(|(at, words)| {
                    line(words)
                        .debug_selector(move || format!("fp-wording-{at}"))
                        .into_any_element()
                })
                .chain(last.map(|words| {
                    line(words)
                        .debug_selector(|| "fp-wording-last".into())
                        .truncate()
                        .into_any_element()
                }))
                .collect(),
            whole: Whole::new(longest),
            height,
            asks: None,
            after: None,
            leaves_out: false,
            at_the_end: false,
            in_the_middle: false,
            shown: None,
        }
    }

    /// The shorter wordings say less than the longest, which the tooltip has
    /// then.
    pub fn saying_less(mut self) -> Self {
        self.leaves_out = true;
        self
    }

    /// Asks for the room of the longest wording, so that something beside it
    /// that [`yields`] makes room. Without it the words take what is left.
    pub fn asking(self) -> Self {
        let longest = self.whole.text.clone();
        self.asking_for(longest)
    }

    /// Asks for the room of `words`, one of the wordings. A longer one is
    /// there where more room is left.
    pub fn asking_for(mut self, words: SharedString) -> Self {
        let words = div().flex_none().whitespace_nowrap().child(words);
        self.asks = Some(words.into_any_element());
        self
    }

    /// Every wording ends where the room does, for words at the right end of
    /// a line.
    pub fn at_the_end(mut self) -> Self {
        self.at_the_end = true;
        self
    }

    pub fn in_the_middle(mut self) -> Self {
        self.in_the_middle = true;
        self
    }

    /// Draws nothing where even the last wording does not fit, for words that
    /// give way to what stands before them. They stand `gap` after it.
    pub fn or_nothing(mut self, gap: Rems) -> Self {
        self.after = Some(gap);
        self
    }
}

impl IntoElement for Fitting {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Fitting {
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
        let asks = self.asks.as_mut();
        let asks = asks.map(|words| words.request_layout(window, cx));
        let mut style = Style {
            display: Display::Flex,
            flex_grow: 1.,
            flex_shrink: 1.,
            ..Style::default()
        };
        if asks.is_none() {
            style.flex_basis = px(0.).into();
        }
        style.min_size.width = px(0.).into();
        style.size.height = self.height.into();
        (window.request_layout(style, asks, cx), ())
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
        let last = self.wordings.len().saturating_sub(1);
        let free = AvailableSpace::MaxContent;
        let after = self.after.map(|gap| gap.to_pixels(window.rem_size()));
        let mut bounds = bounds;
        if let Some(after) = after {
            bounds.origin.x += after;
            bounds.size.width -= after;
        }
        for (at, words) in self.wordings.iter_mut().enumerate() {
            let wide = words.layout_as_root(size(free, free), window, cx).width;
            let fits = wide <= bounds.size.width + px(SLACK);
            if !fits && (at < last || after.is_some()) {
                continue;
            }
            if !fits {
                let room = AvailableSpace::Definite(bounds.size.width);
                words.layout_as_root(size(room, free), window, cx);
            }
            let mut origin = bounds.origin;
            if fits && self.at_the_end {
                origin.x += bounds.size.width - wide;
            }
            if fits && self.in_the_middle {
                origin.x += (bounds.size.width - wide) / 2.;
            }
            words.prepaint_at(origin, window, cx);
            if !fits || (self.leaves_out && at > 0) {
                self.whole.cover(bounds, None, window, cx);
            }
            self.shown = Some(at);
            break;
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
        if let Some(words) = self.shown.and_then(|at| self.wordings.get_mut(at)) {
            words.paint(window, cx);
            self.whole.paint(window, cx);
        }
    }
}

/// Something that is there only where there is room for all of it, such as a
/// verb beside a secret. It gives up its place before anything beside it gets
/// narrower, and then there is nothing to press and nothing to hear.
pub(super) struct Yielding {
    child: AnyElement,
    shows: bool,
}

impl Yielding {
    pub fn new(child: impl IntoElement) -> Self {
        Self {
            child: div().flex_none().child(child).into_any_element(),
            shows: false,
        }
    }
}

impl IntoElement for Yielding {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Yielding {
    type RequestLayoutState = LayoutId;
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
    ) -> (LayoutId, LayoutId) {
        let child = self.child.request_layout(window, cx);
        let mut style = Style {
            display: Display::Flex,
            flex_shrink: GOES,
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        (window.request_layout(style, [child], cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let needs = window.layout_bounds(*child).size.width;
        self.shows = needs <= bounds.size.width + px(SLACK);
        if self.shows {
            self.child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.shows {
            self.child.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AnyElement, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;
    use crate::ui::ds::tokens::LIGHT;
    use crate::ui::ds::typography::{TextStyle, TextStyled as _};

    fn line(width: f32, name: &'static str) -> AnyElement {
        div()
            .w(px(width))
            .flex()
            .text_style(TextStyle::Body)
            .child(FadingName::new(name, LIGHT.bg_window.hsla).fill())
            .into_any_element()
    }

    /// A name that fits has no fade; a longer one fades over its last 24
    /// points, at the end of its place and not beyond.
    #[gpui::test]
    fn only_a_long_name_fades(cx: &mut TestAppContext) {
        let long = "Musterhandel Verwaltungsgesellschaft mbH";
        let short = probe::window(cx, |_, _| line(400., "Nordhafen AG"));
        assert_eq!(short.debug_bounds("fp-name-fade"), None, "a short name");
        let cx = probe::window(cx, move |_, _| line(120., long));
        let fade = cx.debug_bounds("fp-name-fade").expect("a long name fades");
        let width = cx.update(|window, _| u(FADE).to_pixels(window.rem_size()));
        assert_eq!(fade.right(), px(120.), "at the end of the place");
        assert!((fade.size.width - width).abs() < px(0.5), "{fade:?}");
    }

    #[test]
    fn a_name_in_a_sentence_is_whole_up_to_its_limit() {
        let name: SharedString = "Rücksendeschein.pdf".into();
        assert_eq!(in_a_sentence(&name, 19), name);
        assert_eq!(in_a_sentence(&name, 18), "Rücksende\u{2026}chein.pdf");
    }

    /// The dot between two parts of a name goes with the part that is cut, and
    /// a character of several is there or it is not.
    #[test]
    fn nothing_stands_beside_the_ellipsis() {
        for (value, keep, cut) in [
            ("sap.nordhafen.example", 7, "sap\u{2026}ple"),
            ("sap.nordhafen.example", 16, "sap.nord\u{2026}example"),
            ("nora weiss", 9, "nora\u{2026}eiss"),
            ("sap-router", 8, "sap\u{2026}uter"),
            ("abcdef", 0, "\u{2026}"),
            ("abcdef", 1, "a\u{2026}"),
            // Four people in one, and an accent of its own.
            (
                "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}bcde",
                2,
                "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{2026}e",
            ),
            ("u\u{308}bung fu\u{308}r", 2, "u\u{308}\u{2026}r"),
        ] {
            assert_eq!(without_the_middle(value, keep), cut, "{value}, {keep}");
        }
    }

    /// As much of a value shows as there is room for, and nothing sticks out.
    #[gpui::test]
    fn a_value_without_its_middle_fills_its_room(cx: &mut TestAppContext) {
        const HOST: &str = "nhp-ascs-lb.prod.rechenzentrum-nord.nordhafen.example";
        for width in [40., 160., 200., 260.] {
            let cx = probe::window(cx, move |_, _| {
                div()
                    .debug_selector(|| "place".into())
                    .w(px(width))
                    .flex()
                    .text_style(TextStyle::Body)
                    .child(CutValue::new(HOST))
                    .into_any_element()
            });
            let place = cx.debug_bounds("place").expect("the place");
            let cut = cx.debug_bounds("fp-value-cut").expect("the value");
            assert_eq!(cut.left(), place.left());
            assert!(cut.right() <= place.right() + px(SLACK), "{width}: {cut:?}");
            assert!(cut.right() > place.right() - px(50.), "{width}: {cut:?}");
        }
    }

    /// The tooltip with the whole text comes for what is cut, whether it
    /// fades or loses its middle, and for nothing else. A very long one goes
    /// on in the next line.
    #[gpui::test]
    fn only_what_is_cut_has_a_tooltip(cx: &mut TestAppContext) {
        const HOST: &str = "nhp-ascs-lb.prod.rechenzentrum-nord.nordhafen.example";
        let fading = |name: &'static str| FadingName::new(name, LIGHT.bg_window.hsla).fill();
        let value = |width: f32, value: AnyElement| {
            div()
                .debug_selector(|| "place".into())
                .w(px(width))
                .h(px(18.))
                .flex()
                .text_style(TextStyle::Body)
                .child(value)
                .into_any_element()
        };
        for (fades, width, tips) in [
            (false, 200., true),
            (false, 600., false),
            (true, 200., true),
            (true, 600., false),
        ] {
            let cx = probe::window(cx, move |_, _| {
                let shown = if fades {
                    fading(HOST).into_any_element()
                } else {
                    CutValue::new(HOST).into_any_element()
                };
                value(width, shown)
            });
            let place = cx.debug_bounds("place").expect("the place");
            let tip = heard::tooltip_at(cx, place.center());
            assert_eq!(tip.is_some(), tips, "fades: {fades}, {width} wide");
        }
        let long = "https://service.nordhafen.example/portal/lieferanten/".repeat(3);
        let cx = probe::window(cx, move |_, _| {
            value(200., CutValue::new(long.clone()).into_any_element())
        });
        let place = cx.debug_bounds("place").expect("the place");
        let tip = heard::tooltip_at(cx, place.center())
            .expect("a tooltip")
            .size;
        let widest = cx.update(|window, _| u(TIP).to_pixels(window.rem_size()));
        assert!(tip.width <= widest && tip.height > px(30.), "{tip:?}");
    }

    /// The longest words that fit are drawn, and the shortest are cut when
    /// there is no room for them either.
    #[gpui::test]
    fn the_longest_words_that_fit_are_drawn(cx: &mut TestAppContext) {
        for (width, shown) in [
            (400., "fp-wording-0"),
            (120., "fp-wording-last"),
            (30., "fp-wording-last"),
        ] {
            let cx = probe::window(cx, move |_, _| {
                div()
                    .w(px(width))
                    .flex()
                    .text_style(TextStyle::Callout)
                    .child(Fitting::new(
                        ["Two changes, not saved yet".into(), "Two changes".into()],
                        u(16.),
                    ))
                    .into_any_element()
            });
            for name in ["fp-wording-0", "fp-wording-last"] {
                let drawn = cx.debug_bounds(name);
                assert_eq!(drawn.is_some(), name == shown, "{width}: {name}");
                if let Some(drawn) = drawn {
                    assert!(drawn.right() <= px(width + 1.), "{width}: {drawn:?}");
                }
            }
        }
    }

    /// Every cut text has a tooltip of its own, also the second of two that
    /// say the same: an entry named after its user, two folders of one name.
    #[gpui::test]
    fn the_same_name_twice_has_two_tooltips(cx: &mut TestAppContext) {
        const NAME: &str = "nathalie.weissenberger-extern@service.nordhafen.example";
        type Build = fn() -> AnyElement;
        let builds: [(&str, Build); 3] = [
            ("fading", || {
                FadingName::new(NAME, LIGHT.bg_window.hsla).into_any_element()
            }),
            ("cut", || CutValue::new(NAME).into_any_element()),
            ("fitting", || {
                Fitting::new([NAME.into()], u(16.)).into_any_element()
            }),
        ];
        for (what, build) in builds {
            let cx = probe::window(cx, move |_, _| {
                let place = |name: &'static str| {
                    div()
                        .debug_selector(move || name.into())
                        .w(px(120.))
                        .h(px(18.))
                        .flex()
                        .text_style(TextStyle::Body)
                        .child(build())
                };
                div()
                    .child(place("first"))
                    .child(place("second"))
                    .into_any_element()
            });
            for place in ["first", "second"] {
                let place = cx.debug_bounds(place).expect("the place");
                let tip = heard::tooltip_at(cx, place.center());
                assert!(tip.is_some(), "{what} at {place:?}");
            }
        }
        let id = tooltip_id("N.WEISS", point(px(1.), px(2.)));
        assert!(!format!("{id:?}").contains("WEISS"));
    }

    /// Arabic and Hebrew begin at the right, so that is the end that shows
    /// when such a name is too long, and the left one fades. The first letter
    /// decides, whatever stands before it.
    #[gpui::test]
    fn a_name_that_begins_at_the_right_shows_its_beginning(cx: &mut TestAppContext) {
        for (name, from_right) in [
            ("حساب البنك الرئيسي للشركة العالمية للتجارة", true),
            ("100: חשבון הבנק הראשי של המשפחה הגדולה", true),
            ("Musterhandel حساب البنك الرئيسي للشركة", false),
        ] {
            let cx = probe::window(cx, move |_, _| line(120., name));
            let text = cx.debug_bounds("fp-name-text").expect("the name");
            let fade = cx.debug_bounds("fp-name-fade").expect("the fade");
            if from_right {
                assert_eq!(text.right(), px(120.), "{name}: {text:?}");
                assert_eq!(fade.left(), px(0.), "{name}: {fade:?}");
            } else {
                assert_eq!(text.left(), px(0.), "{name}: {text:?}");
                assert_eq!(fade.right(), px(120.), "{name}: {fade:?}");
            }
        }
        // One that fits begins where every other name does.
        let cx = probe::window(cx, |_, _| line(400., "حساب"));
        let text = cx.debug_bounds("fp-name-text").expect("the name");
        assert_eq!(text.left(), px(0.));
    }

    /// Words that are read from the right follow each other from the right,
    /// line by line, and a company between them keeps the order of its words.
    #[gpui::test]
    fn several_lines_from_the_right_keep_their_order(cx: &mut TestAppContext) {
        let text = "حساب شركة SAP AG 100 الرئيسي";
        let words = runs(text, true);
        let words: Vec<_> = words.iter().map(|(run, _)| run.as_str()).collect();
        assert_eq!(words, ["حساب", "شركة", "SAP AG 100", "الرئيسي"]);
        assert_eq!(runs("Bank حساب البنك 7", false).len(), 2);

        let cx = probe::window(cx, move |_, _| {
            div()
                .w(px(110.))
                .text_style(TextStyle::Body)
                .child(wrapped(text))
                .into_any_element()
        });
        let run = |cx: &mut gpui::VisualTestContext, name| cx.debug_bounds(name).expect(name);
        let (first, second) = (run(cx, "fp-run-0"), run(cx, "fp-run-1"));
        let last = run(cx, "fp-run-3");
        assert_eq!(first.right(), px(110.), "the first word at the right");
        assert_eq!(second.top(), first.top());
        assert!(second.right() <= first.left() + px(0.5), "{second:?}");
        assert!(last.top() > first.top(), "the last in another line");
    }

    /// What fits is drawn whole, whatever GPUI would cut: it counts an emoji
    /// of a family as four.
    #[gpui::test]
    fn a_value_that_fits_is_drawn_whole(cx: &mut TestAppContext) {
        type Build = fn(&'static str) -> CutValue;
        let builds: [Build; 3] = [
            |value| CutValue::new(value),
            |value| CutValue::at_end(value),
            |value| CutValue::in_lines(value, 1, u(TextStyle::Body.line_height())),
        ];
        for build in builds {
            for (width, whole) in [(400., true), (60., false)] {
                let cx = probe::window(cx, move |_, _| {
                    let value = build("Lieferantenportal Nordhafen");
                    div()
                        .flex()
                        .w(px(width))
                        .text_style(TextStyle::Body)
                        .child(value)
                        .into_any_element()
                });
                assert_eq!(
                    cx.debug_bounds("fp-value-whole").is_some(),
                    whole,
                    "{width}"
                );
            }
        }
    }

    /// A mark that was found in another text, or that ends inside a letter,
    /// is left out instead of ending the app.
    #[gpui::test]
    fn a_mark_that_does_not_fit_is_left_out(cx: &mut TestAppContext) {
        let style = HighlightStyle::default();
        for (name, parts, kept) in [
            ("", [0..3, 0..9], None),
            ("N.WEISS", [2..7, 5..20], Some(2..7)),
            ("Müller", [0..2, 3..6], Some(3..6)),
            ("Müller", [3..4, 0..1], Some(3..4)),
            ("Müller", [2..2, 3..4], Some(3..4)),
        ] {
            let marked = FadingName::new(name, LIGHT.bg_window.hsla).marked(parts, style);
            let left = marked.marked.iter().map(|(part, _)| part.clone());
            assert!(left.eq(kept.clone()), "{name}: {kept:?}");
        }
        probe::window(cx, |_, _| {
            div()
                .flex()
                .child(
                    FadingName::new("", LIGHT.bg_window.hsla)
                        .marked(Some(0..3), HighlightStyle::default()),
                )
                .into_any_element()
        });
    }

    /// People count characters as they see them.
    #[test]
    fn a_family_is_one_character() {
        for (text, count) in [
            ("NHP 100", 7),
            (
                "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
                1,
            ),
            ("u\u{308}ber", 4),
            ("\u{1F44B}\u{1F3FD}\u{2764}\u{FE0F}", 2),
            ("", 0),
        ] {
            assert_eq!(seen(text), count, "{text}");
        }
    }

    /// Where the last words do not fit either, they are cut with a tooltip,
    /// or left out where they give way to what stands before them.
    #[gpui::test]
    fn the_last_words_are_cut_with_a_tooltip_or_left_out(cx: &mut TestAppContext) {
        for (width, or_nothing, drawn, tips) in [
            (400., false, true, false),
            (30., false, true, true),
            (30., true, false, false),
            (400., true, true, false),
        ] {
            let cx = probe::window(cx, move |_, _| {
                let words = Fitting::new(["Copied, 7 s left".into()], u(16.));
                let words = if or_nothing {
                    words.or_nothing(u(14.))
                } else {
                    words
                };
                div()
                    .w(px(width))
                    .flex()
                    .text_style(TextStyle::Callout)
                    .child(words)
                    .into_any_element()
            });
            let words = cx.debug_bounds("fp-wording-last");
            assert_eq!(words.is_some(), drawn, "{width}, {or_nothing}");
            let tip = heard::tooltip_at(cx, point(px(8.), px(8.)));
            assert_eq!(tip.is_some(), tips, "{width}, {or_nothing}");
        }
    }

    /// A title in two lines has a tooltip when it takes a third.
    #[gpui::test]
    fn a_title_that_takes_a_third_line_has_a_tooltip(cx: &mut TestAppContext) {
        let line = TextStyle::Body.line_height();
        for (title, tips) in [
            ("Nordhafen", false),
            ("Musterhandel Verwaltungsgesellschaft", false),
            (
                "Musterhandel Verwaltungsgesellschaft mbH und Co. KG Nordwest, Bremerhaven",
                true,
            ),
            (
                "حساب البنك الرئيسي للشركة العالمية للتجارة حساب البنك الرئيسي للشركة العالمية",
                true,
            ),
        ] {
            let cx = probe::window(cx, move |_, _| {
                div()
                    .debug_selector(|| "place".into())
                    .w(px(260.))
                    .flex()
                    .text_style(TextStyle::Body)
                    .child(CutValue::in_lines(title, 2, u(line)))
                    .into_any_element()
            });
            let place = cx.debug_bounds("place").expect("the title");
            let two = cx.update(|window, _| u(2. * line).to_pixels(window.rem_size()));
            assert!(place.size.height <= two + px(1.), "{title}: {place:?}");
            let tip = heard::tooltip_at(cx, place.center());
            assert_eq!(tip.is_some(), tips, "{title}");
        }
    }

    /// The name is a text without an id, and what carries the tooltip has no
    /// role, so neither writes a node.
    #[gpui::test]
    fn a_name_writes_no_node(cx: &mut TestAppContext) {
        let (role, id) = probe::in_frame(cx, |_, _| {
            let name = FadingName::new("Nordhafen AG", LIGHT.bg_window.hsla).into_element();
            (probe::node_of(&name).0, name.id())
        });
        assert_eq!((role, id), (None, None));
    }
}
