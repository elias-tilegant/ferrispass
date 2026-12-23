//! What the entry editor knows about the entry it was opened on, and saving
//! it. A sync can change that entry while the editor is open; which fields are
//! then written, and when there is a question instead, is decided in
//! `VaultDocument::save_edit`. This is the part with the text fields: what the
//! person typed, the questions as they stand in the editor, and the answers.

use super::*;

use crate::keepass::{
    Deleted, EditDone, EditOutcome, EntryDraft, EntryField, FieldQuestion, OpenedEntry,
    repository::UNTITLED,
};
use crate::tr;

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

/// Goes with the form: `clear_entry_form` empties both, also at a lock.
#[derive(Default)]
pub struct EntryEdit {
    opened: Option<OpenedEntry>,
    asked: Vec<Asked>,
    /// The entry was deleted while the editor was open, and the person has
    /// not said yet what to do.
    deleted: Option<Deleted>,
    /// They have.
    bring_back: Option<Deleted>,
}

impl EntryEdit {
    pub fn asked(&self) -> &[Asked] {
        &self.asked
    }

    pub fn deleted(&self) -> Option<Deleted> {
        self.deleted
    }
}

/// Whether a text field still holds what `held` was put into it as. A field of
/// one line drops line breaks, and that is not an edit.
fn untouched(typed: &str, held: &str) -> bool {
    typed.chars().eq(held
        .chars()
        .filter(|character| !matches!(character, '\n' | '\r')))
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
        for (field, text) in [
            (EntryField::Title, shown_title(&fields.title)),
            (EntryField::Username, &fields.username),
            (EntryField::Password, &fields.password),
            (EntryField::Url, &fields.url),
            (EntryField::Notes, &fields.notes),
            (EntryField::OneTimeCode, &fields.otp),
        ] {
            self.fill_field(&field, text, window, cx);
        }
        for field in &fields.custom_fields {
            self.push_filled_row(&field.key, &field.value, field.protected, window, cx);
        }
        self.entry_edit.opened = Some(opened);
        // After the prefill, not before: the values just written are the
        // starting point, not the user's edits.
        self.mark_entry_form_pristine(cx);
    }

    fn fill_field(
        &self,
        field: &EntryField,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (input, secret) = match field {
            EntryField::Title => (&self.new_entry_title_input, false),
            EntryField::Username => (&self.new_entry_username_input, false),
            EntryField::Password => (&self.new_entry_password_input, true),
            EntryField::Url => (&self.new_entry_url_input, false),
            EntryField::Notes => (&self.new_entry_notes_input, false),
            EntryField::OneTimeCode => (&self.new_entry_otp_input, true),
            EntryField::Extra(_) | EntryField::Folder => return,
        };
        input.update(cx, |input, cx| {
            if secret {
                input.set_masked(true, window, cx);
            }
            input.set_value(text, window, cx);
        });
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
        let row = self.custom_field_row(key_input, value_input, protected, window, cx);
        self.new_entry_custom_fields.push(row);
    }

    /// What the editor holds, with the held value in place of every field the
    /// person left alone.
    fn typed_entry(&self, opened: &OpenedEntry, cx: &gpui::App) -> EntryDraft {
        let mut typed = self.collect_entry_draft(cx);
        let held = opened.fields();
        if untouched(&typed.title, shown_title(&held.title)) {
            typed.title.clone_from(&held.title);
        }
        for (typed, held) in [
            (&mut typed.username, &held.username),
            (&mut *typed.password, &*held.password),
            (&mut typed.url, &held.url),
            (&mut typed.notes, &held.notes),
            (&mut *typed.otp, &*held.otp),
        ] {
            if untouched(typed, held) {
                typed.clone_from(held);
            }
        }
        for row in &mut typed.custom_fields {
            let field = held
                .custom_fields
                .iter()
                .find(|field| untouched(&row.key, &field.key));
            if let Some(field) = field {
                row.key.clone_from(&field.key);
                if untouched(&row.value, &field.value) {
                    row.value.clone_from(&field.value);
                }
            }
        }
        // The editor does not show the tags.
        typed.tags.clone_from(&held.tags);
        typed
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
        self.settle_answers(window, cx);
        self.entry_edit.deleted = None;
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
                self.entry_form_error = Some(errors::mutation_message(&error));
                cx.notify();
            }
        }
    }

    /// What the notification after a save says. Nothing when nothing was
    /// written.
    fn saved_message(&self, done: &EditDone, cx: &gpui::App) -> Option<SharedString> {
        let folder = |id: &Option<String>| -> Option<String> {
            let browser = self.state.read(cx).vault_browser()?;
            let group = browser.snapshot.find_group(id.as_deref()?)?;
            Some(group.name.clone())
        };
        if !done.wrote() {
            return None;
        }
        let moved_to = folder(&done.moved_to);
        Some(match (moved_to, folder(&done.found_in)) {
            (Some(folder), _) if done.new_entry.is_some() => {
                tr!("editor.saved.as_new", folder = folder)
            }
            (Some(folder), _) if self.entry_edit.bring_back.is_some() => {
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
        if let Some(deleted) = self.entry_edit.deleted.take() {
            self.entry_edit.bring_back = Some(deleted);
            self.submit_entry_form(window, cx);
        }
    }

    /// Takes the answers that were given. The others are asked again by the
    /// save that follows, with the values of that moment.
    fn settle_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for asked in std::mem::take(&mut self.entry_edit.asked) {
            let Some(choice) = asked.choice else { continue };
            if choice == Choice::Other {
                self.take_other_value(&asked.question, window, cx);
            }
            if let Some(opened) = &mut self.entry_edit.opened {
                opened.answered(&asked.question);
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
            EntryField::Title => {
                self.fill_field(&question.field, shown_title(text), window, cx);
            }
            EntryField::Extra(key) => {
                let row = self
                    .new_entry_custom_fields
                    .iter()
                    .find(|row| untouched(row.key_input.read(cx).value().trim(), key.trim()))
                    .map(|row| row.id);
                match (row, theirs) {
                    (Some(row), None) => self.remove_custom_field_row(row, window, cx),
                    (None, None) => {}
                    (None, Some(theirs)) => {
                        self.push_filled_row(key, text, theirs.protected, window, cx);
                    }
                    (Some(id), Some(theirs)) => {
                        // The person's own choice of protection stays, unless
                        // the field is new on both sides.
                        let known = self.entry_edit.opened.as_ref().is_some_and(|opened| {
                            let mut held = opened.fields().custom_fields.iter();
                            held.any(|field| field.key == *key)
                        });
                        for row in &mut self.new_entry_custom_fields {
                            if row.id != id {
                                continue;
                            }
                            if !known {
                                row.protected = theirs.protected;
                            }
                            let masked = row.protected;
                            row.value_input.update(cx, |input, cx| {
                                input.set_masked(masked, window, cx);
                                input.set_value(text, window, cx);
                            });
                        }
                    }
                }
            }
            field => self.fill_field(field, text, window, cx),
        }
    }

    // -- The name of a folder --------------------------------------------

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
        let opened = self.renaming_from.clone();
        let now = self.folder_name(group_id, cx);
        if name == opened.trim() {
            self.state.clone().update(cx, |state, cx| {
                let _ = state.close_overlay(cx);
            });
            return false;
        }
        if now != opened && now != name {
            window.push_notification(tr!("editor.folder_renamed", folder = now), cx);
            self.renaming_from = now;
            return false;
        }
        true
    }

    pub(crate) fn folder_name(&self, group_id: &str, cx: &gpui::App) -> String {
        self.state
            .read(cx)
            .vault_browser()
            .and_then(|browser| {
                browser
                    .snapshot
                    .find_group(group_id)
                    .map(|group| group.name.clone())
            })
            .unwrap_or_default()
    }
}
