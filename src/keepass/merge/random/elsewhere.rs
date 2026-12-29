//! Stories in which another program has the file as well, such as KeePassXC on
//! a Mac without a connection. It changes the file, says nowhere what it knew,
//! and puts it in place of the one in the cloud. By then the Macs can have been
//! the same as the cloud for a long time, and what it has done is older than
//! that.

use super::*;

pub(super) static RARE: [Mutex<BTreeSet<u64>>; RARE_ONES.len()] =
    [const { Mutex::new(BTreeSet::new()) }; RARE_ONES.len()];

/// How many stories there are, and in how many somebody was asked.
pub(super) static STORIES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// In place of a copy, for what happened in the other program.
const ELSEWHERE: usize = usize::MAX;

impl World {
    /// It takes the file, changes something in it, or puts it back.
    pub(super) fn go_on_elsewhere(&mut self) {
        let cloud = self.copies.len() - 1;
        let what = self.dice.roll(10);
        if self.elsewhere.is_none() {
            self.log.push("another program takes the file".into());
            self.elsewhere = Some(self.copies[cloud].clone());
            return;
        }
        if what < 3 {
            return self.put_back_what_is_elsewhere();
        }
        let number = self.events.len();
        self.swap_with_what_is_elsewhere();
        self.change_elsewhere(cloud, what);
        self.swap_with_what_is_elsewhere();
        for event in &mut self.events[number..] {
            event.by = ELSEWHERE;
        }
    }

    /// Another program does not say what a deletion knew. The later of the two
    /// counts then, and this is the later one.
    pub(super) fn goes_by_time(&self, deletion: &Event, change: usize) -> bool {
        deletion.by == ELSEWHERE && self.events[change].at <= deletion.at
    }

    pub(super) fn put_back_what_is_elsewhere(&mut self) {
        if let Some(copy) = self.elsewhere.take() {
            self.log.push("another program puts its file back".into());
            *self.copies.last_mut().expect("the cloud") = copy;
            let every: BTreeSet<usize> = (0..self.copies.len()).collect();
            for copy in &mut self.copies {
                copy.are_replaced.clone_from(&every);
            }
        }
    }

    fn swap_with_what_is_elsewhere(&mut self) {
        let cloud = self.copies.last_mut().expect("the cloud");
        let copy = self.elsewhere.as_mut().expect("it has the file");
        std::mem::swap(cloud, copy);
    }

    fn change_elsewhere(&mut self, copy: usize, what: usize) {
        let number = self.number();
        let db = &self.copies[copy].db;
        let (root, bin) = (db.root().id(), db.recycle_bin().expect("a trash").id());
        let markers = db.meta.custom_data.clone();
        let live = self.entries(copy, false);
        let thrown = self.entries(copy, true);
        self.log.push("in another program:".into());
        match what {
            3 | 4 => {
                if let Some(id) = self.dice.one_of(&live) {
                    let field = FIELDS[self.dice.roll(3)];
                    self.set(copy, id, field, format!("secret {number}"), true);
                }
            }
            5 => {
                let folders = self.folders(copy, false);
                if let (Some(id), Some(to)) = (self.dice.one_of(&live), self.dice.one_of(&folders))
                {
                    self.relocate(copy, id, to, None);
                    self.log.push(format!("moves {id:?}"));
                }
            }
            6 => {
                if let Some(id) = self.dice.one_of(&live) {
                    self.relocate(copy, id, bin, None);
                    self.log.push(format!("throws away {id:?}"));
                }
            }
            7 => {
                if let Some(id) = self.dice.one_of(&thrown) {
                    self.relocate(copy, id, root, None);
                    self.happened(copy, id, Happened::Restored);
                }
            }
            _ => {
                if let Some(id) = self.dice.one_of(&[live, thrown].concat()) {
                    self.delete_for_good(copy, id, false);
                }
            }
        }
        // It does not write down what a deletion knew.
        self.copies[copy].db.meta.custom_data = markers;
    }
}

/// How often each kind comes up in the first 14,000 stories. The others never do.
const MANY: [(Rare, u64); 15] = [
    (Rare::WrongClock, 10),
    (Rare::AskedByWrongClock, 41),
    (Rare::LostInOneSecond, 7),
    // 2 as long as nobody looked at what lay in the trash when it went. In 12051
    // it did: a tag on the Mac that deletes the entry, and a PIN in the other
    // program in the same second.
    (Rare::GoneInOneSecond, 3),
    (Rare::NewTime, 85),
    (Rare::BroughtBack, 14),
    (Rare::OneSecond, 31),
    (Rare::InBetween, 23),
    (Rare::AskedAsItSaid, 84),
    (Rare::AskedLater, 114),
    (Rare::NeverAtRest, 8),
    // 938 while a deletion did not tell a move from a change of the same second.
    // In 4681 a password went without a word by that. Now somebody is asked, the
    // entry stays, and later in the story a note of it goes by its time. 939
    // while a deletion took a password along that it had never heard of. In 8697
    // the entry stays for that, with the same end. In 11564 another one stays,
    // and the story goes on in another way.
    (Rare::NoteByTime, 941),
    (Rare::InTheTrash, 877),
    (Rare::PushedOut, 2),
    // Each of them loses a password, and the vault keeps two versions at most.
    (Rare::ByAnotherFile, 10),
];

/// Stories in which something is out of order, and none of the kinds says why.
/// Nothing is lost in them. 4444 asks about a deletion again, 6947 about a
/// password that did not have to be asked about, and 13450 has the older one of
/// two notes on top.
const KNOWN: [u64; 3] = [4444, 6947, 13450];

fn run(seed: u64, is_told: bool) {
    let mut dice = Dice::new(seed);
    let setup = Setup {
        macs: 1 + dice.roll(2),
        limit: [-1, -1, -1, -1, 10, 2, 1, 0][dice.roll(8)],
        clocks: [Clocks::Right, Clocks::Near, Clocks::Near, Clocks::ADayAhead][dice.roll(4)],
        knows_together: dice.roll(4) > 0,
        has_a_cloud: true,
        with_another_program: true,
        with_0_9_5: false,
        brings_back: false,
        invents: false,
        reads_files: seed.is_multiple_of(3),
    };
    tell(seed, setup, dice, is_told);
}

#[test]
fn nothing_is_lost_to_a_program_that_puts_its_own_file_there() {
    if let Some(seed) = number("FERRISPASS_RANDOM_SEED") {
        return run(seed, true);
    }
    let cases = number("FERRISPASS_RANDOM_CASES").unwrap_or(200);
    let from = number("FERRISPASS_RANDOM_FROM").unwrap_or(0);
    let every: Vec<u64> = (from..from + cases).collect();
    let failed = failing(&every, |seed| run(seed, false));
    let [stories, asking] = STORIES.each_ref().map(|count| count.load(Relaxed));
    eprintln!("{asking} of {stories} stories ask");
    let rare = RARE_ONES.map(|(why, ..)| {
        let stories = RARE[why as usize].lock().expect("nobody panicked");
        eprintln!("{} times {why:?}: {stories:?}", stories.len());
        (why, stories.len() as u64)
    });
    let known = KNOWN.into_iter().filter(|seed| every.contains(seed));
    assert_eq!(failed, known.collect::<Vec<_>>());
    for (why, count) in rare {
        let many = MANY.into_iter().find(|it| it.0 == why);
        let most = many.map_or(0, |(_, many)| 1 + many * cases / 14_000);
        assert!(count <= most, "{count} times {why:?}");
    }
}
