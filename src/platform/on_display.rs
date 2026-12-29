//! Keeping all of a window where somebody can see it.
//!
//! macOS gives a window another size from its upper left corner. One that gets
//! larger can end under the Dock or beside the display, and GPUI has no call
//! that moves a window, so AppKit is asked.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.

#![forbid(unsafe_code)]

use gpui::{Bounds, Point, point};

/// Moves the window called `title` as far as it takes for all of it to be
/// between the menu bar, the Dock and the edges of its display.
pub fn keep_on_display(title: &str) {
    system::keep_on_display(title);
}

/// Where the lower left corner of `window` has to be for all of it to be in
/// `room`, with y going up as in AppKit. If there is no room for all of it, the
/// upper left corner is, where the buttons are.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn moved_into(room: Bounds<f64>, window: Bounds<f64>) -> Point<f64> {
    let (is, size) = (window.origin, window.size);
    let (from, to) = (
        room.origin,
        point(
            room.origin.x + room.size.width,
            room.origin.y + room.size.height,
        ),
    );
    point(
        is.x.min(to.x - size.width).max(from.x),
        is.y.max(from.y).min(to.y - size.height),
    )
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use gpui::{Bounds, bounds, point, size};
    use objc2_foundation::{NSPoint, NSRect};

    use super::super::minimized::windows_called;

    pub(super) fn keep_on_display(title: &str) {
        for window in windows_called(title) {
            let Some(screen) = window.screen() else {
                continue;
            };
            let is = of(window.frame());
            let to = super::moved_into(of(screen.visibleFrame()), is);
            if to != is.origin {
                window.setFrameOrigin(NSPoint::new(to.x, to.y));
            }
        }
    }

    fn of(rect: NSRect) -> Bounds<f64> {
        bounds(
            point(rect.origin.x, rect.origin.y),
            size(rect.size.width, rect.size.height),
        )
    }
}

/// Elsewhere the window stays where it is.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) fn keep_on_display(_: &str) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. GPUI's own window for tests is
/// on no display.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;

    thread_local! {
        static LOOKED_AT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn keep_on_display(title: &str) {
        LOOKED_AT.with_borrow_mut(|titles| titles.push(title.into()));
    }

    /// The windows that were to stay on their display since the last call.
    pub(crate) fn take_looked_at() -> Vec<String> {
        LOOKED_AT.take()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{bounds, size};

    use super::*;

    /// A display of 1440 by 900 to the right of another one, with the menu bar
    /// above and the Dock below.
    #[test]
    fn a_window_moves_no_further_than_it_has_to() {
        let room = bounds(point(1000., 80.), size(1440., 780.));
        let window = |x, y| bounds(point(x, y), size(924., 762.));
        for (is, to) in [
            // All of it is there.
            ((1200., 90.), (1200., 90.)),
            // Under the Dock.
            ((1200., -20.), (1200., 80.)),
            // Under the menu bar.
            ((1200., 200.), (1200., 98.)),
            // Beyond the right edge, and the left one.
            ((1900., 90.), (1516., 90.)),
            ((900., 90.), (1000., 90.)),
        ] {
            assert_eq!(
                moved_into(room, window(is.0, is.1)),
                point(to.0, to.1),
                "{is:?}"
            );
        }
        // No room for all of it: the corner with the buttons is there.
        let small = bounds(point(0., 80.), size(800., 500.));
        let moved = moved_into(small, window(100., -50.));
        assert_eq!((moved.x, moved.y + 762.), (0., 580.));
    }
}
