//! Several Macs change one vault in any order, with clocks that are wrong, and
//! sync when it suits them. Next to the files runs a list of what really
//! happened and which copy knew of it, and the outcome is held against that:
//!
//! - A secret somebody has entered is the current one, among the earlier
//!   versions, or was asked about. Unless somebody who knew it deleted the
//!   entry.
//! - Two secrets that were entered without knowing of each other are asked
//!   about.
//! - What somebody has changed later, knowing the change before, is not undone
//!   by a clock. An answer is such a change: it knows both sides.
//! - An entry taken out of the trash is not deleted without a question by
//!   somebody who did not know of that.
//! - All Macs come to rest and hold the same.
//!
//! What the files cannot tell is no failure. It is counted by its kind, with
//! the cases it happened in, and each kind has a bound.
//!
//! `FERRISPASS_RANDOM_SEED`, `FERRISPASS_RANDOM_CASES` and
//! `FERRISPASS_RANDOM_THREADS` for a longer run.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{Database, Entry, EntryId, EntryMut, GroupId, Times, fields};
use uuid::Uuid;

use super::answered::seconds;
use super::deleted::{self, Gone, Record};
use super::*;
use crate::keepass::document::{ensure_recycle_bin, group_is_within};
use crate::keepass::history;

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }

    /// The next step goes by the order of the ids, so the ids belong to the
    /// seed as well.
    fn id(&mut self) -> Uuid {
        let mut half = || self.roll(usize::MAX) as u64;
        Uuid::from_u64_pair(half(), half())
    }

    fn one_of<T: std::marker::Copy>(&mut self, of: &[T]) -> Option<T> {
        (!of.is_empty()).then(|| of[self.roll(of.len())])
    }
}

/// For vaults that keep 0, 1, 2, 10 or all earlier versions, without and with
/// the time of the last exchange: how many entries both sides had and held a
/// secret differently, how often somebody was asked about one, and how often
/// although only one person had changed it.
static COUNTS: [[[AtomicU64; 3]; 2]; 5] =
    [const { [const { [const { AtomicU64::new(0) }; 3] }; 2] }; 5];
/// What the versions cannot tell. The rule book says so, and it has to stay
/// rare. The cases in which each has happened.
static RARE: [Mutex<BTreeSet<u64>>; RARE_ONES.len()] =
    [const { Mutex::new(BTreeSet::new()) }; RARE_ONES.len()];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rare {
    /// What is dated a day ahead is not believed, so what was done there can
    /// count for less than it should.
    WrongClock,
    /// One question more than there would be with a clock that is right.
    AskedByWrongClock,
    /// A secret is gone without a word. The vault keeps two versions at most,
    /// a clock was a day ahead at the last exchange and has dated this entry.
    /// Nothing is left that could say so.
    LostByWrongClock,
    /// The same, because a change that is older than the last exchange came
    /// from a third device after it.
    LostByAThird,
    /// What wins without a question gets a new time if the other side has a
    /// later one. Then nothing says any more that it is the same version. So
    /// somebody is asked who did not have to be, and a note goes by its time.
    NewTime,
    /// A secret was replaced by another one and brought back, and a version
    /// that was made without knowing of it stands behind.
    BroughtBack,
    /// Two changes to one entry within one second.
    OneSecond,
    /// Versions of another Mac stand in between, by their time. That is a
    /// question too many, or a note that goes by its time.
    InBetween,
    /// A secret is gone without a word, and 0.9.5 had a part in it.
    LostWith095,
    /// The vault keeps few versions, and the older of two secrets is current.
    /// The later one is among the earlier versions.
    OlderIsCurrent,
    /// The same, with two that do not know of each other.
    NobodyWasAsked,
    /// The vault keeps few versions, and what was answered is asked once more
    /// when it comes to the other device.
    AskedAgain,
    /// The vault keeps few versions. Nobody had to be asked, and the version
    /// that said so has made room. Who still has what was before is asked.
    AskedLater,
    /// They send something each time, until the day of the wrong clock.
    NeverAtRest,
    /// They have come to rest with two contents, until that day.
    NotTheSame,
    /// Somebody has written answers into the file that nobody has given. They
    /// put an older value in front or bring up a question.
    Invented,
    /// A secret is gone without a word by such an answer. It names the version
    /// that was here, and the vault keeps two at most. Nothing tells it from a
    /// real one.
    LostByInvented,
    /// A secret that nobody has replaced or decided on is not there at the
    /// end, with few versions and nothing that tells who knew what.
    MissingAtTheEnd,
}

const RARE_ONES: [Rare; 18] = [
    Rare::WrongClock,
    Rare::AskedByWrongClock,
    Rare::LostByWrongClock,
    Rare::LostByAThird,
    Rare::NewTime,
    Rare::BroughtBack,
    Rare::OneSecond,
    Rare::InBetween,
    Rare::LostWith095,
    Rare::OlderIsCurrent,
    Rare::NobodyWasAsked,
    Rare::AskedAgain,
    Rare::AskedLater,
    Rare::NeverAtRest,
    Rare::NotTheSame,
    Rare::Invented,
    Rare::LostByInvented,
    Rare::MissingAtTheEnd,
];

const PIN: &str = "PIN";
const SECRETS: [&str; 2] = [fields::PASSWORD, PIN];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Happened {
    Set { field: &'static str, value: String },
    Restored,
    Gone,
}

#[derive(Debug)]
struct Event {
    entry: EntryId,
    /// A change, an answer, or what a merge has settled between two changes.
    what: Happened,
    /// Everything that had happened to the copy it was done to.
    knew: BTreeSet<usize>,
    /// Of an answer, or of what was settled in the trash: the changes it has
    /// taken, and the ones it was given against.
    took: Heads,
    against: Heads,
    /// By the clock of the Mac it happened on.
    at: NaiveDateTime,
}

/// The changes the value of one field is from. More than one if two people
/// have entered the same.
type Heads = BTreeSet<usize>;

/// Who can say of two values which one is newer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Relation {
    Same,
    /// Whoever set the one on this side knew the other one.
    Later(Side),
    /// Nobody knew both.
    Apart,
}

/// What became of one field in a merge.
struct Outcome {
    entry: EntryId,
    field: &'static str,
    value: String,
    heads: Heads,
    /// A decision between two changes that did not know of each other, with
    /// what it was given against.
    against: Option<Heads>,
}

const FIELDS: [&str; 3] = [fields::PASSWORD, PIN, fields::NOTES];

/// One copy of the vault: a Mac or the file in the cloud.
#[derive(Clone)]
struct Copy {
    db: Database,
    knows: BTreeSet<usize>,
    heads: HashMap<(EntryId, &'static str), Heads>,
    ahead: TimeDelta,
    /// When it was last the same as each other copy, by its own clock.
    together: BTreeMap<usize, NaiveDateTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clocks {
    Right,
    /// Seconds and minutes apart, as clocks are.
    Near,
    /// One of them can be a day ahead.
    ADayAhead,
}

/// How the Macs of one run differ from what is easy.
#[derive(Clone, Copy, Debug)]
struct Setup {
    macs: usize,
    /// `HistoryMaxItems`. Below zero is no limit.
    limit: isize,
    clocks: Clocks,
    /// The state tells when the copies were last the same.
    knows_together: bool,
    /// Two Macs that exchange their files directly. With a cloud in between a
    /// change can be older than the last exchange and arrive after it.
    has_a_cloud: bool,
    /// Some of the merges are done by 0.9.5.
    with_0_9_5: bool,
    /// Whether somebody brings earlier versions back, as the window does it.
    brings_back: bool,
    /// Whether somebody writes answers into the file that nobody has given.
    invents: bool,
}

/// What one merge has asked about.
type Asked = HashSet<(EntryId, &'static str)>;

struct World {
    seed: u64,
    setup: Setup,
    dice: Dice,
    /// The last one is the cloud, if there is one.
    copies: Vec<Copy>,
    now: NaiveDateTime,
    events: Vec<Event>,
    /// Entries and fields somebody was asked about.
    asked: Asked,
    /// Entries somebody was asked about as a whole.
    asked_whether_it_goes: HashSet<EntryId>,
    lost_by_0_9_5: HashSet<(EntryId, String)>,
    excused: RefCell<BTreeSet<Rare>>,
    /// What every version held that a copy ever had, by its time.
    held: HashMap<(EntryId, Option<NaiveDateTime>), [String; 3]>,
    /// The entries that had two versions of one time, wherever they were.
    had_two_of_one_second: HashSet<EntryId>,
    /// The entries that had a time nobody believes, or were put together when
    /// the time of the last exchange was one.
    are_wrongly_dated: BTreeSet<Uuid>,
    /// Those that had such a time themselves.
    have_a_wrong_time: BTreeSet<Uuid>,
    /// Whether the time of the last exchange between the two copies that are
    /// put together now is one.
    is_exchange_wrong: bool,
    /// Entries that have lost a secret by the limits. What happens to them
    /// afterwards follows from that, and is not counted again.
    are_lost: RefCell<BTreeSet<Uuid>>,
    /// Entries that lay in the trash of one Mac when another one had deleted
    /// them for good. They go without a question.
    gone_from_the_trash: HashSet<EntryId>,
    /// Nobody changes anything any more, and all Macs have this version.
    is_resting: bool,
    is_restless: bool,
    log: Vec<String>,
    /// Only one case is run, and it is told what happened in it.
    is_told: bool,
}

fn start() -> NaiveDateTime {
    Times::now() - TimeDelta::hours(30)
}

/// An entry with the time of one of its versions, and what that one holds.
type Version = ((EntryId, Option<NaiveDateTime>), [String; 3]);

fn times_of(entry: &EntryRef<'_>) -> Vec<Version> {
    let versions = super::common::line_of(entry).into_iter();
    versions
        .map(|version| {
            let holds = FIELDS.map(|field| version.get(field).unwrap_or_default().to_string());
            ((entry.id(), version.times.last_modification), holds)
        })
        .collect()
}

impl World {
    fn new(seed: u64, setup: Setup, mut dice: Dice, is_told: bool) -> Self {
        let now = start();
        let mut db = Database::new();
        db.meta.history_max_items = Some(setup.limit);
        for time in [
            &mut db.meta.recyclebin_changed,
            &mut db.meta.settings_changed,
            &mut db.meta.database_name_changed,
            &mut db.meta.database_description_changed,
            &mut db.meta.default_username_changed,
            &mut db.meta.entry_templates_group_changed,
        ] {
            *time = Some(now);
        }
        for name in ["Work", "Home"] {
            let mut root = db.root_mut();
            let mut folder = root.add_group();
            folder.name = name.into();
            folder.times.last_modification = Some(now);
            folder.times.location_changed = Some(now);
        }
        // A trash from the start. Two that each Mac makes on its own are a
        // case with tests of its own.
        let bin = ensure_recycle_bin(&mut db);
        db.meta.recyclebin_changed = Some(now);
        db.group_mut(bin).expect("the trash").times.location_changed = Some(now);
        db.group_mut(bin)
            .expect("the trash")
            .times
            .last_modification = Some(now);
        let ahead = |dice: &mut Dice| match (setup.clocks, dice.roll(5)) {
            (Clocks::Right, _) | (_, 0) => TimeDelta::zero(),
            (_, 1) => TimeDelta::seconds(1),
            (_, 2) => TimeDelta::seconds(20),
            (Clocks::Near, 3) => TimeDelta::seconds(90),
            (_, 3) | (Clocks::Near, _) => TimeDelta::minutes(8),
            _ => TimeDelta::days(1),
        };
        let mut copies = Vec::new();
        for _ in 0..setup.macs {
            copies.push(Copy {
                db: db.clone(),
                knows: BTreeSet::new(),
                heads: HashMap::new(),
                ahead: ahead(&mut dice),
                together: BTreeMap::new(),
            });
        }
        if setup.has_a_cloud {
            let ahead = TimeDelta::zero();
            copies.push(Copy {
                ahead,
                ..copies[0].clone()
            });
        }
        let mut world = Self {
            seed,
            setup,
            dice,
            copies,
            now,
            events: Vec::new(),
            asked: HashSet::new(),
            asked_whether_it_goes: HashSet::new(),
            lost_by_0_9_5: HashSet::new(),
            excused: RefCell::default(),
            held: HashMap::new(),
            had_two_of_one_second: HashSet::new(),
            are_wrongly_dated: BTreeSet::new(),
            have_a_wrong_time: BTreeSet::new(),
            is_exchange_wrong: false,
            are_lost: RefCell::new(BTreeSet::new()),
            gone_from_the_trash: HashSet::new(),
            is_resting: false,
            is_restless: false,
            log: Vec::new(),
            is_told,
        };
        for _ in 0..2 {
            world.create(0);
        }
        for at in 1..world.copies.len() {
            world.copies[at].db = world.copies[0].db.clone();
            world.copies[at].knows = world.copies[0].knows.clone();
            world.copies[at].heads = world.copies[0].heads.clone();
        }
        for at in 0..world.copies.len() {
            let now = world.now + world.copies[at].ahead;
            for other in 0..world.copies.len() {
                world.copies[at].together.insert(other, now);
            }
        }
        world.pass(60);
        world
    }

    /// Whether what somebody has decided against can be forgotten before its
    /// time has come. 0.9.5 puts the newest version where the limit drops first.
    fn is_short_of_versions(&self) -> bool {
        self.setup.clocks == Clocks::ADayAhead && (0..=10).contains(&self.setup.limit)
    }

    fn story(&self) -> String {
        if self.is_told {
            self.log.join("\n")
        } else {
            self.log[self.log.len().min(6)].clone()
        }
    }

    fn pass(&mut self, seconds: i64) {
        self.now += TimeDelta::seconds(seconds);
    }

    /// The time a change gets, by the clock of this Mac. The same rule as in
    /// the document.
    fn stamp(&self, mac: usize, replaced: [Option<NaiveDateTime>; 2]) -> NaiveDateTime {
        let now = self.now + self.copies[mac].ahead;
        let limit = now + MAX_CLOCK_SKEW + TimeDelta::seconds(60);
        let latest = replaced
            .into_iter()
            .flatten()
            .filter(|at| *at <= limit)
            .max();
        latest.map_or(now, |latest| now.max(latest + TimeDelta::seconds(1)))
    }

    fn happened(&mut self, mac: usize, entry: EntryId, what: Happened) -> usize {
        let clock = self.now + self.copies[mac].ahead;
        self.log
            .push(format!("{mac} {what:?} {entry:?} at {clock}"));
        let knew = self.copies[mac].knows.clone();
        let number = self.events.len();
        self.copies[mac].knows.insert(number);
        self.events.push(Event {
            entry,
            what,
            knew,
            took: Heads::new(),
            against: Heads::new(),
            at: clock,
        });
        number
    }

    fn create(&mut self, mac: usize) {
        let now = self.stamp(mac, [None, None]);
        let number = self.events.len();
        let id = EntryId::from_uuid(self.dice.id());
        let mut root = self.copies[mac].db.root_mut();
        let mut entry = root.add_entry_with_id(id);
        entry.set_unprotected(fields::TITLE, format!("Entry {number}"));
        entry.times.creation = Some(now);
        entry.times.last_modification = Some(now);
        entry.times.location_changed = Some(now);
        self.set(mac, id, fields::PASSWORD, format!("secret {number}"), false);
        self.set(mac, id, PIN, format!("pin {number}"), false);
        self.set(mac, id, fields::NOTES, format!("note {number}"), false);
    }

    fn set(&mut self, mac: usize, id: EntryId, field: &'static str, value: String, archive: bool) {
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let now = self.stamp(mac, [entry.times.last_modification, None]);
        let mut entry = self.copies[mac].db.entry_mut(id).expect("the entry");
        if archive {
            history::archive(&mut entry);
            entry.times.last_modification = Some(now);
        }
        if SECRETS.contains(&field) {
            entry.set_protected(field, value.clone());
        } else {
            entry.set_unprotected(field, value.clone());
        }
        let change = self.happened(mac, id, Happened::Set { field, value });
        self.copies[mac].heads.insert((id, field), [change].into());
    }

    /// Into one copy, with the times of all versions there are and with some no
    /// calendar has.
    fn invent_answers(&mut self, id: EntryId) {
        let mut times: BTreeSet<i64> = [i64::MIN, -1, 0, 1, i64::MAX].into();
        for copy in &self.copies {
            for version in copy.db.entry(id).iter().flat_map(super::common::line_of) {
                let of = &version.times;
                times.extend([of.last_modification, of.location_changed].map(seconds));
            }
            let deleted = copy.db.deleted_objects.get(&id.uuid());
            times.extend(deleted.map(|at| seconds(*at)));
        }
        let times: Vec<i64> = times.into_iter().collect();
        let holders = self.copies.iter().enumerate();
        let holders = holders.filter(|(_, copy)| copy.db.entry(id).is_some());
        let holders: Vec<usize> = holders.map(|(at, _)| at).collect();
        let holder = self.dice.one_of(&holders).expect("a copy with it");
        for _ in 0..[1, 2, 6, 1_000][self.dice.roll(4)] {
            let mut time = || self.dice.one_of(&times).expect("a time");
            let (at, one, other) = (time(), time(), time());
            let (key, text) = match self.dice.roll(6) {
                0 => ("Stayed", "in the trash".to_string()),
                1 => ("Answer", format!("kept {one} gone {other}")),
                2 => (
                    "Answer",
                    format!("folder-took {one} folder-against {other}"),
                ),
                _ => ("Answer", format!("took {one} against {other}")),
            };
            let item = CustomDataItem {
                value: Some(CustomDataValue::String(text)),
                last_modification_time: None,
            };
            let mut entry = self.copies[holder].db.entry_mut(id).expect("the entry");
            let key = format!("FerrisPass.{key}.{at}");
            entry.custom_data.insert(key, item);
        }
        self.log
            .push(format!("answers nobody has given on {holder} about {id:?}"));
    }

    /// One of its earlier versions, by the way the vault does it. Not one that
    /// costs what the entry holds now: somebody has to agree to that.
    fn bring_back(&mut self, mac: usize, id: EntryId) {
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let every = history::newest_first(&entry).count();
        let number = self.dice.roll(every.max(1));
        let Some(version) = history::place_of(&entry, number).and_then(|at| entry.historical(at))
        else {
            return;
        };
        if history::lost_by_bringing_back(&entry, number).0 {
            return;
        }
        let version = Entry::clone(&version);
        let held = |entry: &Entry, field: &str| entry.get(field).unwrap_or_default().to_string();
        let is_another = |field: &&str| held(&version, field) != held(&entry, field);
        let changed: Vec<&'static str> = FIELDS.iter().copied().filter(is_another).collect();
        if changed.is_empty() && version.tags == entry.tags {
            return;
        }
        let now = self.stamp(mac, [entry.times.last_modification, None]);
        let mut entry = self.copies[mac].db.entry_mut(id).expect("the entry");
        history::archive_before_bringing_back(&mut entry, number);
        entry.times.last_modification = Some(now);
        entry.fields = version.fields.clone();
        entry.tags = version.tags.clone();
        self.log.push(format!(
            "{mac} brings back version {number} of {id:?} at {now}"
        ));
        // One change of all fields at once: none of them knows of another one.
        for field in changed {
            let value = held(&version, field);
            let change = self.happened(mac, id, Happened::Set { field, value });
            self.copies[mac].heads.insert((id, field), [change].into());
        }
    }

    /// Something that is no field of these three.
    fn tag(&mut self, mac: usize, id: EntryId) {
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let now = self.stamp(mac, [entry.times.last_modification, None]);
        let mut entry = self.copies[mac].db.entry_mut(id).expect("the entry");
        history::archive(&mut entry);
        let tag = format!("tag {}", self.events.len());
        entry.tags.push(tag.clone());
        entry.times.last_modification = Some(now);
        self.log.push(format!("{mac} {tag} {id:?} at {now}"));
    }

    fn relocate(&mut self, mac: usize, id: EntryId, to: GroupId, previous: Option<GroupId>) {
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let times = [entry.times.last_modification, entry.times.location_changed];
        let now = self.stamp(mac, times);
        let mut entry = self.copies[mac].db.entry_mut(id).expect("the entry");
        history::archive(&mut entry);
        entry.move_to(to).expect("a folder");
        entry.previous_parent_group = previous;
        entry.times.last_modification = Some(now);
        entry.times.location_changed = Some(now);
    }

    /// By a clock that is right. A folder has no earlier versions, so against
    /// a move that is dated a day ahead every answer is undone by the Mac that
    /// made it, until that day has come.
    fn relocate_folder(&mut self, mac: usize, id: GroupId, to: GroupId, previous: Option<GroupId>) {
        let ahead = std::mem::take(&mut self.copies[mac].ahead);
        let folder = self.copies[mac].db.group(id).expect("the folder");
        let times = [
            folder.times.last_modification,
            folder.times.location_changed,
        ];
        let now = self.stamp(mac, times);
        let mut folder = self.copies[mac].db.group_mut(id).expect("the folder");
        folder.move_to(to).expect("not into itself");
        folder.previous_parent_group = previous;
        folder.times.last_modification = Some(now);
        folder.times.location_changed = Some(now);
        self.copies[mac].ahead = ahead;
    }

    fn entries(&self, mac: usize, in_trash: bool) -> Vec<EntryId> {
        let db = &self.copies[mac].db;
        let mut ids: Vec<EntryId> = db
            .iter_all_entries()
            .filter(|entry| is_in_trash(db, entry.parent().id()) == in_trash)
            .map(|entry| entry.id())
            .collect();
        ids.sort_unstable_by_key(EntryId::uuid);
        ids
    }

    fn folders(&self, mac: usize, in_trash: bool) -> Vec<GroupId> {
        let db = &self.copies[mac].db;
        let bin = db.recycle_bin().map(|bin| bin.id());
        let mut folders: Vec<(String, GroupId)> = db
            .iter_all_groups()
            .map(|folder| (folder.name.clone(), folder.id()))
            .filter(|(_, id)| *id != db.root().id() && Some(*id) != bin)
            .filter(|(_, id)| is_in_trash(db, *id) == in_trash)
            .collect();
        folders.sort_unstable_by(|one, other| one.0.cmp(&other.0));
        folders.into_iter().map(|(_, id)| id).collect()
    }

    fn below(&self, mac: usize, folder: GroupId) -> Vec<EntryId> {
        let db = &self.copies[mac].db;
        let entries = db.iter_all_entries();
        entries
            .filter(|entry| group_is_within(db, entry.parent().id(), folder))
            .map(|entry| entry.id())
            .collect()
    }

    fn delete_for_good(&mut self, mac: usize, id: EntryId, is_along: bool) {
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let times = [entry.times.last_modification, entry.times.location_changed];
        let at = self.stamp(mac, times);
        let versions = times_of(&entry);
        let mut record = Record::of_entry(&entry, at);
        if is_along {
            record = record.with_its_folder();
        }
        let db = &mut self.copies[mac].db;
        history::delete(db.entry_mut(id).expect("the entry"));
        db.deleted_objects.insert(id.uuid(), Some(at));
        deleted::note(db, [(id.uuid(), record)]);
        // Somebody else can have changed it in one of these seconds. Then the
        // deletion says that it knew that.
        let copy = &self.copies[mac];
        let is_unheard_of = |(at, event): (usize, &Event)| {
            let mut times = versions.iter().map(|((_, time), _)| *time);
            let is_one = event.entry == id && times.any(|time| time == Some(event.at));
            is_one && !copy.knows.contains(&at)
        };
        if self.events.iter().enumerate().any(is_unheard_of) {
            self.had_two_of_one_second.insert(id);
        }
        self.note_the_times(versions);
        self.happened(mac, id, Happened::Gone);
        self.copies[mac].heads.retain(|(entry, _), _| *entry != id);
    }

    fn delete_folder_for_good(&mut self, mac: usize, id: GroupId, is_along: bool) {
        for entry in self.below(mac, id) {
            if self.copies[mac].db.entry(entry).map(|it| it.parent().id()) == Some(id) {
                self.delete_for_good(mac, entry, true);
            }
        }
        let db = &self.copies[mac].db;
        let folder = db.group(id).expect("the folder");
        let times = [
            folder.times.last_modification,
            folder.times.location_changed,
        ];
        let at = self.stamp(mac, times);
        let mut record = Record::of_folder(&folder, at);
        if is_along {
            record = record.with_its_folder();
        }
        let below: Vec<GroupId> = folder.groups().map(|below| below.id()).collect();
        for folder in below {
            self.delete_folder_for_good(mac, folder, true);
        }
        let db = &mut self.copies[mac].db;
        db.group_mut(id).expect("the folder").remove();
        db.deleted_objects.insert(id.uuid(), Some(at));
        deleted::note(db, [(id.uuid(), record)]);
    }

    fn step(&mut self) {
        let mac = self.dice.roll(self.setup.macs);
        let live = self.entries(mac, false);
        let thrown = self.entries(mac, true);
        let number = self.events.len();
        let bin = self.copies[mac].db.recycle_bin().expect("a trash").id();
        match self.dice.roll(25) {
            16 | 17 if self.setup.invents => {
                if let Some(id) = self.dice.one_of(&[live, thrown].concat()) {
                    self.invent_answers(id);
                }
            }
            5 | 16 if self.setup.brings_back => {
                if let Some(id) = self.dice.one_of(&live) {
                    self.bring_back(mac, id);
                }
            }
            0..=4 => {
                if let Some(id) = self.dice.one_of(&live) {
                    let field = SECRETS[self.dice.roll(2)];
                    self.set(mac, id, field, format!("secret {number}"), true);
                }
            }
            // Back to a secret it had before.
            5 => {
                if let Some(id) = self.dice.one_of(&live) {
                    let entry = self.copies[mac].db.entry(id).expect("the entry");
                    let now = entry.get(fields::PASSWORD).map(str::to_string);
                    let earlier = history::newest_first(&entry);
                    let earlier = earlier.filter_map(|it| it.get(fields::PASSWORD));
                    let before = earlier
                        .map(str::to_string)
                        .find(|it| Some(it) != now.as_ref());
                    if let Some(before) = before {
                        self.set(mac, id, fields::PASSWORD, before, true);
                    }
                }
            }
            6 | 7 => {
                if let Some(id) = self.dice.one_of(&live) {
                    self.set(mac, id, fields::NOTES, format!("note {number}"), true);
                }
            }
            8 => {
                let folders = self.folders(mac, false);
                if let (Some(id), Some(to)) = (self.dice.one_of(&live), self.dice.one_of(&folders))
                {
                    self.relocate(mac, id, to, None);
                }
            }
            9 | 10 => {
                if let Some(id) = self.dice.one_of(&live) {
                    let from = self.copies[mac].db.entry(id).expect("it").parent().id();
                    self.relocate(mac, id, bin, Some(from));
                    self.log.push(format!("{mac} throws away {id:?}"));
                }
            }
            11 => {
                if let Some(id) = self.dice.one_of(&thrown) {
                    let root = self.copies[mac].db.root().id();
                    self.relocate(mac, id, root, None);
                    self.happened(mac, id, Happened::Restored);
                }
            }
            12 => {
                if let Some(id) = self.dice.one_of(&thrown) {
                    self.delete_for_good(mac, id, false);
                }
            }
            13 => self.create(mac),
            14 => self.folder_step(mac, bin),
            15 if self.setup.macs > 1 => {
                let other = (mac + 1 + self.dice.roll(self.setup.macs - 1)) % self.setup.macs;
                self.exchange(mac, other);
            }
            16 | 17 => {
                if let Some(id) = self.dice.one_of(&live) {
                    self.tag(mac, id);
                }
            }
            18 => {
                if let Some(id) = self.dice.one_of(&live) {
                    let field = FIELDS[self.dice.roll(3)];
                    self.set(mac, id, field, String::new(), true);
                }
            }
            _ if self.setup.has_a_cloud => {
                self.sync(mac);
            }
            _ => {
                let other = (mac + 1) % self.setup.macs;
                self.exchange(mac, other);
            }
        }
        let passes = [0, 1, 3, 40, 300, 900, 2_000];
        let seconds = passes[self.dice.roll(passes.len())];
        self.pass(seconds);
    }

    fn folder_step(&mut self, mac: usize, bin: GroupId) {
        let (live, thrown) = (self.folders(mac, false), self.folders(mac, true));
        match self.dice.roll(4) {
            0 | 1 => {
                if let Some(id) = self.dice.one_of(&live) {
                    let db = &self.copies[mac].db;
                    let from = db
                        .group(id)
                        .and_then(|it| it.parent().map(|above| above.id()));
                    self.relocate_folder(mac, id, bin, from);
                    self.log.push(format!("{mac} throws away folder {id:?}"));
                }
            }
            2 => {
                if let Some(id) = self.dice.one_of(&thrown) {
                    let root = self.copies[mac].db.root().id();
                    // Thrown away and taken back before anybody else has heard
                    // of it: nothing has happened.
                    let is_thrown =
                        |copy: &Copy| copy.db.group(id).is_some() && is_in_trash(&copy.db, id);
                    let mut others = self.copies.iter().enumerate();
                    let was_seen = others.any(|(at, copy)| at != mac && is_thrown(copy));
                    self.relocate_folder(mac, id, root, None);
                    self.log.push(format!("{mac} restores folder {id:?}"));
                    for entry in self.below(mac, id).into_iter().filter(|_| was_seen) {
                        self.happened(mac, entry, Happened::Restored);
                    }
                }
            }
            _ => {
                if let Some(id) = self.dice.one_of(&thrown) {
                    self.log.push(format!("{mac} deletes folder {id:?}"));
                    self.delete_folder_for_good(mac, id, false);
                }
            }
        }
    }

    /// With few or no earlier versions the common one can be gone, and then a
    /// time decides. That is only as good as the clocks, and as what the state
    /// knows about the last exchange.
    fn can_tell(&self) -> bool {
        let setup = &self.setup;
        let believes_all = setup.clocks != Clocks::ADayAhead;
        setup.limit < 0 || (believes_all && setup.knows_together && !setup.has_a_cloud)
    }

    /// A single case is told whatever the reason is, or only for those that
    /// `FERRISPASS_RANDOM_STOP` names.
    fn is_rare(&self, why: Rare, is_it: bool) -> bool {
        let is_excused = || {
            let stop = std::env::var("FERRISPASS_RANDOM_STOP");
            let why = format!("{why:?}");
            stop.is_ok_and(|stop| stop.split(',').all(|stop| stop != why))
        };
        let is_one = is_it && (!self.is_told || is_excused());
        if is_one && self.excused.borrow_mut().insert(why) {
            let mut cases = RARE[why as usize].lock().expect("nobody panics here");
            cases.insert(self.seed);
        }
        is_one
    }

    fn is_a_wrong_clock(&self, id: Uuid) -> bool {
        self.is_rare(Rare::WrongClock, self.are_wrongly_dated.contains(&id))
    }

    /// Before two copies are put together.
    fn note_wrong_times(&mut self, dbs: [&Database; 2], together: Option<NaiveDateTime>) {
        let believed = self.now + super::MAX_CLOCK_SKEW;
        let is_wrong = |time: Option<NaiveDateTime>| time.is_some_and(|time| time > believed);
        self.is_exchange_wrong = is_wrong(together);
        for db in dbs {
            let entries = db.iter_all_entries().filter(|entry| {
                let versions = super::common::line_of(entry);
                versions.iter().any(|version| {
                    let times = &version.times;
                    is_wrong(times.last_modification) || is_wrong(times.location_changed)
                })
            });
            let deleted = db.deleted_objects.iter().filter(|(_, at)| is_wrong(**at));
            self.have_a_wrong_time
                .extend(entries.map(|entry| entry.id().uuid()));
            self.have_a_wrong_time.extend(deleted.map(|(id, _)| *id));
            if self.is_exchange_wrong {
                let every = db.iter_all_entries().map(|entry| entry.id().uuid());
                self.are_wrongly_dated.extend(every);
            }
        }
        self.are_wrongly_dated.extend(&self.have_a_wrong_time);
    }

    /// Whether nothing can say that a secret goes.
    fn is_lost_by_the_limits(&self, id: EntryId) -> bool {
        let setup = &self.setup;
        let is_short = (0..=2).contains(&setup.limit);
        let is_wrong =
            is_short && self.is_exchange_wrong && self.have_a_wrong_time.contains(&id.uuid());
        let is_misled = is_short && setup.knows_together && setup.has_a_cloud;
        let is_lost = self.is_rare(Rare::LostByInvented, is_short && setup.invents)
            || self.is_rare(Rare::LostByWrongClock, is_wrong)
            || self.is_rare(Rare::LostByAThird, is_misled);
        if is_lost {
            self.are_lost.borrow_mut().insert(id.uuid());
        }
        is_lost || self.are_lost.borrow().contains(&id.uuid())
    }

    /// Whether the times of two changes say something wrong.
    fn has_a_wrong_time(&self, heads: [&Heads; 2]) -> bool {
        let mut every = heads.into_iter().flatten();
        let is_wrong = every.any(|change| {
            let id = self.events[*change].entry.uuid();
            self.are_wrongly_dated.contains(&id)
        });
        self.is_rare(Rare::WrongClock, is_wrong) || self.is_of_two_in_one_second(heads)
    }

    fn is_of_two_in_one_second(&self, heads: [&Heads; 2]) -> bool {
        let mut every = heads.into_iter().flatten();
        let is_one_second = every.any(|change| {
            let entry = self.events[*change].entry;
            self.is_of_one_second(*change) || self.had_two_of_one_second.contains(&entry)
        });
        self.is_rare(Rare::OneSecond, is_one_second)
    }

    /// What the versions cannot tell about these two.
    fn is_hidden(&self, copies: [usize; 2], heads: [&Heads; 2]) -> bool {
        self.has_a_wrong_time(heads) || self.is_out_of_order(copies, heads)
    }

    fn is_out_of_order(&self, copies: [usize; 2], heads: [&Heads; 2]) -> bool {
        let every = || heads.into_iter().flatten().copied();
        let is_new = |change| copies.iter().any(|copy| self.has_a_new_time(*copy, change));
        self.is_rare(Rare::NewTime, every().any(is_new))
            || self.is_rare(
                Rare::BroughtBack,
                every().any(|change| self.is_brought_back(change)),
            )
    }

    fn count(&self, what: [bool; 3]) {
        let limits = [0, 1, 2, 10, -1];
        let limit = limits.iter().position(|limit| *limit == self.setup.limit);
        let counts = &COUNTS[limit.expect("a limit")][usize::from(self.setup.knows_together)];
        for (count, _) in counts.iter().zip(what).filter(|(_, is)| *is) {
            count.fetch_add(1, Relaxed);
        }
    }

    fn is_live(&self, copy: usize, id: EntryId) -> bool {
        let db = &self.copies[copy].db;
        let folder = db.entry(id).map(|entry| entry.parent().id());
        folder.is_some_and(|folder| !is_in_trash(db, folder))
    }

    fn value_of(&self, change: usize) -> &str {
        match &self.events[change].what {
            Happened::Set { value, .. } => value,
            _ => "",
        }
    }

    /// Whether all these copies have heard of a change. Two people who have
    /// decided the same have made one decision.
    fn knows(&self, known: &BTreeSet<usize>, change: usize) -> bool {
        let decision = |change: usize| {
            let Event {
                entry,
                took,
                against,
                ..
            } = &self.events[change];
            (entry, took, against)
        };
        let is_decision = !self.events[change].took.is_empty();
        known.contains(&change)
            || (is_decision
                && known
                    .iter()
                    .any(|known| decision(*known) == decision(change)))
    }

    /// Of an answer it is enough to know what it has taken.
    fn knows_what_it_took(&self, known: &BTreeSet<usize>, change: usize) -> bool {
        let mut took = self.events[change].took.iter();
        self.knows(known, change) || took.any(|took| self.knows_what_it_took(known, *took))
    }

    /// Two sides hold the same. What one of the changes went on from has been
    /// replaced since, also if the value is the same again.
    fn latest(&self, here: &Heads, there: &Heads) -> Heads {
        let every: Heads = here.union(there).copied().collect();
        let knew = |one: usize, other: usize| self.knows(&self.events[one].knew, other);
        let is_replaced = |one: &usize| {
            let mut others = every.iter().filter(|other| *other != one);
            others.any(|other| knew(*other, *one) && !knew(*one, *other))
        };
        let latest = every.iter().filter(|one| !is_replaced(one));
        latest.copied().collect()
    }

    /// Which of two copies has the later one, by what they have heard of.
    fn relation(&self, copies: [usize; 2], here: &Heads, there: &Heads) -> Relation {
        let value = |heads: &Heads| heads.first().map(|change| self.value_of(*change));
        if value(here) == value(there) {
            return Relation::Same;
        }
        let [known_here, known_there] = copies.map(|copy| &self.copies[copy].knows);
        type Knows<'k> = &'k dyn Fn(&BTreeSet<usize>, usize) -> bool;
        let later = |knows: Knows<'_>| {
            let here = here.iter().any(|change| knows(known_there, *change));
            match [there.iter().any(|change| knows(known_here, *change)), here] {
                [true, false] => Some(Side::Local),
                [false, true] => Some(Side::Remote),
                _ => None,
            }
        };
        // Somebody can have deleted what they had decided, and got back what
        // they had decided against.
        let refuses = |one: &Heads, other: &Heads| {
            let against = |change| {
                one.iter()
                    .any(|it| self.events[*it].against.contains(change))
            };
            other.iter().all(against)
        };
        let refused = || match [refuses(here, there), refuses(there, here)] {
            [true, false] => Some(Side::Local),
            [false, true] => Some(Side::Remote),
            _ => None,
        };
        let side = later(&|known, change| self.knows(known, change))
            .or_else(|| later(&|known, change| self.knows_what_it_took(known, change)))
            .or_else(refused);
        side.map_or(Relation::Apart, Relation::Later)
    }

    /// The changes an answer goes back to, or the change itself.
    fn origins(&self, change: usize) -> Vec<usize> {
        let took = &self.events[change].took;
        if took.is_empty() {
            return vec![change];
        }
        took.iter().flat_map(|took| self.origins(*took)).collect()
    }

    /// Whether this copy has heard of a change, and has no version of its time.
    fn has_a_new_time(&self, copy: usize, change: usize) -> bool {
        let copy = &self.copies[copy];
        self.origins(change).into_iter().any(|change| {
            let Event { entry, at, .. } = &self.events[change];
            let entry = copy.db.entry(*entry);
            copy.knows.contains(&change)
                && entry.is_some_and(|entry| {
                    let mut line = super::common::line_of(&entry).into_iter();
                    !line.any(|version| version.times.last_modification == Some(*at))
                })
        })
    }

    fn is_of_one_second(&self, change: usize) -> bool {
        self.origins(change).into_iter().any(|change| {
            let one = &self.events[change];
            let mut others = self.events.iter().enumerate();
            others.any(|(at, other)| {
                let knows = one.knew.contains(&at) || other.knew.contains(&change);
                at != change && other.entry == one.entry && other.at == one.at && !knows
            })
        })
    }

    /// Remember the time of each version, before one of two is gone.
    fn note_the_times(&mut self, versions: Vec<Version>) {
        for (version, holds) in versions {
            let held = self.held.entry(version).or_insert_with(|| holds.clone());
            if *held != holds {
                self.had_two_of_one_second.insert(version.0);
            }
        }
    }

    /// Whether somebody has set what had been there before.
    fn is_brought_back(&self, change: usize) -> bool {
        let Happened::Set { field, value } = &self.events[change].what else {
            return false;
        };
        self.origins(change).into_iter().any(|origin| {
            let mut knew = self.events[origin]
                .knew
                .iter()
                .map(|one| &self.events[*one]);
            let entry = self.events[origin].entry;
            knew.any(|one| {
                let is_it = |set: &str, to: &String| set == *field && to == value;
                one.entry == entry
                    && matches!(&one.what, Happened::Set { field, value } if is_it(field, value))
            })
        })
    }

    /// Hold what a merge has made of the entries against who knew what:
    /// 1. What only one person has changed is taken, and nobody is asked.
    /// 2. Of two secrets, or two answers, that did not know of each other,
    ///    none goes without a question.
    /// 3. A secret nobody was asked about is still there afterwards.
    fn judged(
        &self,
        [mac, other]: [usize; 2],
        merged: &Database,
        asked: &Asked,
        by_0_9_5: bool,
    ) -> Vec<Outcome> {
        let story = || self.story();
        let is_judged = !by_0_9_5 && !self.setup.with_0_9_5;
        let keeps_all = self.setup.limit < 0;
        let mut secrets = secrets_of(merged);
        let mut outcomes = Vec::new();
        for entry in merged.iter_all_entries() {
            let id = entry.id();
            let kept = secrets.remove(&id).unwrap_or_default();
            let is_live = self.is_live(mac, id) && self.is_live(other, id);
            for field in FIELDS {
                let heads = [mac, other].map(|at| self.copies[at].heads.get(&(id, field)));
                let value = entry.get(field).unwrap_or_default().to_string();
                let outcome = |heads: &Heads, against: Option<Heads>| Outcome {
                    entry: id,
                    field,
                    value: value.clone(),
                    heads: heads.clone(),
                    against,
                };
                let (here, there) = match heads {
                    [Some(here), Some(there)] => (here, there),
                    [Some(one), None] | [None, Some(one)] => {
                        outcomes.push(outcome(one, None));
                        continue;
                    }
                    [None, None] => continue,
                };
                let values = [here, there].map(|heads| {
                    let change = heads.first().expect("a change");
                    self.value_of(*change)
                });
                let is_secret = SECRETS.contains(&field);
                let was_asked = asked.contains(&(id, field));
                let relation = self.relation([mac, other], here, there);
                let about = || {
                    format!(
                        "{field} of {id:?}, {here:?} {:?} here and {there:?} {:?} there, \
                         {relation:?}, is {value:?}, asked: {was_asked}\n{}",
                        values[0],
                        values[1],
                        story()
                    )
                };
                if is_judged && is_secret && relation != Relation::Same {
                    self.count([true, was_asked, was_asked && relation != Relation::Apart]);
                }
                let is_lost = |value: &str| is_secret && !value.is_empty() && !kept.contains(value);
                // An answer from before holds against what 0.9.5 has taken by
                // its time.
                let was_ever_asked = was_asked || self.asked.contains(&(id, field));
                if self.setup.with_0_9_5 && !by_0_9_5 && !was_ever_asked {
                    let is_lost = match relation {
                        Relation::Same => false,
                        Relation::Later(side) => is_lost(values[usize::from(side == Side::Remote)]),
                        Relation::Apart => values.iter().any(|value| is_lost(value)),
                    };
                    let is_short = (0..=2).contains(&self.setup.limit);
                    assert!(
                        !is_lost || self.is_rare(Rare::LostWith095, is_short),
                        "gone with 0.9.5: {}",
                        about()
                    );
                }
                match relation {
                    Relation::Same => {
                        outcomes.push(outcome(&self.latest(here, there), None));
                        continue;
                    }
                    Relation::Later(side) if is_judged => {
                        let later = values[usize::from(side == Side::Remote)];
                        assert!(
                            !was_asked
                                || !keeps_all
                                || self.is_rare(
                                    Rare::AskedByWrongClock,
                                    self.are_wrongly_dated.contains(&id.uuid()),
                                )
                                || self.is_hidden([mac, other], [here, there])
                                || self.is_rare(Rare::Invented, self.setup.invents)
                                || self.is_rare(Rare::InBetween, true),
                            "needless: {}",
                            about()
                        );
                        // Nothing tells what is newer if both have the time
                        // of one second, or a new one.
                        let two = [here, there];
                        let is_excused = || {
                            if is_lost(later) {
                                self.is_lost_by_the_limits(id)
                                    || self.is_of_two_in_one_second(two)
                                    || self.is_out_of_order([mac, other], two)
                            } else {
                                self.is_hidden([mac, other], two)
                                    || self.is_rare(Rare::Invented, self.setup.invents)
                            }
                        };
                        assert!(
                            was_asked
                                || value == later
                                || (!keeps_all && !is_secret)
                                // Nobody is asked in the trash as long as
                                // what loses stays.
                                || (is_secret && !is_live && kept.contains(later))
                                || is_excused()
                                || self.is_rare(
                                    Rare::OlderIsCurrent,
                                    !keeps_all && !is_lost(later),
                                )
                                || self.is_rare(Rare::InBetween, !is_secret),
                            "the older one: {}",
                            about()
                        );
                    }
                    Relation::Apart if is_judged && is_secret && !was_asked => {
                        assert!(
                            !values.iter().any(|value| is_lost(value))
                                || self.is_lost_by_the_limits(id)
                                || self.is_of_two_in_one_second([here, there]),
                            "gone without a word: {}",
                            about()
                        );
                        assert!(
                            !is_live
                                || self.is_hidden([mac, other], [here, there])
                                || self.is_rare(Rare::Invented, self.setup.invents)
                                || self.is_rare(Rare::NobodyWasAsked, !keeps_all),
                            "nobody was asked: {}",
                            about()
                        );
                    }
                    _ => {}
                }
                let (taken, refused) = if value == values[0] {
                    (here, there)
                } else {
                    (there, here)
                };
                let is_decision = match relation {
                    Relation::Later(side) => {
                        was_asked || value != values[usize::from(side == Side::Remote)]
                    }
                    _ => true,
                };
                outcomes.push(outcome(taken, is_decision.then(|| refused.clone())));
            }
        }
        outcomes
    }

    /// Merge the other copy into this one, and answer whatever is asked. Gives
    /// back whether it has to be sent, and what was decided.
    fn merged(&mut self, mac: usize, other: usize) -> (Database, bool, Vec<Outcome>) {
        CLOCK.set(Some(self.now + self.copies[mac].ahead));
        let together = self.copies[mac].together.get(&other).copied();
        let known = Known::new(together.filter(|_| self.setup.knows_together), []);
        let [local, remote] = [mac, other].map(|at| self.copies[at].db.clone());
        for db in [&local, &remote] {
            let every = db.iter_all_entries();
            self.note_the_times(every.flat_map(|entry| times_of(&entry)).collect());
        }
        self.note_wrong_times([&local, &remote], known.together);
        if self.is_told {
            self.tell_versions(&local, &remote);
        }
        if self.setup.with_0_9_5 && !self.is_resting && self.dice.roll(3) == 0 {
            let merged = by_0_9_5(&local, &remote);
            self.log.push(format!("{mac} takes in {other} with 0.9.5"));
            for db in [&local, &remote] {
                for (id, secrets) in secrets_of(db) {
                    let kept = secrets_of(&merged).remove(&id).unwrap_or_default();
                    let lost = secrets.difference(&kept).map(|secret| (id, secret.clone()));
                    self.lost_by_0_9_5.extend(lost);
                }
            }
            self.note_what_left_the_trash([&local, &remote], &merged);
            let decided = self.judged([mac, other], &merged, &Asked::new(), true);
            return (merged, true, decided);
        }
        let report = compare(&local, &remote, &known);
        self.log.push(format!(
            "{mac} takes in {other} at {}: {:?} {:?}",
            self.now,
            report.questions(),
            told_plan(&report.plan)
        ));
        let mut answers = Answers::default();
        let mut asked = Asked::new();
        for question in report.questions() {
            let side = [Side::Local, Side::Remote][self.dice.roll(2)];
            answers.give(question.thing.clone(), side);
            match (&question.thing, &question.deleted) {
                (Thing::Entry(id), Some(_)) => {
                    self.asked_whether_it_goes.insert(EntryId::from_uuid(*id));
                }
                (Thing::Folder(id), Some(deleted)) => {
                    let holder = if deleted.on == Side::Local {
                        other
                    } else {
                        mac
                    };
                    let mut folders = self.copies[holder].db.iter_all_groups();
                    let folder = folders.find(|folder| folder.id().uuid() == *id);
                    let folder = folder.expect("the folder").id();
                    let below = self.below(holder, folder);
                    self.asked_whether_it_goes.extend(below);
                }
                (Thing::Entry(id), None) => {
                    let id = EntryId::from_uuid(*id);
                    for one in &question.differences {
                        asked.extend(match &one.what {
                            What::Password => Some((id, fields::PASSWORD)),
                            What::Own(name) if name == PIN => Some((id, PIN)),
                            What::Notes => Some((id, fields::NOTES)),
                            _ => None,
                        });
                    }
                }
                _ => {}
            }
        }
        let merged = apply(&local, &remote, &answers, &report)
            .unwrap_or_else(|error| panic!("{error}\n{}", self.story()));
        self.note_what_left_the_trash([&local, &remote], &merged);
        // Nobody is asked about it again: not this Mac, if the outcome did not
        // reach the other copy, and not somebody else who gets it.
        {
            let is_short = self.is_short_of_versions() || (0..10).contains(&self.setup.limit);
            for [here, there] in [[&merged, &remote], [&local, &merged]] {
                let again = compare(here, there, &known);
                if self.is_told && !again.questions().is_empty() {
                    self.log.push("what came out and what was there".into());
                    self.tell_versions(here, there);
                }
                let mut again_asked = again.questions().iter().filter(|question| {
                    let (Thing::Entry(id) | Thing::Folder(id)) = question.thing else {
                        return true;
                    };
                    !self.is_a_wrong_clock(id)
                });
                // With a full list the version of one side can go. Then the
                // question has said so.
                let said_so = |question: &Question| {
                    let mut before = report.questions().iter();
                    before.any(|before| {
                        let stays = before.other_stays;
                        before.thing == question.thing
                            && before.content.is_some()
                            && !(stays.here && stays.there)
                    })
                };
                let is_fine = |question: &Question| {
                    let mut before = report.questions().iter();
                    let was_asked = before.any(|before| before.thing == question.thing);
                    said_so(question)
                        || self.is_rare(Rare::Invented, self.setup.invents)
                        || self.is_rare(Rare::AskedAgain, is_short && was_asked)
                        || self.is_rare(Rare::AskedLater, is_short && !was_asked)
                };
                assert!(
                    again_asked.all(is_fine),
                    "{:?} is asked again\n{}",
                    again.questions(),
                    self.story()
                );
            }
        }
        let sends = report.has_local_contribution() || !report.questions().is_empty();
        let decided = self.judged([mac, other], &merged, &asked, false);
        for one in decided.iter().filter(|one| one.against.is_some()) {
            let (value, id) = (&one.value, one.entry);
            self.log.push(format!("  decided: {value:?} {id:?}"));
        }
        self.asked.extend(asked);
        (merged, sends, decided)
    }

    fn note_what_left_the_trash(&mut self, sides: [&Database; 2], merged: &Database) {
        for db in sides {
            let thrown = db.iter_all_entries().filter(|entry| {
                merged.entry(entry.id()).is_none() && is_in_trash(db, entry.parent().id())
            });
            self.gone_from_the_trash
                .extend(thrown.map(|entry| entry.id()));
        }
    }

    /// The versions of every entry that is not the same in both copies.
    fn tell_versions(&mut self, local: &Database, remote: &Database) {
        let folders = |db: &Database| -> BTreeMap<String, String> {
            let folders = db.iter_all_groups().map(|folder| {
                let above = folder.parent().map(|above| above.id().uuid().to_string());
                let is_away = is_in_trash(db, folder.id());
                let moved = folder.times.location_changed;
                let told = format!("in {above:?} since {moved:?}, in the trash: {is_away}");
                (folder.id().uuid().to_string(), told)
            });
            folders.collect()
        };
        let [here, there] = [local, remote].map(folders);
        for (id, told) in &here {
            if there.get(id) != Some(told) {
                let there = there.get(id);
                self.log
                    .push(format!("  folder {id} here {told}, there {there:?}"));
            }
        }
        for entry in local.iter_all_entries() {
            let id = entry.id();
            let [here, there] = [local, remote].map(|db| {
                let entry = db.entry(id)?;
                let mut contents = Contents::default();
                let mut told: Vec<String> = Vec::new();
                for version in super::common::line_of(&entry) {
                    let digest = history_version_digest(&version, &mut contents);
                    let held = [fields::PASSWORD, PIN, fields::NOTES];
                    let held = held.map(|field| version.get(field).unwrap_or_default());
                    let times = [
                        version.times.last_modification,
                        version.times.location_changed,
                    ];
                    let times = times.map(|at| at.map(|at| at.format("%d %T").to_string()));
                    for (key, item) in &version.custom_data {
                        if super::answered::is_answer(key) {
                            told.push(format!("{key} {:?}", item.value));
                        }
                    }
                    told.push(format!(
                        "{times:?} {:02x}{:02x} {held:?}",
                        digest[0], digest[1]
                    ));
                }
                let folder = entry.parent().id().uuid().to_string();
                let is_away = is_in_trash(db, entry.parent().id());
                let place = if is_away { "the trash" } else { &folder[..8] };
                told.push(format!("in {place}"));
                Some(told)
            });
            if here != there {
                self.log.push(format!(
                    "  {id:?}\n    here  {}\n    there {}",
                    here.unwrap_or_default().join("\n          "),
                    there.unwrap_or_default().join("\n          "),
                ));
            }
        }
    }

    fn note_together(&mut self, mac: usize, other: usize) {
        for (one, two) in [(mac, other), (other, mac)] {
            let now = self.now + self.copies[one].ahead;
            self.copies[one].together.insert(two, now);
        }
    }

    /// What this copy knows from now on.
    fn learn(&mut self, copy: usize, mut known: BTreeSet<usize>, outcomes: Vec<Outcome>) {
        let knew = known.clone();
        let at = self.now + self.copies[copy].ahead;
        let mut heads = HashMap::new();
        for one in outcomes {
            let now = if let Some(against) = one.against {
                let number = self.events.len();
                known.insert(number);
                self.events.push(Event {
                    entry: one.entry,
                    what: Happened::Set {
                        field: one.field,
                        value: one.value,
                    },
                    knew: knew.clone(),
                    took: one.heads,
                    against,
                    at,
                });
                [number].into()
            } else {
                one.heads
            };
            heads.insert((one.entry, one.field), now);
        }
        self.copies[copy].knows = known;
        self.copies[copy].heads = heads;
    }

    /// A Mac and the cloud. Gives back whether anything was written.
    fn sync(&mut self, mac: usize) -> bool {
        let cloud = self.copies.len() - 1;
        let (merged, sends, decided) = self.merged(mac, cloud);
        let known: BTreeSet<usize> = self.copies[mac]
            .knows
            .union(&self.copies[cloud].knows)
            .copied()
            .collect();
        let mut wrote = false;
        if merged != self.copies[mac].db {
            wrote = true;
            self.copies[mac].db = merged.clone();
        }
        if sends && merged != self.copies[cloud].db {
            wrote = true;
            self.copies[cloud].db = merged;
        }
        self.learn(mac, known, decided);
        if sends || self.copies[cloud].db == self.copies[mac].db {
            self.copies[cloud].knows = self.copies[mac].knows.clone();
            self.copies[cloud].heads = self.copies[mac].heads.clone();
        }
        self.note_together(mac, cloud);
        wrote
    }

    /// Two Macs that each settle the same two files, one after the other, and
    /// neither has seen what came out on the other one.
    fn exchange(&mut self, mac: usize, other: usize) -> bool {
        let (merged, _, decided_here) = self.merged(mac, other);
        let (theirs, _, decided_there) = self.merged(other, mac);
        let known: BTreeSet<usize> = self.copies[mac]
            .knows
            .union(&self.copies[other].knows)
            .copied()
            .collect();
        let mut wrote = false;
        self.learn(mac, known.clone(), decided_here);
        self.learn(other, known, decided_there);
        for (at, db) in [(mac, merged), (other, theirs)] {
            wrote |= db != self.copies[at].db;
            self.copies[at].db = db;
        }
        self.note_together(mac, other);
        wrote
    }

    fn come_to_rest(&mut self) {
        self.is_resting = true;
        // Without earlier versions an answer against a clock that is a day
        // ahead does not hold. Somebody has to say the other thing once.
        for _ in 0..40 {
            self.pass(600);
            let mut wrote = false;
            for mac in 0..self.setup.macs {
                wrote |= if self.setup.has_a_cloud {
                    self.sync(mac)
                } else {
                    self.exchange(mac, (mac + 1) % self.setup.macs)
                };
            }
            if !wrote {
                return;
            }
        }
        // Where hardly any version stays and a clock is a day ahead, nothing
        // tells them who knew what until that day has come. And 0.9.5 sends
        // times that nobody else believes until then.
        assert!(
            self.is_rare(
                Rare::NeverAtRest,
                self.is_short_of_versions()
                    || (self.setup.with_0_9_5 && self.setup.clocks == Clocks::ADayAhead)
            ) || self.is_rare(Rare::WrongClock, !self.are_wrongly_dated.is_empty()),
            "they never come to rest\n{}",
            self.story()
        );
        self.is_restless = true;
    }

    fn all_hold_the_same(&self) {
        // A time nobody believes stays on the Mac that wrote it.
        // With a limit a copy can hold a version the other one has dropped.
        let has_all = self.setup.limit < 0;
        let believes_all = self.setup.clocks != Clocks::ADayAhead;
        let holdings = |db: &Database| holdings(db, believes_all, has_all);
        let first = holdings(&self.copies[0].db);
        for (at, copy) in self.copies.iter().enumerate() {
            let held = holdings(&copy.db);
            let ids: BTreeSet<&Uuid> = first.keys().chain(held.keys()).collect();
            for id in ids {
                // What is new in the trash goes along with the next upload.
                let is_away = |copy: usize| {
                    let mut entries = self.copies[copy].db.iter_all_entries();
                    let entry = entries.find(|entry| entry.id().uuid() == *id);
                    entry.is_none_or(|it| is_in_trash(&self.copies[copy].db, it.parent().id()))
                };
                if is_away(0) && is_away(at) {
                    continue;
                }
                // Without earlier versions nothing tells a Mac whose clock is
                // ahead where somebody has put an entry since.
                assert!(
                    first.get(id) == held.get(id)
                        || self.is_rare(Rare::NotTheSame, self.is_short_of_versions()),
                    "{id} is not the same on 0 and {at}\n{:?}\n{:?}\n{}",
                    first.get(id),
                    held.get(id),
                    self.story()
                );
            }
        }
    }

    fn check(&self) {
        let db = &self.copies[0].db;
        let story = || self.story();
        // Without a limit a version is only gone if somebody has decided so.
        let is_unlimited = self.setup.limit < 0;
        // What was thrown away before anybody else had it stays where it is
        // until that Mac has something else to send.
        let mut held = HashMap::new();
        for copy in &self.copies {
            for (id, secrets) in secrets_of(&copy.db) {
                held.entry(id).or_insert(secrets);
            }
        }
        for (at, event) in self.events.iter().enumerate() {
            let id = event.entry;
            // A version is known by its time, and that has no fractions.
            let known_by_time = |later: &Event| {
                let mut knew = later.knew.iter().map(|one| &self.events[*one]);
                knew.any(|one| one.entry == id && one.at == event.at)
            };
            let was_deleted = self.events.iter().any(|later| {
                let is_known = later.knew.contains(&at) || known_by_time(later);
                later.entry == id && later.what == Happened::Gone && is_known
            });
            if was_deleted
                || self.asked_whether_it_goes.contains(&id)
                || self.gone_from_the_trash.contains(&id)
            {
                continue;
            }
            match &event.what {
                Happened::Set { field, value } if SECRETS.contains(field) => {
                    let is_held = held.get(&id).is_some_and(|held| held.contains(value));
                    let replaced = self.replaced(at, id, field);
                    // 0.9.5 takes over what it does not know to be older.
                    let is_old = self.setup.with_0_9_5 && !event.took.is_empty();
                    let is_fine = is_held
                        || is_old
                        || (!is_unlimited && self.asked.contains(&(id, *field)))
                        || self.lost_by_0_9_5.contains(&(id, value.clone()))
                        || (!is_unlimited && replaced)
                        || self.is_rare(Rare::OneSecond, self.had_two_of_one_second.contains(&id));
                    let is_fine = is_fine || self.is_rare(Rare::MissingAtTheEnd, !self.can_tell());
                    assert!(is_fine, "{value:?} of {id:?} is lost\n{}", story());
                }
                Happened::Restored if !self.setup.with_0_9_5 => {
                    let is_fine = db.entry(id).is_some()
                        || self.is_a_wrong_clock(id.uuid())
                        || self.is_rare(Rare::MissingAtTheEnd, !self.can_tell());
                    assert!(is_fine, "{id:?} was taken back\n{}", story());
                }
                _ => {}
            }
        }
        if !self.lost_by_0_9_5.is_empty() || !is_unlimited {
            return;
        }
        for entry in db.iter_all_entries() {
            let id = entry.id();
            // Somebody who had changed it later has also deleted it.
            let mut events = self.events.iter();
            if events.any(|event| event.entry == id && event.what == Happened::Gone) {
                continue;
            }
            for field in [fields::PASSWORD, PIN, fields::NOTES] {
                let now = entry.get(field).unwrap_or_default();
                let mut events = self.events.iter().enumerate();
                let stands = events.any(|(at, event)| {
                    event.entry == id
                        && matches!(&event.what, Happened::Set { field: set, value }
                            if *set == field && value == now)
                        && !self.replaced(at, id, field)
                });
                assert!(
                    stands
                        || self.setup.with_0_9_5
                        || self.is_rare(Rare::Invented, self.setup.invents),
                    "an older {field} of {id:?} is back\n{}",
                    story()
                );
            }
        }
    }

    /// Whether somebody who knew this value has set another one.
    fn replaced(&self, at: usize, id: EntryId, field: &str) -> bool {
        self.events.iter().any(|later| {
            later.entry == id
                && later.knew.contains(&at)
                && matches!(&later.what, Happened::Set { field: set, .. } if *set == field)
        })
    }
}

fn is_in_trash(db: &Database, folder: GroupId) -> bool {
    let bin = db.recycle_bin().map(|bin| bin.id());
    bin.is_some_and(|bin| group_is_within(db, folder, bin))
}

/// Every secret an entry holds or has held.
fn secrets_of(db: &Database) -> HashMap<EntryId, BTreeSet<String>> {
    let mut held = HashMap::new();
    for entry in db.iter_all_entries() {
        let of = |entry: &Entry| -> Vec<String> {
            let secrets = SECRETS.iter().filter_map(|field| entry.get(field));
            secrets.map(str::to_string).collect()
        };
        let mut secrets: BTreeSet<String> = of(&entry).into_iter().collect();
        secrets.extend(history::newest_first(&entry).flat_map(of));
        held.insert(entry.id(), secrets);
    }
    held
}

/// What a copy holds, in a form two copies can be compared in.
fn holdings(db: &Database, with_times: bool, has_all: bool) -> BTreeMap<Uuid, String> {
    let mut contents = Contents::default();
    let mut held = BTreeMap::new();
    for entry in db.iter_all_entries() {
        let versions = history::oldest_first(&entry);
        let mut earlier: Vec<_> = versions
            .iter()
            .map(|version| {
                let digest = history_version_digest(version, &mut contents);
                let time = version.times.last_modification;
                (time.filter(|_| with_times), digest[..4].to_vec())
            })
            .collect();
        earlier.retain(|_| has_all);
        // Their order goes by times as well, and 0.9.5 has its own for those
        // of one second.
        earlier.sort_unstable();
        earlier.dedup();
        let fields: BTreeMap<_, _> = entry.fields.iter().collect();
        let fields = fields.into_iter().map(|(key, value)| (key, value.get()));
        held.insert(
            entry.id().uuid(),
            format!(
                "{:?} in {:?} since {:?}, before: {earlier:?}",
                fields.collect::<Vec<_>>(),
                entry.parent().id(),
                entry.times.location_changed.filter(|_| with_times),
            ),
        );
    }
    for folder in db.iter_all_groups() {
        let above = folder.parent().map(|above| above.id());
        held.insert(folder.id().uuid(), format!("{} in {above:?}", folder.name));
    }
    held
}

/// The merge by the rules of 0.9.5: the later time wins, this copy where no
/// time tells, and the library puts the earlier versions together.
fn by_0_9_5(local: &Database, remote: &Database) -> Database {
    let (mut merged, mut source) = (local.clone(), remote.clone());
    let mut contents = <[Contents; 2]>::default();
    let ids: Vec<EntryId> = local.iter_all_entries().map(|entry| entry.id()).collect();
    for id in ids {
        let (Some(ours), Some(theirs)) = (local.entry(id), remote.entry(id)) else {
            continue;
        };
        let content =
            timestamp_winner(ours.times.last_modification, theirs.times.last_modification);
        if content.is_none() && !entry_holds_the_same(&ours, &theirs) {
            archive_the_losing_version(&mut merged, &mut source, id, Side::Local, &mut contents)
                .expect("both have it");
            let at =
                resolution_time([ours.times.last_modification, theirs.times.last_modification]);
            stamp_both(
                &mut merged,
                &mut source,
                id,
                |entry, time| {
                    entry.times.last_modification = Some(time);
                },
                at,
            );
        }
        let place = timestamp_winner(ours.times.location_changed, theirs.times.location_changed);
        if place.is_none() && ours.parent().id() != theirs.parent().id() {
            let at = resolution_time([ours.times.location_changed, theirs.times.location_changed]);
            stamp_both(
                &mut merged,
                &mut source,
                id,
                |entry, time| {
                    entry.times.location_changed = Some(time);
                },
                at,
            );
        }
    }
    for question in compare(local, remote, &Known::default()).questions() {
        if let (Thing::Folder(id), None) = (&question.thing, &question.deleted) {
            force_group_winner(
                &mut merged,
                &mut source,
                &id.to_string(),
                Side::Local,
                [true, true],
            )
            .expect("both have it");
        }
    }
    reconcile_unsurfaced_metadata(&mut merged, &mut source).expect("both have it");
    merged.merge(&source).expect("the old merge");
    carry_markers(&mut merged, local, remote);
    reunite_recycle_bins(&mut merged, [local, remote]);
    merged
}

fn stamp_both(
    ours: &mut Database,
    theirs: &mut Database,
    id: EntryId,
    set: impl Fn(&mut EntryMut<'_>, NaiveDateTime),
    at: NaiveDateTime,
) {
    set(&mut ours.entry_mut(id).expect("the entry"), at);
    set(
        &mut theirs.entry_mut(id).expect("the entry"),
        Times::epoch(),
    );
}

/// What a merge is going to do, with everything a name of a field tells.
fn told_plan(plan: &Plan) -> String {
    use super::decide::{Content, Place};
    let entries = plan.entries.iter().map(|entry| {
        let content = match &entry.content {
            None => "nothing".into(),
            Some(Content::ByTime(side)) => format!("{side:?} by time"),
            Some(Content::Align { to, at }) => format!("both as {to:?} at {at}"),
            Some(Content::Settled { mix, lead, at }) => {
                format!("{:?} with {lead:?} ahead at {at}", mix.picks)
            }
            Some(Content::Asked { mix, parts, .. }) => {
                format!("asks about {parts:?} with {:?}", mix.picks)
            }
        };
        let place = match &entry.place {
            None => "".into(),
            Some(Place::Same { at, .. }) => format!(", moved to the same at {at}"),
            Some(Place::Settled { winner, at }) => format!(", folder of {winner:?} at {at}"),
            Some(Place::MovedHere) => ", moved here meanwhile".into(),
            Some(Place::Asked(_)) => ", asks about the folder".into(),
        };
        format!("\n    {:?}: {content}{place}", entry.id)
    });
    let gone = plan.gone.iter().map(|gone| {
        let asked = gone.fate;
        let Gone { item, on, at, .. } = gone;
        format!("\n    {item:?} gone on {on:?} at {at} {asked:?}")
    });
    entries.chain(gone).collect()
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|text| text.parse().ok())
}

fn run(seed: u64, is_told: bool) {
    let mut dice = Dice(seed);
    let has_a_cloud = dice.roll(4) > 0;
    let setup = Setup {
        macs: if has_a_cloud { 2 + dice.roll(2) } else { 2 },
        limit: [-1, -1, -1, -1, 10, 2, 1, 0][dice.roll(8)],
        clocks: [Clocks::Right, Clocks::Near, Clocks::Near, Clocks::ADayAhead][dice.roll(4)],
        knows_together: dice.roll(2) == 0,
        has_a_cloud,
        with_0_9_5: dice.roll(5) == 0,
        // Without the dice, so that the other cases stay what they were.
        brings_back: seed % 4 == 3,
        invents: seed % 16 == 13,
    };
    let steps = 8 + dice.roll(40);
    let mut world = World::new(seed, setup, dice, is_told);
    world.log.push(format!("seed {seed}, {setup:?}"));
    for _ in 0..steps {
        world.step();
    }
    world.come_to_rest();
    if world.is_restless {
        return;
    }
    world.all_hold_the_same();
    world.check();
}

#[test]
fn nothing_is_lost_whatever_the_macs_do() {
    if let Some(seed) = number("FERRISPASS_RANDOM_SEED") {
        return run(seed, true);
    }
    let cases = number("FERRISPASS_RANDOM_CASES").unwrap_or(300);
    let threads = number("FERRISPASS_RANDOM_THREADS").unwrap_or(2);
    let from = number("FERRISPASS_RANDOM_FROM").unwrap_or(0);
    let failed: Vec<u64> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads)
            .map(|thread| {
                scope.spawn(move || {
                    let seeds = (from + thread..from + cases).step_by(threads as usize);
                    let fails =
                        |seed: &u64| std::panic::catch_unwind(|| run(*seed, false)).is_err();
                    seeds.filter(fails).collect::<Vec<_>>()
                })
            })
            .collect();
        let threads = threads.into_iter();
        threads
            .flat_map(|thread| thread.join().expect("only what is caught"))
            .collect()
    });
    for (limit, counts) in ["0", "1", "2", "10", "all"].iter().zip(&COUNTS) {
        let counts = counts.each_ref().map(|counts| {
            let [differ, asked, needless] = counts.each_ref().map(|count| count.load(Relaxed));
            format!("{differ} differ, {asked} asked, {needless} of them needless")
        });
        let [without, with] = counts;
        eprintln!("{limit} versions, last exchange unknown: {without}; known: {with}");
    }
    assert!(
        failed.is_empty(),
        "FERRISPASS_RANDOM_SEED={} tells what happened, and there are {}: {failed:?}",
        failed[0],
        failed.len()
    );
    let rare = RARE_ONES.map(|why| {
        let cases = RARE[why as usize].lock().expect("nobody panicked");
        let few: Vec<&u64> = cases.iter().take(40).collect();
        eprintln!("{} times {why:?}: {few:?}", cases.len());
        (why, cases.len() as u64)
    });
    for (why, count) in rare {
        // The first cases are few, and the time of day has a say in them. A
        // question too many is a nuisance. A secret that is gone is not.
        let most = match why {
            Rare::LostByWrongClock | Rare::LostByAThird | Rare::LostByInvented => 1 + cases / 2000,
            Rare::LostWith095 => 1 + cases / 1000,
            Rare::AskedLater => 10 + cases / 30,
            Rare::Invented => 5 + cases / 16,
            _ => 5 + cases / 100,
        };
        assert!(count <= most, "{count} times {why:?}");
    }
}
