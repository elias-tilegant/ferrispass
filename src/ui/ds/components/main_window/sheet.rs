//! The ground of the main window and the sheet that lies on it.
//!
//! The window is one sheet of paper on a colored ground. The sidebar lies on
//! the ground itself; the list and the entry are the two tones of the sheet,
//! without a line between them. The ground shows as an even margin of 8
//! around the sheet, on the left only while the sidebar is hidden.
//!
//! GPUI clips to plain rectangles, so a row, a fade or a scrolled line at the
//! edge of the sheet would stick out at its round corners. The two tones are
//! therefore square, and the ground lies over them as a frame: an edge as wide
//! as the margin, round inside with the radius of the sheet. Whatever is
//! drawn on the sheet ends under that frame, so no part has to know a corner.
//! The frame takes no click and writes no node.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;

/// The margin of ground around the sheet, in pixels.
pub const GROUND_MARGIN: f32 = dimension::SPACE_8;

/// The radius of the sheet in a window with corners of `window_radius`: the
/// two curves run in parallel, and the sheet keeps at least 8 and at most 12.
pub fn sheet_radius(window_radius: Pixels) -> Pixels {
    (window_radius - px(GROUND_MARGIN)).clamp(px(dimension::RADIUS_MD), px(dimension::RADIUS_LG))
}

/// The ground with the sidebar on it and the sheet beside it. It fills the
/// window.
#[derive(IntoElement)]
pub struct WindowGround {
    sidebar: Option<(Pixels, AnyElement)>,
    list: Option<(Pixels, AnyElement)>,
    entry: AnyElement,
    below: Option<AnyElement>,
    over: Option<AnyElement>,
    radius: Pixels,
}

impl WindowGround {
    /// A sheet with one tone, the one of the entry, such as in a new vault.
    pub fn new(entry: impl IntoElement) -> Self {
        Self {
            sidebar: None,
            list: None,
            entry: entry.into_any_element(),
            below: None,
            over: None,
            radius: px(dimension::RADIUS_LG),
        }
    }

    /// The sidebar, `width` pixels wide, from
    /// [`sidebar_width`](super::sidebar_width). Without one the ground shows on
    /// the left too.
    pub fn sidebar(mut self, width: Pixels, sidebar: impl IntoElement) -> Self {
        self.sidebar = Some((width, sidebar.into_any_element()));
        self
    }

    /// The list, on the first tone of the sheet, `width` pixels wide, from
    /// [`list_width`](super::list_width).
    pub fn list(mut self, width: Pixels, list: impl IntoElement) -> Self {
        self.list = Some((width, list.into_any_element()));
        self
    }

    /// Something on the ground under the sheet, as wide as it, such as a
    /// [`Slip`](super::Slip). The sheet makes room for it.
    pub fn below(mut self, below: Option<impl IntoElement>) -> Self {
        self.below = below.map(IntoElement::into_any_element);
        self
    }

    /// Something that covers the whole sheet, up to its edges, such as the
    /// area for a file that is held over the window.
    pub fn over(mut self, over: Option<impl IntoElement>) -> Self {
        self.over = over.map(IntoElement::into_any_element);
        self
    }

    /// The radius of the sheet, from [`sheet_radius`].
    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for WindowGround {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let margin = px(GROUND_MARGIN);
        let frame = div()
            .debug_selector(|| "fp-sheet-frame".into())
            .absolute()
            .top(-margin)
            .left(-margin)
            .right(-margin)
            .bottom(-margin)
            .border(margin)
            .border_color(colors.ground_bg.hsla)
            .rounded(self.radius + margin);
        let sheet = div()
            .debug_selector(|| "fp-sheet".into())
            .relative()
            .flex_1()
            .min_h(px(0.))
            .flex()
            .my(margin)
            .children(self.list.map(|(width, list)| {
                div()
                    .debug_selector(|| "fp-sheet-list".into())
                    .flex_none()
                    .w(width)
                    .h_full()
                    .overflow_hidden()
                    .bg(colors.bg_window.hsla)
                    .child(list)
            }))
            .child(
                div()
                    .debug_selector(|| "fp-sheet-entry".into())
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .overflow_hidden()
                    .bg(colors.bg_entry.hsla)
                    .child(self.entry),
            )
            .child(frame)
            .children(self.over.map(|over| div().absolute().inset_0().child(over)));
        let beside = div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .flex_col()
            .mr(margin)
            .when(self.sidebar.is_none(), |this| this.ml(margin))
            .child(sheet)
            .children(
                self.below
                    .map(|below| div().flex_none().mb(margin).child(below)),
            );
        div()
            .debug_selector(|| "fp-window-ground".into())
            .size_full()
            .flex()
            .bg(colors.ground_bg.hsla)
            .text_color(colors.text_primary.hsla)
            .children(
                self.sidebar
                    .map(|(width, sidebar)| div().flex_none().w(width).h_full().child(sidebar)),
            )
            .child(beside)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{Modifiers, StatefulInteractiveElement as _, TestAppContext, point};

    use super::super::super::probe;
    use super::*;
    use crate::ui::ds::tokens::LIGHT;

    #[test]
    fn the_sheet_follows_the_corner_of_the_window() {
        for (window, sheet) in [(10., 8.), (16., 8.), (18., 10.), (20., 12.), (26., 12.)] {
            assert_eq!(sheet_radius(px(window)), px(sheet), "window {window}");
        }
    }

    fn ground(sidebar: bool) -> AnyElement {
        let ground = WindowGround::new(div().size_full()).list(px(320.), div().size_full());
        let ground = if sidebar {
            ground.sidebar(px(224.), div().size_full())
        } else {
            ground
        };
        div()
            .w(px(1180.))
            .h(px(760.))
            .child(ground)
            .into_any_element()
    }

    /// The margin is 8 on every side the ground shows on, the list begins
    /// where the sidebar ends, and the entry takes the rest.
    #[gpui::test]
    fn the_sheet_lies_with_an_even_margin(cx: &mut TestAppContext) {
        for (sidebar, left) in [(true, 224.), (false, 8.)] {
            let cx = probe::window(cx, move |_, _| ground(sidebar));
            let sheet = cx.debug_bounds("fp-sheet").expect("the sheet");
            assert_eq!(sheet.left(), px(left));
            assert_eq!(sheet.top(), px(8.));
            assert_eq!(sheet.right(), px(1172.));
            assert_eq!(sheet.bottom(), px(752.));
            let list = cx.debug_bounds("fp-sheet-list").expect("the list");
            let entry = cx.debug_bounds("fp-sheet-entry").expect("the entry");
            assert_eq!(list.left(), sheet.left());
            assert_eq!(list.size.width, px(320.));
            assert_eq!(entry.left(), list.right(), "no line between the two");
            assert_eq!(entry.right(), sheet.right());
        }
    }

    /// What lies under the sheet has the same margins, and the sheet ends over
    /// it. The sidebar goes on to the bottom of the window.
    #[gpui::test]
    fn the_sheet_makes_room_for_what_lies_under_it(cx: &mut TestAppContext) {
        for sidebar in [true, false] {
            let cx = probe::window(cx, move |_, _| {
                let below = div().debug_selector(|| "below".into()).h(px(60.));
                let ground = WindowGround::new(div().size_full()).below(Some(below));
                let ground = match sidebar {
                    true => {
                        let places = div().debug_selector(|| "places".into()).size_full();
                        ground.sidebar(px(224.), places)
                    }
                    false => ground,
                };
                let window = div().w(px(1180.)).h(px(760.)).child(ground);
                window.into_any_element()
            });
            let mut of = |name| cx.debug_bounds(name).expect(name);
            let (sheet, below) = (of("fp-sheet"), of("below"));
            assert_eq!((below.left(), below.right()), (sheet.left(), sheet.right()));
            assert_eq!(sheet.top(), px(8.));
            assert_eq!(below.top() - sheet.bottom(), px(8.));
            assert_eq!(below.bottom(), px(752.));
            if sidebar {
                assert_eq!(of("places").bottom(), px(760.));
            }
        }
    }

    /// The frame is the last thing painted, in the color of the ground, wide
    /// enough to hide the square corner behind the round one, and its inner
    /// radius is the one of the sheet.
    #[gpui::test]
    fn the_ground_frames_the_corners_over_everything_else(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| ground(true));
        let quads = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.border_color == LIGHT.ground_bg.hsla)
                .map(|quad| {
                    (
                        quad.border_widths.top.0 / scale,
                        quad.corner_radii.top_left.0 / scale,
                    )
                })
                .collect::<Vec<_>>()
        });
        assert!(!quads.is_empty(), "the frame is painted");
        for (width, radius) in quads {
            assert_eq!(radius - width, dimension::RADIUS_LG, "the inner radius");
            // The corner of a square stands r * (sqrt(2) - 1) outside the
            // circle in it.
            let sticks_out = dimension::RADIUS_LG * (2f32.sqrt() - 1.);
            assert!(width > sticks_out, "{width} covers {sticks_out}");
        }
    }

    /// The frame lies over the sheet and still lets every click through.
    #[gpui::test]
    fn the_frame_takes_no_click(cx: &mut TestAppContext) {
        let clicked = Rc::new(Cell::new(0));
        let count = clicked.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            let entry = div()
                .id("entry")
                .size_full()
                .on_click(move |_, _, _| count.set(count.get() + 1));
            div()
                .w(px(600.))
                .h(px(400.))
                .child(WindowGround::new(entry))
                .into_any_element()
        });
        for at in [point(px(9.), px(200.)), point(px(300.), px(200.))] {
            cx.simulate_click(at, Modifiers::default());
        }
        assert_eq!(clicked.get(), 2);
    }
}
