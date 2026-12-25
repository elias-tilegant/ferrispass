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
//! the block says how much of it is still hidden: [`MoreBelow`] stands on the
//! line over it, where the page fades, and leads on, [`Edge::read_on`]. All of
//! this is known once the page is laid out and costs no second frame.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, Div, Element, ElementId, FocusHandle,
    GlobalElementId, HitboxBehavior, Hsla, InspectorElementId, InteractiveElement as _,
    IntoElement, LayoutId, ParentElement as _, Pixels, RenderOnce, ScrollHandle, SharedString,
    Styled as _, Window, canvas, div, fill, point, px, size,
};

use super::EntryShape;
use super::axis::REACH;
use super::control::{QuietVerb, VerbSize, VerbTone};
use super::fold::FOLD;
use super::name::fade_down;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, u};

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
    /// Where the block begins.
    top: Cell<Pixels>,
    /// How far below that its place is.
    away: Cell<Pixels>,
    /// Where the last line of the block ends.
    end: Cell<Pixels>,
    /// What has the keyboard comes before the block.
    leads_to_it: Cell<bool>,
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

    /// Goes on down `page` by what can be read over the block, less a line, so
    /// that nobody loses the place. However long a page is, all of it was on
    /// the screen when this comes to its end.
    pub fn read_on(&self, page: &ScrollHandle, window: &Window) {
        let points = |points| u(points).to_pixels(window.rem_size());
        let over = self.over(page.bounds());
        let line = points(TextStyle::Body.line_height());
        let by = (over.size.height - points(FOLD) - line).max(line);
        let at = page.offset();
        page.set_offset(point(at.x, (at.y - by).max(-page.max_offset().y)));
    }

    /// Whether the block stands at the edge and not in its place, in the
    /// frame that is drawn.
    pub(super) fn holds(&self) -> bool {
        // Less is where a page ends up that goes there.
        self.0.away.get() > px(0.5)
    }

    /// What of `view` the block does not cover in this frame.
    fn over(&self, view: Bounds<Pixels>) -> Bounds<Pixels> {
        if !self.holds() {
            return view;
        }
        let end = point(view.right(), self.0.top.get());
        Bounds::from_corners(view.origin, end)
    }

    /// Where in `view` what has the keyboard shows, and how far down the page
    /// goes for it at most. A line before the block is behind it until the
    /// block is in its place, and nothing is after that. For a line after the
    /// block the page goes on.
    pub(super) fn room(&self, view: Bounds<Pixels>) -> (Bounds<Pixels>, Option<Pixels>) {
        if !self.holds() || !self.0.leads_to_it.get() {
            return (view, None);
        }
        (self.over(view), Some(self.0.away.get()))
    }

    /// Where the last line of the block ends in this frame. All of it can be
    /// read once the block is in its place, so the page fades below.
    pub(super) fn end(&self) -> Pixels {
        self.0.end.get()
    }

    /// The block begins at `top`, so far over its place.
    fn settle(&self, top: Pixels, away: Pixels) {
        let ends = self.0.ends.take();
        let hidden = ends.iter().filter(|end| **end > top + px(SLACK)).count();
        self.0.top.set(top);
        self.0.away.set(away);
        self.0.below.set(if self.holds() { hidden } else { 0 });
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
    more: Option<MoreBelow>,
    seen: Option<Seen>,
}

impl HeldBlock {
    pub fn new(edge: &Edge, shape: EntryShape) -> Self {
        Self {
            edge: edge.clone(),
            shape,
            children: Vec::new(),
            more: None,
            seen: None,
        }
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Says how much is still hidden, on the line where the page fades.
    pub fn more(mut self, more: MoreBelow) -> Self {
        self.more = Some(more);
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
        let under = u(if small { 14. } else { dimension::SPACE_20 });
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
            .pb(under)
            .children(self.children);
        Held {
            edge: self.edge,
            under: under.to_pixels(window.rem_size()),
            block: block.into_any_element(),
            more: self.more,
            said: None,
            seen: self.seen,
            ground: surface,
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
    /// The room under its last line.
    under: Pixels,
    block: AnyElement,
    more: Option<MoreBelow>,
    /// What `more` says in this frame.
    said: Option<AnyElement>,
    seen: Option<Seen>,
    ground: Hsla,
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
        self.edge.settle(bounds.top(), -up);
        self.edge.0.end.set(bounds.bottom() - self.under);
        // What is behind the block cannot be pressed, and the page still
        // scrolls.
        window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll);
        let ring_behind = window.take_autoscroll();
        self.edge.0.leads_to_it.set(ring_behind.is_some());
        // Before the answers, for Tab and for VoiceOver.
        let below = self.edge.0.below.get();
        let more = self.more.take();
        self.said = more.and_then(|more| {
            if below == 0 {
                more.goes_away(window, cx);
                return None;
            }
            Some(more.on_the_line(below, bounds, self.ground, window, cx))
        });
        window.with_element_offset(point(px(0.), up), |window| self.block.prepaint(window, cx));
        // The keyboard in a block at the edge is in view.
        let ring_here = window.take_autoscroll().filter(|_| !self.edge.holds());
        if let Some(ring) = ring_behind.or(ring_here) {
            window.request_autoscroll(ring);
        }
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
        window.paint_quad(fill(*block, self.ground));
        if self.edge.holds() {
            (self.over)(*block, window);
        }
        if let Some(said) = &mut self.said {
            said.paint(window, cx);
        }
        self.block.paint(window, cx);
        if let Some(seen) = &self.seen {
            seen(self.edge.0.below.get(), window, cx);
        }
    }
}

/// The words for a number of parts that are hidden, and fewer of them.
type Words = Box<dyn Fn(usize) -> (SharedString, SharedString)>;

type Leads = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

type Gone = Box<dyn FnOnce(&mut Window, &mut App)>;

/// How much of what has to be read is hidden behind the block, as a verb that
/// leads on: "3 more". VoiceOver reads all of the words. With nothing hidden it
/// is not there.
pub struct MoreBelow {
    words: Words,
    leads: Leads,
    stop: Option<(FocusHandle, Gone)>,
}

impl MoreBelow {
    pub fn new(
        words: impl Fn(usize) -> (SharedString, SharedString) + 'static,
        leads: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            words: Box::new(words),
            leads: Box::new(leads),
            stop: None,
        }
    }

    /// `focus` is the stop of the verb for Tab, and `gone` runs after a frame
    /// without the verb if the keyboard was on it. It has to give the keyboard
    /// to something else.
    pub fn when_gone(
        mut self,
        focus: FocusHandle,
        gone: impl FnOnce(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.stop = Some((focus, Box::new(gone)));
        self
    }

    fn goes_away(self, window: &mut Window, cx: &mut App) {
        let stop = self.stop.filter(|(focus, _)| focus.is_focused(window));
        if let Some((_, gone)) = stop {
            window.defer(cx, gone);
        }
    }

    /// The verb over the upper edge of `block`, on the ground of the page. Its
    /// arrow ends where the column does.
    fn on_the_line(
        self,
        below: usize,
        block: Bounds<Pixels>,
        ground: Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (words, short) = (self.words)(below);
        let verb = QuietVerb::new("more-below", words)
            .always_short(short)
            .size(VerbSize::Head)
            .tone(VerbTone::Primary)
            .leads_down()
            .on_click(self.leads);
        let verb = match self.stop {
            Some((focus, _)) => verb.focus_handle(focus),
            None => verb,
        };
        let mut said = div()
            .debug_selector(|| "fp-more-below".into())
            .flex()
            .occlude()
            .bg(ground)
            .child(verb)
            .into_any_element();
        let free = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let size = said.layout_as_root(free, window, cx);
        let end = block.right() - px(OVER) + u(QuietVerb::PADDING).to_pixels(window.rem_size());
        let at = point(end - size.width, block.top() - (size.height / 2.).round());
        said.prepaint_at(at, window, cx);
        said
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
        edge: Rc<RefCell<Edge>>,
        stop: FocusHandle,
        gone: Rc<Cell<usize>>,
    }

    /// A page of 400 with `parts` parts of 100, the block, and 60 after it.
    fn page(cx: &mut TestAppContext, parts: usize) -> (&mut VisualTestContext, Shown) {
        let shown = Shown {
            scroll: ScrollHandle::new(),
            seen: Rc::default(),
            behind: Rc::default(),
            led: Rc::default(),
            edge: Rc::default(),
            stop: cx.update(|cx| cx.focus_handle()),
            gone: Rc::default(),
        };
        let (scroll, seen) = (shown.scroll.clone(), shown.seen.clone());
        let (behind, led) = (shown.behind.clone(), shown.led.clone());
        let (last, stop) = (shown.edge.clone(), shown.stop.clone());
        let gone = shown.gone.clone();
        let cx = probe::window(cx, move |_, _| {
            let shape = EntryShape::for_width(px(628.), px(13.));
            let edge = Edge::default();
            last.replace(edge.clone());
            let seen = seen.clone();
            let led = led.clone();
            let gone = gone.clone();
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
                |more| {
                    let whole = format!("{more} more details");
                    (whole.into(), format!("{more} more").into())
                },
                move |_, _, _| led.set(led.get() + 1),
            )
            .when_gone(stop.clone(), move |_, _| gone.set(gone.get() + 1));
            let block = HeldBlock::new(&edge, shape)
                .child(div().w_full().h(px(40.)))
                .more(more)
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

    /// The verb leads on by what can be read over the block and no further, so
    /// each part of a long page was on the screen, and the end is reached.
    #[gpui::test]
    fn reading_on_leaves_nothing_out(cx: &mut TestAppContext) {
        for parts in [5, 20] {
            let (cx, shown) = page(cx, parts);
            let (fold, line) = cx.update(|window, _| {
                let points = |points| u(points).to_pixels(window.rem_size());
                (points(FOLD), points(TextStyle::Body.line_height()))
            });
            let top = shown.scroll.bounds().top();
            // How far down the page has been seen, from its beginning.
            let mut seen = line;
            let mut presses = 0;
            loop {
                let start = -shown.scroll.offset().y;
                assert!(
                    start + line <= seen + px(0.1),
                    "{parts} parts, press {presses}"
                );
                let block = at(cx, "fp-held-block");
                seen = start + block.top() - fold - top;
                if shown.seen.borrow().last() == Some(&0) {
                    break;
                }
                let edge = shown.edge.borrow().clone();
                cx.update(|window, _| edge.read_on(&shown.scroll, window));
                let y = -f32::from(shown.scroll.offset().y);
                scroll_to(cx, &shown, y);
                assert!(px(y) > start, "{parts} parts: it goes on");
                presses += 1;
            }
            assert_eq!(presses > 2, parts == 20, "{presses} for {parts} parts");
        }
    }

    /// Whatever takes the verb away, the keyboard is told where to go, and
    /// only if it was there.
    #[gpui::test]
    fn the_verb_says_that_it_is_gone(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let all = f32::from(shown.scroll.max_offset().y);
        scroll_to(cx, &shown, all);
        assert_eq!(shown.gone.get(), 0, "the keyboard is somewhere else");
        scroll_to(cx, &shown, 0.);
        cx.update(|window, cx| window.focus(&shown.stop, cx));
        scroll_to(cx, &shown, 1.);
        assert_eq!(shown.gone.get(), 0, "it is still there");
        scroll_to(cx, &shown, all);
        cx.run_until_parked();
        assert!(shown.gone.get() > 0);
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

    /// Nothing behind the block can be pressed. The count over it can, also in
    /// its lower half, and ends where the column does.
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
        for (led, y) in [(1, verb.top() + px(2.)), (2, verb.bottom() - px(2.))] {
            cx.simulate_click(point(verb.center().x, y), Modifiers::default());
            assert_eq!((shown.behind.get(), shown.led.get()), (0, led));
        }
        // It lets the page scroll all the same.
        cx.simulate_event(ScrollWheelEvent {
            position: block.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-50.))),
            ..ScrollWheelEvent::default()
        });
        assert_eq!(shown.scroll.offset().y, px(-50.));
    }

    /// The count stands on the line over the block, on the ground of the page,
    /// and covers no word of the question under it.
    #[gpui::test]
    fn the_count_stands_on_the_line(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let (block, more) = (at(cx, "fp-held-block"), at(cx, "fp-more-below"));
        assert!((more.center().y - block.top()).abs() <= px(0.5));
        let pad = cx.update(|window, _| u(dimension::SPACE_16).to_pixels(window.rem_size()));
        assert!(more.bottom() < block.top() + pad);
        let grounds = cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            let covers = |quad: &&gpui::Quad| {
                let there = quad.bounds.map(|edge| px(edge.0 / scale));
                there == more && !quad.background.is_transparent()
            };
            quads.iter().filter(covers).count()
        });
        assert_eq!(grounds, 1);
        let all = f32::from(shown.scroll.max_offset().y);
        scroll_to(cx, &shown, all);
        assert!(cx.debug_bounds("fp-quiet-verb").is_none());
    }

    /// All of the block can be read as soon as it is in its place, also while
    /// the page goes on right under it.
    #[gpui::test]
    fn the_page_does_not_fade_over_the_block(cx: &mut TestAppContext) {
        let (cx, shown) = page(cx, 6);
        let all = f32::from(shown.scroll.max_offset().y);
        let (rem, scale) = cx.update(|window, _| (window.rem_size(), window.scale_factor()));
        let (fold, under) = (
            u(FOLD).to_pixels(rem),
            u(dimension::SPACE_20).to_pixels(rem),
        );
        scroll_to(cx, &shown, all);
        let below = at(cx, "page").bottom() - at(cx, "fp-held-block").bottom();
        for free in [1., 5., 30.] {
            // So much room is under the block.
            scroll_to(cx, &shown, all - f32::from(below) + free);
            let (page, block) = (at(cx, "page"), at(cx, "fp-held-block"));
            assert!((page.bottom() - block.bottom() - px(free)).abs() < px(0.6));
            let high = fold.min(px(free) + under);
            let fades = cx.update(|window, _| {
                let quads = window.painted_quads();
                let high_as = |quad: &&gpui::Quad| {
                    let bounds = quad.bounds.map(|edge| px(edge.0 / scale));
                    (bounds.bottom() - page.bottom()).abs() < px(0.6)
                        && (bounds.size.height - high).abs() < px(1.1)
                };
                quads.iter().filter(high_as).count()
            });
            assert_eq!(fades, 1, "{free} under it");
        }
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
