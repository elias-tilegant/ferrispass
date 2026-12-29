//! Whether the key press the app is handling is a repeat: macOS sends the
//! press of a key that is held down again and again.
//!
//! GPUI says so on its key events. It does not say so on the actions that
//! keys are bound to, and not to an interceptor of keystrokes, which is all
//! that hears a key with a binding. macOS sends no key-up for a key that is
//! let go while Command is down either, so nothing in the app can tell a held
//! Command+C from a second one. AppKit knows: the event the app is handling
//! is the current one, and GPUI hands it on before it asks for the next.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.

#![forbid(unsafe_code)]

/// Whether the event the app is handling is the repeat of a held key. A
/// click, a menu and a task are no repeat.
pub fn is_a_repeat() -> bool {
    system::is_a_repeat()
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEventType};

    pub(super) fn is_a_repeat() -> bool {
        MainThreadMarker::new()
            .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
            // AppKit raises an exception for any other event that is asked.
            .is_some_and(|event| event.r#type() == NSEventType::KeyDown && event.isARepeat())
    }
}

/// Elsewhere nothing is known of the event.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) fn is_a_repeat() -> bool {
        false
    }
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build: a test says that the key it
/// sends is held.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::Cell;

    thread_local! {
        static HELD: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn set_held(held: bool) {
        HELD.set(held);
    }

    pub(super) fn is_a_repeat() -> bool {
        HELD.get()
    }
}

#[cfg(test)]
mod tests {
    /// AppKit stops the app when an event of another kind is asked whether it
    /// is a repeat, so the kind is asked first. The real module does not run
    /// in the tests; this reads it.
    #[test]
    fn only_a_key_press_is_asked_whether_it_is_a_repeat() {
        let code = crate::ui::ds::components::probe::code_only(include_str!("key_repeat.rs"));
        let real: String = code
            .split_once("#[cfg(all(target_os = \"macos\", not(test)))]")
            .expect("the module for macOS")
            .1
            .split_once("#[cfg(all(not(target_os")
            .expect("its end")
            .0
            .split_whitespace()
            .collect();
        assert!(real.contains("event.r#type()==NSEventType::KeyDown&&event.isARepeat()"));
        assert_eq!(real.matches("isARepeat").count(), 1);
    }
}
