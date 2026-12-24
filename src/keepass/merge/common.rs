//! The last version of an entry that both copies of a vault had.

use std::cmp::Ordering;

use chrono::{NaiveDateTime, TimeDelta};
use keepass::db::{EntryRef, Times};

use super::parts::{Part, Parts, parts};
use super::{Contents, Side};
use crate::keepass::history;

/// A time, if it tells anything. The epoch is what the merge of the library
/// writes where one is missing.
pub(super) fn told(time: Option<NaiveDateTime>) -> Option<NaiveDateTime> {
    time.filter(|time| *time != Times::epoch())
}

/// The versions of an entry from the oldest to the one it has now.
pub(super) fn line_of<'a>(entry: &'a EntryRef<'_>) -> Vec<EntryRef<'a>> {
    let mut versions = history::oldest_first(entry);
    versions.extend(entry.database().entry(entry.id()));
    versions
}

/// The versions of one side and what they hold, taken apart when somebody
/// asks. Most questions are settled by the last two of them.
pub(super) struct Line<'l, 'c> {
    versions: &'l [EntryRef<'l>],
    parts: Vec<Option<Parts<'l>>>,
    contents: &'c mut Contents,
}

impl<'l, 'c> Line<'l, 'c> {
    pub(super) fn new(versions: &'l [EntryRef<'l>], contents: &'c mut Contents) -> Self {
        let parts = versions.iter().map(|_| None).collect();
        Self {
            versions,
            parts,
            contents,
        }
    }

    pub(super) fn now(&self) -> usize {
        self.versions.len() - 1
    }

    pub(super) fn time(&self, at: usize) -> Option<NaiveDateTime> {
        told(self.versions[at].times.last_modification)
    }

    pub(super) fn parts(&mut self, at: usize) -> &Parts<'l> {
        let version = &self.versions[at];
        self.parts[at].get_or_insert_with(|| parts(version, self.contents))
    }

    /// A move dates both, and does not change what an entry holds.
    fn is_moved(&self, at: usize) -> bool {
        let moved = told(self.versions[at].times.location_changed);
        moved.is_some() && moved == self.time(at)
    }

    /// Whether a person has given the version at this place its time, and not
    /// by a move. What is settled without one is dated one second after another
    /// version.
    fn is_dated_by_a_person(&self, at: usize) -> bool {
        !self.is_moved(at)
            && self.time(at).is_some_and(|time| {
                let just_before = Some(time - TimeDelta::seconds(1));
                !(0..at).any(|before| self.time(before) == just_before)
            })
    }

    /// The two versions the last answer after this place was about. The version
    /// it made holds nothing that is not in one of them.
    fn answered(&mut self, from: usize) -> Option<[usize; 2]> {
        (from + 1..=self.now()).rev().find_map(|at| {
            if !self.is_dated_by_a_person(at) {
                return None;
            }
            let last = at - 1;
            let mut rest = self.parts(at).clone();
            let held = self.parts(last);
            rest.retain(|part, value| *part != Part::Tags && held.get(part) != Some(value));
            let other = if rest.is_empty() {
                last.checked_sub(1)
            } else {
                (0..last).rev().find(|before| {
                    let held = self.parts(*before);
                    rest.iter()
                        .all(|(part, value)| held.get(part) == Some(value))
                })
            };
            Some([other?, last])
        })
    }

    /// All versions from this one on.
    fn since(&mut self, from: usize) -> Vec<Parts<'l>> {
        (from..=self.now())
            .map(|at| self.parts(at).clone())
            .collect()
    }
}

/// Where the last common version stands in each of the two lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Common {
    pub places: [usize; 2],
    /// Found by its time as well, or by a decision against it. If it was not,
    /// nothing says whether what stands before it was known to the other side.
    dated: bool,
    /// The side that holds it with a new time. An answer does that.
    redated: Option<usize>,
}

/// Find the last version both had, among the earlier and the current ones.
///
/// If one side has the current version of the other among its own, that is
/// the one. If each has replaced what the other one holds now, nothing tells.
///
/// Otherwise by time and content together. If both sides hold the same content
/// once more behind that place, that one counts: an answer gives a version a
/// new time. It has to stand behind it on both sides, and on the side with the
/// later time nothing else must have been there in between. Somebody who went
/// back to what an entry held before has changed it, although the other side
/// knows that content too. Nor is it an old version both have, which stands
/// further back in one list only because a clock was ahead.
///
/// Where nothing matches in time, content alone has to do. If the two lists
/// hold the same contents in a different order then, nothing says which was
/// last.
pub(super) fn last_common(ours: &mut Line<'_, '_>, theirs: &mut Line<'_, '_>) -> Option<Common> {
    let known = |places| {
        Some(Common {
            places,
            dated: true,
            redated: None,
        })
    };
    match (known_to(ours, theirs), known_to(theirs, ours)) {
        (Some(_), Some(_)) => return None,
        (Some(there), None) => return known([ours.now(), there]),
        (None, Some(here)) => return known([here, theirs.now()]),
        (None, None) => {}
    }
    let from_here = find(ours, theirs, 0..ours.now() + 1);
    let from_there = find(theirs, ours, 0..theirs.now() + 1).map(|[there, here]| [here, there]);
    let dated = match (from_here, from_there) {
        // Two lists that disagree about the order. In one of them a version
        // stands behind another one with a later time. That is how it was
        // made, by two clocks. The other list was put in order by time. If
        // the times are equal, both devices have to decide it the same way.
        (Some(one), Some(other)) if one != other => {
            let order = |line: &Line<'_, '_>, at: [usize; 2]| (line.time(at[0]), at[0].min(at[1]));
            let by_order = order(ours, one).cmp(&order(ours, other));
            let order = by_order.then_with(|| {
                let one = ours.parts(one[0]).clone();
                one.cmp(ours.parts(other[0]))
            });
            Some(if order.is_le() { one } else { other })
        }
        (one, _) => one,
    };

    let from = dated.map_or([0; 2], |places| places.map(|at| at + 1));
    let mut same: Vec<[usize; 2]> = Vec::new();
    for here in from[0]..=ours.now() {
        for there in from[1]..=theirs.now() {
            let is_same = ours.parts(here) == theirs.parts(there);
            if is_same && !is_shared(ours, theirs, here) && !is_shared(theirs, ours, there) {
                same.push([here, there]);
            }
        }
    }
    let last = |side: usize| {
        same.iter()
            .max_by_key(|places| (places[side], places[1 - side]))
    };
    let last = [last(0), last(1)].map(Option::<&[usize; 2]>::copied);
    let went_back = last[0].is_some_and(|[here, there]| {
        let had_it = |line: &mut Line<'_, '_>, at: usize| {
            let held = line.parts(at).clone();
            let mut before = (0..at).rev();
            let was_different = before.any(|before| *line.parts(before) != held);
            was_different && before.any(|before| *line.parts(before) == held)
        };
        match ours.time(here).cmp(&theirs.time(there)) {
            _ if dated.is_none() => false,
            Ordering::Greater => had_it(ours, here),
            Ordering::Less => had_it(theirs, there),
            Ordering::Equal => false,
        }
    });
    match last {
        [Some(one), Some(other)] if one == other && !went_back => Some(Common {
            places: one,
            // Behind a version found by its time everything is news.
            dated: dated.is_some(),
            redated: match ours.time(one[0]).cmp(&theirs.time(one[1])) {
                _ if dated.is_none() => None,
                Ordering::Greater => Some(0),
                Ordering::Less => Some(1),
                Ordering::Equal => None,
            },
        }),
        _ => dated.map(|places| Common {
            places,
            dated: true,
            redated: None,
        }),
    }
}

/// Whether the other side has this version with its time, or the one this is a
/// copy of. A move makes such copies.
fn is_shared(line: &mut Line<'_, '_>, other: &mut Line<'_, '_>, mut at: usize) -> bool {
    let held = line.parts(at).clone();
    loop {
        if find(line, other, at..at + 1).is_some() {
            return true;
        }
        if at == 0 || *line.parts(at - 1) != held {
            return false;
        }
        at -= 1;
    }
}

/// Where the `other` side has the version this one holds now.
///
/// A version somebody has decided against can stand there without its time.
/// Up to 0.9.6 an answer took it away, and a list that is put in order by time
/// has such a version in front. So that one is looked for everywhere, by what
/// it holds. Only a copy without a time counts that way. If the other side has
/// the same content with another time, somebody can have gone back to it since,
/// and that is a change. It is one as well if this side has the copy without a
/// time too: then it knows of that decision.
fn known_to(line: &mut Line<'_, '_>, other: &mut Line<'_, '_>) -> Option<usize> {
    let now = line.now();
    if let Some([_, there]) = find(line, other, now..now + 1) {
        return Some(there);
    }
    let held = line.parts(now).clone();
    let undated = |line: &mut Line<'_, '_>| {
        let mut earlier = (0..line.now()).rev();
        earlier.find(|at| line.time(*at).is_none() && *line.parts(*at) == held)
    };
    if undated(line).is_some() {
        return None;
    }
    undated(other)
}

/// The side that has the current version of the other one among its earlier
/// ones, with its time, if only one has.
pub(super) fn ahead(ours: &mut Line<'_, '_>, theirs: &mut Line<'_, '_>) -> Option<Side> {
    let (here, there) = (ours.now(), theirs.now());
    let is_known = find(ours, theirs, here..here + 1).is_some();
    let knows = find(theirs, ours, there..there + 1).is_some();
    match (knows, is_known) {
        (true, false) => Some(Side::Local),
        (false, true) => Some(Side::Remote),
        _ => None,
    }
}

/// The last of these versions the other side has with the same time and the
/// same content, and where it has it.
fn find(
    line: &mut Line<'_, '_>,
    other: &mut Line<'_, '_>,
    among: std::ops::Range<usize>,
) -> Option<[usize; 2]> {
    among.rev().find_map(|at| {
        let time = line.time(at)?;
        let there = (0..=other.now()).rev().find(|there| {
            other.time(*there) == Some(time) && line.parts(at) == other.parts(*there)
        })?;
        Some([at, there])
    })
}

/// What each side has held since the last common version.
pub(super) struct Since<'l> {
    lines: [Vec<Parts<'l>>; 2],
    places: [usize; 2],
    dated: bool,
    /// The versions of each side that its last answer was about.
    weighed: [Vec<usize>; 2],
}

impl<'l> Since<'l> {
    pub(super) fn new(common: Common, mut lines: [&mut Line<'l, '_>; 2]) -> Self {
        let Common {
            places,
            dated,
            redated,
        } = common;
        // If only one side has gone on, nothing before the common version
        // matters.
        let both = [0, 1].iter().all(|side| places[*side] < lines[*side].now());
        let is_short = dated && !both && redated.is_none();
        let from = if is_short { places } else { [0; 2] };
        let weighed = [0, 1].map(|side| {
            let line = &mut *lines[side];
            if is_short {
                Vec::new()
            } else if let Some(two) = line.answered(places[side]) {
                two.to_vec()
            } else if redated == Some(side) && line.is_dated_by_a_person(places[side]) {
                (0..places[side]).collect()
            } else {
                Vec::new()
            }
        });
        let [ours, theirs] = lines;
        Self {
            lines: [ours.since(from[0]), theirs.since(from[1])],
            places: [places[0] - from[0], places[1] - from[1]],
            dated,
            weighed,
        }
    }

    /// What the version both had held.
    pub(super) fn had(&self) -> &Parts<'l> {
        &self.lines[0][self.places[0]]
    }

    /// Whether a side has changed a part it holds as before.
    pub(super) fn touched(&self, side: usize, part: Part<&str>, is_secret: bool) -> bool {
        self.has_refused(side, part) || (is_secret && self.went_and_came_back(side, part))
    }

    /// A secret that somebody replaced and brought back was changed. But not if
    /// what it held in between is older than the common version, on the other
    /// side, or here and somebody has decided against it. Then nobody has
    /// entered it since: it is from a version that was made without knowing
    /// the common one.
    fn went_and_came_back(&self, side: usize, part: Part<&str>) -> bool {
        let had = self.had().get(&part);
        let (mut mine, mut theirs) = (&self.lines[side][..], &self.lines[1 - side][..]);
        if self.dated {
            mine = &mine[self.places[side]..];
            theirs = &theirs[..self.places[1 - side]];
        }
        let held_by = |line: &[Parts<'_>], held| line.iter().any(|parts| parts.get(&part) == held);
        let before = &self.lines[side][..self.places[side]];
        let was_refused = |held| {
            let mut weighed = self.weighed[side].iter();
            held_by(before, held) && weighed.any(|at| self.lines[side][*at].get(&part) == held)
        };
        mine.iter()
            .map(|parts| parts.get(&part))
            .any(|held| held != had && !held_by(theirs, held) && !was_refused(held))
    }

    /// Whether somebody has seen what the other side holds now, and has decided
    /// against it.
    fn has_refused(&self, side: usize, part: Part<&str>) -> bool {
        let theirs = self.lines[1 - side].last();
        let theirs = theirs.and_then(|parts| parts.get(&part));
        let mut weighed = self.weighed[side].iter();
        weighed.any(|at| self.lines[side][*at].get(&part) == theirs)
    }
}
