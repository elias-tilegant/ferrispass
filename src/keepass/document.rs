use crate::app::search::SearchTexts;
use crate::custom_icon::CustomIcons;
use crate::domain::{CustomField, VaultSnapshot, as_in_a_file};
use crate::keepass::history::{self, archive};
use crate::keepass::merge::ApplyError;
use crate::keepass::merge::deleted::{self, Record};
use crate::keepass::repository::{
    find_entry_id, find_group_id, snapshot_with_icons, with_key_file,
};
use crate::keepass::save_trouble::SaveTrouble;
use chrono::{DateTime, Utc};
use keepass::{
    Database, DatabaseKey,
    db::{EntryMut, GroupId, GroupMut, GroupRef, MAX_GROUP_DEPTH, Times, fields},
};
use sha2::{Digest as _, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
    fmt, fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use zeroize::Zeroizing;

mod changed_file;
mod clock;
mod copy;
mod editing;
mod entry_edit;
mod files;
mod folders;
mod health;
mod import;
#[cfg(test)]
mod in_a_file;
mod live;
mod master_key;
mod open_steps;
mod own_files;
mod previous;
mod versions;

pub(crate) use changed_file::{ChangedFile, Unmergeable};
#[cfg(test)]
pub(crate) use clock::stopped::Clock as StoppedClock;
pub use copy::VaultCopy;
pub(crate) use copy::is_the_same_place;
use editing::Unsaved;
pub use editing::{Editing, EntryCopy, GivenUp};
pub use entry_edit::{
    Deleted, EditDone, EditMerge, EditOutcome, EntryField, FieldQuestion, FieldValue, FieldWrite,
    OpenedEntry, merge_edit,
};
pub(crate) use files::contents_of;
pub use files::{EntryFile, FileTrouble};
use health::Strengths;
pub use health::{
    EntryPast, Guess, HeldEntry, KnownStrength, PasswordStamp, PasswordState, PasswordToEstimate,
    is_reference,
};
pub use import::NewEntry;
use live::LiveDatabase;
pub(crate) use master_key::{KeyNumber, NewKey, is_wrong_key, open_with_one_of};
use open_steps::OpenSince;
use own_files::OwnFiles;
pub use versions::{
    BroughtBack, Costs, Difference, EntryVersion, EntryVersions, HistorySeen, VersionPart,
    WholeVersion,
};

/// Tag we use to mark favourites. Compared case-insensitively on read so
/// vaults that already use "favorite" / "FAVORITE" / etc. just work.
/// Single canonical casing on write keeps the database tidy.
pub const FAVORITE_TAG: &str = "Favorite";

/// What the trash is called in the file. KeePass and KeePassXC look for it by
/// its id, and the app has its own word for it.
pub(super) const RECYCLE_BIN: &str = "Recycle Bin";

/// Whether the tag is the star of an entry and no word somebody chose.
pub fn is_star(tag: &str) -> bool {
    tag.eq_ignore_ascii_case(FAVORITE_TAG)
}

/// A database with its custom icons decoded: the only form in which
/// [`VaultDocument::replace_database`] takes one. A merge can bring in icons
/// that take seconds to decode, so whoever has a new database makes this of
/// it in the background, and the main thread only puts it in place. What the
/// person has chosen goes into the vault at once, through [`Self::of_known`].
pub(crate) struct DecodedDatabase {
    database: Database,
    icons: CustomIcons,
    /// What the same merge makes of the vault without the edits that its file
    /// lacks, see [`VaultDocument::answered`]. `None` if nobody has asked.
    without: Option<Result<Database, ApplyError>>,
}

impl DecodedDatabase {
    /// Decodes the icons that `known`, those of the document the database is
    /// for, does not have yet.
    pub(crate) fn new(database: Database, known: CustomIcons) -> Self {
        let mut icons = known.catching_up();
        // Built to be thrown away. It asks for the same icons in the same
        // order as the snapshot of the document will, so the same ones fit
        // into the budget and none is left to decode then.
        drop(snapshot_with_icons(&database, &mut icons));
        Self {
            database,
            icons,
            without: None,
        }
    }

    /// Like [`Self::new`], but stops before the next icon once `abort` is
    /// aborted, and drops the database: there is `None` then.
    pub(crate) fn with_abort(
        database: Database,
        known: CustomIcons,
        abort: &SaveAbortHandle,
    ) -> Option<Self> {
        let decoded = Self::new(database, known.asking(abort));
        (!abort.is_aborted()).then_some(decoded)
    }

    /// For the main thread: decodes nothing. An icon `known` doesn't have
    /// shows as none until a merge in the background or the next unlock has
    /// decoded it.
    pub(crate) fn of_known(database: Database, known: CustomIcons) -> Self {
        Self {
            database,
            icons: known.only_known(),
            without: None,
        }
    }
}

pub struct VaultDocument {
    database: LiveDatabase,
    snapshot: Arc<VaultSnapshot>,
    /// What a search in the snapshot looks through, once there was one. It is
    /// gone with the snapshot, and with the document.
    search_texts: OnceLock<SearchTexts>,
    /// The custom icons the snapshot shows, decoded. They stay from one
    /// snapshot to the next and go away with the document.
    icons: CustomIcons,
    /// Display/source path of the key file selected at unlock time.
    keyfile_path: Option<PathBuf>,
    /// Exact key material that successfully opened the database. The type
    /// zeroizes itself on drop. Reusing it prevents an external keyfile
    /// replacement from silently changing the key used by the next save.
    database_key: DatabaseKey,
    /// Keys this vault had before, the newest last, for as long as its cloud
    /// copy may still have one of them.
    former_keys: Vec<(KeyNumber, DatabaseKey)>,
    /// The key that opened the file in the cloud when the vault was tied to it,
    /// if it was none of the vault's own.
    key_there: Option<DatabaseKey>,
    /// Which key this one is since the unlock.
    key_number: KeyNumber,
    /// The newest key the cloud copy is known to have had.
    cloud_key: KeyNumber,
    /// At the last look none of the keys opened the cloud copy.
    copy_has_its_own_key: bool,
    /// Whether there is a password in the key, or a key file alone.
    has_password: bool,
    /// The number of the state the document is in. Every mutator funnels
    /// through `refresh_snapshot`, which gives it a new one. The sync merge
    /// flow snapshots this alongside the database clone it diffs against and
    /// compares it again when the merged result is ready to install - a
    /// mismatch means the user edited the document mid-merge, and installing
    /// the merged copy would silently discard that edit.
    ///
    /// Two states never have the same number. An edit that is given up can
    /// bring back a state there was before, and that has its number again, so
    /// a number that is lower does not say that a state is older.
    generation: u64,
    /// How strong the passwords are, as far as the page "Security" has asked.
    strengths: Strengths,
    /// The highest number there has been.
    last_generation: u64,
    /// The number of the state that is in the file.
    in_file: u64,
    /// See [`Self::has_open_step`].
    open_steps: HashMap<String, OpenSince>,
    /// The entries with an edit that the file does not have yet, by their ids.
    unsaved: HashMap<String, Unsaved>,
    /// Canonical write target plus the exact bytes revision that was opened or
    /// last saved. Shared with background save payloads so a completed save
    /// advances the baseline before a queued save snapshots again.
    storage: Arc<Mutex<Option<StorageState>>>,
    /// Shared in the same way.
    own_files: OwnFiles,
    look: own_files::Look,
}

/// When an entry was last changed, when it expires, and how many earlier
/// versions of it the file keeps. The times are times and not words, so that
/// the screen that shows them words them in its own language, for the day on
/// which it does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EntryTimes {
    pub changed_at: Option<DateTime<Utc>>,
    /// Only for an entry that is set to expire. KeePass programs write some
    /// date into every entry and say in a second field whether it counts.
    pub expires_at: Option<DateTime<Utc>>,
    pub earlier_versions: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DiskRevision([u8; 32]);

impl DiskRevision {
    /// The revision of no file, so that every file is another one.
    fn unknown() -> Self {
        Self([0; 32])
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }

    /// As [`crate::sync::config::local_revision`] writes it.
    fn name(&self) -> String {
        let digits: String = self.0.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("sha256:{digits}")
    }

    fn from_path(path: &Path) -> Result<Self, io::Error> {
        let mut file = fs::File::open(path)?;
        // Nobody has opened a file of that size, so it is another one.
        crate::keepass::limits::validate_kdbx_size(file.metadata()?.len())?;
        let mut hasher = Sha256::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok(Self(hasher.finalize().into()))
    }
}

/// What FerrisPass has written into a vault's file, on its way to the cloud.
#[derive(Clone)]
pub struct PublishedBytes {
    pub bytes: Arc<Vec<u8>>,
    /// The key that opens them. It comes from under the same lock as they do:
    /// a save with a new key may end at any time.
    pub(crate) key: KeyNumber,
}

/// Not the vault, not even encrypted.
impl fmt::Debug for PublishedBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PublishedBytes")
            .field("encrypted_bytes", &self.bytes.len())
            .field("key", &self.key)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct StorageState {
    path: PathBuf,
    /// Unknown once a save has looked at a file that somebody else has written.
    revision: DiskRevision,
    /// The one FerrisPass has opened or written last, whatever is there by now.
    own_revision: DiskRevision,
    /// The key of the file at that revision.
    key: KeyNumber,
}

impl StorageState {
    /// The bytes of the file, as long as nobody else has written it.
    fn read_unchanged(&self) -> Result<PublishedBytes, SaveError> {
        let _sidecar_lock = acquire_save_lock(&self.path)?;
        let _target_lock = acquire_target_lock(&self.path)?;
        let bytes = read_bounded_file(&self.path)?;
        if DiskRevision::from_bytes(&bytes) != self.revision {
            return Err(SaveError::ExternalModification(self.path.clone()));
        }
        Ok(PublishedBytes {
            bytes: Arc::new(bytes),
            key: self.key,
        })
    }
}

/// The key a password and a key file make, as KDBX uses it: hashes only.
pub(crate) fn key_from_sources(
    password: &str,
    keyfile_path: Option<&Path>,
) -> Result<DatabaseKey, io::Error> {
    let mut key = DatabaseKey::new();
    if !password.is_empty() {
        key = key.with_password(password);
    }
    if let Some(path) = keyfile_path {
        key = with_key_file(key, path)?;
    }
    Ok(key)
}

impl VaultDocument {
    pub fn new(
        database: Database,
        snapshot: VaultSnapshot,
        password: String,
        keyfile_path: Option<PathBuf>,
    ) -> Self {
        let database_key = key_from_sources(&password, keyfile_path.as_deref())
            .expect("VaultDocument::new keyfile must be readable");
        Self::new_with_key(database, snapshot, keyfile_path, database_key)
            .opened_without_password(password.is_empty())
    }

    /// The password is deliberately not a parameter and never stored. It is
    /// consumed once to build `database_key`, which keeps only its SHA-256,
    /// the one form KDBX actually uses, and zeroizes on drop. Keeping the
    /// plaintext for the life of the session bought nothing and made every
    /// memory dump a disclosure of a credential the user very likely reuses.
    pub(crate) fn new_with_key(
        database: Database,
        snapshot: VaultSnapshot,
        keyfile_path: Option<PathBuf>,
        database_key: DatabaseKey,
    ) -> Self {
        Self {
            database: LiveDatabase::new(database),
            snapshot: Arc::new(snapshot),
            search_texts: OnceLock::new(),
            icons: CustomIcons::default(),
            keyfile_path,
            database_key,
            former_keys: Vec::new(),
            key_there: None,
            key_number: KeyNumber::default(),
            cloud_key: KeyNumber::default(),
            copy_has_its_own_key: false,
            has_password: true,
            generation: 0,
            strengths: Strengths::default(),
            last_generation: 0,
            in_file: 0,
            open_steps: HashMap::new(),
            unsaved: HashMap::new(),
            storage: Arc::new(Mutex::new(None)),
            own_files: OwnFiles::default(),
            look: own_files::Look::default(),
        }
    }

    /// Keeps the icons the document's first snapshot was built with, so the
    /// first change does not decode them again.
    pub(crate) fn with_icons(mut self, icons: CustomIcons) -> Self {
        self.icons = icons;
        self
    }

    pub(crate) fn new_with_storage(
        database: Database,
        snapshot: VaultSnapshot,
        keyfile_path: Option<PathBuf>,
        database_key: DatabaseKey,
        storage_path: PathBuf,
        revision: DiskRevision,
    ) -> Self {
        Self {
            database: LiveDatabase::new(database),
            snapshot: Arc::new(snapshot),
            search_texts: OnceLock::new(),
            icons: CustomIcons::default(),
            keyfile_path,
            database_key,
            former_keys: Vec::new(),
            key_there: None,
            key_number: KeyNumber::default(),
            cloud_key: KeyNumber::default(),
            copy_has_its_own_key: false,
            has_password: true,
            generation: 0,
            strengths: Strengths::default(),
            last_generation: 0,
            in_file: 0,
            open_steps: HashMap::new(),
            unsaved: HashMap::new(),
            own_files: OwnFiles::opened(&revision),
            look: own_files::Look::default(),
            storage: Arc::new(Mutex::new(Some(StorageState {
                path: storage_path,
                own_revision: revision.clone(),
                revision,
                key: KeyNumber::default(),
            }))),
        }
    }

    /// Current mutation generation - see the field docs. Compare two reads
    /// for equality only; the absolute value carries no meaning.
    pub fn generation(&self) -> u64 {
        self.assert_nothing_slipped_by();
        self.generation
    }

    /// The bytes this vault was read from or last written as, named as
    /// [`crate::sync::config::local_revision`] does it. The file can have others
    /// by now. `None` while a save runs.
    pub(crate) fn own_revision(&self) -> Option<String> {
        let storage = self.storage.try_lock().ok()?;
        storage.as_ref().map(|state| state.own_revision.name())
    }

    /// Whether the name `target` is free and still leads to where this vault
    /// had its file. Nowhere else can that be made again. For the background: a
    /// disk that is gone can keep it waiting. `None` while a save runs.
    pub(crate) fn old_place_is_free(
        &self,
        target: &Path,
    ) -> Option<impl FnOnce() -> bool + Send + use<>> {
        let storage = self.storage.try_lock().ok()?;
        let had = storage.as_ref()?.path.clone();
        let target = target.to_path_buf();
        Some(move || {
            !super::create::is_taken(&target)
                && canonical_target_path(&target).is_ok_and(|leads_to| leads_to == had)
        })
    }

    pub fn snapshot(&self) -> &VaultSnapshot {
        self.assert_nothing_slipped_by();
        &self.snapshot
    }

    /// The texts a search in [`Self::snapshot`] looks through.
    pub fn search_texts(&self) -> &SearchTexts {
        self.search_texts
            .get_or_init(|| SearchTexts::of(&self.snapshot))
    }

    /// False for a vault in an older KeePass format. It can be read, and only
    /// KDBX 4 is written ([`SaveError::UnwritableFormat`]).
    pub fn can_be_written(&self) -> bool {
        matches!(
            self.database.config.version,
            keepass::config::DatabaseVersion::KDB4(_)
        )
    }

    /// Every change ends in [`Self::refresh_snapshot`], see [`live`]. The
    /// tests find one that does not.
    fn assert_nothing_slipped_by(&self) {
        debug_assert!(
            !self.database.is_changed(),
            "the vault was changed and nobody has looked at it since"
        );
    }

    /// Optional keyfile path - same reason as `password()`. `None` for
    /// password-only vaults.
    pub fn keyfile_path(&self) -> Option<&Path> {
        self.keyfile_path.as_deref()
    }

    pub(crate) fn database_key(&self) -> DatabaseKey {
        self.database_key.clone()
    }

    /// Borrow the live `Database` for diff / read-only operations (e.g. by
    /// the sync conflict-resolution path).
    pub fn database(&self) -> &Database {
        &self.database
    }

    /// Cheap O(1) clone of the snapshot - used by hot render paths to avoid the
    /// expensive deep-clone of the group tree + every entry. `Arc` (not `Rc`) so
    /// the document can be built on a background thread before being handed to UI.
    pub fn snapshot_rc(&self) -> Arc<VaultSnapshot> {
        Arc::clone(&self.snapshot)
    }

    /// Wiped when the caller drops it. Every caller copies the cleartext out
    /// of the database, and the buffers they leave behind are the ones the
    /// allocator hands to whatever asks next.
    pub fn password_for_entry(&self, entry_id: &str) -> Option<Zeroizing<String>> {
        self.database
            .iter_all_entries()
            .find(|entry| entry.id().to_string() == entry_id)
            .and_then(|entry| entry.get_password().map(ToOwned::to_owned))
            .filter(|password: &String| !password.is_empty())
            .map(Zeroizing::new)
    }

    /// Read a single custom-field (non-standard string) value off an
    /// entry. Used by the launcher path to look up `SAP_CONN`, etc.
    /// without snapshotting all custom fields. Returns `None` when the
    /// entry doesn't exist or the field isn't set.
    /// Wiped on drop: a custom field can be marked protected, and the SAP
    /// launch profile stores a connection password in one.
    pub fn custom_field_value(&self, entry_id: &str, key: &str) -> Option<Zeroizing<String>> {
        let entry = self
            .database
            .iter_all_entries()
            .find(|e| e.id().to_string() == entry_id)?;
        let value = entry.fields.get(key)?;
        Some(Zeroizing::new(value.get().clone()))
    }

    /// The times of every entry in the vault, deleted ones included, by the
    /// entry's id. One walk over the file, for a list that shows them all.
    pub fn entry_times(&self) -> HashMap<String, EntryTimes> {
        self.database
            .iter_all_entries()
            .map(|entry| {
                let times = EntryTimes {
                    changed_at: entry.times.last_modification.map(|at| at.and_utc()),
                    expires_at: expires_at(&entry.times),
                    earlier_versions: entry
                        .history
                        .as_ref()
                        .map_or(0, |history| history.get_entries().len()),
                };
                (entry.id().to_string(), times)
            })
            .collect()
    }

    /// Raw `otp` field of an entry - `otpauth://...` URL or bare secret.
    /// Used to prefill the Edit modal so the user can change/remove it.
    /// Returns `None` if the entry has no OTP set.
    /// Wiped on drop: this is the seed that generates every future code, not
    /// one code.
    pub fn otp_url_for_entry(&self, entry_id: &str) -> Option<Zeroizing<String>> {
        let entry = self
            .database
            .iter_all_entries()
            .find(|e| e.id().to_string() == entry_id)?;
        entry
            .get_raw_otp_value()
            .map(|value| value.to_string())
            .filter(|value: &String| !value.trim().is_empty())
            .map(Zeroizing::new)
    }

    /// Compute the current TOTP code for an entry, if one is configured.
    /// Returns `None` when the entry has no `otp` field, the field is malformed,
    /// or the system clock is unreadable. Cheap (~microseconds), so we call it
    /// from the per-second UI tick rather than caching.
    pub fn totp_for_entry(&self, entry_id: &str) -> Option<OtpDisplay> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        self.totp_for_entry_at(entry_id, now)
    }

    /// Whether somebody has switched the recycle bin of this vault off. A
    /// vault that says nothing about it has not been asked yet, and gets one
    /// with the first entry that is deleted.
    pub fn trash_is_off(&self) -> bool {
        self.database.meta.recyclebin_enabled == Some(false)
    }

    /// How long a one-time code of this entry holds, usually 30 seconds.
    /// `None` when it has none, or a seed nobody can read.
    pub fn code_period(&self, entry_id: &str) -> Option<Duration> {
        self.totp_for_entry_at(entry_id, Duration::ZERO)
            .map(|otp| otp.period)
    }

    /// The TOTP code of an entry at `now`, the time since 1970, and how long
    /// it holds from then, to the fraction of a second. The windows pass the
    /// time in (`services::one_time_code::now`), so that what they show, what
    /// they copy and when they clear it follow one clock.
    pub fn totp_for_entry_at(&self, entry_id: &str, now: Duration) -> Option<OtpDisplay> {
        let entry = self
            .database
            .entry(find_entry_id(&self.database, entry_id)?)?;
        one_time_code_at(entry.get_raw_otp_value()?, now)
    }

    /// Build a self-contained payload that can be sent to a background thread
    /// for an atomic save. We clone the database here (cheap relative to the
    /// Argon2 KDF that runs inside `Database::save`) so the foreground keeps
    /// full ownership of the live document and stays responsive while save runs.
    pub fn save_payload(&self) -> SavePayload {
        self.assert_nothing_slipped_by();
        let expected_storage = self
            .storage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let mut database = self.database.clone();
        if !self.unsaved.is_empty() {
            // What waits for an edit to be given up is not for the file.
            database.prune_unused_custom_icons();
        }
        SavePayload {
            database,
            database_key: self.database_key.clone(),
            key_number: self.key_number,
            must_open: false,
            makes_the_file_again: false,
            as_of: self.own_files.goes_on(),
            own_files: self.own_files.clone(),
            storage: Arc::clone(&self.storage),
            expected_storage,
            over: None,
        }
    }

    /// Build a save payload for a merged database while retaining the local
    /// file revision guard and canonical storage target.
    pub fn save_payload_for_database(&self, database: Database) -> SavePayload {
        let expected_storage = self
            .storage
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        SavePayload {
            database,
            database_key: self.database_key.clone(),
            key_number: self.key_number,
            must_open: false,
            makes_the_file_again: false,
            as_of: self.own_files.goes_on(),
            own_files: self.own_files.clone(),
            storage: Arc::clone(&self.storage),
            expected_storage,
            over: None,
        }
    }

    /// The icons decoded so far, for [`DecodedDatabase::new`]. The images are
    /// shared, not copied.
    pub(crate) fn known_icons(&self) -> CustomIcons {
        self.icons.clone()
    }

    /// Install an already-published merge result without replacing the
    /// document's credentials or shared storage revision. While an edit waits
    /// for the file, only [`Self::answered`] makes one for this.
    pub(crate) fn replace_database(&mut self, merged: DecodedDatabase) {
        let DecodedDatabase {
            database,
            icons,
            without,
        } = merged;
        debug_assert!(
            self.unsaved.is_empty() || without.is_some(),
            "a merge that knows nothing of the edits"
        );
        let before = std::mem::replace(&mut *self.database, database);
        self.icons = icons;
        if let Some(without) = without {
            self.follow_the_merge(without, &before);
        }
        self.refresh_snapshot();
    }

    /// Read the exact currently-bound vault bytes for a manual or retry sync.
    /// The storage revision is verified while the same guards used by saves are
    /// held, so a retargeted symlink or externally replaced KDBX can never be
    /// uploaded under this document's cloud binding.
    pub fn read_current_bytes(&self) -> Result<PublishedBytes, SaveError> {
        self.current_bytes_reader()()
    }

    /// [`Self::read_current_bytes`] as a `Send` closure. An in-flight save
    /// holds the storage mutex across the whole KDF + fsync, so the read
    /// must happen on a background thread - calling the closure on the UI
    /// thread can freeze the app for the full save duration.
    pub fn current_bytes_reader(
        &self,
    ) -> impl FnOnce() -> Result<PublishedBytes, SaveError> + Send + 'static {
        let storage = Arc::clone(&self.storage);
        move || {
            let storage = storage.lock().map_err(|_| SaveError::StorageState)?;
            let state = storage.as_ref().ok_or(SaveError::StorageUnbound)?;
            state.read_unchanged()
        }
    }

    /// Asks macOS once more to confirm the last save of this document, which
    /// has replaced the file without that word. The file is only read: writing
    /// it again would give it other bytes, and send them to every other
    /// device, each time it is tried.
    pub fn confirm_last_save(
        &self,
        target_path: &Path,
    ) -> impl FnOnce() -> Result<SaveReceipt, SaveError> + Send + 'static {
        let storage = Arc::clone(&self.storage);
        let target_path = target_path.to_path_buf();
        move || {
            let storage = storage.lock().map_err(|_| SaveError::StorageState)?;
            let state = storage.as_ref().ok_or(SaveError::StorageUnbound)?;
            let actual = fs::canonicalize(target_path).map_err(SaveError::ResolveTarget)?;
            if actual != state.path {
                return Err(SaveError::TargetChanged {
                    expected: state.path.clone(),
                    actual,
                });
            }
            let published = state.read_unchanged()?;
            // Left behind when the name the file was written under could not
            // be removed. The next save would stop at it.
            reject_hardlinked_target(&state.path)?;
            Ok(SaveReceipt {
                published,
                durability: match sync_parent_directory(&state.path) {
                    Ok(()) => SaveDurability::Durable,
                    Err(error) => SaveDurability::DirectorySyncFailed(error.to_string()),
                },
            })
        }
    }

    /// Create a new entry under `group_id` (the stringified `GroupId`), apply
    /// the draft fields, refresh the cached snapshot, and return the new
    /// entry's id. Caller is expected to schedule a background save afterwards.
    pub fn create_entry(
        &mut self,
        group_id_str: &str,
        draft: &EntryDraft,
    ) -> Result<String, MutationError> {
        let id = self.make_entry(group_id_str, draft)?;
        self.refresh_snapshot();
        Ok(id)
    }

    /// The same for a caller that has something to do yet before the change is
    /// complete.
    fn make_entry(
        &mut self,
        group_id_str: &str,
        draft: &EntryDraft,
    ) -> Result<String, MutationError> {
        let draft = draft.checked()?;
        let group_id =
            find_group_id(&self.database, group_id_str).ok_or(MutationError::GroupNotFound)?;
        let mut group = self
            .database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        Ok(add_filled(&mut group, &draft).id().to_string())
    }

    /// Add or remove the favorite-marker tag on an entry. The convention
    /// is a single tag named `Favorite` (case-insensitive on read), which
    /// KeePassXC users already commonly use to flag favourites - this
    /// keeps our "Favorites" view in sync with what the user sees in
    /// other clients. Returns the new starred state. Caller is expected
    /// to schedule a background save.
    pub fn toggle_starred(&mut self, entry_id_str: &str) -> Result<bool, MutationError> {
        let entry_id =
            find_entry_id(&self.database, entry_id_str).ok_or(MutationError::EntryNotFound)?;
        let mut entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;

        let was_starred = entry.tags.iter().any(|tag| is_star(tag));
        let changed_at = next_change_time([entry.times.last_modification]);
        archive(&mut entry);
        entry.edit(|entry| {
            if was_starred {
                entry.tags.retain(|tag| !is_star(tag));
            } else {
                entry.tags.push(FAVORITE_TAG.to_string());
            }
        });
        entry.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        Ok(!was_starred)
    }

    /// Toggle the KeePass `IsExpanded` flag on a group. Persisting via
    /// the standard save flow keeps the user's sidebar collapse state
    /// across sessions and across other clients (KeePassXC and KeePass2
    /// honour the same flag, so dipping in from another app doesn't
    /// scramble what's open here). Returns `Ok` even when no flip is
    /// needed - idempotent.
    pub fn set_group_expanded(
        &mut self,
        group_id_str: &str,
        expanded: bool,
    ) -> Result<(), MutationError> {
        let group_id =
            find_group_id(&self.database, group_id_str).ok_or(MutationError::GroupNotFound)?;
        let group = self.database.group(group_id);
        if group.is_some_and(|group| group.is_expanded == expanded) {
            return Ok(());
        }
        let mut group = self
            .database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        // IsExpanded is presentation state, not group content. In particular,
        // do not make a local collapse outrank a concurrent rename during
        // merge by advancing the group's content timestamp.
        group.is_expanded = expanded;
        self.refresh_snapshot();
        Ok(())
    }

    /// Replace the entry's icon with a custom-icon blob. keepass-rs stores
    /// `bytes` verbatim, and `crate::custom_icon` decides on the next read
    /// whether they are drawn, so a caller with foreign bytes asks it first.
    /// Used by the favicon downloader; safe to call repeatedly (each call
    /// replaces any previous icon, including a previously-downloaded one).
    pub fn set_entry_custom_icon(
        &mut self,
        entry_id_str: &str,
        bytes: Vec<u8>,
    ) -> Result<(), MutationError> {
        let entry_id =
            find_entry_id(&self.database, entry_id_str).ok_or(MutationError::EntryNotFound)?;
        let entry = self.database.entry(entry_id);
        if entry
            .as_ref()
            .and_then(|entry| entry.custom_icon())
            .is_some_and(|icon| icon.data.as_slice() == bytes.as_slice())
        {
            return Ok(());
        }
        let mut entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let changed_at = next_change_time([entry.times.last_modification]);
        archive(&mut entry);
        // `set_icon_custom_new` registers a fresh `CustomIconId` and leaves
        // the previous image in the table. Re-fetching favicons for a whole
        // vault would otherwise grow it on every run and push its icon table
        // away from every other copy, so the prune below collects it.
        let mut icon = entry.set_icon_custom_new(bytes);
        icon.last_modification_time = Some(changed_at);
        entry.times.last_modification = Some(changed_at);
        // `refresh_snapshot` collects the replaced image, unless the version
        // archived above still needs it.
        self.refresh_snapshot();
        Ok(())
    }

    /// Move an entry into `target_group_id`. Used by the drag-and-drop UI
    /// to relocate entries between groups; trash-drop and the explicit
    /// delete buttons go through `delete_entry` instead so the recycle
    /// bin gets lazily created when needed.
    pub fn move_entry(
        &mut self,
        entry_id_str: &str,
        target_group_id_str: &str,
    ) -> Result<(), MutationError> {
        let entry_id =
            find_entry_id(&self.database, entry_id_str).ok_or(MutationError::EntryNotFound)?;
        // A sync can have put it into the trash since somebody chose it.
        let target_id = self.folder_outside_trash(target_group_id_str)?;
        let entry = self.database.entry(entry_id);
        if entry.is_some_and(|entry| entry.parent().id() == target_id) {
            return Ok(());
        }
        let mut entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        // Both clocks, although the merge is content with the one for the
        // place: FerrisPass up to 0.9.5 on another device refuses to merge a
        // move that left the other clock alone.
        let changed_at =
            next_change_time([entry.times.last_modification, entry.times.location_changed]);
        archive_and_move(&mut entry, target_id)?;
        entry.times.last_modification = Some(changed_at);
        entry.times.location_changed = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Move an entry to the database's Recycle Bin (creating one if missing).
    /// We deliberately don't expose hard-delete from this API yet - that lives
    /// behind the future "Empty trash" affordance in the Trash sidebar view.
    pub fn delete_entry(&mut self, entry_id_str: &str) -> Result<(), MutationError> {
        let entry_id =
            find_entry_id(&self.database, entry_id_str).ok_or(MutationError::EntryNotFound)?;
        let entry = self
            .database
            .entry(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let previous_parent = entry.parent().id();
        if self.is_in_trash(previous_parent) {
            return Ok(());
        }
        let changed_at =
            next_change_time([entry.times.last_modification, entry.times.location_changed]);
        let recycle_bin_id = self.ensure_recycle_bin();
        let mut entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        archive_and_move(&mut entry, recycle_bin_id)
            .map_err(|_| MutationError::RecycleBinUnavailable)?;
        entry.previous_parent_group = Some(previous_parent);
        entry.times.last_modification = Some(changed_at);
        entry.times.location_changed = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Permanently remove an entry from the database. Bypasses the Recycle
    /// Bin - call this only after explicit user confirmation; the data is
    /// unrecoverable once `save_async` flushes the result to disk.
    pub fn delete_entry_permanent(&mut self, entry_id_str: &str) -> Result<(), MutationError> {
        let entry_id =
            find_entry_id(&self.database, entry_id_str).ok_or(MutationError::EntryNotFound)?;
        let entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let deleted_at =
            next_change_time([entry.times.last_modification, entry.times.location_changed]);
        let record = Record::of_entry(&entry.as_ref(), deleted_at);
        history::delete(entry);
        // `EntryTrack::remove` uses wall-clock seconds directly. A rapid edit
        // may already have advanced the entry timestamp to preserve ordering,
        // so make the tombstone monotonic as well or native merge can mistake
        // the deletion for an older change and resurrect the entry.
        self.database
            .deleted_objects
            .insert(entry_id.uuid(), Some(deleted_at));
        deleted::note(&mut self.database, [(entry_id.uuid(), record)]);
        self.refresh_snapshot();
        Ok(())
    }

    /// Move an entry out of the Recycle Bin. KeePass' `PreviousParentGroup`
    /// points it back to its original group; root is the safe fallback when
    /// that group no longer exists or is itself inside the Recycle Bin.
    pub fn restore_entry(&mut self, entry_id_str: &str) -> Result<(), MutationError> {
        let entry_id =
            find_entry_id(&self.database, entry_id_str).ok_or(MutationError::EntryNotFound)?;
        let entry = self
            .database
            .entry(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let current_parent = entry.parent().id();
        if !self.is_in_trash(current_parent) {
            return Ok(());
        }
        let target_id = self.home_from_trash(entry.previous_parent_group);
        if current_parent == target_id && entry.previous_parent_group.is_none() {
            return Ok(());
        }
        let changed_at =
            next_change_time([entry.times.last_modification, entry.times.location_changed]);
        let mut entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        archive_and_move(&mut entry, target_id)
            .map_err(|_| MutationError::RecycleBinUnavailable)?;
        entry.previous_parent_group = None;
        entry.times.last_modification = Some(changed_at);
        entry.times.location_changed = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Where something in the Trash that was in `previous` goes back to.
    fn home_from_trash(&self, previous: Option<keepass::db::GroupId>) -> keepass::db::GroupId {
        previous
            .filter(|group| self.database.group(*group).is_some() && !self.is_in_trash(*group))
            .unwrap_or_else(|| self.database.root().id())
    }

    /// Create a new group under `parent_id_str` and return its stringified id.
    /// Trims the name and rejects empty values up front so we don't end up
    /// with anonymous rows in the sidebar. One in the Trash is refused as a
    /// parent: a sync can have put it there since somebody chose it, and
    /// whatever is put into the new group would be deleted along with the
    /// rest. Caller is expected to schedule a background save afterwards.
    pub fn create_group(
        &mut self,
        parent_id_str: &str,
        name: &str,
    ) -> Result<String, MutationError> {
        let parent_id = self.folder_outside_trash(parent_id_str)?;
        let id = self.make_group(parent_id, name)?;
        self.refresh_snapshot();
        Ok(id.to_string())
    }

    /// The same for a caller that has something to do yet before the change is
    /// complete.
    fn make_group(&mut self, parent_id: GroupId, name: &str) -> Result<GroupId, MutationError> {
        let name = as_in_a_file(name);
        let name = name.trim();
        if name.is_empty() {
            return Err(MutationError::GroupNameEmpty);
        }
        if depth_of(&self.database, parent_id) >= MAX_GROUP_DEPTH {
            return Err(MutationError::GroupTooDeep);
        }
        let mut parent = self
            .database
            .group_mut(parent_id)
            .ok_or(MutationError::GroupNotFound)?;
        let mut new_group = parent.add_group();
        new_group.name = name.to_string();
        new_group.times.last_modification = Some(clock::now());
        Ok(new_group.id())
    }

    /// Rename an existing group. Empty names are rejected (would leave a
    /// blank row in the sidebar), and so is a group in the trash: it comes
    /// back first. Bumps `last_modification` so other KeePass clients see the
    /// change on the next sync.
    pub fn rename_group(
        &mut self,
        group_id_str: &str,
        new_name: &str,
    ) -> Result<(), MutationError> {
        let new_name = as_in_a_file(new_name);
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err(MutationError::GroupNameEmpty);
        }
        let group_id = self.folder_outside_trash(group_id_str)?;
        let group = self.database.group(group_id);
        if group.is_some_and(|group| group.name == new_name) {
            return Ok(());
        }
        let mut group = self
            .database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        let changed_at = next_change_time([group.times.last_modification]);
        let mut group = group.track_changes();
        group.edit(|group| group.name = new_name.to_string());
        group.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Move a group below another group while rejecting root moves, recycle
    /// bin moves, and cycles. Used by headless clients as well as future UI
    /// drag-and-drop support.
    pub fn move_group(
        &mut self,
        group_id_str: &str,
        target_group_id_str: &str,
    ) -> Result<(), MutationError> {
        let root_id = self.database.root().id();
        let group_id =
            find_group_id(&self.database, group_id_str).ok_or(MutationError::GroupNotFound)?;
        let target_id = find_group_id(&self.database, target_group_id_str)
            .ok_or(MutationError::GroupNotFound)?;
        if group_id == root_id {
            return Err(MutationError::CannotMoveRoot);
        }
        if self
            .database
            .recycle_bin()
            .is_some_and(|rb| rb.id() == group_id)
        {
            return Err(MutationError::CannotMoveRecycleBin);
        }
        if group_id == target_id || group_is_within(&self.database, target_id, group_id) {
            return Err(MutationError::WouldCreateCycle);
        }
        let group = self
            .database
            .group(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        if group
            .parent()
            .is_some_and(|parent| parent.id() == target_id)
        {
            return Ok(());
        }
        check_depth(&group, target_id)?;
        // Both are written below, so it has to come after both.
        let changed_at =
            next_change_time([group.times.last_modification, group.times.location_changed]);
        let mut group = self
            .database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        group
            .move_to(target_id)
            .map_err(|_| MutationError::WouldCreateCycle)?;
        group.times.location_changed = Some(changed_at);
        // Both clocks, like `move_entry` and `delete_group`: the native merge
        // only applies a relocation when the moving side is newer, and a tied
        // `last_modification` leaves a pure move to the group tie-break.
        group.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Soft-delete a group: move the entire subtree to the Recycle Bin.
    /// Mirrors `delete_entry`'s contract - reversible via the Trash view.
    /// Refuses to delete the root, the Recycle Bin itself, or any group
    /// whose subtree contains the Recycle Bin (the latter only happens
    /// when another client moved RB under a sub-group; `move_to` would
    /// otherwise return `WouldCreateCycle` which we surface as a clearer
    /// error message).
    pub fn delete_group(&mut self, group_id_str: &str) -> Result<(), MutationError> {
        let root_id = self.database.root().id();
        if root_id.to_string() == group_id_str {
            return Err(MutationError::CannotDeleteRoot);
        }
        if let Some(rb) = self.database.recycle_bin()
            && rb.id().to_string() == group_id_str
        {
            return Err(MutationError::CannotDeleteRecycleBin);
        }
        let group_id =
            find_group_id(&self.database, group_id_str).ok_or(MutationError::GroupNotFound)?;
        if let Some(rb_id) = self.database.recycle_bin().map(|g| g.id())
            && let Some(target) = self.database.root().group(group_id)
            && subtree_contains(&target, rb_id)
        {
            return Err(MutationError::CannotDeleteRecycleBin);
        }
        let recycle_bin_id = self.database.recycle_bin().map(|bin| bin.id());
        let group = self
            .database
            .group(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        let previous_parent = group.parent().ok_or(MutationError::CannotDeleteRoot)?.id();
        if self.is_in_trash(previous_parent) {
            return Ok(());
        }
        // One that is still to be made stands at the top.
        let depth_of_the_bin = recycle_bin_id.map_or(1, |bin| depth_of(&self.database, bin));
        if depth_of_the_bin + levels(&group) > MAX_GROUP_DEPTH {
            return Err(MutationError::GroupTooDeepForRecycleBin);
        }
        let changed_at =
            next_change_time([group.times.last_modification, group.times.location_changed]);
        let recycle_bin_id = self.ensure_recycle_bin();
        let mut group = self
            .database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        let mut group = group.track_changes();
        group.previous_parent_group = Some(previous_parent);
        group.move_to(recycle_bin_id).map_err(|e| match e {
            keepass::db::MoveGroupError::CannotMoveRoot => MutationError::CannotDeleteRoot,
            _ => MutationError::RecycleBinUnavailable,
        })?;
        group.times.last_modification = Some(changed_at);
        group.times.location_changed = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Restore a group from the Recycle Bin to its previous parent, falling
    /// back to the root if that parent no longer exists, is also trashed or
    /// was moved so far down that the group does not fit into it any more.
    pub fn restore_group(&mut self, group_id_str: &str) -> Result<(), MutationError> {
        let group_id =
            find_group_id(&self.database, group_id_str).ok_or(MutationError::GroupNotFound)?;
        let root_id = self.database.root().id();
        let recycle_bin_id = self.database.recycle_bin().map(|group| group.id());
        let group = self
            .database
            .group(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        let current_parent = group.parent().ok_or(MutationError::CannotMoveRoot)?.id();
        if !recycle_bin_id.is_some_and(|rb| group_is_within(&self.database, current_parent, rb)) {
            return Ok(());
        }
        let target_id = group
            .previous_parent_group
            .filter(|candidate| {
                self.database.group(*candidate).is_some()
                    && !recycle_bin_id
                        .is_some_and(|rb| group_is_within(&self.database, *candidate, rb))
                    && check_depth(&group, *candidate).is_ok()
            })
            .unwrap_or(root_id);
        // Both are written below, so it has to come after both.
        let changed_at =
            next_change_time([group.times.last_modification, group.times.location_changed]);
        let mut group = self
            .database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        group.previous_parent_group = None;
        group
            .move_to(target_id)
            .map_err(|_| MutationError::RecycleBinUnavailable)?;
        group.times.location_changed = Some(changed_at);
        // See `move_group`: a restore is a relocation and needs both clocks.
        group.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    /// Returns the recycle-bin group id, creating one under the root if the
    /// database doesn't already have one set in `meta.recyclebin_uuid`.
    fn ensure_recycle_bin(&mut self) -> keepass::db::GroupId {
        ensure_recycle_bin(&mut self.database)
    }

    /// Stands for a sync that brought `change`.
    #[cfg(test)]
    pub(crate) fn synced_for_test(&mut self, change: impl FnOnce(&mut Database)) {
        change(&mut self.database);
        self.refresh_snapshot();
    }

    /// Stands for one that nobody has heard of yet.
    #[cfg(test)]
    pub(crate) fn changed_unheard_for_test(&mut self, change: impl FnOnce(&mut Database)) {
        change(&mut self.database);
        // Or the guard above would find it.
        self.database.is_seen();
    }

    fn refresh_snapshot(&mut self) {
        // After every edit: an image whose last history version was just
        // trimmed away is now unreferenced, and every mutation path ends here.
        // An edit that can still be given up brings that version back, so the
        // image waits.
        if self.unsaved.is_empty() {
            self.database.prune_unused_custom_icons();
        }
        self.follow_the_entries();
        self.database.is_seen();
        self.own_files.goes_on();
        self.generation = self.next_generation();
        self.last_generation = self.generation;
        self.snapshot = Arc::new(snapshot_with_icons(&self.database, &mut self.icons));
        self.search_texts = OnceLock::new();
    }
}

/// KeePass's `Meta/HistoryMaxItems` default (KeePass 2.x and KeePassXC).
const HISTORY_MAX_ITEMS_DEFAULT: usize = 10;

/// KeePassXC's `Meta/HistoryMaxSize` default, applied when the element is
/// absent, the same way `HISTORY_MAX_ITEMS_DEFAULT` is.
const HISTORY_MAX_SIZE_DEFAULT: usize = 6 * 1024 * 1024;

/// The byte budget the vault asks a history to stay inside: absent → the
/// KeePassXC default, negative → unlimited (KeePass's -1 convention), zero →
/// a real budget of nothing.
///
/// KeePass measures the serialized XML, which nothing here reproduces
/// exactly, so this is only ever used to answer "could the other copy still
/// be holding this?", never to drop anything.
pub(crate) fn history_size_cap(db: &Database) -> Option<usize> {
    match db.meta.history_max_size {
        None => Some(HISTORY_MAX_SIZE_DEFAULT),
        Some(n) if n < 0 => None,
        Some(n) => Some(n as usize),
    }
}

/// The trash of a vault, turned on or made if need be.
pub(super) fn ensure_recycle_bin(database: &mut Database) -> GroupId {
    if let Some(id) = database.recycle_bin().map(|group| group.id()) {
        if database.meta.recyclebin_enabled != Some(true) {
            database.meta.recyclebin_enabled = Some(true);
            database.meta.recyclebin_changed =
                Some(next_change_time([database.meta.recyclebin_changed]));
        }
        return id;
    }
    let mut root = database.root_mut();
    let mut bin = root.add_group();
    bin.name = RECYCLE_BIN.to_string();
    let id = bin.id();
    database.meta.recyclebin_enabled = Some(true);
    database.meta.recyclebin_uuid = Some(id.uuid());
    database.meta.recyclebin_changed = Some(next_change_time([database.meta.recyclebin_changed]));
    id
}

/// Archive what an entry holds and move it. A move that fails has archived
/// nothing: with a full history that would cost the oldest version.
fn archive_and_move(entry: &mut EntryMut<'_>, target: GroupId) -> Result<(), MutationError> {
    if entry.as_ref().database().group(target).is_none() {
        return Err(MutationError::GroupNotFound);
    }
    archive(entry);
    entry
        .move_to(target)
        .map_err(|_| MutationError::GroupNotFound)
}

/// The per-entry history cap the vault asks for: absent → KeePass default,
/// negative → unlimited (KeePass's -1 convention).
pub(crate) fn history_cap(db: &Database) -> Option<usize> {
    match db.meta.history_max_items {
        None => Some(HISTORY_MAX_ITEMS_DEFAULT),
        Some(n) if n < 0 => None,
        Some(n) => Some(n as usize),
    }
}

/// The fields of an entry, for `create_entry` and for an edit. An existing
/// entry is never written from a draft alone: see `entry_edit` for how an edit
/// finds out what it may write.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct EntryDraft {
    pub title: String,
    pub username: String,
    /// Wiped when the draft is dropped. The editor rebuilds a draft on every
    /// keystroke that changes the fingerprint, so a plain `String` left one
    /// dead copy of the password per edit for the allocator to reuse.
    pub password: Zeroizing<String>,
    pub url: String,
    pub notes: String,
    pub tags: Vec<String>,
    /// 2FA secret. Either a raw `otpauth://...` URL (preferred - keeps
    /// algorithm/digits/period/issuer config) or just the base32 secret. Empty
    /// = no OTP. Stored as a *protected* field because the value is the seed
    /// that generates every future code, and wiped on drop for the same
    /// reason as the password beside it.
    pub otp: Zeroizing<String>,
    /// When the entry expires, in UTC. `None` if it never does.
    pub expires: Option<chrono::NaiveDateTime>,
    /// Non-standard string fields (KeePassXC's "Additional attributes").
    /// Drives our launcher detection (`SAP_CONN`, etc.) and round-trips
    /// through other clients. Entries with empty `key` are skipped on
    /// write, so the editor can keep blank rows around without polluting
    /// the saved database.
    pub custom_fields: Vec<CustomField>,
    /// The files by their names, which are all different.
    pub files: Vec<EntryFile>,
    /// The number of its standard icon. `None` if it has none, or a picture.
    /// It is there to tell what the entry is, and only a new entry is given
    /// it: an edit leaves the icon as it is.
    pub standard_icon: Option<usize>,
}

impl EntryDraft {
    /// The same with every value as the file will have it, see [`as_in_a_file`].
    /// `before` is what the entry had. A field that is still the same stays:
    /// another program can have protected it, and then the file holds every
    /// character of it.
    fn as_in_a_file(&self, before: &Self) -> Self {
        let mut draft = self.clone();
        let built_in = [
            (&mut draft.title, &before.title),
            (&mut draft.username, &before.username),
            (&mut draft.url, &before.url),
            (&mut draft.notes, &before.notes),
        ];
        let built_in = built_in.into_iter().filter(|(mine, before)| mine != before);
        let built_in = built_in.map(|(mine, _)| mine);
        let extras = draft.custom_fields.iter_mut();
        let extras = extras.flat_map(|extra| {
            let value = (!extra.protected).then_some(&mut extra.value);
            [Some(&mut extra.key), value].into_iter().flatten()
        });
        for text in built_in.chain(&mut draft.tags).chain(extras) {
            if let Cow::Owned(written) = as_in_a_file(text) {
                *text = written;
            }
        }
        draft.tags.retain(|tag| !tag.is_empty());
        draft
    }

    /// What a new entry gets of it, or why there cannot be one.
    fn checked(&self) -> Result<Self, MutationError> {
        let draft = self.as_in_a_file(&Self::default());
        entry_edit::check_names(&draft.custom_fields, &[])?;
        Ok(draft)
    }
}

super::packed::packed!(EntryDraft {
    title,
    username,
    password,
    url,
    notes,
    tags,
    otp,
    expires,
    custom_fields,
    files,
    standard_icon
});

/// The password must stay in a zeroizing container. A plain `String`
/// compiles just as well, and the editor rebuilds a draft on every keystroke
/// that changes the fingerprint, so it would leave one dead copy of the
/// password per edit behind for the allocator to hand out again. Checked at
/// compile time because that is the only place the difference is visible:
/// reading the freed buffer to prove the wipe is undefined behaviour.
const _: fn(&EntryDraft) = |draft| {
    fn wipes_on_drop(_: &Zeroizing<String>) {}
    wipes_on_drop(&draft.password);
    // The OTP field is the seed that generates every future code, not one
    // code, so it is the same kind of secret.
    wipes_on_drop(&draft.otp);
    // An extra field can hold a password as well.
    fn wipes_itself(_: &[impl zeroize::ZeroizeOnDrop]) {}
    wipes_itself(&draft.custom_fields);
};

/// The read paths that hand a secret out of the database. Each returns an
/// owned copy, and the buffer each caller drops is one the allocator hands to
/// whatever asks next.
const _: fn(&VaultDocument) = |document| {
    fn wipes_on_drop(_: Option<Zeroizing<String>>) {}
    wipes_on_drop(document.password_for_entry(""));
    wipes_on_drop(document.custom_field_value("", ""));
    wipes_on_drop(document.otp_url_for_entry(""));
    wipes_on_drop(document.version_secret("", 0, VersionPart::Password));
};

/// When something with these times expires, for an entry that is set to.
fn expires_at(times: &Times) -> Option<DateTime<Utc>> {
    times
        .expiry
        .filter(|_| times.expires == Some(true))
        .map(|at| at.and_utc())
}

impl fmt::Debug for EntryDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EntryDraft")
            .field("title_chars", &self.title.chars().count())
            .field("username_chars", &self.username.chars().count())
            .field("has_password", &!self.password.is_empty())
            .field("url_chars", &self.url.chars().count())
            .field("notes_chars", &self.notes.chars().count())
            .field("tag_count", &self.tags.len())
            .field("has_otp", &!self.otp.is_empty())
            .field("expires", &self.expires.is_some())
            .field("custom_field_count", &self.custom_fields.len())
            .field("file_count", &self.files.len())
            .field(
                "protected_custom_field_count",
                &self
                    .custom_fields
                    .iter()
                    .filter(|field| field.protected)
                    .count(),
            )
            .finish()
    }
}

/// A new entry with all that is in `draft`, which was [`EntryDraft::checked`].
fn add_filled<'a>(group: &'a mut GroupMut<'_>, draft: &EntryDraft) -> EntryMut<'a> {
    let mut entry = group.add_entry();
    apply_draft_to_entry(&mut entry, draft);
    entry.tags = draft.tags.clone();
    if draft.expires.is_some() {
        entry_edit::set_expiry(&mut entry.times, draft.expires);
    }
    for file in &draft.files {
        entry.add_attachment(file.name(), file.value());
    }
    if let Some(icon) = draft.standard_icon {
        entry.set_icon_builtin(icon);
    }
    entry
}

/// Fill a new entry from `draft`, all but its tags, its expiry and its files.
pub(super) fn apply_draft_to_entry<E>(entry: &mut E, draft: &EntryDraft)
where
    E: std::ops::DerefMut<Target = keepass::db::Entry>,
{
    set_or_clear_unprotected(entry, fields::TITLE, &draft.title);
    set_or_clear_unprotected(entry, fields::USERNAME, &draft.username);
    set_or_clear_unprotected(entry, fields::URL, &draft.url);
    set_or_clear_unprotected(entry, "Notes", &draft.notes);
    if draft.password.is_empty() {
        // Clear by writing empty protected value.
        entry.set_protected(fields::PASSWORD, "");
    } else {
        entry.set_protected(fields::PASSWORD, draft.password.as_str());
    }
    if draft.otp.trim().is_empty() {
        entry.set_protected(fields::OTP, "");
    } else {
        // Store as protected - the value contains the TOTP seed.
        entry.set_protected(fields::OTP, draft.otp.trim().to_string());
    }
    apply_custom_fields(entry, &draft.custom_fields);
    entry.times.last_modification = Some(clock::now());
}

/// Write the extra fields of a new entry. Empty keys are skipped - the editor
/// leaves blank rows around for the "+" button to fill, and we don't want
/// those polluting the save.
fn apply_custom_fields<E>(entry: &mut E, draft_fields: &[CustomField])
where
    E: std::ops::DerefMut<Target = keepass::db::Entry>,
{
    for cf in draft_fields {
        let key = cf.key.trim();
        if key.is_empty() {
            continue;
        }
        if cf.protected {
            entry.set_protected(key, cf.value.clone());
        } else {
            entry.set_unprotected(key, cf.value.clone());
        }
    }
}

fn subtree_contains(root: &keepass::db::GroupRef<'_>, target: keepass::db::GroupId) -> bool {
    if root.id() == target {
        return true;
    }
    root.groups().any(|child| subtree_contains(&child, target))
}

pub(crate) fn group_is_within(
    database: &Database,
    candidate: keepass::db::GroupId,
    ancestor: keepass::db::GroupId,
) -> bool {
    let mut current = Some(candidate);
    while let Some(group_id) = current {
        if group_id == ancestor {
            return true;
        }
        current = database
            .group(group_id)
            .and_then(|group| group.parent().map(|parent| parent.id()));
    }
    false
}

/// How many groups are above this one. KeePass does not open a vault with more
/// than [`MAX_GROUP_DEPTH`] above any, and the fork does not save one.
pub(super) fn depth_of(database: &Database, group: GroupId) -> usize {
    let above = |id: &GroupId| Some(database.group(*id)?.parent()?.id());
    std::iter::successors(above(&group), above).count()
}

/// How many groups there are from this one down to the deepest in it.
fn levels(group: &GroupRef<'_>) -> usize {
    let deepest = group.groups().map(|group| levels(&group)).max();
    1 + deepest.unwrap_or(0)
}

/// Whether a group can go into another one with all that is in it.
fn check_depth(group: &GroupRef<'_>, target: GroupId) -> Result<(), MutationError> {
    if depth_of(group.database(), target) + levels(group) > MAX_GROUP_DEPTH {
        return Err(MutationError::GroupTooDeep);
    }
    Ok(())
}

/// How far ahead a version may be dated for a change to go one second past it.
/// As far as the merge believes a time, and a minute more: the change itself
/// can land just beyond that limit, and the next one must not fall back.
const MAX_FOLLOWED_LEAD: chrono::TimeDelta =
    chrono::TimeDelta::seconds(super::merge::MAX_CLOCK_SKEW.num_seconds() + 60);

/// The time a change made now gets: later than what it replaces. A change that
/// is about more than one time, as a move is about the place and the version,
/// names them all.
///
/// Two versions with the same time are ones no merge can put in order, and
/// KDBX only knows whole seconds, so a second change within one second is
/// dated a second later. The version may also come from a Mac whose clock is
/// ahead. A change dated earlier than what it replaces loses to it at the next
/// sync, without a question.
///
/// A time beyond `MAX_FOLLOWED_LEAD` is a claim about the future and not taken
/// over: the merge asks about it, and an entry carrying it would win
/// everywhere until that day has come. Such a time says nothing about the
/// others, so the change still goes past the latest of those.
fn next_change_time(
    replaced: impl IntoIterator<Item = Option<chrono::NaiveDateTime>>,
) -> chrono::NaiveDateTime {
    let now = clock::now();
    let latest = replaced
        .into_iter()
        .flatten()
        .filter(|time| *time <= now + MAX_FOLLOWED_LEAD)
        .max();
    match latest {
        Some(latest) if now <= latest => latest + chrono::TimeDelta::seconds(1),
        _ => now,
    }
}

fn set_or_clear_unprotected<E>(entry: &mut E, key: &str, value: &str)
where
    E: std::ops::DerefMut<Target = keepass::db::Entry>,
{
    if value.is_empty() {
        entry.set_unprotected(key, "");
    } else {
        entry.set_unprotected(key, value.to_string());
    }
}

#[derive(Debug, Error)]
pub enum MutationError {
    #[error("group not found")]
    GroupNotFound,
    #[error("entry not found")]
    EntryNotFound,
    #[error("recycle bin is unavailable in this database")]
    RecycleBinUnavailable,
    #[error("group name must not be empty")]
    GroupNameEmpty,
    #[error("the root group cannot be deleted")]
    CannotDeleteRoot,
    #[error("the Recycle Bin cannot be deleted")]
    CannotDeleteRecycleBin,
    #[error("the root group cannot be moved")]
    CannotMoveRoot,
    #[error("the Recycle Bin cannot be moved")]
    CannotMoveRecycleBin,
    #[error("moving the group would create a cycle")]
    WouldCreateCycle,
    #[error("the entry is in the Recycle Bin")]
    EntryInRecycleBin,
    #[error("the group is in the Recycle Bin")]
    GroupInRecycleBin,
    #[error("the group is not in the Recycle Bin")]
    GroupNotInRecycleBin,
    /// It would replace that field, whatever is in it. Names a field every
    /// entry has, never one of the person's own.
    #[error("'{0}' is a built-in field, so no custom field can have this name")]
    BuiltInFieldName(&'static str),
    #[error("two custom fields have the same name")]
    FieldNameTwice,
    #[error("groups cannot be nested more than {MAX_GROUP_DEPTH} deep")]
    GroupTooDeep,
    #[error("the group has too many levels to go into the recycle bin")]
    GroupTooDeepForRecycleBin,
    #[error("the files of the entry are too large together to be copied")]
    FilesTooLarge,
    #[error("there is too much in the entry for an editor")]
    TooMuchToEdit,
}

/// A formatted, ready-to-display TOTP code with its remaining validity window.
#[derive(Clone, PartialEq, Eq)]
pub struct OtpDisplay {
    pub code: String,
    /// How long the code still holds: more than nothing, `period` at most.
    pub remaining: Duration,
    /// How long a code holds in all, usually 30 seconds.
    pub period: Duration,
}

impl fmt::Debug for OtpDisplay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OtpDisplay")
            .field("code_chars", &self.code.chars().count())
            .field("remaining", &self.remaining)
            .field("period", &self.period)
            .finish()
    }
}

/// Parse the raw OTP field of a KeePass entry into a `TOTP`.
///
/// The keepass crate's `Entry::get_otp` only accepts `otpauth://totp/...`
/// URLs, but our UI advertises "otpauth URL or secret" and the KeePassXC
/// import path also accepts bare base32 secrets that authenticator apps
/// often hand out unwrapped. When the stored value isn't a URL, we wrap
/// it in a default-parameter otpauth URL so the same downstream parser
/// handles both shapes. Whitespace inside the secret (some apps render
/// it grouped: `JBSW Y3DP …`) is stripped, and the alphabet is
/// upper-cased so lower-case input doesn't fail base32 decode.
///
/// A link has to be one for codes by time. The other kind counts how often it
/// was used, which the file has no place for. A key of nothing gives no codes
/// either, although they could be worked out.
///
/// Also force `digits=6` when the URL doesn't pin a value: keepass-rs's
/// missing-param default is 8, which contradicts RFC 6238 and every
/// mainstream authenticator (Google, Authy, Microsoft) - leaving it on
/// 8 produced codes that just don't match the server's expectation.
fn parse_otp_value(raw: &str) -> Option<keepass::db::TOTP> {
    const FROM_A_SECRET: &str = "otpauth://totp/?secret=";
    const SIX_DIGITS: &str = "&digits=6";
    let raw = raw.trim();
    // It never grows, so no copy of the secret stays behind.
    let room = FROM_A_SECRET.len() + raw.len() + SIX_DIGITS.len();
    let mut url = Zeroizing::new(String::with_capacity(room));
    if let Some((scheme, rest)) = raw.split_once("://") {
        let kind = rest.split(['/', '?']).next().unwrap_or_default();
        if !scheme.eq_ignore_ascii_case("otpauth") || !kind.eq_ignore_ascii_case("totp") {
            return None;
        }
        // Behind a # nothing would read the number of digits.
        url.push_str(raw.split('#').next().unwrap_or_default());
    } else {
        url.push_str(FROM_A_SECRET);
        for sign in raw.chars().filter(|c| !c.is_whitespace() && *c != '-') {
            if !sign.is_ascii_alphanumeric() && sign != '=' {
                return None;
            }
            url.push(sign.to_ascii_uppercase());
        }
    }
    if !query_has_param(&url, "digits") {
        url.push_str(SIX_DIGITS);
    }
    let key: keepass::db::TOTP = url.parse().ok()?;
    // The crate divides by the one and by a power of the other.
    let gives_codes = key.period > 0 && (1..=LONGEST_CODE).contains(&key.digits);
    let is_empty = Zeroizing::new(key.get_secret()).is_empty();
    (gives_codes && !is_empty).then_some(key)
}

/// The code at `now` of the key `raw`, as an entry holds it. `None` for a key
/// nobody can read.
pub fn one_time_code_at(raw: &str, now: Duration) -> Option<OtpDisplay> {
    let totp = parse_otp_value(raw)?;
    let period = Duration::from_secs(totp.period);
    let code = totp.value_at(now.as_secs());
    let into_the_second = Duration::from_nanos(now.subsec_nanos().into());
    // The spec uses 6 digits in 99% of issuers; insert a thin space mid-code
    // for readability (`123 456`) when we get an even count.
    let display_code = format_code(&code.code);
    Some(OtpDisplay {
        code: display_code,
        remaining: code.valid_for.saturating_sub(into_the_second),
        period,
    })
}

/// How long a code of the key `raw` holds.
pub fn period_of_one_time_code(raw: &str) -> Option<Duration> {
    Some(Duration::from_secs(parse_otp_value(raw)?.period))
}

/// A code is a number below 2^31, which has ten digits.
const LONGEST_CODE: u32 = 10;

/// What somebody gave as the key of their one-time codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneTimeKey {
    Usable,
    /// Six or eight digits and nothing else: one of the codes. Digits can be
    /// part of a key, so as a key they would even give codes, and wrong ones.
    IsACode,
    /// No codes can be made from it, or it is too short to be a key: any word
    /// without the letters and digits that keys leave out reads as one.
    Unusable,
}

/// The shortest key in use, 80 bits. A link says by itself what it is, so
/// there a shorter one is taken as well.
const SHORTEST_KEY: usize = 16;

/// `None` for nothing but blanks.
pub fn check_one_time_key(raw: &str) -> Option<OneTimeKey> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let is_sign = |sign: &char| !sign.is_whitespace() && *sign != '-';
    let signs = raw.chars().filter(is_sign);
    let length = signs.clone().filter(|sign| *sign != '=').count();
    if matches!(length, 6 | 8) && signs.clone().all(|sign| sign.is_ascii_digit()) {
        return Some(OneTimeKey::IsACode);
    }
    let is_long_enough = raw.contains("://") || length >= SHORTEST_KEY;
    Some(if is_long_enough && parse_otp_value(raw).is_some() {
        OneTimeKey::Usable
    } else {
        OneTimeKey::Unusable
    })
}

/// Cheap "is `key=` set in this URL's query string?" check. Avoids
/// pulling in a full URL parser just to inspect one parameter - we
/// already trust the input to be either an `otpauth://` URL or a base32
/// secret we just wrapped, so the query split is unambiguous.
fn query_has_param(url: &str, key: &str) -> bool {
    let Some((_, query)) = url.split_once('?') else {
        return false;
    };
    query
        .split('&')
        .any(|pair| pair.split_once('=').is_some_and(|(k, _)| k == key))
}

/// Inserts a thin space in the middle of even-length codes (`123456` → `123 456`).
/// Improves readability for the common 6/8-digit cases without breaking parsers
/// that strip whitespace; copy-to-clipboard should pass the raw digits.
fn format_code(raw: &str) -> String {
    let n = raw.chars().count();
    if n.is_multiple_of(2) && (4..=10).contains(&n) {
        let half = n / 2;
        let first: String = raw.chars().take(half).collect();
        let second: String = raw.chars().skip(half).collect();
        format!("{first} {second}")
    } else {
        raw.to_string()
    }
}

/// A snapshot of the document's state suitable for an off-thread save.
/// Holds enough material (cloned `Database` + key sources) to rebuild the
/// `DatabaseKey` and serialize without touching the live document.
pub struct SavePayload {
    database: Database,
    database_key: DatabaseKey,
    key_number: KeyNumber,
    /// Whether the written file is opened once before it takes its place.
    must_open: bool,
    /// See [`Self::and_make_the_file_again`].
    makes_the_file_again: bool,
    /// When the vault was as `database` has it.
    as_of: own_files::AsOf,
    own_files: OwnFiles,
    storage: Arc<Mutex<Option<StorageState>>>,
    expected_storage: Option<StorageState>,
    /// The bytes of another program that `database` was merged with. They are
    /// what this save may replace, instead of the ones the document knows.
    over: Option<DiskRevision>,
}

/// Exact encrypted bytes published by a save. Sync chains upload this receipt
/// instead of re-reading a path that another process may have replaced after
/// the revision check.
pub struct SaveReceipt {
    published: PublishedBytes,
    durability: SaveDurability,
}

enum SaveDurability {
    Durable,
    DirectorySyncFailed(String),
}

impl SaveReceipt {
    pub fn published(&self) -> PublishedBytes {
        self.published.clone()
    }

    pub fn durability_error(&self) -> Option<&str> {
        match &self.durability {
            SaveDurability::Durable => None,
            SaveDurability::DirectorySyncFailed(error) => Some(error),
        }
    }

    pub fn is_durable(&self) -> bool {
        self.durability_error().is_none()
    }
}

impl fmt::Debug for SaveReceipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SaveReceipt")
            .field("published", &self.published)
            .field("durable", &self.is_durable())
            .finish()
    }
}

impl SavePayload {
    /// If the file is gone, this save makes it again in its old place, with
    /// rights for nobody else, like that of a new vault. Its folder has to be
    /// there. Where a file is there again, this is a save like any other. One
    /// that comes while this writes is not touched. It counts as written by
    /// another program, [`SaveError::ExternalModification`].
    ///
    /// Only for somebody who has asked for it. A file that is gone may just
    /// have been moved, and then there are two.
    #[must_use]
    pub(crate) fn and_make_the_file_again(mut self) -> Self {
        self.makes_the_file_again = true;
        // Nothing but this file has the vault then.
        self.must_open = true;
        self
    }

    /// Atomically write the database to `target_path`. Writes to a uniquely
    /// named `<target>.<pid>-<seq>.tmp` sibling, fsyncs, then renames over
    /// the target so a crash mid-write can never leave a half-written
    /// `.kdbx`.
    pub fn save_to(self, target_path: &Path) -> Result<SaveReceipt, SaveError> {
        self.save_to_with_abort(target_path, &SaveAbortHandle::new())
    }

    /// Like [`Self::save_to`], but arbitrates against "Discard changes and
    /// lock" through `abort`'s atomic state machine: immediately before
    /// publication the worker claims the `Publishing` state - exactly one
    /// of {publish, abort} can ever win, so a discard that succeeded means
    /// these bytes never reach the disk, and a worker that reached
    /// `Publishing` makes the discard report failure instead of lying.
    /// (The task's own cleartext copy of the database lives until the task
    /// dies; only a killable process could reclaim that earlier.)
    pub fn save_to_with_abort(
        self,
        target_path: &Path,
        abort: &SaveAbortHandle,
    ) -> Result<SaveReceipt, SaveError> {
        // This guard serializes every payload cloned from one unlocked
        // document and remains held until the published revision is recorded.
        let mut storage = self.storage.lock().map_err(|_| SaveError::StorageState)?;
        if *storage != self.expected_storage {
            return Err(SaveError::StalePayload);
        }
        let (write_path, expected_revision) = match self.expected_storage.as_ref() {
            Some(state) => {
                let makes_it = self.makes_the_file_again && !super::create::is_taken(target_path);
                let current_target = match makes_it {
                    true => canonical_target_path(target_path)?,
                    false => fs::canonicalize(target_path).map_err(SaveError::ResolveTarget)?,
                };
                if current_target != state.path {
                    return Err(SaveError::TargetChanged {
                        expected: state.path.clone(),
                        actual: current_target,
                    });
                }
                let revision = self.over.as_ref().unwrap_or(&state.revision);
                let expected_revision = (!makes_it).then(|| revision.clone());
                (state.path.clone(), expected_revision)
            }
            None => (canonical_target_path(target_path)?, None),
        };

        // Where this save expects no file. What is there anyway belongs to
        // somebody else: for a new vault that is the end, and for one that had
        // its file there it is a file to compare with.
        let has_had_a_file = self.expected_storage.is_some();
        let there_is_one = |path: PathBuf| match has_had_a_file {
            true => SaveError::ExternalModification(path),
            false => SaveError::UnboundTargetExists(path),
        };
        // A name can also be taken with nothing there to compare with, see
        // `is_taken`. For a vault that had its file there, that is still gone.
        let is_free = |path: &Path| match (path.exists(), super::create::is_taken(path)) {
            (false, false) => Ok(()),
            (false, true) if has_had_a_file => {
                let nothing = io::Error::from(io::ErrorKind::NotFound);
                Err(SaveError::ResolveTarget(nothing))
            }
            _ => Err(there_is_one(path.to_path_buf())),
        };

        // A stable sidecar lock coordinates aliases and separate FerrisPass
        // processes. Locking the vault inode itself would stop coordinating as
        // soon as atomic rename replaces that inode.
        let _file_lock = acquire_save_lock(&write_path)?;
        let _target_lock = acquire_target_lock(&write_path)?;
        match &expected_revision {
            Some(revision) => verify_disk_revision(&write_path, revision)?,
            None => is_free(&write_path)?,
        }
        reject_hardlinked_target(&write_path)?;

        let must_open_with = self.must_open.then(|| self.database_key.clone());
        let tmp_path = temp_path_for(&write_path);
        let mut tmp = create_temp_file(&write_path, &tmp_path)?;
        let write_result = (|| {
            self.database
                .save(&mut tmp, self.database_key)
                .map_err(encode_error)?;
            tmp.flush().map_err(SaveError::WriteTemp)?;
            sync_file(&tmp).map_err(SaveError::WriteTemp)?;

            // Preserve the target's latest mode even when chmod raced the
            // expensive KDF. macOS metadata/ACL/xattrs were copied when the
            // temp inode was created.
            if let Ok(metadata) = fs::metadata(&write_path) {
                tmp.set_permissions(metadata.permissions())
                    .map_err(SaveError::WriteTemp)?;
                sync_file(&tmp).map_err(SaveError::WriteTemp)?;
            }
            Ok(())
        })();
        if let Err(error) = write_result {
            drop(tmp);
            let _ = fs::remove_file(&tmp_path);
            return Err(error);
        }
        drop(tmp);

        // Buffer and hash the finished encrypted bytes before the final target
        // check. This keeps the verify-to-publish interval independent of vault
        // size and avoids a second allocation when handing bytes to sync.
        let published_bytes = match read_back(&tmp_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(error);
            }
        };
        if let Some(key) = must_open_with
            && let Err(error) = master_key::check_it_opens(&published_bytes, key)
        {
            let _ = fs::remove_file(&tmp_path);
            return Err(error);
        }
        let new_revision = DiskRevision::from_bytes(&published_bytes);

        // Recheck after encoding, while the process-wide storage guard,
        // sidecar lock and (where supported by the other client) target inode
        // lock are still held. Nothing expensive may run between this check
        // and publication.
        let is_as_expected = match &expected_revision {
            Some(revision) => verify_disk_revision(&write_path, revision),
            None => is_free(&write_path),
        };
        if let Err(error) = is_as_expected {
            let _ = fs::remove_file(&tmp_path);
            return Err(error);
        }
        if let Err(error) = reject_hardlinked_target(&write_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(error);
        }

        // Last exit before publication: atomically claim the Publishing
        // state. Losing means a discard already won - these bytes must
        // never reach the target. Winning means a concurrent discard from
        // here on reports failure instead of pretending the (now
        // published) changes were dropped.
        if !abort.try_begin_publish() {
            let _ = fs::remove_file(&tmp_path);
            return Err(SaveError::Aborted);
        }

        let cleanup_error = if expected_revision.is_some() {
            fs::rename(&tmp_path, &write_path).map_err(|error| {
                let _ = fs::remove_file(&tmp_path);
                SaveError::Rename(error)
            })?;
            None
        } else {
            // `hard_link` is an atomic no-clobber publication because the temp
            // inode lives in the destination directory. Unlike rename, it can
            // never replace a file that appeared after the final exists check.
            match fs::hard_link(&tmp_path, &write_path) {
                Ok(()) => fs::remove_file(&tmp_path).err(),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(there_is_one(write_path));
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
                    ) =>
                {
                    // FAT32/ExFAT (USB sticks) and some SMB mounts have no
                    // hard links. Publish with an exclusive rename instead,
                    // which preserves the no-clobber guarantee.
                    match publish_new_no_clobber(&tmp_path, &write_path) {
                        Ok(()) => None,
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                            let _ = fs::remove_file(&tmp_path);
                            return Err(there_is_one(write_path));
                        }
                        Err(error) => {
                            let _ = fs::remove_file(&tmp_path);
                            return Err(SaveError::PublishNew(error));
                        }
                    }
                }
                Err(error) => {
                    let _ = fs::remove_file(&tmp_path);
                    return Err(SaveError::PublishNew(error));
                }
            }
        };

        // Everything below happens after publication and therefore cannot be
        // represented as a pre-commit error. Record the revision first, then
        // return a receipt that distinguishes full durability from a failed
        // directory fsync.
        abort.mark_published();
        self.own_files
            .add(&new_revision, self.as_of, self.over.is_some());
        *storage = Some(StorageState {
            path: write_path.clone(),
            own_revision: new_revision.clone(),
            revision: new_revision,
            key: self.key_number,
        });
        let durability = match (cleanup_error, sync_parent_directory(&write_path)) {
            (None, Ok(())) => SaveDurability::Durable,
            (Some(error), _) => SaveDurability::DirectorySyncFailed(format!(
                "vault was published but its temporary hard link could not be removed: {error}"
            )),
            (None, Err(error)) => SaveDurability::DirectorySyncFailed(error.to_string()),
        };
        Ok(SaveReceipt {
            published: PublishedBytes {
                bytes: Arc::new(published_bytes),
                key: self.key_number,
            },
            durability,
        })
    }
}

const SAVE_WRITING: u8 = 0;
const SAVE_PUBLISHING: u8 = 1;
const SAVE_PUBLISHED: u8 = 2;
const SAVE_ABORTED: u8 = 3;

/// Atomic `Writing → (Publishing → Published) | Aborted` state machine
/// shared between one save task and "Discard changes and lock". The worker
/// claims publication, the discard claims abortion - the CAS guarantees
/// exactly one side wins: a successful discard means the bytes never reach
/// the target, and a worker that reached `Publishing` makes any later
/// discard attempt report failure instead of claiming the changes were
/// dropped.
#[derive(Clone, Debug)]
pub struct SaveAbortHandle(Arc<std::sync::atomic::AtomicU8>);

impl Default for SaveAbortHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl SaveAbortHandle {
    pub fn new() -> Self {
        Self(Arc::new(std::sync::atomic::AtomicU8::new(SAVE_WRITING)))
    }

    /// Worker side: claim the exclusive right to publish. Fails iff a
    /// discard already won.
    pub(crate) fn try_begin_publish(&self) -> bool {
        self.0
            .compare_exchange(
                SAVE_WRITING,
                SAVE_PUBLISHING,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    }

    fn mark_published(&self) {
        self.0
            .store(SAVE_PUBLISHED, std::sync::atomic::Ordering::Release);
    }

    /// Discard side: ensure that publication is aborted. Idempotently returns
    /// `true` once abortion has won; returns `false` iff the worker already
    /// claimed (or finished) publication, when a "discarded" claim would be
    /// false.
    pub(crate) fn try_abort(&self) -> bool {
        match self.0.compare_exchange(
            SAVE_WRITING,
            SAVE_ABORTED,
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        ) {
            Ok(_) | Err(SAVE_ABORTED) => true,
            Err(SAVE_PUBLISHING | SAVE_PUBLISHED) => false,
            Err(state) => {
                debug_assert!(false, "unknown save abort state: {state}");
                false
            }
        }
    }

    /// Worker side: whether a discard already won, so that work ahead of the
    /// save can stop early. `false` promises nothing; the right to publish
    /// still has to be claimed.
    pub(crate) fn is_aborted(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire) == SAVE_ABORTED
    }

    pub(crate) fn publication_started(&self) -> bool {
        matches!(
            self.0.load(std::sync::atomic::Ordering::Acquire),
            SAVE_PUBLISHING | SAVE_PUBLISHED
        )
    }
}

/// How long lock acquisition waits for another holder (a second FerrisPass
/// instance, another KeePass client, a stuck network share) before giving up.
/// Quit is vetoed while a save is unfinished, so blocking indefinitely here
/// would make the app unquittable - a bounded wait surfaces a Failed status
/// the user can act on instead.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
const LOCK_POLL: std::time::Duration = std::time::Duration::from_millis(100);

fn lock_bounded(file: &fs::File) -> io::Result<()> {
    lock_bounded_with(file, LOCK_WAIT, LOCK_POLL)
}

fn lock_bounded_with(
    file: &fs::File,
    wait: std::time::Duration,
    poll: std::time::Duration,
) -> io::Result<()> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(fs::TryLockError::WouldBlock) => {
                if std::time::Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "another program is holding the vault file lock",
                    ));
                }
                std::thread::sleep(poll);
            }
            Err(fs::TryLockError::Error(source)) => return Err(source),
        }
    }
}

/// The file next to a vault that two saves of it meet at.
pub(super) fn lock_file_of(vault: &Path) -> PathBuf {
    let mut name = vault.as_os_str().to_owned();
    name.push(".ferrispass.lock");
    PathBuf::from(name)
}

fn acquire_save_lock(target: &Path) -> Result<fs::File, SaveError> {
    let lock_path = lock_file_of(target);
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options
        .open(&lock_path)
        .map_err(|source| SaveError::OpenLock {
            path: lock_path.clone(),
            source,
        })?;
    lock_bounded(&file).map_err(|source| SaveError::Lock {
        path: lock_path,
        source,
    })?;
    Ok(file)
}

fn acquire_target_lock(target: &Path) -> Result<Option<fs::File>, SaveError> {
    if !target.exists() {
        return Ok(None);
    }
    let file = fs::File::open(target).map_err(SaveError::OpenTargetLock)?;
    lock_bounded(&file).map_err(SaveError::TargetLock)?;
    Ok(Some(file))
}

fn read_bounded_file(path: &Path) -> Result<Vec<u8>, SaveError> {
    let file = fs::File::open(path).map_err(SaveError::ReadRevision)?;
    let size = file.metadata().map_err(SaveError::ReadRevision)?.len();
    crate::keepass::limits::validate_kdbx_size(size).map_err(SaveError::ReadRevision)?;
    let capacity = usize::try_from(size).map_err(|_| {
        SaveError::ReadRevision(io::Error::new(
            io::ErrorKind::InvalidData,
            "vault size does not fit this platform",
        ))
    })?;
    let mut bytes = Vec::with_capacity(capacity);
    file.take(crate::keepass::limits::MAX_KDBX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(SaveError::ReadRevision)?;
    crate::keepass::limits::validate_kdbx_size(bytes.len() as u64)
        .map_err(SaveError::ReadRevision)?;
    Ok(bytes)
}

/// What a save has written and is about to publish. If that is more than
/// FerrisPass would open again, it is this vault that has grown, and not the
/// file somebody else wrote.
fn read_back(tmp_path: &Path) -> Result<Vec<u8>, SaveError> {
    read_bounded_file(tmp_path).map_err(|error| match error.trouble() {
        SaveTrouble::FileTooLarge => SaveError::TooLarge,
        _ => error,
    })
}

/// Atomically publish `tmp` at `target` without ever replacing a file that
/// appeared after the caller's exists check. On macOS `renamex_np` with
/// `RENAME_EXCL` provides that natively even on filesystems without hard
/// links (FAT32/ExFAT). Where the syscall itself is unsupported, fall back
/// to a fresh exists check + rename - a small residual window, held under
/// the sidecar lock that already fences out other FerrisPass instances.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn publish_new_no_clobber(tmp: &Path, target: &Path) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt as _;
    let tmp_c = std::ffi::CString::new(tmp.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    let target_c = std::ffi::CString::new(target.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))?;
    // SAFETY: both pointers reference NUL-terminated buffers that stay alive
    // for the duration of the call.
    let result = unsafe { libc::renamex_np(tmp_c.as_ptr(), target_c.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(code) if code == libc::ENOTSUP || code == libc::EINVAL || code == libc::ENOSYS => {
            publish_new_checked_rename(tmp, target)
        }
        _ => Err(error),
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn publish_new_no_clobber(tmp: &Path, target: &Path) -> io::Result<()> {
    publish_new_checked_rename(tmp, target)
}

fn publish_new_checked_rename(tmp: &Path, target: &Path) -> io::Result<()> {
    // Not `exists`, which says no for a link that leads nowhere, and for what
    // it could not look at.
    match fs::symlink_metadata(target) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "target appeared before publication",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(tmp, target),
        Err(error) => Err(error),
    }
}

fn sync_file(file: &fs::File) -> Result<(), io::Error> {
    file.sync_all()?;
    #[cfg(target_os = "macos")]
    macos_full_sync::full_sync(file)?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos_full_sync {
    use std::{fs::File, io, os::fd::AsRawFd as _};

    const F_FULLFSYNC: i32 = 51;

    unsafe extern "C" {
        fn fcntl(fd: i32, command: i32, ...) -> i32;
    }

    pub(super) fn full_sync(file: &File) -> io::Result<()> {
        // SAFETY: F_FULLFSYNC takes no variadic argument; the descriptor stays
        // valid for the duration of this call and belongs to `file`.
        let result = unsafe { fcntl(file.as_raw_fd(), F_FULLFSYNC) };
        if result == -1 {
            let error = io::Error::last_os_error();
            if matches!(
                error.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) {
                // `sync_all` already completed above. Some non-APFS volumes do
                // not implement F_FULLFSYNC, so retain normal fsync durability
                // instead of making those vaults impossible to save.
                Ok(())
            } else {
                Err(error)
            }
        } else {
            Ok(())
        }
    }
}

fn create_temp_file(target: &Path, temp: &Path) -> Result<fs::File, SaveError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(temp).map_err(SaveError::CreateTemp)?;

    // `std::fs::copy` uses COPYFILE_ALL on macOS, retaining ACLs, xattrs,
    // flags, ownership metadata and mode. Keep our already-open descriptor so
    // a read-only source mode cannot stop the app from truncating the temp.
    #[cfg(target_os = "macos")]
    if target.exists() {
        if let Err(error) = fs::copy(target, temp) {
            drop(file);
            let _ = fs::remove_file(temp);
            return Err(SaveError::CopyMetadata(error));
        }
        if let Err(error) = file.set_len(0) {
            drop(file);
            let _ = fs::remove_file(temp);
            return Err(SaveError::WriteTemp(error));
        }
    }

    #[cfg(not(target_os = "macos"))]
    let _ = target;

    Ok(file)
}

fn reject_hardlinked_target(path: &Path) -> Result<(), SaveError> {
    #[cfg(unix)]
    if path.exists() {
        use std::os::unix::fs::MetadataExt as _;
        if fs::metadata(path).map_err(SaveError::ReadRevision)?.nlink() > 1 {
            return Err(SaveError::HardlinkedTarget(path.to_path_buf()));
        }
    }
    Ok(())
}

fn verify_disk_revision(path: &Path, expected: &DiskRevision) -> Result<(), SaveError> {
    let actual = DiskRevision::from_path(path).map_err(SaveError::ReadRevision)?;
    if &actual == expected {
        Ok(())
    } else {
        Err(SaveError::ExternalModification(path.to_path_buf()))
    }
}

fn canonical_target_path(target: &Path) -> Result<PathBuf, SaveError> {
    match fs::symlink_metadata(target) {
        Ok(_) => return fs::canonicalize(target).map_err(SaveError::ResolveTarget),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(SaveError::ResolveTarget(error)),
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let canonical_parent = fs::canonicalize(parent).map_err(SaveError::ResolveTarget)?;
    let file_name = target
        .file_name()
        .ok_or_else(|| SaveError::InvalidTarget(target.to_path_buf()))?;
    Ok(canonical_parent.join(file_name))
}

fn sync_parent_directory(target: &Path) -> Result<(), io::Error> {
    #[cfg(unix)]
    {
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        fs::File::open(parent).and_then(|dir| dir.sync_all())?;
    }
    Ok(())
}

fn temp_path_for(target: &Path) -> PathBuf {
    // Keep the temp file next to the destination so the rename is on the
    // same filesystem (atomic on POSIX/macOS). The name embeds the pid plus
    // a process-wide counter so two concurrent saves - a second one of ours
    // that slipped past serialization, or another app instance's - can never
    // truncate each other's temp file and publish interleaved bytes via the
    // final rename.
    static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut buf = target.as_os_str().to_owned();
    buf.push(format!(".{}-{}.tmp", std::process::id(), seq));
    PathBuf::from(buf)
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("save was abandoned because its changes were discarded")]
    Aborted,

    #[error("could not create temp file for save: {0}")]
    CreateTemp(#[source] io::Error),

    #[error("could not write temp file: {0}")]
    WriteTemp(#[source] io::Error),

    #[error("could not copy vault metadata to temp file: {0}")]
    CopyMetadata(#[source] io::Error),

    #[error("could not rename temp file over target: {0}")]
    Rename(#[source] io::Error),

    #[error("could not publish new vault without replacing an existing file: {0}")]
    PublishNew(#[source] io::Error),

    #[error("could not resolve vault save target: {0}")]
    ResolveTarget(#[source] io::Error),

    #[error("vault save target is invalid: {0}")]
    InvalidTarget(PathBuf),

    #[error("vault save target changed from {expected} to {actual}")]
    TargetChanged { expected: PathBuf, actual: PathBuf },

    #[error("vault file changed outside FerrisPass: {0}")]
    ExternalModification(PathBuf),

    #[error("refusing to overwrite an existing file from an unbound document: {0}")]
    UnboundTargetExists(PathBuf),

    #[error("refusing atomic save because the vault has multiple hard links: {0}")]
    HardlinkedTarget(PathBuf),

    #[error("could not open save lock {path}: {source}")]
    OpenLock {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not lock save target via {path}: {source}")]
    Lock {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not open vault for cooperative locking: {0}")]
    OpenTargetLock(#[source] io::Error),

    #[error("could not acquire cooperative vault lock: {0}")]
    TargetLock(#[source] io::Error),

    #[error("could not read vault revision: {0}")]
    ReadRevision(#[source] io::Error),

    #[error("the vault has grown larger than FerrisPass opens")]
    TooLarge,

    #[error("there is more in the vault than FerrisPass opens")]
    TooMuch,

    #[error("vault storage state is unavailable")]
    StorageState,

    #[error("vault document is not bound to a local file")]
    StorageUnbound,

    #[error("save payload is stale because a newer payload already committed")]
    StalePayload,

    #[error("could not encode database: {0}")]
    Encode(String),

    #[error("the written vault does not open with its new key")]
    DoesNotOpen,

    /// The vault opened, and it cannot be written back.
    ///
    /// The library reads KDB 1.x and KDBX 3; this application writes KDBX 4
    /// and nothing else. Reading an old vault is useful, so it is allowed,
    /// but the first save has to explain itself rather than report an
    /// encoding fault the user can do nothing about.
    #[error(
        "this vault is in an older KeePass format. FerrisPass can read it but writes KDBX 4 \
         only. Convert the database in KeePassXC to save changes here."
    )]
    UnwritableFormat,
}

/// Translate the library's save failure, keeping the one case that is not a
/// fault of the write apart from the rest.
fn encode_error(error: keepass::error::DatabaseSaveError) -> SaveError {
    match error {
        keepass::error::DatabaseSaveError::UnsupportedVersion => SaveError::UnwritableFormat,
        // The library writes straight into the temp file, so a full disk
        // comes back through it.
        keepass::error::DatabaseSaveError::Io(source) => SaveError::WriteTemp(source),
        // Measured before anything is written, by the limits for opening.
        keepass::error::DatabaseSaveError::Limit(keepass::error::LimitError::TooLarge) => {
            SaveError::TooMuch
        }
        other => SaveError::Encode(other.to_string()),
    }
}

impl fmt::Debug for VaultDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VaultDocument")
            .field("entry_count", &self.snapshot.entry_count)
            .field("group_count", &self.snapshot.group_count)
            .field("generation", &self.generation)
            .field("has_keyfile", &self.keyfile_path.is_some())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::VaultGroup;
    use crate::keepass::history::put_in_order;
    use crate::keepass::merge;
    use crate::keepass::repository::snapshot_from_database;
    use keepass::db::{Entry, EntryId, History};
    use keepass::{Database, db::fields};
    use tempfile::TempDir;

    /// Too large is too large, but what helps depends on whose bytes they are:
    /// the file as another program left it, or this vault on its way there.
    #[test]
    fn a_vault_that_grew_is_told_apart_from_a_file_that_did() {
        let folder = TempDir::new().expect("a folder");
        let path = folder.path().join("large.kdbx");
        let file = fs::File::create(&path).expect("the file");
        // Nothing of it is on the disk.
        file.set_len(crate::keepass::limits::MAX_KDBX_BYTES + 1)
            .expect("its size");
        let trouble = |read: Result<Vec<u8>, SaveError>| read.err().map(|error| error.trouble());
        assert_eq!(
            trouble(read_bounded_file(&path)),
            Some(SaveTrouble::FileTooLarge)
        );
        assert_eq!(trouble(read_back(&path)), Some(SaveTrouble::TooLarge));
        let gone = folder.path().join("gone.kdbx");
        assert_eq!(trouble(read_back(&gone)), Some(SaveTrouble::Missing));
    }

    /// Some disks can't refuse a name that is taken, so somebody looks first.
    /// A link that leads nowhere is there too.
    #[test]
    fn a_new_file_takes_no_name_that_is_there() {
        let folder = TempDir::new().expect("a folder");
        let [new, file, link] = ["new", "file", "link"].map(|name| folder.path().join(name));
        fs::write(&new, "new").expect("written");
        fs::write(&file, "old").expect("written");
        std::os::unix::fs::symlink(folder.path().join("nowhere"), &link).expect("a link");
        for taken in [&file, &link] {
            let error = publish_new_checked_rename(&new, taken).expect_err("it is taken");
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read(&file).expect("it is there"), b"old");
        assert!(fs::read_link(&link).is_ok());
        publish_new_checked_rename(&new, &folder.path().join("free")).expect("a free name");
        assert!(!new.exists());
    }

    /// A vault the library reads and cannot write back is not a broken
    /// write. Reporting it as one gave the user "could not encode database"
    /// over and over, with nothing in it about the format or the way out.
    #[test]
    fn an_older_format_is_told_apart_from_a_failed_write() {
        let mut database = Database::new();
        for (version, written) in [
            (keepass::config::DatabaseVersion::KDB3(1), false),
            (keepass::config::DatabaseVersion::KDB4(0), true),
        ] {
            database.config.version = version;
            let snapshot = VaultSnapshot::new(VaultGroup::default());
            let document = VaultDocument::new(database.clone(), snapshot, "pw".into(), None);
            assert_eq!(document.can_be_written(), written);
        }

        let old = encode_error(keepass::error::DatabaseSaveError::UnsupportedVersion);
        assert!(matches!(old, SaveError::UnwritableFormat));
        let told = old.to_string();
        assert!(told.contains("KDBX 4"), "it names what it writes: {told}");
        assert!(told.contains("KeePassXC"), "and the way out: {told}");

        let broken = encode_error(keepass::error::DatabaseSaveError::Io(
            std::io::Error::from_raw_os_error(libc::ENOSPC),
        ));
        assert_eq!(broken.trouble(), crate::keepass::SaveTrouble::NoRoom);
    }

    /// The library measures what it saves by the limits for opening. Another
    /// try would find the same vault.
    #[test]
    fn a_vault_with_too_much_in_it_is_not_tried_again() {
        let error = encode_error(keepass::error::DatabaseSaveError::Limit(
            keepass::error::LimitError::TooLarge,
        ));
        assert!(!error.trouble().remedy().saving_again_helps());
    }

    /// The library does not save what KeePass would not open, so nothing in
    /// the app may make groups deeper than that.
    #[test]
    fn groups_go_no_deeper_than_can_be_saved() {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(Database::new(), snapshot, "vault-pw".to_string(), None);
        let save = |doc: &VaultDocument| {
            let key = DatabaseKey::new().with_password("vault-pw");
            doc.database.save(&mut Vec::new(), key)
        };

        let root = doc.database.root().id().to_string();
        let mut groups = vec![root.clone()];
        let too_deep = loop {
            match doc.create_group(groups.last().expect("the root"), "Group") {
                Ok(group) => groups.push(group),
                Err(error) => break error,
            }
        };
        assert!(matches!(too_deep, MutationError::GroupTooDeep));
        assert_eq!(groups.len() - 1, MAX_GROUP_DEPTH);
        save(&doc).expect("the deepest that is allowed");

        let outer = doc.create_group(&root, "Outer").expect("a group");
        doc.create_group(&outer, "Inner").expect("a group");
        let deepest = groups.len() - 1;
        let moved = doc.move_group(&outer, &groups[deepest - 1]);
        assert!(matches!(moved, Err(MutationError::GroupTooDeep)));
        doc.move_group(&outer, &groups[deepest - 2]).expect("fits");
        // The Recycle Bin would be one more above all of them. It is not even
        // made for that.
        let deleted = doc.delete_group(&groups[1]);
        assert!(matches!(
            deleted,
            Err(MutationError::GroupTooDeepForRecycleBin)
        ));
        assert!(doc.database.recycle_bin().is_none());
        save(&doc).expect("nothing went too deep");
    }

    /// While a group is in the Trash, the one it came from can be moved
    /// further down. Then there is no way back to there, but out of the Trash.
    #[test]
    fn a_group_that_no_longer_fits_comes_back_at_the_top() {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(Database::new(), snapshot, "vault-pw".to_string(), None);
        let root = doc.database.root().id().to_string();
        let mut deepest = root.clone();
        for _ in 0..MAX_GROUP_DEPTH - 1 {
            deepest = doc.create_group(&deepest, "Group").expect("a group");
        }
        let home = doc.create_group(&root, "Home").expect("a group");
        let deleted = doc.create_group(&home, "Deleted").expect("a group");
        doc.delete_group(&deleted).expect("goes to the Trash");
        doc.move_group(&home, &deepest).expect("the last that fits");

        doc.restore_group(&deleted).expect("comes back");
        let id = find_group_id(&doc.database, &deleted).expect("the group");
        let restored = doc.database.group(id).expect("the group");
        let parent = restored.parent().expect("a group above");
        assert_eq!(parent.id().to_string(), root);
    }

    #[test]
    fn history_is_trimmed_to_keepass_default_on_repeated_edits() {
        let mut db = Database::new();
        let entry_id = {
            let mut root = db.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, "Hot entry");
            entry.set_protected(fields::PASSWORD, "pw-0");
            entry.id().to_string()
        };

        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "vault-pw".to_string(), None);

        // Every toggle appends one full pre-mutation snapshot via EntryTrack.
        for _ in 0..30 {
            doc.toggle_starred(&entry_id).expect("toggle");
        }

        let id = find_entry_id(&doc.database, &entry_id).expect("entry id");
        let history_len = doc
            .database
            .entry(id)
            .unwrap()
            .history
            .as_ref()
            .map_or(0, |history| history.get_entries().len());
        assert_eq!(history_len, HISTORY_MAX_ITEMS_DEFAULT);

        // A vault-configured cap wins over the default…
        doc.database.meta.history_max_items = Some(3);
        doc.toggle_starred(&entry_id).expect("toggle");
        let history_len = doc
            .database
            .entry(id)
            .unwrap()
            .history
            .as_ref()
            .map_or(0, |history| history.get_entries().len());
        assert_eq!(history_len, 3);

        // …and KeePass's -1 convention disables trimming.
        doc.database.meta.history_max_items = Some(-1);
        doc.toggle_starred(&entry_id).expect("toggle");
        let history_len = doc
            .database
            .entry(id)
            .unwrap()
            .history
            .as_ref()
            .map_or(0, |history| history.get_entries().len());
        assert_eq!(history_len, 4);
    }

    #[test]
    fn save_abort_state_machine_lets_exactly_one_side_win() {
        // Discard wins while the worker is still writing…
        let handle = SaveAbortHandle::new();
        assert!(handle.try_abort());
        assert!(!handle.try_begin_publish(), "aborted save must not publish");
        assert!(handle.try_abort(), "an established abort is idempotent");
        assert!(!handle.publication_started());

        // …and once the worker claimed publication, discard must fail.
        let handle = SaveAbortHandle::new();
        assert!(handle.try_begin_publish());
        assert!(handle.publication_started());
        assert!(
            !handle.try_abort(),
            "publishing save must not be discardable"
        );
        handle.mark_published();
        assert!(
            !handle.try_abort(),
            "published save must not be discardable"
        );
    }

    #[test]
    fn lock_bounded_times_out_instead_of_blocking() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("held.lock");
        let holder = fs::File::create(&path).expect("create lock file");
        holder.lock().expect("hold the lock");

        let contender = fs::File::open(&path).expect("open second handle");
        let error = lock_bounded_with(
            &contender,
            std::time::Duration::from_millis(200),
            std::time::Duration::from_millis(20),
        )
        .expect_err("bounded lock must give up while the lock is held");
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);

        holder.unlock().expect("release");
        lock_bounded_with(
            &contender,
            std::time::Duration::from_millis(200),
            std::time::Duration::from_millis(20),
        )
        .expect("lock acquires once released");
    }

    fn merge_clean(mut destination: Database, source: &Database) -> Database {
        let log = destination.merge(source).expect("native merge succeeds");
        assert!(
            log.warnings.is_empty(),
            "native merge produced warnings: {:?}",
            log.warnings,
        );
        destination
    }

    #[test]
    fn debug_output_omits_draft_otp_and_document_secrets() {
        let sentinels = [
            "draft-title-secret",
            "draft-username-secret",
            "draft-password-secret",
            "draft-url-secret",
            "draft-notes-secret",
            "draft-tag-secret",
            "draft-otp-secret",
            "custom-key-secret",
            "custom-value-secret",
            "otp-code-secret",
            "snapshot-group-secret",
            "master-password-secret",
        ];
        let draft = EntryDraft {
            title: sentinels[0].into(),
            username: sentinels[1].into(),
            password: Zeroizing::new(sentinels[2].to_string()),
            url: sentinels[3].into(),
            notes: sentinels[4].into(),
            tags: vec![sentinels[5].into()],
            otp: Zeroizing::new(sentinels[6].to_string()),
            expires: None,
            custom_fields: vec![CustomField {
                key: sentinels[7].into(),
                value: sentinels[8].into(),
                protected: true,
            }],
            files: Vec::new(),
            standard_icon: None,
        };
        let otp = OtpDisplay {
            code: sentinels[9].into(),
            remaining: Duration::from_secs(17),
            period: Duration::from_secs(30),
        };
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::new(
                "root-id",
                sentinels[10],
                Vec::new(),
                Vec::new(),
            )),
            sentinels[11].into(),
            None,
        );

        let rendered = format!("{draft:?} {otp:?} {document:?}");

        for sentinel in sentinels {
            assert!(!rendered.contains(sentinel), "debug leaked {sentinel}");
        }
    }

    /// Open → save → re-open round-trip on a freshly-built in-memory database.
    /// Verifies that:
    /// 1. `Database::save` actually writes a valid kdbx (i.e. the
    ///    `save_kdbx4` feature is enabled in keepass-rs).
    /// 2. The atomic temp+rename leaves the target intact and parseable.
    /// 3. The password we cache reconstructs into a working `DatabaseKey`.
    #[test]
    fn save_payload_round_trip() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("roundtrip.kdbx");

        // Build a tiny database in memory with one entry so we have something
        // recognisable on the other side of the round-trip.
        let mut db = Database::new();
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Roundtrip");
        entry.set_unprotected(fields::USERNAME, "alice");
        entry.set_protected(fields::PASSWORD, "hunter2");
        let entry_id = entry.id().to_string();

        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let doc = VaultDocument::new(db, snapshot, "vault-pw".to_string(), None);

        // Use the public payload API exactly the way `save_async` does on the
        // real path - so this test catches regressions in the same code path.
        let receipt = doc
            .save_payload()
            .save_to(&path)
            .expect("first save succeeds");
        assert!(receipt.is_durable());
        assert_eq!(
            receipt.published().bytes.as_slice(),
            fs::read(&path).unwrap()
        );

        // No leftover temp file from a successful save. The stable sidecar
        // lock is intentionally retained for cross-process coordination.
        let leftovers: Vec<_> = fs::read_dir(tmp.path())
            .expect("read tempdir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name())
            .filter(|n| n != "roundtrip.kdbx" && n != "roundtrip.kdbx.ferrispass.lock")
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );

        // Reopen and verify the entry survived.
        let reopened = crate::keepass::KeePassRepository::open(&path, "vault-pw", None)
            .expect("reopen succeeds");
        let restored = reopened
            .password_for_entry(&entry_id)
            .expect("entry survives roundtrip");
        assert_eq!(restored.as_str(), "hunter2");

        // Idempotent save: writing twice in a row should still produce a
        // readable file (this is what auto-save does on every mutation).
        reopened
            .save_payload()
            .save_to(&path)
            .expect("second save succeeds");
        let _ = crate::keepass::KeePassRepository::open(&path, "vault-pw", None)
            .expect("reopen after second save");
    }

    #[test]
    fn save_rejects_external_file_changes() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("external-change.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document
            .save_payload()
            .save_to(&path)
            .expect("initial save");

        let reopened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("reopen");
        let pending_save = reopened.save_payload();
        fs::write(&path, b"changed by another process").expect("external write");

        let error = pending_save
            .save_to(&path)
            .expect_err("must reject stale save");
        assert!(matches!(error, SaveError::ExternalModification(_)));
        assert_eq!(
            fs::read(&path).expect("read external bytes"),
            b"changed by another process"
        );
    }

    #[test]
    fn sync_read_rejects_external_file_changes() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("external-sync-change.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document
            .save_payload()
            .save_to(&path)
            .expect("initial save");

        let reopened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("reopen");
        let expected = reopened.read_current_bytes().expect("bound bytes");
        assert_eq!(expected.bytes.as_slice(), fs::read(&path).unwrap());

        fs::write(&path, b"different vault bytes").expect("external replace");
        let error = reopened
            .read_current_bytes()
            .expect_err("stale local bytes must not be returned for sync");
        assert!(matches!(error, SaveError::ExternalModification(_)));
    }

    #[test]
    fn unbound_save_refuses_an_existing_target() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("already-there.kdbx");
        fs::write(&path, b"existing bytes").expect("seed target");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );

        let error = document
            .save_payload()
            .save_to(&path)
            .expect_err("unbound save must not replace an existing file");
        assert!(matches!(error, SaveError::UnboundTargetExists(_)));
        assert_eq!(fs::read(path).expect("read target"), b"existing bytes");
    }

    /// A vault that was saved once and changed since, and its file is gone.
    #[cfg(unix)]
    fn vault_without_its_file(path: &Path) -> VaultDocument {
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document.save_payload().save_to(path).expect("the file");
        let mut document =
            crate::keepass::KeePassRepository::open(path, "vault-pw", None).expect("it opens");
        let top = document.database().root().id().to_string();
        let draft = EntryDraft {
            title: "Boat".into(),
            ..EntryDraft::default()
        };
        document.create_entry(&top, &draft).expect("an entry");
        fs::remove_file(path).expect("the file goes");
        document
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_gone_is_made_again_only_on_request() {
        use std::os::unix::fs::PermissionsExt as _;

        let tmp = TempDir::new().expect("tempdir");
        let folder = tmp.path().join("vaults");
        fs::create_dir(&folder).expect("the folder");
        let path = folder.join("gone.kdbx");
        let document = vault_without_its_file(&path);
        let asked = || document.save_payload().and_make_the_file_again();

        let error = document.save_payload().save_to(&path).expect_err("gone");
        assert!(matches!(error, SaveError::ResolveTarget(_)), "{error}");
        assert!(!path.exists());

        // Without its folder there is nothing to put it into, and none is made.
        let away = tmp.path().join("away");
        fs::rename(&folder, &away).expect("the folder goes");
        let error = asked().save_to(&path).expect_err("no folder");
        assert_eq!(error.trouble(), SaveTrouble::Missing);
        assert!(!folder.exists());
        fs::rename(&away, &folder).expect("the folder comes back");

        let receipt = asked().save_to(&path).expect("the file is made");
        assert!(receipt.is_durable());
        assert_eq!(*receipt.published().bytes, fs::read(&path).unwrap());
        let rights = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(rights & 0o777, 0o600);
        let opened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("it opens");
        assert_eq!(opened.database().num_entries(), 1);
        // It is the file of this vault from now on.
        document.save_payload().save_to(&path).expect("a save");
        let left: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().file_name())
            .filter(|name| name.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// Whatever has the name by now stays: a file that came while this one
    /// was on its way, one that was there before, a link that leads nowhere,
    /// and a file of iCloud Drive that is not on this Mac at the moment.
    #[cfg(unix)]
    #[test]
    fn a_file_that_is_made_again_replaces_nothing() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("gone.kdbx");
        let document = vault_without_its_file(&path);
        let asked = || document.save_payload().and_make_the_file_again();

        // The save looks for a file, finds none and waits for its turn.
        let lock = fs::File::create(lock_file_of(&path)).expect("the lock file");
        lock.lock().expect("another save");
        let (payload, target) = (asked(), path.clone());
        let save = std::thread::spawn(move || payload.save_to(&target).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(100));
        fs::write(&path, "somebody else's").expect("a file appears");
        lock.unlock().expect("its turn");
        let error = save.join().expect("the save").expect_err("a file is there");
        assert!(
            matches!(error, SaveError::ExternalModification(_)),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"somebody else's");

        let error = asked().save_to(&path).expect_err("a file is there");
        assert!(
            matches!(error, SaveError::ExternalModification(_)),
            "{error}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"somebody else's");

        fs::remove_file(&path).expect("it goes");
        std::os::unix::fs::symlink(tmp.path().join("nowhere.kdbx"), &path).expect("a link");
        let error = asked().save_to(&path).expect_err("a link is there");
        assert_eq!(error.trouble(), SaveTrouble::Missing);
        assert!(!path.exists() && !tmp.path().join("nowhere.kdbx").exists());

        fs::remove_file(&path).expect("the link goes");
        fs::write(tmp.path().join(".gone.kdbx.icloud"), "").expect("its stand-in");
        let error = asked().save_to(&path).expect_err("it is in iCloud");
        assert_eq!(error.trouble(), SaveTrouble::Missing);
        assert!(!path.exists());
    }

    /// The name can be taken at any moment of the save. A link that leads
    /// nowhere and a file that waits in iCloud Drive take it as well, although
    /// nothing is there to open. Nothing is made next to them.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_taken_meanwhile_is_not_used() {
        use keepass::config::KdfConfig;
        use std::time::Duration;

        for (what, is_new) in [("link", false), ("icloud", false), ("icloud", true)] {
            for is_written in [false, true] {
                let case = format!("{what}, new vault {is_new}, while it is written {is_written}");
                let tmp = TempDir::new().expect("tempdir");
                let path = tmp.path().join("gone.kdbx");
                let mut payload = if is_new {
                    let snapshot = VaultSnapshot::new(VaultGroup::default());
                    VaultDocument::new(Database::new(), snapshot, "vault-pw".into(), None)
                        .save_payload()
                } else {
                    vault_without_its_file(&path)
                        .save_payload()
                        .and_make_the_file_again()
                };
                // Long enough for the other one to come in between.
                if let KdfConfig::Argon2 { iterations, .. } =
                    &mut payload.database.config.kdf_config
                {
                    *iterations = 100;
                }
                let lock = fs::File::create(lock_file_of(&path)).expect("the lock file");
                lock.lock().expect("another save");
                let target = path.clone();
                let save = std::thread::spawn(move || payload.save_to(&target).map(|_| ()));
                if is_written {
                    lock.unlock().expect("its turn");
                    let is_there =
                        |file: &fs::DirEntry| file.file_name().to_string_lossy().ends_with(".tmp");
                    while !fs::read_dir(tmp.path())
                        .unwrap()
                        .any(|it| is_there(&it.unwrap()))
                    {
                        assert!(!save.is_finished(), "{case}: it was too fast");
                        std::thread::sleep(Duration::from_millis(1));
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(100));
                }
                match what {
                    "link" => {
                        std::os::unix::fs::symlink(tmp.path().join("nowhere.kdbx"), &path)
                            .expect("a link");
                    }
                    _ => fs::write(tmp.path().join(".gone.kdbx.icloud"), "").expect("a stand-in"),
                }
                if !is_written {
                    lock.unlock().expect("its turn");
                }

                let error = save.join().expect("the save").expect_err(&case);
                let is_right = match is_new {
                    true => matches!(error, SaveError::UnboundTargetExists(_)),
                    false => error.trouble() == SaveTrouble::Missing,
                };
                assert!(is_right, "{case}: {error}");
                assert!(!path.exists(), "{case}");
                let mut left = fs::read_dir(tmp.path()).unwrap().map(|it| it.unwrap());
                let is_ours = |name: &str| name.ends_with(".tmp") || name == "nowhere.kdbx";
                assert!(
                    !left.any(|it| is_ours(&it.file_name().to_string_lossy())),
                    "{case}"
                );
            }
        }
    }

    #[test]
    fn stale_payload_cannot_overwrite_a_newer_payload() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("stale-payload.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        let stale = document.save_payload();
        let newest = document.save_payload();

        newest.save_to(&path).expect("newest save");
        let expected = fs::read(&path).expect("newest bytes");
        let error = stale
            .save_to(&path)
            .expect_err("stale payload must be rejected");

        assert!(matches!(error, SaveError::StalePayload));
        assert_eq!(fs::read(path).expect("bytes after rejection"), expected);
    }

    #[test]
    fn save_keeps_the_keyfile_material_used_at_unlock() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("keyfile-vault.kdbx");
        let selected_keyfile = tmp.path().join("selected.key");
        let original_keyfile = tmp.path().join("original.key");
        let original = b"original key file material";
        let replacement = b"replacement key file material";
        fs::write(&selected_keyfile, original).expect("write selected keyfile");

        let mut key = DatabaseKey::new().with_password("vault-pw");
        let mut key_bytes = original.as_slice();
        key = key.with_keyfile(&mut key_bytes).expect("build key");
        let mut file = fs::File::create(&path).expect("create database");
        Database::new().save(&mut file, key).expect("seed database");
        file.sync_all().expect("sync seed");

        let opened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", Some(&selected_keyfile))
                .expect("open with original keyfile");
        fs::write(&selected_keyfile, replacement).expect("replace selected keyfile");
        opened
            .save_payload()
            .save_to(&path)
            .expect("save with cached unlock key");

        fs::write(&original_keyfile, original).expect("restore original keyfile copy");
        crate::keepass::KeePassRepository::open(&path, "vault-pw", Some(&original_keyfile))
            .expect("saved database still opens with original keyfile");
        assert!(
            crate::keepass::KeePassRepository::open(&path, "vault-pw", Some(&selected_keyfile),)
                .is_err(),
            "replacement keyfile must not become the save key"
        );
    }

    #[cfg(unix)]
    #[test]
    fn atomic_save_refuses_hardlinked_vaults() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("hardlinked.kdbx");
        let alias = tmp.path().join("hardlinked-alias.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document
            .save_payload()
            .save_to(&path)
            .expect("initial save");
        fs::hard_link(&path, &alias).expect("hard link");
        let opened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("open");

        let error = opened
            .save_payload()
            .save_to(&path)
            .expect_err("hardlinked target must be rejected");
        assert!(matches!(error, SaveError::HardlinkedTarget(_)));
        assert_eq!(
            fs::read(&path).expect("target bytes"),
            fs::read(&alias).expect("alias bytes")
        );
    }

    #[cfg(unix)]
    #[test]
    fn aliases_share_the_cross_process_save_lock() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().expect("tempdir");
        let target = tmp.path().join("alias-target.kdbx");
        let link = tmp.path().join("alias-link.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document
            .save_payload()
            .save_to(&target)
            .expect("initial save");
        symlink(&target, &link).expect("symlink");

        let via_target = crate::keepass::KeePassRepository::open(&target, "vault-pw", None)
            .expect("open target")
            .save_payload();
        let via_link = crate::keepass::KeePassRepository::open(&link, "vault-pw", None)
            .expect("open link")
            .save_payload();
        let target_for_thread = target.clone();
        let link_for_thread = link.clone();
        let first = std::thread::spawn(move || via_target.save_to(&target_for_thread));
        let second = std::thread::spawn(move || via_link.save_to(&link_for_thread));
        let results = [
            first.join().expect("first thread"),
            second.join().expect("second thread"),
        ];

        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|result| matches!(result, Err(SaveError::ExternalModification(_))))
                .count(),
            1
        );
        crate::keepass::KeePassRepository::open(&target, "vault-pw", None)
            .expect("winner remains readable");
    }

    #[cfg(unix)]
    #[test]
    fn save_follows_original_symlink_target_and_preserves_mode() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

        let tmp = TempDir::new().expect("tempdir");
        let target = tmp.path().join("vault.kdbx");
        let link = tmp.path().join("linked-vault.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document
            .save_payload()
            .save_to(&target)
            .expect("initial save");
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).expect("chmod");
        symlink(&target, &link).expect("symlink");

        let reopened = crate::keepass::KeePassRepository::open(&link, "vault-pw", None)
            .expect("open through symlink");
        reopened
            .save_payload()
            .save_to(&link)
            .expect("save through symlink");

        assert!(
            fs::symlink_metadata(&link)
                .expect("link metadata")
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::metadata(&target).expect("target metadata").mode() & 0o777,
            0o600
        );
        crate::keepass::KeePassRepository::open(&target, "vault-pw", None)
            .expect("target remains readable");
    }

    #[cfg(unix)]
    #[test]
    fn save_rejects_a_symlink_retargeted_after_open() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new().expect("tempdir");
        let first = tmp.path().join("first.kdbx");
        let second = tmp.path().join("second.kdbx");
        let link = tmp.path().join("current.kdbx");
        for path in [&first, &second] {
            let document = VaultDocument::new(
                Database::new(),
                VaultSnapshot::new(VaultGroup::default()),
                "vault-pw".into(),
                None,
            );
            document.save_payload().save_to(path).expect("seed vault");
        }
        symlink(&first, &link).expect("initial symlink");
        let opened = crate::keepass::KeePassRepository::open(&link, "vault-pw", None)
            .expect("open through symlink");
        fs::remove_file(&link).expect("remove symlink");
        symlink(&second, &link).expect("retarget symlink");

        let error = opened
            .save_payload()
            .save_to(&link)
            .expect_err("retargeted symlink must be rejected");
        assert!(matches!(error, SaveError::TargetChanged { .. }));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn save_preserves_macos_extended_attributes() {
        use std::process::Command;

        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("xattr.kdbx");
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "vault-pw".into(),
            None,
        );
        document
            .save_payload()
            .save_to(&path)
            .expect("initial save");
        assert!(
            Command::new("xattr")
                .args(["-w", "com.ferrispass.test", "preserve"])
                .arg(&path)
                .status()
                .expect("run xattr")
                .success()
        );

        let opened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("open");
        opened
            .save_payload()
            .save_to(&path)
            .expect("save with xattr");
        let output = Command::new("xattr")
            .args(["-p", "com.ferrispass.test"])
            .arg(&path)
            .output()
            .expect("read xattr");
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "preserve");
    }

    #[test]
    fn create_entry_mutation_round_trip() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("crud.kdbx");

        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "vault-pw".to_string(), None);

        // Find the root group's id from the live database (root_mut creates one
        // on demand if missing) and use it as the destination for the new entry.
        let root_id = doc.database.root().id().to_string();

        let draft = EntryDraft {
            title: "GitHub".to_string(),
            username: "alice".to_string(),
            password: Zeroizing::new("S3cret!".to_string()),
            url: "github.com".to_string(),
            notes: "Personal account".to_string(),
            tags: vec!["Work".to_string(), "2FA".to_string()],
            otp: Zeroizing::new(String::new()),
            expires: None,
            ..EntryDraft::default()
        };
        let new_id = doc
            .create_entry(&root_id, &draft)
            .expect("create_entry succeeds");

        // Snapshot must reflect the new entry immediately (renderers need it).
        assert!(
            doc.snapshot()
                .root
                .entries
                .iter()
                .any(|e| e.id == new_id && e.title == "GitHub"),
            "new entry visible in snapshot",
        );

        // Round-trip: save, reopen, verify the password came back.
        doc.save_payload().save_to(&path).expect("save");
        let reopened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("reopen");
        let pw = reopened.password_for_entry(&new_id).expect("password back");
        assert_eq!(pw.as_str(), "S3cret!");
    }

    #[test]
    fn entry_updates_keep_history_and_merge_without_timestamp_sleep() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Before".into(),
                    password: Zeroizing::new("old-secret".to_string()),
                    ..Default::default()
                },
            )
            .expect("create");
        let entry_id = find_entry_id(&doc.database, &id).expect("entry id");
        let original_time = doc
            .database
            .entry(entry_id)
            .and_then(|entry| entry.times.last_modification)
            .expect("original timestamp");
        let base = doc.database.clone();

        doc.change_entry(&id, |draft| {
            draft.title = "After".into();
            draft.password = Zeroizing::new("new-secret".to_string());
        })
        .expect("update");
        doc.toggle_starred(&id).expect("favorite");

        let changed = doc.database.entry(entry_id).expect("changed entry");
        assert!(
            changed.times.last_modification.expect("changed timestamp") > original_time,
            "rapid edits must advance beyond KDBX's one-second timestamp precision",
        );
        let history = changed.history.as_ref().expect("history");
        assert_eq!(history.get_entries().len(), 2);
        assert_eq!(history.get_entries()[0].get_title(), Some("Before"));
        assert_eq!(history.get_entries()[1].get_title(), Some("After"));

        let merged = merge_clean(base, doc.database());
        let merged_entry = merged.entry(entry_id).expect("merged entry");
        assert_eq!(merged_entry.get_title(), Some("After"));
        assert_eq!(merged_entry.get_password(), Some("new-secret"));
        assert!(merged_entry.tags.iter().any(|tag| tag == FAVORITE_TAG));
    }

    #[test]
    fn entry_move_advances_merge_clocks_and_merges_cleanly() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let source_id = doc.create_group(&root_id, "Source").expect("source");
        let target_id = doc.create_group(&root_id, "Target").expect("target");
        let id = doc
            .create_entry(
                &source_id,
                &EntryDraft {
                    title: "Movable".into(),
                    ..Default::default()
                },
            )
            .expect("entry");
        let entry_id = find_entry_id(&doc.database, &id).expect("entry id");
        let before = doc.database.entry(entry_id).expect("entry before move");
        let old_location = before.times.location_changed.expect("old location time");
        let old_modification = before.times.last_modification;
        let base = doc.database.clone();

        doc.move_entry(&id, &target_id).expect("move");

        let moved = doc.database.entry(entry_id).expect("moved entry");
        assert!(moved.times.location_changed.expect("new location time") > old_location);
        assert!(
            moved.times.last_modification > old_modification,
            "a pure move must advance the modification clock used by native merge",
        );
        let merged = merge_clean(base.clone(), doc.database());
        assert_eq!(
            merged.entry(entry_id).expect("merged entry").parent().id(),
            find_group_id(&merged, &target_id).expect("target id"),
        );

        // Another program can set the location clock alone. The entry stays
        // where it was moved to, whichever side merges.
        let mut one_clock = doc.database().clone();
        one_clock
            .entry_mut(entry_id)
            .expect("the entry")
            .times
            .last_modification = old_modification;
        for (into, from) in [
            (doc.database(), &base),
            (&one_clock, &base),
            (&base, &one_clock),
        ] {
            let merged = merge_clean(into.clone(), from);
            assert_eq!(
                merged.entry(entry_id).expect("merged entry").parent().id(),
                find_group_id(&merged, &target_id).expect("target id"),
            );
        }
    }

    /// A vault with one entry, and the same vault on another Mac whose clock
    /// runs `ahead` seconds fast: that one changes the password, a sync
    /// brings the change here, and then something is changed here.
    fn after_a_change_from_a_fast_clock(
        ahead: i64,
        change: impl FnOnce(&mut VaultDocument, &str),
    ) -> (EntryId, VaultDocument, Database) {
        let with_password = |password: &str| EntryDraft {
            title: "Bank".into(),
            password: password.to_string().into(),
            ..Default::default()
        };
        let mut here = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "pw".into(),
            None,
        );
        let root_id = here.database.root().id().to_string();
        let id = here
            .create_entry(&root_id, &with_password("first"))
            .expect("entry");
        let entry_id = find_entry_id(&here.database, &id).expect("entry id");
        let earlier = keepass::db::Times::now() - chrono::TimeDelta::hours(1);
        let times = &mut here.database.entry_mut(entry_id).unwrap().times;
        times.last_modification = Some(earlier);
        times.location_changed = Some(earlier);

        let there = here.database.clone();
        let mut there = VaultDocument::new(
            there.clone(),
            snapshot_from_database(&there),
            "pw".into(),
            None,
        );
        there
            .change_entry(&id, |draft| {
                draft.password = "from the other Mac".to_string().into();
            })
            .expect("change there");
        there
            .database
            .entry_mut(entry_id)
            .unwrap()
            .times
            .last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::seconds(ahead));

        let merged = synced(&here.database, &there.database);
        here.replace_database(DecodedDatabase::new(merged, here.known_icons()));
        assert_eq!(
            here.password_for_entry(&id).expect("password").as_str(),
            "from the other Mac"
        );
        change(&mut here, &id);
        (entry_id, here, there.database.clone())
    }

    /// What a sync writes when it has nothing to ask.
    fn synced(local: &Database, remote: &Database) -> Database {
        let report = merge::diff(local, remote);
        assert!(report.conflicts.is_empty(), "nothing to ask");
        merge::apply_picks(local, remote, &merge::Resolutions::default(), &report)
            .expect("nothing in the way of a merge")
    }

    #[test]
    fn a_new_password_outranks_the_one_it_replaces_when_the_other_clock_is_ahead() {
        for ahead in [0, 3, 10, 60, 300, 590] {
            let (id, here, there) = after_a_change_from_a_fast_clock(ahead, |here, id| {
                here.change_entry(id, |draft| {
                    draft.password = "from here".to_string().into();
                })
                .expect("change here");
            });

            for merged in [
                synced(&here.database, &there),
                synced(&there, &here.database),
            ] {
                let entry = merged.entry(id).expect("entry");
                assert_eq!(
                    entry.get(fields::PASSWORD),
                    Some("from here"),
                    "the other clock is {ahead} seconds ahead"
                );
            }
        }
    }

    #[test]
    fn a_deletion_outranks_the_version_it_deletes_when_the_other_clock_is_ahead() {
        for ahead in [0, 3, 10, 60, 300, 590] {
            let (id, here, there) = after_a_change_from_a_fast_clock(ahead, |here, id| {
                here.delete_entry_permanent(id).expect("delete here");
            });

            for merged in [
                synced(&here.database, &there),
                synced(&there, &here.database),
            ] {
                assert!(
                    merged.entry(id).is_none(),
                    "the other clock is {ahead} seconds ahead"
                );
            }
        }
    }

    /// A folder has a time for its place and one for the rest, and a move
    /// writes both. It must not set the second one back, or the next change
    /// here is dated before the one from the other Mac.
    #[test]
    fn a_folder_moved_and_renamed_stays_so_when_the_other_clock_is_ahead() {
        for ahead in [0, 3, 10, 60, 300, 590] {
            for out_of_the_bin in [false, true] {
                let mut here = VaultDocument::new(
                    Database::new(),
                    VaultSnapshot::new(VaultGroup::default()),
                    "pw".into(),
                    None,
                );
                let root_id = here.database.root().id().to_string();
                let folder = here.create_group(&root_id, "Work").expect("folder");
                let target = here.create_group(&root_id, "Archive").expect("target");
                if out_of_the_bin {
                    here.delete_group(&folder).expect("into the bin");
                }
                let id = find_group_id(&here.database, &folder).expect("id");
                let earlier = keepass::db::Times::now() - chrono::TimeDelta::hours(1);
                let times = &mut here.database.group_mut(id).unwrap().times;
                times.last_modification = Some(earlier);
                times.location_changed = Some(earlier);

                let mut there = here.database.clone();
                let mut renamed = there.group_mut(id).unwrap();
                renamed.name = "Office".to_string();
                renamed.times.last_modification =
                    Some(keepass::db::Times::now() + chrono::TimeDelta::seconds(ahead));
                here.synced_for_test(|database| *database = synced(database, &there));

                let expected = if out_of_the_bin {
                    here.restore_group(&folder).expect("restore here");
                    here.database.root().id()
                } else {
                    here.move_group(&folder, &target).expect("move here");
                    find_group_id(&here.database, &target).expect("target id")
                };
                here.rename_group(&folder, "Home").expect("rename here");

                for merged in [
                    synced(&here.database, &there),
                    synced(&there, &here.database),
                ] {
                    let folder = merged.group(id).expect("folder");
                    assert_eq!(
                        folder.parent().expect("parent").id(),
                        expected,
                        "the other clock is {ahead} seconds ahead, out of the bin: {out_of_the_bin}"
                    );
                    assert_eq!(
                        folder.name, "Home",
                        "the other clock is {ahead} seconds ahead"
                    );
                }
            }
        }
    }

    /// Another Mac has switched the bin off, and something is deleted here. The
    /// bin is on again then, whether this vault still has the group or needs a
    /// new one.
    #[test]
    fn a_bin_turned_on_again_stays_on_when_the_other_clock_is_ahead() {
        for ahead in [0, 3, 10, 60, 300, 590] {
            for has_a_bin in [true, false] {
                let (id, mut here, mut there) = after_a_change_from_a_fast_clock(0, |here, _| {
                    if has_a_bin {
                        here.ensure_recycle_bin();
                    }
                });
                let bin = here.database.meta.recyclebin_uuid;
                assert_eq!(bin.is_some(), has_a_bin);
                let now = keepass::db::Times::now();
                here.database.meta.recyclebin_changed = Some(now - chrono::TimeDelta::hours(1));
                let off = Some(now + chrono::TimeDelta::seconds(ahead));
                there = synced(&there, &here.database);
                there.meta.recyclebin_enabled = Some(false);
                there.meta.recyclebin_changed = off;
                let merged = synced(&here.database, &there);
                here.replace_database(DecodedDatabase::new(merged, here.known_icons()));
                assert!(here.trash_is_off());

                here.delete_entry(&id.to_string()).expect("into the bin");
                assert!(here.database.meta.recyclebin_changed > off);
                let on = here.database.meta.recyclebin_uuid;
                assert!(on.is_some() && (!has_a_bin || on == bin));
                for merged in [
                    synced(&here.database, &there),
                    synced(&there, &here.database),
                ] {
                    let told = format!("{ahead} seconds ahead, has a bin: {has_a_bin}");
                    assert_eq!(merged.meta.recyclebin_enabled, Some(true), "{told}");
                    assert_eq!(merged.meta.recyclebin_uuid, on, "{told}");
                }
            }
        }
    }

    /// Of two times only one can be a claim about the future. The change goes
    /// past the other one all the same: a folder one Mac has moved, a second
    /// one with a wrong clock has renamed and this one moves again must not
    /// come out as moved before the first.
    #[test]
    fn a_time_nobody_believes_does_not_hide_the_one_beside_it() {
        let now = keepass::db::Times::now();
        let ahead = |minutes| Some(now + chrono::TimeDelta::minutes(minutes));
        for times in [[ahead(5), ahead(15)], [ahead(15), ahead(5)]] {
            assert_eq!(
                Some(next_change_time(times)),
                ahead(5).map(|time| time + chrono::TimeDelta::seconds(1))
            );
        }

        let moved = |doc: &VaultDocument, id: &str| {
            let times = match find_group_id(&doc.database, id) {
                Some(id) => doc.database.group(id).expect("the folder").times.clone(),
                None => {
                    let id = find_entry_id(&doc.database, id).expect("the entry");
                    doc.database.entry(id).expect("the entry").times.clone()
                }
            };
            times.location_changed
        };
        let mut doc = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(VaultGroup::default()),
            "pw".into(),
            None,
        );
        let root = doc.database.root().id().to_string();
        let folder = doc.create_group(&root, "Work").expect("folder");
        let target = doc.create_group(&root, "Archive").expect("target");
        let entry = doc
            .create_entry(&root, &EntryDraft::default())
            .expect("entry");
        type Step = (&'static str, fn(&mut VaultDocument, &str, &str));
        let steps: [Step; 6] = [
            ("move folder", |doc, id, to| doc.move_group(id, to).unwrap()),
            ("delete folder", |doc, id, _| doc.delete_group(id).unwrap()),
            ("restore folder", |doc, id, _| {
                doc.restore_group(id).unwrap()
            }),
            ("move entry", |doc, id, to| doc.move_entry(id, to).unwrap()),
            ("delete entry", |doc, id, _| doc.delete_entry(id).unwrap()),
            ("restore entry", |doc, id, _| doc.restore_entry(id).unwrap()),
        ];
        for (name, step) in steps {
            let is_folder = name.ends_with("folder");
            let id = if is_folder { &folder } else { &entry };
            let place = if is_folder {
                let id = find_group_id(&doc.database, id).expect("the folder");
                &mut doc.database.group_mut(id).expect("the folder").times
            } else {
                let id = find_entry_id(&doc.database, id).expect("the entry");
                &mut doc.database.entry_mut(id).expect("the entry").times
            };
            place.location_changed = ahead(5);
            place.last_modification = ahead(15);
            step(&mut doc, id, &target);
            assert!(moved(&doc, id) > ahead(5), "{name} goes back in time");
            assert!(moved(&doc, id) < ahead(10), "{name} takes over the other");
        }

        let (id, uuid) = (entry.clone(), uuid::Uuid::parse_str(&entry).expect("an id"));
        let at = find_entry_id(&doc.database, &id).expect("the entry");
        let times = &mut doc.database.entry_mut(at).expect("the entry").times;
        times.location_changed = ahead(5);
        times.last_modification = ahead(15);
        doc.delete_entry_permanent(&id).expect("gone");
        let gone = doc.database.deleted_objects[&uuid];
        assert!(gone > ahead(5) && gone < ahead(10));
    }

    /// Right at the limit the first change goes past what the merge believes.
    /// The next one must not fall back behind both.
    #[test]
    fn changes_in_a_row_stay_in_order_at_the_limit() {
        let limit = keepass::db::Times::now() + merge::MAX_CLOCK_SKEW;
        let mut last = limit;
        for _ in 0..20 {
            let next = next_change_time([Some(last)]);
            assert!(next > last, "{next} comes after {last}");
            last = next;
        }
    }

    /// The merge asks about such a time. A change here does not take it over,
    /// or it would win everywhere until that day has come.
    #[test]
    fn a_change_does_not_take_over_a_time_nobody_believes() {
        for ahead in [
            merge::MAX_CLOCK_SKEW + chrono::TimeDelta::minutes(2),
            chrono::TimeDelta::days(365),
        ] {
            let now = keepass::db::Times::now();
            let next = next_change_time([Some(now + ahead)]);

            assert!(next >= now);
            assert!(next <= keepass::db::Times::now());
        }
    }

    #[test]
    fn group_expansion_does_not_override_a_concurrent_remote_rename() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut local = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = local.database.root().id().to_string();
        let id = local.create_group(&root_id, "Banking").expect("group");
        let group_id = find_group_id(&local.database, &id).expect("group id");
        let original_time = local
            .database
            .group(group_id)
            .and_then(|group| group.times.last_modification);

        let remote_db = local.database.clone();
        let remote_snapshot = snapshot_from_database(&remote_db);
        let mut remote = VaultDocument::new(remote_db, remote_snapshot, "pw".into(), None);

        local.set_group_expanded(&id, false).expect("collapse");
        assert_eq!(
            local
                .database
                .group(group_id)
                .unwrap()
                .times
                .last_modification,
            original_time,
            "presentation-only expansion state must not claim a content edit",
        );
        remote.rename_group(&id, "Accounts").expect("remote rename");

        let merged = merge_clean(local.database.clone(), remote.database());
        assert_eq!(
            merged.group(group_id).expect("merged group").name,
            "Accounts"
        );
    }

    #[test]
    fn recycle_and_restore_preserve_parent_and_merge_cleanly() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let recycle_bin_id = doc.ensure_recycle_bin();
        let original_group = doc.create_group(&root_id, "Original").expect("group");
        let original_group_id = find_group_id(&doc.database, &original_group).expect("group id");
        let id = doc
            .create_entry(
                &original_group,
                &EntryDraft {
                    title: "Recoverable".into(),
                    ..Default::default()
                },
            )
            .expect("entry");
        let entry_id = find_entry_id(&doc.database, &id).expect("entry id");
        let base = doc.database.clone();

        doc.delete_entry(&id).expect("trash");
        let trashed = doc.database.entry(entry_id).expect("trashed entry");
        assert_eq!(trashed.parent().id(), recycle_bin_id);
        assert_eq!(trashed.previous_parent_group, Some(original_group_id));
        assert!(!doc.database.deleted_objects.contains_key(&entry_id.uuid()));
        let merged_trash = merge_clean(base, doc.database());
        assert_eq!(
            merged_trash
                .entry(entry_id)
                .expect("merged trashed entry")
                .parent()
                .id(),
            recycle_bin_id,
        );

        let trashed_base = doc.database.clone();
        doc.restore_entry(&id).expect("restore");
        let restored = doc.database.entry(entry_id).expect("restored entry");
        assert_eq!(restored.parent().id(), original_group_id);
        assert_eq!(restored.previous_parent_group, None);
        let merged_restore = merge_clean(trashed_base, doc.database());
        assert_eq!(
            merged_restore
                .entry(entry_id)
                .expect("merged restored entry")
                .parent()
                .id(),
            original_group_id,
        );
    }

    #[test]
    fn permanent_entry_delete_records_a_mergeable_tombstone() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Delete permanently".into(),
                    ..Default::default()
                },
            )
            .expect("entry");
        let entry_id = find_entry_id(&doc.database, &id).expect("entry id");
        doc.delete_entry(&id).expect("trash first");
        let last_entry_change = doc
            .database
            .entry(entry_id)
            .and_then(|entry| {
                entry
                    .times
                    .last_modification
                    .max(entry.times.location_changed)
            })
            .expect("trashed entry timestamp");
        let base = doc.database.clone();

        doc.delete_entry_permanent(&id).expect("permanent delete");

        assert!(doc.database.entry(entry_id).is_none());
        assert!(
            doc.database.deleted_objects[&entry_id.uuid()].expect("tombstone timestamp")
                > last_entry_change,
        );
        let merged = merge_clean(base, doc.database());
        assert!(merged.entry(entry_id).is_none());
        assert!(merged.deleted_objects.contains_key(&entry_id.uuid()));
    }

    #[test]
    fn group_updates_and_recycle_move_are_native_mergeable() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let recycle_bin_id = doc.ensure_recycle_bin();
        let id = doc.create_group(&root_id, "Before").expect("group");
        let group_id = find_group_id(&doc.database, &id).expect("group id");
        let original_time = doc
            .database
            .group(group_id)
            .and_then(|group| group.times.last_modification)
            .expect("group timestamp");
        let base = doc.database.clone();

        doc.rename_group(&id, "After").expect("rename");
        doc.set_group_expanded(&id, false).expect("collapse");
        doc.delete_group(&id).expect("trash group");

        let changed = doc.database.group(group_id).expect("changed group");
        assert_eq!(changed.name, "After");
        assert!(!changed.is_expanded);
        assert_eq!(changed.parent().expect("parent").id(), recycle_bin_id);
        assert_eq!(
            changed.previous_parent_group,
            Some(doc.database.root().id())
        );
        assert!(changed.times.last_modification.expect("changed timestamp") > original_time);

        let merged = merge_clean(base, doc.database());
        let merged_group = merged.group(group_id).expect("merged group");
        assert_eq!(merged_group.name, "After");
        assert!(!merged_group.is_expanded);
        assert_eq!(merged_group.parent().expect("parent").id(), recycle_bin_id);
    }

    #[test]
    fn custom_icon_update_tracks_entry_history_and_is_idempotent() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Icon".into(),
                    ..Default::default()
                },
            )
            .expect("entry");
        let entry_id = find_entry_id(&doc.database, &id).expect("entry id");
        let before = doc
            .database
            .entry(entry_id)
            .and_then(|entry| entry.times.last_modification)
            .expect("timestamp");

        doc.set_entry_custom_icon(&id, vec![1, 2, 3])
            .expect("set icon");
        let changed = doc.database.entry(entry_id).expect("changed entry");
        assert!(changed.times.last_modification.expect("changed timestamp") > before);
        assert_eq!(
            changed
                .history
                .as_ref()
                .expect("history")
                .get_entries()
                .len(),
            1,
        );
        let changed_at = changed.times.last_modification;
        let icon_count = doc.database.num_custom_icons();

        doc.set_entry_custom_icon(&id, vec![1, 2, 3])
            .expect("same icon is a no-op");
        let unchanged = doc.database.entry(entry_id).expect("unchanged entry");
        assert_eq!(unchanged.times.last_modification, changed_at);
        assert_eq!(doc.database.num_custom_icons(), icon_count);
    }

    #[test]
    fn delete_entry_moves_to_recycle_bin() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Deletable".into(),
                    ..Default::default()
                },
            )
            .expect("create");

        // Recycle-bin should not exist yet - delete must lazily create one.
        assert!(
            doc.database.recycle_bin().is_none(),
            "no recycle bin initially"
        );

        doc.delete_entry(&id).expect("delete");

        // Entry should no longer be in the root group.
        assert!(
            !doc.snapshot().root.entries.iter().any(|e| e.id == id),
            "deleted entry removed from root"
        );

        // Recycle bin must now exist and contain the entry.
        let bin = doc.database.recycle_bin().expect("recycle bin created");
        let bin_id_str = bin.id().to_string();
        assert!(
            doc.snapshot()
                .find_group(&bin_id_str)
                .map(|g| g.entries.iter().any(|e| e.id == id))
                .unwrap_or(false),
            "deleted entry is now in the recycle bin"
        );
    }

    #[test]
    fn create_group_adds_under_parent() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let id = doc
            .create_group(&root_id, "  Work  ")
            .expect("create_group");

        let group = doc.snapshot().find_group(&id).expect("new group visible");
        assert_eq!(group.name, "Work", "name is trimmed");
        assert!(
            doc.snapshot().root.groups.iter().any(|g| g.id == id),
            "child of root"
        );
    }

    #[test]
    fn rename_group_updates_name() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let id = doc.create_group(&root_id, "Old").expect("create");

        doc.rename_group(&id, " New ").expect("rename");

        assert_eq!(doc.snapshot().find_group(&id).unwrap().name, "New");
    }

    #[test]
    fn delete_group_moves_subtree_to_recycle_bin() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let parent = doc.create_group(&root_id, "Parent").expect("parent");
        let child = doc.create_group(&parent, "Child").expect("child");
        let entry_id = doc
            .create_entry(
                &child,
                &EntryDraft {
                    title: "Inside".into(),
                    ..Default::default()
                },
            )
            .expect("entry");

        doc.delete_group(&parent).expect("delete");

        // The parent (and its subtree) should be reachable via the recycle bin.
        let bin = doc.database.recycle_bin().expect("rb created");
        let bin_id = bin.id().to_string();
        let rb_group = doc.snapshot().find_group(&bin_id).expect("rb in snapshot");
        let trashed_parent = rb_group
            .groups
            .iter()
            .find(|g| g.id == parent)
            .expect("parent under rb");
        let trashed_child = trashed_parent
            .groups
            .iter()
            .find(|g| g.id == child)
            .expect("child still nested under parent");
        assert!(
            trashed_child.entries.iter().any(|e| e.id == entry_id),
            "entry still inside child"
        );

        // And it must be gone from the visible (non-trash) tree.
        assert!(
            !doc.snapshot().root.groups.iter().any(|g| g.id == parent),
            "parent removed from root"
        );
    }

    /// Deleting a group moves the whole subtree into the bin, so every group
    /// and entry below it is deleted too. Before the snapshot inherited that
    /// flag, a nested entry read as live: the detail panel offered Edit and
    /// Delete, and Delete then hit the "already in the bin" guard and did
    /// nothing at all.
    #[test]
    fn deleting_a_group_marks_its_whole_subtree_as_trashed() {
        let doc = doc_with_trashed_parent();
        let (parent, child, entry_id) = trashed_ids(&doc);
        let snapshot = doc.snapshot();

        assert!(
            snapshot
                .find_group(&child)
                .expect("child in tree")
                .in_recycle_bin,
            "a group nested inside a deleted group is trashed"
        );
        assert!(
            snapshot
                .find_entry(&entry_id)
                .expect("entry in tree")
                .in_recycle_bin,
            "an entry nested inside a deleted group is trashed"
        );
        assert!(
            snapshot.live_entries().is_empty(),
            "nothing is live once the only group is deleted"
        );
        assert_eq!(
            snapshot.trashed_entries().len(),
            1,
            "the Trash view reaches entries below the bin's direct children"
        );
        let deleted: Vec<&str> = snapshot
            .trashed_groups()
            .iter()
            .map(|group| group.id.as_str())
            .collect();
        assert_eq!(
            deleted,
            vec![parent.as_str()],
            "only the deleted group itself is offered for restore, not its children"
        );
    }

    /// Restoring the deleted group brings the subtree back with it.
    #[test]
    fn restoring_a_group_clears_the_trashed_flag_on_its_subtree() {
        let mut doc = doc_with_trashed_parent();
        let (parent, child, entry_id) = trashed_ids(&doc);

        doc.restore_group(&parent).expect("restore");

        let snapshot = doc.snapshot();
        assert!(!snapshot.find_group(&child).expect("child").in_recycle_bin);
        assert!(
            !snapshot
                .find_entry(&entry_id)
                .expect("entry")
                .in_recycle_bin
        );
        assert_eq!(snapshot.live_entries().len(), 1);
        assert!(snapshot.trashed_entries().is_empty());
        assert!(snapshot.trashed_groups().is_empty());
    }

    /// root -> Parent -> Child -> one entry, with Parent deleted.
    fn doc_with_trashed_parent() -> VaultDocument {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let parent = doc.create_group(&root_id, "Parent").expect("parent");
        let child = doc.create_group(&parent, "Child").expect("child");
        doc.create_entry(
            &child,
            &EntryDraft {
                title: "Inside".into(),
                ..Default::default()
            },
        )
        .expect("entry");
        doc.delete_group(&parent).expect("delete");
        doc
    }

    /// The (parent, child, entry) ids of a `doc_with_trashed_parent` vault,
    /// read back out of the snapshot by name.
    fn trashed_ids(doc: &VaultDocument) -> (String, String, String) {
        let snapshot = doc.snapshot();
        let parent = snapshot
            .trashed_groups()
            .first()
            .expect("one deleted group")
            .clone();
        let child = parent.groups.first().expect("child group").clone();
        let entry = child.entries.first().expect("entry").id.clone();
        (parent.id, child.id, entry)
    }

    /// Every icon fetch archives the previous image with the entry version
    /// that used it. Once history is trimmed to `HistoryMaxItems` those images
    /// have no referrer left, and before the prune they stayed in the vault
    /// forever: re-running the favicon download grew the file on every pass
    /// and pushed the icon table away from every other copy of the vault.
    #[test]
    fn repeated_icon_fetches_do_not_grow_the_vault_without_bound() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let entry_id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Site".into(),
                    ..Default::default()
                },
            )
            .expect("entry");

        for round in 0..40u8 {
            doc.set_entry_custom_icon(&entry_id, vec![round, round, round])
                .expect("icon");
        }

        let history = doc
            .database
            .entry(find_entry_id(&doc.database, &entry_id).expect("id"))
            .expect("entry")
            .history
            .as_ref()
            .map_or(0, |h| h.get_entries().len());
        assert_eq!(
            doc.database.num_custom_icons(),
            history + 1,
            "one image per retained version plus the current one, not forty"
        );
    }

    /// The image an archived version renders must survive the prune. It is
    /// not registered in the icon's own reference set, so a prune that
    /// trusted that set would blank the icon on every history entry.
    #[test]
    fn pruning_keeps_the_image_an_archived_version_renders() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let entry_id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Site".into(),
                    ..Default::default()
                },
            )
            .expect("entry");

        doc.set_entry_custom_icon(&entry_id, vec![1, 1, 1])
            .expect("first icon");
        doc.set_entry_custom_icon(&entry_id, vec![2, 2, 2])
            .expect("second icon");

        assert_eq!(
            doc.database.num_custom_icons(),
            2,
            "the current image and the one the archived version still uses"
        );
    }

    #[test]
    fn delete_root_rejected() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let err = doc
            .delete_group(&root_id)
            .expect_err("root cannot be deleted");
        assert!(matches!(err, MutationError::CannotDeleteRoot));
    }

    #[test]
    fn delete_recycle_bin_rejected() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        // Force the recycle bin into existence by deleting a throwaway entry.
        let throwaway = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "tmp".into(),
                    ..Default::default()
                },
            )
            .expect("entry");
        doc.delete_entry(&throwaway).expect("trash entry");

        let bin_id = doc.database.recycle_bin().unwrap().id().to_string();
        let err = doc.delete_group(&bin_id).expect_err("rb cannot be deleted");
        assert!(matches!(err, MutationError::CannotDeleteRecycleBin));
    }

    #[test]
    fn empty_group_name_rejected() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        assert!(matches!(
            doc.create_group(&root_id, "   "),
            Err(MutationError::GroupNameEmpty)
        ));
        let g = doc.create_group(&root_id, "Real").expect("create");
        assert!(matches!(
            doc.rename_group(&g, ""),
            Err(MutationError::GroupNameEmpty)
        ));
    }

    #[test]
    fn change_entry_changes_password() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Original".into(),
                    password: Zeroizing::new("old".to_string()),
                    ..Default::default()
                },
            )
            .expect("create");

        doc.change_entry(&id, |draft| {
            draft.title = "Renamed".into();
            draft.password = Zeroizing::new("new".to_string());
        })
        .expect("update");

        let entry = doc.snapshot().find_entry(&id).expect("entry exists");
        assert_eq!(entry.title, "Renamed");
        assert_eq!(
            doc.password_for_entry(&id).as_deref().map(String::as_str),
            Some("new")
        );
    }

    #[test]
    fn toggle_starred_round_trips_via_favorite_tag() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Mail".into(),
                    tags: vec!["Personal".into()],
                    ..Default::default()
                },
            )
            .expect("create");

        // Initially: not starred. Snapshot agrees.
        assert!(!doc.snapshot().find_entry(&id).unwrap().starred);

        // Toggle on: returns true, tag added, other tags untouched.
        let now_starred = doc.toggle_starred(&id).expect("toggle on");
        assert!(now_starred);
        let entry = doc.snapshot().find_entry(&id).unwrap();
        assert!(entry.starred);
        assert!(
            entry
                .tags
                .iter()
                .any(|t| t.eq_ignore_ascii_case(FAVORITE_TAG))
        );
        assert!(entry.tags.contains(&"Personal".to_string()));

        // Toggle off: returns false, tag removed, other tags still there.
        let now_unstarred = doc.toggle_starred(&id).expect("toggle off");
        assert!(!now_unstarred);
        let entry = doc.snapshot().find_entry(&id).unwrap();
        assert!(!entry.starred);
        assert!(
            !entry
                .tags
                .iter()
                .any(|t| t.eq_ignore_ascii_case(FAVORITE_TAG))
        );
        assert!(entry.tags.contains(&"Personal".to_string()));
    }

    #[test]
    fn pre_existing_favorite_tag_is_recognised_case_insensitively() {
        // Cross-client compatibility: a vault opened from KeePassXC where
        // the user typed "favorite" or "FAVORITE" should still light up
        // our star without us silently rewriting their tag casing on read.
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "External".into(),
                    tags: vec!["favorite".into()], // lowercase!
                    ..Default::default()
                },
            )
            .expect("create");

        assert!(doc.snapshot().find_entry(&id).unwrap().starred);
    }

    #[test]
    fn change_entry_preserves_existing_tags() {
        // Regression: previously every update wiped `entry.tags`. That
        // silently destroyed tags maintained in another KeePass client.
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Tagged".into(),
                    tags: vec!["Personal".into(), "Mail".into()],
                    ..Default::default()
                },
            )
            .expect("create");

        doc.change_entry(&id, |draft| draft.title = "Tagged (renamed)".into())
            .expect("update");

        let entry = doc.snapshot().find_entry(&id).expect("entry exists");
        assert_eq!(entry.title, "Tagged (renamed)");
        assert_eq!(
            entry.tags,
            vec!["Personal".to_string(), "Mail".to_string()],
            "edit must not wipe tags it doesn't manage"
        );
    }

    #[test]
    fn move_entry_relocates_between_groups() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        // Set up two child groups under root.
        let work_id = {
            let mut root = doc.database.root_mut();
            let mut group = root.add_group();
            group.name = "Work".into();
            group.id().to_string()
        };
        let personal_id = {
            let mut root = doc.database.root_mut();
            let mut group = root.add_group();
            group.name = "Personal".into();
            group.id().to_string()
        };
        doc.refresh_snapshot();

        // Create the entry in Work.
        let entry_id = doc
            .create_entry(
                &work_id,
                &EntryDraft {
                    title: "Movable".into(),
                    ..Default::default()
                },
            )
            .expect("create");

        // Sanity: lives in Work.
        assert!(
            doc.snapshot()
                .find_group(&work_id)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.id == entry_id)
        );

        // Move to Personal.
        doc.move_entry(&entry_id, &personal_id).expect("move");

        assert!(
            doc.snapshot()
                .find_group(&personal_id)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.id == entry_id),
            "entry now in Personal"
        );
        assert!(
            !doc.snapshot()
                .find_group(&work_id)
                .unwrap()
                .entries
                .iter()
                .any(|e| e.id == entry_id),
            "entry no longer in Work"
        );

        // Move back to root.
        doc.move_entry(&entry_id, &root_id).expect("move-to-root");
        assert!(
            doc.snapshot().root.entries.iter().any(|e| e.id == entry_id),
            "entry now at root"
        );
    }

    #[test]
    fn a_copy_has_everything_but_identity_and_history() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("duplicate.kdbx");
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let work_id = {
            let mut root = doc.database.root_mut();
            let mut group = root.add_group();
            group.name = "Work".into();
            group.id().to_string()
        };
        doc.refresh_snapshot();

        let source_id = doc
            .create_entry(
                &work_id,
                &EntryDraft {
                    title: "SAP DEV".into(),
                    username: "alice".into(),
                    password: Zeroizing::new("S3cret!".into()),
                    url: "sap.example.com".into(),
                    notes: "Development system".into(),
                    tags: vec!["SAP".into()],
                    otp: Zeroizing::new(String::new()),
                    expires: None,
                    custom_fields: vec![
                        CustomField {
                            key: "SAP_CLIENT".into(),
                            value: "100".into(),
                            protected: false,
                        },
                        CustomField {
                            key: "PIN".into(),
                            value: "4711".into(),
                            protected: true,
                        },
                    ],
                    files: Vec::new(),
                    standard_icon: None,
                },
            )
            .expect("create");
        // Give the source a history, a custom icon, an attachment and the
        // fields the editor never touches, so each has something to copy.
        doc.toggle_starred(&source_id).expect("star");
        doc.set_entry_custom_icon(&source_id, vec![1, 2, 3])
            .expect("icon");
        let expiry = chrono::NaiveDate::from_ymd_opt(2030, 1, 1)
            .and_then(|date| date.and_hms_opt(0, 0, 0))
            .unwrap();
        let sequence = "{USERNAME}{TAB}{PASSWORD}{ENTER}";
        let colour = keepass::db::Color { r: 200, g: 0, b: 0 };
        {
            let id = find_entry_id(&doc.database, &source_id).unwrap();
            let mut entry = doc.database.entry_mut(id).unwrap();
            entry.add_attachment("cert.pem", keepass::db::Value::Unprotected(b"PEM".to_vec()));
            // Some clients let the user protect the title.
            entry.set_protected(fields::TITLE, "SAP DEV");
            entry.foreground_color = Some(colour.clone());
            entry.times.expires = Some(true);
            entry.times.expiry = Some(expiry);
            entry.autotype = Some(keepass::db::AutoType {
                enabled: true,
                default_sequence: Some(sequence.into()),
                ..Default::default()
            });
            for key in [
                "_LAST_MODIFIED",
                "KPXC_RANDOM_SLUG",
                "ExamplePlugin.Setting",
                "FerrisPass.Answer.1766000000",
                "FerrisPass.Stayed.1766000000",
                "FerrisPass.Later",
            ] {
                entry.custom_data.insert(
                    key.into(),
                    keepass::db::CustomDataItem {
                        value: Some(keepass::db::CustomDataValue::String("value".into())),
                        last_modification_time: None,
                    },
                );
            }
        }
        doc.refresh_snapshot();
        let icon_count = doc.database.num_custom_icons();
        let source_ref = doc
            .database
            .entry(find_entry_id(&doc.database, &source_id).unwrap())
            .unwrap();
        let source_icon = source_ref.icon().cloned();
        assert!(matches!(source_icon, Some(keepass::db::Icon::Custom(_))));
        assert!(
            source_ref
                .history
                .as_ref()
                .is_some_and(|h| !h.get_entries().is_empty()),
            "the source needs a history for the check on the copy to mean anything"
        );

        let copy_id = doc.save_a_copy(&source_id, " - Copy").expect("duplicate");
        assert_ne!(copy_id, source_id);

        let work = doc.snapshot().find_group(&work_id).unwrap();
        assert_eq!(work.entries.len(), 2, "copy lands next to its source");
        let copy = work.entries.iter().find(|e| e.id == copy_id).unwrap();
        assert_eq!(copy.title, "SAP DEV - Copy");
        assert_eq!(copy.username, "alice");
        assert_eq!(copy.url, "sap.example.com");
        assert_eq!(copy.notes, "Development system");
        assert!(copy.starred, "tags travel, the Favorite marker included");
        assert!(copy.tags.iter().any(|tag| tag == "SAP"));
        assert_eq!(
            doc.custom_field_value(&copy_id, "SAP_CLIENT")
                .as_deref()
                .map(String::as_str),
            Some("100")
        );
        let pin = copy.custom_fields.iter().find(|f| f.key == "PIN").unwrap();
        assert!(pin.protected, "protection flag is kept");
        assert_eq!(
            doc.password_for_entry(&copy_id)
                .as_deref()
                .map(String::as_str),
            Some("S3cret!")
        );

        let copy_ref = doc
            .database
            .entry(find_entry_id(&doc.database, &copy_id).unwrap())
            .unwrap();
        assert!(
            copy_ref
                .history
                .as_ref()
                .is_none_or(|h| h.get_entries().is_empty()),
            "the source's history is not the copy's"
        );
        assert_eq!(
            copy_ref
                .attachment_by_name("cert.pem")
                .map(|attachment| attachment.data.clone()),
            Some(keepass::db::Value::Unprotected(b"PEM".to_vec()))
        );
        assert!(
            copy_ref
                .fields
                .get(fields::TITLE)
                .is_some_and(|title| title.is_protected()),
            "a protected title stays protected"
        );
        assert_eq!(
            copy_ref.icon(),
            source_icon.as_ref(),
            "the copy shares the source's custom icon"
        );
        assert_eq!(
            doc.database.num_custom_icons(),
            icon_count,
            "the icon is not stored twice"
        );
        assert_eq!(copy_ref.foreground_color, Some(colour));
        assert_eq!(copy_ref.times.expires, Some(true));
        assert_eq!(copy_ref.times.expiry, Some(expiry));
        assert_eq!(
            copy_ref
                .autotype
                .as_ref()
                .and_then(|autotype| autotype.default_sequence.as_deref()),
            Some(sequence)
        );
        assert!(copy_ref.custom_data.contains_key("ExamplePlugin.Setting"));
        // What a later version says about the entry goes along. What somebody
        // has answered about the source does not.
        assert!(copy_ref.custom_data.contains_key("FerrisPass.Later"));
        for answer in ["Answer", "Stayed"].map(|kind| format!("FerrisPass.{kind}.1766000000")) {
            assert!(!copy_ref.custom_data.contains_key(&answer), "{answer}");
        }
        for generated in crate::keepass::merge::GENERATED_CUSTOM_DATA {
            assert!(
                !copy_ref.custom_data.contains_key(generated),
                "{generated} describes the source and stays behind"
            );
        }

        let source = doc.snapshot().find_entry(&source_id).unwrap();
        assert_eq!(source.title, "SAP DEV", "the source is left alone");

        // The copy survives a save and reopen like any other entry.
        doc.save_payload().save_to(&path).expect("save");
        let reopened = crate::keepass::KeePassRepository::open(&path, "pw", None).expect("reopen");
        assert_eq!(
            reopened
                .password_for_entry(&copy_id)
                .as_deref()
                .map(String::as_str),
            Some("S3cret!")
        );
    }

    #[test]
    fn an_entry_in_the_recycle_bin_is_not_copied() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Gone".into(),
                    ..Default::default()
                },
            )
            .expect("create");
        doc.delete_entry(&id).expect("trash");
        let entries_before = doc.database.num_entries();
        assert!(matches!(
            doc.save_a_copy(&id, " - Copy"),
            Err(MutationError::EntryInRecycleBin)
        ));
        assert_eq!(
            doc.database.num_entries(),
            entries_before,
            "nothing was added"
        );
    }

    /// A document with the groups Work and Personal under the root, one
    /// entry in Work, and the ids of all three.
    fn doc_with_entry_in_work() -> (VaultDocument, String, String, String) {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let mut add_group = |name: &str| {
            let mut root = doc.database.root_mut();
            let mut group = root.add_group();
            group.name = name.into();
            group.id().to_string()
        };
        let work_id = add_group("Work");
        let personal_id = add_group("Personal");
        doc.refresh_snapshot();
        let entry_id = doc
            .create_entry(
                &work_id,
                &EntryDraft {
                    title: "Movable".into(),
                    username: "alice".into(),
                    ..Default::default()
                },
            )
            .expect("create");
        (doc, work_id, personal_id, entry_id)
    }

    fn history_len(doc: &VaultDocument, entry_id: &str) -> usize {
        doc.database
            .entry(find_entry_id(&doc.database, entry_id).unwrap())
            .unwrap()
            .history
            .as_ref()
            .map_or(0, |history| history.get_entries().len())
    }

    #[test]
    fn an_edit_with_a_move_is_one_change() {
        let (mut doc, _, personal_id, entry_id) = doc_with_entry_in_work();
        let before = history_len(&doc, &entry_id);
        let opened = doc.open_entry(&entry_id).expect("the entry");
        let mut draft = opened.fields().clone();
        draft.title = "Moved and renamed".into();

        let outcome = doc
            .save_edit(&opened, &draft, Some(&personal_id), None)
            .expect("edit and move");
        assert!(matches!(outcome, EditOutcome::Done(done) if done.fields_changed));

        let personal = doc.snapshot().find_group(&personal_id).unwrap();
        let moved = personal.entries.iter().find(|e| e.id == entry_id).unwrap();
        assert_eq!(moved.title, "Moved and renamed");
        assert_eq!(
            history_len(&doc, &entry_id),
            before + 1,
            "one history version, not one for the edit and one for the move"
        );
        let times = &doc
            .database
            .entry(find_entry_id(&doc.database, &entry_id).unwrap())
            .unwrap()
            .times;
        assert_eq!(times.last_modification, times.location_changed);
    }

    #[test]
    fn a_move_in_the_editor_leaves_the_fields_alone() {
        let (mut doc, _, personal_id, entry_id) = doc_with_entry_in_work();
        // Written the way another client might: a protected username and no
        // OTP field at all.
        {
            let id = find_entry_id(&doc.database, &entry_id).unwrap();
            let mut entry = doc.database.entry_mut(id).unwrap();
            entry.set_protected(fields::USERNAME, "alice");
            entry.fields.remove(fields::OTP);
        }
        doc.refresh_snapshot();
        let before = history_len(&doc, &entry_id);

        let opened = doc.open_entry(&entry_id).expect("the entry");
        doc.save_edit(&opened, opened.fields(), Some(&personal_id), None)
            .expect("move");

        let entry = doc
            .database
            .entry(find_entry_id(&doc.database, &entry_id).unwrap())
            .unwrap();
        assert_eq!(entry.parent().id().to_string(), personal_id);
        assert!(
            entry
                .fields
                .get(fields::USERNAME)
                .is_some_and(|value| value.is_protected()),
            "a move keeps the username protected"
        );
        assert!(
            !entry.fields.contains_key(fields::OTP),
            "a move adds no fields"
        );
        assert_eq!(history_len(&doc, &entry_id), before + 1);
    }

    #[test]
    fn an_edit_refuses_a_folder_in_the_recycle_bin() {
        let (mut doc, work_id, personal_id, entry_id) = doc_with_entry_in_work();
        let opened = doc.open_entry(&entry_id).expect("the entry");
        // A sync, say, has moved the chosen group into the Trash meanwhile.
        doc.delete_group(&personal_id).expect("trash the group");

        assert!(matches!(
            doc.save_edit(&opened, opened.fields(), Some(&personal_id), None),
            Err(MutationError::GroupInRecycleBin)
        ));
        let work = doc.snapshot().find_group(&work_id).unwrap();
        assert!(
            work.entries.iter().any(|e| e.id == entry_id),
            "the entry stays where it was"
        );
    }

    #[test]
    fn no_group_is_made_in_the_recycle_bin() {
        let (mut doc, work_id, personal_id, _) = doc_with_entry_in_work();
        doc.delete_group(&personal_id).expect("trash the group");
        let bin = doc.snapshot().recycle_bin_id.clone().expect("the Trash");
        for parent in [&bin, &personal_id] {
            assert!(matches!(
                doc.create_group(parent, "New"),
                Err(MutationError::GroupInRecycleBin)
            ));
        }
        let trashed = doc.snapshot().find_group(&personal_id).expect("in there");
        assert!(trashed.groups.is_empty());
        doc.create_group(&work_id, "New")
            .expect("elsewhere it works");
    }

    #[test]
    fn move_entry_rejects_unknown_ids() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "X".into(),
                    ..Default::default()
                },
            )
            .expect("create");

        assert!(matches!(
            doc.move_entry("not-an-entry", &root_id),
            Err(MutationError::EntryNotFound)
        ));
        assert!(matches!(
            doc.move_entry(&id, "not-a-group"),
            Err(MutationError::GroupNotFound)
        ));
    }

    #[test]
    fn restore_entry_returns_to_root() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Recoverable".into(),
                    ..Default::default()
                },
            )
            .expect("create");

        doc.delete_entry(&id).expect("trash");
        let bin_id = doc.database.recycle_bin().expect("bin").id().to_string();
        // Sanity: entry is in the bin.
        assert!(
            doc.snapshot()
                .find_group(&bin_id)
                .map(|g| g.entries.iter().any(|e| e.id == id))
                .unwrap_or(false)
        );

        doc.restore_entry(&id).expect("restore");
        // Now in root, no longer in bin.
        assert!(doc.snapshot().root.entries.iter().any(|e| e.id == id));
        assert!(
            !doc.snapshot()
                .find_group(&bin_id)
                .map(|g| g.entries.iter().any(|e| e.id == id))
                .unwrap_or(false),
            "restored entry should leave the recycle bin"
        );
    }

    #[test]
    fn delete_entry_permanent_actually_removes_it() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Goner".into(),
                    ..Default::default()
                },
            )
            .expect("create");

        doc.delete_entry_permanent(&id).expect("perma delete");

        // Gone from snapshot AND not in recycle bin (perma-delete bypasses it).
        assert!(doc.snapshot().find_entry(&id).is_none());
        if let Some(bin_id) = &doc.snapshot().recycle_bin_id {
            let bin = doc.snapshot().find_group(bin_id).expect("bin");
            assert!(!bin.entries.iter().any(|e| e.id == id));
        }
    }

    /// Custom fields supplied via `EntryDraft.custom_fields` are persisted
    /// into the entry's `fields` map (with the `Protected` bit honoured),
    /// survive an in-memory save+reopen, surface back via the snapshot's
    /// `VaultEntry.custom_fields`, and are individually retrievable via
    /// `custom_field_value`. This is the round-trip the SAP launcher
    /// relies on - a regression here would silently break "open SAP GUI".
    #[test]
    fn custom_fields_round_trip() {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("custom.kdbx");

        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "vault-pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let draft = EntryDraft {
            title: "SAP DEV".into(),
            password: Zeroizing::new("hunter2".to_string()),
            custom_fields: vec![
                CustomField {
                    key: "SAP_CONN".into(),
                    value: "/H/sap.example.com/S/3200".into(),
                    protected: false,
                },
                CustomField {
                    key: "SAP_LANG".into(),
                    value: "DE".into(),
                    protected: false,
                },
                CustomField {
                    key: "API_TOKEN".into(),
                    // Stored as protected - represents a secret-like field
                    // the user might keep alongside the password.
                    value: "sk-ze9y-zhg0-x".into(),
                    protected: true,
                },
            ],
            ..Default::default()
        };
        let id = doc.create_entry(&root_id, &draft).expect("create");

        // In-memory snapshot already exposes them, sorted alphabetically.
        let fields = &doc.snapshot().find_entry(&id).expect("entry").custom_fields;
        let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, vec!["API_TOKEN", "SAP_CONN", "SAP_LANG"]);
        let api = fields.iter().find(|f| f.key == "API_TOKEN").unwrap();
        assert!(api.protected, "API_TOKEN must round-trip as protected");
        let conn = fields.iter().find(|f| f.key == "SAP_CONN").unwrap();
        assert!(!conn.protected, "SAP_CONN was unprotected on the draft");

        // Direct lookup helper used by the launcher path.
        assert_eq!(
            doc.custom_field_value(&id, "SAP_CONN").as_deref(),
            Some("/H/sap.example.com/S/3200".to_string()).as_ref()
        );

        // Save + reopen - the kdbx writer must serialise the protection
        // bits and the parser must restore them. (This is what would have
        // broken if we'd written `set_unprotected` for the protected
        // value, since kdbx stores them in different XML positions.)
        doc.save_payload().save_to(&path).expect("save");
        let reopened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("reopen");
        let after = &reopened
            .snapshot()
            .find_entry(&id)
            .expect("entry survived save")
            .custom_fields;
        let api_after = after.iter().find(|f| f.key == "API_TOKEN").unwrap();
        assert!(
            api_after.protected,
            "Protected bit must survive the save/reopen cycle",
        );
        assert_eq!(api_after.value, "sk-ze9y-zhg0-x");
    }

    /// `change_entry` must apply the draft's `custom_fields`
    /// authoritatively - adding a row, editing an existing one, and
    /// dropping one all flow through the editor → draft → save pipe.
    /// Regression test for the T10 wire-up: pre-T10 we only wrote
    /// custom fields on `create_entry`, so any edit silently lost
    /// them. This test exercises all three transitions in one run.
    #[test]
    fn change_entry_adds_changes_and_removes_custom_fields() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        // Create with two custom fields.
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "SAP DEV".into(),
                    custom_fields: vec![
                        CustomField {
                            key: "SAP_CONN".into(),
                            value: "/H/old.host/S/3200".into(),
                            protected: false,
                        },
                        CustomField {
                            key: "TO_BE_DROPPED".into(),
                            value: "remove me".into(),
                            protected: false,
                        },
                    ],
                    ..Default::default()
                },
            )
            .expect("create");

        // Edit: change one value, drop one row, add a new protected one.
        doc.change_entry(&id, |draft| {
            draft.custom_fields = vec![
                CustomField {
                    key: "SAP_CONN".into(),
                    value: "/H/new.host/S/3200".into(),
                    protected: false,
                },
                CustomField {
                    key: "API_TOKEN".into(),
                    value: "sk-fresh".into(),
                    protected: true,
                },
            ];
        })
        .expect("update");

        let fields = &doc.snapshot().find_entry(&id).expect("entry").custom_fields;
        let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, vec!["API_TOKEN", "SAP_CONN"]);
        assert_eq!(
            fields.iter().find(|f| f.key == "SAP_CONN").unwrap().value,
            "/H/new.host/S/3200"
        );
        assert!(
            fields
                .iter()
                .find(|f| f.key == "API_TOKEN")
                .unwrap()
                .protected,
            "newly-added protected row must serialize as protected"
        );
        assert!(
            fields.iter().all(|f| f.key != "TO_BE_DROPPED"),
            "the row removed in the draft must be gone from the entry"
        );
    }

    /// Standard fields (Title/UserName/Password/URL/Notes/otp) must NOT
    /// leak into `custom_fields`. KeePassXC users would notice the
    /// duplication immediately; we'd also break our own filter logic
    /// in the launcher detection.
    #[test]
    fn standard_fields_excluded_from_custom() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "vault-pw".into(), None);
        let root_id = doc.database.root().id().to_string();

        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Boring".into(),
                    username: "alice".into(),
                    password: Zeroizing::new("p".to_string()),
                    url: "u".into(),
                    notes: "n".into(),
                    ..Default::default()
                },
            )
            .expect("create");

        let entry = doc.snapshot().find_entry(&id).expect("entry");
        assert!(
            entry.custom_fields.is_empty(),
            "no standard field should surface as custom: {:?}",
            entry.custom_fields,
        );
    }

    /// EntryDraft.otp is persisted into the entry's OTP field, can be
    /// retrieved via `otp_url_for_entry`, and immediately yields a valid
    /// `OtpDisplay` from the same `totp_for_entry` path the UI uses.
    /// Catches regressions in either set/get plumbing or in keepass-rs's
    /// otpauth URL parser.
    #[test]
    fn create_entry_with_otp_round_trips() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let url = "otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP&issuer=Example";
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "WithOtp".into(),
                    otp: Zeroizing::new(url.to_string()),
                    ..Default::default()
                },
            )
            .expect("create");

        // Round-trip the URL itself for the Edit-prefill path.
        assert_eq!(
            doc.otp_url_for_entry(&id).as_deref().map(String::as_str),
            Some(url)
        );

        // Live code path. The pasted URL omits `digits=`, so keepass-rs
        // would have picked its non-standard default of 8; our wrapper
        // injects `digits=6` to match RFC 6238 + every real authenticator.
        let otp = doc.totp_for_entry(&id).expect("totp computes");
        assert!(otp.code.contains(' '), "code is formatted: {}", otp.code);
        let raw: String = otp.code.chars().filter(|c| c.is_ascii_digit()).collect();
        assert_eq!(raw.len(), 6, "expected 6 digits, got: {}", otp.code);
        assert!(otp.remaining <= otp.period);
    }

    /// A link can say anything. The crate divides by its period and by a power
    /// of its number of digits, so either could end the app.
    #[test]
    fn a_link_with_impossible_numbers_gives_no_code() {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(Database::new(), snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        for (numbers, works) in [
            ("digits=6&period=30", true),
            ("digits=10", true),
            ("period=0", false),
            ("digits=0", false),
            ("digits=11", false),
            ("digits=20", false),
            ("digits=64", false),
        ] {
            let link = format!("otpauth://totp/Mail?secret=JBSWY3DPEHPK3PXP&{numbers}");
            let draft = EntryDraft {
                otp: Zeroizing::new(link),
                ..EntryDraft::default()
            };
            let id = doc.create_entry(&root_id, &draft).expect("an entry");
            let code = doc.totp_for_entry_at(&id, Duration::from_secs(59));
            assert_eq!(code.is_some(), works, "{numbers}");
        }
    }

    /// What the editor calls no key gives no code either, or the entry would
    /// show wrong ones.
    #[test]
    fn a_key_that_is_none_gives_no_code() {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(Database::new(), snapshot, "pw".into(), None);
        let root_id = doc.database.root().id().to_string();
        for (key, digits) in [
            ("otpauth://totp/Mail?secret=JBSWY3DPEHPK3PXP", 6),
            ("OTPAUTH://TOTP/Mail?secret=JBSWY3DPEHPK3PXP", 6),
            // What stands behind a # is no part of the numbers.
            ("otpauth://totp/Mail?secret=JBSWY3DPEHPK3PXP#here", 6),
            ("JBSW-Y3DP ehpk-3pxp", 6),
            ("otpauth://totp/Mail?secret=", 0),
            ("otpauth://totp/Mail?secret=====", 0),
            ("====", 0),
            // Counts how often it was used instead of the time.
            ("otpauth://hotp/Mail?secret=JBSWY3DPEHPK3PXP&counter=1", 0),
            ("JBSWY3DPEHPK3PXP#here", 0),
        ] {
            let draft = EntryDraft {
                otp: Zeroizing::new(key.into()),
                ..EntryDraft::default()
            };
            let id = doc.create_entry(&root_id, &draft).expect("an entry");
            let code = doc.totp_for_entry_at(&id, Duration::from_secs(59));
            let code = code.map(|code| code.code).unwrap_or_default();
            let found = code.chars().filter(char::is_ascii_digit).count();
            assert_eq!(found, digits, "{key}");
        }
    }

    /// A user pasting just the base32 secret (e.g. "JBSWY3DPEHPK3PXP"),
    /// which most authenticator apps and many setup pages hand out, must
    /// produce a working live code. Before the bare-secret
    /// fallback was added, the keepass crate's URL-only `from_str`
    /// rejected this input and the UI was stuck rendering "-".
    #[test]
    fn bare_secret_yields_live_code() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "BareSecret".into(),
                    otp: Zeroizing::new("JBSWY3DPEHPK3PXP".to_string()),
                    ..Default::default()
                },
            )
            .expect("create");

        let otp = doc.totp_for_entry(&id).expect("bare secret resolves");
        let raw: String = otp.code.chars().filter(|c| c.is_ascii_digit()).collect();
        assert!(!raw.is_empty(), "code is digits, got: {}", otp.code);
        assert!(otp.remaining <= otp.period);
    }

    /// Bare-secret entries must produce 6-digit codes (the universal
    /// authenticator default), not the 8-digit value keepass-rs would
    /// hand back if we left its missing-param default in place.
    #[test]
    fn bare_secret_defaults_to_six_digits() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "BareSecret".into(),
                    otp: Zeroizing::new("JBSWY3DPEHPK3PXP".to_string()),
                    ..Default::default()
                },
            )
            .expect("create");

        let otp = doc.totp_for_entry(&id).expect("totp computes");
        let digits: String = otp.code.chars().filter(|c| c.is_ascii_digit()).collect();
        assert_eq!(digits.len(), 6, "expected 6 digits, got: {}", otp.code);
    }

    /// An explicit `digits=8` in the pasted URL must win - we only
    /// inject the default when the URL is silent on the matter.
    #[test]
    fn explicit_eight_digits_is_respected() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let url = "otpauth://totp/X?secret=JBSWY3DPEHPK3PXP&digits=8";
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "EightDigit".into(),
                    otp: Zeroizing::new(url.to_string()),
                    ..Default::default()
                },
            )
            .expect("create");

        let otp = doc.totp_for_entry(&id).expect("totp computes");
        let digits: String = otp.code.chars().filter(|c| c.is_ascii_digit()).collect();
        assert_eq!(digits.len(), 8, "explicit digits=8 must be preserved");
    }

    /// Authenticator-style grouped + lower-case secrets ("jbsw y3dp …")
    /// must also work; we strip whitespace and upper-case before
    /// handing to the base32 decoder.
    #[test]
    fn bare_secret_accepts_spaces_and_lowercase() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Pretty".into(),
                    otp: Zeroizing::new("jbsw y3dp ehpk 3pxp".to_string()),
                    ..Default::default()
                },
            )
            .expect("create");

        assert!(doc.totp_for_entry(&id).is_some());
    }

    #[test]
    fn change_entry_clears_otp_when_field_empty() {
        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);

        let root_id = doc.database.root().id().to_string();
        let id = doc
            .create_entry(
                &root_id,
                &EntryDraft {
                    title: "Cleared".into(),
                    otp: Zeroizing::new("otpauth://totp/X?secret=JBSWY3DPEHPK3PXP".to_string()),
                    ..Default::default()
                },
            )
            .expect("create");
        assert!(doc.otp_url_for_entry(&id).is_some());

        doc.change_entry(&id, |draft| draft.otp = Zeroizing::new(String::new()))
            .expect("update");

        assert!(doc.otp_url_for_entry(&id).is_none(), "otp removed");
        assert!(doc.totp_for_entry(&id).is_none(), "no live code");
    }

    /// AES-KDF round-trip - proves the patched `keepass-rs` actually emits
    /// a UUID readable by other clients, *and* that our own re-open path
    /// accepts what we just wrote. Combined with the unit test inside
    /// `keepass-rs::config::kdf_dump_tests`, this is end-to-end coverage of
    /// the fix.
    #[test]
    fn save_aes_kdf_round_trip() {
        use keepass::config::{DatabaseConfig, KdfConfig};

        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("aes.kdbx");

        // Modest rounds: enough to exercise the path without slowing the
        // test suite (real-world AES-KDF vaults use 60_000+).
        let config = DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..DatabaseConfig::default()
        };

        let mut db = Database::with_config(config);
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "AES roundtrip");
        entry.set_protected(fields::PASSWORD, "p4ss");
        let entry_id = entry.id().to_string();

        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let doc = VaultDocument::new(db, snapshot, "vault-pw".into(), None);
        doc.save_payload().save_to(&path).expect("save");

        // Re-open via our own repository - uses the same parse path the UI
        // path takes, so success here means a real user could re-open too.
        let reopened =
            crate::keepass::KeePassRepository::open(&path, "vault-pw", None).expect("reopen");
        assert_eq!(
            reopened
                .password_for_entry(&entry_id)
                .as_deref()
                .map(String::as_str),
            Some("p4ss"),
        );
    }

    #[test]
    fn save_to_wrong_password_path_still_writes_then_fails_to_reopen() {
        // Sanity check: ensure the password we save with is what's required to
        // open. Catches accidental key-source mixups (e.g. using a default key).
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("locked.kdbx");

        let db = Database::new();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let doc = VaultDocument::new(db, snapshot, "secret".to_string(), None);
        doc.save_payload().save_to(&path).expect("save succeeds");

        // Wrong password → open must fail.
        assert!(crate::keepass::KeePassRepository::open(&path, "wrong", None).is_err());
        // Correct password → open succeeds.
        assert!(crate::keepass::KeePassRepository::open(&path, "secret", None).is_ok());
    }

    /// An earlier version by the day it was made and its password.
    type Version = (i64, &'static str);

    const DAY_1: Version = (1, "pw-1");
    const DAY_2: Version = (2, "pw-2");
    const DAY_3: Version = (3, "pw-3");
    const DAY_4: Version = (4, "pw-4");
    /// Made while a clock was ahead by a lifetime.
    const AHEAD: Version = (40_000, "ahead");
    /// The time a merge gives a version that has none.
    const EPOCH: i64 = -1;

    /// KeePass and KeePassXC write the oldest version first, FerrisPass wrote
    /// the newest first up to 0.9.5, and a file both have written is mixed.
    const FILE_ORDERS: [[Version; 3]; 3] = [
        [DAY_1, DAY_2, DAY_3],
        [DAY_3, DAY_2, DAY_1],
        [DAY_3, DAY_1, DAY_2],
    ];

    /// An entry as another program left it: its earlier versions in the order
    /// of the file, then the one of today. Day 0 is a version without a time.
    fn db_with_history(earlier: &[Version], today: Version) -> (Database, String) {
        let first = chrono::NaiveDate::from_ymd_opt(2025, 12, 1).expect("a day");
        let first = first.and_hms_opt(9, 0, 0).expect("an hour");
        let at = |day: i64| match day {
            0 => None,
            EPOCH => Some(keepass::db::Times::epoch()),
            _ => Some(first + chrono::TimeDelta::days(day)),
        };
        let mut db = Database::new();
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "NHP 100");
        let mut history = History::default();
        // `add_entry` puts a version at the front.
        for (day, password) in earlier.iter().rev() {
            entry.set_protected(fields::PASSWORD, *password);
            entry.times.last_modification = at(*day);
            history.add_entry(entry.clone());
        }
        entry.set_protected(fields::PASSWORD, today.1);
        entry.times.last_modification = at(today.0);
        entry.history = Some(history);
        let id = entry.id().to_string();
        (db, id)
    }

    /// The passwords of the earlier versions in the order of the file.
    fn earlier_passwords(db: &Database, id: &str) -> Vec<String> {
        let entry = db.entry(find_entry_id(db, id).expect("id")).expect("entry");
        let history = entry.history.as_ref().expect("a history");
        history
            .get_entries()
            .iter()
            .map(|version| version.get_password().unwrap_or_default().to_string())
            .collect()
    }

    /// The earlier passwords as the app has them once it has read the file.
    fn read(earlier: &[Version], today: Version) -> Vec<String> {
        let (mut db, id) = db_with_history(earlier, today);
        put_in_order(&mut db);
        earlier_passwords(&db, &id)
    }

    /// A file another program wrote, and a way to open it.
    fn written(db: &Database) -> (TempDir, PathBuf) {
        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("order.kdbx");
        let key = DatabaseKey::new().with_password("pw");
        db.save(&mut fs::File::create(&path).expect("file"), key)
            .expect("written by another program");
        (tmp, path)
    }

    fn open(path: &Path) -> VaultDocument {
        crate::keepass::KeePassRepository::open(path, "pw", None).expect("open")
    }

    /// The file as another program sees it.
    fn read_raw(path: &Path) -> Database {
        let key = DatabaseKey::new().with_password("pw");
        Database::parse(&fs::read(path).expect("file"), key).expect("readable")
    }

    /// A version over the limit is gone for good, so it has to be the oldest
    /// one, whichever program wrote the file, and never the one the change
    /// replaces, whatever the clocks said. Every change opens and saves the
    /// file, as the command line does.
    #[test]
    fn a_change_archives_at_the_back_and_drops_from_the_front() {
        let (a, b) = ((2, "a"), (2, "b"));
        type Case<'a> = (&'a str, &'a [Version], Version, isize, &'a [&'a str]);
        let cases: [Case<'_>; 14] = [
            (
                "oldest first",
                &FILE_ORDERS[0],
                DAY_4,
                3,
                &["pw-3", "pw-4", "new-1"],
            ),
            (
                "newest first",
                &FILE_ORDERS[1],
                DAY_4,
                3,
                &["pw-3", "pw-4", "new-1"],
            ),
            (
                "mixed",
                &FILE_ORDERS[2],
                DAY_4,
                3,
                &["pw-3", "pw-4", "new-1"],
            ),
            (
                "newest first, room left",
                &FILE_ORDERS[1],
                DAY_4,
                5,
                &["pw-1", "pw-2", "pw-3", "pw-4", "new-1"],
            ),
            (
                "no limit",
                &FILE_ORDERS[0],
                DAY_4,
                -1,
                &["pw-1", "pw-2", "pw-3", "pw-4", "new-1"],
            ),
            ("none wanted", &FILE_ORDERS[0], DAY_4, 0, &[]),
            (
                "one second",
                &[DAY_1, a, b],
                DAY_4,
                3,
                &["b", "pw-4", "new-1"],
            ),
            ("replaced in the same second", &[a], b, 2, &["b", "new-1"]),
            (
                "one version dated ahead",
                &[DAY_1, DAY_2, AHEAD],
                DAY_4,
                3,
                &["ahead", "pw-4", "new-1"],
            ),
            (
                "it has come to the front",
                &[AHEAD, DAY_1, DAY_2],
                DAY_4,
                3,
                &["pw-2", "pw-4", "new-1"],
            ),
            (
                "all dated ahead",
                &[AHEAD, AHEAD, AHEAD],
                DAY_4,
                3,
                &["ahead", "pw-4", "new-1"],
            ),
            (
                "the replaced one dated ahead",
                &[DAY_1, DAY_2],
                AHEAD,
                2,
                &["ahead", "new-1"],
            ),
            (
                "the clock set back",
                &[DAY_2, DAY_4],
                DAY_1,
                3,
                &["pw-4", "pw-1", "new-1"],
            ),
            (
                "the replaced one without a time",
                &[DAY_1, DAY_2],
                (0, "none"),
                2,
                &["none", "new-1"],
            ),
        ];
        for (case, earlier, today, limit, left) in cases {
            let (mut db, id) = db_with_history(earlier, today);
            db.meta.history_max_items = Some(limit);
            let (_tmp, path) = written(&db);
            for password in ["new-1", "new-2"] {
                let mut doc = open(&path);
                doc.change_entry(&id, |entry| {
                    entry.password = Zeroizing::new(password.into())
                })
                .expect("change");
                doc.save_payload().save_to(&path).expect("save");
            }
            assert_eq!(earlier_passwords(&read_raw(&path), &id), left, "{case}");
        }
    }

    /// Merges up to 0.9.5 put versions in twice. A second copy must not cost
    /// the vault a version it holds only once.
    #[test]
    fn a_second_copy_of_a_version_goes_before_the_oldest_one() {
        for (earlier, left) in [
            ([DAY_1, DAY_2, DAY_3, DAY_3], ["pw-2", "pw-3", "pw-4"]),
            ([DAY_3, DAY_3, DAY_2, DAY_1], ["pw-2", "pw-3", "pw-4"]),
            ([DAY_2, DAY_2, DAY_3, DAY_3], ["pw-2", "pw-3", "pw-4"]),
            ([DAY_1, DAY_3, DAY_2, DAY_3], ["pw-2", "pw-3", "pw-4"]),
        ] {
            let (mut db, id) = db_with_history(&earlier, DAY_4);
            db.meta.history_max_items = Some(3);
            put_in_order(&mut db);
            let snapshot = snapshot_from_database(&db);
            let mut doc = VaultDocument::new(db, snapshot, "pw".into(), None);
            doc.toggle_starred(&id).expect("star");
            assert_eq!(earlier_passwords(&doc.database, &id), left, "{earlier:?}");
        }
    }

    /// The group can be gone, and nothing may have happened to the entry then.
    #[test]
    fn a_move_that_fails_archives_nothing() {
        let (mut db, id) = db_with_history(&FILE_ORDERS[0], DAY_4);
        db.meta.history_max_items = Some(3);
        let before = db.clone();
        let gone = Database::new().root().id();
        let entry_id = find_entry_id(&db, &id).expect("entry");
        let mut entry = db.entry_mut(entry_id).expect("entry");
        let moved = archive_and_move(&mut entry, gone);
        assert!(matches!(moved, Err(MutationError::GroupNotFound)));
        assert!(db == before);
    }

    /// Reading a vault puts its versions in order, and that is no change: the
    /// file stays as it is, nothing is waiting to be saved, and nothing looks
    /// as if another program had written. The next save writes the order.
    #[test]
    fn opening_a_vault_puts_its_versions_in_order_and_changes_nothing() {
        for order in FILE_ORDERS {
            let (db, id) = db_with_history(&order, DAY_4);
            let (_tmp, path) = written(&db);
            let bytes = fs::read(&path).expect("file");

            let mut doc = open(&path);
            let in_order = ["pw-1", "pw-2", "pw-3"];
            assert_eq!(
                earlier_passwords(doc.database(), &id),
                in_order,
                "{order:?}"
            );
            assert_eq!(doc.generation(), 0);
            // Refused when the file is not the one that was opened.
            assert_eq!(*doc.read_current_bytes().expect("unchanged").bytes, bytes);
            assert_eq!(fs::read(&path).expect("file"), bytes);

            // A sync that meets the same file finds nothing to write or send.
            let theirs = open(&path);
            let report = crate::keepass::merge::diff(doc.database(), theirs.database());
            assert!(report.is_clean() && !report.has_local_contribution());
            let merged = crate::keepass::merge::apply_picks(
                doc.database(),
                theirs.database(),
                &crate::keepass::merge::Resolutions::default(),
                &report,
            );
            assert!(merged.expect("merges") == *doc.database());

            // The save drops nothing, also when more is held than allowed.
            doc.database.meta.history_max_items = Some(2);
            doc.refresh_snapshot();
            doc.save_payload().save_to(&path).expect("save");
            assert_eq!(
                earlier_passwords(&read_raw(&path), &id),
                in_order,
                "{order:?} in the file"
            );
        }
    }

    /// The order FerrisPass wrote is known by where it begins: newer versions
    /// in front of older ones. Only then do the times decide.
    #[test]
    fn a_list_written_newest_first_is_turned_round() {
        let (a, b, none) = ((2, "a"), (2, "b"), (0, "none"));
        let cases: [(&str, &[Version], &[&str]); 8] = [
            (
                "one second",
                &[DAY_3, b, a, DAY_1],
                &["pw-1", "a", "b", "pw-3"],
            ),
            ("one second first", &[b, a, DAY_1], &["pw-1", "a", "b"]),
            ("one second last", &[DAY_3, b, a], &["a", "b", "pw-3"]),
            (
                "one put in front of a file in order",
                &[b, DAY_1, a, DAY_3],
                &["pw-1", "a", "b", "pw-3"],
            ),
            (
                "one dated ahead",
                &[DAY_3, AHEAD, DAY_2, DAY_1],
                &["pw-1", "pw-2", "ahead", "pw-3"],
            ),
            (
                "the newest dated ahead",
                &[AHEAD, DAY_2, DAY_1],
                &["pw-1", "pw-2", "ahead"],
            ),
            (
                "one without a time",
                &[DAY_3, none, DAY_1],
                &["pw-1", "none", "pw-3"],
            ),
            (
                "one dated ahead in front of a file in order",
                &[DAY_3, AHEAD, DAY_1, DAY_2],
                &["pw-1", "pw-2", "ahead", "pw-3"],
            ),
        ];
        for (case, earlier, in_order) in cases {
            assert_eq!(read(earlier, DAY_4), in_order, "{case}");
        }
    }

    /// The entry itself can be the one without a time, and the merge writes
    /// the epoch for that. It must not make every version look dated ahead.
    #[test]
    fn an_entry_without_a_time_does_not_keep_its_list_reversed() {
        for today in [(0, "now"), (EPOCH, "now")] {
            assert_eq!(read(&FILE_ORDERS[1], today), ["pw-1", "pw-2", "pw-3"]);
            assert_eq!(read(&FILE_ORDERS[0], today), ["pw-1", "pw-2", "pw-3"]);
        }
    }

    /// Another program puts the newest version last whatever its clock says,
    /// so a time that goes back is no reason to move anything.
    #[test]
    fn a_list_that_begins_with_older_versions_stays_as_it_is() {
        let (a, b, none) = ((2, "a"), (2, "b"), (0, "none"));
        let cases: [(&str, &[Version]); 11] = [
            ("in order", &FILE_ORDERS[0]),
            ("one second", &[DAY_1, b, a, DAY_3]),
            ("one second only", &[b, a]),
            ("a clock set back", &[DAY_1, DAY_3, DAY_2]),
            ("set back for long", &[DAY_1, DAY_4, DAY_3, DAY_2]),
            ("an old one last", &[a, b, DAY_3, DAY_1]),
            ("dated ahead", &[AHEAD, DAY_1, DAY_2, DAY_3]),
            ("two dated ahead", &[(50_000, "more"), AHEAD, DAY_1, DAY_2]),
            ("no time", &[DAY_1, none, DAY_2]),
            ("no time last", &[DAY_1, DAY_2, none]),
            ("the epoch for no time", &[DAY_1, (EPOCH, "none"), DAY_2]),
        ];
        for (case, earlier) in cases {
            let as_it_is: Vec<&str> = earlier.iter().map(|version| version.1).collect();
            assert_eq!(read(earlier, DAY_4), as_it_is, "{case}");
        }
    }

    /// Everything an earlier version holds, written by another program with
    /// the versions the wrong way round, comes out of a save as it went in.
    #[test]
    fn putting_versions_in_order_changes_nothing_in_them() {
        use keepass::db::{AutoType, AutoTypeAssociation, Color, CustomDataItem, CustomDataValue};
        use keepass::db::{Times, Value};

        let tmp = TempDir::new().expect("tempdir");
        let path = tmp.path().join("contents.kdbx");
        let mut db = Database::new();
        let former = [(); 3].map(|()| db.root_mut().add_group().id());
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        let mut history = History::default();
        for n in 1..=3_u8 {
            let at = |minute: i64| {
                Some(Times::epoch() + chrono::TimeDelta::minutes(i64::from(n) * 100 + minute))
            };
            entry.set_unprotected(fields::TITLE, format!("Title {n}"));
            entry.set_protected(fields::PASSWORD, format!("pässwörd <{n}> "));
            entry.set_protected("Hidden", format!("line\n{n}"));
            entry.set_unprotected("Shown", "");
            entry.tags = vec![format!("tag {n}"), "Zeta".into(), "alpha".into()];
            entry.times.creation = at(0);
            entry.times.last_modification = at(1);
            entry.times.last_access = at(2);
            entry.times.expiry = at(3);
            entry.times.location_changed = at(4);
            entry.times.expires = Some(n % 2 == 0);
            entry.times.usage_count = Some(usize::from(n));
            let item = CustomDataItem {
                value: Some(CustomDataValue::String(format!("value, {n}"))),
                last_modification_time: at(5),
            };
            entry.custom_data.insert(format!("Plugin {n}"), item);
            entry.autotype = Some(AutoType {
                enabled: n % 2 == 0,
                default_sequence: Some(format!("{{USERNAME}}{n}")),
                data_transfer_obfuscation: Some(true),
                associations: vec![AutoTypeAssociation {
                    window: format!("Window {n} *"),
                    sequence: "{PASSWORD}".into(),
                }],
            });
            entry.foreground_color = Some(Color { r: n, g: 2, b: 3 });
            entry.background_color = Some(Color { r: 4, g: n, b: 6 });
            entry.override_url = Some(format!("cmd://{n}"));
            entry.quality_check = Some(n % 2 == 1);
            entry.previous_parent_group = Some(former[usize::from(n) - 1]);
            let bytes = vec![n; 40];
            let data = if n % 2 == 0 {
                Value::protected(bytes)
            } else {
                Value::unprotected(bytes)
            };
            entry.add_attachment(format!("file {n}.bin"), data);
            if n == 2 {
                entry.set_icon_builtin(12);
            } else {
                entry.set_icon_custom_new(vec![0x89, b'P', b'N', b'G', n]);
            }
            history.add_entry(entry.clone());
        }
        entry.history = Some(history);
        let id = entry.id();
        let key = DatabaseKey::new().with_password("pw");
        db.save(&mut fs::File::create(&path).expect("file"), key)
            .expect("written by another program");

        // The version itself, and what only the database can tell about it:
        // its attachments by name, protection and bytes, and its picture.
        let versions = |db: &Database| {
            let entry = db.entry(id).expect("entry");
            (0..)
                .map_while(|at| entry.historical(at))
                .map(|version| {
                    let mut files: Vec<_> = version
                        .named_attachments()
                        .map(|(name, file)| (name.to_string(), file.data.clone()))
                        .collect();
                    files.sort_by(|a, b| a.0.cmp(&b.0));
                    let picture = version.custom_icon().map(|icon| icon.data.clone());
                    (Entry::clone(&version), files, picture)
                })
                .collect::<Vec<_>>()
        };
        let mut expected = versions(&read_raw(&path));
        assert_eq!(expected.len(), 3);
        assert_eq!(expected[0].1.len(), 3, "the newest one stands first");
        assert!(expected[0].2.is_some());
        open(&path).save_payload().save_to(&path).expect("save");
        expected.reverse();
        assert!(versions(open(&path).database()) == expected);
    }

    /// The passwords of the earlier versions by the numbers they are read by.
    fn passwords_by_number(doc: &VaultDocument, id: &str) -> Vec<String> {
        let versions = doc.versions(id, usize::MAX).expect("an entry").list;
        versions
            .iter()
            .map(|version| {
                doc.version_secret(id, version.number, VersionPart::Password)
                    .expect("a password")
                    .to_string()
            })
            .collect()
    }

    /// Three passwords one after the other, with a change in between that
    /// leaves the password alone.
    fn doc_with_three_passwords() -> (VaultDocument, String) {
        let (db, id) = db_with_history(&[], (1, "first-pw"));
        let snapshot = snapshot_from_database(&db);
        let mut doc = VaultDocument::new(db, snapshot, "vault-pw".into(), None);
        for password in ["second-pw", "third-pw"] {
            doc.change_entry(&id, |draft| {
                draft.password = Zeroizing::new(password.into());
            })
            .expect("update");
        }
        doc.toggle_starred(&id).expect("star");
        (doc, id)
    }

    #[test]
    fn earlier_versions_are_listed_newest_first_and_without_their_values() {
        let (doc, id) = doc_with_three_passwords();
        let versions = doc.versions(&id, usize::MAX).expect("an entry").list;
        assert_eq!(
            versions
                .iter()
                .map(|version| (version.number, version.changed_after.parts.clone()))
                .collect::<Vec<_>>(),
            [
                (0, vec![VersionPart::Star]),
                (1, vec![VersionPart::Password]),
                (2, vec![VersionPart::Password]),
            ],
            "the star left the password alone, the two edits replaced it"
        );
        assert!(versions.iter().all(|version| version.changed_at.is_some()));
        let shown = format!("{versions:?}");
        for password in ["first-pw", "second-pw", "third-pw"] {
            assert!(!shown.contains(password), "{shown}");
        }
        assert_eq!(doc.entry_times()[&id].earlier_versions, versions.len());
    }

    #[test]
    fn the_password_of_an_earlier_version_is_read_by_its_number() {
        let (doc, id) = doc_with_three_passwords();
        let read = |number| {
            doc.version_secret(&id, number, VersionPart::Password)
                .map(|password| password.to_string())
        };
        assert_eq!(read(0).as_deref(), Some("third-pw"), "before the star");
        assert_eq!(read(1).as_deref(), Some("second-pw"));
        assert_eq!(read(2).as_deref(), Some("first-pw"));
        assert_eq!(read(3), None);
        assert_eq!(doc.version_secret("nobody", 0, VersionPart::Password), None);
        assert_eq!(doc.versions("nobody", 1), None);
    }

    /// The first one listed is the one the last change replaced, whichever
    /// program wrote the file and whatever a clock said then: the list goes by
    /// the same order as the limit that drops the oldest.
    #[test]
    fn the_version_replaced_last_is_listed_first_in_every_file() {
        for order in FILE_ORDERS {
            let (db, id) = db_with_history(&order, DAY_4);
            let (_tmp, path) = written(&db);
            let mut doc = open(&path);
            let listed = ["pw-3", "pw-2", "pw-1"];
            assert_eq!(passwords_by_number(&doc, &id), listed, "{order:?}");
            doc.toggle_starred(&id).expect("star");
            let listed = ["pw-4", "pw-3", "pw-2", "pw-1"];
            assert_eq!(passwords_by_number(&doc, &id), listed, "{order:?}");
        }
        let (db, id) = db_with_history(&[DAY_1, AHEAD, DAY_2], DAY_4);
        let (_tmp, path) = written(&db);
        assert_eq!(
            passwords_by_number(&open(&path), &id),
            ["pw-2", "ahead", "pw-1"],
            "a clock that was ahead once"
        );
        let days = [(1, "old"), (2, "old"), (3, "new")];
        let (db, id) = db_with_history(&days, (4, "new"));
        let (_tmp, path) = written(&db);
        assert_eq!(
            open(&path)
                .versions(&id, usize::MAX)
                .expect("an entry")
                .list
                .iter()
                .map(|version| version.changed_after.parts.contains(&VersionPart::Password))
                .collect::<Vec<_>>(),
            [false, true, false],
            "the change of day 3 replaced the password of day 2"
        );
    }

    #[test]
    fn a_date_of_expiry_counts_only_when_the_entry_is_set_to_expire() {
        let mut db = Database::new();
        let at = chrono::NaiveDate::from_ymd_opt(2027, 3, 31)
            .and_then(|day| day.and_hms_opt(12, 0, 0))
            .expect("a date");
        let mut ids = Vec::new();
        for expires in [Some(true), Some(false), None] {
            let mut root = db.root_mut();
            let mut entry = root.add_entry();
            entry.times.expiry = Some(at);
            entry.times.expires = expires;
            ids.push(entry.id().to_string());
        }
        let snapshot = snapshot_from_database(&db);
        let doc = VaultDocument::new(db, snapshot, "pw".into(), None);
        let times = doc.entry_times();
        assert_eq!(times[&ids[0]].expires_at, Some(at.and_utc()));
        assert_eq!(times[&ids[1]].expires_at, None);
        assert_eq!(times[&ids[2]].expires_at, None);
    }
}
