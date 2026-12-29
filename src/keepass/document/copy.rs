//! The vault as it is in memory, for a file that is not its own.
//!
//! Where another program has put something else in the place of the vault's
//! file, or no save gets through, this is how the changes leave memory without
//! anybody writing them down. The copy is a vault of its own, with the same
//! key and the same costs to open it, and it is only given to whoever has
//! opened it once with that key.
//!
//! It is no save. The document keeps what it is bound to, and every change that
//! was not in the vault's file before is still not in it.

use super::*;

/// The vault with everything in it, on its way into a file of its own. There is
/// no `Debug`: every password is in here.
pub struct VaultCopy {
    database: Database,
    key: DatabaseKey,
}

impl VaultDocument {
    /// Everything that is in the vault now. This waits for no save that runs:
    /// it can take minutes on a disk that is gone, and that is when a copy is
    /// asked for.
    pub fn copy(&self) -> VaultCopy {
        self.assert_nothing_slipped_by();
        let mut database = self.database.clone();
        if !self.unsaved.is_empty() {
            // What waits for an edit to be given up is not for a file.
            database.prune_unused_custom_icons();
        }
        VaultCopy {
            database,
            key: self.database_key.clone(),
        }
    }
}

impl VaultCopy {
    /// The bytes of the file. They are encrypted, and have been opened once.
    ///
    /// Takes about as long as two unlocks, so it belongs on a background
    /// thread. Neither half can be stopped in the middle, so `is_stopped` is
    /// asked between them: after a lock the vault is not decrypted once more.
    /// `None` then.
    pub(crate) fn encrypted(
        self,
        is_stopped: impl Fn() -> bool,
    ) -> Result<Option<Vec<u8>>, SaveError> {
        self.encrypted_and(master_key::check_it_opens, is_stopped)
    }

    fn encrypted_and(
        self,
        check_it_opens: impl FnOnce(&[u8], DatabaseKey) -> Result<(), SaveError>,
        is_stopped: impl Fn() -> bool,
    ) -> Result<Option<Vec<u8>>, SaveError> {
        let Self { database, key } = self;
        let mut bytes = Vec::new();
        database
            .save(&mut bytes, key.clone())
            .map_err(encode_error)?;
        drop(database);
        if is_stopped() {
            return Ok(None);
        }
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > crate::keepass::limits::MAX_KDBX_BYTES {
            return Err(SaveError::TooLarge);
        }
        check_it_opens(&bytes, key)?;
        Ok(Some(bytes))
    }
}

/// Whether `place` is where the vault at `own` has its file, or had it, however
/// either of the two is written. Most disks take "Bank" and "bank" for the same
/// name, and an "ü" for a "u" with two dots after it. Where a disk is stricter
/// than this, a free place is refused and nothing is lost.
pub(crate) fn is_the_same_place(place: &Path, own: &Path) -> bool {
    let whole = |path: &Path| {
        let path = canonical_target_path(path).unwrap_or_else(|_| path.to_path_buf());
        let apart = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
        let small = path.to_string_lossy().to_lowercase();
        apart.normalize(&small).into_owned()
    };
    whole(place) == whole(own)
}

#[cfg(test)]
mod tests;
