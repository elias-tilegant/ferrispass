//! High-level sync orchestration. Strings together `auth` + `graph` +
//! `config` + `tokens` into the operations the rest of the app actually
//! cares about: connect, upload-after-save, refresh-check, disconnect.
//!
//! Functions here are blocking and `Send`. The caller (`AppState`) drives
//! them from `cx.background_spawn(...)` and bridges the result back to the
//! UI via `Entity::update` - same pattern `save_async` already uses.
//!
//! No GPUI types in this module by design. Keeps the orchestration
//! testable in isolation and makes the dependency direction one-way:
//! `app -> sync` only, never back.

use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use thiserror::Error;

use crate::sync::auth::{self, AccessToken, AuthError};
use crate::sync::config::{self, ConfigError, SyncConfig, SyncProvider};
use crate::sync::graph::{self, DriveItem, DriveItemHit, GraphError, UploadOutcome};
use crate::sync::icloud::{self, ICloudError};
use crate::sync::tokens::{self, TokenError};

#[derive(Debug, Error)]
pub enum ServiceError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Tokens(#[from] TokenError),
    #[error(transparent)]
    ICloud(#[from] ICloudError),
    #[error("io error on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// Reconnect signed in as a different Microsoft account than the one
    /// this vault is bound to. We refuse to rebind because the stored
    /// drive/item ids belong to `expected`'s tenant - a `got` token can't
    /// address them. Reversible: the user can sign in with the original
    /// account, or Disconnect and Connect afresh.
    #[error(
        "signed in as {got}, but this vault is connected to {expected}. \
         Sign in with the original account, or Disconnect and reconnect to pick a different file."
    )]
    AccountMismatch { expected: String, got: String },
    #[error("remote vault response did not identify the downloaded revision")]
    MissingRemoteEtag,
    /// Reading the local vault bytes failed or the file changed under us
    /// before the push could start. Produced on the background sync task.
    #[error("Local vault changed before sync: {0}")]
    LocalVault(String),
    #[error("remote vault changed repeatedly while it was being downloaded")]
    UnstableRemoteDownload,
    /// The sign-in would not go into the keychain and the config written for
    /// it would not come back out. Its own error because the vault is left
    /// connected without a credential, and the way out is a button rather
    /// than a folder in Application Support.
    #[error(
        "could not save the sign-in for {account} ({source}), and the sync \
         configuration written for it could not be removed either ({removal}). \
         The vault is connected without a credential: open it and use \
         Disconnect to clear it."
    )]
    ConnectLeftConfigured {
        account: String,
        #[source]
        source: TokenError,
        removal: ConfigError,
    },
}

impl ServiceError {
    /// Whether a failed connect left the local vault on disk.
    ///
    /// The caller has to keep such a vault discoverable even when the flow
    /// it belonged to is gone: opening it is the only way to reach
    /// Disconnect and clear what was left behind.
    pub fn left_a_local_vault(&self) -> bool {
        matches!(self, Self::ConnectLeftConfigured { .. })
    }
}

/// Why a connect publication could not finish, and whether the local vault
/// has to survive it.
struct PublishFailure {
    error: ServiceError,
    /// Set when a config was written that could not be taken back. The vault
    /// then has to stay: a leftover config with no vault to open is a state
    /// Disconnect cannot be reached from.
    keep_vault: bool,
}

impl PublishFailure {
    /// Nothing of this connect survives, so rolling the staged vault back is
    /// the whole cleanup and retrying is the whole remedy.
    fn rolled_back(error: impl Into<ServiceError>) -> Self {
        Self {
            error: error.into(),
            keep_vault: false,
        }
    }

    /// What a token that would not store leaves behind, once the config
    /// written for it has been asked to go.
    ///
    /// If it went, nothing survives and retrying is the remedy. If it did
    /// not, the local vault has to stay: Disconnect is reached by opening
    /// the vault, so a leftover config with no vault to open is a state the
    /// app leads nowhere out of.
    fn after_token_failure(
        account: &str,
        error: TokenError,
        removal: Result<(), ConfigError>,
    ) -> Self {
        match removal {
            Ok(()) => Self::rolled_back(error),
            Err(removal) => Self {
                error: ServiceError::ConnectLeftConfigured {
                    account: account.to_string(),
                    source: error,
                    removal,
                },
                keep_vault: true,
            },
        }
    }
}

/// Prepared Connect result: enough to publish the encrypted local file and
/// sync credentials, then hand off to the unlock flow.
pub struct ConnectResult {
    pub config: SyncConfig,
    pub access_token: AccessToken,
    pub remote_bytes: Vec<u8>,
}

/// Result of `upload_after_save`: either we synced cleanly, or the server
/// already had a newer version and we've fetched it for conflict handling.
pub enum UploadAfterSave {
    Synced {
        new_etag: String,
        item: Option<DriveItem>,
    },
    Conflict {
        remote_bytes: Vec<u8>,
        remote_etag: String,
    },
}

/// Result of the on-startup `refresh_check`: lets the AppState decide
/// whether to nudge the user with "remote has new changes".
pub enum RefreshCheck {
    Same,
    RemoteAhead {
        remote_etag: String,
        item: DriveItem,
    },
}

/// Step 1 of connect: request a device code. Just wraps `auth::` so the
/// caller doesn't need to know about both modules.
pub fn request_device_code(
    tenant: Option<&str>,
) -> Result<auth::DeviceCodeChallenge, ServiceError> {
    Ok(auth::request_device_code(tenant)?)
}

/// Step 2 of connect, after sign-in: enumerate every `.kdbx` file the
/// user has access to (across all SharePoint sites + personal OneDrive).
/// Returned list is sorted newest-first; name is the deterministic tie-breaker.
pub fn list_kdbx_files(token: &AccessToken) -> Result<Vec<DriveItemHit>, ServiceError> {
    let mut hits = graph::search_kdbx_files(token)?;
    sort_kdbx_files(&mut hits);
    Ok(hits)
}

pub(super) fn sort_kdbx_files(hits: &mut [DriveItemHit]) {
    // Graph returns lastModifiedDateTime as ISO 8601 UTC, whose lexical order
    // is chronological. Reversing the comparison puts newest entries first
    // and naturally leaves missing timestamps (empty strings) at the bottom.
    hits.sort_by(|a, b| {
        b.last_modified
            .cmp(&a.last_modified)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
}

/// Prepare step 3 of Connect without persistent side effects. The caller
/// publishes the result only after verifying that the operation is current.
///
/// Uses the etag from the download response (not from the search hit) so
/// our `last_etag` is exactly the version that produced these bytes -
/// race-free with the next upload.
pub fn prepare_connect_picked(
    hit: &DriveItemHit,
    token: AccessToken,
    tenant: Option<String>,
    local_path: &Path,
) -> Result<ConnectResult, ServiceError> {
    let user = graph::me(&token)?;
    let (remote_bytes, etag_from_download) =
        download_versioned(&hit.drive_id, &hit.item_id, &token)?;

    let cfg = SyncConfig {
        schema_version: 2,
        provider: SyncProvider::SharePoint,
        account_email: user.email,
        site_id: hit.site_id.clone(),
        drive_id: hit.drive_id.clone(),
        item_id: hit.item_id.clone(),
        last_etag: etag_from_download,
        local_path: local_path.to_path_buf(),
        remote_url: hit.web_url.clone(),
        authenticated_at: now_unix(),
        tenant,
        remote_bookmark: None,
        // The download is what the local file is about to become, so the two
        // start out identical.
        uploaded_local_revision: Some(crate::sync::config::local_revision(&remote_bytes)),
    };
    Ok(ConnectResult {
        config: cfg,
        access_token: token,
        remote_bytes,
    })
}

/// Prepare an iCloud Drive file selected by the user for the same
/// local-copy/unlock flow used by SharePoint.
pub fn prepare_icloud_connect(
    remote_path: &Path,
    local_path: &Path,
) -> Result<ConnectResult, ServiceError> {
    let bookmark = icloud::create_bookmark(remote_path)?;
    let remote = icloud::read(&bookmark)?;
    let config = SyncConfig::new_icloud(
        local_path.to_path_buf(),
        remote.path,
        remote.refreshed_bookmark,
        remote.revision,
    );
    Ok(ConnectResult {
        config,
        access_token: AccessToken::provider_placeholder(),
        remote_bytes: remote.bytes,
    })
}

/// Publish an already-open local vault to a brand-new iCloud Drive path.
/// The local vault remains the working copy. If config persistence fails,
/// remove only the remote whose bytes still match this publication.
pub fn publish_icloud_binding(
    local_path: &Path,
    remote_path: &Path,
    local_bytes: &Arc<Vec<u8>>,
) -> Result<SyncConfig, ServiceError> {
    if config::load(local_path)?.is_some() {
        return Err(io_error(
            local_path,
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "sync configuration already exists for this local vault",
            ),
        ));
    }
    let remote = icloud::create_remote(remote_path, local_bytes)?;
    let config = SyncConfig::new_icloud(
        local_path.to_path_buf(),
        remote.path.clone(),
        remote.refreshed_bookmark,
        remote.revision.clone(),
    );
    if let Err(error) = config::save(&config) {
        if icloud::read(
            config
                .remote_bookmark
                .as_deref()
                .expect("iCloud config always has bookmark"),
        )
        .is_ok_and(|current| current.revision == remote.revision)
        {
            let _ = fs::remove_file(&remote.path);
        }
        return Err(error.into());
    }
    Ok(config)
}

/// Publish a prepared Connect result transactionally. The caller only starts
/// this while the operation is current; once publication begins it either
/// rolls back the local file on error or completes as a discoverable vault.
pub fn persist_connect_picked(result: &ConnectResult) -> Result<(), ServiceError> {
    // A copy that is gone comes back to its place, and the new record takes
    // that of the old one as a whole.
    if config::load(&result.config.local_path)?
        .is_some_and(|old| !old.is_of_the_same_vault(&result.config))
    {
        return Err(already_configured(&result.config.local_path));
    }
    let mut staged = StagedVault::new(&result.config.local_path, &result.remote_bytes)?;
    staged.publish()?;
    // The config and the token are one write as far as anyone else is
    // concerned. Two holds let another process disconnect the vault in
    // between and left this connect reporting success over a binding that
    // had already been removed, and they left the rollback able to fail for
    // lock reasons, which is the one way it must not fail.
    match super::lock::held(super::lock::INTERACTIVE, || publish_binding(result)) {
        Ok(Ok(())) => {}
        Ok(Err(failure)) => {
            if failure.keep_vault {
                staged.commit();
            }
            return Err(failure.error);
        }
        Err(reason) => return Err(ConfigError::from(reason).into()),
    }
    staged.commit();
    Ok(())
}

/// Write the binding: the config, then the token that belongs to it. Runs
/// inside the cross-process lock, so every read and write here is unlocked.
///
/// The config goes first because it is the half that can be taken back. A
/// refresh token is account-scoped, so removing one signs out every other
/// vault bound to the same account; a config belongs to this vault alone.
fn publish_binding(result: &ConnectResult) -> Result<(), PublishFailure> {
    // The guard from the caller, asked again where it means something: two
    // processes that both passed the unlocked check must not both write.
    let old = match config::load_unlocked(&result.config.local_path) {
        Ok(Some(old)) if !old.is_of_the_same_vault(&result.config) => {
            return Err(PublishFailure::rolled_back(already_configured(
                &result.config.local_path,
            )));
        }
        Ok(old) => old,
        Err(error) => return Err(PublishFailure::rolled_back(error)),
    };
    if let Err(error) = config::save_unlocked(&result.config) {
        return Err(PublishFailure::rolled_back(error));
    }
    if result.config.provider != SyncProvider::SharePoint {
        return Ok(());
    }
    let Err(error) = tokens::store_unlocked(
        &result.config.account_email,
        &result.access_token.refresh_token,
    ) else {
        return Ok(());
    };
    // A config with no token is not a state to leave behind: the next
    // attempt meets the guard above and cannot get past it. One that was
    // there before comes back.
    Err(PublishFailure::after_token_failure(
        &result.config.account_email,
        error,
        match old {
            Some(old) => config::save_unlocked(&old),
            None => config::delete_unlocked(&result.config.local_path),
        },
    ))
}

fn already_configured(local_path: &Path) -> ServiceError {
    io_error(
        local_path,
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "sync configuration already exists for this local vault",
        ),
    )
}

/// Prepare re-authentication for a vault whose refresh token expired. Takes
/// the existing `SyncConfig` and a fresh interactive token, then:
///   1. verifies the re-authed account matches `config.account_email`
///      (case-insensitive) - refuses with `AccountMismatch` otherwise, so
///      we never store a token that can't reach the bound drive item;
///   2. re-stamps `authenticated_at` in memory.
///
/// Persistence is deliberately deferred to `persist_reconnect_rebind`, which
/// the caller runs only while its cancellation gate still owns the operation.
pub fn prepare_reconnect_rebind(
    mut config: SyncConfig,
    token: &AccessToken,
) -> Result<SyncConfig, ServiceError> {
    let user = graph::me(token)?;
    if !user.email.eq_ignore_ascii_case(&config.account_email) {
        return Err(ServiceError::AccountMismatch {
            expected: config.account_email,
            got: user.email,
        });
    }
    config.authenticated_at = now_unix();
    Ok(config)
}

/// Publish a prepared reconnect while the caller holds its operation gate.
pub fn persist_reconnect_rebind(
    config: &SyncConfig,
    token: &AccessToken,
) -> Result<(), ServiceError> {
    tokens::store(&config.account_email, &token.refresh_token)?;
    config::save(config)?;
    Ok(())
}

struct StagedVault {
    target: PathBuf,
    temp: PathBuf,
    temp_identity: Option<FileIdentity>,
    published_identity: Option<FileIdentity>,
    keep_target: bool,
}

impl StagedVault {
    fn new(target: &Path, bytes: &[u8]) -> Result<Self, ServiceError> {
        if fs::symlink_metadata(target).is_ok() {
            return Err(io_error(
                target,
                io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "refusing to replace an existing local vault",
                ),
            ));
        }

        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        let file_name = target.file_name().ok_or_else(|| {
            io_error(
                target,
                io::Error::new(io::ErrorKind::InvalidInput, "vault path has no file name"),
            )
        })?;
        let seq = CONNECT_TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(
            ".{}.ferrispass-connect-{}-{seq}.tmp",
            file_name.to_string_lossy(),
            std::process::id()
        ));

        let mut file = private_create_new(&temp)?;
        file.write_all(bytes)
            .map_err(|error| io_error(&temp, error))?;
        file.sync_all().map_err(|error| io_error(&temp, error))?;
        let temp_identity =
            FileIdentity::from_metadata(file.metadata().map_err(|error| io_error(&temp, error))?);

        Ok(Self {
            target: target.to_path_buf(),
            temp,
            temp_identity,
            published_identity: None,
            keep_target: false,
        })
    }

    fn publish(&mut self) -> Result<(), ServiceError> {
        self.published_identity = match fs::hard_link(&self.temp, &self.target) {
            Ok(()) => self.temp_identity,
            Err(error) if error.kind() == io::ErrorKind::Unsupported => self.publish_by_copy()?,
            Err(error) => return Err(io_error(&self.target, error)),
        };
        Ok(())
    }

    fn publish_by_copy(&self) -> Result<Option<FileIdentity>, ServiceError> {
        let mut created_identity = None;
        let result = (|| {
            let mut source =
                fs::File::open(&self.temp).map_err(|error| io_error(&self.temp, error))?;
            let mut target = private_create_new(&self.target)?;
            created_identity = FileIdentity::from_metadata(
                target
                    .metadata()
                    .map_err(|error| io_error(&self.target, error))?,
            );
            io::copy(&mut source, &mut target).map_err(|error| io_error(&self.target, error))?;
            target
                .sync_all()
                .map_err(|error| io_error(&self.target, error))
        })();
        if result.is_err()
            && created_identity.is_some_and(|identity| identity.matches(&self.target))
        {
            let _ = fs::remove_file(&self.target);
        }
        result.map(|()| created_identity)
    }

    fn commit(mut self) {
        self.keep_target = true;
        let _ = fs::remove_file(&self.temp);
        #[cfg(unix)]
        if let Some(parent) = self.target.parent() {
            let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
        }
    }
}

impl Drop for StagedVault {
    fn drop(&mut self) {
        if !self.keep_target
            && self
                .published_identity
                .is_some_and(|identity| identity.matches(&self.target))
        {
            let _ = fs::remove_file(&self.target);
        }
        let _ = fs::remove_file(&self.temp);
    }
}

#[derive(Clone, Copy)]
struct FileIdentity {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
}

impl FileIdentity {
    fn read(path: &Path) -> Option<Self> {
        fs::symlink_metadata(path)
            .ok()
            .and_then(Self::from_metadata)
    }

    fn from_metadata(metadata: fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Some(Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            })
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            None
        }
    }

    fn matches(self, path: &Path) -> bool {
        Self::read(path).is_some_and(|current| {
            #[cfg(unix)]
            {
                current.device == self.device && current.inode == self.inode
            }
            #[cfg(not(unix))]
            {
                let _ = current;
                false
            }
        })
    }
}

fn private_create_new(path: &Path) -> Result<fs::File, ServiceError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path).map_err(|error| io_error(path, error))
}

#[cfg(test)]
fn persist_downloaded_vault(target: &Path, bytes: &[u8]) -> Result<(), ServiceError> {
    let mut staged = StagedVault::new(target, bytes)?;
    staged.publish()?;
    staged.commit();
    Ok(())
}

fn io_error(path: &Path, source: io::Error) -> ServiceError {
    ServiceError::Io {
        path: path.to_path_buf(),
        source,
    }
}

static CONNECT_TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Push local bytes to SharePoint with optimistic-concurrency guard.
/// On 412, fetches the remote bytes so the caller can build a conflict
/// report without an extra round-trip from the UI thread.
pub fn upload_after_save(
    config: &SyncConfig,
    token: &AccessToken,
    local_bytes: &Arc<Vec<u8>>,
) -> Result<UploadAfterSave, ServiceError> {
    if config.provider == SyncProvider::ICloudDrive {
        let bookmark = config
            .remote_bookmark
            .as_deref()
            .ok_or_else(|| ICloudError::Bookmark("binding has no bookmark".into()))?;
        return match icloud::publish(bookmark, &config.last_etag, local_bytes) {
            Ok(remote) => Ok(UploadAfterSave::Synced {
                new_etag: remote.revision,
                item: None,
            }),
            Err(ICloudError::Conflict) => {
                let remote = icloud::read(bookmark)?;
                Ok(UploadAfterSave::Conflict {
                    remote_bytes: remote.bytes,
                    remote_etag: remote.revision,
                })
            }
            Err(error) => Err(error.into()),
        };
    }
    if config.last_etag.trim().is_empty() {
        // Legacy configs (pre-etag-hardening) can carry an empty revision.
        // Failing hard here would wedge every future push with no self-heal -
        // the Failed-recovery tick only retries the push, never pulls. Route
        // through the conflict path instead: the caller's merge machinery
        // re-downloads the remote and persists a fresh, non-empty etag.
        let (remote_bytes, remote_etag) =
            download_versioned(&config.drive_id, &config.item_id, token)?;
        return Ok(UploadAfterSave::Conflict {
            remote_bytes,
            remote_etag,
        });
    }
    let outcome = graph::upload_content(
        &config.drive_id,
        &config.item_id,
        local_bytes,
        Some(&config.last_etag),
        token,
    )?;
    match outcome {
        UploadOutcome::Ok { new_etag, item } => Ok(UploadAfterSave::Synced {
            new_etag,
            item: Some(item),
        }),
        UploadOutcome::Conflict => {
            let (remote_bytes, etag) =
                download_versioned(&config.drive_id, &config.item_id, token)?;
            Ok(UploadAfterSave::Conflict {
                remote_bytes,
                remote_etag: etag,
            })
        }
    }
}

impl ServiceError {
    /// How long the provider asked us to wait, if this failure was a throttle.
    /// `Some(None)` would be ambiguous, so an unparsable or absent
    /// `Retry-After` still returns `Some` with the caller's own backoff left
    /// to fill in.
    pub fn throttle_retry_after(&self) -> Option<Option<Duration>> {
        match self {
            ServiceError::Graph(GraphError::Throttled { retry_after }) => Some(*retry_after),
            _ => None,
        }
    }

    /// The request never reached the server, or its answer never came back.
    /// The user's action is the same for all of these (check the network, the
    /// VPN, the proxy) and quite different from an auth or a merge failure.
    pub fn is_network(&self) -> bool {
        self.network_kind().is_some()
    }

    /// How the wire failed, when it was the wire. The variant is carried
    /// through from the transport rather than recovered from message text,
    /// so the message the user reads can name the actual failure.
    pub fn network_kind(&self) -> Option<crate::sync::http::NetworkErrorKind> {
        match self {
            ServiceError::Graph(GraphError::Network { kind, .. })
            | ServiceError::Auth(AuthError::Network { kind, .. }) => Some(*kind),
            // A coordination failure is the local iCloud daemon, not a
            // network the user can check.
            _ => None,
        }
    }
}

/// On app launch: compare the cached etag to what's currently on the server.
/// Cheap (one metadata fetch, no body download). Used to nudge the user
/// when another device wrote since they last synced.
impl ServiceError {
    /// Whether this is another FerrisPass process holding the sync state
    /// rather than anything wrong. Waiting and asking again is then the whole
    /// remedy, and the caller should not tell the user their sync broke.
    pub fn is_busy(&self) -> bool {
        match self {
            Self::Config(error) => error.is_busy(),
            Self::Tokens(error) => error.is_busy(),
            _ => false,
        }
    }
}

pub fn refresh_check(
    config: &SyncConfig,
    token: &AccessToken,
) -> Result<RefreshCheck, ServiceError> {
    if config.provider == SyncProvider::ICloudDrive {
        let bookmark = config
            .remote_bookmark
            .as_deref()
            .ok_or_else(|| ICloudError::Bookmark("binding has no bookmark".into()))?;
        // One read, not a probe and then a read: `probe` reads the whole file
        // to compute the revision it compares, so asking it first meant
        // reading the vault twice on every tick that found a change.
        let remote = icloud::read(bookmark)?;
        return if remote.revision != config.last_etag {
            Ok(RefreshCheck::RemoteAhead {
                remote_etag: remote.revision,
                item: DriveItem {
                    id: String::new(),
                    name: remote
                        .path
                        .file_name()
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
                    etag: String::new(),
                    last_modified: String::new(),
                },
            })
        } else {
            Ok(RefreshCheck::Same)
        };
    }
    let item = graph::get_item_metadata(&config.drive_id, &config.item_id, token)?;
    if item.etag == config.last_etag {
        Ok(RefreshCheck::Same)
    } else {
        Ok(RefreshCheck::RemoteAhead {
            remote_etag: item.etag.clone(),
            item,
        })
    }
}

/// Download the current remote bytes plus the ETag that produced them.
/// Used by the auto-sync *pull* path after `refresh_check` reports the
/// server moved ahead - we fetch the body and hand it to the same merge
/// machinery the 412-conflict path uses. Falls back to a metadata
/// round-trip for the ETag on the rare occasion the content response
/// omits the header (mirrors `upload_after_save`'s conflict branch).
pub fn download_remote(
    config: &SyncConfig,
    token: &AccessToken,
) -> Result<(Vec<u8>, String), ServiceError> {
    if config.provider == SyncProvider::ICloudDrive {
        let bookmark = config
            .remote_bookmark
            .as_deref()
            .ok_or_else(|| ICloudError::Bookmark("binding has no bookmark".into()))?;
        let remote = icloud::read(bookmark)?;
        return Ok((remote.bytes, remote.revision));
    }
    download_versioned(&config.drive_id, &config.item_id, token)
}

/// Download bytes together with the exact revision that produced them.
/// Graph normally returns ETag on the content response. If a proxy strips it,
/// a metadata value fetched only *after* the body is unsafe: the item may have
/// changed between those requests. In that rare case we bracket a fresh
/// download with equal, non-empty metadata ETags and discard unstable bodies.
fn download_versioned(
    drive_id: &str,
    item_id: &str,
    token: &AccessToken,
) -> Result<(Vec<u8>, String), ServiceError> {
    let (bytes, etag) = graph::download_content(drive_id, item_id, token)?;
    if !etag.trim().is_empty() {
        return Ok((bytes, etag));
    }

    for _ in 0..2 {
        let before = graph::get_item_metadata(drive_id, item_id, token)?.etag;
        if before.trim().is_empty() {
            return Err(ServiceError::MissingRemoteEtag);
        }
        let (bytes, header_etag) = graph::download_content(drive_id, item_id, token)?;
        if !header_etag.trim().is_empty() {
            return Ok((bytes, header_etag));
        }
        let after = graph::get_item_metadata(drive_id, item_id, token)?.etag;
        if stable_fallback_etag(&before, &after) {
            return Ok((bytes, before));
        }
    }

    Err(ServiceError::UnstableRemoteDownload)
}

fn stable_fallback_etag(before: &str, after: &str) -> bool {
    !before.trim().is_empty() && before == after
}

/// Refresh the access token using the keychain-stored refresh token.
/// On `InvalidGrant` the refresh token is gone forever - caller should
/// transition the UI to "reconnect required".
pub fn refresh_access_token(
    account_email: &str,
    tenant: Option<&str>,
) -> Result<AccessToken, ServiceError> {
    let refresh = tokens::load(account_email)?.ok_or_else(|| {
        ServiceError::Auth(AuthError::InvalidGrant(Some(
            "no stored refresh token for this account".into(),
        )))
    })?;
    let token = auth::refresh(&refresh, tenant)?;
    // Microsoft sometimes rotates the refresh token; persist whatever came
    // back, but only while the one we refreshed from is still the one stored.
    // This runs on a background task and can finish after the user has
    // disconnected, which deleted the entry, or after they have connected the
    // same account again, which wrote a newer one.
    if token.refresh_token != refresh {
        // A `false` here means something else already wrote a newer token for
        // this account: another vault on the same account refreshing at the
        // same moment, or a reconnect. Theirs is the one to keep, and ours
        // has served its purpose, so this is not an error to report.
        let _stored = tokens::replace(account_email, &refresh, &token.refresh_token)?;
    }
    Ok(token)
}

/// Make sure `token` is fresh enough to use; refresh in-place if not.
/// Slack of 60 s rides out clock skew + a typical Graph round-trip.
pub fn ensure_fresh(
    token: AccessToken,
    account_email: &str,
    tenant: Option<&str>,
) -> Result<AccessToken, ServiceError> {
    if token.is_near_expiry(std::time::Duration::from_secs(60)) {
        refresh_access_token(account_email, tenant)
    } else {
        Ok(token)
    }
}

/// Restore the runtime credential/state required by a persisted provider.
/// iCloud authentication belongs to macOS, so validating the bookmark is the
/// equivalent of SharePoint's refresh-token exchange.
pub fn restore_provider(config: &mut SyncConfig) -> Result<AccessToken, ServiceError> {
    match config.provider {
        SyncProvider::SharePoint => {
            refresh_access_token(&config.account_email, config.tenant.as_deref())
        }
        SyncProvider::ICloudDrive => {
            let bookmark = config
                .remote_bookmark
                .as_deref()
                .ok_or_else(|| ICloudError::Bookmark("binding has no bookmark".into()))?;
            let remote = icloud::read(bookmark)?;
            config.remote_url = remote.path.display().to_string();
            config.remote_bookmark = Some(remote.refreshed_bookmark);
            config.mark_current_schema();
            Ok(AccessToken::provider_placeholder())
        }
    }
}

pub fn ensure_provider_ready(
    config: &SyncConfig,
    token: AccessToken,
) -> Result<AccessToken, ServiceError> {
    match config.provider {
        SyncProvider::SharePoint => {
            ensure_fresh(token, &config.account_email, config.tenant.as_deref())
        }
        SyncProvider::ICloudDrive => Ok(token),
    }
}

/// Tear down one vault's sync binding. The vault-local config is removed
/// first, so a later Keychain failure cannot silently reconnect it on restart.
/// The account-level refresh token stays while another vault still uses it.
///
/// All of it is one hold of the lock. A vault that is connected with the same
/// account comes before the question who else uses it, or after the removal,
/// and keeps the token it has just got.
pub fn disconnect(config: &SyncConfig) -> Result<(), ServiceError> {
    super::lock::held(super::lock::INTERACTIVE, || {
        config::delete_unlocked(&config.local_path)?;
        if config.provider == SyncProvider::SharePoint
            && !config::has_account_binding(&config.account_email)?
        {
            tokens::delete_unlocked(&config.account_email)?;
        }
        Ok(())
    })
    .unwrap_or_else(|reason| Err(ConfigError::from(reason).into()))
}

/// Wall-clock "now" as Unix seconds, or `None` if the system clock is set
/// before the epoch (effectively never). Stamped onto `SyncConfig` at
/// interactive sign-in so the UI can show how long the grant has lived.
fn now_unix() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs())
}

/// Helper for the AppState side: read local bytes for upload, surfacing a
/// typed io error so we don't have to thread `std::io::Error` through every
/// caller. Keeps the upload entrypoint single-arg.
pub fn read_local(path: &Path) -> Result<Vec<u8>, ServiceError> {
    std::fs::read(path).map_err(|source| ServiceError::Io {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        AccessToken, ConfigError, ConnectResult, PublishFailure, SyncConfig, SyncProvider,
        TokenError, disconnect, persist_connect_picked, persist_downloaded_vault, sort_kdbx_files,
        stable_fallback_etag,
    };
    use crate::sync::graph::DriveItemHit;
    use crate::sync::{config, lock, tokens};

    /// Another vault can be connected with the same account at that moment. If
    /// it came between the question who else needs the sign-in and the removal,
    /// it would lose the one it has just got.
    #[test]
    fn the_last_vault_of_an_account_takes_the_sign_in_with_it_in_one_step() {
        let keychain = tokens::fake::empty();
        let account = "one-step@ferrispass.invalid";
        let vault = |name: &str| SyncConfig {
            provider: SyncProvider::SharePoint,
            account_email: account.into(),
            ..SyncConfig::new_icloud(
                format!("/one-step/{name}.kdbx").into(),
                "/there".into(),
                "bookmark".into(),
                "revision".into(),
            )
        };
        let (first, last) = (vault("first"), vault("last"));
        config::save(&first).unwrap();
        config::save(&last).unwrap();
        tokens::store(account, "sign-in").unwrap();

        for (vault, stays) in [(&first, Some("sign-in")), (&last, None)] {
            let before = lock::holds();
            disconnect(vault).unwrap();
            assert_eq!(lock::holds() - before, 1);
            assert_eq!(config::load(&vault.local_path).unwrap(), None);
            assert_eq!(keychain.read(account).unwrap().as_deref(), stays);
        }
    }

    /// A place that has a record is free only for the vault the record is
    /// about, and only while its copy is gone. A step that fails leaves the
    /// record as it was.
    #[test]
    fn a_record_gives_way_only_to_its_own_vault() {
        let folder = tempfile::tempdir().unwrap();
        let place = folder.path().join("Haus.kdbx");
        let record = |item: &str, etag: &str| -> SyncConfig {
            serde_json::from_value(serde_json::json!({
                "provider": "SharePoint", "account_email": "a@b.test", "site_id": "",
                "drive_id": "drive", "item_id": item, "last_etag": etag,
                "local_path": place, "remote_url": "",
            }))
            .unwrap()
        };
        let connect = |item: &str, etag: &str| {
            persist_connect_picked(&ConnectResult {
                config: record(item, etag),
                access_token: AccessToken::provider_placeholder(),
                remote_bytes: b"a vault".to_vec(),
            })
        };
        let on_record = || config::load(&place).unwrap();
        let old = record("own", "old");
        config::save(&old).unwrap();

        tokens::fake::empty();
        assert!(connect("another", "new").is_err());
        assert_eq!((on_record(), place.exists()), (Some(old.clone()), false));
        tokens::fake::denied();
        let before = lock::holds();
        assert!(connect("own", "new").is_err());
        let holds = lock::holds() - before;
        assert_eq!(holds, 2, "one to look, one to write and to take it back");
        assert_eq!((on_record(), place.exists()), (Some(old), false));
        tokens::fake::empty();
        assert!(connect("own", "new").is_ok());
        let new = record("own", "new");
        assert_eq!((on_record(), place.exists()), (Some(new.clone()), true));
        assert!(connect("own", "newer").is_err(), "its copy is there");
        assert_eq!(on_record(), Some(new));
    }

    /// Disconnect is reached by opening the vault, so a config that would not
    /// go has to keep the vault that leads to it. Rolling the vault back
    /// there left the leftover config reachable only through Application
    /// Support, and the next Connect refusing with "already configured".
    #[test]
    fn a_config_that_will_not_go_keeps_the_vault_that_reaches_disconnect() {
        let removed = PublishFailure::after_token_failure("a@b.test", TokenError::Busy, Ok(()));
        assert!(
            !removed.keep_vault,
            "a connect that left nothing behind leaves no vault either"
        );

        let stuck = PublishFailure::after_token_failure(
            "a@b.test",
            TokenError::Busy,
            Err(ConfigError::NoSupportDir("$HOME not set".into())),
        );
        assert!(stuck.keep_vault);
        let told = stuck.error.to_string();
        assert!(told.contains("a@b.test"), "it names the account: {told}");
        assert!(told.contains("Disconnect"), "and the way out: {told}");
    }

    /// The publication decides whether the vault survives, the connect
    /// callback decides whether to keep it findable, and the two read the
    /// same fact from different sides. They have to agree: a vault kept on
    /// disk and left out of Recents is one the user cannot reach, and the
    /// message telling them to open it goes to a screen that is gone.
    #[test]
    fn a_failure_that_keeps_the_vault_says_so_to_its_caller() {
        let stuck = PublishFailure::after_token_failure(
            "a@b.test",
            TokenError::Busy,
            Err(ConfigError::NoSupportDir("$HOME not set".into())),
        );
        assert_eq!(stuck.keep_vault, stuck.error.left_a_local_vault());

        let removed = PublishFailure::after_token_failure("a@b.test", TokenError::Busy, Ok(()));
        assert_eq!(removed.keep_vault, removed.error.left_a_local_vault());
    }

    fn search_hit(name: &str, last_modified: &str) -> DriveItemHit {
        DriveItemHit {
            item_id: name.into(),
            site_id: "site".into(),
            drive_id: "drive".into(),
            name: name.into(),
            web_url: String::new(),
            path: String::new(),
            last_modified: last_modified.into(),
        }
    }

    #[test]
    fn kdbx_picker_results_are_sorted_newest_first() {
        let mut hits = vec![
            search_hit("older.kdbx", "2026-04-29T12:00:00Z"),
            search_hit("missing-date.kdbx", ""),
            search_hit("z-new.kdbx", "2026-05-01T08:30:00Z"),
            search_hit("a-new.kdbx", "2026-05-01T08:30:00Z"),
        ];

        sort_kdbx_files(&mut hits);

        assert_eq!(
            hits.iter().map(|hit| hit.name.as_str()).collect::<Vec<_>>(),
            [
                "a-new.kdbx",
                "z-new.kdbx",
                "older.kdbx",
                "missing-date.kdbx"
            ]
        );
    }

    #[test]
    fn fallback_etag_requires_the_same_non_empty_revision() {
        assert!(stable_fallback_etag("\"item,7\"", "\"item,7\""));
        assert!(!stable_fallback_etag("", ""));
        assert!(!stable_fallback_etag("   ", "   "));
        assert!(!stable_fallback_etag("\"item,7\"", "\"item,8\""));
    }

    #[test]
    fn downloaded_vault_is_published_without_clobbering() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("vault.kdbx");

        persist_downloaded_vault(&target, b"first").expect("publish vault");
        assert_eq!(std::fs::read(&target).expect("read vault"), b"first");

        let error = persist_downloaded_vault(&target, b"second").expect_err("refuse clobber");
        assert!(error.to_string().contains("existing local vault"));
        assert_eq!(std::fs::read(&target).expect("read vault"), b"first");
    }

    #[cfg(unix)]
    #[test]
    fn downloaded_vault_uses_private_permissions() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("private.kdbx");
        persist_downloaded_vault(&target, b"encrypted").expect("publish vault");

        let mode = std::fs::metadata(target)
            .expect("vault metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn uncommitted_download_publication_rolls_back() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = dir.path().join("rolled-back.kdbx");
        {
            let mut staged = super::StagedVault::new(&target, b"encrypted").expect("stage");
            staged.publish().expect("publish");
            assert!(target.exists());
        }
        assert!(!target.exists());
    }
}
