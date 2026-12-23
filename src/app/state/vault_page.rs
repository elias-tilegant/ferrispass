//! What the page of an unlocked vault in the settings asks about it. The same
//! for the vault in front and for one behind it.

use super::*;
use crate::sync::config::SyncProvider;
use crate::sync::graph::GraphError;
use crate::sync::icloud::ICloudError;
use crate::sync::service::ServiceError;

/// The facts of one unlocked vault.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenVault {
    /// A vault can have a key file and nothing else.
    pub has_password: bool,
    /// The key file it was opened with.
    pub key_file: Option<PathBuf>,
    pub password_change: Option<PasswordChange>,
    /// `None` when FerrisPass does not sync it.
    pub sync: Option<VaultSync>,
    /// The download of website icons, which there is one of at a time and
    /// only for the vault in front.
    pub icons: Option<FaviconDownloadStatus>,
}

/// The sync of one vault.
#[derive(Clone, Debug, PartialEq)]
pub struct VaultSync {
    /// Where the copy is and the account it is reached with. `None` when the
    /// settings of the sync cannot be read.
    pub place: Option<(SyncProvider, String)>,
    pub stage: SyncStage,
    /// The last time both had the same, since FerrisPass was started.
    pub last: Option<DateTime<Local>>,
    /// Something in the vault's file has not reached the copy.
    pub ahead: bool,
}

/// [`SyncStatus`] without what it carries for the conflict screen.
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
    Failed(SyncFailure),
}

/// Why the last sync did not work, where that makes a difference to somebody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncFailure {
    /// The other side was not reached.
    Offline,
    /// The copy is not there any more.
    FileGone,
    Other,
}

impl SyncFailure {
    pub(super) fn of(error: &ServiceError) -> Self {
        use crate::sync::http::NetworkErrorKind;
        match error.network_kind() {
            Some(NetworkErrorKind::Connect | NetworkErrorKind::Timeout) => return Self::Offline,
            Some(NetworkErrorKind::Other) | None => {}
        }
        match error {
            ServiceError::ICloud(ICloudError::Missing)
            | ServiceError::Graph(GraphError::Status { status: 404, .. }) => Self::FileGone,
            _ => Self::Other,
        }
    }
}

impl AppState {
    /// The facts of the vault at `target`, or `None` while it is locked. It
    /// may read a file, so not for every frame.
    pub fn open_vault(&self, target: &Path) -> Option<OpenVault> {
        let session = self.vault_session_id_for(target)?;
        let document = self.document_for_session(target, session)?;
        let in_front = self.is_active_vault(target);
        Some(OpenVault {
            has_password: document.has_password(),
            key_file: document.keyfile_path().map(Path::to_path_buf),
            password_change: self.password_change(target),
            sync: self.vault_sync(target, document),
            icons: in_front.then(|| self.favicon_status.clone()),
        })
    }

    fn vault_sync(&self, target: &Path, document: &VaultDocument) -> Option<VaultSync> {
        let bound = self.snapshot_sync_inputs(target).map(|(config, _)| config);
        // While the sign-in is restored or has expired, only the settings on
        // disk know where the copy is. One that is only being set up has none.
        if bound.is_none() && !crate::sync::config::is_on_record(target) {
            return None;
        }
        let config = bound.or_else(|| crate::sync::config::load(target).ok().flatten());
        let stage = match self.sync_status_for(target)? {
            SyncStatus::Connecting | SyncStatus::Restoring => SyncStage::Connecting,
            SyncStatus::Syncing => SyncStage::Running,
            SyncStatus::Disconnected | SyncStatus::Idle => SyncStage::Ready,
            SyncStatus::Synced { .. } => SyncStage::UpToDate,
            SyncStatus::Conflict(_) => SyncStage::Conflict,
            SyncStatus::Question { about, .. } => SyncStage::Question(*about),
            SyncStatus::Reconnect { .. } => SyncStage::SignInNeeded,
            SyncStatus::Failed(_) if self.deferred_conflicts.contains_key(target) => {
                SyncStage::Conflict
            }
            SyncStatus::Failed(_) => {
                let why = self.sync_failures.get(target).copied();
                SyncStage::Failed(why.unwrap_or(SyncFailure::Other))
            }
        };
        Some(VaultSync {
            stage,
            last: self.last_synced.get(target).copied(),
            // Settings from before that was noted don't say what was sent,
            // and then nobody claims anything.
            ahead: config
                .as_ref()
                .and_then(|config| config.uploaded_local_revision.as_deref())
                .is_some_and(|sent| !document.is_the_file(sent)),
            place: config.map(|config| (config.provider, config.account_email)),
        })
    }
}

#[cfg(test)]
mod tests;
