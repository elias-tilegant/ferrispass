//! The dialog of macOS that asks for a file, once GPUI has opened one.
//!
//! GPUI opens it beside its windows, not as a sheet on one, and keeps no hold of
//! it. So it can lie behind the window that asked, and it stays there when its
//! answer is of no use any more. AppKit lists it with the windows of the app, and
//! it is found there by the word on its button.
//!
//! Neither call may be made while the app's state is borrowed: another window is
//! in front afterwards, and that window says so to GPUI at once. The calls are safe
//! AppKit calls on the main thread, and what ends a panel is in `save_panel.rs`.

#![forbid(unsafe_code)]

/// A dialog that was opened. It stays as it is when this is dropped.
#[derive(Clone)]
pub struct OpenPanel(system::Panel);

impl OpenPanel {
    /// The dialog for files with `word` on its button. If there are two, it is the
    /// one that has the keyboard, as one has right after it was opened.
    pub fn that_says(word: &str) -> Option<Self> {
        system::that_says(word).map(Self)
    }

    /// Whether it still waits for an answer.
    pub fn is_there(&self) -> bool {
        system::is_there(&self.0)
    }

    /// Brings it to the front, with the keyboard.
    pub fn to_the_front(&self) {
        system::to_the_front(&self.0);
    }

    /// Closes it, as if somebody had cancelled.
    pub fn close(&self) {
        system::close(&self.0);
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_app_kit::{NSApplication, NSOpenPanel};

    pub(super) type Panel = Retained<NSOpenPanel>;

    pub(super) fn that_says(word: &str) -> Option<Panel> {
        let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
        let has_the_keyboard = app.keyWindow().into_iter();
        // AppKit gives the others in no order.
        (has_the_keyboard.chain(app.windows().iter()))
            .filter_map(|window| window.downcast::<NSOpenPanel>().ok())
            .filter(|panel| panel.isVisible() && panel.canChooseFiles())
            .find(|panel| panel.prompt().to_string() == word)
    }

    pub(super) fn is_there(panel: &Panel) -> bool {
        panel.isVisible()
    }

    pub(super) fn to_the_front(panel: &Panel) {
        if panel.isVisible() {
            panel.makeKeyAndOrderFront(None);
        }
    }

    pub(super) fn close(panel: &Panel) {
        if panel.isVisible() {
            crate::platform::save_panel::cancel(panel);
        }
    }
}

/// Elsewhere nobody finds one.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) type Panel = std::convert::Infallible;

    pub(super) fn that_says(_: &str) -> Option<Panel> {
        None
    }

    pub(super) fn is_there(panel: &Panel) -> bool {
        match *panel {}
    }

    pub(super) fn to_the_front(panel: &Panel) {
        match *panel {}
    }

    pub(super) fn close(panel: &Panel) {
        match *panel {}
    }
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build, where GPUI's dialogs are no
/// windows. None is found until a test says that there is one.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::Cell;

    pub(super) type Panel = ();

    thread_local! {
        static IS_THERE: Cell<bool> = const { Cell::new(false) };
        static BROUGHT: Cell<usize> = const { Cell::new(0) };
        static CLOSED: Cell<usize> = const { Cell::new(0) };
    }

    /// Whether AppKit has the dialogs that are open from now on. What an earlier
    /// test on this thread has left behind is no longer counted.
    pub(crate) fn finds(is_there: bool) {
        IS_THERE.set(is_there);
        take();
    }

    /// How many were brought to the front since the last call, and how many were
    /// closed.
    pub(crate) fn take() -> (usize, usize) {
        (BROUGHT.take(), CLOSED.take())
    }

    pub(super) fn that_says(_: &str) -> Option<Panel> {
        IS_THERE.get().then_some(())
    }

    pub(super) fn is_there((): &Panel) -> bool {
        IS_THERE.get()
    }

    pub(super) fn to_the_front((): &Panel) {
        BROUGHT.set(BROUGHT.get() + 1);
    }

    pub(super) fn close((): &Panel) {
        CLOSED.set(CLOSED.get() + 1);
    }

    /// Tests run on one thread one after the other.
    #[test]
    fn a_test_does_not_count_what_another_one_did() {
        super::OpenPanel(()).to_the_front();
        super::OpenPanel(()).close();
        finds(true);
        assert_eq!(take(), (0, 0));
    }
}
