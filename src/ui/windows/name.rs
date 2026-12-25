//! What a window is called, in the language of the moment.
//!
//! macOS shows the name in the menu "Window", and VoiceOver says it when the
//! window comes to the front. `platform` also goes by it to ask AppKit about a
//! window: whether it is in the Dock, and whether all of it is on the display.
//! Under a name the window does not have it would find none.

use gpui::{App, SharedString, Window};

use crate::app::actions::menus_follow_the_language;

pub(crate) struct WindowName {
    words: fn() -> SharedString,
    now: SharedString,
}

impl WindowName {
    /// `words` is what the window was opened with.
    pub fn new(words: fn() -> SharedString) -> Self {
        Self {
            words,
            now: words(),
        }
    }

    /// The name the window has now.
    pub fn now(&self) -> &SharedString {
        &self.now
    }

    /// Gives `window` its name in another language, and the menus their
    /// words. The settings draw every window anew for that and say nothing else
    /// about it, so this belongs to each frame.
    pub fn follow_the_language(&mut self, window: &Window, cx: &mut App) {
        menus_follow_the_language(cx);
        let words = (self.words)();
        if self.now == words {
            return;
        }
        self.now = words.clone();
        window.defer(cx, move |window, _| window.set_window_title(&words));
    }
}
