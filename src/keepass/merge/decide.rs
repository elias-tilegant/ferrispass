//! What becomes of an entry both copies of a vault have.
//!
//! The merge of the library knows one rule: the later one replaces the other.
//! A clock that is ahead wins with it over somebody who knew that change and
//! made the next one, and a password changed on one side goes with a note
//! changed on the other. So the versions both sides hold decide first, and the
//! times only where those say nothing.

use std::cmp::Ordering;

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{EntryId, EntryRef, Times};

use super::common::{Line, Since, ahead, last_common, line_of, told};
use super::deleted::Gone;
use super::parts::{Changes, Mix, Part, Weighed, differing, is_secret, parts, weigh};
use super::question::{Known, Reason, Thing, Why};
use super::{
    Contents, Side, entry_holds_the_same, expiry_equivalent, is_future_dated, timestamp_winner,
};

/// What the merge has to do beyond what the times say. It belongs to the two
/// copies it was made from.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub(super) entries: Vec<EntryPlan>,
    pub(super) gone: Vec<Gone>,
}

/// Numbers only. What it holds are names of fields and ids of entries.
impl std::fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Plan")
            .field("entries", &self.entries.len())
            .field("gone", &self.gone.len())
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct EntryPlan {
    pub id: EntryId,
    pub content: Option<Content>,
    pub place: Option<Place>,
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
        !matches!(self.content, None | Some(Content::ByTime(_))) || self.place.is_some()
    }
}

/// What is known while the entries of two vaults are gone through.
pub(super) struct Judge<'k> {
    pub known: &'k Known,
    pub contents: [Contents; 2],
}

impl Judge<'_> {
    /// `can_ask` is false for an entry that is in the trash on either side.
    /// Then what would be asked is settled, and what loses stays among the
    /// earlier versions.
    pub(super) fn entry(
        &mut self,
        ours: &EntryRef<'_>,
        theirs: &EntryRef<'_>,
        can_ask: [bool; 2],
    ) -> EntryPlan {
        let is_open = self.known.open.contains(&Thing::Entry(ours.id().uuid()));
        let is_moved = place(ours, theirs, can_ask, is_open).is_some();
        let content = self.content(ours, theirs, can_ask == [true; 2], is_open, is_moved);
        let same_content = !matches!(
            content,
            Some(Content::ByTime(_) | Content::Settled { .. } | Content::Asked { .. })
        );
        EntryPlan {
            id: ours.id(),
            content,
            // An open question about an entry that holds the same on both
            // sides was one about its folder.
            place: place(ours, theirs, can_ask, is_open && same_content),
        }
    }

    fn content(
        &mut self,
        ours: &EntryRef<'_>,
        theirs: &EntryRef<'_>,
        can_ask: bool,
        is_open: bool,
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
        let [our_contents, their_contents] = &mut self.contents;
        let mut our_line = Line::new(&versions[0], our_contents);
        let mut their_line = Line::new(&versions[1], their_contents);
        let common = last_common(&mut our_line, &mut their_line);
        let differs = differing(&here, &there);
        let ask_all = || Weighed {
            mix: Mix::default(),
            asked: differs.clone(),
        };
        let one_side_knows_the_other = common.is_some_and(|common| {
            common.places[0] == our_line.now() || common.places[1] == their_line.now()
        });
        let mut still_open = false;
        let mut weighed = if let Some(common) = common {
            let since = Since::new(common, [&mut our_line, &mut their_line]);
            let ours = Changes {
                now: &here,
                touched: &|part, is_secret| since.touched(0, part, is_secret),
            };
            let theirs = Changes {
                now: &there,
                touched: &|part, is_secret| since.touched(1, part, is_secret),
            };
            weigh(since.had(), [ours, theirs], later, secret)
        } else {
            // Nothing is left that says who changed what. If both have been
            // changed since the two copies were last the same, a password goes
            // without a word whichever of the two is taken.
            let both_changed = self.known.together.is_some_and(|together| {
                // Times have no fractions. One of that second can be a change
                // after the exchange.
                let after = |time: &Option<NaiveDateTime>| time.is_some_and(|at| at >= together);
                times.iter().all(after)
            });
            let asks = both_changed && differs.iter().any(|part| secret(*part));
            match later.filter(|_| !asks) {
                Some(side) => Weighed {
                    mix: Mix {
                        picks: differs.iter().map(|part| (*part, side)).collect(),
                        tags: None,
                    },
                    asked: Vec::new(),
                },
                None => ask_all(),
            }
        };
        if is_open && weighed.asked.is_empty() && !one_side_knows_the_other {
            still_open = true;
            weighed = ask_all();
        }

        let Weighed { mut mix, asked } = weighed;
        if !can_ask {
            mix.picks.extend(asked.iter().map(|part| (*part, lead)));
        } else if !asked.is_empty() {
            let is_secret = asked.iter().any(|part| secret(*part));
            return Some(Content::Asked {
                mix: owned(mix),
                lead,
                parts: asked.into_iter().map(Part::owned).collect(),
                secret: is_secret,
                why: Why::of(times, still_open && !is_secret),
            });
        }
        let winner = mix.one_side();
        let by_time = if can_ask { later } else { claimed };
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
        let mut our_line = Line::new(&versions[0], our_contents);
        let mut their_line = Line::new(&versions[1], their_contents);
        let ahead = ahead(&mut our_line, &mut their_line)?;
        let at = match ahead {
            Side::Local => times[0]?,
            Side::Remote => times[1]?,
        };
        (ahead != claimed).then_some(Content::Align { to: ahead, at })
    }
}

fn owned(mix: Mix<&str>) -> Mix<String> {
    let picks = mix.picks.into_iter();
    Mix {
        picks: picks.map(|(part, side)| (part.owned(), side)).collect(),
        tags: mix.tags,
    }
}

/// The side that hides more, for two that hold the same. The protection of an
/// attachment or of a usual field is not asked about, and must not get lost.
fn better_kept(ours: &EntryRef<'_>, theirs: &EntryRef<'_>) -> Side {
    let hidden = |entry: &EntryRef<'_>| {
        let fields = entry.fields.values().filter(|value| value.is_protected());
        let attachments = entry.attachments();
        let attachments = attachments.filter(|attachment| attachment.data.is_protected());
        let mut names: Vec<&String> = entry.fields.keys().collect();
        names.sort_unstable();
        let names = names.into_iter().cloned().collect::<Vec<_>>();
        (
            fields.count() + attachments.count(),
            entry.tags.clone(),
            names,
        )
    };
    if hidden(ours) >= hidden(theirs) {
        Side::Local
    } else {
        Side::Remote
    }
}

/// The side with the later time, also one that nobody believes here. The device
/// that wrote it believes it.
fn claimed_later(times: [Option<NaiveDateTime>; 2]) -> Option<Side> {
    let [Some(ours), Some(theirs)] = times else {
        return None;
    };
    match ours.cmp(&theirs) {
        Ordering::Greater => Some(Side::Local),
        Ordering::Less => Some(Side::Remote),
        Ordering::Equal => None,
    }
}

/// When an entry was moved, by the times its versions keep.
pub(super) struct Moves {
    now: Option<NaiveDateTime>,
    earlier: Vec<NaiveDateTime>,
}

impl Moves {
    pub(super) fn of(entry: &EntryRef<'_>) -> Self {
        let earlier = entry.history.iter().flat_map(|list| list.get_entries());
        let earlier = earlier.filter_map(|version| told(version.times.location_changed));
        Self {
            now: told(entry.times.location_changed),
            earlier: earlier.collect(),
        }
    }

    /// An earlier version keeps the time of the move before. So this side
    /// knows the last move of the other one, and has moved the entry since or
    /// decided against it.
    ///
    /// Of two moves that date the same version only the later one is kept. So
    /// an earlier version with a later time says it as well. Where the clocks
    /// are right, this side is the later one then anyway.
    pub(super) fn know(&self, other: &Self) -> bool {
        other.now.is_some_and(|theirs| {
            let is_dated = self.now.is_some();
            let mut earlier = self.earlier.iter();
            earlier.any(|time| *time == theirs || (is_dated && *time > theirs))
        })
    }

    /// Who has gone on from the latest move of all is ahead. The same on every
    /// device, whatever its clock says.
    fn rank(&self) -> impl Ord + use<> {
        let latest = self.earlier.iter().copied().max().max(self.now);
        (latest, latest != self.now, self.now)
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

/// Where the entry is, by the clock of its own that a move has.
fn place(
    ours: &EntryRef<'_>,
    theirs: &EntryRef<'_>,
    can_ask: [bool; 2],
    is_open: bool,
) -> Option<Place> {
    let folders = [ours, theirs].map(|entry| entry.parent().id().uuid());
    let times = [ours, theirs].map(|entry| told(entry.times.location_changed));
    if folders[0] == folders[1] {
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
    let later = timestamp_winner(times[0], times[1]);
    let [here, there] = [ours, theirs].map(Moves::of);
    let ahead = match here.rank().cmp(&there.rank()) {
        Ordering::Greater => Some(Side::Local),
        Ordering::Less => Some(Side::Remote),
        Ordering::Equal => None,
    };
    let known = match [here.know(&there), there.know(&here)] {
        _ if times[0] == times[1] => None,
        [true, false] => Some(Side::Local),
        [false, true] => Some(Side::Remote),
        [true, true] => ahead,
        [false, false] => None,
    };
    let winner = match known.or(later) {
        Some(winner) if known.is_some() || !is_open || can_ask != [true; 2] => winner,
        still_open if can_ask == [true; 2] => {
            return Some(Place::Asked(Why::of(times, still_open.is_some())));
        }
        // In the trash on one side: nothing is lost where it can be seen.
        _ if can_ask[0] != can_ask[1] => {
            if can_ask[0] {
                Side::Local
            } else {
                Side::Remote
            }
        }
        _ => ahead.unwrap_or(if folders[0] < folders[1] {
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
            content || place
        };
        self.entries.iter().any(sends) || self.gone.iter().any(|gone| gone.on == Side::Remote)
    }
}
