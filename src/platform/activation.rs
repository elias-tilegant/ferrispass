//! Hiding FerrisPass, and showing the quick access panel while it is hidden.
//!
//! macOS shows no window of a hidden app, and ordering one in unhides the
//! whole app: the main window comes back on screen with the panel. A window
//! whose `canHide` is off is exempt. It can be shown and take the keyboard
//! while its app stays hidden, and closing it leaves the app hidden. So the
//! panel turns `canHide` off before it is on screen, and nothing has to be
//! hidden, ordered out or put back.
//!
//! GPUI makes the panel's window with `show: false`, since `show: true`
//! would order it in before this module can reach it. [`show_panel`] then
//! sets it up and asks GPUI to show it.
//!
//! Every call here is a safe AppKit call through objc2-app-kit on the main
//! thread. No window handle or pointer comes from GPUI: the window is one
//! that `NSApplication` lists. The AppKit types come with the objc2-app-kit
//! features GPUI and the GPUI Kit turn on for their own use of the crate.

#![forbid(unsafe_code)]

use gpui::{App, Window};

/// Shows the panel's window, made with `show: false`, and gives it the
/// keyboard. A hidden FerrisPass stays hidden.
pub fn show_panel(window: &mut Window) {
    system::show_panel(window);
}

/// Puts FerrisPass in front of the other apps. To bring one of its windows to
/// the front does not do that: it is in front of the others of FerrisPass then.
pub fn come_forward(cx: &App) {
    #[cfg(test)]
    fake::note_that_it_came_forward();
    cx.activate(true);
}

/// Takes every window of FerrisPass off the screen, as Command-H does.
pub fn hide(cx: &App) {
    #[cfg(not(test))]
    cx.hide();
    // GPUI's platform for tests has no such thing.
    #[cfg(test)]
    fake::note_that_it_hid(cx);
}

// AppKit can observe a window through a runtime subclass. Match the
// registered class and its subclasses without relying on the subclass name.
#[cfg(target_os = "macos")]
fn is_instance_of(object: &objc2::runtime::NSObject, name: &std::ffi::CStr) -> bool {
    use objc2::runtime::{AnyClass, NSObjectProtocol};

    AnyClass::get(name).is_some_and(|class| object.isKindOfClass(class))
}

/// AppKit, on the main thread.
#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use gpui::Window;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    pub(super) fn show_panel(window: &mut Window) {
        if let Some(mtm) = MainThreadMarker::new() {
            for window in NSApplication::sharedApplication(mtm).windows().iter() {
                // gpui_platform_macos 0.3.0 registers GPUIWindow and GPUIPanel
                // separately. A GPUIPanel is the quick access panel or the
                // display after typing, which cannot hide either. Recheck
                // this when updating GPUI.
                if super::is_instance_of(&window, c"GPUIPanel") {
                    window.setCanHide(false);
                }
            }
        }
        window.activate_window();
    }
}

/// Elsewhere no window hides with its app this way.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use gpui::Window;

    pub(super) fn show_panel(window: &mut Window) {
        window.activate_window();
    }
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. It notes the windows it was
/// to show, per thread, and does not make them key: a test does that itself,
/// so it can look at the panel before macOS has given it the keyboard.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    use gpui::{AnyWindowHandle, App, Window};

    thread_local! {
        static SHOWN: RefCell<Vec<AnyWindowHandle>> = const { RefCell::new(Vec::new()) };
        static CAME_FORWARD: Cell<bool> = const { Cell::new(false) };
        static HID: Cell<usize> = const { Cell::new(0) };
    }

    /// How often the app was hidden since the last call.
    pub(crate) fn hid() -> usize {
        HID.take()
    }

    pub(super) fn note_that_it_hid(_: &App) {
        HID.set(HID.get() + 1);
    }

    /// Whether the app was put in front of the others since the last call.
    pub(crate) fn came_forward() -> bool {
        CAME_FORWARD.take()
    }

    pub(super) fn note_that_it_came_forward() {
        CAME_FORWARD.set(true);
    }

    pub(crate) fn reset() {
        SHOWN.take();
    }

    /// The windows shown so far, in order.
    pub(crate) fn shown() -> Vec<AnyWindowHandle> {
        SHOWN.with_borrow(Clone::clone)
    }

    pub(super) fn show_panel(window: &mut Window) {
        SHOWN.with_borrow_mut(|shown| shown.push(window.window_handle()));
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[test]
    fn a_runtime_subclass_keeps_the_identity_of_its_base_class() {
        // Use Foundation on the test thread. AppKit windows need the main thread.
        let child = objc2_foundation::NSMutableString::new();
        assert_ne!(child.class().name(), c"NSString");
        assert!(super::is_instance_of(&child, c"NSString"));
        assert!(!super::is_instance_of(&child, c"NSData"));
    }

    /// The order matters: shown first, the panel would unhide the app.
    #[test]
    fn macos_exempts_the_panel_from_hiding_before_it_shows_it() {
        let code = crate::ui::ds::components::probe::code_only(include_str!("activation.rs"));
        let body: String = code
            .split_once("#[cfg(all(target_os = \"macos\", not(test)))]")
            .unwrap()
            .1
            .split_once("#[cfg(all(not(target_os")
            .unwrap()
            .0
            .split_whitespace()
            .collect();
        let exempt = body
            .find("ifsuper::is_instance_of(&window,c\"GPUIPanel\"){window.setCanHide(false);}")
            .expect("the panel, and no other window, stays when the app hides");
        let show = body.find("window.activate_window();").expect("shown");
        assert!(exempt < show);
        assert_eq!(body.matches("setCanHide(").count(), 1);
        assert_eq!(body.matches("activate_window(").count(), 1);
    }
}
