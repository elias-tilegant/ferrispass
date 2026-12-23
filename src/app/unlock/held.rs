//! Opening a vault that may still be in memory, behind the lock, with changes
//! that are not in its file.
//!
//! The key decides. The one the vault was opened with brings back what is in
//! memory. A key that opens only the file belongs to somebody who has changed
//! the password in another program: that would be a second copy of the vault
//! next to the unsaved one, so the state throws it away and the screen says
//! why. Any other key is a wrong one, and costs the key derivation as always.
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
    let opens_what_is_held = held.is_some_and(|held| {
        key_from_sources(&password, keyfile).is_ok_and(|key| key == *held.borrow())
    });
    if opens_what_is_held {
        return match KeePassRepository::pending_kdf_confirmation(path) {
            Some(cost) => Err(Refusal {
                failure: UnlockFailure::CostQuestion,
                cost: Some(cost),
            }),
            None => Ok(Unlocked::Held),
        };
    }
    let document = KeePassRepository::open(path, password, keyfile);
    document
        .map(Unlocked::from)
        .map_err(|error| Refusal::of(&error, path, keyfile))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use keepass::Database;
    use keepass::config::{DatabaseConfig, KdfConfig};

    use super::*;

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
}
