//! Answers that wait here, because another question is still open.
//!
//! The vault does not have them yet, so nothing in the two copies says them.
//! One sentence holds all the same: such an answer is never overruled without a
//! question, except where both copies hold the same.
//!
//! What decides in this module knows nothing of them. [`hold_the_answers`]
//! looks at what has come out, and where that is not what somebody has said, it
//! is decided once more, as a question.

use std::collections::{BTreeMap, HashMap, HashSet};

use keepass::db::{Database, EntryId, EntryRef, GroupId, GroupRef};
use uuid::Uuid;

use super::common::told;
use super::decide::{Content, EntryPlan, Place, claimed_later, other_side};
use super::deleted::{Fate, is_in_trash};
use super::parts::{Part, differing, parts};
use super::question::{Answers, Known, Question, Thing};
use super::{ConflictReport, Contents, Side, SideBySide, side_by_side};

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
        let stays = Some(deletion.on != side);
        (waiting.stays, waiting.with) = (stays, None);
        let mut gone = report.plan.gone.iter();
        let gone = gone.find(|gone| gone.is_asked() && gone.thing() == *thing);
        for (item, _) in gone.into_iter().flat_map(|gone| &gone.along) {
            let waiting = self.waiting.entry(item.thing()).or_default();
            (waiting.stays, waiting.with) = (stays, Some(thing.clone()));
        }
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
            } else if waiting.with.as_ref() == Some(about) {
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

/// What comes out if not one answer that waits is overruled without a question.
pub(super) fn hold_the_answers(
    sides: [&Database; 2],
    known: &Known,
    (mut report, mut entries): SideBySide,
) -> ConflictReport {
    let mut known = known.clone();
    loop {
        let (found, left) = Outcome::new(sides, &known, &report, &entries).look();
        if !known.hold_against(found) {
            report.plan.goes_by_answers = !known.against.is_empty();
            report.plan.waiting = left;
            return report;
        }
        (report, entries) = side_by_side(sides[0], sides[1], &known);
    }
}

/// What comes out, as far as nobody is asked about it.
struct Outcome<'a> {
    sides: [&'a Database; 2],
    known: &'a Known,
    folders: [HashMap<Uuid, GroupId>; 2],
    entries: &'a HashMap<EntryId, EntryPlan>,
    /// Folders in two places that do not simply go by their time.
    winners: HashMap<Uuid, Side>,
    fates: HashMap<Uuid, Fate>,
    /// Where somebody is asked which folder it is in, and whether it goes.
    asked_places: HashSet<&'a Thing>,
    asked_to_go: HashSet<Uuid>,
}

impl<'a> Outcome<'a> {
    fn new(
        sides: [&'a Database; 2],
        known: &'a Known,
        report: &'a ConflictReport,
        entries: &'a HashMap<EntryId, EntryPlan>,
    ) -> Self {
        let folders = sides.map(|db| {
            let every = db.iter_all_groups().map(|folder| folder.id());
            every.map(|id| (id.uuid(), id)).collect()
        });
        let winners = report.plan.folders.iter();
        let gone = || report.plan.gone.iter();
        let asked = gone().filter(|gone| gone.is_asked());
        let questions = report.questions().iter();
        let places = questions.filter(|question| question.place.is_some());
        Self {
            sides,
            known,
            folders,
            entries,
            winners: winners
                .map(|folder| (folder.id.uuid(), folder.winner))
                .collect(),
            fates: gone().map(|gone| (gone.item.uuid(), gone.fate)).collect(),
            asked_places: places.map(|question| &question.thing).collect(),
            asked_to_go: asked
                .flat_map(|gone| gone.items().map(|(item, _)| item.uuid()))
                .collect(),
        }
    }

    /// What would come out against an answer, although nobody is asked about it
    /// once more. That can be about a folder above. And what is left of the
    /// answers: where both sides hold the same by now, they have nothing to say
    /// any more.
    fn look(&self) -> (Vec<(Thing, Against)>, HashMap<Thing, Waiting>) {
        let mut contents = <[Contents; 2]>::default();
        let (mut found, mut left) = (Vec::new(), HashMap::new());
        for (thing, waiting) in &self.known.waiting {
            let waiting = self.left_of(thing, waiting, &mut contents);
            let itself = Against {
                parts: self.parts_against(thing, &waiting),
                place: false,
                deletion: self.is_deletion_against(thing, &waiting),
            };
            found.push((thing.clone(), itself));
            if let Some(about) = self.place_against(thing, &waiting) {
                let against = Against {
                    place: true,
                    ..Against::default()
                };
                found.push((about, against));
            }
            if waiting.says_something() {
                left.insert(thing.clone(), waiting);
            }
        }
        found.retain(|(_, against)| *against != Against::default());
        (found, left)
    }

    fn left_of(&self, thing: &Thing, waiting: &Waiting, contents: &mut [Contents; 2]) -> Waiting {
        let mut left = waiting.clone();
        let [here, there] = self.parents(thing);
        let (Some(here), Some(there)) = (here, there) else {
            return left;
        };
        if here == there {
            left.place = None;
            let is_away = |side: usize| is_in_trash(self.sides[side], here);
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
            let [here, there] = contents;
            let differing = differing(&parts(&ours, here), &parts(&theirs, there));
            let differing: Vec<_> = differing.into_iter().map(|part| part.owned()).collect();
            left.parts.retain(|part, _| differing.contains(part));
        }
        left
    }

    fn entry(&self, side: usize, id: Uuid) -> Option<EntryRef<'a>> {
        self.sides[side].entry(EntryId::from_uuid(id))
    }

    fn folder(&self, side: usize, id: Uuid) -> Option<GroupRef<'a>> {
        self.sides[side].group(*self.folders[side].get(&id)?)
    }

    /// The folder it is in, on each side that has it.
    fn parents(&self, thing: &Thing) -> [Option<GroupId>; 2] {
        [0, 1].map(|side| match thing {
            Thing::Entry(id) => Some(self.entry(side, *id)?.parent().id()),
            Thing::Folder(id) => Some(self.folder(side, *id)?.parent()?.id()),
            Thing::Setting(_) => None,
        })
    }

    /// The side that has it where it is going to be, if it is in two folders.
    /// Nothing, if somebody is asked about that.
    fn winner(&self, thing: &Thing) -> Option<Side> {
        if self.asked_places.contains(thing) {
            return None;
        }
        let (settled, times) = match thing {
            Thing::Entry(id) => {
                let plan = self.entries.get(&EntryId::from_uuid(*id));
                let settled = plan.and_then(|plan| match plan.place {
                    Some(Place::Settled { winner, .. }) => Some(winner),
                    _ => None,
                });
                let moved = |side| self.entry(side, *id)?.times.location_changed;
                (settled, [0, 1].map(moved))
            }
            Thing::Folder(id) => {
                let moved = |side| self.folder(side, *id)?.times.location_changed;
                (self.winners.get(id).copied(), [0, 1].map(moved))
            }
            Thing::Setting(_) => return None,
        };
        settled.or_else(|| claimed_later(times.map(told)))
    }

    fn is_trash(&self, folder: GroupId) -> bool {
        let mut bins = self.sides.iter().filter_map(|db| db.recycle_bin());
        bins.any(|bin| bin.id() == folder)
    }

    /// Whether it is in the trash afterwards, and what has decided that: the
    /// last one on the way up that is in two folders. Nothing, if somebody is
    /// asked about one of them.
    fn is_thrown_away(&self, thing: &Thing) -> Option<(bool, Option<Thing>)> {
        let (mut at, mut by) = (thing.clone(), None);
        let mut seen = HashSet::new();
        loop {
            let above = match self.parents(&at) {
                [Some(here), Some(there)] if here != there => {
                    let winner = self.winner(&at)?;
                    by = Some(at);
                    match winner {
                        Side::Local => here,
                        Side::Remote => there,
                    }
                }
                [Some(above), _] | [None, Some(above)] => above,
                [None, None] => return Some((false, by)),
            };
            if self.is_trash(above) {
                return Some((true, by));
            }
            // Two folders, each of them put into the other one.
            if !seen.insert(above) {
                return None;
            }
            at = Thing::Folder(above.uuid());
        }
    }

    /// Whether it goes for good although somebody wants to have it, or stays
    /// although it was to go.
    fn is_deletion_against(&self, thing: &Thing, waiting: &Waiting) -> bool {
        let side = match self.parents(thing) {
            [Some(_), None] => Side::Local,
            [None, Some(_)] => Side::Remote,
            _ => return false,
        };
        let (Thing::Entry(id) | Thing::Folder(id)) = thing else {
            return false;
        };
        if self.asked_to_go.contains(id) {
            return false;
        }
        let stays = matches!(self.fates.get(id), Some(Fate::Kept | Fate::Stays));
        if stays {
            // Also if somebody is asked about the folder it is in.
            let can_be_live = || self.is_thrown_away(thing).is_none_or(|(is_it, _)| !is_it);
            waiting.goes() && can_be_live()
        } else {
            waiting.wants(side)
        }
    }

    /// What has to be asked about, if somebody has said that it is somewhere
    /// else than it is going to be. That can be a folder above it.
    fn place_against(&self, thing: &Thing, waiting: &Waiting) -> Option<Thing> {
        let parents = self.parents(thing);
        let is_in_two = matches!(parents, [Some(here), Some(there)] if here != there);
        if let Some(taken) = waiting.place
            && self.winner(thing) == Some(other_side(taken))
        {
            return Some(thing.clone());
        }
        if !waiting.stays? {
            let is_kept = is_in_two && !self.is_thrown_away(thing)?.0;
            return is_kept.then(|| thing.clone());
        }
        let mut both = parents.iter().zip(self.sides);
        let is_live = both.any(|(above, db)| above.is_some_and(|above| !is_in_trash(db, above)));
        let (is_thrown_away, by) = self.is_thrown_away(thing).filter(|_| is_live)?;
        by.filter(|_| is_thrown_away)
    }

    /// What comes from the side somebody has not taken.
    fn parts_against(&self, thing: &Thing, waiting: &Waiting) -> BTreeMap<Part<String>, Side> {
        let Thing::Entry(id) = thing else {
            return BTreeMap::new();
        };
        let plan = self.entries.get(&EntryId::from_uuid(*id));
        let content = plan.and_then(|plan| plan.content.as_ref());
        let is_other = |(part, taken): &(&Part<String>, &Side)| {
            let from = match content {
                Some(Content::ByTime(winner)) => Some(*winner),
                Some(Content::Settled { mix, .. } | Content::Asked { mix, .. }) => {
                    mix.picks.get(*part).copied()
                }
                Some(Content::Align { .. }) | None => None,
            };
            from == Some(other_side(**taken))
        };
        let against = waiting.parts.iter().filter(is_other);
        against.map(|(part, side)| (part.clone(), *side)).collect()
    }
}
