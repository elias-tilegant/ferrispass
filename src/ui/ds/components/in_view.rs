//! A page that scrolls goes where the keyboard goes.
//!
//! Tab must never lead to something out of sight. The parts of a page of
//! options know the page they are on, [`InView`]. The page of an entry has
//! lines of many kinds, so there the ring around what has the keyboard says
//! where that is, the line around it says that all of it belongs to it,
//! [`whole_line`], and the page goes there, [`follow_the_ring`].
//!
//! A page goes there once for each stop, and only for the keyboard. A click
//! never makes it scroll, and whoever scrolls on is not taken back.

use gpui::{
    AnyElement, App, Bounds, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, ScrollHandle, Styled as _, WeakFocusHandle, Window,
    canvas, div, point, px,
};

use super::main_window::FOLD;
use crate::ui::ds::typography::u;

/// How far a page fades under its title, in points. What Tab leads to keeps
/// clear of it.
pub(super) const FADE: f32 = 12.;

/// What a page knows about one of its parts from the frame before.
struct Seen {
    /// Around everything in it, and no stop for Tab.
    inside: FocusHandle,
    focused: Option<WeakFocusHandle>,
    height: Pixels,
    error: Option<usize>,
}

/// What else than Tab brings a part of a page into view.
pub(super) enum Also {
    Nothing,
    /// Another height: a row in which something unfolds.
    Height,
    /// An error, by its number.
    Error(Option<usize>),
}

/// A part of a page that Tab goes to, in a row that can be higher than there is
/// room for: a field of a form, the buttons under it. The page comes along.
#[derive(IntoElement)]
pub struct InView {
    id: ElementId,
    page: ScrollHandle,
    part: AnyElement,
    also: Also,
}

impl InView {
    pub fn new(id: impl Into<ElementId>, page: &ScrollHandle, part: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            page: page.clone(),
            part: part.into_any_element(),
            also: Also::Error(None),
        }
    }

    /// Something has unfolded in the part. The page comes along for its new
    /// height as well, as it does for a row. Not to be said of a part that is
    /// folded: the page would go to it when it opens.
    pub fn grows(mut self) -> Self {
        self.also = Also::Height;
        self
    }

    /// The number of the error it shows, if it shows one. The page comes along
    /// for another number as well, wherever the focus is. The same words the
    /// next time are another error: somebody has tried again.
    pub fn error(mut self, number: Option<usize>) -> Self {
        self.also = Also::Error(number);
        self
    }
}

impl RenderOnce for InView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (inside, follows) = follow(self.id, self.page, self.also, window, cx);
        div()
            .relative()
            .track_focus(&inside)
            .child(self.part)
            .child(follows)
    }
}

/// Makes `page` scroll to a part of it when the keyboard takes the focus into
/// it or on in it, and for what `also` says. The part tracks the focus handle
/// and holds the element. It does both in one place, since the two may happen
/// in one frame.
///
/// The parts of a row come before the row. A row there is room for shows whole,
/// and its parts with it. A higher one leaves it to them: it does nothing in a
/// frame in which one of them has made the page scroll. What has just unfolded
/// is no way to the focus yet, so a row that unfolds shows from its top.
pub(super) fn follow(
    id: ElementId,
    page: ScrollHandle,
    also: Also,
    window: &mut Window,
    cx: &mut App,
) -> (FocusHandle, AnyElement) {
    let seen = window.use_keyed_state((id, "seen"), cx, |_, cx| Seen {
        inside: cx.focus_handle(),
        focused: None,
        height: px(0.),
        error: None,
    });
    let inside = seen.read(cx).inside.clone();
    let part = inside.clone();
    let follows = canvas(
        move |bounds, window, cx| {
            let has_focus = part.contains_focused(window, cx);
            let focused = window.focused(cx).filter(|_| has_focus);
            let before = seen.read(cx);
            let comes = window.last_input_was_keyboard()
                && focused.as_ref().is_some_and(|focused| {
                    let before = &before.focused;
                    before.as_ref().is_none_or(|before| before != focused)
                });
            let is_row = !matches!(also, Also::Error(_));
            let calls = match &also {
                Also::Nothing => comes,
                Also::Height => comes || before.height != bounds.size.height,
                Also::Error(error) => comes || (error.is_some() && *error != before.error),
            };
            seen.update(cx, |seen, _| {
                seen.focused = focused.map(|focused| focused.downgrade());
                seen.height = bounds.size.height;
                if let Also::Error(error) = also {
                    seen.error = error;
                }
            });
            if !calls {
                return;
            }
            let points = |points| u(points).to_pixels(window.rem_size());
            let (view, top, bottom) = (page.bounds(), points(FADE), points(FOLD));
            // Where this frame has it. A part of this one may have scrolled
            // already.
            let at = window.element_offset();
            if is_row && is_higher(bounds, view, bottom) && page.offset() != at {
                return;
            }
            go_down(&page, to_show(bounds, view, top, bottom), window);
        },
        |_, _, _, _| {},
    );
    (inside, follows.absolute().inset_0().into_any_element())
}

/// Whether there is no room for all of `row`.
fn is_higher(row: Bounds<Pixels>, view: Bounds<Pixels>, bottom: Pixels) -> bool {
    row.size.height > view.size.height - bottom
}

/// How far the page has to go down for `row` to show in `view`, where what is
/// scrolled fades out at the top and at the bottom. A row that is higher than
/// the view shows from its top, and once somebody has scrolled on in it, it
/// stays where it is for as long as they have something of it before them.
fn to_show(row: Bounds<Pixels>, view: Bounds<Pixels>, top: Pixels, bottom: Pixels) -> Pixels {
    let above = row.top() - view.top();
    let below = row.bottom() - (view.bottom() - bottom);
    if above >= px(0.) {
        below.min(above).max(px(0.))
    } else if is_higher(row, view, bottom) && row.bottom() > view.center().y {
        px(0.)
    } else {
        above.max(below) - top
    }
}

/// Scrolls `page` down by so much from where this frame has it, or up.
fn go_down(page: &ScrollHandle, by: Pixels, window: &mut Window) {
    if by != px(0.) {
        let at = window.element_offset();
        page.set_offset(point(at.x, (at.y - by).min(px(0.))));
        window.request_animation_frame();
    }
}

/// `line` shows whole when the keyboard is on something in it, with what it is
/// called. One that is higher than the page leaves it to what has the keyboard.
pub(super) fn whole_line(line: Div) -> Div {
    let says = canvas(
        |bounds, window, _| {
            let Some(ring) = window.take_autoscroll() else {
                return;
            };
            let room = window.content_mask().bounds.size.height;
            let faded = u(FADE + FOLD).to_pixels(window.rem_size());
            let is_here = bounds.contains(&ring.center());
            let fits = bounds.size.height <= room - faded;
            window.request_autoscroll(if is_here && fits {
                bounds.union(&ring)
            } else {
                ring
            });
        },
        |_, (), _, _| {},
    );
    line.relative().child(says.absolute().inset_0())
}

/// Comes before everything on a page that calls [`follow_the_ring`]: a ring
/// somewhere else in the window is no reason to scroll it.
pub(super) fn only_from_here() -> impl IntoElement {
    canvas(
        |_, window, _| {
            window.take_autoscroll();
        },
        |_, (), _, _| {},
    )
    .absolute()
}

/// Makes `page` scroll to the ring around what has the keyboard, once that is
/// something else. Comes after everything on the page. `room` says what of the
/// view nothing lies over, and how far down that ends, if it does.
pub(super) fn follow_the_ring(
    id: ElementId,
    page: ScrollHandle,
    room: impl Fn(Bounds<Pixels>) -> (Bounds<Pixels>, Option<Pixels>) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let before = window.use_keyed_state((id, "keyboard"), cx, |_, _| None::<WeakFocusHandle>);
    canvas(
        move |_, window, cx| {
            let ring = window.take_autoscroll();
            // What the keyboard was given can be drawn a frame later.
            let is_drawn = ring.is_some() || !window.last_input_was_keyboard();
            let focused = window.focused(cx).filter(|_| is_drawn);
            let focused = focused.map(|focus| focus.downgrade());
            let comes = *before.read(cx) != focused;
            before.update(cx, |before, _| *before = focused);
            let Some(ring) = ring.filter(|_| comes) else {
                return;
            };
            let points = |points| u(points).to_pixels(window.rem_size());
            let (view, most) = room(page.bounds());
            let by = to_show(ring, view, points(FADE), points(FOLD));
            go_down(&page, most.map_or(by, |most| by.min(most)), window);
        },
        |_, (), _, _| {},
    )
    .absolute()
}
