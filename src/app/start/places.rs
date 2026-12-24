//! Which file a new vault may have on this Mac or in iCloud Drive, whoever
//! puts it there: one that is made, one that is joined, and the copy on this
//! Mac of one in iCloud Drive.
//!
//! No file has to be there for a place to be taken. A vault that is unlocked
//! brings its file back with the next save. One that is connected finds its
//! connection by its place, so a new vault there would be brought together
//! with what belongs to the other one.

use std::fs;
use std::path::{Path, PathBuf};

use crate::keepass::create::{CreateError, is_taken};
use crate::sync::config::{self, SyncProvider};

/// The places that belong to a vault, with or without a file.
#[derive(Clone, Debug, Default)]
pub(crate) struct Places {
    open: Vec<String>,
    connected: Vec<String>,
}

impl Places {
    /// `open` are the files of the vaults that are unlocked, or that something
    /// is still saved to. The connected ones are read from the disk.
    ///
    /// A vault in iCloud Drive holds its place there and the one of its copy
    /// on this Mac, whether it is open or not. After it was moved there it
    /// still holds the old place, until the next sync has noted the new one:
    /// macOS looks there first and would take a new vault for it.
    pub fn beside(open: &[PathBuf]) -> Self {
        let mut connected = Vec::new();
        for vault in config::on_record() {
            connected.push(spelled(&vault.local_path));
            if vault.provider == SyncProvider::ICloudDrive {
                connected.push(spelled(Path::new(&vault.remote_url)));
            }
        }
        Self {
            open: open.iter().map(|file| spelled(file)).collect(),
            connected,
        }
    }

    /// Whether `file` can be a new vault, or why not. That a vault is open
    /// comes first: its file may be there or not, and that can change.
    pub fn is_free(&self, file: &Path) -> Result<(), CreateError> {
        let place = spelled(file);
        if self.open.contains(&place) {
            Err(CreateError::IsOpen)
        } else if is_taken(file) {
            Err(CreateError::NameTaken)
        } else if self.connected.contains(&place) || config::is_on_record(file) {
            Err(CreateError::FileMissing)
        } else {
            Ok(())
        }
    }

    /// A free place in `folder`, with the name of `file` or a number after it.
    pub fn free_name(&self, folder: &Path, file: &Path) -> PathBuf {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        (1..)
            .map(|n| match n {
                1 => folder.join(format!("{name}.kdbx")),
                n => folder.join(format!("{name} {n}.kdbx")),
            })
            .find(|path| self.is_free(path).is_ok())
            .expect("there are more numbers than files")
    }
}

/// The same for every way to write the path of one file.
fn spelled(file: &Path) -> String {
    // A folder can be reached through a link as well.
    let folder = file
        .parent()
        .and_then(|folder| fs::canonicalize(folder).ok());
    let file = match (folder, file.file_name()) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => file.to_path_buf(),
    };
    same_letters(&file.to_string_lossy())
}

/// The same for two names that macOS takes for one: it does not tell capital
/// from small letters, nor an "ü" from a "u" with two dots after it. Where it
/// is stricter than this, a free name is passed over and nothing is lost.
pub(crate) fn same_letters(name: &str) -> String {
    let apart = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let large = apart.normalize(name).to_lowercase().to_uppercase();
    apart.normalize(&large).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_has_many_spellings() {
        let same = |a: &str, b: &str| same_letters(a) == same_letters(b);
        for (a, b) in [
            ("Persönlich", "PERSO\u{308}NLICH"),
            ("Ångström", "\u{212b}ngstro\u{308}m"),
            ("ΟΔΟΣ", "οδος"),
            ("Straße", "STRA\u{1e9e}E"),
            ("İzmir", "I\u{307}ZMIR"),
        ] {
            assert!(same(a, b), "{a}");
        }
        for (a, b) in [("Müller", "Muller"), ("Haus", "Haus 2"), ("É", "È")] {
            assert!(!same(a, b), "{a}");
        }
    }

    #[test]
    fn an_open_vault_keeps_its_place() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        // On macOS the folder for temporary files is reached in two ways.
        let open = [folder.path().canonicalize().unwrap().join("Haus.kdbx")];
        let places = Places::beside(&open);
        let taken = Err(CreateError::IsOpen);
        assert_eq!(places.is_free(&at("Haus.kdbx")), taken);
        assert_eq!(places.is_free(&at("HAUS.kdbx")), taken);
        assert_eq!(places.is_free(&at("Garten.kdbx")), Ok(()));
        assert_eq!(places.is_free(Path::new("/nonexistent/Haus.kdbx")), Ok(()));
        // With its file it is still an open vault, and not only a file.
        fs::write(at("Haus.kdbx"), "the open one").unwrap();
        assert_eq!(places.is_free(&at("Haus.kdbx")), taken);

        fs::write(at("Haus 2.kdbx"), "another one").unwrap();
        assert_eq!(
            places.free_name(folder.path(), Path::new("/a/haus.kdbx")),
            at("haus 3.kdbx")
        );
        let nothing = Places::default();
        assert_eq!(
            nothing.is_free(&at("Haus 2.kdbx")),
            Err(CreateError::NameTaken)
        );
    }
}
