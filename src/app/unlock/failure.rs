//! Why a vault did not open, as the unlock screen has to tell it apart.
//!
//! [`UnlockFailure`] says what happened and nothing else: it carries no
//! path, no text of a library and nothing of what was typed. The words are
//! the lock screen's (`ui::vm::lock`), so that the same failure reads the
//! same whether a password or Touch ID ran into it.

use std::io::{ErrorKind, Read as _};
use std::path::Path;

use keepass::db::DatabaseOpenError;
use keepass::error::{DatabaseKeyError, LimitError};

use crate::keepass::limits::{self, KdfCost, LimitExceeded};

/// Why the vault on the unlock screen is still locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockFailure {
    /// Unlock was pressed with neither a password nor a key file.
    NothingEntered,
    /// The typed password does not fit, or the start of the file is damaged:
    /// the password is checked against that, so nothing here can tell the two
    /// apart. `key_file`: a key file was part of the attempt, and may be what
    /// does not fit.
    WrongPassword { key_file: bool },
    /// Touch ID gave the saved password, and it no longer fits.
    SavedPassword,
    /// The password fits the file, but the vault waits in memory with unsaved
    /// changes and another password.
    OnlyTheFile,
    /// The key fits the vault that waited in memory, and its changes went into
    /// the file while the key was checked. It is no longer in memory, and the
    /// same key opens the file now.
    SavedMeanwhile,
    /// The key file could not be read, or is none.
    KeyFile,
    /// The vault's file is not where it was.
    FileMissing,
    /// macOS does not let FerrisPass read the file.
    NotAllowed,
    /// The file ends too early.
    Incomplete,
    /// The file is damaged. If it got as far as the password, that one fits.
    Damaged,
    /// A KeePass format FerrisPass does not read.
    Format,
    /// The file is no KeePass file.
    NotAVault,
    /// Unlocking takes longer than FerrisPass accepts on its own. The
    /// screen asks; this is no error.
    CostQuestion,
    /// The file asks for more than FerrisPass ever gives.
    Limit(LimitExceeded),
    /// The file could not be read for another reason.
    Unreadable,
}

impl UnlockFailure {
    /// What `error` means for the vault at `vault`, opened with `keyfile`.
    ///
    /// The library reports a missing key file and a missing vault with the
    /// same error, so this looks at the disk to tell them apart. Call it in
    /// the background, where the vault was opened.
    pub fn of(error: &DatabaseOpenError, vault: &Path, keyfile: Option<&Path>) -> Self {
        // Not for a password that does not fit: only for an error reading a
        // file, and only while the vault itself is there.
        let key_file_unreadable =
            || keyfile.is_some_and(|keyfile| !can_be_read(keyfile)) && can_be_read(vault);
        match error {
            DatabaseOpenError::Key(
                DatabaseKeyError::Io(_)
                | DatabaseKeyError::Xml(_)
                | DatabaseKeyError::InvalidKeyFile,
            ) => Self::KeyFile,
            DatabaseOpenError::Key(_) => Self::WrongPassword {
                key_file: keyfile.is_some(),
            },
            // All of these come from the header, or after the password was
            // right.
            DatabaseOpenError::Cryptography(_) | DatabaseOpenError::Format(_) => Self::Damaged,
            // FerrisPass reads KDBX 3. What it does not read is the format
            // from before KeePass 2, and a version that does not parse.
            DatabaseOpenError::UnsupportedVersion | DatabaseOpenError::VersionParse(_) => {
                Self::Format
            }
            DatabaseOpenError::UnexpectedEof => Self::Incomplete,
            _ if let Some(limit) = limits::limit_exceeded(error) => Self::Limit(limit),
            _ if limits::confirmation_required(error).is_some() => Self::CostQuestion,
            DatabaseOpenError::Io(io) => match io.kind() {
                ErrorKind::InvalidData => Self::NotAVault,
                _ if key_file_unreadable() => Self::KeyFile,
                ErrorKind::NotFound => Self::FileMissing,
                ErrorKind::PermissionDenied => Self::NotAllowed,
                ErrorKind::UnexpectedEof => Self::Incomplete,
                _ => Self::Unreadable,
            },
            // The limits above.
            DatabaseOpenError::Limit(LimitError::TooLarge | LimitError::TooDeep) => {
                Self::Unreadable
            }
        }
    }

    /// A password someone typed did not fit. Counts towards the hint after
    /// several of them, and shakes the field.
    pub fn is_wrong_password(self) -> bool {
        matches!(self, Self::WrongPassword { .. })
    }

    /// What was typed or chosen does not fit, or a cost has to be allowed
    /// first. Everything else is about the file.
    pub(super) fn is_about_the_key(self) -> bool {
        matches!(
            self,
            Self::WrongPassword { .. } | Self::KeyFile | Self::CostQuestion
        )
    }

    /// FerrisPass does not open this file, whatever password comes with it,
    /// for as long as the file stays as it is.
    pub fn is_about_the_vault(self) -> bool {
        matches!(self, Self::Format | Self::NotAVault | Self::Limit(_))
    }
}

/// Whether there is a file at `path` and macOS lets FerrisPass read it. It
/// also opens a folder, and only reading from it fails.
fn can_be_read(path: &Path) -> bool {
    std::fs::File::open(path)
        .and_then(|mut file| file.read(&mut [0]))
        .is_ok()
}

/// What a vault that did not open leaves for the foreground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub failure: UnlockFailure,
    /// The cost to ask about, when the vault would open once it is allowed.
    pub cost: Option<KdfCost>,
}

impl From<UnlockFailure> for Refusal {
    fn from(failure: UnlockFailure) -> Self {
        Self {
            failure,
            cost: None,
        }
    }
}

impl Refusal {
    /// Looks at the disk like [`UnlockFailure::of`]: call it in the
    /// background.
    pub fn of(error: &DatabaseOpenError, vault: &Path, keyfile: Option<&Path>) -> Self {
        Self {
            failure: UnlockFailure::of(error, vault, keyfile),
            cost: limits::confirmation_required(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Error;

    fn of(error: DatabaseOpenError) -> UnlockFailure {
        UnlockFailure::of(&error, Path::new("/nowhere/vault.kdbx"), None)
    }

    fn io(kind: ErrorKind) -> DatabaseOpenError {
        DatabaseOpenError::Io(Error::from(kind))
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_a_wrong_password() {
        assert_eq!(
            of(DatabaseOpenError::UnexpectedEof),
            UnlockFailure::Incomplete
        );
        assert_eq!(
            of(DatabaseOpenError::UnsupportedVersion),
            UnlockFailure::Format
        );
        assert_eq!(of(io(ErrorKind::NotFound)), UnlockFailure::FileMissing);
        assert_eq!(
            of(io(ErrorKind::PermissionDenied)),
            UnlockFailure::NotAllowed
        );
        assert_eq!(of(io(ErrorKind::InvalidData)), UnlockFailure::NotAVault);
        assert_eq!(of(io(ErrorKind::TimedOut)), UnlockFailure::Unreadable);
    }

    /// Typing the password once more is no help here.
    #[test]
    fn a_damaged_file_is_not_a_wrong_password() {
        // A header with a field that does not exist.
        let file = b"\x03\xd9\xa2\x9a\x67\xfb\x4b\xb5\0\0\x04\0\xff\0\0\0\0";
        let key = keepass::DatabaseKey::new().with_password("test");
        let error = keepass::Database::parse(file, key).expect_err("no vault");
        assert!(matches!(error, DatabaseOpenError::Format(_)), "{error:?}");
        assert_eq!(of(error), UnlockFailure::Damaged);
    }

    /// Restoring a backup would not help, and neither would the password.
    #[test]
    fn a_vault_that_is_too_large_is_not_damaged() {
        for (limit, expected) in [
            (LimitError::TooLarge, LimitExceeded::Contents),
            (LimitError::TooDeep, LimitExceeded::Depth),
        ] {
            let failure = of(DatabaseOpenError::Limit(limit));
            assert_eq!(failure, UnlockFailure::Limit(expected));
            assert!(failure.is_about_the_vault());
        }
    }

    /// The library reports both missing files with one error. With the vault
    /// in place, it is the key file.
    #[test]
    fn a_missing_key_file_is_not_a_missing_vault() {
        let dir = tempfile::tempdir().expect("a folder");
        let vault = dir.path().join("vault.kdbx");
        let keyfile = dir.path().join("vault.keyx");
        let missing = io(ErrorKind::NotFound);
        assert_eq!(
            UnlockFailure::of(&missing, &vault, Some(&keyfile)),
            UnlockFailure::FileMissing,
            "neither file is there"
        );
        std::fs::write(&vault, b"x").expect("write the vault");
        assert_eq!(
            UnlockFailure::of(&missing, &vault, Some(&keyfile)),
            UnlockFailure::KeyFile
        );
        assert_eq!(
            UnlockFailure::of(&missing, &vault, None),
            UnlockFailure::FileMissing,
            "without a key file it can only be the vault"
        );
    }

    /// macOS opens a folder like a file and fails to read from it.
    #[test]
    fn a_folder_is_no_key_file() {
        let dir = tempfile::tempdir().expect("a folder");
        let vault = dir.path().join("vault.kdbx");
        std::fs::write(&vault, b"x").expect("write the vault");
        let error = std::fs::read(dir.path()).expect_err("a folder");
        assert_eq!(
            UnlockFailure::of(&error.into(), &vault, Some(dir.path())),
            UnlockFailure::KeyFile
        );
    }

    /// The wrong password against a real file, with and without a key file
    /// in the attempt.
    #[test]
    fn a_password_that_does_not_fit_says_whether_a_key_file_was_used() {
        use crate::keepass::KeePassRepository;
        use keepass::config::{DatabaseConfig, KdfConfig};
        use keepass::{Database, DatabaseKey};
        let dir = tempfile::tempdir().expect("a folder");
        let vault = dir.path().join("vault.kdbx");
        let keyfile = dir.path().join("vault.key");
        std::fs::write(&keyfile, [7u8; 32]).expect("write the key file");
        let database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..DatabaseConfig::default()
        });
        database
            .save(
                &mut std::fs::File::create(&vault).expect("create the vault"),
                DatabaseKey::new().with_password("right"),
            )
            .expect("write the vault");
        for keyfile in [None, Some(keyfile.as_path())] {
            let error =
                KeePassRepository::open(&vault, "wrong", keyfile).expect_err("a wrong password");
            let failure = UnlockFailure::of(&error, &vault, keyfile);
            assert_eq!(
                failure,
                UnlockFailure::WrongPassword {
                    key_file: keyfile.is_some()
                }
            );
            assert!(failure.is_wrong_password());
        }
    }

    #[test]
    fn a_cost_question_and_a_limit_are_told_apart() {
        let cost = limits::KdfCost {
            variant: limits::Argon2Variant::Argon2id,
            memory: 1024 * 1024 * 1024,
            iterations: 40,
            parallelism: 4,
        };
        let question = DatabaseOpenError::Io(Error::new(
            ErrorKind::InvalidData,
            limits::KdfConfirmationRequired(cost),
        ));
        assert_eq!(of(question), UnlockFailure::CostQuestion);
        for limit in [
            LimitExceeded::FileSize,
            LimitExceeded::Memory,
            LimitExceeded::Work,
            LimitExceeded::Iterations,
            LimitExceeded::Lanes,
            LimitExceeded::AesRounds,
        ] {
            let error = DatabaseOpenError::Io(limit.into());
            assert_eq!(of(error), UnlockFailure::Limit(limit));
        }
    }

    /// The failure ends up in state that is `Debug`; it has nothing in it
    /// that was typed or read from the disk.
    #[test]
    fn a_failure_carries_no_text() {
        fn holds_no_text<T: Copy + 'static>() {}
        holds_no_text::<UnlockFailure>();
        assert!(std::mem::size_of::<UnlockFailure>() <= 2);
    }
}
