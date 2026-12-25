//! The fades at the edges of a part that scrolls: at the lower one while more
//! follows, at the upper one over what has gone up behind it.
//!
//! The list, the middle of the sidebar and the entry scroll on their own.
//! Whether more follows is known once the part is laid out, so a fade asks
//! when it is painted and costs no second frame. It takes no click.

use gpui::{
    Hsla, IntoElement, ParentElement as _, ScrollHandle, Styled as _, canvas, div, fill, px,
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
    div().absolute().left_0().right_0().bottom_0().child(
        canvas(
            move |_, _, _| more(),
            move |bounds, more, window, _| {
                if more {
                    window.paint_quad(fill(bounds, fade_down(surface)));
                }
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
    use gpui::{
        AppContext as _, InteractiveElement as _, StatefulInteractiveElement as _, TestAppContext,
        point,
    };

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
}
