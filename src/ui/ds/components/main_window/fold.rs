//! The fades at the edges of a part that scrolls: at the lower one while more
//! follows, at the upper one over what has gone up behind it.
//!
//! The list, the middle of the sidebar and the entry scroll on their own.
//! Whether more follows is known once the part is laid out, so a fade asks
//! when it is painted and costs no second frame. It takes no click.

use gpui::{
    Bounds, Hsla, IntoElement, ParentElement as _, Pixels, ScrollHandle, Styled as _, canvas, div,
    fill, point, px,
};

use super::name::{fade_down, fade_up};
use crate::ui::ds::typography::u;

/// The height of the fade, in points. The window keeps as much free when it
/// scrolls to a row.
pub const FOLD: f32 = 28.;

/// A fade into `surface` over the lower edge of the box it stands in, drawn
/// while `more` says that something follows below. It has to come after the
/// part that scrolls.
pub fn fold(surface: Hsla, more: impl Fn() -> bool + 'static) -> impl IntoElement {
    fold_under(surface, move || more().then_some(Pixels::MIN))
}

/// The same with a part that has to be read down to its end. `more` says where
/// that is while something follows below, and the fade begins under it.
pub(super) fn fold_under(
    surface: Hsla,
    more: impl Fn() -> Option<Pixels> + 'static,
) -> impl IntoElement {
    div().absolute().left_0().right_0().bottom_0().child(
        canvas(
            move |_, _, _| more(),
            move |bounds, end, window, _| {
                let Some(end) = end.filter(|end| *end < bounds.bottom()) else {
                    return;
                };
                let top = bounds.top().max(end);
                let left = Bounds::from_corners(point(bounds.left(), top), bounds.bottom_right());
                window.paint_quad(fill(left, fade_down(surface)));
            },
        )
        .w_full()
        .h(u(FOLD)),
    )
}

/// Whether what `scroll` scrolls goes on below.
pub fn more_below(scroll: &ScrollHandle) -> bool {
    scroll.max_offset().y + scroll.offset().y > px(1.)
}

/// How high the fade at the upper edge of a page gets, in points, and the one
/// over the rows of a list, which a row the keys come to keeps clear of.
pub const GONE: f32 = 20.;
pub const GONE_ROWS: f32 = 12.;

/// A fade into `surface` over the upper edge of the box it stands in. `gone`
/// is how much has scrolled away there, and the fade is as high as that, up to
/// `most` points. So it comes with the first step and covers nothing that has
/// not moved. It has to come after the part that scrolls.
pub fn fold_above(
    surface: Hsla,
    most: f32,
    gone: impl Fn() -> gpui::Pixels + 'static,
) -> impl IntoElement {
    div().absolute().left_0().right_0().top_0().child(
        canvas(
            move |_, _, _| gone(),
            move |mut bounds, gone, window, _| {
                bounds.size.height = bounds.size.height.min(gone);
                // At the top the way may be a trace of a pixel, or less than
                // none while the page is pulled down.
                if bounds.size.height > px(0.5) {
                    window.paint_quad(fill(bounds, fade_up(surface)));
                }
            },
        )
        .w_full()
        .h(u(most)),
    )
}

/// How much of what `scroll` scrolls has gone up.
pub fn gone_above(scroll: &ScrollHandle) -> gpui::Pixels {
    -scroll.offset().y
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        AppContext as _, EmptyView, InteractiveElement as _, StatefulInteractiveElement as _,
        TestAppContext, UniformListScrollHandle, point, size, uniform_list,
    };
    use gpui_component::{VirtualListScrollHandle, v_virtual_list};

    use super::super::super::probe;
    use super::*;
    use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

    /// The fade is there while more follows, from the first frame on, and
    /// gone at the end.
    #[gpui::test]
    fn the_fade_shows_only_while_more_follows(cx: &mut TestAppContext) {
        for (height, scrolled, fades) in [(60., 0., false), (300., 0., true), (300., 200., false)] {
            let scroll = ScrollHandle::new();
            let shown = scroll.clone();
            let plain = probe::window(cx, |_, _| div().size(px(100.)).into_any_element());
            let before = plain.update(|window, _| window.painted_quads().len());
            let cx = probe::window(cx, move |_, _| {
                let asked = shown.clone();
                div()
                    .relative()
                    .size(px(100.))
                    .child(
                        div()
                            .id("part")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&shown)
                            .child(div().h(px(height)).w_full()),
                    )
                    .child(fold(gpui::red(), move || more_below(&asked)))
                    .into_any_element()
            });
            scroll.set_offset(point(px(0.), px(-scrolled)));
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            let painted = cx.update(|window, _| window.painted_quads().len());
            assert_eq!(painted - before, usize::from(fades), "{height} {scrolled}");
            let _ = cx.new(|_| ());
        }
    }

    /// The fade above is as high as the way that is gone and no higher than it
    /// may get. At the top, and pulled down below it, there is none.
    #[gpui::test]
    fn the_fade_above_grows_with_the_way(cx: &mut TestAppContext) {
        for (gone, high) in [
            (-30., None),
            (0., None),
            (0.4, None),
            (3., Some(3.)),
            (20., Some(20.)),
            (200., Some(20.)),
        ] {
            let plain = probe::window(cx, |_, _| div().size(px(100.)).into_any_element());
            let before = plain.update(|window, _| window.painted_quads().len());
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(TEXT_SIZE_STANDARD));
                let fade = fold_above(gpui::red(), GONE, move || px(gone));
                div()
                    .relative()
                    .size(px(100.))
                    .child(fade)
                    .into_any_element()
            });
            let painted = cx.update(|window, _| {
                let scale = window.scale_factor();
                let quads = window.painted_quads();
                quads[before..]
                    .iter()
                    .map(|quad| (quad.bounds.origin.y.0, quad.bounds.size.height.0 / scale))
                    .collect::<Vec<_>>()
            });
            let expected: Vec<_> = high.map(|high| (0., high)).into_iter().collect();
            assert_eq!(painted, expected, "{gone} are gone");
        }
    }

    /// Somebody is far down when rows go: a search, or a sync. The fade above
    /// has the height of what is gone in the very next frame, in each of the
    /// three ways something scrolls here.
    #[gpui::test]
    fn the_fade_above_goes_with_the_rows(cx: &mut TestAppContext) {
        const ROW: f32 = 30.;
        #[derive(Clone, Copy, Debug)]
        enum Scrolls {
            APart,
            RowsOfOneHeight,
            RowsOfAnyHeight,
        }
        let ways = [
            Scrolls::APart,
            Scrolls::RowsOfOneHeight,
            Scrolls::RowsOfAnyHeight,
        ];
        for way in ways {
            for (left, high) in [(3, None), (4, Some(20.))] {
                let rows = Rc::new(Cell::new(40));
                let shown = rows.clone();
                let one_height = UniformListScrollHandle::new();
                let any_height = VirtualListScrollHandle::new();
                let part = ScrollHandle::new();
                let scroll = match way {
                    Scrolls::APart => part.clone(),
                    Scrolls::RowsOfOneHeight => one_height.0.borrow().base_handle.clone(),
                    Scrolls::RowsOfAnyHeight => ScrollHandle::clone(&any_height),
                };
                let above = scroll.clone();
                let plain = probe::window(cx, |_, _| div().size(px(100.)).into_any_element());
                let before = plain.update(|window, _| window.painted_quads().len());
                let cx = probe::window(cx, move |window, cx| {
                    window.set_rem_size(px(TEXT_SIZE_STANDARD));
                    let count = shown.get();
                    let row = || div().flex_none().h(px(ROW)).w_full();
                    let list = match way {
                        Scrolls::APart => div()
                            .id("part")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&part)
                            .children((0..count).map(|_| row()))
                            .into_any_element(),
                        Scrolls::RowsOfOneHeight => {
                            uniform_list("rows", count, move |range, _, _| {
                                range.map(|_| row()).collect::<Vec<_>>()
                            })
                            .track_scroll(&one_height)
                            .size_full()
                            .into_any_element()
                        }
                        Scrolls::RowsOfAnyHeight => {
                            let view = window.use_keyed_state("view", cx, |_, _| EmptyView);
                            let sizes = Rc::new(vec![size(px(100.), px(ROW)); count]);
                            v_virtual_list(view, "rows", sizes, move |_, range, _, _| {
                                range.map(|_| row()).collect::<Vec<_>>()
                            })
                            .track_scroll(&any_height)
                            .size_full()
                            .into_any_element()
                        }
                    };
                    let above = above.clone();
                    div()
                        .relative()
                        .size(px(100.))
                        .child(list)
                        .child(fold_above(gpui::red(), FOLD, move || gone_above(&above)))
                        .into_any_element()
                });
                let fades = |cx: &mut gpui::VisualTestContext| {
                    cx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                        let scale = window.scale_factor();
                        let quads = window.painted_quads().into_iter();
                        let fades = quads
                            .skip(before)
                            .map(|quad| quad.bounds.size.height.0 / scale);
                        fades.collect::<Vec<_>>()
                    })
                };
                scroll.set_offset(point(px(0.), px(-600.)));
                assert_eq!(fades(cx), [FOLD], "{way:?}: far down");
                rows.set(left);
                let expected: Vec<f32> = high.into_iter().collect();
                assert_eq!(fades(cx), expected, "{way:?}: {left} rows are left");
            }
        }
    }
}
