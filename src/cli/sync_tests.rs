//! `sync now` with a copy in a folder that stands in for iCloud Drive.

use chrono::{NaiveDateTime, TimeDelta};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{Database, Times, fields};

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
        let folder = tempfile::tempdir().expect("a folder");
        let drive = folder.path().join("drive");
        std::fs::create_dir(&drive).expect("the drive");
        icloud::fake_drive::add(&drive);
        let (here, there) = (folder.path().join("vault.kdbx"), drive.join("vault.kdbx"));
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
        let file = write(&here, &database);
        let mut entry = database.entry_mut(id).expect("the entry");
        entry.set_protected(fields::PASSWORD, "theirs");
        entry.times.last_modification = Some(hours_ago(5));
        write(&there, &database);
        let bookmark = icloud::create_bookmark(&there).expect("a bookmark");
        let here = here.canonicalize().expect("the vault");
        let mut settings = SyncConfig::new_icloud(here.clone(), there, bookmark, file);

        let open = || KeePassRepository::open_with_password(&here, PASSWORD).expect("it opens");
        let now = |plan_token: Option<String>| {
            let args = SyncNow {
                commit: plan_token.is_some(),
                plan_token,
                input_fd: 0,
                ask_all: true,
            };
            execute_sync(&args, &mut open(), &here).expect("a sync")
        };
        let mut token = None;
        for (together, status) in [(None, "conflict"), (Some(hours_ago(7)), "ready")] {
            settings.last_exchange = LastExchange::at(together);
            config::save(&settings).expect("the settings");
            let plan = now(None);
            assert_eq!(plan["status"], status);
            token = plan["plan_token"].as_str().map(str::to_string);
        }
        let before = Times::now();
        assert_eq!(now(token)["status"], "synced");
        let settings = config::load(&here).expect("the settings").expect("a sync");
        let noted = settings.last_exchange.time().expect("a time");
        if seconds < 0 {
            assert!(noted <= hours_ago(1), "as the vault was saved");
        } else {
            assert!(before <= noted && noted <= Times::now(), "the look");
        }
        let saved = open();
        let entry = saved.database().entry(id).expect("the entry");
        assert_eq!(entry.get_password(), Some("theirs"));
    }
}
