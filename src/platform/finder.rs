//! What Finder calls a folder: "Dokumente" for `Documents` on a German Mac,
//! and "iCloud Drive" for a name nobody would recognize. Needs no `unsafe`.

#![forbid(unsafe_code)]

use std::path::Path;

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
