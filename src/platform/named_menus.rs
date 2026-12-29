//! Which of the menus at the top of the screen lists the windows, and which
//! one is for help.
//!
//! macOS adds the open windows to the first and a search field to the second.
//! GPUI names the first for a menu called "Window" and for no other. The
//! second macOS finds by its name in the language of the Mac, which need not
//! be the one FerrisPass shows. So in German nobody would find either.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.

#![forbid(unsafe_code)]

/// Tells macOS that the menus called `windows` and `help` are the ones. They
/// are up already.
pub fn are_called(windows: &str, help: &str) {
    system::are_called(windows, help);
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;

    pub(super) fn are_called(windows: &str, help: &str) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let Some(menus) = app.mainMenu() else {
            return;
        };
        let called = |name| menus.itemWithTitle(&NSString::from_str(name))?.submenu();
        if let Some(menu) = called(windows) {
            app.setWindowsMenu(Some(&menu));
        }
        if let Some(menu) = called(help) {
            app.setHelpMenu(Some(&menu));
        }
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) fn are_called(_: &str, _: &str) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    thread_local! {
        static NAMES: RefCell<[String; 2]> = const { RefCell::new([String::new(), String::new()]) };
        static TIMES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn are_called(windows: &str, help: &str) {
        NAMES.set([windows, help].map(str::to_owned));
        TIMES.set(TIMES.get() + 1);
    }

    /// What the menu of the windows and the one for help were last called.
    pub(crate) fn names() -> [String; 2] {
        NAMES.with_borrow(Clone::clone)
    }

    /// How often it was said.
    pub(crate) fn times() -> usize {
        TIMES.get()
    }
}
