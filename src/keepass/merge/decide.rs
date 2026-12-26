//! What becomes of an entry both copies of a vault have.
//!
//! The merge of the library knows one rule: the later one replaces the other.
//! A clock that is ahead wins with it over somebody who knew that change and
//! made the next one, and a password changed on one side goes with a note
//! changed on the other. So the versions both sides hold decide first, and the
//! times only where those say nothing.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{EntryId, EntryRef, GroupId, GroupRef, Times};

use super::answered::{Answered, seconds};
use super::common::{Line, Lines, line_of, told};
use super::deleted::{Fate, Gone};
use super::parts::{
    Mix, Part, Weighed, differing, has_a_cover_of_its_own, is_hidden, is_kept, is_open, is_secret,
    parts, weigh,
};
use super::question::{Known, Reason, Thing, Why};
use super::waiting::Waiting;
use super::{
    Contents, MAX_CLOCK_SKEW, Side, entry_holds_the_same, expiry_equivalent, is_future_dated,
    timestamp_winner,
};
use crate::keepass::history;

/// What the merge has to do beyond what the times say. It belongs to the two
/// copies it was made from.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub(super) entries: Vec<EntryPlan>,
    pub(super) gone: Vec<Gone>,
    pub(super) folders: Vec<FolderPlan>,
    /// Whether something of this goes by an answer that waits, and what is left
    /// of those answers.
    pub(super) goes_by_answers: bool,
    pub(super) waiting: HashMap<Thing, Waiting>,
}

/// Where a folder belongs, if something else than the time says so.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FolderPlan {
    pub id: GroupId,
    pub winner: Side,
}

/// Numbers only. What it holds are names of fields and ids of entries.
impl std::fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Plan")
            .field("entries", &self.entries.len())
            .field("gone", &self.gone.len())
            .field("folders", &self.folders.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct EntryPlan {
    pub id: EntryId,
    pub content: Option<Content>,
    pub place: Option<Place>,
    /// Which side protects something that is open on the other one.
    pub covers: [bool; 2],
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Content {
    /// The later one replaces the other. The library does that on its own.
    ByTime(Side),
    /// Both hold the same and are written differently, with one time or with
    /// none. The library refuses that. One spelling and one time for both.
    Align { to: Side, at: NaiveDateTime },
    Settled {
        mix: Mix<String>,
        lead: Side,
        at: NaiveDateTime,
    },
    Asked {
        /// What only one side has changed. Kept with either answer.
        mix: Mix<String>,
        lead: Side,
        parts: Vec<Part<String>>,
        secret: bool,
        why: Why,
        /// The times of the two versions.
        times: [i64; 2],
    },
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Place {
    /// Both sides have moved it to the same folder, at different times. The
    /// library leaves each side its own, and then two devices can disagree
    /// about a move between those two.
    Same {
        at: NaiveDateTime,
        sends: bool,
    },
    Settled {
        winner: Side,
        at: NaiveDateTime,
    },
    Asked(Why),
}

impl EntryPlan {
    /// Where what is new in the entry comes from. Of a mix it says that some
    /// of it is from the other copy.
    pub(super) fn winner(&self) -> Option<Side> {
        match &self.content {
            Some(Content::ByTime(winner)) => Some(*winner),
            Some(Content::Settled { mix, .. }) => Some(mix.one_side().unwrap_or(Side::Remote)),
            _ => None,
        }
    }

    pub(super) fn has_something_to_do(&self) -> bool {
        !matches!(self.content, None | Some(Content::ByTime(_)))
            || self.place.is_some()
            || self.covers != [false; 2]
    }
}

/// What is known while the entries of two vaults are gone through.
pub(super) struct Judge<'k> {
    pub known: &'k Known,
    pub contents: [Contents; 2],
    /// The folders that can end up outside the trash.
    pub can_be_live: HashSet<GroupId>,
}

impl Judge<'_> {
    /// `is_live` is false on a side that has the entry in its trash. If that is
    /// where it is going to be, nobody is asked about it as long as what loses
    /// stays among the earlier versions.
    pub(super) fn entry(
        &mut self,
        ours: &EntryRef<'_>,
        theirs: &EntryRef<'_>,
        is_live: [bool; 2],
    ) -> EntryPlan {
        let thing = Thing::Entry(ours.id().uuid());
        let is_open = self.known.open_about(&thing).place;
        let is_overruled = self.known.is_place_overruled(&thing);
        let place = place(ours, theirs, is_live, (is_open, is_overruled));
        let is_live = !self.ends_in_trash(ours, theirs, place.as_ref());
        EntryPlan {
            id: ours.id(),
            content: self.content(ours, theirs, is_live, place.is_some()),
            place,
            covers: [covers_more(ours, theirs), covers_more(theirs, ours)],
        }
    }

    fn content(
        &mut self,
        ours: &EntryRef<'_>,
        theirs: &EntryRef<'_>,
        is_live: bool,
        is_moved: bool,
    ) -> Option<Content> {
        let times = [ours, theirs].map(|entry| told(entry.times.last_modification));
        // The library refuses to move an entry that has no time.
        let is_dated = [ours, theirs].map(|entry| entry.times.last_modification.is_some());
        if (!is_moved || is_dated == [true; 2])
            && entry_holds_the_same(ours, theirs)
            && expiry_equivalent(&ours.times, &theirs.times)
        {
            return self.one_time(ours, theirs, times);
        }
        let later = timestamp_winner(times[0], times[1]);
        let here = parts(ours, &mut self.contents[0]);
        let there = parts(theirs, &mut self.contents[1]);
        // The same choice on every device, where nothing else tells. So it
        // does not depend on what one of them believes.
        let claimed = claimed_later(times);
        let lead = claimed.unwrap_or(if here >= there {
            Side::Local
        } else {
            Side::Remote
        });
        if here == there {
            if times[0].is_some() && times[1].is_some() && times[0] != times[1] {
                return self.one_time(ours, theirs, times);
            }
            let at = times[0].max(times[1]);
            return Some(Content::Align {
                to: better_kept(ours, theirs),
                at: at.unwrap_or_else(|| settled_time([ours, theirs], times, None)),
            });
        }

        let versions = [line_of(ours), line_of(theirs)];
        let secret = |part: Part<&str>| {
            let every: Vec<&EntryRef<'_>> = versions.iter().flatten().collect();
            is_secret(part, &every)
        };
        let changed = self.changed(times);
        let changed = changed.filter(|side| self.was_shared(other_side(*side), &versions));
        let [our_contents, their_contents] = &mut self.contents;
        let mut lines = Lines([
            Line::new(&versions[0], our_contents),
            Line::new(&versions[1], their_contents),
        ]);
        let mut settled_by_versions: BTreeSet<Part<&str>> = BTreeSet::new();
        let mut weighed = weigh(
            [&here, &there],
            (later, changed),
            &secret,
            |part, is_secret| {
                let story = lines.about(part, is_secret);
                let ahead = story.as_ref().and_then(|story| story.ahead);
                if ahead.is_some() {
                    settled_by_versions.insert(part);
                }
                story
            },
        );
        let thing = Thing::Entry(ours.id().uuid());
        let mut still_open = false;
        if self.known.open_about(&thing).content {
            let still = if let Some(before) = self.known.parts.get(&thing) {
                // A star here gives this side the later time. That does not
                // answer the part of the question that a time could settle.
                let was_asked = |part: &Part<&str>| before.contains(&part.owned());
                differing(&here, &there)
                    .into_iter()
                    .filter(was_asked)
                    .collect()
            } else if weighed.asked.is_empty() {
                // Only its id is known. So everything both have changed is
                // asked about, and nothing that only one of them has.
                differing(&here, &there)
            } else {
                Vec::new()
            };
            let is_settled = |part: &Part<&str>| {
                let is_only_looks = matches!(part, Part::Tags | Part::Icon);
                is_only_looks || weighed.asked.contains(part) || settled_by_versions.contains(part)
            };
            let still: Vec<_> = still.into_iter().filter(|part| !is_settled(part)).collect();
            still_open = !still.is_empty();
            weighed = weighed.ask(&still);
        }
        let overruled = self.known.against.get(&thing);
        let taken = |part: &Part<&str>| {
            let parts = overruled.map(|overruled| &overruled.parts);
            parts.and_then(|parts| parts.get(&part.owned())).copied()
        };
        if overruled.is_some() {
            let every = differing(&here, &there).into_iter();
            let again: Vec<_> = every.filter(|part| taken(part).is_some()).collect();
            weighed = weighed.ask(&again);
        }
        let entries = [ours, theirs];
        if !is_live && !weighed.asked.is_empty() {
            // Nobody is asked in the trash about a password if the versions say
            // which one was set later, whoever has thrown the entry away, and if
            // the other one stays among them.
            let is_told = lines.have_one_in_common();
            let mix = weighed.by_what_came_later(|part| {
                let taken = taken(&part);
                if taken.is_some() {
                    return taken;
                }
                let by_the_entry = (!secret(part)).then_some(lead);
                let later = is_told.then(|| lines.got_later(part)).flatten();
                later.or(by_the_entry)
            });
            let mix = mix.filter(|mix| {
                [Side::Local, Side::Remote].into_iter().all(|side| {
                    let mut taken = weighed.asked.iter().map(|part| mix.picks.get(part));
                    taken.all(|from| from == Some(&side))
                        || stays(entries, side, mix, &mut self.contents)
                })
            });
            if let Some(mix) = mix {
                let asked = BTreeSet::new();
                weighed = Weighed { mix, asked };
            }
        }
        let Weighed { mix, asked } = weighed;
        if !asked.is_empty() {
            let is_secret = asked.iter().any(|part| secret(*part));
            return Some(Content::Asked {
                mix: owned(mix),
                lead,
                parts: asked.into_iter().map(Part::owned).collect(),
                secret: is_secret,
                why: Why::of(times, still_open && !is_secret),
                times: times.map(seconds),
            });
        }
        let winner = mix.one_side();
        let by_time = if is_live { later } else { claimed };
        if let Some(winner) = winner.filter(|winner| by_time == Some(*winner)) {
            return Some(Content::ByTime(winner));
        }
        Some(Content::Settled {
            mix: owned(mix),
            lead,
            at: settled_time([ours, theirs], times, winner),
        })
    }
}

impl Judge<'_> {
    /// Whether an entry is in the trash after the merge. Not while somebody
    /// still has to say where it belongs. And not if it is going to be in a
    /// folder that only one side has thrown away: that one can come back.
    fn ends_in_trash(
        &self,
        ours: &EntryRef<'_>,
        theirs: &EntryRef<'_>,
        place: Option<&Place>,
    ) -> bool {
        let entries = [ours, theirs];
        let winner = match place {
            Some(Place::Asked(_)) => return false,
            Some(Place::Settled { winner, .. }) => Some(*winner),
            // The library goes by the later move, if there are two folders.
            _ => claimed_later(entries.map(|entry| told(entry.times.location_changed))),
        };
        let folder = match winner {
            Some(Side::Remote) => theirs.parent().id(),
            _ => ours.parent().id(),
        };
        !self.can_be_live.contains(&folder)
    }

    /// The side that has been changed since the two copies were last the same,
    /// if only one has. If this one has not, what the other one holds was made
    /// of it, whatever its clock said.
    ///
    /// Times have no fractions: one of that second can be a change after the
    /// exchange. And the other clock can be behind this one by as much as is
    /// believed when it is ahead.
    fn changed(&self, [ours, theirs]: [Option<NaiveDateTime>; 2]) -> Option<Side> {
        let together = self.known.together?;
        if ours? < together {
            return Some(Side::Remote);
        }
        (theirs? < together - MAX_CLOCK_SKEW).then_some(Side::Local)
    }

    /// Whether this side can be as it was at the last exchange, as its time
    /// says. Then the other one had the same, and still has it if anything is
    /// left from before that. The clock that dated the exchange can have been
    /// ahead, and a device that was offline then can have sent something since.
    ///
    /// If nothing is left, the time of the other side stands alone. That is no
    /// proof for a password. What this side holds has come from here, so for
    /// this side it is.
    fn was_shared(&mut self, side: Side, versions: &[Vec<EntryRef<'_>>; 2]) -> bool {
        let (this, other) = match side {
            Side::Local => (0, 1),
            Side::Remote => (1, 0),
        };
        let [Some(now), Some(other_now)] = [this, other].map(|side| versions[side].last()) else {
            return true;
        };
        let answered = [now, other_now].map(Answered::of_entry);
        if !answered[1].knows_all_of(&answered[0]) {
            return false;
        }
        let together = self.known.together;
        let is_from_before = |version: &EntryRef<'_>| {
            let changed = told(version.times.last_modification);
            changed.is_some() && changed < together
        };
        if !versions[other].iter().any(is_from_before) {
            return side == Side::Local;
        }
        let holds = parts(now, &mut self.contents[this]);
        let contents = &mut self.contents[other];
        versions[other]
            .iter()
            .any(|version| parts(version, contents) == holds)
    }

    /// Both hold the same with two times. The library takes the later one. If
    /// one side knows the version of the other, its own time counts, or a
    /// decision could look like the version from before it.
    fn one_time(
        &mut self,
        ours: &EntryRef<'_>,
        theirs: &EntryRef<'_>,
        times: [Option<NaiveDateTime>; 2],
    ) -> Option<Content> {
        let claimed = claimed_later(times)?;
        let versions = [line_of(ours), line_of(theirs)];
        let [our_contents, their_contents] = &mut self.contents;
        let mut lines = Lines([
            Line::new(&versions[0], our_contents),
            Line::new(&versions[1], their_contents),
        ]);
        let ahead = lines.ahead()?;
        let at = match ahead {
            Side::Local => times[0]?,
            Side::Remote => times[1]?,
        };
        (ahead != claimed).then_some(Content::Align { to: ahead, at })
    }
}

pub(super) fn other_side(side: Side) -> Side {
    match side {
        Side::Local => Side::Remote,
        Side::Remote => Side::Local,
    }
}

/// Whether the version of the side that loses is going to be among the earlier
/// ones, if everything that is asked goes to the other side.
pub(super) fn stays<S>(
    entries: [&EntryRef<'_>; 2],
    loses: Side,
    mix: &Mix<S>,
    contents: &mut [Contents; 2],
) -> bool {
    let mut picks = mix.picks.values();
    // A move that nobody believes stays as a version of its own as well.
    let moved = entries.map(|entry| entry.times.location_changed);
    let is_mixed = mix.tags.is_some()
        || picks.any(|side| *side == loses)
        || moved.into_iter().flatten().any(is_future_dated);
    history::would_stay(entries, loses, is_mixed, contents)
}

fn owned(mix: Mix<&str>) -> Mix<String> {
    let picks = mix.picks.into_iter();
    Mix {
        picks: picks.map(|(part, side)| (part.owned(), side)).collect(),
        tags: mix.tags,
    }
}

/// Whether one of two versions protects something that is open in the other
/// one, and that nobody has decided on.
fn covers_more(this: &EntryRef<'_>, other: &EntryRef<'_>) -> bool {
    let mut fields = this.fields.iter();
    fields.any(|(key, value)| {
        let there = other.fields.get(key);
        is_hidden(value) && there.is_some_and(is_open) && !has_a_cover_of_its_own(key)
    }) || this.named_attachments().any(|(name, attachment)| {
        let there = other.attachment_by_name(name);
        attachment.data.is_protected() && there.is_some_and(|there| !there.data.is_protected())
    })
}

/// Which of two spellings of the same both devices take. The other side, if
/// there is only one. The one from a file, if the open vault only has empty
/// fields besides: the file would not get them.
fn better_kept(ours: &EntryRef<'_>, theirs: &EntryRef<'_>) -> Side {
    let spelling = |entry: &EntryRef<'_>| {
        let kept = entry.fields.iter().filter(|(_, value)| is_kept(value));
        let mut names: Vec<String> = kept.map(|(name, _)| name.clone()).collect();
        names.sort_unstable();
        let is_as_saved = names.len() == entry.fields.len();
        let typing = entry.autotype.as_ref();
        (
            names,
            entry.tags.clone(),
            typing.map(|typing| typing.data_transfer_obfuscation),
            entry.override_url.is_some(),
            entry.quality_check,
            is_as_saved,
        )
    };
    if spelling(ours) > spelling(theirs) {
        Side::Local
    } else {
        Side::Remote
    }
}

/// The side with the later time, also one that nobody believes here. The device
/// that wrote it believes it.
pub(super) fn claimed_later(times: [Option<NaiveDateTime>; 2]) -> Option<Side> {
    let [Some(ours), Some(theirs)] = times else {
        return None;
    };
    match ours.cmp(&theirs) {
        Ordering::Greater => Some(Side::Local),
        Ordering::Less => Some(Side::Remote),
        Ordering::Equal => None,
    }
}

/// When something was moved, and what somebody has answered about it.
pub(super) struct Moves {
    now: i64,
    earlier: Vec<i64>,
    answered: Answered,
}

impl Moves {
    pub(super) fn of(entry: &EntryRef<'_>) -> Self {
        let earlier = entry.history.iter().flat_map(|list| list.get_entries());
        let earlier = earlier.map(|version| seconds(version.times.location_changed));
        Self {
            now: seconds(entry.times.location_changed),
            earlier: earlier.filter(|time| *time != 0).collect(),
            answered: Answered::of_entry(entry),
        }
    }

    /// A folder has no earlier versions.
    pub(super) fn of_folder(folder: &GroupRef<'_>) -> Self {
        Self {
            now: seconds(folder.times.location_changed),
            earlier: Vec::new(),
            answered: Answered::of_folder(folder),
        }
    }

    /// Whether one of two people was asked about a deletion and has kept it,
    /// and the other one has agreed to it.
    fn is_against(&self, other: &Self) -> bool {
        self.answered.is_against(&other.answered) || other.answered.is_against(&self.answered)
    }

    /// Whether somebody has answered here about the last move of the other
    /// side, or an earlier version keeps its time. While a question about it is
    /// open, only an answer says so.
    pub(super) fn know(&self, other: &Self, is_open: bool) -> bool {
        self.answered.knows_move(&other.answered, other.now)
            || (!is_open && self.earlier.contains(&other.now))
    }

    /// The side that knows the last move of the other one, and whether it has
    /// to be asked if there is none: also if both have an answer.
    fn ahead([here, there]: [&Self; 2], is_open: bool) -> (Option<Side>, bool) {
        let knows = [here.know(there, is_open), there.know(here, is_open)];
        match knows {
            _ if here.now == there.now => (None, is_open),
            [true, false] => (Some(Side::Local), false),
            [false, true] => (Some(Side::Remote), false),
            // Both have been told of both moves, and one of them has gone on
            // from the later one.
            [true, true] if here.now < there.now => (Some(Side::Local), false),
            [true, true] => (Some(Side::Remote), false),
            [false, false] => {
                let mut both = [here, there].into_iter();
                (
                    None,
                    is_open || both.all(|side| side.answered.has_moved(side.now)),
                )
            }
        }
    }
}

/// The time a version gets that was settled without a person: later than both.
///
/// It comes from the two versions alone and never from the clock, so two
/// devices that settle the same thing on different days come to the same
/// version. A time nobody believes is not taken over, where one of the two has
/// another one: it would win against every change until that day has come.
fn settled_time(
    entries: [&EntryRef<'_>; 2],
    times: [Option<NaiveDateTime>; 2],
    winner: Option<Side>,
) -> NaiveDateTime {
    let [ours, theirs] = times.map(|time| time.filter(|time| !is_future_dated(*time)));
    let by_time = timestamp_winner(ours, theirs);
    let keeps_its_own = match winner {
        Some(Side::Local) if theirs.is_none() || by_time == winner => ours,
        Some(Side::Remote) if ours.is_none() || by_time == winner => theirs,
        _ => None,
    };
    keeps_its_own.unwrap_or_else(|| {
        let both = times[0]
            .zip(times[1])
            .map(|(ours, theirs)| ours.max(theirs));
        let latest = ours.max(theirs).or(both).or_else(|| {
            let every = entries.into_iter().flat_map(|entry| {
                let earlier = entry.history.iter().flat_map(|list| list.get_entries());
                let earlier = earlier.map(|version| version.times.last_modification);
                let own = [entry.times.creation, entry.times.location_changed];
                earlier.chain(own).collect::<Vec<_>>()
            });
            let believed = every
                .filter_map(told)
                .filter(|time| !is_future_dated(*time));
            believed.max()
        });
        latest.unwrap_or_else(Times::epoch) + TimeDelta::seconds(1)
    })
}

fn folder_differs(ours: &EntryRef<'_>, theirs: &EntryRef<'_>) -> bool {
    ours.parent().id() != theirs.parent().id()
}

/// Where the entry is, by the clock of its own that a move has.
fn place(
    ours: &EntryRef<'_>,
    theirs: &EntryRef<'_>,
    is_live: [bool; 2],
    (is_open, is_overruled): (bool, bool),
) -> Option<Place> {
    let folders = [ours, theirs].map(|entry| entry.parent().id().uuid());
    let times = [ours, theirs].map(|entry| told(entry.times.location_changed));
    if !folder_differs(ours, theirs) {
        if times[0] == times[1] || times.contains(&None) {
            return None;
        }
        // Not one that nobody believes. Then each side keeps its own.
        if times.into_iter().flatten().any(is_future_dated) {
            return None;
        }
        let at = times[0].max(times[1])?;
        let sends = times[1] != Some(at);
        return Some(Place::Same { at, sends });
    }
    if is_overruled {
        return Some(Place::Asked(Why::of(times, true)));
    }
    let later = timestamp_winner(times[0], times[1]);
    let [here, there] = [ours, theirs].map(Moves::of);
    if here.is_against(&there) {
        // Also if one of the two is in the trash. Nothing would be lost, but
        // two people have said opposite things.
        return Some(Place::Asked(Why::of(times, false)));
    }
    let (known, is_open) = Moves::ahead([&here, &there], is_open);
    let winner = match known.or(later) {
        Some(winner) if known.is_some() || !is_open || is_live != [true; 2] => winner,
        still_open if is_live == [true; 2] => {
            return Some(Place::Asked(Why::of(times, still_open.is_some())));
        }
        // In the trash on one side: nothing is lost where it can be seen.
        _ if is_live[0] != is_live[1] => {
            if is_live[0] {
                Side::Local
            } else {
                Side::Remote
            }
        }
        _ => claimed_later(times).unwrap_or(if folders[0] < folders[1] {
            Side::Local
        } else {
            Side::Remote
        }),
    };
    if claimed_later(times) == Some(winner) {
        return None;
    }
    Some(Place::Settled {
        winner,
        at: settled_time([ours, theirs], times, Some(winner)),
    })
}

/// Why nobody could tell which name and which settings a folder has. Nothing,
/// if its time says it.
pub(super) fn content_of_folder(folders: [&GroupRef<'_>; 2], is_open: bool) -> Option<Why> {
    let times = folders.map(|folder| folder.times.last_modification);
    let is_told = timestamp_winner(times[0], times[1]).is_some();
    let is_told = is_told && !is_answered_in_two_ways(folders);
    (is_open || !is_told).then(|| Why::of(times.map(told), is_open))
}

/// Whether two people have answered in two ways what a folder is called, and
/// neither has heard of the other one. The times only say who was asked last.
fn is_answered_in_two_ways(folders: [&GroupRef<'_>; 2]) -> bool {
    let times = folders.map(|folder| seconds(folder.times.last_modification));
    let [here, there] = folders.map(Answered::of_folder);
    let is_news = |time, to: &Answered, of: &Answered| {
        let known: Vec<_> = to.choices(time).collect();
        // That one can have had to make room. The one that was about it still
        // names it.
        let had = to.can_have_dropped(time) && to.is_about(time);
        !had && of.choices(time).any(|choice| !known.contains(&choice))
    };
    is_news(times[0], &there, &here) && is_news(times[1], &here, &there)
}

/// Where a folder belongs that is in two places. Nothing, if its time says it.
pub(super) fn place_of_folder(
    ours: &GroupRef<'_>,
    theirs: &GroupRef<'_>,
    known: &Known,
) -> Option<Result<FolderPlan, Why>> {
    let times = [ours, theirs].map(|folder| told(folder.times.location_changed));
    let thing = Thing::Folder(ours.id().uuid());
    if known.is_place_overruled(&thing) {
        return Some(Err(Why::of(times, true)));
    }
    let is_open = known.open_about(&thing).place;
    let [here, there] = [ours, theirs].map(Moves::of_folder);
    if here.is_against(&there) {
        return Some(Err(Why::of(times, false)));
    }
    let (known, is_open) = Moves::ahead([&here, &there], is_open);
    if let Some(winner) = known {
        let plan = FolderPlan {
            id: ours.id(),
            winner,
        };
        return (claimed_later(times) != known).then_some(Ok(plan));
    }
    let is_told = timestamp_winner(times[0], times[1]).is_some();
    (is_open || !is_told).then(|| Err(Why::of(times, is_open)))
}

/// The side that has a folder where it is going to be, or nothing if somebody
/// has to say it.
pub(super) fn who_has_the_place([ours, theirs]: [&GroupRef<'_>; 2], known: &Known) -> Option<Side> {
    match place_of_folder(ours, theirs, known) {
        Some(Ok(plan)) => Some(plan.winner),
        Some(Err(_)) => None,
        None => claimed_later([ours, theirs].map(|folder| told(folder.times.location_changed))),
    }
}

impl Why {
    /// Why nobody could tell. A time that says nothing comes first: it is
    /// what somebody can look at.
    pub(super) fn of(times: [Option<NaiveDateTime>; 2], still_open: bool) -> Self {
        let which = |is: fn(&Option<NaiveDateTime>) -> bool| {
            super::question::Which::of([is(&times[0]), is(&times[1])])
        };
        let reason = if let Some(which) = which(|time| time.is_some_and(is_future_dated)) {
            Reason::Future(which)
        } else if let Some(which) = which(Option::is_none) {
            Reason::NoTime(which)
        } else if times[0] == times[1] {
            Reason::SameTime
        } else if still_open {
            Reason::StillOpen
        } else {
            Reason::BothChanged
        };
        Self {
            reason,
            times: super::question::Both::of(times),
        }
    }
}

impl Plan {
    /// Whether the merged vault has something the other copy lacks because of
    /// what was settled here.
    pub(super) fn sends_something(&self) -> bool {
        let sends = |plan: &EntryPlan| {
            let content = match &plan.content {
                Some(Content::Settled { mix, .. }) => mix.one_side() != Some(Side::Remote),
                Some(Content::Align { to, .. }) => *to == Side::Local,
                _ => false,
            };
            let place = match &plan.place {
                Some(Place::Settled { winner, .. }) => *winner == Side::Local,
                Some(Place::Same { sends, .. }) => *sends,
                _ => false,
            };
            content || place || plan.covers[0]
        };
        self.entries.iter().any(sends)
            || self
                .folders
                .iter()
                .any(|folder| folder.winner == Side::Local)
            || self
                .gone
                .iter()
                .any(|gone| gone.on == Side::Remote && gone.fate != Fate::Goes)
    }
}
