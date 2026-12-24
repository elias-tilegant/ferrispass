//! Persistent index of "which vault paths have a biometric
//! enrolment". Lives next to `settings.json` and `recent.json` under
//! the platform's app-support directory. **Contents are deliberately
//! minimal** - only the vault path, a UUID, the keyfile path that
//! applied at enrolment time, and a timestamp. **Never** a password
//! or any vault contents; passwords live in the OS keychain under the
//! UUID.
//!
//! Atomic-write pattern mirrors [`crate::app::recents`] and
//! [`crate::app::settings`]: temp file in the same directory, fsync,
//! rename over the target.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::biometric::EnrollmentId;

const FILE_NAME: &str = "biometric.json";

/// One per-vault enrolment. `id` is the stable key into the OS
/// keychain; `keyfile` is the path the user had selected when they
/// enrolled (we keep it here rather than re-deriving via
/// `KeePassRepository::suggested_keyfile` so a user who had a custom
/// keyfile at enrolment time doesn't silently lose it on next
/// unlock).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiometricEnrollment {
    pub id: EnrollmentId,
    #[serde(default)]
    pub keyfile: Option<PathBuf>,
    pub enrolled_at: DateTime<Local>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct OnDisk {
    #[serde(default)]
    vaults: HashMap<PathBuf, BiometricEnrollment>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    outdated: BTreeSet<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct BiometricRegistry {
    entries: HashMap<PathBuf, BiometricEnrollment>,
    /// The vaults whose password in the keychain is from before their master
    /// password was changed, because macOS did not let go of it. It opens
    /// nothing any more. Known until it is renewed or deleted.
    outdated: BTreeSet<PathBuf>,
}

#[derive(Debug, Error)]
pub enum RegistryError {
    #[error("could not locate app-support directory: {0}")]
    NoSupportDir(String),

    #[error("io error on {0}: {1}")]
    Io(PathBuf, #[source] io::Error),

    #[error("could not serialise biometric registry: {0}")]
    Serialize(#[source] serde_json::Error),
}

impl RegistryError {
    /// What went wrong, without the path the error is about, which names the
    /// user's folder.
    pub fn cause(&self) -> String {
        match self {
            Self::NoSupportDir(_) => "no application support folder".to_string(),
            Self::Io(_, error) => match error.raw_os_error() {
                Some(code) => format!("os error {code}"),
                None => error.kind().to_string(),
            },
            Self::Serialize(_) => "could not be serialised".to_string(),
        }
    }
}

impl BiometricRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lookup helper for the unlock screen. Returns the matching
    /// enrolment for the *current pending* vault path.
    pub fn get(&self, path: &Path) -> Option<&BiometricEnrollment> {
        self.entries.get(path)
    }

    /// Idempotent: re-enrolling the same path overwrites the prior
    /// entry (caller is expected to `forget` the keychain item under
    /// the *old* id first, otherwise the previous keychain entry is
    /// orphaned).
    pub fn upsert(&mut self, path: PathBuf, enrollment: BiometricEnrollment) {
        self.outdated.remove(&path);
        self.entries.insert(path, enrollment);
    }

    /// Returns the removed enrolment, if any, so the caller can use
    /// its `id` to also delete the matching keychain item.
    pub fn remove(&mut self, path: &Path) -> Option<BiometricEnrollment> {
        self.outdated.remove(path);
        self.entries.remove(path)
    }

    pub fn is_outdated(&self, path: &Path) -> bool {
        self.outdated.contains(path)
    }

    /// Whether the password in the keychain for `path` still fits, for a vault
    /// that has one there. Returns whether that is news.
    pub fn note_outdated(&mut self, path: &Path, outdated: bool) -> bool {
        if outdated && self.entries.contains_key(path) {
            self.outdated.insert(path.to_path_buf())
        } else {
            self.outdated.remove(path)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&PathBuf, &BiometricEnrollment)> {
        self.entries.iter()
    }
}

/// Read the registry from the platform's app-support dir. Same
/// "treat missing/corrupt as empty" policy as `recents::load` and
/// `settings::load` - startup must never block on a stray file.
pub fn load() -> Result<BiometricRegistry, RegistryError> {
    let dir = crate::sync::config::app_support_dir()
        .map_err(|e| RegistryError::NoSupportDir(e.to_string()))?;
    load_in(&dir)
}

/// Best-effort load used by `AppState::with_resume`. Swallows errors
/// the same way `recents::load_pruned` does: the registry is a
/// quality-of-life feature, not load-bearing for startup.
pub fn load_or_default() -> BiometricRegistry {
    load().unwrap_or_default()
}

pub fn save(registry: &BiometricRegistry) -> Result<(), RegistryError> {
    let dir = crate::sync::config::app_support_dir()
        .map_err(|e| RegistryError::NoSupportDir(e.to_string()))?;
    save_in(&dir, registry)
}

pub(crate) fn load_in(dir: &Path) -> Result<BiometricRegistry, RegistryError> {
    let path = dir.join(FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<OnDisk>(&text) {
            Ok(disk) => Ok(BiometricRegistry {
                entries: disk.vaults,
                outdated: disk.outdated,
            }),
            // Corrupt file: don't brick the app. Treat as empty;
            // the next enrol overwrites it.
            Err(_) => Ok(BiometricRegistry::default()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BiometricRegistry::default()),
        Err(e) => Err(RegistryError::Io(path, e)),
    }
}

pub(crate) fn save_in(dir: &Path, registry: &BiometricRegistry) -> Result<(), RegistryError> {
    // One at a time: the temporary file always has the same name.
    static SAVING: Mutex<()> = Mutex::new(());
    let _saving = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
    fs::create_dir_all(dir).map_err(|e| RegistryError::Io(dir.to_path_buf(), e))?;
    let target = dir.join(FILE_NAME);
    let tmp = {
        let mut buf = target.as_os_str().to_owned();
        buf.push(".tmp");
        PathBuf::from(buf)
    };

    let disk = OnDisk {
        vaults: registry.entries.clone(),
        outdated: registry.outdated.clone(),
    };
    let text = serde_json::to_string_pretty(&disk).map_err(RegistryError::Serialize)?;

    {
        let mut file = fs::File::create(&tmp).map_err(|e| RegistryError::Io(tmp.clone(), e))?;
        use std::io::Write as _;
        file.write_all(text.as_bytes())
            .map_err(|e| RegistryError::Io(tmp.clone(), e))?;
        file.sync_all()
            .map_err(|e| RegistryError::Io(tmp.clone(), e))?;
    }
    fs::rename(&tmp, &target).map_err(|e| RegistryError::Io(target, e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    /// The cause goes to the log, which names no folder.
    #[test]
    fn the_cause_of_an_error_names_no_path() {
        const PLACE: &str = "/Users/someone/team.kdbx";
        let denied = io::Error::from_raw_os_error(13);
        for (error, cause) in [
            (RegistryError::Io(PLACE.into(), denied), "os error 13"),
            (
                RegistryError::Io(PLACE.into(), io::ErrorKind::TimedOut.into()),
                "timed out",
            ),
            (
                RegistryError::NoSupportDir(PLACE.into()),
                "no application support folder",
            ),
        ] {
            assert!(error.to_string().contains(PLACE));
            assert_eq!(error.cause(), cause);
        }
    }

    fn sample(path: &str) -> (PathBuf, BiometricEnrollment) {
        (
            PathBuf::from(path),
            BiometricEnrollment {
                id: EnrollmentId::new_random(),
                keyfile: None,
                enrolled_at: Local::now(),
            },
        )
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = TempDir::new().unwrap();
        let mut reg = BiometricRegistry::new();
        let (path, enrol) = sample("/tmp/a.kdbx");
        reg.upsert(path.clone(), enrol.clone());
        save_in(dir.path(), &reg).unwrap();

        let loaded = load_in(dir.path()).unwrap();
        assert_eq!(loaded.get(&path), Some(&enrol));
    }

    /// Two threads that save at once must not take the temporary file away
    /// from each other, as the tests of one process did.
    #[test]
    fn it_is_saved_from_several_threads() {
        let dir = TempDir::new().unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..25 {
                        save_in(dir.path(), &BiometricRegistry::new()).unwrap();
                    }
                });
            }
        });
    }

    #[test]
    fn load_missing_returns_empty() {
        let dir = TempDir::new().unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn load_corrupt_returns_empty_not_error() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(FILE_NAME), "{ not json").unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert!(loaded.is_empty());
    }

    #[test]
    fn remove_returns_prior_enrollment_for_keychain_cleanup() {
        let mut reg = BiometricRegistry::new();
        let (path, enrol) = sample("/tmp/a.kdbx");
        reg.upsert(path.clone(), enrol.clone());
        let removed = reg.remove(&path).expect("entry must exist");
        assert_eq!(removed.id, enrol.id);
        assert!(reg.remove(&path).is_none(), "double-remove must be no-op");
    }

    /// Security invariant: the on-disk JSON must only ever carry the
    /// allowlisted, non-secret fields. An allowlist (rather than a
    /// "doesn't contain the word password" substring check) is the
    /// robust form: it fails the moment *any* new field appears -
    /// including one named `master`, `credential`, `token`, etc. -
    /// forcing a deliberate review of whether it's safe to persist.
    #[test]
    fn serialised_json_has_only_allowlisted_fields() {
        let dir = TempDir::new().unwrap();
        let mut reg = BiometricRegistry::new();
        let (path, enrol) = sample("/tmp/a.kdbx");
        reg.upsert(path, enrol);
        save_in(dir.path(), &reg).unwrap();
        let text = fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();

        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        // Top level: { "vaults": { "<path>": { ...enrolment... } } }
        let top: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(top, vec!["vaults"], "unexpected top-level keys: {top:?}");

        let vaults = value["vaults"].as_object().unwrap();
        for (_path, enrol) in vaults {
            let mut keys: Vec<&str> = enrol
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            keys.sort_unstable();
            assert_eq!(
                keys,
                vec!["enrolled_at", "id", "keyfile"],
                "biometric.json enrolment carries a non-allowlisted field - \
                 review whether it leaks anything secret before adding it. Got: {keys:?}"
            );
        }
    }

    /// It outlives a restart, and goes with the password it is about.
    #[test]
    fn a_password_that_opens_nothing_any_more_stays_known() {
        let dir = TempDir::new().unwrap();
        let (one, two) = (Path::new("/tmp/one.kdbx"), Path::new("/tmp/two.kdbx"));
        let enrolled = || BiometricEnrollment {
            id: EnrollmentId::new_random(),
            keyfile: None,
            enrolled_at: Local::now(),
        };
        let mut registry = BiometricRegistry::new();
        registry.upsert(one.into(), enrolled());
        assert!(registry.note_outdated(one, true));
        assert!(!registry.note_outdated(one, true), "that is no news");
        assert!(!registry.note_outdated(two, true), "it has none there");
        save_in(dir.path(), &registry).unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert!(loaded.is_outdated(one) && !loaded.is_outdated(two));

        registry.upsert(one.into(), enrolled());
        assert!(!registry.is_outdated(one), "it is a new one");
        registry.note_outdated(one, true);
        registry.remove(one);
        assert!(!registry.is_outdated(one), "it is gone");
    }

    #[test]
    fn entries_with_keyfile_roundtrip() {
        let dir = TempDir::new().unwrap();
        let mut reg = BiometricRegistry::new();
        let enrol = BiometricEnrollment {
            id: EnrollmentId::new_random(),
            keyfile: Some(PathBuf::from("/tmp/a.key")),
            enrolled_at: Local::now(),
        };
        reg.upsert(PathBuf::from("/tmp/a.kdbx"), enrol.clone());
        save_in(dir.path(), &reg).unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert_eq!(
            loaded.get(Path::new("/tmp/a.kdbx")).unwrap().keyfile,
            Some(PathBuf::from("/tmp/a.key"))
        );
    }
}
