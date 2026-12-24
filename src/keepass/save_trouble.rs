//! Why a save did not reach the file, in terms a person can act on, and
//! whether trying again can help by itself.

use std::io;

use super::SaveError;
use super::limits::LimitExceeded;

/// What stands between a vault and its file. Carries no path and no text of
/// macOS, so it can go anywhere.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SaveTrouble {
    /// The disk is full.
    NoRoom,
    /// Another program holds the file.
    InUse,
    /// The bytes are in the file, and macOS did not confirm that they are on
    /// the disk.
    Unconfirmed,
    /// Anything that has no better name, such as a disk that gives an error.
    #[default]
    Other,
    /// The file, its folder or the whole disk may not be written to.
    NotAllowed,
    /// The file is not where it was, or its folder or disk is gone.
    Missing,
    /// Somebody else wrote the file. A save never replaces that.
    ChangedElsewhere,
    /// The vault has grown larger than FerrisPass opens.
    TooLarge,
    /// The file has more than one name. Replacing it would tear them apart.
    SecondName,
    /// A KeePass format that FerrisPass reads and does not write.
    OldFormat,
}

/// What it takes for the save of a vault to work again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    /// The next try can work although nobody has done anything.
    Time,
    /// Somebody has to change something in Finder first. FerrisPass can't see
    /// that they did, so it looks now and then.
    AHand,
    /// The same save never works, however often it is tried: FerrisPass does
    /// not replace this file, or not with this vault.
    NoSave,
}

impl SaveTrouble {
    /// What it takes for a save to work again.
    pub fn remedy(self) -> Remedy {
        match self {
            Self::NoRoom | Self::InUse | Self::Unconfirmed | Self::Other => Remedy::Time,
            Self::NotAllowed | Self::Missing | Self::SecondName => Remedy::AHand,
            Self::ChangedElsewhere | Self::TooLarge | Self::OldFormat => Remedy::NoSave,
        }
    }

    pub(super) fn of_io(error: &io::Error) -> Self {
        let too_large = error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<LimitExceeded>())
            == Some(&LimitExceeded::FileSize);
        match error.kind() {
            _ if too_large => Self::TooLarge,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::NoRoom,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::NotAllowed,
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::Missing,
            io::ErrorKind::WouldBlock => Self::InUse,
            _ => Self::Other,
        }
    }
}

impl SaveError {
    pub fn trouble(&self) -> SaveTrouble {
        match self {
            Self::CreateTemp(error)
            | Self::WriteTemp(error)
            | Self::CopyMetadata(error)
            | Self::Rename(error)
            | Self::PublishNew(error)
            | Self::ResolveTarget(error)
            | Self::OpenLock { source: error, .. }
            | Self::Lock { source: error, .. }
            | Self::OpenTargetLock(error)
            | Self::TargetLock(error)
            | Self::ReadRevision(error) => SaveTrouble::of_io(error),
            Self::TargetChanged { .. }
            | Self::ExternalModification(_)
            | Self::UnboundTargetExists(_) => SaveTrouble::ChangedElsewhere,
            Self::HardlinkedTarget(_) => SaveTrouble::SecondName,
            Self::UnwritableFormat => SaveTrouble::OldFormat,
            Self::InvalidTarget(_) => SaveTrouble::Missing,
            Self::Aborted
            | Self::StorageState
            | Self::StorageUnbound
            | Self::StalePayload
            | Self::DoesNotOpen
            | Self::Encode(_) => SaveTrouble::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn io_error(code: i32) -> io::Error {
        io::Error::from_raw_os_error(code)
    }

    #[test]
    fn each_failed_save_has_its_name() {
        let file = || PathBuf::from("/tmp/Work.kdbx");
        let too_large = || io::Error::from(LimitExceeded::FileSize);
        let held = || io::Error::new(io::ErrorKind::WouldBlock, "held");
        let cases = [
            (
                SaveError::WriteTemp(io_error(libc::ENOSPC)),
                SaveTrouble::NoRoom,
            ),
            (
                SaveError::WriteTemp(io_error(libc::EDQUOT)),
                SaveTrouble::NoRoom,
            ),
            (
                SaveError::CreateTemp(io_error(libc::EACCES)),
                SaveTrouble::NotAllowed,
            ),
            (
                SaveError::CreateTemp(io_error(libc::EROFS)),
                SaveTrouble::NotAllowed,
            ),
            (
                SaveError::Rename(io_error(libc::EPERM)),
                SaveTrouble::NotAllowed,
            ),
            (
                SaveError::OpenLock {
                    path: file(),
                    source: io_error(libc::EACCES),
                },
                SaveTrouble::NotAllowed,
            ),
            (
                SaveError::ResolveTarget(io_error(libc::ENOENT)),
                SaveTrouble::Missing,
            ),
            (
                SaveError::ResolveTarget(io_error(libc::ENOTDIR)),
                SaveTrouble::Missing,
            ),
            (SaveError::InvalidTarget(file()), SaveTrouble::Missing),
            (SaveError::TargetLock(held()), SaveTrouble::InUse),
            (
                SaveError::Lock {
                    path: file(),
                    source: held(),
                },
                SaveTrouble::InUse,
            ),
            (SaveError::ReadRevision(too_large()), SaveTrouble::TooLarge),
            (
                SaveError::ExternalModification(file()),
                SaveTrouble::ChangedElsewhere,
            ),
            (
                SaveError::UnboundTargetExists(file()),
                SaveTrouble::ChangedElsewhere,
            ),
            (
                SaveError::TargetChanged {
                    expected: file(),
                    actual: file(),
                },
                SaveTrouble::ChangedElsewhere,
            ),
            (SaveError::HardlinkedTarget(file()), SaveTrouble::SecondName),
            (SaveError::UnwritableFormat, SaveTrouble::OldFormat),
            (
                SaveError::WriteTemp(io_error(libc::EIO)),
                SaveTrouble::Other,
            ),
            (SaveError::StalePayload, SaveTrouble::Other),
        ];
        for (error, trouble) in cases {
            assert_eq!(error.trouble(), trouble, "{error}");
        }
    }
}
