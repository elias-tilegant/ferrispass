//! One entry while somebody edits it: what is in the form, and what of that
//! is a change.
//!
//! The changes are what a save would write into the file, found by the same
//! comparison. So the number the editor shows and what is saved can't differ,
//! and setting a value back by hand takes its change away.

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use zeroize::Zeroizing;

use super::EditKind;
use crate::app::state::VaultSessionId;
use crate::domain::CustomField;
use crate::keepass::password_rule::PasswordRule;
use crate::keepass::{
    Editing, EntryDraft, EntryField, FieldQuestion, FieldValue, FieldWrite, merge_edit,
};

#[cfg(test)]
mod tests;

/// A place in the form that can be changed and taken back by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormField {
    /// All tags together.
    Tags,
    /// The folder is one of them.
    Entry(EntryField),
}

impl From<EntryField> for FormField {
    fn from(field: EntryField) -> Self {
        Self::Entry(field)
    }
}

/// What the form holds, next to the entry it is about. Opened, saved and given
/// up through [`crate::app::AppState`].
#[derive(Debug)]
pub struct EditSession {
    /// The vault it was opened in. It is never saved into another one.
    vault: VaultSessionId,
    pub(in crate::app) editing: Editing,
    /// What a new entry began with.
    blank: Form,
    form: Form,
    kind: EditKind,
    /// The rule the password in the form was made with.
    rolled: Option<PasswordRule>,
}

/// Wiped when dropped, as [`EntryDraft`] is, and as silent about its content.
#[derive(Clone, Debug, Default)]
struct Form {
    fields: EntryDraft,
    folder: String,
}

impl EditSession {
    pub(in crate::app) fn open(vault: VaultSessionId, editing: Editing) -> Self {
        let fields = editing.in_vault().map(|entry| EditKind::of(entry.fields()));
        Self::new(
            vault,
            editing,
            fields.unwrap_or(EditKind::Login),
            String::new(),
        )
    }

    pub(in crate::app) fn open_new(vault: VaultSessionId, kind: EditKind, folder: &str) -> Self {
        Self::new(vault, Editing::default(), kind, folder.to_string())
    }

    fn new(vault: VaultSessionId, editing: Editing, kind: EditKind, folder: String) -> Self {
        let blank = Form {
            folder,
            ..Form::default()
        };
        let mut session = Self {
            vault,
            editing,
            form: blank.clone(),
            blank,
            kind,
            rolled: None,
        };
        session.show_what_is_in_the_vault();
        session
    }

    pub(in crate::app) fn vault(&self) -> VaultSessionId {
        self.vault
    }

    /// The entry, or `None` while a new one was not saved yet.
    pub fn entry_id(&self) -> Option<&str> {
        self.editing.in_vault().map(|entry| entry.entry_id())
    }

    /// Whether the file has no such entry yet.
    pub fn is_new(&self) -> bool {
        self.editing.in_file().is_none()
    }

    /// What kind of entry the form shows.
    pub fn kind(&self) -> EditKind {
        self.kind
    }

    /// What is in the form.
    pub fn fields(&self) -> &EntryDraft {
        &self.form.fields
    }

    /// The folder the form shows.
    pub fn folder(&self) -> &str {
        &self.form.folder
    }

    /// What the file has, which the changes are counted against. Empty for a
    /// new entry.
    pub fn fields_in_file(&self) -> &EntryDraft {
        let in_file = self.editing.in_file();
        in_file.map_or(&self.blank.fields, |entry| entry.fields())
    }

    fn folder_in_file(&self) -> &str {
        let in_file = self.editing.in_file();
        in_file.map_or(&self.blank.folder, |entry| entry.group_id())
    }

    /// The text of a field, empty for one that is not there.
    pub fn text(&self, field: &EntryField) -> Zeroizing<String> {
        let value = self.form.fields.value(field);
        value.map(|value| value.text).unwrap_or_default()
    }

    /// Takes over what somebody typed. An extra field that was emptied goes
    /// away, unless the file has it empty as well: a field of an SAP system
    /// without a value is no field. For the extra fields the person named
    /// there is [`Self::set_extra`].
    pub fn set_text(&mut self, field: &EntryField, text: &str) {
        let before = self.fields_in_file().value(field);
        let value = FieldValue {
            text: Zeroizing::new(text.to_string()),
            protected: self
                .form
                .fields
                .value(field)
                .or_else(|| before.clone())
                .is_some_and(|value| value.protected),
        };
        let is_extra = matches!(field, EntryField::Extra(_));
        let is_gone = is_extra && text.is_empty() && before.as_ref() != Some(&value);
        if *field == EntryField::Password && *value.text != *self.form.fields.password {
            self.rolled = None;
        }
        self.form.fields.put(field, (!is_gone).then_some(value));
    }

    /// The last day the entry is valid, where this Mac is.
    pub fn valid_until(&self) -> Option<NaiveDate> {
        let expires = self.form.fields.expires?;
        Some(Local.from_utc_datetime(&expires).date_naive())
    }

    /// Lets the entry expire at the end of this day, or never. The day the
    /// file has is no change, whatever time of the day it has there.
    pub fn set_valid_until(&mut self, day: Option<NaiveDate>) {
        let in_file = self.fields_in_file().expires;
        let same_day = |time: &NaiveDateTime| {
            let there = Local.from_utc_datetime(time).date_naive();
            Some(there) == day
        };
        self.form.fields.expires = in_file
            .filter(same_day)
            .or_else(|| day.map(|day| end_of_day(day, &Local)));
    }

    pub fn set_folder(&mut self, folder: &str) {
        self.form.folder = folder.to_string();
    }

    /// The same tags in another order are no change.
    pub fn set_tags(&mut self, tags: Vec<String>) {
        let in_file = &self.fields_in_file().tags;
        let sorted = |tags: &[String]| {
            let mut tags = tags.to_vec();
            tags.sort_unstable();
            tags
        };
        let same = sorted(&tags) == sorted(in_file);
        self.form.fields.tags = if same { in_file.clone() } else { tags };
    }

    /// Adds an extra field and returns its row in `fields().custom_fields`.
    pub fn add_extra(&mut self, field: CustomField) -> usize {
        self.form.fields.custom_fields.push(field);
        self.form.fields.custom_fields.len() - 1
    }

    /// Name, value and protection of the extra field in this row.
    pub fn set_extra(&mut self, row: usize, field: CustomField) {
        if let Some(extra) = self.form.fields.custom_fields.get_mut(row) {
            *extra = field;
        }
    }

    pub fn remove_extra(&mut self, row: usize) {
        if row < self.form.fields.custom_fields.len() {
            self.form.fields.custom_fields.remove(row);
        }
    }

    /// Puts a new password into the form.
    pub fn roll_password(&mut self, rule: PasswordRule) {
        self.form.fields.password = super::roll(rule);
        self.rolled = Some(rule);
    }

    /// The rule the password in the form was made with. `None` once somebody
    /// has typed another one.
    pub fn rolled(&self) -> Option<PasswordRule> {
        self.rolled
    }

    /// Everything that differs from the file, each place once.
    pub fn changes(&self) -> Vec<FormField> {
        let (writes, tags) = self.writes();
        let renamed = self.renamed(&writes);
        let mut changes: Vec<FormField> = writes
            .iter()
            .filter(|write| !renamed.iter().any(|(was, _)| *was == write.field))
            .map(|write| write.field.clone().into())
            .collect();
        if tags {
            changes.push(FormField::Tags);
        }
        if self.form.folder != self.folder_in_file() {
            changes.push(EntryField::Folder.into());
        }
        changes
    }

    pub fn is_changed(&self, field: &FormField) -> bool {
        self.changes().contains(field)
    }

    pub fn has_changes(&self) -> bool {
        !self.changes().is_empty()
    }

    /// Whether the last save is in the open vault and not in the file.
    pub fn is_unsaved(&self) -> bool {
        self.editing.is_unsaved()
    }

    /// Puts one place back to what the file has. An extra field that was only
    /// renamed gets its name back.
    pub fn take_back(&mut self, field: &FormField) {
        let field = match field {
            FormField::Tags => {
                self.form.fields.tags = self.fields_in_file().tags.clone();
                return;
            }
            FormField::Entry(EntryField::Folder) => {
                self.form.folder = self.folder_in_file().to_string();
                return;
            }
            FormField::Entry(field) => field,
        };
        if *field == EntryField::Password {
            self.rolled = None;
        }
        let was = self.fields_in_file().value(field);
        let EntryField::Extra(key) = field else {
            self.form.fields.put(field, was);
            return;
        };
        let renamed = self.renamed(&self.writes().0);
        let old_name = renamed.into_iter().find(|(_, now)| now == field);
        // The name in the form can have blanks around it, which are dropped
        // when it is saved.
        let row = self.row_of(key);
        match (row, old_name) {
            (Some(row), Some((EntryField::Extra(old), _))) => {
                self.form.fields.custom_fields[row].key = old;
            }
            (Some(row), _) if was.is_none() => self.remove_extra(row),
            _ => self.form.fields.put(field, was),
        }
    }

    fn row_of(&self, key: &str) -> Option<usize> {
        let rows = &self.form.fields.custom_fields;
        let exact = rows.iter().position(|row| row.key == key);
        exact.or_else(|| rows.iter().position(|row| row.key.trim() == key))
    }

    /// Answers a question a save came back with. Save again after the last
    /// one.
    pub fn answer(&mut self, question: &FieldQuestion, take_other: bool) {
        self.editing.answered(question, take_other);
        if !take_other {
            return;
        }
        if question.field == EntryField::Password {
            self.rolled = None;
        }
        match (&question.field, &question.theirs) {
            (EntryField::Folder, Some(folder)) => self.form.folder = folder.text.to_string(),
            (field, theirs) => self.form.fields.put(field, theirs.clone()),
        }
    }

    /// The form shows the entry as the open vault has it: after a save also
    /// what was changed elsewhere, and after giving up what the file has.
    pub(in crate::app) fn show_what_is_in_the_vault(&mut self) {
        self.form = match self.editing.in_vault() {
            Some(entry) => Form {
                fields: entry.fields().clone(),
                folder: entry.group_id().to_string(),
            },
            None => self.blank.clone(),
        };
    }

    pub(in crate::app) fn forget_the_rule(&mut self) {
        self.rolled = None;
    }

    /// What a save would write into the file, and whether tags are part of it.
    fn writes(&self) -> (Vec<FieldWrite>, bool) {
        let in_file = self.fields_in_file();
        let merge = merge_edit(in_file, &self.form.fields, in_file);
        (merge.writes, merge.tags.is_some())
    }

    /// The extra fields that have the same value under another name: the old
    /// name and the new one. For the vault that is one field less and one
    /// more, for the person it is one change.
    fn renamed(&self, writes: &[FieldWrite]) -> Vec<(EntryField, EntryField)> {
        let in_file = self.fields_in_file();
        let writes = writes
            .iter()
            .filter(|write| matches!(write.field, EntryField::Extra(_)));
        let mut added: Vec<&FieldWrite> = writes
            .clone()
            .filter(|write| in_file.value(&write.field).is_none())
            .collect();
        let removed = writes.filter(|write| write.value.is_none());
        removed
            .filter_map(|write| {
                let was = in_file.value(&write.field);
                let now = added.iter().position(|added| added.value == was)?;
                Some((write.field.clone(), added.remove(now).field.clone()))
            })
            .collect()
    }
}

/// The last second of `day` in `zone`, in UTC. A day that has it twice, because
/// the clocks go back, ends with the second one.
fn end_of_day<Zone: TimeZone>(day: NaiveDate, zone: &Zone) -> NaiveDateTime {
    let last = NaiveTime::from_hms_opt(23, 59, 59).unwrap_or_default();
    let last = day.and_time(last);
    let there = zone.from_local_datetime(&last).latest();
    there.map_or(last, |time| time.naive_utc())
}
