//! Owned temp-file abstraction for launch payloads.
//!
//! The file lives in `$TMPDIR/ferrispass-launch-<uid>/` (one shared
//! subdir for the whole app). On Unix the subdir is `0700` and each
//! file is `0600` - strictly per-user, no symlink races (we use
//! `O_CREAT | O_EXCL` via `OpenOptions::create_new`).
//!
//! Cleanup has three layers, by intent:
//! 1. `app::services::launches` holds the `TempLaunchFile` and drops
//!    it after the cleanup TTL → file unlinked.
//! 2. On lock or quit, `services::lock::wipe` drops them all and calls
//!    `sweeper::purge_all()` → whole subdir removed.
//! 3. `sweeper::sweep_stale()` removes anything older than 60 s from
//!    a run that crashed. It runs at startup, again 120 s later (a
//!    crash + quick relaunch leaves the orphan younger than 60 s, so
//!    the startup pass alone would spare it for the whole session),
//!    and on every vault unlock.
//! 4. `ferrispass-cli launch` unlinks its own staged file on Ctrl+C.
//!    That command holds the file across a grace period while the target
//!    app reads it, and a signal there skips every destructor above.
//!
//! We deliberately do NOT use the `tempfile` crate: its `NamedTempFile`
//! is dev-only in our Cargo.toml, and its eager `Drop` semantics
//! would race with `open` (which returns immediately while the target
//! app is still parsing the file).

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use uuid::Uuid;

/// Paths this process has staged and not yet unlinked.
///
/// A signal handler cannot ask the owner of a `TempLaunchFile` for its path:
/// the owner is on another stack, mid-call. Registering here at the moment of
/// creation closes the window the CLI otherwise had between writing a
/// cleartext payload and being able to name it.
static LIVE_STAGED_FILES: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Every launch payload this process currently owns.
///
/// Deliberately not everything in the launch directory: another FerrisPass
/// process stages its own files there and this one does not own those.
pub fn live_staged_files() -> Vec<PathBuf> {
    LIVE_STAGED_FILES
        .lock()
        .map(|paths| paths.clone())
        .unwrap_or_default()
}

fn forget_staged(path: &Path) {
    if let Ok(mut paths) = LIVE_STAGED_FILES.lock() {
        paths.retain(|known| known != path);
    }
}

/// A file we wrote into the launch tempdir. Drop = best-effort unlink.
pub struct TempLaunchFile {
    path: PathBuf,
}

impl TempLaunchFile {
    /// Create a fresh launch file under our managed launch tempdir.
    /// `extension` is appended (no dot), e.g. `"sapc"`. Returns `Err`
    /// on any I/O failure - the caller surfaces this as a toast and
    /// aborts the launch.
    pub fn create(extension: &str, contents: &[u8]) -> io::Result<Self> {
        let dir = launch_dir()?;
        Self::create_in(&dir, extension, contents)
    }

    /// Same as `create`, but writes into a caller-provided directory.
    /// Used by the test suite to keep parallel tests from racing on a
    /// shared real tempdir; production always goes through `create`.
    pub(crate) fn create_in(dir: &Path, extension: &str, contents: &[u8]) -> io::Result<Self> {
        let name = format!("launch-{}.{}", Uuid::new_v4(), extension);
        let path = dir.join(name);

        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let mut file = opts.open(&path)?;
        // Register before the first fallible write, for the same reason the
        // handle is constructed here: from this point the path exists on
        // disk, and everything that might have to remove it needs to be able
        // to name it. That includes a signal handler, which cannot reach the
        // handle.
        if let Ok(mut paths) = LIVE_STAGED_FILES.lock() {
            paths.push(path.clone());
        }
        // Take ownership before the first fallible write. `Drop` unlinks, so
        // constructing only after `write_all` and `sync_all` succeeded left a
        // file holding a prefix of the body on any mid-write failure, and that
        // prefix can already include the password.
        let handle = Self { path };
        file.write_all(contents)?;
        file.sync_all()?;
        Ok(handle)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempLaunchFile {
    fn drop(&mut self) {
        // Best-effort. The scheduled-cleanup task is the primary path;
        // this is the safety net for early-drop (lock / quit / error
        // recovery). Errors are intentionally swallowed - there's
        // nothing the user can do about a failing unlink at this
        // point, and logging the path or content here would defeat
        // the whole "no body in logs" rule.
        let _ = std::fs::remove_file(&self.path);
        forget_staged(&self.path);
    }
}

/// Resolve (and lazily create) the per-user launch tempdir. All launch
/// payloads land here, and `sweeper::purge_all()` wipes the whole
/// thing on lock/quit. Idempotent - safe to call from `AppShell::new`
/// before we know if we'll ever launch anything.
pub fn launch_dir() -> io::Result<PathBuf> {
    let mut path = launch_base_dir();
    path.push(format!("ferrispass-launch-{}", instance_tag()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        // Create atomically with 0700 - no chmod-after-create window in
        // which the directory is briefly listable by other users.
        match std::fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        verify_launch_dir(&path)?;
    }
    #[cfg(not(unix))]
    if !path.exists() {
        std::fs::create_dir_all(&path)?;
    }
    Ok(path)
}

/// A pre-existing launch dir cannot be trusted: it lives under a sometimes
/// world-writable parent (the `/tmp` fallback) with a predictable name, so
/// another local user may have planted a symlink or pre-created it - as the
/// directory's owner they could swap or unlink payloads between our write
/// and the target app's open, regardless of the payload files' 0600 mode.
/// Require a real directory owned by this uid; tighten loose permissions.
#[cfg(unix)]
fn verify_launch_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "launch path exists but is not a real directory",
        ));
    }
    if meta.uid() != process_uid() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "launch directory is owned by another user",
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        // Ours but loosened (or created by an older build): tighten
        // instead of failing.
        let mut perms = meta.permissions();
        perms.set_mode(0o700);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(())
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn process_uid() -> u32 {
    // SAFETY: getuid() is async-signal-safe, takes no arguments, and
    // cannot fail on POSIX.
    unsafe { libc::getuid() }
}

/// Base directory for cleartext launch payloads. `std::env::temp_dir()`
/// is normally the right macOS per-user temp root (`/var/folders/.../T`),
/// but it is environment-driven. If a user or launcher accidentally points
/// `TMPDIR` at a synced folder, keep secrets out of cloud storage and fall
/// back to the local system temp root.
fn launch_base_dir() -> PathBuf {
    let candidate = std::env::temp_dir();
    if is_cloud_storage_path(&candidate) {
        fallback_temp_dir()
    } else {
        candidate
    }
}

#[cfg(unix)]
fn fallback_temp_dir() -> PathBuf {
    PathBuf::from("/tmp")
}

#[cfg(not(unix))]
fn fallback_temp_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Temp"))
}

fn is_cloud_storage_path(path: &Path) -> bool {
    let components = path
        .components()
        .map(|component| component.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect::<Vec<_>>();
    components
        .windows(2)
        .any(|pair| pair[0] == "mobile documents" && pair[1] == "com~apple~clouddocs")
        || components.iter().any(|name| {
            name == "cloudstorage"
                || name.starts_with("onedrive")
                || name.contains("onedrive -")
                || name == "icloud drive"
                || name == "dropbox"
                || name == "google drive"
                || name == "box sync"
        })
}

/// The tag in the launch directory's name. In the app it is the user's tag.
/// A unit test process adds its own id, so the tests that lock or quit clear
/// a directory of their own and never the one a running FerrisPass stages
/// its payloads in.
fn instance_tag() -> String {
    #[cfg(not(test))]
    {
        user_tag()
    }
    #[cfg(test)]
    {
        format!("{}-test-{}", user_tag(), std::process::id())
    }
}

/// Stable per-user tag mixed into the tempdir name, so two accounts on a
/// shared machine get their own subdir instead of racing for one path that
/// `0700` then locks the loser out of.
///
/// The uid, not `$USER`. The old comment claimed `unsafe` had to be avoided
/// here, but `process_uid` already wraps `getuid` a few lines up. `$USER` is
/// also environment-driven and passes through `sanitize`, so `user.name` and
/// `username` collapsed to the same tag and one of those accounts lost the
/// launch feature entirely.
fn user_tag() -> String {
    #[cfg(unix)]
    {
        process_uid().to_string()
    }
    #[cfg(not(unix))]
    {
        let user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "anon".to_string());
        sanitize(&user)
    }
}

/// Strip anything that would be questionable in a directory name.
#[cfg(test)]
mod tests {
    use super::*;

    /// `create_in` writes the bytes verbatim, then `Drop` unlinks the
    /// file. Together those two halves are the entire contract the
    /// launchers depend on. Uses an isolated tempdir per test to keep
    /// parallel runs from racing on the production launch_dir.
    #[test]
    fn create_then_drop_unlinks() {
        let dir = ::tempfile::TempDir::new().expect("tempdir");
        let body = b"conn=test&pass=hunter2";
        let path = {
            let f = TempLaunchFile::create_in(dir.path(), "sapc", body).expect("create");
            let path = f.path().to_path_buf();
            assert!(path.exists(), "file must exist while handle alive");
            assert_eq!(std::fs::read(&path).expect("read"), body);
            path
        };
        assert!(
            !path.exists(),
            "file must be unlinked once the handle is dropped"
        );
    }

    /// Two creates in the same directory don't collide - UUID-suffixed
    /// names are unique. This is also what defends against multiple
    /// rapid launches stomping each other's files.
    #[test]
    fn two_creates_do_not_collide() {
        let dir = ::tempfile::TempDir::new().expect("tempdir");
        let a = TempLaunchFile::create_in(dir.path(), "sapc", b"a").expect("create a");
        let b = TempLaunchFile::create_in(dir.path(), "sapc", b"b").expect("create b");
        assert_ne!(a.path(), b.path());
        assert!(a.path().exists() && b.path().exists());
    }

    #[cfg(unix)]
    #[test]
    fn file_permissions_are_user_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = ::tempfile::TempDir::new().expect("tempdir");
        let f = TempLaunchFile::create_in(dir.path(), "sapc", b"x").expect("create");
        let mode = std::fs::metadata(f.path())
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "launch payload must be user-only");
    }

    /// The tag has to separate two accounts on a shared machine. `$USER` did
    /// not: it was sanitized to alphanumerics, so `user.name` and `username`
    /// produced the same directory and the second account was locked out of
    /// the launch feature by the first one's 0700.
    #[cfg(unix)]
    #[test]
    fn the_instance_tag_is_the_uid() {
        assert_eq!(user_tag(), process_uid().to_string());
    }

    /// Locking and quitting remove the whole launch directory. A test doing
    /// that in the directory the app uses deletes the payloads a running
    /// FerrisPass staged there.
    #[test]
    fn tests_use_a_launch_dir_of_their_own() {
        let dir = (0..100)
            .find_map(|_| match launch_dir() {
                Ok(dir) => Some(dir),
                // Another test in this process locked or quit just then.
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => panic!("the test launch directory fails the checks: {error}"),
            })
            .expect("the test launch directory was removed on every try");
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_ne!(
            name,
            format!("ferrispass-launch-{}", user_tag()),
            "the tests share the launch directory of the app"
        );
        assert_eq!(
            name,
            format!(
                "ferrispass-launch-{}-test-{}",
                user_tag(),
                std::process::id()
            ),
            "not the launch directory of this test process"
        );
        #[cfg(unix)]
        assert_eq!(
            mode_after_loosening_the_launch_dir(),
            0o700,
            "launch_dir() did not tighten a loosened test launch directory"
        );
    }

    /// Loosens this process's launch directory to 0755, calls `launch_dir()`
    /// again and returns the mode it left. Shell tests in the same process
    /// lock and quit, which removes the directory at any moment, so a pass in
    /// which the directory was replaced starts over.
    #[cfg(unix)]
    fn mode_after_loosening_the_launch_dir() -> u32 {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let current = || match launch_dir() {
            Ok(dir) => std::fs::symlink_metadata(&dir).ok().map(|meta| (dir, meta)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => panic!("the test launch directory fails the checks: {error}"),
        };
        for _ in 0..100 {
            let Some((dir, before)) = current() else {
                continue;
            };
            if std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).is_err() {
                continue;
            }
            let Some((_, after)) = current() else {
                continue;
            };
            if after.ino() == before.ino() {
                return after.permissions().mode() & 0o777;
            }
        }
        panic!("the test launch directory was replaced on every pass");
    }

    #[cfg(unix)]
    #[test]
    fn launch_dir_verification_rejects_symlinks_and_files() {
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::TempDir::new().expect("tempdir");

        let file_path = tmp.path().join("a-file");
        std::fs::write(&file_path, b"x").expect("write file");
        assert!(verify_launch_dir(&file_path).is_err());

        let link_path = tmp.path().join("a-link");
        std::os::unix::fs::symlink(tmp.path(), &link_path).expect("symlink");
        assert!(verify_launch_dir(&link_path).is_err());

        // A directory we own with loose permissions is tightened, not rejected.
        let dir_path = tmp.path().join("loose-dir");
        std::fs::create_dir(&dir_path).expect("mkdir");
        std::fs::set_permissions(&dir_path, std::fs::Permissions::from_mode(0o755))
            .expect("loosen");
        verify_launch_dir(&dir_path).expect("owned dir passes");
        let mode = std::fs::metadata(&dir_path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[test]
    fn cloud_storage_paths_are_not_valid_launch_roots() {
        assert!(is_cloud_storage_path(Path::new(
            "/Users/alice/Library/CloudStorage/OneDrive-Contoso/T"
        )));
        assert!(is_cloud_storage_path(Path::new(
            "/Users/alice/OneDrive - Contoso/Documents"
        )));
        assert!(is_cloud_storage_path(Path::new(
            "/Users/alice/Library/Mobile Documents/com~apple~CloudDocs/T"
        )));
    }

    #[test]
    fn ordinary_temp_paths_are_valid_launch_roots() {
        assert!(!is_cloud_storage_path(Path::new("/var/folders/ab/cdef/T")));
        assert!(!is_cloud_storage_path(Path::new("/tmp")));
    }
}
