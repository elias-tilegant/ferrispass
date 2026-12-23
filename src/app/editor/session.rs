//! One entry while somebody edits it: what is in the form, and what of that
//! is a change.
//!
//! The changes are what a save would write into the file, found by the same
//! comparison. So the number the editor shows and what is saved can't differ,
//! and setting a value back by hand takes its change away.

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use zeroize::Zeroizing;

use super::EditKind;
use super::address::{ServerAddress, ServerProgram};
use crate::app::kinds::KEY_SID;
use crate::app::state::VaultSessionId;
use crate::domain::CustomField;
use crate::keepass::password_rule::PasswordRule;
use crate::keepass::{
    EditMerge, Editing, EntryDraft, EntryField, EntryFile, FieldQuestion, FieldValue, FieldWrite,
    OpenSince, merge_edit,
};

#[cfg(test)]
mod tests;

/// A place in the form that can be changed and taken back by itself.
#[derive(Clone, PartialEq, Eq)]
pub enum FormField {
    Kind,
    /// All tags together.
    Tags,
    /// The next three are parts of one address, see [`ServerProgram`].
    Address,
    ConnectWith,
    Port,
    /// A file, by its name.
    File(String),
    /// The folder is one of them.
    Entry(EntryField),
}

/// The name of a file is the person's own text, so only its length is printed.
impl std::fmt::Debug for FormField {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Kind => formatter.write_str("Kind"),
            Self::Tags => formatter.write_str("Tags"),
            Self::Address => formatter.write_str("Address"),
            Self::ConnectWith => formatter.write_str("ConnectWith"),
            Self::Port => formatter.write_str("Port"),
            Self::File(name) => write!(formatter, "File({} chars)", name.chars().count()),
            Self::Entry(field) => write!(formatter, "Entry({field:?})"),
        }
    }
}

impl From<EntryField> for FormField {
    fn from(field: EntryField) -> Self {
        Self::Entry(field)
    }
}

impl From<&EntryField> for FormField {
    fn from(field: &EntryField) -> Self {
        Self::Entry(field.clone())
    }
}

impl From<&FormField> for FormField {
    fn from(field: &FormField) -> Self {
        field.clone()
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
    /// The kind a new entry began as.
    blank_kind: EditKind,
    /// The kinds the form had before this one, the last one last.
    pub(super) kinds_before: Vec<EditKind>,
    /// What was added to the form and can still be empty.
    pub(super) opened: Vec<FormField>,
    /// The address in the form as a server has it.
    server: ServerAddress,
    /// The rule the password in the form was made with.
    rolled: Option<PasswordRule>,
    /// The open step the entry had before a save that changed it and did not
    /// reach the file yet, see [`crate::app::AppState::open_step`].
    pub(in crate::app) step_before: Option<Option<OpenSince>>,
}

/// Wiped when dropped, as [`EntryDraft`] is, and as silent about its content.
#[derive(Clone, Debug, Default)]
struct Form {
    fields: EntryDraft,
    folder: String,
}

impl EditSession {
    pub(in crate::app) fn open(vault: VaultSessionId, editing: Editing) -> Self {
        Self::new(vault, editing, EditKind::Login, String::new())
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
            blank_kind: kind,
            kinds_before: Vec::new(),
            opened: Vec::new(),
            server: ServerAddress::default(),
            rolled: None,
            step_before: None,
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

    /// Shows the fields of another kind. No value is moved or dropped for it.
    /// Only the address of a server gets to say that it is one.
    pub fn set_kind(&mut self, kind: EditKind) {
        if kind == self.kind {
            return;
        }
        self.kinds_before.push(self.kind);
        self.kind = kind;
        if kind == EditKind::Server {
            self.take_address_apart();
        }
        self.write_address();
    }

    /// The kind this entry will be shown as once it is saved. The file has no
    /// place for a choice, only for the fields that tell: remote access
    /// without its app is a login, and a system whose fields are still there
    /// stays a system.
    pub fn kind_after_saving(&self) -> EditKind {
        EditKind::of(&self.to_save())
    }

    fn kind_in_file(&self) -> EditKind {
        let in_file = self.editing.in_file();
        in_file.map_or(self.blank_kind, |entry| EditKind::of(entry.fields()))
    }

    /// What connects to the server.
    pub fn connect_with(&self) -> ServerProgram {
        self.server.program.unwrap_or_default()
    }

    pub fn set_connect_with(&mut self, program: ServerProgram) {
        self.server.choose(program);
        self.write_address();
    }

    fn take_address_apart(&mut self) {
        self.server = ServerAddress::of(&self.form.fields.url);
    }

    /// Puts the parts together again. An address that has the same parts as
    /// the one in the file is that one, however it is spelled there.
    fn write_address(&mut self) {
        let in_file = &self.fields_in_file().url;
        let was = ServerAddress::of(in_file);
        let is_server = self.kind == EditKind::Server;
        let usual = is_server.then(ServerProgram::default);
        self.form.fields.url = if self.server == was && (was.program.is_some() || !is_server) {
            in_file.clone()
        } else {
            self.server.url(usual)
        };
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

    /// The text of a field, empty for one that is not there or has none.
    pub fn text(&self, field: impl Into<FormField>) -> Zeroizing<String> {
        let text = match field.into() {
            FormField::Entry(field) => {
                let value = self.form.fields.value(&field);
                return value.map(|value| value.text).unwrap_or_default();
            }
            FormField::Tags => self.form.fields.tags.join(", "),
            FormField::Address => self.server.address.clone(),
            FormField::ConnectWith => self.connect_with().name().to_string(),
            FormField::Port => self.server.port.clone(),
            FormField::File(name) => name,
            FormField::Kind => String::new(),
        };
        Zeroizing::new(text)
    }

    /// Takes over what somebody typed. An extra field that was emptied goes
    /// away, unless the file has it empty as well: a field of an SAP system
    /// without a value is no field. For the extra fields the person named
    /// there is [`Self::set_extra`].
    ///
    /// Ask for the text again afterwards. A port keeps only its digits, and an
    /// SID is in capitals.
    pub fn set_text(&mut self, field: impl Into<FormField>, text: &str) {
        match field.into() {
            FormField::Entry(field) => {
                self.set_entry_text(&field, text);
                if field == EntryField::Url {
                    self.take_address_apart();
                }
            }
            FormField::Tags => {
                let tags = text.split(',').map(str::trim);
                let tags = tags.filter(|tag| !tag.is_empty());
                self.set_tags(tags.map(str::to_string).collect());
            }
            FormField::Address => {
                self.server.address = text.to_string();
                self.write_address();
            }
            FormField::Port => {
                self.server.port = text.chars().filter(char::is_ascii_digit).collect();
                self.write_address();
            }
            FormField::ConnectWith => {
                if let Some(program) = ServerProgram::named(text) {
                    self.set_connect_with(program);
                }
            }
            FormField::Kind | FormField::File(_) => {}
        }
    }

    fn set_entry_text(&mut self, field: &EntryField, text: &str) {
        let before = self.fields_in_file().value(field);
        let as_in_file = before.as_ref().is_some_and(|value| *value.text == *text);
        let is_sid = matches!(field, EntryField::Extra(key) if key == KEY_SID);
        let text = if is_sid && !as_in_file {
            text.to_ascii_uppercase()
        } else {
            text.to_string()
        };
        let value = FieldValue {
            text: Zeroizing::new(text),
            protected: self
                .form
                .fields
                .value(field)
                .or_else(|| before.clone())
                .is_some_and(|value| value.protected),
        };
        let is_extra = matches!(field, EntryField::Extra(_));
        let is_gone = is_extra && value.text.is_empty() && before.as_ref() != Some(&value);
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
        let EditMerge {
            writes,
            tags,
            files,
            questions: _,
        } = self.merge();
        let renamed = self.renamed(&writes);
        let mut changes = Vec::new();
        if self.kind != self.kind_in_file() {
            changes.push(FormField::Kind);
        }
        for write in &writes {
            if write.field == EntryField::Url && self.kind == EditKind::Server {
                changes.extend(self.changed_parts());
            } else if !renamed.iter().any(|(was, _)| *was == write.field) {
                changes.push(write.field.clone().into());
            }
        }
        if tags.is_some() {
            changes.push(FormField::Tags);
        }
        let added = files.added.iter().map(|file| file.name().to_string());
        let added = added.filter(|name| !files.removed.contains(name));
        let files = files.removed.iter().cloned().chain(added);
        changes.extend(files.map(FormField::File));
        if self.form.folder != self.folder_in_file() {
            changes.push(EntryField::Folder.into());
        }
        changes
    }

    /// Which parts of the address of a server differ. That it says how to
    /// connect at all belongs to the change of the kind.
    fn changed_parts(&self) -> impl Iterator<Item = FormField> {
        let was = ServerAddress::of(&self.fields_in_file().url);
        let now = &self.server;
        let program = was.program.unwrap_or_default() != self.connect_with();
        [
            (FormField::Address, was.address != now.address.trim()),
            (FormField::ConnectWith, program),
            (FormField::Port, was.port != now.port),
        ]
        .into_iter()
        .filter_map(|(field, differs)| differs.then_some(field))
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
        let address = ServerAddress::of(&self.fields_in_file().url);
        let field = match field {
            FormField::Kind => {
                self.set_kind(self.kind_in_file());
                self.kinds_before.clear();
                return;
            }
            FormField::Tags => {
                self.form.fields.tags = self.fields_in_file().tags.clone();
                return;
            }
            FormField::Address => {
                self.server.address = address.address;
                return self.write_address();
            }
            FormField::ConnectWith => {
                self.server.program = address.program;
                return self.write_address();
            }
            FormField::Port => {
                self.server.port = address.port;
                return self.write_address();
            }
            FormField::File(name) => return self.take_file_back(name),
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
            return self.take_address_apart();
        };
        let renamed = self.renamed(&self.merge().writes);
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
        self.take_address_apart();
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
        let in_vault = self.editing.in_vault();
        self.kind = in_vault.map_or(self.blank_kind, |entry| EditKind::of(entry.fields()));
        self.kinds_before.clear();
        self.opened.clear();
        self.take_address_apart();
    }

    /// What is in the form, with the name that stands there in gray. An entry
    /// that has had no name before is not given one along the way.
    pub(in crate::app) fn to_save(&self) -> EntryDraft {
        let mut fields = self.form.fields.clone();
        let had_none = !self.is_new() && self.fields_in_file().title.trim().is_empty();
        if fields.title.trim().is_empty()
            && !had_none
            && let Some(name) = self.proposed(&EntryField::Title.into())
        {
            fields.title = name;
        }
        fields
    }

    pub(in crate::app) fn forget_the_rule(&mut self) {
        self.rolled = None;
    }

    /// What a save would write into the file.
    fn merge(&self) -> EditMerge {
        let in_file = self.fields_in_file();
        merge_edit(in_file, &self.to_save(), in_file)
    }

    pub(super) fn files_mut(&mut self) -> &mut Vec<EntryFile> {
        &mut self.form.fields.files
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
