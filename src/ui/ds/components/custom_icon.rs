//! An entry's own icon, in the middle of a square.
//!
//! The icon comes from the vault, so somebody else may have picked it.
//! `crate::custom_icon` decided that it can be drawn at all; this element
//! holds the other half of the rule: it is drawn in its own proportions and
//! never larger than it is, and one too small to show anything leaves the
//! square to what the caller draws without an icon.
//!
//! It writes no node. An icon says nothing the title and the host do not,
//! and it can claim to be a site it is not, so no name mentions it.

use gpui::{
    AbsoluteLength, AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Styled as _, Window, div, img,
};

use crate::domain::FaviconImage;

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
                img(self.icon.image().clone())
                    .debug_selector(|| "fp-custom-icon".into())
                    .flex_none()
                    .w(size.width)
                    .h(size.height),
            ),
            None => place.child(self.otherwise),
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Pixels, TestAppContext, px, size};

    use super::super::probe;
    use super::*;
    use crate::custom_icon::{decode, tests::png};

    const ROOM: Pixels = px(16.);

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
