//! What comparing and merging a large vault takes. Not a check: the times
//! belong to a release build and to the Mac it runs on.

use std::time::{Duration, Instant};

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{Database, Entry, EntryId, History, Times, Value, fields};

use super::{Resolutions, apply_picks, diff};

const ENTRIES: usize = 5_000;
const VERSIONS: i64 = 10;

fn version(entry: &mut Entry, number: usize, version: i64, at: NaiveDateTime) {
    entry.set_unprotected(fields::TITLE, format!("Entry {number}"));
    entry.set_unprotected(fields::USERNAME, format!("user{number}@example.com"));
    entry.set_protected(fields::PASSWORD, format!("not-a-secret-{number}-{version}"));
    entry.set_unprotected(fields::URL, format!("https://example.com/{number}"));
    entry.set_unprotected(fields::NOTES, "A line that says nothing. ".repeat(8));
    entry.set_unprotected("Customer", format!("{version}"));
    entry.tags = vec!["work".into(), "shared".into()];
    entry.times.last_modification = Some(at);
}

fn vault(start: NaiveDateTime) -> (Database, Vec<EntryId>) {
    let mut db = Database::new();
    let mut ids = Vec::new();
    for number in 0..ENTRIES {
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        for at in 0..VERSIONS {
            version(&mut entry, number, at, start + TimeDelta::hours(at));
            let mut earlier: Entry = (*entry).clone();
            earlier.history = None;
            entry
                .history
                .get_or_insert_with(History::default)
                .add_entry(earlier);
        }
        version(
            &mut entry,
            number,
            VERSIONS,
            start + TimeDelta::hours(VERSIONS),
        );
        if number % 10 == 0 {
            entry.add_attachment("key.pem", Value::unprotected(vec![7; 4_096]));
        }
        ids.push(entry.id());
    }
    (db, ids)
}

fn change(db: &mut Database, ids: &[EntryId], at: NaiveDateTime) {
    for id in ids {
        let mut entry = db.entry_mut(*id).expect("the entry");
        let mut earlier: Entry = (*entry).clone();
        earlier.history = None;
        entry
            .history
            .get_or_insert_with(History::default)
            .add_entry(earlier);
        entry.set_unprotected(fields::NOTES, "Something else.");
        entry.times.last_modification = Some(at);
    }
}

fn median(mut runs: Vec<Duration>) -> Duration {
    runs.sort_unstable();
    runs[runs.len() / 2]
}

/// `cargo test --release --lib -- --ignored --nocapture a_large_vault_is_merged`
#[test]
#[ignore = "a measurement, for a release build"]
fn a_large_vault_is_merged() {
    let start = Times::now() - TimeDelta::days(30);
    let (base, ids) = vault(start);
    let (mut here, mut there) = (base.clone(), base.clone());
    change(&mut here, &ids[..250], start + TimeDelta::days(2));
    change(&mut there, &ids[4_000..4_250], start + TimeDelta::days(3));
    for (name, here, there) in [("the same", &base, &base), ("500 changed", &here, &there)] {
        let (mut diffs, mut merges) = (Vec::new(), Vec::new());
        for _ in 0..7 {
            let started = Instant::now();
            let report = diff(here, there);
            diffs.push(started.elapsed());
            assert!(!report.needs_a_decision());
            let started = Instant::now();
            let merged = apply_picks(here, there, &Resolutions::default(), &report);
            merges.push(started.elapsed());
            assert_eq!(
                merged.expect("the merge").iter_all_entries().count(),
                ENTRIES
            );
        }
        eprintln!(
            "{name}: compare {:?}, merge {:?}",
            median(diffs),
            median(merges)
        );
    }
}
