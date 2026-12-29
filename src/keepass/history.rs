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
use keepass::db::{
    AttachmentId, CustomIconId, Database, Entry, EntryId, EntryMut, EntryRef, History, Times,
};
use sha2::{Digest as _, Sha256};

use super::document::history_cap;
use super::merge::answered::{drop_answers, is_answer};
use super::merge::{Contents, Side, history_version_digest};

/// A history with these versions, given from the oldest to the newest.
pub(crate) fn history_of(versions: Vec<Entry>) -> History {
    // `add_entry` puts one version in front of all others, which takes minutes
    // for the longest list a small file can hold.
    History::from(versions)
}

/// The earlier versions of an entry from the one the last change replaced to
/// the oldest.
#[cfg(test)]
pub(super) fn newest_first(entry: &Entry) -> impl Iterator<Item = &Entry> {
    let history = entry.history.iter();
    history.flat_map(|history| history.get_entries().iter().rev())
}

/// The same from the oldest on, as versions of a database: what their
/// attachments and pictures are can be looked up there. In the order the list
/// is going to have, also where nobody has put it right yet.
pub(super) fn oldest_first<'a>(entry: &'a EntryRef<'_>) -> Vec<EntryRef<'a>> {
    let versions = entry.history.as_ref().map_or(&[][..], |h| h.get_entries());
    let order = order_of_a_reversed_list(versions, entry.times.last_modification);
    let order = order.unwrap_or_else(|| (0..versions.len()).collect());
    let versions = order.into_iter().filter_map(|at| entry.historical(at));
    versions.collect()
}

/// Whether what an entry holds now on the side that loses is going to be among
/// its earlier versions after a merge. `is_mixed` if what the other side holds
/// becomes one as well.
pub(super) fn would_stay(
    [ours, theirs]: [&EntryRef<'_>; 2],
    loses: Side,
    is_mixed: bool,
    [here, there]: &mut [Contents; 2],
) -> bool {
    let caps = [ours, theirs].map(|entry| history_cap(entry.database()).unwrap_or(usize::MAX));
    let now = [key(ours, here), key(theirs, there)];
    // The merge puts a list right before it drops anything.
    let mut lists = [(ours, here), (theirs, there)].map(|(entry, contents)| {
        let earlier = oldest_first(entry);
        earlier
            .iter()
            .map(|it| key(it, contents))
            .collect::<Vec<_>>()
    });
    let lost = usize::from(loses == Side::Remote);
    for side in 0..2 {
        if side == lost || is_mixed {
            lists[side].push(now[side]);
        }
    }
    let limit = caps[0].min(caps[1]);
    let united = unite_within(limit, &lists[0], &lists[1]);
    united.iter().rev().take(limit).any(|key| *key == now[lost])
}

/// Take an entry out of the database and leave the record that it was deleted.
/// Nothing of its history stays, so the order the library's own call puts it
/// in does not matter here.
#[allow(clippy::disallowed_methods)]
pub(crate) fn delete(mut entry: EntryMut<'_>) {
    entry.track_changes().remove();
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
/// One list of another program is taken for ours: a clock ran ahead, that
/// version has come to the front, and the entry has a later time by now. The
/// list is turned once and stays so. That costs the place of a version and not
/// the version, but with a full history the one after it is dropped first, in
/// place of the one the clock had dated ahead. The file does not say who wrote
/// it, so the two cannot be told apart.
///
/// What comes out never begins with such a stretch, so a list is put in order
/// once and stays.
fn order_of_a_reversed_list(versions: &[Entry], now: Option<NaiveDateTime>) -> Option<Vec<usize>> {
    // The epoch is what the fork's merge writes for a time that is missing.
    let known = |time: Option<NaiveDateTime>| time.filter(|time| *time != Times::epoch());
    let time = |at: usize| known(versions[at].times.last_modification);
    let now = known(now);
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
    enforce_limit(entry);
}

/// Put what an entry holds now behind its earlier versions.
pub(crate) fn append(entry: &mut EntryMut<'_>) {
    let earlier = entry.history.take().unwrap_or_default();
    let mut versions = earlier.get_entries().clone();
    versions.push(Entry::clone(entry));
    entry.history = Some(history_of(versions));
    without_answers(entry);
}

/// What somebody has answered belongs to the entry and not to one of its
/// versions. Two copies of one version would differ in it.
pub(super) fn without_answers(entry: &mut EntryMut<'_>) {
    let has_one = |version: &Entry| version.custom_data.keys().any(|key| is_answer(key));
    let Some(earlier) = entry.history.as_mut() else {
        return;
    };
    if !earlier.get_entries().iter().any(has_one) {
        return;
    }
    let mut versions = earlier.get_entries().clone();
    for version in &mut versions {
        drop_answers(&mut version.custom_data);
    }
    entry.history = Some(history_of(versions));
}

/// Drop the versions of an entry that are over the limit of the vault, for one
/// that got its list in another way than by [`archive`].
pub(crate) fn enforce_limit(entry: &mut EntryMut<'_>) {
    keep_the_newest(entry, &mut Contents::default());
}

/// The place of the earlier version with this number, counted from the newest.
pub(crate) fn place_of(entry: &Entry, number: usize) -> Option<usize> {
    let held = entry.history.as_ref()?.get_entries().len();
    held.checked_sub(number)?.checked_sub(1)
}

/// Archive what an entry holds now, before it gets back what its earlier
/// version `number` holds.
pub(crate) fn archive_before_bringing_back(entry: &mut EntryMut<'_>, number: usize) {
    let stay = stay_when_brought_back(&entry.as_ref(), number);
    append(entry);
    let Some((_, stay)) = stay else {
        return;
    };
    let earlier = entry.history.take().unwrap_or_default();
    let versions = earlier.get_entries();
    let versions = stay.into_iter().filter_map(|at| versions.get(at).cloned());
    entry.history = Some(history_of(versions.collect()));
}

/// What [`archive_before_bringing_back`] lets go of because of the limit of
/// the vault: whether what the entry holds now, and how many of the other
/// versions. What is still there in another version is not lost, nor what the
/// entry is going to hold.
pub(crate) fn lost_by_bringing_back(entry: &EntryRef<'_>, number: usize) -> (bool, usize) {
    let Some((versions, stay)) = stay_when_brought_back(entry, number) else {
        return (false, 0);
    };
    let now = versions.len() - 1;
    let brought_back = place_of(entry, number).map(|at| versions[at].1);
    let there = stay.iter().map(|at| versions[*at].1);
    let there: HashSet<_> = there.chain(brought_back).chain([versions[now].1]).collect();
    let lost = versions.iter().map(|version| version.1);
    let lost: HashSet<_> = lost.filter(|held| !there.contains(held)).collect();
    (!stay.contains(&now), lost.len())
}

/// The versions of an entry with what it holds now as the last one, and the
/// places of those that stay when it gets back what version `number` holds.
/// `None` if all of them do.
///
/// In a history that is full that version makes room, with every other one
/// that holds the same, and not the oldest: the entry holds it from then on,
/// all but where it is found, so nothing is gone.
fn stay_when_brought_back(entry: &EntryRef<'_>, number: usize) -> Option<(Vec<Key>, Vec<usize>)> {
    let cap = history_cap(entry.database())?;
    let earlier = entry.history.as_ref().map_or(0, |h| h.get_entries().len());
    let mut over = (earlier + 1).checked_sub(cap).filter(|over| *over > 0)?;
    let mut contents = Contents::default();
    let mut versions = keys(entry, &mut contents);
    versions.push(key(entry, &mut contents));
    let back = place_of(entry, number).map(|at| versions[at].1);
    let mut stay: Vec<usize> = (0..versions.len()).collect();
    stay.retain(|at| {
        let goes = over > 0 && Some(versions[*at].1) == back;
        over -= usize::from(goes);
        !goes
    });
    let left = the_only_or_the_newest(stay.iter().map(|at| Some(versions[*at])));
    let kept = places_with_room(&left, cap).into_iter();
    let stay = kept.map(|at| stay[at]).collect();
    Some((versions, stay))
}

/// What tells an entry with all its earlier versions from the same one after
/// any change. Not from one in another folder.
pub(crate) fn fingerprint(entry: &EntryRef<'_>) -> [u8; 32] {
    let mut contents = Contents::default();
    let mut hasher = Sha256::new();
    let now = key(entry, &mut contents);
    for (time, held) in std::iter::once(now).chain(keys(entry, &mut contents)) {
        hasher.update(time.and_utc().timestamp().to_le_bytes());
        hasher.update(held);
    }
    hasher.finalize().into()
}

/// Trim every entry's history to the vault's `HistoryMaxItems`. The fork's
/// merge does not, so repeated merges would grow the vault without bound -
/// until the 250 MB save limit refuses to write it at all.
pub(crate) fn enforce_limits(db: &mut Database) {
    let mut contents = Contents::default();
    db.foreach_entry_mut(|mut entry| keep_the_newest(&mut entry, &mut contents));
}

/// Drop as many as are over the vault's `HistoryMaxItems`.
// ponytail: HistoryMaxSize (byte cap) is not enforced, only the item count;
// add it if vaults with huge notes/attachment history show up in practice.
fn keep_the_newest(entry: &mut EntryMut<'_>, contents: &mut Contents) {
    let now = entry.as_ref();
    let held = now.history.as_ref().map_or(0, |h| h.get_entries().len());
    let Some(cap) = history_cap(now.database()).filter(|cap| held > *cap) else {
        return;
    };
    let kept = places_with_room(&only_copies(&now, contents), cap);
    let versions = kept.into_iter().filter_map(|at| now.historical(at));
    let versions = versions.map(|version| Entry::clone(&version)).collect();
    entry.history = Some(history_of(versions));
}

/// Whether each version, from the oldest to the newest, is the only copy or the
/// newest one. This runs with every change of an entry whose list is full, and
/// its files can be large. So it looks only at versions that share their second
/// with another one, as no others can be copies.
fn only_copies(entry: &EntryRef<'_>, contents: &mut Contents) -> Vec<bool> {
    let mut made_then: HashMap<NaiveDateTime, usize> = HashMap::new();
    for version in earlier(entry) {
        *made_then.entry(time_of(&version)).or_default() += 1;
    }
    let versions: Vec<EntryRef<'_>> = earlier(entry).collect();
    the_only_or_the_newest(versions.iter().map(|version| {
        let is_alone = made_then.get(&time_of(version)) == Some(&1);
        (!is_alone).then(|| key(version, contents))
    }))
}

/// The same for versions with these keys. `None` is one that no other can be a
/// copy of.
fn the_only_or_the_newest(keys: impl DoubleEndedIterator<Item = Option<Key>>) -> Vec<bool> {
    let mut seen = HashSet::new();
    let newest_first = keys.rev();
    let newest_first = newest_first.map(|key| key.is_none_or(|key| seen.insert(key)));
    let mut only_copy: Vec<bool> = newest_first.collect();
    only_copy.reverse();
    only_copy
}

/// The places of the versions that stay when there is room for `cap` of them.
/// The list says of each, from the oldest to the newest, whether it is the
/// only copy or the newest one. The others go first.
pub(crate) fn places_with_room(only_copy: &[bool], cap: usize) -> Vec<usize> {
    let mut places: Vec<usize> = (0..only_copy.len()).collect();
    places.sort_by_key(|at| only_copy[*at]);
    let mut kept = places.split_off(places.len().saturating_sub(cap));
    kept.sort_unstable();
    kept
}

/// What tells one version of an entry from every other: the second it was
/// made in and a digest of all it holds, the same in every copy of the vault.
type Key = (NaiveDateTime, [u8; 32]);

/// Stricter than the report about a merge, which leaves out markers and the
/// former group: a version that differs in one of them is a version. But not
/// one with another answer, see [`without_answers`]. The entry without an
/// unsaved edit goes by the same parts, see `Version::is_a_copy_of` there.
fn key(version: &EntryRef<'_>, contents: &mut Contents) -> Key {
    let plugin_data = version.custom_data.iter();
    let plugin_data: BTreeMap<_, _> = plugin_data.filter(|(key, _)| !is_answer(key)).collect();
    let mut hasher = Sha256::new();
    hasher.update(history_version_digest(version, contents));
    hasher.update(format!(
        "{plugin_data:?}{:?}",
        version.previous_parent_group
    ));
    (time_of(version), hasher.finalize().into())
}

/// The fork's merge gives a version without a time the epoch.
fn time_of(version: &Entry) -> NaiveDateTime {
    version.times.last_modification.unwrap_or_else(Times::epoch)
}

/// Whether two versions hold the same, whenever they were made. With what is
/// known of the contents of the database each is from.
pub(crate) fn hold_the_same(
    one: &EntryRef<'_>,
    other: &EntryRef<'_>,
    [here, there]: &mut [Contents; 2],
) -> bool {
    key(one, here).1 == key(other, there).1
}

/// A digest of what the entry holds now and of each of its earlier versions,
/// whenever they were made.
#[cfg(test)]
pub(crate) fn digests(entry: &EntryRef<'_>) -> Vec<[u8; 32]> {
    let mut contents = Contents::default();
    let now = key(entry, &mut contents);
    let all = std::iter::once(now).chain(keys(entry, &mut contents));
    all.map(|(_, held)| held).collect()
}

fn keys(entry: &EntryRef<'_>, contents: &mut Contents) -> Vec<Key> {
    earlier(entry)
        .map(|version| key(&version, contents))
        .collect()
}

fn earlier<'a>(entry: &'a EntryRef<'_>) -> impl Iterator<Item = EntryRef<'a>> {
    (0..).map_while(|at| entry.historical(at))
}

/// What the history of an entry is to be after a merge.
pub(crate) enum Settled {
    /// The other copy adds nothing, no limit takes anything away, and the
    /// merge replaces nothing because both are of one time, so the list stays
    /// as it is.
    AsItWas(Option<History>),
    /// What each copy holds, ours first. The order follows after the merge,
    /// when the vault has the limit it is going to have. And when each version
    /// was moved, because two copies of one version can say different things:
    /// the later move counts, on every device.
    Together([Vec<Key>; 2], Moved),
}

type Moved = HashMap<Key, Option<NaiveDateTime>>;

/// When the versions behind these keys were moved, together with what is known
/// already. Gives back whether that is news for one of them.
fn note_moves(moved: &mut Moved, entry: &EntryRef<'_>, keys: &[Key]) -> bool {
    let mut is_news = false;
    for (key, version) in keys.iter().zip(earlier(entry)) {
        let at = version.times.location_changed;
        let known = moved.entry(*key).or_insert(at);
        if *known < at {
            *known = at;
            is_news = true;
        }
    }
    is_news
}

/// The number of an attachment or a picture means something in its own database
/// only. Whether it stands for the same in the other one, looked up once for
/// each.
#[derive(Default)]
pub(super) struct SameNumbers {
    attachments: HashMap<AttachmentId, bool>,
    pictures: HashMap<CustomIconId, bool>,
}

impl SameNumbers {
    /// Whether both have the same earlier versions in the same order. Most
    /// entries of a vault do, and that is found without a digest of each.
    pub(super) fn are_equal(&mut self, our: &EntryRef<'_>, their: &EntryRef<'_>) -> bool {
        let other = their.database();
        our.history == their.history
            && earlier(our).all(|version| {
                let has_same_picture = version.custom_icon().is_none_or(|ours| {
                    *self.pictures.entry(ours.id()).or_insert_with(|| {
                        let theirs = other.custom_icon(ours.id());
                        theirs.is_some_and(|theirs| ours.data == theirs.data)
                    })
                });
                has_same_picture
                    && version.attachments().all(|ours| {
                        *self.attachments.entry(ours.id()).or_insert_with(|| {
                            let theirs = other.attachment(ours.id());
                            theirs.is_some_and(|theirs| ours.data == theirs.data)
                        })
                    })
            })
    }
}

/// Settle the histories of the entries both copies hold, before the fork
/// merges them. Its own union goes by time alone, puts some versions in twice
/// and comes out in another order for each side.
pub(crate) fn settle(ours: &Database, theirs: &Database) -> Vec<(EntryId, Settled)> {
    let mut same = SameNumbers::default();
    let (mut our_contents, mut their_contents) = (Contents::default(), Contents::default());
    // The merged vault has one of the two limits.
    let limits = [ours, theirs].map(|db| history_cap(db).unwrap_or(usize::MAX));
    let limit = limits[0].min(limits[1]);
    let mut settle_one = |our: &EntryRef<'_>, their: &EntryRef<'_>| {
        let one_time = our.times.last_modification == their.times.last_modification;
        // The merge gives a version without a time the epoch. Both copies get
        // that, or each would keep its own.
        let dated = our.history.as_ref().is_none_or(|history| {
            let mut versions = history.get_entries().iter();
            versions.all(|version| version.times.last_modification.is_some())
        });
        let untouched = one_time && dated;
        if !untouched || !same.are_equal(our, their) {
            let ours = keys(our, &mut our_contents);
            let theirs = keys(their, &mut their_contents);
            let mut moved = Moved::new();
            note_moves(&mut moved, our, &ours);
            let moved_since = note_moves(&mut moved, their, &theirs);
            if unite(&ours, &theirs) != ours || !untouched || moved_since || ours.len() > limit {
                return Settled::Together([ours, theirs], moved);
            }
        }
        Settled::AsItWas(our.history.clone())
    };
    ours.iter_all_entries()
        .filter_map(|our| Some((our.id(), settle_one(&our, &theirs.entry(our.id())?))))
        .collect()
}

/// Give the entries of a merged database the histories settled before.
///
/// A clumsy order costs nothing here, a lost version is gone for good.
/// So what the merge has archived beyond the settled list is kept, at the
/// place its time gives it, unless a settled version or the entry itself holds
/// the same. It often does: the version that lost a conflict is archived with
/// its own time before the merge, and by the fork with a stand-in. And where a
/// settled version is not to be found, the entry keeps all the merge has made.
pub(crate) fn apply(merged: &mut Database, histories: Vec<(EntryId, Settled)>) {
    let mut contents = Contents::default();
    let limit = history_cap(merged).unwrap_or(usize::MAX);
    for (id, settled) in histories {
        let Some(mut entry) = merged.entry_mut(id) else {
            continue;
        };
        let (order, moved) = match settled {
            Settled::AsItWas(history) => {
                entry.history = history;
                continue;
            }
            Settled::Together([ours, theirs], moved) => {
                (unite_within(limit, &ours, &theirs), moved)
            }
        };
        let now = entry.as_ref();
        let found = keys(&now, &mut contents);
        let place_of: HashMap<Key, usize> = found.iter().copied().zip(0..).collect();
        let settled: Option<Vec<usize>> =
            order.iter().map(|key| place_of.get(key).copied()).collect();
        let places = if let Some(settled) = settled {
            let mut held: HashSet<[u8; 32]> = order.iter().map(|key| key.1).collect();
            held.insert(key(&now, &mut contents).1);
            let mut beyond: Vec<usize> = place_of
                .into_iter()
                .filter(|(key, _)| !held.contains(&key.1))
                .map(|(_, at)| at)
                .collect();
            beyond.sort_unstable_by_key(|at| made(found[*at]));
            interleave(&settled, &beyond, |at| made(found[at]))
        } else {
            // The fork's list, which begins with the newest.
            (0..found.len()).rev().collect()
        };
        let versions = places.into_iter().filter_map(|at| {
            let version = now.historical(at)?;
            let mut version = Entry::clone(&version);
            let last = moved.get(&found[at]).copied().flatten();
            version.times.location_changed = version.times.location_changed.max(last);
            Some(version)
        });
        let versions = versions.collect();
        entry.history = Some(history_of(versions));
    }
}

/// As [`unite`], with the versions the limit is going to drop in front.
///
/// Those have no say in the order of the ones that stay. A file can hold some
/// that this device has dropped before, and when they counted, the same few
/// versions could change places at every sync and be saved every time.
fn unite_within(limit: usize, ours: &[Key], theirs: &[Key]) -> Vec<Key> {
    let mut united = unite(ours, theirs);
    let stay: HashSet<Key> = united
        .split_off(united.len().saturating_sub(limit))
        .into_iter()
        .collect();
    let [ours, theirs] = [ours, theirs].map(|list| -> Vec<Key> {
        let list = list.iter().filter(|key| stay.contains(key));
        list.copied().collect()
    });
    united.extend(unite(&ours, &theirs));
    united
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

#[cfg(test)]
mod tests {
    use super::*;
    use keepass::db::{Value, fields};

    fn made_in(second: i64) -> Option<NaiveDateTime> {
        Some(Times::epoch() + chrono::TimeDelta::seconds(second))
    }

    /// An entry of second 9 as the fork's merge leaves it, with its earlier
    /// versions from the newest to the oldest, and their keys oldest first.
    fn merged_by_the_fork(earlier: &[(i64, &str)]) -> (Database, EntryId, Vec<Key>) {
        let mut db = Database::new();
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        let mut history = History::default();
        for (second, notes) in earlier {
            entry.set_unprotected(fields::NOTES, *notes);
            entry.times.last_modification = made_in(*second);
            history.add_entry(Entry::clone(&entry));
        }
        entry.set_unprotected(fields::NOTES, "now");
        entry.times.last_modification = made_in(9);
        entry.history = Some(history);
        let mut order = keys(&entry.as_ref(), &mut Contents::default());
        order.reverse();
        let id = entry.id();
        (db, id, order)
    }

    fn notes(db: &Database, id: EntryId) -> Vec<String> {
        let entry = db.entry(id).expect("entry");
        let history = entry.history.as_ref().expect("a history");
        let notes = history.get_entries().iter().map(|v| v.get(fields::NOTES));
        notes.map(|notes| notes.expect("notes").into()).collect()
    }

    /// An entry with one version for each of these times and notes, from the
    /// oldest to the newest. Those with a file have the same one.
    fn with_versions(versions: &[(Option<NaiveDateTime>, &str, bool)]) -> (Database, EntryId) {
        let mut db = Database::new();
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        entry.add_attachment("a", Value::Unprotected(vec![1]));
        let with_file = Entry::clone(&entry);
        entry.remove_attachment_by_name("a");
        let without = Entry::clone(&entry);
        let made = versions.iter().map(|(time, notes, has_file)| {
            let mut version = if *has_file { &with_file } else { &without }.clone();
            version.set_unprotected(fields::NOTES, *notes);
            version.times.last_modification = *time;
            version
        });
        entry.history = Some(history_of(made.collect()));
        let id = entry.id();
        (db, id)
    }

    /// Going by the time first must find the same copies as a look at every
    /// version does.
    #[test]
    fn copies_are_the_same_ones_without_looking_at_every_version() {
        let mut state = 0_u64;
        let mut below = |limit: usize| {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mixed = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((mixed ^ (mixed >> 31)) % limit as u64) as usize
        };
        let times = [None, made_in(0), made_in(1), made_in(2), made_in(3)];
        let (mut with_copies, mut with_others_of_that_time) = (0, 0);
        for run in 0..3000 {
            let mut versions = Vec::new();
            for _ in 0..below(9) {
                let version = (times[below(5)], ["a", "b"][below(2)], below(2) == 0);
                versions.push(version);
            }
            for _ in 0..below(3) {
                if let Some(copy) = versions.get(below(9)).copied() {
                    versions.insert(below(versions.len() + 1), copy);
                }
            }
            let (db, id) = with_versions(&versions);
            let entry = db.entry(id).expect("the entry");
            let mut seen = HashSet::new();
            let all = keys(&entry, &mut Contents::default());
            let seconds: HashSet<_> = all.iter().map(|(time, _)| *time).collect();
            let mut expected: Vec<bool> = all.iter().rev().map(|key| seen.insert(*key)).collect();
            expected.reverse();
            let found = only_copies(&entry, &mut Contents::default());
            assert!(found == expected, "run {run}");
            with_copies += usize::from(seen.len() < all.len());
            with_others_of_that_time += usize::from(seconds.len() < seen.len());
        }
        assert!(with_copies > 500 && with_others_of_that_time > 500);
    }

    /// A file can be large, and nothing has to be known of it as long as every
    /// version is of another second.
    #[test]
    fn files_are_read_only_for_versions_of_one_second() {
        for (second, is_read) in [(2, false), (1, true)] {
            let versions = [(made_in(1), "a", true), (made_in(second), "b", true)];
            let (mut db, id) = with_versions(&versions);
            db.meta.history_max_items = Some(1);
            let mut contents = Contents::default();
            let mut entry = db.entry_mut(id).expect("the entry");
            keep_the_newest(&mut entry, &mut contents);
            assert_eq!(contents.is_empty(), !is_read);
            assert_eq!(notes(&db, id), ["b"]);
        }
    }

    /// A settled version that is not to be found must not take another one
    /// with it, not even one that holds the same under another time, and what
    /// the merge has made is not trimmed from the wrong end.
    #[test]
    fn a_version_that_is_not_there_costs_no_other() {
        let (mut db, id, mut order) = merged_by_the_fork(&[(1, "a"), (2, "b"), (3, "c")]);
        order[0].0 = made_in(8).expect("a time");
        apply(
            &mut db,
            vec![(id, Settled::Together([order, Vec::new()], Moved::new()))],
        );
        assert_eq!(notes(&db, id), ["a", "b", "c"]);
        db.meta.history_max_items = Some(2);
        enforce_limits(&mut db);
        assert_eq!(notes(&db, id), ["b", "c"]);
    }

    /// Two lists that read alike are the same only when the attachments and
    /// pictures behind their numbers are.
    #[test]
    fn a_number_can_stand_for_something_else_in_the_other_file() {
        let mut ours = Database::new();
        let mut root = ours.root_mut();
        let mut entry = root.add_entry();
        entry.times.last_modification = made_in(1);
        let file = entry.add_attachment("a", Value::Unprotected(vec![1])).id();
        let picture = entry.set_icon_custom_new(vec![1]).id();
        append(&mut entry);
        let as_it_was = |theirs: &Database| {
            let settled = settle(&ours, theirs);
            matches!(settled[..], [(_, Settled::AsItWas(_))])
        };
        let mut theirs = ours.clone();
        assert!(as_it_was(&theirs));
        theirs.attachment_mut(file).expect("a file").data = Value::Unprotected(vec![2]);
        assert!(!as_it_was(&theirs));
        let mut theirs = ours.clone();
        theirs.custom_icon_mut(picture).expect("a picture").data = vec![2];
        assert!(!as_it_was(&theirs));
    }

    /// Two equal lists settle nothing where the entry itself is of two times:
    /// the merge can still archive the older one, and nobody else has it.
    #[test]
    fn equal_lists_do_not_hide_what_the_merge_archives() {
        let (mut ours, id, _) = merged_by_the_fork(&[(1, "a")]);
        let mut theirs = ours.clone();
        let mut entry = theirs.entry_mut(id).expect("entry");
        entry.set_unprotected(fields::NOTES, "later");
        entry.times.last_modification = made_in(10);
        let histories = settle(&ours, &theirs);
        ours.merge(&theirs).expect("merges");
        apply(&mut ours, histories);
        assert_eq!(notes(&ours, id), ["a", "now"]);
    }

    /// The merge can archive a version nobody settled. It is the only copy,
    /// unless the entry still holds the same.
    #[test]
    fn a_version_nobody_settled_is_kept_at_its_time() {
        for (beyond, kept) in [
            ((2, "x"), vec!["a", "x", "c"]),
            ((5, "x"), vec!["a", "c", "x"]),
            // No time, as the merge writes it.
            ((0, "x"), vec!["a", "c", "x"]),
            ((2, "now"), vec!["a", "c"]),
            ((0, "a"), vec!["a", "c"]),
        ] {
            let (mut db, id, mut order) = merged_by_the_fork(&[(1, "a"), beyond, (3, "c")]);
            order.remove(1);
            apply(
                &mut db,
                vec![(id, Settled::Together([order, Vec::new()], Moved::new()))],
            );
            assert_eq!(notes(&db, id), kept, "{beyond:?}");
        }
    }
}
