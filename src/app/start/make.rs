//! Making the vault of the first start, on this Mac or in iCloud Drive.
//!
//! A vault in iCloud Drive is made on this Mac first and then published, the
//! same way an open vault is published later on. FerrisPass works with the
//! file on this Mac and brings the changes of both together. If it cannot be
//! published, there is no vault on this Mac either: somebody who chose iCloud
//! Drive would find it in the wrong place.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::flow::Create;
use crate::keepass::VaultDocument;
use crate::keepass::create::{CreateError, create_vault, create_vault_and, is_taken};
use crate::sync::config::SyncConfig;
use crate::sync::icloud::{self, ICloudError};
use crate::sync::service::{self, ServiceError};

/// The new vault, unlocked.
pub struct Made {
    /// The file FerrisPass works with.
    pub file: PathBuf,
    pub vault: VaultDocument,
}

/// Takes about two seconds, so it belongs on a background thread. `copies` is
/// the folder for the file on this Mac, if the vault goes to iCloud Drive.
pub fn make(create: Create, copies: &Path) -> Result<Made, CreateError> {
    // macOS can also keep the Desktop and the Documents there.
    let in_icloud = create.in_icloud || create.path.parent().is_some_and(icloud::is_icloud_item);
    if in_icloud {
        make_in_icloud(create, copies, service::publish_icloud_binding)
    } else {
        let Create {
            path,
            name,
            password,
            ..
        } = create;
        let vault = create_vault(&path, &name, password)?;
        Ok(Made { file: path, vault })
    }
}

fn make_in_icloud(
    create: Create,
    copies: &Path,
    publish: impl FnOnce(&Path, &Path, &Arc<Vec<u8>>) -> Result<SyncConfig, ServiceError>,
) -> Result<Made, CreateError> {
    let remote = &create.path;
    if is_taken(remote) {
        return Err(CreateError::NameTaken);
    }
    let copy = free_name(copies, remote);
    let vault = create_vault_and(&copy, &create.name, create.password, |copy| {
        let bytes = Arc::new(fs::read(copy).map_err(|error| CreateError::from(&error))?);
        let new_folder = make_folder_of(remote)?;
        publish(copy, remote, &bytes).map_err(|error| {
            // Goes away only while it is empty.
            if let Some(folder) = new_folder {
                let _ = fs::remove_dir(folder);
            }
            reason(&error)
        })?;
        Ok(())
    })?;
    Ok(Made { file: copy, vault })
}

/// Makes the last folder of `file`, and names it if it was not there.
fn make_folder_of(file: &Path) -> Result<Option<&Path>, CreateError> {
    let Some(folder) = file.parent() else {
        return Ok(None);
    };
    match fs::create_dir(folder) {
        Ok(()) => Ok(Some(folder)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(None),
        Err(error) => Err((&error).into()),
    }
}

fn reason(error: &ServiceError) -> CreateError {
    match error {
        ServiceError::ICloud(ICloudError::Io { source, .. })
            if source.kind() == io::ErrorKind::AlreadyExists =>
        {
            CreateError::NameTaken
        }
        ServiceError::ICloud(ICloudError::Io { source, .. }) => source.into(),
        _ => CreateError::Other,
    }
}

/// A path in `folder` that nothing has, with the name of `file` or a number
/// after it.
pub(crate) fn free_name(folder: &Path, file: &Path) -> PathBuf {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => folder.join(format!("{name}.kdbx")),
            n => folder.join(format!("{name} {n}.kdbx")),
        })
        .find(|path| !is_taken(path) && !crate::sync::config::is_on_record(path))
        .expect("there are more numbers than files")
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroize::Zeroizing;

    const PASSWORD: &str = "ofen kurve lachs fahne tal";

    struct Mac {
        folder: tempfile::TempDir,
    }

    impl Mac {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            fs::create_dir(folder.path().join("drive")).unwrap();
            Self { folder }
        }

        fn copies(&self) -> PathBuf {
            self.folder.path().join("FerrisPass")
        }

        fn create(&self) -> Create {
            Create {
                path: self.folder.path().join("drive/FerrisPass/Persönlich.kdbx"),
                in_icloud: true,
                name: "Persönlich".into(),
                password: Zeroizing::new(PASSWORD.into()),
            }
        }

        /// Every file and folder, for a look at what is left.
        fn names(&self) -> Vec<String> {
            fn walk(folder: &Path, top: &Path, names: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap() {
                    let path = entry.unwrap().path();
                    let name = path.strip_prefix(top).unwrap().display().to_string();
                    if !name.contains(".lock") {
                        names.push(name);
                    }
                    if path.is_dir() {
                        walk(&path, top, names);
                    }
                }
            }
            let mut names = Vec::new();
            walk(self.folder.path(), self.folder.path(), &mut names);
            names.sort();
            names
        }
    }

    fn published(copy: &Path, remote: &Path, bytes: &[u8]) -> SyncConfig {
        assert_eq!(fs::read(copy).unwrap(), bytes);
        fs::write(remote, bytes).unwrap();
        SyncConfig::new_icloud(copy.into(), remote.into(), String::new(), String::new())
    }

    #[test]
    fn a_vault_in_icloud_drive_has_a_copy_on_this_mac() {
        let mac = Mac::new();
        // A vault of another name is in the way.
        fs::create_dir(mac.copies()).unwrap();
        fs::write(mac.copies().join("Persönlich.kdbx"), "another one").unwrap();
        let made = make_in_icloud(mac.create(), &mac.copies(), |copy, remote, bytes| {
            Ok(published(copy, remote, bytes))
        })
        .unwrap();
        assert_eq!(made.file, mac.copies().join("Persönlich 2.kdbx"));
        assert!(made.vault.can_be_written());
        let remote = mac.create().path;
        assert_eq!(fs::read(&made.file).unwrap(), fs::read(remote).unwrap());
    }

    #[test]
    fn one_that_cannot_be_published_is_not_there_at_all() {
        let io_error = |kind: io::ErrorKind| {
            ServiceError::ICloud(ICloudError::Io {
                path: PathBuf::new(),
                source: kind.into(),
            })
        };
        let cases = [
            (
                ServiceError::ICloud(ICloudError::NotICloud),
                CreateError::Other,
            ),
            (io_error(io::ErrorKind::StorageFull), CreateError::NoRoom),
            (
                io_error(io::ErrorKind::PermissionDenied),
                CreateError::NotAllowed,
            ),
            (
                io_error(io::ErrorKind::AlreadyExists),
                CreateError::NameTaken,
            ),
        ];
        let mac = Mac::new();
        for (error, why) in cases {
            let made = make_in_icloud(mac.create(), &mac.copies(), |_, _, _| Err(error));
            assert_eq!(made.err(), Some(why));
            assert_eq!(mac.names(), ["drive"]);
        }
    }

    #[test]
    fn a_name_that_is_taken_in_icloud_drive_stays_as_it_is() {
        let mac = Mac::new();
        let remote = mac.create().path;
        fs::create_dir(remote.parent().unwrap()).unwrap();
        // Up to macOS 13, this is a file that is not on this Mac.
        fs::write(remote.with_file_name(".Persönlich.kdbx.icloud"), "").unwrap();
        let made = make_in_icloud(mac.create(), &mac.copies(), |_, _, _| unreachable!());
        assert_eq!(made.err(), Some(CreateError::NameTaken));
        assert!(!mac.copies().exists());
    }
}
