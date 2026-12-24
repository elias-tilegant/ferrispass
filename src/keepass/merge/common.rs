//! What each copy of a vault knows of the versions the other one has.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::NaiveDateTime;
use keepass::db::{EntryRef, Times};

use super::answered::{Answered, Choice, seconds};
use super::parts::{Held, Part, Parts, parts};
use super::{Contents, Side};
use crate::keepass::history;

/// A time, if it tells anything. The epoch is what the merge of the library
/// writes where one is missing, and some programs write the year 1.
pub(super) fn told(time: Option<NaiveDateTime>) -> Option<NaiveDateTime> {
    time.filter(|time| *time > Times::epoch())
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
    answered: Answered,
    times: Vec<i64>,
    /// Where the versions of a time stand.
    by_time: HashMap<i64, Vec<usize>>,
    /// Versions somebody has decided about, and that are gone here, by their
    /// time. What wins gets a new time, and is not kept under the old one. So
    /// it stands where the answer is, or where its time puts it. Those that are
    /// older than all there are the limit of the vault has taken away, and
    /// others with them. They have no place.
    gone: BTreeMap<i64, Option<usize>>,
    parts: Vec<Option<Parts<'l>>>,
    contents: &'c mut Contents,
}

impl<'l, 'c> Line<'l, 'c> {
    pub(super) fn new(versions: &'l [EntryRef<'l>], contents: &'c mut Contents) -> Self {
        let answered = Answered::of_entry(versions.last().expect("the current version"));
        let times = versions.iter();
        let times = times.map(|version| seconds(version.times.last_modification));
        let times: Vec<i64> = times.collect();
        let mut by_time: HashMap<i64, Vec<usize>> = HashMap::new();
        for (at, time) in times.iter().enumerate().filter(|(_, time)| **time != 0) {
            by_time.entry(*time).or_default().push(at);
        }
        let place = |time: i64| {
            let place = times.iter().position(|kept| *kept > time);
            place.filter(|at| times[..*at].iter().any(|kept| *kept != 0))
        };
        let gone = answered.times().into_iter();
        let mut gone: BTreeMap<i64, Option<usize>> = gone
            .filter(|time| by_time.get(time).map_or(0, Vec::len) < answered.made_in(*time))
            .map(|time| (time, place(time)))
            .collect();
        for (at, time) in times.iter().enumerate() {
            for choice in answered.choices(*time) {
                if let Some(place) = gone.get_mut(&choice.took) {
                    *place = Some(at);
                }
            }
        }
        Self {
            versions,
            answered,
            times,
            by_time,
            gone,
            parts: versions.iter().map(|_| None).collect(),
            contents,
        }
    }

    fn now(&self) -> usize {
        self.versions.len() - 1
    }

    /// Every version by its time, from the one of now to the oldest. Those that
    /// are gone stand where their time puts them.
    fn way_back(&self) -> Vec<(i64, Option<usize>)> {
        let mut gone = self.gone.keys().rev().copied().peekable();
        let mut every = Vec::with_capacity(self.versions.len() + self.gone.len());
        for at in (0..self.versions.len()).rev() {
            let time = self.times[at];
            while at != self.now()
                && time != 0
                && let Some(later) = gone.next_if(|gone| *gone > time)
            {
                every.push((later, None));
            }
            every.push((time, Some(at)));
        }
        every.extend(gone.map(|time| (time, None)));
        every
    }

    fn parts(&mut self, at: usize) -> &Parts<'l> {
        let version = &self.versions[at];
        self.parts[at].get_or_insert_with(|| parts(version, self.contents))
    }

    fn held(&mut self, at: usize, part: Part<&'l str>) -> Option<Held<'l>> {
        self.parts(at).get(&part).cloned()
    }

    /// What the version of this time holds in a part, if there is one.
    fn held_then(&mut self, time: i64, part: Part<&'l str>) -> Option<Option<Held<'l>>> {
        match self.by_time.get(&time)?.as_slice() {
            [at] => Some(self.held(*at, part)),
            _ => None,
        }
    }

    /// The versions somebody has made the one of this time of. Those can be
    /// answers too. One that held something else than this one does not count.
    fn made_of(&mut self, time: i64, part: Part<&'l str>, held: &Option<Held<'l>>) -> Vec<i64> {
        let mut times = vec![time];
        let mut at = 0;
        while let Some(time) = times.get(at) {
            let choices: Vec<Choice> = self.answered.choices(*time).copied().collect();
            for Choice { took, against } in choices {
                for time in [took, against] {
                    let kept = self.by_time.get(&time).cloned().unwrap_or_default();
                    let is_from = kept.len() < self.answered.made_in(time)
                        || kept.iter().any(|at| self.held(*at, part) == *held);
                    if is_from && time != 0 && !times.contains(&time) {
                        times.push(time);
                    }
                }
            }
            at += 1;
        }
        times.split_off(1)
    }

    /// Whether somebody has decided about this part in the version of this
    /// time. What was taken against then held something else, or is gone.
    fn is_decided(&mut self, time: i64, part: Part<&'l str>, held: &Option<Held<'l>>) -> bool {
        let choices: Vec<Choice> = self.answered.choices(time).copied().collect();
        choices.into_iter().any(|choice| {
            let kept = self.by_time.get(&choice.against).cloned();
            let kept = kept.unwrap_or_default();
            kept.is_empty() || kept.iter().any(|at| self.held(*at, part) != *held)
        })
    }

    /// The times a version of this time can have on the other side. Two people
    /// who have decided the same have made one version.
    fn times_there(&self, time: i64, other: &Self) -> Vec<i64> {
        let mut times = other.answered.same_as(&self.answered, time);
        if time != 0 && !times.contains(&time) {
            times.push(time);
        }
        times
    }
}

/// Where the versions of one side stand, by their time and by what they hold
/// in one part.
struct Places<'l, 'o, 'c> {
    line: &'o mut Line<'l, 'c>,
    part: Part<&'l str>,
    seen: HashSet<i64>,
    last: HashMap<(i64, Option<Held<'l>>), usize>,
}

impl<'l, 'o, 'c> Places<'l, 'o, 'c> {
    fn new(line: &'o mut Line<'l, 'c>, part: Part<&'l str>) -> Self {
        Self {
            line,
            part,
            seen: HashSet::new(),
            last: HashMap::new(),
        }
    }

    fn find(&mut self, time: i64, held: &Option<Held<'l>>) -> Option<usize> {
        if self.seen.insert(time) {
            for at in self.line.by_time.get(&time).cloned().unwrap_or_default() {
                let held = self.line.held(at, self.part);
                self.last.insert((time, held), at);
            }
        }
        self.last.get(&(time, held.clone())).copied()
    }
}

/// How much of what one side holds in a part is new to the other one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum News {
    /// The other side has the version it is from.
    Nothing,
    /// An answer there names that version, and the limit of the vault has taken
    /// it away.
    Named,
    /// It has been decided on, and the other side has only what was taken.
    Decided,
    /// The other side has never had it.
    Changed,
}

/// The side that has more news for the other one.
fn later<T: Ord>([ours, theirs]: [T; 2]) -> Option<Side> {
    match ours.cmp(&theirs) {
        Ordering::Greater => Some(Side::Local),
        Ordering::Less => Some(Side::Remote),
        Ordering::Equal => None,
    }
}

/// What the versions of one side tell about a part.
struct Told<'l> {
    news: News,
    /// Whether what it holds is an answer the other side does not know.
    is_decided: bool,
    had: Option<Had<'l>>,
}

impl Told<'_> {
    /// Whether nothing is missing in between that could say something else.
    fn is_newer_than(&self, other: &Self) -> bool {
        let Some(had) = &self.had else {
            return false;
        };
        match self.news {
            // The other side can have had it since, and has it no more. Or it
            // comes from an answer, and that one is gone here.
            News::Changed => {
                had.there.is_some() && (had.here.is_some() || other.news != News::Decided)
            }
            _ => true,
        }
    }
}

/// The last version the other side has too.
struct Had<'l> {
    held: Option<Held<'l>>,
    /// When it was made here, and where it stands in both lists. Nothing where
    /// the limit of the vault has taken it away.
    time: i64,
    here: Option<usize>,
    there: Option<usize>,
}

/// Go back from the version of now to the last one the other side has as well.
///
/// If it holds the same, that is what the other side knows of this one. If it
/// holds something else, this side has gone on from there.
///
/// What an answer has made is new to a side that does not know the answer. But
/// if it has the version that was taken, its own change was made to that.
fn told_by<'l>(
    line: &mut Line<'l, '_>,
    other: &mut Line<'l, '_>,
    part: Part<&'l str>,
    is_secret: bool,
) -> Told<'l> {
    let now = line.held(line.now(), part);
    let mut between: Vec<Option<Held<'l>>> = Vec::new();
    let mut is_decided = false;
    let found = {
        let mut there = Places::new(other, part);
        line.way_back().into_iter().find_map(|(time, here)| {
            let held = here.map(|at| line.held(at, part));
            let is_now = held.as_ref().is_none_or(|held| *held == now);
            let found = |held: &Option<Held<'l>>, there: Option<usize>| {
                let news = match there {
                    _ if *held != now => News::Changed,
                    Some(_) => News::Nothing,
                    None => News::Named,
                };
                let held = held.clone();
                let had = Had {
                    held,
                    time,
                    here,
                    there,
                };
                Some((news, had))
            };
            let wanted = held.as_ref().unwrap_or(&now);
            let is_answer = |line: &mut Line<'l, '_>, there: &Line<'l, '_>, time| {
                is_now
                    && line.is_decided(time, part, &now)
                    && !line.answered.is_meant_by(&there.answered, time)
            };
            let times = line.times_there(time, there.line);
            let mut places = times.iter().filter_map(|time| there.find(*time, wanted));
            if let Some(place) = places.next() {
                return found(wanted, Some(place));
            }
            is_decided |= is_answer(line, there.line, time);
            // One of the two sides knows only that there was one of this time.
            for time_there in &times {
                let [own, other] = [&line.answered, &there.line.answered];
                if let Some(held) = &held {
                    let place = there.line.gone.get(time_there);
                    if let Some(place) = place.filter(|_| own.is_meant_by(other, time)) {
                        return found(held, *place);
                    }
                } else if other.is_meant_by(own, *time_there) {
                    let place = there.line.by_time.get(time_there);
                    if let Some(place) = place.and_then(|at| at.last()).copied() {
                        return found(&there.line.held(place, part), Some(place));
                    }
                }
            }
            let mut made_of = line.made_of(time, part, wanted).into_iter();
            let place = made_of.find_map(|time| {
                let place = there.find(time, wanted);
                is_decided |= place.is_none() && is_answer(line, there.line, time);
                let gone = there.line.gone.get(&time).copied().filter(|_| {
                    let own = line.by_time.get(&time).cloned().unwrap_or_default();
                    own.into_iter().any(|at| line.held(at, part) == *wanted)
                });
                place.map(Some).or(gone)
            });
            if let Some(place) = place {
                return found(wanted, place);
            }
            if !is_now {
                between.extend(held);
            }
            None
        })
    };
    let Some((mut news, had)) = found else {
        return Told {
            news: News::Changed,
            is_decided,
            had: None,
        };
    };
    if is_decided {
        news = news.max(News::Decided);
    }
    if is_secret && news != News::Changed && came_back(other, part, &between, had.there) {
        news = News::Changed;
    }
    Told {
        news,
        is_decided,
        had: Some(had),
    }
}

/// Whether somebody has replaced a secret and brought it back. That is news
/// too. What was there in between has to be new for it. If the other side has
/// held the same up to then, it can be from a version that was made without
/// knowing this one.
fn came_back<'l>(
    other: &mut Line<'l, '_>,
    part: Part<&'l str>,
    between: &[Option<Held<'l>>],
    there: Option<usize>,
) -> bool {
    if between.is_empty() {
        return false;
    }
    let before = there.map_or(0..0, |there| 0..there + 1);
    let before: BTreeSet<_> = before.map(|at| other.held(at, part)).collect();
    between.iter().any(|held| !before.contains(held))
}

/// The last version of a side the other one has the same in, whatever their
/// times are.
fn last_same<'l>(
    line: &mut Line<'l, '_>,
    other: &mut Line<'l, '_>,
    part: Part<&'l str>,
) -> Option<[usize; 2]> {
    let places = 0..=other.now();
    let last: HashMap<_, usize> = places.map(|at| (other.held(at, part), at)).collect();
    (0..=line.now()).rev().find_map(|at| {
        let there = last.get(&line.held(at, part))?;
        Some([at, *there])
    })
}

/// What the versions of both sides tell about one part of an entry.
pub(super) struct Story<'l> {
    /// The side that has what is later. Nothing, if both have something the
    /// other one does not know.
    pub ahead: Option<Side>,
    /// What both held when they last knew of each other.
    pub had: Option<Held<'l>>,
}

/// Two sides, compared.
pub(super) struct Lines<'l, 'c>(pub [Line<'l, 'c>; 2]);

impl<'l> Lines<'l, '_> {
    /// Which side has the later one of two things they hold in a part: the one
    /// that has more news for the other.
    ///
    /// Nothing about a secret, if no version of one side is one of the other
    /// one's too. For everything else what they hold has to do then.
    pub(super) fn about(&mut self, part: Part<&'l str>, is_secret: bool) -> Option<Story<'l>> {
        let [ours, theirs] = &mut self.0;
        // Two people have answered one question in two ways. What has come out
        // of it says whether it was about this part. The versions they had to
        // choose from do not: two of them can have one time.
        let opposed = ours.answered.opposed_to(&theirs.answered);
        let mut is_about_it = |[here, there]: [i64; 2]| {
            let made = [ours.held_then(here, part), theirs.held_then(there, part)];
            made.contains(&None) || made[0] != made[1]
        };
        if is_secret && opposed.into_iter().any(&mut is_about_it) {
            return None;
        }
        let here = told_by(ours, theirs, part, is_secret);
        let there = told_by(theirs, ours, part, is_secret);
        let (Some(from_here), Some(from_there)) = (&here.had, &there.had) else {
            return if is_secret {
                None
            } else {
                self.by_what_they_hold(part)
            };
        };
        if is_secret && here.is_decided && there.is_decided {
            return None;
        }
        let is_one_time = |had: &Had<'l>, line: &Line<'_, '_>| {
            let there = had.there.map(|at| line.times[at]);
            had.here.is_some() && there == Some(had.time)
        };
        if here.news == there.news
            && (from_here.here, from_here.there) != (from_there.there, from_there.here)
            && is_one_time(from_here, theirs)
            && is_one_time(from_there, ours)
        {
            // Neither knows more than the other one, by two lists that
            // disagree about the order. In one of them a version
            // stands behind another one with a later time. That is how it was
            // made, by two clocks. The other list was put in order by time. If
            // the times are equal, both devices have to decide it the same way.
            let order = |had: &Had<'l>| (had.time, had.here.min(had.there), had.held.clone());
            let is_first = order(from_here) <= order(from_there);
            let had = if is_first { from_here } else { from_there }.held.clone();
            let has_news = [ours, theirs].map(|line| line.held(line.now(), part) != had);
            return Some(Story {
                ahead: later(has_news),
                had,
            });
        }
        let ahead = later([here.news, there.news]);
        let is_sure = match ahead {
            Some(Side::Local) => here.is_newer_than(&there),
            Some(Side::Remote) => there.is_newer_than(&here),
            None => true,
        };
        if is_secret && !is_sure {
            return None;
        }
        let is_one = from_here.held == from_there.held;
        Some(Story {
            ahead,
            had: from_here.held.clone().filter(|_| is_one),
        })
    }

    /// If the two lists have the same in a different order, nothing says which
    /// was last.
    fn by_what_they_hold(&mut self, part: Part<&'l str>) -> Option<Story<'l>> {
        let [ours, theirs] = &mut self.0;
        let from_here = last_same(ours, theirs, part)?;
        let [there, here] = last_same(theirs, ours, part)?;
        if from_here != [here, there] {
            return None;
        }
        let had = ours.held(here, part);
        let has_news = [ours, theirs].map(|line| line.held(line.now(), part) != had);
        Some(Story {
            ahead: later(has_news),
            had,
        })
    }

    /// The side that knows the version of the other one, if only one does.
    /// Both hold the same.
    pub(super) fn ahead(&mut self) -> Option<Side> {
        let [ours, theirs] = &mut self.0;
        let knows = |line: &mut Line<'l, '_>, other: &mut Line<'l, '_>| {
            let now = other.now();
            let held = other.parts(now).clone();
            let times = other.times_there(other.times[now], line);
            let places = times.iter().filter_map(|time| line.by_time.get(time));
            let places: Vec<usize> = places.flatten().copied().collect();
            places.into_iter().any(|at| *line.parts(at) == held)
        };
        match (knows(ours, theirs), knows(theirs, ours)) {
            (true, false) => Some(Side::Local),
            (false, true) => Some(Side::Remote),
            _ => None,
        }
    }
}
