//! The earlier versions of an entry and the order they stand in.
//!
//! In memory and in every file this app writes they stand oldest first, as
//! KeePass and KeePassXC have them. The place decides, not the time: a change
//! puts the version it replaces at the back, and the ones at the front go when
//! there are too many. A clock that was ahead once must not make the password
//! somebody just replaced look like the oldest one.
//!
//! Times are asked in two places only, where the place says nothing: to put
//! right a list this app wrote the wrong way round up to 0.9.5
//! ([`put_in_order`]), and to bring together what two copies of a vault each
//! hold alone ([`unite`]).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDateTime;
use keepass::db::{Database, Entry, EntryId, EntryMut, EntryRef, History, Icon, Times};
use sha2::{Digest as _, Sha256};

use super::document::history_cap;
use super::merge::history_version_digest;

/// A history with these versions, given from the oldest to the newest.
fn history_of(versions: Vec<Entry>) -> History {
    let mut history = History::default();
    // `add_entry` puts a version at the front.
    for version in versions.into_iter().rev() {
        history.add_entry(version);
    }
    history
}

/// Put right every list this app wrote the wrong way round. For a database
/// that was just read from a file, where it is not a change and nothing has to
/// be saved because of it, and for one a merge made, so that the list in
/// memory is the one the next device reads from the file.
pub(crate) fn put_in_order(db: &mut Database) {
    db.foreach_entry_mut(|mut entry| {
        let Some(history) = entry.history.as_ref() else {
            return;
        };
        let versions = history.get_entries();
        if let Some(order) = order_of_a_reversed_list(versions, entry.times.last_modification) {
            let versions = order.iter().map(|at| versions[*at].clone()).collect();
            entry.history = Some(history_of(versions));
        }
    });
}

/// Where the versions stand from the oldest to the newest, or `None` for a
/// list that is to stay as it is.
///
/// Up to 0.9.5 this app put a new version at the front, so a list it had a
/// hand in begins with a stretch that runs from newer to older. Only that
/// stretch goes behind the others, by time. A list that begins with older
/// versions came from another program, and where a time goes back further on,
/// a clock was set. A version without a time, or dated after the one the entry
/// has `now`, tells nothing about the order.
///
/// What comes out never begins with such a stretch, so a list is put in order
/// once and stays.
fn order_of_a_reversed_list(versions: &[Entry], now: Option<NaiveDateTime>) -> Option<Vec<usize>> {
    // The epoch is what the fork's merge writes for a time that is missing.
    let time = |at: usize| {
        let time = versions[at].times.last_modification;
        time.filter(|time| *time != Times::epoch())
    };
    let telling: Vec<usize> = (0..versions.len())
        .filter(|at| time(*at).is_some_and(|time| now.is_none_or(|now| time <= now)))
        .collect();
    let steps: Vec<Ordering> = telling
        .windows(2)
        .map(|pair| time(pair[1]).cmp(&time(pair[0])))
        .collect();
    let rise = steps.iter().position(|step| step.is_gt());
    let start = &steps[..rise.unwrap_or(steps.len())];
    let last_fall = start.iter().rposition(|step| step.is_lt())?;
    let front = match rise {
        Some(_) => telling[last_fall + 1],
        None => versions.len(),
    };
    let front_reversed: Vec<usize> = (0..front).rev().collect();
    let rest: Vec<usize> = (front..versions.len()).collect();
    Some(interleave(&rest, &front_reversed, |at| {
        time(at).unwrap_or(NaiveDateTime::MAX)
    }))
}

/// Archive what an entry holds now. Called before every change, in place of
/// the fork's `track_changes`, which puts the version in front of the others.
pub(crate) fn archive(entry: &mut EntryMut<'_>) {
    append(entry);
    keep_the_newest(entry);
}

/// Put what an entry holds now behind its earlier versions.
pub(crate) fn append(entry: &mut EntryMut<'_>) {
    let earlier = entry.history.take().unwrap_or_default();
    let mut versions = earlier.get_entries().clone();
    versions.push(Entry::clone(entry));
    entry.history = Some(history_of(versions));
}

/// Trim every entry's history to the vault's `HistoryMaxItems`. The fork's
/// merge does not, so repeated merges would grow the vault without bound -
/// until the 250 MB save limit refuses to write it at all.
pub(crate) fn enforce_limits(db: &mut Database) {
    db.foreach_entry_mut(|mut entry| keep_the_newest(&mut entry));
}

/// Drop as many as are over the vault's `HistoryMaxItems`: first second copies
/// of a version, which merges up to 0.9.5 left behind, then the ones at the
/// front.
// ponytail: HistoryMaxSize (byte cap) is not enforced, only the item count;
// add it if vaults with huge notes/attachment history show up in practice.
fn keep_the_newest(entry: &mut EntryMut<'_>) {
    let now = entry.as_ref();
    let held = now.history.as_ref().map_or(0, |h| h.get_entries().len());
    let Some(cap) = history_cap(now.database()).filter(|cap| held > *cap) else {
        return;
    };
    let mut seen = HashSet::new();
    let mut only_copy: Vec<bool> = keys(&now)
        .into_iter()
        .rev()
        .map(|key| seen.insert(key))
        .collect();
    only_copy.reverse();
    let mut places: Vec<usize> = (0..held).collect();
    places.sort_by_key(|at| only_copy[*at]);
    let mut kept = places.split_off(held - cap);
    kept.sort_unstable();
    let versions = kept.into_iter().filter_map(|at| now.historical(at));
    let versions = versions.map(|version| Entry::clone(&version)).collect();
    entry.history = Some(history_of(versions));
}

/// What tells one version of an entry from every other: the second it was
/// made in and a digest of all it holds, the same in every copy of the vault.
type Key = (NaiveDateTime, [u8; 32]);

/// Stricter than the report about a merge, which leaves out markers and the
/// former group: a version that differs in one of them is a version.
fn key(version: &EntryRef<'_>) -> Key {
    let plugin_data: BTreeMap<_, _> = version.custom_data.iter().collect();
    let mut hasher = Sha256::new();
    hasher.update(history_version_digest(version));
    hasher.update(format!(
        "{plugin_data:?}{:?}",
        version.previous_parent_group
    ));
    // The fork's merge gives a version without a time the epoch.
    let time = version.times.last_modification.unwrap_or_else(Times::epoch);
    (time, hasher.finalize().into())
}

fn keys(entry: &EntryRef<'_>) -> Vec<Key> {
    (0..)
        .map_while(|at| entry.historical(at))
        .map(|version| key(&version))
        .collect()
}

/// What the history of an entry is to be after a merge.
pub(crate) enum Settled {
    /// The other copy adds nothing, so the list stays as it is.
    AsItWas(Option<History>),
    InThisOrder(Vec<Key>),
}

/// Settle the histories of the entries both copies hold, before the fork
/// merges them. Its own union goes by time alone, puts some versions in twice
/// and comes out in another order for each side.
pub(crate) fn settle(ours: &Database, theirs: &Database) -> Vec<(EntryId, Settled)> {
    // The number of an attachment or a picture means something in its own
    // database only, so a list with one is compared by its contents.
    let plain = |entry: &EntryRef<'_>| {
        (0..)
            .map_while(|at| entry.historical(at))
            .all(|v| v.attachments().next().is_none() && !matches!(v.icon(), Some(Icon::Custom(_))))
    };
    let settle_one = |our: &EntryRef<'_>, their: &EntryRef<'_>| {
        if our.history != their.history || !plain(our) {
            let ours = keys(our);
            let united = unite(&ours, &keys(their));
            if united != ours {
                return Settled::InThisOrder(united);
            }
        }
        Settled::AsItWas(our.history.clone())
    };
    ours.iter_all_entries()
        .filter_map(|our| Some((our.id(), settle_one(&our, &theirs.entry(our.id())?))))
        .collect()
}

/// Give the entries of a merged database the histories settled before. The
/// merge has brought every version across. What it holds beyond them is the
/// one it replaced, once more or although the new one shows the same.
pub(crate) fn apply(merged: &mut Database, histories: Vec<(EntryId, Settled)>) {
    for (id, settled) in histories {
        let Some(mut entry) = merged.entry_mut(id) else {
            continue;
        };
        entry.history = match settled {
            Settled::AsItWas(history) => history,
            Settled::InThisOrder(order) => {
                let now = entry.as_ref();
                let mut versions: HashMap<Key, Entry> = (0..)
                    .map_while(|at| now.historical(at))
                    .map(|version| (key(&version), Entry::clone(&version)))
                    .collect();
                let settled: Vec<Entry> = order
                    .iter()
                    .filter_map(|key| versions.remove(key))
                    .collect();
                debug_assert_eq!(settled.len(), order.len(), "a version got lost");
                Some(history_of(settled))
            }
        };
    }
}

/// One order for the versions two copies hold, the same whichever comes
/// first, so that two devices end with the same file.
///
/// What both hold keeps the order both have it in. Where they disagree, the
/// copy that holds more counts, because a merge made it, and of two as long
/// the one with the older version at the first difference. A version only one
/// copy holds stays between the neighbors it has there.
fn unite(ours: &[Key], theirs: &[Key]) -> Vec<Key> {
    let (ours, theirs) = (once_each(ours), once_each(theirs));
    let common: HashSet<Key> = {
        let ours: HashSet<Key> = ours.iter().copied().collect();
        theirs
            .iter()
            .copied()
            .filter(|key| ours.contains(key))
            .collect()
    };
    let shared = |side: &[Key]| -> Vec<Key> {
        side.iter()
            .copied()
            .filter(|key| common.contains(key))
            .collect()
    };
    let shared = match ours.len().cmp(&theirs.len()) {
        Ordering::Greater => shared(&ours),
        Ordering::Less => shared(&theirs),
        Ordering::Equal => shared(&ours).min(shared(&theirs)),
    };
    let (mut our_gaps, mut their_gaps) = (
        ours.split(|key| common.contains(key)),
        theirs.split(|key| common.contains(key)),
    );
    let mut united = Vec::new();
    for at in 0..=shared.len() {
        let gap = (our_gaps.next(), their_gaps.next());
        united.extend(interleave(
            gap.0.unwrap_or_default(),
            gap.1.unwrap_or_default(),
            made,
        ));
        united.extend(shared.get(at));
    }
    united
}

/// A list without second copies. The later one stays.
fn once_each(versions: &[Key]) -> Vec<Key> {
    let mut seen = HashSet::new();
    let mut once: Vec<Key> = versions.iter().rev().copied().collect();
    once.retain(|key| seen.insert(*key));
    once.reverse();
    once
}

/// When a version was made, as far as its key can tell. The digest settles
/// what two copies hold of the same second, the same way for both.
fn made(key: Key) -> Key {
    if key.0 == Times::epoch() {
        (NaiveDateTime::MAX, key.1)
    } else {
        key
    }
}

/// Two lists as one, by the time their versions were made, each in its own
/// order. At the same time the first list goes first.
///
/// Nothing is newer than what comes after it. A version whose time says so
/// was made with a clock ahead and counts as old as the next one, like one
/// that has no time at all.
fn interleave<T: Copy, M: Ord + Copy>(first: &[T], second: &[T], made: impl Fn(T) -> M) -> Vec<T> {
    let mut all: Vec<(M, T)> = Vec::with_capacity(first.len() + second.len());
    for list in [second, first] {
        let mut next = None;
        for version in list.iter().rev() {
            let own = made(*version);
            let counts_as = next.map_or(own, |next| own.min(next));
            next = Some(counts_as);
            all.push((counts_as, *version));
        }
    }
    // Pushed from the back, so this is the first list and then the second.
    all.reverse();
    all.sort_by_key(|(counts_as, _)| *counts_as);
    all.into_iter().map(|(_, version)| version).collect()
}
