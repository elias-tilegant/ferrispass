//! Two people who may write and one who may only read, in any order: changes on
//! all Macs, a permission that comes and goes, locks and unlocks in between.
//!
//! After every step each Mac still has what was changed on it, and the reader has
//! sent no more than somebody has caused. In the end all of them come to rest.

use super::*;

/// Numbers that look random and are the same in every run.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn roll(&mut self, sides: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }
}

/// How many entries there are at the start, and as many folders. Each is changed
/// once at most, by one Mac: two changes in one second are a question, and that is
/// not what this is about.
const THINGS: usize = 30;

/// What a Mac has done, and has to have from then on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    Added(usize),
    Edited(usize),
    Moved(usize),
    Trashed(usize),
    Renamed(usize),
}

impl Change {
    fn is_in(self, db: &Database) -> bool {
        let entry = |number: usize| {
            let id = entry_called(db, &format!("Entry {number:02}"));
            db.entry(id).unwrap()
        };
        match self {
            Self::Added(number) => titles(db).contains(&format!("New {number}")),
            Self::Edited(number) => entry(number).get(fields::USERNAME) == Some("edited"),
            Self::Moved(number) => entry(number).parent().name == "Folder 00",
            Self::Trashed(number) => {
                Some(entry(number).parent().id().uuid()) == db.meta.recyclebin_uuid
            }
            Self::Renamed(number) => {
                let id = folder_called(db, &format!("Folder {number:02}"));
                db.group(id).unwrap().name.ends_with("renamed")
            }
        }
    }
}

const THE_READER: usize = 0;

struct Story {
    all: All,
    writers: [Mac; 2],
    /// What each of them has changed, the reader first.
    changes: [Vec<Change>; 3],
    dice: Dice,
    steps: Vec<String>,
    /// The things nobody has changed yet.
    untouched: Vec<usize>,
    /// How often somebody has caused an upload at the reader since one went out.
    causes: usize,
}

impl Story {
    fn new(seed: usize, cx: &mut TestAppContext) -> Self {
        let all = All::new(THINGS, cx);
        let mut dice = Dice(seed as u64);
        all.onedrive.asks_who_first.set(dice.roll(2) == 0);
        Self {
            writers: [WRITER, OTHER].map(|who| all.another(who, cx)),
            all,
            changes: Default::default(),
            dice,
            steps: vec![format!("seed {seed}")],
            untouched: (1..THINGS).collect(),
            causes: 0,
        }
    }

    fn mac(&self, person: usize) -> &Mac {
        match person {
            THE_READER => &self.all.reader,
            writer => &self.writers[writer - 1],
        }
    }

    fn change(&mut self, person: usize, cx: &mut TestAppContext) -> Option<Change> {
        let kind = self.dice.roll(5);
        if kind == 0 || self.untouched.is_empty() {
            let number = self.changes.iter().map(Vec::len).sum();
            self.mac(person).add(&format!("New {number}"), cx);
            return Some(Change::Added(number));
        }
        let number = self.dice.roll(self.untouched.len());
        let number = self.untouched.swap_remove(number);
        let title = format!("Entry {number:02}");
        let mac = self.mac(person);
        // What nobody has changed is on every Mac.
        let (entry, there, folder) = mac.database(cx, |db| {
            let folder = folder_called(db, &format!("Folder {number:02}"));
            let there = folder_called(db, "Folder 00");
            let entry = entry_called(db, &title);
            (entry.to_string(), there.to_string(), folder.to_string())
        });
        Some(match kind {
            1 => {
                mac.edit(&title, "edited", cx);
                Change::Edited(number)
            }
            2 => {
                mac.act(cx, |state, cx| {
                    state.move_entry(&entry, &there, cx).unwrap()
                });
                Change::Moved(number)
            }
            3 => {
                mac.act(cx, |state, cx| state.delete_entry(&entry, cx).unwrap());
                Change::Trashed(number)
            }
            _ => {
                let name = format!("Folder {number:02}, renamed");
                mac.act(cx, |state, cx| {
                    state.rename_group(&folder, &name, cx).unwrap();
                });
                Change::Renamed(number)
            }
        })
    }

    fn step(&mut self, cx: &mut TestAppContext) {
        let person = self.dice.roll(3);
        let is_reader = person == THE_READER;
        let what = self.dice.roll(12);
        self.steps.push(format!("{person} does {what}"));
        let onedrive = self.all.onedrive.clone();
        if !self.mac(person).is_open(cx) {
            self.mac(person).unlock(cx);
            self.causes += usize::from(is_reader);
        }
        // Then the next step comes while this one is still on its way.
        let hurries = what < 8 && self.dice.roll(3) == 0;
        self.mac(person).hurries.set(hurries);
        match what {
            0..4 => {
                self.causes += usize::from(is_reader);
                if let Some(change) = self.change(person, cx) {
                    self.steps.push(format!("  {change:?}"));
                    self.changes[person].push(change);
                }
            }
            4..7 => self.mac(person).interval(cx),
            7 => {
                self.causes += usize::from(is_reader);
                self.mac(person).sync_now(cx);
            }
            8 => self.mac(person).lock(cx),
            9 => {
                let folder = format!("Folder {:02}", self.dice.roll(THINGS));
                self.mac(person).toggle(&folder, cx);
            }
            10 => onedrive.may_write.set(!onedrive.may_write.get()),
            _ => {
                // Not even reading is allowed for a while. When it is again, the
                // new permission can be another one.
                cx.run_until_parked();
                self.check(cx);
                onedrive.may_read.set(false);
                if self.all.reader.is_open(cx) {
                    self.all.reader.interval(cx);
                    self.check(cx);
                    self.causes += 1;
                }
                onedrive.may_read.set(true);
            }
        }
        self.mac(person).hurries.set(false);
        if hurries {
            self.steps.push("  and does not wait".into());
        } else {
            self.check(cx);
        }
    }

    /// Nothing is lost, and nothing was sent that nobody has caused.
    fn check(&mut self, cx: &TestAppContext) {
        let done = self.all.onedrive.done();
        let count = |what| done.iter().filter(|done| **done == what).count();
        let refused = count(Done::Refused);
        let sent = refused + count(Done::Uploaded) + count(Done::Overtaken);
        let story = || self.steps.join("\n");
        assert!(sent == 0 || self.causes > 0, "{done:?}\n{}", story());
        assert!(refused <= self.causes, "{done:?}\n{}", story());
        for person in 0..3 {
            let mac = self.mac(person);
            if mac.is_open(cx) {
                let is_lost = |change: &&Change| !mac.database(cx, |db| change.is_in(db));
                let lost = self.changes[person].iter().find(is_lost);
                assert_eq!(lost, None, "{person}\n{}", story());
            }
        }
        if sent > 0 {
            self.causes = 0;
        }
    }

    /// Everybody looks often enough, and nobody changes anything.
    fn come_to_rest(&mut self, may_write: bool, cx: &mut TestAppContext) {
        cx.run_until_parked();
        self.check(cx);
        self.steps.push(format!("the end, may write: {may_write}"));
        self.all.onedrive.may_write.set(may_write);
        for person in 0..3 {
            if !self.mac(person).is_open(cx) {
                self.mac(person).unlock(cx);
            }
        }
        self.causes += 1;
        self.mac(THE_READER).sync_now(cx);
        self.check(cx);
        for _ in 0..3 {
            for person in 0..3 {
                self.mac(person).interval(cx);
            }
        }
        let version = self.all.onedrive.version.get();
        for person in 0..3 {
            self.mac(person).interval(cx);
        }
        for person in 0..3 {
            let stage = self.mac(person).page(cx);
            self.steps.push(format!("{person}: {stage:?}"));
        }
        let story = self.steps.join("\n");
        assert_eq!(version, self.all.onedrive.version.get(), "{story}");

        let there = self.all.there(outline);
        for person in 0..3 {
            let has_all = person != THE_READER || may_write;
            let mac = self.mac(person);
            let missing = |changes: &[Change]| {
                mac.database(cx, |db| changes.iter().find(|it| !it.is_in(db)).copied())
            };
            for (whose, changes) in self.changes.iter().enumerate() {
                if whose != THE_READER || whose == person || may_write {
                    assert_eq!(missing(changes), None, "{whose} on {person}\n{story}");
                }
            }
            let here = mac.database(cx, outline);
            let mine = &self.changes[THE_READER];
            let is_there = |db: &Database| mine.iter().all(|change| change.is_in(db));
            if has_all || self.all.there(is_there) {
                assert!(here == there, "{person} has something else\n{story}");
                assert!(mac.is_up_to_date(cx), "{person}\n{story}");
            } else {
                assert!(mac.keeps_something(cx), "{person}\n{story}");
            }
        }
    }
}

#[gpui::test]
fn nothing_is_lost_and_nothing_goes_up_in_a_loop(cx: &mut TestAppContext) {
    at_home!("nothing_is_lost_and_nothing_goes_up_in_a_loop");
    for seed in 0..10 {
        let mut story = Story::new(seed, cx);
        for _ in 0..40 {
            story.step(cx);
        }
        story.come_to_rest(seed % 2 == 0, cx);
        for person in 0..3 {
            end(story.mac(person));
        }
    }
}
