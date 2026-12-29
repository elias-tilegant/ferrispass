//! What FerrisPass remembers about the vaults that were made on this Mac: how
//! often the master password was typed, and whether the first entry still
//! gets its hint.
//!
//! Touch ID is offered for such a vault only on the fifth unlock with the
//! typed password. Whoever unlocks by finger from the first day forgets the
//! words. A vault that is not listed here is one somebody brought along. Its
//! password was known before, and Touch ID is offered at once.
//!
//! The file holds paths, counts and one switch, and nothing from inside a
//! vault. If it is gone or cannot be read, every vault counts as brought
//! along.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE_NAME: &str = "made-here.json";

/// So many typed unlocks come before the one that offers Touch ID.
const TYPED_BEFORE_TOUCH_ID: u32 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeHere {
    vaults: Vec<Record>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    path: PathBuf,
    typed_unlocks: u32,
    /// The hint next to the first entry was not shown yet.
    first_entry_hint: bool,
}

impl MadeHere {
    fn record(&self, vault: &Path) -> Option<&Record> {
        self.vaults.iter().find(|record| record.path == vault)
    }

    fn record_mut(&mut self, vault: &Path) -> Option<&mut Record> {
        self.vaults.iter_mut().find(|record| record.path == vault)
    }

    /// `vault` was made just now. An older one with its path is gone.
    pub fn add(&mut self, vault: PathBuf) {
        self.vaults.retain(|record| record.path != vault);
        self.vaults.push(Record {
            path: vault,
            typed_unlocks: 0,
            first_entry_hint: true,
        });
    }

    /// Nothing is remembered of `vault` any more. True if that is to be written
    /// down.
    #[must_use]
    pub fn forget(&mut self, vault: &Path) -> bool {
        let before = self.vaults.len();
        self.vaults.retain(|record| record.path != vault);
        self.vaults.len() < before
    }

    /// The master password of `vault` was typed, and it was right. True if
    /// that is to be written down.
    #[must_use]
    pub fn typed(&mut self, vault: &Path) -> bool {
        match self.record_mut(vault) {
            Some(record) if record.typed_unlocks < TYPED_BEFORE_TOUCH_ID => {
                record.typed_unlocks += 1;
                true
            }
            _ => false,
        }
    }

    /// Whether the lock screen of `vault` offers Touch ID.
    pub fn offers_touch_id(&self, vault: &Path) -> bool {
        self.record(vault)
            .is_none_or(|record| record.typed_unlocks >= TYPED_BEFORE_TOUCH_ID)
    }

    /// Whether the first entry of `vault` gets its hint.
    pub fn first_entry_hint(&self, vault: &Path) -> bool {
        self.record(vault)
            .is_some_and(|record| record.first_entry_hint)
    }

    /// The hint was read, or it no longer helps. True if that is to be
    /// written down.
    #[must_use]
    pub fn drop_first_entry_hint(&mut self, vault: &Path) -> bool {
        self.record_mut(vault)
            .is_some_and(|record| std::mem::take(&mut record.first_entry_hint))
    }

    pub fn load() -> Self {
        crate::sync::config::app_support_dir()
            .map(|folder| Self::load_from(&folder))
            .unwrap_or_default()
    }

    /// Without the vaults whose file is gone. One on a stick that is not
    /// plugged in stays.
    fn load_from(folder: &Path) -> Self {
        let mut here: Self = fs::read(folder.join(FILE_NAME))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        here.vaults.retain(|record| {
            record.path.starts_with("/Volumes") || record.path.try_exists().unwrap_or(true)
        });
        here
    }

    /// Whoever calls this goes on if it fails: at worst Touch ID is offered
    /// one unlock later.
    pub fn save(&self) -> io::Result<()> {
        let folder = crate::sync::config::app_support_dir().map_err(io::Error::other)?;
        self.save_to(&folder)
    }

    fn save_to(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let new = folder.join(format!("{FILE_NAME}.tmp"));
        let mut file = fs::File::create(&new)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        fs::rename(&new, folder.join(FILE_NAME))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_id_is_offered_on_the_fifth_typed_unlock() {
        let vault = Path::new("/a/Persönlich.kdbx");
        let mut here = MadeHere::default();
        here.add(vault.into());
        let mut offered = Vec::new();
        for _ in 0..7 {
            offered.push(here.offers_touch_id(vault));
            let _ = here.typed(vault);
        }
        assert_eq!(offered, [false, false, false, false, true, true, true]);
        assert!(!here.typed(vault), "there is nothing left to count");
    }

    #[test]
    fn a_vault_somebody_brought_along_is_offered_touch_id_at_once() {
        let vault = Path::new("/a/Alt.kdbx");
        let mut here = MadeHere::default();
        here.add("/a/Neu.kdbx".into());
        assert!(here.offers_touch_id(vault));
        assert!(!here.typed(vault));
        assert!(!here.first_entry_hint(vault));
    }

    #[test]
    fn the_hint_comes_once() {
        let vault = Path::new("/a/Persönlich.kdbx");
        let mut here = MadeHere::default();
        here.add(vault.into());
        assert!(here.first_entry_hint(vault));
        assert!(here.drop_first_entry_hint(vault));
        assert!(!here.first_entry_hint(vault));
        assert!(!here.drop_first_entry_hint(vault));
    }

    #[test]
    fn it_is_there_after_a_restart_as_long_as_the_vault_is() {
        let folder = tempfile::tempdir().unwrap();
        let vault = folder.path().join("Persönlich.kdbx");
        fs::write(&vault, "").unwrap();
        let stick = PathBuf::from("/Volumes/no such stick/a.kdbx");
        let mut here = MadeHere::default();
        for path in [&vault, &folder.path().join("gone.kdbx"), &stick] {
            here.add(path.clone());
            assert!(here.typed(path));
        }
        here.save_to(folder.path()).unwrap();
        let again = MadeHere::load_from(folder.path());
        let paths: Vec<_> = again.vaults.iter().map(|record| &record.path).collect();
        assert_eq!(paths, [&vault, &stick]);
        assert_eq!(again.record(&vault), here.record(&vault));

        // Made again under the same name, it counts from the beginning.
        let mut again = again;
        again.add(vault.clone());
        assert_eq!(again.record(&vault).unwrap().typed_unlocks, 0);
        assert_eq!(again.vaults.len(), 2);

        fs::write(folder.path().join(FILE_NAME), "no json").unwrap();
        assert_eq!(MadeHere::load_from(folder.path()), MadeHere::default());
    }
}
