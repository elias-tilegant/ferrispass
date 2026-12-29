//! The file another program has written: read once, and deleted if somebody
//! wants that.
//!
//! All passwords are in it for anybody to read. There is no copy of it and no
//! temporary file, and the memory it was read into is wiped.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

use super::exports::{Export, MAX_BYTES, Unreadable, read};
use crate::keepass::contents_of;

#[cfg(test)]
mod tests;

/// The file that was read, not what was in it.
#[derive(Clone, Debug)]
pub struct ExportFile {
    path: PathBuf,
    seen: Seen,
}

/// By which a file is taken for the one that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    device: u64,
    number: u64,
    size: u64,
    changed: (i64, i64),
}

impl Seen {
    fn of(about: &Metadata) -> Self {
        Self {
            device: about.dev(),
            number: about.ino(),
            size: about.size(),
            changed: (about.mtime(), about.mtime_nsec()),
        }
    }
}

/// What came of deleting the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deletion {
    Done,
    /// Somebody was faster, or has moved it.
    Gone,
    /// It is another file by now, and nobody has read that one.
    Changed,
    Refused,
}

/// Reads the file somebody chose. It can be on a slow disk or still in the
/// cloud, so this belongs on a background thread.
pub fn open(path: &Path, now: NaiveDateTime) -> Result<(ExportFile, Export), Unreadable> {
    let (file, contents) = contents(path).map_err(|_| Unreadable::OutOfReach)?;
    Ok((file, read(&contents, now)?))
}

fn contents(path: &Path) -> io::Result<(ExportFile, zeroize::Zeroizing<Vec<u8>>)> {
    // A link is only a way to the file. Deleting the link would leave the
    // passwords where they are.
    let path = fs::canonicalize(path)?;
    let mut file = fs::File::options();
    // Opening a pipe waits for somebody who writes into it. For a file this
    // changes nothing.
    file.read(true).custom_flags(libc::O_NONBLOCK);
    let file = file.open(&path)?;
    let about = file.metadata()?;
    if !about.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let seen = Seen::of(&about);
    let contents = contents_of(file, MAX_BYTES)?;
    Ok((ExportFile { path, seen }, contents))
}

impl ExportFile {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Deletes the file at once, not by way of the Trash of macOS, and only if
    /// it is still the one that was read.
    pub fn delete(&self) -> Deletion {
        let done = match fs::symlink_metadata(&self.path) {
            Ok(about) if Seen::of(&about) != self.seen => return Deletion::Changed,
            Ok(_) => fs::remove_file(&self.path),
            Err(error) => Err(error),
        };
        match done {
            Ok(()) => Deletion::Done,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Deletion::Gone,
            Err(_) => Deletion::Refused,
        }
    }
}
