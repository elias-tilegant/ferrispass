//! Saving an edit onto an entry that may have changed while its editor was
//! open.
//!
//! An editor holds an entry for as long as the person types, and a sync can
//! change that same entry meanwhile. So an edit is not written as a whole
//! entry. There are three versions of each field: what the entry held when the
//! editor opened, what the editor holds now, and what the entry holds now.
//!
//! - Changed on one side only: that side counts.
//! - Changed on both sides to the same value: nothing to do.
//! - Changed on both sides to different values: a question, and nothing at all
//!   is written until it is answered.
//!
//! [`merge_edit`] decides this and touches nothing. [`VaultDocument::save_edit`]
//! compares and writes in one step, on the entry as it is at that moment, so
//! no change slips in between the answer and the write.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::NaiveDateTime;
use keepass::db::{EntryId, GroupId, Times, fields};
use zeroize::Zeroizing;

use super::files::{EntryFile, FileWrites, are_too_large, merge_files};
use super::{
    EntryDraft, MutationError, VaultDocument, archive_and_move, find_entry_id, find_group_id,
    group_is_within, next_change_time,
};
use crate::domain::CustomField;
use crate::keepass::history::archive;
use crate::keepass::repository::{STANDARD_FIELDS, collect_custom_fields};

#[cfg(test)]
mod tests;

/// A field of an entry, as a question names it.
#[derive(Clone, PartialEq, Eq)]
pub enum EntryField {
    Title,
    Username,
    Password,
    Url,
    Notes,
    OneTimeCode,
    /// An extra field, by its key. The fields of a SAP system are extra
    /// fields as well.
    Extra(String),
    /// When the entry expires.
    Expires,
    /// The folder the entry is in.
    Folder,
}

impl EntryField {
    /// The key KeePass knows the field by. Folder and expiry have none.
    fn key(&self) -> Option<&str> {
        Some(match self {
            Self::Title => fields::TITLE,
            Self::Username => fields::USERNAME,
            Self::Password => fields::PASSWORD,
            Self::Url => fields::URL,
            Self::Notes => fields::NOTES,
            Self::OneTimeCode => fields::OTP,
            Self::Extra(key) => key,
            Self::Expires | Self::Folder => return None,
        })
    }
}

/// The key of an extra field is the person's own text, so only its length is
/// printed.
impl std::fmt::Debug for EntryField {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Title => formatter.write_str("Title"),
            Self::Username => formatter.write_str("Username"),
            Self::Password => formatter.write_str("Password"),
            Self::Url => formatter.write_str("Url"),
            Self::Notes => formatter.write_str("Notes"),
            Self::OneTimeCode => formatter.write_str("OneTimeCode"),
            Self::Extra(key) => write!(formatter, "Extra({} chars)", key.chars().count()),
            Self::Expires => formatter.write_str("Expires"),
            Self::Folder => formatter.write_str("Folder"),
        }
    }
}

/// What a field holds. Wiped on drop, and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct FieldValue {
    pub text: Zeroizing<String>,
    pub protected: bool,
}

impl FieldValue {
    fn new(text: &str, protected: bool) -> Self {
        Self {
            text: Zeroizing::new(text.to_string()),
            protected,
        }
    }

    fn of_time(time: NaiveDateTime) -> Self {
        Self::new(&time.format(TIME).to_string(), false)
    }

    /// The time in UTC that an [`EntryField::Expires`] stands for.
    pub fn time(&self) -> Option<NaiveDateTime> {
        NaiveDateTime::parse_from_str(&self.text, TIME).ok()
    }
}

const TIME: &str = "%Y-%m-%dT%H:%M:%S%.f";

/// The value must stay in a zeroizing container. Checked at compile time, as
/// for `EntryDraft`: reading the freed memory to prove it is undefined
/// behavior.
const _: fn(&FieldValue) = |value| {
    fn wipes_on_drop(_: &Zeroizing<String>) {}
    wipes_on_drop(&value.text);
};

impl std::fmt::Debug for FieldValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FieldValue")
            .field("has_text", &!self.text.is_empty())
            .field("protected", &self.protected)
            .finish()
    }
}

/// A field that was changed in the editor and elsewhere, to different values.
/// It carries the other value as it was when the question came up, because
/// that is the one the answer is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldQuestion {
    pub field: EntryField,
    /// What the entry holds now. `None` for an extra field that was removed
    /// there, and for an entry that does not expire there. For
    /// [`EntryField::Folder`] the text is the folder's id, and for
    /// [`EntryField::Expires`] what [`FieldValue::time`] reads.
    pub theirs: Option<FieldValue>,
    /// The editor removed the extra field instead of changing it.
    pub removed_here: bool,
    /// The value is not shown unless the person asks for it.
    pub secret: bool,
}

/// What an entry held when an editor opened it. The editor keeps this next to
/// what the person types and hands both to [`VaultDocument::save_edit`].
#[derive(Clone)]
pub struct OpenedEntry {
    entry_id: String,
    group_id: String,
    in_trash: bool,
    fields: EntryDraft,
}

impl std::fmt::Debug for OpenedEntry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenedEntry")
            .field("in_trash", &self.in_trash)
            .field("fields", &self.fields)
            .finish_non_exhaustive()
    }
}

impl OpenedEntry {
    pub fn entry_id(&self) -> &str {
        &self.entry_id
    }

    pub fn group_id(&self) -> &str {
        &self.group_id
    }

    pub fn fields(&self) -> &EntryDraft {
        &self.fields
    }

    /// Whether an editor should leave this entry alone. An editor draws its
    /// text fields all at once and goes over the whole draft with every key,
    /// and a vault can hold a hundred thousand fields, tags or files or a
    /// hundred million letters in one entry.
    pub fn is_too_much_to_edit(&self) -> bool {
        /// Extra fields, tags, and files.
        const MOST_FIELDS: usize = 1_000;
        const MOST_TEXT: usize = 1_000_000;
        let EntryDraft {
            title,
            username,
            password,
            url,
            notes,
            tags,
            otp,
            expires: _,
            custom_fields,
            files,
        } = &self.fields;
        let texts = [title, username, &**password, url, notes, &**otp];
        let extra = custom_fields
            .iter()
            .flat_map(|field| [&field.key, &field.value]);
        let text = texts.into_iter().chain(tags).chain(extra);
        let text = text.map(String::len);
        let names = files.iter().map(|file| file.name().len());
        let counts = [custom_fields.len(), tags.len(), files.len()];
        counts.into_iter().any(|count| count > MOST_FIELDS)
            || text.chain(names).sum::<usize>() > MOST_TEXT
            || are_too_large(files.iter().map(EntryFile::size))
    }

    /// The person has answered `question`, and `took_other` says how. From
    /// here on the other value counts as the one the editor opened with: a
    /// field kept as it was typed differs from it and is written, and a field
    /// that took the other value does not and stays. If the entry changed once
    /// more after the question, the new value differs from it too, and the
    /// next save asks again.
    pub fn answered(&mut self, question: &FieldQuestion, took_other: bool) {
        let mut theirs = question.theirs.clone();
        if question.field == EntryField::Folder {
            self.group_id = theirs.map_or_else(String::new, |folder| folder.text.to_string());
            return;
        }
        // Whether an extra field is protected is compared by itself. An editor
        // that keeps its own text also keeps the protection it opened with, so
        // a change of that elsewhere has to go on counting as one.
        if matches!(question.field, EntryField::Extra(_))
            && !took_other
            && !question.removed_here
            && let Some(was) = self.fields.value(&question.field)
            && let Some(theirs) = &mut theirs
        {
            theirs.protected = was.protected;
        }
        self.fields.put(&question.field, theirs);
    }

    /// Takes over what happened to the entry since it was `seen`.
    pub(super) fn follow(&mut self, seen: &OpenedEntry, now: &OpenedEntry) {
        let change = merge_edit(&seen.fields, &now.fields, &seen.fields);
        for write in change.writes {
            self.fields.put(&write.field, write.value);
        }
        let tags = merge_tags(&seen.fields.tags, &now.fields.tags, &self.fields.tags);
        if let Some(tags) = tags {
            self.fields.tags = tags;
        }
        change.files.apply_to(&mut self.fields.files);
        if now.group_id != seen.group_id {
            self.group_id.clone_from(&now.group_id);
        }
    }
}

impl EntryDraft {
    /// `None` for an extra field that is not there, for an entry that never
    /// expires, and for the folder, which is no part of the draft.
    pub fn value(&self, field: &EntryField) -> Option<FieldValue> {
        let (text, protected) = match field {
            EntryField::Title => (self.title.as_str(), false),
            EntryField::Username => (self.username.as_str(), false),
            EntryField::Password => (self.password.as_str(), true),
            EntryField::Url => (self.url.as_str(), false),
            EntryField::Notes => (self.notes.as_str(), false),
            EntryField::OneTimeCode => (self.otp.as_str(), true),
            EntryField::Extra(key) => {
                let extra = self.custom_fields.iter().find(|field| field.key == *key)?;
                (extra.value.as_str(), extra.protected)
            }
            EntryField::Expires => return self.expires.map(FieldValue::of_time),
            EntryField::Folder => return None,
        };
        Some(FieldValue::new(text, protected))
    }

    /// `None` takes an extra field away and empties any other. An extra field
    /// that is there keeps its place.
    pub fn put(&mut self, field: &EntryField, value: Option<FieldValue>) {
        if *field == EntryField::Expires {
            self.expires = value.and_then(|value| value.time());
            return;
        }
        let EntryField::Extra(key) = field else {
            let text = value.map(|value| value.text).unwrap_or_default();
            match field {
                EntryField::Title => self.title = text.to_string(),
                EntryField::Username => self.username = text.to_string(),
                EntryField::Password => self.password = text,
                EntryField::Url => self.url = text.to_string(),
                EntryField::Notes => self.notes = text.to_string(),
                EntryField::OneTimeCode => self.otp = text,
                EntryField::Extra(_) | EntryField::Expires | EntryField::Folder => {}
            }
            return;
        };
        let at = self.custom_fields.iter().position(|it| it.key == *key);
        match (at, value) {
            (Some(at), Some(value)) => {
                let extra = &mut self.custom_fields[at];
                *extra = CustomField {
                    key: key.clone(),
                    value: value.text.to_string(),
                    protected: value.protected,
                };
            }
            (None, Some(value)) => self.custom_fields.push(CustomField {
                key: key.clone(),
                value: value.text.to_string(),
                protected: value.protected,
            }),
            (Some(at), None) => {
                self.custom_fields.remove(at);
            }
            (None, None) => {}
        }
    }
}

/// How an entry went away while its editor was open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// It is in the Trash, put there at this time. An answer counts for that
    /// one: an entry that was restored and deleted again is asked about again.
    InTrash(Option<NaiveDateTime>),
    /// It is not in the vault any more.
    ForGood,
}

/// What came of [`VaultDocument::save_edit`].
#[derive(Debug, PartialEq, Eq)]
pub enum EditOutcome {
    Done(EditDone),
    /// Nothing was written. Each question needs an answer first, through
    /// [`OpenedEntry::answered`].
    Ask(Vec<FieldQuestion>),
    /// Nothing was written: the entry was deleted meanwhile. Handing the same
    /// value back to `save_edit` brings it back.
    Deleted(Deleted),
}

/// A saved edit, for the sentence that says so.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EditDone {
    pub fields_changed: bool,
    /// The entry has another password now than before the save. One that was
    /// only taken away does not count.
    pub new_password: bool,
    /// The folder this save moved the entry to.
    pub moved_to: Option<String>,
    /// The folder the entry is in because it was moved elsewhere while the
    /// editor was open, and the editor left the folder alone.
    pub found_in: Option<String>,
    /// The entry was in the Trash and is in `moved_to` now.
    pub brought_back: bool,
    /// The entry had been deleted for good and is a new one now, with this
    /// id.
    pub new_entry: Option<String>,
}

impl EditDone {
    /// Whether anything was written.
    pub fn wrote(&self) -> bool {
        self.fields_changed || self.moved_to.is_some() || self.new_entry.is_some()
    }
}

/// One field to write. `None` removes an extra field, and lets an entry never
/// expire.
#[derive(Debug, PartialEq, Eq)]
pub struct FieldWrite {
    pub field: EntryField,
    pub value: Option<FieldValue>,
}

/// What [`merge_edit`] decided. While there are questions, nothing of it is
/// written.
#[derive(Default, PartialEq, Eq)]
pub struct EditMerge {
    pub writes: Vec<FieldWrite>,
    pub tags: Option<Vec<String>>,
    pub files: FileWrites,
    pub questions: Vec<FieldQuestion>,
}

/// Tags are the person's own text, so only their number is printed.
impl std::fmt::Debug for EditMerge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EditMerge")
            .field("writes", &self.writes)
            .field("tag_count", &self.tags.as_ref().map(Vec::len))
            .field("files", &self.files)
            .field("questions", &self.questions)
            .finish()
    }
}

impl EditMerge {
    fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.tags.is_none() && self.files.is_empty()
    }

    /// Whether the entry has another password afterwards, or none any more.
    /// The one it has already is never written again.
    fn writes_the_password(&self) -> bool {
        let mut writes = self.writes.iter();
        writes.any(|write| write.field == EntryField::Password)
    }

    /// The same, but not for a password that is taken away.
    fn gives_a_password(&self) -> bool {
        let mut writes = self.writes.iter();
        writes.any(|write| {
            let text = write.value.as_ref().map(|value| &value.text);
            write.field == EntryField::Password && text.is_some_and(|text| !text.is_empty())
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    /// What the entry holds stays.
    Current,
    /// What the editor holds is written.
    Mine,
    /// Both changed it, to different values.
    Ask,
}

fn decide<T: PartialEq + ?Sized>(opened: &T, mine: &T, current: &T) -> Side {
    if mine == opened || mine == current {
        Side::Current
    } else if current == opened {
        Side::Mine
    } else {
        Side::Ask
    }
}

/// Decides field by field what an edit writes: `opened` is what the entry held
/// when the editor opened, `mine` what the editor holds, `current` what the
/// entry holds now.
pub fn merge_edit(opened: &EntryDraft, mine: &EntryDraft, current: &EntryDraft) -> EditMerge {
    // By name and without `..`: a field that is added to the draft has to be
    // compared here before this compiles again.
    let EntryDraft {
        title,
        username,
        password,
        url,
        notes,
        tags,
        otp,
        expires,
        custom_fields,
        files,
    } = opened;

    let mut merge = EditMerge::default();
    for (field, opened, mine, current, secret) in [
        (
            EntryField::Title,
            title.as_str(),
            mine.title.as_str(),
            current.title.as_str(),
            false,
        ),
        (
            EntryField::Username,
            username,
            &mine.username,
            &current.username,
            false,
        ),
        (
            EntryField::Password,
            password,
            &mine.password,
            &current.password,
            true,
        ),
        (EntryField::Url, url, &mine.url, &current.url, false),
        (EntryField::Notes, notes, &mine.notes, &current.notes, false),
        // Blanks around a one-time code are dropped when it is saved, so
        // they are no change either.
        (
            EntryField::OneTimeCode,
            otp.trim(),
            mine.otp.trim(),
            current.otp.trim(),
            true,
        ),
    ] {
        match decide(opened, mine, current) {
            Side::Current => {}
            Side::Mine => merge.writes.push(FieldWrite {
                field,
                value: Some(FieldValue::new(mine, secret)),
            }),
            Side::Ask => merge.questions.push(FieldQuestion {
                field,
                theirs: Some(FieldValue::new(current, secret)),
                removed_here: false,
                secret,
            }),
        }
    }
    merge.tags = merge_tags(tags, &mine.tags, &current.tags);
    merge.files = merge_files(files, &mine.files, &current.files);
    match decide(expires, &mine.expires, &current.expires) {
        Side::Current => {}
        Side::Mine => merge.writes.push(FieldWrite {
            field: EntryField::Expires,
            value: mine.value(&EntryField::Expires),
        }),
        Side::Ask => merge.questions.push(FieldQuestion {
            field: EntryField::Expires,
            theirs: current.value(&EntryField::Expires),
            removed_here: mine.expires.is_none(),
            secret: false,
        }),
    }
    merge_extras(
        custom_fields,
        &mine.custom_fields,
        &current.custom_fields,
        &mut merge,
    );
    merge
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Extra<'a> {
    text: &'a str,
    protected: bool,
}

/// The extra fields by key. A row without a key is one the person added and
/// never filled, and a key without a name in the vault is nothing an editor
/// shows, so neither counts.
fn extras(fields: &[CustomField]) -> BTreeMap<&str, Extra<'_>> {
    fields
        .iter()
        .filter(|field| !field.key.trim().is_empty())
        .map(|field| {
            let extra = Extra {
                text: &field.value,
                protected: field.protected,
            };
            (field.key.as_str(), extra)
        })
        .collect()
}

/// The name an extra field is saved under. Blanks around it are dropped,
/// except where the entry has a field with them: that is the same field.
fn saved_name(key: &str, entry_has: impl Fn(&str) -> bool) -> &str {
    if entry_has(key) { key } else { key.trim() }
}

/// An extra field needs a name of its own. One called "Password" would replace
/// the password, past every question, and of two with one name only the last
/// would be left. `held` is what the entry has.
pub(super) fn check_names(
    mine: &[CustomField],
    held: &[&[CustomField]],
) -> Result<(), MutationError> {
    let held: BTreeSet<&str> = held
        .iter()
        .flat_map(|fields| fields.iter().map(|it| it.key.as_str()))
        .collect();
    let entry_has = |key: &str| held.contains(key);
    let mut names = BTreeSet::new();
    for field in mine {
        let name = saved_name(&field.key, entry_has);
        if name.trim().is_empty() {
            continue;
        }
        if let Some(built_in) = STANDARD_FIELDS.iter().find(|built_in| **built_in == name) {
            return Err(MutationError::BuiltInFieldName(built_in));
        }
        if !names.insert(name) {
            return Err(MutationError::FieldNameTwice);
        }
    }
    Ok(())
}

fn merge_extras(
    opened: &[CustomField],
    mine: &[CustomField],
    current: &[CustomField],
    merge: &mut EditMerge,
) {
    let opened = extras(opened);
    let current = extras(current);
    let entry_has = |key: &str| opened.contains_key(key) || current.contains_key(key);
    let mine: BTreeMap<&str, Extra<'_>> = extras(mine)
        .into_iter()
        .map(|(key, extra)| (saved_name(key, entry_has), extra))
        .collect();

    let keys: BTreeSet<&str> = opened
        .keys()
        .chain(mine.keys())
        .chain(current.keys())
        .copied()
        .collect();
    for key in keys {
        let (opened, mine, current) = (
            opened.get(key).copied(),
            mine.get(key).copied(),
            current.get(key).copied(),
        );
        let result = match decide(&opened, &mine, &current) {
            Side::Current => Ok(current),
            Side::Mine => Ok(mine),
            Side::Ask => merge_changed_extra(opened, mine, current),
        };
        match result {
            Ok(result) if result == current => {}
            Ok(result) => merge.writes.push(FieldWrite {
                field: EntryField::Extra(key.to_string()),
                value: result.map(|extra| FieldValue::new(extra.text, extra.protected)),
            }),
            Err(BothChanged) => merge.questions.push(FieldQuestion {
                field: EntryField::Extra(key.to_string()),
                theirs: current.map(|extra| FieldValue::new(extra.text, extra.protected)),
                removed_here: mine.is_none(),
                secret: [opened, mine, current]
                    .into_iter()
                    .flatten()
                    .any(|extra| extra.protected),
            }),
        }
    }
}

struct BothChanged;

/// An extra field that is different on both sides. Its text and whether it is
/// protected are two things: one side may have changed only the one, the other
/// side only the other.
fn merge_changed_extra<'a>(
    opened: Option<Extra<'a>>,
    mine: Option<Extra<'a>>,
    current: Option<Extra<'a>>,
) -> Result<Option<Extra<'a>>, BothChanged> {
    match (opened, mine, current) {
        (Some(opened), Some(mine), Some(current)) => {
            let text = match decide(opened.text, mine.text, current.text) {
                Side::Current => current.text,
                Side::Mine => mine.text,
                Side::Ask => return Err(BothChanged),
            };
            let protected = if mine.protected != opened.protected {
                mine.protected
            } else {
                current.protected
            };
            Ok(Some(Extra { text, protected }))
        }
        // Added on both sides with the same text, and one of them protects it.
        (None, Some(mine), Some(current)) if mine.text == current.text => Ok(Some(Extra {
            text: mine.text,
            protected: true,
        })),
        _ => Err(BothChanged),
    }
}

/// Tags are a set: what the editor added is added, what it took away is taken
/// away, and everything else stays as the entry has it. That cannot collide.
/// FerrisPass reads tags without regard to case, so two spellings are one tag.
/// The favorite mark is a tag as well.
fn merge_tags(opened: &[String], mine: &[String], current: &[String]) -> Option<Vec<String>> {
    match decide(opened, mine, current) {
        Side::Current => return None,
        Side::Mine => return Some(mine.to_vec()),
        Side::Ask => {}
    }
    // Each spelling by the tag it is one of. The first one counts.
    let spellings = |tags: &'_ [String]| -> HashMap<String, String> {
        let mut spellings = HashMap::new();
        for tag in tags {
            spellings
                .entry(tag.to_lowercase())
                .or_insert_with(|| tag.clone());
        }
        spellings
    };
    let [was, now, is] = [opened, mine, current].map(spellings);
    let mut merged: Vec<String> = Vec::new();
    for tag in current {
        let key = tag.to_lowercase();
        let kept = match (was.get(&key), now.get(&key)) {
            // Taken away here.
            (Some(_), None) => continue,
            // Written differently here, and as before there.
            (Some(was), Some(now)) if was == tag => now,
            _ => tag,
        };
        merged.push(kept.clone());
    }
    for tag in mine {
        let key = tag.to_lowercase();
        if !was.contains_key(&key) && !is.contains_key(&key) {
            merged.push(tag.clone());
        }
    }
    (merged != current).then_some(merged)
}

/// KeePass programs write some date into every entry and say in a second field
/// whether it counts. An entry that stops expiring keeps the date there.
pub(super) fn set_expiry(times: &mut Times, expires: Option<NaiveDateTime>) {
    times.expires = Some(expires.is_some());
    if expires.is_some() {
        times.expiry = expires;
    }
}

impl VaultDocument {
    /// Everything an editor needs to know about an entry before it lets the
    /// person type.
    pub fn open_entry(&self, entry_id: &str) -> Option<OpenedEntry> {
        let id = find_entry_id(&self.database, entry_id)?;
        let group = self.database.entry(id)?.parent().id();
        Some(OpenedEntry {
            entry_id: entry_id.to_string(),
            group_id: group.to_string(),
            in_trash: self.is_in_trash(group),
            fields: self.fields_and_files(id)?,
        })
    }

    /// The fields of an entry, for whoever only wants to read them.
    pub(crate) fn fields_of(&self, entry_id: &str) -> Option<EntryDraft> {
        self.held_fields(find_entry_id(&self.database, entry_id)?)
    }

    /// Saves what an editor changed, and only that. `opened` is the entry as
    /// the editor found it, `mine` what the editor holds now, and `folder` the
    /// folder picked in it, if one was.
    ///
    /// Everything is compared with the entry as it is in this moment, and
    /// either all of it is written or nothing: one version in the entry's
    /// history and one step of its clock, for the fields and the move
    /// together. A field the person did not touch is left exactly as it is,
    /// its protection included.
    ///
    /// `bring_back` is the answer to [`EditOutcome::Deleted`]. It counts only
    /// for what was asked: an entry that has gone from the Trash since then is
    /// asked about again.
    pub fn save_edit(
        &mut self,
        opened: &OpenedEntry,
        mine: &EntryDraft,
        folder: Option<&str>,
        bring_back: Option<Deleted>,
    ) -> Result<EditOutcome, MutationError> {
        // Picking the folder the entry was in is no change.
        let picked = match folder.filter(|folder| *folder != opened.group_id) {
            Some(folder) => Some(self.folder_outside_trash(folder)?),
            None => None,
        };
        let Some(entry_id) = find_entry_id(&self.database, &opened.entry_id) else {
            if bring_back != Some(Deleted::ForGood) {
                return Ok(EditOutcome::Deleted(Deleted::ForGood));
            }
            let folder = picked.unwrap_or_else(|| self.home_for(opened)).to_string();
            let new_entry = self.create_entry(&folder, mine)?;
            return Ok(EditOutcome::Done(EditDone {
                fields_changed: true,
                new_password: !mine.password.is_empty(),
                moved_to: Some(folder),
                new_entry: Some(new_entry),
                ..EditDone::default()
            }));
        };
        let entry = self
            .database
            .entry(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let parent = entry.parent().id();
        let deleted = !opened.in_trash && self.is_in_trash(parent);
        let in_trash = Deleted::InTrash(entry.times.location_changed);
        if deleted && bring_back != Some(in_trash) {
            return Ok(EditOutcome::Deleted(in_trash));
        }

        let current = self
            .fields_and_files(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        check_names(
            &mine.custom_fields,
            &[&opened.fields.custom_fields, &current.custom_fields],
        )?;
        let mut merge = merge_edit(opened.fields(), mine, &current);
        for question in &mut merge.questions {
            // Another client can protect any field. A question is no place to
            // show it then, whatever the field is called.
            let value = question.field.key().and_then(|key| entry.fields.get(key));
            question.secret |= value.is_some_and(|value| value.is_protected());
        }
        let moved_elsewhere = parent.to_string() != opened.group_id;
        let target = if deleted {
            Some(picked.unwrap_or_else(|| self.home_for(opened)))
        } else {
            picked.filter(|picked| *picked != parent)
        };
        if target.is_some() && moved_elsewhere && !deleted {
            merge.questions.push(FieldQuestion {
                field: EntryField::Folder,
                theirs: Some(FieldValue::new(&parent.to_string(), false)),
                removed_here: false,
                secret: false,
            });
        }
        if !merge.questions.is_empty() {
            return Ok(EditOutcome::Ask(merge.questions));
        }

        let done = EditDone {
            fields_changed: !merge.is_empty(),
            new_password: merge.gives_a_password(),
            moved_to: target.map(|target| target.to_string()),
            found_in: (moved_elsewhere && !deleted && picked.is_none()).then(|| parent.to_string()),
            brought_back: deleted,
            new_entry: None,
        };
        self.write_edit(entry_id, &merge, target)?;
        Ok(EditOutcome::Done(done))
    }

    /// Changes fields of an entry in one step, for a caller that does not hold
    /// the entry over time, as the command line does. Only what `change` left
    /// different is written.
    pub fn change_entry(
        &mut self,
        entry_id: &str,
        change: impl FnOnce(&mut EntryDraft),
    ) -> Result<(), MutationError> {
        let id = find_entry_id(&self.database, entry_id).ok_or(MutationError::EntryNotFound)?;
        let current = self
            .fields_and_files(id)
            .ok_or(MutationError::EntryNotFound)?;
        let mut changed = current.clone();
        change(&mut changed);
        check_names(&changed.custom_fields, &[&current.custom_fields])?;
        let merge = merge_edit(&current, &changed, &current);
        self.write_edit(id, &merge, None)
    }

    /// Gives an entry the icon that was fetched for it, unless it has one by
    /// now or its address is another one. Fetching the icons of a whole vault
    /// takes minutes, and the entry can change in that time. Says whether the
    /// icon was set.
    pub fn set_fetched_icon(
        &mut self,
        entry_id: &str,
        fetched_from: &str,
        icon: Vec<u8>,
    ) -> Result<bool, MutationError> {
        let id = find_entry_id(&self.database, entry_id).ok_or(MutationError::EntryNotFound)?;
        let entry = self
            .database
            .entry(id)
            .ok_or(MutationError::EntryNotFound)?;
        if entry.custom_icon().is_some()
            || entry.get_url().unwrap_or_default() != fetched_from
            || self.is_in_trash(entry.parent().id())
        {
            return Ok(false);
        }
        self.set_entry_custom_icon(entry_id, icon)?;
        Ok(true)
    }

    fn write_edit(
        &mut self,
        entry_id: EntryId,
        merge: &EditMerge,
        target: Option<GroupId>,
    ) -> Result<(), MutationError> {
        debug_assert!(merge.questions.is_empty(), "nothing is written unasked");
        // An edit that changed nothing leaves no version in the history.
        if merge.is_empty() && target.is_none() {
            return Ok(());
        }
        let from_trash = self
            .database
            .entry(entry_id)
            .is_some_and(|entry| self.is_in_trash(entry.parent().id()));
        let mut entry = self
            .database
            .entry_mut(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        // A move advances both clocks, as in `move_entry`.
        let last_change = match target {
            Some(_) => entry
                .times
                .last_modification
                .max(entry.times.location_changed),
            None => entry.times.last_modification,
        };
        let changed_at = next_change_time(last_change);
        if merge.writes_the_password() {
            self.strengths.forget(entry_id);
        }
        match target {
            Some(target) => archive_and_move(&mut entry, target)?,
            None => archive(&mut entry),
        }
        if target.is_some() {
            if from_trash {
                entry.previous_parent_group = None;
            }
            entry.times.location_changed = Some(changed_at);
        }
        for write in &merge.writes {
            if write.field == EntryField::Expires {
                let time = write.value.as_ref().and_then(FieldValue::time);
                set_expiry(&mut entry.times, time);
            }
            // The folder is not a field of the entry; it is `target`.
            let Some(key) = write.field.key() else {
                continue;
            };
            let extra = matches!(write.field, EntryField::Extra(_));
            let Some(value) = &write.value else {
                if extra {
                    entry.fields.remove(key);
                }
                continue;
            };
            // Another client can protect any field. The editor doesn't show
            // that for a built-in one, so it stays.
            let stays_protected = !extra
                && entry
                    .fields
                    .get(key)
                    .is_some_and(|current| current.is_protected());
            if value.protected || stays_protected {
                entry.set_protected(key, value.text.as_str());
            } else {
                entry.set_unprotected(key, value.text.as_str());
            }
        }
        if let Some(tags) = &merge.tags {
            entry.tags = tags.clone();
        }
        for name in &merge.files.removed {
            entry.remove_attachment_by_name(name);
        }
        for file in &merge.files.added {
            entry.add_attachment(file.name(), file.value());
        }
        entry.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        Ok(())
    }

    fn fields_and_files(&self, entry_id: EntryId) -> Option<EntryDraft> {
        Some(EntryDraft {
            files: self.held_files(entry_id),
            ..self.held_fields(entry_id)?
        })
    }

    /// The fields as the entry holds them. The title is the real one, not the
    /// "Untitled" the list shows for an entry without one. The files are left
    /// out, because each call would copy what is in them.
    fn held_fields(&self, entry_id: EntryId) -> Option<EntryDraft> {
        let entry = self.database.entry(entry_id)?;
        let text = |key: &str| entry.get(key).unwrap_or_default().to_string();
        Some(EntryDraft {
            title: text(fields::TITLE),
            username: text(fields::USERNAME),
            password: Zeroizing::new(text(fields::PASSWORD)),
            url: text(fields::URL),
            notes: text(fields::NOTES),
            tags: entry.tags.clone(),
            otp: Zeroizing::new(text(fields::OTP)),
            expires: entry
                .times
                .expires
                .unwrap_or(false)
                .then_some(entry.times.expiry)
                .flatten(),
            custom_fields: collect_custom_fields(&entry),
            files: Vec::new(),
        })
    }

    pub(super) fn is_in_trash(&self, group: GroupId) -> bool {
        self.database
            .recycle_bin()
            .map(|bin| bin.id())
            .is_some_and(|bin| group_is_within(&self.database, group, bin))
    }

    /// The folder an entry or a new folder can be put into. One in the Trash is refused: the
    /// picker leaves the Trash out, but a sync can move the picked folder
    /// there while the editor is open, and the entry would land in the Trash
    /// without anyone having deleted it.
    pub(super) fn folder_outside_trash(&self, group_id: &str) -> Result<GroupId, MutationError> {
        let group = find_group_id(&self.database, group_id).ok_or(MutationError::GroupNotFound)?;
        if self.is_in_trash(group) {
            return Err(MutationError::GroupInRecycleBin);
        }
        Ok(group)
    }

    /// Where an entry that is brought back belongs: the folder the editor
    /// found it in, or the top of the vault if that is gone too.
    fn home_for(&self, opened: &OpenedEntry) -> GroupId {
        self.folder_outside_trash(&opened.group_id)
            .unwrap_or_else(|_| self.database.root().id())
    }
}
