use crate::{
    custom_icon::CustomIcons,
    domain::{ByName, CustomField, Favicon, Strength, VaultEntry, VaultGroup, VaultSnapshot},
    keepass::{VaultDocument, limits},
};
use chrono::{NaiveDateTime, Utc};
use keepass::{
    Database, DatabaseKey,
    db::{DatabaseOpenError, Entry, EntryId, EntryRef, GroupId, GroupRef, Icon, Value, fields},
    error::DatabaseKeyError,
};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use uuid::Uuid;

/// The title an entry without one gets in the snapshot. A window that words
/// it in its own language compares with this.
pub(crate) const UNTITLED: &str = "Untitled";

/// The six KeePass-standard string fields. Anything stored on `Entry.fields`
/// outside this set is surfaced as a custom field - that's the same line
/// KeePassXC draws between "main attributes" and "Additional attributes".
pub(crate) const STANDARD_FIELDS: &[&str] = &[
    fields::TITLE,
    fields::USERNAME,
    fields::PASSWORD,
    fields::URL,
    fields::NOTES,
    fields::OTP,
];
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct KeePassRepository;

/// The endings KeePass programs give the key files they make. Any file can be
/// one, but only these say so.
const KEY_FILE_ENDINGS: [&str; 2] = ["keyx", "key"];

/// Whether the name of `file` says that it is a key file.
pub fn is_called_a_key_file(file: &Path) -> bool {
    let ending = file.extension().unwrap_or_default();
    KEY_FILE_ENDINGS
        .iter()
        .any(|known| ending.eq_ignore_ascii_case(known))
}

impl KeePassRepository {
    pub fn open_with_password(
        path: impl AsRef<Path>,
        password: &str,
    ) -> Result<VaultDocument, DatabaseOpenError> {
        Self::open(path, password, None)
    }

    /// Opens the vault at `path`. A `password` handed over by value is dropped
    /// as soon as it is hashed: the key derivation after that can take
    /// seconds, cannot be stopped and needs the hash alone.
    pub fn open(
        path: impl AsRef<Path>,
        password: impl AsRef<str>,
        keyfile: Option<&Path>,
    ) -> Result<VaultDocument, DatabaseOpenError> {
        let storage_path = fs::canonicalize(path.as_ref())?;
        let bytes = read_database_bytes(&storage_path)?;
        let revision = crate::keepass::document::DiskRevision::from_bytes(&bytes);
        let mut key = DatabaseKey::new();
        let without_password = password.as_ref().is_empty();
        if !without_password {
            key = key.with_password(password.as_ref());
        }
        drop(password);
        if let Some(keyfile_path) = keyfile {
            key = with_key_file(key, keyfile_path).map_err(DatabaseKeyError::Io)?;
        }

        let database_key = key.clone();
        let database = parse_database_bytes(&bytes, key)?;
        let mut icons = CustomIcons::default();
        let snapshot = snapshot_with_icons(&database, &mut icons);

        Ok(VaultDocument::new_with_storage(
            database,
            snapshot,
            keyfile.map(PathBuf::from),
            database_key,
            storage_path,
            revision,
        )
        .opened_without_password(without_password)
        .with_icons(icons))
    }

    /// Decrypt a kdbx blob held entirely in memory. Used by the sync flow
    /// when we get conflict bytes from SharePoint and need to diff them
    /// against the in-memory local database - no temp file required.
    pub fn open_bytes(
        bytes: &[u8],
        password: &str,
        keyfile: Option<&Path>,
    ) -> Result<VaultDocument, DatabaseOpenError> {
        let mut key = DatabaseKey::new();
        if !password.is_empty() {
            key = key.with_password(password);
        }
        if let Some(keyfile_path) = keyfile {
            key = with_key_file(key, keyfile_path).map_err(DatabaseKeyError::Io)?;
        }
        let database_key = key.clone();
        let database = parse_database_bytes(bytes, key)?;
        let mut icons = CustomIcons::default();
        let snapshot = snapshot_with_icons(&database, &mut icons);
        Ok(VaultDocument::new_with_key(
            database,
            snapshot,
            keyfile.map(PathBuf::from),
            database_key,
        )
        .opened_without_password(password.is_empty())
        .with_icons(icons))
    }

    /// The Argon2 cost the user still has to confirm before this vault can
    /// open, read from the header alone - no password, no KDF. The unlock
    /// screen asks this when a vault is picked, so the question comes before
    /// the password rather than after a failed attempt. Anything unreadable
    /// is `None`: the real open reports it properly.
    pub fn pending_kdf_confirmation(path: &Path) -> Option<crate::keepass::limits::KdfCost> {
        // The outer header is a few hundred bytes; 1 MiB leaves room for
        // large public custom data without reading a whole vault.
        const HEADER_READ_LIMIT: u64 = 1024 * 1024;
        let mut header = Vec::new();
        File::open(path)
            .ok()?
            .take(HEADER_READ_LIMIT)
            .read_to_end(&mut header)
            .ok()?;
        let error = crate::keepass::limits::validate_kdbx_resources(&header).err()?;
        crate::keepass::limits::confirmation_required(&DatabaseOpenError::Io(error))
    }

    /// Resolve a sibling key file path next to the database file (e.g. `Personal.kdbx` →
    /// `Personal.keyx`). Returns the path only if such a file exists, and a folder is
    /// none: a document of Keynote can be one that is called `Personal.key`. Used as a
    /// courtesy suggestion in the unlock screen; the real choice is on the user.
    pub fn suggested_keyfile(database: &Path) -> Option<PathBuf> {
        for ext in KEY_FILE_ENDINGS {
            let candidate = database.with_extension(ext);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
}

/// `key` with the key file at `path`.
///
/// Whatever stands there, this comes to an end: a folder, a pipe and a device are
/// refused, and so is a file of more than [`limits::MAX_KEY_FILE_BYTES`]. An
/// ending says little about what a file is, and one that lies beside a vault is
/// taken without a question.
pub(crate) fn with_key_file(key: DatabaseKey, path: &Path) -> io::Result<DatabaseKey> {
    let refused = |why: &'static str| io::Error::new(ErrorKind::InvalidInput, why);
    let mut file = File::options();
    file.read(true);
    // Opening a pipe waits for somebody who writes into it. For a file this
    // changes nothing.
    #[cfg(unix)]
    file.custom_flags(libc::O_NONBLOCK);
    let file = file.open(path)?;
    let found = file.metadata()?;
    if !found.is_file() {
        return Err(refused("the key file is no file"));
    }
    let too_large = || refused("the key file is too large");
    if found.len() > limits::MAX_KEY_FILE_BYTES {
        return Err(too_large());
    }
    // It can grow while it is read, and half of a file would be another key.
    let mut file = file.take(limits::MAX_KEY_FILE_BYTES + 1);
    let key = key.with_keyfile(&mut file)?;
    if file.limit() == 0 {
        return Err(too_large());
    }
    Ok(key)
}

/// One Argon2 run at a time, process-wide. Each run may allocate up to the
/// 1 GiB memory cap, and unlocks, sync merges and superseded merges all end
/// up here on background threads; a run cannot be cancelled once started,
/// so without this several could hold a gigabyte each at once. Waiting
/// behind another unlock is the cheaper failure.
static KDF_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Why a file did not open, without anything from inside it: the library's own
/// words can quote the text it stumbled over.
pub(crate) fn open_error_text(error: &DatabaseOpenError) -> String {
    match error {
        DatabaseOpenError::Format(_) | DatabaseOpenError::Cryptography(_) => {
            "the vault file is damaged".to_string()
        }
        _ => error.to_string(),
    }
}

pub(crate) fn parse_database_bytes(
    bytes: &[u8],
    key: DatabaseKey,
) -> Result<Database, DatabaseOpenError> {
    crate::keepass::limits::validate_kdbx_resources(bytes)?;
    let _gate = KDF_GATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut database = Database::parse(bytes, key)?;
    // Every file the app reads comes through here, its own and the one a sync
    // fetched. The file itself stays as it is until something is saved.
    super::history::put_in_order(&mut database);
    Ok(database)
}

fn read_database_bytes(path: &Path) -> Result<Vec<u8>, DatabaseOpenError> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    crate::keepass::limits::validate_kdbx_size(size)?;

    let capacity = usize::try_from(size).map_err(|_| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "database is too large")
    })?;
    let mut bytes = Vec::with_capacity(capacity);
    file.take(crate::keepass::limits::MAX_KDBX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    crate::keepass::limits::validate_kdbx_resources(&bytes)?;
    Ok(bytes)
}

/// The snapshot of `database` on its own, for the tests. The app's documents
/// keep their decoded icons and call [`snapshot_with_icons`].
#[cfg(test)]
pub(crate) fn snapshot_from_database(database: &Database) -> VaultSnapshot {
    snapshot_with_icons(database, &mut CustomIcons::default())
}

/// The snapshot of `database`, with every custom icon taken from `icons`,
/// which decodes the ones it has not seen.
pub(crate) fn snapshot_with_icons(database: &Database, icons: &mut CustomIcons) -> VaultSnapshot {
    icons.rebuild(|icons| build_snapshot(database, icons))
}

fn build_snapshot(database: &Database, icons: &mut CustomIcons) -> VaultSnapshot {
    let root = database.root();
    let recycle_bin_id = database.recycle_bin().map(|g| g.id().to_string());
    let context = SnapshotContext {
        now: Utc::now().naive_utc(),
        recycle_bin_id: recycle_bin_id.as_deref(),
    };
    let mut snap = VaultSnapshot::new(group_from_ref(
        &root,
        &mut Vec::new(),
        &context,
        Inherited {
            // KeePass semantics: the root inherits "enabled" unless set.
            auto_type: true,
            in_recycle_bin: false,
        },
        icons,
    ));
    snap.recycle_bin_id = recycle_bin_id;
    snap
}

/// The two values that stay fixed for one snapshot traversal. Passing them as
/// a pair keeps the arguments of `group_from_ref` few while the inherited
/// state grows.
struct SnapshotContext<'a> {
    now: NaiveDateTime,
    recycle_bin_id: Option<&'a str>,
}

/// State a group hands down to its children. Both fields are inherited, and
/// both have bitten us when they were not: auto-type is KeePass tri-state, and
/// deleting a group moves an entire subtree into the bin.
#[derive(Clone, Copy)]
struct Inherited {
    auto_type: bool,
    in_recycle_bin: bool,
}

/// Walk every group in `database` and return the one whose stringified id
/// matches `id_string`. O(N) over groups; fine for N ≤ a few hundred. Used
/// when round-tripping a domain `String` id back into keepass-rs's typed
/// `GroupId` (`from_uuid` is `pub(crate)` upstream so we can't construct
/// directly).
pub(crate) fn find_group_id(database: &Database, id_string: &str) -> Option<GroupId> {
    let id = Uuid::parse_str(id_string).ok()?;
    let mut ids = database.iter_all_groups().map(|group| group.id());
    ids.find(|known| known.uuid() == id)
}

pub(crate) fn find_entry_id(database: &Database, id_string: &str) -> Option<EntryId> {
    let id = EntryId::from_uuid(Uuid::parse_str(id_string).ok()?);
    database.entry(id).map(|entry| entry.id())
}

fn group_from_ref(
    group: &GroupRef<'_>,
    parent_path: &mut Vec<Arc<str>>,
    context: &SnapshotContext<'_>,
    inherited: Inherited,
    icons: &mut CustomIcons,
) -> VaultGroup {
    let name = non_empty(&group.name, "Root");
    parent_path.push(name.as_str().into());

    let group_id_str = group.id().to_string();
    // Inherited, not recomputed per group: KeePass deletes a group by moving
    // the subtree under the bin, so only the moved group's id matches the bin's
    // child. Everything below it is deleted too.
    let in_bin = inherited.in_recycle_bin
        || context
            .recycle_bin_id
            .is_some_and(|bin| bin == group_id_str);

    // KeePass group `EnableAutoType` is tri-state: unset inherits the
    // parent's effective value, an explicit value overrides it, so a
    // child group's explicit `true` re-enables auto-type under a parent
    // that disabled it, exactly like KeePass 2.x.
    let auto_type = group.enable_autotype.unwrap_or(inherited.auto_type);
    let child_state = Inherited {
        auto_type,
        in_recycle_bin: in_bin,
    };

    let mut groups = group
        .groups()
        .map(|child| group_from_ref(&child, parent_path, context, child_state, icons))
        .collect::<Vec<_>>();
    groups.sort_by_cached_key(|child| ByName::of(&child.name));

    // Without the first group, which every entry is in.
    let group_path: Arc<[Arc<str>]> = parent_path[1..].into();
    let mut entries = group
        .entries()
        .map(|entry| entry_from_ref(&entry, &group_path, context.now, in_bin, auto_type, icons))
        .collect::<Vec<_>>();
    entries.sort_by_cached_key(|entry| ByName::of(&entry.title));

    parent_path.pop();

    let is_expanded = group.is_expanded;
    // Same custom-icon handling as entries. Built-in icon ids fall through
    // to `None` and the sidebar uses its default.
    let icon = group
        .custom_icon()
        .and_then(|custom| icons.image(custom.id().uuid(), &custom.data));
    VaultGroup {
        id: group_id_str,
        name,
        groups,
        entries,
        is_expanded,
        icon,
        in_recycle_bin: in_bin,
    }
}

pub(crate) fn entry_from_ref(
    entry: &EntryRef<'_>,
    group_path: &Arc<[Arc<str>]>,
    now: NaiveDateTime,
    in_recycle_bin: bool,
    group_auto_type: bool,
    icons: &mut CustomIcons,
) -> VaultEntry {
    let title = non_empty(entry.get_title().unwrap_or_default(), UNTITLED);
    let username = entry.get_username().unwrap_or_default().to_string();
    let url = entry.get_url().unwrap_or_default().to_string();
    let notes = entry.get("Notes").unwrap_or_default().to_string();
    let password = entry.get_password().unwrap_or_default();
    let has_password = !password.is_empty();
    let password_length = password.chars().count();
    let has_otp = entry
        .get_raw_otp_value()
        .is_some_and(|otp| !otp.trim().is_empty());

    let updated = entry
        .times
        .last_modification
        .map(|stamp| relative_time(now, stamp));

    let hash = stable_hash(&title);

    let tags = entry.tags.clone();
    // Favorites are surfaced as a tag so the state round-trips through
    // any KeePass client. Recognised case-insensitively so vaults that
    // already use "favorite" / "Favorites" / etc. just work; canonical
    // casing on write lives in `keepass::document::FAVORITE_TAG`.
    let starred = tags.iter().any(|tag| crate::keepass::is_star(tag));
    let strength = if has_password {
        Strength::from_password_length(password_length)
    } else {
        Strength::Weak
    };
    let mut favicon = synthesize_favicon(&title, &url, hash);
    if let Some(custom) = entry.custom_icon() {
        favicon.has_custom_icon = true;
        favicon.image = icons.image(custom.id().uuid(), &custom.data);
    }

    let custom_fields = collect_custom_fields(&entry.fields);

    // KeePass semantics: absent AutoType settings mean "enabled, no
    // associations", and the inherited group flag combines with the
    // entry-level one - an explicit `false` on either side disables. The
    // association window patterns are user-authored and feed the
    // trustworthy hotkey match signal in `autotype::matcher`.
    let (entry_auto_type, auto_type_windows) = match &entry.autotype {
        Some(autotype) => (
            autotype.enabled,
            autotype
                .associations
                .iter()
                .map(|association| association.window.clone())
                .collect(),
        ),
        None => (true, Vec::new()),
    };
    let auto_type_enabled = group_auto_type && entry_auto_type;

    VaultEntry {
        id: entry.id().to_string(),
        title,
        username,
        url,
        notes,
        has_password,
        password_length,
        has_otp,
        updated,
        tags,
        starred,
        favicon,
        strength,
        group_path: group_path.clone(),
        in_recycle_bin,
        auto_type_enabled,
        auto_type_windows,
        standard_icon: standard_icon(entry),
        has_files: entry.named_attachments().next().is_some(),
        custom_fields,
    }
}

/// The number of the standard icon an entry has, if it has one.
pub(crate) fn standard_icon(entry: &Entry) -> Option<usize> {
    match entry.icon() {
        Some(Icon::BuiltIn(number)) => Some(*number),
        _ => None,
    }
}

/// Snapshot all non-standard string fields off the entry, sorted by name
/// for stable rendering - KeePass's XML doesn't pin field order, so we
/// can't trust whatever order the parser hands us. [`crate::domain::field`]
/// finds one by this order.
pub(crate) fn collect_custom_fields(fields: &HashMap<String, Value<String>>) -> Vec<CustomField> {
    let mut fields: Vec<_> = fields
        .iter()
        .filter(|(k, _)| !STANDARD_FIELDS.contains(&k.as_str()))
        .collect();
    fields.sort_by_cached_key(|(k, _)| ByName::exactly(k));
    let field = |(k, v): (&String, &Value<String>)| CustomField {
        key: k.clone(),
        value: v.get().clone(),
        protected: v.is_protected(),
    };
    fields.into_iter().map(field).collect()
}

fn synthesize_favicon(title: &str, url: &str, hash: u64) -> Favicon {
    let source = if !title.is_empty() { title } else { url };
    let letter = source
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "·".to_string());

    Favicon {
        letter,
        palette_index: (hash % FAVICON_PALETTE_SIZE) as u8,
        image: None,
        has_custom_icon: false,
    }
}

const FAVICON_PALETTE_SIZE: u64 = 12;

fn stable_hash<T: Hash + ?Sized>(value: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn relative_time(now: NaiveDateTime, then: NaiveDateTime) -> String {
    if then > now {
        return "moments ago".to_string();
    }
    let delta = now - then;
    let seconds = delta.num_seconds().max(0);
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    let weeks = days / 7;
    let months = days / 30;
    let years = days / 365;

    match (years, months, weeks, days, hours, minutes) {
        (y, _, _, _, _, _) if y >= 1 => plural(y, "year"),
        (_, m, _, _, _, _) if m >= 1 => plural(m, "month"),
        (_, _, w, _, _, _) if w >= 1 => plural(w, "week"),
        (_, _, _, d, _, _) if d >= 1 => plural(d, "day"),
        (_, _, _, _, h, _) if h >= 1 => plural(h, "hour"),
        (_, _, _, _, _, m) if m >= 1 => plural(m, "minute"),
        _ => "moments ago".to_string(),
    }
}

fn plural(count: i64, unit: &str) -> String {
    if count == 1 {
        format!("1 {unit} ago")
    } else {
        format!("{count} {unit}s ago")
    }
}

fn non_empty(value: &str, fallback: &str) -> String {
    if value.trim().is_empty() {
        fallback.to_string()
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;
    use tempfile::TempDir;

    #[test]
    fn oversized_database_is_rejected_before_reading() {
        let temp = TempDir::new().expect("tempdir");
        let path = temp.path().join("oversized.kdbx");
        File::create(&path)
            .expect("create sparse database")
            .set_len(crate::keepass::limits::MAX_KDBX_BYTES + 1)
            .expect("set sparse database length");

        let result = KeePassRepository::open_with_password(&path, "password");
        assert!(matches!(
            result,
            Err(DatabaseOpenError::Io(error)) if error.kind() == ErrorKind::InvalidData
        ));
    }

    /// Any file can be a key file, and one can lie beside a vault that nobody
    /// has looked at. Whatever it is, reading it comes to an end.
    #[test]
    fn only_a_file_that_ends_is_a_key_file() {
        let folder = TempDir::new().expect("tempdir");
        let at = |name: &str| folder.path().join(name);
        fs::write(at("Haus.key"), [7; 32]).expect("write the key file");
        std::os::unix::fs::symlink(at("Haus.key"), at("Link.key")).expect("a link");
        fs::create_dir(at("Vortrag.key")).expect("a folder");
        let made = std::process::Command::new("mkfifo")
            .arg(at("Rohr.key"))
            .status();
        assert!(made.expect("mkfifo runs").success());
        for (name, size) in [("Film.key", 1), ("Kurz.key", 0)] {
            let file = File::create(at(name)).expect("create sparse file");
            file.set_len(limits::MAX_KEY_FILE_BYTES + size)
                .expect("set the length");
        }
        // In a thread, so that this fails if one of them does not come back.
        let reads = |path: PathBuf| {
            let (says, hears) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = says.send(with_key_file(DatabaseKey::new(), &path).is_ok());
            });
            let read = hears.recv_timeout(std::time::Duration::from_secs(20));
            read.expect("it comes to an end")
        };
        for (path, is_one) in [
            (at("Haus.key"), true),
            (at("Link.key"), true),
            (at("Kurz.key"), true),
            (at("Film.key"), false),
            (at("Vortrag.key"), false),
            (at("Rohr.key"), false),
            (at("gone.key"), false),
            (PathBuf::from("/dev/null"), false),
        ] {
            assert_eq!(reads(path.clone()), is_one, "{}", path.display());
        }
    }

    /// A document of Keynote is often a folder, and its name ends like that of a
    /// key file.
    #[test]
    fn a_folder_beside_the_vault_is_not_its_key_file() {
        let folder = TempDir::new().expect("tempdir");
        let vault = folder.path().join("Personal.kdbx");
        let suggested = || KeePassRepository::suggested_keyfile(&vault);
        fs::create_dir(vault.with_extension("keyx")).expect("a folder");
        assert_eq!(suggested(), None);
        let key_file = vault.with_extension("key");
        fs::write(&key_file, [7; 32]).expect("write the key file");
        assert_eq!(suggested(), Some(key_file));
    }

    /// Says when it is dropped.
    struct Password(std::sync::mpsc::Sender<()>);

    impl AsRef<str> for Password {
        fn as_ref(&self) -> &str {
            "pw"
        }
    }

    impl Drop for Password {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    /// The key derivation can take a minute and cannot be stopped, so the
    /// password is not there while it runs.
    #[test]
    fn the_password_is_gone_before_the_key_derivation() {
        let folder = TempDir::new().expect("tempdir");
        let path = folder.path().join("vault.kdbx");
        let mut config = keepass::config::DatabaseConfig::default();
        config.kdf_config = keepass::config::KdfConfig::Aes { rounds: 1_000 };
        let mut file = File::create(&path).expect("create the vault");
        Database::with_config(config)
            .save(&mut file, DatabaseKey::new().with_password("pw"))
            .expect("write the vault");

        let (dropped, gone) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            // Nothing is derived while the test holds this.
            let gate = KDF_GATE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let open = scope.spawn(|| KeePassRepository::open(&path, Password(dropped), None));
            let gone = gone.recv_timeout(std::time::Duration::from_secs(5));
            let open_was_waiting = !open.is_finished();
            drop(gate);
            assert!(open.join().expect("the open").is_ok());
            assert!(open_was_waiting, "the test needs the derivation held");
            assert!(gone.is_ok(), "the password waited for the derivation");
        });
    }

    /// Adds a titled entry. The entry borrow ends when this returns, so the
    /// caller keeps using the group without scoping every single entry.
    fn add_titled_entry(group: &mut keepass::db::GroupMut<'_>, title: &str) {
        group.add_entry().set_unprotected(fields::TITLE, title);
    }

    #[test]
    fn group_auto_type_tristate_inherits_and_child_override_wins() {
        let mut db = Database::new();
        {
            let mut root = db.root_mut();
            add_titled_entry(&mut root, "RootEntry");

            let mut disabled = root.add_group();
            disabled.name = "Disabled".to_string();
            disabled.enable_autotype = Some(false);
            add_titled_entry(&mut disabled, "DisabledEntry");

            {
                let mut reenabled = disabled.add_group();
                reenabled.name = "Reenabled".to_string();
                reenabled.enable_autotype = Some(true);
                add_titled_entry(&mut reenabled, "ReenabledEntry");
            }

            let mut inherits = disabled.add_group();
            inherits.name = "Inherits".to_string();
            add_titled_entry(&mut inherits, "InheritsEntry");
        }

        let snapshot = snapshot_from_database(&db);
        let enabled_by_title: std::collections::HashMap<String, bool> = snapshot
            .entries_recursive()
            .into_iter()
            .map(|entry| (entry.title.clone(), entry.auto_type_enabled))
            .collect();

        // Root default: enabled.
        assert_eq!(enabled_by_title.get("RootEntry"), Some(&true));
        // Explicit false disables contained entries…
        assert_eq!(enabled_by_title.get("DisabledEntry"), Some(&false));
        // …and inherits into unset children…
        assert_eq!(enabled_by_title.get("InheritsEntry"), Some(&false));
        // …but a child's explicit true overrides the parent's false.
        assert_eq!(enabled_by_title.get("ReenabledEntry"), Some(&true));
    }

    /// Folders, entries, own fields and tags stand as in Finder.
    #[test]
    fn names_with_numbers_are_counted_and_not_spelled() {
        let mut db = Database::new();
        {
            let mut root = db.root_mut();
            for number in [10, 2, 1, 11] {
                root.add_group().name = format!("Harbor Street {number}");
                let mut entry = root.add_entry();
                entry.set_unprotected(fields::TITLE, format!("Router {number}"));
                entry.tags = vec![format!("floor {number}")];
                for number in [10, 2, 1, 11] {
                    entry.set_unprotected(format!("Port {number}"), "open");
                }
            }
        }
        let snapshot = snapshot_from_database(&db);
        let counted = |name: &str| [1, 2, 10, 11].map(|number| format!("{name} {number}"));
        let folders = snapshot.root.groups.iter().map(|folder| &*folder.name);
        assert!(folders.eq(counted("Harbor Street")));
        let entries = &snapshot.root.entries;
        assert!(
            entries
                .iter()
                .map(|entry| &*entry.title)
                .eq(counted("Router"))
        );
        let fields = entries[0].custom_fields.iter().map(|field| &*field.key);
        assert!(fields.eq(counted("Port")));
        assert!(
            snapshot
                .tags
                .iter()
                .map(|tag| &*tag.label)
                .eq(counted("floor"))
        );
    }

    #[test]
    fn a_snapshot_says_which_icon_an_entry_has_and_that_it_has_files() {
        let mut db = Database::new();
        {
            let mut root = db.root_mut();
            add_titled_entry(&mut root, "Plain");
            let mut card = root.add_entry();
            card.set_unprotected(fields::TITLE, "Card");
            card.set_icon_builtin(37);
            let mut contract = root.add_entry();
            contract.set_unprotected(fields::TITLE, "Contract");
            contract.add_attachment("Contract.pdf", Value::Unprotected(b"a page".to_vec()));
        }
        let snapshot = snapshot_from_database(&db);
        let said = |title: &str| {
            let entries = snapshot.entries_recursive().into_iter();
            let mut entries = entries.filter(|entry| entry.title == title);
            let entry = entries.next().expect("an entry");
            (entry.standard_icon, entry.has_files)
        };
        assert_eq!(said("Card"), (Some(37), false));
        assert!(said("Contract").1);
        assert!(!said("Plain").1);
        assert_ne!(said("Plain").0, Some(37));
    }

    #[test]
    fn favicon_letter_is_first_alpha() {
        let fav = synthesize_favicon("Figma", "", 0);
        assert_eq!(fav.letter, "F");
    }

    #[test]
    fn favicon_letter_falls_back_to_url() {
        let fav = synthesize_favicon("", "github.com", 0);
        assert_eq!(fav.letter, "G");
    }

    #[test]
    fn favicon_palette_index_within_bounds() {
        for hash in 0..200u64 {
            let fav = synthesize_favicon("Sample", "", hash);
            assert!((fav.palette_index as u64) < FAVICON_PALETTE_SIZE);
        }
    }

    #[test]
    fn relative_time_formats_recent() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 4, 27)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let then = now - chrono::Duration::minutes(5);
        assert_eq!(relative_time(now, then), "5 minutes ago");
    }

    #[test]
    fn relative_time_formats_weeks() {
        let now = chrono::NaiveDate::from_ymd_opt(2026, 4, 27)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let then = now - chrono::Duration::days(15);
        assert_eq!(relative_time(now, then), "2 weeks ago");
    }
}
