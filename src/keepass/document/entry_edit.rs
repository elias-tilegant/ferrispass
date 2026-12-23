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

use std::collections::{BTreeMap, BTreeSet};

use keepass::db::{EntryId, GroupId, fields};
use zeroize::{Zeroize as _, Zeroizing};

use super::{
    EntryDraft, MutationError, VaultDocument, find_entry_id, find_group_id, group_is_within,
    next_change_time,
};
use crate::domain::CustomField;
use crate::keepass::repository::collect_custom_fields;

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
    /// The folder the entry is in.
    Folder,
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
}

/// The value must stay in a zeroizing container, and the held fields must wipe
/// what a draft does not. Checked at compile time, as for `EntryDraft`: reading
/// the freed memory to prove it is undefined behavior.
const _: fn(&FieldValue) = |value| {
    fn wipes_on_drop(_: &Zeroizing<String>) {}
    wipes_on_drop(&value.text);
};
const _: fn(HeldFields) = |held| {
    fn wipes_on_drop(_: impl zeroize::ZeroizeOnDrop) {}
    wipes_on_drop(held);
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
    /// there. For [`EntryField::Folder`] the text is the folder's id.
    pub theirs: Option<FieldValue>,
    /// The editor removed the extra field instead of changing it.
    pub removed_here: bool,
    /// The value is not shown unless the person asks for it.
    pub secret: bool,
}

/// The fields of an entry, taken out of the vault for a while. A draft wipes
/// its password and its one-time code by itself; this wipes the extra fields
/// too, which can hold a password as well.
struct HeldFields(EntryDraft);

impl Drop for HeldFields {
    fn drop(&mut self) {
        for field in &mut self.0.custom_fields {
            field.value.zeroize();
        }
    }
}

impl zeroize::ZeroizeOnDrop for HeldFields {}

/// What an entry held when an editor opened it. The editor keeps this next to
/// what the person types and hands both to [`VaultDocument::save_edit`].
pub struct OpenedEntry {
    entry_id: String,
    group_id: String,
    in_trash: bool,
    fields: HeldFields,
}

impl std::fmt::Debug for OpenedEntry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenedEntry")
            .field("in_trash", &self.in_trash)
            .field("fields", &self.fields.0)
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
        &self.fields.0
    }

    /// The person has answered `question`. From here on the other value counts
    /// as the one the editor opened with: a field kept as it was typed differs
    /// from it and is written, and a field that took the other value does not
    /// and stays. If the entry changed once more after the question, the new
    /// value differs from it too, and the next save asks again.
    pub fn answered(&mut self, question: &FieldQuestion) {
        let opened = &mut self.fields.0;
        let text = || {
            question
                .theirs
                .as_ref()
                .map(|value| value.text.clone())
                .unwrap_or_default()
        };
        match &question.field {
            EntryField::Title => opened.title = text().to_string(),
            EntryField::Username => opened.username = text().to_string(),
            EntryField::Password => opened.password = text(),
            EntryField::Url => opened.url = text().to_string(),
            EntryField::Notes => opened.notes = text().to_string(),
            EntryField::OneTimeCode => opened.otp = text(),
            EntryField::Folder => self.group_id = text().to_string(),
            EntryField::Extra(key) => {
                let at = opened
                    .custom_fields
                    .iter()
                    .position(|field| field.key == *key);
                match (at, &question.theirs) {
                    // The question was about the text. Whether the field is
                    // protected is compared by itself, so that a change of
                    // that elsewhere is not lost here.
                    (Some(at), Some(theirs)) if !question.removed_here => {
                        let field = &mut opened.custom_fields[at];
                        field.value.zeroize();
                        field.value = theirs.text.to_string();
                    }
                    (at, theirs) => {
                        if let Some(at) = at {
                            opened.custom_fields.remove(at).value.zeroize();
                        }
                        if let Some(theirs) = theirs {
                            opened.custom_fields.push(CustomField {
                                key: key.clone(),
                                value: theirs.text.to_string(),
                                protected: theirs.protected,
                            });
                        }
                    }
                }
            }
        }
    }
}

/// How an entry went away while its editor was open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// It is in the Trash.
    InTrash,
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
    /// The folder this save moved the entry to.
    pub moved_to: Option<String>,
    /// The folder the entry is in because it was moved elsewhere while the
    /// editor was open, and the editor left the folder alone.
    pub found_in: Option<String>,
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

/// One field to write. `None` removes an extra field.
#[derive(Debug, PartialEq, Eq)]
pub struct FieldWrite {
    pub field: EntryField,
    pub value: Option<FieldValue>,
}

/// What [`merge_edit`] decided. While there are questions, nothing of it is
/// written.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EditMerge {
    pub writes: Vec<FieldWrite>,
    pub tags: Option<Vec<String>>,
    pub questions: Vec<FieldQuestion>,
}

impl EditMerge {
    fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.tags.is_none()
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
        custom_fields,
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

fn merge_extras(
    opened: &[CustomField],
    mine: &[CustomField],
    current: &[CustomField],
    merge: &mut EditMerge,
) {
    let opened = extras(opened);
    let current = extras(current);
    // A key is saved without the blanks around it, except for one the entry
    // has with them: that is the same field.
    let mine: BTreeMap<&str, Extra<'_>> = extras(mine)
        .into_iter()
        .map(|(key, extra)| {
            let known = opened.contains_key(key) || current.contains_key(key);
            (if known { key } else { key.trim() }, extra)
        })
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
    let find = |tags: &'_ [String], tag: &str| -> Option<usize> {
        let tag = tag.to_lowercase();
        tags.iter().position(|other| other.to_lowercase() == tag)
    };
    let mut merged: Vec<String> = Vec::new();
    for tag in current {
        let kept = match (find(opened, tag), find(mine, tag)) {
            // Taken away here.
            (Some(_), None) => continue,
            // Written differently here, and as before there.
            (Some(was), Some(now)) if opened[was] == *tag => &mine[now],
            _ => tag,
        };
        merged.push(kept.clone());
    }
    for tag in mine {
        if find(opened, tag).is_none() && find(current, tag).is_none() {
            merged.push(tag.clone());
        }
    }
    (merged != current).then_some(merged)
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
            fields: self.held_fields(id)?,
        })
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
                moved_to: Some(folder),
                new_entry: Some(new_entry),
                ..EditDone::default()
            }));
        };
        let parent = self
            .database
            .entry(entry_id)
            .ok_or(MutationError::EntryNotFound)?
            .parent()
            .id();
        let deleted = !opened.in_trash && self.is_in_trash(parent);
        if deleted && bring_back != Some(Deleted::InTrash) {
            return Ok(EditOutcome::Deleted(Deleted::InTrash));
        }

        let current = self
            .held_fields(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let mut merge = merge_edit(opened.fields(), mine, &current.0);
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
            moved_to: target.map(|target| target.to_string()),
            found_in: (moved_elsewhere && !deleted && target.is_none()).then(|| parent.to_string()),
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
        let current = self.held_fields(id).ok_or(MutationError::EntryNotFound)?;
        let mut changed = HeldFields(current.0.clone());
        change(&mut changed.0);
        let merge = merge_edit(&current.0, &changed.0, &current.0);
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
        let mut entry = entry.track_changes();
        if let Some(target) = target {
            entry
                .move_to(target)
                .map_err(|_| MutationError::GroupNotFound)?;
            if from_trash {
                entry.previous_parent_group = None;
            }
            entry.times.location_changed = Some(changed_at);
        }
        for write in &merge.writes {
            let (key, value) = match (&write.field, &write.value) {
                (EntryField::Extra(key), Some(value)) => {
                    if value.protected {
                        entry.set_protected(key, value.text.as_str());
                    } else {
                        entry.set_unprotected(key, value.text.as_str());
                    }
                    continue;
                }
                (EntryField::Extra(key), None) => {
                    entry.as_mut().fields.remove(key);
                    continue;
                }
                (EntryField::Title, value) => (fields::TITLE, value),
                (EntryField::Username, value) => (fields::USERNAME, value),
                (EntryField::Password, value) => (fields::PASSWORD, value),
                (EntryField::Url, value) => (fields::URL, value),
                (EntryField::Notes, value) => (fields::NOTES, value),
                (EntryField::OneTimeCode, value) => (fields::OTP, value),
                // The folder is not a field of the entry; it is `target`.
                (EntryField::Folder, _) => continue,
            };
            let Some(value) = value else { continue };
            // A field another client marked as protected stays protected.
            let protected = value.protected
                || entry
                    .fields
                    .get(key)
                    .is_some_and(|current| current.is_protected());
            if protected {
                entry.set_protected(key, value.text.as_str());
            } else {
                entry.set_unprotected(key, value.text.as_str());
            }
        }
        if let Some(tags) = &merge.tags {
            entry.as_mut().tags = tags.clone();
        }
        entry.times.last_modification = Some(changed_at);
        drop(entry);
        self.refresh_snapshot();
        Ok(())
    }

    /// The fields as the entry holds them. The title is the real one, not the
    /// "Untitled" the list shows for an entry without one.
    fn held_fields(&self, entry_id: EntryId) -> Option<HeldFields> {
        let entry = self.database.entry(entry_id)?;
        let text = |key: &str| entry.get(key).unwrap_or_default().to_string();
        Some(HeldFields(EntryDraft {
            title: text(fields::TITLE),
            username: text(fields::USERNAME),
            password: Zeroizing::new(text(fields::PASSWORD)),
            url: text(fields::URL),
            notes: text(fields::NOTES),
            tags: entry.tags.clone(),
            otp: Zeroizing::new(text(fields::OTP)),
            custom_fields: collect_custom_fields(&entry),
        }))
    }

    fn is_in_trash(&self, group: GroupId) -> bool {
        self.database
            .recycle_bin()
            .map(|bin| bin.id())
            .is_some_and(|bin| group_is_within(&self.database, group, bin))
    }

    /// The folder an entry can be put into. One in the Trash is refused: the
    /// picker leaves the Trash out, but a sync can move the picked folder
    /// there while the editor is open, and the entry would land in the Trash
    /// without anyone having deleted it.
    fn folder_outside_trash(&self, group_id: &str) -> Result<GroupId, MutationError> {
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
