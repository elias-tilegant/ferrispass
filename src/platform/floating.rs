//! Showing a small window over whatever app is in front, without taking the
//! keyboard from it.
//!
//! GPUI makes the window as a panel that does not activate its app. Such a
//! panel still takes the keyboard when somebody clicks it, unless it is told
//! to take it only if something in it needs typing. Nothing in this one does,
//! so it never becomes the key window, and every key stays with the app in
//! front. GPUI cannot tell it that, nor show a window over a hidden app, nor
//! say on which display somebody is typing, so AppKit is asked.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.
//! The window is one that `NSApplication` lists, known by its title. AppKit
//! goes on listing one for a while after it was closed, and says of it that it
//! is not visible, as of one that was never shown. So a window that goes gives
//! up its title first ([`name`]), and [`show`] can only find the new one.
//!
//! None of them may run inside an update of the app: to give a window another
//! size makes GPUI draw it, and that needs the app.

#![forbid(unsafe_code)]

use gpui::{Bounds, Size, Window, point};

/// Gives `window` the title [`show`] finds it by. One that is about to be
/// closed gets an empty one, or it could come back in the place of the next.
pub fn name(window: &mut Window, title: &str) {
    window.set_window_title(title);
    #[cfg(test)]
    fake::note_the_title(window.window_handle(), title);
}

/// Shows the window called `title`, which was made with `show: false`, at the
/// lower edge of the display with the keyboard: in the middle, `size` large
/// and `above` points over the Dock. False if there is no such window that can
/// leave the keyboard where it is; then nothing is shown.
#[must_use]
pub fn show(title: &str, size: Size<f64>, above: f64) -> bool {
    system::show(title, size, above)
}

/// Where a window of `size` goes in `room`, which is what the menu bar and the
/// Dock leave of a display, with y going up as in AppKit. On whole points, or
/// AppKit makes the window larger. It is never larger than the room.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn at_the_lower_edge(room: Bounds<f64>, size: Size<f64>, above: f64) -> Bounds<f64> {
    let size = Size {
        width: size.width.min(room.size.width),
        height: size.height.min(room.size.height),
    };
    let left = room.origin.x + (room.size.width - size.width) / 2.;
    let up = above.min(room.size.height - size.height);
    Bounds {
        origin: point(left.floor(), (room.origin.y + up).floor()),
        size,
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use gpui::{Bounds, Size, point, size};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSPanel, NSScreen};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    use super::super::minimized::windows_called;

    pub(super) fn show(title: &str, wanted: Size<f64>, above: f64) -> bool {
        // The display with the keyboard, whichever app has it.
        let screen = MainThreadMarker::new().and_then(NSScreen::mainScreen);
        let mut called = windows_called(title).into_iter();
        // One that was shown before is not shown again.
        let Some(window) = called.find(|window| !window.isVisible()) else {
            return false;
        };
        let (Some(screen), Ok(panel)) = (screen, window.downcast::<NSPanel>()) else {
            return false;
        };
        panel.setBecomesKeyOnlyIfNeeded(true);
        // It is for whoever works in another app: it stays while FerrisPass is
        // not the active app, and is there while FerrisPass is hidden.
        panel.setHidesOnDeactivate(false);
        panel.setCanHide(false);
        panel.setExcludedFromWindowsMenu(true);
        let room = screen.visibleFrame();
        let room = Bounds {
            origin: point(room.origin.x, room.origin.y),
            size: size(room.size.width, room.size.height),
        };
        let to = super::at_the_lower_edge(room, wanted, above);
        let frame = NSRect::new(
            NSPoint::new(to.origin.x, to.origin.y),
            NSSize::new(to.size.width, to.size.height),
        );
        panel.setFrame_display(frame, false);
        // In front of the windows of other apps, although FerrisPass is not
        // the active app. It does not make the window key.
        panel.orderFrontRegardless();
        true
    }
}

/// Elsewhere no window is known to leave the keyboard alone.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use gpui::Size;

    pub(super) fn show(_: &str, _: Size<f64>, _: f64) -> bool {
        false
    }
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. It notes what was shown, and as
/// AppKit it still knows the windows that were closed.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    use gpui::{AnyWindowHandle, Size};

    type Shown = (AnyWindowHandle, Size<f64>);

    thread_local! {
        static TITLES: RefCell<Vec<(AnyWindowHandle, String)>> =
            const { RefCell::new(Vec::new()) };
        static SHOWN: RefCell<Vec<Shown>> = const { RefCell::new(Vec::new()) };
        static REFUSES: Cell<bool> = const { Cell::new(false) };
    }

    /// AppKit finds no window that leaves the keyboard alone.
    pub(crate) fn refuse(refuses: bool) {
        REFUSES.set(refuses);
    }

    /// The windows that were shown since the last call, and how large.
    pub(crate) fn take_shown() -> Vec<Shown> {
        SHOWN.take()
    }

    pub(super) fn note_the_title(window: AnyWindowHandle, title: &str) {
        TITLES.with_borrow_mut(|titles| {
            match titles.iter_mut().find(|(known, _)| *known == window) {
                Some((_, known)) => *known = title.into(),
                None => titles.push((window, title.into())),
            }
        });
    }

    pub(super) fn show(title: &str, size: Size<f64>, _: f64) -> bool {
        assert!(!title.is_empty(), "AppKit finds the window by its title");
        if REFUSES.get() {
            return false;
        }
        let found = TITLES.with_borrow(|titles| {
            let mut called = titles.iter().filter(|(_, known)| known == title);
            called.next().map(|(window, _)| *window)
        });
        if let Some(window) = found {
            SHOWN.with_borrow_mut(|shown| shown.push((window, size)));
        }
        found.is_some()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{bounds, size};

    use super::*;

    /// A display to the left of the main one, with the Dock below.
    #[test]
    fn it_stands_in_the_middle_above_the_dock() {
        let room = bounds(point(-1440., 80.), size(1440., 795.));
        let to = at_the_lower_edge(room, size(500., 56.), 24.);
        assert_eq!(to, bounds(point(-970., 104.), size(500., 56.)));
        // On whole points.
        let to = at_the_lower_edge(room, size(501., 56.), 24.);
        assert_eq!(to.origin, point(-971., 104.));
    }

    #[test]
    fn it_is_never_larger_than_the_display() {
        let room = bounds(point(0., 0.), size(400., 60.));
        let to = at_the_lower_edge(room, size(500., 56.), 24.);
        assert_eq!(to, bounds(point(0., 4.), size(400., 56.)));
    }

    /// What no test here can see on a window: it is never made key, and its
    /// app is never made active. The calls that do that are not in this file,
    /// and the one that keeps a click from doing it is.
    #[test]
    fn nothing_here_takes_the_keyboard() {
        let source = include_str!("floating.rs");
        let (code, _) = source.split_once("mod tests {").expect("the tests");
        let calls = |call: &str| code.matches(call).count();
        assert_eq!(calls("setBecomesKeyOnlyIfNeeded(true)"), 1);
        assert_eq!(calls("orderFront"), 1);
        assert_eq!(calls("orderFrontRegardless()"), 1);
        // Shown while FerrisPass is hidden, it must not bring that back.
        assert_eq!(calls("setCanHide(false)"), 1);
        for call in [".makeKey", ".makeMain", ".activate", ".becomeKey"] {
            let found = code.lines().filter(|line| {
                let line = line.trim_start();
                !line.starts_with("//") && line.contains(call)
            });
            assert_eq!(found.count(), 0, "{call}");
        }
    }
}
