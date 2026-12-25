//! The fade at the lower edge of a part that scrolls, while more follows.
//!
//! The list, the middle of the sidebar and the entry scroll on their own.
//! Whether more follows is known once the part is laid out, so the fade asks
//! when it is painted and costs no second frame. It takes no click.

use gpui::{
    Bounds, Hsla, IntoElement, ParentElement as _, Pixels, ScrollHandle, Styled as _, canvas, div,
    fill, point, px,
};

use super::name::fade_down;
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

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, InteractiveElement as _, StatefulInteractiveElement as _, TestAppContext,
    };

    use super::super::super::probe;
    use super::*;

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
}
