//! Air that gives way.
//!
//! A page that is higher than its room takes the free room around it before it
//! scrolls: first the green part above the sheet gets lower, then the air over
//! the title, then the air between the parts, and last the tiles of the five
//! words. Text and buttons stay as large as they are, and the foot stays where
//! it is.
//!
//! All of that is one pass of the layout. So a page is right in the first frame
//! it is drawn, and nothing moves a moment later.
//!
//! A page with steps can do without the picture on the ground, see
//! [`Stage::has_room_over`](super::Stage::has_room_over): there the picture goes
//! before a step is out of view.

use gpui::{Div, Styled as _, div, prelude::FluentBuilder as _};

use crate::ui::ds::typography::u;

/// How much sooner air gives way than what has something in it.
pub(super) const SOONER: f32 = 1_000.;

/// Air in a column, `usual` points high and never less than `least`.
pub(super) fn air(usual: f32, least: f32) -> Div {
    div().h(u(usual)).min_h(u(least)).flex_shrink(SOONER)
}

/// The same for a page that `is_tight`: nothing but what is left at least.
pub(super) fn air_in(is_tight: bool, usual: f32, least: f32) -> Div {
    air(usual, least).when(is_tight, |air| air.h(u(least)))
}

/// What is left at least of the air above a part. A small one gives the larger
/// share: it is around a hairline or between two steps, and those are told
/// apart without it.
pub(super) fn least(usual: f32) -> f32 {
    (usual * 0.7 - 3.3).max(4.).min(usual)
}
