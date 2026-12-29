//! What the page of an unlocked vault in the settings asks about it. The same
//! for the vault in front and for one behind it.

use super::*;
use crate::sync::config::SyncProvider;
use crate::sync::graph::GraphError;
use crate::sync::icloud::ICloudError;
use crate::sync::service::ServiceError;

/// The facts of one unlocked vault.
#[derive(Clone, Debug, PartialEq)]
pub struct UnlockedVault {
    /// How many it has, without the trash.
    pub entries: usize,
    /// A vault can have a key file and nothing else.
    pub has_password: bool,
    /// The key file it was opened with.
    pub key_file: Option<PathBuf>,
    /// `None` when FerrisPass does not sync it.
    pub sync: Option<VaultSync>,
    pub icons: VaultIcons,
    /// See [`AppState::last_save_is_in_the_file`].
    pub save_failed: bool,
}

/// The website icons of one vault.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VaultIcons {
    /// How many entries have the address of a website and no icon.
    pub missing: usize,
    /// The last download for this vault, or the one that runs.
    pub download: FaviconDownloadStatus,
    /// One for another vault runs. There is one at a time.
    pub others_run: bool,
}

/// The sync of one vault.
#[derive(Clone, Debug, PartialEq)]
pub struct VaultSync {
    /// Where the copy is and the account it is reached with. `None` when the
    /// settings of the sync cannot be read.
    pub place: Option<(SyncProvider, String)>,
    pub stage: SyncStage,
    /// The error itself, where [`SyncFailure`] has no name for it.
    pub exactly: Option<String>,
    /// The last time both had the same, since FerrisPass was started.
    pub last: Option<DateTime<Local>>,
    /// Something in the vault's file has not reached the copy.
    pub ahead: bool,
    /// The copy may still open with the master password from before the last
    /// change.
    pub old_password: bool,
}

/// What the page of a vault says about [`SyncStatus`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStage {
    /// The sign-in is being restored.
    Connecting,
    Running,
    /// Ready, and not synced since the vault was unlocked.
    Ready,
    UpToDate,
    SignInNeeded,
    /// Two versions of an entry, and somebody has to choose.
    Conflict,
    Question(SyncQuestion),
    /// It goes on with the next save. Until then somebody is asked about the
    /// file on this Mac.
    Waiting,
    Failed(SyncFailure),
}

/// Why the last sync did not work, where that makes a difference to somebody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncFailure {
    /// The other side was not reached.
    Offline,
    /// Whoever keeps the copy wants to be left alone for a while.
    Paused,
    /// The copy is not there any more.
    FileGone,
    /// The account does not get to the copy.
    NoAccess,
    /// The account is not allowed to change the copy. Perhaps it can read it.
    MayNotChange,
    /// The storage with the copy is full.
    NoRoom,
    /// The copy is damaged, or it has more in it than FerrisPass reads.
    CopyUnreadable,
    /// The copy opens, and nothing makes one vault out of the two. Most of the
    /// time another vault lies there now.
    CannotMerge,
    /// Anything that has no name of its own, see [`NotSynced::exactly`].
    Other,
}

impl SyncFailure {
    pub(super) fn of(error: &ServiceError) -> Self {
        use crate::sync::http::NetworkErrorKind;
        match error.network_kind() {
            Some(NetworkErrorKind::Connect | NetworkErrorKind::Timeout) => return Self::Offline,
            Some(NetworkErrorKind::Other) | None => {}
        }
        if error.throttle_retry_after().is_some() {
            return Self::Paused;
        }
        match error {
            ServiceError::ICloud(ICloudError::Missing)
            | ServiceError::Graph(GraphError::Status { status: 404, .. }) => Self::FileGone,
            ServiceError::MayNotChange(_) => Self::MayNotChange,
            ServiceError::Graph(error) if error.is_no_permission() => Self::NoAccess,
            ServiceError::Graph(error) if error.is_no_room() => Self::NoRoom,
            // It is about the copy: a file of that size is not saved here.
            ServiceError::Graph(GraphError::VaultTooLarge) => Self::CopyUnreadable,
            _ => Self::Other,
        }
    }
}

impl AppState {
    /// The facts of the vault at `target`, or `None` while it is locked. It
    /// may read a file, so not for every frame.
    pub fn unlocked_vault(&self, target: &Path) -> Option<UnlockedVault> {
        let session = self.vault_session_id_for(target)?;
        let document = self.document_for_session(target, session)?;
        Some(UnlockedVault {
            entries: document.snapshot().live_entries().len(),
            has_password: document.has_password(),
            key_file: document.keyfile_path().map(Path::to_path_buf),
            sync: self.vault_sync(target, document),
            icons: self.vault_icons(session, document),
            save_failed: !self.last_save_is_in_the_file(target),
        })
    }

    fn vault_icons(&self, session: VaultSessionId, document: &VaultDocument) -> VaultIcons {
        let is_its_own = self.favicon_session == Some(session);
        VaultIcons {
            missing: Self::entries_without_icon(document)
                .filter(|entry| crate::favicon::has_website(&entry.url))
                .count(),
            download: if is_its_own {
                self.favicon_status.clone()
            } else {
                FaviconDownloadStatus::Idle
            },
            others_run: !is_its_own && self.favicon_status.is_running(),
        }
    }

    fn vault_sync(&self, target: &Path, document: &VaultDocument) -> Option<VaultSync> {
        let bound = self.snapshot_sync_inputs(target).map(|(config, _)| config);
        // While the sign-in is restored or has expired, only the settings on
        // disk know where the copy is. One that is only being set up has none.
        if bound.is_none() && !crate::sync::config::is_on_record(target) {
            return None;
        }
        let config = match bound {
            Some(config) => Some(config),
            // They are replaced as a whole, so this waits for nobody who writes
            // them.
            None => match crate::sync::config::load_unlocked(target) {
                Ok(Some(config)) => Some(config),
                // Deleted since the look a few lines above.
                Ok(None) => return None,
                Err(_) => None,
            },
        };
        let status = self.sync_status_for(target)?;
        let stage = match status {
            status if self.sync_waits_for_answers(target, status) => SyncStage::Conflict,
            SyncStatus::Connecting | SyncStatus::Restoring => SyncStage::Connecting,
            SyncStatus::Syncing => SyncStage::Running,
            SyncStatus::Disconnected | SyncStatus::Idle => SyncStage::Ready,
            SyncStatus::Synced { .. } => SyncStage::UpToDate,
            SyncStatus::Question { about, .. } => SyncStage::Question(*about),
            SyncStatus::Waiting => SyncStage::Waiting,
            SyncStatus::Reconnect => SyncStage::SignInNeeded,
            SyncStatus::Failed(failed) => SyncStage::Failed(failed.why),
        };
        let exactly = match status {
            SyncStatus::Failed(failed) => failed.exactly().map(str::to_owned),
            _ => None,
        };
        Some(VaultSync {
            stage,
            exactly,
            last: self.last_synced.get(target).copied(),
            // Settings from before that was noted don't say what was sent,
            // and then nobody claims anything.
            ahead: config
                .as_ref()
                .and_then(|config| config.uploaded_local_revision.as_deref())
                .is_some_and(|sent| !document.is_the_file(sent)),
            old_password: document.the_cloud_may_have_an_old_key(),
            place: config.map(|config| (config.provider, config.account_email)),
        })
    }
}

#[cfg(test)]
mod tests;
