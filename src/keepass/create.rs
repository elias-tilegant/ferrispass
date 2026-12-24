//! Making a new vault.
//!
//! The rules:
//!
//! 1. The file never replaces another one, also not one that appears while
//!    this runs.
//! 2. It counts only once it was read back from the disk with the password.
//!    A file that can't be is deleted again, since nothing is in it yet.
//! 3. A step that fails leaves the disk as it was, along with the folder it
//!    would have been in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{MemoryProtection, Times};
use keepass::{Database, DatabaseKey};
use zeroize::Zeroizing;

use super::document::lock_file_of;
use super::repository::snapshot_with_icons;
use super::{KeePassRepository, SaveError, SaveTrouble, VaultDocument};
use crate::custom_icon::CustomIcons;

/// What it costs to try one master password. A guess and an unlock cost the
/// same, so this is as much as somebody can be asked to wait for.
///
/// Memory is what makes guessing on graphics cards expensive. 64 MiB is also
/// what KeePassXC takes, and it is as far as a phone goes: iOS ends a program
/// that fills in passwords at about 120 MB.
///
/// With 100 passes over it, that is 6.25 GiB of work: about a second on an M3
/// Pro, and two to four on a phone of the last years. FerrisPass asks nobody
/// about a file with up to 32 GiB (see `limits`), so it opens its own without
/// a question.
///
/// Fixed, and not measured on the Mac that makes the vault: a measurement on
/// a busy Mac gives a weaker file, and nobody would hear of it.
const MEMORY: u64 = 64 * 1024 * 1024;
const PASSES: u64 = 100;
const LANES: u32 = 4;

/// As many earlier versions of an entry as KeePass and KeePassXC keep.
const EARLIER_VERSIONS: isize = 10;
const EARLIER_VERSIONS_BYTES: isize = 6 * 1024 * 1024;

/// Why there is no new vault. What was made on the way is deleted again, as far
/// as the disk still answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateError {
    /// A file with this name is there.
    NameTaken,
    /// No file is there, but the vault that was is still open.
    IsOpen,
    /// No file is there, but a vault that FerrisPass is connected with has its
    /// place there.
    FileMissing,
    /// FerrisPass may not write to the folder, or nobody may.
    NotAllowed,
    /// The disk is full.
    NoRoom,
    /// The folder or its disk is gone.
    FolderMissing,
    /// The file was written, but could not be read back. It is deleted again.
    NotReadable,
    /// Anything that has no better name, such as a disk that gives an error.
    Other,
}

impl From<SaveTrouble> for CreateError {
    fn from(trouble: SaveTrouble) -> Self {
        match trouble {
            // Nothing but a file that is there already can have changed, or be
            // read at all.
            SaveTrouble::ChangedElsewhere
            | SaveTrouble::JustChanged
            | SaveTrouble::BothChanged
            | SaveTrouble::OtherKey
            | SaveTrouble::NoVault
            | SaveTrouble::CostQuestion
            | SaveTrouble::FileTooLarge
            | SaveTrouble::FileTooMuch
            | SaveTrouble::FileTooDeep
            | SaveTrouble::FileTooCostly
            | SaveTrouble::SecondName => Self::NameTaken,
            SaveTrouble::NotAllowed => Self::NotAllowed,
            SaveTrouble::NoRoom => Self::NoRoom,
            SaveTrouble::Missing => Self::FolderMissing,
            SaveTrouble::InUse
            | SaveTrouble::Unconfirmed
            | SaveTrouble::TooLarge
            | SaveTrouble::TooMuch
            | SaveTrouble::OldFormat
            | SaveTrouble::Other => Self::Other,
        }
    }
}

impl From<&io::Error> for CreateError {
    fn from(error: &io::Error) -> Self {
        SaveTrouble::of_io(error).into()
    }
}

/// Makes a vault called `name` in the new file `path` and unlocks it. If the
/// last folder of the path is missing, it is made as well.
///
/// Takes about two seconds, one to write and one to read back, so it belongs
/// on a background thread. The password is wiped as soon as the second one has
/// begun.
pub fn create_vault(
    path: &Path,
    name: &str,
    password: Zeroizing<String>,
) -> Result<VaultDocument, CreateError> {
    create_vault_and(path, name, password, |_| Ok(()))
}

/// The same, with one more step once the file was read back, such as handing
/// it to iCloud Drive. If that one fails, there is no vault either.
pub fn create_vault_and(
    path: &Path,
    name: &str,
    password: Zeroizing<String>,
    publish: impl FnOnce(&Path) -> Result<(), CreateError>,
) -> Result<VaultDocument, CreateError> {
    create_with(path, name, password, cost(), |path, password| {
        let vault = read_back(path, password)?;
        publish(path)?;
        Ok(vault)
    })
}

fn read_back(path: &Path, password: Zeroizing<String>) -> Result<VaultDocument, CreateError> {
    KeePassRepository::open(path, password, None).map_err(|_| CreateError::NotReadable)
}

#[cfg(not(test))]
fn cost() -> KdfConfig {
    kdf(MEMORY, PASSES, LANES)
}

/// Half a minute for each vault is too much without optimization. The tests
/// that are about the cost ask for the real one.
#[cfg(test)]
fn cost() -> KdfConfig {
    kdf(1024 * 1024, 1, 1)
}

fn kdf(memory: u64, iterations: u64, parallelism: u32) -> KdfConfig {
    // The library doesn't pass on the type of the version, but its own
    // settings have the one that is meant here.
    match DatabaseConfig::default().kdf_config {
        KdfConfig::Argon2 { version, .. } | KdfConfig::Argon2id { version, .. } => {
            KdfConfig::Argon2id {
                iterations,
                memory,
                parallelism,
                version,
            }
        }
        KdfConfig::Aes { .. } => unreachable!("the library's settings are Argon2"),
    }
}

fn create_with(
    path: &Path,
    name: &str,
    password: Zeroizing<String>,
    kdf_config: KdfConfig,
    finish: impl FnOnce(&Path, Zeroizing<String>) -> Result<VaultDocument, CreateError>,
) -> Result<VaultDocument, CreateError> {
    if is_taken(path) {
        return Err(CreateError::NameTaken);
    }
    let undo = Undo::before(path);
    if let Some(folder) = &undo.folder {
        match fs::create_dir(folder) {
            Ok(()) => {}
            // Somebody else made it in the meantime, which is as good.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err((&error).into()),
        }
    }

    let database = empty_vault(name, kdf_config);
    let snapshot = snapshot_with_icons(&database, &mut CustomIcons::default());
    let key = DatabaseKey::new().with_password(&password);
    let written = VaultDocument::new_with_key(database, snapshot, None, key)
        .save_payload()
        .save_to(path);
    let receipt = match written {
        Ok(receipt) => receipt,
        Err(error) => {
            undo.leave_nothing();
            return Err(match error {
                SaveError::UnboundTargetExists(_) => CreateError::NameTaken,
                error => error.trouble().into(),
            });
        }
    };
    finish(path, password).inspect_err(|_| {
        // Only the bytes from above. Whatever else is there by now belongs to
        // somebody.
        if fs::read(path).is_ok_and(|bytes| bytes == *receipt.published().bytes) {
            let _ = fs::remove_file(path);
        }
        undo.leave_nothing();
    })
}

/// Whether the name is in use. A link that leads nowhere uses it as well, and
/// so does a file of iCloud Drive that is not on this Mac at the moment: up
/// to macOS 13 that one only shows as `.Name.kdbx.icloud`.
pub fn is_taken(path: &Path) -> bool {
    let waits_in_icloud = path.file_name().is_some_and(|name| {
        let mut hidden = std::ffi::OsString::from(".");
        hidden.push(name);
        hidden.push(".icloud");
        path.with_file_name(hidden).exists()
    });
    waits_in_icloud || fs::symlink_metadata(path).is_ok()
}

fn empty_vault(name: &str, kdf_config: KdfConfig) -> Database {
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config,
        ..DatabaseConfig::default()
    });
    let now = Times::now();
    database.root_mut().name = name.to_owned();
    // Made right away and not with the first thing somebody deletes. Two
    // devices would each make one then.
    let bin = {
        let mut root = database.root_mut();
        let mut bin = root.add_group();
        bin.name = super::document::RECYCLE_BIN.to_owned();
        bin.id().uuid()
    };
    let meta = &mut database.meta;
    meta.generator = Some("FerrisPass".to_owned());
    meta.database_name = Some(name.to_owned());
    meta.database_name_changed = Some(now);
    meta.master_key_changed = Some(now);
    meta.settings_changed = Some(now);
    meta.memory_protection = Some(MemoryProtection::default());
    meta.recyclebin_enabled = Some(true);
    meta.recyclebin_uuid = Some(bin);
    meta.recyclebin_changed = Some(now);
    meta.history_max_items = Some(EARLIER_VERSIONS);
    meta.history_max_size = Some(EARLIER_VERSIONS_BYTES);
    database
}

/// What was not there before, to take it away again.
struct Undo {
    folder: Option<PathBuf>,
    lock_file: Option<PathBuf>,
}

impl Undo {
    fn before(path: &Path) -> Self {
        let missing = |path: &PathBuf| fs::symlink_metadata(path).is_err();
        Self {
            folder: path.parent().map(Path::to_owned).filter(missing),
            lock_file: Some(lock_file_of(path)).filter(missing),
        }
    }

    fn leave_nothing(self) {
        if let Some(lock_file) = self.lock_file {
            let _ = fs::remove_file(lock_file);
        }
        // Only goes away while it is empty.
        if let Some(folder) = self.folder {
            let _ = fs::remove_dir(folder);
        }
    }
}

#[cfg(test)]
mod tests;
