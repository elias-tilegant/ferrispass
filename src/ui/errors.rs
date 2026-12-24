//! Domain errors turned into sentences a user can act on.
//!
//! The `thiserror` `Display` strings stay in the lowercase, no-period style
//! the CLI prints them in. The UI needs whole sentences and its own
//! vocabulary, and it needs both to be identical wherever the same failure
//! surfaces, so the mapping lives here rather than at each call site.

use crate::keepass::MutationError;
use keepass::{db::DatabaseOpenError, error::LimitError};

/// What went wrong with a vault mutation, phrased for a toast.
pub fn mutation_message(error: &MutationError) -> String {
    match error {
        MutationError::GroupNotFound => "That group no longer exists.".into(),
        MutationError::EntryNotFound => "That entry no longer exists.".into(),
        MutationError::RecycleBinUnavailable => {
            "This database has no Trash, so nothing can be deleted into it.".into()
        }
        MutationError::GroupNameEmpty => "A group needs a name.".into(),
        MutationError::CannotDeleteRoot => "The root group cannot be deleted.".into(),
        MutationError::CannotDeleteRecycleBin => "The Trash itself cannot be deleted.".into(),
        MutationError::CannotMoveRoot => "The root group cannot be moved.".into(),
        MutationError::CannotMoveRecycleBin => "The Trash itself cannot be moved.".into(),
        MutationError::WouldCreateCycle => "A group cannot be moved inside itself.".into(),
        MutationError::EntryInRecycleBin => "That entry is in the Trash. Restore it first.".into(),
        MutationError::GroupInRecycleBin => "That group is in the Trash. Pick another one.".into(),
        MutationError::GroupTooDeep => "Groups cannot be nested that deep.".into(),
        MutationError::GroupTooDeepForRecycleBin => {
            "This group has too many levels for the Trash. Delete the groups inside it first."
                .into()
        }
    }
}

/// Why a vault would not open, phrased for the unlock screen.
///
/// The unlock screen rendered `DatabaseOpenError`'s own `Display`, which is
/// the upstream crate talking to a Rust developer. The overwhelmingly common
/// case, a mistyped password, arrived as a cryptography or format error and
/// read like a corrupt file.
pub fn open_message(error: &DatabaseOpenError) -> String {
    match error {
        DatabaseOpenError::Key(_) => "Wrong master password or key file.".to_string(),
        // All of these come from the header, or after the password was right.
        // Without the reason, which can quote the vault.
        DatabaseOpenError::Format(_) | DatabaseOpenError::Cryptography(_) => {
            "This vault file is damaged. Restore it from a backup or from your cloud provider."
                .to_string()
        }
        // Not "cannot open KDBX 3": it can, and does. What it cannot open
        // is the pre-release KeePass 2 format, and a header whose version
        // will not parse at all.
        DatabaseOpenError::UnsupportedVersion | DatabaseOpenError::VersionParse(_) => {
            "FerrisPass cannot read this KeePass format. Convert the database in KeePassXC."
                .to_string()
        }
        DatabaseOpenError::UnexpectedEof => {
            "This vault file is truncated. Restore it from a backup or from your cloud provider."
                .to_string()
        }
        // A backup of such a vault is no smaller.
        DatabaseOpenError::Limit(LimitError::TooLarge) => {
            "There is more in this vault than FerrisPass can open. The file is not damaged."
                .to_string()
        }
        DatabaseOpenError::Limit(LimitError::TooDeep) => {
            "The groups in this vault are nested deeper than FerrisPass can open. The file is not \
             damaged."
                .to_string()
        }
        DatabaseOpenError::Io(io_error) => match io_error.kind() {
            std::io::ErrorKind::NotFound => "That vault file no longer exists.".to_string(),
            std::io::ErrorKind::PermissionDenied => {
                "FerrisPass is not allowed to read that file.".to_string()
            }
            // The unlock screen shows the settings next to this, so the
            // sentence only has to say what to do.
            _ if crate::keepass::limits::confirmation_required(error).is_some() => {
                "This vault needs more unlock time than usual. Review the note above and unlock again."
                    .to_string()
            }
            // The size and KDF limits carry their own reason. Printing only
            // the kind ("invalid data") left the user with nothing to act on.
            std::io::ErrorKind::InvalidData => {
                format!("FerrisPass cannot open this vault: {io_error}.")
            }
            _ => format!("Could not read the vault file: {}", io_error.kind()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typing the password once more is no help here. What exactly is wrong
    /// stays out, because it can quote the vault.
    #[test]
    fn a_damaged_file_is_not_a_wrong_password() {
        // A header with a field that does not exist.
        let file = b"\x03\xd9\xa2\x9a\x67\xfb\x4b\xb5\0\0\x04\0\xff\0\0\0\0";
        let key = keepass::DatabaseKey::new().with_password("test");
        let error = keepass::Database::parse(file, key).expect_err("no vault");
        assert!(matches!(error, DatabaseOpenError::Format(_)), "{error:?}");
        assert!(open_message(&error).contains("damaged"));
    }

    /// Restoring a backup would not help, and neither would the password.
    #[test]
    fn a_vault_that_is_too_large_is_not_damaged() {
        for limit in [LimitError::TooLarge, LimitError::TooDeep] {
            let message = open_message(&DatabaseOpenError::Limit(limit));
            assert!(message.contains("not damaged"), "{message}");
            assert!(!message.contains("backup") && !message.contains("password"));
        }
    }

    #[test]
    fn a_truncated_file_points_at_a_backup() {
        assert!(
            open_message(&DatabaseOpenError::UnexpectedEof).contains("truncated"),
            "a short read is not a wrong password"
        );
    }

    #[test]
    fn an_old_format_says_which_format() {
        assert!(open_message(&DatabaseOpenError::UnsupportedVersion).contains("KeePassXC"));
    }

    #[test]
    fn a_missing_file_says_so() {
        let missing = DatabaseOpenError::Io(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(open_message(&missing), "That vault file no longer exists.");
    }

    #[test]
    fn a_resource_limit_says_which_limit() {
        let error = DatabaseOpenError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Argon2 memory requirement exceeds the 1073741824-byte limit",
        ));
        assert!(open_message(&error).contains("Argon2 memory"));
    }

    #[test]
    fn a_cost_question_is_not_a_failure_message() {
        let cost = crate::keepass::limits::KdfCost {
            variant: crate::keepass::limits::Argon2Variant::Argon2id,
            memory: 1024 * 1024 * 1024,
            iterations: 40,
            parallelism: 4,
        };
        let error = DatabaseOpenError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            crate::keepass::limits::KdfConfirmationRequired(cost),
        ));
        assert!(open_message(&error).contains("unlock again"));
    }

    /// Every message is a sentence, and none of them says "Recycle Bin":
    /// the UI calls it Trash everywhere, including in its errors.
    #[test]
    fn every_mutation_message_is_a_sentence_using_the_ui_vocabulary() {
        for error in [
            MutationError::GroupNotFound,
            MutationError::EntryNotFound,
            MutationError::RecycleBinUnavailable,
            MutationError::GroupNameEmpty,
            MutationError::CannotDeleteRoot,
            MutationError::CannotDeleteRecycleBin,
            MutationError::CannotMoveRoot,
            MutationError::CannotMoveRecycleBin,
            MutationError::WouldCreateCycle,
            MutationError::EntryInRecycleBin,
            MutationError::GroupInRecycleBin,
            MutationError::GroupTooDeep,
            MutationError::GroupTooDeepForRecycleBin,
        ] {
            let message = mutation_message(&error);
            assert!(message.ends_with('.'), "{error:?} is not a sentence");
            assert!(
                message.starts_with(|c: char| c.is_uppercase()),
                "{error:?} does not start a sentence"
            );
            assert!(
                !message.contains("Recycle Bin"),
                "{error:?} leaks the KeePass term into the UI"
            );
        }
    }
}
