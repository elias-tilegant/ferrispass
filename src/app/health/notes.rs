//! What FerrisPass keeps on this Mac about the page "Security" of a vault: the
//! notices that are hidden here only, the last day of somebody who leaves, and which
//! marks in a private vault count.
//!
//! The first two are for a vault other people read as well. A notice hidden for one
//! person is not hidden for the others, and a day in the vault would tell all
//! of them that somebody leaves.
//!
//! On macOS: `~/Library/Application Support/ferrispass/security/<hash>.json`,
//! one file for each vault that has something to keep, named like its sync
//! settings by a hash of its path. In it are ids of entries and a day, no
//! title, no name and nothing of a password. A file with nothing left in it
//! is deleted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultNotes {
    /// By the id of the entry, whether its notice is hidden on this Mac. An
    /// entry that is not here goes by what the vault says.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hidden: BTreeMap<String, bool>,
    /// The last day of somebody who leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_day: Option<NaiveDate>,
    /// The entries that the owner of a private vault in OneDrive has marked in it, by
    /// their ids. Another mark can be from somebody the file was shared with since,
    /// see `only_mine.rs`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub own_marks: BTreeSet<String>,
}

/// The file could not be read or written. The text names no path: it would
/// have the user's name in it.
#[derive(Debug, Error)]
#[error("the notes about the vault could not be kept on this Mac: {0}")]
pub struct NotesError(#[from] io::Error);

/// The notes about the vault at `vault`. None yet is no error, and neither is
/// a file that makes no sense: the next change writes a new one.
pub fn load(vault: &Path) -> Result<VaultNotes, NotesError> {
    load_from(&file_for(vault)?)
}

/// Writes the notes about the vault at `vault`, all or nothing.
pub fn save(vault: &Path, notes: &VaultNotes) -> Result<(), NotesError> {
    save_to(&file_for(vault)?, notes)
}

fn file_for(vault: &Path) -> io::Result<PathBuf> {
    let support = crate::sync::config::app_support_dir().map_err(io::Error::other)?;
    // The sync settings of the vault have the name of the hash.
    let named = crate::sync::config::config_path_for(vault).map_err(io::Error::other)?;
    let name = named.file_name().unwrap_or_default();
    Ok(support.join("security").join(name))
}

fn load_from(file: &Path) -> Result<VaultNotes, NotesError> {
    match fs::read(file) {
        Ok(text) => Ok(serde_json::from_slice(&text).unwrap_or_default()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(VaultNotes::default()),
        Err(error) => Err(error.into()),
    }
}

fn save_to(file: &Path, notes: &VaultNotes) -> Result<(), NotesError> {
    if *notes == VaultNotes::default() {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        };
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let text = serde_json::to_vec_pretty(notes).map_err(io::Error::other)?;
    let new = file.with_extension("json.tmp");
    let mut written = fs::File::create(&new)?;
    written.write_all(&text)?;
    written.sync_all()?;
    drop(written);
    fs::rename(&new, file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes() -> VaultNotes {
        VaultNotes {
            hidden: BTreeMap::from([("an-id".to_string(), true)]),
            last_day: NaiveDate::from_ymd_opt(2026, 11, 30),
            own_marks: BTreeSet::from(["another-id".to_string()]),
        }
    }

    #[test]
    fn what_is_kept_is_read_again() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("security").join("a.json");
        assert_eq!(load_from(&file).expect("none yet"), VaultNotes::default());
        save_to(&file, &notes()).expect("saved");
        assert_eq!(load_from(&file).expect("there"), notes());
        let text = fs::read_to_string(&file).expect("text");
        assert!(text.contains("2026-11-30"), "{text}");
    }

    #[test]
    fn notes_without_anything_leave_no_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("a.json");
        save_to(&file, &VaultNotes::default()).expect("nothing to write");
        save_to(&file, &notes()).expect("saved");
        save_to(&file, &VaultNotes::default()).expect("taken back");
        assert_eq!(fs::read_dir(folder.path()).expect("the folder").count(), 0);
    }

    #[test]
    fn a_broken_file_is_no_reason_to_stop() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("a.json");
        fs::write(&file, "{ not json").expect("written");
        assert_eq!(load_from(&file).expect("read"), VaultNotes::default());
        // A folder in the place of the file is one: nothing is written then.
        fs::remove_file(&file).expect("removed");
        fs::create_dir(&file).expect("a folder");
        assert!(load_from(&file).is_err());
        assert!(save_to(&file, &notes()).is_err());
    }

    #[test]
    fn two_vaults_have_two_files() {
        let file = |path: &str| file_for(Path::new(path)).expect("a file");
        assert_ne!(file("/a/one.kdbx"), file("/b/one.kdbx"));
        assert!(!file("/a/one.kdbx").to_string_lossy().contains("one"));
    }
}
