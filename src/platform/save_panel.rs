//! The panel of macOS that asks where to save something, as a sheet on a
//! window.
//!
//! GPUI has one too. It cannot be closed from here, which a lock has to do,
//! and it shortens some names after macOS has asked whether to replace a file,
//! so that the answer was about another one. This one hands over the place as
//! macOS gives it.
//!
//! One call needs `unsafe`: the one that ends the panel takes any object for
//! its sender, and it gets none. Nothing here is compiled into the unit tests.

#![allow(unsafe_code)]

use std::cell::Cell;
use std::path::PathBuf;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSSavePanel, NSWindow};
use objc2_foundation::NSString;

/// A panel that has been opened. It stays open when this is dropped.
pub struct SavePanel(Retained<NSSavePanel>);

/// Opens the panel on `window` and returns at once. `name` stands in the field
/// for the name, and `message` above everything. `ended` runs on the main
/// thread with the place somebody chose, or with nothing if they cancelled.
///
/// `None` if the window is not on the screen or has a sheet already.
///
/// Must not be called while the app's state is borrowed: the panel makes the
/// window tell GPUI that it is no longer in front.
pub fn open(
    name: &str,
    message: &str,
    window: &NSWindow,
    ended: impl FnOnce(Option<PathBuf>) + 'static,
) -> Option<SavePanel> {
    let mtm = MainThreadMarker::new()?;
    if !window.isVisible() || window.attachedSheet().is_some() {
        return None;
    }
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&NSString::from_str(name));
    panel.setMessage(Some(&NSString::from_str(message)));
    // The end of a name says what kind of file it is.
    panel.setExtensionHidden(false);
    panel.setCanCreateDirectories(true);
    let ended = Cell::new(Some(ended));
    let asked = panel.clone();
    let handler = RcBlock::new(move |answer: NSModalResponse| {
        let Some(ended) = ended.take() else {
            return;
        };
        let place = (answer == NSModalResponseOK).then(|| asked.URL()).flatten();
        ended(place.and_then(|place| place.to_file_path()));
    });
    panel.beginSheetModalForWindow_completionHandler(window, &handler);
    Some(SavePanel(panel))
}

impl SavePanel {
    /// Closes the panel, as if somebody had cancelled. Nothing happens if it
    /// has ended already. Like opening it, not while the app's state is
    /// borrowed.
    pub fn close(&self) {
        cancel(&self.0);
    }
}

/// Ends `panel`, which can be one that asks for a file as well.
pub(super) fn cancel(panel: &NSSavePanel) {
    // SAFETY: the sender can be any object or none, and there is none. The panel
    // is alive, and it is on the main thread, which its type never leaves.
    unsafe { panel.cancel(None) }
}
