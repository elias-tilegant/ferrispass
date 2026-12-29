//! What Finder calls a folder: "Dokumente" for `Documents` on a German Mac,
//! and "iCloud Drive" for a name nobody would recognize. Whether a file can go
//! into it, and the way to one in it. Needs no `unsafe`.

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

/// Whether `folder` is there and a file can be made in it, as far as its rights
/// and its disk tell. macOS can still say no to the one who tries.
///
/// Waits for a disk that does not answer, so it belongs in the background.
#[cfg(target_os = "macos")]
pub fn takes_a_file(folder: &Path) -> bool {
    use objc2_foundation::{NSFileManager, NSString};
    let may_write = |folder: &str| {
        NSFileManager::defaultManager().isWritableFileAtPath(&NSString::from_str(folder))
    };
    folder.is_dir() && folder.to_str().is_some_and(may_write)
}

#[cfg(not(target_os = "macos"))]
pub fn takes_a_file(folder: &Path) -> bool {
    std::fs::metadata(folder)
        .is_ok_and(|folder| folder.is_dir() && !folder.permissions().readonly())
}

/// Whether there still is something to show.
#[cfg(not(test))]
pub fn can_show(file: &Path) -> bool {
    file.exists()
}

#[cfg(test)]
pub fn can_show(file: &Path) -> bool {
    shown::THERE.with_borrow(|there| there.iter().any(|one| one == file))
}

/// Shows a file in Finder, selected in its folder. An app is a file as well and
/// is not started.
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
        pub(super) static THERE: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    }

    /// The only files there are, for [`super::can_show`].
    pub fn there_is(files: &[&str]) {
        THERE.set(files.iter().map(PathBuf::from).collect());
    }

    /// The files shown on this thread since the last call.
    pub fn take() -> Vec<PathBuf> {
        SHOWN.take()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn a_folder_takes_a_file_only_if_it_is_there_and_open_to_us() {
        let tmp = tempfile::tempdir().expect("a folder");
        let folder = tmp.path().join("vaults");
        assert!(!takes_a_file(&folder), "there is none");
        fs::create_dir(&folder).expect("the folder");
        assert!(takes_a_file(&folder));
        let allow = |mode| {
            let rights = fs::Permissions::from_mode(mode);
            fs::set_permissions(&folder, rights).expect("the rights");
        };
        allow(0o500);
        assert!(!takes_a_file(&folder), "it can only be read");
        allow(0o700);
        let file = folder.join("vault.kdbx");
        fs::write(&file, "").expect("a file");
        assert!(!takes_a_file(&file), "a file is no folder");
    }
}
