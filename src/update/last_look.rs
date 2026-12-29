//! When FerrisPass last asked for updates and got an answer, and the newest
//! version it heard of. The settings say "There is nothing newer" from this,
//! also after a restart, so it is kept in a small file of its own.
//!
//! A look that failed is not written down: it found out nothing, and the time
//! of the one before it is still the right one.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::info::UpdateInfo;
use super::notes::{self, WhatsNewError};

const FILE_NAME: &str = "last-update-look.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastLook {
    /// Seconds since 1970.
    looked_at: u64,
    /// The newest version there was: the one that was found, or else the one
    /// that asked.
    newest: String,
}

impl LastLook {
    /// `found` is what the look brought, `running` the version that looked.
    pub(crate) fn now(found: Option<&UpdateInfo>, running: &str) -> Self {
        let now = crate::app::time::wall_clock();
        Self {
            looked_at: now
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            newest: found.map_or(running, |info| &info.version).to_owned(),
        }
    }

    pub fn at(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(self.looked_at)
    }

    /// The version it found, if that is newer than `running`. `None` is the
    /// one case in which nothing newer is known to exist.
    pub fn newer_than(&self, running: &str) -> Option<&str> {
        let same_or_older = match (Version::parse(&self.newest), Version::parse(running)) {
            (Ok(newest), Ok(running)) => newest <= running,
            // Never claim what cannot be compared.
            _ => self.newest == running,
        };
        (!same_or_older).then_some(self.newest.as_str())
    }
}

/// `None` when FerrisPass has never looked, or the file is not ours to read.
pub fn load() -> Option<LastLook> {
    load_in(&notes::app_support_dir().ok()?)
}

pub(super) fn save(look: &LastLook) -> Result<(), WhatsNewError> {
    save_in(&notes::app_support_dir()?, look)
}

fn load_in(dir: &Path) -> Option<LastLook> {
    let text = std::fs::read_to_string(dir.join(FILE_NAME)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_in(dir: &Path, look: &LastLook) -> Result<(), WhatsNewError> {
    notes::write_json(dir, FILE_NAME, look)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn found(version: &str) -> UpdateInfo {
        UpdateInfo {
            version: version.into(),
            notes: String::new(),
            pub_date: None,
            candidate_id: None,
            news: Vec::new(),
        }
    }

    #[test]
    fn nothing_newer_is_said_only_when_it_is_so() {
        let nothing = LastLook::now(None, "1.0.0");
        assert_eq!(nothing.newer_than("1.0.0"), None);
        // Went back to an older version since.
        assert_eq!(nothing.newer_than("0.9.5"), Some("1.0.0"));

        let one = LastLook::now(Some(&found("1.1.0")), "1.0.0");
        assert_eq!(one.newer_than("1.0.0"), Some("1.1.0"));
        // Installed since.
        assert_eq!(one.newer_than("1.1.0"), None);
        assert_eq!(one.newer_than("1.1.1"), None);
        assert_eq!(one.newer_than("1.1.0-beta.1"), Some("1.1.0"));
        assert_eq!(one.newer_than("not a version"), Some("1.1.0"));
    }

    #[test]
    fn a_look_survives_its_file_and_a_damaged_file_is_no_look() {
        let dir = TempDir::new().unwrap();
        assert_eq!(load_in(dir.path()), None);
        let look = LastLook::now(Some(&found("1.1.0")), "1.0.0");
        save_in(dir.path(), &look).unwrap();
        assert_eq!(load_in(dir.path()), Some(look));
        for damaged in ["{", "{}", "{\"looked_at\":-1,\"newest\":\"1\"}"] {
            std::fs::write(dir.path().join(FILE_NAME), damaged).unwrap();
            assert_eq!(load_in(dir.path()), None, "{damaged}");
        }
    }
}
