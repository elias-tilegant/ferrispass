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

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncConfig {
    /// Version of the persisted binding. Missing values are legacy
    /// SharePoint v1 files and are upgraded after the next successful
    /// provider restore/write.
    #[serde(default = "legacy_schema_version")]
    pub schema_version: u8,
    pub provider: SyncProvider,
    /// User-facing identity (e.g. `alice@contoso.onmicrosoft.com`). Also used
    /// as the Keychain account key when looking up the refresh token.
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
            account_email: String::new(),
            site_id: String::new(),
            drive_id: String::new(),
            item_id: String::new(),
            // iCloud's revision is the content digest, and the file that
            // was just published is a copy of the local one, so what the
            // remote holds and what we sent are the same value here.
            uploaded_local_revision: Some(revision.clone()),
            last_etag: revision,
            local_path,
            remote_url: remote_path.display().to_string(),
            authenticated_at: now_unix(),
            remote_bookmark: Some(bookmark),
            tenant: None,
        }
    }

    pub fn mark_current_schema(&mut self) {
        self.schema_version = CURRENT_SCHEMA_VERSION;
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

    fn is_of_remote_file(&self, drive_id: &str, item_id: &str) -> bool {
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
/// have to be one operation.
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
pub fn save_unlocked(config: &SyncConfig) -> Result<(), ConfigError> {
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
    copies(|config| config.is_of_icloud_file(file, now_at))
}

/// The same for a vault in SharePoint or OneDrive.
pub fn copies_of_remote_file(drive_id: &str, item_id: &str) -> Vec<PathBuf> {
    copies(|config| config.is_of_remote_file(drive_id, item_id))
}

fn copies(are_of_it: impl Fn(&SyncConfig) -> bool) -> Vec<PathBuf> {
    let copies = on_record().into_iter().filter(are_of_it);
    copies.map(|config| config.local_path).collect()
}

/// Where the file of a bookmark is now.
fn now_at(bookmark: &str) -> Option<PathBuf> {
    let (path, _) = super::icloud::resolve_bookmark(bookmark).ok()?;
    Some(path)
}

/// Whether another vault still relies on the account-level refresh token.
/// Disconnect uses this after deleting its own config so one vault cannot
/// revoke every other vault connected to the same Microsoft account.
pub fn has_account_binding(account_email: &str) -> Result<bool, ConfigError> {
    has_account_binding_in(&sync_dir()?, account_email)
}

/// The vaults that sync with this Microsoft account.
pub fn vaults_of_account(account_email: &str) -> Result<Vec<PathBuf>, ConfigError> {
    vaults_of_account_in(&sync_dir()?, account_email)
}

/// Every vault that syncs, and with what.
pub fn synced_vaults() -> Result<Vec<(PathBuf, SyncProvider)>, ConfigError> {
    let mut vaults = Vec::new();
    for_bindings(&sync_dir()?, |config| {
        vaults.push((config.local_path, config.provider));
        true
    })?;
    Ok(vaults)
}

// --- *_in variants take the directory explicitly so tests can use a tempdir
// without mutating $HOME (which would require unsafe under the 2024 edition,
// blocked by the crate's `forbid(unsafe_code)` policy).

pub(crate) fn ensure_dir_in(dir: &Path) -> Result<(), ConfigError> {
    fs::create_dir_all(dir).map_err(|e| ConfigError::Io(dir.to_path_buf(), e))
}

pub(crate) fn load_in(dir: &Path, local_path: &Path) -> Result<Option<SyncConfig>, ConfigError> {
    let path = dir.join(format!("{}.json", path_hash(local_path)));
    match fs::read_to_string(&path) {
        Ok(text) => {
            let cfg: SyncConfig =
                serde_json::from_str(&text).map_err(|e| ConfigError::Parse(path.clone(), e))?;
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
/// and the uploaded revision, are not.
pub fn same_relationship(left: &SyncConfig, right: &SyncConfig) -> bool {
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

pub(crate) fn has_account_binding_in(dir: &Path, account_email: &str) -> Result<bool, ConfigError> {
    let mut found = false;
    for_bindings_of_account(dir, account_email, |_| {
        found = true;
        false
    })?;
    Ok(found)
}

pub(crate) fn vaults_of_account_in(
    dir: &Path,
    account_email: &str,
) -> Result<Vec<PathBuf>, ConfigError> {
    let mut vaults = Vec::new();
    for_bindings_of_account(dir, account_email, |config| {
        vaults.push(config.local_path);
        true
    })?;
    Ok(vaults)
}

/// Hands over every config that binds this account, for as long as
/// `wants_more` says so.
fn for_bindings_of_account(
    dir: &Path,
    account_email: &str,
    mut wants_more: impl FnMut(SyncConfig) -> bool,
) -> Result<(), ConfigError> {
    for_bindings(dir, |config| {
        let is_one = config.provider == SyncProvider::SharePoint
            && config.account_email.eq_ignore_ascii_case(account_email);
        !is_one || wants_more(config)
    })
}

/// The same for every config that can be read.
fn for_bindings(
    dir: &Path,
    mut wants_more: impl FnMut(SyncConfig) -> bool,
) -> Result<(), ConfigError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(ConfigError::Io(dir.to_path_buf(), error)),
    };
    for entry in entries {
        let entry = entry.map_err(|error| ConfigError::Io(dir.to_path_buf(), error))?;
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let text =
            fs::read_to_string(&path).map_err(|error| ConfigError::Io(path.clone(), error))?;
        // A damaged config for an unrelated vault must not prevent account
        // cleanup after the current vault's binding has already been removed.
        // It cannot reliably prove that it binds this account, so ignore it.
        let Ok(config) = serde_json::from_str::<SyncConfig>(&text) else {
            continue;
        };
        if !wants_more(config) {
            break;
        }
    }
    Ok(())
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
        assert!(has_account_binding_in(dir.path(), "ALICE@contoso.onmicrosoft.com").unwrap());
        assert!(!has_account_binding_in(dir.path(), "bob@example.invalid").unwrap());

        delete_in(dir.path(), &a.local_path).unwrap();
        assert!(has_account_binding_in(dir.path(), &b.account_email).unwrap());
        delete_in(dir.path(), &b.local_path).unwrap();
        assert!(!has_account_binding_in(dir.path(), &b.account_email).unwrap());
    }

    #[test]
    fn corrupt_config_does_not_block_account_binding_scan() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("corrupt.json"), "{ definitely not json").unwrap();

        assert!(!has_account_binding_in(dir.path(), "alice@example.invalid").unwrap());

        let cfg = fixture("/tmp/still-bound.kdbx");
        save_in(dir.path(), &cfg).unwrap();
        assert!(has_account_binding_in(dir.path(), &cfg.account_email).unwrap());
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
