//! Which of the menus at the top of the screen lists the windows.
//!
//! macOS adds the open windows to that menu. GPUI tells it so for a menu
//! called "Window" and for no other, so in German nobody would.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.

#![forbid(unsafe_code)]

/// Tells macOS that the menu called `name` is the one. The menus are up
/// already.
pub fn is_called(name: &str) {
    system::is_called(name);
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::NSString;

    pub(super) fn is_called(name: &str) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let menus = app.mainMenu();
        let item = menus.and_then(|menus| menus.itemWithTitle(&NSString::from_str(name)));
        if let Some(menu) = item.and_then(|item| item.submenu()) {
            app.setWindowsMenu(Some(&menu));
        }
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) fn is_called(_: &str) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    thread_local! {
        static NAME: RefCell<String> = const { RefCell::new(String::new()) };
        static TIMES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn is_called(name: &str) {
        NAME.set(name.to_owned());
        TIMES.set(TIMES.get() + 1);
    }

    /// What the menu was last called.
    pub(crate) fn name() -> String {
        NAME.with_borrow(Clone::clone)
    }

    /// How often it was said.
    pub(crate) fn times() -> usize {
        TIMES.get()
    }
}
