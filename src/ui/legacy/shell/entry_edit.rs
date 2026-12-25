//! What the entry editor knows about the entry it was opened on, and saving
//! it. A sync can change that entry while the editor is open; which fields are
//! then written, and when there is a question instead, is decided in
//! `VaultDocument::save_edit`. This is the part with the text fields: what the
//! person typed, the questions as they stand in the editor, and the answers.

use super::*;

use crate::domain::CustomField;
use crate::keepass::{
    Deleted, EditDone, EditOutcome, EntryDraft, EntryField, FieldQuestion, OpenedEntry,
    repository::UNTITLED,
};
use crate::tr;
use crate::ui::widgets::line;

#[cfg(test)]
mod tests;

/// What the person chose for a field that was changed on both sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Mine,
    Other,
}

/// A question in the editor. It stays where it is until all of them are
/// answered, so that a second click never meets the next one.
pub struct Asked {
    pub question: FieldQuestion,
    pub choice: Option<Choice>,
    /// Whether the other value of a secret is shown. Only a click does that.
    pub shown: bool,
}

/// What the editor put into a text field, and what the field shows of it. A
/// field of one line drops line breaks, and an entry without a title is
/// "Untitled" there.
struct Filled {
    from: Zeroizing<String>,
    shown: Zeroizing<String>,
}

impl Filled {
    fn new(from: &str, input: &Entity<InputState>, cx: &gpui::App) -> Self {
        Self {
            from: Zeroizing::new(from.to_string()),
            shown: Zeroizing::new(input.read(cx).value().to_string()),
        }
    }

    /// What the field stands for: the value it was filled with as long as
    /// nobody has changed it, and after that what is in it.
    fn value(this: Option<&Self>, input: &Entity<InputState>, cx: &gpui::App) -> Zeroizing<String> {
        let typed = input.read(cx).value();
        match this {
            Some(filled) if *filled.shown == *typed => filled.from.clone(),
            _ => Zeroizing::new(typed.to_string()),
        }
    }
}

/// The same for the row of an extra field.
struct FilledRow {
    id: usize,
    key: Filled,
    value: Filled,
}

/// The folder whose name is being changed.
pub(super) struct Renaming {
    /// The name the person knows it by.
    name: String,
    /// What the dialog opened with, until something else was typed.
    shown: Option<String>,
}

/// Goes with the form: `clear_entry_form` empties both, also at a lock.
#[derive(Default)]
pub struct EntryEdit {
    opened: Option<OpenedEntry>,
    filled: Vec<(EntryField, Filled)>,
    filled_rows: Vec<FilledRow>,
    asked: Vec<Asked>,
    /// The entry was deleted while the editor was open, and the person has
    /// not said yet what to do.
    deleted: Option<Deleted>,
    /// They have.
    bring_back: Option<Deleted>,
}

impl EntryEdit {
    /// The other values of secrets have dots again.
    pub fn cover_other_values(&mut self) {
        for asked in &mut self.asked {
            asked.shown = false;
        }
    }
}

impl EntryEdit {
    pub fn asked(&self) -> &[Asked] {
        &self.asked
    }

    pub fn deleted(&self) -> Option<Deleted> {
        self.deleted
    }
}

/// The title as the editor shows it. An entry without one is "Untitled", in
/// the list and here.
fn shown_title(title: &str) -> &str {
    if title.trim().is_empty() {
        UNTITLED
    } else {
        title
    }
}

impl AppShell {
    pub fn entry_edit(&self) -> &EntryEdit {
        &self.entry_edit
    }

    /// Fills the editor from `opened` and remembers it for the save.
    pub(super) fn begin_entry_edit(
        &mut self,
        opened: OpenedEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Wipe any Add/Edit state from the previous overlay before installing
        // this entry's values. This also restores the secret inputs to masked.
        self.clear_entry_form(window, cx);
        let fields = opened.fields();
        for (field, value) in [
            (EntryField::Title, fields.title.as_str()),
            (EntryField::Username, &fields.username),
            (EntryField::Password, &fields.password),
            (EntryField::Url, &fields.url),
            (EntryField::Notes, &fields.notes),
            (EntryField::OneTimeCode, &fields.otp),
        ] {
            self.fill_field(&field, value, window, cx);
        }
        for field in &fields.custom_fields {
            self.push_filled_row(&field.key, &field.value, field.protected, window, cx);
        }
        self.entry_edit.opened = Some(opened);
        // After the prefill, not before: the values just written are the
        // starting point, not the user's edits.
        self.mark_entry_form_pristine(cx);
    }

    fn field_input(&self, field: &EntryField) -> Option<&Entity<InputState>> {
        Some(match field {
            EntryField::Title => &self.new_entry_title_input,
            EntryField::Username => &self.new_entry_username_input,
            EntryField::Password => &self.new_entry_password_input,
            EntryField::Url => &self.new_entry_url_input,
            EntryField::Notes => &self.new_entry_notes_input,
            EntryField::OneTimeCode => &self.new_entry_otp_input,
            EntryField::Extra(_) | EntryField::Expires | EntryField::Folder => return None,
        })
    }

    fn fill_field(
        &mut self,
        field: &EntryField,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self.field_input(field).cloned() else {
            return;
        };
        let text = match field {
            EntryField::Title => shown_title(value),
            _ => value,
        };
        input.update(cx, |input, cx| {
            if matches!(field, EntryField::Password | EntryField::OneTimeCode) {
                input.set_masked(true, window, cx);
            }
            input.set_value(text, window, cx);
        });
        let filled = Filled::new(value, &input, cx);
        self.entry_edit.filled.retain(|(other, _)| other != field);
        self.entry_edit.filled.push((field.clone(), filled));
    }

    fn push_filled_row(
        &mut self,
        key: &str,
        value: &str,
        protected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key_input = cx.new(|cx| InputState::new(window, cx).placeholder("Key"));
        let value_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(protected)
                .placeholder("Value")
        });
        key_input.update(cx, |input, cx| input.set_value(key, window, cx));
        value_input.update(cx, |input, cx| input.set_value(value, window, cx));
        let filled = (
            Filled::new(key, &key_input, cx),
            Filled::new(value, &value_input, cx),
        );
        let row = self.custom_field_row(key_input, value_input, protected, window, cx);
        self.entry_edit.filled_rows.push(FilledRow {
            id: row.id,
            key: filled.0,
            value: filled.1,
        });
        self.new_entry_custom_fields.push(row);
    }

    /// What the editor holds, with the whole value for every field the person
    /// left alone.
    fn typed_entry(&self, opened: &OpenedEntry, cx: &gpui::App) -> EntryDraft {
        let text = |field: EntryField| -> Zeroizing<String> {
            let mut filled = self.entry_edit.filled.iter();
            let filled = filled.find(|(other, _)| *other == field);
            self.field_input(&field)
                .map(|input| Filled::value(filled.map(|(_, filled)| filled), input, cx))
                .unwrap_or_default()
        };
        EntryDraft {
            title: text(EntryField::Title).to_string(),
            username: text(EntryField::Username).to_string(),
            password: text(EntryField::Password),
            url: text(EntryField::Url).to_string(),
            notes: text(EntryField::Notes).to_string(),
            // The editor shows neither tags nor expiry nor files nor the icon.
            tags: opened.fields().tags.clone(),
            expires: opened.fields().expires,
            otp: text(EntryField::OneTimeCode),
            custom_fields: self
                .typed_rows(cx)
                .into_iter()
                .map(|(_, row)| row)
                .collect(),
            files: opened.fields().files.clone(),
            standard_icon: opened.fields().standard_icon,
        }
    }

    /// The rows of the extra fields with their ids.
    fn typed_rows(&self, cx: &gpui::App) -> Vec<(usize, CustomField)> {
        self.new_entry_custom_fields
            .iter()
            .map(|row| {
                let mut filled = self.entry_edit.filled_rows.iter();
                let filled = filled.find(|filled| filled.id == row.id);
                let key = Filled::value(filled.map(|it| &it.key), &row.key_input, cx);
                let value = Filled::value(filled.map(|it| &it.value), &row.value_input, cx);
                let field = CustomField {
                    key: key.to_string(),
                    value: value.to_string(),
                    protected: row.protected,
                };
                (row.id, field)
            })
            .collect()
    }

    /// The row a question about the extra field `key` is about, found the way
    /// the save finds it: by its name, or by its name without the blanks
    /// around it. A name that had them when the editor opened is another one.
    fn row_named(&self, key: &str, cx: &gpui::App) -> Option<usize> {
        let had = |name: &str| {
            self.entry_edit.opened.as_ref().is_some_and(|opened| {
                let mut held = opened.fields().custom_fields.iter();
                held.any(|field| field.key == name)
            })
        };
        let rows = self.typed_rows(cx);
        rows.iter()
            .find(|(_, row)| row.key == key)
            .or_else(|| {
                rows.iter()
                    .find(|(_, row)| row.key.trim() == key && !had(&row.key))
            })
            .map(|(id, _)| *id)
    }

    /// The folder the editor shows for an entry whose folder nobody has picked
    /// here: the one it opened with, like the text fields. If that one is gone,
    /// the one the entry is in by now.
    pub(crate) fn entry_editor_folder(&self, cx: &gpui::App) -> Option<String> {
        let opened = self.entry_edit.opened.as_ref()?;
        let snapshot = self.state.read(cx).vault_browser()?.snapshot;
        if snapshot.find_group(opened.group_id()).is_some() {
            Some(opened.group_id().to_string())
        } else {
            snapshot.find_entry_group_id(opened.entry_id())
        }
    }

    /// The folder the edited entry moves to on save: a pick in Edit mode that
    /// differs from the folder the editor found the entry in. A pick in Add
    /// mode only says where a new entry lands, and picking the entry's own
    /// folder changes nothing, so neither counts.
    pub(super) fn picked_folder(&self, cx: &gpui::App) -> Option<&str> {
        if !matches!(self.state.read(cx).overlay(), Overlay::EditEntry { .. }) {
            return None;
        }
        let found_in = self.entry_edit.opened.as_ref().map(OpenedEntry::group_id);
        self.new_entry_target_group_id
            .as_deref()
            .filter(|picked| Some(*picked) != found_in)
    }

    /// Saves the editor of an existing entry: what was typed, and nothing
    /// else.
    pub(super) fn submit_entry_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.entry_form_error = None;
        // Before anything is looked at: the other title can fill an empty one.
        self.settle_answers(window, cx);
        if self.title_is_missing(cx) {
            self.nothing_brought_back();
            return;
        }
        let Some(opened) = self.entry_edit.opened.as_ref() else {
            // The overlay is up without an entry behind it. Nothing can be
            // compared, so nothing is written.
            self.entry_form_error = Some(errors::mutation_message(&MutationError::EntryNotFound));
            cx.notify();
            return;
        };
        let typed = self.typed_entry(opened, cx);
        let folder = self.picked_folder(cx);
        let bring_back = self.entry_edit.bring_back;
        let outcome = self.state.clone().update(cx, |state, cx| {
            state.save_entry_edit(opened, &typed, folder, bring_back, cx)
        });
        let new_password = match &outcome {
            Ok(EditOutcome::Done(done)) if done.new_password => Some(opened.entry_id().to_string()),
            _ => None,
        };
        if outcome.is_ok() {
            self.entry_edit.deleted = None;
        }
        if let Some((id, view)) = new_password.zip(self.main_view.as_ref()) {
            view.update(cx, |view, cx| view.password_saved(&id, cx));
        }
        match outcome {
            Ok(EditOutcome::Done(done)) => {
                let message = self.saved_message(&done, cx);
                self.clear_entry_form(window, cx);
                self.state.clone().update(cx, |state, cx| {
                    let _ = state.close_overlay(cx);
                });
                if let Some(message) = message {
                    window.push_notification(message, cx);
                }
            }
            Ok(EditOutcome::Ask(questions)) => {
                self.entry_edit.asked = questions
                    .into_iter()
                    .map(|question| Asked {
                        question,
                        choice: None,
                        shown: false,
                    })
                    .collect();
                cx.notify();
            }
            Ok(EditOutcome::Deleted(deleted)) => {
                self.entry_edit.deleted = Some(deleted);
                cx.notify();
            }
            Err(error) => {
                self.nothing_brought_back();
                self.entry_form_error = Some(self.draft_refused(&error, cx));
                cx.notify();
            }
        }
    }

    /// Why an entry was not taken, for the line at the foot of the form.
    pub(super) fn draft_refused(&self, error: &MutationError, cx: &gpui::App) -> String {
        if !matches!(error, MutationError::FieldNameTwice) {
            return errors::mutation_message(error);
        }
        let mut names = std::collections::BTreeSet::new();
        self.typed_rows(cx)
            .into_iter()
            .map(|(_, row)| row.key.trim().to_string())
            .find(|name| !name.is_empty() && !names.insert(name.clone()))
            .map_or_else(
                || errors::mutation_message(error),
                |name| tr!("editor.field_name.twice", field = name).to_string(),
            )
    }

    /// The save stopped before the question about a deleted entry could go.
    /// Then its button has done nothing, and the next save doesn't act as if
    /// it had.
    fn nothing_brought_back(&mut self) {
        if self.entry_edit.deleted.is_some() {
            self.entry_edit.bring_back = None;
        }
    }

    /// What the notification after a save says. Nothing when nothing was
    /// written.
    fn saved_message(&self, done: &EditDone, cx: &gpui::App) -> Option<SharedString> {
        let folder = |id: &Option<String>| -> Option<String> {
            let browser = self.state.read(cx).vault_browser()?;
            let group = browser.snapshot.find_group(id.as_deref()?)?;
            Some(line(&group.name))
        };
        if !done.wrote() {
            return None;
        }
        let moved_to = folder(&done.moved_to);
        Some(match (moved_to, folder(&done.found_in)) {
            (Some(folder), _) if done.new_entry.is_some() => {
                tr!("editor.saved.as_new", folder = folder)
            }
            (Some(folder), _) if done.brought_back => {
                tr!("editor.saved.back", folder = folder)
            }
            (Some(folder), _) if done.fields_changed => {
                format!("Changes saved, entry moved to {folder}.").into()
            }
            (Some(folder), _) => format!("Moved to {folder}.").into(),
            // Someone else's move, and the entry is not where the person
            // left it.
            (None, Some(folder)) => tr!("editor.saved.moved_elsewhere", folder = folder),
            (None, None) => "Changes saved.".into(),
        })
    }

    /// The person chose `choice` for the question at `index`. With the last
    /// one the save goes on.
    pub fn choose_for_field(
        &mut self,
        index: usize,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(asked) = self.entry_edit.asked.get_mut(index) else {
            return;
        };
        asked.choice = Some(choice);
        if self
            .entry_edit
            .asked
            .iter()
            .all(|asked| asked.choice.is_some())
        {
            self.submit_entry_form(window, cx);
        } else {
            cx.notify();
        }
    }

    /// Shows or hides the other value of a secret.
    pub fn toggle_other_value(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(asked) = self.entry_edit.asked.get_mut(index) {
            asked.shown = !asked.shown;
            cx.notify();
        }
    }

    /// The person wants the deleted entry back, or a new one in its place.
    pub fn bring_entry_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(deleted) = self.entry_edit.deleted {
            self.entry_edit.bring_back = Some(deleted);
            self.submit_entry_form(window, cx);
        }
    }

    /// Takes the answers that were given. The others stay where they are, and
    /// the save that follows asks them again with the values of that moment.
    fn settle_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (answered, open) = std::mem::take(&mut self.entry_edit.asked)
            .into_iter()
            .partition(|asked| asked.choice.is_some());
        self.entry_edit.asked = open;
        let answered: Vec<Asked> = answered;
        for Asked {
            question, choice, ..
        } in answered
        {
            let took_other = choice == Some(Choice::Other);
            if took_other {
                self.take_other_value(&question, window, cx);
            }
            if let Some(opened) = &mut self.entry_edit.opened {
                opened.answered(&question, took_other);
            }
        }
    }

    /// Puts the other value into the editor, as if it had been typed.
    fn take_other_value(
        &mut self,
        question: &FieldQuestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theirs = question.theirs.as_ref();
        let text = theirs.map_or("", |value| value.text.as_str());
        match &question.field {
            EntryField::Folder => self.new_entry_target_group_id = None,
            EntryField::Extra(key) => match (self.row_named(key, cx), theirs) {
                (Some(row), None) => self.remove_custom_field_row(row, window, cx),
                (None, None) => {}
                (None, Some(theirs)) => {
                    self.push_filled_row(key, text, theirs.protected, window, cx);
                }
                (Some(id), Some(theirs)) => {
                    self.fill_row(id, key, text, theirs.protected, window, cx);
                }
            },
            field => self.fill_field(field, text, window, cx),
        }
    }

    /// Puts another value into the row of the extra field `key`. Whether it is
    /// protected comes along, also where the person had changed that here:
    /// otherwise a secret from elsewhere would stand there in clear text.
    fn fill_row(
        &mut self,
        id: usize,
        key: &str,
        value: &str,
        protected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut rows = self.new_entry_custom_fields.iter_mut();
        let Some(row) = rows.find(|row| row.id == id) else {
            return;
        };
        row.protected = protected;
        row.value_input.update(cx, |input, cx| {
            input.set_masked(protected, window, cx);
            input.set_value(value, window, cx);
        });
        let filled = FilledRow {
            id,
            key: Filled::new(key, &row.key_input, cx),
            value: Filled::new(value, &row.value_input, cx),
        };
        self.entry_edit.filled_rows.retain(|other| other.id != id);
        self.entry_edit.filled_rows.push(filled);
    }

    // -- The name of a folder --------------------------------------------

    /// Fills the dialog that renames a folder and remembers it for the save.
    pub(super) fn begin_folder_rename(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.folder_name(group_id, cx).unwrap_or_default();
        self.new_group_name_input
            .update(cx, |input, cx| input.set_value(&name, window, cx));
        let shown = self.new_group_name_input.read(cx).value().to_string();
        self.renaming = Some(Renaming {
            name,
            shown: Some(shown),
        });
    }

    /// Whether renaming the folder to `name` goes ahead. The dialog opens with
    /// the folder's name in it, and that name can change elsewhere before it
    /// is saved: a name nobody touched is not written back, and one that was
    /// changed on both sides is said once before it is replaced.
    pub(super) fn may_rename_folder(
        &mut self,
        group_id: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Without the folder there is no name to compare. The rename itself
        // says that it is gone.
        let Some(now) = self.folder_name(group_id, cx) else {
            return true;
        };
        let typed = self.new_group_name_input.read(cx).value();
        let shown = self.renaming.as_ref().and_then(|it| it.shown.as_deref());
        if shown == Some(&*typed) || now == name {
            self.state.clone().update(cx, |state, cx| {
                let _ = state.close_overlay(cx);
            });
            return false;
        }
        if self.renaming.as_ref().is_some_and(|it| it.name != now) {
            window.push_notification(tr!("editor.folder_renamed", folder = now), cx);
            // What is typed from here on is meant, also if it is the name the
            // dialog opened with.
            self.renaming = Some(Renaming {
                name: now,
                shown: None,
            });
            return false;
        }
        true
    }

    /// The name of the folder is not kept beyond its dialog.
    pub(super) fn forget_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        if !self.new_group_name_input.read(cx).value().is_empty() {
            self.new_group_name_input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub(crate) fn folder_name(&self, group_id: &str, cx: &gpui::App) -> Option<String> {
        self.state.read(cx).vault_browser().and_then(|browser| {
            browser
                .snapshot
                .find_group(group_id)
                .map(|group| line(&group.name))
        })
    }
}
