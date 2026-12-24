use crate::{
    domain::{CustomField, Favicon, FaviconImage, Strength, VaultEntry, VaultGroup, VaultSnapshot},
    keepass::VaultDocument,
};
use chrono::{NaiveDateTime, Utc};
use gpui::{Image, ImageFormat};
use image::{AnimationDecoder as _, codecs::gif::GifDecoder};
use keepass::{
    Database, DatabaseKey,
    db::{
        CustomIconId, CustomIconRef, DatabaseOpenError, EntryId, EntryRef, GroupId, GroupRef,
        fields,
    },
};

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
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use uuid::Uuid;

pub struct KeePassRepository;

impl KeePassRepository {
    pub fn open_with_password(
        path: impl AsRef<Path>,
        password: &str,
    ) -> Result<VaultDocument, DatabaseOpenError> {
        Self::open(path, password, None)
    }

    pub fn open(
        path: impl AsRef<Path>,
        password: &str,
        keyfile: Option<&Path>,
    ) -> Result<VaultDocument, DatabaseOpenError> {
        let storage_path = fs::canonicalize(path.as_ref())?;
        let bytes = read_database_bytes(&storage_path)?;
        let revision = crate::keepass::document::DiskRevision::from_bytes(&bytes);
        let mut key = DatabaseKey::new();
        if !password.is_empty() {
            key = key.with_password(password);
        }
        if let Some(keyfile_path) = keyfile {
            let mut keyfile = File::open(keyfile_path)?;
            key = key.with_keyfile(&mut keyfile)?;
        }

        let database_key = key.clone();
        let database = parse_database_bytes(&bytes, key)?;
        let snapshot = snapshot_from_database(&database);

        Ok(VaultDocument::new_with_storage(
            database,
            snapshot,
            keyfile.map(PathBuf::from),
            database_key,
            storage_path,
            revision,
        ))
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
            let mut keyfile = File::open(keyfile_path)?;
            key = key.with_keyfile(&mut keyfile)?;
        }
        let database_key = key.clone();
        let database = parse_database_bytes(bytes, key)?;
        let snapshot = snapshot_from_database(&database);
        Ok(VaultDocument::new_with_key(
            database,
            snapshot,
            keyfile.map(PathBuf::from),
            database_key,
        ))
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
    /// `Personal.keyx`). Returns the path only if such a file exists. Used as a courtesy
    /// suggestion in the unlock screen; the real choice is on the user.
    pub fn suggested_keyfile(database: &Path) -> Option<PathBuf> {
        for ext in ["keyx", "key"] {
            let candidate = database.with_extension(ext);
            if candidate.exists() {
                return Some(candidate);
            }
        }
        None
    }
}

/// One Argon2 run at a time, process-wide. Each run may allocate up to the
/// 1 GiB memory cap, and unlocks, sync merges and superseded merges all end
/// up here on background threads; a run cannot be cancelled once started,
/// so without this several could hold a gigabyte each at once. Waiting
/// behind another unlock is the cheaper failure.
static KDF_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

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

pub(crate) fn snapshot_from_database(database: &Database) -> VaultSnapshot {
    let root = database.root();
    let recycle_bin_id = database.recycle_bin().map(|g| g.id().to_string());
    let mut context = SnapshotContext {
        now: Utc::now().naive_utc(),
        recycle_bin_id: recycle_bin_id.as_deref(),
        icons: Icons::default(),
    };
    let mut snap = VaultSnapshot::new(group_from_ref(
        &root,
        &mut Vec::new(),
        &mut context,
        Inherited {
            // KeePass semantics: the root inherits "enabled" unless set.
            auto_type: true,
            in_recycle_bin: false,
        },
    ));
    snap.recycle_bin_id = recycle_bin_id;
    snap
}

/// What one snapshot traversal has in common. Passing it as one keeps
/// `group_from_ref` at four arguments while the inherited state grows.
struct SnapshotContext<'a> {
    now: NaiveDateTime,
    recycle_bin_id: Option<&'a str>,
    icons: Icons,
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
    context: &mut SnapshotContext<'_>,
    inherited: Inherited,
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
        .map(|child| group_from_ref(&child, parent_path, context, child_state))
        .collect::<Vec<_>>();
    groups.sort_by_key(|child| child.name.to_lowercase());

    // Without the first group, which every entry is in.
    let group_path: Arc<[Arc<str>]> = parent_path[1..].into();
    let mut entries = group
        .entries()
        .map(|entry| entry_from_ref(&entry, &group_path, context, in_bin, auto_type))
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry.title.to_lowercase());

    parent_path.pop();

    let is_expanded = group.is_expanded;
    // Same custom-icon handling as entries: if the group has
    // `Icon::Custom(_)`, decode the bytes once at snapshot time and
    // hand the renderer a ready-to-go `gpui::Image`. Built-in icon
    // ids fall through to `None` and the sidebar uses its default.
    let icon = group
        .custom_icon()
        .and_then(|custom| context.icons.image(&custom));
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

fn entry_from_ref(
    entry: &EntryRef<'_>,
    group_path: &Arc<[Arc<str>]>,
    context: &mut SnapshotContext<'_>,
    in_recycle_bin: bool,
    group_auto_type: bool,
) -> VaultEntry {
    let title = non_empty(entry.get_title().unwrap_or_default(), "Untitled");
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
        .map(|stamp| relative_time(context.now, stamp));

    let hash = stable_hash(&title);

    let tags = entry.tags.clone();
    // Favorites are surfaced as a tag so the state round-trips through
    // any KeePass client. Recognised case-insensitively so vaults that
    // already use "favorite" / "Favorites" / etc. just work; canonical
    // casing on write lives in `keepass::document::FAVORITE_TAG`.
    let starred = tags
        .iter()
        .any(|t| t.eq_ignore_ascii_case(crate::keepass::document::FAVORITE_TAG));
    let strength = if has_password {
        Strength::from_password_length(password_length)
    } else {
        Strength::Weak
    };
    let mut favicon = synthesize_favicon(&title, &url, hash);
    if let Some(custom) = entry.custom_icon()
        && let Some(image) = context.icons.image(&custom)
    {
        favicon.image = Some(image);
    }

    let custom_fields = collect_custom_fields(entry);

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
        custom_fields,
    }
}

/// Snapshot all non-standard string fields off the entry, sorted by key
/// for stable rendering - KeePass's XML doesn't pin field order, so we
/// can't trust whatever order the parser hands us.
pub(crate) fn collect_custom_fields(entry: &EntryRef<'_>) -> Vec<CustomField> {
    let mut fields_out: Vec<CustomField> = entry
        .fields
        .iter()
        .filter(|(k, _)| !STANDARD_FIELDS.contains(&k.as_str()))
        .map(|(k, v)| CustomField {
            key: k.clone(),
            value: v.get().clone(),
            protected: v.is_protected(),
        })
        .collect();
    fields_out.sort_by(|a, b| a.key.cmp(&b.key));
    fields_out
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
    }
}

/// The custom icons of one snapshot, each made once however many entries and
/// groups show it.
struct Icons {
    made: HashMap<CustomIconId, Option<FaviconImage>>,
    /// How much all of them together may still take when they are drawn.
    pixels: u64,
}

impl Default for Icons {
    fn default() -> Self {
        Icons {
            made: HashMap::new(),
            // 512 MB, or 2,000 icons of 256 by 256. Most are smaller.
            pixels: 128 * 1024 * 1024,
        }
    }
}

impl Icons {
    fn image(&mut self, icon: &CustomIconRef<'_>) -> Option<FaviconImage> {
        let pixels = &mut self.pixels;
        let made = self.made.entry(icon.id()).or_insert_with(|| {
            let (image, takes) = favicon_image_from_bytes(&icon.data)?;
            *pixels = pixels.checked_sub(takes)?;
            Some(image)
        });
        made.clone()
    }
}

/// Sniff a custom-icon blob's format from its leading magic bytes and decode
/// it eagerly into a renderable `gpui::Image`. KeePass stores the bytes
/// verbatim - clients put PNG, JPEG, ICO, etc. in there with no metadata -
/// so we sniff once at DB-load time and cache the `Arc<Image>`; later
/// renders just bump the refcount. Returns `None` when the buffer is empty,
/// the format can't be identified, the image is no icon by its size or the
/// decoder would panic on it (the renderer falls back to the synthesized
/// letter favicon). With the image comes how many pixels it takes to draw it.
pub(super) fn favicon_image_from_bytes(bytes: &[u8]) -> Option<(FaviconImage, u64)> {
    let format = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        ImageFormat::Png
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ImageFormat::Jpeg
    } else if bytes.starts_with(b"GIF8") {
        ImageFormat::Gif
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        ImageFormat::Webp
    } else if bytes.starts_with(b"BM") {
        ImageFormat::Bmp
    } else if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        ImageFormat::Ico
    } else {
        return None;
    };
    // An ICO can hold a PNG.
    if matches!(format, ImageFormat::Png | ImageFormat::Ico) && has_broken_palette(bytes) {
        return None;
    }
    let pixels = pixels_of(format, bytes)?;
    let image = Image::from_bytes(format, bytes.to_vec());
    Some((FaviconImage(Arc::new(image)), pixels))
}

/// How many pixels an image has, or `None` for one that is far too large for
/// an icon. A few kilobytes can hold an image that takes gigabytes, and the
/// graphics card ends the program over one with more than 16384 on a side.
fn pixels_of(format: ImageFormat, bytes: &[u8]) -> Option<u64> {
    const LONGEST_SIDE: u32 = 4096;
    let format = match format {
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Gif => image::ImageFormat::Gif,
        ImageFormat::Webp => image::ImageFormat::WebP,
        ImageFormat::Bmp => image::ImageFormat::Bmp,
        ImageFormat::Ico => image::ImageFormat::Ico,
        _ => return None,
    };
    let (width, height) = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .ok()?;
    if width.max(height) > LONGEST_SIDE {
        return None;
    }
    let pixels = u64::from(width) * u64::from(height);
    match format {
        image::ImageFormat::Gif => pixels_of_gif(pixels, bytes),
        _ => Some(pixels),
    }
}

/// How many pixels all frames of a GIF have together. GPUI makes each of them
/// at the full size and keeps them all. At one that is broken it never stops:
/// it asks for the next and gets the same one again.
fn pixels_of_gif(frame: u64, bytes: &[u8]) -> Option<u64> {
    // 256 frames of 128 by 128.
    const MOST_PIXELS: u64 = 4 * 1024 * 1024;
    let pixels = frame.checked_mul(gif_frames(bytes))?;
    let small = pixels <= MOST_PIXELS;
    let mut frames = GifDecoder::new(Cursor::new(bytes)).ok()?.into_frames();
    (small && frames.all(|frame| frame.is_ok())).then_some(pixels)
}

/// How many frames a GIF has, by its blocks alone.
fn gif_frames(bytes: &[u8]) -> u64 {
    fn palette(flags: u8) -> usize {
        if flags & 0x80 == 0 {
            0
        } else {
            3 << ((flags & 7) + 1)
        }
    }
    let mut frames = 0;
    let mut at = 13 + bytes.get(10).map_or(0, |flags| palette(*flags));
    loop {
        at += match bytes.get(at) {
            // An extension, and what kind.
            Some(0x21) => 2,
            // A frame: its place, its own palette and the size of its codes.
            Some(0x2c) => {
                frames += 1;
                11 + bytes.get(at + 9).map_or(0, |flags| palette(*flags))
            }
            _ => return frames,
        };
        // Blocks with their length in front, to the one that has none.
        while let Some(length) = bytes.get(at) {
            at += 1 + usize::from(*length);
            if *length == 0 {
                break;
            }
        }
    }
}

/// Whether a PNG in `bytes` has a palette that is not a list of whole colors
/// of 3 bytes. The png crate (0.17.16 and 0.18.1) panics on one, and a panic
/// ends the release build, so whoever can write to a shared vault could keep
/// the others from opening it.
///
/// Every `PLTE` counts, whether or not a chunk starts there: that finds each
/// palette the decoder can reach, however the file is put together. In other
/// data the four letters are too rare to cost anybody an icon.
fn has_broken_palette(bytes: &[u8]) -> bool {
    bytes.windows(8).any(|chunk| {
        let (length, name) = chunk.split_at(4);
        let length = length
            .iter()
            .fold(0, |sum, byte| sum << 8 | u32::from(*byte));
        name == b"PLTE" && !length.is_multiple_of(3)
    })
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

    /// A PNG of 9 by 7 pixels with a palette of `palette` bytes, all with the
    /// right checksums.
    fn png_with_palette(palette: u8) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(b"\0\0\0\x0dIHDR\0\0\0\x09\0\0\0\x07\x02\x03\0\0\x01\xd0\xf2\xbf\x65");
        png.extend([0, 0, 0, palette]);
        let palette = [&b"PLTE"[..], &vec![90; palette.into()]].concat();
        let mut checksum = flate2::Crc::new();
        checksum.update(&palette);
        png.extend(palette);
        png.extend(checksum.sum().to_be_bytes());
        png.extend(b"\0\0\0\x15IDAT\x78\x9c\xdd\xc0\x01\x09\0\0\0\x80\x20\xfc\x7f\xba\x1f\xc9");
        png.extend(b"\x43\x4f\x4c\0\xc9\xb9\x06\x1f\x75\0\0\0\0IEND\xae\x42\x60\x82");
        png
    }

    fn ico_with(picture: &[u8]) -> Vec<u8> {
        let mut ico = vec![0, 0, 1, 0, 1, 0, 9, 7, 0, 0, 1, 0, 8, 0];
        ico.extend(u32::try_from(picture.len()).unwrap().to_le_bytes());
        ico.extend(22_u32.to_le_bytes());
        ico.extend(picture);
        ico
    }

    /// The decoder panics on such a palette, which would end the app each
    /// time the vault is opened. The entry shows its letter instead.
    #[test]
    fn an_icon_with_a_broken_palette_is_never_decoded() {
        for length in [1, 2, 4, 5, 7, 254] {
            let png = png_with_palette(length);
            assert!(favicon_image_from_bytes(&png).is_none(), "{length}");
            assert!(
                favicon_image_from_bytes(&ico_with(&png)).is_none(),
                "{length} in an ICO"
            );
        }
        for length in [3, 6, 255] {
            let png = png_with_palette(length);
            assert!(favicon_image_from_bytes(&png).is_some(), "{length}");
            assert!(
                favicon_image_from_bytes(&ico_with(&png)).is_some(),
                "{length} in an ICO"
            );
        }
    }

    /// A GIF of this many pixels a side. Each frame changes one of them.
    fn gif(side: u16, frames: usize) -> Vec<u8> {
        let mut gif = b"GIF89a".to_vec();
        gif.extend([side.to_le_bytes(), side.to_le_bytes()].concat());
        gif.extend(b"\x80\0\0\0\0\0\xff\xff\xff");
        for _ in 0..frames {
            gif.extend(b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0");
        }
        gif.push(b';');
        gif
    }

    /// The first bytes of a BMP, which say how large it is.
    fn bmp(width: u32, height: u32) -> Vec<u8> {
        let mut bmp = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
        bmp.extend([width.to_le_bytes(), height.to_le_bytes()].concat());
        bmp.extend(b"\x01\0\x18\0");
        bmp.extend([0; 24]);
        bmp
    }

    /// The graphics card ends the app over an image with too many pixels on a
    /// side, and a few bytes can say that there are gigabytes of them.
    #[test]
    fn an_image_that_is_too_large_for_an_icon_is_never_decoded() {
        let pixels = |bytes: &[u8]| favicon_image_from_bytes(bytes).map(|(_, pixels)| pixels);
        assert_eq!(pixels(&bmp(4096, 4096)), Some(4096 * 4096));
        assert_eq!(pixels(&bmp(4097, 1)), None);
        assert_eq!(pixels(&bmp(1, 4097)), None);

        assert_eq!(pixels(&gif(1024, 4)), Some(4 * 1024 * 1024));
        assert_eq!(pixels(&gif(1024, 5)), None);
    }

    /// GPUI asks for the next frame after a broken one, and gets the same one
    /// again without an end.
    #[test]
    fn a_gif_with_a_broken_frame_is_never_decoded() {
        let whole = gif(16, 3);
        assert!(favicon_image_from_bytes(&whole).is_some());
        assert!(favicon_image_from_bytes(&whole[..whole.len() - 5]).is_none());
    }

    #[test]
    fn an_icon_is_made_once_and_all_of_them_have_a_limit() {
        let mut db = Database::new();
        for number in 0..10 {
            let mut root = db.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, number.to_string());
            let icon = entry.set_icon_custom_new(bmp(4096, 4096)).id();
            let mut other = root.add_entry();
            other.set_unprotected(fields::TITLE, number.to_string());
            other.set_icon_custom(icon).expect("the icon is there");
        }

        let snapshot = snapshot_from_database(&db);
        let mut shown = 0;
        for pair in snapshot.root.entries.chunks(2) {
            let [one, other] = pair else {
                panic!("two entries for each icon");
            };
            match (&one.favicon.image, &other.favicon.image) {
                (Some(one), Some(other)) => {
                    assert!(Arc::ptr_eq(&one.0, &other.0));
                    shown += 1;
                }
                (None, None) => {}
                _ => panic!("the same icon is there and is not"),
            }
        }
        assert_eq!(shown, 8, "each has 16 million pixels");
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
