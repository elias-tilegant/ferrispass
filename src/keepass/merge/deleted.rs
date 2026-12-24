//! What was deleted for good on one side and is still there on the other.
//!
//! A deletion leaves an id and a time in the file, and that does not say which
//! version was deleted. Putting something into the trash is a change of its
//! own, so the time is always later than a change made elsewhere before. So
//! this app writes down which versions it knew: a marker in the plugin data
//! of the vault for each deleted entry and folder, with times only. A digest
//! would be the easier way to name a version, and would let somebody test
//! guesses against a password that was deleted for good.
//!
//! A marker each, because 0.9.5 carries every marker along and keeps one of
//! two values under the same key.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, NaiveDateTime};
use keepass::db::{
    CustomDataItem, CustomDataValue, Database, EntryId, EntryRef, GroupId, GroupRef,
};
use uuid::Uuid;

use super::common::told;
use super::parts::parts;
use super::question::{Known, Thing};
use super::{Contents, Side};
use crate::keepass::document::group_is_within;
use crate::keepass::history;

const KEY: &str = "FerrisPass.Deleted.";

/// How many markers stay. Every one of them is a line on the page of
/// KeePassXC that lists the plugin data of a vault.
const MOST: usize = 200;

/// How many versions one of them names.
const VERSIONS: usize = 20;

/// What is known about the deletions of one entry or folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::keepass) struct Record {
    /// When it was deleted. The time is what names a deletion: a copy that
    /// still has the entry and this record has decided to keep it.
    at: BTreeSet<i64>,
    /// The version it was at the last deletion. For a folder the time it was
    /// put there.
    last: BTreeSet<i64>,
    /// The times of all versions that were known then, and of their moves.
    knew: BTreeSet<i64>,
    /// At the last deletion it had been thrown away itself, or together with
    /// the folder it was in.
    in_trash: Option<Thrown>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Thrown {
    WithItsFolder,
    Itself,
}

fn seconds(time: NaiveDateTime) -> i64 {
    time.and_utc().timestamp()
}

impl Record {
    /// What this copy of the vault knows of an entry it deletes now.
    pub(in crate::keepass) fn of_entry(entry: &EntryRef<'_>, at: NaiveDateTime) -> Self {
        let times = |version: &EntryRef<'_>| {
            let times = [
                version.times.last_modification,
                version.times.location_changed,
            ];
            times.map(|time| told(time).map(seconds))
        };
        let earlier = history::oldest_first(entry);
        let last = times(entry);
        let knew = earlier.iter().rev().take(VERSIONS).map(times);
        Self {
            at: [seconds(at)].into(),
            last: last[0].into_iter().collect(),
            knew: knew.chain([last]).flatten().flatten().collect(),
            in_trash: thrown_away(entry.database(), entry.parent().id()),
        }
    }

    /// The same for a folder. It has no earlier versions.
    pub(in crate::keepass) fn of_folder(folder: &GroupRef<'_>, at: NaiveDateTime) -> Self {
        let put_there = told(folder.times.location_changed).map(seconds);
        let above = folder.parent().map(|parent| parent.id());
        Self {
            at: [seconds(at)].into(),
            last: put_there.into_iter().collect(),
            knew: put_there.into_iter().collect(),
            in_trash: above.and_then(|above| thrown_away(folder.database(), above)),
        }
    }

    /// Somebody has decided to keep what was deleted at this time.
    fn kept(at: NaiveDateTime) -> Self {
        Self {
            at: [seconds(at)].into(),
            ..Self::default()
        }
    }

    fn names(&self, at: NaiveDateTime) -> bool {
        self.at.contains(&seconds(at))
    }

    fn knew(&self, time: NaiveDateTime) -> bool {
        self.knew.contains(&seconds(time))
    }

    fn unite(&mut self, other: &Self) {
        match self.at.last().cmp(&other.at.last()) {
            Ordering::Less => {
                self.last.clone_from(&other.last);
                self.in_trash = other.in_trash;
            }
            Ordering::Equal => {
                self.last.extend(&other.last);
                self.in_trash = self.in_trash.max(other.in_trash);
            }
            Ordering::Greater => {}
        }
        self.at.extend(&other.at);
        self.knew.extend(&other.knew);
    }

    /// Words this version does not know are left out, so that a later one can
    /// add some.
    fn read(text: &str) -> Self {
        let mut record = Self::default();
        let mut name = "";
        for word in text.split_ascii_whitespace() {
            match (name, word.parse::<i64>()) {
                ("at", Ok(time)) => drop(record.at.insert(time)),
                ("last", Ok(time)) => drop(record.last.insert(time)),
                ("knew", Ok(time)) => drop(record.knew.insert(time)),
                (_, Ok(_)) => {}
                (_, Err(_)) => {
                    name = word;
                    match word {
                        "trash" => record.in_trash = Some(Thrown::Itself),
                        "trash-with-folder" => record.in_trash = Some(Thrown::WithItsFolder),
                        _ => {}
                    }
                }
            }
        }
        record
    }

    fn write(&self) -> String {
        let mut words: Vec<String> = Vec::new();
        for (name, times) in [("at", &self.at), ("last", &self.last), ("knew", &self.knew)] {
            if !times.is_empty() {
                words.push(name.to_string());
                words.extend(times.iter().rev().map(i64::to_string));
            }
        }
        words.extend(self.in_trash.map(|thrown| {
            let word = match thrown {
                Thrown::Itself => "trash",
                Thrown::WithItsFolder => "trash-with-folder",
            };
            word.to_string()
        }));
        words.join(" ")
    }
}

fn thrown_away(db: &Database, parent: GroupId) -> Option<Thrown> {
    let bin = db.recycle_bin()?.id();
    if parent == bin {
        Some(Thrown::Itself)
    } else {
        group_is_within(db, parent, bin).then_some(Thrown::WithItsFolder)
    }
}

fn records(db: &Database) -> HashMap<Uuid, Record> {
    let items = db.meta.custom_data.iter();
    items
        .filter_map(|(key, item)| {
            let id = Uuid::parse_str(key.strip_prefix(KEY)?).ok()?;
            match &item.value {
                Some(CustomDataValue::String(text)) => Some((id, Record::read(text))),
                _ => None,
            }
        })
        .collect()
}

/// Write down what is known of deletions, next to what the vault knows
/// already. Only the latest ones stay.
pub(in crate::keepass) fn note(db: &mut Database, known: impl IntoIterator<Item = (Uuid, Record)>) {
    let before = records(db);
    let mut after = before.clone();
    for (id, record) in known {
        after.entry(id).or_default().unite(&record);
    }
    let mut latest: Vec<(Option<i64>, Uuid)> = after
        .iter()
        .map(|(id, record)| (record.at.last().copied(), *id))
        .collect();
    latest.sort_unstable_by(|one, other| other.cmp(one));
    let stay: HashSet<Uuid> = latest.into_iter().take(MOST).map(|(_, id)| id).collect();
    for (id, record) in after {
        let key = format!("{KEY}{id}");
        if !stay.contains(&id) {
            db.meta.custom_data.remove(&key);
        } else if before.get(&id) != Some(&record) {
            // The time decides which one 0.9.5 keeps, where two copies know
            // different things: the one of the later deletion.
            let at = record.at.last().copied();
            let at = at.and_then(|at| DateTime::from_timestamp(at, 0));
            let item = CustomDataItem {
                value: Some(CustomDataValue::String(record.write())),
                last_modification_time: at.map(|at| at.naive_utc()),
            };
            db.meta.custom_data.insert(key, item);
        }
    }
}

/// Give the merged vault what both sides know, and what was kept in this
/// merge. The merge has taken one of two different markers under one key.
pub(super) fn unite(merged: &mut Database, sides: [&Database; 2], gone: &[Gone]) {
    let kept = gone.iter().filter(|gone| gone.fate != Fate::Goes);
    let kept = kept.flat_map(Gone::items);
    let mut kept: Vec<_> = kept
        .map(|(item, at)| (item.uuid(), Record::kept(at)))
        .collect();
    // What has outlived its deletion by its time is kept as well. A device
    // that believes another time would delete it again otherwise.
    for (deleted, holder) in [(sides[0], sides[1]), (sides[1], sides[0])] {
        for (id, at) in &deleted.deleted_objects {
            let entry = EntryId::from_uuid(*id);
            let has = |db: &Database| db.entry(entry).is_some();
            if let Some(at) = at
                && has(holder)
                && !has(deleted)
                && has(merged)
            {
                kept.push((*id, Record::kept(*at)));
            }
        }
    }
    let known = sides.map(records).into_iter().flatten();
    note(merged, known.chain(kept));
}

/// What can be deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Entry(EntryId),
    Folder(GroupId),
}

impl Item {
    fn uuid(self) -> Uuid {
        match self {
            Self::Entry(id) => id.uuid(),
            Self::Folder(id) => id.uuid(),
        }
    }
}

/// What becomes of something that was deleted for good on one side only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fate {
    /// Somebody has to say it.
    Asked,
    /// The side that has it knows of the deletion and has decided against it.
    Stays,
    /// The deletion knew the version the other side has, and that one has a
    /// later time all the same: a clock was ahead.
    Goes,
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
        self.fate == Fate::Asked
    }

    pub(super) fn thing(&self) -> Thing {
        match self.item {
            Item::Entry(id) => Thing::Entry(id.uuid()),
            Item::Folder(id) => Thing::Folder(id.uuid()),
        }
    }

    fn items(&self) -> impl Iterator<Item = (Item, NaiveDateTime)> + '_ {
        std::iter::once((self.item, self.at)).chain(self.along.iter().copied())
    }
}

/// One direction: what `holder` still has and `other` has deleted.
struct Search<'a> {
    holder: &'a Database,
    other: &'a Database,
    on: Side,
    kept: HashMap<Uuid, Record>,
    deleted: HashMap<Uuid, Record>,
    known: &'a Known,
    /// The side that has it has seen that the other one threw a folder away:
    /// it has one in its own trash that is deleted there or in the trash too.
    saw_a_folder_go: bool,
}

/// Everything that needs more than its time.
pub(super) fn gone(local: &Database, remote: &Database, known: &Known) -> Vec<Gone> {
    let mut found = Vec::new();
    for (holder, other, on) in [(local, remote, Side::Remote), (remote, local, Side::Local)] {
        if other.deleted_objects.is_empty() {
            continue;
        }
        let mut search = Search {
            holder,
            other,
            on,
            kept: records(holder),
            deleted: records(other),
            known,
            saw_a_folder_go: false,
        };
        search.saw_a_folder_go = holder.iter_all_groups().any(|folder| {
            let id = folder.id();
            let is_gone = other.deleted_objects.contains_key(&id.uuid());
            search.is_in_trash(id) && (is_gone || thrown_away(other, id).is_some())
        });
        search.run(&mut found);
    }
    found
}

impl Search<'_> {
    fn run(&self, found: &mut Vec<Gone>) {
        let mut contents = Contents::default();
        let mut covered: HashSet<Uuid> = HashSet::new();
        let mut next: Vec<GroupId> = vec![self.holder.root().id()];
        // From above, so a folder is asked about before the ones in it.
        while let Some(id) = next.pop() {
            let Some(folder) = self.holder.group(id) else {
                continue;
            };
            let fate = self.deleted_at(id.uuid(), self.other.group(id).is_some());
            let fate = fate.and_then(|at| {
                let is_open = self.known.open.contains(&Thing::Folder(id.uuid()));
                Some((at, self.folder(&folder, at, is_open)?))
            });
            if let Some((at, fate)) = fate {
                let mut along = Vec::new();
                if fate == Fate::Asked {
                    self.below(&folder, &mut along);
                    covered.extend(along.iter().map(|(item, _)| item.uuid()));
                }
                found.push(Gone {
                    item: Item::Folder(id),
                    on: self.on,
                    at,
                    fate,
                    along,
                });
                if fate == Fate::Asked {
                    continue;
                }
            }
            next.extend(folder.groups().map(|folder| folder.id()));
        }
        for entry in self.holder.iter_all_entries() {
            let id = entry.id().uuid();
            let Some(at) = self.deleted_at(id, self.other.entry(entry.id()).is_some()) else {
                continue;
            };
            if covered.contains(&id) {
                continue;
            }
            let is_open = self.known.open.contains(&Thing::Entry(id));
            let fate = self.entry(&entry, at, is_open, &mut contents);
            found.extend(fate.map(|fate| Gone {
                item: Item::Entry(entry.id()),
                on: self.on,
                at,
                fate,
                along: Vec::new(),
            }));
        }
    }

    fn deleted_at(&self, id: Uuid, is_there: bool) -> Option<NaiveDateTime> {
        let at = self.other.deleted_objects.get(&id).copied().flatten();
        at.filter(|_| !is_there)
    }

    fn is_in_trash(&self, folder: GroupId) -> bool {
        thrown_away(self.holder, folder).is_some()
    }

    fn below(&self, folder: &GroupRef<'_>, along: &mut Vec<(Item, NaiveDateTime)>) {
        let deleted = |item: Item, is_there: bool| {
            let at = self.deleted_at(item.uuid(), is_there);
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

    /// `None` to leave it to the times.
    fn folder(&self, folder: &GroupRef<'_>, at: NaiveDateTime, open: bool) -> Option<Fate> {
        let id = folder.id().uuid();
        if self.kept.get(&id).is_some_and(|record| record.names(at)) {
            return Some(Fate::Stays);
        }
        if self.is_in_trash(folder.id()) {
            return None;
        }
        let put_there = told(folder.times.location_changed);
        let record = self.deleted.get(&id).filter(|record| record.names(at));
        // A folder has no earlier versions. So its time is all there is to
        // see that somebody took it out of the trash again.
        let is_asked = match record {
            Some(record) => {
                record.in_trash.is_some()
                    && put_there.map(seconds) > record.last.last().copied()
                    && !record.last.is_empty()
            }
            None => self
                .known
                .together
                .is_some_and(|together| put_there.is_some_and(|put| put >= together)),
        };
        (is_asked || open).then_some(Fate::Asked)
    }

    fn entry(
        &self,
        entry: &EntryRef<'_>,
        at: NaiveDateTime,
        open: bool,
        contents: &mut Contents,
    ) -> Option<Fate> {
        let id = entry.id().uuid();
        if self.kept.get(&id).is_some_and(|record| record.names(at)) {
            return Some(Fate::Stays);
        }
        let record = self.deleted.get(&id).filter(|record| record.names(at));
        if !self.is_in_trash(entry.parent().id()) {
            let is_asked = match record {
                Some(record) => self.changed_since(entry, record, contents),
                None => self.changed_by_time(entry, at),
            };
            if is_asked || open {
                return Some(Fate::Asked);
            }
        }
        // Who has moved it since without a new time for the version wins by
        // the time of the move.
        let changed = told(entry.times.last_modification)?;
        let is_the_last = told(entry.times.location_changed).is_none_or(|moved| moved <= changed);
        let was_known = record.is_some_and(|record| record.knew(changed));
        (was_known && is_the_last && changed > at).then_some(Fate::Goes)
    }

    fn came_out_of_the_trash(&self, entry: &EntryRef<'_>) -> bool {
        let before = entry.previous_parent_group;
        before.is_some_and(|folder| self.holder.group(folder).is_some() && self.is_in_trash(folder))
    }

    /// By the versions the deletion knew.
    fn changed_since(
        &self,
        entry: &EntryRef<'_>,
        record: &Record,
        contents: &mut Contents,
    ) -> bool {
        let Some(now) = told(entry.times.last_modification) else {
            return false;
        };
        let earlier = history::oldest_first(entry);
        let times = |version: &EntryRef<'_>| told(version.times.last_modification);
        let is_known = |version| times(version).is_some_and(|time| record.knew(time));
        let last_known = earlier.iter().rposition(is_known);
        // Throwing something away notes the folder it was in, and taking it out
        // again removes that.
        let mut since = earlier[last_known.unwrap_or(0)..].iter();
        let is_restored = entry.previous_parent_group.is_none()
            && told(entry.times.location_changed).is_some_and(|moved| !record.knew(moved))
            && since.any(|version| version.previous_parent_group.is_some());
        if is_restored || self.came_out_of_the_trash(entry) {
            return true;
        }
        let was_last = |time: NaiveDateTime| record.last.contains(&seconds(time));
        if record.knew(now) {
            // It is not in the trash. So a program that does not date a move
            // has taken it out, unless its folder has just not gone here yet,
            // or has been kept there for something else in it.
            let folder = entry.parent().id().uuid();
            let is_out = match record.in_trash {
                Some(Thrown::Itself) => true,
                Some(Thrown::WithItsFolder) => {
                    let is_gone = self.other.deleted_objects.contains_key(&folder);
                    !is_gone && !self.deleted.contains_key(&folder)
                }
                None => false,
            };
            return is_out && was_last(now);
        }
        let holds_now = parts(entry, contents);
        // Also what somebody has entered and taken back since is a change.
        let is_only_moved = last_known.is_some_and(|at| {
            let mut since = earlier[at..].iter();
            since.all(|version| parts(version, contents) == holds_now)
        });
        if !is_only_moved {
            return true;
        }
        match record.in_trash {
            Some(Thrown::Itself) => earlier.iter().filter_map(times).any(was_last),
            Some(Thrown::WithItsFolder) => self.saw_a_folder_go,
            None => false,
        }
    }

    /// Another program has deleted it and has not said what it knew.
    fn changed_by_time(&self, entry: &EntryRef<'_>, at: NaiveDateTime) -> bool {
        let changed = told(entry.times.last_modification);
        let moved = told(entry.times.location_changed);
        changed.is_some_and(|changed| changed > at)
            || self.known.together.is_some_and(|together| {
                let since = |time: Option<NaiveDateTime>| time.is_some_and(|time| time >= together);
                since(changed) || (since(moved) && self.came_out_of_the_trash(entry))
            })
    }
}

/// Let the merge delete what was known when it was deleted. The library goes by
/// the times.
pub(super) fn go(sides: [&mut Database; 2], gone: &Gone) {
    let [ours, theirs] = sides;
    let holder = match gone.on {
        Side::Remote => ours,
        Side::Local => theirs,
    };
    if let Item::Entry(id) = gone.item
        && let Some(mut entry) = holder.entry_mut(id)
    {
        entry.times.last_modification = Some(gone.at);
        entry.times.location_changed = Some(gone.at);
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
            !super::is_future_dated(at) && told(time).is_none_or(|time| time <= at)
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
