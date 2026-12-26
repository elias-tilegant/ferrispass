//! What comparing and merging a large vault takes. Not a check: the times
//! belong to a release build and to the Mac it runs on.

use std::cell::Cell;
use std::time::{Duration, Instant};

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{
    CustomDataItem, CustomDataValue, Database, Entry, EntryId, History, Times, Value, fields,
};

use crate::keepass::document::ensure_recycle_bin;
use crate::keepass::history;

use super::deleted::{self, Record};
use super::{Answers, Known, Resolutions, Side, apply, apply_picks, compare, diff};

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
    // As a file is read.
    history::put_in_order(&mut db);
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

/// Comparing it while an answer waits puts a part of the two copies together
/// each time, and twice if somebody has decided something else meanwhile.
#[test]
#[ignore = "a measurement, for a release build"]
fn a_large_vault_is_compared_while_an_answer_waits() {
    let start = Times::now() - TimeDelta::days(30);
    let (base, ids) = vault(start);
    let [here, there] = [("ours", 2), ("theirs", 3)].map(|(password, day)| {
        let mut db = base.clone();
        let changed = &ids[250 * day as usize..][..250];
        change(&mut db, changed, start + TimeDelta::days(day));
        change(&mut db, &ids[..2], start + TimeDelta::days(day));
        for id in &ids[..2] {
            let mut entry = db.entry_mut(*id).expect("the entry");
            entry.set_protected(fields::PASSWORD, password);
        }
        db
    });
    let report = diff(&here, &there);
    assert_eq!(report.questions().len(), 2);
    let mut every = Answers::default();
    for question in report.questions() {
        every.give(question.thing.clone(), Side::Remote);
    }
    let decided = apply(&here, &there, &every, &report).expect("the merge");
    let mut one = Answers::default();
    one.give(report.questions()[0].thing.clone(), Side::Local);
    let [open, waiting] = [Answers::default(), one].map(|answers| {
        let mut known = Known::default();
        known.keep(&report, &answers);
        known
    });
    for (name, there, known) in [
        ("nothing waits", &there, &open),
        ("an answer waits", &there, &waiting),
        ("and is asked about again", &decided, &waiting),
    ] {
        let times = (0..7).map(|_| {
            let started = Instant::now();
            assert!(compare(&here, there, known).needs_a_decision());
            started.elapsed()
        });
        eprintln!("{name}: compare {:?}", median(times.collect()));
    }
}

/// 500 of them lie in the trash, and the other device has emptied it. The
/// versions of each are held against what the deletion knew.
#[test]
#[ignore = "a measurement, for a release build"]
fn a_large_vault_is_compared_after_the_trash_was_emptied() {
    let start = Times::now() - TimeDelta::days(30);
    let (mut base, ids) = vault(start);
    let bin = ensure_recycle_bin(&mut base);
    let thrown = &ids[..500];
    for (id, password) in thrown.iter().zip(0..) {
        let mut entry = base.entry_mut(*id).expect("the entry");
        history::archive(&mut entry);
        entry.set_protected(fields::PASSWORD, format!("in the trash {password}"));
        entry.move_to(bin).expect("the trash");
        let at = Some(start + TimeDelta::days(1));
        entry.times.last_modification = at;
        entry.times.location_changed = at;
    }
    let mut emptied = base.clone();
    let at = start + TimeDelta::days(2);
    for id in thrown {
        let entry = emptied.entry(*id).expect("the entry");
        let record = Record::of_entry(&entry, at);
        history::delete(emptied.entry_mut(*id).expect("the entry"));
        emptied.deleted_objects.insert(id.uuid(), Some(at));
        deleted::note(&mut emptied, [(id.uuid(), record)]);
    }
    // One more password in each, that the deletion has never heard of.
    let mut unheard_of = base.clone();
    for id in thrown {
        let mut entry = unheard_of.entry_mut(*id).expect("the entry");
        let versions = entry.history.take().expect("the versions");
        let mut versions = versions.get_entries().clone();
        let mut one = versions.last().expect("a version").clone();
        one.set_protected(fields::PASSWORD, "never sent");
        let time = &mut one.times.last_modification;
        *time = time.map(|time| time + TimeDelta::minutes(1));
        versions.push(one);
        entry.history = Some(history::history_of(versions));
    }
    history::put_in_order(&mut unheard_of);
    for (name, here, there) in [
        ("nobody has emptied it", &base, &base),
        ("emptied there", &base, &emptied),
        ("and something unheard of here", &unheard_of, &emptied),
    ] {
        let times = (0..15).map(|_| {
            let started = Instant::now();
            assert!(!diff(here, there).needs_a_decision());
            started.elapsed()
        });
        eprintln!("{name}: compare {:?}", median(times.collect()));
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
fn time_for([mut ours, theirs]: [Database; 2]) -> [Duration; 2] {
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
        is_as_long_as_many(&format!("{kind:?}"), 200, |many| with_versions(many, kind));
    }
}

/// Tried three times: a Mac that is busy with something else can take any time
/// for one of them.
fn is_as_long_as_many(what: &str, few: usize, vaults: impl Fn(usize) -> [Database; 2]) {
    let is_so = (0..3).any(|_| {
        let [few, many] = [few, 10 * few].map(|many| time_for(vaults(many)));
        eprintln!("{what}: {few:?} and {many:?}");
        few.into_iter().zip(many).all(|(few, many)| many < few * 40)
    });
    assert!(is_so, "{what}");
}

/// What a prepared file can have a hundred thousand of.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Fields,
    /// Each on one side only.
    OtherFields,
    PluginData,
    Settings,
    Icons,
}

/// One entry, or the vault itself, with many of a kind that somebody is asked
/// about.
fn with_many(many: usize, kind: Kind) -> [Database; 2] {
    let start = Times::now() - TimeDelta::days(30);
    let mut db = Database::new();
    let id = db.root_mut().add_entry().id();
    let mut icons = Vec::new();
    if let Kind::Icons = kind {
        let mut entry = db.entry_mut(id).expect("the entry");
        let pictures = (0..many).map(|number| number.to_le_bytes().to_vec());
        icons.extend(pictures.map(|picture| entry.set_icon_custom_new(picture).id()));
    }
    [0, 1].map(|side| {
        let mut db = db.clone();
        for id in &icons {
            db.custom_icon_mut(*id).expect("the icon").name = Some(format!("{side}"));
        }
        let item = || CustomDataItem {
            value: Some(CustomDataValue::String(format!("{side}"))),
            last_modification_time: None,
        };
        let mut entry = db.entry_mut(id).expect("the entry");
        entry.times.last_modification = Some(start);
        for number in 0..many {
            let key = format!("Number {number}");
            match kind {
                Kind::Fields => entry.set_protected(key, format!("not-a-secret-{side}")),
                Kind::OtherFields => entry.set_protected(format!("{key} {side}"), "not-a-secret"),
                Kind::PluginData => drop(entry.custom_data.insert(key, item())),
                Kind::Settings | Kind::Icons => break,
            }
        }
        if let Kind::Settings = kind {
            let data = (0..many).map(|number| (format!("Number {number}"), item()));
            db.meta.custom_data.extend(data);
        }
        db
    })
}

/// The same for everything else in a vault. Only attachments take longer, the
/// more there are: for each new one the library looks for a free number from
/// the first one on.
#[test]
fn many_of_one_kind_take_as_long_as_they_are_many() {
    for kind in [
        Kind::Fields,
        Kind::OtherFields,
        Kind::PluginData,
        Kind::Settings,
        Kind::Icons,
    ] {
        is_as_long_as_many(&format!("{kind:?}"), 500, |many| with_many(many, kind));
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
