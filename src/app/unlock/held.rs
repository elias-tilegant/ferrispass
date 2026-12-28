//! Opening a vault that may still be in memory, behind the lock, with changes
//! that are not in its file.
//!
//! The key decides. The one the vault was opened with brings back what is in
//! memory. A key that opens only the file belongs to somebody who has changed
//! the password in another program: that would be a second copy of the vault
//! next to the unsaved one, so the state throws it away and the screen says
//! why. Any other key is a wrong one, and costs the key derivation as always
//! where there is a file to try it on. What is wrong with that file is no answer
//! to somebody who has mistyped: the vault that waits here opens without it.
//!
//! The unsaved vault itself costs nothing to open. The save that follows reads
//! the file, though, so a cost nobody has allowed yet is asked about here too.

use std::borrow::Borrow;
use std::path::Path;

use keepass::DatabaseKey;
use zeroize::Zeroizing;

use super::failure::{Refusal, UnlockFailure};
use crate::keepass::{KeePassRepository, VaultDocument, key_from_sources};

/// What the right key has opened.
pub enum Unlocked {
    /// The vault, read from its file.
    File(Box<VaultDocument>),
    /// The one that waits behind the lock. The state has it.
    Held,
}

impl From<VaultDocument> for Unlocked {
    fn from(document: VaultDocument) -> Self {
        Self::File(Box::new(document))
    }
}

/// Opens the vault at `path`, in the background: it derives the key and looks
/// at the disk. `held` is the key of the unsaved vault with the same path. It
/// is gone before the file is opened, which can take a minute.
pub(crate) fn open(
    path: &Path,
    password: Zeroizing<String>,
    keyfile: Option<&Path>,
    held: Option<impl Borrow<DatabaseKey>>,
) -> Result<Unlocked, Refusal> {
    let is_held = held.is_some();
    if let Some(held) = held {
        // Without the key file nobody can tell whether the key is the right
        // one.
        let Ok(key) = key_from_sources(&password, keyfile) else {
            return Err(UnlockFailure::KeyFile.into());
        };
        if key == *held.borrow() {
            return match KeePassRepository::pending_kdf_confirmation(path) {
                Some(cost) => Err(Refusal {
                    failure: UnlockFailure::CostQuestion,
                    cost: Some(cost),
                }),
                None => Ok(Unlocked::Held),
            };
        }
    }
    let document = KeePassRepository::open(path, password, keyfile);
    document.map(Unlocked::from).map_err(|error| {
        let refusal = Refusal::of(&error, keyfile.is_some());
        match refusal.failure {
            failure if !is_held || failure.is_about_the_key() => refusal,
            _ => Refusal::from(UnlockFailure::WrongPassword {
                key_file: keyfile.is_some(),
            }),
        }
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use keepass::Database;
    use keepass::config::{DatabaseConfig, KdfConfig};

    use super::*;
    use crate::keepass::limits::LimitExceeded;

    /// The key of the vault that waits. The file is only there once the key
    /// is gone.
    struct Held {
        key: DatabaseKey,
        file: (PathBuf, Vec<u8>),
    }

    impl Borrow<DatabaseKey> for Held {
        fn borrow(&self) -> &DatabaseKey {
            &self.key
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            let (path, bytes) = &self.file;
            fs::write(path, bytes).expect("the vault file");
        }
    }

    /// Opening the file runs the key derivation. The key of the other vault
    /// has done its part by then and must not stay in memory for it.
    #[test]
    fn the_held_key_is_gone_before_the_file_is_opened() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        let key = |password| DatabaseKey::new().with_password(password);
        let database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let mut bytes = Vec::new();
        database.save(&mut bytes, key("new")).expect("the bytes");
        let held = Held {
            key: key("earlier"),
            file: (path.clone(), bytes),
        };
        let password = Zeroizing::new("new".to_string());
        let opened = open(&path, password, None, Some(held));
        assert!(
            matches!(opened, Ok(Unlocked::File(_))),
            "{:?}",
            opened.err().map(|refusal| refusal.failure)
        );
    }

    /// A typing mistake is one, whatever became of the file. The file only
    /// counts for a vault that has to be read from it.
    #[test]
    fn a_wrong_key_is_not_answered_with_the_state_of_the_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        let key_file = folder.path().join("vault.keyx");
        fs::write(&key_file, [7; 32]).expect("the key file");
        let held = || DatabaseKey::new().with_password("right");
        let failure = |held: Option<DatabaseKey>, key_file: Option<&Path>| {
            let password = Zeroizing::new("wrong".to_string());
            let opened = open(&path, password, key_file, held);
            opened.err().map(|refusal| refusal.failure)
        };
        let mistyped = |key_file| Some(UnlockFailure::WrongPassword { key_file });
        assert_eq!(failure(Some(held()), None), mistyped(false));
        assert_eq!(failure(Some(held()), Some(&key_file)), mistyped(true));
        assert_eq!(failure(None, None), Some(UnlockFailure::FileMissing));
        fs::write(&path, "no vault at all").expect("the file");
        assert_eq!(failure(Some(held()), None), mistyped(false));
        assert_eq!(failure(None, None), Some(UnlockFailure::NotAVault));

        // Without the key file it is the key that is missing.
        for gone in [false, true] {
            if gone {
                fs::remove_file(&path).expect("the file goes");
            }
            let nowhere = folder.path().join("nowhere.keyx");
            let refused = failure(Some(held()), Some(&nowhere));
            assert_eq!(refused, Some(UnlockFailure::KeyFile), "{gone}");
        }
    }

    /// Whatever became of the file, nothing about it is an answer here. The
    /// right key opens the vault that waits, and a wrong one is a wrong one.
    /// So the lock screen never has an error about a file next to a field that
    /// works without it.
    #[test]
    fn no_state_of_the_file_is_an_answer_for_a_vault_that_waits() {
        const ROUNDS: u64 = 1_234_567;
        let key = |typed: &str| DatabaseKey::new().with_password(typed);
        let database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: ROUNDS },
            ..Default::default()
        });
        let mut whole = Vec::new();
        database.save(&mut whole, key("theirs")).expect("the bytes");
        let start_of_one = whole[..60].to_vec();
        // As many rounds as nobody waits for.
        let mut endless = whole;
        let mut places = endless.windows(8);
        let rounds = places.position(|bytes| bytes == ROUNDS.to_le_bytes());
        let rounds = rounds.expect("the rounds are in the header");
        endless[rounds..rounds + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        // The first bytes of a file from before KeePass 2.
        let mut old = b"\x03\xd9\xa2\x9a\x65\xfb\x4b\xb5".to_vec();
        old.resize(200, 0);
        let states = [
            ("empty", Some(Vec::new())),
            ("cut off", Some(start_of_one)),
            ("old", Some(old)),
            ("endless", Some(endless)),
            ("no vault", Some(b"no vault at all".to_vec())),
            ("a folder", None),
            ("missing", None),
        ];
        let mut met = Vec::new();
        for (state, bytes) in states {
            let folder = tempfile::tempdir().expect("a folder");
            let path = folder.path().join("vault.kdbx");
            match bytes {
                Some(bytes) => fs::write(&path, bytes).expect("the file"),
                None if state == "a folder" => fs::create_dir(&path).expect("a folder"),
                None => {}
            }
            let tried = |typed: &str, held: Option<DatabaseKey>| {
                open(&path, Zeroizing::new(typed.to_string()), None, held)
            };
            // What anybody else hears about this file.
            let read = tried("wrong", None).err().expect("no vault").failure;
            assert!(!read.is_about_the_key(), "{state}: {read:?}");
            met.push(read);

            let wrong = tried("wrong", Some(key("ours"))).err();
            let wrong = wrong.expect("a wrong key").failure;
            let mistyped = UnlockFailure::WrongPassword { key_file: false };
            assert_eq!(wrong, mistyped, "{state}");
            let right = tried("ours", Some(key("ours")));
            assert!(matches!(right, Ok(Unlocked::Held)), "{state}");
        }
        for failure in [
            UnlockFailure::Damaged,
            UnlockFailure::NotAVault,
            UnlockFailure::Limit(LimitExceeded::AesRounds),
            UnlockFailure::Unreadable,
            UnlockFailure::FileMissing,
        ] {
            assert!(met.contains(&failure), "{failure:?} was not among {met:?}");
        }
    }
}
