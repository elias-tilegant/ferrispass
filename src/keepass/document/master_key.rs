//! A new master password for a vault that is open.
//!
//! The vault keeps the key it was opened with until the file has the new one.
//! Whoever writes the file takes the new key along in the payload, and only a
//! write that has replaced the file hands it to the document. So the document
//! always has the key of the file, also after a write that failed.
//!
//! The key file stays what it was. The unlock screen suggests the key file it
//! finds next to the vault, so a vault that has lost or changed its own would
//! be refused there with the right password.

use chrono::NaiveDateTime;
use keepass::db::DatabaseOpenError;
use keepass::error::DatabaseKeyError;

use super::*;
use crate::keepass::repository::parse_database_bytes;

/// The key the vault's file gets with its next save.
#[derive(Clone)]
pub(crate) struct NewKey {
    key: DatabaseKey,
    /// What the file says about when its key was changed.
    changed: NaiveDateTime,
    number: KeyNumber,
}

/// Which key it is since the vault was unlocked, counted from the one it was
/// unlocked with. Says nothing about the key itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct KeyNumber(u32);

impl NewKey {
    /// Notes in `database` when the key was changed, as the file has it with
    /// [`SavePayload::with_key`].
    pub(crate) fn is_noted_in(&self, database: &mut Database) {
        database.meta.master_key_changed = Some(self.changed);
    }
}

impl fmt::Debug for NewKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("NewKey").finish_non_exhaustive()
    }
}

impl VaultDocument {
    /// For a vault that was opened with its key file alone.
    pub(crate) fn opened_without_password(mut self, without: bool) -> Self {
        self.has_password = !without;
        self
    }

    /// Whether the vault has a master password. One that opens with its key
    /// file alone has none, and there is none to ask for.
    pub fn has_password(&self) -> bool {
        self.has_password
    }

    /// Whether `password` is the master password of this vault, together with
    /// the key file it was opened with. Compares the key only, so the answer
    /// is there at once. For a vault without a password that is no password.
    pub fn is_opened_by(&self, password: &str) -> bool {
        if password.is_empty() || !self.has_password {
            return password.is_empty() && !self.has_password;
        }
        self.database_key.clone().with_password(password) == self.database_key
    }

    /// The key of this vault with another password, which must not be empty:
    /// FerrisPass takes an empty field for no password at all.
    pub(crate) fn key_with(&self, password: &str) -> DatabaseKey {
        debug_assert!(!password.is_empty());
        self.database_key.clone().with_password(password)
    }

    /// `password` as the new master password, from now on.
    pub(crate) fn new_key(&self, password: &str) -> NewKey {
        NewKey {
            key: self.key_with(password),
            changed: keepass::db::Times::now(),
            number: KeyNumber(self.key_number.0 + 1),
        }
    }

    /// The file has `new` now. The key from before stays until
    /// [`Self::the_cloud_has`] a file with the new one, if there is a cloud
    /// copy: somebody may have changed that copy meanwhile, and it still opens
    /// with the old key alone. A sync can have been faster and brought it there
    /// already.
    pub(crate) fn take_key(&mut self, new: NewKey, has_cloud_copy: bool) {
        new.is_noted_in(&mut self.database);
        let before = std::mem::replace(&mut self.database_key, new.key);
        if has_cloud_copy && self.cloud_key < new.number {
            self.former_keys.push((self.key_number, before));
        }
        self.key_number = new.number;
        self.has_password = true;
        // A merge that was worked out before has the old date in it, and does
        // not know that the other copy needs the new key.
        self.refresh_snapshot();
    }

    /// The vault is tied to a file that `key` has opened, and that gets the
    /// key of this vault with the next sync. Until then both are good for it.
    pub(crate) fn the_file_there_has(&mut self, key: DatabaseKey) {
        self.key_there = (key != self.database_key).then_some(key);
    }

    /// The keys the cloud copy may have, the likeliest first.
    pub(crate) fn keys_of_the_cloud_copy(&self) -> Vec<DatabaseKey> {
        let former = self.former_keys.iter().rev().map(|(_, key)| key);
        std::iter::once(&self.database_key)
            .chain(former)
            .chain(&self.key_there)
            .cloned()
            .collect()
    }

    /// Which of the vault's keys it has now. Not always that of the file: a
    /// save tells the vault only after it has written. What goes to the cloud
    /// takes the number along that [`PublishedBytes`] came with.
    #[cfg(test)]
    pub(crate) fn key_number(&self) -> KeyNumber {
        self.key_number
    }

    /// The cloud has a file with this key, or one that came after it. The keys
    /// before it have done their work then, also if the vault was saved again
    /// meanwhile. They must not stay: whoever knows an old password could
    /// otherwise still bring changes in.
    pub(crate) fn the_cloud_has(&mut self, sent: KeyNumber) {
        self.cloud_key = self.cloud_key.max(sent);
        self.copy_has_its_own_key = false;
        self.former_keys.retain(|(number, _)| *number >= sent);
        self.key_there = None;
    }

    /// Whether one of the keys opened the cloud copy. If none did, the old
    /// ones stay all the same: somebody may have put an older file there, and
    /// the one from before can come back.
    pub(crate) fn note_copy_opened(&mut self, opened: bool) {
        self.copy_has_its_own_key = !opened;
    }

    /// Whether the copy in the cloud may still have a key from before the
    /// vault's own.
    pub(crate) fn the_cloud_may_have_an_old_key(&self) -> bool {
        let has_another = !self.former_keys.is_empty() || self.key_there.is_some();
        has_another && !self.copy_has_its_own_key
    }

    /// Whether `revision` is the vault's file as it is now. Not while a save
    /// runs, which holds the lock for as long as it takes and makes the file
    /// another one.
    pub(crate) fn is_the_file(&self, revision: &str) -> bool {
        self.storage.try_lock().is_ok_and(|storage| {
            storage
                .as_ref()
                .is_some_and(|state| state.revision.name() == revision)
        })
    }

    /// The copy is no longer one of this vault, and nothing is known about the
    /// next one.
    pub(crate) fn forget_former_keys(&mut self) {
        self.former_keys.clear();
        self.key_there = None;
        self.cloud_key = KeyNumber::default();
        self.copy_has_its_own_key = false;
    }

    #[cfg(test)]
    pub(crate) fn former_key_count(&self) -> usize {
        self.former_keys.len()
    }
}

/// Opens a cloud copy with the first of `keys` that fits, and says which one
/// that was. The error is that of the first.
pub(crate) fn open_with_one_of(
    bytes: &[u8],
    keys: Vec<DatabaseKey>,
) -> Result<(Database, usize), DatabaseOpenError> {
    let mut first_error = None;
    for (at, key) in keys.into_iter().enumerate() {
        match parse_database_bytes(bytes, key) {
            Ok(database) => return Ok((database, at)),
            Err(error) => {
                // Only a wrong key makes it worth trying the next one. The
                // rest is about the file, and each try takes as long as an
                // unlock.
                let wrong_key = is_wrong_key(&error);
                first_error.get_or_insert(error);
                if !wrong_key {
                    break;
                }
            }
        }
    }
    Err(first_error.unwrap_or(DatabaseOpenError::Key(DatabaseKeyError::EmptyKey)))
}

/// Whether the file did not open because the key does not fit. A damaged file
/// has other errors in every format: nobody finds a password that opens it.
pub(crate) fn is_wrong_key(error: &DatabaseOpenError) -> bool {
    matches!(error, DatabaseOpenError::Key(_))
}

impl SavePayload {
    /// The same save, with `new` as the key of the file.
    pub(crate) fn with_key(mut self, new: &NewKey) -> Self {
        new.is_noted_in(&mut self.database);
        self.database_key = new.key.clone();
        self.key_number = new.number;
        self.must_open = true;
        self
    }
}

/// Whether the vault in `bytes` opens with `key`. For the first file with a
/// new key: if it did not, nobody would find out before the next unlock.
pub(super) fn check_it_opens(bytes: &[u8], key: DatabaseKey) -> Result<(), SaveError> {
    match parse_database_bytes(bytes, key) {
        Ok(_) => Ok(()),
        Err(_) => Err(SaveError::DoesNotOpen),
    }
}

#[cfg(test)]
mod tests;
