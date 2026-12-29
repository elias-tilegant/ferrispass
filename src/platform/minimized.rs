//! Putting a window in the Dock, and whether it is there.
//!
//! GPUI says when nothing of a window shows, which is also so while another
//! window covers all of it. What has to go when somebody minimizes a window
//! may have to stay then, so AppKit is asked.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.
//! The window is one that `NSApplication` lists, known by its title.

#![forbid(unsafe_code)]

use std::time::Duration;

use gpui::{Context, Subscription, Task, Window, WindowVisibility};

/// The pauses before each look whether a window that went from the screen has
/// got to the Dock. It takes less than a second, and longer on a busy Mac.
pub(crate) const TO_THE_DOCK: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

/// For the yellow button: once nothing of the window shows, `is_there` is asked
/// whether it is in the Dock, until it is or shows again. `waits` is where the view
/// keeps that.
pub fn watch<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    waits: fn(&mut V) -> &mut Option<Task<()>>,
    is_there: fn(&mut V, &mut Window, &mut Context<V>) -> bool,
) -> Subscription {
    cx.observe_window_visibility(window, move |view, visibility, window, cx| {
        *waits(view) = None;
        if visibility != WindowVisibility::Hidden || is_there(view, window, cx) {
            return;
        }
        // Only once it has got there may macOS say so.
        *waits(view) = Some(cx.spawn_in(window, async move |view, cx| {
            for pause in TO_THE_DOCK {
                cx.background_executor().timer(pause).await;
                if !matches!(view.update_in(cx, is_there), Ok(false)) {
                    return;
                }
            }
        }));
    })
}

/// Puts `window` in the Dock once it was drawn again. The Dock shows the last
/// picture there was, so whoever calls this covers first what must not be on it.
pub fn minimize_after_the_next_picture(window: &mut Window) {
    #[cfg(test)]
    fake::ask();
    // What waits for the next frame runs before that one is drawn, and what
    // waits for the one after it when it has been.
    window.on_next_frame(|window, _| {
        window.on_next_frame(|window, _| system::minimize(window));
    });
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
        static ASKED: Cell<usize> = const { Cell::new(0) };
        static SENT_THERE: Cell<usize> = const { Cell::new(0) };
    }

    /// A window goes to the Dock after its next picture.
    pub(super) fn ask() {
        ASKED.set(ASKED.get() + 1);
    }

    /// How many windows were to go to the Dock since the last call, and how
    /// many were sent there. A test draws no frame that macOS asks for, so one
    /// that is sent there went with the picture from before.
    pub(crate) fn take() -> (usize, usize) {
        (ASKED.take(), SENT_THERE.take())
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
