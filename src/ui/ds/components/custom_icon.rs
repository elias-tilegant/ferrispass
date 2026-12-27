//! An entry's own icon, in the middle of a square.
//!
//! The icon comes from the vault, so somebody else may have picked it.
//! `crate::custom_icon` decided that it can be drawn at all; this element
//! holds the other half of the rule: it is drawn in its own proportions and
//! never larger than it is, and one too small to show anything leaves the
//! square to what the caller draws without an icon.
//!
//! [`rounded`] draws it, here and on the tiles of the main window. An icon is
//! often a square to its very edge, so it has round corners in both places.
//!
//! It writes no node. An icon says nothing the title and the host do not,
//! and it can claim to be a site it is not, so no name mentions it.

use gpui::{
    AbsoluteLength, AnyElement, App, Img, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, Size, Styled as _, Window, div, img, px,
};

use crate::domain::FaviconImage;
use crate::ui::ds::tokens::dimension;

/// How round the corners of an icon are that stands on a tile, or in a row
/// without one, in pixels. An icon that takes the place of a tile has those of
/// the tile.
pub(super) const CORNERS: f32 = dimension::RADIUS_XS;

/// `icon`, `extent` large, with round corners.
pub(super) fn rounded(icon: &FaviconImage, extent: Size<Pixels>, corners: f32) -> Img {
    #[cfg(test)]
    tests::DRAWN.with_borrow_mut(|drawn| drawn.push(corners));
    img(icon.image().clone())
        .flex_none()
        .w(extent.width)
        .h(extent.height)
        .rounded(px(corners))
}

/// `icon` in a square of `room`, or `otherwise`.
#[derive(IntoElement)]
pub struct CustomIcon {
    icon: FaviconImage,
    room: AbsoluteLength,
    otherwise: AnyElement,
}

impl CustomIcon {
    /// `room` is in rems where it grows with the text size, in pixels where
    /// it does not.
    pub fn new(
        icon: FaviconImage,
        room: impl Into<AbsoluteLength>,
        otherwise: impl IntoElement,
    ) -> Self {
        Self {
            icon,
            room: room.into(),
            otherwise: otherwise.into_any_element(),
        }
    }
}

impl RenderOnce for CustomIcon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let room = self.room.to_pixels(window.rem_size());
        let place = div().flex().flex_none().items_center().justify_center();
        match self.icon.fitted(room, window.scale_factor()) {
            Some(size) => place.size(room).child(
                rounded(&self.icon, size, CORNERS).debug_selector(|| "fp-custom-icon".into()),
            ),
            None => place.child(self.otherwise),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{TestAppContext, size};

    use super::super::main_window::EntryTile;
    use super::super::{Tile, probe};
    use super::*;
    use crate::custom_icon::{decode, tests::png};

    const ROOM: Pixels = px(16.);

    thread_local! {
        /// The corners of the icons that were drawn on this thread. A test
        /// cannot read them from the picture.
        pub(super) static DRAWN: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    }

    fn drawn(
        cx: &mut TestAppContext,
        width: u32,
        height: u32,
    ) -> (Option<gpui::Size<Pixels>>, bool) {
        let icon = decode(&png(width, height)).expect("an icon");
        let cx = probe::window(cx, move |_, _| {
            let otherwise = div().debug_selector(|| "otherwise".into()).size(ROOM);
            CustomIcon::new(icon.clone(), ROOM, otherwise).into_any_element()
        });
        let icon = cx.debug_bounds("fp-custom-icon").map(|bounds| bounds.size);
        (icon, cx.debug_bounds("otherwise").is_some())
    }

    /// An icon has round corners wherever it is drawn: the same on a tile of
    /// quick access and of the main window, and those of the tile where it takes
    /// the place of one.
    #[gpui::test]
    fn an_icon_has_round_corners_in_every_window(cx: &mut TestAppContext) {
        let icon = decode(&png(64, 64)).expect("an icon");
        let small = FaviconImage::decoded(icon.image().clone(), 40, 40);
        type Draw = fn(FaviconImage) -> AnyElement;
        let places: [(&str, FaviconImage, Draw, f32); 4] = [
            (
                "a tile of quick access",
                icon.clone(),
                |icon| Tile::website(Some(icon)).into_any_element(),
                CORNERS,
            ),
            (
                "a row without a tile",
                icon.clone(),
                |icon| Tile::website(Some(icon)).bare(true).into_any_element(),
                CORNERS,
            ),
            (
                "on a tile of the main window",
                small,
                |icon| EntryTile::website(Some(icon), None).into_any_element(),
                CORNERS,
            ),
            (
                "in the place of a tile",
                icon,
                |icon| EntryTile::website(Some(icon), None).into_any_element(),
                dimension::RADIUS_MD,
            ),
        ];
        for (place, icon, draw, corners) in places {
            DRAWN.take();
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                draw(icon.clone())
            });
            cx.run_until_parked();
            let drawn = DRAWN.take();
            assert!(!drawn.is_empty(), "{place}");
            assert!(
                drawn.iter().all(|own| *own == corners),
                "{place}: {drawn:?}"
            );
        }
    }

    /// The test window has two pixels to a point, as a Retina display does.
    #[gpui::test]
    fn an_icon_is_drawn_no_larger_than_it_is(cx: &mut TestAppContext) {
        assert_eq!(drawn(cx, 64, 64), (Some(size(px(16.), px(16.))), false));
        assert_eq!(drawn(cx, 64, 48), (Some(size(px(16.), px(12.))), false));
        assert_eq!(drawn(cx, 28, 28), (Some(size(px(14.), px(14.))), false));
        assert_eq!(drawn(cx, 16, 16), (None, true), "too small to show");
        assert_eq!(drawn(cx, 512, 8), (None, true), "too flat to show");
    }
}
