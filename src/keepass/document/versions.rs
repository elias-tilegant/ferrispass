//! The earlier versions of an entry as somebody reads them, and the way back
//! to one of them.
//!
//! What somebody looks for is a password or a note that is gone, not a date.
//! So the list says for each version what was different in the one after it.
//! It names what changed and holds no value. A version gives its values as
//! `VaultEntry`, like the entry of today, and a secret only by its name.
//!
//! [`VaultDocument::bring_back`] writes what a version holds onto the entry
//! field by field. A version also remembers the folder the entry was in when
//! it was made, which can be gone by now, so a version never takes the place
//! of the entry as a whole. The star stays as it is too: like the folder it
//! says where somebody finds the entry, and not what is in it.

use std::collections::BTreeSet;

use chrono::{DateTime, NaiveDateTime, Utc};
use keepass::db::{AttachmentRef, Entry, EntryRef, Icon, Times, fields};
use zeroize::Zeroizing;

use super::{
    EntryTimes, MutationError, VaultDocument, expires_at, find_entry_id, is_star, next_change_time,
};
use crate::custom_icon::CustomIcons;
use crate::domain::{VaultEntry, start_of, whole};
use crate::keepass::history;
use crate::keepass::merge::{
    autotype_equivalent, custom_data_equivalent, entry_icons_equivalent, is_ferrispass_marker,
};
use crate::keepass::repository::entry_from_ref;

#[cfg(test)]
mod tests;

/// Something that can be different between two versions, in the order it is
/// named in: what somebody signs in with comes first.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum VersionPart<Name = String> {
    Password,
    User,
    Address,
    Title,
    /// Whatever makes one-time codes, in the fields of any program.
    OneTimeCode,
    Passkey,
    Notes,
    /// An own field, by its key.
    Field(Name),
    Expires,
    Files,
    Tags,
    /// Only between two versions, like [`Self::Folder`].
    Star,
    Icon,
    /// The entry was put into another folder. Only between two versions: a
    /// version that is brought back leaves the entry where it is.
    Folder,
    /// Auto-Type, colors and the data of another program. FerrisPass does not
    /// show them, and they come back like the rest.
    Other,
}

/// The key of an own field is the person's own text.
impl<Name> std::fmt::Debug for VersionPart<Name> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Password => "Password",
            Self::User => "User",
            Self::Address => "Address",
            Self::Title => "Title",
            Self::OneTimeCode => "OneTimeCode",
            Self::Passkey => "Passkey",
            Self::Notes => "Notes",
            Self::Field(_) => "Field",
            Self::Expires => "Expires",
            Self::Files => "Files",
            Self::Tags => "Tags",
            Self::Star => "Star",
            Self::Icon => "Icon",
            Self::Folder => "Folder",
            Self::Other => "Other",
        })
    }
}

/// How many parts a difference names. A sentence holds no more, and an entry
/// can have a hundred thousand fields.
const NAMED: usize = 3;

/// How many files of an entry are named, for the same reason.
const FILES_NAMED: usize = 5;

/// The files of an entry, as far as a page names them.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileNames {
    /// The first [`FILES_NAMED`], in the order of the alphabet.
    pub first: Vec<String>,
    /// How many files there are.
    pub count: usize,
}

/// The name of a file is the person's own text, like that of a field.
impl std::fmt::Debug for FileNames {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "FileNames({})", self.count)
    }
}

/// What is not the same in two versions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Difference {
    /// The first [`NAMED`].
    pub parts: Vec<VersionPart>,
    /// How many there are besides.
    pub more: usize,
}

impl Difference {
    fn of(parts: &BTreeSet<VersionPart<&str>>) -> Self {
        let named = parts.iter().take(NAMED);
        Self {
            parts: named.copied().map(VersionPart::owned).collect(),
            more: parts.len().saturating_sub(NAMED),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

impl Copy for VersionPart<&str> {}

impl<'a> VersionPart<&'a str> {
    /// The key in the file, for what is one field there.
    fn key(self) -> Option<&'a str> {
        match self {
            Self::Password => Some(fields::PASSWORD),
            Self::User => Some(fields::USERNAME),
            Self::Address => Some(fields::URL),
            Self::Title => Some(fields::TITLE),
            Self::Notes => Some(fields::NOTES),
            Self::Field(key) => Some(key),
            _ => None,
        }
    }

    fn owned(self) -> VersionPart {
        match self {
            Self::Field(key) => VersionPart::Field(some_of(key)),
            Self::Password => VersionPart::Password,
            Self::User => VersionPart::User,
            Self::Address => VersionPart::Address,
            Self::Title => VersionPart::Title,
            Self::OneTimeCode => VersionPart::OneTimeCode,
            Self::Passkey => VersionPart::Passkey,
            Self::Notes => VersionPart::Notes,
            Self::Expires => VersionPart::Expires,
            Self::Files => VersionPart::Files,
            Self::Tags => VersionPart::Tags,
            Self::Star => VersionPart::Star,
            Self::Icon => VersionPart::Icon,
            Self::Folder => VersionPart::Folder,
            Self::Other => VersionPart::Other,
        }
    }
}

/// An entry with its whole history at the moment a list of it was read. Any
/// change of the entry, here or by a sync, makes it another one, and a change
/// of another entry does not.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HistorySeen([u8; 32]);

impl std::fmt::Debug for HistorySeen {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("HistorySeen")
    }
}

/// The earlier versions of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryVersions {
    pub seen: HistorySeen,
    /// Since when the entry is as it is now. `None` when the file does not
    /// say.
    pub changed_at: Option<DateTime<Utc>>,
    /// Newest first, and no more than were asked for.
    pub list: Vec<EntryVersion>,
    /// How many the entry has.
    pub count: usize,
}

/// An earlier version of an entry, without any of its values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryVersion {
    /// 0 is the version the last change replaced, whichever program wrote the
    /// file (`keepass::history`). The number holds only until the entry
    /// changes: every edit puts a new version on top.
    pub number: usize,
    /// `None` when the file does not say.
    pub changed_at: Option<DateTime<Utc>>,
    /// What was different in the version after it, or is today.
    pub changed_after: Difference,
}

/// What one earlier version holds, and what bringing it back would do.
#[derive(Clone, Debug, PartialEq)]
pub struct WholeVersion {
    /// As the entry of today is read, with its id, its folder and whether it
    /// is in the trash.
    pub entry: VaultEntry,
    pub times: EntryTimes,
    pub files: FileNames,
    /// What of the entry would change. Its folder and its star never do.
    pub changes: Difference,
    pub costs: Costs,
}

/// What a vault with a limit for its histories lets go of when a version is
/// brought back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Costs {
    /// What the entry holds now is not kept: the vault keeps no earlier
    /// versions.
    pub loses_now: bool,
    /// How many other versions go. That happens in a vault whose limit is
    /// lower than what the entry has by now.
    pub older: usize,
}

/// What came of [`VaultDocument::bring_back`]. Only the first has written
/// something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BroughtBack {
    Done,
    /// The entry holds the same already.
    IsTheSame,
    /// The entry or its history is not what the list was read from.
    Changed,
    InTrash,
    /// An edit of the entry is not in the file yet, see
    /// [`VaultDocument::has_unsaved_edit`]. Until then it can be given up, and
    /// a version on top of it would be neither the edit nor what was there
    /// without it.
    EditWaits,
    /// What the entry holds now would be lost, and nobody has said yes to
    /// that.
    WouldLoseNow,
}

impl VaultDocument {
    /// The earlier versions of an entry, newest first, the first `most` of
    /// them. `None` for an unknown id.
    pub fn versions(&self, entry_id: &str, most: usize) -> Option<EntryVersions> {
        let entry = self
            .database
            .entry(find_entry_id(&self.database, entry_id)?)?;
        let count = held(&entry);
        let list = (0..count.min(most)).filter_map(|number| {
            let it = nth(&entry, number)?;
            let after = number.checked_sub(1).and_then(|newer| nth(&entry, newer));
            let after = after.as_ref().unwrap_or(&entry);
            let mut parts = differing(&it, after);
            let moved = after.times.location_changed;
            if moved.is_some() && moved != it.times.location_changed {
                parts.insert(VersionPart::Folder);
            }
            Some(EntryVersion {
                number,
                changed_at: made_at(&it),
                changed_after: Difference::of(&parts),
            })
        });
        Some(EntryVersions {
            seen: seen(&entry),
            changed_at: made_at(&entry),
            list: list.collect(),
            count,
        })
    }

    pub fn file_names(&self, entry_id: &str) -> FileNames {
        let entry = find_entry_id(&self.database, entry_id);
        let entry = entry.and_then(|id| self.database.entry(id));
        entry.map(|entry| file_names(&entry)).unwrap_or_default()
    }

    /// One earlier version by its number.
    pub fn version(&self, entry_id: &str, number: usize) -> Option<WholeVersion> {
        let entry = self
            .database
            .entry(find_entry_id(&self.database, entry_id)?)?;
        let version = nth(&entry, number)?;
        let today = self.snapshot.find_entry(entry_id)?;
        // It has one icon at most, and what is decoded for it stays with it.
        let read = entry_from_ref(
            &version,
            &today.group_path,
            Times::now(),
            today.in_recycle_bin,
            true,
            &mut CustomIcons::default(),
        );
        Some(WholeVersion {
            entry: read,
            times: EntryTimes {
                changed_at: made_at(&version),
                expires_at: expires_at(&version.times),
                earlier_versions: 0,
            },
            files: file_names(&version),
            changes: Difference::of(&to_bring_back(&version, &entry)),
            costs: costs(&entry, number),
        })
    }

    /// The value an earlier version has in one of its fields, by the number
    /// [`Self::versions`] gave it. For a button somebody presses: nothing
    /// calls it to fill a list or a name. `None` for an unknown id or number
    /// and for a field without a value. Wiped on drop, like the password of
    /// today.
    pub fn version_secret(
        &self,
        entry_id: &str,
        number: usize,
        part: VersionPart<&str>,
    ) -> Option<Zeroizing<String>> {
        let entry = self
            .database
            .entry(find_entry_id(&self.database, entry_id)?)?;
        let version = nth(&entry, number)?;
        let value = version.get(part.key()?)?;
        (!value.is_empty()).then(|| Zeroizing::new(value.to_owned()))
    }

    /// Gives an entry back what its version `number` holds, as one change:
    /// what it holds now is its newest earlier version afterwards, so the same
    /// way leads back. The folder and the star stay.
    ///
    /// `seen` is what the list was read from. When the entry is another one by
    /// now, nothing is written: the number would mean another version, and
    /// what somebody read about it would not be true. `lose_now` is a yes to
    /// [`Costs::loses_now`].
    pub fn bring_back(
        &mut self,
        entry_id: &str,
        number: usize,
        seen_as: HistorySeen,
        lose_now: bool,
    ) -> Result<BroughtBack, MutationError> {
        let id = find_entry_id(&self.database, entry_id).ok_or(MutationError::EntryNotFound)?;
        let entry = self.database.entry(id);
        let entry = entry.ok_or(MutationError::EntryNotFound)?;
        if self.is_in_trash(entry.parent().id()) {
            return Ok(BroughtBack::InTrash);
        }
        let Some(version) = nth(&entry, number).filter(|_| seen(&entry) == seen_as) else {
            return Ok(BroughtBack::Changed);
        };
        let changes = to_bring_back(&version, &entry);
        if changes.is_empty() {
            return Ok(BroughtBack::IsTheSame);
        }
        if self.has_unsaved_edit(entry_id) {
            return Ok(BroughtBack::EditWaits);
        }
        if !lose_now && costs(&entry, number).loses_now {
            return Ok(BroughtBack::WouldLoseNow);
        }
        let new_password = changes.contains(&VersionPart::Password);
        let gone = other_files(&entry, &version);
        let gone: Vec<String> = gone.into_iter().map(|(name, _)| name.to_string()).collect();
        let back = other_files(&version, &entry);
        let back: Vec<_> = back
            .into_iter()
            .map(|(name, file)| (name.to_string(), file.data.clone()))
            .collect();
        let version = Entry::clone(&version);
        // Later than the versions too. One can be newer than the entry, and it
        // would be there twice if the entry got its time with all it holds.
        let versions = entry.history.iter().flat_map(|it| it.get_entries());
        let times = versions.map(|version| version.times.last_modification);
        let after_the_entry = next_change_time([entry.times.last_modification]);
        let changed_at = times
            .map(|time| next_change_time([time]))
            .fold(after_the_entry, Ord::max);

        if new_password {
            self.strengths.forget(id);
        }
        let mut entry = self
            .database
            .entry_mut(id)
            .ok_or(MutationError::EntryNotFound)?;
        history::archive_before_bringing_back(&mut entry, number);
        match version.icon().cloned() {
            None => entry.set_icon_none(),
            Some(Icon::BuiltIn(icon)) => entry.set_icon_builtin(icon),
            // It is there: reading a file leaves out a picture that is not.
            Some(Icon::Custom(icon)) => {
                if entry.set_icon_custom(icon).is_err() {
                    entry.set_icon_none();
                }
            }
        }
        for name in &gone {
            entry.remove_attachment_by_name(name);
        }
        for (name, data) in back {
            // ponytail: stored once more beside the one of the version; the
            // library gives no way to share it.
            entry.add_attachment(name, data);
        }
        // Markers are no change of the person, so a version from before one
        // was made does not take it away.
        let mut custom_data = version.custom_data;
        custom_data.retain(|key, _| !is_ferrispass_marker(key));
        let markers = entry.custom_data.iter();
        let markers = markers.filter(|(key, _)| is_ferrispass_marker(key));
        custom_data.extend(markers.map(|(key, item)| (key.clone(), item.clone())));
        entry.custom_data = custom_data;
        entry.fields = version.fields;
        entry.autotype = version.autotype;
        let mut tags = version.tags;
        tags.retain(|tag| !is_star(tag));
        tags.extend(entry.tags.iter().filter(|tag| is_star(tag)).cloned());
        entry.tags = tags;
        entry.foreground_color = version.foreground_color;
        entry.background_color = version.background_color;
        entry.override_url = version.override_url;
        entry.quality_check = version.quality_check;
        entry.times.expires = version.times.expires;
        entry.times.expiry = version.times.expiry;
        entry.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        Ok(BroughtBack::Done)
    }
}

/// A name for a list or a page. It can have millions of letters, and a list
/// holds many. What was cut stays longer than what a window reads of a name, so
/// it says there that the name goes on.
fn some_of(name: &str) -> String {
    match whole(name) {
        Some(name) => name.to_string(),
        None => format!("{}\u{2026}", start_of(name)),
    }
}

/// An entry can have a hundred thousand files, and only the few that are named
/// are copied.
fn file_names(entry: &EntryRef<'_>) -> FileNames {
    let mut names: Vec<&str> = entry.named_attachments().map(|(name, _)| name).collect();
    let count = names.len();
    if count > FILES_NAMED {
        names.select_nth_unstable(FILES_NAMED);
        names.truncate(FILES_NAMED);
    }
    names.sort_unstable();
    FileNames {
        first: names.into_iter().map(some_of).collect(),
        count,
    }
}

fn seen(entry: &EntryRef<'_>) -> HistorySeen {
    HistorySeen(history::fingerprint(entry))
}

/// How many earlier versions the entry has.
fn held(entry: &Entry) -> usize {
    let history = entry.history.as_ref();
    history.map_or(0, |history| history.get_entries().len())
}

/// The earlier version with this number, counted from the newest.
fn nth<'a>(entry: &'a EntryRef<'_>, number: usize) -> Option<EntryRef<'a>> {
    entry.historical(history::place_of(entry, number)?)
}

/// When a version was made. The epoch is what a merge writes for a time that
/// is missing.
fn made_at(version: &Entry) -> Option<DateTime<Utc>> {
    let known = |at: &NaiveDateTime| *at != Times::epoch();
    let at = version.times.last_modification.filter(known);
    at.map(|at| at.and_utc())
}

fn costs(entry: &EntryRef<'_>, number: usize) -> Costs {
    let (loses_now, older) = history::lost_by_bringing_back(entry, number);
    Costs { loses_now, older }
}

/// What of `entry` is another one once it holds what `version` holds.
fn to_bring_back<'a>(
    version: &'a EntryRef<'_>,
    entry: &'a EntryRef<'_>,
) -> BTreeSet<VersionPart<&'a str>> {
    let mut parts = differing(version, entry);
    parts.remove(&VersionPart::Star);
    parts
}

/// The parts that are not the same in two versions of one entry. What
/// programs write by themselves is none: generated data, a usual field that is
/// empty in the one and missing in the other, and its protection.
fn differing<'a>(one: &'a EntryRef<'_>, other: &'a EntryRef<'_>) -> BTreeSet<VersionPart<&'a str>> {
    let mut parts = BTreeSet::new();
    let sides = [(one, other), (other, one)];
    for (this, that) in sides {
        for (key, value) in &this.fields {
            let part = part_of(key);
            let theirs = that.fields.get(key);
            let same = match (&part, theirs) {
                (VersionPart::Field(_), Some(theirs)) => value == theirs,
                (_, Some(theirs)) => value.get() == theirs.get(),
                (VersionPart::Field(_), None) => false,
                (_, None) => value.get().is_empty(),
            };
            if !same {
                parts.insert(part);
            }
        }
    }
    let mut note = |same: bool, part| {
        if !same {
            parts.insert(part);
        }
    };
    note(
        expires_at(&one.times) == expires_at(&other.times),
        VersionPart::Expires,
    );
    let files = other_files(one, other).is_empty() && other_files(other, one).is_empty();
    note(files, VersionPart::Files);
    let [here, there] = [one, other].map(|version| tags_and_star(version));
    note(here.0 == there.0, VersionPart::Tags);
    note(here.1 == there.1, VersionPart::Star);
    note(entry_icons_equivalent(one, other), VersionPart::Icon);
    let other_url = |entry: &'a Entry| entry.override_url.as_deref().unwrap_or_default();
    note(
        autotype_equivalent(one.autotype.as_ref(), other.autotype.as_ref())
            && custom_data_equivalent(&one.custom_data, &other.custom_data)
            && one.foreground_color == other.foreground_color
            && one.background_color == other.background_color
            && other_url(one) == other_url(other)
            && one.quality_check.unwrap_or(true) == other.quality_check.unwrap_or(true),
        VersionPart::Other,
    );
    parts
}

fn part_of(key: &str) -> VersionPart<&str> {
    match key {
        fields::TITLE => VersionPart::Title,
        fields::USERNAME => VersionPart::User,
        fields::PASSWORD => VersionPart::Password,
        fields::URL => VersionPart::Address,
        fields::NOTES => VersionPart::Notes,
        fields::OTP | "TOTP Seed" | "TOTP Settings" => VersionPart::OneTimeCode,
        _ if key.starts_with("TimeOtp-") || key.starts_with("HmacOtp-") => VersionPart::OneTimeCode,
        _ if key.starts_with("KPEX_PASSKEY_") => VersionPart::Passkey,
        _ => VersionPart::Field(key),
    }
}

/// The tags in no order, and whether the star is among them.
fn tags_and_star(entry: &Entry) -> (BTreeSet<&str>, bool) {
    let mut tags: BTreeSet<&str> = entry.tags.iter().map(String::as_str).collect();
    let all = tags.len();
    tags.retain(|tag| !is_star(tag));
    let starred = tags.len() < all;
    (tags, starred)
}

/// The files of `one` that `other` has not, or not with that name and those
/// contents.
fn other_files<'a>(
    one: &'a EntryRef<'_>,
    other: &EntryRef<'_>,
) -> Vec<(&'a str, AttachmentRef<'a>)> {
    let mut files: Vec<_> = one.named_attachments().collect();
    files.retain(|(name, file)| {
        let theirs = other.attachment_by_name(name);
        !theirs.is_some_and(|it| it.id() == file.id() || it.data.get() == file.data.get())
    });
    files
}
