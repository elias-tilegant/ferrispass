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
//! the edit takes its place. All of this keeps what is in the files and never
//! the number the vault has for one. After a merge such a number can be that of
//! another file.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDateTime;
use keepass::db::{Entry, GroupId, Times, Value, fields};

use crate::keepass::document::entry_edit::{Extra, OpenedEntry, draft_of, merge_tags};
use crate::keepass::document::files::merge_files;
use crate::keepass::document::{
    EntryDraft, EntryFile, OpenSince, VaultDocument, history_cap, is_star,
};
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
    /// The earlier versions, the newest one first.
    versions: Vec<Earlier>,
    /// The ones behind those in the list. The vault has no room for them, only
    /// because the edit has made versions too.
    pushed_out: Vec<Version>,
    /// How many earlier versions there were before the first try.
    versions_before: usize,
    /// The open step the entry has without the edit.
    pub(in crate::keepass::document) step: Option<OpenSince>,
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

/// An earlier version in the vault.
#[derive(Clone)]
struct Earlier {
    with: Version,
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

impl Version {
    pub(super) fn time(&self) -> Option<NaiveDateTime> {
        self.entry.times.last_modification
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
        Self {
            number: generation,
            without: None,
            with,
            is_missing: false,
            is_touched: false,
            generation,
            on_top_of: Some(on_top_of),
            overwritten: None,
            versions: Vec::new(),
            pushed_out: Vec::new(),
            versions_before: 0,
            step: None,
        }
    }

    /// The entry is `with` after another try, which is in the state
    /// `generation` of the vault. None of its `versions` is a try any more.
    pub(super) fn is_tried_again(&mut self, generation: u64, with: Held, versions: Vec<Version>) {
        // There may have been no room for all of them with the one the try has
        // made.
        self.pushed_out = self.earlier();
        for version in &versions {
            let at = self.pushed_out.iter().position(|it| it == version);
            at.map(|at| self.pushed_out.remove(at));
        }
        self.versions = all_in_both(versions);
        let is_made = |it: &&mut Earlier| Self::is_the_entry(self.without.as_ref(), &it.with);
        if let Some(made) = self.versions.iter_mut().find(is_made) {
            made.without = Vec::new();
        }
        self.with = with;
        self.generation = generation;
        self.is_touched = false;
        self.overwritten = None;
    }

    /// The state that comes back when the edit is given up, if the vault is as
    /// the last try has left it.
    pub(super) fn state_without_it(&self, generation: u64) -> Option<u64> {
        let is_as_before = self.earlier().len() == self.versions_before;
        self.on_top_of
            .filter(|_| self.generation == generation && is_as_before)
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
        Self {
            without: Some(now.clone()),
            versions_before: versions.len(),
            versions: all_in_both(versions),
            step,
            ..Self::new(on_top_of, generation, now)
        }
    }

    /// The earlier versions the entry has without the edit, the newest one
    /// first.
    pub(super) fn earlier(&self) -> Vec<Version> {
        let versions = self.versions.iter().flat_map(|version| &version.without);
        versions.chain(&self.pushed_out).cloned().collect()
    }

    /// Every file this has, so that the same contents are in memory once.
    pub(in crate::keepass::document) fn files(&self) -> impl Iterator<Item = &EntryFile> {
        let states = self.without.iter().chain([&self.with]);
        let versions = self.versions.iter();
        let versions = versions.flat_map(|it| std::iter::once(&it.with).chain(&it.without));
        let versions = versions.chain(&self.pushed_out);
        let files = states.flat_map(|held| &held.files);
        files.chain(versions.flat_map(|version| &version.files))
    }

    /// The state before the first try can't come back: something is not as it
    /// was then, and giving up does not change that.
    pub(in crate::keepass::document) fn forget_the_state_before(&mut self) {
        self.on_top_of = None;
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
            let is_there = version.without.contains(&version.with)
                || Self::is_the_entry(self.without.as_ref(), &version.with);
            if !is_there {
                version.without.insert(0, version.with.clone());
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
            self.pushed_out = Vec::new();
        } else {
            let is_lost = self.with.has_typed_more_than(self.without.as_ref(), &now);
            if is_lost {
                self.overwritten.get_or_insert(vault.next_generation());
            }
            self.is_touched |= !self.with.is_same_as(&now)
                || self.with.times != now.times
                || self.with.was_in_trash != now.was_in_trash;
            let before = self.without.take();
            self.without = before.as_ref().map(|before| {
                let before = before.clone();
                self.without_the_edit(before, &now, is_replaced, vault)
            });
            // If nothing has happened to it without the edit, there is no
            // version of it.
            let before = before.as_ref();
            let before = before.filter(|it| !self.without.as_ref().is_some_and(|now| it.is(now)));
            let limit = history_cap(&vault.database);
            self.follow_the_versions(before, versions, limit);
        }
        let password = self.without.as_ref().map_or("", Held::password);
        self.step = self.step.take().filter(|step| *step.password == *password);
        self.with = now;
    }

    /// `now` are the versions in the vault. `before` is what the entry was
    /// without the edit, if it is something else now.
    fn follow_the_versions(
        &mut self,
        before: Option<&Held>,
        now: Vec<Version>,
        limit: Option<usize>,
    ) {
        let is_full = limit.is_some_and(|limit| now.len() >= limit);
        let mut known = std::mem::take(&mut self.versions);
        // If the entry has become a version, it has done so without the edit
        // too. That one can be there already: the last try has made it.
        let is_new = |version: &Version| known.iter().all(|it| it.with != *version);
        let is_the_try = |version: &Version| self.with.is_version(version) && is_new(version);
        let mut before = before.filter(|_| now.iter().any(is_the_try));
        let is_made =
            |it: &&mut Earlier| it.without.is_empty() && Self::is_the_entry(before, &it.with);
        if let Some(made) = known.iter_mut().find(is_made) {
            made.without = vec![made.with.clone()];
            before = None;
        }
        for version in now {
            let known_at = known.iter().position(|it| it.with == version);
            self.versions.push(if let Some(at) = known_at {
                known.remove(at)
            } else {
                self.pushed_out.retain(|it| *it != version);
                let without = if self.with.is_version(&version) {
                    before.map(|before| before.version_like(&version.entry))
                } else {
                    Some(version.clone())
                };
                Earlier {
                    with: version,
                    without: without.into_iter().collect(),
                }
            });
        }
        // Either there was no room for these, or somebody has deleted them.
        if is_full {
            let gone = known.into_iter().flat_map(|it| it.without);
            self.pushed_out = gone.chain(std::mem::take(&mut self.pushed_out)).collect();
        }
        // The limit goes for the entry without the edit as well.
        let mut room = limit.unwrap_or(usize::MAX);
        let without = self.versions.iter_mut().map(|it| &mut it.without);
        for versions in without.chain([&mut self.pushed_out]) {
            versions.truncate(room);
            room -= versions.len();
        }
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
        merge_files(&after.files, &before.files, &now.files).apply_to(&mut files);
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

/// None of these is a try.
fn all_in_both(versions: Vec<Version>) -> Vec<Earlier> {
    let versions = versions.into_iter().map(|version| Earlier {
        with: version.clone(),
        without: vec![version],
    });
    versions.collect()
}
