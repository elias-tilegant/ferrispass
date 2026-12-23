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
//! middle instead, [`CutValue`], and has the same tooltip only then. And where
//! there are shorter words for the same, [`Fitting`] takes them before
//! anything is cut.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;

use gpui::{
    AnyElement, AnyView, App, AvailableSpace, Background, Bounds, ContentMask, Display, Element,
    ElementId, GlobalElementId, HighlightStyle, Hsla, InspectorElementId, InteractiveElement as _,
    IntoElement, LayoutId, Overflow, ParentElement as _, Pixels, Position, Rems, SharedString,
    StatefulInteractiveElement as _, Style, Styled as _, StyledText, Window, div,
    linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, relative, size,
};
use gpui_component::tooltip::Tooltip;

use crate::ui::ds::typography::u;

/// How much of a long name fades, in points.
const FADE: f32 = 24.;

/// A name wider than its place by less than this still fits: layout rounds.
const SLACK: f32 = 0.5;

/// The widest a tooltip with a whole name gets, in points. A longer one goes
/// on in the next line.
const TIP: f32 = 360.;

/// A name on one line that fades at the end of its place.
pub struct FadingName {
    name: SharedString,
    surface: Hsla,
    hover: Option<(SharedString, Hsla)>,
    marked: Vec<(Range<usize>, HighlightStyle)>,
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
            fills: false,
        }
    }

    /// Sets parts of the name apart, such as the letters that were searched.
    /// The ranges are bytes of the name, in order.
    pub fn marked(
        mut self,
        parts: impl IntoIterator<Item = Range<usize>>,
        style: HighlightStyle,
    ) -> Self {
        self.marked = parts.into_iter().map(|part| (part, style)).collect();
        self
    }

    /// The color behind the name while the pointer is over the element that
    /// carries `group` through GPUI's `group()`.
    pub fn hover(mut self, group: impl Into<SharedString>, surface: Hsla) -> Self {
        self.hover = Some((group.into(), surface));
        self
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

/// A gradient into `surface`, from nothing at the top.
pub(super) fn fade_down(surface: Hsla) -> Background {
    linear_gradient(
        180.,
        linear_color_stop(surface.opacity(0.), 0.),
        linear_color_stop(surface, 1.),
    )
}

/// The tooltip with all of `whole`.
fn tip(whole: SharedString) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let whole = whole.clone();
        Tooltip::element(move |_, _| {
            div()
                .debug_selector(|| "fp-whole-text".into())
                .max_w(u(TIP))
                .child(whole.clone())
        })
        .build(window, cx)
    }
}

/// The id of what carries the tooltip. Names beside each other need one each,
/// or they share a tooltip that closes at once. It holds no name.
fn tooltip_id(name: &str) -> ElementId {
    let mut hasher = DefaultHasher::new();
    name.hash(&mut hasher);
    ElementId::from(("whole-name", hasher.finish()))
}

impl IntoElement for FadingName {
    type Element = FadingLine;

    fn into_element(self) -> FadingLine {
        let whole = self.name.clone();
        let fade = div()
            .debug_selector(|| "fp-name-fade".into())
            .absolute()
            .top_0()
            .right_0()
            .h_full()
            .w(u(FADE))
            .max_w(relative(1.))
            .bg(fade_right(self.surface))
            .when_some(self.hover, |this, (group, surface)| {
                this.group_hover(group, move |style| style.bg(fade_right(surface)))
            });
        FadingLine {
            text: div()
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
            end: div()
                .id(tooltip_id(&whole))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .tooltip(tip(whole))
                .child(fade)
                .into_any_element(),
            fills: self.fills,
            long: false,
        }
    }
}

/// What [`FadingName`] draws: the text at its full width and, only when that
/// is wider than the place, the fade with the tooltip.
pub struct FadingLine {
    text: AnyElement,
    end: AnyElement,
    fills: bool,
    long: bool,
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
        let end = self.end.request_layout(window, cx);
        let mut style = Style {
            display: Display::Flex,
            position: Position::Relative,
            flex_shrink: 1.,
            ..Style::default()
        };
        style.overflow.x = Overflow::Hidden;
        style.overflow.y = Overflow::Hidden;
        style.min_size.width = px(0.).into();
        if self.fills {
            style.flex_grow = 1.;
            style.flex_basis = px(0.).into();
        }
        (window.request_layout(style, [text, end], cx), text)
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
        self.long = width > bounds.size.width + px(SLACK);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.text.prepaint(window, cx);
            if self.long {
                self.end.prepaint(window, cx);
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
            if self.long {
                self.end.paint(window, cx);
            }
        });
    }
}

/// A value on one line that loses its middle when it is longer than its
/// place. The tooltip with all of it is there only then. For what everybody
/// may see: a secret and a code are never handed to it.
pub(super) struct CutValue {
    text: AnyElement,
    whole: AnyElement,
    end: AnyElement,
    cut: bool,
}

impl CutValue {
    pub fn new(value: impl Into<SharedString>) -> Self {
        let value = value.into();
        Self {
            text: div()
                .min_w(px(0.))
                .truncate()
                .text_ellipsis_middle()
                .child(value.clone())
                .into_any_element(),
            // Laid out to know how wide the value is, and never drawn.
            whole: div()
                .whitespace_nowrap()
                .child(value.clone())
                .into_any_element(),
            end: div()
                .id(tooltip_id(&value))
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .tooltip(tip(value))
                .into_any_element(),
            cut: false,
        }
    }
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
        let end = self.end.request_layout(window, cx);
        let mut style = Style {
            display: Display::Flex,
            position: Position::Relative,
            flex_shrink: 1.,
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        (window.request_layout(style, [text, end], cx), ())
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
        let room = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let whole = self.whole.layout_as_root(room, window, cx).width;
        self.cut = whole > bounds.size.width + px(SLACK);
        self.text.prepaint(window, cx);
        if self.cut {
            self.end.prepaint(window, cx);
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
        if self.cut {
            self.end.paint(window, cx);
        }
    }
}

/// One of several wordings for the same, the longest first: the first that
/// fits the room its line has left. The last is cut if even that is too long.
/// It writes no node; what is around it says the longest.
pub(super) struct Fitting {
    wordings: Vec<AnyElement>,
    height: Rems,
    shown: usize,
}

impl Fitting {
    /// `height` is the height of the line the words are set in.
    pub fn new(wordings: impl IntoIterator<Item = SharedString>, height: Rems) -> Self {
        let mut wordings: Vec<_> = wordings.into_iter().collect();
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
            height,
            shown: 0,
        }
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
        let mut style = Style {
            flex_grow: 1.,
            flex_shrink: 1.,
            flex_basis: px(0.).into(),
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        style.size.height = self.height.into();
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
        let last = self.wordings.len().saturating_sub(1);
        let free = AvailableSpace::MaxContent;
        for (at, words) in self.wordings.iter_mut().enumerate() {
            let wide = words.layout_as_root(size(free, free), window, cx).width;
            let fits = wide <= bounds.size.width + px(SLACK);
            if fits || at == last {
                if !fits {
                    let room = AvailableSpace::Definite(bounds.size.width);
                    words.layout_as_root(size(room, free), window, cx);
                }
                self.shown = at;
                words.prepaint_at(bounds.origin, window, cx);
                break;
            }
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
        if let Some(words) = self.wordings.get_mut(self.shown) {
            words.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{AnyElement, Modifiers, TestAppContext};

    use super::super::super::probe;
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
            cx.simulate_mouse_move(place.center(), None, Modifiers::default());
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let tip = cx.debug_bounds("fp-whole-text");
            assert_eq!(tip.is_some(), tips, "fades: {fades}, {width} wide");
        }
        let long = "https://service.nordhafen.example/portal/lieferanten/".repeat(3);
        let cx = probe::window(cx, move |_, _| {
            value(200., CutValue::new(long.clone()).into_any_element())
        });
        let place = cx.debug_bounds("place").expect("the place");
        cx.simulate_mouse_move(place.center(), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let tip = cx.debug_bounds("fp-whole-text").expect("a tooltip").size;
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

    #[test]
    fn names_beside_each_other_have_tooltips_of_their_own() {
        assert_ne!(tooltip_id("NHP 100"), tooltip_id("N.WEISS"));
        assert!(!format!("{:?}", tooltip_id("N.WEISS")).contains("WEISS"));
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
