//! What lay in the trash when it went. Nobody is asked there, so whatever it
//! held has to be something the deletion knew.

use super::*;

impl World {
    /// Whether somebody who has deleted this entry knew that value from another
    /// change: it was brought back, or two people have answered the same.
    pub(super) fn is_a_value_the_deletion_knew(&self, id: EntryId, field: &str, it: &str) -> bool {
        let mut events = self.events.iter();
        events.any(|gone| {
            let mut knew = gone.knew.iter().map(|one| &self.events[*one]);
            let is_it = |what: &Happened| {
                matches!(what, Happened::Set { field: set, value } if *set == field && value == it)
            };
            (gone.entry, &gone.what) == (id, &Happened::Gone)
                && knew.any(|one| one.entry == id && is_it(&one.what))
        })
    }

    /// Whether somebody who knew that it was taken out of the trash has thrown
    /// it away again.
    pub(super) fn is_thrown_away_again(&self, taken_out: usize) -> bool {
        let id = self.events[taken_out].entry;
        let mut thrown = self.thrown_away.iter();
        thrown.any(|(entry, knew)| *entry == id && knew.contains(&taken_out))
    }

    /// Of the changes a deletion seems to know by their second, those that have
    /// gone in this merge because of that. One of the two copies has the change,
    /// the deletion on the other side has written down what it knew, and a
    /// second later somebody is asked about it, or the entry stays.
    pub(super) fn note_what_goes_by_a_second(&mut self, before: &Before<'_>, merged: &Database) {
        let is_by_it = |change: &usize| {
            let id = self.events[*change].entry;
            merged.entry(id).is_none()
                && [0, 1].into_iter().any(|side| {
                    let [holder, other] = [before.sides[side], before.sides[1 - side]];
                    let deletion = other.deleted_objects.get(&id.uuid()).copied();
                    let deletion = (id.uuid(), seconds(deletion.flatten()));
                    if !self.copies[before.copies[side]].knows.contains(change)
                        || !deleted::recorded(other).contains(&deletion)
                    {
                        return false;
                    }
                    let holder = self.with_it_a_second_later(holder, *change);
                    holder.is_some_and(|holder| {
                        let sides = if side == 0 {
                            [&holder, other]
                        } else {
                            [other, &holder]
                        };
                        stays_or_is_asked_about(sides, before.known, id)
                    })
                })
        };
        let gone = self.seem_known.iter().copied().filter(is_by_it);
        let gone: Vec<usize> = gone.collect();
        self.gone_by_a_second.extend(gone);
    }

    /// The same copy, with a second of its own for the version that change has
    /// made. Nothing, if that is not in it.
    fn with_it_a_second_later(&self, db: &Database, change: usize) -> Option<Database> {
        let Event { entry: id, at, .. } = self.events[change];
        let Happened::Set { field, value } = &self.events[change].what else {
            return None;
        };
        let mut db = db.clone();
        let mut entry = db.entry_mut(id)?;
        let mut is_there = false;
        let mut later = |version: &mut Entry| {
            let time = &mut version.times.last_modification;
            if *time == Some(at)
                && version
                    .fields
                    .get(*field)
                    .is_some_and(|it| it.get() == value)
            {
                is_there = true;
                while self.held.contains_key(&(id, *time)) {
                    *time = time.map(|time| time + TimeDelta::seconds(1));
                }
            }
        };
        later(&mut entry);
        if let Some(earlier) = &entry.history {
            let mut versions = earlier.get_entries().clone();
            versions.iter_mut().for_each(later);
            entry.history = Some(history::history_of(versions));
        }
        is_there.then_some(db)
    }

    /// Whether the entry went only because of a second, and the deletion seems to
    /// have known this change by it, or a later one that was made on top.
    pub(super) fn goes_with_its_second(&self, change: usize) -> bool {
        let id = self.events[change].entry;
        self.gone_by_a_second.iter().any(|gone| {
            let event = &self.events[*gone];
            *gone == change || event.entry == id && event.knew.contains(&change)
        })
    }

    /// What stays in the trash because a deletion did not know all of it does
    /// so once. At the end every copy has the same, so whoever deletes it now has
    /// seen everything, and it goes everywhere. Where a clock was a day ahead,
    /// that is so once the day has come and they have synced: before that nobody
    /// takes over its times.
    pub(super) fn goes_with_the_next_deletion(&self) {
        let at = self.now + TimeDelta::days(2);
        CLOCK.set(Some(at));
        let mut copies: Vec<Database> = self.copies.iter().map(|copy| copy.db.clone()).collect();
        if self.setup.clocks == Clocks::ADayAhead {
            for _ in 0..3 {
                for other in 1..copies.len() {
                    [copies[0], copies[other]] = [[0, other], [other, 0]].map(|sides| {
                        let sides = sides.map(|copy| &copies[copy]);
                        put_together(sides, &Known::default()).1
                    });
                }
            }
        }
        let [first, others @ ..] = copies.as_slice() else {
            return;
        };
        let mut emptied = first.clone();
        let thrown = in_the_trash(first);
        for id in thrown.keys() {
            let entry = emptied.entry(*id).expect("the entry");
            let record = Record::of_entry(&entry, at);
            history::delete(emptied.entry_mut(*id).expect("the entry"));
            emptied.deleted_objects.insert(id.uuid(), Some(at));
            deleted::note(&mut emptied, [(id.uuid(), record)]);
        }
        for (holder, copy) in others.iter().zip(1..) {
            // Something that is new in the trash goes along with the next upload.
            let there = in_the_trash(holder);
            for id in thrown.keys().filter(|id| thrown.get(id) == there.get(id)) {
                for sides in [[holder, &emptied], [&emptied, holder]] {
                    assert!(
                        !stays_or_is_asked_about(sides, &Known::default(), *id),
                        "{id:?} stays on {copy} although everybody has seen it\n{}",
                        self.story()
                    );
                }
            }
        }
    }
}

/// What lies there, with the times and the contents of its versions.
fn in_the_trash(db: &Database) -> HashMap<EntryId, Vec<Version>> {
    let entries = db.iter_all_entries();
    let thrown = entries.filter(|entry| is_in_trash(db, entry.parent().id()));
    thrown.map(|entry| (entry.id(), times_of(&entry))).collect()
}

/// Whoever is asked keeps what is here.
fn put_together([ours, theirs]: [&Database; 2], known: &Known) -> (ConflictReport, Database) {
    let report = compare(ours, theirs, known);
    let mut answers = Answers::default();
    for question in report.questions() {
        answers.give(question.thing.clone(), Side::Local);
    }
    let merged = apply(ours, theirs, &answers, &report).expect("the merge");
    (report, merged)
}

fn stays_or_is_asked_about(sides: [&Database; 2], known: &Known, id: EntryId) -> bool {
    let (report, merged) = put_together(sides, known);
    let mut questions = report.questions().iter();
    merged.entry(id).is_some()
        || questions.any(|question| question.thing == Thing::Entry(id.uuid()))
}
