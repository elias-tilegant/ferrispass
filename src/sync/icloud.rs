//! iCloud Drive provider primitives.
//!
//! FerrisPass deliberately uses user-selected iCloud Drive files rather than
//! an app-owned ubiquity container. The selected file is addressed by an
//! ordinary NSURL bookmark so moves and renames survive app restarts. All
//! reads and replacements are coordinated with Foundation on macOS.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ICloudError {
    #[error("iCloud Drive is only available on macOS")]
    Unsupported,
    #[error("the selected item is not a .kdbx file")]
    NotKdbx,
    #[error("the selected item is not stored in iCloud Drive")]
    NotICloud,
    #[error("the iCloud vault no longer exists; select it again")]
    Missing,
    #[error("the iCloud vault changed before it could be published")]
    Conflict,
    #[error("invalid iCloud bookmark: {0}")]
    Bookmark(String),
    #[error("iCloud file coordination failed: {0}")]
    Coordination(String),
    #[error("i/o error for {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// A new file is there, something is wrong with it, and it could not be
    /// removed. Somebody else can have changed it by then.
    #[error("{why}. The new file is still there: {path}")]
    Stays {
        path: PathBuf,
        why: Box<ICloudError>,
    },
}

pub struct ICloudRead {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub revision: String,
    pub refreshed_bookmark: String,
    /// The folder, if it was made for this file just now.
    pub new_folder: Option<PathBuf>,
}

/// Redacted by hand: `bytes` is the whole KDBX file and `refreshed_bookmark`
/// is a security-scoped handle to it. A derived `Debug` would print both into
/// any log line or panic message that formatted this value.
impl std::fmt::Debug for ICloudRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ICloudRead")
            .field("path", &self.path)
            .field("bytes", &self.bytes.len())
            .field("revision", &self.revision)
            .field("refreshed_bookmark", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ICloudEventKind {
    Changed,
    Removed,
    Other,
}

#[derive(Clone, Debug)]
pub struct ICloudEvent {
    pub path: PathBuf,
    pub kind: ICloudEventKind,
}

/// RAII filesystem presenter. macOS's FSEvents backend reports content,
/// rename and deletion changes without polling. Every event is still
/// revision-checked by the sync engine, so self-generated and duplicate
/// notifications are harmless.
pub struct ICloudWatcher {
    _watcher: RecommendedWatcher,
}

impl std::fmt::Debug for ICloudWatcher {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ICloudWatcher")
            .finish_non_exhaustive()
    }
}

impl ICloudWatcher {
    pub fn watch(path: &Path, sender: mpsc::Sender<ICloudEvent>) -> Result<Self, ICloudError> {
        let watched_path = path.to_path_buf();
        let mut watcher =
            notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
                let Ok(event) = result else { return };
                let kind = match event.kind {
                    notify::EventKind::Modify(_) | notify::EventKind::Create(_) => {
                        ICloudEventKind::Changed
                    }
                    notify::EventKind::Remove(_) => ICloudEventKind::Removed,
                    _ => ICloudEventKind::Other,
                };
                let _ = sender.send(ICloudEvent {
                    path: watched_path.clone(),
                    kind,
                });
            })
            .map_err(|error| ICloudError::Coordination(error.to_string()))?;
        watcher
            .watch(path, RecursiveMode::NonRecursive)
            .map_err(|error| ICloudError::Coordination(error.to_string()))?;
        Ok(Self { _watcher: watcher })
    }
}

pub fn revision(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

pub fn validate_kdbx_path(path: &Path) -> Result<(), ICloudError> {
    if path.extension().and_then(|value| value.to_str()) != Some("kdbx") {
        return Err(ICloudError::NotKdbx);
    }
    Ok(())
}

pub fn create_bookmark(path: &Path) -> Result<String, ICloudError> {
    validate_kdbx_path(path)?;
    platform::create_bookmark(path)
}

pub fn resolve_bookmark(bookmark: &str) -> Result<(PathBuf, bool), ICloudError> {
    platform::resolve_bookmark(bookmark)
}

/// Whether `path` lies in a Trash. The one of iCloud Drive is a folder beside its
/// files. macOS calls what lies there a file in iCloud Drive, and a bookmark
/// follows a file into it.
fn is_in_the_trash(path: &Path) -> bool {
    path.components().any(|part| part.as_os_str() == ".Trash")
}

pub fn is_icloud_item(path: &Path) -> bool {
    #[cfg(test)]
    if fake_drive::has(path) {
        return true;
    }
    platform::is_icloud_item(path)
}

/// Whether macOS could not bring the file at `path` to iCloud because the storage
/// of the account is full. It says so some time after the file was written. The
/// file on this Mac is there all the same.
pub fn has_no_room(path: &Path) -> bool {
    #[cfg(test)]
    if fake_drive::has(path) {
        return fake_drive::is_full();
    }
    platform::has_no_room(path)
}

fn request_download(path: &Path) -> Result<(), ICloudError> {
    #[cfg(test)]
    if fake_drive::has(path) {
        return Ok(());
    }
    platform::request_download(path)
}

/// Folders a test uses as iCloud Drive. Everything but the question whether a
/// file lies in it, and the download, goes the real way.
#[cfg(test)]
pub(crate) mod fake_drive {
    use std::cell::Cell;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, PoisonError};

    static FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    type Meanwhile = Box<dyn FnOnce(&Path)>;

    thread_local! {
        static MEANWHILE: Cell<Option<Meanwhile>> = const { Cell::new(None) };
        static FULL: Cell<bool> = const { Cell::new(false) };
    }

    /// The storage behind it is full from now on, for this test.
    pub(crate) fn fills_up() {
        FULL.set(true);
    }

    pub(super) fn is_full() -> bool {
        FULL.get()
    }

    /// Runs `meanwhile` with the next new file, before anybody has looked at it.
    pub(crate) fn once_it_is_written(meanwhile: impl FnOnce(&Path) + 'static) {
        MEANWHILE.set(Some(Box::new(meanwhile)));
    }

    pub(super) fn it_is_written(path: &Path) {
        if let Some(meanwhile) = MEANWHILE.take() {
            meanwhile(path);
        }
    }

    pub(crate) fn add(folder: &Path) {
        // The way a bookmark names it.
        let folder = folder.canonicalize().expect("the folder is there");
        let mut folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        folders.push(folder);
    }

    pub(super) fn has(path: &Path) -> bool {
        let Ok(path) = path.canonicalize() else {
            return false;
        };
        let folders = FOLDERS.lock().unwrap_or_else(PoisonError::into_inner);
        folders.iter().any(|folder| path.starts_with(folder))
    }
}

pub fn read(bookmark: &str) -> Result<ICloudRead, ICloudError> {
    #[cfg(test)]
    if let Some(answer) = super::test_cloud::read() {
        return answer;
    }
    let (path, stale) = resolve_bookmark(bookmark)?;
    validate_existing_remote(&path)?;
    request_download(&path)?;
    let bytes = platform::coordinated_read(&path)?;
    crate::keepass::limits::validate_kdbx_size(bytes.len() as u64)
        .map_err(|source| io_error(&path, source))?;
    let refreshed_bookmark = if stale {
        create_bookmark(&path)?
    } else {
        bookmark.to_string()
    };
    Ok(ICloudRead {
        path,
        revision: revision(&bytes),
        bytes,
        refreshed_bookmark,
        new_folder: None,
    })
}

pub fn publish(
    bookmark: &str,
    expected_revision: &str,
    bytes: &[u8],
) -> Result<ICloudRead, ICloudError> {
    #[cfg(test)]
    if let Some(answer) = super::test_cloud::publish(expected_revision, bytes) {
        return answer;
    }
    let before = read(bookmark)?;
    if before.revision != expected_revision {
        return Err(ICloudError::Conflict);
    }
    platform::coordinated_replace(&before.path, expected_revision, bytes)?;

    // The replace is coordinated; the read after it is a second, separate
    // coordination. Another client can write between the two, and returning
    // what that read found would record their file as the revision we just
    // published: the caller stores it as synced, never downloads it, and
    // overwrites it on the next save. What we wrote is the only revision this
    // call can honestly report, and anything else is a conflict.
    published_or_conflict(bytes, read(&before.refreshed_bookmark)?)
}

/// What a publish may report.
///
/// The revision we wrote is the only one this call can honestly claim.
/// Anything else means somebody wrote between the coordinated replace and the
/// separate coordination that reads it back, and reporting their file as ours
/// would have the caller store it as synced, never download it, and overwrite
/// it on the next save.
fn published_or_conflict(written: &[u8], after: ICloudRead) -> Result<ICloudRead, ICloudError> {
    if after.revision == revision(written) {
        Ok(after)
    } else {
        Err(ICloudError::Conflict)
    }
}

/// Publish a new remote without ever replacing a file that appeared after
/// the save panel closed. The folder is made if only that one is missing.
///
/// After an error nothing of it is left, unless somebody else has changed the
/// file by then.
pub fn create_remote(path: &Path, bytes: &[u8]) -> Result<ICloudRead, ICloudError> {
    #[cfg(test)]
    if let Some(answer) = super::test_cloud::create(bytes) {
        return answer;
    }
    validate_kdbx_path(path)?;
    if crate::keepass::create::is_taken(path) {
        return Err(io_error(
            path,
            io::Error::new(io::ErrorKind::AlreadyExists, "remote vault already exists"),
        ));
    }
    crate::keepass::limits::validate_kdbx_size(bytes.len() as u64)
        .map_err(|source| io_error(path, source))?;
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let is_new = match fs::create_dir(folder) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
        Err(error) => return Err(io_error(folder, error)),
    };
    let created = create_in(folder, path, bytes);
    if created.is_err() && is_new {
        remove_if_empty(folder);
    }
    created.map(|file| ICloudRead {
        new_folder: is_new.then(|| folder.to_path_buf()),
        ..file
    })
}

/// For a folder that was made for a file which is gone again. Somebody can have put
/// something else there by then, and it stays.
pub fn remove_if_empty(folder: &Path) {
    // macOS deletes no other one this way.
    let _ = fs::remove_dir(folder);
}

fn create_in(folder: &Path, path: &Path, bytes: &[u8]) -> Result<ICloudRead, ICloudError> {
    if is_in_the_trash(folder) || !is_icloud_item(folder) {
        return Err(ICloudError::NotICloud);
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|source| io_error(path, source))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(source) = written {
        let removed = fs::remove_file(path).map_err(|source| io_error(path, source));
        return Err(or_it_stays(removed, path, io_error(path, source)));
    }
    #[cfg(test)]
    fake_drive::it_is_written(path);
    let created = match is_icloud_item(path) {
        true => create_bookmark(path)
            .and_then(|bookmark| read(&bookmark))
            .and_then(|after| published_or_conflict(bytes, after)),
        false => Err(ICloudError::NotICloud),
    };
    created.map_err(|why| or_it_stays(remove_unchanged(path, &revision(bytes)), path, why))
}

/// Why there is no new file at `path`, or why there is one all the same.
fn or_it_stays(removed: Result<(), ICloudError>, path: &Path, why: ICloudError) -> ICloudError {
    match removed {
        Ok(()) => why,
        Err(_) => ICloudError::Stays {
            path: path.to_path_buf(),
            why: Box::new(why),
        },
    }
}

/// Deletes a copy that was just made at `path`, if it still has the content of
/// `revision`. Otherwise it is in use, and this is a [`ICloudError::Conflict`].
/// One that is gone already is fine, but not if the folder is gone with it: then
/// iCloud Drive is switched off, and the file is still in the cloud.
pub fn take_back(bookmark: &str, path: &Path, revision: &str) -> Result<(), ICloudError> {
    #[cfg(test)]
    if let Some(answer) = super::test_cloud::take_back(revision) {
        return answer;
    }
    match resolve_bookmark(bookmark) {
        Ok((path, _)) => remove_unchanged(&path, revision),
        Err(ICloudError::Missing) if is_deleted(path) => Ok(()),
        Err(error) => Err(error),
    }
}

fn is_deleted(path: &Path) -> bool {
    let is_missing = |error: io::Error| error.kind() == io::ErrorKind::NotFound;
    fs::symlink_metadata(path).is_err_and(is_missing) && path.parent().is_some_and(Path::is_dir)
}

fn remove_unchanged(path: &Path, revision: &str) -> Result<(), ICloudError> {
    match platform::coordinated_remove(path, revision) {
        Err(ICloudError::Io { source, .. })
            if source.kind() == io::ErrorKind::NotFound && is_deleted(path) =>
        {
            Ok(())
        }
        removed => removed,
    }
}

fn validate_existing_remote(path: &Path) -> Result<(), ICloudError> {
    validate_kdbx_path(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            ICloudError::Missing
        } else {
            io_error(path, source)
        }
    })?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(io_error(
            path,
            io::Error::new(io::ErrorKind::InvalidInput, "remote must be a regular file"),
        ));
    }
    if !is_icloud_item(path) {
        return Err(ICloudError::NotICloud);
    }
    Ok(())
}

fn io_error(path: &Path, source: io::Error) -> ICloudError {
    ICloudError::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(target_os = "macos")]
mod platform {
    #![allow(unsafe_code)]

    use std::path::{Path, PathBuf};
    use std::ptr::NonNull;
    use std::sync::{Arc, Mutex};

    use base64::Engine as _;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{
        NSArray, NSData, NSError, NSFileCoordinator, NSFileCoordinatorReadingOptions,
        NSFileCoordinatorWritingOptions, NSFileManager, NSFileNoSuchFileError,
        NSFileReadNoSuchFileError, NSString, NSURL, NSURLBookmarkCreationOptions,
        NSURLBookmarkResolutionOptions, NSUbiquitousFileNotUploadedDueToQuotaError,
    };

    use super::{ICloudError, revision};

    fn url(path: &Path) -> objc2::rc::Retained<NSURL> {
        NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
    }

    /// Where a file is that macOS names, for a bookmark and for a coordinated read
    /// or write. In the Trash it is gone: somebody has deleted it, and nothing is
    /// read, written or deleted there.
    fn path(url: &NSURL) -> Result<PathBuf, ICloudError> {
        let path = url
            .path()
            .map(|value| PathBuf::from(value.to_string()))
            .ok_or_else(|| {
                ICloudError::Bookmark("bookmark did not resolve to a file path".into())
            })?;
        match super::is_in_the_trash(&path) {
            true => Err(ICloudError::Missing),
            false => Ok(path),
        }
    }

    pub(super) fn create_bookmark(path: &Path) -> Result<String, ICloudError> {
        let data = url(path)
            .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
                NSURLBookmarkCreationOptions::WithoutImplicitSecurityScope,
                None,
                None,
            )
            .map_err(|error| unresolved(&error))?;
        Ok(base64::engine::general_purpose::STANDARD.encode(data.to_vec()))
    }

    pub(super) fn resolve_bookmark(bookmark: &str) -> Result<(PathBuf, bool), ICloudError> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(bookmark)
            .map_err(|error| ICloudError::Bookmark(error.to_string()))?;
        let data = NSData::with_bytes(&bytes);
        let mut stale = Bool::NO;
        let resolved = unsafe {
            NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
                &data,
                NSURLBookmarkResolutionOptions::WithoutUI
                    | NSURLBookmarkResolutionOptions::WithoutImplicitStartAccessing,
                None,
                &mut stale,
            )
        }
        .map_err(|error| unresolved(&error))?;
        Ok((path(&resolved)?, stale.as_bool()))
    }

    /// A bookmark to a file that was deleted does not resolve at all, and none is
    /// made for one that is not there, so nobody gets as far as looking for the
    /// file.
    fn unresolved(error: &NSError) -> ICloudError {
        let is_gone = error.domain().to_string() == "NSCocoaErrorDomain"
            && [NSFileNoSuchFileError, NSFileReadNoSuchFileError].contains(&error.code());
        if is_gone {
            return ICloudError::Missing;
        }
        ICloudError::Bookmark(number_of(error))
    }

    /// What macOS calls an error. Its sentence has the name of the file in it,
    /// or the one of a folder that somebody else shares, and a window can quote
    /// this.
    fn number_of(error: &NSError) -> String {
        format!("{} {}", error.domain(), error.code())
    }

    pub(super) fn is_icloud_item(path: &Path) -> bool {
        NSFileManager::defaultManager().isUbiquitousItemAtURL(&url(path))
    }

    pub(super) fn has_no_room(path: &Path) -> bool {
        // What the constant of this name holds. Reading that takes `unsafe`. If
        // macOS ever has another one, there is no answer.
        let key = NSString::from_str("NSURLUbiquitousItemUploadingErrorKey");
        let values = url(path).resourceValuesForKeys_error(&NSArray::from_slice(&[&*key]));
        let error = values.ok().and_then(|values| values.objectForKey(&key));
        let error = error.and_then(|error| error.downcast::<NSError>().ok());
        error.is_some_and(|error| is_about_the_room(&error))
    }

    pub(super) fn is_about_the_room(error: &NSError) -> bool {
        error.domain().to_string() == "NSCocoaErrorDomain"
            && error.code() == NSUbiquitousFileNotUploadedDueToQuotaError
    }

    pub(super) fn request_download(path: &Path) -> Result<(), ICloudError> {
        NSFileManager::defaultManager()
            .startDownloadingUbiquitousItemAtURL_error(&url(path))
            .map_err(|error| ICloudError::Coordination(number_of(&error)))
    }

    pub(super) fn coordinated_read(path_value: &Path) -> Result<Vec<u8>, ICloudError> {
        let target = url(path_value);
        let result = Arc::new(Mutex::new(None));
        let result_for_block = Arc::clone(&result);
        let reader = RcBlock::new(move |coordinated_url: NonNull<NSURL>| {
            let coordinated_url = unsafe { coordinated_url.as_ref() };
            let value = path(coordinated_url).and_then(|path| {
                std::fs::read(&path).map_err(|source| super::io_error(&path, source))
            });
            *result_for_block
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value);
        });
        let coordinator = NSFileCoordinator::new();
        let mut error: Option<objc2::rc::Retained<NSError>> = None;
        coordinator.coordinateReadingItemAtURL_options_error_byAccessor(
            &target,
            NSFileCoordinatorReadingOptions::WithoutChanges,
            Some(&mut error),
            &reader,
        );
        if let Some(error) = error {
            return Err(ICloudError::Coordination(number_of(&error)));
        }
        result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or_else(|| ICloudError::Coordination("read accessor was not invoked".into()))?
    }

    pub(super) fn coordinated_replace(
        path_value: &Path,
        expected_revision: &str,
        bytes: &[u8],
    ) -> Result<(), ICloudError> {
        let bytes = bytes.to_vec();
        coordinated_write(
            path_value,
            expected_revision,
            NSFileCoordinatorWritingOptions::ForReplacing,
            move |target_path| {
                let mut temp_name = target_path.as_os_str().to_owned();
                temp_name.push(format!(".ferrispass-{}.tmp", std::process::id()));
                let temp = PathBuf::from(temp_name);
                let write = (|| {
                    use std::io::Write as _;
                    let mut options = std::fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    use std::os::unix::fs::OpenOptionsExt as _;
                    options.mode(0o600);
                    let mut file = options
                        .open(&temp)
                        .map_err(|source| super::io_error(&temp, source))?;
                    file.write_all(&bytes)
                        .and_then(|()| file.sync_all())
                        .map_err(|source| super::io_error(&temp, source))?;
                    std::fs::rename(&temp, target_path)
                        .map_err(|source| super::io_error(target_path, source))
                })();
                if write.is_err() {
                    let _ = std::fs::remove_file(&temp);
                }
                write
            },
        )
    }

    pub(super) fn coordinated_remove(
        path_value: &Path,
        expected_revision: &str,
    ) -> Result<(), ICloudError> {
        coordinated_write(
            path_value,
            expected_revision,
            NSFileCoordinatorWritingOptions::ForDeleting,
            |target| std::fs::remove_file(target).map_err(|source| super::io_error(target, source)),
        )
    }

    /// Runs `write` while macOS keeps iCloud Drive away from the file, and only
    /// if it has the content of `expected_revision` then.
    fn coordinated_write(
        path_value: &Path,
        expected_revision: &str,
        options: NSFileCoordinatorWritingOptions,
        write: impl Fn(&Path) -> Result<(), ICloudError> + 'static,
    ) -> Result<(), ICloudError> {
        let target = url(path_value);
        let expected_revision = expected_revision.to_string();
        let result = Arc::new(Mutex::new(None));
        let result_for_block = Arc::clone(&result);
        let writer = RcBlock::new(move |coordinated_url: NonNull<NSURL>| {
            let coordinated_url = unsafe { coordinated_url.as_ref() };
            let value = path(coordinated_url).and_then(|target_path| {
                let current = std::fs::read(&target_path)
                    .map_err(|source| super::io_error(&target_path, source))?;
                if revision(&current) != expected_revision {
                    return Err(ICloudError::Conflict);
                }
                write(&target_path)
            });
            *result_for_block
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(value);
        });
        let coordinator = NSFileCoordinator::new();
        let mut error: Option<objc2::rc::Retained<NSError>> = None;
        coordinator.coordinateWritingItemAtURL_options_error_byAccessor(
            &target,
            options,
            Some(&mut error),
            &writer,
        );
        if let Some(error) = error {
            return Err(ICloudError::Coordination(number_of(&error)));
        }
        result
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or_else(|| ICloudError::Coordination("write accessor was not invoked".into()))?
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use std::path::{Path, PathBuf};

    use super::ICloudError;

    pub(super) fn create_bookmark(_path: &Path) -> Result<String, ICloudError> {
        Err(ICloudError::Unsupported)
    }

    pub(super) fn resolve_bookmark(_bookmark: &str) -> Result<(PathBuf, bool), ICloudError> {
        Err(ICloudError::Unsupported)
    }

    pub(super) fn is_icloud_item(_path: &Path) -> bool {
        false
    }

    pub(super) fn has_no_room(_path: &Path) -> bool {
        false
    }

    pub(super) fn request_download(_path: &Path) -> Result<(), ICloudError> {
        Err(ICloudError::Unsupported)
    }

    pub(super) fn coordinated_read(_path: &Path) -> Result<Vec<u8>, ICloudError> {
        Err(ICloudError::Unsupported)
    }

    pub(super) fn coordinated_replace(
        _path: &Path,
        _expected_revision: &str,
        _bytes: &[u8],
    ) -> Result<(), ICloudError> {
        Err(ICloudError::Unsupported)
    }

    pub(super) fn coordinated_remove(
        _path: &Path,
        _expected_revision: &str,
    ) -> Result<(), ICloudError> {
        Err(ICloudError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_are_content_addressed() {
        assert_eq!(revision(b"same"), revision(b"same"));
        assert_ne!(revision(b"same"), revision(b"different"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_a_full_storage_is_one() {
        use objc2_foundation::{
            NSError, NSString, NSUbiquitousFileNotUploadedDueToQuotaError as QUOTA,
            NSUbiquitousFileUbiquityServerNotAvailable as NO_SERVER,
        };
        for (domain, code, is_full) in [
            ("NSCocoaErrorDomain", QUOTA, true),
            ("NSCocoaErrorDomain", NO_SERVER, false),
            ("NSPOSIXErrorDomain", QUOTA, false),
        ] {
            let error = NSError::new(code, &NSString::from_str(domain));
            assert_eq!(
                platform::is_about_the_room(&error),
                is_full,
                "{domain} {code}"
            );
        }
        // macOS has no error for a file that is not in iCloud Drive.
        let mac = tempfile::tempdir().expect("a folder");
        let file = mac.path().join("Haus.kdbx");
        assert!(!has_no_room(&file));
        fs::write(&file, "").expect("a file");
        assert!(!has_no_room(&file));
    }

    /// A folder of this test stands for iCloud Drive.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_new_copy_makes_its_folder_and_leaves_nothing_after_an_error() {
        let mac = tempfile::tempdir().expect("a folder");
        let at = |path: &str| mac.path().join(path);
        for folder in ["drive", "elsewhere"] {
            fs::create_dir(at(folder)).expect("a folder");
        }
        fake_drive::add(&at("drive"));

        let made = create_remote(&at("drive/FerrisPass/Haus.kdbx"), b"ours").expect("a copy");
        assert_eq!(
            (&*made.bytes, made.revision),
            (&b"ours"[..], revision(b"ours"))
        );
        assert_eq!(fs::read(&made.path).expect("the copy"), b"ours");

        let not_there = create_remote(&at("elsewhere/FerrisPass/Haus.kdbx"), b"ours");
        assert!(matches!(not_there, Err(ICloudError::NotICloud)));
        assert!(!at("elsewhere/FerrisPass").exists());
        let no_way = create_remote(&at("drive/no/way/Haus.kdbx"), b"ours");
        assert!(matches!(no_way, Err(ICloudError::Io { .. })));
        assert!(!at("drive/no").exists());

        // Up to macOS 13, the second one is a file that is not on this Mac.
        fs::write(at("drive/FerrisPass/.Team.kdbx.icloud"), "").expect("a file");
        for name in ["Haus", "Team"] {
            let path = at("drive/FerrisPass").join(format!("{name}.kdbx"));
            let taken = create_remote(&path, b"another one").expect_err("the name is taken");
            let ICloudError::Io { source, .. } = taken else {
                panic!("{taken}");
            };
            assert_eq!(source.kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read(&made.path).expect("the copy"), b"ours");
        assert!(!at("drive/FerrisPass/Team.kdbx").exists());
    }

    /// Another Mac writes to the file as soon as it is there. Then it is not ours
    /// to delete any more, and nobody says that there is none.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_new_copy_that_cannot_go_again_is_not_kept_quiet() {
        let drive = tempfile::tempdir().expect("a folder");
        fake_drive::add(drive.path());
        let there = drive.path().join("FerrisPass/Haus.kdbx");
        for is_changed in [true, false] {
            fake_drive::once_it_is_written(move |path| match is_changed {
                true => fs::write(path, "from another Mac").expect("it is changed"),
                false => fs::remove_file(path).expect("it is deleted"),
            });
            let why = create_remote(&there, b"ours").expect_err("it is not ours");
            assert_eq!(there.exists(), is_changed);
            let ICloudError::Stays { path, why } = why else {
                assert!(!is_changed);
                continue;
            };
            assert!(is_changed && matches!(*why, ICloudError::Conflict));
            assert_eq!(path, there);
            fs::remove_file(&there).expect("for the next one");
        }
    }

    /// iCloud Drive is switched off as soon as the file is there. It is no longer
    /// on this Mac then, and it can be in the cloud already.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_new_copy_is_not_gone_with_its_folder() {
        let drive = tempfile::tempdir().expect("a folder");
        fake_drive::add(drive.path());
        let folder = drive.path().join("FerrisPass");
        let there = folder.join("Haus.kdbx");
        let aside = drive.path().join("aside");
        fake_drive::once_it_is_written(move |_| {
            fs::rename(&folder, &aside).expect("it is switched off");
        });
        let why = create_remote(&there, b"ours").expect_err("nobody can look at it");
        assert!(matches!(why, ICloudError::Stays { .. }));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_copy_is_taken_back_only_while_nobody_has_changed_it() {
        let drive = tempfile::tempdir().expect("a folder");
        fake_drive::add(drive.path());
        let path = drive.path().join("FerrisPass/Haus.kdbx");
        let made = create_remote(&path, b"ours").expect("a copy");
        let take_back = || take_back(&made.refreshed_bookmark, &path, &made.revision);
        fs::write(&path, "from another Mac").expect("it is changed");
        assert!(matches!(take_back(), Err(ICloudError::Conflict)));
        assert_eq!(fs::read(&path).expect("it stays"), b"from another Mac");
        fs::write(&path, "ours").expect("it is as before");
        // Somebody switches iCloud Drive off.
        let folder = path.parent().expect("a folder");
        let away = drive.path().join("away");
        fs::rename(folder, &away).expect("it is away");
        fs::remove_file(away.join("Haus.kdbx")).expect("not on this Mac");
        assert!(matches!(take_back(), Err(ICloudError::Missing)));
        fs::rename(&away, folder).expect("it is there again");
        fs::write(&path, "ours").expect("it is as before");
        take_back().expect("it goes");
        assert!(!path.exists());
        take_back().expect("it is gone already");
        assert!(drive.path().exists());
    }

    #[test]
    fn validates_kdbx_extension() {
        assert!(validate_kdbx_path(Path::new("vault.kdbx")).is_ok());
        assert!(matches!(
            validate_kdbx_path(Path::new("vault.txt")),
            Err(ICloudError::NotKdbx)
        ));
    }

    /// A plain file of this test and a bookmark to it. Neither asks iCloud
    /// for anything.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_bookmark_to_a_deleted_file_says_that_the_file_is_gone() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        fs::write(&path, "the file").expect("a file");
        let bookmark = create_bookmark(&path).expect("a bookmark");
        assert!(resolve_bookmark(&bookmark).is_ok());
        fs::remove_file(&path).expect("it goes");
        let gone = resolve_bookmark(&bookmark);
        assert!(matches!(gone, Err(ICloudError::Missing)));
        let damaged = resolve_bookmark("AAAA");
        assert!(matches!(damaged, Err(ICloudError::Bookmark(_))));
    }

    /// iCloud Drive as it lies on a Mac: the folder of the files, and the Trash
    /// beside it, which belongs to iCloud for macOS as well.
    #[cfg(target_os = "macos")]
    fn drive_and_trash(folder: &Path) -> [PathBuf; 2] {
        let both = ["com~apple~CloudDocs", ".Trash"];
        let both = both.map(|name| folder.join("Mobile Documents").join(name));
        for folder in &both {
            fs::create_dir_all(folder).expect("a folder");
        }
        fake_drive::add(folder);
        both
    }

    /// Taken out of the Trash it is the same file, and icloud.com makes a new one
    /// at the same place. A sync finds it either way.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_that_is_back_is_found_again() {
        let folder = tempfile::tempdir().expect("a folder");
        let [drive, trash] = drive_and_trash(folder.path());
        let [there, thrown_away] = [&drive, &trash].map(|folder| folder.join("vault.kdbx"));
        fs::write(&there, "the file").expect("a file");
        let bookmark = create_bookmark(&there).expect("a bookmark");
        let finds = |what: &[u8]| {
            let found = read(&bookmark).expect("it is back");
            assert_eq!(found.bytes, what);
            assert_eq!(found.path, there.canonicalize().expect("it is there"));
        };

        fs::rename(&there, &thrown_away).expect("it goes");
        assert!(matches!(read(&bookmark), Err(ICloudError::Missing)));
        fs::rename(&thrown_away, &there).expect("it comes back");
        finds(b"the file");

        fs::remove_file(&there).expect("it goes");
        assert!(matches!(read(&bookmark), Err(ICloudError::Missing)));
        fs::write(&there, "a new file").expect("it comes back");
        finds(b"a new file");
        publish(&bookmark, &revision(b"a new file"), b"a newer one").expect("it goes up");
        finds(b"a newer one");

        // One more at the old place counts, and not the one in the Trash.
        fs::rename(&there, &thrown_away).expect("it goes");
        fs::write(&there, "the next one").expect("a file");
        finds(b"the next one");
    }

    /// Up to 0.9.6 a sync went on in the Trash, and the settings then have a
    /// bookmark to the file there.
    #[cfg(target_os = "macos")]
    #[test]
    fn nothing_in_the_trash_is_read_or_changed() {
        let folder = tempfile::tempdir().expect("a folder");
        let [drive, trash] = drive_and_trash(folder.path());
        let [there, thrown_away] = [&drive, &trash].map(|folder| folder.join("Haus.kdbx"));
        fs::write(&there, "ours").expect("a file");
        let from_before = create_bookmark(&there).expect("a bookmark");
        fs::rename(&there, &thrown_away).expect("it goes");
        let from_the_trash = create_bookmark(&thrown_away).expect("a bookmark");
        let ours = revision(b"ours");
        for bookmark in [&from_before, &from_the_trash] {
            let is_gone = |answer: Result<ICloudRead, ICloudError>| {
                matches!(answer.map(drop), Err(ICloudError::Missing))
            };
            assert!(is_gone(read(bookmark)));
            assert!(is_gone(publish(bookmark, &ours, b"newer")));
            // The copy is to go, and it has gone already.
            take_back(bookmark, &there, &ours).expect("nothing to do");
            assert_eq!(fs::read(&thrown_away).expect("it stays"), b"ours");
        }
        for removed in [
            platform::coordinated_replace(&thrown_away, &ours, b"newer"),
            platform::coordinated_remove(&thrown_away, &ours),
            platform::coordinated_read(&thrown_away).map(drop),
        ] {
            assert!(matches!(removed, Err(ICloudError::Missing)));
        }
        assert_eq!(fs::read(&thrown_away).expect("it stays"), b"ours");

        let new = create_remote(&trash.join("Neu.kdbx"), b"new");
        assert!(matches!(new, Err(ICloudError::NotICloud)));
        assert!(!trash.join("Neu.kdbx").exists());

        fs::rename(&thrown_away, &there).expect("it comes back");
        for bookmark in [&from_before, &from_the_trash] {
            assert_eq!(read(bookmark).expect("it is back").bytes, b"ours");
        }
    }

    /// The sentence of macOS can have the name of the file in it.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_error_of_macos_is_only_its_number() {
        let folder = tempfile::tempdir().expect("a folder");
        // One that is not there has a word of its own.
        let gone = create_bookmark(&folder.path().join("Haus.kdbx"));
        assert!(matches!(gone, Err(ICloudError::Missing)));
        let damaged = resolve_bookmark("AAAA").expect_err("it is none");
        let said = damaged.to_string();
        assert!(said.ends_with("NSCocoaErrorDomain 259"), "{said}");
    }

    /// The replace and the read after it are two separate coordinations.
    /// Another client writing between them used to be reported as the
    /// revision we published: stored as synced, never downloaded, and
    /// overwritten on the next save.
    #[test]
    fn a_publish_reports_only_what_it_wrote() {
        let ours = b"what we published";
        let theirs = b"what landed a moment later";
        let read_back = |bytes: &[u8]| ICloudRead {
            path: PathBuf::from("/tmp/vault.kdbx"),
            bytes: bytes.to_vec(),
            revision: revision(bytes),
            refreshed_bookmark: "bookmark".into(),
            new_folder: None,
        };

        let ok = published_or_conflict(ours, read_back(ours)).expect("our own write");
        assert_eq!(ok.revision, revision(ours));

        assert!(matches!(
            published_or_conflict(ours, read_back(theirs)),
            Err(ICloudError::Conflict)
        ));
    }

    #[test]
    fn read_debug_omits_the_vault_bytes_and_the_bookmark() {
        let read = ICloudRead {
            path: PathBuf::from("/tmp/vault.kdbx"),
            bytes: b"KDBX-ciphertext-marker".to_vec(),
            revision: "rev-1".into(),
            refreshed_bookmark: "bookmark-secret-marker".into(),
            new_folder: None,
        };

        let rendered = format!("{read:?}");

        assert!(!rendered.contains("KDBX-ciphertext-marker"));
        assert!(!rendered.contains("bookmark-secret-marker"));
        assert!(rendered.contains("rev-1"), "{rendered}");
        assert!(
            rendered.contains("22"),
            "byte length stays visible: {rendered}"
        );
    }
}
