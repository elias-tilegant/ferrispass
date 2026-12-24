//! An entry with an edit that the file does not have yet, once with the edit
//! and once as it would be without it.
//!
//! There is one rule: whatever else happens to the entry happens to both. It
//! is starred, moved, deleted, or a sync changes it, and each time the entry
//! without the edit gets the same, see [`Unsaved::follow`]. That goes by what
//! is different afterwards and not by what was done, so there is no list of
//! kinds of change that could lack one.
//!
//! It goes for the earlier versions as well: one that is new in the vault is
//! new without the edit too, and where it has the edit in it, the entry without
//! the edit takes its place. A version the vault has no room for, only because
//! the edit has made some too, stays in its place in the list and is marked as
//! not in the vault. All of this keeps what is in the files and never
//! the number the vault has for one. After a merge such a number can be that of
//! another file.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDateTime;
use keepass::db::{Entry, GroupId, Icon, Times, Value, fields};

use crate::keepass::document::entry_edit::{Extra, OpenedEntry, draft_of, merge_tags};
use crate::keepass::document::files::{FileWrites, are_exactly, by_name};
use crate::keepass::document::{
    EntryDraft, EntryFile, OpenSince, VaultDocument, history_cap, is_star,
};
use crate::keepass::history;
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
    pub(super) on_top_of: Option<Before>,
    /// The state of the vault in which something that was typed is not there
    /// any more, because something else has taken its place.
    overwritten: Option<u64>,
    /// The earlier versions with the edit and without it, the newest one
    /// first.
    versions: Vec<Earlier>,
    /// The open step the entry has without the edit.
    pub(in crate::keepass::document) step: Option<OpenSince>,
}

/// A state of the vault, and what the entry was in it.
#[derive(Clone)]
pub(super) struct Before {
    pub(super) generation: u64,
    /// With its earlier versions, the newest one first. `None` if there was no
    /// such entry.
    entry: Option<(Held, Vec<Version>)>,
}

/// An earlier version of an entry.
#[derive(Clone)]
pub(super) struct Version {
    /// What it says about files counts only for the database it was read from,
    /// and only until that changes.
    pub(super) entry: Entry,
    pub(super) files: Vec<EntryFile>,
}

/// Whether the two are the same version, whatever numbers their files have.
/// Nobody sees in a version which folder the entry was in, so it makes no
/// difference when it got there, or where it came from.
impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        // Tells most of them apart, and costs nothing.
        if self.time() != other.time() {
            return false;
        }
        let mut like_other = self.with_the_numbers_of(other.entry.clone());
        like_other.times.location_changed = other.entry.times.location_changed;
        like_other.previous_parent_group = other.entry.previous_parent_group;
        self.files == other.files
            && self.entry.icon() == other.entry.icon()
            && like_other == other.entry
    }
}

/// An earlier version an entry was given back whole, see
/// [`VaultDocument::bring_back`].
///
/// This is the one change that is told and not only looked at, because it says
/// what the whole entry is. A part the edit had made as it is in that version is
/// no change of the vault, and without the edit it is one. In a full list that
/// version makes room. And what only a try has had is still the edit.
pub(in crate::keepass::document) struct Back {
    pub(super) entry_id: String,
    pub(super) version: Version,
    /// Something came back with it that no editor changes.
    pub(super) is_more: bool,
}

/// An earlier version as it is with the edit and without it.
#[derive(Clone)]
struct Earlier {
    /// `None` if the vault has no room for it, only because the edit has made
    /// versions too.
    with: Option<Version>,
    /// What is there without the edit, the newest one first. That is the same
    /// version, or for a try the entry as it was then without the edit. It is
    /// nothing if there was no such version. That goes for the one the last try
    /// has made too: it is the entry without the edit. It is both if a try has
    /// to stay.
    without: Vec<Version>,
}

/// What an editor can change about an entry, and what comes with that.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) written: Written,
    pub(super) files: Vec<EntryFile>,
    pub(super) times: Times,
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

/// The time of the last change of a part of the entry, if nobody had made the
/// edit. `is_changed` says that something else has changed that part. Then it
/// is the time of that, even if it is of the same second as the edit.
fn take_out_of_time<T: PartialEq + Clone>(is_changed: bool, [before, after, now]: [&T; 3]) -> T {
    if is_changed {
        now.clone()
    } else {
        take_out(before, after, now)
    }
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

/// The same for the files, as what has to be done to those of `now`. They count
/// by their names, as extra fields do: there is one under each, whatever is in
/// it. So nothing gets another name here, as a file does that an editor adds.
pub(super) fn take_out_of_files(
    before: &[EntryFile],
    after: &[EntryFile],
    now: &[EntryFile],
) -> FileWrites {
    let [was, then, is] = [before, after, now].map(by_name);
    let is_as_after = |file: &&EntryFile| is.get(file.name()) == then.get(file.name());
    let is_new = |file: &&EntryFile| !was.contains_key(file.name());
    let has_gone = |file: &&EntryFile| then.get(file.name()) != Some(file);
    let added = after.iter().filter(is_as_after).filter(is_new);
    let changed = before.iter().filter(is_as_after).filter(has_gone);
    FileWrites {
        removed: added.map(|file| file.name().to_string()).collect(),
        added: changed.cloned().collect(),
    }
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

impl Before {
    /// Whether `now` is what the entry was, so that a file would be the same.
    pub(super) fn is_exactly(&self, now: Option<&(Held, Vec<Version>)>) -> bool {
        let (Some((before, versions)), Some((now, its_versions))) = (&self.entry, now) else {
            return self.entry.is_none() && now.is_none();
        };
        let mut pairs = versions.iter().zip(its_versions);
        before == now
            && are_exactly(&before.files, &now.files)
            && versions.len() == its_versions.len()
            && pairs.all(|(before, now)| before.is_exactly(now))
    }
}

impl Version {
    pub(super) fn time(&self) -> Option<NaiveDateTime> {
        self.entry.times.last_modification
    }

    /// Whether a file would have the same for both.
    fn is_exactly(&self, other: &Self) -> bool {
        are_exactly(&self.files, &other.files)
            && self.entry.icon() == other.entry.icon()
            && self.with_the_numbers_of(other.entry.clone()) == other.entry
    }

    /// Whether the vault takes the two for one version when it has no room for
    /// both. It goes by what an entry says and not by how a program has written
    /// that down, see [`history::enforce_limit`].
    pub(super) fn is_a_copy_of(&self, other: &Self) -> bool {
        let time = |version: &Self| version.time().unwrap_or_else(Times::epoch);
        // Tells most of them apart, and costs nothing.
        time(self) == time(other) && self.holds_the_same_as(other)
    }

    /// The same, whenever the two were made.
    fn holds_the_same_as(&self, other: &Self) -> bool {
        let what_it_says = |mut entry: Entry| {
            let times = std::mem::take(&mut entry.times);
            entry.times.expiry = times.expiry.filter(|_| times.expires == Some(true));
            entry.tags.sort_unstable();
            entry.override_url.get_or_insert_default();
            entry
        };
        let icon = |version: &Self| {
            let icon = version.entry.icon().cloned();
            icon.filter(|icon| *icon != Icon::BuiltIn(0))
        };
        icon(self) == icon(other)
            && are_exactly(&self.files, &other.files)
            && what_it_says(self.with_the_numbers_of(other.entry.clone()))
                == what_it_says(other.entry.clone())
    }

    /// The version for the database `state` is from, which is another state of
    /// the entry with the same files and the same icon.
    pub(super) fn with_the_numbers_of(&self, state: Entry) -> Entry {
        let version = self.entry.clone();
        let mut kept = state;
        kept.fields = version.fields;
        kept.autotype = version.autotype;
        kept.tags = version.tags;
        kept.times = version.times;
        kept.custom_data = version.custom_data;
        kept.foreground_color = version.foreground_color;
        kept.background_color = version.background_color;
        kept.override_url = version.override_url;
        kept.quality_check = version.quality_check;
        kept.previous_parent_group = version.previous_parent_group;
        kept
    }
}

/// A folder, whether it is in the Trash, and the folder an entry was in before
/// it was deleted.
pub(super) type Place = (GroupId, bool, Option<GroupId>);

impl Held {
    /// Whether `version` was made of this one. A merge that somebody had to
    /// decide may have dated it back to the beginning of time, so that it
    /// loses.
    fn is_version(&self, version: &Version) -> bool {
        let time = version.time();
        (time == self.times.last_modification || time == Some(Times::epoch()))
            && self.written.is_in(&version.entry)
            && self.files == version.files
    }

    /// An earlier version that says what this does, and is as `other` in all
    /// that no editor changes.
    pub(super) fn version_like(&self, other: &Entry) -> Version {
        let mut entry = other.clone();
        entry.history = None;
        entry.fields.clone_from(&self.written.fields);
        entry.tags.clone_from(&self.written.tags);
        entry.times = self.times.clone();
        entry.previous_parent_group = self.previous_group;
        let files = self.files.clone();
        Version { entry, files }
    }

    /// Whether the entry is as it was. It can be in the Trash now because its
    /// folder is.
    fn is(&self, now: &Self) -> bool {
        let was_in_trash = now.was_in_trash;
        *now == Self {
            was_in_trash,
            ..self.clone()
        }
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

    /// The entry with all that `now` holds, in its own place.
    fn with_all_of(self, now: &Self) -> Self {
        let mut times = now.times.clone();
        times.location_changed = self.times.location_changed;
        Self {
            written: now.written.clone(),
            files: now.files.clone(),
            times,
            ..self
        }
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
    /// The edit of an entry nobody had before, which is `with`. The vault was
    /// in the state `on_top_of` before, and is in the state `generation` now.
    pub(super) fn new(on_top_of: u64, generation: u64, with: Held) -> Self {
        let before = Before {
            generation: on_top_of,
            entry: None,
        };
        Self {
            number: generation,
            without: None,
            with,
            is_missing: false,
            is_touched: false,
            generation,
            on_top_of: Some(before),
            overwritten: None,
            versions: Vec::new(),
            step: None,
        }
    }

    /// The entry is `with` after another try, which is in the state
    /// `generation` of the vault. None of its `versions` is a try any more.
    pub(super) fn is_tried_again(
        &mut self,
        generation: u64,
        with: Held,
        mut versions: Vec<Version>,
    ) {
        // The newest one is the entry without the edit, which the try has made.
        let without = self.without.as_ref();
        let is_made = |newest: &Version| Self::is_the_entry(without, newest);
        let made = versions.first().is_some_and(is_made);
        let made = made.then(|| Earlier {
            with: Some(versions.remove(0)),
            without: Vec::new(),
        });
        // There may have been no room for all the others with that one.
        let known = all_in_both(self.earlier());
        let places = places_before(&known, &versions, |_| false);
        let others = the_list_after(known, versions, places, true, Earlier::in_both);
        self.versions = made.into_iter().chain(others).collect();
        self.with = with;
        self.generation = generation;
        self.is_touched = false;
        self.overwritten = None;
    }

    /// The state there was before the edit, if nothing else has changed since.
    /// `generation` is the state now, which has to be as the last try left it.
    pub(super) fn state_before_it(&self, generation: u64) -> Option<Before> {
        let before = self.on_top_of.as_ref();
        before.filter(|_| self.generation == generation).cloned()
    }

    /// The first try to change the entry `now`, which has these versions and
    /// this open step. The states of the vault are as for [`Self::new`].
    pub(super) fn of(
        on_top_of: u64,
        generation: u64,
        now: Held,
        versions: Vec<Version>,
        step: Option<OpenSince>,
    ) -> Self {
        let before = Before {
            generation: on_top_of,
            entry: Some((now.clone(), versions.clone())),
        };
        Self {
            without: Some(now.clone()),
            on_top_of: Some(before),
            versions: all_in_both(versions),
            step,
            ..Self::new(on_top_of, generation, now)
        }
    }

    /// The earlier versions the entry has without the edit, the newest one
    /// first.
    pub(super) fn earlier(&self) -> Vec<Version> {
        let versions = self.versions.iter().flat_map(|version| &version.without);
        versions.cloned().collect()
    }

    /// Every file this has, so that the same contents are in memory once.
    pub(in crate::keepass::document) fn files(&self) -> impl Iterator<Item = &EntryFile> {
        let states = self.without.iter().chain([&self.with]);
        let versions = self.versions.iter();
        let versions = versions.flat_map(|it| it.with.iter().chain(&it.without));
        let files = states.flat_map(|held| &held.files);
        files.chain(versions.flat_map(|version| &version.files))
    }

    /// Whether an editor that has last read the entry `as_of` that state has
    /// shown everything that was typed and overwritten. It can clear away the
    /// versions the tries have left behind. For any other one they are the
    /// only place that still has it.
    pub(super) fn was_shown(&self, as_of: u64) -> bool {
        let overwritten = self.overwritten;
        overwritten.is_none_or(|at| self.generation <= as_of && as_of < at)
    }

    /// The tries that are earlier versions remain that, whoever goes on with
    /// the edit.
    pub(super) fn leave_the_versions(&mut self) {
        for version in &mut self.versions {
            let Some(with) = &version.with else {
                continue;
            };
            let is_there =
                version.without.contains(with) || Self::is_the_entry(self.without.as_ref(), with);
            if !is_there {
                version.without.insert(0, with.clone());
            }
        }
    }

    /// Whether `version` was made of the entry `without` the edit.
    fn is_the_entry(without: Option<&Held>, version: &Version) -> bool {
        without.is_some_and(|without| without.is_version(version))
    }

    /// Whether the file misses nothing any more: something else has taken away
    /// all that the edit did.
    pub(super) fn is_gone(&self) -> bool {
        let without = self.without.as_ref();
        without.is_some_and(|without| without.is_same_as(&self.with))
    }

    /// Something has happened, and `now` is the entry with the edit and its
    /// earlier versions. The same happens to the entry without it.
    /// `is_replaced` says that another database has taken the place of the one
    /// there was, so that some of it can come from elsewhere.
    pub(super) fn follow(
        &mut self,
        now: Option<(Held, Vec<Version>)>,
        is_replaced: bool,
        back: Option<&Back>,
        vault: &VaultDocument,
    ) {
        let Some((now, versions)) = now else {
            self.is_missing = true;
            return;
        };
        if std::mem::take(&mut self.is_missing) {
            // A merge has brought it back from a copy that has never seen the
            // edit.
            self.is_touched = true;
            self.without = Some(now.clone());
            self.versions = all_in_both(versions);
        } else {
            let is_lost = self.with.has_typed_more_than(self.without.as_ref(), &now);
            if is_lost {
                self.overwritten.get_or_insert(vault.next_generation());
            }
            self.is_touched |= !self.with.is_same_as(&now)
                || self.with.times != now.times
                || self.with.was_in_trash != now.was_in_trash;
            let before = self.without.take();
            self.without = before.as_ref().map(|before| match back {
                Some(back) => self.with_it(before.clone(), back, &now),
                None => self.without_the_edit(before.clone(), &now, is_replaced, vault),
            });
            // If nothing has happened to it without the edit, there is no
            // version of it.
            let before = before.as_ref();
            let before = before.filter(|it| !self.without.as_ref().is_some_and(|now| it.is(now)));
            let limit = history_cap(&vault.database).unwrap_or(usize::MAX);
            let back = back.filter(|back| !self.is_a_try(back));
            self.follow_the_versions(before, versions, limit, back);
        }
        let password = self.without.as_ref().map_or("", Held::password);
        self.step = self.step.take().filter(|step| *step.password == *password);
        self.with = now;
    }

    /// The entry `without` the edit once it has `back`. `now` is the entry with
    /// it, and holds nothing else.
    fn with_it(&self, mut without: Held, back: &Back, now: &Held) -> Held {
        if !self.is_a_try(back) && back.changes(&without) {
            return without.with_all_of(now);
        }
        // What no editor changes is no part of the edit either.
        if back.is_more {
            without.times.last_modification = now.times.last_modification;
        }
        without
    }

    /// Whether only a try has made that version, so that no file has it.
    fn is_a_try(&self, back: &Back) -> bool {
        let mut versions = self.versions.iter().flat_map(|it| &it.without);
        !versions.any(|version| version.holds_the_same_as(&back.version))
    }

    /// `now` are the versions in the vault. `before` is what the entry was
    /// without the edit, if it is something else now.
    fn follow_the_versions(
        &mut self,
        before: Option<&Held>,
        now: Vec<Version>,
        limit: usize,
        back: Option<&Back>,
    ) {
        // The vault is full if some have gone because there is no room for them.
        // Otherwise somebody has deleted them.
        let is_full = now.len() >= limit;
        let mut known = std::mem::take(&mut self.versions);
        let is_the_try = |version: &Version| self.with.is_version(version);
        let places = places_before(&known, &now, is_the_try);
        // If the entry has become a version, it has done so without the edit
        // too. That one can be there already: the last try has made it.
        let mut new = now.iter().zip(&places).filter(|(_, at)| at.is_none());
        let has_become_one = new.any(|(version, _)| is_the_try(version));
        let mut before = before.filter(|_| has_become_one);
        let is_made = |it: &&mut Earlier| {
            let mut with = it.with.iter();
            it.without.is_empty() && with.any(|with| Self::is_the_entry(before, with))
        };
        if let Some(made) = known.iter_mut().find(is_made) {
            made.without.extend(made.with.clone());
            before = None;
        }
        self.versions = the_list_after(known, now, places, is_full, |version| {
            if !self.with.is_version(&version) {
                return Earlier::in_both(version);
            }
            let without = before.map(|before| before.version_like(&version.entry));
            Earlier {
                without: without.into_iter().collect(),
                with: Some(version),
            }
        });
        self.keep_to(limit, back);
    }

    /// The limit goes for the entry without the edit as well, and drops the
    /// same ones as in the vault, see [`history::enforce_limit`] and
    /// [`history::archive_before_bringing_back`].
    fn keep_to(&mut self, limit: usize, back: Option<&Back>) {
        let newest_first = self.versions.iter().flat_map(|it| &it.without);
        let mut oldest_first: Vec<&Version> = newest_first.collect();
        let mut place = oldest_first.len();
        if place > limit {
            oldest_first.reverse();
            let comes_back = oldest_first
                .iter()
                .map(|version| back.is_some_and(|back| version.holds_the_same_as(&back.version)));
            let comes_back: Vec<bool> = comes_back.collect();
            let kept = history::places_beside(&comes_back, limit, |stay| {
                let is_only_copy = |(nth, at): (usize, &usize)| {
                    let mut newer = stay[nth + 1..].iter().map(|at| oldest_first[*at]);
                    !newer.any(|newer| newer.is_a_copy_of(oldest_first[*at]))
                };
                stay.iter().enumerate().map(is_only_copy).collect()
            });
            for version in &mut self.versions {
                version.without.retain(|_| {
                    place -= 1;
                    kept.binary_search(&place).is_ok()
                });
            }
        }
        let is_somewhere = |it: &Earlier| it.with.is_some() || !it.without.is_empty();
        self.versions.retain(is_somewhere);
    }

    fn without_the_edit(
        &self,
        before: Held,
        now: &Held,
        is_replaced: bool,
        vault: &VaultDocument,
    ) -> Held {
        let after = &self.with;
        let (group, was_in_trash, previous_group) = self.place_without(&before, now, vault);
        let written = Written::take_out(&before.written, &after.written, &now.written);
        let mut files = now.files.clone();
        take_out_of_files(&before.files, &after.files, &now.files).apply_to(&mut files);
        let is_moved = (group, previous_group) != (before.group, before.previous_group);
        let is_changed = written != before.written || files != before.files;
        let is_undone = now.written != after.written || now.files != after.files;
        let is_moved_back = now.place() != after.place();
        if !is_moved && !is_changed && (is_undone || is_moved_back) && !is_replaced {
            // It has only undone what the edit did. If neither of the two
            // looks another one, it was changed in what no editor shows.
            return Held {
                was_in_trash,
                ..before
            };
        }
        // What is as before can have come from elsewhere, and be newer.
        let is_changed = is_changed || (is_replaced && is_undone);
        let is_moved = is_moved || (is_replaced && is_moved_back);
        let times = [&before.times, &after.times, &now.times];
        let changed = times.map(|times| &times.last_modification);
        let moved = times.map(|times| &times.location_changed);
        let last_modification = take_out_of_time(is_changed, changed);
        let location_changed = take_out_of_time(is_moved, moved);
        let mut times = now.times.clone();
        (times.expires, times.expiry) = written.expiry;
        times.last_modification = last_modification;
        times.location_changed = location_changed;
        Held {
            files,
            times,
            written,
            group,
            was_in_trash,
            previous_group,
        }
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
        // Somebody else can have moved it into the same folder.
        let is_moved = now.times.location_changed != after.times.location_changed;
        if now.group == after.group && !is_moved {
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

impl Back {
    /// Whether an editor would show another `entry` once it has this back. Its
    /// star stays.
    fn changes(&self, entry: &Held) -> bool {
        let mut comes = Written::of(&self.version.entry);
        comes.tags.retain(|tag| !is_star(tag));
        let star = entry.written.tags.iter().filter(|tag| is_star(tag));
        comes.tags.extend(star.cloned());
        self.version.files != entry.files || !comes.says_the_same_as(&entry.written)
    }
}

impl Earlier {
    /// One that is no try.
    fn in_both(version: Version) -> Self {
        Self {
            with: Some(version.clone()),
            without: vec![version],
        }
    }
}

fn all_in_both(versions: Vec<Version>) -> Vec<Earlier> {
    versions.into_iter().map(Earlier::in_both).collect()
}

/// Where each of the versions `now` in the vault stood in the list before,
/// which was `known`. Two of them can be equal, and each is one of its own.
///
/// Mostly there is a new one in front, and the others are as they were. So this
/// begins with the oldest one and looks no further than it has to. If the vault
/// has dropped a second copy, that was the older one, and what has stayed is the
/// newer one. What is left then has changed its place in a merge, is back
/// although there was no room for it, or is new. `is_new` says that a version is,
/// even if there was one that is equal.
fn places_before(
    known: &[Earlier],
    now: &[Version],
    is_new: impl Fn(&Version) -> bool,
) -> Vec<Option<usize>> {
    let is_at = |at: usize, version: &Version| known[at].with.as_ref() == Some(version);
    let mut places = vec![None; now.len()];
    let mut newer = known.len();
    for (place, version) in now.iter().enumerate().rev() {
        if let Some(at) = (0..newer).rev().find(|at| is_at(*at, version)) {
            places[place] = Some(at);
            newer = at;
        }
    }
    let mut is_there = vec![false; known.len()];
    let mut older = 0;
    for (place, version) in places.iter_mut().zip(now) {
        if let Some(at) = place {
            *at = (older..*at).find(|at| is_at(*at, version)).unwrap_or(*at);
            is_there[*at] = true;
            older = *at + 1;
        }
    }
    for (place, version) in now.iter().enumerate() {
        if places[place].is_some() || is_new(version) {
            continue;
        }
        let is_it = |at: &usize| {
            !is_there[*at]
                && match &known[*at].with {
                    Some(with) => with == version,
                    None => known[*at].without.contains(version),
                }
        };
        if let Some(at) = (0..known.len()).find(is_it) {
            places[place] = Some(at);
            is_there[at] = true;
        }
    }
    places
}

/// The list there was before, `known`, now that the vault has the versions
/// `now`, which stood at these `places`. What `new` makes of the ones that were
/// not there goes where they are in the vault. One that is not in the vault any
/// more goes, or if there `is_no_room` for it, it stays before the next one that
/// is still there.
fn the_list_after(
    mut known: Vec<Earlier>,
    now: Vec<Version>,
    places: Vec<Option<usize>>,
    is_no_room: bool,
    new: impl Fn(Version) -> Earlier,
) -> Vec<Earlier> {
    let mut is_at: Vec<Option<usize>> = vec![None; known.len()];
    let mut list = Vec::new();
    for (place, (version, before)) in now.into_iter().zip(places).enumerate() {
        if let Some(before) = before {
            is_at[before] = Some(place);
            known[before].with = Some(version);
        } else {
            list.push((place, new(version)));
        }
    }
    let mut next = usize::MAX;
    for (mut version, place) in known.into_iter().zip(is_at).rev() {
        if let Some(place) = place {
            next = place;
        } else if is_no_room {
            version.with = None;
        } else if version.with.is_some() {
            continue;
        }
        list.push((next, version));
    }
    // The ones without a place of their own were pushed behind the one they
    // stand before.
    list.reverse();
    list.sort_by_key(|(place, _)| *place);
    list.into_iter().map(|(_, version)| version).collect()
}
