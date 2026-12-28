//! The result list: the rows that match a search, the same in the quick
//! panel, the command palette and the main window's list.
//!
//! The rows sit in GPUI's `uniform_list`, which builds only the rows in view
//! and measures the first to place the others, so all rows of a list are as
//! high as the first. `uniform_list` writes no accessibility node of its
//! own, so the list wraps it in a box that does: a list box named with the
//! name the caller gives. The rows are options inside it.
//!
//! The list draws the selection it is given and places every row itself,
//! so a row's place, the size of the list and whether it is selected always
//! agree with the list. Moving the selection is for the screen that binds
//! the keys, ↑ and ↓ and ⌘1 to ⌘9, through [`move_selection`] and
//! [`select_by_number`], which never wrap around and never go past the end.
//! When the selection changes, the list scrolls the selected row into view.
//!
//! With [`ResultList::fades_into`] its rows fade at both edges where they go
//! on, as in the list of the main window, and the selected row keeps clear of
//! that.
//!
//! The list also notes when it first built rows for a frame, in
//! [`ResultsDrawn`], for the panel, which holds Return back until the
//! results have been on screen for a moment. Through [`RowInView`] it says
//! for every frame whether the selected row is fully in view, and since when.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    Role, ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _, UniformList,
    UniformListScrollHandle, Window, canvas, div, point, px, uniform_list,
};

use super::main_window::{FOLD, GONE_ROWS, fold, fold_above, gone_above, more_below};
use super::{Row, RowInView};
use crate::ui::ds::typography::u;

/// Which row of a list is selected, if any, in a list of how many rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListSelection {
    index: Option<usize>,
    len: usize,
}

impl ListSelection {
    /// The row at `index` in a list of `len` rows. An index past the end
    /// selects the last row, and an empty list has no selection.
    pub fn new(index: Option<usize>, len: usize) -> Self {
        let index = match len {
            0 => None,
            len => index.map(|index| index.min(len - 1)),
        };
        Self { index, len }
    }

    /// The first row of a list of `len` rows, or none in an empty list:
    /// the selection of results that just arrived.
    pub fn first(len: usize) -> Self {
        Self::new(Some(0), len)
    }

    pub fn index(self) -> Option<usize> {
        self.index
    }

    pub fn len(self) -> usize {
        self.len
    }

    pub fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// The selection `delta` rows further down, or up for a negative `delta`.
/// It stops at the first and at the last row and never wraps around: ↑ on
/// the first row keeps it, and ↓ on the last keeps that. With no row
/// selected, a move down counts from above the first row, so ↓ selects the
/// first, and a move up leaves nothing selected. An empty list keeps no
/// selection.
pub fn move_selection(selection: ListSelection, delta: isize) -> ListSelection {
    let ListSelection { index, len } = selection;
    let moved = match index {
        _ if len == 0 => return selection,
        Some(index) => index.saturating_add_signed(delta),
        None if delta > 0 => delta.unsigned_abs() - 1,
        None => return selection,
    };
    ListSelection::new(Some(moved.min(len - 1)), len)
}

/// The selection after ⌘ and `number`: 1 to 9 select the first nine rows.
/// A number past the end of the list, or outside 1 to 9, leaves the
/// selection as it was.
pub fn select_by_number(selection: ListSelection, number: u8) -> ListSelection {
    match usize::from(number).checked_sub(1) {
        Some(index) if number <= 9 && index < selection.len => {
            ListSelection::new(Some(index), selection.len)
        }
        _ => selection,
    }
}

/// When a result list first built rows for a frame, on GPUI's clock.
///
/// The panel keeps one for the results it shows and clears it when they
/// change, and holds Return back until the results have been on screen for
/// a moment. Only the first frame counts: a list drawn again because the
/// pointer moved or a one-time code ticked leaves the time as it was, so
/// Return is not held back for ever.
#[derive(Clone, Debug, Default)]
pub struct ResultsDrawn(Rc<Cell<Option<Instant>>>);

impl ResultsDrawn {
    pub fn new() -> Self {
        Self::default()
    }

    /// When the list first built rows for a frame since this was made or
    /// last cleared, or `None` if it has not yet.
    pub fn at(&self) -> Option<Instant> {
        self.0.get()
    }

    /// Forgets the time, for results that have changed.
    pub fn clear(&self) {
        self.0.set(None);
    }

    pub(super) fn note(&self, now: Instant) {
        if self.0.get().is_none() {
            self.0.set(Some(now));
        }
    }
}

/// How far down a list is scrolled for one row to be whole in view, in points
/// or pixels.
#[derive(Clone, Copy, Debug)]
struct Reach {
    /// The height of a row, and the room around all of them.
    row: f32,
    inset: f32,
    count: usize,
    /// The height of the list.
    view: f32,
    /// What the row keeps clear of at the upper and the lower edge.
    clear: [f32; 2],
}

impl Reach {
    /// From `now` to where the row at `index` is in view. On the way down the
    /// list stops where it begins with a whole row, so that it looks the same
    /// after each step.
    fn to(self, index: usize, now: f32) -> f32 {
        let begins = |index: usize| self.inset + self.row * index as f32;
        let last = begins(self.count) + self.inset - self.view;
        let last = last.max(0.);
        let now = now.clamp(0., last);
        let [above, below] = self.clear.map(|clear| clear.max(self.inset));
        // In a list so low that the row has no room for both, all of the row
        // counts and then the upper edge.
        let ends = begins(index + 1);
        let upper = (begins(index) - above).max(ends - self.view);
        let lower = (ends + below - self.view).min(upper);
        let wanted = if now > upper {
            upper
        } else if now < lower {
            let whole = (0..index).map(begins).find(|edge| *edge >= lower);
            whole.map_or(lower, |edge| edge.min(upper))
        } else {
            now
        };
        wanted.clamp(0., last)
    }
}

type RenderRow = Rc<dyn Fn(usize, &mut Window, &mut App) -> Row>;

type PickHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A list of results, each one a [`Row`].
#[derive(IntoElement)]
pub struct ResultList {
    id: ElementId,
    name: SharedString,
    count: usize,
    render_row: RenderRow,
    selected: Option<usize>,
    focused: bool,
    inset: f32,
    on_pick: Option<PickHandler>,
    drawn: Option<ResultsDrawn>,
    in_view: Option<RowInView>,
    fades_into: Option<Hsla>,
}

impl ResultList {
    /// A list of `count` rows. `name` is what VoiceOver calls the list, such
    /// as "Results" from a text key. `render_row` builds the row at an index,
    /// counted from 0; the list asks only for the rows in view. Panics if
    /// the name is empty, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        count: usize,
        render_row: impl Fn(usize, &mut Window, &mut App) -> Row + 'static,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a result list needs a name");
        Self {
            id: id.into(),
            name,
            count,
            render_row: Rc::new(render_row),
            selected: None,
            focused: true,
            inset: 0.,
            on_pick: None,
            drawn: None,
            in_view: None,
            fades_into: None,
        }
    }

    /// The surface the list lies on. Rows fade into it at the lower edge while
    /// more follow, and at the upper one once some have gone up.
    pub fn fades_into(mut self, surface: Hsla) -> Self {
        self.fades_into = Some(surface);
        self
    }

    /// What the selected row keeps clear of, in points.
    fn clear(&self) -> [f32; 2] {
        match self.fades_into {
            Some(_) => [GONE_ROWS, FOLD],
            None => [0.; 2],
        }
    }

    /// Brings the row at `index` into view with this frame: GPUI lays the rows
    /// out after what comes before them. `before` is how many rows there were
    /// in the last frame, which tells how high one is. Without that frame GPUI
    /// finds the row by itself.
    fn brings_into_view(
        &self,
        index: usize,
        before: usize,
        scroll: &UniformListScrollHandle,
    ) -> Option<impl IntoElement + use<>> {
        let laid_out = scroll.0.borrow().last_item_size;
        let row = laid_out.map(|size| size.contents.height / before.max(1) as f32);
        let Some(row) = row.filter(|row| before > 0 && *row > px(0.)) else {
            scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            return None;
        };
        let handle = scroll.0.borrow().base_handle.clone();
        let (count, inset, clear) = (self.count, self.inset, self.clear());
        let finds_it = canvas(
            move |list, window, _| {
                let points = |points: f32| f32::from(u(points).to_pixels(window.rem_size()));
                let reach = Reach {
                    row: row.into(),
                    inset: points(inset),
                    count,
                    view: list.size.height.into(),
                    clear: clear.map(points),
                };
                let now = handle.offset();
                let to = reach.to(index, f32::from(-now.y));
                handle.set_offset(point(now.x, px(-to)));
            },
            |_, (), _, _| {},
        );
        Some(finds_it.absolute().inset_0())
    }

    /// Whether the keys go to this list, which is the default. Without it
    /// the selected row turns neutral and does not say it is the active
    /// descendant, as while the action list over the results has the keys.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Room around the rows, in points. It scrolls with them, so a row that
    /// leaves the list goes right up to the list's own edge.
    pub fn inset(mut self, points: f32) -> Self {
        self.inset = points;
        self
    }

    /// Runs with a row's place for a click on it, and for VoiceOver's press.
    pub fn on_pick(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(handler));
        self
    }

    /// The selected row, as [`move_selection`] and [`select_by_number`]
    /// leave it, or none. An index past the end of the list, such as one
    /// kept from longer results, selects no row, so the list neither marks
    /// one nor scrolls past its end.
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index.filter(|index| *index < self.count);
        self
    }

    /// Notes in `drawn` when the list first builds rows for a frame.
    pub fn report_drawn(mut self, drawn: &ResultsDrawn) -> Self {
        self.drawn = Some(drawn.clone());
        self
    }

    /// Notes in `in_view` with every frame whether the selected row is
    /// fully in view, and scrolls to it when `in_view` asks for that.
    pub fn report_in_view(mut self, in_view: &RowInView) -> Self {
        self.in_view = Some(in_view.clone());
        self
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The row at `index` as the list draws it: placed in the list, and
    /// selected if it is the selected row.
    #[cfg(test)]
    pub(super) fn row_at(&self, index: usize, window: &mut Window, cx: &mut App) -> Row {
        self.placed().row(index, window, cx)
    }

    /// The rows that say they are the active descendant, by their place.
    #[cfg(test)]
    pub(super) fn claiming_rows(&self, window: &mut Window, cx: &mut App) -> Vec<usize> {
        (0..self.count)
            .filter(|index| self.row_at(*index, window, cx).claims_active_descendant())
            .collect()
    }

    /// Every row of the list as the list draws it, then the list box as
    /// `render` returns it, each read as the tests read it.
    #[cfg(test)]
    pub(crate) fn parts(
        self,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<super::probe::ComponentPart> {
        use super::probe::part;
        let mut parts: Vec<_> = (0..self.count)
            .map(|index| {
                let row = self.row_at(index, window, cx);
                part("row", RenderOnce::render(row, window, cx))
            })
            .collect();
        parts.push(part("list", RenderOnce::render(self, window, cx)));
        parts
    }

    /// The rows in GPUI's `uniform_list`, which has no role and so writes
    /// no node: the rows' nodes are options of the list box around it.
    fn rows(&self, scroll: &UniformListScrollHandle) -> UniformList {
        let placed = self.placed();
        let drawn = self.drawn.clone();
        uniform_list(
            (self.id.clone(), "rows"),
            self.count,
            move |range: Range<usize>, window, cx| {
                if let Some(drawn) = drawn.as_ref().filter(|_| !range.is_empty()) {
                    drawn.note(cx.background_executor().now());
                }
                range
                    .map(|index| placed.row(index, window, cx))
                    .collect::<Vec<_>>()
            },
        )
        .track_scroll(scroll)
        .size_full()
        .p(u(self.inset))
    }

    /// What the list says about each of its rows.
    fn placed(&self) -> Placed {
        Placed {
            render_row: self.render_row.clone(),
            count: self.count,
            selected: self.selected,
            focused: self.focused,
            on_pick: self.on_pick.clone(),
        }
    }
}

/// The caller's rows with what the list decides about them.
struct Placed {
    render_row: RenderRow,
    count: usize,
    selected: Option<usize>,
    focused: bool,
    on_pick: Option<PickHandler>,
}

impl Placed {
    /// The caller's row at `index`, placed by the list, selected if it is
    /// the selected row, and picked with a click.
    fn row(&self, index: usize, window: &mut Window, cx: &mut App) -> Row {
        let row = (self.render_row)(index, window, cx)
            .in_list(index, self.count, self.selected == Some(index))
            .focused(self.focused);
        match self.on_pick.clone() {
            Some(pick) => row.on_click(move |_, window, cx| pick(index, window, cx)),
            None => row,
        }
    }
}

impl RenderOnce for ResultList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scroll = window
            .use_keyed_state((self.id.clone(), "scroll"), cx, |_, _| {
                UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();
        // The list scrolls only when the selection changes or `in_view` asks
        // for it, so a list scrolled by the pointer stays where it was put.
        let shown = window.use_keyed_state((self.id.clone(), "selected"), cx, |_, _| (None, 0));
        let reveal = self.in_view.as_ref().is_some_and(RowInView::take_reveal);
        let (selected, before) = *shown.read(cx);
        let wanted = self
            .selected
            .filter(|_| reveal || selected != self.selected);
        let finds_it = wanted.and_then(|index| self.brings_into_view(index, before, &scroll));
        let now = (self.selected, self.count);
        shown.update(cx, |shown, _| *shown = now);
        let rows = self.rows(&scroll);
        let clear = self.clear();
        let watch = self
            .in_view
            .as_ref()
            .map(|in_view| in_view.watch(self.selected, self.count, self.inset, clear, &scroll));
        let fades = self.fades_into.map(|surface| {
            let handle = scroll.0.borrow().base_handle.clone();
            let above = handle.clone();
            [
                fold_above(surface, GONE_ROWS, move || gone_above(&above)).into_any_element(),
                fold(surface, move || more_below(&handle)).into_any_element(),
            ]
        });
        div()
            .id(self.id)
            .role(Role::ListBox)
            .aria_label(self.name)
            .relative()
            .size_full()
            .children(finds_it)
            .child(rows)
            .children(fades.into_iter().flatten())
            .children(watch)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::Duration;

    use gpui::{
        Modifiers, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, point,
        px,
    };
    use gpui_component::IconName;

    use super::super::{RowParts, Tile, VaultBadge, probe};
    use super::*;
    use crate::ui::ds::typography::u;

    fn text(value: &'static str) -> SharedString {
        SharedString::new_static(value)
    }

    /// The row a caller would build for `index`, in a list of `count`.
    fn row(index: usize, count: usize) -> Row {
        Row::new(
            ("result", index),
            index,
            count,
            RowParts::new(text("Web login"), text("Salesforce")).vault(text("Personal")),
            Tile::new(IconName::Globe),
            VaultBadge::Personal,
        )
    }

    fn list(count: usize) -> ResultList {
        ResultList::new("results", text("Results"), count, move |index, _, _| {
            row(index, count)
        })
    }

    /// The result list is one node, a list box with the name it was given,
    /// and the `uniform_list` inside it has no role, so GPUI writes no node
    /// for it and the rows are options of the list box.
    #[gpui::test]
    fn the_list_is_a_list_box_with_its_name(cx: &mut TestAppContext) {
        let (role, node, id, rows_role) = probe::in_frame(cx, |window, cx| {
            let list = list(3).selected(Some(1));
            let scroll = UniformListScrollHandle::new();
            let (rows_role, _) = probe::node(list.rows(&scroll));
            let element = RenderOnce::render(list, window, cx).into_element();
            let (role, node) = probe::node_of(&element);
            (role, node, probe::element_id(element), rows_role)
        });
        assert_eq!(role, Some(Role::ListBox));
        assert_eq!(
            id,
            Some(ElementId::from("results")),
            "an id, so it has a node"
        );
        assert_eq!(node.label(), Some("Results"));
        assert_eq!(node.description(), None);
        assert_eq!(node.value(), None);
        assert_eq!(
            rows_role, None,
            "the uniform list writes no node of its own"
        );
    }

    /// The list places every row it draws, whatever the row was built
    /// with: its place counted from 1, the size of the list, and whether it
    /// is the selected row.
    #[gpui::test]
    fn the_list_places_and_selects_its_rows(cx: &mut TestAppContext) {
        let nodes = probe::in_frame(cx, |window, cx| {
            // Every row built as the first of one, selected.
            let list = ResultList::new("results", text("Results"), 3, |_, _, _| {
                row(0, 1).selected(true)
            })
            .selected(Some(2));
            (0..3)
                .map(|index| {
                    let row = list.row_at(index, window, cx);
                    probe::node(RenderOnce::render(row, window, cx)).1
                })
                .collect::<Vec<_>>()
        });
        let read: Vec<_> = nodes
            .iter()
            .map(|node| {
                (
                    node.position_in_set(),
                    node.size_of_set(),
                    node.is_selected(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (Some(1), Some(3), Some(false)),
                (Some(2), Some(3), Some(false)),
                (Some(3), Some(3), Some(true)),
            ]
        );
    }

    /// A selection past the end of the list, such as one kept from longer
    /// results, selects no row, and the list does not scroll for it: a
    /// list of forty with the forty-sixth selected stays at its top.
    #[gpui::test]
    fn a_selection_past_the_end_selects_no_row(cx: &mut TestAppContext) {
        const ROWS: usize = 40;
        let selected = probe::in_frame(cx, |window, cx| {
            let list = list(ROWS).selected(Some(45));
            (0..ROWS)
                .map(|index| {
                    let row = list.row_at(index, window, cx);
                    probe::node(RenderOnce::render(row, window, cx))
                        .1
                        .is_selected()
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(selected, [Some(false); ROWS]);

        let built = Rc::new(RefCell::new(Vec::new()));
        let seen = built.clone();
        let cx = probe::window(cx, move |_, _| {
            let seen = seen.clone();
            let list = ResultList::new("results", text("Results"), ROWS, move |index, _, _| {
                seen.borrow_mut().push(index);
                row(index, ROWS)
            })
            .selected(Some(45));
            div().h(u(200.)).child(list).into_any_element()
        });
        built.borrow_mut().clear();
        redraw(cx);
        let rows = built.borrow().clone();
        assert!(rows.contains(&0), "the list stays at its top: {rows:?}");
        assert!(
            !rows.contains(&(ROWS - 1)),
            "no scroll to the end: {rows:?}"
        );
    }

    #[gpui::test]
    #[should_panic(expected = "a result list needs a name")]
    fn a_result_list_needs_a_name_in_every_build(_: &mut TestAppContext) {
        let _ = ResultList::new("results", SharedString::default(), 0, |index, _, _| {
            row(index, 1)
        });
    }

    /// Moving the selection stops at both ends and never wraps around.
    #[test]
    fn move_selection_never_wraps() {
        let at = |index: Option<usize>, len: usize| ListSelection::new(index, len);
        for (from, delta, to) in [
            (at(Some(0), 5), -1, Some(0)),
            (at(Some(0), 5), 1, Some(1)),
            (at(Some(2), 5), -1, Some(1)),
            (at(Some(4), 5), 1, Some(4)),
            (at(Some(3), 5), 1, Some(4)),
            (at(Some(1), 5), -5, Some(0)),
            (at(Some(1), 5), 9, Some(4)),
            (at(Some(1), 5), isize::MIN, Some(0)),
            (at(Some(1), 5), isize::MAX, Some(4)),
            (at(Some(2), 5), 0, Some(2)),
            (at(Some(0), 1), 1, Some(0)),
            (at(Some(0), 1), -1, Some(0)),
            // Nothing selected: down counts from above the first row.
            (at(None, 5), 1, Some(0)),
            (at(None, 5), 3, Some(2)),
            (at(None, 5), 9, Some(4)),
            (at(None, 5), -1, None),
            (at(None, 5), 0, None),
            // An empty list keeps no selection.
            (at(None, 0), 1, None),
            (at(None, 0), -1, None),
            (at(Some(0), 0), 1, None),
        ] {
            let moved = move_selection(from, delta);
            assert_eq!(moved.index(), to, "{from:?} moved by {delta}");
            assert_eq!(moved.len(), from.len(), "{from:?} moved by {delta}");
        }
    }

    /// A selection made for a longer list ends at the last row, and an
    /// empty list has none.
    #[test]
    fn a_selection_stays_inside_its_list() {
        assert_eq!(ListSelection::new(Some(7), 3).index(), Some(2));
        assert_eq!(ListSelection::new(Some(0), 0).index(), None);
        assert_eq!(ListSelection::first(4).index(), Some(0));
        assert_eq!(ListSelection::first(0).index(), None);
        assert!(ListSelection::first(0).is_empty());
    }

    /// ⌘1 to ⌘9 select the first nine rows. A number past the end of the
    /// list, or outside 1 to 9, leaves the selection as it was.
    #[test]
    fn select_by_number_ignores_numbers_past_the_end() {
        let at = |index: Option<usize>, len: usize| ListSelection::new(index, len);
        for (from, number, to) in [
            (at(Some(0), 5), 1, Some(0)),
            (at(Some(0), 5), 3, Some(2)),
            (at(Some(4), 5), 5, Some(4)),
            (at(Some(1), 5), 6, Some(1)),
            (at(Some(1), 5), 9, Some(1)),
            (at(None, 5), 2, Some(1)),
            (at(None, 5), 7, None),
            (at(Some(0), 12), 9, Some(8)),
            (at(Some(0), 12), 10, Some(0)),
            (at(Some(3), 12), 0, Some(3)),
            (at(Some(3), 12), u8::MAX, Some(3)),
            (at(None, 0), 1, None),
        ] {
            let selected = select_by_number(from, number);
            assert_eq!(selected.index(), to, "{from:?}, ⌘{number}");
            assert_eq!(selected.len(), from.len(), "{from:?}, ⌘{number}");
        }
    }

    fn redraw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// The list notes the time of the first frame that drew its rows, on
    /// GPUI's clock, and keeps it through the frames after; cleared, it
    /// notes the next one. A list without rows notes nothing.
    #[gpui::test]
    fn the_list_reports_when_it_drew(cx: &mut TestAppContext) {
        let drawn = ResultsDrawn::new();
        let count = Rc::new(Cell::new(0));
        let (shown, rows) = (drawn.clone(), count.clone());
        let cx = probe::window(cx, move |_, _| {
            list(rows.get()).report_drawn(&shown).into_any_element()
        });
        let now = |cx: &mut VisualTestContext| cx.update(|_, cx| cx.background_executor().now());

        redraw(cx);
        assert_eq!(drawn.at(), None, "no rows, nothing drawn");

        count.set(3);
        cx.executor().advance_clock(Duration::from_secs(1));
        let first = now(cx);
        redraw(cx);
        assert_eq!(drawn.at(), Some(first), "the first frame with rows");

        cx.executor().advance_clock(Duration::from_secs(1));
        redraw(cx);
        assert_eq!(drawn.at(), Some(first), "a later frame changes nothing");

        drawn.clear();
        assert_eq!(drawn.at(), None);
        cx.executor().advance_clock(Duration::from_secs(1));
        let again = now(cx);
        redraw(cx);
        assert_eq!(drawn.at(), Some(again), "cleared, the next frame counts");
    }

    /// A row the keys come to keeps clear of both fades. On the way down the
    /// list begins with a whole row, a row in view moves nothing, and neither
    /// end is passed.
    #[test]
    fn a_row_comes_into_view_clear_of_both_fades() {
        let reach = Reach {
            row: 48.,
            inset: 8.,
            count: 20,
            view: 370.,
            clear: [GONE_ROWS, FOLD],
        };
        let begins = |index: usize| 8. + 48. * index as f32;
        let end = begins(20) + 8. - 370.;
        for (index, now, to, why) in [
            (0, 0., 0., "at the top"),
            (5, 0., 0., "in view"),
            (6, 0., begins(0), "under the fade below by two points"),
            (9, 0., begins(3), "a whole row at the top"),
            (4, begins(3), begins(3), "in view"),
            (3, begins(3), begins(3) - GONE_ROWS, "under the fade above"),
            (0, 200., 0., "never past the top"),
            (19, 0., end, "never past the end"),
            (18, end, end, "nothing fades at the end"),
        ] {
            assert_eq!(reach.to(index, now), to, "{index} from {now}: {why}");
        }
        // Too low for a row and both fades: the whole row.
        let low = Reach { view: 56., ..reach };
        let to = low.to(9, 0.);
        assert!(to <= begins(9) && to + 56. >= begins(10), "{to}");
        // All rows fit: nothing to scroll.
        let short = Reach { count: 3, ..reach };
        assert_eq!(short.to(2, 0.), 0.);
    }

    /// The rows fade below while more follow and above once some have gone up,
    /// and only in a list that was told what it lies on.
    #[gpui::test]
    fn the_rows_fade_at_both_edges(cx: &mut TestAppContext) {
        const ROWS: usize = 20;
        let painted = |cx: &mut TestAppContext, fades: bool, rows: usize, at: usize| {
            let selected = Rc::new(Cell::new(Some(0)));
            let chosen = selected.clone();
            let cx = probe::window(cx, move |_, _| {
                let list = list(rows).selected(chosen.get());
                let list = if fades {
                    list.fades_into(gpui::red())
                } else {
                    list
                };
                div().h(u(220.)).child(list).into_any_element()
            });
            redraw(cx);
            selected.set(Some(at));
            redraw(cx);
            // Nothing else in the list is a gradient.
            cx.update(|window, _| {
                let quads = window.painted_quads();
                let surfaces = quads.iter().map(|quad| format!("{:?}", quad.background));
                surfaces.filter(|one| one.contains("Gradient")).count()
            })
        };
        assert_eq!(painted(cx, true, ROWS, 0), 1, "at the top: below");
        assert_eq!(painted(cx, true, ROWS, 10), 2, "in the middle: both");
        assert_eq!(painted(cx, true, ROWS, ROWS - 1), 1, "at the end: above");
        assert_eq!(painted(cx, true, 2, 1), 0, "all rows in view");
        assert_eq!(painted(cx, false, ROWS, 10), 0, "no surface, no fade");
    }

    /// When the selection changes, the list scrolls the selected row into
    /// view; while it stays, the list stays where the pointer scrolled it.
    #[gpui::test]
    fn the_selected_row_scrolls_into_view(cx: &mut TestAppContext) {
        const ROWS: usize = 40;
        let built = Rc::new(RefCell::new(Vec::new()));
        let selected = Rc::new(Cell::new(Some(0)));
        let (seen, chosen) = (built.clone(), selected.clone());
        let cx = probe::window(cx, move |_, _| {
            let seen = seen.clone();
            let list = ResultList::new("results", text("Results"), ROWS, move |index, _, _| {
                seen.borrow_mut().push(index);
                row(index, ROWS)
            })
            .selected(chosen.get());
            div().h(u(200.)).child(list).into_any_element()
        });
        let drawn = |cx: &mut VisualTestContext| {
            built.borrow_mut().clear();
            redraw(cx);
            built.borrow().clone()
        };

        assert!(!drawn(cx).contains(&30), "row 30 is out of view at first");
        selected.set(Some(30));
        assert!(drawn(cx).contains(&30), "the selected row is drawn");

        cx.simulate_event(ScrollEvent {
            position: point(px(10.), px(10.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(5000.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            ..ScrollEvent::default()
        });
        let rows = drawn(cx);
        assert!(rows.contains(&0), "scrolled back to the top: {rows:?}");
        assert!(!rows.contains(&30), "and it stays there: {rows:?}");
    }
}
