//! The picture macOS keeps of a window that nobody can see.
//!
//! GPUI draws a window when the display asks for a frame, and it asks for none
//! while other windows cover all of it, or it is in the Dock or on another
//! Space. macOS goes on showing the picture from before that: in Mission
//! Control, to a program that records the screen, and for a moment when the
//! window comes back. After a lock that was the open vault.
//!
//! The Dock is not helped by it. It keeps the picture from when the window went
//! there and takes no new one, so a lock gives it one: `dock_picture`.
//!
//! [`renew`] asks for the frame the display does not ask for. Every window
//! calls it as it goes out of sight and as another window comes to the front
//! (`src/ui/windows/input.rs`), since what it covers then may not be drawn any
//! more. So does a lock, and a secret that was shown for a time and has had it.
//!
//! The calls are safe AppKit and QuartzCore calls through objc2 on the main
//! thread.

#![forbid(unsafe_code)]

use std::time::Duration;

use gpui::{App, Global, Task};

/// The pauses before each look. The first one comes once what changed has
/// reached the views. The second one is for a frame that GPUI put off, because
/// the one before it was just drawn, and the last one for the end of whatever
/// moved.
const LOOKS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(100),
    Duration::from_secs(1),
];

/// By then the last look is over.
#[cfg(test)]
pub(crate) const ALL_LOOKS: Duration = Duration::from_secs(2);

/// The looks that are still to come. New ones take their place: several windows
/// go out of sight at once, and a lock often comes with it.
struct Looks(#[allow(dead_code)] Task<()>);

impl Global for Looks {}

/// Draws the windows of the app that are out of sight, if anything changed on
/// them. One that can be seen is left to its display.
pub fn renew(cx: &mut App) {
    let looks = cx.spawn(async move |cx| {
        for pause in LOOKS {
            cx.background_executor().timer(pause).await;
            // GPUI takes hold of the app itself as it draws, so that can't
            // happen inside an update.
            for unseen in cx.update(system::out_of_sight) {
                system::draw(&unseen, cx);
            }
        }
    });
    cx.set_global(Looks(looks));
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use gpui::{App, AsyncApp};
    use objc2::rc::Retained;
    use objc2_app_kit::{NSView, NSWindowOcclusionState};

    use super::super::paper::view_of;

    /// The views GPUI draws in. AppKit is asked and not GPUI, which hears of
    /// it a moment later.
    pub(super) fn out_of_sight(cx: &mut App) -> Vec<Retained<NSView>> {
        let windows = cx.windows().into_iter();
        windows
            .filter_map(|handle| {
                let view = handle.update(cx, |_, window, _| view_of(window)).ok()??;
                let state = view.window()?.occlusionState();
                (!state.contains(NSWindowOcclusionState::Visible)).then_some(view)
            })
            .collect()
    }

    /// The layer asks GPUI's view for a picture, as when macOS resizes a
    /// window, and GPUI draws one if there is anything new.
    ///
    /// Drawing one window can close another. GPUI looks at the window of the
    /// view, so it has to be there, and stay until this is over.
    pub(super) fn draw(view: &Retained<NSView>, _: &mut AsyncApp) {
        if let (Some(_window), Some(layer)) = (view.window(), view.layer()) {
            layer.display();
        }
    }
}

/// Elsewhere no window keeps a picture that we know of.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use gpui::{App, AsyncApp};

    pub(super) fn out_of_sight(_: &mut App) -> Vec<()> {
        Vec::new()
    }

    pub(super) fn draw(_: &(), _: &mut AsyncApp) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build: a window is out of sight when the
/// test said so with `simulate_visibility_change`. In a test GPUI draws every
/// window by itself, so this only notes which ones were asked for a picture.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;

    use gpui::{AnyWindowHandle, App, AsyncApp, WindowVisibility};

    thread_local! {
        static ASKED: RefCell<Vec<AnyWindowHandle>> = const { RefCell::new(Vec::new()) };
    }

    /// The windows that were asked for a picture since the last call.
    pub(crate) fn take() -> Vec<AnyWindowHandle> {
        ASKED.take()
    }

    pub(super) fn out_of_sight(cx: &mut App) -> Vec<AnyWindowHandle> {
        let windows = cx.windows().into_iter();
        windows
            .filter(|handle| {
                let seen = handle.update(cx, |_, window, _| window.visibility());
                seen.is_ok_and(|seen| seen == WindowVisibility::Hidden)
            })
            .collect()
    }

    pub(super) fn draw(window: &AnyWindowHandle, _: &mut AsyncApp) {
        ASKED.with_borrow_mut(|asked| asked.push(*window));
    }
}
