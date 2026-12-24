//! Putting a window in the Dock, and whether it is there.
//!
//! GPUI says when nothing of a window shows, which is also so while another
//! window covers all of it. What has to go when somebody minimizes a window
//! may have to stay then, so AppKit is asked.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.
//! The window is one that `NSApplication` lists, known by its title.

#![forbid(unsafe_code)]

use gpui::Window;

/// Puts `window` in the Dock, as its yellow button does.
pub fn minimize(window: &mut Window) {
    system::minimize(window);
}

/// Whether the window called `title` is in the Dock.
pub fn is_minimized(title: &str) -> bool {
    system::is_minimized(title)
}

#[cfg(all(target_os = "macos", not(test)))]
pub(super) use system::windows_called;

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use gpui::Window;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSWindow};

    /// The windows of the app with this title. None away from the main thread.
    pub(in crate::platform) fn windows_called(title: &str) -> Vec<Retained<NSWindow>> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };
        let windows = NSApplication::sharedApplication(mtm).windows();
        let called = windows.iter();
        called
            .filter(|window| window.title().to_string() == title)
            .collect()
    }

    pub(super) fn minimize(window: &mut Window) {
        window.minimize_window();
    }

    pub(super) fn is_minimized(title: &str) -> bool {
        let called = windows_called(title);
        called.iter().any(|window| window.isMiniaturized())
    }
}

/// Elsewhere nobody says so.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use gpui::Window;

    pub(super) fn minimize(window: &mut Window) {
        window.minimize_window();
    }

    pub(super) fn is_minimized(_: &str) -> bool {
        false
    }
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. GPUI's own window for tests
/// cannot be minimized.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    use gpui::Window;

    thread_local! {
        static IN_THE_DOCK: RefCell<Option<String>> = const { RefCell::new(None) };
        static SENT_THERE: Cell<usize> = const { Cell::new(0) };
    }

    /// How many windows were sent to the Dock since the last call.
    pub(crate) fn take_sent_there() -> usize {
        SENT_THERE.take()
    }

    /// The window called `title` goes to the Dock, or none is there.
    pub(crate) fn put(title: Option<&str>) {
        IN_THE_DOCK.set(title.map(str::to_owned));
    }

    pub(super) fn minimize(_: &mut Window) {
        SENT_THERE.set(SENT_THERE.get() + 1);
    }

    pub(super) fn is_minimized(title: &str) -> bool {
        IN_THE_DOCK.with_borrow(|there| there.as_deref() == Some(title))
    }
}
