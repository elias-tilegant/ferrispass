//! `sync now` with a copy in a folder that stands in for iCloud Drive.

use chrono::{NaiveDateTime, TimeDelta};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{Database, Entry, EntryId, Times, fields};

use super::*;
use crate::keepass::{KeePassRepository, StoppedClock};
use crate::sync::config::{self, LastExchange, SyncConfig, local_revision};
use crate::sync::icloud;
use crate::ui::windows::panel::tests::run_in_own_home;

const PASSWORD: &str = "pw";

fn hours_ago(hours: i64) -> NaiveDateTime {
    Times::now() - TimeDelta::hours(hours)
}

fn write(path: &Path, database: &Database) -> String {
    let mut bytes = Vec::new();
    let key = keepass::DatabaseKey::new().with_password(PASSWORD);
    database.save(&mut bytes, key).expect("the bytes");
    std::fs::write(path, &bytes).expect("the file");
    local_revision(&bytes)
}

fn open(path: &Path) -> VaultDocument {
    KeePassRepository::open_with_password(path, PASSWORD).expect("it opens")
}

/// A vault with one entry.
fn vault() -> (Database, EntryId) {
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected(fields::TITLE, "Bank");
    entry.set_protected(fields::PASSWORD, "first");
    entry.times.last_modification = Some(hours_ago(9));
    let id = entry.id();
    (database, id)
}

/// The vault on this Mac and its copy in the cloud.
struct Synced {
    _folder: tempfile::TempDir,
    here: PathBuf,
    there: PathBuf,
    settings: SyncConfig,
}

impl Synced {
    /// Nothing says that anything was sent yet.
    fn new(ours: &Database, theirs: &Database) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let drive = folder.path().join("drive");
        std::fs::create_dir(&drive).expect("the drive");
        icloud::fake_drive::add(&drive);
        let (here, there) = (folder.path().join("vault.kdbx"), drive.join("vault.kdbx"));
        write(&here, ours);
        write(&there, theirs);
        let bookmark = icloud::create_bookmark(&there).expect("a bookmark");
        let here = here.canonicalize().expect("the vault");
        let at_first = String::new();
        let settings = SyncConfig::new_icloud(here.clone(), there.clone(), bookmark, at_first);
        Self {
            _folder: folder,
            here,
            there,
            settings,
        }
    }

    /// What the settings say was sent last, and when both were the same.
    fn know(&mut self, sent: String, together: Option<NaiveDateTime>) {
        self.settings.uploaded_local_revision = Some(sent);
        self.settings.last_exchange = LastExchange::at(together);
        config::save(&self.settings).expect("the settings");
    }

    fn sync(&self, plan: Option<&Value>) -> Value {
        let args = SyncNow {
            commit: plan.is_some(),
            plan_token: plan.map(|plan| plan["plan_token"].as_str().expect("a token").into()),
            input_fd: 0,
            ask_all: true,
        };
        execute_sync(&args, &mut open(&self.here), &self.here).expect("a sync")
    }
}

/// Only the copy has a new password since both were the same. No version says
/// so, but the settings do, and nobody is asked. Afterwards both are the same
/// again: since the look at the copy, or since the vault was as it is in the
/// file if that is the earlier one.
#[test]
fn the_last_exchange_is_known_and_noted() {
    if !run_in_own_home(module_path!(), "the_last_exchange_is_known_and_noted") {
        return;
    }
    let clock = StoppedClock::stop();
    for seconds in [-3_600, 3_600 + 60] {
        clock.goes_on(seconds);
        let (ours, id) = vault();
        let mut theirs = ours.clone();
        let mut entry = theirs.entry_mut(id).expect("the entry");
        entry.set_protected(fields::PASSWORD, "theirs");
        entry.times.last_modification = Some(hours_ago(5));
        let mut vault = Synced::new(&ours, &theirs);
        let sent = local_revision(&std::fs::read(&vault.here).expect("the vault"));

        vault.know(sent.clone(), None);
        assert_eq!(vault.sync(None)["status"], "conflict");
        vault.know(sent, Some(hours_ago(7)));
        let plan = vault.sync(None);
        assert_eq!(plan["status"], "ready");
        let before = Times::now();
        assert_eq!(vault.sync(Some(&plan))["status"], "synced");
        let settings = config::load(&vault.here).expect("the settings");
        let noted = settings.expect("a sync").last_exchange.time();
        let noted = noted.expect("a time");
        if seconds < 0 {
            assert!(noted <= hours_ago(1), "as the vault was saved");
        } else {
            assert!(before <= noted && noted <= Times::now(), "the look");
        }
        let saved = open(&vault.here);
        let entry = saved.database().entry(id).expect("the entry");
        assert_eq!(entry.get_password(), Some("theirs"));
    }
}

/// A title was changed in both, there later. The one from here is an earlier
/// version after that, and the cloud gets it, once. If only the copy there was
/// changed, nothing is sent.
#[test]
fn what_lost_by_its_time_is_sent_as_an_earlier_version() {
    if !run_in_own_home(
        module_path!(),
        "what_lost_by_its_time_is_sent_as_an_earlier_version",
    ) {
        return;
    }
    for is_changed_here in [true, false] {
        let (base, id) = vault();
        let with = |title: &str, hours: i64| {
            let mut db = base.clone();
            let mut entry = db.entry_mut(id).expect("the entry");
            let before = Entry::clone(&entry);
            entry.history.get_or_insert_default().add_entry(before);
            entry.set_unprotected(fields::TITLE, title);
            entry.times.last_modification = Some(hours_ago(hours));
            db
        };
        let ours = if is_changed_here {
            with("Ours", 5)
        } else {
            base.clone()
        };
        let mut vault = Synced::new(&ours, &with("Theirs", 3));
        vault.know(local_revision(b"sent before"), None);

        for is_sent in [is_changed_here, false] {
            let plan = vault.sync(None);
            assert_eq!(plan["status"], "ready");
            assert_eq!(plan["would_upload"], is_sent);
            assert_eq!(vault.sync(Some(&plan))["uploaded"], is_sent);
        }
        let titles = |path: &Path| -> Vec<String> {
            let vault = open(path);
            let entry = vault.database().entry(id).expect("the entry");
            let title = |entry: &Entry| entry.get_title().unwrap_or_default().into();
            let before = entry.history.iter().flat_map(|all| all.get_entries());
            std::iter::once(title(&entry))
                .chain(before.map(title))
                .collect()
        };
        let every: &[&str] = if is_changed_here {
            &["Theirs", "Bank", "Ours"]
        } else {
            &["Theirs", "Bank"]
        };
        assert_eq!(titles(&vault.here), every);
        assert_eq!(titles(&vault.there), every);
    }
}
