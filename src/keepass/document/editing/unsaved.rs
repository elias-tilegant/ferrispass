//! An entry with an edit that the file does not have yet, once with the edit
//! and once as it would be without it.
//!
//! There is one rule: whatever else happens to the entry happens to both. It
//! is starred, moved, deleted, or a sync changes it, and each time the entry
//! without the edit gets the same, see [`Unsaved::follow`]. That goes by what
//! is different afterwards and not by what was done, so there is no list of
//! kinds of change that could lack one.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDateTime;
use keepass::db::{Entry, GroupId, History, Times, Value, fields};

use crate::keepass::document::entry_edit::{Extra, OpenedEntry, draft_of, merge_tags};
use crate::keepass::document::files::merge_files;
use crate::keepass::document::{EntryDraft, EntryFile, OpenSince, VaultDocument, is_star};
use crate::keepass::history::history_of;
use crate::keepass::repository::STANDARD_FIELDS;

/// It goes with the document when the vault locks. The entry without the edit
/// holds secrets as the vault does, and like there the protected values are
/// wiped when it is dropped. Nothing of it is written into a file.
#[derive(Clone)]
pub(in crate::keepass::document) struct Unsaved {
    /// What an editor knows its own edit by. No other one has the same number.
    pub(super) number: u64,
    /// What the entry would be by now if nobody had made the edit. `None` if
    /// the edit made the entry.
    pub(super) without: Option<Held>,
    /// The entry when it was looked at last, which is how it is.
    pub(super) with: Held,
    /// The entry was deleted for good.
    pub(super) is_missing: bool,
    /// Something else has changed the entry since the last try.
    pub(super) is_touched: bool,
    /// The state of the vault with the last try in it.
    pub(super) generation: u64,
    /// The state of the vault before the first try. `None` if something else
    /// has changed since, so that no state was ever this one without the edit.
    pub(super) on_top_of: Option<u64>,
    /// The state of the vault in which something that was typed is not there
    /// any more, because something else has taken its place.
    overwritten: Option<u64>,
    /// The earlier versions of an entry the edit has made: none, unless an
    /// editor has to leave some of them.
    pub(super) left: Option<History>,
    /// The version of the entry without the edit that the last try has put
    /// into the vault. An edit of files alone has versions that look the same,
    /// so it has to be known which it is.
    archived: Option<Entry>,
    /// The versions of the entry without the edit that the vault does not have,
    /// each with the one it was made of.
    made: Vec<(Entry, Entry)>,
    /// The entry without the edit has got a version here, and nobody has asked
    /// yet whether it has more of them than the vault keeps.
    pub(super) has_added_versions: bool,
    /// The open step the entry has without the edit.
    pub(in crate::keepass::document) step: Option<OpenSince>,
}

/// What an editor can change about an entry, and what comes with that.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) written: Written,
    pub(super) files: Vec<EntryFile>,
    pub(super) times: Times,
    /// The earlier versions.
    pub(super) history: Option<History>,
    pub(super) group: GroupId,
    pub(super) was_in_trash: bool,
    pub(super) previous_group: Option<GroupId>,
}

/// The part of it that an earlier version shows as well.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Written {
    pub(super) fields: HashMap<String, Value<String>>,
    pub(super) tags: Vec<String>,
    pub(super) expiry: (Option<bool>, Option<NaiveDateTime>),
}

/// `now` as it would be if nobody had turned `before` into `after`. What was
/// changed after that stays.
fn take_out<T: PartialEq + Clone>(before: &T, after: &T, now: &T) -> T {
    if now == after { before } else { now }.clone()
}

/// The same for a field.
fn take_out_of_field(
    before: Option<&Value<String>>,
    after: Option<&Value<String>>,
    now: Option<&Value<String>>,
) -> Option<Value<String>> {
    fn parts(value: &Value<String>) -> Extra<'_> {
        Extra {
            text: value.get(),
            protected: value.is_protected(),
        }
    }
    let [was, saved, is] = [before, after, now].map(|value| value.map(parts));
    // A field the edit added goes, also if it was protected elsewhere since.
    if was.is_none() && saved.map(|it| it.text) == is.map(|it| it.text) {
        return None;
    }
    let left = Extra::where_it_is_the_same([saved, is], was, is)?;
    Some(if left.protected {
        Value::protected(left.text)
    } else {
        Value::unprotected(left.text)
    })
}

impl Written {
    pub(super) fn of(entry: &Entry) -> Self {
        Self {
            fields: entry.fields.clone(),
            tags: entry.tags.clone(),
            expiry: (entry.times.expires, entry.times.expiry),
        }
    }

    /// Whether the entry says exactly this.
    fn is_in(&self, entry: &Entry) -> bool {
        entry.fields == self.fields
            && entry.tags == self.tags
            && (entry.times.expires, entry.times.expiry) == self.expiry
    }

    /// See [`take_out`].
    fn take_out(before: &Self, after: &Self, now: &Self) -> Self {
        let keys: BTreeSet<&String> = [before, after, now]
            .iter()
            .flat_map(|written| written.fields.keys())
            .collect();
        let fields = keys.into_iter().filter_map(|key| {
            let [before, after, now] = [before, after, now].map(|it| it.fields.get(key));
            Some((key.clone(), take_out_of_field(before, after, now)?))
        });
        Self {
            fields: fields.collect(),
            tags: merge_tags(&after.tags, &before.tags, &now.tags)
                .unwrap_or_else(|| now.tags.clone()),
            expiry: take_out(&before.expiry, &after.expiry, &now.expiry),
        }
    }

    fn expires(&self) -> Option<NaiveDateTime> {
        let (expires, expiry) = self.expiry;
        expires.unwrap_or(false).then_some(expiry).flatten()
    }

    /// Whether the two say the same. The order of the tags says nothing, nor
    /// does the date of an entry that does not expire, and a built-in field
    /// that is empty is as good as none.
    fn says_the_same_as(&self, other: &Self) -> bool {
        let sorted = |tags: &[String]| {
            let mut tags = tags.to_vec();
            tags.sort_unstable();
            tags
        };
        let is_nothing = |key: &str, value: &Value<String>| {
            STANDARD_FIELDS.contains(&key) && value.get().is_empty()
        };
        let has_all_of = |one: &Self, other: &Self| {
            let mut fields = one.fields.iter();
            fields.all(|(key, value)| match other.fields.get(key) {
                Some(has) => has == value,
                None => is_nothing(key, value),
            })
        };
        self.expires() == other.expires()
            && sorted(&self.tags) == sorted(&other.tags)
            && has_all_of(self, other)
            && has_all_of(other, self)
    }

    fn password(&self) -> &str {
        let password = self.fields.get(fields::PASSWORD);
        password.map_or("", |password| password.get())
    }
}

/// A folder, whether it is in the Trash, and the folder an entry was in before
/// it was deleted.
pub(super) type Place = (GroupId, bool, Option<GroupId>);

impl Held {
    /// Whether `version` was made of this one. A merge that somebody had to
    /// decide may have dated it back to the beginning of time, so that it
    /// loses.
    fn is_version(&self, version: &Entry) -> bool {
        let time = version.times.last_modification;
        (time == self.times.last_modification || time == Some(Times::epoch()))
            && self.written.is_in(version)
    }

    /// An earlier version that says what this does, and is as `other` in all
    /// that no editor changes.
    fn version_like(&self, other: &Entry) -> Entry {
        let mut version = other.clone();
        version.fields.clone_from(&self.written.fields);
        version.tags.clone_from(&self.written.tags);
        version.times = self.times.clone();
        version.previous_parent_group = self.previous_group;
        version
    }

    pub(super) fn place(&self) -> Place {
        (self.group, self.was_in_trash, self.previous_group)
    }

    /// Whether the entry differs from `now` in nothing but its times and
    /// versions. The folder an entry was in before counts only in the Trash:
    /// it is where the entry goes back to, and nobody takes it away when the
    /// entry leaves the Trash.
    pub(super) fn is_same_as(&self, now: &Self) -> bool {
        self.group == now.group
            && (!now.was_in_trash || self.previous_group == now.previous_group)
            && self.files == now.files
            && self.written.says_the_same_as(&now.written)
    }

    /// Whether this has something from an editor, so that it is not in the
    /// entry `without` the edit, and `now` has it no more. No editor sets the
    /// star.
    fn has_typed_more_than(&self, without: Option<&Self>, now: &Self) -> bool {
        let is_only_here =
            |is_in: &dyn Fn(&Self) -> bool| !without.is_some_and(is_in) && !is_in(now);
        let mut fields = self.written.fields.iter();
        let mut tags = self.written.tags.iter().filter(|tag| !is_star(tag));
        let mut files = self.files.iter();
        let expires = self.written.expires();
        fields.any(|(key, value)| {
            let text = value.get();
            let has_it = |held: &Self| {
                let other = held.written.fields.get(key);
                other.is_some_and(|other| other.get() == text)
            };
            !text.is_empty() && is_only_here(&has_it)
        }) || tags.any(|tag| is_only_here(&|held| held.written.tags.contains(tag)))
            || files.any(|file| is_only_here(&|held| held.files.contains(file)))
            || (expires.is_some() && is_only_here(&|held| held.written.expires() == expires))
    }

    pub(super) fn password(&self) -> &str {
        self.written.password()
    }

    pub(super) fn opened(&self, entry_id: &str, standard_icon: Option<usize>) -> OpenedEntry {
        let Written { fields, tags, .. } = &self.written;
        let draft = EntryDraft {
            files: self.files.clone(),
            standard_icon,
            ..draft_of(fields, tags, self.written.expires())
        };
        OpenedEntry::new(entry_id, self.group, self.was_in_trash, draft)
    }
}

impl Unsaved {
    /// The edit of an entry nobody had before, which is `with`. It is in the
    /// state of the vault that follows `on_top_of`.
    pub(super) fn new(on_top_of: u64, with: Held) -> Self {
        let generation = on_top_of.wrapping_add(1);
        Self {
            number: generation,
            without: None,
            with,
            is_missing: false,
            is_touched: false,
            generation,
            on_top_of: Some(on_top_of),
            overwritten: None,
            left: None,
            archived: None,
            made: Vec::new(),
            has_added_versions: false,
            step: None,
        }
    }

    /// The entry is `with` after another try, which is in the state
    /// `generation` of the vault.
    pub(super) fn is_tried_again(&mut self, generation: u64, with: Held) {
        let is_without = |version: &&Entry| {
            let without = self.without.as_ref();
            without.is_some_and(|without| without.is_version(version))
        };
        self.archived = versions(&with.history).find(is_without).cloned();
        self.with = with;
        self.generation = generation;
        self.is_touched = false;
        self.overwritten = None;
        // The vault has them all now.
        self.made.clear();
    }

    /// The state that comes back when the edit is given up, if the vault is as
    /// the last try has left it.
    pub(super) fn state_without_it(&self, generation: u64) -> Option<u64> {
        self.on_top_of.filter(|_| self.generation == generation)
    }

    /// The first try to change the entry `now`, which has this open step.
    pub(super) fn of(on_top_of: u64, now: Held, step: Option<OpenSince>) -> Self {
        Self {
            without: Some(now.clone()),
            step,
            ..Self::new(on_top_of, now)
        }
    }

    /// Whether an editor that has last read the entry `as_of` that state has
    /// shown everything that was typed and overwritten. It can clear away the
    /// versions the tries have left behind. For any other one they are the
    /// only place that still has it.
    pub(super) fn was_shown(&self, as_of: u64) -> bool {
        let overwritten = self.overwritten;
        overwritten.is_none_or(|at| self.generation <= as_of && as_of < at)
    }

    /// The tries that are earlier versions of the entry `now` remain that,
    /// whoever goes on with the edit.
    pub(super) fn leave_the_versions(&mut self, now: &Held) {
        match &mut self.without {
            Some(without) => {
                let mut archived: Vec<&Entry> = self.archived.iter().collect();
                let newest_first = versions(&now.history);
                let stay = newest_first
                    .filter(|version| takes(&mut archived, |it| is_same(it, version)).is_none());
                let stay: Vec<&Entry> = stay.collect();
                without.history = Some(history_of(stay.into_iter().rev().cloned().collect()));
            }
            None => self.left.clone_from(&now.history),
        }
    }

    /// Whether the file misses nothing any more: something else has taken away
    /// all that the edit did.
    pub(super) fn is_gone(&self) -> bool {
        let without = self.without.as_ref();
        without.is_some_and(|without| without.is_same_as(&self.with))
    }

    /// Something has happened, and `now` is the entry with the edit. The same
    /// happens to the entry without it. `is_replaced` says that only the
    /// earlier versions the entry has `now` can be used, see
    /// [`Since::Replaced`](crate::keepass::document::live::Since).
    pub(super) fn follow(&mut self, now: Option<Held>, is_replaced: bool, vault: &VaultDocument) {
        let Some(now) = now else {
            self.is_missing = true;
            return;
        };
        if std::mem::take(&mut self.is_missing) {
            // A merge has brought it back from a copy that has never seen the
            // edit.
            self.is_touched = true;
            self.without = Some(now.clone());
            // These may name files and icons that are gone with it.
            self.archived = None;
            self.made.clear();
        } else {
            let is_lost = self.with.has_typed_more_than(self.without.as_ref(), &now);
            if is_lost {
                let next = vault.generation.wrapping_add(1);
                self.overwritten.get_or_insert(next);
            }
            self.is_touched |= !self.with.is_same_as(&now)
                || self.with.times != now.times
                || self.with.was_in_trash != now.was_in_trash;
            if let Some(before) = self.without.take() {
                self.without = Some(self.without_the_edit(before, &now, is_replaced, vault));
            }
        }
        let password = self.without.as_ref().map_or("", Held::password);
        self.step = self.step.take().filter(|step| *step.password == *password);
        self.with = now;
    }

    fn without_the_edit(
        &mut self,
        before: Held,
        now: &Held,
        is_replaced: bool,
        vault: &VaultDocument,
    ) -> Held {
        let after = &self.with;
        let (group, was_in_trash, previous_group) = self.place_without(&before, now, vault);
        let written = Written::take_out(&before.written, &after.written, &now.written);
        let mut files = now.files.clone();
        merge_files(&after.files, &before.files, &now.files).apply_to(&mut files);
        let is_before = (group, previous_group) == (before.group, before.previous_group)
            && written == before.written
            && files == before.files;
        let is_after = now.place() == after.place()
            && now.written == after.written
            && now.files == after.files;
        if is_before && !is_after && !is_replaced {
            // It has only undone what the edit did. If neither of the two
            // looks another one, it was changed in what no editor shows.
            return Held {
                was_in_trash,
                ..before
            };
        }
        let mut times = now.times.clone();
        (times.expires, times.expiry) = written.expiry;
        times.last_modification = take_out(
            &before.times.last_modification,
            &after.times.last_modification,
            &now.times.last_modification,
        );
        times.location_changed = take_out(
            &before.times.location_changed,
            &after.times.location_changed,
            &now.times.location_changed,
        );
        let mut without = Held {
            files,
            times,
            written,
            history: None,
            group,
            was_in_trash,
            previous_group,
        };
        without.history = if is_replaced {
            let is_changed = !without.is_same_as(&before) || without.times != before.times;
            self.versions_from(&before, now, is_changed)
        } else {
            self.versions_after(&before, now)
        };
        without
    }

    /// The entry was changed where it is. If a version was made of it with the
    /// edit, there would be one of it without the edit now.
    fn versions_after(&mut self, before: &Held, now: &Held) -> Option<History> {
        let after = &self.with;
        let mut history = before.history.clone();
        let new = added(&after.history, &now.history);
        let Some(of) = new.into_iter().find(|version| after.is_version(version)) else {
            return history;
        };
        // The vault has the one from before the last try, which counts once.
        // Later ones were never there, so they are made of the one that has the
        // edit in it. Only its files can't be changed.
        let archived = self.archived.take_if(|it| before.is_version(it));
        let version = archived.or_else(|| {
            let made = (before.files == after.files).then(|| before.version_like(of))?;
            self.made.push((made.clone(), of.clone()));
            Some(made)
        });
        if let Some(version) = version {
            add_version(&mut history, version);
            self.has_added_versions = true;
        }
        history
    }

    /// The earlier versions kept so far may name files that have another
    /// number by now, so they are taken anew from the entry as it is. Those
    /// that have the edit in them are left out, or become what was made of
    /// them. Everything that has come from elsewhere is kept.
    fn versions_from(&mut self, before: &Held, now: &Held, is_changed: bool) -> Option<History> {
        let after = &self.with;
        let mut known: Vec<&Entry> = versions(&before.history).collect();
        for (version, _) in &self.made {
            takes(&mut known, |it| is_same(it, version));
        }
        let mut made: Vec<_> = self.made.iter().rev().collect();
        let newest_first = versions(&now.history).map(|version| {
            let made = takes(&mut made, |(_, of)| is_same(version, of));
            (version, made.map(|(made, _)| made))
        });
        let newest_first: Vec<_> = newest_first.collect();
        let was_archived = self.archived.take();
        let mut archived = None;
        let mut is_kept = !is_changed;
        let kept = newest_first
            .into_iter()
            .rev()
            .filter_map(|(version, made)| {
                let mut version = version.clone();
                if let Some(made) = made {
                    version.fields.clone_from(&made.fields);
                    version.tags.clone_from(&made.tags);
                    version.times = made.times.clone();
                    version.previous_parent_group = made.previous_parent_group;
                    return Some(version);
                }
                let was_archived = was_archived.as_ref();
                let is_archived = was_archived.is_some_and(|it| is_same(it, &version));
                let is_without = is_archived || before.files == after.files;
                let stays = if takes(&mut known, |it| is_same(it, &version)).is_some() {
                    true
                } else if before.is_version(&version) && is_without {
                    let was_kept = std::mem::replace(&mut is_kept, true);
                    if is_archived && was_kept {
                        archived = Some(version.clone());
                    }
                    !was_kept
                } else {
                    !after.is_version(&version) && !has_version(&after.history, &version)
                };
                stays.then_some(version)
            });
        let history = now.history.as_ref().map(|_| history_of(kept.collect()));
        self.archived = archived;
        history
    }

    /// Where the entry is without the edit: its folder, whether that is in the
    /// Trash, and the folder it goes back to from there.
    pub(super) fn place_without(&self, before: &Held, now: &Held, vault: &VaultDocument) -> Place {
        let after = &self.with;
        if after.place() == before.place() {
            return now.place();
        }
        // A folder that comes back takes along what lies in it.
        let is_in_trash = vault.is_in_trash(before.group);
        let stays = (
            before.group,
            before.was_in_trash && is_in_trash,
            before.previous_group,
        );
        if now.group == after.group {
            return stays;
        }
        // It has left the Trash for the folder it goes back to from there.
        // Without the edit it goes back to another one, or it is not in the
        // Trash and stays. That only goes by where an entry is, so it counts
        // that its folder may have been deleted since.
        if after.was_in_trash
            && now.previous_group.is_none()
            && now.group == vault.home_from_trash(after.previous_group)
        {
            return if is_in_trash {
                (vault.home_from_trash(before.previous_group), false, None)
            } else {
                stays
            };
        }
        // It was deleted where the edit had put it. That says nothing about an
        // entry that was in the Trash without the edit: it is where it was.
        // Only deleting writes down where it came from. Moving it into a
        // folder that lies in the Trash leaves what was written there before.
        let bin = vault.database.recycle_bin().map(|bin| bin.id());
        let is_in_bin = Some(now.group) == bin;
        let names_it = |held: &Held| held.previous_group == Some(after.group);
        let was_deleted = now.was_in_trash && names_it(now) && (is_in_bin || !names_it(after));
        if was_deleted && is_in_trash && is_in_bin {
            return (before.group, true, before.previous_group);
        }
        let came_from = if was_deleted && !is_in_trash {
            Some(before.group)
        } else if was_deleted {
            before.previous_group
        } else {
            // The edit clears it when it takes an entry out of the Trash.
            take_out(
                &before.previous_group,
                &after.previous_group,
                &now.previous_group,
            )
        };
        (now.group, now.was_in_trash, came_from)
    }
}

/// The newest one first. In the entry it stands last, see
/// [`history`](crate::keepass::history).
pub(super) fn versions(history: &Option<History>) -> impl DoubleEndedIterator<Item = &Entry> {
    let history = history.iter();
    history.flat_map(|history| history.get_entries().iter().rev())
}

/// Puts a version behind the others, as the one the last change has replaced.
pub(super) fn add_version(history: &mut Option<History>, version: Entry) {
    let oldest_first = versions(history).rev().cloned();
    let with_it = oldest_first.chain([version]).collect();
    *history = Some(history_of(with_it));
}

fn has_version(history: &Option<History>, version: &Entry) -> bool {
    versions(history).any(|it| is_same(version, it))
}

fn is_same(version: &Entry, other: &Entry) -> bool {
    let expiry = |entry: &Entry| (entry.times.expires, entry.times.expiry);
    version.times.last_modification == other.times.last_modification
        && expiry(version) == expiry(other)
        && version.tags == other.tags
        && version.fields == other.fields
}

/// The versions in `now` that were not there before. A full list has given up
/// others for them, and not always the last ones.
pub(super) fn added<'a>(old: &Option<History>, now: &'a Option<History>) -> Vec<&'a Entry> {
    let mut old: Vec<&Entry> = versions(old).collect();
    // Of two that are the same, the newer one is the one that was added.
    let oldest_first = versions(now).rev();
    let new = oldest_first.filter(|version| takes(&mut old, |it| is_same(it, version)).is_none());
    new.collect()
}

/// Takes out one such version. An entry can be the same as it was once, so each
/// of them counts for one other.
fn takes<T>(from: &mut Vec<T>, is_it: impl Fn(&T) -> bool) -> Option<T> {
    let at = from.iter().position(is_it)?;
    Some(from.remove(at))
}
