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

mod there;

pub use there::tie_to_a_file_there;

use crate::sync::auth::{self, AccessToken, AuthError};
use crate::sync::config::{self, ConfigError, LastExchange, SyncConfig, SyncProvider};
use crate::sync::graph::new_file::{self, NotMade};
use crate::sync::graph::{self, DriveItem, DriveItemHit, GraphError, UploadOutcome, User};
use crate::sync::icloud::{self, ICloudError};
use crate::sync::sign_in::{self, Opener};
use crate::sync::tokens::TokenError;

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
    /// this vault is bound to. Nothing was changed: the user can sign in with
    /// the original account, or Disconnect and Connect afresh.
    #[error(
        "signed in as {got}, but this vault is connected to {expected}. \
         Sign in with the original account, or Disconnect and reconnect to pick a different file."
    )]
    AccountMismatch { expected: String, got: String },
    /// The same, and nobody would see it from the two addresses: a private and
    /// a work account can have the same one.
    #[error(
        "signed in with another Microsoft account that has the same address, {0}. \
         Sign in with the one this vault is connected to."
    )]
    AccountOfTheSameAddress(String),
    /// The settings don't say which account it was, and this one does not get
    /// to the file.
    #[error("{0} cannot open the file of this vault in SharePoint or OneDrive")]
    FileRefused(String),
    /// Only the upload was refused. Nobody has asked whether the account can
    /// read the file.
    #[error("the account is not allowed to change the file of this vault: {0}")]
    MayNotChange(#[source] GraphError),
    #[error("the sync settings of this vault have changed meanwhile. Try again.")]
    SettingsChanged,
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

/// Prepared Reconnect result: whose sign-in it is by now, for a vault whose
/// settings were `before` when that began.
pub struct SignedInAgain {
    before: SyncConfig,
    user: User,
    opener: Opener,
}

impl SignedInAgain {
    pub fn into_access_token(self) -> AccessToken {
        self.opener.token
    }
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
    Same {
        is_shared: bool,
    },
    RemoteAhead {
        remote_etag: String,
        is_shared: bool,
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
    let looked = keepass::db::Times::now();
    let (remote_bytes, etag_from_download) =
        download_versioned(&hit.drive_id, &hit.item_id, &token)?;

    let cfg = SyncConfig {
        schema_version: 2,
        provider: SyncProvider::SharePoint,
        account_id: user.id,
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
        last_exchange: LastExchange::at(Some(looked)),
        only_mine: false,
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
    let looked = keepass::db::Times::now();
    let remote = icloud::read(&bookmark)?;
    let mut config = SyncConfig::new_icloud(
        local_path.to_path_buf(),
        remote.path,
        remote.refreshed_bookmark,
        remote.revision,
    );
    config.last_exchange = LastExchange::at(Some(looked));
    Ok(ConnectResult {
        config,
        access_token: AccessToken::provider_placeholder(),
        remote_bytes: remote.bytes,
    })
}

/// Publish an already-open local vault to a brand-new iCloud Drive path.
/// The local vault remains the working copy. If config persistence fails,
/// remove only the remote whose bytes still match this publication.
/// [`take_back_from_icloud`] undoes it, but not the folder. That one is returned
/// if it was made for the copy.
pub fn publish_icloud_binding(
    local_path: &Path,
    remote_path: &Path,
    local_bytes: &Arc<Vec<u8>>,
) -> Result<(SyncConfig, Option<PathBuf>), NotCopied> {
    let has_none = |found: Option<SyncConfig>| match found {
        Some(_) => Err(already_configured(local_path)),
        None => Ok(()),
    };
    has_none(config::load(local_path).map_err(ServiceError::from)?)?;
    let remote = icloud::create_remote(remote_path, local_bytes).map_err(|why| match why {
        ICloudError::Stays { path, why } => NotCopied::CopyStays {
            why: Box::new(ServiceError::ICloud(*why)),
            place: path.display().to_string(),
        },
        why => ServiceError::from(why).into(),
    })?;
    let config = SyncConfig::new_icloud(
        local_path.to_path_buf(),
        remote.path.clone(),
        remote.refreshed_bookmark,
        remote.revision.clone(),
    );
    let tied: Result<(), ServiceError> = super::lock::held(super::lock::INTERACTIVE, || {
        // Another FerrisPass can have connected it meanwhile.
        has_none(config::load_unlocked(local_path)?)?;
        Ok(config::write_unlocked(&config)?)
    })
    .unwrap_or_else(|reason| Err(ConfigError::from(reason).into()));
    let Err(why) = tied else {
        return Ok((config, remote.new_folder));
    };
    Err(match take_back_the_file(&config, &[]) {
        Ok(()) => {
            if let Some(folder) = remote.new_folder {
                icloud::remove_if_empty(&folder);
            }
            why.into()
        }
        Err(_) => copy_stays(&config, why),
    })
}

/// Undoes [`publish_icloud_binding`], which returned `made`, for somebody who
/// cancels. Only while the copy has what this vault has sent. Otherwise it is in
/// use already on another Mac. If the vault has other settings by now or none,
/// only the copy goes.
///
/// Not for a vault that has a change of another Mac in it already: what it has
/// sent is theirs as well then. The app knows that before it merges.
///
/// After [`NotCopied::Before`] nothing is undone, and the two are still tied.
pub fn take_back_from_icloud(made: &SyncConfig) -> Result<(), NotCopied> {
    super::lock::held(super::lock::INTERACTIVE, || {
        let vault = &made.local_path;
        let now = config::load_unlocked(vault).map_err(ServiceError::from)?;
        let now = now.filter(|now| config::same_relationship(now, made));
        if let Some(now) = &now {
            // The app notes no sync here that somebody can still cancel. So the
            // command line has synced it, perhaps with a change of another Mac.
            if now.last_etag != made.last_etag {
                return Err(ServiceError::from(ICloudError::Conflict).into());
            }
            config::delete_unlocked(vault).map_err(ServiceError::from)?;
        }
        // Its first sync can just have sent what was saved meanwhile. Nobody has
        // noted that yet, and it is still the file.
        let sent = read_local(vault).map(|bytes| icloud::revision(&bytes));
        let sent: Vec<String> = sent.into_iter().collect();
        let Err(why) = take_back_the_file(made, &sent) else {
            return Ok(());
        };
        Err(match now.map(|now| config::write_unlocked(&now)) {
            Some(Ok(())) => why.into(),
            None | Some(Err(_)) => copy_stays(made, why),
        })
    })
    .unwrap_or_else(|reason| Err(ServiceError::from(ConfigError::from(reason)).into()))
}

/// Undoes the other half of a new copy: the vault does not sync with it any more,
/// as after [`disconnect`], and the copy stays. If the vault has other settings by
/// now or none, nothing changes.
pub fn leave_the_copy(made: &SyncConfig) -> Result<(), StillConnected> {
    super::lock::held(super::lock::INTERACTIVE, || {
        let now = config::load_unlocked(&made.local_path)?;
        match now.filter(|now| config::same_relationship(now, made)) {
            Some(now) => disconnect_unlocked(&made.local_path, &now),
            None => Ok(()),
        }
    })
    .unwrap_or_else(|reason| Err(ConfigError::from(reason).into()))
}

/// `sent` are the versions that came after the first one.
fn take_back_the_file(made: &SyncConfig, sent: &[String]) -> Result<(), ServiceError> {
    let bookmark = made.remote_bookmark.as_deref().unwrap_or_default();
    let path = Path::new(&made.remote_url);
    for revision in [&made.last_etag].into_iter().chain(sent) {
        match icloud::take_back(bookmark, path, revision) {
            Err(ICloudError::Conflict) => {}
            ended => return Ok(ended?),
        }
    }
    Err(ICloudError::Conflict.into())
}

fn copy_stays(made: &SyncConfig, why: ServiceError) -> NotCopied {
    NotCopied::CopyStays {
        why: Box::new(why),
        place: made.remote_url.clone(),
    }
}

/// Why a vault has no copy in the cloud.
#[derive(Debug, Error)]
pub enum NotCopied {
    /// The vault is as it was.
    #[error(transparent)]
    Before(#[from] ServiceError),
    #[error(transparent)]
    NotMade(#[from] NotMade),
    /// The copy was made, and the settings or the sign-in could not be stored.
    /// The copy was not deleted then, or nobody knows whether it was, or somebody
    /// else can have made it. The vault is as it was.
    #[error("{why}. The copy can still be there, and this vault does not lead to it")]
    CopyStays {
        why: Box<ServiceError>,
        /// Its address, or its path in iCloud Drive.
        place: String,
    },
    /// The copy is there and the vault is tied to it, but without a sign-in: that
    /// could not be stored, and the settings could not be taken back.
    #[error("{why}")]
    WithoutSignIn {
        why: ServiceError,
        /// The settings.
        made: Box<SyncConfig>,
    },
    /// Somebody has changed the file since the look at it. Nothing was done.
    #[error("the file has changed since FerrisPass looked at it")]
    IsAnotherNow,
}

impl NotCopied {
    /// Whether there is a copy, or can be one.
    pub fn leaves_something(&self) -> bool {
        match self {
            Self::CopyStays { .. } | Self::WithoutSignIn { .. } => true,
            Self::NotMade(why) => matches!(why, NotMade::NobodyKnows),
            Self::Before(_) | Self::IsAnotherNow => false,
        }
    }

    /// Another FerrisPass has the lock, and nothing was done yet.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Before(error) if error.is_busy())
    }
}

/// `token`, or a new one if it can run out before [`copy_to_onedrive`] is done.
/// Somebody can have thought for an hour since the sign-in at `tenant`.
pub fn good_for_a_copy(
    token: AccessToken,
    tenant: Option<&str>,
) -> Result<AccessToken, ServiceError> {
    match token.is_near_expiry(Duration::from_secs(5 * 60)) {
        true => Ok(auth::refresh(&token.refresh_token, tenant)?),
        false => Ok(token),
    }
}

/// Puts a copy of the vault at `local_path` into the OneDrive of the account that
/// has just signed in, and ties both together. `name` is the one it gets there.
///
/// This asks Microsoft several times and sends the vault, so it holds the lock
/// only at the end.
pub fn copy_to_onedrive(
    local_path: &Path,
    name: &str,
    local_bytes: &Arc<Vec<u8>>,
    token: &AccessToken,
) -> Result<SyncConfig, NotCopied> {
    let has_none = |found: &Option<SyncConfig>| match found {
        Some(_) => Err(already_configured(local_path)),
        None => Ok(()),
    };
    has_none(&config::load(local_path).map_err(ServiceError::from)?)?;
    let user = graph::me(token).map_err(ServiceError::from)?;
    let copy = new_file::make(name, local_bytes, token)?;
    let config = SyncConfig {
        schema_version: 2,
        provider: SyncProvider::SharePoint,
        account_id: user.id,
        account_email: user.email,
        site_id: String::new(),
        drive_id: copy.drive_id.clone(),
        item_id: copy.item_id.clone(),
        last_etag: copy.etag.clone(),
        local_path: local_path.to_path_buf(),
        remote_url: copy.web_url.clone(),
        authenticated_at: now_unix(),
        // One's own OneDrive is where one signs in anyway.
        tenant: None,
        remote_bookmark: None,
        uploaded_local_revision: Some(config::local_revision(local_bytes)),
        last_exchange: LastExchange::default(),
        only_mine: false,
    };
    let mut found = None;
    let tied = super::lock::held(super::lock::INTERACTIVE, || {
        // Another FerrisPass can have connected it while this one sent it.
        found = config::load_unlocked(local_path).map_err(PublishFailure::rolled_back)?;
        has_none(&found).map_err(PublishFailure::rolled_back)?;
        write_binding(&config, None, &token.refresh_token)
    })
    .unwrap_or_else(|reason| Err(PublishFailure::rolled_back(ConfigError::from(reason))));
    match tied {
        Ok(()) => Ok(config),
        Err(failure) if failure.keep_vault => Err(NotCopied::WithoutSignIn {
            why: failure.error,
            made: Box::new(config),
        }),
        Err(failure) => {
            // That one can have sent the same vault, and what was found is its
            // copy.
            let is_theirs =
                found.is_some_and(|it| it.is_of_remote_file(&copy.drive_id, &copy.item_id));
            let is_as_before =
                is_theirs || (copy.is_ours && new_file::take_back(&copy, token).is_ok());
            Err(match is_as_before {
                true => failure.error.into(),
                false => NotCopied::CopyStays {
                    why: Box::new(failure.error),
                    place: copy.web_url,
                },
            })
        }
    }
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

/// Runs inside the cross-process lock, so every read and write here is
/// unlocked.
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
    let sign_in = &result.access_token.refresh_token;
    write_binding(&result.config, old.as_ref(), sign_in)
}

/// Write the binding: the config, then the token that belongs to it. What only
/// the `old` one needed goes. The caller has the lock.
///
/// The config goes first because it is the half that can be taken back without
/// asking macOS. One that was there before comes back.
fn write_binding(
    new: &SyncConfig,
    old: Option<&SyncConfig>,
    sign_in: &str,
) -> Result<(), PublishFailure> {
    // The other vaults matter only if `old` leaves a sign-in behind. Otherwise
    // settings of one of them that cannot be read are no reason to stop here.
    let leaves_one = old.is_some_and(|old| !sign_in::nobody_needs(old, &[new]).is_empty());
    let others = if leaves_one {
        config::others_than(&new.local_path).map_err(PublishFailure::rolled_back)?
    } else {
        Vec::new()
    };
    config::write_unlocked(new).map_err(PublishFailure::rolled_back)?;
    // A config with no token is not a state to leave behind: the next attempt
    // to connect meets the guard above and cannot get past it.
    sign_in::put(new, old, &others, sign_in).map_err(|error| {
        let taken_back = match old {
            Some(old) => config::write_unlocked(old),
            None => config::delete_unlocked(&new.local_path),
        };
        PublishFailure::after_token_failure(&new.account_email, error, taken_back)
    })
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
/// the existing `SyncConfig` and a fresh interactive token, and refuses any
/// account but the one the vault syncs with, so we never store a token that
/// can't reach the bound drive item:
///   - The id says which one that is. The address can be another one by now.
///   - Settings without an id only have the address. Another account can have
///     the same one, so the file has to answer too.
///
/// Persistence is deliberately deferred to `persist_reconnect_rebind`, which
/// the caller runs only while its cancellation gate still owns the operation.
pub fn prepare_reconnect_rebind(
    config: SyncConfig,
    token: AccessToken,
) -> Result<SignedInAgain, ServiceError> {
    let found = match &config.account_id {
        Some(_) => Some(Opener {
            token: token.clone(),
            tenant: config.tenant.clone(),
        }),
        None => sign_in::what_opens_the_file(&config, &token)?,
    };
    let user = graph::me(found.as_ref().map_or(&token, |found| &found.token))?;
    let is_the_same = match &config.account_id {
        Some(id) => user.id.as_ref() == Some(id),
        None => user.email.eq_ignore_ascii_case(&config.account_email),
    };
    if !is_the_same {
        return Err(another_account(&config, user.email));
    }
    let Some(opener) = found else {
        return Err(ServiceError::FileRefused(user.email));
    };
    Ok(SignedInAgain {
        before: config,
        user,
        opener,
    })
}

fn another_account(config: &SyncConfig, got: String) -> ServiceError {
    if got.eq_ignore_ascii_case(&config.account_email) {
        return ServiceError::AccountOfTheSameAddress(got);
    }
    ServiceError::AccountMismatch {
        expected: config.account_email.clone(),
        got,
    }
}

/// Publish a prepared reconnect while the caller holds its operation gate.
/// Returns the settings the vault has now. They are the ones on disk with the
/// account that signed in, since a sync can have written them meanwhile.
pub fn persist_reconnect_rebind(again: &SignedInAgain) -> Result<SyncConfig, ServiceError> {
    let (user, opener) = (&again.user, &again.opener);
    // They can name an account by now, and another one than this.
    let is_of_this_one = |now: &SyncConfig| {
        config::same_relationship(now, &again.before)
            && (now.account_id.is_none() || now.account_id == user.id)
    };
    super::lock::held(super::lock::INTERACTIVE, || {
        let old = config::load_unlocked(&again.before.local_path)?
            .filter(is_of_this_one)
            .ok_or(ServiceError::SettingsChanged)?;
        let new = SyncConfig {
            account_id: user.id.clone(),
            account_email: user.email.clone(),
            tenant: opener.tenant.clone(),
            authenticated_at: now_unix(),
            ..old.clone()
        };
        write_binding(&new, Some(&old), &opener.token.refresh_token)
            .map_err(|failure| failure.error)?;
        Ok(new)
    })
    .unwrap_or_else(|reason| Err(ConfigError::from(reason).into()))
}

/// Both steps in one, for a caller that nobody can stop in between. Waits while
/// another FerrisPass is busy. Returns the settings the vault has now, and the
/// token that is good for its file.
pub fn sign_in_again(
    config: SyncConfig,
    token: AccessToken,
) -> Result<(SyncConfig, AccessToken), ServiceError> {
    let again = prepare_reconnect_rebind(config, token)?;
    let store = || persist_reconnect_rebind(&again);
    let config = super::lock::retrying(store, ServiceError::is_busy)?;
    Ok((config, again.into_access_token()))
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
    )
    .map_err(|error| match error.is_no_permission() {
        true => ServiceError::MayNotChange(error),
        false => error.into(),
    })?;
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
            _ => false,
        }
    }
}

/// The same as [`upload_after_save`] for a file that holds nothing the copy does
/// not have.
pub fn only_fetch(
    config: &SyncConfig,
    token: &AccessToken,
) -> Result<UploadAfterSave, ServiceError> {
    match refresh_check(config, token)? {
        RefreshCheck::Same { .. } => Ok(UploadAfterSave::Synced {
            new_etag: config.last_etag.clone(),
            item: None,
        }),
        RefreshCheck::RemoteAhead { .. } => {
            let (remote_bytes, remote_etag) = download_remote(config, token)?;
            Ok(UploadAfterSave::Conflict {
                remote_bytes,
                remote_etag,
            })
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
                is_shared: false,
            })
        } else {
            Ok(RefreshCheck::Same { is_shared: false })
        };
    }
    let item = graph::get_item_metadata(&config.drive_id, &config.item_id, token)?;
    let is_shared = item.is_shared;
    if item.etag == config.last_etag {
        Ok(RefreshCheck::Same { is_shared })
    } else {
        Ok(RefreshCheck::RemoteAhead {
            remote_etag: item.etag,
            is_shared,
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

/// Restore the runtime credential/state required by a persisted provider.
/// iCloud authentication belongs to macOS, so validating the bookmark is the
/// equivalent of SharePoint's refresh-token exchange.
pub fn restore_provider(config: &mut SyncConfig) -> Result<AccessToken, ServiceError> {
    match config.provider {
        SyncProvider::SharePoint => sign_in::refresh(config),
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

/// The same for the app, which also notes in the settings which account the
/// vault syncs with. See `sign_in::note_account`.
pub fn restore_provider_in_app(config: &mut SyncConfig) -> Result<AccessToken, ServiceError> {
    let token = restore_provider(config)?;
    Ok(match config.provider {
        SyncProvider::SharePoint => sign_in::note_account(config, token),
        SyncProvider::ICloudDrive => token,
    })
}

pub fn ensure_provider_ready(
    config: &SyncConfig,
    token: AccessToken,
) -> Result<AccessToken, ServiceError> {
    match config.provider {
        SyncProvider::SharePoint => sign_in::ensure_fresh(config, token),
        SyncProvider::ICloudDrive => Ok(token),
    }
}

/// How far [`disconnect`] got. The vault has its settings in each case.
#[derive(Debug, Error)]
pub enum StillConnected {
    /// Nothing was deleted. Another FerrisPass has the lock, or some settings
    /// cannot be read, and then nobody knows who needs the sign-in.
    #[error("nothing was deleted: {0}")]
    AsBefore(#[from] ConfigError),
    #[error("the sign-in was not deleted: {0}")]
    SignInStays(#[from] TokenError),
    /// The sign-in can be gone by then.
    #[error("the sync settings were not deleted: {0}")]
    SettingsStay(#[source] ConfigError),
}

impl StillConnected {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::AsBefore(error) if error.is_busy())
    }

    /// The file that cannot be read, if that is why. Trying again does not help
    /// then. It can be the one of another vault.
    pub fn unreadable(&self) -> Option<PathBuf> {
        match self {
            Self::AsBefore(ConfigError::Io(path, _)) => Some(path.clone()),
            Self::AsBefore(ConfigError::Lock(_)) => super::lock::path().ok(),
            _ => None,
        }
    }
}

/// Ends the sync of one vault, as its settings are on disk now: the sign-in if
/// no other vault needs it, and then the settings.
///
/// If macOS does not delete the sign-in, the settings are still there. The
/// vault stays connected, and the same can be asked for again. The other way
/// round nothing would lead to the entry any more.
///
/// All of it is one hold of the lock. A vault that is connected with the same
/// account comes before the question who else needs it, or after the removal,
/// and keeps the token it has just got.
pub fn disconnect(local_path: &Path) -> Result<(), StillConnected> {
    super::lock::held(super::lock::INTERACTIVE, || {
        match config::load_unlocked(local_path) {
            Ok(Some(gone)) => disconnect_unlocked(local_path, &gone),
            Ok(None) => Ok(()),
            // Damaged ones name no account. They go all the same.
            Err(ConfigError::Parse(..)) => {
                config::delete_unlocked(local_path).map_err(StillConnected::SettingsStay)
            }
            Err(error) => Err(error.into()),
        }
    })
    .unwrap_or_else(|reason| Err(ConfigError::from(reason).into()))
}

/// `gone` are the settings of the vault at `local_path`. The path inside them can
/// be another one, so it does not count.
fn disconnect_unlocked(local_path: &Path, gone: &SyncConfig) -> Result<(), StillConnected> {
    let left = config::others_than(local_path)?;
    sign_in::let_go(gone, &left.iter().collect::<Vec<_>>())?;
    config::delete_unlocked(local_path).map_err(StillConnected::SettingsStay)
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
    use super::*;
    use crate::sync::test_cloud::TestCloud;
    use crate::sync::{lock, tokens};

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
        keychain.put(account, "sign-in");

        for (vault, stays) in [(&first, Some("sign-in")), (&last, None)] {
            let before = lock::holds();
            disconnect(&vault.local_path).unwrap();
            assert_eq!(lock::holds() - before, 1);
            assert_eq!(config::load(&vault.local_path).unwrap(), None);
            assert_eq!(keychain.read(account).unwrap().as_deref(), stays);
        }
    }

    struct Copied {
        folder: tempfile::TempDir,
        cloud: TestCloud,
    }

    impl Copied {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            fs::write(folder.path().join("Haus.kdbx"), "ours").unwrap();
            let cloud = TestCloud::with(Vec::new());
            Self { folder, cloud }
        }

        fn vault(&self) -> PathBuf {
            self.folder.path().join("Haus.kdbx")
        }

        fn publish(&self) -> Result<SyncConfig, NotCopied> {
            let bytes = Arc::new(fs::read(self.vault()).unwrap());
            let there = Path::new("/drive/Haus.kdbx");
            publish_icloud_binding(&self.vault(), there, &bytes).map(|(made, _)| made)
        }

        fn settings(&self) -> Option<SyncConfig> {
            config::load(&self.vault()).unwrap()
        }
    }

    /// Whoever cancels has everything as it was. If the copy is in use by then,
    /// the two stay tied.
    #[test]
    fn a_copy_in_icloud_drive_can_be_taken_back() {
        let app = Copied::new();
        let made = app.publish().unwrap();
        assert_eq!(app.cloud.copy(), b"ours");
        assert_eq!(app.settings().as_ref(), Some(&made));

        app.cloud.put(b"from another Mac".to_vec());
        let before = lock::holds();
        let error = take_back_from_icloud(&made).unwrap_err();
        assert_eq!(lock::holds() - before, 1);
        let is_in_use = |error: &NotCopied| {
            let NotCopied::Before(ServiceError::ICloud(why)) = error else {
                return false;
            };
            matches!(why, ICloudError::Conflict)
        };
        assert!(is_in_use(&error));
        assert_eq!(app.settings().as_ref(), Some(&made));
        assert_eq!(app.cloud.copy(), b"from another Mac");

        app.cloud.put(b"ours".to_vec());
        app.cloud.go_online(false);
        let error = take_back_from_icloud(&made).unwrap_err();
        assert!(matches!(error, NotCopied::Before(_)));
        assert_eq!(app.settings().as_ref(), Some(&made));

        app.cloud.go_online(true);
        take_back_from_icloud(&made).unwrap();
        assert_eq!((app.settings(), app.cloud.copy()), (None, Vec::new()));
        assert_eq!(fs::read(app.vault()).unwrap(), b"ours");

        // The command line has synced the two meanwhile, and nobody knows with
        // whose changes.
        let made = app.publish().unwrap();
        app.cloud.put(b"merged".to_vec());
        fs::write(app.vault(), "merged").unwrap();
        let noted = SyncConfig {
            last_etag: icloud::revision(b"merged"),
            ..made.clone()
        };
        config::save(&noted).unwrap();
        assert!(is_in_use(&take_back_from_icloud(&made).unwrap_err()));
        assert_eq!(app.settings(), Some(noted));
        assert_eq!(app.cloud.copy(), b"merged");
        app.cloud.put(Vec::new());
        config::delete(&app.vault()).unwrap();
        fs::write(app.vault(), "ours").unwrap();

        // Its own first sync has sent what was saved meanwhile.
        let made = app.publish().unwrap();
        app.cloud.put(b"not noted yet".to_vec());
        fs::write(app.vault(), "not noted yet").unwrap();
        take_back_from_icloud(&made).unwrap();
        assert_eq!((app.settings(), app.cloud.copy()), (None, Vec::new()));
        fs::write(app.vault(), "ours").unwrap();

        // Somebody has disconnected it meanwhile, or connected it with something
        // else. The copy goes all the same, or the error says where it is.
        let theirs = SyncConfig::new_icloud(
            app.vault(),
            "/drive/theirs.kdbx".into(),
            "theirs".into(),
            "theirs".into(),
        );
        for settings in [None, Some(theirs)] {
            let made = app.publish().unwrap();
            config::delete(&app.vault()).unwrap();
            if let Some(settings) = &settings {
                config::save(settings).unwrap();
            }
            app.cloud.go_online(false);
            let error = take_back_from_icloud(&made).unwrap_err();
            assert!(matches!(error, NotCopied::CopyStays { .. }));
            app.cloud.go_online(true);
            take_back_from_icloud(&made).unwrap();
            assert_eq!((app.settings(), app.cloud.copy()), (settings, Vec::new()));
            config::delete(&app.vault()).unwrap();
        }
    }

    /// Another FerrisPass connects the vault while this one makes the copy.
    #[test]
    fn a_copy_that_comes_too_late_goes_again() {
        let app = Copied::new();
        let theirs = SyncConfig::new_icloud(
            app.vault(),
            "/drive/theirs.kdbx".into(),
            "theirs".into(),
            "theirs".into(),
        );
        let connects = theirs.clone();
        app.cloud
            .before_it_answers(move || config::save(&connects).unwrap());
        let error = app.publish().unwrap_err();
        assert!(matches!(error, NotCopied::Before(_)));
        assert_eq!(app.settings(), Some(theirs));
        assert!(app.cloud.copy().is_empty(), "nothing leads to it");
        config::delete(&app.vault()).unwrap();
    }

    /// The same with a folder that was made for it.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_for_a_copy_that_comes_too_late_goes_with_it() {
        let mac = tempfile::tempdir().unwrap();
        let (vault, drive) = (mac.path().join("Haus.kdbx"), mac.path().join("drive"));
        fs::write(&vault, "ours").unwrap();
        fs::create_dir(&drive).unwrap();
        icloud::fake_drive::add(&drive);
        let theirs = SyncConfig::new_icloud(
            vault.clone(),
            "/drive/theirs.kdbx".into(),
            "theirs".into(),
            "theirs".into(),
        );
        icloud::fake_drive::once_it_is_written(move |_| config::save(&theirs).unwrap());
        let there = drive.join("FerrisPass/Haus.kdbx");
        let bytes = Arc::new(b"ours".to_vec());
        let error = publish_icloud_binding(&vault, &there, &bytes).unwrap_err();
        assert!(matches!(error, NotCopied::Before(_)));
        assert_eq!(fs::read_dir(&drive).unwrap().count(), 0);
        config::delete(&vault).unwrap();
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
        let removed =
            PublishFailure::after_token_failure("a@b.test", TokenError::StillThere, Ok(()));
        assert!(
            !removed.keep_vault,
            "a connect that left nothing behind leaves no vault either"
        );

        let stuck = PublishFailure::after_token_failure(
            "a@b.test",
            TokenError::StillThere,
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
            TokenError::StillThere,
            Err(ConfigError::NoSupportDir("$HOME not set".into())),
        );
        assert_eq!(stuck.keep_vault, stuck.error.left_a_local_vault());

        let removed =
            PublishFailure::after_token_failure("a@b.test", TokenError::StillThere, Ok(()));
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
