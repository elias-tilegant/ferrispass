//! The file of an unlocked vault after another program has written it.
//!
//! A save never replaces bytes the document doesn't know. To bring both sides
//! together somebody first has to read what is there now, and the merged save
//! then replaces exactly that. If the file changes once more in between, that
//! save finds other bytes and stops like any other.
//!
//! Nothing here writes, and nothing here is kept: whoever reads the file holds
//! a second decrypted copy of the vault until they drop it.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use keepass::config::DatabaseVersion;
use keepass::db::DatabaseOpenError;
use keepass::error::DatabaseKeyError;
use keepass::{Database, DatabaseKey};

use super::{
    DecodedDatabase, DiskRevision, SaveAbortHandle, SaveError, SavePayload, StorageState,
    VaultDocument, acquire_save_lock, acquire_target_lock, read_bounded_file,
};
use crate::custom_icon::CustomIcons;
use crate::keepass::limits::{self, LimitExceeded};
use crate::keepass::{SaveTrouble, repository};

/// What another program wrote, opened with the key of the document. Its icons
/// are decoded, so that a merge with it can be put in place on the main
/// thread.
pub(crate) struct ChangedFile {
    decoded: DecodedDatabase,
    revision: DiskRevision,
}

impl ChangedFile {
    pub(crate) fn database(&self) -> &Database {
        &self.decoded.database
    }

    /// One that nobody has read, for questions a test makes up.
    #[cfg(test)]
    pub(crate) fn made_up() -> Self {
        Self {
            decoded: DecodedDatabase::new(Database::new(), CustomIcons::default()),
            revision: DiskRevision::unknown(),
        }
    }
}

/// Why the file can't be merged with. The message goes where macOS's own
/// words go for a failed save, and has nothing in it from inside a vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Unmergeable {
    pub(crate) trouble: SaveTrouble,
    pub(crate) message: String,
}

impl From<SaveError> for Unmergeable {
    fn from(error: SaveError) -> Self {
        Self {
            trouble: error.trouble(),
            message: error.to_string(),
        }
    }
}

impl From<DatabaseOpenError> for Unmergeable {
    fn from(error: DatabaseOpenError) -> Self {
        let trouble = match &error {
            // KDBX 4 checks the key against the header, before the content.
            DatabaseOpenError::Key(DatabaseKeyError::IncorrectKey) => SaveTrouble::OtherKey,
            _ if limits::confirmation_required(&error).is_some() => SaveTrouble::CostQuestion,
            _ if let Some(limit) = limits::limit_exceeded(&error) => match limit {
                LimitExceeded::FileSize => SaveTrouble::FileTooLarge,
                LimitExceeded::Memory
                | LimitExceeded::Work
                | LimitExceeded::Iterations
                | LimitExceeded::Lanes
                | LimitExceeded::AesRounds => SaveTrouble::FileTooCostly,
                LimitExceeded::Contents => SaveTrouble::FileTooMuch,
                LimitExceeded::Depth => SaveTrouble::FileTooDeep,
            },
            // Also half of a file that a cloud folder is still writing.
            _ => SaveTrouble::NoVault,
        };
        Self {
            trouble,
            message: repository::open_error_text(&error),
        }
    }
}

impl StorageState {
    /// The bytes of the file, whoever wrote them.
    fn read_whatever_is_there(&self) -> Result<Vec<u8>, SaveError> {
        let _sidecar_lock = acquire_save_lock(&self.path)?;
        let _target_lock = acquire_target_lock(&self.path)?;
        read_bounded_file(&self.path)
    }
}

impl VaultDocument {
    /// Reads and decrypts the file as it is now, in the background: it waits
    /// for the locks of the file, runs the key derivation, and decodes the
    /// icons the document doesn't have. `abort` stops it before the next one.
    ///
    /// From then on the document knows no revision of its file any more. A
    /// save that isn't a merge with what is there finds the file changed, even
    /// if the merge was already written and only the document lacks it.
    pub(crate) fn changed_file_reader(
        &self,
        target_path: &Path,
        abort: &SaveAbortHandle,
    ) -> impl FnOnce() -> Result<ChangedFile, Unmergeable> + Send + 'static {
        let storage = Arc::clone(&self.storage);
        let key = self.database_key.clone();
        let known = self.known_icons();
        let target_path = target_path.to_path_buf();
        let abort = abort.clone();
        move || {
            let bytes = {
                let mut storage = storage.lock().map_err(|_| SaveError::StorageState)?;
                let state = storage.as_mut().ok_or(SaveError::StorageUnbound)?;
                state.revision = DiskRevision::unknown();
                let actual = fs::canonicalize(target_path).map_err(SaveError::ResolveTarget)?;
                if actual != state.path {
                    return Err(SaveError::TargetChanged {
                        expected: state.path.clone(),
                        actual,
                    }
                    .into());
                }
                state.read_whatever_is_there()?
            };
            Self::open_changed_file(&bytes, key, known, &abort)
        }
    }

    pub(in crate::keepass) fn open_changed_file(
        bytes: &[u8],
        key: DatabaseKey,
        known: CustomIcons,
        abort: &SaveAbortHandle,
    ) -> Result<ChangedFile, Unmergeable> {
        // Before the key derivation, and before a wrong key can hide it: a
        // merge into a format FerrisPass can't write would be lost work.
        if matches!(
            Database::get_version(&mut &*bytes),
            Ok(DatabaseVersion::KDB(_) | DatabaseVersion::KDB2(_) | DatabaseVersion::KDB3(_))
        ) {
            return Err(SaveError::UnwritableFormat.into());
        }
        let database = repository::parse_database_bytes(bytes, key)?;
        Ok(ChangedFile {
            decoded: DecodedDatabase::with_abort(database, known, abort)
                .ok_or(SaveError::Aborted)?,
            revision: DiskRevision::from_bytes(bytes),
        })
    }

    /// The decoded icons of both sides, which is where a merge has its own
    /// from.
    pub(crate) fn known_icons_with(&self, file: &ChangedFile) -> CustomIcons {
        self.known_icons().and(&file.decoded.icons)
    }

    /// A save of `merged` that replaces `over` and nothing else.
    pub(crate) fn save_payload_over(&self, merged: Database, over: &ChangedFile) -> SavePayload {
        SavePayload {
            over: Some(over.revision.clone()),
            ..self.save_payload_for_database(merged)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::damaged_files;
    use keepass::error::LimitError;

    /// A limit says what somebody can change in the file. "Damaged" is only
    /// what nobody can read.
    #[test]
    fn a_limit_is_no_damage() {
        let trouble = |limit: LimitExceeded| {
            let error = DatabaseOpenError::Io(limit.into());
            Unmergeable::from(error).trouble
        };
        for (limit, expected) in [
            (LimitExceeded::FileSize, SaveTrouble::FileTooLarge),
            (LimitExceeded::Memory, SaveTrouble::FileTooCostly),
            (LimitExceeded::Work, SaveTrouble::FileTooCostly),
            (LimitExceeded::Iterations, SaveTrouble::FileTooCostly),
            (LimitExceeded::Lanes, SaveTrouble::FileTooCostly),
            (LimitExceeded::AesRounds, SaveTrouble::FileTooCostly),
        ] {
            assert_eq!(trouble(limit), expected, "{limit:?}");
        }
        for (limit, expected) in [
            (LimitError::TooLarge, SaveTrouble::FileTooMuch),
            (LimitError::TooDeep, SaveTrouble::FileTooDeep),
        ] {
            let trouble = Unmergeable::from(DatabaseOpenError::Limit(limit)).trouble;
            assert_eq!(trouble, expected, "{limit:?}");
        }
        let damaged = Unmergeable::from(DatabaseOpenError::UnexpectedEof);
        assert_eq!(damaged.trouble, SaveTrouble::NoVault);
    }

    /// The library can quote the text it stumbled over.
    #[test]
    fn a_message_has_nothing_from_inside_a_vault() {
        let file = damaged_files::file_with_an_unreadable_color("a word from inside");
        let key = DatabaseKey::new().with_password(damaged_files::PASSWORD);
        let error = repository::parse_database_bytes(&file, key).expect_err("a damaged file");
        assert!(error.to_string().contains("a word from inside"));
        let damaged = Unmergeable::from(error);
        assert_eq!(damaged.trouble, SaveTrouble::NoVault);
        assert!(!damaged.message.contains("a word from inside"));
    }
}
