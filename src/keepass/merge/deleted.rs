//! What was deleted for good on one side and is still there on the other.
//!
//! A deletion leaves an id and a time in the file, and that does not say which
//! version was deleted. Putting something into the trash is a change of its
//! own, so the time is always later than a change made elsewhere before. So
//! this app writes down what it knew then: one record for each deletion, in
//! the plugin data of the vault, with times only. A digest would be the easier
//! way to name a version, and would let somebody test guesses against a
//! password that was deleted for good.
//!
//! One sentence decides: a deletion counts only for what it knew, the version
//! and the place. What it did not know is asked about, or stays in the trash
//! if it is in there already, also for a password that is only in an earlier
//! version (see [`super::unseen`]). Whoever is asked and keeps it leaves an
//! answer with the entry, see [`super::answered`].

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, NaiveDateTime, TimeDelta};
use keepass::db::{
    CustomDataItem, CustomDataValue, Database, EntryId, EntryRef, GroupId, GroupRef,
};
use uuid::Uuid;

use super::answered::{Answer, Answered, Given, seconds};
use super::common::{line_of, told};
use super::decide::who_has_the_place;
use super::parts::parts;
use super::question::{Known, Thing};
use super::waiting::Waiting;
use super::{Contents, MAX_CLOCK_SKEW, Side, is_future_dated, now, unseen};
use crate::keepass::document::group_is_within;
use crate::keepass::history;

const KEY: &str = "FerrisPass.Deleted.";

/// How many records stay. Every one of them is a line on the page of
/// KeePassXC that lists the plugin data of a vault.
const MOST: usize = 200;

/// How many earlier versions one of them names.
const VERSIONS: usize = 20;

/// How many words of a record are read. This app writes fewer.
const WORDS: usize = 100;

/// What was known when an entry or a folder was deleted. All times are as in
/// the file, with 0 for one that says nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::keepass) struct Record {
    /// When it was deleted. That names the deletion.
    at: i64,
    /// When the version was made it had then. A folder has none.
    version: i64,
    /// When it was put where it was.
    moved: i64,
    /// The times of its earlier versions, and 0 if one of them has none.
    knew: BTreeSet<i64>,
    /// When those were put where they were.
    places: BTreeSet<i64>,
    /// The seconds in which it was changed as well as moved, on two Macs. Without
    /// them it would not know a version it had itself. They say something about
    /// the versions named here and about no others. So where two Macs have
    /// deleted an entry in one second, one of the two records stands as a whole,
    /// with these or without: taken from one into the other, they would make a
    /// change known that this one has never heard of.
    both: BTreeSet<i64>,
    thrown: Option<Thrown>,
    /// The deletion this one is the answer to.
    answers: Option<i64>,
}

/// Where it was, if somebody had thrown it away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Thrown {
    /// In the trash itself.
    Itself,
    /// In a folder that was in the trash, or went together with it.
    WithItsFolder,
}

impl Record {
    /// What this copy of the vault knows of an entry it deletes now.
    pub(in crate::keepass) fn of_entry(entry: &EntryRef<'_>, at: NaiveDateTime) -> Self {
        let [mut knew, mut places] = [BTreeSet::new(), BTreeSet::new()];
        for version in history::oldest_first(entry).iter().rev() {
            // Two of one second are named by one time.
            if knew.len() == VERSIONS || places.len() == VERSIONS {
                break;
            }
            let times = [
                version.times.last_modification,
                version.times.location_changed,
            ];
            let [made, placed] = times.map(seconds);
            knew.insert(made);
            places.extend((placed != 0).then_some(placed));
        }
        let mut record = Self {
            at: seconds(Some(at)),
            version: seconds(entry.times.last_modification),
            moved: seconds(entry.times.location_changed),
            knew,
            places,
            both: BTreeSet::new(),
            thrown: thrown_away(entry.database(), entry.parent().id()),
            answers: None,
        };
        let changed = line_of(entry).into_iter().filter_map(|version| {
            let times = &version.times;
            let [made, placed] = [times.last_modification, times.location_changed].map(seconds);
            (record.names(made) && !record.knew(made, placed)).then_some(made)
        });
        record.both = changed.collect();
        record
    }

    /// The same for a folder. It has no earlier versions.
    pub(in crate::keepass) fn of_folder(folder: &GroupRef<'_>, at: NaiveDateTime) -> Self {
        let above = folder.parent().map(|parent| parent.id());
        Self {
            at: seconds(Some(at)),
            moved: seconds(folder.times.location_changed),
            thrown: above.and_then(|above| thrown_away(folder.database(), above)),
            ..Self::default()
        }
    }

    /// It is deleted because the folder is that it is in.
    pub(in crate::keepass) fn with_its_folder(mut self) -> Self {
        self.thrown = Some(Thrown::WithItsFolder);
        self
    }

    /// Somebody was asked about this deletion, and has agreed to it.
    pub(super) fn answering(mut self, deletion: NaiveDateTime) -> Self {
        self.answers = Some(seconds(Some(deletion)));
        self
    }

    fn names(&self, version: i64) -> bool {
        version != 0 && (self.version == version || self.knew.contains(&version))
    }

    /// Whether it names this version. It does so by the time, and two Macs can
    /// make one each in a second. If the entry was moved in that second where
    /// it was deleted, the move made the version it names, and one that was put
    /// where it is before that is another one, unless it was changed there in
    /// that second as well. If it was put there later, it is taken for the same:
    /// other programs move an entry and make no version.
    fn knew(&self, version: i64, moved: i64) -> bool {
        let was_moved = self.moved == version || self.places.contains(&version);
        let is_by_a_move = was_moved && !self.both.contains(&version);
        self.names(version) && (moved >= version || !is_by_a_move)
    }

    /// Where the versions it names begin in this list, from the oldest to the
    /// latest one, each with when it was made and when it was put where it was.
    /// It names only so many, and nothing says whether it knew what stands before
    /// them. That goes by the order and not by the time: a clock can have been
    /// wrong. Nothing stands before them if it names all there were, or if a
    /// version or a place is missing here. Then this is not the list it was made
    /// from. It is full with twenty of either, see [`Self::of_entry`], and a
    /// place comes with its version.
    fn begins_at(&self, versions: &[[i64; 2]]) -> usize {
        if self.knew.len().max(self.places.len()) < VERSIONS {
            return 0;
        }
        let latest = |is_it: &dyn Fn(&[i64; 2]) -> bool| versions.iter().rposition(is_it);
        let made = self
            .knew
            .iter()
            .map(|time| latest(&|[made, _]| made == time));
        let placed = self
            .places
            .iter()
            .map(|time| latest(&|[made, placed]| placed == time && self.knew.contains(made)));
        let found: Option<Vec<usize>> = made.chain(placed).collect();
        found.and_then(|found| found.into_iter().min()).unwrap_or(0)
    }

    /// A clock was ahead that has dated this. So something of an earlier time can
    /// have come later.
    fn is_ahead(&self, time: i64) -> bool {
        let at = DateTime::from_timestamp(time, 0).map(|at| at.naive_utc());
        time > self.at || at.is_some_and(is_future_dated)
    }

    /// A move of the second in which a version was made is another thing.
    fn knew_move(&self, time: i64) -> bool {
        let is_before = self.places.contains(&time) && !self.is_ahead(self.moved);
        time != 0 && (self.moved == time || is_before)
    }

    /// A folder has no earlier versions, so the order has to do.
    fn knew_folder(&self, moved: i64) -> bool {
        self.moved == moved || moved < self.moved && !self.is_ahead(self.moved)
    }

    /// Words this version does not know are left out, so that a later one can
    /// add some.
    fn read(at: i64, text: &str) -> Self {
        let mut record = Self {
            at,
            ..Self::default()
        };
        let mut name = "";
        for word in text.split_ascii_whitespace().take(WORDS) {
            match (name, word.parse::<i64>()) {
                ("version", Ok(time)) => record.version = time,
                ("moved", Ok(time)) => record.moved = time,
                ("knew", Ok(time)) => drop(record.knew.insert(time)),
                // None is written for a version without one.
                ("places", Ok(0)) => {}
                ("places", Ok(time)) => drop(record.places.insert(time)),
                ("both", Ok(time)) => drop(record.both.insert(time)),
                ("answers", Ok(time)) => record.answers = Some(time),
                (_, Ok(_)) => {}
                (_, Err(_)) => {
                    name = word;
                    match word {
                        "trash" => record.thrown = Some(Thrown::Itself),
                        "with-folder" => record.thrown = Some(Thrown::WithItsFolder),
                        _ => {}
                    }
                }
            }
        }
        record
    }

    fn write(&self) -> String {
        let mut words = vec![format!("version {} moved {}", self.version, self.moved)];
        let lists = [
            ("knew", &self.knew),
            ("places", &self.places),
            ("both", &self.both),
        ];
        for (name, times) in lists {
            if !times.is_empty() {
                words.push(name.to_string());
                words.extend(times.iter().rev().map(i64::to_string));
            }
        }
        words.extend(self.thrown.map(|thrown| {
            let word = match thrown {
                Thrown::Itself => "trash",
                Thrown::WithItsFolder => "with-folder",
            };
            word.to_string()
        }));
        words.extend(self.answers.map(|deletion| format!("answers {deletion}")));
        words.join(" ")
    }
}

pub(super) fn is_in_trash(db: &Database, above: GroupId) -> bool {
    thrown_away(db, above).is_some()
}

fn thrown_away(db: &Database, above: GroupId) -> Option<Thrown> {
    let bin = db.recycle_bin()?.id();
    if above == bin {
        Some(Thrown::Itself)
    } else {
        group_is_within(db, above, bin).then_some(Thrown::WithItsFolder)
    }
}

/// The id and the time in the key of a record.
fn named_by(key: &str) -> Option<(Uuid, i64)> {
    let (id, at) = key.strip_prefix(KEY)?.split_once('.')?;
    let at: i64 = at.parse().ok()?;
    // Not a time no calendar has. It would push the others out.
    DateTime::from_timestamp(at, 0)?;
    Some((Uuid::parse_str(id).ok()?, at))
}

/// By what was deleted, the latest ones first.
fn records(db: &Database) -> HashMap<Uuid, Vec<Record>> {
    let mut records: HashMap<Uuid, Vec<Record>> = HashMap::new();
    for (key, item) in &db.meta.custom_data {
        if let Some((id, at)) = named_by(key)
            && let Some(CustomDataValue::String(text)) = &item.value
        {
            records.entry(id).or_default().push(Record::read(at, text));
        }
    }
    for of_one in records.values_mut() {
        of_one.sort_unstable_by_key(|record| Reverse(record.at));
    }
    records
}

/// Which deletions the vault knows something of.
pub(super) fn recorded(db: &Database) -> HashSet<(Uuid, i64)> {
    db.meta
        .custom_data
        .keys()
        .filter_map(|key| named_by(key))
        .collect()
}

/// Write down what was known of these deletions.
pub(in crate::keepass) fn note(db: &mut Database, known: impl IntoIterator<Item = (Uuid, Record)>) {
    for (id, record) in known {
        let time = DateTime::from_timestamp(record.at, 0);
        let item = CustomDataItem {
            value: Some(CustomDataValue::String(record.write())),
            last_modification_time: time.map(|time| time.naive_utc()),
        };
        let key = format!("{KEY}{id}.{}", record.at);
        db.meta.custom_data.insert(key, item);
    }
    keep_the_latest(db);
}

/// Only the latest records stay. The merge puts those of two vaults together.
/// Those that are more than a day ahead go first. Many of them would push out
/// every new one until their time has come. It is not less than a day, because
/// for a clock that is behind the new ones of the others are ahead.
pub(super) fn keep_the_latest(db: &mut Database) {
    let keys = db.meta.custom_data.keys();
    let tomorrow = seconds(Some(now() + TimeDelta::days(1)));
    let when = |key: &String| named_by(key).map(|(_, at)| (at <= tomorrow, at));
    let mut every: Vec<(Option<(bool, i64)>, String)> = keys
        .filter(|key| key.starts_with(KEY))
        .map(|key| (when(key), key.clone()))
        .collect();
    every.sort_unstable_by(|one, other| other.cmp(one));
    for (_, key) in every.into_iter().skip(MOST) {
        db.meta.custom_data.remove(&key);
    }
}

/// What can be deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Entry(EntryId),
    Folder(GroupId),
}

impl Item {
    pub(super) fn uuid(self) -> Uuid {
        match self {
            Self::Entry(id) => id.uuid(),
            Self::Folder(id) => id.uuid(),
        }
    }

    pub(super) fn thing(self) -> Thing {
        match self {
            Self::Entry(id) => Thing::Entry(id.uuid()),
            Self::Folder(id) => Thing::Folder(id.uuid()),
        }
    }
}

/// What becomes of something that was deleted for good on one side only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    /// Somebody has to say it.
    Asked(News),
    /// Somebody has decided to keep it.
    Kept,
    /// It is in the trash, and holds something the deletion did not know.
    Stays,
    /// The deletion knew what the other side has, and that has a later time all
    /// the same: a clock was ahead.
    Goes,
}

/// What a deletion did not know. Neither, if somebody has decided to keep it
/// and somebody else that it goes, or if it was asked about before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct News {
    pub version: bool,
    pub place: bool,
}

impl News {
    fn is_any(self) -> bool {
        self.version || self.place
    }
}

/// Something one side has deleted for good and the other one still has, and
/// that does not simply go by time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gone {
    pub item: Item,
    /// The side that has deleted it.
    pub on: Side,
    pub at: NaiveDateTime,
    pub fate: Fate,
    /// What goes or stays together with a folder: everything in it that was
    /// deleted too, with the time.
    pub along: Vec<(Item, NaiveDateTime)>,
}

impl Gone {
    pub(super) fn is_asked(&self) -> bool {
        matches!(self.fate, Fate::Asked(_))
    }

    /// If it has stayed in the trash, what it is and the deletion.
    pub(super) fn has_stayed(&self) -> Option<(Uuid, i64)> {
        let deletion = (self.item.uuid(), seconds(Some(self.at)));
        (self.fate == Fate::Stays).then_some(deletion)
    }

    pub(super) fn thing(&self) -> Thing {
        self.item.thing()
    }

    pub(super) fn items(&self) -> impl Iterator<Item = (Item, NaiveDateTime)> + '_ {
        std::iter::once((self.item, self.at)).chain(self.along.iter().copied())
    }

    /// Write down what somebody has said about it, for each thing in it.
    pub(super) fn answer(&self, goes: bool, given: &mut Given) {
        let now = super::resolution_time([Some(self.at)]);
        given.extend(self.items().map(|(item, at)| {
            let at = Some(seconds(Some(at)));
            let answer = Answer {
                kept: at.filter(|_| !goes),
                gone: at.filter(|_| goes),
                ..Answer::default()
            };
            (item.uuid(), now, answer)
        }));
    }
}

/// One direction: what `holder` still has and `other` has deleted.
struct Search<'a> {
    holder: &'a Database,
    other: &'a Database,
    on: Side,
    deleted: HashMap<Uuid, Vec<Record>>,
    known: &'a Known,
}

/// Everything that needs more than its time.
pub(super) fn gone(local: &Database, remote: &Database, known: &Known) -> Vec<Gone> {
    let mut found = Vec::new();
    for (holder, other, on) in [(local, remote, Side::Remote), (remote, local, Side::Local)] {
        if other.deleted_objects.is_empty() && known.against.is_empty() {
            continue;
        }
        let search = Search {
            holder,
            other,
            on,
            deleted: records(other),
            known,
        };
        search.run(&mut found);
    }
    found
}

impl Search<'_> {
    fn run(&self, found: &mut Vec<Gone>) {
        let mut contents = Contents::default();
        let mut covered: HashSet<Uuid> = HashSet::new();
        // Not the top one. Nobody can delete it, whatever the file says.
        let top = self.holder.root();
        let mut next: Vec<GroupId> = top.groups().map(|folder| folder.id()).collect();
        // From above, so a folder is asked about before the ones in it.
        while let Some(id) = next.pop() {
            let Some(folder) = self.holder.group(id) else {
                continue;
            };
            let at = self.deleted_at(Item::Folder(id), self.other.group(id).is_some());
            let fate = at.and_then(|at| Some((at, self.folder(&folder, at)?)));
            if let Some((at, fate)) = fate {
                let mut gone = Gone {
                    item: Item::Folder(id),
                    on: self.on,
                    at,
                    fate,
                    along: Vec::new(),
                };
                let is_asked = gone.is_asked();
                if is_asked {
                    self.below(&folder, &mut gone.along);
                    covered.extend(gone.along.iter().map(|(item, _)| item.uuid()));
                }
                found.push(gone);
                if is_asked {
                    continue;
                }
            }
            next.extend(folder.groups().map(|folder| folder.id()));
        }
        for entry in self.holder.iter_all_entries() {
            let id = entry.id().uuid();
            let is_there = self.other.entry(entry.id()).is_some();
            let at = self.deleted_at(Item::Entry(entry.id()), is_there);
            let Some(at) = at.filter(|_| !covered.contains(&id)) else {
                continue;
            };
            let fate = self.entry(&entry, at, &mut contents);
            found.extend(fate.map(|fate| Gone {
                item: Item::Entry(entry.id()),
                on: self.on,
                at,
                fate,
                along: Vec::new(),
            }));
        }
    }

    fn deleted_at(&self, item: Item, is_there: bool) -> Option<NaiveDateTime> {
        if is_there {
            return None;
        }
        let at = self.other.deleted_objects.get(&item.uuid()).copied();
        at.flatten().or_else(|| self.known.let_go_at(&item.thing()))
    }

    fn below(&self, folder: &GroupRef<'_>, along: &mut Vec<(Item, NaiveDateTime)>) {
        let deleted = |item: Item, is_there: bool| {
            let at = self.deleted_at(item, is_there);
            at.map(|at| (item, at))
        };
        for entry in folder.entries() {
            let is_there = self.other.entry(entry.id()).is_some();
            along.extend(deleted(Item::Entry(entry.id()), is_there));
        }
        for folder in folder.groups() {
            let is_there = self.other.group(folder.id()).is_some();
            along.extend(deleted(Item::Folder(folder.id()), is_there));
            self.below(&folder, along);
        }
    }

    /// What is known of the deletions nobody has decided against here, and the
    /// record of the last one. That is missing if another program has deleted
    /// it. Each version of an entry is looked up in all of them, so beside the
    /// last one no more are taken than this app writes into a file.
    fn records<'r>(&'r self, id: Uuid, answered: &Answered, at: i64) -> Option<Records<'r>> {
        let every = self.deleted.get(&id)?.iter();
        let every = every.filter(|it| !answered.has_kept(it.at));
        let last = every.clone().find(|it| it.at == at)?;
        let every = every.take(MOST).chain([last]).collect();
        Some(Records { every, last })
    }

    /// If it would come out against an answer that waits. What was to stay and
    /// is in the trash by now stays there, and nobody is asked. What was to go
    /// can be in the trash here and does not end there.
    fn once_more(&self, thing: &Thing, above: GroupId) -> Option<Fate> {
        let overruled = self.known.against.get(thing);
        overruled.filter(|overruled| overruled.deletion)?;
        let goes = self.known.waiting.get(thing).is_some_and(Waiting::goes);
        Some(if goes || !is_in_trash(self.holder, above) {
            Fate::Asked(News::default())
        } else {
            Fate::Stays
        })
    }

    /// `None` to leave it to the times.
    fn folder(&self, folder: &GroupRef<'_>, at: NaiveDateTime) -> Option<Fate> {
        let id = folder.id().uuid();
        let above = folder.parent()?.id();
        if let Some(fate) = self.once_more(&Thing::Folder(id), above) {
            return Some(fate);
        }
        let answered = Answered::of_folder(folder);
        let deletion = seconds(Some(at));
        if answered.has_kept(deletion) {
            return Some(Fate::Kept);
        }
        if thrown_away(self.holder, above).is_some() {
            return answered.has_stayed(deletion).then_some(Fate::Stays);
        }
        let moved = told(folder.times.location_changed);
        let records = self.records(id, &answered, deletion);
        let news = News {
            version: false,
            place: match &records {
                Some(records) => {
                    let every = &records.every;
                    let knew = |time| every.iter().any(|record| record.knew_folder(time));
                    !self.is_place_known(records, 0, moved, above, knew)
                }
                None => self.is_since(moved),
            },
        };
        let is_open = self.known.open_about(&Thing::Folder(id)).is_any();
        let is_against = |records: &Records<'_>| records.are_against(&answered);
        if news.is_any() || is_open || records.as_ref().is_some_and(is_against) {
            return Some(Fate::Asked(news));
        }
        // A name that was changed after the deletion keeps the folder. One by a
        // clock that was ahead would do that wherever the folder still is.
        let changed = told(folder.times.last_modification).filter(|time| is_future_dated(*time));
        (records.is_some() && moved.max(changed) > Some(at)).then_some(Fate::Goes)
    }

    fn entry(
        &self,
        entry: &EntryRef<'_>,
        at: NaiveDateTime,
        contents: &mut Contents,
    ) -> Option<Fate> {
        let id = entry.id().uuid();
        let above = entry.parent().id();
        if let Some(fate) = self.once_more(&Thing::Entry(id), above) {
            return Some(fate);
        }
        let answered = Answered::of_entry(entry);
        let deletion = seconds(Some(at));
        if answered.has_kept(deletion) {
            return Some(Fate::Kept);
        }
        let is_live = thrown_away(self.holder, above).is_none();
        let changed = told(entry.times.last_modification);
        let moved = told(entry.times.location_changed);
        let records = self.records(id, &answered, deletion);
        let news = match &records {
            Some(records) => {
                let every = &records.every;
                let knew = |time| every.iter().any(|record| record.knew_move(time));
                News {
                    version: !self.is_version_known(records, entry, contents),
                    place: !self.is_place_known(records, seconds(changed), moved, above, knew),
                }
            }
            // Another program has deleted it and has not said what it knew.
            // Nothing that is later than that, also if the two were the same
            // since: its file can have taken the place of theirs. No time proves
            // nothing, and neither does a deletion of a day nobody believes.
            None => News {
                version: changed.is_none_or(|time| {
                    let was_before = self.was_so_before(time);
                    time > at || !was_before.unwrap_or(!is_future_dated(at))
                }),
                place: self.is_since(moved),
            },
        };
        if !is_live {
            // Nobody is asked about something in the trash. It was going to
            // stay there, and does.
            let hides = |records| hides_a_secret(records, entry);
            if news.version || answered.has_stayed(deletion) || records.as_ref().is_some_and(hides)
            {
                return Some(Fate::Stays);
            }
        } else {
            // Also if the deletion names this version. It names a time, and two
            // versions that are asked about can have been made in one second.
            let is_open = self.known.open_about(&Thing::Entry(id)).is_any();
            let is_against = |records: &Records<'_>| records.are_against(&answered);
            if news.is_any() || is_open || records.as_ref().is_some_and(is_against) {
                return Some(Fate::Asked(news));
            }
        }
        // The library goes by the times.
        (records.is_some() && changed.max(moved) > Some(at)).then_some(Fate::Goes)
    }

    /// Whether this was so when the two copies were last the same. Nothing, if
    /// nobody knows when that was. The clock of the other device can be behind
    /// this one by as much as is believed when it is ahead.
    fn was_so_before(&self, time: NaiveDateTime) -> Option<bool> {
        let together = self.known.together?;
        Some(match self.on {
            Side::Remote => time < together,
            Side::Local => time < together - MAX_CLOCK_SKEW,
        })
    }

    /// Whether this came after the last exchange.
    fn is_since(&self, time: Option<NaiveDateTime>) -> bool {
        time.is_some_and(|time| self.was_so_before(time) == Some(false))
    }

    /// By the versions the deletions knew. A later version that holds the same
    /// is known too. What somebody has entered and taken back since is not. And
    /// no time proves nothing.
    fn is_version_known(
        &self,
        records: &Records<'_>,
        entry: &EntryRef<'_>,
        contents: &mut Contents,
    ) -> bool {
        let Some(changed) = told(entry.times.last_modification) else {
            return false;
        };
        if records.knew(changed, entry.times.location_changed) {
            return true;
        }
        let earlier = history::oldest_first(entry);
        let knew = |version: &EntryRef<'_>| records.knew_version(version);
        let Some(last) = earlier.iter().rposition(knew) else {
            return false;
        };
        let holds_now = parts(entry, contents);
        // By a clock that was ahead then, one that was made later can stand
        // before it.
        let earlier = earlier.iter().enumerate();
        let mut since = earlier.filter(|(at, version)| *at >= last || !knew(version));
        since.all(|(_, version)| parts(version, contents) == holds_now)
    }

    /// Whether the deletions knew that it is where it is. If the place has the
    /// time it had when it was deleted, and is another one, a program that does
    /// not date a move has taken it out. Or the time was not believed there:
    /// then only an earlier version has it, and it is later.
    fn is_place_known(
        &self,
        records: &Records<'_>,
        version: i64,
        moved: Option<NaiveDateTime>,
        above: GroupId,
        knew: impl Fn(i64) -> bool,
    ) -> bool {
        let time = seconds(moved);
        let is_out = records.every.iter().any(|record| {
            let is_as_deleted = if time == 0 {
                record.moved == 0 && record.version == version
            } else {
                record.knew_move(time) && record.moved <= time
            };
            is_as_deleted
                && match record.thrown {
                    Some(Thrown::Itself) => true,
                    Some(Thrown::WithItsFolder) => !self.is_folder_gone(above, record.at),
                    None => false,
                }
        });
        !is_out && (moved.is_none() || knew(time))
    }

    /// Whether the folder an entry was in when it was deleted is deleted too, or
    /// in the trash there and nobody can have taken it out here since.
    ///
    /// If it was deleted and somebody has kept it for something else in it, the
    /// record still says so. That does not count for an entry that was deleted
    /// later, or if the folder has been moved here since.
    fn is_folder_gone(&self, folder: GroupId, at: i64) -> bool {
        let records = self.deleted.get(&folder.uuid());
        if self.other.group(folder).is_none() {
            let deleted = &self.other.deleted_objects;
            return records.is_some() || deleted.contains_key(&folder.uuid());
        }
        let here = self.holder.group(folder);
        let moved = here.map_or(0, |here| seconds(told(here.times.location_changed)));
        let mut records = records.into_iter().flatten().take(MOST);
        records.any(|record| record.at >= at && record.knew_folder(moved))
            || thrown_away(self.other, folder).is_some() && !self.can_be_taken_out(folder)
    }

    /// Whether this folder, or one it is in, is in another place here than
    /// there, and is not going to be where it is there.
    fn can_be_taken_out(&self, folder: GroupId) -> bool {
        let above = |folder: &GroupRef<'_>| folder.parent().map(|above| above.id());
        let mut next = Some(folder);
        while let Some(here) = next.and_then(|id| self.holder.group(id)) {
            next = above(&here);
            let Some(there) = self.other.group(here.id()) else {
                continue;
            };
            let sides = match self.on {
                Side::Remote => [&here, &there],
                Side::Local => [&there, &here],
            };
            if above(&there) != next && who_has_the_place(sides, self.known) != Some(self.on) {
                return true;
            }
        }
        false
    }
}

/// What is written down about the deletions of one thing.
struct Records<'r> {
    every: Vec<&'r Record>,
    last: &'r Record,
}

impl<'r> Records<'r> {
    fn knew(&self, version: NaiveDateTime, moved: Option<NaiveDateTime>) -> bool {
        let (version, moved) = (seconds(Some(version)), seconds(moved));
        self.every.iter().any(|record| record.knew(version, moved))
    }

    fn knew_version(&self, version: &EntryRef<'_>) -> bool {
        let time = told(version.times.last_modification);
        time.is_some_and(|time| self.knew(time, version.times.location_changed))
    }

    /// Somebody has kept it here in spite of a deletion, and somebody else has
    /// agreed to that one.
    fn are_against(&self, answered: &Answered) -> bool {
        self.last
            .answers
            .is_some_and(|deletion| answered.has_kept(deletion))
    }
}

/// Whether there is a password below the version on top that the deletions have
/// never heard of. An entry with more versions than one of them names would
/// never go if the ones before those counted.
fn hides_a_secret(records: &Records<'_>, entry: &EntryRef<'_>) -> bool {
    let earlier = history::oldest_first(entry);
    let times: Vec<[i64; 2]> = earlier
        .iter()
        .map(|version| {
            let times = &version.times;
            [times.last_modification, times.location_changed].map(seconds)
        })
        .collect();
    let every = records.every.iter();
    let begin = every.map(|record| record.begins_at(&times)).max();
    let (_, counted) = earlier.split_at(begin.unwrap_or(0));
    // No time names a version that has none. But if the deletion had one as well,
    // it is that one, or the entry would never go.
    let knew_one_without = records.every.iter().any(|record| record.knew.contains(&0));
    let (named, others): (Vec<_>, Vec<_>) = counted.iter().partition(|version| {
        let has_a_time = told(version.times.last_modification).is_some();
        records.knew_version(version) || !has_a_time && knew_one_without
    });
    unseen::has_a_secret(entry, &earlier, &named, &others)
}

/// Let the merge delete what was known when it was deleted. The library goes by
/// the times.
pub(super) fn go(sides: [&mut Database; 2], gone: &Gone) {
    let [ours, theirs] = sides;
    let holder = match gone.on {
        Side::Remote => ours,
        Side::Local => theirs,
    };
    match gone.item {
        Item::Entry(id) => {
            if let Some(mut entry) = holder.entry_mut(id) {
                entry.times.last_modification = Some(gone.at);
                entry.times.location_changed = Some(gone.at);
            }
        }
        Item::Folder(id) => {
            if let Some(mut folder) = holder.group_mut(id) {
                let times = &mut folder.times;
                times.location_changed = Some(gone.at);
                if times.last_modification.is_some_and(is_future_dated) {
                    times.last_modification = Some(gone.at);
                }
            }
        }
    }
}

/// Take something out of the deletions of both sides, so the merge leaves it
/// where it is. If somebody has decided to keep it (`is_dated`), date it after
/// its deletion. Other programs go by that. The version as it was goes to the
/// earlier ones, where another device recognizes it.
pub(super) fn keep(sides: [&mut Database; 2], gone: &Gone, is_dated: bool) {
    let [ours, theirs] = sides;
    for (item, _) in gone.items() {
        ours.deleted_objects.remove(&item.uuid());
        theirs.deleted_objects.remove(&item.uuid());
    }
    if !is_dated {
        return;
    }
    let holder = match gone.on {
        Side::Remote => ours,
        Side::Local => theirs,
    };
    for (item, at) in gone.items() {
        // A time nobody believes is not taken over.
        let is_older = |time: Option<NaiveDateTime>| {
            !is_future_dated(at) && told(time).is_none_or(|time| time <= at)
        };
        let after = Some(at + chrono::TimeDelta::seconds(1));
        match item {
            Item::Entry(id) => {
                if let Some(mut entry) = holder.entry_mut(id)
                    && is_older(entry.times.last_modification)
                {
                    history::append(&mut entry);
                    entry.times.last_modification = after;
                }
            }
            Item::Folder(id) => {
                if let Some(mut folder) = holder.group_mut(id) {
                    let times = &mut folder.times;
                    for time in [&mut times.last_modification, &mut times.location_changed] {
                        if is_older(*time) {
                            *time = after;
                        }
                    }
                }
            }
        }
    }
}
