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

    /// The copy on this Mac of a vault that has its place at one of `known`.
    /// One that is open counts without its file as well.
    pub fn copy_among(&self, known: &[PathBuf]) -> Option<PathBuf> {
        let is_here = |copy: &&PathBuf| copy.exists() || self.open.contains(&spelled(copy));
        known.iter().find(is_here).cloned()
    }

    /// Where the vault `file` is fetched to, if [`Self::copy_among`] has found
    /// no copy of it. If one was in `folder`, its place there still belongs to
    /// the vault. Any other place stays as it is: the disk with the copy may
    /// only be unplugged.
    pub fn place_to_fetch(&self, known: &[PathBuf], folder: &Path, file: &Path) -> PathBuf {
        let is_its_own = |copy: &&PathBuf| copy.parent() == Some(folder) && !is_taken(copy);
        let own = known.iter().find(is_its_own).cloned();
        own.unwrap_or_else(|| self.free_name(folder, file))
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
    // A folder can be reached through a link as well. If it is gone, the
    // nearest one that is there says where it would be.
    let place = file.ancestors().skip(1).find_map(|folder| {
        let rest = file.strip_prefix(folder).ok()?;
        Some(fs::canonicalize(folder).ok()?.join(rest))
    });
    same_letters(&place.as_deref().unwrap_or(file).to_string_lossy())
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
            // APFS takes these for one file as well.
            ("Straße", "Strasse"),
            ("\u{fb01}n", "fin"),
            ("İzmir", "I\u{307}ZMIR"),
        ] {
            assert!(same(a, b), "{a}");
        }
        for (a, b) in [("Müller", "Muller"), ("Haus", "Haus 2"), ("É", "È")] {
            assert!(!same(a, b), "{a}");
        }
    }

    #[test]
    fn only_the_folder_for_copies_gets_a_copy_back() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        let known = [PathBuf::from("/nonexistent/Haus.kdbx"), at("Früher.kdbx")];
        let places = Places::default();
        let fetched_to = |known: &[PathBuf]| {
            assert_eq!(places.copy_among(known), None);
            places.place_to_fetch(known, folder.path(), Path::new("Haus.kdbx"))
        };
        assert_eq!(fetched_to(&known), at("Früher.kdbx"));
        assert_eq!(fetched_to(&known[..1]), at("Haus.kdbx"));
        // Something else is there by now, here a link that leads nowhere.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/nonexistent/x", at("Früher.kdbx")).unwrap();
            assert_eq!(fetched_to(&known), at("Haus.kdbx"));
        }
        fs::write(at("Haus.kdbx"), "a copy").unwrap();
        let there = [at("Haus.kdbx")];
        assert_eq!(
            places.copy_among(&there).as_deref(),
            Some(there[0].as_path())
        );
    }

    /// The folder is gone together with the file. Both can come back.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_gone_is_found_through_a_link_as_well() {
        let folder = tempfile::tempdir().unwrap();
        let [real, link] = ["real", "link"].map(|name| folder.path().join(name));
        fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let places = Places::beside(&[real.join("Weg/Unten/Haus.kdbx")]);
        let is_free = |file: &str| places.is_free(&link.join(file));
        assert_eq!(is_free("Weg/Unten/Haus.kdbx"), Err(CreateError::IsOpen));
        assert_eq!(is_free("Weg/Haus.kdbx"), Ok(()));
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
