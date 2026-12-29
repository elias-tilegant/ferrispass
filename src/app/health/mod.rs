//! What the page "Security" finds in the open vaults.
//!
//! [`check`] goes through the entries once and says which of them need care,
//! why, and in which order. It is a pure function: the entries are lent to it,
//! the passwords as references into the vaults, and what comes out holds
//! numbers and places in the list it was given. No password, and nothing made
//! from one, outlives the call.
//!
//! - [`logins`] says which entries with one password are one login. Only a
//!   password of two logins is a password used twice.
//! - [`leaving`] says which passwords somebody who leaves still knows.
//! - [`notes`] is what stays on this Mac about a vault: the notices that are
//!   hidden there and the last day of somebody who leaves.
//!
//! `app::state::health` calls all of it for the vaults that are open.

pub mod leaving;
pub(in crate::app) mod logins;
pub mod notes;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use chrono::{DateTime, TimeZone, Utc};

use crate::app::kinds::{EntryKind, classify};
use crate::domain::{ByName, Strength, VaultEntry};

/// How many days before its date an entry says that it expires. Two weeks
/// leave time to ask somebody for a new password.
pub const SOON_DAYS: i64 = 14;

/// A password of digits up to this length is a code when nothing says where
/// one signs in with it.
const LONGEST_CODE: usize = 8;

/// Why an entry needs care, the most urgent reason first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    Expired,
    ExpiresSoon,
    Reused,
    Guessable,
}

impl Reason {
    pub const ALL: [Self; 4] = [
        Self::Expired,
        Self::ExpiresSoon,
        Self::Reused,
        Self::Guessable,
    ];
}

/// Where an entry stands with its date, counted in days of the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// It expired so many days ago, 0 being earlier today.
    Since(u64),
    /// It expires in so many days, 0 being later today.
    In(u64),
}

/// How an entry stands with its date at `now`. `None` without a date and
/// while it is further away than [`SOON_DAYS`].
pub fn due<Tz: TimeZone>(at: Option<DateTime<Utc>>, now: &DateTime<Tz>) -> Option<Due> {
    let at = at?;
    let day = at.with_timezone(&now.timezone()).date_naive();
    let days = (day - now.date_naive()).num_days();
    if at <= *now {
        Some(Due::Since(days.unsigned_abs()))
    } else {
        (days <= SOON_DAYS).then_some(Due::In(days.unsigned_abs()))
    }
}

/// How far the estimate of a password is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Estimate {
    /// There is nothing to estimate: no password of its own, or a code that
    /// cannot be longer ([`has_a_password_to_estimate`]).
    None,
    /// Not known yet, or no longer: the entry changed after the estimate. What
    /// it said then is there until the next one, so that a password that was
    /// easy to guess is not called better because of a new title.
    Pending(Option<Strength>),
    Done(Strength),
}

impl Estimate {
    fn strength(self) -> Option<Strength> {
        match self {
            Self::None => None,
            Self::Pending(before) => before,
            Self::Done(strength) => Some(strength),
        }
    }
}

/// One entry to check. Entries in the Trash are not handed in.
#[derive(Clone, Copy)]
pub struct Checked<'a> {
    /// Which of the open vaults it is in.
    pub vault: usize,
    pub entry: &'a VaultEntry,
    /// Its own password, not one it refers to.
    pub password: Option<&'a str>,
    pub expires_at: Option<DateTime<Utc>>,
    pub estimate: Estimate,
    /// Somebody has hidden the notice of this entry.
    pub hidden: bool,
}

/// An entry that needs care. Entries are named by their place in the slice
/// [`check`] was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub at: usize,
    /// All reasons, the most urgent first. The entry stands under that one.
    pub reasons: Vec<Reason>,
    pub due: Option<Due>,
    pub shared: Option<Shared>,
    pub production: bool,
}

impl Finding {
    pub fn reason(&self) -> Reason {
        self.reasons[0]
    }
}

/// The other logins that have the same password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shared {
    /// The first of all that hold the password. Entries with one password
    /// have the same one here.
    pub set: usize,
    /// The first two of them, one entry for each login.
    pub with: Vec<usize>,
    /// How many logins there are besides this one.
    pub others: usize,
}

/// What [`check`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    /// In the order of the list: by reason, and inside each as its people
    /// would go about it.
    pub shown: Vec<Finding>,
    /// The same for the entries whose notice is hidden.
    pub hidden: Vec<Finding>,
    pub entries: usize,
    /// How many passwords still wait for their estimate.
    pub pending: usize,
}

#[cfg(test)]
thread_local! {
    static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often a test has gone through the entries so far.
#[cfg(test)]
pub(crate) fn checks_run() -> usize {
    CHECKS.get()
}

/// Goes through `entries` and says which need care at `now`.
pub fn check<Tz: TimeZone>(entries: &[Checked<'_>], now: &DateTime<Tz>) -> Findings {
    #[cfg(test)]
    CHECKS.set(CHECKS.get() + 1);
    let shared = same_password(entries);
    let mut found: Vec<Finding> = entries
        .iter()
        .zip(shared)
        .enumerate()
        .filter_map(|(at, (checked, shared))| finding(at, checked, shared, now))
        .collect();
    in_order(&mut found, entries);
    let (hidden, shown) = found
        .into_iter()
        .partition(|finding| entries[finding.at].hidden);
    let waits = |entry: &&Checked<'_>| matches!(entry.estimate, Estimate::Pending(_));
    Findings {
        shown,
        hidden,
        entries: entries.len(),
        pending: entries.iter().filter(waits).count(),
    }
}

fn finding<Tz: TimeZone>(
    at: usize,
    checked: &Checked<'_>,
    shared: Option<Shared>,
    now: &DateTime<Tz>,
) -> Option<Finding> {
    let due = due(checked.expires_at, now);
    let guessable = matches!(
        checked.estimate.strength(),
        Some(Strength::Weak | Strength::Fair)
    );
    let holds = |reason: &Reason| match reason {
        Reason::Expired => matches!(due, Some(Due::Since(_))),
        Reason::ExpiresSoon => matches!(due, Some(Due::In(_))),
        Reason::Reused => shared.is_some(),
        Reason::Guessable => guessable,
    };
    let reasons: Vec<Reason> = Reason::ALL.into_iter().filter(holds).collect();
    (!reasons.is_empty()).then(|| Finding {
        at,
        reasons,
        due,
        shared,
        production: classify(checked.entry, None).is_production(),
    })
}

/// For each entry the other logins that have its password.
///
/// The passwords are compared where they are. The map lives as long as this
/// call and holds references into the vaults.
fn same_password(entries: &[Checked<'_>]) -> Vec<Option<Shared>> {
    let mut by_password: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, checked) in entries.iter().enumerate() {
        if let Some(password) = checked.password {
            by_password.entry(password).or_default().push(at);
        }
    }
    let mut shared = vec![None; entries.len()];
    for mut holders in by_password.into_values().filter(|them| them.len() > 1) {
        holders.sort_by_cached_key(|at| (ByName::of(&entries[*at].entry.title), *at));
        let logins = logins::logins(holders.iter().map(|at| entries[*at].entry));
        // The first entry of each login, in the order of their numbers.
        let mut first: Vec<usize> = Vec::new();
        for (holder, login) in holders.iter().zip(&logins) {
            if *login == first.len() {
                first.push(*holder);
            }
        }
        if first.len() < 2 {
            continue;
        }
        for (holder, login) in holders.iter().zip(&logins) {
            let others = first.iter().enumerate();
            let with = others
                .filter(|(other, _)| other != login)
                .map(|(_, first)| *first)
                .take(2)
                .collect();
            shared[*holder] = Some(Shared {
                set: first[0],
                with,
                others: first.len() - 1,
            });
        }
    }
    shared
}

/// Puts the findings in the order of the list: by reason, then
/// - expired: production first, then the longest expired,
/// - expires soon: the next date first,
/// - reused: entries with one password next to each other,
/// - easy to guess: the easiest first,
///
/// and by title where that leaves a choice.
fn in_order(found: &mut [Finding], entries: &[Checked<'_>]) {
    let place = places_by_title(found, entries);
    found.sort_by_key(|finding| {
        let checked = &entries[finding.at];
        let reason = finding.reason();
        let dated = matches!(reason, Reason::Expired | Reason::ExpiresSoon);
        let set = finding.shared.as_ref().filter(|_| reason == Reason::Reused);
        let set = set.map(|shared| place[&shared.set]);
        (
            reason,
            reason == Reason::Expired && !finding.production,
            dated.then_some(checked.expires_at),
            set,
            reason == Reason::Guessable && checked.estimate.strength() != Some(Strength::Weak),
            place[&finding.at],
        )
    });
}

/// Where each entry that stands in the list, or that a set is named after,
/// comes by its title, and by its place in the vaults where two have the same
/// one. A number, because the title of a set would be there once for each of
/// its entries.
fn places_by_title(found: &[Finding], entries: &[Checked<'_>]) -> HashMap<usize, usize> {
    let sets = found.iter().filter_map(|finding| finding.shared.as_ref());
    let mut named: Vec<usize> = found.iter().map(|finding| finding.at).collect();
    named.extend(sets.map(|shared| shared.set));
    named.sort_unstable();
    named.dedup();
    // It leaves entries with the same title as they were.
    named.sort_by_cached_key(|at| ByName::of(&entries[*at].entry.title));
    named.into_iter().zip(0..).collect()
}

/// Whether the password of `entry` is one to estimate. The PIN of a card, the
/// code of a door or of a phone is as long as it may be, and nobody is helped
/// by hearing that it is short.
pub fn has_a_password_to_estimate(entry: &VaultEntry, password: &str) -> bool {
    !is_card(entry) && !is_code(entry, password)
}

/// A bank card by its fields: a check number, or the number together with a
/// PIN or a holder.
fn is_card(entry: &VaultEntry) -> bool {
    has_field(entry, "CVV")
        || (has_field(entry, "Number") && (has_field(entry, "PIN") || has_field(entry, "Holder")))
}

/// Digits, a few of them, and nothing that says where one would sign in: no
/// address, no user, no network, no system. The same digits for a website are
/// a password somebody could make longer.
fn is_code(entry: &VaultEntry, password: &str) -> bool {
    reads_like_a_code(password, &entry.username, &entry.url)
        && matches!(classify(entry, None), EntryKind::Web(_))
}

/// The part of it that a form can tell while somebody types.
pub fn reads_like_a_code(password: &str, username: &str, url: &str) -> bool {
    password.len() <= LONGEST_CODE
        && password.bytes().all(|byte| byte.is_ascii_digit())
        && username.trim().is_empty()
        && url.trim().is_empty()
}

fn has_field(entry: &VaultEntry, name: &str) -> bool {
    field(entry, name).is_some()
}

/// The value of an extra field, whatever the case of its name. `None` for one
/// that is empty.
fn field<'a>(entry: &'a VaultEntry, name: &str) -> Option<&'a str> {
    entry
        .custom_fields
        .iter()
        .find(|field| field.key.trim().eq_ignore_ascii_case(name))
        .map(|field| field.value.trim())
        .filter(|value| !value.is_empty())
}
