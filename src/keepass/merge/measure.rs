//! What comparing and merging a large vault takes. Not a check: the times
//! belong to a release build and to the Mac it runs on.

use std::cell::Cell;
use std::time::{Duration, Instant};

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{
    CustomDataItem, CustomDataValue, Database, Entry, EntryId, History, Times, Value, fields,
};

use super::{Answers, Resolutions, Side, apply, apply_picks, diff};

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

/// One entry with this many versions.
fn with_versions(many: usize, kind: Versions) -> [Database; 2] {
    let start = Times::now() - TimeDelta::days(3_000);
    let mut db = Database::new();
    let id = db.root_mut().add_entry().id();
    [0, 1].map(|side| {
        let mut db = db.clone();
        let mut entry = db.entry_mut(id).expect("the entry");
        let versions = (0..many).map(|number| {
            let mut version: Entry = (*entry).clone();
            version.set_unprotected(fields::TITLE, "An entry");
            let password = match kind {
                Versions::WithoutATime | Versions::NeverTheSameTime => 0,
                Versions::InCommon => number,
                Versions::AllOfOneTime | Versions::Answered => 2 * number + side,
                Versions::AnsweredAllTheSame => side,
            };
            version.set_protected(fields::PASSWORD, format!("not-a-secret-{password}"));
            let minutes = (2 * number + side) as i64;
            version.times.last_modification = match kind {
                Versions::WithoutATime => None,
                Versions::NeverTheSameTime => Some(start + TimeDelta::minutes(minutes)),
                Versions::InCommon => Some(start + TimeDelta::minutes(number as i64)),
                _ => Some(start),
            };
            version
        });
        let mut history = History::default();
        for version in versions.collect::<Vec<_>>().into_iter().rev() {
            history.add_entry(version);
        }
        entry.history = Some(history);
        entry.set_unprotected(fields::TITLE, "An entry");
        entry.set_protected(fields::PASSWORD, format!("not-a-secret-now-{side}"));
        if let Versions::Answered | Versions::AnsweredAllTheSame = kind {
            let time = start.and_utc().timestamp();
            let item = CustomDataItem {
                value: Some(CustomDataValue::String(format!(
                    "took {time} against {time}"
                ))),
                last_modification_time: None,
            };
            let key = format!("FerrisPass.Answer.{time}");
            entry.custom_data.insert(key, item);
        }
        if let Versions::AnsweredAllTheSame = kind {
            entry.set_protected(fields::PASSWORD, format!("not-a-secret-{side}"));
        }
        entry.times.last_modification = Some(start + TimeDelta::days(100 + side as i64));
        db
    })
}

#[derive(Clone, Copy, Debug)]
enum Versions {
    InCommon,
    WithoutATime,
    NeverTheSameTime,
    AllOfOneTime,
    /// The same, and somebody has written an answer about that time.
    Answered,
    AnsweredAllTheSame,
}

const EVERY: [Versions; 6] = [
    Versions::InCommon,
    Versions::WithoutATime,
    Versions::NeverTheSameTime,
    Versions::AllOfOneTime,
    Versions::Answered,
    Versions::AnsweredAllTheSame,
];

/// The shortest of three runs, so that something else on this Mac does not
/// count.
fn time_for(many: usize, kind: Versions) -> [Duration; 2] {
    let [mut ours, theirs] = with_versions(many, kind);
    ours.meta.history_max_items = Some(-1);
    let report = diff(&ours, &theirs);
    let mut answers = Answers::default();
    for question in report.questions() {
        answers.give(question.thing.clone(), Side::Local);
    }
    let shortest = |run: &dyn Fn()| {
        let runs = (0..3).map(|_| {
            let started = Instant::now();
            run();
            started.elapsed()
        });
        runs.min().expect("three runs")
    };
    let compares = shortest(&|| {
        diff(&ours, &theirs);
    });
    let merges = shortest(&|| {
        apply(&ours, &theirs, &answers, &report).expect("the merge");
    });
    [compares, merges]
}

/// Ten times as many versions take about ten times as long. If each is held
/// against each, they take a hundred times as long, and an entry that somebody
/// has changed every day for years stops the app.
#[test]
fn many_versions_take_as_long_as_they_are_many() {
    for kind in EVERY {
        let [few, many] = [200, 2_000].map(|many| time_for(many, kind));
        eprintln!("{kind:?}: {few:?} and {many:?}");
        for (few, many) in few.into_iter().zip(many) {
            assert!(many < few * 40, "{kind:?}: {few:?} and {many:?}");
        }
    }
}

thread_local! {
    static LOOKED: Cell<usize> = const { Cell::new(0) };
}

/// Each time a part of a version is looked at.
pub(super) fn looked() {
    LOOKED.set(LOOKED.get() + 1);
}

/// The same, counted. No other program on this Mac can change that.
#[test]
fn no_version_is_looked_at_once_for_each_other_one() {
    let looks = |many, kind| {
        let [ours, theirs] = with_versions(many, kind);
        LOOKED.set(0);
        diff(&ours, &theirs);
        LOOKED.get()
    };
    for kind in EVERY {
        let [few, many] = [100, 1_000].map(|many| looks(many, kind));
        assert!(few > 0 && many < few * 12, "{kind:?}: {few} and {many}");
    }
}
