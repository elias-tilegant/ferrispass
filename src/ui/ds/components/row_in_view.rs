//! How long the selected row of a result list has been fully in view.
//!
//! The panel holds back every action that touches a secret until the row it
//! acts on has been on screen, whole, for a moment. The list knows where its
//! rows are, so it says so here, once for every frame it paints: since when
//! the selected row has been inside the list's window with its top and its
//! bottom edge. A row that is cut off, under a fade, scrolled away or not drawn
//! yet has no time, and one that comes back starts a new one.
//!
//! The panel clears the time when what the row shows changes. The time also
//! belongs to one place in the list: asked about any other row, the answer
//! is none, so a selection that has just moved is not in view before a
//! frame has shown it there.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    Bounds, IntoElement, Pixels, Styled as _, UniformListScrollHandle, canvas, point, px, size,
};

use super::main_window::{gone_above, more_below};
use crate::ui::ds::typography::u;

/// Half a point: the edges of a row that the list scrolled exactly to its
/// own edge may differ by less than that.
const TOLERANCE: Pixels = px(0.5);

/// Since when the selected row has been fully in view, on GPUI's clock.
#[derive(Clone, Debug, Default)]
pub struct RowInView(Rc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    /// The place of the row and when it came fully into view.
    seen: Cell<Option<(usize, Instant)>>,
    /// The list is asked to scroll to the selected row again.
    reveal: Cell<bool>,
}

impl RowInView {
    pub fn new() -> Self {
        Self::default()
    }

    /// Since when the selected row, the one at `index`, has been fully in
    /// view without a break, or `None` while it is not.
    pub fn since(&self, index: usize) -> Option<Instant> {
        self.0
            .seen
            .get()
            .filter(|(seen, _)| *seen == index)
            .map(|(_, since)| since)
    }

    /// Forgets the time, for a row that now shows something else.
    pub fn clear(&self) {
        self.0.seen.set(None);
    }

    /// Asks the list to scroll the selected row into view with the next
    /// frame. The list does so by itself when the selection changes; this is
    /// for a row that is selected already and was scrolled away.
    pub fn reveal(&self) {
        self.0.reveal.set(true);
    }

    pub(super) fn take_reveal(&self) -> bool {
        self.0.reveal.take()
    }

    /// What a frame showed: the selected row that was fully in view, if any.
    fn note(&self, in_view: Option<usize>, now: Instant) {
        match in_view {
            Some(index) if self.since(index).is_some() => {}
            Some(index) => self.0.seen.set(Some((index, now))),
            None => self.clear(),
        }
    }

    /// An empty element that takes the note when it paints. The list places
    /// it after its rows, because GPUI settles where a list is scrolled to
    /// while it lays the rows out. `fades` is how high those of the list are at
    /// the upper and the lower edge, in points, while rows go on there.
    pub(super) fn watch(
        &self,
        selected: Option<usize>,
        count: usize,
        inset: f32,
        fades: [f32; 2],
        scroll: &UniformListScrollHandle,
    ) -> impl IntoElement + use<> {
        let (this, scroll) = (self.clone(), scroll.clone());
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let clip = window.content_mask().bounds;
                let pixels = |points: f32| u(points).to_pixels(window.rem_size());
                let (inset, fades) = (pixels(inset), fades.map(pixels));
                let in_view = selected
                    .filter(|index| fully_in_view(*index, count, inset, fades, &scroll, clip));
                this.note(in_view, cx.background_executor().now());
            },
        )
        .absolute()
        .size_full()
    }
}

/// Whether the row at `index` of `count` is inside the list's window and
/// inside `clip`, what the elements around the list let through, from its
/// top to its bottom edge. All rows are as high as the first. The first one
/// starts `inset` under the list's edge, and the rows show up to that edge, or
/// up to the one of `fades` that is drawn there. In a list too low for a row
/// and both fades the row alone counts, or no row would ever be in view.
fn fully_in_view(
    index: usize,
    count: usize,
    inset: Pixels,
    [above, below]: [Pixels; 2],
    scroll: &UniformListScrollHandle,
    clip: Bounds<Pixels>,
) -> bool {
    let state = scroll.0.borrow();
    let Some(laid_out) = state.last_item_size else {
        return false;
    };
    if index >= count {
        return false;
    }
    // GPUI notes the room the rows have, without the inset around them.
    let list = Bounds {
        origin: state.base_handle.bounds().origin,
        size: laid_out.item + size(inset * 2., inset * 2.),
    };
    let height = laid_out.contents.height / count as f32;
    let first = list.origin + point(inset, inset + state.base_handle.offset().y);
    let row = Bounds::new(
        first + point(px(0.), height * index as f32),
        size(laid_out.item.width, height),
    );
    // As the fades are drawn, see `main_window::fold`.
    let handle = &state.base_handle;
    let has_room = list.size.height >= height + above + below;
    let above = above.min(gone_above(handle)).max(px(0.));
    let above = if has_room { above } else { px(0.) };
    let below = if has_room && more_below(handle) {
        below
    } else {
        px(0.)
    };
    let seen = Bounds::from_corners(
        list.origin + point(px(0.), above),
        list.bottom_right() - point(px(0.), below),
    );
    let window = seen.intersect(&clip);
    height > px(0.)
        && row.top() >= window.top() - TOLERANCE
        && row.bottom() <= window.bottom() + TOLERANCE
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{
        InteractiveElement as _, Modifiers, ParentElement as _, ScrollDelta, ScrollEvent,
        SharedString, TestAppContext, TouchPhase, VisualTestContext, div,
    };
    use gpui_component::IconName;

    use super::super::{ResultList, Row, RowParts, Tile, VaultBadge, probe};
    use super::*;
    use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

    const ROWS: usize = 40;

    fn row(index: usize) -> Row {
        let text = SharedString::new_static;
        Row::new(
            ("result", index),
            index,
            ROWS,
            RowParts::new(text("Web login"), text("Salesforce")).vault(text("Personal")),
            Tile::new(IconName::Globe),
            VaultBadge::Personal,
        )
    }

    /// A window with a list of forty rows, 220 points high, `clip` points of
    /// which the element around it lets through.
    fn listed<'a>(
        cx: &'a mut TestAppContext,
        in_view: &RowInView,
        selected: &Rc<Cell<Option<usize>>>,
        clip: f32,
    ) -> &'a mut VisualTestContext {
        let (in_view, selected) = (in_view.clone(), selected.clone());
        probe::window(cx, move |_, _| {
            let list = ResultList::new(
                "results",
                SharedString::new_static("Results"),
                ROWS,
                |index, _, _| row(index),
            )
            .selected(selected.get())
            .report_in_view(&in_view);
            div()
                .id("clip")
                .h(u(clip))
                .overflow_hidden()
                .child(div().h(u(220.)).child(list))
                .into_any_element()
        })
    }

    /// Draws a frame a second after the last one and says when.
    fn frame(cx: &mut VisualTestContext) -> Instant {
        cx.executor().advance_clock(Duration::from_secs(1));
        let now = cx.update(|_, cx| cx.background_executor().now());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        now
    }

    fn scroll_by(cx: &mut VisualTestContext, delta: f32) {
        cx.simulate_event(ScrollEvent {
            position: point(px(10.), px(10.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..ScrollEvent::default()
        });
    }

    /// The time starts with the first frame that shows the whole row, and
    /// later frames leave it as it is. Scrolled away, even by a few points,
    /// the row has none; back in view it starts again.
    #[gpui::test]
    fn the_time_starts_when_the_whole_row_shows_and_again_when_it_comes_back(
        cx: &mut TestAppContext,
    ) {
        let in_view = RowInView::new();
        let selected = Rc::new(Cell::new(Some(0)));
        let cx = listed(cx, &in_view, &selected, 220.);
        frame(cx);
        in_view.clear();
        let first = frame(cx);
        assert_eq!(in_view.since(0), Some(first), "the first row, whole");
        frame(cx);
        assert_eq!(
            in_view.since(0),
            Some(first),
            "a later frame changes nothing"
        );
        assert_eq!(in_view.since(1), None, "the time is the selected row's");

        scroll_by(cx, -4.);
        frame(cx);
        assert_eq!(in_view.since(0), None, "cut off at its top edge");
        scroll_by(cx, 4.);
        let again = frame(cx);
        let since = in_view.since(0).expect("whole again");
        assert!(since > first && since <= again, "and it starts anew");

        in_view.clear();
        assert_eq!(in_view.since(0), None, "cleared");
        let cleared = frame(cx);
        assert_eq!(in_view.since(0), Some(cleared));
    }

    /// A selection that moves out of view is scrolled there, and its time
    /// starts with that frame. Scrolled away and asked for again, the list
    /// goes back to it although the selection is the same.
    #[gpui::test]
    fn reveal_scrolls_back_to_a_row_that_is_selected_already(cx: &mut TestAppContext) {
        let in_view = RowInView::new();
        let selected = Rc::new(Cell::new(Some(0)));
        let cx = listed(cx, &in_view, &selected, 220.);
        frame(cx);

        selected.set(Some(30));
        assert_eq!(in_view.since(30), None, "no frame has shown it yet");
        let moved = frame(cx);
        assert_eq!(in_view.since(30), Some(moved));
        assert_eq!(in_view.since(0), None);

        scroll_by(cx, 5000.);
        frame(cx);
        assert_eq!(in_view.since(30), None, "scrolled away by the pointer");
        frame(cx);
        assert_eq!(in_view.since(30), None, "and it stays away");
        in_view.reveal();
        let back = frame(cx);
        assert_eq!(in_view.since(30), Some(back), "asked for, it is back");
        frame(cx);
        assert_eq!(in_view.since(30), Some(back), "asked once, scrolled once");
    }

    /// A row the list went to is in view, whichever way the keys came. With
    /// fades it goes out of view as soon as it is under one of them, and without
    /// them at the edge of the list.
    #[gpui::test]
    fn a_row_under_a_fade_is_not_in_view(cx: &mut TestAppContext) {
        for fades in [true, false] {
            let in_view = RowInView::new();
            let selected = Rc::new(Cell::new(Some(0)));
            let (seen, chosen) = (in_view.clone(), selected.clone());
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(TEXT_SIZE_STANDARD));
                let name = SharedString::new_static("Results");
                let list = ResultList::new("results", name, ROWS, |index, _, _| row(index))
                    .selected(chosen.get())
                    .report_in_view(&seen);
                let list = if fades {
                    list.fades_into(gpui::red())
                } else {
                    list
                };
                div().h(u(220.)).child(list).into_any_element()
            });
            frame(cx);
            for step in (1..ROWS).chain((0..ROWS - 1).rev()) {
                selected.set(Some(step));
                let now = frame(cx);
                assert_eq!(in_view.since(step), Some(now), "{fades} {step}");
            }
            // Rows are 44 points high. Row 20 comes in from below with its
            // lower edge at 176 of 220 points, and the fade begins at 192. Row
            // 10 comes in from above and stops right at the edge or the fade.
            for (from, step, by, stays) in [(0, 20, 3., 5), (ROWS - 1, 10, -3., 0)] {
                selected.set(Some(from));
                frame(cx);
                selected.set(Some(step));
                frame(cx);
                assert!(in_view.since(step).is_some(), "{fades} {step}");
                let steps = (1..=20).take_while(|_| {
                    scroll_by(cx, by);
                    frame(cx);
                    in_view.since(step).is_some()
                });
                let stays = if fades { stays } else { 0 };
                assert_eq!(steps.count(), stays, "{fades} {step}");
            }
        }
    }

    /// In a list too low for a row and both fades the row is still in view, or
    /// Return would never do anything there.
    #[gpui::test]
    fn a_row_in_a_low_list_comes_into_view(cx: &mut TestAppContext) {
        let in_view = RowInView::new();
        let seen = in_view.clone();
        let selected = Rc::new(Cell::new(Some(0)));
        let chosen = selected.clone();
        let cx = probe::window(cx, move |_, _| {
            let name = SharedString::new_static("Results");
            let list = ResultList::new("results", name, ROWS, |index, _, _| row(index))
                .selected(chosen.get())
                .fades_into(gpui::red())
                .report_in_view(&seen);
            div().h(u(56.)).child(list).into_any_element()
        });
        frame(cx);
        for step in [7, 3] {
            selected.set(Some(step));
            let now = frame(cx);
            assert_eq!(in_view.since(step), Some(now), "{step}");
        }
    }

    /// What hides a part of the list hides the row under it too.
    #[gpui::test]
    fn a_row_behind_the_edge_of_what_is_around_the_list_is_not_in_view(cx: &mut TestAppContext) {
        let in_view = RowInView::new();
        let selected = Rc::new(Cell::new(Some(0)));
        let cx = listed(cx, &in_view, &selected, 20.);
        frame(cx);
        assert_eq!(in_view.since(0), None, "20 points show less than a row");
        selected.set(None);
        frame(cx);
        assert_eq!(in_view.since(0), None, "nothing is selected");
    }
}
