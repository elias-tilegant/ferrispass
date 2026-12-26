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
//! What the files cannot tell is no failure, but the reason has to be shown. For
//! every secret that is lost in a merge, and for every wrong clock, it is taken
//! out, the two copies are put together once more, and then somebody is asked or
//! something else comes out. What a limit has pushed out later has to be there
//! when the whole story is told once more without one. For a few others, where
//! nothing is lost, it is read from that list. All of them are counted by their
//! kind, and each kind has a bound of its own.
//!
//! `FERRISPASS_RANDOM_SEED`, `FERRISPASS_RANDOM_CASES` and
//! `FERRISPASS_RANDOM_THREADS` for a longer run.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};

use chrono::{NaiveDateTime, TimeDelta};
use keepass::DatabaseKey;
use keepass::config::KdfConfig;
use keepass::db::{Database, Entry, EntryId, EntryMut, GroupId, Times, fields};
use uuid::Uuid;

use super::answered::seconds;
use super::deleted::{self, Gone, Record};
use super::*;
use crate::keepass::document::{EntryDraft, apply_draft_to_entry, group_is_within};
use crate::keepass::history;

mod elsewhere;
mod waiting;

/// Numbers that look random and are the same in every run.
struct Dice {
    state: u64,
    /// What has come up, step by step.
    steps: Vec<Vec<u64>>,
    /// The same of a story that is told once more. In each step comes up what
    /// came up there before.
    again: Vec<Vec<u64>>,
}

impl Dice {
    fn new(seed: u64) -> Self {
        Self {
            state: seed,
            steps: vec![Vec::new()],
            again: Vec::new(),
        }
    }

    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn roll(&mut self, sides: usize) -> usize {
        let step = self.steps.len() - 1;
        let told = self.again.get(step);
        let told = told.and_then(|told| told.get(self.steps[step].len()).copied());
        let number = told.unwrap_or_else(|| self.next());
        self.steps[step].push(number);
        (number % sides as u64) as usize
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
/// For the same vaults: how many stories there are, and in how many of them
/// somebody was asked anything.
static STORIES: [[AtomicU64; 2]; 5] = [const { [const { AtomicU64::new(0) }; 2] }; 5];
const LIMITS: [isize; 5] = [0, 1, 2, 10, -1];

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
    /// and a change that is older than the last exchange has come from a third
    /// device after it. Without the time of that exchange somebody would have
    /// been asked.
    LostByAThird,
    /// The same, because it was changed on two devices in one second. An answer
    /// about one of the two versions counts for the other one as well. A second
    /// later somebody would have been asked.
    LostInOneSecond,
    /// A secret has gone with its entry, and nobody was asked. The entry was
    /// changed on two devices in one second, and one of them has deleted it. A
    /// deletion names what it knew by the time, so it seems to know both. A
    /// second later somebody would have been asked. A move in that second is
    /// told apart.
    GoneInOneSecond,
    /// The same, because somebody has answered in 0.9.5, which does not write
    /// that down. What they took has a new time, and looks like a change after
    /// what they took it against. With the answer somebody would have been
    /// asked. Or 0.9.5 has gone by the time and asked nobody, and the outcome
    /// looks to the others like a change somebody has made.
    LostWith095,
    /// 0.9.5 itself has lost it when it put two copies together. These rules in
    /// its place would have kept it, or somebody would have been asked.
    LostBy095,
    /// 0.9.5 has settled this entry in another way than these rules would have,
    /// or without them somebody would have been asked. Told once more with
    /// these rules in its place, nothing in the story is out of order.
    SettledBy095,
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
    /// The vault keeps few versions, and what was answered is asked once more
    /// when it comes to the other device.
    AskedAgain,
    /// The same, and the question has said that the other version is not going
    /// to stay.
    AskedAsItSaid,
    /// An entry keeps its latest five answers. Two devices that answer one
    /// question again and again in two ways have more, and with a clock a day
    /// ahead the latest one can be the one that has to go.
    SixthAnswer,
    /// The vault keeps few versions. Nobody had to be asked, and the version
    /// that said so has made room. Who still has what was before is asked.
    AskedLater,
    /// They send something each time, until the day of the wrong clock.
    NeverAtRest,
    /// They have come to rest with two contents, until that day.
    NotTheSame,
    /// A note goes by the later time, if the versions that would say more had
    /// to make room.
    NoteByTime,
    /// Nobody is asked in the trash as long as what loses stays among the
    /// earlier versions. So the older one can be on top, if nothing tells
    /// which it is.
    InTheTrash,
    /// What has lost without a question, in the trash or for another one of
    /// these reasons, was still among the earlier versions then. The vault
    /// keeps few, and what came later has pushed it out. In the same story with
    /// room for all versions it is there.
    PushedOut,
    /// Somebody has written answers into the file that nobody has given. They
    /// put an older value in front or bring up a question.
    Invented,
    /// A secret is gone without a word by such an answer. It names the version
    /// that was here, and the vault keeps two at most. Nothing tells it from a
    /// real one. Without it somebody would have been asked.
    LostByInvented,
    /// Another program has put a file there since the last exchange that has
    /// never heard of it. By the time of that exchange more seems to be known
    /// than is: a secret is gone, if the vault keeps two versions at most, or
    /// an entry somebody has taken out of the trash. Without that time somebody
    /// is asked, or it stays. Only in the stories with such a program.
    ByAnotherFile,
}

/// How often each of them comes up in the usual run, and in the first 14,000
/// cases. A seed tells the same story every time, so these are counted and not
/// guessed. More than that is a failure, and in the usual run none at all as well.
const RARE_ONES: [(Rare, u64, u64); 24] = [
    // 38 while a version that somebody took stood in the list where the answer
    // is, if it is gone itself. Without that 1172, 2317 and 11212 have come, and
    // 12189 and 12585 have gone. 11798 has come because the last version in
    // common may be gone here as well, and 7859 with the cover, which goes with
    // its value since then.
    (Rare::WrongClock, 1, 41),
    // 154 before, all others by the first of these reasons. In return it was 16
    // for `LostInOneSecond` and 507 for `NewTime`.
    (Rare::AskedByWrongClock, 4, 167),
    (Rare::LostByAThird, 1, 2),
    (Rare::LostInOneSecond, 1, 14),
    // With two Macs whose clocks agree and ten versions it is 4 of 14,000.
    (Rare::GoneInOneSecond, 0, 0),
    (Rare::LostWith095, 1, 28),
    (Rare::LostBy095, 1, 13),
    // 68 as long as all copies stayed in memory. Every third story reads them
    // from files, which leave empty fields out, and next to its own file 0.9.5
    // gives an entry a new time that nobody has changed. By that 1494, 1566,
    // 2187, 4341, 7794, 10017 and 10062 have come, and 1530, 2736 and 8067 have
    // gone. `run` tells each of the 72 once more without 0.9.5.
    (Rare::SettledBy095, 1, 72),
    (Rare::NewTime, 15, 477),
    (Rare::BroughtBack, 1, 50),
    (Rare::OneSecond, 1, 100),
    (Rare::InBetween, 1, 62),
    (Rare::AskedAgain, 1, 3),
    (Rare::AskedAsItSaid, 2, 256),
    (Rare::SixthAnswer, 1, 12),
    (Rare::AskedLater, 14, 430),
    (Rare::NeverAtRest, 1, 35),
    (Rare::NotTheSame, 1, 11),
    (Rare::NoteByTime, 26, 1535),
    (Rare::InTheTrash, 22, 1038),
    (Rare::PushedOut, 1, 14),
    (Rare::Invented, 1, 24),
    (Rare::LostByInvented, 1, 9),
    (Rare::ByAnotherFile, 0, 0),
];

/// Cases that ask once more than they have to, with a clock a day ahead, and
/// nobody has found out by which of these reasons. Nothing is lost in them.
const NOT_UNDERSTOOD: [u64; 2] = [7733, 13218];

/// Part of the usual run next to the first 300. Each kind that does not come up
/// there has a story here, so that its reason is shown every time. Without the
/// rule about a deletion that knows of another folder 3056 fails. 3092 shows
/// that an answer about a version with something else in it is none about this
/// one, and 4852 what stays when the earlier versions stand in another order.
const ALSO: [u64; 13] = [
    415, 427, 659, 765, 1265, 1277, 1600, 3056, 3092, 3341, 4852, 8125, 10308,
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
    /// The time of the version that came out of it.
    at: NaiveDateTime,
    /// The copy it happened to.
    by: usize,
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
    at: Option<NaiveDateTime>,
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
    /// The copies that can have got the file of another program since then.
    are_replaced: BTreeSet<usize>,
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
    /// Another program has the file as well and knows nothing of a sync.
    with_another_program: bool,
    /// Some of the merges are done by 0.9.5.
    with_0_9_5: bool,
    /// Whether somebody brings earlier versions back, as the window does it.
    brings_back: bool,
    /// Whether somebody writes answers into the file that nobody has given.
    invents: bool,
    /// The other copy comes out of a file, as it always does. That takes twice
    /// as long, so it is not so in every story.
    reads_files: bool,
}

/// Two copies before they are put together, and what is known of them. What
/// comes out has to be explained by that.
struct Before<'a> {
    copies: [usize; 2],
    sides: [&'a Database; 2],
    known: &'a Known,
}

/// What one merge has asked about.
type Asked = HashSet<(EntryId, &'static str)>;

/// What is needed to tell a story once more, with one thing changed.
#[derive(Clone, Default)]
struct Told {
    rolls: Vec<Vec<u64>>,
    /// How much had happened before each step. New passwords are named by it.
    numbers: Vec<usize>,
    /// Which side somebody has taken, by the merge.
    answers: HashMap<(usize, Thing), Side>,
    /// What somebody has gone back to in a step.
    earlier: HashMap<usize, Option<[String; 3]>>,
}

struct World {
    seed: u64,
    setup: Setup,
    dice: Dice,
    /// The last one is the cloud, if there is one.
    copies: Vec<Copy>,
    /// The file as another program has it.
    elsewhere: Option<Copy>,
    now: NaiveDateTime,
    events: Vec<Event>,
    /// Entries and fields somebody was asked about.
    asked: Asked,
    /// Whether somebody was asked anything.
    has_asked: bool,
    /// Entries somebody was asked about as a whole.
    asked_whether_it_goes: HashSet<EntryId>,
    /// What 0.9.5 has lost in a merge, and these rules would not have.
    lost_by_0_9_5: HashSet<(EntryId, String)>,
    /// It has lost something, for whatever reason.
    has_0_9_5_lost: bool,
    told: Told,
    /// This story is told once more.
    again: Option<Told>,
    /// Then nobody uses 0.9.5 in it.
    has_these_rules: bool,
    /// How many merges there were, and the secrets that came out of each if the
    /// story is told once more.
    merges: usize,
    came_out: Vec<HashMap<EntryId, BTreeSet<String>>>,
    /// What a limit has pushed out, with the merge that was noticed in.
    pushed_out: RefCell<BTreeSet<(usize, Uuid, String)>>,
    excused: RefCell<BTreeSet<Rare>>,
    /// What every version held that a copy ever had, by its time.
    held: HashMap<(EntryId, Option<NaiveDateTime>), [String; 3]>,
    /// The times two versions of one entry had, wherever they were.
    two_of_one_second: HashSet<(EntryId, Option<NaiveDateTime>)>,
    /// The changes a deletion did not know, although it names their second: the
    /// entry was changed in it there as well.
    seem_known: HashSet<usize>,
    /// The entries that went without a question in a merge, and would not have
    /// if such a change had been made a second later.
    gone_by_a_second: HashSet<EntryId>,
    /// What was invented, by its key, and what stood there before.
    invented: HashMap<(EntryId, String), Option<CustomDataItem>>,
    /// The secrets that are gone without a word for a reason that was proven.
    explained: RefCell<HashSet<(EntryId, String)>>,
    /// The secrets that have lost without a question for a reason that was
    /// proven, and were still among the earlier versions then.
    passed_over: RefCell<HashSet<(EntryId, &'static str, String)>>,
    /// What 0.9.5 has replaced by its time and asked nobody about.
    passed_over_by_0_9_5: RefCell<HashSet<(EntryId, &'static str, String)>>,
    /// The same with what it has put on top.
    put_over_by_0_9_5: RefCell<HashSet<(EntryId, &'static str, [String; 2])>>,
    /// The fields with an older value for a reason that was proven, with that
    /// value and the later one.
    older_is_known: RefCell<HashSet<(EntryId, &'static str, [String; 2])>>,
    /// Where an invented answer has made a difference.
    misled: RefCell<HashSet<(EntryId, &'static str)>>,
    /// Entries 0.9.5 has settled in another way than these rules would have.
    settled_by_0_9_5: HashSet<EntryId>,
    /// The answers given in 0.9.5, which it does not write down, and who has
    /// the version that came out.
    unwritten: Vec<(BTreeSet<usize>, Unwritten)>,
    /// Those of the merge that is just being made, by the Mac.
    just_answered: BTreeMap<usize, Vec<Unwritten>>,
    /// The Macs that have used 0.9.5 for this exchange, with the other copy. It
    /// drops the time of it from the state.
    forget_together: HashSet<(usize, usize)>,
    /// The entries that had a time nobody believes, or were put together when
    /// the time of the last exchange was one.
    are_wrongly_dated: BTreeSet<Uuid>,
    /// Those that had such a time themselves.
    have_a_wrong_time: BTreeSet<Uuid>,
    /// Whether the time of the last exchange between the two copies that are
    /// put together now is one.
    is_exchange_wrong: bool,
    /// Entries that lay in the trash of one Mac when another one had deleted
    /// them for good. They go without a question.
    gone_from_the_trash: HashSet<EntryId>,
    /// The moves of entries, with their time and what the copy knew then. Each
    /// has made a version.
    moved: Vec<(EntryId, NaiveDateTime, BTreeSet<usize>)>,
    /// Nobody changes anything any more, and all Macs have this version.
    is_resting: bool,
    /// The Mac whose answers wait. Until then it does not merge.
    waits: Option<usize>,
    log: Vec<String>,
    /// Only one case is run, and it is told what happened in it.
    is_told: bool,
}

/// Always the same, so a seed tells the same story on every day.
fn start() -> NaiveDateTime {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).expect("a day");
    day.and_hms_opt(12, 0, 0).expect("noon")
}

/// Two folders and a trash. Two that each Mac makes on its own are a case with
/// tests of its own.
///
/// Where nothing else tells, the rules go by the ids of the folders, and the
/// library deals those out anew each time. So that a seed always tells the same
/// story, they come from two small files: the ids rise in one and fall in the
/// other, from the root over the two folders to the trash.
fn new_vault(now: NaiveDateTime, limit: isize, is_rising: bool) -> Database {
    static VAULTS: LazyLock<[Database; 2]> = LazyLock::new(|| {
        let files: [&[u8]; 2] = [
            include_bytes!("../../../tests/fixtures/merge/falling.kdbx"),
            include_bytes!("../../../tests/fixtures/merge/rising.kdbx"),
        ];
        files.map(|file| {
            let key = DatabaseKey::new().with_password("random");
            Database::parse(file, key).expect("the vault")
        })
    });
    let mut db = VAULTS[usize::from(is_rising)].clone();
    db.meta.history_max_items = Some(limit);
    db.config.kdf_config = KdfConfig::Aes { rounds: 1 };
    for id in db.iter_all_groups().map(|it| it.id()).collect::<Vec<_>>() {
        let mut folder = db.group_mut(id).expect("the folder");
        folder.times.last_modification = Some(now);
        folder.times.location_changed = Some(now);
    }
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
    db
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
        let db = new_vault(now, setup.limit, seed.is_multiple_of(2));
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
                are_replaced: BTreeSet::new(),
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
            elsewhere: None,
            now,
            events: Vec::new(),
            asked: HashSet::new(),
            has_asked: false,
            asked_whether_it_goes: HashSet::new(),
            lost_by_0_9_5: HashSet::new(),
            has_0_9_5_lost: false,
            told: Told::default(),
            again: None,
            has_these_rules: false,
            merges: 0,
            came_out: Vec::new(),
            pushed_out: RefCell::default(),
            excused: RefCell::default(),
            held: HashMap::new(),
            two_of_one_second: HashSet::new(),
            seem_known: HashSet::new(),
            gone_by_a_second: HashSet::new(),
            invented: HashMap::new(),
            misled: RefCell::default(),
            settled_by_0_9_5: HashSet::new(),
            explained: RefCell::default(),
            older_is_known: RefCell::default(),
            passed_over: RefCell::default(),
            passed_over_by_0_9_5: RefCell::default(),
            put_over_by_0_9_5: RefCell::default(),
            unwritten: Vec::new(),
            just_answered: BTreeMap::new(),
            forget_together: HashSet::new(),
            are_wrongly_dated: BTreeSet::new(),
            have_a_wrong_time: BTreeSet::new(),
            is_exchange_wrong: false,
            gone_from_the_trash: HashSet::new(),
            moved: Vec::new(),
            is_resting: false,
            waits: None,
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
        let now = self.copies[mac].db.entry(entry);
        let at = now.and_then(|entry| entry.times.last_modification);
        let at = at.unwrap_or(clock);
        self.log.push(format!("{mac} {what:?} {entry:?} at {at}"));
        let knew = self.copies[mac].knows.clone();
        let number = self.events.len();
        self.copies[mac].knows.insert(number);
        self.events.push(Event {
            entry,
            what,
            knew,
            took: Heads::new(),
            against: Heads::new(),
            at,
            by: mac,
        });
        number
    }

    fn create(&mut self, mac: usize) {
        let now = self.stamp(mac, [None, None]);
        let number = self.number();
        let id = EntryId::from_uuid(self.dice.id());
        let mut root = self.copies[mac].db.root_mut();
        let mut entry = root.add_entry_with_id(id);
        let own = |key: &str, protected| CustomField {
            key: key.into(),
            value: String::new(),
            protected,
        };
        let draft = EntryDraft {
            title: format!("Entry {number}"),
            custom_fields: vec![own(PIN, true), own("Left empty", false)],
            ..EntryDraft::default()
        };
        apply_draft_to_entry(&mut entry, &draft);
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
            let before = entry.custom_data.insert(key.clone(), item);
            self.invented.entry((id, key)).or_insert(before);
        }
        self.log
            .push(format!("answers nobody has given on {holder} about {id:?}"));
    }

    /// One of its earlier versions, by the way the vault does it. Not one that
    /// costs what the entry holds now: somebody has to agree to that.
    fn bring_back(&mut self, mac: usize, id: EntryId) {
        let held =
            |entry: &Entry| FIELDS.map(|field| entry.get(field).unwrap_or_default().to_string());
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let every: Vec<[String; 3]> = history::newest_first(&entry).map(held).collect();
        let number = self.dice.roll(every.len().max(1));
        let version = self.gone_back_to(every.get(number).cloned());
        let same = every.iter().position(|it| Some(it) == version.as_ref());
        let is_told_again = self.again.is_some();
        let number = same.filter(|_| is_told_again).unwrap_or(number);
        let entry = self.copies[mac].db.entry(id).expect("the entry");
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
        let tag = format!("tag {}", self.number());
        let mut entry = self.copies[mac].db.entry_mut(id).expect("the entry");
        history::archive(&mut entry);
        entry.tags.push(tag.clone());
        entry.times.last_modification = Some(now);
        self.log.push(format!("{mac} {tag} {id:?} at {now}"));
    }

    fn relocate(&mut self, mac: usize, id: EntryId, to: GroupId, previous: Option<GroupId>) {
        let entry = self.copies[mac].db.entry(id).expect("the entry");
        let times = [entry.times.last_modification, entry.times.location_changed];
        let now = self.stamp(mac, times);
        let knew = self.copies[mac].knows.clone();
        self.moved.push((id, now, knew));
        let mut entry = self.copies[mac].db.entry_mut(id).expect("the entry");
        history::archive(&mut entry);
        entry.move_to(to).expect("a folder");
        entry.previous_parent_group = previous;
        entry.times.last_modification = Some(now);
        entry.times.location_changed = Some(now);
    }

    fn relocate_folder(&mut self, mac: usize, id: GroupId, to: GroupId, previous: Option<GroupId>) {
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
        // Two of them can have one name.
        folders
            .sort_unstable_by(|one, other| (&one.0, one.1.uuid()).cmp(&(&other.0, other.1.uuid())));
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
        let line = super::common::line_of(&entry).into_iter();
        let changed = line.filter(|it| it.times.location_changed != it.times.last_modification);
        let changed: HashSet<_> = changed.map(|it| it.times.last_modification).collect();
        let mut record = Record::of_entry(&entry, at);
        if is_along {
            record = record.with_its_folder();
        }
        let db = &mut self.copies[mac].db;
        history::delete(db.entry_mut(id).expect("the entry"));
        db.deleted_objects.insert(id.uuid(), Some(at));
        deleted::note(db, [(id.uuid(), record)]);
        // Somebody else can have changed it in one of these seconds. Then the
        // deletion says that it knew that, unless a move has made the version.
        let copy = &self.copies[mac];
        let unheard_of = self.events.iter().enumerate().filter(|(at, event)| {
            let is_one = event.entry == id && changed.contains(&Some(event.at));
            is_one && !copy.knows.contains(at)
        });
        let unheard_of: Vec<_> = unheard_of.map(|(at, event)| (at, event.at)).collect();
        for (change, at) in unheard_of {
            self.two_of_one_second.insert((id, Some(at)));
            self.seem_known.insert(change);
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

    /// What new things are named by. The same in a story that is told once
    /// more, also if fewer answers were needed before.
    fn number(&self) -> usize {
        let step = self.told.numbers.len();
        let again = self.again.as_ref();
        let told = again.and_then(|told| told.numbers.get(step.checked_sub(1)?).copied());
        told.unwrap_or(self.events.len())
    }

    /// This story once more, and every version is kept. Nothing, if it comes to
    /// something these rules do not allow.
    fn told_with_all_versions(&self) -> Option<World> {
        let setup = Setup {
            limit: -1,
            ..self.setup
        };
        self.told_again(setup, false)
    }

    /// Whether everything is as it has to be if these rules put the copies
    /// together wherever 0.9.5 has done it. Else that is not the reason.
    fn holds_without_0_9_5(&self) -> bool {
        let again = self.told_again(self.setup, true);
        let check = || again.expect("a story").check();
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(check)).is_ok()
    }

    fn told_again(&self, setup: Setup, has_these_rules: bool) -> Option<World> {
        let told = Told {
            rolls: self.dice.steps.clone(),
            ..self.told.clone()
        };
        let (seed, is_told) = (self.seed, self.is_told);
        let tell = move || {
            let mut dice = Dice::new(seed);
            dice.again = told.rolls.clone();
            let mut world = World::new(seed, setup, dice, is_told);
            let steps = told.numbers.len();
            world.again = Some(told);
            world.has_these_rules = has_these_rules;
            for _ in 0..steps {
                world.step();
            }
            world.come_to_rest();
            world
        };
        std::panic::catch_unwind(tell).ok()
    }

    fn step(&mut self) {
        self.told.numbers.push(self.events.len());
        self.dice.steps.push(Vec::new());
        let mac = self.dice.roll(self.setup.macs);
        let live = self.entries(mac, false);
        let thrown = self.entries(mac, true);
        let number = self.number();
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
                    let before = before.map(|before| [before, String::new(), String::new()]);
                    if let Some([before, ..]) = self.gone_back_to(before) {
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
            19..=21 if self.setup.with_another_program => self.go_on_elsewhere(),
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

    /// What somebody goes back to, as it was if the story is told once more: a
    /// vault that keeps more versions has others to choose from.
    fn gone_back_to(&mut self, version: Option<[String; 3]>) -> Option<[String; 3]> {
        let step = self.told.numbers.len();
        let again = self.again.as_ref();
        let version = match again.and_then(|told| told.earlier.get(&step)) {
            Some(told) => told.clone(),
            None => version,
        };
        self.told.earlier.insert(step, version.clone());
        version
    }

    /// A single case is told whatever the reason is, or only for those that
    /// `FERRISPASS_RANDOM_STOP` names.
    fn is_rare(&self, why: Rare, is_it: bool) -> bool {
        if self.again.is_some() {
            return is_it;
        }
        let is_excused = || {
            let stop = std::env::var("FERRISPASS_RANDOM_STOP");
            let why = format!("{why:?}");
            stop.is_ok_and(|stop| stop.split(',').all(|stop| stop != why))
        };
        let is_one = is_it && (!self.is_told || is_excused());
        if is_one && self.excused.borrow_mut().insert(why) {
            let rare = if self.setup.with_another_program {
                &elsewhere::RARE
            } else {
                &RARE
            };
            let mut cases = rare[why as usize].lock().expect("nobody panics here");
            cases.insert(self.seed);
        }
        is_one
    }

    /// Whether somebody has taken an entry out of the trash that this copy
    /// has, and nobody who knew that has deleted it.
    fn was_taken_back(&self, copy: usize, id: EntryId) -> bool {
        let every = || self.events.iter().enumerate();
        let mut restored =
            every().filter(|(_, event)| event.entry == id && event.what == Happened::Restored);
        restored.any(|(at, _)| {
            let mut gone = every().filter(|(_, event)| event.what == Happened::Gone);
            self.copies[copy].knows.contains(&at)
                && !gone.any(|(_, event)| {
                    event.entry == id && (event.knew.contains(&at) || self.goes_by_time(event, at))
                })
        })
    }

    /// An entry somebody has taken out of the trash is not deleted without a
    /// question.
    fn look_after_what_was_taken_back(
        &self,
        before: &Before<'_>,
        report: &ConflictReport,
        merged: &Database,
    ) {
        let is_asked = |report: &ConflictReport| {
            let mut questions = report.questions().iter();
            questions.any(|question| question.deleted.is_some())
        };
        let stays_without_the_time = |id| {
            let [local, remote] = before.sides;
            let report = compare(local, remote, &Known::default());
            let apply = |answers| apply(local, remote, answers, &report);
            is_asked(&report) || apply(&Answers::default()).is_ok_and(|it| it.entry(id).is_some())
        };
        for (db, copy) in before.sides.into_iter().zip(before.copies) {
            let ids = db.iter_all_entries().map(|entry| entry.id());
            for id in ids.filter(|id| merged.entry(*id).is_none()) {
                if is_asked(report) || !self.is_live(copy, id) || !self.was_taken_back(copy, id) {
                    continue;
                }
                let is_by_that = self.is_another_file(before) && stays_without_the_time(id);
                if self.is_rare(Rare::ByAnotherFile, is_by_that) {
                    continue;
                }
                panic!("{id:?} was taken back and goes\n{}", self.story());
            }
        }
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

    /// Whether it is known why nobody was asked about a secret that is gone from
    /// the `loser`. Each reason is taken out, and somebody has to be asked then.
    /// So a loss nobody understands is no excuse.
    fn is_loss_explained(
        &self,
        before: &Before<'_>,
        [loser, winner]: [usize; 2],
        id: EntryId,
        field: &'static str,
        lost: &Heads,
    ) -> bool {
        if !(0..=2).contains(&self.setup.limit) {
            return false;
        }
        let of_loser = usize::from(before.copies[1] == loser);
        let entry = before.sides[of_loser].entry(id).expect("it had it");
        let value = entry.get(field).unwrap_or_default().to_string();
        // Somebody is asked, or it is still there.
        let is_safe = |sides: [&Database; 2], known: &Known| {
            let (is_asked, merged) = verdict(sides, known, id, field);
            is_asked
                || secrets_of(&merged)
                    .get(&id)
                    .is_some_and(|kept| kept.contains(&value))
        };
        let lost_before = |over: &RefCell<HashSet<(EntryId, &'static str, String)>>| {
            over.borrow().contains(&(id, field, value.clone()))
        };
        if self.is_rare(Rare::LostWith095, lost_before(&self.passed_over_by_0_9_5)) {
            return true;
        }
        // It only stood there because 0.9.5 had put it over the other one.
        let other = before.sides[1 - of_loser].entry(id);
        let stands = other.and_then(|entry| entry.get(field).map(str::to_string));
        let was_put_back = {
            let both = [stands.unwrap_or_default(), value.clone()];
            self.put_over_by_0_9_5.borrow().contains(&(id, field, both))
        };
        if self.is_rare(Rare::LostWith095, was_put_back) {
            return true;
        }
        if self.is_rare(Rare::PushedOut, lost_before(&self.passed_over)) {
            let mut pushed_out = self.pushed_out.borrow_mut();
            pushed_out.insert((self.merges, id.uuid(), value));
            return true;
        }
        if !self.invented.is_empty() {
            let real = self.without_invented(before.sides);
            if is_safe([&real[0], &real[1]], before.known) {
                self.misled.borrow_mut().insert((id, field));
                return self.is_rare(Rare::LostByInvented, true);
            }
        }
        if let Some(sides) = self.a_second_later(before.sides, of_loser, id)
            && is_safe([&sides[0], &sides[1]], before.known)
        {
            return self.is_rare(Rare::LostInOneSecond, true);
        }
        let written = self.with_what_is_unwritten(before, id);
        if let Some(sides) = written
            && is_safe([&sides[0], &sides[1]], before.known)
        {
            return self.is_rare(Rare::LostWith095, true);
        }
        let time = entry.times.last_modification;
        // Somebody has seen this version, and taken the other one.
        if let Some(other) = before.sides[1 - of_loser].entry(id) {
            let answered = super::answered::Answered::of_entry(&other);
            let refuses = |at: &i64| {
                let mut choices = answered.choices(*at);
                choices
                    .any(|choice| choice.against == seconds(time) && choice.took != choice.against)
            };
            if answered.times().iter().any(refuses) {
                return true;
            }
        }
        let Some(together) = before.known.together else {
            return false;
        };
        if !is_safe(before.sides, &Known::default()) {
            return false;
        }
        // What it holds has an older time than the exchange, and the other copy
        // has never heard of it. So it has come here since.
        let origins = lost.iter().flat_map(|change| self.origins(*change));
        let came_late = time.is_some_and(|time| time <= together)
            && origins.into_iter().all(|change| {
                let by = self.events[change].by;
                let is_unknown = !self.copies[winner].knows.contains(&change);
                is_unknown && by != loser && by != winner
            });
        self.is_rare(Rare::LostByAThird, came_late)
            || self.is_rare(Rare::ByAnotherFile, self.is_another_file(before))
    }

    /// Whether another program has put a file there since these two were last
    /// the same.
    fn is_another_file(&self, before: &Before<'_>) -> bool {
        let [mac, other] = before.copies;
        self.copies[mac].are_replaced.contains(&other)
    }

    /// Whether these two come to something else than the two there are.
    fn is_another_verdict(
        &self,
        before: &Before<'_>,
        sides: [&Database; 2],
        id: EntryId,
        field: &str,
    ) -> bool {
        let [(is_asked, one), (is_asked_there, other)] =
            [before.sides, sides].map(|sides| verdict(sides, before.known, id, field));
        let held = |db: &Database| {
            db.entry(id)
                .and_then(|it| it.get(field).map(str::to_string))
        };
        is_asked != is_asked_there || held(&one) != held(&other)
    }

    /// The two copies, if one of them had made each version a second later that
    /// has the time of another one. Nothing if there is none.
    fn a_second_later(
        &self,
        sides: [&Database; 2],
        side: usize,
        id: EntryId,
    ) -> Option<[Database; 2]> {
        let mut sides = sides.map(Database::clone);
        let mut entry = sides[side].entry_mut(id)?;
        let mut is_one = false;
        let mut later = |time: &mut Option<NaiveDateTime>| {
            if self.two_of_one_second.contains(&(id, *time)) {
                is_one = true;
                while self.held.contains_key(&(id, *time)) {
                    *time = time.map(|time| time + TimeDelta::seconds(1));
                }
            }
        };
        later(&mut entry.times.last_modification);
        if let Some(earlier) = &entry.history {
            let mut versions = earlier.get_entries().clone();
            let every = versions.iter_mut();
            every.for_each(|version| later(&mut version.times.last_modification));
            entry.history = Some(history::history_of(versions));
        }
        is_one.then_some(sides)
    }

    /// Whether what came out is that way because two versions have one time.
    fn is_by_one_second(&self, before: &Before<'_>, id: EntryId, field: &str) -> bool {
        let is_it = [0, 1].into_iter().any(|side| {
            let sides = self.a_second_later(before.sides, side, id);
            sides.is_some_and(|it| self.is_another_verdict(before, [&it[0], &it[1]], id, field))
        });
        self.is_rare(Rare::OneSecond, is_it)
    }

    /// The two copies, if 0.9.5 wrote down what was answered there. Nothing if
    /// there is no answer of that kind.
    fn with_what_is_unwritten(&self, before: &Before<'_>, id: EntryId) -> Option<[Database; 2]> {
        let mut is_one = false;
        let sides = [0, 1].map(|side| {
            let mut db = before.sides[side].clone();
            let answers = self.unwritten.iter().filter(|(holders, answer)| {
                holders.contains(&before.copies[side]) && answer.entry == id
            });
            for (_, answer) in answers {
                let Some(mut entry) = db.entry_mut(id) else {
                    continue;
                };
                is_one = true;
                let Unwritten {
                    at, took, against, ..
                } = answer;
                let key = format!("FerrisPass.Answer.{at}");
                let mut text = format!("took {took} against {against}");
                if let Some(item) = entry.custom_data.get(&key)
                    && let Some(CustomDataValue::String(before)) = &item.value
                {
                    text = format!("{before} {text}");
                }
                let item = CustomDataItem {
                    value: Some(CustomDataValue::String(text)),
                    last_modification_time: None,
                };
                entry.custom_data.insert(key, item);
            }
            db
        });
        is_one.then_some(sides)
    }

    fn without_invented(&self, sides: [&Database; 2]) -> [Database; 2] {
        sides.map(|db| {
            let mut db = db.clone();
            for ((id, key), real) in &self.invented {
                let Some(mut entry) = db.entry_mut(*id) else {
                    continue;
                };
                if entry.custom_data.remove(key).is_some()
                    && let Some(real) = real
                {
                    entry.custom_data.insert(key.clone(), real.clone());
                }
            }
            db
        })
    }

    /// Whether an invented answer is the reason for what came out: without it
    /// something else does.
    fn is_misled(&self, before: &Before<'_>, id: EntryId, field: &'static str) -> bool {
        if self.invented.is_empty() {
            return false;
        }
        let real = self.without_invented(before.sides);
        let is_it = self.is_another_verdict(before, [&real[0], &real[1]], id, field);
        if is_it {
            self.misled.borrow_mut().insert((id, field));
        }
        self.is_rare(Rare::Invented, is_it)
    }

    /// Do a merge once more with two other copies and the same answers, and say
    /// whether somebody is asked about this when one of the two gets it.
    fn is_asked_again(
        &self,
        sides: &[Database; 2],
        known: &Known,
        answers: &Answers,
        thing: &Thing,
    ) -> bool {
        let [local, remote] = sides;
        let report = compare(local, remote, known);
        let Ok(merged) = apply(local, remote, answers, &report) else {
            return true;
        };
        let pairs = [[&merged, remote], [local, &merged]];
        pairs.into_iter().any(|[here, there]| {
            let again = compare(here, there, known);
            again.questions().iter().any(|it| it.thing == *thing)
        })
    }

    /// Whether a version of another device, made without knowing of the later
    /// change, stands between the two by its time. It can be from a move too.
    fn is_another_in_between(
        &self,
        before: &Before<'_>,
        id: EntryId,
        [earlier, later]: [&Heads; 2],
    ) -> bool {
        let time = |heads: &Heads| heads.iter().map(|change| self.events[*change].at).max();
        let (Some(first), Some(last)) = (time(earlier), time(later)) else {
            return false;
        };
        let (first, last) = (first.min(last), first.max(last));
        let lines = before.sides.map(|db| db.entry(id));
        let stands = |at: NaiveDateTime| {
            let mut versions = lines.iter().flatten().flat_map(super::common::line_of);
            versions.any(|version| version.times.last_modification == Some(at))
        };
        let is_between = |at: NaiveDateTime| first <= at && at <= last && stands(at);
        let is_changed = self.events.iter().enumerate().any(|(number, event)| {
            let is_unknown = later
                .iter()
                .all(|change| *change != number && !self.events[*change].knew.contains(&number));
            event.entry == id && is_unknown && is_between(event.at)
        });
        is_changed
            || self.moved.iter().any(|(entry, at, knew)| {
                let is_unknown = later.iter().all(|change| {
                    !knew.contains(change) && !knew.is_subset(&self.events[*change].knew)
                });
                *entry == id && is_unknown && is_between(*at)
            })
    }

    /// Whether something else comes out if the times nobody believes are
    /// believed, or if a clock that was wrong at the last exchange has said
    /// nothing. `is_it` gets what comes out then, and what does now.
    fn is_by_a_wrong_clock(
        &self,
        before: &Before<'_>,
        id: EntryId,
        field: &str,
        is_it: impl Fn(&(bool, Option<String>), &(bool, Option<String>)) -> bool,
    ) -> bool {
        if !self.are_wrongly_dated.contains(&id.uuid()) {
            return false;
        }
        let outcome = |sides: [&Database; 2], known: &Known| {
            let (is_asked, merged) = verdict(sides, known, id, field);
            let held = merged
                .entry(id)
                .and_then(|it| it.get(field).map(str::to_string));
            (is_asked, held)
        };
        let now = outcome(before.sides, before.known);
        self.is_other_by_a_right_clock(before, before.sides, |sides, known| {
            is_it(&outcome(sides, known), &now)
        })
    }

    /// Whether `is_other` says so with each time that a right clock would have
    /// given: as if the day had come, or without what was ahead.
    fn is_other_by_a_right_clock(
        &self,
        before: &Before<'_>,
        sides: [&Database; 2],
        is_other: impl Fn([&Database; 2], &Known) -> bool,
    ) -> bool {
        let known = self.known_by_a_right_clock(before);
        let mut believed = known.iter();
        if believed.any(|known| with_times_believed(|| is_other(sides, known))) {
            return true;
        }
        let right = [self.with_one_time(sides), self.with_right_times(sides)];
        right.iter().flatten().any(|[local, remote]| {
            let mut known = known.iter();
            known.any(|known| is_other([local, remote], known))
        })
    }

    /// The two copies, if no clock had been a day ahead. Each version stands
    /// where it was made then.
    fn with_right_times(&self, sides: [&Database; 2]) -> Option<[Database; 2]> {
        let believed = self.now + super::MAX_CLOCK_SKEW;
        let mut is_wrong = false;
        let sides = sides.map(|db| {
            with_times(db, |_, time| {
                let ahead = time.filter(|time| *time > believed);
                is_wrong |= ahead.is_some();
                ahead.map(|time| time - TimeDelta::days(1)).or(time)
            })
        });
        is_wrong.then_some(sides)
    }

    /// Two devices have settled the same thing, each on its own, and only one of
    /// them believed the time of a clock that was ahead. So one version has two
    /// times. The two copies, if it had the one that can be believed. Nothing if
    /// there is none like that.
    fn with_one_time(&self, sides: [&Database; 2]) -> Option<[Database; 2]> {
        let believed = self.now + super::MAX_CLOCK_SKEW;
        let is_wrong = |time: Option<NaiveDateTime>| time.is_some_and(|time| time > believed);
        let times = sides.map(|db| {
            let mut contents = Contents::default();
            let mut times = HashMap::new();
            for entry in db.iter_all_entries() {
                for version in super::common::line_of(&entry) {
                    let time = version.times.last_modification;
                    if !is_wrong(time) {
                        let digest = history_version_digest(&version, &mut contents);
                        times.insert((entry.id(), digest), time);
                    }
                }
            }
            times
        });
        let mut is_one = false;
        let sides = [0, 1].map(|side| {
            let mut contents = Contents::default();
            with_times(sides[side], |version, own| {
                let digest = history_version_digest(version, &mut contents);
                let there = times[1 - side].get(&(version.id(), digest));
                let there = there.filter(|_| is_wrong(own));
                is_one |= there.is_some();
                there.copied().unwrap_or(own)
            })
        });
        is_one.then_some(sides)
    }

    /// What a copy would be with an answer the other one has in the place of
    /// one of its own.
    fn with_other_answers(db: &Database, others: [&Database; 2], id: EntryId) -> Vec<Database> {
        let answers = |db: &Database| -> HashMap<String, CustomDataItem> {
            let data = db.entry(id).map(|entry| entry.custom_data.clone());
            let every = data.into_iter().flatten();
            every
                .filter(|(key, _)| super::answered::is_answer(key))
                .collect()
        };
        let kept = answers(db);
        let mut every = Vec::new();
        for (key, item) in others.into_iter().flat_map(answers) {
            if kept.contains_key(&key) {
                continue;
            }
            for own in kept.keys() {
                let mut db = db.clone();
                let mut entry = db.entry_mut(id).expect("the entry");
                entry.custom_data.remove(own);
                entry.custom_data.insert(key.clone(), item.clone());
                every.push(db);
            }
        }
        every
    }

    /// Whether nobody would be asked about a field if a copy that is full of
    /// answers still had one it had to drop.
    fn is_by_a_dropped_answer(&self, before: &Before<'_>, id: EntryId, field: &str) -> bool {
        let [here, there] = before.sides;
        let asks = |sides: [&Database; 2]| verdict(sides, before.known, id, field).0;
        let is_full = |db: &Database| {
            let entry = db.entry(id);
            let data = entry.iter().flat_map(|entry| entry.custom_data.keys());
            data.filter(|key| super::answered::is_answer(key)).count() >= super::answered::MOST
        };
        let ours = Self::with_other_answers(here, before.sides, id);
        let theirs = Self::with_other_answers(there, before.sides, id);
        is_full(here) && ours.iter().any(|here| !asks([here, there]))
            || is_full(there) && theirs.iter().any(|there| !asks([here, there]))
    }

    /// Whether nobody would be asked if one of the answers that had to make room
    /// were there in the place of another one.
    fn is_by_the_sixth_answer(
        &self,
        before: &Before<'_>,
        merged: &Database,
        thing: &Thing,
    ) -> bool {
        let Thing::Entry(id) = thing else {
            return false;
        };
        let id = EntryId::from_uuid(*id);
        let every = Self::with_other_answers(merged, before.sides, id);
        every.iter().any(|merged| {
            let [local, remote] = before.sides;
            let pairs = [[merged, remote], [local, merged]];
            !pairs.into_iter().any(|[here, there]| {
                let again = compare(here, there, before.known);
                again.questions().iter().any(|it| it.thing == *thing)
            })
        })
    }

    /// The time of the last exchange as it is, and as it would be if the clock
    /// had been right then.
    fn known_by_a_right_clock(&self, before: &Before<'_>) -> [Known; 2] {
        let mut right = before.known.clone();
        if let Some(together) = &mut right.together {
            *together -= self.copies[before.copies[0]].ahead;
        }
        [before.known.clone(), right]
    }

    fn is_of_two_in_one_second(&self, heads: [&Heads; 2]) -> bool {
        let mut every = heads.into_iter().flatten();
        let is_one_second = every.any(|change| {
            let entry = self.events[*change].entry;
            let at = self.events[*change].at;
            self.is_of_one_second(*change) || self.two_of_one_second.contains(&(entry, Some(at)))
        });
        self.is_rare(Rare::OneSecond, is_one_second)
    }

    /// What the versions cannot tell about these two.
    fn is_hidden(&self, before: &Before<'_>, id: EntryId, field: &str, heads: [&Heads; 2]) -> bool {
        let every = || heads.into_iter().flatten().copied();
        let copies = before.copies;
        let is_new = |change| copies.iter().any(|copy| self.has_a_new_time(*copy, change));
        let is_another =
            |other: &(bool, Option<String>), now: &(bool, Option<String>)| other != now;
        self.is_of_two_in_one_second(heads)
            || self.is_rare(
                Rare::WrongClock,
                self.is_by_a_wrong_clock(before, id, field, is_another),
            )
            || self.is_rare(
                Rare::NewTime,
                every().any(is_new) || has_another_time(before.sides, id),
            )
            || self.is_rare(
                Rare::BroughtBack,
                every().any(|change| self.is_brought_back(change)),
            )
    }

    /// Which of the [`LIMITS`] this vault has.
    fn limit(&self) -> usize {
        let limit = LIMITS.iter().position(|it| *it == self.setup.limit);
        limit.expect("a limit")
    }

    fn count(&self, what: [bool; 3]) {
        if self.again.is_some() || self.setup.with_another_program {
            return;
        }
        let counts = &COUNTS[self.limit()][usize::from(self.setup.knows_together)];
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

    /// Of two secrets that did not know of each other, whether the one that
    /// was taken was set last, or has the later time if a clock was wrong. Who
    /// has decided for one of them since has not set it.
    fn is_set_last(&self, is_here: bool, heads: [&Heads; 2]) -> bool {
        let set = |heads: &Heads| {
            let mut last = *heads.last().expect("a change");
            while let Some(taken) = self.events[last].took.last() {
                last = *taken;
            }
            last
        };
        let [here, there] = heads.map(set);
        let (taken, other) = if is_here {
            (here, there)
        } else {
            (there, here)
        };
        taken > other || self.events[taken].at > self.events[other].at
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
        // Both have heard of both, and one of them has got back the older one.
        let made_of = |one: &Heads, other: &Heads| {
            let knows = |one: &usize| {
                let knew = &self.events[*one].knew;
                other.iter().any(|change| self.knows(knew, *change))
            };
            one.iter().any(knows)
        };
        let in_order = || match [made_of(here, there), made_of(there, here)] {
            [true, false] => Some(Side::Local),
            [false, true] => Some(Side::Remote),
            _ => None,
        };
        let side = later(&|known, change| self.knows(known, change))
            .or_else(|| later(&|known, change| self.knows_what_it_took(known, change)))
            .or_else(refused)
            .or_else(in_order);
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
                self.two_of_one_second.insert(version);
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
        before: &Before<'_>,
        merged: &Database,
        asked: &Asked,
        by_0_9_5: bool,
    ) -> Vec<Outcome> {
        let [mac, other] = before.copies;
        let story = || self.story();
        let keeps_all = self.setup.limit < 0;
        let mut secrets = secrets_of(merged);
        let mut outcomes = Vec::new();
        // In one order, or a story that fails has counted something else in
        // every run.
        let mut entries: Vec<_> = merged.iter_all_entries().collect();
        entries.sort_unstable_by_key(|entry| entry.id().uuid());
        for entry in entries {
            let id = entry.id();
            let is_judged = !by_0_9_5;
            let is_settled_by_0_9_5 = self.settled_by_0_9_5.contains(&id);
            let is_older = || self.is_rare(Rare::SettledBy095, is_settled_by_0_9_5);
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
                    at: entry.times.last_modification,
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
                let is_counted = is_judged && !is_settled_by_0_9_5;
                if is_counted && is_secret && relation != Relation::Same {
                    self.count([true, was_asked, was_asked && relation != Relation::Apart]);
                }
                let is_lost = |value: &str| is_secret && !value.is_empty() && !kept.contains(value);
                // What nobody has replaced is not gone without a question, or
                // the reason is known.
                for (side, copies) in [(Side::Local, [mac, other]), (Side::Remote, [other, mac])] {
                    let (heads, value) = match side {
                        Side::Local => (here, values[0]),
                        Side::Remote => (there, values[1]),
                    };
                    let is_replaced = relation == Relation::Same
                        || relation == Relation::Later(super::decide::other_side(side));
                    // An answer from before holds against what 0.9.5 has taken
                    // by its time.
                    let is_refused = self.is_refused(heads);
                    if by_0_9_5 || is_replaced || was_asked || is_refused || !is_lost(value) {
                        continue;
                    }
                    assert!(
                        self.is_loss_explained(before, copies, id, field, heads),
                        "gone without a word: {}",
                        about()
                    );
                    let mut explained = self.explained.borrow_mut();
                    explained.insert((id, value.to_string()));
                }
                match relation {
                    Relation::Same => {
                        outcomes.push(outcome(&self.latest(here, there), None));
                        continue;
                    }
                    Relation::Later(side) if is_judged => {
                        // Whether what came out was on the side with the later
                        // time, as far as there is one.
                        let is_later = |is_here: bool| {
                            let time = |db: &Database| db.entry(id)?.times.last_modification;
                            let [here, there] = before.sides.map(time);
                            if is_here {
                                here >= there
                            } else {
                                there >= here
                            }
                        };
                        let later = values[usize::from(side == Side::Remote)];
                        let is_in_between = || {
                            let two = match side {
                                Side::Local => [there, here],
                                Side::Remote => [here, there],
                            };
                            self.is_another_in_between(before, id, two)
                        };
                        assert!(
                            !was_asked
                                || !keeps_all
                                || self.is_rare(
                                    Rare::AskedByWrongClock,
                                    self.is_by_a_wrong_clock(before, id, field, |believed, _| {
                                        !believed.0
                                    }),
                                )
                                || self.is_hidden(before, id, field, [here, there])
                                || self.is_misled(before, id, field)
                                || self.is_rare(
                                    Rare::Invented,
                                    self.misled.borrow().contains(&(id, field)),
                                )
                                || self.is_by_one_second(before, id, field)
                                || self.is_rare(Rare::InBetween, is_in_between())
                                || self.is_rare(
                                    Rare::SixthAnswer,
                                    self.is_by_a_dropped_answer(before, id, field),
                                )
                                || is_older(),
                            "needless: {}",
                            about()
                        );
                        // Nothing tells what is newer if both have the time
                        // of one second, or a new one. Whether something is
                        // lost by that was looked at before.
                        assert!(
                            was_asked
                                || value == later
                                || self.older_is_known.borrow().contains(&(
                                    id,
                                    field,
                                    [value.clone(), later.to_string()],
                                ))
                                || is_lost(later)
                                || self.is_rare(
                                    Rare::NoteByTime,
                                    !keeps_all && !is_secret && is_later(value == values[0]),
                                )
                                || self.is_hidden(before, id, field, [here, there])
                                || self.is_misled(before, id, field)
                                || self.is_by_one_second(before, id, field)
                                || self.is_rare(Rare::InBetween, !is_secret && is_in_between())
                                || is_older(),
                            "the older one: {}",
                            about()
                        );
                        if value != later {
                            let both = [value.clone(), later.to_string()];
                            let mut known = self.older_is_known.borrow_mut();
                            known.insert((id, field, both));
                        }
                    }
                    Relation::Apart if is_judged && is_secret && !was_asked => {
                        let other = values.iter().find(|it| **it != value);
                        let both = [value.clone(), other.expect("two values").to_string()];
                        let both = (id, field, both);
                        let is_later = self.is_set_last(value == values[0], [here, there]);
                        assert!(
                            values.iter().any(|value| is_lost(value))
                                || self.older_is_known.borrow().contains(&both)
                                || self.is_rare(Rare::InTheTrash, !is_live && is_later)
                                || self.is_hidden(before, id, field, [here, there])
                                || self.is_misled(before, id, field)
                                || self.is_by_one_second(before, id, field)
                                || is_older(),
                            "nobody was asked: {}",
                            about()
                        );
                        if !is_later {
                            self.older_is_known.borrow_mut().insert(both);
                        }
                    }
                    _ => {}
                }
                // What should have won or been asked about, and did not.
                if is_secret && !was_asked && relation != Relation::Same {
                    let mut lost = values.iter().zip([Side::Local, Side::Remote]);
                    let lost = lost.find(|(it, side)| {
                        let is_older =
                            relation == Relation::Later(super::decide::other_side(*side));
                        **it != value && !is_older
                    });
                    if let Some((lost, _)) = lost {
                        if by_0_9_5 {
                            let both = [lost.to_string(), value.clone()];
                            let mut put_over = self.put_over_by_0_9_5.borrow_mut();
                            put_over.insert((id, field, both));
                        }
                        let mut over = if by_0_9_5 {
                            self.passed_over_by_0_9_5.borrow_mut()
                        } else {
                            self.passed_over.borrow_mut()
                        };
                        over.insert((id, field, lost.to_string()));
                    }
                }
                let (taken, refused) = if value == values[0] {
                    (here, there)
                } else {
                    (there, here)
                };
                // What a rule has taken nobody has decided.
                let is_decision = was_asked;
                outcomes.push(outcome(taken, is_decision.then(|| refused.clone())));
            }
        }
        outcomes
    }

    /// The copy another device gets to see. An open vault can hold something
    /// its file does not.
    fn as_read(&self, db: &Database) -> Database {
        if !self.setup.reads_files {
            return db.clone();
        }
        let key = || DatabaseKey::new().with_password("random");
        let mut bytes = Vec::new();
        db.save(&mut bytes, key()).expect("the file");
        Database::parse(&bytes, key()).expect("the vault")
    }

    fn are_the_same(&self, copies: [usize; 2]) -> bool {
        let [one, other] = copies.map(|at| &self.copies[at].db);
        one == other || (self.setup.reads_files && self.as_read(one) == self.as_read(other))
    }

    fn merged(&mut self, mac: usize, other: usize) -> (Database, bool, Vec<Outcome>) {
        self.merges += 1;
        let done = self.put_together(mac, other);
        if self.again.is_some() {
            self.came_out.push(secrets_of(&done.0));
        }
        done
    }

    /// Merge the other copy into this one, and answer whatever is asked. Gives
    /// back whether it has to be sent, and what was decided.
    fn put_together(&mut self, mac: usize, other: usize) -> (Database, bool, Vec<Outcome>) {
        CLOCK.set(Some(self.now + self.copies[mac].ahead));
        let together = self.copies[mac].together.get(&other).copied();
        let known = Known::new(together.filter(|_| self.setup.knows_together), []);
        let local = self.copies[mac].db.clone();
        let remote = self.as_read(&self.copies[other].db);
        for db in [&local, &remote] {
            let every = db.iter_all_entries();
            self.note_the_times(every.flat_map(|entry| times_of(&entry)).collect());
        }
        self.note_wrong_times([&local, &remote], known.together);
        if self.is_told {
            self.tell_versions(&local, &remote);
        }
        let is_old = self.setup.with_0_9_5 && !self.is_resting && self.dice.roll(3) == 0;
        if is_old && !self.has_these_rules {
            let (merged, unwritten) = by_0_9_5(&local, &remote);
            self.just_answered.insert(mac, unwritten);
            self.log.push(format!("{mac} takes in {other} with 0.9.5"));
            let kept = secrets_of(&merged);
            for db in [&local, &remote] {
                for (id, secrets) in secrets_of(db) {
                    let kept = kept.get(&id).cloned().unwrap_or_default();
                    let lost = secrets.difference(&kept).cloned();
                    let lost: Vec<String> = lost.collect();
                    if lost.is_empty() {
                        continue;
                    }
                    self.has_0_9_5_lost = true;
                    // These rules in its place: it is there, or somebody is asked.
                    let safe = safe_with_these_rules([&local, &remote], &known, id);
                    let lost = lost.into_iter().filter(|secret| safe.contains(secret));
                    self.lost_by_0_9_5.extend(lost.map(|secret| (id, secret)));
                }
            }
            self.note_what_left_the_trash([&local, &remote], &merged);
            self.note_what_0_9_5_did([&local, &remote], &merged);
            self.forget_together.insert((mac, other));
            let before = Before {
                copies: [mac, other],
                sides: [&local, &remote],
                known: &known,
            };
            // It asks where no time tells.
            let answered = self.just_answered[&mac].iter();
            let every = answered.flat_map(|it| FIELDS.map(|field| (it.entry, field)));
            let decided = self.judged(&before, &merged, &every.collect(), true);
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
            let merge = (self.merges, question.thing.clone());
            let told = self.again.as_ref();
            let told = told.and_then(|told| told.answers.get(&merge).copied());
            // Not part of the story: with more versions fewer things are asked.
            let side = told
                .unwrap_or_else(|| [Side::Local, Side::Remote][(self.dice.next() % 2) as usize]);
            self.told.answers.insert(merge, side);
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
                    let fields = question.differences.iter().filter_map(field_of);
                    asked.extend(fields.map(|field| (id, field)));
                }
                _ => {}
            }
        }
        let merged = apply(&local, &remote, &answers, &report)
            .unwrap_or_else(|error| panic!("{error}\n{}", self.story()));
        self.note_what_left_the_trash([&local, &remote], &merged);
        let before = Before {
            copies: [mac, other],
            sides: [&local, &remote],
            known: &known,
        };
        self.note_what_goes_by_a_second(&before, &merged);
        // While answers wait on one Mac, the stories are about those. What the
        // others settle is looked at in the usual ones.
        let is_looked_at = self.waits.is_none();
        // Nobody is asked about it again: not this Mac, if the outcome did not
        // reach the other copy, and not somebody else who gets it.
        if is_looked_at {
            let is_short = self.is_short_of_versions() || (0..10).contains(&self.setup.limit);
            for [here, there] in [[&merged, &remote], [&local, &merged]] {
                let again = compare(here, there, &known);
                if self.is_told && !again.questions().is_empty() {
                    self.log.push("what came out and what was there".into());
                    self.tell_versions(here, there);
                }
                let mut again_asked = again.questions().iter();
                // With a full list the version of one side can go. Then the
                // question has said so.
                let said_so = |question: &Question| {
                    let mut asked = report.questions().iter();
                    asked.any(|before| {
                        let stays = before.other_stays;
                        before.thing == question.thing
                            && before.content.is_some()
                            && !(stays.here && stays.there)
                    })
                };
                let is_fine = |question: &Question| {
                    let mut asked = report.questions().iter();
                    let was_asked = asked.any(|before| before.thing == question.thing);
                    let is_asked_again =
                        |sides| self.is_asked_again(&sides, &known, &answers, &question.thing);
                    // If the vault kept every version, nobody would be asked.
                    let is_by_the_limit = || {
                        let sides = [&local, &remote].map(|db| {
                            let mut db = db.clone();
                            db.meta.history_max_items = Some(-1);
                            db
                        });
                        is_short && !is_asked_again(sides)
                    };
                    let is_misled = || {
                        !self.invented.is_empty()
                            && !is_asked_again(self.without_invented([&local, &remote]))
                    };
                    let why = if was_asked {
                        Rare::AskedAgain
                    } else {
                        Rare::AskedLater
                    };
                    let is_by_a_wrong_clock = || {
                        let is_other = |sides: [&Database; 2], known: &Known| {
                            let sides = sides.map(Database::clone);
                            !self.is_asked_again(&sides, known, &answers, &question.thing)
                        };
                        self.is_other_by_a_right_clock(&before, [&local, &remote], is_other)
                    };
                    self.is_rare(Rare::AskedAsItSaid, said_so(question))
                        || self.is_rare(why, is_by_the_limit())
                        || self.is_rare(
                            Rare::SixthAnswer,
                            self.is_by_the_sixth_answer(&before, &merged, &question.thing),
                        )
                        || self.is_rare(Rare::AskedByWrongClock, is_by_a_wrong_clock())
                        || self.is_rare(Rare::Invented, is_misled())
                };
                assert!(
                    again_asked.all(is_fine),
                    "{:?} is asked again\n{}",
                    again.questions(),
                    self.story()
                );
            }
        }
        // As the sync does it: an answer always goes out, and the rest only if the
        // other copy has something to get out of it.
        let sends = !report.questions().is_empty()
            || (report.has_local_contribution() && has_something_new_for(&merged, &remote));
        if is_looked_at {
            self.look_after_what_was_taken_back(&before, &report, &merged);
        }
        let decided = self.judged(&before, &merged, &asked, !is_looked_at);
        for one in decided.iter().filter(|one| one.against.is_some()) {
            let (value, id) = (&one.value, one.entry);
            self.log.push(format!("  decided: {value:?} {id:?}"));
        }
        self.asked.extend(asked);
        self.has_asked |= !report.questions().is_empty();
        (merged, sends, decided)
    }

    /// Entries for which 0.9.5 has not done what these rules would have done
    /// without asking anybody.
    fn note_what_0_9_5_did(&mut self, [local, remote]: [&Database; 2], merged: &Database) {
        let report = compare(local, remote, &Known::default());
        let mut answers = Answers::default();
        for question in report.questions() {
            answers.give(question.thing.clone(), Side::Local);
        }
        let ours = apply(local, remote, &answers, &report)
            .unwrap_or_else(|error| panic!("{error}\n{}", self.story()));
        let [did, would_do] = [merged, &ours].map(|db| {
            let entries = db.iter_all_entries();
            let lines = entries.map(|entry| (entry.id(), told_of(&entry)));
            lines.collect::<HashMap<_, _>>()
        });
        let every = did.keys().chain(would_do.keys());
        let others = every.filter(|id| did.get(id) != would_do.get(id)).copied();
        let others: Vec<EntryId> = others.collect();
        self.settled_by_0_9_5.extend(others);
        for question in report.questions() {
            if let Thing::Entry(id) = question.thing {
                self.settled_by_0_9_5.insert(EntryId::from_uuid(id));
            }
        }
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

    /// The second is taken out: with that change a second later somebody is
    /// asked about the deletion, or the entry stays.
    fn note_what_goes_by_a_second(&mut self, before: &Before<'_>, merged: &Database) {
        let seem_known = self.seem_known.iter().map(|it| self.events[*it].entry);
        let gone: HashSet<EntryId> = seem_known
            .filter(|id| merged.entry(*id).is_none())
            .collect();
        let is_by_it = |id: &EntryId| {
            [0, 1].into_iter().any(|side| {
                let Some(sides) = self.a_second_later(before.sides, side, *id) else {
                    return false;
                };
                let report = compare(&sides[0], &sides[1], before.known);
                let mut answers = Answers::default();
                for question in report.questions() {
                    answers.give(question.thing.clone(), Side::Local);
                }
                let mut questions = report.questions().iter();
                questions.any(|question| question.thing == Thing::Entry(id.uuid()))
                    || apply(&sides[0], &sides[1], &answers, &report)
                        .is_ok_and(|merged| merged.entry(*id).is_some())
            })
        };
        let gone: Vec<EntryId> = gone.into_iter().filter(is_by_it).collect();
        self.gone_by_a_second.extend(gone);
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
            if self.forget_together.remove(&(one, two)) {
                self.copies[one].together.remove(&two);
                continue;
            }
            let now = self.now + self.copies[one].ahead;
            self.copies[one].together.insert(two, now);
            self.copies[one].are_replaced.remove(&two);
        }
    }

    /// What this copy knows from now on.
    fn learn(&mut self, copy: usize, mut known: BTreeSet<usize>, outcomes: Vec<Outcome>) {
        let knew = known.clone();
        let clock = self.now + self.copies[copy].ahead;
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
                    at: one.at.unwrap_or(clock),
                    by: copy,
                });
                [number].into()
            } else {
                one.heads
            };
            heads.insert((one.entry, one.field), now);
        }
        self.copies[copy].knows = known;
        self.copies[copy].heads = heads;
        let given = self.just_answered.remove(&copy).unwrap_or_default();
        let given = given.into_iter().map(|answer| ([copy].into(), answer));
        self.unwritten.extend(given);
    }

    /// A Mac and the cloud. Gives back whether anything was written.
    fn sync(&mut self, mac: usize) -> bool {
        if self.waits == Some(mac) {
            return false;
        }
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
        self.pass_on_what_is_unwritten(mac, cloud, sends);
        if sends || self.are_the_same([cloud, mac]) {
            self.copies[cloud].knows = self.copies[mac].knows.clone();
            self.copies[cloud].heads = self.copies[mac].heads.clone();
        }
        self.note_together(mac, cloud);
        wrote
    }

    /// Who takes in a copy with such an answer has it, and so has a copy that
    /// gets what came out.
    fn pass_on_what_is_unwritten(&mut self, mac: usize, other: usize, sends: bool) {
        for (holders, _) in &mut self.unwritten {
            if holders.contains(&other) {
                holders.insert(mac);
            }
            if sends && holders.contains(&mac) {
                holders.insert(other);
            }
        }
    }

    /// Two Macs that each settle the same two files, one after the other, and
    /// neither has seen what came out on the other one.
    fn exchange(&mut self, mac: usize, other: usize) -> bool {
        if [mac, other].map(Some).contains(&self.waits) {
            return false;
        }
        let (merged, _, decided_here) = self.merged(mac, other);
        let (theirs, _, decided_there) = self.merged(other, mac);
        let known: BTreeSet<usize> = self.copies[mac]
            .knows
            .union(&self.copies[other].knows)
            .copied()
            .collect();
        // Before they learn: an answer of just now is only where it was given.
        self.pass_on_what_is_unwritten(mac, other, true);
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

    /// Nothing, if they come to rest: a whole round sends nothing. Else what
    /// still changes. That can be nothing they hold, and they send it all the
    /// same.
    fn sync_until_nothing_moves(&mut self) -> Option<BTreeSet<Uuid>> {
        let mut before = Vec::new();
        for _ in 0..40 {
            self.pass(600);
            let mut wrote = false;
            before = self.copies.iter().map(|copy| copy.db.clone()).collect();
            for mac in 0..self.setup.macs {
                wrote |= if self.setup.has_a_cloud {
                    self.sync(mac)
                } else {
                    self.exchange(mac, (mac + 1) % self.setup.macs)
                };
            }
            if !wrote {
                return None;
            }
        }
        let before = before.iter().zip(&self.copies);
        let moving = before.flat_map(|(before, copy)| {
            let [before, now] = [before, &copy.db].map(|db| holdings(db, true, true));
            let every: BTreeSet<Uuid> = before.keys().chain(now.keys()).copied().collect();
            let moves = |id: &Uuid| before.get(id) != now.get(id);
            every.into_iter().filter(moves).collect::<Vec<_>>()
        });
        Some(moving.collect())
    }

    /// The day comes that a clock was ahead by, and the clock is put right.
    fn let_the_day_come(&mut self) -> bool {
        self.pass(TimeDelta::days(2).num_seconds());
        for copy in &mut self.copies {
            copy.ahead = TimeDelta::zero();
        }
        self.sync_until_nothing_moves().is_none()
    }

    fn come_to_rest(&mut self) {
        self.put_back_what_is_elsewhere();
        self.is_resting = true;
        if let Some(moving) = self.sync_until_nothing_moves() {
            let is_known = moving.is_subset(&self.are_wrongly_dated);
            let rests = self.let_the_day_come();
            assert!(
                self.is_rare(Rare::NeverAtRest, is_known && rests),
                "they never come to rest\n{}",
                self.story()
            );
        }
        if let Some(what) = self.is_not_the_same() {
            let is_known = self.setup.clocks == Clocks::ADayAhead;
            let is_soon = is_known && self.let_the_day_come();
            let still = self.is_not_the_same();
            assert!(
                self.is_rare(Rare::NotTheSame, is_soon && still.is_none()),
                "{}\n{}",
                still.unwrap_or(what),
                self.story()
            );
        }
    }

    /// Something two copies do not hold in the same way.
    fn is_not_the_same(&self) -> Option<String> {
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
                if first.get(id) != held.get(id) {
                    let two = [first.get(id), held.get(id)];
                    return Some(format!("{id} is not the same on 0 and {at}: {two:?}"));
                }
            }
        }
        None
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
            let was_deleted = self.events.iter().any(|later| {
                later.entry == id
                    && later.what == Happened::Gone
                    && (later.knew.contains(&at) || self.goes_by_time(later, at))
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
                    // Every loss was looked at in the merge it happened in.
                    let explained = self.explained.borrow();
                    let passed_over = self.passed_over.borrow();
                    let by_0_9_5 = self.passed_over_by_0_9_5.borrow();
                    let is_pushed_out = || {
                        let is_it =
                            !is_unlimited && passed_over.contains(&(id, *field, value.clone()));
                        let is_it = self.is_rare(Rare::PushedOut, is_it);
                        if is_it {
                            let mut pushed_out = self.pushed_out.borrow_mut();
                            pushed_out.insert((usize::MAX, id.uuid(), value.clone()));
                        }
                        is_it
                    };
                    let is_fine = is_held
                        || (!is_unlimited && self.asked.contains(&(id, *field)))
                        || (!is_unlimited && replaced)
                        || explained.contains(&(id, value.clone()))
                        || self.is_rare(
                            Rare::LostBy095,
                            self.lost_by_0_9_5.contains(&(id, value.clone())),
                        )
                        || is_pushed_out()
                        || self.is_rare(Rare::GoneInOneSecond, self.goes_with_its_second(at))
                        || self.is_rare(
                            Rare::LostWith095,
                            !is_unlimited && by_0_9_5.contains(&(id, *field, value.clone())),
                        );
                    assert!(is_fine, "{value:?} of {id:?} is lost\n{}", story());
                }
                Happened::Restored => {
                    let is_fine = held.contains_key(&id)
                        || self.is_rare(Rare::SettledBy095, self.settled_by_0_9_5.contains(&id));
                    assert!(is_fine, "{id:?} was taken back\n{}", story());
                }
                _ => {}
            }
        }
        // The limit was the reason if it is there in the same story without one.
        let pushed_out = self.pushed_out.borrow();
        let again = (!pushed_out.is_empty()).then(|| self.told_with_all_versions());
        let again = again.flatten();
        for (merge, id, value) in pushed_out.iter() {
            let came_out = again.as_ref().and_then(|again| {
                let came_out = again.came_out.get(merge.saturating_sub(1));
                came_out.or(again.came_out.last())
            });
            let held = came_out.and_then(|came_out| came_out.get(&EntryId::from_uuid(*id)));
            assert!(
                held.is_some_and(|held| held.contains(value)),
                "{value:?} of {id:?} is lost with all versions as well: {held:?}, merge {merge}\n{}",
                story()
            );
        }
        // An older value on top. Each merge was looked at when it was made, so
        // this only sees once more what a merge can show with all versions.
        if self.has_0_9_5_lost || !is_unlimited {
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
                // It was looked at in the merge that has put it there.
                let known = self.older_is_known.borrow();
                let mut known = known.iter();
                let is_known = known
                    .any(|(it, part, both)| (*it, *part, both[0].as_str()) == (id, field, now));
                assert!(
                    stands
                        || is_known
                        || self.is_rare(Rare::SettledBy095, self.settled_by_0_9_5.contains(&id))
                        || self
                            .is_rare(Rare::Invented, self.misled.borrow().contains(&(id, field)),),
                    "an older {field} of {id:?} is back\n{}",
                    story()
                );
            }
        }
    }

    /// Whether somebody has decided against this.
    fn is_refused(&self, heads: &Heads) -> bool {
        let is_against = |change: &usize| {
            let mut events = self.events.iter();
            events.any(|event| event.against.contains(change))
        };
        heads.iter().any(is_against)
    }

    /// Whether the entry went only because of a second, and the deletion seems to
    /// have known this change by it, or a later one that was made on top.
    fn goes_with_its_second(&self, change: usize) -> bool {
        let id = self.events[change].entry;
        let mut seem_known = self.seem_known.iter().map(|it| (*it, &self.events[*it]));
        self.gone_by_a_second.contains(&id)
            && seem_known.any(|(known, event)| {
                known == change || event.entry == id && event.knew.contains(&change)
            })
    }

    /// Whether somebody who knew this value has set another one.
    fn replaced(&self, at: usize, id: EntryId, field: &str) -> bool {
        self.events.iter().any(|later| {
            later.entry == id
                && self.knows(&later.knew, at)
                && matches!(&later.what, Happened::Set { field: set, .. } if *set == field)
        })
    }
}

/// The field of these three that a row of a question is about.
fn field_of(one: &Difference) -> Option<&'static str> {
    match &one.what {
        What::Password => Some(fields::PASSWORD),
        What::Own(name) if **name == *PIN => Some(PIN),
        What::Notes => Some(fields::NOTES),
        _ => None,
    }
}

/// The same copy with other times of its versions, in the order of those.
fn with_times(
    db: &Database,
    mut time: impl FnMut(&EntryRef<'_>, Option<NaiveDateTime>) -> Option<NaiveDateTime>,
) -> Database {
    let mut changed = db.clone();
    for entry in db.iter_all_entries() {
        let mut versions: Vec<Entry> = Vec::new();
        for version in super::common::line_of(&entry) {
            let time = time(&version, version.times.last_modification);
            let mut version = Entry::clone(&version);
            version.times.last_modification = time;
            versions.push(version);
        }
        let mut entry = changed.entry_mut(entry.id()).expect("the same entry");
        let now = versions.pop().expect("the one of now");
        entry.times.last_modification = now.times.last_modification;
        if entry.history.is_some() {
            versions.sort_by_key(|version| version.times.last_modification);
            entry.history = Some(history::history_of(versions));
        }
    }
    changed
}

/// As if the day had come that a clock was ahead by.
fn with_times_believed<T>(what: impl FnOnce() -> T) -> T {
    let now = CLOCK.get();
    CLOCK.set(now.map(|now| now + TimeDelta::days(2)));
    let done = what();
    CLOCK.set(now);
    done
}

/// Whether somebody is asked about this, and what comes out if they take what is
/// here.
fn verdict(sides: [&Database; 2], known: &Known, id: EntryId, field: &str) -> (bool, Database) {
    let [local, remote] = sides;
    let report = compare(local, remote, known);
    let mut answers = Answers::default();
    for question in report.questions() {
        answers.give(question.thing.clone(), Side::Local);
    }
    let merged = apply(local, remote, &answers, &report).expect("every question has an answer");
    (is_asked(&report, id, field), merged)
}

/// The secrets of an entry these rules keep, and those somebody is asked about.
fn safe_with_these_rules(
    [local, remote]: [&Database; 2],
    known: &Known,
    id: EntryId,
) -> BTreeSet<String> {
    let report = compare(local, remote, known);
    let mut answers = Answers::default();
    for question in report.questions() {
        // Who is asked whether something goes can keep it.
        let keeps = question.deleted.as_ref();
        let keeps = keeps.map(|deleted| super::decide::other_side(deleted.on));
        answers.give(question.thing.clone(), keeps.unwrap_or(Side::Local));
    }
    let merged = apply(local, remote, &answers, &report).expect("every question has an answer");
    let mut safe = secrets_of(&merged).remove(&id).unwrap_or_default();
    for field in SECRETS.into_iter().filter(|it| is_asked(&report, id, it)) {
        let entries = [local, remote].map(|db| db.entry(id));
        let secrets = entries.iter().flatten().filter_map(|it| it.get(field));
        safe.extend(secrets.map(str::to_string));
    }
    safe
}

fn is_asked(report: &ConflictReport, id: EntryId, field: &str) -> bool {
    let about = Thing::Entry(id.uuid());
    let mut questions = report.questions().iter().filter(|it| it.thing == about);
    questions.any(|it| {
        it.differences
            .iter()
            .filter_map(field_of)
            .any(|one| one == field)
    })
}

/// Whether one side holds the current version of the other one, and only with
/// another time.
fn has_another_time(sides: [&Database; 2], id: EntryId) -> bool {
    let entries = sides.map(|db| db.entry(id));
    let [Some(one), Some(other)] = &entries else {
        return false;
    };
    [(one, other), (other, one)]
        .into_iter()
        .any(|(one, other)| {
            let mut contents = <[Contents; 2]>::default();
            let now = history_version_digest(one, &mut contents[0]);
            let same: Vec<_> = super::common::line_of(other)
                .into_iter()
                .filter(|version| history_version_digest(version, &mut contents[1]) == now)
                .map(|version| version.times.last_modification)
                .collect();
            !same.is_empty() && !same.contains(&one.times.last_modification)
        })
}

/// Everything that decides what becomes of an entry later: its versions with
/// their times, and its answers.
fn told_of(entry: &EntryRef<'_>) -> (Vec<Version>, BTreeSet<String>) {
    let keys = entry.custom_data.keys();
    let answers = keys.filter(|key| super::answered::is_answer(key)).cloned();
    (times_of(entry), answers.collect())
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
            // One that is empty is not in the file.
            let secrets = SECRETS.map(|field| entry.get(field).unwrap_or_default().to_string());
            secrets.into()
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
        let fields = entry.fields.iter().filter(|(_, value)| is_kept(value));
        let fields: BTreeMap<_, _> = fields.collect();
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

/// An answer about two versions, by their times.
struct Unwritten {
    entry: EntryId,
    at: i64,
    took: i64,
    against: i64,
}

/// The merge by the rules of 0.9.5: the later time wins, this copy where no
/// time tells, and the library puts the earlier versions together.
fn by_0_9_5(local: &Database, remote: &Database) -> (Database, Vec<Unwritten>) {
    let mut unwritten = Vec::new();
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
            let times = [ours.times.last_modification, theirs.times.last_modification];
            let at = resolution_time(times);
            unwritten.push(Unwritten {
                entry: id,
                at: seconds(Some(at)),
                took: seconds(times[0]),
                against: seconds(times[1]),
            });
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
    (merged, unwritten)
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
    let mut dice = Dice::new(seed);
    let has_a_cloud = dice.roll(4) > 0;
    let setup = Setup {
        macs: if has_a_cloud { 2 + dice.roll(2) } else { 2 },
        limit: [-1, -1, -1, -1, 10, 2, 1, 0][dice.roll(8)],
        clocks: [Clocks::Right, Clocks::Near, Clocks::Near, Clocks::ADayAhead][dice.roll(4)],
        knows_together: dice.roll(2) == 0,
        has_a_cloud,
        with_another_program: false,
        with_0_9_5: dice.roll(5) == 0,
        // Without the dice, so that the other cases stay what they were.
        brings_back: seed % 4 == 3,
        invents: seed % 16 == 13,
        reads_files: seed.is_multiple_of(3),
    };
    tell(seed, setup, dice, is_told);
}

fn tell(seed: u64, setup: Setup, mut dice: Dice, is_told: bool) {
    let steps = 8 + dice.roll(40);
    dice.steps = vec![Vec::new()];
    let mut world = World::new(seed, setup, dice, is_told);
    world.log.push(format!("seed {seed}, {setup:?}"));
    for _ in 0..steps {
        world.step();
    }
    world.come_to_rest();
    let [stories, asking] = match setup.with_another_program {
        true => &elsewhere::STORIES,
        false => &STORIES[world.limit()],
    };
    stories.fetch_add(1, Relaxed);
    asking.fetch_add(u64::from(world.has_asked), Relaxed);
    world.check();
    let is_by_0_9_5 = world.excused.borrow().contains(&Rare::SettledBy095);
    assert!(
        !is_by_0_9_5 || world.holds_without_0_9_5(),
        "the same goes wrong without 0.9.5\n{}",
        world.story()
    );
    if is_told {
        eprintln!("{}", world.story());
    }
}

/// The stories that fail.
fn failing(every: &[u64], run: impl Fn(u64) + Sync + std::panic::RefUnwindSafe) -> Vec<u64> {
    let threads = number("FERRISPASS_RANDOM_THREADS").unwrap_or(2) as usize;
    let run = &run;
    let mut failed: Vec<u64> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads)
            .map(|thread| {
                scope.spawn(move || {
                    let seeds = every.iter().copied().skip(thread).step_by(threads);
                    let fails = |seed: &u64| std::panic::catch_unwind(|| run(*seed)).is_err();
                    seeds.filter(fails).collect::<Vec<_>>()
                })
            })
            .collect();
        let threads = threads.into_iter();
        threads
            .flat_map(|thread| thread.join().expect("only what is caught"))
            .collect()
    });
    failed.sort_unstable();
    failed
}

#[test]
fn nothing_is_lost_whatever_the_macs_do() {
    if let Some(seed) = number("FERRISPASS_RANDOM_SEED") {
        return run(seed, true);
    }
    let cases = number("FERRISPASS_RANDOM_CASES").unwrap_or(300);
    let from = number("FERRISPASS_RANDOM_FROM").unwrap_or(0);
    let is_usual = from == 0 && cases == 300;
    let also: &[u64] = if is_usual { &ALSO } else { &[] };
    let every: Vec<u64> = (from..from + cases).chain(also.iter().copied()).collect();
    let failed = failing(&every, |seed| run(seed, false));
    for (limit, counts) in ["0", "1", "2", "10", "all"].iter().zip(&COUNTS) {
        let counts = counts.each_ref().map(|counts| {
            let [differ, asked, needless] = counts.each_ref().map(|count| count.load(Relaxed));
            format!("{differ} differ, {asked} asked, {needless} of them needless")
        });
        let [without, with] = counts;
        eprintln!("{limit} versions, last exchange unknown: {without}; known: {with}");
    }
    for (limit, counts) in LIMITS.iter().zip(&STORIES) {
        let [stories, asking] = counts.each_ref().map(|count| count.load(Relaxed));
        eprintln!("limit {limit}: {asking} of {stories} stories ask");
    }
    let rare = RARE_ONES.map(|(why, usual, many)| {
        let cases = RARE[why as usize].lock().expect("nobody panicked");
        // A longer run tells all of them, to be held against another one.
        eprintln!("{} times {why:?}: {cases:?}", cases.len());
        (why, cases.len() as u64, usual, many)
    });
    let known = NOT_UNDERSTOOD
        .into_iter()
        .filter(|seed| every.contains(seed));
    assert_eq!(
        failed,
        known.collect::<Vec<_>>(),
        "FERRISPASS_RANDOM_SEED tells what happened in one of them"
    );
    for (why, count, usual, many) in rare {
        let more = if is_usual { 0 } else { many * cases / 14_000 };
        let most = usual + more;
        assert!(count <= most, "{count} times {why:?}");
        // Else nothing would show any more that its reason is one.
        assert!(
            !is_usual || usual == 0 || count > 0,
            "no story shows {why:?}"
        );
    }
}
