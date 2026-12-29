//! Answers that wait here, because another question is still open.
//!
//! The vault does not have them yet, so nothing in the two copies says them.
//! One sentence holds all the same: such an answer is never overruled without a
//! question, except where both copies hold the same.
//!
//! What decides in this module knows nothing of them. [`hold_the_answers`] puts
//! the two copies together and looks at what has come out. Where that is not
//! what somebody has said, it is decided once more, as a question.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDateTime;
use keepass::db::{Database, EntryId, EntryRef, GroupId, GroupRef};
use uuid::Uuid;

use super::decide::other_side;
use super::deleted::{Fate, Gone, is_in_trash};
use super::parts::{Part, differing, parts};
use super::question::{Answers, Known, Question, Thing};
use super::{ConflictReport, Contents, Side, apply, side_by_side};

/// What somebody has said about one thing. A later question can be about
/// something else of it, and what was said before still counts then.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Waiting {
    /// Of an entry: the side each of these comes from.
    parts: BTreeMap<Part<String>, Side>,
    /// The side that has it in the right folder.
    place: Option<Side>,
    /// Whether what one side has deleted stays.
    stays: Option<bool>,
    /// When that was.
    deleted: Option<NaiveDateTime>,
    /// The folder somebody was asked about, if it goes or stays with that one.
    /// Only to take that answer back.
    with: Option<Thing>,
}

/// What would come out about one thing against an answer, so it is not settled
/// without a question.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Against {
    /// With the side somebody has taken. Nobody is asked in the trash, and
    /// there it comes from that one.
    pub parts: BTreeMap<Part<String>, Side>,
    pub place: bool,
    pub deletion: bool,
}

impl Known {
    /// Hold on to the `answers` for what is asked now, and to what is left of
    /// the earlier ones.
    pub(super) fn keep_the_answers(&mut self, report: &ConflictReport, answers: &Answers) {
        self.waiting.clone_from(&report.plan.waiting);
        for question in report.questions() {
            if let Some(side) = answers.of(&question.thing) {
                self.keep_the_answer(report, question, side);
            }
        }
    }

    fn keep_the_answer(&mut self, report: &ConflictReport, question: &Question, side: Side) {
        let thing = &question.thing;
        let waiting = self.waiting.entry(thing.clone()).or_default();
        let parts = question.parts.iter().cloned();
        waiting.parts.extend(parts.map(|part| (part, side)));
        if question.place.is_some() {
            waiting.place = Some(side);
            // It says where it is, so it does not go. And it can be the trash.
            waiting.stays = None;
        }
        let Some(deletion) = question.deleted else {
            return;
        };
        let mut gone = report.plan.gone.iter();
        let gone = gone.find(|gone| gone.is_asked() && gone.thing() == *thing);
        for (item, at) in gone.into_iter().flat_map(Gone::items) {
            let about = item.thing();
            let with = (about != *thing).then(|| thing.clone());
            let waiting = self.waiting.entry(about).or_default();
            waiting.stays = Some(deletion.on != side);
            waiting.deleted = Some(at);
            waiting.with = with;
        }
    }

    /// When something was deleted that somebody has let go, if the other copy
    /// does not say so any more and it would stay.
    pub(super) fn let_go_at(&self, thing: &Thing) -> Option<NaiveDateTime> {
        self.against.get(thing).filter(|against| against.deletion)?;
        let waiting = self.waiting.get(thing).filter(|waiting| waiting.goes())?;
        waiting.deleted
    }

    pub(super) fn is_place_overruled(&self, thing: &Thing) -> bool {
        self.against.get(thing).is_some_and(|against| against.place)
    }

    /// Returns whether there is anything new in it.
    fn hold_against(&mut self, found: Vec<(Thing, Against)>) -> bool {
        let mut is_new = false;
        for (about, against) in found {
            let held = self.against.entry(about).or_default();
            let before = held.clone();
            held.parts.extend(against.parts);
            held.place |= against.place;
            held.deletion |= against.deletion;
            is_new |= *held != before;
        }
        is_new
    }
}

impl ConflictReport {
    /// Somebody has taken the answer about this back, so nothing is left of it.
    pub fn forget_the_answer(&mut self, about: &Thing) {
        let mut questions = self.questions.iter();
        let Some(question) = questions.find(|question| question.thing == *about) else {
            return;
        };
        self.plan.waiting.retain(|thing, waiting| {
            if thing == about {
                for part in &question.parts {
                    waiting.parts.remove(part);
                }
                if question.place.is_some() {
                    waiting.place = None;
                }
                if question.deleted.is_some() {
                    waiting.stays = None;
                }
            } else if question.deleted.is_some() && waiting.with.as_ref() == Some(about) {
                waiting.stays = None;
            }
            waiting.says_something()
        });
    }
}

impl Waiting {
    fn says_something(&self) -> bool {
        !self.parts.is_empty() || self.place.is_some() || self.stays.is_some()
    }

    pub(super) fn goes(&self) -> bool {
        self.stays == Some(false)
    }

    /// Whether somebody wants to have what this side has.
    fn wants(&self, side: Side) -> bool {
        let mut sides = self.parts.values().chain(&self.place);
        self.stays.unwrap_or_else(|| sides.any(|it| *it == side))
    }
}

/// What is put together only to see what comes out:
/// [`copies`](super::trial::copies), or in a test all of it.
pub(super) type Trial =
    fn([&Database; 2], &ConflictReport, &HashMap<Thing, Waiting>) -> [Database; 2];

/// What comes out if not one answer that waits is overruled without a question.
pub(super) fn hold_the_answers(
    sides: [&Database; 2],
    known: &Known,
    mut report: ConflictReport,
    trial: Trial,
) -> ConflictReport {
    let mut known = known.clone();
    loop {
        // Two copies that cannot be put together are not, whatever is asked.
        let Some(outcome) = Outcome::new(trial(sides, &report, &known.waiting), &report) else {
            report.plan.waiting = known.waiting;
            return report;
        };
        let (found, left) = outcome.look(&known.waiting);
        if !known.hold_against(found) {
            report.plan.goes_by_answers = !known.against.is_empty();
            report.plan.waiting = left;
            return report;
        }
        report = side_by_side(sides[0], sides[1], &known);
    }
}

const MERGED: usize = 2;

/// The two copies, and what comes out of them if everything stays that somebody
/// is asked about. All the rest does not depend on the answers. None of the
/// three has to be complete, see [`Trial`].
struct Outcome<'a> {
    sides: [Database; 2],
    merged: Database,
    folders: [HashMap<Uuid, GroupId>; 3],
    questions: HashMap<&'a Thing, &'a Question>,
    /// Also what goes with a folder.
    asked_to_go: HashSet<Uuid>,
    /// What was deleted and stays, with a word about it in the vault.
    stays: HashSet<Uuid>,
}

/// Where something can be afterwards, whatever somebody answers.
#[derive(Default)]
struct Ends {
    /// Outside of the trash.
    is_live: bool,
    /// What has to be asked about, so that it does not get into the trash
    /// without a question. Whoever is asked about one of these sees that the
    /// thing is in it, or it is the thing itself.
    thrown_away_by: Vec<Thing>,
}

impl<'a> Outcome<'a> {
    fn new(sides: [Database; 2], report: &'a ConflictReport) -> Option<Self> {
        let mut answers = Answers::default();
        for question in report.questions() {
            let deleted = question.deleted.as_ref();
            let side = deleted.map_or(Side::Local, |deletion| other_side(deletion.on));
            answers.give(question.thing.clone(), side);
        }
        let merged = apply(&sides[0], &sides[1], &answers, report).ok()?;
        let folders = [&sides[0], &sides[1], &merged].map(|db| {
            let every = db.iter_all_groups().map(|folder| folder.id());
            every.map(|id| (id.uuid(), id)).collect()
        });
        let questions = report.questions().iter();
        let gone = || report.plan.gone.iter();
        let asked = gone().filter(|gone| gone.is_asked());
        let stays = gone().filter(|gone| matches!(gone.fate, Fate::Kept | Fate::Stays));
        Some(Self {
            sides,
            merged,
            folders,
            questions: questions.map(|one| (&one.thing, one)).collect(),
            asked_to_go: asked
                .flat_map(|gone| gone.items().map(|(item, _)| item.uuid()))
                .collect(),
            stays: stays.map(|gone| gone.item.uuid()).collect(),
        })
    }

    /// What would come out against an answer, although nobody is asked about it
    /// once more. That can be about a folder above. And what is left of the
    /// answers: where both sides hold the same by now, they have nothing to say
    /// any more.
    fn look(
        &self,
        every: &HashMap<Thing, Waiting>,
    ) -> (Vec<(Thing, Against)>, HashMap<Thing, Waiting>) {
        let mut contents = <[Contents; 3]>::default();
        let (mut found, mut left) = (Vec::new(), HashMap::new());
        for (thing, waiting) in every {
            let waiting = self.left_of(thing, waiting, &mut contents);
            let itself = Against {
                parts: self.parts_against(thing, &waiting, &mut contents),
                place: false,
                deletion: self.is_deletion_against(thing, &waiting),
            };
            found.push((thing.clone(), itself));
            let places = self.places_against(thing, &waiting).into_iter();
            found.extend(places.map(|about| {
                let against = Against {
                    place: true,
                    ..Against::default()
                };
                (about, against)
            }));
            if waiting.says_something() {
                left.insert(thing.clone(), waiting);
            }
        }
        found.retain(|(_, against)| *against != Against::default());
        (found, left)
    }

    fn left_of(&self, thing: &Thing, waiting: &Waiting, contents: &mut [Contents; 3]) -> Waiting {
        let mut left = waiting.clone();
        let [here, there, _] = self.parents(thing);
        let (Some(here), Some(there)) = (here, there) else {
            return left;
        };
        if here == there {
            left.place = None;
            let is_away = |side: usize| is_in_trash(&self.sides[side], here);
            left.stays = left
                .stays
                .filter(|stays| *stays && is_away(0) != is_away(1));
        }
        if let Thing::Entry(id) = thing
            && let (false, Some(ours), Some(theirs)) = (
                left.parts.is_empty(),
                self.entry(0, *id),
                self.entry(1, *id),
            )
        {
            let [here, there, _] = contents;
            let differing = differing(&parts(&ours, here), &parts(&theirs, there));
            let differing: Vec<_> = differing.into_iter().map(|part| part.owned()).collect();
            left.parts.retain(|part, _| differing.contains(part));
        }
        left
    }

    /// Here, there, or in what comes out.
    fn db(&self, copy: usize) -> &Database {
        self.sides.get(copy).unwrap_or(&self.merged)
    }

    fn entry(&self, copy: usize, id: Uuid) -> Option<EntryRef<'_>> {
        self.db(copy).entry(EntryId::from_uuid(id))
    }

    fn folder(&self, copy: usize, id: Uuid) -> Option<GroupRef<'_>> {
        self.db(copy).group(*self.folders[copy].get(&id)?)
    }

    /// The folder it is in, in each copy that has it.
    fn parents(&self, thing: &Thing) -> [Option<GroupId>; 3] {
        [0, 1, MERGED].map(|copy| match thing {
            Thing::Entry(id) => Some(self.entry(copy, *id)?.parent().id()),
            Thing::Folder(id) => Some(self.folder(copy, *id)?.parent()?.id()),
            Thing::Setting(_) => None,
        })
    }

    fn is_asked_where(&self, thing: &Thing) -> bool {
        self.questions
            .get(thing)
            .is_some_and(|one| one.place.is_some())
    }

    fn is_trash(&self, folder: GroupId) -> bool {
        let mut bins = self.sides.iter().filter_map(|db| db.recycle_bin());
        bins.any(|bin| bin.id() == folder)
    }

    fn ends(&self, thing: &Thing) -> Ends {
        let mut ends = Ends::default();
        self.go_up(thing, None, &mut HashSet::new(), &mut ends);
        ends
    }

    /// `moved` is the first one on the way up that is in two folders, and that
    /// nobody is asked about.
    fn go_up(
        &self,
        thing: &Thing,
        moved: Option<&Thing>,
        seen: &mut HashSet<(GroupId, bool)>,
        ends: &mut Ends,
    ) {
        let [here, there, merged] = self.parents(thing);
        let is_in_two = matches!((here, there), (Some(here), Some(there)) if here != there);
        if self.is_asked_where(thing) {
            for (above, db) in [here, there].into_iter().zip(&self.sides) {
                match above {
                    // Whoever answers sees that, but not what is in it by now.
                    Some(above) if is_in_trash(db, above) => {
                        ends.thrown_away_by.extend(moved.cloned());
                    }
                    Some(above) => self.go_into(above, moved, seen, ends),
                    None => {}
                }
            }
        } else if let Some(above) = merged {
            let moved = moved.or(is_in_two.then_some(thing));
            self.go_into(above, moved, seen, ends);
        } else {
            // The top one, or it is gone.
            ends.is_live |= here.or(there).is_none();
        }
    }

    fn go_into(
        &self,
        above: GroupId,
        moved: Option<&Thing>,
        seen: &mut HashSet<(GroupId, bool)>,
        ends: &mut Ends,
    ) {
        if self.is_trash(above) {
            ends.thrown_away_by.extend(moved.cloned());
            return;
        }
        if self.asked_to_go.contains(&above.uuid()) {
            // It can get there with that one.
            ends.thrown_away_by.extend(moved.cloned());
        }
        // Once is enough, also if two folders were put into each other. But on
        // another way there something can have been moved.
        if seen.insert((above, moved.is_some())) {
            self.go_up(&Thing::Folder(above.uuid()), moved, seen, ends);
        }
    }

    /// Whether it goes for good although somebody wants to have it, or stays
    /// although it was to go.
    fn is_deletion_against(&self, thing: &Thing, waiting: &Waiting) -> bool {
        let (Thing::Entry(id) | Thing::Folder(id)) = thing else {
            return false;
        };
        let (side, other) = match self.parents(thing) {
            [Some(_), None, _] => (Side::Local, &self.sides[1]),
            [None, Some(_), _] => (Side::Remote, &self.sides[0]),
            _ => return false,
        };
        if self.asked_to_go.contains(id) {
            return false;
        }
        if waiting.goes() {
            // Also if somebody is asked about the folder it is in.
            return self.ends(thing).is_live;
        }
        // In the trash that has to be written down, or the next copy with this
        // deletion takes it away.
        let was_deleted = other.deleted_objects.contains_key(id);
        was_deleted && !self.stays.contains(id) && waiting.wants(side)
    }

    /// What has to be asked about, if somebody has said that it is somewhere
    /// else than it is going to be. That can be a folder above it.
    fn places_against(&self, thing: &Thing, waiting: &Waiting) -> Vec<Thing> {
        let [here, there, merged] = self.parents(thing);
        let is_settled =
            here.is_some() && there.is_some() && here != there && !self.is_asked_where(thing);
        let taken = waiting.place.map(|side| match side {
            Side::Local => here,
            Side::Remote => there,
        });
        if is_settled && taken.is_some_and(|taken| taken != merged) {
            return vec![thing.clone()];
        }
        match waiting.stays {
            Some(true) => {
                let mut both = [here, there].into_iter().zip(&self.sides);
                let is_live =
                    both.any(|(above, db)| above.is_some_and(|above| !is_in_trash(db, above)));
                let by = is_live.then(|| self.ends(thing).thrown_away_by);
                by.unwrap_or_default()
            }
            Some(false) => {
                let is_against = is_settled && self.ends(thing).is_live;
                is_against.then(|| thing.clone()).into_iter().collect()
            }
            None => Vec::new(),
        }
    }

    /// What comes from the side somebody has not taken.
    fn parts_against(
        &self,
        thing: &Thing,
        waiting: &Waiting,
        contents: &mut [Contents; 3],
    ) -> BTreeMap<Part<String>, Side> {
        let Thing::Entry(id) = thing else {
            return BTreeMap::new();
        };
        let copies = [0, 1, MERGED].map(|copy| self.entry(copy, *id));
        let (false, [Some(here), Some(there), Some(merged)]) = (waiting.parts.is_empty(), &copies)
        else {
            return BTreeMap::new();
        };
        let [ours, theirs, both] = contents;
        let merged = parts(merged, both);
        let other = [(here, ours), (there, theirs)].map(|(entry, contents)| {
            let differs = differing(&parts(entry, contents), &merged).into_iter();
            differs.map(|part| part.owned()).collect::<HashSet<_>>()
        });
        let asked = self.questions.get(thing).map(|question| &question.parts);
        let is_other = |(part, taken): &(&Part<String>, &Side)| {
            let [ours, theirs] = &other;
            let refused = match taken {
                Side::Local => theirs,
                Side::Remote => ours,
            };
            !refused.contains(*part) && !asked.is_some_and(|asked| asked.contains(*part))
        };
        let against = waiting.parts.iter().filter(is_other);
        against.map(|(part, side)| (part.clone(), *side)).collect()
    }
}
