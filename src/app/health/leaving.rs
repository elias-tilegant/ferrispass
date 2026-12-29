//! Which passwords somebody still knows who left on a certain day.
//!
//! Whoever could read the vault on that day knows every password it had until
//! then, also the ones an entry had before and those in the Trash. An entry
//! is
//! - [`Standing::Old`] when its password of today is one of them,
//! - [`Standing::New`] when it is not, and the vault shows that it came
//!   later: the entry had another password before, or there was no entry,
//! - [`Standing::Unknown`] when the vault does not reach back that far. In a
//!   vault that keeps no earlier versions nothing is new: whatever versions it
//!   still has from before, a password can have been replaced without one.
//!
//! The times of the versions decide and not their order in the file, which
//! differs from program to program. A version without a time says that a
//! password was there and not when, so it never makes an entry new.

use std::collections::HashMap;

use chrono::{DateTime, Days, NaiveDate, NaiveTime, TimeDelta, TimeZone, Utc};

use crate::keepass::PasswordState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Old,
    Unknown,
    /// With the time the password was first seen, where the vault says it.
    New(Option<DateTime<Utc>>),
}

/// One entry with its passwords, one in the Trash as well.
pub struct Past<'a> {
    /// Whether it is judged: an entry outside the Trash with a password of its
    /// own.
    pub counts: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub now: PasswordState<'a>,
    pub earlier: Vec<PasswordState<'a>>,
}

impl<'a> Past<'a> {
    fn states(&self) -> impl Iterator<Item = &PasswordState<'a>> {
        self.earlier.iter().chain([&self.now])
    }

    /// When the entry was made, if that can be true: not after its first
    /// version. KeePassXC writes the time at which it opened the file into an
    /// entry that says nothing, and an import can leave such entries.
    fn made_at(&self) -> Option<DateTime<Utc>> {
        let first = self.states().filter_map(|state| state.since).min();
        self.created_at
            .filter(|created| first.is_none_or(|first| *created <= first))
    }
}

/// The first moment after `day` in the calendar of `zone`. What changed
/// during the last day itself may still have been seen.
pub fn end_of<Tz: TimeZone>(day: NaiveDate, zone: &Tz) -> DateTime<Utc> {
    let next = day.checked_add_days(Days::new(1)).unwrap_or(day);
    let midnight = next.and_time(NaiveTime::MIN);
    let local = zone.from_local_datetime(&midnight);
    // In some places the clock skips midnight once a year.
    let after_the_gap = || {
        let later = midnight + TimeDelta::hours(1);
        zone.from_local_datetime(&later).earliest()
    };
    local
        .earliest()
        .or_else(after_the_gap)
        .map_or(midnight.and_utc(), |at| at.with_timezone(&Utc))
}

/// Where a password was seen, over all entries.
#[derive(Clone, Copy, Default)]
struct Seen {
    before: bool,
    /// How many states have it and no time.
    some_time: usize,
}

/// Says for every entry that counts how it stands. `None` for the others, so
/// that the answers are in the places of `pasts`. `keeps_versions` is whether
/// the vault does.
pub fn judge(
    pasts: &[Past<'_>],
    left_at: DateTime<Utc>,
    keeps_versions: bool,
) -> Vec<Option<Standing>> {
    // References into the vault, for as long as this call.
    let mut seen: HashMap<&str, Seen> = HashMap::new();
    for state in pasts.iter().flat_map(Past::states) {
        let seen = seen.entry(state.password).or_default();
        match state.since {
            Some(since) => seen.before |= since < left_at,
            None => seen.some_time += 1,
        }
    }
    pasts
        .iter()
        .map(|past| {
            let seen = seen.get(past.now.password).copied().unwrap_or_default();
            past.counts.then(|| match stand(past, seen, left_at) {
                Standing::New(_) if !keeps_versions => Standing::Unknown,
                standing => standing,
            })
        })
        .collect()
}

/// `seen` is where the password the entry has today was seen.
fn stand(past: &Past<'_>, seen: Seen, left_at: DateTime<Utc>) -> Standing {
    let password = past.now.password;
    if seen.before {
        return Standing::Old;
    }
    // Where only the time of today's state is missing, the versions can still
    // say that it came later.
    let own = usize::from(past.now.since.is_none());
    if seen.some_time > own {
        return Standing::Unknown;
    }
    // From here on the password was not seen before that day.
    let first_seen = past
        .states()
        .filter(|state| state.password == password)
        .filter_map(|state| state.since)
        .min();
    let replaced_another = past.earlier.iter().any(|earlier| {
        earlier.password != password
            && match (earlier.since, first_seen) {
                (Some(since), Some(first_seen)) => since <= first_seen,
                // Every version is older than the entry of today. One from
                // after that day was replaced after it too.
                (Some(since), None) => since >= left_at,
                (None, _) => false,
            }
    });
    let created_at = past.made_at().filter(|created| *created >= left_at);
    if replaced_another || created_at.is_some() {
        Standing::New(first_seen.or(created_at))
    } else {
        Standing::Unknown
    }
}
