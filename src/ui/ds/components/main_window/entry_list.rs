//! The frame around the rows of the list: one stop for Tab, one list box for
//! VoiceOver, the head that sticks and the fades at both edges.
//!
//! What stands in it is the caller's: a few rows as they are, or the Kit's
//! virtual list for a vault of thousands, which scrolls by itself. The keys
//! that move the selection belong to the window.
//!
//! The ring of the list is that of one of its rows, and the list never has
//! one around itself: a line around half the window looks like a mistake. The
//! caller rings the first row where nothing is selected and Tab led here.

use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::fold::{GONE_ROWS, fold, fold_above, gone_above, more_below};
use super::list_head::{GROUP_HEAD, GroupHead};
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// Whether more follows below what a list shows.
type More = Box<dyn Fn() -> bool>;

/// How much of a list has gone up behind its upper edge.
type Gone = Box<dyn Fn() -> Pixels>;

/// The rows of the list.
#[derive(IntoElement)]
pub struct EntryList {
    id: ElementId,
    name: SharedString,
    focus: FocusHandle,
    scroll: Option<ScrollHandle>,
    more: Option<More>,
    gone: Option<Gone>,
    sticky: Option<GroupHead>,
    empty: bool,
    children: Vec<AnyElement>,
}

impl EntryList {
    /// `name` is what VoiceOver reads for the list, such as "Entries". Panics
    /// on an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        focus: FocusHandle,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a list needs a name");
        Self {
            id: id.into(),
            name,
            focus,
            scroll: None,
            more: None,
            gone: None,
            sticky: None,
            empty: false,
            children: Vec::new(),
        }
    }

    /// The list scrolls what stands in it.
    pub fn scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// What stands in the list scrolls by itself, and `more` says whether
    /// something follows below.
    pub fn more(mut self, more: impl Fn() -> bool + 'static) -> Self {
        self.more = Some(Box::new(more));
        self
    }

    /// The same for the upper edge: `gone` says how much has scrolled away
    /// above.
    pub fn gone(mut self, gone: impl Fn() -> Pixels + 'static) -> Self {
        self.gone = Some(Box::new(gone));
        self
    }

    /// The head of the group under the upper edge, once its own head has
    /// scrolled away.
    pub fn sticky(mut self, head: Option<GroupHead>) -> Self {
        self.sticky = head.map(GroupHead::sticks);
        self
    }

    /// There is no entry: an empty folder, or a search that found nothing.
    /// Tab passes the list by.
    pub fn empty(mut self, empty: bool) -> Self {
        self.empty = empty;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = AnyElement>) -> Self {
        self.children.extend(children);
        self
    }
}

impl RenderOnce for EntryList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = cx.ds().colors.bg_window.hsla;
        let more = self.more.or_else(|| {
            let scroll = self.scroll.clone()?;
            Some(Box::new(move || more_below(&scroll)) as More)
        });
        let gone = self.gone.or_else(|| {
            let scroll = self.scroll.clone()?;
            Some(Box::new(move || gone_above(&scroll)) as Gone)
        });
        // Over the head that sticks it ends above the name. So it shows on a
        // name the next head pushes out, and nowhere on one that stands still.
        let fades = match self.sticky {
            Some(_) => dimension::SPACE_6,
            None => GONE_ROWS,
        };
        let list = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-entry-list".into())
                .role(Role::ListBox)
                .aria_label(self.name)
                .track_focus(&self.focus.tab_stop(!self.empty)),
        )
        .size_full()
        .px(px(dimension::SPACE_8))
        .when_some(self.scroll, |this, scroll| {
            this.overflow_y_scroll().track_scroll(&scroll)
        })
        .children(self.children);
        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(list)
            // Cut off at the top of the rows, where the next head pushes it.
            .children(self.sticky.map(|head| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(u(GROUP_HEAD.0))
                    .overflow_hidden()
                    .child(head)
            }))
            .children(gone.map(|gone| fold_above(surface, fades, gone)))
            .children(more.map(|more| fold(surface, more)))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{Modifiers, TestAppContext, VisualTestContext, point};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;
    use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

    /// The list is one stop for Tab and a list box with a name.
    #[gpui::test]
    fn the_list_is_one_stop(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let handle = focus.clone();
        let said = heard::of(cx, move |_, _| {
            EntryList::new("list", "Entries", handle.clone()).into_any_element()
        });
        assert_eq!(
            (said[0].role, said[0].name.as_str()),
            (Role::ListBox, "Entries")
        );

        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            div()
                .flex()
                .size(px(200.))
                .child(EntryList::new("list", "Entries", handle.clone()))
                .into_any_element()
        });
        cx.update(|window, cx| window.focus_next(cx));
        assert!(cx.update(|window, _| focus.is_focused(window)));
    }

    /// Tab passes a list without entries by. One with entries has no ring
    /// around itself, also when none of them is selected.
    #[gpui::test]
    fn the_list_has_no_ring_around_itself(cx: &mut TestAppContext) {
        for empty in [false, true] {
            let focus = cx.update(|cx| cx.focus_handle());
            let handle = focus.clone();
            let cx = probe::window(cx, move |_, _| {
                let list = EntryList::new("list", "Entries", handle.clone()).empty(empty);
                div().flex().size(px(200.)).child(list).into_any_element()
            });
            cx.simulate_keystrokes("tab");
            cx.update(|window, cx| {
                window.blur(cx);
                window.focus_next(cx);
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let focused = cx.update(|window, _| focus.is_focused(window));
            assert_eq!(focused, !empty);
            assert_eq!(cx.debug_bounds("fp-focus-ring-inside"), None);
        }
    }

    /// What scrolls away fades at the upper edge: a row over the height a row
    /// keeps clear of, and over the head that sticks no further than to its
    /// name. That one stands still without a trace of the fade on it.
    #[gpui::test]
    fn the_upper_edge_fades(cx: &mut TestAppContext) {
        let painted = |cx: &mut TestAppContext, gone: f32, sticks: bool| {
            let focus = cx.update(|cx| cx.focus_handle());
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(TEXT_SIZE_STANDARD));
                let list = EntryList::new("list", "Entries", focus.clone())
                    .gone(move || px(gone))
                    .sticky(sticks.then(|| GroupHead::new("EWM")));
                div().flex().size(px(200.)).child(list).into_any_element()
            });
            let quads = cx.update(|window, _| {
                let scale = window.scale_factor();
                let quads = window.painted_quads().into_iter();
                quads
                    .map(|quad| (quad.bounds.origin.y.0, quad.bounds.size.height.0 / scale))
                    .collect::<Vec<_>>()
            });
            (quads, cx.debug_bounds("fp-name-text"))
        };
        for (sticks, high) in [(false, GONE_ROWS), (true, dimension::SPACE_6)] {
            let (at_rest, _) = painted(cx, 0., sticks);
            let (mut scrolled, name) = painted(cx, 200., sticks);
            // The last one painted: it lies over the head.
            assert_eq!(scrolled.pop(), Some((0., high)), "a head: {sticks}");
            assert_eq!(scrolled, at_rest, "a head: {sticks}");
            assert_eq!(name.is_some(), sticks);
            if let Some(name) = name {
                assert!(name.top() >= px(high), "clear of the name: {name:?}");
            }
        }
    }

    /// The head that sticks covers rows, and a press on it reaches none of
    /// them: neither where its name is nor beside it. The rows below it, also
    /// under its fade, take theirs.
    #[gpui::test]
    fn the_head_that_sticks_keeps_its_clicks(cx: &mut TestAppContext) {
        for compact in [false, true] {
            let focus = cx.update(|cx| cx.focus_handle());
            let clicks = Rc::new(Cell::new(0));
            let count = clicks.clone();
            let cx = probe::window(cx, move |_, _| {
                let count = count.clone();
                let row = div()
                    .id("row")
                    .h(px(200.))
                    .w_full()
                    .on_click(move |_, _, _| count.set(count.get() + 1));
                let head = GroupHead::new("EWM").compact(compact);
                div()
                    .flex()
                    .size(px(200.))
                    .child(
                        EntryList::new("list", "Entries", focus.clone())
                            .sticky(Some(head))
                            .child(row),
                    )
                    .into_any_element()
            });
            let head = cx.debug_bounds("fp-group-head").expect("the head");
            let band = cx.debug_bounds("fp-group-band").expect("its solid part");
            let name = cx.debug_bounds("fp-name-text").expect("the name");
            assert!(name.bottom() <= band.bottom(), "{name:?} in {band:?}");
            let click = |cx: &mut VisualTestContext, x, y| {
                cx.simulate_click(point(x, y), Modifiers::default());
            };
            click(cx, name.center().x, name.center().y);
            click(cx, head.right() - px(30.), band.top() + px(4.));
            click(cx, head.right() - px(30.), band.bottom() - px(1.));
            assert_eq!(clicks.get(), 0, "on the head, compact {compact}");
            click(cx, head.right() - px(30.), band.bottom() + px(2.));
            assert_eq!(clicks.get(), 1, "below it, compact {compact}");
        }
    }
}
