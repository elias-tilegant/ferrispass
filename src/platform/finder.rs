//! What Finder calls a folder: "Dokumente" for `Documents` on a German Mac,
//! and "iCloud Drive" for a name nobody would recognize. And the way to a file
//! in it. Needs no `unsafe`.

#![forbid(unsafe_code)]

use std::path::Path;

use gpui::App;

/// `None` where nobody can say, and then the name on the disk has to do. Unit
/// tests always get that, so what they expect does not depend on the Mac they
/// run on.
#[cfg(all(target_os = "macos", not(test)))]
pub fn shown_name(folder: &Path) -> Option<String> {
    use objc2_foundation::{NSFileManager, NSString};
    let path = NSString::from_str(folder.to_str()?);
    let name = NSFileManager::defaultManager().displayNameAtPath(&path);
    let name = name.to_string();
    (!name.is_empty()).then_some(name)
}

#[cfg(any(not(target_os = "macos"), test))]
pub fn shown_name(_folder: &Path) -> Option<String> {
    None
}

/// Shows a file in Finder, selected in its folder.
#[cfg(not(test))]
pub fn show(file: &Path, cx: &App) {
    cx.reveal_path(file);
}

/// Unit tests ask what was shown, and Finder stays out of it.
#[cfg(test)]
pub fn show(file: &Path, _: &App) {
    shown::SHOWN.with_borrow_mut(|shown| shown.push(file.to_path_buf()));
}

#[cfg(test)]
pub mod shown {
    use std::cell::RefCell;
    use std::path::PathBuf;

    thread_local! {
        pub(super) static SHOWN: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    /// The files shown on this thread since the last call.
    pub fn take() -> Vec<PathBuf> {
        SHOWN.take()
    }
}
