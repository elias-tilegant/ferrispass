//! One entry while somebody edits it: what is in the form, and what of that
//! is a change.
//!
//! The changes are what a save would write into the file, found by the same
//! comparison. So the number the editor shows and what is saved can't differ,
//! and setting a value back by hand takes its change away.

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeDelta, TimeZone};
use zeroize::Zeroizing;

use super::EditKind;
use super::address::ServerAddress;
use super::kind::as_shown;
use super::month::{last_day_of, month_text};
use crate::app::kinds::{KEY_SID, ServerProgram, is_secret};
use crate::app::state::VaultSessionId;
use crate::domain::{CustomField, VaultEntry, can_be_read};
use crate::keepass::password_rule::PasswordRule;
use crate::keepass::{
    EditMerge, Editing, EntryCopy, EntryDraft, EntryField, EntryFile, FieldQuestion, FieldValue,
    FieldWrite, OpenedEntry, is_star, merge_edit,
};

mod kept;
#[cfg(test)]
mod tests;

pub use kept::Draft;
pub(in crate::app) use kept::NoDraft;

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
    /// What a new entry began with: nothing, or what it is a copy of.
    blank: Form,
    form: Form,
    kind: EditKind,
    /// The kind a new entry began as.
    blank_kind: EditKind,
    /// The icon the entry had when the editor opened, and the one of its kind.
    icon: Option<usize>,
    icon_of_its_kind: Option<usize>,
    /// The kinds the form had before this one, the last one last.
    pub(super) kinds_before: Vec<EditKind>,
    /// What was added to the form and can still be empty.
    pub(super) opened: Vec<FormField>,
    /// The rows of the extra fields that got their name here.
    named_here: Vec<usize>,
    /// The address in the form as a server has it.
    server: ServerAddress,
    /// The month a card is valid until as somebody typed it, which can be no
    /// month yet.
    month: Option<Typed>,
    /// The rule the password in the form was made with.
    rolled: Option<PasswordRule>,
}

/// A text that is not printed.
struct Typed(String);

impl std::fmt::Debug for Typed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Typed({} chars)", self.0.chars().count())
    }
}

/// Wiped when dropped, as [`EntryDraft`] is, and as silent about its content.
#[derive(Clone, Debug, Default)]
struct Form {
    fields: EntryDraft,
    folder: String,
}

impl EditSession {
    pub(in crate::app) fn open(vault: VaultSessionId, editing: Editing) -> Self {
        Self::new(vault, editing, EditKind::Login, Form::default())
    }

    pub(in crate::app) fn open_new(vault: VaultSessionId, kind: EditKind, folder: &str) -> Self {
        let blank = Form {
            folder: folder.to_string(),
            ..Form::default()
        };
        let mut session = Self::new(vault, Editing::default(), kind, blank);
        session.icon = session.icon_of_its_kind;
        session
    }

    /// The form of a new entry with all of another one in it.
    pub(in crate::app) fn open_copy(vault: VaultSessionId, copy: EntryCopy) -> Self {
        let blank = Form {
            fields: copy.fields(),
            folder: copy.folder(),
        };
        let kind = EditKind::of(&blank.fields);
        Self::new(vault, Editing::of_a_copy(copy), kind, blank)
    }

    fn new(vault: VaultSessionId, editing: Editing, kind: EditKind, blank: Form) -> Self {
        let mut session = Self {
            vault,
            editing,
            form: blank.clone(),
            blank,
            kind,
            blank_kind: kind,
            icon: None,
            icon_of_its_kind: None,
            kinds_before: Vec::new(),
            opened: Vec::new(),
            named_here: Vec::new(),
            server: ServerAddress::default(),
            month: None,
            rolled: None,
        };
        session.show_what_is_in_the_vault();
        session.icon = session.form.fields.standard_icon;
        session.icon_of_its_kind = icon_of(session.kind, &mut session.form.fields.clone());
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

    /// Whether it is a copy of another entry that the file does not have yet.
    /// It is worth saving as it is.
    pub fn is_new_copy(&self) -> bool {
        self.is_new() && self.editing.is_a_copy()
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
        let was_server = self.kind == EditKind::Server;
        self.kinds_before.push(self.kind);
        self.kind = kind;
        // It has another form now, with a place for some of them. Of two rows
        // of one name, that place stays with the one that had it before.
        let second = |row: &usize| self.has_the_name_of_another(*row);
        self.named_here = self.named_here.iter().copied().filter(second).collect();
        // Nobody would see any more what is wrong with it.
        self.month = None;
        if kind == EditKind::Server {
            self.take_address_apart();
        }
        if was_server || kind == EditKind::Server {
            self.write_address();
        }
    }

    /// The kind this entry will be shown as once it is saved. The file has no
    /// place for a choice, only for the fields that tell: remote access
    /// without its app is a login, and a system whose fields are still there
    /// stays a system.
    pub fn kind_after_saving(&self) -> EditKind {
        EditKind::of(&self.to_save())
    }

    /// The entry as a list would read it once this is saved. The password and
    /// the one-time key are not in it, only that there is one.
    pub fn after_saving(&self) -> VaultEntry {
        as_shown(&self.to_save())
    }

    fn kind_in_file(&self) -> EditKind {
        let in_file = self.editing.in_file();
        in_file.map_or(self.blank_kind, |entry| EditKind::of(entry.fields()))
    }

    /// What connects to the server.
    pub fn connect_with(&self) -> ServerProgram {
        self.server.parts().program.unwrap_or_default()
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
        let changed = self.server.changed_parts(&ServerAddress::of(in_file));
        self.form.fields.url = if changed.is_empty() {
            in_file.clone()
        } else {
            self.server.url(None)
        };
    }

    /// A host alone has to say how to connect to it, or nobody could tell that
    /// it is a server. It is written only if it makes the entry one: that is
    /// the change of the kind then. Anything else in the entry goes before it.
    fn say_how_to_connect(&self, fields: &mut EntryDraft) {
        if self.kind != EditKind::Server || EditKind::of(fields) == EditKind::Server {
            return;
        }
        let address = ServerAddress::of(&fields.url);
        let usual = Some(ServerProgram::default());
        let was = std::mem::replace(&mut fields.url, address.url(usual));
        if EditKind::of(fields) != EditKind::Server {
            fields.url = was;
        }
    }

    /// What is in the form.
    pub fn fields(&self) -> &EntryDraft {
        &self.form.fields
    }

    /// The folder the form shows.
    pub fn folder(&self) -> &str {
        &self.form.folder
    }

    /// What the file has, which the changes are counted against. For a new
    /// entry it is what the form began with.
    pub fn fields_in_file(&self) -> &EntryDraft {
        let in_file = self.editing.in_file();
        in_file.map_or(&self.blank.fields, |entry| entry.fields())
    }

    fn folder_in_file(&self) -> &str {
        let in_file = self.editing.in_file();
        in_file.map_or(&self.blank.folder, |entry| entry.group_id())
    }

    /// The text of a field, empty for one that is not there or has none. For
    /// the day the entry expires it is the month, as a card has it. See also
    /// [`Self::valid_until`].
    pub fn text(&self, field: impl Into<FormField>) -> Zeroizing<String> {
        let text = match field.into() {
            FormField::Entry(EntryField::Expires) => match &self.month {
                Some(Typed(text)) => text.clone(),
                None => self.valid_until().map(month_text).unwrap_or_default(),
            },
            FormField::Entry(field) => {
                let value = self.value(&field);
                return value.map(|value| value.text).unwrap_or_default();
            }
            FormField::Address => return self.server.address.clone(),
            FormField::Tags => {
                let has_star = self.has_star_in_file();
                let tags = self.form.fields.tags.iter().map(String::as_str);
                let tags = tags.filter(|tag| !(has_star && is_star(tag)));
                tags.collect::<Vec<_>>().join(", ")
            }
            FormField::ConnectWith => self.connect_with().name().to_string(),
            FormField::Port => self.server.parts().port,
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
    /// Ask for the text again afterwards, and for that of the other fields. A
    /// port keeps only its digits, an SID is in capitals, and an address can
    /// bring its port along.
    pub fn set_text(&mut self, field: impl Into<FormField>, text: &str) {
        match field.into() {
            FormField::Entry(EntryField::Expires) => self.set_month(text),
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
                self.server.address = Zeroizing::new(text.to_string());
                self.write_address();
            }
            FormField::Port => {
                self.server.set_port(text);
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
        let protected = if self.is_always_dots(field) {
            // Nobody could see that it is open in the file, nor change that.
            !as_in_file || before.as_ref().is_some_and(|value| value.protected)
        } else {
            let now = self.value(field).or_else(|| before.clone());
            now.map_or_else(
                || matches!(field, EntryField::Extra(key) if is_secret(key)),
                |value| value.protected,
            )
        };
        let value = FieldValue {
            text: Zeroizing::new(text),
            protected,
        };
        let is_extra = matches!(field, EntryField::Extra(_));
        let is_gone = is_extra && value.text.is_empty() && before.as_ref() != Some(&value);
        if *field == EntryField::Password && *value.text != *self.form.fields.password {
            self.rolled = None;
        }
        self.put(field, (!is_gone).then_some(value));
    }

    /// What the form has for a field of the entry. An extra field goes by the
    /// name it will be saved under.
    pub(super) fn value(&self, field: &EntryField) -> Option<FieldValue> {
        let EntryField::Extra(key) = field else {
            return self.form.fields.value(field);
        };
        let extra = &self.form.fields.custom_fields[self.row_of(key)?];
        Some(FieldValue {
            text: Zeroizing::new(extra.value.clone()),
            protected: extra.protected,
        })
    }

    fn put(&mut self, field: &EntryField, value: Option<FieldValue>) {
        if let EntryField::Extra(key) = field
            && let Some(row) = self.row_of(key)
        {
            let Some(value) = value else {
                return self.remove_extra(row);
            };
            self.form.fields.custom_fields[row] = CustomField {
                key: key.clone(),
                value: value.text.to_string(),
                protected: value.protected,
            };
            return;
        }
        self.form.fields.put(field, value);
    }

    /// The same where nobody typed it: afterwards there is no second row of
    /// that name.
    fn put_back(&mut self, field: &EntryField, value: Option<FieldValue>) {
        if let EntryField::Extra(key) = field {
            while let Some(row) = self.row_of(key) {
                let is_last = self.rows_of(key).count() == 1;
                if is_last && value.is_some() {
                    self.named_here.retain(|named| *named != row);
                    break;
                }
                self.remove_extra(row);
            }
        }
        self.put(field, value);
    }

    /// The last day the entry is valid, where this Mac is.
    pub fn valid_until(&self) -> Option<NaiveDate> {
        let expires = self.form.fields.expires?;
        Some(day_of(&expires, &Local))
    }

    /// Lets the entry expire at the end of this day, or never. The day the
    /// file has is no change, whatever time of the day it has there.
    pub fn set_valid_until(&mut self, day: Option<NaiveDate>) {
        self.month = None;
        let in_file = self.fields_in_file().expires;
        let same_day = |time: &NaiveDateTime| Some(day_of(time, &Local)) == day;
        self.form.fields.expires = in_file
            .filter(same_day)
            .or_else(|| day.map(|day| end_of_day(day, &Local)));
    }

    /// The same for a card, which is valid until the end of a month. The month
    /// the file has is no change, whatever day it has there. A text that is no
    /// month stays in the field and changes nothing else.
    fn set_month(&mut self, text: &str) {
        let in_file = self.fields_in_file().expires;
        let day = last_day_of(text);
        if day.is_none() && !text.trim().is_empty() {
            self.form.fields.expires = in_file;
        } else {
            let was = in_file.map(|time| day_of(&time, &Local));
            let month = day.map(month_text);
            let is_the_same = was.is_some() && was.map(month_text) == month;
            self.set_valid_until(if is_the_same { was } else { day });
        }
        self.month = Some(Typed(text.to_string()));
    }

    /// Whether the field for the month has something in it that is none.
    pub(super) fn has_no_month(&self) -> bool {
        let typed = self.month.as_ref();
        typed.is_some_and(|Typed(text)| !text.trim().is_empty() && last_day_of(text).is_none())
    }

    pub fn set_folder(&mut self, folder: &str) {
        self.form.folder = folder.to_string();
    }

    /// The same tags in another order are no change. An entry with a star
    /// keeps the tag that says so, where it is: the star has a button of its
    /// own, and [`Self::text`] does not show it among the tags.
    pub fn set_tags(&mut self, mut tags: Vec<String>) {
        let mut has_star = self.has_star_in_file();
        tags.retain(|tag| !(is_star(tag) && std::mem::replace(&mut has_star, true)));
        let in_file = &self.fields_in_file().tags;
        let stars = in_file.iter().enumerate().filter(|(_, tag)| is_star(tag));
        for (place, star) in stars {
            tags.insert(place.min(tags.len()), star.clone());
        }
        let sorted = |tags: &[String]| {
            let mut tags = tags.to_vec();
            tags.sort_unstable();
            tags
        };
        let same = sorted(&tags) == sorted(in_file);
        self.form.fields.tags = if same { in_file.clone() } else { tags };
    }

    fn has_star_in_file(&self) -> bool {
        self.fields_in_file().tags.iter().any(|tag| is_star(tag))
    }

    /// Adds an extra field and returns its row in `fields().custom_fields`.
    pub fn add_extra(&mut self, field: CustomField) -> usize {
        let rows = &mut self.form.fields.custom_fields;
        rows.push(field);
        let row = rows.len() - 1;
        self.named_here.push(row);
        row
    }

    /// Name, value and protection of the extra field in this row.
    pub fn set_extra(&mut self, row: usize, field: CustomField) {
        let Some(extra) = self.form.fields.custom_fields.get_mut(row) else {
            return;
        };
        let is_another_name = extra.key.trim() != field.key.trim();
        *extra = field;
        if is_another_name && !self.named_here.contains(&row) {
            self.named_here.push(row);
        }
    }

    pub fn remove_extra(&mut self, row: usize) {
        if row < self.form.fields.custom_fields.len() {
            self.form.fields.custom_fields.remove(row);
            self.named_here.retain(|named| *named != row);
            for named in self.named_here.iter_mut().filter(|named| **named > row) {
                *named -= 1;
            }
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
        let kind_in_file = self.kind_in_file();
        if self.kind != kind_in_file && self.kind_after_saving() != kind_in_file {
            changes.push(FormField::Kind);
        }
        let proposed_title = self.form.fields.title == self.fields_in_file().title;
        for write in &writes {
            if write.field == EntryField::Title && proposed_title {
                // Nobody has typed it, and there is nothing to take back.
            } else if write.field == EntryField::Url && self.kind == EditKind::Server {
                let was = ServerAddress::of(&self.fields_in_file().url);
                changes.extend(self.server.changed_parts(&was));
            } else if !renamed.iter().any(|(was, _)| *was == write.field) {
                changes.push(write.field.clone().into());
            }
        }
        let expires = FormField::from(EntryField::Expires);
        if self.has_no_month() && !changes.contains(&expires) {
            changes.push(expires);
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

    /// The password in the form, if the file has another one or none.
    pub fn password_not_in_file(&self) -> Option<&str> {
        self.unless_the_file_has(&self.form.fields)
    }

    /// The password that was saved last, while it waits in the open vault for a
    /// file that has another one or none.
    pub fn password_that_waits(&self) -> Option<&str> {
        let in_vault = self.editing.in_vault().filter(|_| self.is_unsaved())?;
        self.unless_the_file_has(in_vault.fields())
    }

    fn unless_the_file_has<'a>(&self, fields: &'a EntryDraft) -> Option<&'a str> {
        let password = fields.password.as_str();
        let is_new = !password.is_empty() && password != self.fields_in_file().password.as_str();
        is_new.then_some(password)
    }

    /// Puts one place back to what the file has. An extra field that was only
    /// renamed gets its name back.
    pub fn take_back(&mut self, field: &FormField) {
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
            FormField::Address | FormField::ConnectWith | FormField::Port => {
                let was = ServerAddress::of(&self.fields_in_file().url);
                self.server.take_back(field, was);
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
        if *field == EntryField::Expires {
            self.month = None;
        }
        let was = self.fields_in_file().value(field);
        let EntryField::Extra(key) = field else {
            self.form.fields.put(field, was);
            if *field == EntryField::Url {
                self.take_address_apart();
            }
            return;
        };
        let renamed = self.renamed(&self.merge().writes);
        let old_name = renamed.into_iter().find(|(_, now)| now == field);
        match (self.row_of(key), old_name) {
            (Some(row), Some((EntryField::Extra(old), _))) => {
                self.form.fields.custom_fields[row].key = old;
                self.named_here.retain(|named| *named != row);
            }
            _ => self.put_back(field, was),
        }
    }

    /// The name an extra field is saved under. Blanks around it are dropped,
    /// unless the entry has it with them, in the file or in the vault.
    pub(super) fn name_of<'a>(&self, extra: &'a CustomField) -> &'a str {
        let in_file = self.fields_in_file().custom_fields.iter();
        if in_file
            .chain(self.extras_in_vault())
            .any(|it| it.key == extra.key)
        {
            &extra.key
        } else {
            extra.key.trim()
        }
    }

    /// The extra fields the entry has in the vault. A copy that did not reach
    /// the file has them only there, and another program can have named them.
    pub(super) fn extras_in_vault(&self) -> impl Iterator<Item = &CustomField> {
        let in_vault = self.editing.in_vault().into_iter();
        in_vault.flat_map(|entry| &entry.fields().custom_fields)
    }

    fn rows_of(&self, key: &str) -> impl Iterator<Item = usize> {
        let rows = self.form.fields.custom_fields.iter().enumerate();
        rows.filter(move |(_, extra)| self.name_of(extra) == key)
            .map(|(row, _)| row)
    }

    /// The row that goes by this name. While somebody gives another one the
    /// same name, it is the one that had it before.
    fn row_of(&self, key: &str) -> Option<usize> {
        let mut rows = self.rows_of(key);
        let had_it = |row: &usize| !self.named_here.contains(row);
        rows.find(had_it).or_else(|| self.rows_of(key).next())
    }

    /// Whether another row had the name before that this one got here.
    fn has_the_name_of_another(&self, row: usize) -> bool {
        let name = self.name_of(&self.form.fields.custom_fields[row]);
        self.rows_of(name).any(|row| !self.is_row_named_here(row))
    }

    /// Whether this row got its name in this editor.
    pub(super) fn is_row_named_here(&self, row: usize) -> bool {
        self.named_here.contains(&row)
    }

    /// Whether the extra field that goes by this name got it in this editor.
    pub(super) fn is_named_here(&self, field: &EntryField) -> bool {
        let EntryField::Extra(key) = field else {
            return false;
        };
        let row = self.row_of(key);
        row.is_some_and(|row| self.is_row_named_here(row))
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
        if question.field == EntryField::Expires {
            self.month = None;
        }
        match (&question.field, &question.theirs) {
            (EntryField::Folder, Some(folder)) => self.form.folder = folder.text.to_string(),
            (field, theirs) => self.put_back(field, theirs.clone()),
        }
        if question.field == EntryField::Url {
            self.take_address_apart();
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
        let in_vault = self.editing.in_vault();
        self.kind = in_vault.map_or(self.blank_kind, |entry| EditKind::of(entry.fields()));
        self.kinds_before.clear();
        self.opened.clear();
        self.named_here.clear();
        self.month = None;
        self.take_address_apart();
    }

    /// What is in the form, each extra field under the name it is saved with.
    pub(super) fn under_their_names(&self) -> EntryDraft {
        let mut fields = self.form.fields.clone();
        for extra in &mut fields.custom_fields {
            extra.key = self.name_of(extra).to_string();
        }
        fields
    }

    /// What is in the form, with the name that stands there in gray. An entry
    /// that has had no name before is not given one along the way.
    pub(in crate::app) fn to_save(&self) -> EntryDraft {
        let mut fields = self.under_their_names();
        if let Some(name) = self.proposed(&EntryField::Title.into()) {
            fields.title = name;
        }
        self.say_how_to_connect(&mut fields);
        if self.is_new() {
            fields.standard_icon = self.icon_to_save(&mut fields);
        }
        fields
    }

    /// The icon of a new entry is the one of its kind. A copy keeps the icon
    /// it has as long as it stays what it is. If it becomes something else,
    /// one that somebody has chosen stays where that kind has none, and a
    /// picture always does.
    fn icon_to_save(&self, fields: &mut EntryDraft) -> Option<usize> {
        if self.editing.has_a_picture() {
            return None;
        }
        let now = icon_of(self.kind, fields);
        if now == self.icon_of_its_kind {
            return self.icon;
        }
        let is_of_a_kind = |icon: &usize| {
            let mut kinds = EditKind::ALL.into_iter();
            kinds.any(|kind| kind.standard_icon() == Some(*icon))
        };
        now.or(self.icon.filter(|icon| !is_of_a_kind(icon)))
    }

    /// Whether the file has the entry without a name.
    pub(super) fn has_no_name(&self) -> bool {
        !self.is_new() && !can_be_read(&self.fields_in_file().title)
    }

    pub(in crate::app) fn forget_the_rule(&mut self) {
        self.rolled = None;
    }

    /// What a save would write into the file.
    fn merge(&self) -> EditMerge {
        let in_file = self.fields_in_file();
        merge_edit(in_file, &self.to_save(), in_file)
    }

    /// Whether the entry, as the vault has it `now`, has everything from this
    /// form: what was typed or taken back since the last save, and what was
    /// saved before, unless something else has taken its place. What was only
    /// changed elsewhere does not count.
    pub(in crate::app) fn is_all_in(&self, now: &OpenedEntry) -> bool {
        let (fields, kind) = (self.to_save(), self.kind_after_saving());
        let is_there = |was: Option<&OpenedEntry>| {
            let (had, folder, had_kind) = match was {
                Some(was) => (was.fields(), was.group_id(), EditKind::of(was.fields())),
                None => (&self.blank.fields, &*self.blank.folder, self.blank_kind),
            };
            merge_edit(had, &fields, now.fields()).is_all_there()
                && [folder, now.group_id()].contains(&self.folder())
                && [had_kind, EditKind::of(now.fields())].contains(&kind)
        };
        !self.has_no_month()
            && is_there(self.editing.in_vault())
            && is_there(self.editing.in_file())
    }

    pub(super) fn files_mut(&mut self) -> &mut Vec<EntryFile> {
        &mut self.form.fields.files
    }

    /// The extra fields somebody gave another name while the value stayed: the
    /// old name and the new one. For the vault that is one field less and one
    /// more, for the person it is one change. A value that went from one field
    /// of the kind into another is two.
    fn renamed(&self, writes: &[FieldWrite]) -> Vec<(EntryField, EntryField)> {
        let in_file = self.fields_in_file();
        let is_own = |field: &EntryField| !self.is_of_a_kind(field);
        let writes = writes
            .iter()
            .filter(|write| matches!(write.field, EntryField::Extra(_)));
        let mut added: Vec<&FieldWrite> = writes
            .clone()
            .filter(|write| in_file.value(&write.field).is_none())
            .filter(|write| is_own(&write.field) || self.is_named_here(&write.field))
            .collect();
        let removed = writes.filter(|write| write.value.is_none() && is_own(&write.field));
        removed
            .filter_map(|write| {
                let was = in_file.value(&write.field);
                let now = added.iter().position(|added| added.value == was)?;
                Some((write.field.clone(), added.remove(now).field.clone()))
            })
            .collect()
    }
}

/// The icon for an entry of this kind. A field can tell more than the kind that
/// was picked, but not the icon it had before.
fn icon_of(kind: EditKind, fields: &mut EntryDraft) -> Option<usize> {
    fields.standard_icon = None;
    kind.standard_icon()
        .or_else(|| EditKind::of(fields).standard_icon())
}

/// The last second of `day` in `zone`, in UTC. A day that has it twice, because
/// the clocks go back, ends with the second one. One that is cut short, because
/// they go forward, ends that much earlier.
fn end_of_day<Zone: TimeZone>(day: NaiveDate, zone: &Zone) -> NaiveDateTime {
    const MINUTES: i64 = 24 * 60;
    let last = NaiveTime::from_hms_opt(23, 59, 59).unwrap_or_default();
    let last = day.and_time(last);
    let there = (0..MINUTES).find_map(|earlier| {
        let time = last.checked_sub_signed(TimeDelta::minutes(earlier))?;
        zone.from_local_datetime(&time).latest()
    });
    there.map_or(last, |time| time.naive_utc())
}

/// The day that `time`, which is in UTC, has in `zone`. Files from somewhere
/// else can have a time at the very end of what a date can be, where there is
/// no other zone.
fn day_of<Zone: TimeZone>(time: &NaiveDateTime, zone: &Zone) -> NaiveDate {
    let offset = zone.offset_from_utc_datetime(time).fix();
    time.checked_add_offset(offset).unwrap_or(*time).date()
}
