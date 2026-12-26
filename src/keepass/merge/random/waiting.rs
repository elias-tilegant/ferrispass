//! Stories in which answers wait. One Mac asks several questions, and somebody
//! answers a few of them. Then the other copy goes on, and so does this Mac,
//! and the two are compared again, once or several times, until the rest is
//! answered as well.
//!
//! Next to that runs a list of what was said. Whenever the two are compared,
//! each answer in it has come true in what would come out, or somebody is asked
//! once more. It leaves the list with a new answer, or as soon as both copies
//! hold the same of what it was about.
//!
//! In three cases nobody is asked although it does not come out as it was said.
//! Both copies hold the same then, or it is in the trash and nothing is lost.
//! They are counted, and each has a bound.

use super::super::side_by_side;
use super::super::waiting::hold_the_answers;
use super::*;

/// Whether nobody is asked, and it is not what was said.
#[derive(Clone, Copy, Debug)]
enum Equal {
    /// The one from there was taken, and there somebody has taken this one.
    TookEachOther,
    /// It was to go, and somebody there has kept it where it is.
    IsKept,
    /// It was to stay, and is in the trash there by now.
    IsInTheTrash,
}

/// The stories of the usual run.
const USUAL: u64 = 160;
/// How often each comes up in the usual run, and in the first 14,000 stories.
/// The first two were 668 and 113 while a version that somebody took stood in
/// the list where the answer is, if it is gone itself.
const EQUAL: [(Equal, usize, usize); 3] = [
    (Equal::TookEachOther, 10, 675),
    (Equal::IsKept, 2, 116),
    (Equal::IsInTheTrash, 1, 352),
];
static CASES: [Mutex<BTreeSet<u64>>; 3] = [const { Mutex::new(BTreeSet::new()) }; 3];
/// How many answers have waited, how often one was looked at, and how often
/// somebody was asked once more only because of it.
static WAITED: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// What somebody has said about one thing.
#[derive(Clone, Debug, Default)]
struct Said {
    /// The side of each field of an entry, and the value that was refused.
    fields: BTreeMap<&'static str, (Side, String)>,
    place: Option<Side>,
    stays: Option<bool>,
    /// When it was deleted, if that was the question.
    deleted: Option<NaiveDateTime>,
}

/// Two copies, and what one Mac knows and has said about them.
struct Page<'a> {
    seed: u64,
    sides: [&'a Database; 2],
    report: &'a ConflictReport,
}

fn at(side: Side) -> usize {
    usize::from(side == Side::Remote)
}

fn folder(db: &Database, id: Uuid) -> Option<GroupRef<'_>> {
    db.iter_all_groups().find(|folder| folder.id().uuid() == id)
}

/// The folder something is in.
fn above(db: &Database, thing: &Thing) -> Option<Uuid> {
    match thing {
        Thing::Entry(id) => {
            let entry = db.entry(EntryId::from_uuid(*id))?;
            Some(entry.parent().id().uuid())
        }
        Thing::Folder(id) => Some(folder(db, *id)?.parent()?.id().uuid()),
        Thing::Setting(_) => None,
    }
}

fn is_there(db: &Database, thing: &Thing) -> bool {
    above(db, thing).is_some()
}

fn is_live(db: &Database, thing: &Thing) -> bool {
    let above = above(db, thing).and_then(|id| folder(db, id));
    above.is_some_and(|above| !is_in_trash(db, above.id()))
}

/// Itself and the folders it is in, as far as they are there.
fn way_up(db: &Database, thing: &Thing) -> Vec<Thing> {
    let mut way = vec![thing.clone()];
    while let Some(next) = above(db, way.last().expect("a thing")) {
        way.push(Thing::Folder(next));
    }
    way
}

fn value(db: &Database, id: Uuid, field: &str) -> Option<String> {
    let entry = db.entry(EntryId::from_uuid(id))?;
    Some(entry.get(field).unwrap_or_default().to_string())
}

impl Page<'_> {
    fn question(&self, thing: &Thing) -> Option<&Question> {
        let mut questions = self.report.questions().iter();
        questions.find(|question| question.thing == *thing)
    }

    /// Somebody answers this question.
    fn note(&self, question: &Question, side: Side, said: &mut BTreeMap<Thing, Said>) {
        let own = said.entry(question.thing.clone()).or_default();
        if let Thing::Entry(id) = question.thing {
            for field in question.differences.iter().filter_map(field_of) {
                let refused = self.sides[1 - at(side)];
                let refused = value(refused, id, field).unwrap_or_default();
                own.fields.insert(field, (side, refused));
            }
        }
        if question.place.is_some() {
            own.place = Some(side);
            own.stays = None;
        }
        let Some(deletion) = question.deleted else {
            return;
        };
        let (holder, other) = (self.sides[1 - at(deletion.on)], self.sides[at(deletion.on)]);
        let mut every = vec![question.thing.clone()];
        if let Thing::Folder(id) = question.thing {
            let folder = folder(holder, id).expect("the folder").id();
            let within = |it: GroupId| group_is_within(holder, it, folder);
            let folders = holder.iter_all_groups().map(|it| it.id());
            let folders = folders.filter(|it| within(*it));
            every.extend(folders.map(|it| Thing::Folder(it.uuid())));
            let entries = holder.iter_all_entries();
            let entries = entries.filter(|it| within(it.parent().id()));
            every.extend(entries.map(|it| Thing::Entry(it.id().uuid())));
        }
        // What nobody has deleted is not what somebody was asked about.
        every.retain(|it| {
            let (Thing::Entry(id) | Thing::Folder(id)) = it else {
                return false;
            };
            !is_there(other, it) && other.deleted_objects.contains_key(id)
        });
        for thing in every {
            let (Thing::Entry(id) | Thing::Folder(id)) = thing else {
                continue;
            };
            let own = said.entry(thing).or_default();
            own.stays = Some(deletion.on != side);
            own.deleted = other.deleted_objects.get(&id).copied().flatten();
        }
    }

    /// What both copies hold the same by now does not wait any more.
    fn forget_what_is_the_same(&self, said: &mut BTreeMap<Thing, Said>) {
        let [here, there] = self.sides;
        said.retain(|thing, said| {
            if let Thing::Entry(id) = thing {
                let is_other = |field| value(here, *id, field) != value(there, *id, field);
                said.fields.retain(|field, _| is_other(field));
            }
            if above(here, thing) == above(there, thing) {
                said.place = None;
                let is_in_one_trash = is_live(here, thing) != is_live(there, thing);
                said.stays = said.stays.filter(|stays| *stays && is_in_one_trash);
            }
            !said.fields.is_empty() || said.place.is_some() || said.stays.is_some()
        });
    }

    fn asks_whether_it_goes(&self, thing: &Thing) -> bool {
        self.question(thing).is_some_and(|it| it.deleted.is_some())
    }

    fn asks_where_it_is(&self, thing: &Thing) -> bool {
        self.question(thing).is_some_and(|it| it.place.is_some())
    }

    /// Whether somebody has seen that it gets into the trash: they have said of
    /// it, or of a folder they saw it in, that it is where the trash is.
    fn is_thrown_away_by(
        &self,
        merged: &Database,
        thing: &Thing,
        said: impl Fn(&Thing) -> Option<Side>,
    ) -> bool {
        way_up(merged, thing).iter().any(|it| {
            let Some(taken) = said(it).map(|side| self.sides[at(side)]) else {
                return false;
            };
            let was_seen_in = |db: &&Database| way_up(db, thing).contains(it);
            above(merged, it) == above(taken, it)
                && !is_live(taken, it)
                && self.sides.iter().any(was_seen_in)
        })
    }

    /// Whether nobody is asked about it and it does not come out as it was
    /// said. Nothing, if it does not matter any more: both hold the same.
    /// `merged` is what comes out if every question is answered with one
    /// `side`, `all` is everything that was said.
    fn broken(
        &self,
        (merged, side): (&Database, Side),
        thing: &Thing,
        said: &Said,
        all: &BTreeMap<Thing, Said>,
    ) -> Option<String> {
        let equal = |why: Equal| {
            let mut cases = CASES[why as usize].lock().expect("nobody panics here");
            cases.insert(self.seed);
        };
        let is_there = self.sides.map(|db| is_there(db, thing));
        let is_live = self.sides.map(|db| is_live(db, thing));
        let places = self.sides.map(|db| above(db, thing));
        // Somebody is asked whether it goes, or a folder it is in.
        let holders = self.sides.iter().filter(|db| self::is_there(db, thing));
        let mut ways = holders.flat_map(|db| way_up(db, thing));
        let is_asked = ways.any(|it| self.asks_whether_it_goes(&it));
        if let (Thing::Entry(id), [true, true]) = (thing, is_there) {
            for (field, (side, refused)) in &said.fields {
                let values = self.sides.map(|db| value(db, *id, field));
                if values[0] == values[1] {
                    if *side == Side::Remote && values[0].as_ref() == Some(refused) {
                        equal(Equal::TookEachOther);
                    }
                    continue;
                }
                let question = self.question(thing);
                let mut asked = question.iter().flat_map(|it| &it.differences);
                let is_asked = asked.any(|one| field_of(one) == Some(*field));
                let now = value(merged, *id, field);
                if !is_asked && now != values[at(*side)] {
                    return Some(format!("{field} is {now:?} of {values:?}"));
                }
            }
        }
        if let Some(side) = said
            .place
            .filter(|_| is_there == [true; 2] && places[0] != places[1])
        {
            let now = above(merged, thing);
            if !self.asks_where_it_is(thing) && now != places[at(side)] {
                return Some(format!("it is in {now:?}, of {places:?}"));
            }
        }
        let is_in_the_trash = !self::is_live(merged, thing);
        let is_gone = above(merged, thing).is_none();
        match (is_there, said.stays) {
            _ if is_asked => None,
            ([false, false], _) => None,
            ([true, true], Some(true)) if is_live != [false; 2] && is_in_the_trash => {
                let asked = |it: &Thing| self.asks_where_it_is(it).then_some(side);
                let said = |it: &Thing| all.get(it).and_then(|said| said.place);
                let is_seen = self.is_thrown_away_by(merged, thing, asked)
                    || self.is_thrown_away_by(merged, thing, said);
                (!is_seen).then(|| "it was to stay".into())
            }
            ([true, true], Some(false)) if places[0] == places[1] => {
                if is_live == [true; 2] {
                    equal(Equal::IsKept);
                }
                None
            }
            ([true, true], Some(false)) if !is_in_the_trash => {
                (!self.asks_where_it_is(thing)).then(|| "it was to go".into())
            }
            ([true, true], _) => None,
            ([here, _], stays) => {
                let holder = usize::from(!here);
                let mut sides = said.fields.values().map(|(side, _)| side);
                let mut wants = sides.any(|side| at(*side) == holder);
                wants |= said.place.is_some_and(|side| at(side) == holder);
                match stays.unwrap_or(wants) {
                    true if is_gone => Some("it is gone".into()),
                    true if is_in_the_trash => {
                        equal(Equal::IsInTheTrash);
                        None
                    }
                    false if stays.is_some() && !is_in_the_trash => {
                        Some("it was to go and stays".into())
                    }
                    _ => None,
                }
            }
        }
    }
}

impl Page<'_> {
    fn check(&self, merged: (&Database, Side), said: &BTreeMap<Thing, Said>, world: &World) {
        for (thing, one) in said {
            let broken = self.broken(merged, thing, one, said);
            assert!(
                broken.is_none(),
                "{thing:?}, {one:?}: {}\n{}",
                broken.unwrap_or_default(),
                world.story()
            );
        }
    }
}

/// What comes out if everything that is asked is answered with one side.
fn both_ways(sides: [&Database; 2], report: &ConflictReport) -> Vec<(Database, Side)> {
    let sides_taken = [Side::Local, Side::Remote].into_iter();
    let merged = sides_taken.map(|side| {
        let mut answers = Answers::default();
        for question in report.questions() {
            answers.give(question.thing.clone(), side);
        }
        let merged = apply(sides[0], sides[1], &answers, report);
        (merged.expect("the merge"), side)
    });
    merged.collect()
}

fn setup(dice: &mut Dice) -> Setup {
    Setup {
        macs: 2 + dice.roll(2),
        limit: [-1, -1, -1, -1, 10, 2, 1, 0][dice.roll(8)],
        clocks: [Clocks::Right, Clocks::Near, Clocks::Near, Clocks::ADayAhead][dice.roll(4)],
        knows_together: dice.roll(2) == 0,
        has_a_cloud: true,
        with_another_program: false,
        with_0_9_5: dice.roll(8) == 0,
        brings_back: false,
        invents: false,
        reads_files: false,
    }
}

impl World {
    /// What the other Mac has, without a sync: somebody has its file from
    /// somewhere else as well. Nobody knows when the two were the same, and the
    /// time of the last sync says nothing about what comes that way.
    fn take_in(&mut self, mac: usize, other: usize) {
        self.copies[mac].together.clear();
        let (merged, _, decided) = self.merged(mac, other);
        let known = self.copies[mac].knows.union(&self.copies[other].knows);
        let known = known.copied().collect();
        self.pass_on_what_is_unwritten(mac, other, false);
        self.learn(mac, known, decided);
        self.copies[mac].db = merged;
    }
}

impl World {
    /// What the other stories never do with a folder: a new name, another
    /// folder it is in, and that on two devices in one second.
    fn folder_life(&mut self) {
        let mac = self.dice.roll(self.setup.macs);
        let live = self.folders(mac, false);
        let Some(id) = self.dice.one_of(&live) else {
            return;
        };
        match self.dice.roll(6) {
            0 | 1 => self.rename(mac, id),
            2 | 3 => self.move_folder(mac, id),
            4 => {
                for mac in 0..self.setup.macs {
                    if self.folders(mac, false).contains(&id) {
                        self.move_folder(mac, id);
                    }
                }
            }
            _ => {
                let entries = self.entries(mac, false);
                if let Some(entry) = self.dice.one_of(&entries) {
                    self.log.push(format!("{mac} puts {entry:?} into {id:?}"));
                    self.relocate(mac, entry, id, None);
                }
            }
        }
        let passes = [0, 1, 40, 900];
        let seconds = passes[self.dice.roll(passes.len())];
        self.pass(seconds);
    }

    /// Only into one that comes before it, so that no two devices put two
    /// folders into each other: such copies cannot be put together.
    fn move_folder(&mut self, mac: usize, id: GroupId) {
        let mut places = self.folders(mac, false);
        places.retain(|to| to.uuid() < id.uuid());
        places.push(self.copies[mac].db.root().id());
        if let Some(to) = self.dice.one_of(&places) {
            self.relocate_folder(mac, id, to, None);
            self.log
                .push(format!("{mac} puts folder {id:?} into {to:?}"));
        }
    }

    /// Something happens to what somebody has said something about, on a device
    /// that has it. That is where an answer that waits can be overruled.
    fn meddle(&mut self, said: &BTreeMap<Thing, Said>) {
        let every: Vec<&Thing> = said.keys().collect();
        let mac = self.dice.roll(self.setup.macs);
        let Some(thing) = self.dice.one_of(&every) else {
            return;
        };
        let db = &self.copies[mac].db;
        let bin = db.recycle_bin().expect("a trash").id();
        let live = self.folders(mac, false);
        let (entry, folder) = match thing {
            Thing::Entry(id) => {
                let entry = db.entry(EntryId::from_uuid(*id));
                let above = entry.map(|entry| entry.parent().id());
                (above.map(|_| EntryId::from_uuid(*id)), above)
            }
            Thing::Folder(id) => (None, folder(db, *id).map(|folder| folder.id())),
            Thing::Setting(_) => (None, None),
        };
        let what = self.dice.roll(8);
        self.log
            .push(format!("{mac} meddles with {thing:?}, {what}"));
        match (entry, folder) {
            (Some(entry), _) if what < 4 => {
                let to = self.dice.one_of(&live).unwrap_or(bin);
                self.relocate(mac, entry, if what == 0 { bin } else { to }, None);
            }
            (_, Some(folder)) if self.folders(mac, true).contains(&folder) => {
                if what.is_multiple_of(2) {
                    self.delete_folder_for_good(mac, folder, false);
                } else {
                    let root = self.copies[mac].db.root().id();
                    self.relocate_folder(mac, folder, root, None);
                }
            }
            (_, Some(folder)) if live.contains(&folder) => match what {
                0 | 1 => self.rename(mac, folder),
                2 | 3 => self.move_folder(mac, folder),
                4 | 5 => {
                    for mac in 0..self.setup.macs {
                        if self.folders(mac, false).contains(&folder) {
                            self.move_folder(mac, folder);
                        }
                    }
                }
                _ => self.relocate_folder(mac, folder, bin, None),
            },
            _ => {}
        }
        let passes = [0, 1, 40, 900];
        let seconds = passes[self.dice.roll(passes.len())];
        self.pass(seconds);
    }

    fn rename(&mut self, mac: usize, id: GroupId) {
        let folder = self.copies[mac].db.group(id).expect("the folder");
        let now = self.stamp(mac, [folder.times.last_modification, None]);
        let name = format!("folder {}", self.number());
        self.log
            .push(format!("{mac} calls folder {id:?} {name} at {now}"));
        let mut folder = self.copies[mac].db.group_mut(id).expect("the folder");
        folder.name = name;
        folder.times.last_modification = Some(now);
    }

    fn goes_on(&mut self) {
        if self.dice.roll(4) == 0 {
            self.folder_life();
        } else {
            self.step();
        }
    }

    /// The vault has all answers. Another Mac that still has the deletion does
    /// not delete for good what was to stay, also if it is in the trash.
    fn nobody_deletes_what_was_to_stay(&self, vault: &Database, said: &BTreeMap<Thing, Said>) {
        for copy in &self.copies {
            let Ok(()) = super::super::can_be_merged(vault, &copy.db) else {
                continue;
            };
            let report = compare(vault, &copy.db, &Known::default());
            let page = Page {
                seed: self.seed,
                sides: [vault, &copy.db],
                report: &report,
            };
            for (merged, _) in both_ways(page.sides, &report) {
                for (thing, one) in said {
                    let (Thing::Entry(id) | Thing::Folder(id)) = thing else {
                        continue;
                    };
                    let deleted = copy.db.deleted_objects.get(id).copied().flatten();
                    let is_the_same = deleted.is_some() && deleted == one.deleted;
                    if one.stays != Some(true) || !is_the_same || !is_there(vault, thing) {
                        continue;
                    }
                    let mut way = way_up(vault, thing).into_iter();
                    let is_asked = way.any(|it| page.asks_whether_it_goes(&it));
                    assert!(
                        is_asked || is_there(&merged, thing),
                        "{thing:?}, {one:?}: another Mac deletes it\n{}",
                        self.story()
                    );
                }
            }
        }
    }
}

/// The first Mac is the one whose answers wait.
const HERE: usize = 0;

fn tell(seed: u64, is_told: bool) {
    let mut dice = Dice::new(seed);
    let setup = setup(&mut dice);
    dice.steps = vec![Vec::new()];
    let mut world = World::new(seed, setup, dice, is_told);
    // Nothing of it belongs to the counts of the other stories.
    world.again = Some(Told::default());
    world.log.push(format!("seed {seed}, {setup:?}"));
    for _ in 0..world.dice.roll(12) {
        world.goes_on();
    }
    world.waits = Some(HERE);
    let cloud = world.copies.len() - 1;
    let together = world.copies[HERE].together.get(&cloud).copied();
    let plain = Known::new(together.filter(|_| setup.knows_together), []);
    // With one question nothing has to wait.
    let many = 2 + world.dice.roll(3);
    for _ in 0..20 {
        for _ in 0..4 {
            world.goes_on();
        }
        CLOCK.set(Some(world.now + world.copies[HERE].ahead));
        let sides = [HERE, cloud].map(|at| &world.copies[at].db);
        if compare(sides[0], sides[1], &plain).questions().len() >= many {
            break;
        }
    }
    let mut known = plain.clone();
    let mut said: BTreeMap<Thing, Said> = BTreeMap::new();
    let rounds = 1 + world.dice.roll(6);
    for round in 0..=rounds {
        for mac in 1..setup.macs {
            // Somebody else is asked the same, and can say something else.
            if round > 0 && world.dice.roll(3) == 0 {
                world.take_in(mac, HERE);
            }
            if world.dice.roll(3) > 0 {
                world.sync(mac);
            }
        }
        CLOCK.set(Some(world.now + world.copies[HERE].ahead));
        let [local, remote] = [HERE, cloud].map(|at| world.copies[at].db.clone());
        let sides = [&local, &remote];
        let report = compare(&local, &remote, &known);
        let in_full = hold_the_answers(
            sides,
            &known,
            side_by_side(&local, &remote, &known),
            |sides, _, _| sides.map(Database::clone),
        );
        assert!(
            report == in_full,
            "the small copies say something else, {:?} and {:?}\n{}",
            report.questions(),
            in_full.questions(),
            world.story()
        );
        world.log.push(format!(
            "round {round} at {}: {:?} {:?}",
            world.now,
            report.questions(),
            told_plan(&report.plan)
        ));
        if is_told {
            world.tell_versions(&local, &remote);
        }
        let page = Page {
            seed,
            sides,
            report: &report,
        };
        for (merged, side) in both_ways(sides, &report) {
            page.check((&merged, side), &said, &world);
        }
        WAITED[1].fetch_add(said.len() as u64, Relaxed);
        let without = compare(&local, &remote, &plain);
        let without = Page {
            report: &without,
            ..page
        };
        let merged = both_ways(sides, without.report);
        let would_be = said.iter().filter(|(thing, one)| {
            let broken = |merged| without.broken(merged, thing, one, &said);
            let mut merged = merged.iter();
            merged.any(|(merged, side)| broken((merged, *side)).is_some())
        });
        WAITED[2].fetch_add(would_be.count() as u64, Relaxed);
        page.forget_what_is_the_same(&mut said);
        let mut answers = Answers::default();
        let is_last = round == rounds;
        let left = world.dice.roll(report.questions().len().max(1));
        for (at, question) in report.questions().iter().enumerate() {
            if is_last || at != left && world.dice.roll(2) == 0 {
                let side = [Side::Local, Side::Remote][world.dice.roll(2)];
                answers.give(question.thing.clone(), side);
                page.note(question, side, &mut said);
                world
                    .log
                    .push(format!("  {side:?} for {:?}", question.thing));
            }
        }
        if answers.count() == report.questions().len() {
            // All of them go into the vault.
            let merged = apply(&local, &remote, &answers, &report).expect("the merge");
            let nobody_asked = ConflictReport::default();
            let answered = Page {
                report: &nobody_asked,
                ..page
            };
            // Nobody is asked any more, so the side says nothing.
            answered.check((&merged, Side::Local), &said, &world);
            world.nobody_deletes_what_was_to_stay(&merged, &said);
            return;
        }
        WAITED[0].fetch_add(answers.count() as u64, Relaxed);
        known.keep(&report, &answers);
        if world.dice.roll(3) > 0 {
            for _ in 0..1 + world.dice.roll(6) {
                if world.dice.roll(2) == 0 {
                    world.meddle(&said);
                } else {
                    world.goes_on();
                }
            }
        }
    }
}

#[test]
fn no_answer_that_waits_is_overruled() {
    if let Some(seed) = number("FERRISPASS_RANDOM_SEED") {
        return tell(seed, true);
    }
    let cases = number("FERRISPASS_RANDOM_CASES").unwrap_or(USUAL);
    let from = number("FERRISPASS_RANDOM_FROM").unwrap_or(0);
    let is_usual = from == 0 && cases == USUAL;
    let every: Vec<u64> = (from..from + cases).collect();
    let failed = failing(&every, |seed| tell(seed, false));
    let [waited, looked, again] = WAITED.each_ref().map(|count| count.load(Relaxed));
    eprintln!("{waited} answers waited, {looked} looks at one, {again} would have been overruled");
    let equal = EQUAL.map(|(why, usual, many)| {
        let cases = CASES[why as usize].lock().expect("nobody panicked");
        let few: Vec<&u64> = cases.iter().take(40).collect();
        eprintln!("{} times {why:?}: {few:?}", cases.len());
        (why, cases.len(), usual, many)
    });
    assert_eq!(
        failed,
        Vec::<u64>::new(),
        "FERRISPASS_RANDOM_SEED tells what happened in one of them"
    );
    for (why, count, usual, many) in equal {
        let more = if is_usual {
            0
        } else {
            many * cases as usize / 14_000
        };
        let most = usual + more;
        assert!(count <= most, "{count} times {why:?}");
        assert!(!is_usual || count > 0, "no story shows {why:?}");
    }
}
