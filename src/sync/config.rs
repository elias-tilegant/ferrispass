//! Per-vault sync metadata persisted under the platform's app-support
//! directory. Each synced vault has exactly one config file, keyed by the
//! SHA-256 of the canonical local path so two vaults with the same filename
//! in different folders don't collide and renames are caught.
//!
//! On macOS:   `~/Library/Application Support/ferrispass/sync/<hash>.json`
//! On Linux:   `$XDG_CONFIG_HOME/ferrispass/sync/<hash>.json` (or
//!             `~/.config/ferrispass/sync/<hash>.json` if XDG not set)
//! Windows is unsupported in this MVP - see plan §Risks.
//!
//! What's *not* in this file: the OAuth refresh token. Tokens live in the
//! macOS Keychain (see `tokens.rs`). The config holds the durable identifiers
//! Microsoft Graph needs to address the file plus the last known ETag for
//! optimistic-concurrency uploads.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, NaiveDateTime};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::link::{FileLink, Keeper};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncConfig {
    /// Version of the persisted binding. Missing values are legacy
    /// SharePoint v1 files and are upgraded after the next successful
    /// provider restore/write.
    #[serde(default = "legacy_schema_version")]
    pub schema_version: u8,
    pub provider: SyncProvider,
    /// The Microsoft account, as Microsoft itself tells accounts apart. The
    /// sign-in lies under it in the keychain. Settings of 0.9.6 and earlier
    /// don't have it: see `sign_in`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "AccountId::or_none"
    )]
    pub account_id: Option<AccountId>,
    /// The address of the account (e.g. `alice@contoso.onmicrosoft.com`). A
    /// private and a work account can have the same one. 0.9.6 and earlier look
    /// for the sign-in under it.
    pub account_email: String,
    /// Microsoft Graph site id of the form `{host},{site-guid},{web-guid}`.
    /// Stable across renames of the site's display name.
    pub site_id: String,
    /// Document-library (drive) id within the site.
    pub drive_id: String,
    /// File (drive item) id. Survives the file being renamed/moved within
    /// the library, which makes it our safest cross-session anchor.
    pub item_id: String,
    /// Last ETag we observed on the server. Sent as `If-Match` on the next
    /// upload; a 412 response means another writer landed in between.
    pub last_etag: String,
    /// Canonical absolute path of the local `.kdbx`. The hash of this string
    /// is the config-file name, so it must stay stable across loads.
    pub local_path: PathBuf,
    /// Original SharePoint URL the user pasted. Display-only; never used to
    /// rebuild Graph addresses (those use site_id + drive_id + item_id).
    pub remote_url: String,
    /// Unix seconds of the last *interactive* sign-in (initial Connect or a
    /// user-driven Reconnect). Display-only - drives the "Connected since …"
    /// line in Settings → Sync so the user has a reference point for how
    /// long the current grant has been alive. `#[serde(default)]` so configs
    /// written before this field existed deserialise cleanly as `None`
    /// ("Connected" with no date) instead of failing to load.
    #[serde(default)]
    pub authenticated_at: Option<u64>,
    /// The organization to sign in to, if the vault was joined through a
    /// link (see `auth::request_device_code`). Without it the account decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
    /// Ordinary (non security-scoped) NSURL bookmark for an iCloud Drive
    /// file chosen by the user. Empty for network providers and old configs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_bookmark: Option<String>,
    /// Digest of the local file contents as of the last successful upload.
    ///
    /// `last_etag` says what the *server* held; this says what *we* sent. The
    /// pair is what makes "local is ahead" survive a lock, a quit or a crash:
    /// without it, a save that never reached the cloud was indistinguishable
    /// from one that did, because the remote etag had not moved either, and
    /// the next sync reported Synced over an edit that existed on one machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uploaded_local_revision: Option<String>,
    /// What else is known since then. 0.9.6 and earlier don't have it and drop
    /// it when they write, and then nothing is known.
    #[serde(
        default,
        skip_serializing_if = "LastExchange::is_unknown",
        deserialize_with = "LastExchange::or_unknown"
    )]
    pub last_exchange: LastExchange,
    /// Microsoft has said that nobody else gets to the file. Without it the vault
    /// counts as shared, and 0.9.6 drops it. It can be old, so it decides what is
    /// shown and not what is written into the vault.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_mine: bool,
}

/// What two copies of a vault cannot say themselves when they are compared the
/// next time. Without it FerrisPass asks more often.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LastExchange {
    /// When both were the same, in Unix seconds and by the clock of this Mac.
    /// It is about the file of `uploaded_local_revision`, and says nothing
    /// about a vault that did not go on from that one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
    /// What somebody was asked about and has not decided yet: ids of entries
    /// and folders, with a letter for what the question is about. Neither a
    /// name nor a value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub in_question: Vec<String>,
}

impl LastExchange {
    /// Both were the same at that time, so nothing is open.
    pub fn at(time: Option<NaiveDateTime>) -> Self {
        Self {
            at: time.map(|time| time.and_utc().timestamp()),
            in_question: Vec::new(),
        }
    }

    /// Not a time that is still to come: then a clock was wrong.
    pub fn time(&self) -> Option<NaiveDateTime> {
        let time = DateTime::from_timestamp(self.at?, 0)?.naive_utc();
        (time <= keepass::db::Times::now()).then_some(time)
    }

    fn is_unknown(&self) -> bool {
        *self == Self::default()
    }

    /// Settings with something else in this place are read as if they had none.
    fn or_unknown<'de, D: Deserializer<'de>>(settings: D) -> Result<Self, D::Error> {
        let found = serde_json::Value::deserialize(settings)?;
        Ok(serde_json::from_value(found).unwrap_or_default())
    }
}

/// What Microsoft Graph calls the `id` of an account. It is the name of an
/// entry in the keychain and comes from a file that anybody can change, so only
/// what can be one gets in: an empty name would find every entry.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AccountId(String);

impl AccountId {
    /// Microsoft does not say what an id looks like. For an account at work it
    /// is a GUID. This keeps out an address and anything nobody can read.
    pub fn new(id: &str) -> Option<Self> {
        let is_one = (1..=64).contains(&id.len())
            && (id.bytes()).all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        is_one.then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Settings with something else in this place are read as if they had none.
    fn or_none<'de, D: Deserializer<'de>>(settings: D) -> Result<Option<Self>, D::Error> {
        let found = serde_json::Value::deserialize(settings)?;
        Ok(found.as_str().and_then(Self::new))
    }
}

/// Digest of a vault file's bytes, for comparing what is on disk against what
/// was last uploaded. Content-addressed rather than a timestamp: mtime moves
/// for reasons that are not edits, and a restore from backup can move it
/// backwards.
pub fn local_revision(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    format!("sha256:{:x}", Sha256::digest(bytes))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SyncProvider {
    SharePoint,
    ICloudDrive,
}

impl SyncProvider {
    pub const fn id(self) -> &'static str {
        match self {
            Self::SharePoint => "sharepoint",
            Self::ICloudDrive => "icloud_drive",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::SharePoint => "SharePoint",
            Self::ICloudDrive => "iCloud Drive",
        }
    }
}

/// Where the other copy of a vault is, by the name people know. Whoever has it
/// in their OneDrive may never have heard of SharePoint, although both sync the
/// same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudPlace {
    SharePoint,
    OneDrive,
    ICloudDrive,
}

impl CloudPlace {
    /// Where Microsoft has the file with this address.
    pub fn of_address(address: &str) -> Self {
        FileLink::from_pasted(address).map_or(Self::SharePoint, |link| link.keeper().into())
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::SharePoint => "SharePoint",
            Self::OneDrive => "OneDrive",
            Self::ICloudDrive => "iCloud Drive",
        }
    }
}

impl From<Keeper> for CloudPlace {
    fn from(keeper: Keeper) -> Self {
        match keeper {
            Keeper::SharePoint => Self::SharePoint,
            Keeper::OneDrive => Self::OneDrive,
        }
    }
}

const CURRENT_SCHEMA_VERSION: u8 = 2;

const fn legacy_schema_version() -> u8 {
    1
}

impl SyncConfig {
    pub fn new_icloud(
        local_path: PathBuf,
        remote_path: PathBuf,
        bookmark: String,
        revision: String,
    ) -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            provider: SyncProvider::ICloudDrive,
            account_id: None,
            account_email: String::new(),
            site_id: String::new(),
            drive_id: String::new(),
            item_id: String::new(),
            // iCloud's revision is the content digest, and the file that
            // was just published is a copy of the local one, so what the
            // remote holds and what we sent are the same value here.
            uploaded_local_revision: Some(revision.clone()),
            last_exchange: LastExchange::default(),
            last_etag: revision,
            local_path,
            remote_url: remote_path.display().to_string(),
            authenticated_at: now_unix(),
            remote_bookmark: Some(bookmark),
            tenant: None,
            only_mine: false,
        }
    }

    pub fn mark_current_schema(&mut self) {
        self.schema_version = CURRENT_SCHEMA_VERSION;
    }

    /// As the address of the file tells.
    pub fn place(&self) -> CloudPlace {
        match self.provider {
            SyncProvider::ICloudDrive => CloudPlace::ICloudDrive,
            SyncProvider::SharePoint => CloudPlace::of_address(&self.remote_url),
        }
    }

    pub fn provider_name(&self) -> &'static str {
        self.provider.display_name()
    }

    /// Whether both connect the same vault, wherever its copies are.
    pub fn is_of_the_same_vault(&self, other: &Self) -> bool {
        match other.provider {
            SyncProvider::SharePoint => self.is_of_remote_file(&other.drive_id, &other.item_id),
            SyncProvider::ICloudDrive => {
                self.is_of_icloud_file(Path::new(&other.remote_url), now_at)
            }
        }
    }

    fn is_of_icloud_file(&self, file: &Path, now_at: impl Fn(&str) -> Option<PathBuf>) -> bool {
        // The bookmark knows better than the path it was made for.
        let now = || self.remote_bookmark.as_deref().and_then(now_at);
        self.provider == SyncProvider::ICloudDrive
            && now().unwrap_or_else(|| PathBuf::from(&self.remote_url)) == file
    }

    pub(super) fn is_of_remote_file(&self, drive_id: &str, item_id: &str) -> bool {
        self.provider == SyncProvider::SharePoint
            && self.drive_id == drive_id
            && self.item_id == item_id
    }
}

fn now_unix() -> Option<u64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not locate app-support directory: {0}")]
    NoSupportDir(String),

    #[error("io error on {0}: {1}")]
    Io(PathBuf, #[source] io::Error),

    #[error("could not serialise config: {0}")]
    Serialize(#[source] serde_json::Error),

    #[error("could not parse config at {0}: {1}")]
    Parse(PathBuf, #[source] serde_json::Error),

    /// Another FerrisPass process is inside the sync state and did not come
    /// out in time. Reported rather than worked around: proceeding without
    /// the lock is the thing the lock exists to prevent, and it would fail at
    /// exactly the moment contention proved it was needed.
    #[error("another FerrisPass process is using the sync configuration")]
    Busy,

    /// The lock file could not be reached at all. Its own error, because a
    /// caller that waits out `Busy` would otherwise wait out a fault that
    /// answers the same way every time.
    #[error("could not take the sync lock: {0}")]
    Lock(#[source] io::Error),
}

impl From<super::lock::Unavailable> for ConfigError {
    fn from(reason: super::lock::Unavailable) -> Self {
        match reason {
            super::lock::Unavailable::Contended => Self::Busy,
            super::lock::Unavailable::Broken(error) => Self::Lock(error),
        }
    }
}

impl ConfigError {
    /// Whether waiting and asking again is the right response. Only the lock
    /// is transient: a parse error or a missing home directory will say the
    /// same thing next time.
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Busy)
    }
}

/// Resolve the directory holding sync-config JSON files, creating it
/// (and parents) on demand. Idempotent.
pub fn ensure_dir() -> Result<PathBuf, ConfigError> {
    let dir = sync_dir()?;
    ensure_dir_in(&dir)?;
    Ok(dir)
}

/// File path for a given vault's config. Doesn't touch the filesystem.
pub fn config_path_for(local_path: &Path) -> Result<PathBuf, ConfigError> {
    Ok(sync_dir()?.join(format!("{}.json", path_hash(local_path))))
}

/// Read the sync config for the given vault path. Returns `Ok(None)` when
/// no config exists (new / unsynced vault) - that's the common case on
/// first launch and not worth error-typing.
pub fn load(local_path: &Path) -> Result<Option<SyncConfig>, ConfigError> {
    super::lock::held(super::lock::INTERACTIVE, || load_unlocked(local_path))
        .unwrap_or_else(|reason| Err(reason.into()))
}

/// Whether a sync config is on record for the given vault path. Looks for the
/// file and does not read it.
pub fn is_on_record(local_path: &Path) -> bool {
    config_path_for(local_path).is_ok_and(|config| config.exists())
}

/// The same read without taking the cross-process lock, for a caller already
/// inside [`super::lock::held`] because it is doing a read and a write that
/// have to be one operation, or for one that only shows what it reads: the file
/// is replaced as a whole.
pub fn load_unlocked(local_path: &Path) -> Result<Option<SyncConfig>, ConfigError> {
    load_in(&sync_dir()?, local_path)
}

/// Atomically write a sync config to disk: temp file in the same directory,
/// fsync, rename over the target. Same pattern as `keepass::document::save_to`.
pub fn save(config: &SyncConfig) -> Result<(), ConfigError> {
    super::lock::held(super::lock::INTERACTIVE, || save_unlocked(config))
        .unwrap_or_else(|reason| Err(reason.into()))
}

/// See [`load_unlocked`].
///
/// Whoever syncs saves the copy it began with, and the app can have noted the
/// account since then. What the disk knows about it stays if the copy does not.
pub fn save_unlocked(config: &SyncConfig) -> Result<(), ConfigError> {
    match load_unlocked(&config.local_path) {
        Ok(Some(there)) => write_unlocked(&with_what_is_there(config, there)),
        _ => write_unlocked(config),
    }
}

/// What is known since the last exchange stays as well, if it is the same one.
/// What is open by now only [`note_what_is_open`] changes, and who gets to the
/// file only [`note_who_gets_to_it`].
fn with_what_is_there(config: &SyncConfig, there: SyncConfig) -> SyncConfig {
    let mut config = config.clone();
    if !same_relationship(&there, &config) {
        return config;
    }
    if is_the_same_exchange(&there, &config) {
        config.last_exchange.at = config.last_exchange.at.or(there.last_exchange.at);
        config.last_exchange.in_question = there.last_exchange.in_question;
    }
    config.account_id = config.account_id.or(there.account_id);
    config.tenant = config.tenant.or(there.tenant);
    config.only_mine = there.only_mine;
    config
}

fn is_the_same_exchange(one: &SyncConfig, other: &SyncConfig) -> bool {
    same_relationship(one, other)
        && one.last_etag == other.last_etag
        && one.uploaded_local_revision == other.uploaded_local_revision
}

/// Writes down what is open in `config`, and nothing else of it: the command
/// line can have synced since these were read. Then its settings are newer, and
/// what is open here is about an exchange before that.
pub fn note_what_is_open(config: &SyncConfig) -> Result<(), ConfigError> {
    note(config, |there| {
        if is_the_same_exchange(there, config) {
            let open = &config.last_exchange.in_question;
            there.last_exchange.in_question.clone_from(open);
        }
    })
}

/// The same for who gets to the file there. That is about the file, and not about
/// one exchange.
pub fn note_who_gets_to_it(config: &SyncConfig) -> Result<(), ConfigError> {
    note(config, |there| there.only_mine = config.only_mine)
}

/// Changes something in the settings that are there now, if they are about the
/// same copy as `config`.
fn note(config: &SyncConfig, change: impl FnOnce(&mut SyncConfig)) -> Result<(), ConfigError> {
    let note = || {
        let there = load_unlocked(&config.local_path)?;
        let Some(there) = there.filter(|there| same_relationship(there, config)) else {
            return Ok(());
        };
        let mut changed = there.clone();
        change(&mut changed);
        if changed == there {
            return Ok(());
        }
        write_unlocked(&changed)
    };
    super::lock::held(super::lock::INTERACTIVE, note).unwrap_or_else(|reason| Err(reason.into()))
}

/// The same for exactly these settings, whatever is there.
pub(super) fn write_unlocked(config: &SyncConfig) -> Result<(), ConfigError> {
    let dir = ensure_dir()?;
    let saved = save_in(&dir, config);
    WRITES.fetch_add(1, Ordering::Relaxed);
    saved
}

/// How often this process has written or deleted settings. Whoever keeps an
/// answer it read from them asks again when the number is another one.
static WRITES: AtomicU64 = AtomicU64::new(0);

pub fn writes() -> u64 {
    WRITES.load(Ordering::Relaxed)
}

/// Remove the sync config for a vault path (used by Disconnect). No-op when
/// the file already doesn't exist - disconnect should be idempotent so a
/// retry after a partial failure can finish the cleanup.
pub fn delete(local_path: &Path) -> Result<(), ConfigError> {
    super::lock::held(super::lock::INTERACTIVE, || delete_unlocked(local_path))
        .unwrap_or_else(|reason| Err(reason.into()))
}

/// See [`load_unlocked`]. Used to take a config back inside the same hold
/// that wrote it, so the removal cannot fail for lock reasons.
pub(super) fn delete_unlocked(local_path: &Path) -> Result<(), ConfigError> {
    let deleted = delete_in(&sync_dir()?, local_path);
    WRITES.fetch_add(1, Ordering::Relaxed);
    deleted
}

/// Every connected vault, also one whose file is not there at the moment.
pub fn on_record() -> Vec<SyncConfig> {
    sync_dir().map_or_else(|_| Vec::new(), |dir| all_in(&dir).collect())
}

/// Where the copies on this Mac are that a vault in iCloud Drive is opened
/// through, also one whose file is gone. A vault that was moved or renamed
/// there is found by its bookmark.
pub fn copies_of_icloud_file(file: &Path) -> Vec<PathBuf> {
    vaults(|config| config.is_of_icloud_file(file, now_at))
}

/// The same for a vault in SharePoint or OneDrive.
pub fn copies_of_remote_file(drive_id: &str, item_id: &str) -> Vec<PathBuf> {
    vaults(|config| config.is_of_remote_file(drive_id, item_id))
}

/// Where the other vaults are that sync with the same account. None if nobody
/// has noted which one it is: another account can have the same address.
pub fn others_of_the_account(config: &SyncConfig) -> Vec<PathBuf> {
    vaults(|it| {
        it.account_id.is_some()
            && it.account_id == config.account_id
            && it.local_path != config.local_path
    })
}

fn vaults(which: impl Fn(&SyncConfig) -> bool) -> Vec<PathBuf> {
    let vaults = on_record().into_iter().filter(which);
    vaults.map(|config| config.local_path).collect()
}

/// Where the file of a bookmark is now.
fn now_at(bookmark: &str) -> Option<PathBuf> {
    let (path, _) = super::icloud::resolve_bookmark(bookmark).ok()?;
    Some(path)
}

/// The settings of every vault but the one at `local_path`. Whoever deletes a
/// sign-in asks here first who else needs it, so a file that cannot be read is
/// an error. A damaged one names no account and is left out: it must not keep
/// the others from being disconnected.
pub fn others_than(local_path: &Path) -> Result<Vec<SyncConfig>, ConfigError> {
    others_than_in(&sync_dir()?, local_path)
}

/// Every vault that syncs, and with what.
pub fn synced_vaults() -> Result<Vec<(PathBuf, SyncProvider)>, ConfigError> {
    let vaults = every_one_in(&sync_dir()?, None)?.into_iter();
    Ok(vaults.map(|it| (it.local_path, it.provider)).collect())
}

// --- *_in variants take the directory explicitly so tests can use a tempdir
// without mutating $HOME (which would require unsafe under the 2024 edition,
// blocked by the crate's `forbid(unsafe_code)` policy).

pub(crate) fn ensure_dir_in(dir: &Path) -> Result<(), ConfigError> {
    fs::create_dir_all(dir).map_err(|e| ConfigError::Io(dir.to_path_buf(), e))
}

pub(crate) fn load_in(dir: &Path, local_path: &Path) -> Result<Option<SyncConfig>, ConfigError> {
    let path = dir.join(format!("{}.json", path_hash(local_path)));
    match fs::read(&path) {
        Ok(text) => {
            let cfg: SyncConfig =
                serde_json::from_slice(&text).map_err(|e| ConfigError::Parse(path.clone(), e))?;
            Ok(Some(cfg))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(ConfigError::Io(path, e)),
    }
}

/// Which sync relationship a persisted binding describes.
///
/// Two processes hold these: the app and the CLI. A CLI sync that started
/// before the app disconnected, or before the user connected somewhere else,
/// would otherwise write its own copy back and resurrect the relationship
/// that ended, along with the account it names. The parts that identify the
/// relationship are compared; the parts a sync legitimately updates, the etag
/// and the uploaded revision, are not. Nor is an id that only one of them has:
/// it is noted while the vault syncs.
pub fn same_relationship(left: &SyncConfig, right: &SyncConfig) -> bool {
    if let (Some(one), Some(another)) = (&left.account_id, &right.account_id)
        && one != another
    {
        return false;
    }
    // An iCloud binding leaves the Graph fields empty and names its file in
    // `remote_url` and the bookmark instead, so comparing only the Graph ones
    // called two different iCloud files the same relationship.
    left.provider == right.provider
        && left.account_email == right.account_email
        && left.site_id == right.site_id
        && left.drive_id == right.drive_id
        && left.item_id == right.item_id
        && left.local_path == right.local_path
        && left.remote_url == right.remote_url
        && left.remote_bookmark == right.remote_bookmark
}

pub(crate) fn save_in(dir: &Path, config: &SyncConfig) -> Result<(), ConfigError> {
    ensure_dir_in(dir)?;
    let target = dir.join(format!("{}.json", path_hash(&config.local_path)));
    // Named per process: the app and the CLI write these, and one shared
    // temp name meant each could truncate the other's half-written file and
    // rename the result over the real one.
    let tmp = {
        let mut buf = target.as_os_str().to_owned();
        buf.push(format!(".{}.tmp", std::process::id()));
        PathBuf::from(buf)
    };

    let text = serde_json::to_string_pretty(config).map_err(ConfigError::Serialize)?;

    {
        let mut file = fs::File::create(&tmp).map_err(|e| ConfigError::Io(tmp.clone(), e))?;
        use std::io::Write as _;
        file.write_all(text.as_bytes())
            .map_err(|e| ConfigError::Io(tmp.clone(), e))?;
        file.sync_all()
            .map_err(|e| ConfigError::Io(tmp.clone(), e))?;
    }
    fs::rename(&tmp, &target).map_err(|e| ConfigError::Io(target, e))?;
    Ok(())
}

pub(crate) fn delete_in(dir: &Path, local_path: &Path) -> Result<(), ConfigError> {
    let path = dir.join(format!("{}.json", path_hash(local_path)));
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(ConfigError::Io(path, e)),
    }
}

/// The bindings of all vaults that are still on this Mac. One that cannot be
/// read is left out.
fn all_in(dir: &Path) -> impl Iterator<Item = SyncConfig> + use<> {
    (fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ending| ending == "json"))
        .filter_map(|path| serde_json::from_slice::<SyncConfig>(&fs::read(path).ok()?).ok())
}

/// The file says which vault it is about, and not the path inside: that is what
/// [`load_in`] goes by, and anybody can change the text.
fn others_than_in(dir: &Path, local_path: &Path) -> Result<Vec<SyncConfig>, ConfigError> {
    every_one_in(dir, Some(&format!("{}.json", path_hash(local_path))))
}

/// Every setting there is, without the damaged ones and without the file `but`.
/// In contrast to [`all_in`] it says if one could not be read.
fn every_one_in(dir: &Path, but: Option<&str>) -> Result<Vec<SyncConfig>, ConfigError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(ConfigError::Io(dir.to_path_buf(), error)),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| ConfigError::Io(dir.to_path_buf(), error))?;
        let path = entry.path();
        if path.extension().is_none_or(|ending| ending != "json")
            || but.is_some_and(|but| entry.file_name() == but)
        {
            continue;
        }
        let text = match fs::read(&path) {
            Ok(text) => text,
            // Another FerrisPass has just disconnected that vault.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(ConfigError::Io(path, error)),
        };
        found.extend(serde_json::from_slice::<SyncConfig>(&text).ok());
    }
    Ok(found)
}

/// Hex-encoded SHA-256 of the path string. Canonicalisation isn't applied
/// here because the path may not exist yet at save time; callers that want
/// canonical paths should pass `fs::canonicalize(local_path)?` themselves.
fn path_hash(local_path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(local_path.as_os_str().as_encoded_bytes());
    let bytes = hasher.finalize();
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn sync_dir() -> Result<PathBuf, ConfigError> {
    Ok(app_support_dir()?.join("sync"))
}

#[cfg(not(test))]
pub(crate) fn app_support_dir() -> Result<PathBuf, ConfigError> {
    let home =
        env::var_os("HOME").ok_or_else(|| ConfigError::NoSupportDir("$HOME not set".into()))?;
    let mut p = PathBuf::from(home);
    if cfg!(target_os = "macos") {
        p.push("Library/Application Support");
    } else if cfg!(target_os = "linux") {
        // Honour XDG when set; otherwise fall back to the conventional default.
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
            p = PathBuf::from(xdg);
        } else {
            p.push(".config");
        }
    } else {
        return Err(ConfigError::NoSupportDir(format!(
            "unsupported platform: {}",
            env::consts::OS
        )));
    }
    p.push("ferrispass");
    Ok(p)
}

/// Unit tests never use the user's folder. The shell they build loads the
/// settings, the recent vaults and the Touch ID registry from it, so a test
/// reading the real folder would depend on the Mac it runs on, and one that
/// saves would change the user's app. Each test process gets a folder of its
/// own in the temp directory instead, made on first use and open to the user
/// only.
#[cfg(test)]
pub(crate) fn app_support_dir() -> Result<PathBuf, ConfigError> {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    Ok(DIR.get_or_init(make_test_support_dir).clone())
}

#[cfg(test)]
fn make_test_support_dir() -> PathBuf {
    let root = env::temp_dir().join(format!("ferrispass-test-{}", std::process::id()));
    // Process ids come round again. What an earlier test process with this
    // id left behind is removed before this one reads anything, and the
    // folder is made new so it gets the mode below.
    match fs::remove_dir_all(&root) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => panic!("cannot clear {}: {error}", root.display()),
    }
    let dir = root.join("ferrispass");
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    if let Err(error) = builder.create(&dir) {
        panic!("cannot create {}: {error}", dir.display());
    }
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real folder holds the user's settings, recent vaults, Touch ID
    /// registry, update notes and sync bindings. A unit test reading it
    /// depends on that Mac; one writing it changes the user's app.
    #[test]
    fn tests_never_read_the_real_application_support_dir() {
        let dir = app_support_dir().expect("a support folder for the tests");
        let shown = dir.to_string_lossy();
        assert!(
            !shown.contains("Library/Application Support"),
            "a unit test reached the user's folder: {shown}"
        );
        assert!(
            shown.contains(&format!("ferrispass-test-{}/", std::process::id())),
            "not the folder of this test process: {shown}"
        );
        assert!(dir.starts_with(env::temp_dir()), "{shown}");
        assert_eq!(
            app_support_dir().unwrap(),
            dir,
            "one folder for the whole test process"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for folder in [dir.as_path(), dir.parent().unwrap()] {
                let mode = fs::metadata(folder).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{}", folder.display());
            }
        }
    }

    /// Background callers wait out `Busy` and report everything else. A lock
    /// file that cannot be reached answers the same way every time, so
    /// classing it as contention spent the whole retry budget first and then
    /// blamed a process that was never running.
    #[test]
    fn a_lock_that_cannot_be_reached_is_not_something_to_wait_out() {
        let contended: ConfigError = super::super::lock::Unavailable::Contended.into();
        assert!(contended.is_busy());

        let broken: ConfigError =
            super::super::lock::Unavailable::Broken(io::Error::other("no such directory")).into();
        assert!(!broken.is_busy(), "waiting cannot make the lock appear");
    }
    use tempfile::TempDir;

    fn fixture(local_path: &str) -> SyncConfig {
        SyncConfig {
            schema_version: CURRENT_SCHEMA_VERSION,
            provider: SyncProvider::SharePoint,
            account_id: None,
            account_email: "alice@contoso.onmicrosoft.com".into(),
            site_id: "contoso.sharepoint.com,abc-guid,def-guid".into(),
            drive_id: "b!drive-id".into(),
            item_id: "01ITEMID".into(),
            last_etag: "\"{guid},1}\"".into(),
            local_path: PathBuf::from(local_path),
            remote_url: "https://contoso.sharepoint.com/sites/MyTeam/Shared%20Documents/p.kdbx"
                .into(),
            authenticated_at: Some(1_700_000_000),
            remote_bookmark: None,
            tenant: None,
            uploaded_local_revision: None,
            last_exchange: Default::default(),
            only_mine: false,
        }
    }

    /// An iCloud binding leaves every Graph field empty and names its file
    /// in `remote_url` and the bookmark, so a guard that compared only the
    /// Graph ones called two different iCloud vaults the same relationship
    /// and let a stale write land on the wrong one.
    #[test]
    fn two_icloud_bindings_for_different_files_are_not_one_relationship() {
        let base = SyncConfig {
            schema_version: 2,
            provider: SyncProvider::ICloudDrive,
            account_id: None,
            account_email: String::new(),
            site_id: String::new(),
            drive_id: String::new(),
            item_id: String::new(),
            last_etag: "etag-1".into(),
            local_path: PathBuf::from("/vaults/team.kdbx"),
            remote_url: "/iCloud/team.kdbx".into(),
            authenticated_at: None,
            remote_bookmark: Some("bookmark-a".into()),
            tenant: None,
            uploaded_local_revision: None,
            last_exchange: Default::default(),
            only_mine: false,
        };

        let mut moved = base.clone();
        moved.remote_url = "/iCloud/other.kdbx".into();
        moved.remote_bookmark = Some("bookmark-b".into());
        assert!(!same_relationship(&base, &moved));

        // What a sync legitimately moves is not a different relationship.
        let mut synced = base.clone();
        synced.last_etag = "etag-2".into();
        synced.uploaded_local_revision = Some("revision".into());
        assert!(same_relationship(&base, &synced));
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = TempDir::new().unwrap();
        let cfg = fixture("/tmp/example.kdbx");
        save_in(dir.path(), &cfg).unwrap();
        let loaded = load_in(dir.path(), Path::new("/tmp/example.kdbx")).unwrap();
        assert_eq!(loaded.as_ref(), Some(&cfg));
    }

    /// A config written before `authenticated_at` existed must load with
    /// the field defaulting to `None` (so the "Connected since" line is
    /// simply omitted) rather than failing to parse and dropping the whole
    /// sync binding on upgrade.
    #[test]
    fn pre_feature_config_loads_with_no_authenticated_at() {
        let dir = TempDir::new().unwrap();
        let cfg = fixture("/tmp/legacy.kdbx");
        // Serialise, then strip the new field to mimic an older file.
        let mut json: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("authenticated_at");
        let path = dir
            .path()
            .join(format!("{}.json", path_hash(&cfg.local_path)));
        fs::write(&path, serde_json::to_string(&json).unwrap()).unwrap();

        let loaded = load_in(dir.path(), &cfg.local_path).unwrap().unwrap();
        assert_eq!(loaded.authenticated_at, None);
    }

    #[test]
    fn legacy_sharepoint_config_defaults_to_schema_one() {
        let dir = TempDir::new().unwrap();
        let cfg = fixture("/tmp/schema-one.kdbx");
        let mut json = serde_json::to_value(&cfg).unwrap();
        let object = json.as_object_mut().unwrap();
        object.remove("schema_version");
        object.remove("remote_bookmark");
        let path = dir
            .path()
            .join(format!("{}.json", path_hash(&cfg.local_path)));
        fs::write(path, serde_json::to_vec(&json).unwrap()).unwrap();

        let loaded = load_in(dir.path(), &cfg.local_path).unwrap().unwrap();
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.provider, SyncProvider::SharePoint);
        assert_eq!(loaded.remote_bookmark, None);
    }

    #[test]
    fn load_missing_returns_none() {
        let dir = TempDir::new().unwrap();
        let result = load_in(dir.path(), Path::new("/tmp/never-saved.kdbx")).unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn delete_removes_existing_then_is_noop() {
        let dir = TempDir::new().unwrap();
        let cfg = fixture("/tmp/to-delete.kdbx");
        save_in(dir.path(), &cfg).unwrap();
        delete_in(dir.path(), &cfg.local_path).unwrap();
        assert_eq!(load_in(dir.path(), &cfg.local_path).unwrap(), None);
        // Second delete must succeed (idempotent - disconnect retries are common).
        delete_in(dir.path(), &cfg.local_path).unwrap();
    }

    #[test]
    fn distinct_paths_get_distinct_files() {
        let dir = TempDir::new().unwrap();
        let a = fixture("/tmp/work.kdbx");
        let b = fixture("/tmp/personal.kdbx");
        save_in(dir.path(), &a).unwrap();
        save_in(dir.path(), &b).unwrap();
        // Both still readable after writing the other - would fail if hashes
        // collided or paths weren't part of the key.
        assert_eq!(
            load_in(dir.path(), &a.local_path).unwrap().as_ref(),
            Some(&a)
        );
        assert_eq!(
            load_in(dir.path(), &b.local_path).unwrap().as_ref(),
            Some(&b)
        );
    }

    /// Whoever deletes a sign-in asks who else needs it. A damaged file says
    /// nothing, and one that cannot be read must not look like nobody.
    #[test]
    fn the_settings_of_the_others_are_all_there_or_it_says_so() {
        let dir = TempDir::new().unwrap();
        let others = || others_than_in(dir.path(), Path::new("/tmp/own.kdbx"));
        let gone = others_than_in(&dir.path().join("gone"), Path::new("/tmp/own.kdbx"));
        assert_eq!(gone.unwrap(), []);
        let other = fixture("/tmp/other.kdbx");
        for config in [&fixture("/tmp/own.kdbx"), &other] {
            save_in(dir.path(), config).unwrap();
        }
        fs::write(dir.path().join("damaged.json"), "{ definitely not json").unwrap();
        fs::write(dir.path().join("no-text.json"), [0xff, 0xfe]).unwrap();
        assert_eq!(others().unwrap(), std::slice::from_ref(&other));

        fs::create_dir(dir.path().join("a-folder.json")).unwrap();
        assert!(matches!(others(), Err(ConfigError::Io(..))));
    }

    /// The id becomes the name of an entry in the keychain, and the file is one
    /// that anybody can change.
    #[test]
    fn an_id_that_cannot_be_one_is_none() {
        let read = |id: serde_json::Value| {
            let mut json = serde_json::to_value(fixture("/tmp/id.kdbx")).unwrap();
            json["account_id"] = id;
            serde_json::from_value::<SyncConfig>(json).expect("the rest counts")
        };
        for id in ["8c8ab1f0c1d2e3f4", "0a7b1c2d-0000-4000-8000-00000000beef"] {
            let config = read(id.into());
            assert_eq!(config.account_id.as_ref().map(AccountId::as_str), Some(id));
            assert_eq!(
                read(serde_json::to_value(&config.account_id).unwrap()),
                config
            );
        }
        let too_long = "a".repeat(65);
        let odd = ["", " ", "me@example.invalid", "a/b", "a\nb", "ä", &too_long];
        for id in odd {
            assert_eq!(read(id.into()).account_id, None, "{id:?}");
        }
        for id in [
            serde_json::json!(null),
            serde_json::json!(7),
            serde_json::json!({"a": 1}),
        ] {
            assert_eq!(read(id).account_id, None);
        }
        // 0.9.6 has no such place, and settings without an id look as before.
        let text = serde_json::to_string(&fixture("/tmp/id.kdbx")).unwrap();
        assert!(!text.contains("account_id"));
    }

    /// 0.9.6 has no such place and leaves it out when it writes, and anybody can
    /// change the file. Then nothing is known, and all the rest counts.
    #[test]
    fn what_is_known_since_the_last_exchange_can_be_missing() {
        let read = |known: Option<serde_json::Value>| {
            let mut json = serde_json::to_value(fixture("/tmp/known.kdbx")).unwrap();
            if let Some(known) = known {
                json["last_exchange"] = known;
            }
            let config = serde_json::from_value::<SyncConfig>(json);
            config.expect("the rest counts").last_exchange
        };
        let nothing = LastExchange::default();
        assert_eq!(read(None), nothing);
        for odd in [
            serde_json::json!(null),
            serde_json::json!(7),
            serde_json::json!({"at": "now"}),
            serde_json::json!({"at": 1_700_000_000, "in_question": [7]}),
        ] {
            assert_eq!(read(Some(odd)), nothing);
        }
        let known = LastExchange {
            at: Some(1_700_000_000),
            in_question: vec!["entry:c:1".into()],
        };
        assert_eq!(read(Some(serde_json::to_value(&known).unwrap())), known);
        assert!(known.time().is_some());
        let text = serde_json::to_string(&fixture("/tmp/known.kdbx")).unwrap();
        assert!(!text.contains("last_exchange"));

        // A clock was wrong, or somebody has written this.
        let now = keepass::db::Times::now().and_utc().timestamp();
        for at in [now + 3_600, i64::MAX, i64::MIN] {
            let at = Some(at);
            let known = LastExchange {
                at,
                ..nothing.clone()
            };
            assert_eq!(known.time(), None);
        }
    }

    /// Whoever saves an older copy of the settings neither takes away what is
    /// known by now nor brings back what was known of an exchange before. What
    /// is open also stays if that copy has its own time or nobody knows any.
    #[test]
    fn what_is_known_stays_with_its_exchange() {
        let with = |at, open: &[&str]| SyncConfig {
            last_exchange: LastExchange {
                at,
                in_question: open.iter().map(ToString::to_string).collect(),
            },
            ..fixture("/tmp/known.kdbx")
        };
        for at in [None, Some(2)] {
            for (copy, there) in [(vec![], vec!["entry:c:1"]), (vec!["entry:c:1"], vec![])] {
                let there = with(at, &there);
                let saved = with_what_is_there(&with(at, &copy), there.clone());
                assert_eq!(saved, there);
            }
        }

        let known = |at| LastExchange {
            at: Some(at),
            in_question: Vec::new(),
        };
        let there = SyncConfig {
            last_etag: "2".into(),
            last_exchange: known(2),
            ..fixture("/tmp/known.kdbx")
        };
        let saved = |copy: &SyncConfig| with_what_is_there(copy, there.clone()).last_exchange;
        let without = |etag: &str| SyncConfig {
            last_etag: etag.into(),
            last_exchange: LastExchange::default(),
            ..there.clone()
        };
        assert_eq!(saved(&without("2")), known(2));
        assert_eq!(saved(&without("3")), LastExchange::default());
        let sent = SyncConfig {
            uploaded_local_revision: Some("another".into()),
            last_exchange: Default::default(),
            ..without("2")
        };
        assert_eq!(saved(&sent), LastExchange::default());
        let newer = SyncConfig {
            last_exchange: known(3),
            ..there.clone()
        };
        assert_eq!(saved(&newer), known(3));
        let another_vault = SyncConfig {
            item_id: "another".into(),
            ..without("2")
        };
        assert_eq!(saved(&another_vault), LastExchange::default());
    }

    /// Whoever syncs has read the settings before that, and Microsoft can have said
    /// since who gets to the file.
    #[test]
    fn who_gets_to_the_file_stays_with_the_file() {
        for only_mine in [true, false] {
            let there = SyncConfig {
                only_mine,
                ..fixture("/tmp/only_mine.kdbx")
            };
            let copy = SyncConfig {
                only_mine: !only_mine,
                last_etag: "newer".into(),
                ..there.clone()
            };
            let saved = with_what_is_there(&copy, there.clone());
            assert_eq!((saved.only_mine, &*saved.last_etag), (only_mine, "newer"));
            let another_file = SyncConfig {
                item_id: "another".into(),
                ..copy
            };
            let saved = with_what_is_there(&another_file, there);
            assert_eq!(saved.only_mine, !only_mine);
        }
    }

    /// An id that was noted meanwhile ends no relationship, another one does.
    #[test]
    fn another_account_is_another_relationship() {
        let vault = |id: &str, address: &str| SyncConfig {
            account_id: AccountId::new(id),
            account_email: address.into(),
            ..fixture("/tmp/own.kdbx")
        };
        let work = vault("work", "me@example.invalid");
        let noted = vault("", "me@example.invalid");
        assert!(same_relationship(&work, &noted) && same_relationship(&noted, &work));
        let private = vault("private", "me@example.invalid");
        assert!(!same_relationship(&work, &private));
    }

    #[test]
    fn the_copy_of_a_file_in_icloud_drive_is_found_wherever_the_file_is_now() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("corrupt.json"), "{ no").unwrap();
        save_in(dir.path(), &fixture("/tmp/sharepoint.kdbx")).unwrap();
        for (local, remote) in [("/a.kdbx", "/drive/A.kdbx"), ("/b.kdbx", "/drive/B.kdbx")] {
            let bookmark = format!("bookmark of {remote}");
            let config =
                SyncConfig::new_icloud(local.into(), remote.into(), bookmark, String::new());
            save_in(dir.path(), &config).unwrap();
        }
        let found = |file: &str, resolve: &dyn Fn(&str) -> Option<PathBuf>| {
            let mut found = all_in(dir.path())
                .filter(|config| config.is_of_icloud_file(Path::new(file), resolve))
                .map(|config| config.local_path);
            (found.next(), found.next())
        };
        let only = |copy: &str| (Some(PathBuf::from(copy)), None);
        let gone = |_: &str| None;
        assert_eq!(found("/drive/A.kdbx", &gone), only("/a.kdbx"));
        assert_eq!(found("/drive/B.kdbx", &gone), only("/b.kdbx"));
        assert_eq!(found("/drive/C.kdbx", &gone), (None, None));
        let shared = fixture("/tmp/sharepoint.kdbx").remote_url;
        assert_eq!(found(&shared, &gone), (None, None));

        // Renamed in the Finder, and another file has the old name now.
        let moved = |bookmark: &str| {
            (bookmark == "bookmark of /drive/A.kdbx").then(|| PathBuf::from("/drive/Neu.kdbx"))
        };
        assert_eq!(found("/drive/Neu.kdbx", &moved), only("/a.kdbx"));
        assert_eq!(found("/drive/A.kdbx", &moved), (None, None));
    }

    #[test]
    fn path_hash_is_stable_across_calls() {
        let p = Path::new("/Users/alice/Documents/vault.kdbx");
        assert_eq!(path_hash(p), path_hash(p));
        assert_ne!(path_hash(p), path_hash(Path::new("/elsewhere.kdbx")));
    }
}
