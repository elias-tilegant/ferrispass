//! An entry with an edit that the file does not have yet, once with the edit
//! and once as it would be without it.
//!
//! There is one rule: whatever else happens to the entry happens to both. If
//! it is starred, moved or deleted here, the entry without the edit gets the
//! same, see [`Unsaved::follow`]. That goes by what is different afterwards and
//! not by what was done, so there is no list of kinds of change that could lack
//! one. A merge is not worked out like that: it runs once more for the vault
//! without the edits, see [`super::answered`], and what it makes of the entry
//! there is taken as it is, see [`Unsaved::follow_a_merge`].
//!
//! It goes for the earlier versions as well. Nothing but a merge takes one away
//! or puts one in between: any other change makes the entry as it was the newest
//! version, and does the same to the one without the edit. What only the edit
//! has made a version is not in the list without it.
//!
//! All of this keeps what is in the files and never the number the vault has for
//! one. After a merge such a number can be that of another file.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDateTime;
use keepass::db::{
    AutoType, Color, CustomDataItem, Entry, EntryRef, GroupId, Icon, Times, Value, fields,
};

use crate::keepass::document::entry_edit::{Extra, OpenedEntry, draft_of, merge_tags};
use crate::keepass::document::files::{FileWrites, are_exactly, by_name};
use crate::keepass::document::{
    EntryDraft, EntryFile, OpenSince, VaultDocument, is_star, next_change_time,
};
use crate::keepass::merge::GENERATED_CUSTOM_DATA;
use crate::keepass::merge::answered::drop_answers;
use crate::keepass::packed::{Packed, Packer, Unpacker, packed};
use crate::keepass::repository::STANDARD_FIELDS;

/// It goes with the document when the vault locks. The entry without the edit
/// holds secrets as the vault does, and like there the protected values are
/// wiped when it is dropped. Nothing of it is written into a file.
#[derive(Clone)]
pub(in crate::keepass::document) struct Unsaved {
    /// What an editor knows its own edit by. No other one has the same number.
    pub(super) number: u64,
    /// What the entry would be by now if nobody had made the edit. `None` if
    /// there would be none: the edit made it, or it was deleted for good
    /// elsewhere and is only here because of the edit.
    pub(super) without: Option<Held>,
    /// What the entry was without the edit when it was deleted for good
    /// elsewhere, so that giving up can put that into the Trash. `None` as long
    /// as there is an entry without the edit, and if there never was one.
    pub(super) deleted: Option<Held>,
    /// The earlier versions that no try has made, the newest one first. That can
    /// be more than the vault has room for.
    earlier: Vec<Version>,
    /// The entry when it was looked at last, which is how it is.
    pub(super) with: Held,
    /// The versions the vault has of it only because of the edit, the newest one
    /// first: something else has changed the entry with a try in it.
    tries: Vec<Version>,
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
    /// The open step the entry has without the edit.
    pub(in crate::keepass::document) step: Option<OpenSince>,
}

/// A state of the vault, and what the entry was in it.
#[derive(Clone)]
pub(super) struct Before {
    pub(super) generation: u64,
    /// With its earlier versions, the newest one first. `None` if there was no
    /// such entry.
    entry: Option<State>,
}

/// An entry with its earlier versions, the newest one first.
pub(super) type State = (Held, Vec<Version>);

/// An earlier version of an entry.
#[derive(Clone)]
pub(super) struct Version {
    /// What it says about files and the icon counts only for the database it was
    /// read from, and only until that changes.
    pub(super) entry: Entry,
    pub(super) icon: Option<Icon>,
    pub(super) files: Vec<EntryFile>,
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
    pub(super) rest: Rest,
}

/// What no editor changes about an entry that the file has.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Rest {
    pub(super) icon: Option<Icon>,
    autotype: Option<AutoType>,
    colors: [Option<Color>; 2],
    override_url: Option<String>,
    quality_check: Option<bool>,
    custom_data: HashMap<String, CustomDataItem>,
}

/// The part of it that an earlier version shows as well.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Written {
    pub(super) fields: HashMap<String, Value<String>>,
    pub(super) tags: Vec<String>,
    pub(super) expiry: (Option<bool>, Option<NaiveDateTime>),
}

packed!(Written {
    fields,
    tags,
    expiry
});

/// For a copy. The number of a picture says something only to the vault it is
/// in, so [`super::EntryCopy`] has the picture itself.
impl Packed for Rest {
    fn pack(&self, to: &mut Packer) {
        let Self {
            icon,
            autotype,
            colors: [foreground, background],
            override_url,
            quality_check,
            custom_data,
        } = self;
        let icon = match icon {
            Some(Icon::BuiltIn(number)) => Some(*number),
            Some(Icon::Custom(_)) | None => None,
        };
        icon.pack(to);
        autotype.pack(to);
        foreground.pack(to);
        background.pack(to);
        override_url.pack(to);
        quality_check.pack(to);
        custom_data.pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some(Self {
            icon: Option::unpack(from)?.map(Icon::BuiltIn),
            autotype: Packed::unpack(from)?,
            colors: [Packed::unpack(from)?, Packed::unpack(from)?],
            override_url: Packed::unpack(from)?,
            quality_check: Packed::unpack(from)?,
            custom_data: Packed::unpack(from)?,
        })
    }
}

/// `now` as it would be if nobody had turned `before` into `after`. What was
/// changed after that stays.
fn take_out<T: PartialEq + Clone>(before: &T, after: &T, now: &T) -> T {
    if now == after { before } else { now }.clone()
}

/// The same for each part under its name.
fn take_out_of_each<T>(
    [before, after, now]: [&HashMap<String, T>; 3],
    take_out: impl Fn([Option<&T>; 3]) -> Option<T>,
) -> HashMap<String, T> {
    let keys: BTreeSet<&String> = [before, after, now]
        .into_iter()
        .flat_map(HashMap::keys)
        .collect();
    let left = keys.into_iter().filter_map(|key| {
        let part = take_out([before, after, now].map(|it| it.get(key)))?;
        Some((key.clone(), part))
    });
    left.collect()
}

/// The same for a field.
fn take_out_of_field(values: [Option<&Value<String>>; 3]) -> Option<Value<String>> {
    fn parts(value: &Value<String>) -> Extra<'_> {
        Extra {
            text: value.get(),
            protected: value.is_protected(),
        }
    }
    let [was, saved, is] = values.map(|value| value.map(parts));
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

    /// The fields, without what else an editor shows: the files and the icon.
    pub(super) fn draft(&self) -> EntryDraft {
        draft_of(&self.fields, &self.tags, self.expires())
    }

    /// Whether the entry says exactly this.
    fn is_in(&self, entry: &Entry) -> bool {
        entry.fields == self.fields
            && entry.tags == self.tags
            && (entry.times.expires, entry.times.expiry) == self.expiry
    }

    /// See [`take_out`].
    fn take_out(before: &Self, after: &Self, now: &Self) -> Self {
        let fields = [before, after, now].map(|it| &it.fields);
        Self {
            fields: take_out_of_each(fields, take_out_of_field),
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

impl Rest {
    pub(super) fn of(entry: &Entry) -> Self {
        Self {
            icon: entry.icon().cloned(),
            autotype: entry.autotype.clone(),
            colors: [&entry.foreground_color, &entry.background_color].map(Clone::clone),
            override_url: entry.override_url.clone(),
            quality_check: entry.quality_check,
            custom_data: entry.custom_data.clone(),
        }
    }

    /// What a copy of the entry has of it.
    pub(super) fn for_a_copy(mut self) -> Self {
        // KeePassXC writes these anew with every save. They describe the other
        // entry and are nothing somebody put there.
        self.custom_data
            .retain(|key, _| !GENERATED_CUSTOM_DATA.contains(&key.as_str()));
        // Nobody was asked about the copy, and its times are its own.
        drop_answers(&mut self.custom_data);
        self
    }

    /// All but the icon, which only an entry in the vault can be given.
    pub(super) fn put_into(&self, entry: &mut Entry) {
        let [foreground, background] = self.colors.clone();
        entry.autotype.clone_from(&self.autotype);
        entry.foreground_color = foreground;
        entry.background_color = background;
        entry.override_url.clone_from(&self.override_url);
        entry.quality_check = self.quality_check;
        entry.custom_data.clone_from(&self.custom_data);
    }

    /// See [`take_out`].
    fn take_out(before: &Self, after: &Self, now: &Self) -> Self {
        let custom_data = [before, after, now].map(|it| &it.custom_data);
        Self {
            icon: take_out(&before.icon, &after.icon, &now.icon),
            autotype: take_out(&before.autotype, &after.autotype, &now.autotype),
            colors: take_out(&before.colors, &after.colors, &now.colors),
            override_url: take_out(&before.override_url, &after.override_url, &now.override_url),
            quality_check: take_out(
                &before.quality_check,
                &after.quality_check,
                &now.quality_check,
            ),
            custom_data: take_out_of_each(custom_data, |[before, after, now]| {
                take_out(&before, &after, &now).cloned()
            }),
        }
    }
}

impl Before {
    /// Whether `now` is what the entry was, so that a file would be the same.
    pub(super) fn is_exactly(&self, now: Option<&State>) -> bool {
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
    pub(super) fn of(entry: &EntryRef<'_>, files: Vec<EntryFile>) -> Self {
        Self {
            icon: entry.icon().cloned(),
            entry: Entry::clone(entry),
            files,
        }
    }

    pub(super) fn time(&self) -> Option<NaiveDateTime> {
        self.entry.times.last_modification
    }

    /// Whether a file would have the same for both.
    fn is_exactly(&self, other: &Self) -> bool {
        self.time() == other.time()
            && are_exactly(&self.files, &other.files)
            && self.icon == other.icon
            && self.with_the_numbers_of(other.entry.clone()) == other.entry
    }

    /// Whether it is that version, going by what an editor can have written into
    /// it and when. The rest of it can come out of a merge as something else that
    /// means the same.
    fn is_the_same_try(&self, other: &Self) -> bool {
        self.time() == other.time()
            && self.files == other.files
            && Written::of(&self.entry).is_in(&other.entry)
    }

    /// The version for the database `state` is from, which is another state of
    /// the entry with the same files and the same icon.
    pub(super) fn with_the_numbers_of(&self, state: Entry) -> Entry {
        let mut kept = state;
        kept.fields.clone_from(&self.entry.fields);
        kept.tags.clone_from(&self.entry.tags);
        kept.times = self.entry.times.clone();
        kept.previous_parent_group = self.entry.previous_parent_group;
        Rest::of(&self.entry).put_into(&mut kept);
        kept
    }
}

/// A folder, whether it is in the Trash, and the folder an entry was in before
/// it was deleted.
pub(super) type Place = (GroupId, bool, Option<GroupId>);

impl Held {
    /// Whether `version` was made of this one.
    fn is_version(&self, version: &Version) -> bool {
        version.time() == self.times.last_modification
            && self.written.is_in(&version.entry)
            && self.files == version.files
    }

    /// An earlier version that says what this does. `other` is any state of the
    /// entry.
    pub(super) fn version_like(&self, other: &Entry) -> Version {
        let mut entry = other.clone();
        entry.history = None;
        entry.fields.clone_from(&self.written.fields);
        entry.tags.clone_from(&self.written.tags);
        entry.times = self.times.clone();
        entry.previous_parent_group = self.previous_group;
        self.rest.put_into(&mut entry);
        // As every change does it, see `history::append`.
        drop_answers(&mut entry.custom_data);
        Version {
            entry,
            icon: self.rest.icon.clone(),
            files: self.files.clone(),
        }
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
            && self.says_the_same_as(now)
    }

    /// Whether a version of the one says what a version of the other does.
    fn says_the_same_as(&self, other: &Self) -> bool {
        self.files == other.files && self.written.says_the_same_as(&other.written)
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
        let draft = EntryDraft {
            files: self.files.clone(),
            standard_icon,
            ..self.written.draft()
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
            deleted: None,
            earlier: Vec::new(),
            with,
            tries: Vec::new(),
            is_missing: false,
            is_touched: false,
            generation,
            on_top_of: Some(before),
            overwritten: None,
            step: None,
        }
    }

    /// The entry is `with` after another try, which is in the state
    /// `generation` of the vault. None of its versions is a try any more.
    pub(super) fn is_tried_again(&mut self, generation: u64, with: Held) {
        self.tries.clear();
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
            earlier: versions,
            step,
            ..Self::new(on_top_of, generation, now)
        }
    }

    /// The entry had another edit before, and something else has taken away all
    /// that one did. What it is without that is what it is without this one, and
    /// the tries nobody has shown stay earlier versions.
    pub(super) fn comes_after(&mut self, gone: &Self) {
        let mut gone = gone.clone();
        gone.leave_the_versions();
        self.without = gone.without;
        self.earlier = gone.earlier;
    }

    /// The earlier versions the entry has without the edit, the newest one
    /// first.
    pub(super) fn earlier(&self) -> &[Version] {
        &self.earlier
    }

    /// Every file this has, so that the same contents are in memory once.
    pub(in crate::keepass::document) fn files(&self) -> impl Iterator<Item = &EntryFile> {
        let states = self.without.iter().chain(&self.deleted);
        let states = states.chain([&self.with]);
        let versions = self.earlier.iter().chain(&self.tries);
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
    /// the edit. The entry without the edit has them from now on, and is newer.
    pub(super) fn leave_the_versions(&mut self) {
        let Some(newest) = self.tries.first().map(Version::time) else {
            return;
        };
        for version in std::mem::take(&mut self.tries) {
            self.keep(version);
        }
        if let Some(without) = &mut self.without
            && without.times.last_modification <= newest
        {
            without.times.last_modification = Some(next_change_time([newest]));
        }
    }

    /// The entry has this version without the edit too, where its time says.
    fn keep(&mut self, version: Version) {
        let is_older = |it: &Version| it.time() < version.time();
        let place = self.earlier.iter().position(is_older);
        self.earlier
            .insert(place.unwrap_or(self.earlier.len()), version);
    }

    /// The entry once the edit is given up and there would be none without it.
    /// `now` is how it lies in the Trash. If it was there before the edit, that
    /// is what it says again, and it goes back to where it was then.
    pub(super) fn in_the_trash(&self, now: Held) -> State {
        let mut versions = self.earlier.clone();
        let Some(before) = &self.deleted else {
            return (now, versions);
        };
        if let Some(at) = versions.iter().position(|it| before.is_version(it)) {
            versions.remove(at);
        }
        let came_from = (!before.was_in_trash).then_some(before.group);
        let mut held = Held {
            group: now.group,
            was_in_trash: now.was_in_trash,
            previous_group: came_from.or(before.previous_group),
            times: now.times,
            ..before.clone()
        };
        (held.times.expires, held.times.expiry) = held.written.expiry;
        (held, versions)
    }

    /// The icons of all that can come back when the edit is given up.
    pub(super) fn icons(&mut self) -> impl Iterator<Item = &mut Option<Icon>> {
        let states = self.without.iter_mut().chain(&mut self.deleted);
        let versions = self.earlier.iter_mut().map(|version| &mut version.icon);
        states.map(|held| &mut held.rest.icon).chain(versions)
    }

    /// Whether the file misses nothing any more: something else has taken away
    /// all that the edit did.
    pub(super) fn is_gone(&self) -> bool {
        let without = self.without.as_ref();
        without.is_some_and(|without| without.is_same_as(&self.with))
    }

    /// Something has happened that was no merge, and `now` is the entry with the
    /// edit. The same happens to the entry without it.
    pub(super) fn follow(&mut self, now: Option<State>, vault: &VaultDocument) {
        let Some((held, versions)) = &now else {
            self.is_missing = true;
            return;
        };
        let without = if self.is_missing {
            // It has come back as somebody has it who has never seen the edit.
            self.earlier.clone_from(versions);
            Some(held.clone())
        } else {
            self.without.clone().map(|before| {
                let without = self.without_the_edit(&before, held, vault);
                // If the entry has become a version, it has done so without the
                // edit too, unless nothing has happened to that one.
                let is_new = held.times.last_modification != self.with.times.last_modification;
                let mut newest = versions.iter().take(usize::from(is_new));
                let newest = newest.find(|it| self.with.is_version(it) && !before.is(&without));
                if let Some(newest) = newest {
                    self.earlier.insert(0, before.version_like(&newest.entry));
                }
                without
            })
        };
        self.is_now(now, without, vault.next_generation());
    }

    /// A merge has come into the vault, which is in the state `generation` with
    /// it. `now` is the entry with the edit, and `without` is what the same merge
    /// has made of it without the edit.
    pub(super) fn follow_a_merge(
        &mut self,
        now: Option<State>,
        without: Option<State>,
        generation: u64,
    ) {
        let without = match without {
            Some((without, versions)) => {
                self.earlier = versions;
                Some(without)
            }
            // Deleted elsewhere, and only here because of the edit. It has a
            // past that is no part of the edit.
            None => {
                if let Some(before) = self.without.clone() {
                    for version in self.not_from_a_try(now.as_ref()) {
                        self.keep(version);
                    }
                    self.deleted = Some(before);
                }
                None
            }
        };
        self.is_now(now, without, generation);
    }

    /// A merge has come into the vault that has failed without the edits. What
    /// the entry is without this one is worked out as after any other change,
    /// but nothing of theirs may go with the edit. If theirs has won against
    /// it, theirs stands without it too. If not, it can be a version that the
    /// entry has only because the edit is newer.
    pub(super) fn follow_a_merge_alone(&mut self, now: Option<State>, vault: &VaultDocument) {
        let mut versions = self.not_from_a_try(now.as_ref());
        let theirs = now.as_ref().map(|(held, _)| held);
        let theirs = theirs.filter(|it| {
            it.times.last_modification != self.with.times.last_modification
                && !it.says_the_same_as(&self.with)
        });
        let theirs = theirs.cloned();
        if theirs.is_some()
            && let Some(before) = &self.without
            && let Some((_, others)) = &now
        {
            versions.extend(others.first().map(|it| before.version_like(&it.entry)));
        }
        self.follow(now, vault);
        if let Some(theirs) = theirs
            && let Some(without) = &mut self.without
        {
            let mut times = theirs.times;
            times.location_changed = without.times.location_changed;
            *without = Held {
                written: theirs.written,
                files: theirs.files,
                rest: theirs.rest,
                times,
                ..without.clone()
            };
        }
        for version in versions {
            if !self.is_there_anyway(&version, self.without.as_ref()) {
                self.keep(version);
            }
        }
    }

    /// The versions of the entry that are not in the list without the edit, and
    /// that no try has made.
    fn not_from_a_try(&self, now: Option<&State>) -> Vec<Version> {
        let versions = now.into_iter().flat_map(|(_, versions)| versions);
        let others = versions.filter(|it| !self.is_a_try(it) && !self.is_there_anyway(it, None));
        others.cloned().collect()
    }

    /// Whether the entry has this version without the edit too, or is that one.
    fn is_there_anyway(&self, version: &Version, without: Option<&Held>) -> bool {
        let mut earlier = self.earlier.iter();
        earlier.any(|it| it.is_the_same_try(version))
            || without.is_some_and(|it| it.is_version(version))
    }

    /// Whether the edit, as it was until now, is all that has made this version
    /// of the entry. What it says is not lost if the entry says that without the
    /// edit too. The two can have been dated differently.
    fn is_a_try(&self, version: &Version) -> bool {
        let without = self.without.as_ref();
        let has_typed = without.is_none_or(|it| !it.says_the_same_as(&self.with));
        (has_typed && self.with.is_version(version))
            || self.tries.iter().any(|it| it.is_the_same_try(version))
    }

    fn is_now(&mut self, now: Option<State>, without: Option<Held>, generation: u64) {
        let Some((now, versions)) = now else {
            self.is_missing = true;
            return;
        };
        let is_back = std::mem::take(&mut self.is_missing);
        if !is_back && self.with.has_typed_more_than(self.without.as_ref(), &now) {
            self.overwritten.get_or_insert(generation);
        }
        self.is_touched |= is_back
            || !self.with.is_same_as(&now)
            || self.with.times != now.times
            || self.with.was_in_trash != now.was_in_trash;
        let tries = versions.into_iter().filter(|it| self.is_a_try(it));
        let tries = tries.filter(|it| !self.is_there_anyway(it, without.as_ref()));
        self.tries = tries.collect();
        self.deleted = self.deleted.take().filter(|_| without.is_none());
        self.without = without;
        let password = self.without.as_ref().map_or("", Held::password);
        self.step = self.step.take().filter(|step| *step.password == *password);
        self.with = now;
    }

    fn without_the_edit(&self, before: &Held, now: &Held, vault: &VaultDocument) -> Held {
        let after = &self.with;
        let (group, was_in_trash, previous_group) = self.place_without(before, now, vault);
        let rest = Rest::take_out(&before.rest, &after.rest, &now.rest);
        let written = Written::take_out(&before.written, &after.written, &now.written);
        let mut files = now.files.clone();
        take_out_of_files(&before.files, &after.files, &now.files).apply_to(&mut files);
        let is_moved = (group, previous_group) != (before.group, before.previous_group);
        let is_changed = written != before.written || files != before.files;
        let is_undone = now.written != after.written || now.files != after.files;
        let is_moved_back = now.place() != after.place();
        if !is_moved && !is_changed && (is_undone || is_moved_back) {
            // It has only undone what the edit did. If neither of the two
            // looks another one, it was changed in what no editor shows.
            return Held {
                was_in_trash,
                rest,
                ..before.clone()
            };
        }
        // Dated as every change is, by what the entry is without the edit. The
        // time it has with the edit can be a second later, and then the next
        // merge could decide differently.
        let is_changed = is_changed || now.times.last_modification != after.times.last_modification;
        let is_moved = is_moved || now.times.location_changed != after.times.location_changed;
        let mut times = before.times.clone();
        let last_change = times.last_modification;
        let last_move = times.location_changed.filter(|_| is_moved);
        let changed_at = Some(next_change_time([last_change, last_move]));
        if is_changed {
            times.last_modification = changed_at;
        }
        if is_moved {
            times.location_changed = changed_at;
        }
        (times.expires, times.expiry) = written.expiry;
        Held {
            files,
            times,
            written,
            group,
            was_in_trash,
            previous_group,
            rest,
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
