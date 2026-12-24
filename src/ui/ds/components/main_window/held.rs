//! The block of a page that stays at the lower edge while the rest scrolls:
//! a question with its two answers.
//!
//! The block has its place in the page, after what it asks about. While that
//! place is below the lower edge, the block stands at the edge and the page
//! goes on behind it, under a fade and a line. Scrolled far enough, it is in
//! its place again, and what follows it comes up under it. It takes the same
//! room either way, so nothing moves.
//!
//! What has to be read before somebody answers reports to an [`Edge`], and
//! the block says how much of it is still hidden: [`MoreBelow`] shows the
//! number and leads there. All of this is known once the page is laid out and
//! costs no second frame.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Display, Div, Element, ElementId,
    GlobalElementId, InspectorElementId, InteractiveElement as _, IntoElement, LayoutId,
    ParentElement as _, Pixels, RenderOnce, SharedString, Style, Styled as _, Window, canvas, div,
    fill, point, px, size,
};

use super::EntryShape;
use super::axis::REACH;
use super::control::{QuietVerb, VerbTone};
use super::fold::FOLD;
use super::name::fade_down;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// How far the block reaches beyond the column, in pixels: over the light
/// under the pointer and the focus ring of the lines behind it.
const OVER: f32 = REACH + 4.;

/// Of a part that ends this little behind the block, everything can be read.
const SLACK: f32 = 4.;

/// What a page and the block at its lower edge know of each other. A page
/// makes one each time it is drawn.
#[derive(Clone, Default)]
pub struct Edge(Rc<AtEdge>);

#[derive(Default)]
struct AtEdge {
    /// Where the parts end that have to be read.
    ends: RefCell<Vec<Pixels>>,
    /// How many of them end behind the block.
    below: Cell<usize>,
    held: Cell<bool>,
}

impl Edge {
    /// `part` has to be read before somebody answers.
    pub fn watches(&self, part: Div) -> Div {
        let edge = self.clone();
        let end = canvas(
            move |bounds, _, _| edge.0.ends.borrow_mut().push(bounds.bottom()),
            |_, (), _, _| {},
        );
        part.relative().child(end.absolute().inset_0())
    }

    /// Whether the block stands at the edge and not in its place, in the
    /// frame that is drawn.
    pub(super) fn holds(&self) -> bool {
        self.0.held.get()
    }

    /// The block begins at `top`.
    fn settle(&self, top: Pixels, held: bool) {
        let ends = self.0.ends.take();
        let hidden = ends.iter().filter(|end| **end > top + px(SLACK)).count();
        self.0.below.set(if held { hidden } else { 0 });
        self.0.held.set(held);
    }
}

/// Runs with every frame, with how many parts are still hidden.
type Seen = Box<dyn Fn(usize, &mut Window, &mut App)>;

/// A block that stays at the lower edge of the page it stands in.
#[derive(IntoElement)]
pub struct HeldBlock {
    edge: Edge,
    shape: EntryShape,
    children: Vec<AnyElement>,
    seen: Option<Seen>,
}

impl HeldBlock {
    pub fn new(edge: &Edge, shape: EntryShape) -> Self {
        Self {
            edge: edge.clone(),
            shape,
            children: Vec::new(),
            seen: None,
        }
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Runs `seen` with every frame that has the block in it, and says how
    /// many of the parts its [`Edge`] watches are hidden below.
    pub fn on_seen(mut self, seen: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.seen = Some(Box::new(seen));
        self
    }
}

impl RenderOnce for HeldBlock {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let small = shape.brief();
        let surface = colors.bg_entry.hsla;
        let line = colors.entry_line.hsla;
        // The line over it begins on the axis, unless the answers do not.
        let start = if shape.narrow() {
            px(0.)
        } else {
            u(shape.label() + shape.gap()).to_pixels(window.rem_size())
        };
        let block = div()
            .debug_selector(|| "fp-held-block".into())
            .flex()
            .flex_col()
            .mx(px(-OVER))
            .px(px(OVER))
            .pt(u(if small {
                dimension::SPACE_16
            } else {
                dimension::SPACE_24
            }))
            .pb(u(if small { 14. } else { dimension::SPACE_20 }))
            .bg(surface)
            // What is behind it cannot be pressed, and the page still
            // scrolls.
            .block_mouse_except_scroll()
            .children(self.children);
        Held {
            edge: self.edge,
            block: block.into_any_element(),
            seen: self.seen,
            over: move |block: Bounds<Pixels>, window: &mut Window| {
                let fold = u(FOLD).to_pixels(window.rem_size());
                let fade = Bounds::new(
                    point(block.left(), block.top() - fold),
                    size(block.size.width, fold),
                );
                window.paint_quad(fill(fade, fade_down(surface)));
                let left = block.left() + px(OVER) + start;
                let hairline = Bounds::new(
                    point(left, block.top()),
                    size(block.right() - px(OVER) - left, px(1.)),
                );
                window.paint_quad(fill(hairline, line));
            },
        }
    }
}

/// The block where it belongs in this frame.
struct Held<P> {
    edge: Edge,
    block: AnyElement,
    seen: Option<Seen>,
    /// Draws what parts the block from the page behind it.
    over: P,
}

impl<P: Fn(Bounds<Pixels>, &mut Window) + 'static> IntoElement for Held<P> {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl<P: Fn(Bounds<Pixels>, &mut Window) + 'static> Element for Held<P> {
    type RequestLayoutState = ();
    type PrepaintState = Bounds<Pixels>;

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
        (self.block.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        mut bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Bounds<Pixels> {
        let page = window.content_mask().bounds;
        let up = (page.bottom() - bounds.bottom()).min(px(0.));
        bounds.origin.y += up;
        self.edge.settle(bounds.top(), up < px(0.));
        window.with_element_offset(point(px(0.), up), |window| self.block.prepaint(window, cx));
        bounds
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        block: &mut Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.block.paint(window, cx);
        if self.edge.holds() {
            (self.over)(*block, window);
        }
        if let Some(seen) = &self.seen {
            seen(self.edge.0.below.get(), window, cx);
        }
    }
}

/// The words for a number of parts that are hidden, and fewer of them.
type Words = Box<dyn Fn(usize) -> (SharedString, SharedString)>;

type Leads = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// How much of what has to be read is hidden behind the block, as a verb that
/// leads there: "3 more details". With nothing hidden it is not there. It
/// stands in the block and takes the room that is left in its line.
pub struct MoreBelow {
    edge: Edge,
    words: Words,
    leads: Leads,
    drawn: Option<AnyElement>,
}

impl MoreBelow {
    pub fn new(
        edge: &Edge,
        words: impl Fn(usize) -> (SharedString, SharedString) + 'static,
        leads: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            edge: edge.clone(),
            words: Box::new(words),
            leads: Rc::new(leads),
            drawn: None,
        }
    }
}

impl IntoElement for MoreBelow {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for MoreBelow {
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
            display: Display::Flex,
            flex_grow: 1.,
            flex_shrink: 1.,
            flex_basis: px(0.).into(),
            ..Style::default()
        };
        style.min_size.width = px(0.).into();
        style.size.height = u(dimension::SPACE_16).into();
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
        let below = self.edge.0.below.get();
        if below == 0 {
            return;
        }
        let (words, short) = (self.words)(below);
        let verb = || {
            let leads = self.leads.clone();
            QuietVerb::new("more-below", words.clone())
                .tone(VerbTone::Primary)
                .leads_down()
                .on_click(move |event, window, cx| leads(event, window, cx))
        };
        let over = u(QuietVerb::PADDING).to_pixels(window.rem_size());
        let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let mut fits = |verb: QuietVerb| {
            let wide = verb.into_any_element().layout_as_root(free, window, cx);
            wide.width <= bounds.size.width + over
        };
        // With fewer words it is as wide as those, or its arrow would stand
        // apart from them. Without room for a word the number says enough.
        let verb = if fits(verb()) {
            verb()
        } else if fits(verb().always_short(short.clone())) {
            verb().always_short(short)
        } else {
            verb().always_short(below.to_string())
        };
        // The word ends where the line does. The box is higher than the line.
        let mut verb = div()
            .flex()
            .size_full()
            .items_center()
            .justify_end()
            .child(div().flex().min_w(px(0.)).max_w_full().child(verb))
            .into_any_element();
        let mut room = bounds;
        room.size.width += over;
        let space = size(
            AvailableSpace::Definite(room.size.width),
            AvailableSpace::Definite(room.size.height),
        );
        verb.layout_as_root(space, window, cx);
        verb.prepaint_at(room.origin, window, cx);
        self.drawn = Some(verb);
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
        if let Some(verb) = &mut self.drawn {
            verb.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Modifiers, ScrollDelta, ScrollHandle, ScrollWheelEvent, StatefulInteractiveElement as _,
        TestAppContext, VisualTestContext,
    };

    use super::super::super::probe;
    use super::super::EntryColumn;
    use super::super::nodes::heard;
    use super::*;

    const PAGE: f32 = 400.;

    struct Shown {
        scroll: ScrollHandle,
        seen: Rc<RefCell<Vec<usize>>>,
        behind: Rc<Cell<usize>>,
        led: Rc<Cell<usize>>,
    }

    /// A page of 400 with `parts` parts of 100, the block, and 60 after it.
    fn page(cx: &mut TestAppContext, parts: usize) -> (&mut VisualTestContext, Shown) {
        let shown = Shown {
            scroll: ScrollHandle::new(),
            seen: Rc::default(),
            behind: Rc::default(),
            led: Rc::default(),
        };
        let (scroll, seen) = (shown.scroll.clone(), shown.seen.clone());
        let (behind, led) = (shown.behind.clone(), shown.led.clone());
        let cx = probe::window(cx, move |_, _| {
            let shape = EntryShape::for_width(px(628.), px(13.));
            let edge = Edge::default();
            let seen = seen.clone();
            let led = led.clone();
            let mut column = EntryColumn::new("entry", "Entry", shape)
                .scroll(&scroll)
                .edge(&edge);
            for at in 0..parts {
                let behind = behind.clone();
                let press = div()
                    .id(("part", at))
                    .debug_selector(move || format!("part-{at}"))
                    .size_full()
                    .on_click(move |_, _, _| behind.set(behind.get() + 1));
                column = column.child(edge.watches(div().h(px(100.)).child(press)));
            }
            let more = MoreBelow::new(
                &edge,
                |more| (format!("{more} more details").into(), "more".into()),
                move |_, _, _| led.set(led.get() + 1),
            );
            let block = HeldBlock::new(&edge, shape)
                .child(div().flex().w_full().child(div().size(px(40.))).child(more))
                .on_seen(move |below, _, _| seen.borrow_mut().push(below));
            let after = div().debug_selector(|| "after".into()).h(px(60.));
            div()
                .debug_selector(|| "page".into())
                .w(px(628.))
                .h(px(PAGE))
                .child(column.child(block).child(after))
                .into_any_element()
        });
        (cx, shown)
    }

    fn at(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(name).expect("it is drawn")
    }

    fn scroll_to(cx: &mut VisualTestContext, shown: &Shown, y: f32) {
        shown.scroll.set_offset(point(px(0.), px(-y)));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    /// Where everything has room, the block follows what it is about.
    #[gpui::test]
    fn the_block_stands_in_its_place(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 1);
        let block = at(cx, "fp-held-block");
        assert_eq!(block.top(), at(cx, "part-0").bottom());
        assert_eq!(at(cx, "after").top(), block.bottom());
        assert!(block.bottom() < at(cx, "page").bottom());
        assert_eq!(shown.seen.borrow().last(), Some(&0));
        assert!(cx.debug_bounds("fp-quiet-verb").is_none(), "nothing hides");
    }

    /// On a longer page it stands at the lower edge until its place comes into
    /// view, is as high all the time, and what follows it comes up under it.
    #[gpui::test]
    fn the_block_stays_at_the_lower_edge(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let edge = at(cx, "page").bottom();
        let block = at(cx, "fp-held-block");
        assert_eq!(block.bottom(), edge);
        for y in [1., 150.] {
            scroll_to(cx, &shown, y);
            assert_eq!(at(cx, "fp-held-block"), block, "scrolled by {y}");
        }
        let all = f32::from(shown.scroll.max_offset().y);
        scroll_to(cx, &shown, all);
        let last = at(cx, "fp-held-block");
        assert_eq!(last.size, block.size);
        assert_eq!(last.top(), at(cx, "part-5").bottom());
        assert_eq!(at(cx, "after").top(), last.bottom());
        assert!(at(cx, "after").bottom() <= edge);
    }

    /// The verb counts what ends behind the block, in the frame it is drawn
    /// in, and is gone once all of it was scrolled past.
    #[gpui::test]
    fn what_is_hidden_is_counted(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let hidden = |cx: &mut VisualTestContext| {
            let top = at(cx, "fp-held-block").top();
            ["part-0", "part-1", "part-2", "part-3", "part-4", "part-5"]
                .into_iter()
                .filter(|part| at(cx, part).bottom() > top + px(SLACK))
                .count()
        };
        let all = f32::from(shown.scroll.max_offset().y);
        let mut counts = Vec::new();
        for y in [0., 100., 200., all] {
            scroll_to(cx, &shown, y);
            let count = hidden(cx);
            assert_eq!(shown.seen.borrow().last(), Some(&count), "at {y}");
            let said = heard::again(cx);
            let verb = format!("{count} more details");
            assert_eq!(heard::names(&said).contains(&verb.as_str()), count > 0);
            counts.push(count);
        }
        assert!(counts[0] > counts[1] && counts[1] > counts[2], "{counts:?}");
        assert_eq!(counts.last(), Some(&0));
    }

    /// Nothing behind the block can be pressed. The verb in it can, and ends
    /// where the column does.
    #[gpui::test]
    fn the_block_covers_what_is_behind_it(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let block = at(cx, "fp-held-block");
        let verb = at(cx, "fp-quiet-verb");
        let column = at(cx, "part-0");
        let padding = cx.update(|window, _| u(QuietVerb::PADDING).to_pixels(window.rem_size()));
        assert!((verb.right() - padding - column.right()).abs() < px(0.5));
        assert!(block.left() < column.left() - px(REACH));
        cx.simulate_click(
            point(block.left() + px(40.), block.bottom() - px(4.)),
            Modifiers::default(),
        );
        assert_eq!(shown.behind.get(), 0);
        cx.simulate_click(verb.center(), Modifiers::default());
        assert_eq!((shown.behind.get(), shown.led.get()), (0, 1));
        // It lets the page scroll all the same.
        cx.simulate_event(ScrollWheelEvent {
            position: block.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-50.))),
            ..ScrollWheelEvent::default()
        });
        assert_eq!(shown.scroll.offset().y, px(-50.));
    }

    /// Without room for all of its words the verb has fewer, and its arrow
    /// stands right after those. It still ends where the column does.
    #[gpui::test]
    fn fewer_words_keep_their_arrow(cx: &mut TestAppContext) {
        const WHOLE: &str = "12 more details";
        const FEWER: &str = "12 more";
        let mut verb = |room: f32, words: &'static str| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let edge = Edge::default();
                edge.0.below.set(12);
                let more =
                    MoreBelow::new(&edge, move |_| (words.into(), FEWER.into()), |_, _, _| {});
                div().flex().w(px(room)).child(more).into_any_element()
            });
            let verb = at(cx, "fp-quiet-verb");
            assert!((verb.right() - px(room + QuietVerb::PADDING)).abs() < px(0.5));
            verb.size.width
        };
        let fewer = verb(300., FEWER);
        assert!(verb(300., WHOLE) > fewer + px(20.));
        assert_eq!(verb(90., WHOLE), fewer);
        // Not even for those: the number, and never "1…".
        let number = verb(40., WHOLE);
        assert!(number < fewer - px(20.) && number > px(30.));
    }

    /// The fade is over the block, and never a second one at the edge.
    #[gpui::test]
    fn the_page_fades_once(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let all = f32::from(shown.scroll.max_offset().y);
        let fades = |cx: &mut VisualTestContext| {
            let fold = cx.update(|window, _| u(FOLD).to_pixels(window.rem_size()));
            let scale = cx.update(|window, _| window.scale_factor());
            cx.update(|window, _| {
                let quads = window.painted_quads();
                let high = |quad: &gpui::Quad| px(quad.bounds.size.height.0 / scale);
                let quads = quads
                    .iter()
                    .filter(|quad| (high(quad) - fold).abs() < px(0.6));
                quads
                    .map(|quad| px((quad.bounds.bottom().0 / scale).round()))
                    .collect::<Vec<_>>()
            })
        };
        let block = at(cx, "fp-held-block");
        assert_eq!(fades(cx), [block.top()]);
        // In its place, with more to come under it.
        scroll_to(cx, &shown, all - 20.);
        assert_eq!(fades(cx), [at(cx, "page").bottom()]);
        scroll_to(cx, &shown, all);
        assert!(fades(cx).is_empty());
    }
}
