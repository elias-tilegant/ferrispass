//! Saving, and what the vault and the file have to say about it.

use gpui::{Context, SharedString, Window};

use super::draw::an_example_of_a_day;
use super::{Editor, Key, MainView};
use crate::app::editor::{EditKind, Unready};
use crate::app::{EditorSave, EditorState};
use crate::keepass::{EditDone, EntryField, MutationError, SaveTrouble};
use crate::tr;
use crate::ui::errors;
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::vm::save::not_saved;

/// A save that is in the vault and on its way to the file.
pub(super) struct Saving {
    done: EditDone,
    /// It has a new password from the die in the place of another one.
    rolled: bool,
}

/// Why the button cannot save.
pub(super) enum Calm {
    NothingChanged,
    OnItsWay,
    NoName,
    Date,
    Unready(Unready),
}

impl Calm {
    pub fn text(&self) -> SharedString {
        match self {
            Self::NothingChanged => tr!("main.edit.nothing_changed"),
            Self::OnItsWay => tr!("main.edit.on_its_way"),
            Self::NoName | Self::Unready(Unready::NoName) => tr!("main.edit.no_name"),
            Self::Date => tr!("main.edit.odd_date", example = an_example_of_a_day()),
            Self::Unready(Unready::NoFieldName(_)) => tr!("main.edit.no_field_name"),
            Self::Unready(Unready::Wrong(_, wrong)) => wrong.text().into(),
        }
    }
}

impl Editor {
    /// Everything somebody typed, also a letter that is not finished yet.
    pub(super) fn take_all(&mut self, window: &mut Window, cx: &mut Context<MainView>) {
        let ids: Vec<usize> = self.boxes.iter().map(|field| field.id).collect();
        for id in ids {
            self.take_from(id, window, cx);
        }
    }

    /// What has to happen before this can be saved.
    fn missing(&self) -> Option<Calm> {
        if self.state == EditorState::OnItsWay {
            return Some(Calm::OnItsWay);
        }
        let unready = self.session.unready();
        if matches!(unready, Some(Unready::NoName)) {
            return Some(Calm::NoName);
        }
        if self.odd_date.is_some() {
            return Some(Calm::Date);
        }
        if let Some(unready) = unready {
            return Some(Calm::Unready(unready));
        }
        let nothing = !self.session.has_changes() && !self.session.is_unsaved();
        (nothing && self.deleted.is_none()).then_some(Calm::NothingChanged)
    }

    /// The same as the button shows it. A value that is not judged yet does
    /// not make it calm: that would come and go with every letter.
    pub(super) fn calm(&self) -> Option<Calm> {
        self.missing().filter(|calm| match calm {
            Calm::Date | Calm::Unready(_) => {
                let place = self.place_of(calm);
                place.is_none_or(|key| self.judged.contains(&key))
            }
            _ => true,
        })
    }

    /// The field a reason is about.
    fn place_of(&self, calm: &Calm) -> Option<Key> {
        match calm {
            Calm::NothingChanged | Calm::OnItsWay => None,
            Calm::NoName | Calm::Unready(Unready::NoName) => Some(Self::name()),
            Calm::Date => Some(EntryField::Expires.into()),
            Calm::Unready(Unready::NoFieldName(row)) => {
                let own = self.own.iter().find(|own| own.row == *row)?;
                Some(Key::OwnName(own.number))
            }
            Calm::Unready(Unready::Wrong(field, _)) => {
                let own = self.lines.iter().flatten().find_map(|shown| {
                    let is_it = shown.slot.field == field.clone().into();
                    shown.number.filter(|_| is_it)
                });
                Some(own.map_or_else(|| field.clone().into(), Key::OwnValue))
            }
        }
    }

    /// What the line over the fields says about a save that did not work.
    pub(super) fn failure(&self) -> Option<SharedString> {
        if let Some(words) = &self.refused {
            return Some(words.clone());
        }
        let trouble = self.trouble()?;
        Some(not_saved(trouble, false).in_full())
    }

    /// Why the last save is not in the file.
    pub(super) fn trouble(&self) -> Option<SaveTrouble> {
        match self.state {
            EditorState::NotSaved(trouble) => Some(trouble),
            _ => None,
        }
    }

    /// Why the vault refused what is in the form.
    pub(super) fn why_not(&self, error: &MutationError) -> SharedString {
        match error {
            MutationError::GroupNotFound | MutationError::GroupInRecycleBin => {
                tr!("main.edit.folder_gone")
            }
            MutationError::FieldNameTwice => {
                let rows = &self.session.fields().custom_fields;
                let names = rows.iter().map(|row| row.key.trim());
                let twice = names.clone().enumerate().find(|(at, name)| {
                    !name.is_empty() && names.clone().take(*at).any(|it| it == *name)
                });
                match twice {
                    Some((_, name)) => tr!("editor.field_name.twice", field = name),
                    None => errors::mutation_message(error).into(),
                }
            }
            error => errors::mutation_message(error).into(),
        }
    }

    fn forget_the_questions(&mut self) {
        self.questions.clear();
        self.deleted = None;
        self.answers_from = None;
        self.other_shown = None;
    }
}

impl MainView {
    /// ⌘S, and "Save" in the bar. When it cannot save it goes to the field
    /// that is missing or wrong.
    pub(in crate::ui::windows::main) fn save_entry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_list(false, window, cx);
        let now = cx.background_executor().now();
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.take_all(window, cx);
        editor.refused = None;
        if let Some(calm) = editor.missing() {
            if let Some(key) = editor.place_of(&calm) {
                editor.asks = None;
                editor.judge(&key);
                editor.go_to(&key, window, cx);
            }
            self.draw_page(cx);
            return;
        }
        // The press was on its way when the question came up.
        if editor.answers_from.is_some_and(|from| now < from) {
            return;
        }
        for question in std::mem::take(&mut editor.questions) {
            editor.session.answer(&question, false);
        }
        let bring_back = editor.deleted.take();
        editor.forget_the_questions();
        let rolled = editor.session.rolled().is_some()
            && !editor.session.fields_in_file().password.is_empty();
        let saved = self.state.update(cx, |state, cx| {
            state.save_editor(&mut editor.session, bring_back, cx)
        });
        match saved {
            Ok(EditorSave::Done(done)) => {
                editor.touched = false;
                editor.before_roll = None;
                editor.saving = Some(Saving { done, rolled });
                self.lay_out_form(window, cx);
                self.look_at_the_save(window, cx);
            }
            Ok(EditorSave::Ask(questions)) => {
                editor.asks = None;
                editor.questions = questions;
                self.show_what_is_asked(window, cx);
            }
            Ok(EditorSave::Deleted(deleted)) => {
                editor.asks = None;
                editor.deleted = Some(deleted);
                self.show_what_is_asked(window, cx);
            }
            // Looked at above, and nothing ran in between.
            Ok(EditorSave::Unready(_) | EditorSave::StillSaving) => {}
            Ok(EditorSave::OtherVault) => self.close_editor(window, cx),
            Err(error) => {
                editor.asks = None;
                editor.refused = Some(editor.why_not(&error));
                editor.scroll.set_offset(gpui::Point::default());
            }
        }
        self.draw_page(cx);
    }

    /// The line over the fields asks something. It is at the top, and the next
    /// save is the answer, though not one that was pressed already.
    fn show_what_is_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if let Some(editor) = &mut self.editor {
            editor.answers_from = Some(now + QUESTION_RESTS);
            editor.scroll.set_offset(gpui::Point::default());
            window.focus(&editor.focus.save, cx);
        }
        self.draw_page(cx);
    }

    /// Takes the value from elsewhere for a field that was changed in both
    /// places.
    pub(super) fn take_the_other(
        &mut self,
        field: &EntryField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let at = editor
            .questions
            .iter()
            .position(|question| question.field == *field);
        let Some(at) = at else {
            return;
        };
        let question = editor.questions.remove(at);
        editor.session.answer(&question, true);
        if *field == EntryField::Expires {
            editor.odd_date = None;
        }
        if editor.questions.is_empty() {
            editor.forget_the_questions();
        }
        window.focus(&editor.focus.save, cx);
        self.form_changed(window, cx);
    }

    /// The eye of the value from elsewhere.
    pub(super) fn toggle_the_other(
        &mut self,
        field: &EntryField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            let opens = editor.other_shown.as_ref() != Some(field);
            editor.other_shown = opens.then(|| field.clone());
        }
        self.hide_after_a_while(window, cx);
        self.draw_page(cx);
    }

    /// Asks where the last save is. The editor closes once it is in the file,
    /// unless somebody typed on meanwhile.
    pub(super) fn look_at_the_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let before = editor.state;
        editor.state = self.state.read(cx).editor_state(&mut editor.session);
        match editor.state {
            EditorState::OnItsWay => {}
            // The view hears of the lock as well and forgets everything. This
            // is for a vault that went without one.
            EditorState::Locked => self.close_editor(window, cx),
            EditorState::InFile => {
                if let Some(saving) = editor.saving.take()
                    && !editor.touched
                {
                    self.saved(&saving, window, cx);
                }
            }
            EditorState::NotSaved(_) => {
                let is_news = !matches!(before, EditorState::NotSaved(_));
                if is_news && editor.saving.is_some() {
                    editor.asks = None;
                    editor.scroll.set_offset(gpui::Point::default());
                    // Somebody who typed on stays where they are.
                    if !editor.touched {
                        window.focus(&editor.focus.save, cx);
                    }
                }
            }
        }
    }

    /// The file has it. The page shows the entry, and the keyboard is where
    /// the next step is.
    fn saved(&mut self, saving: &Saving, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let entry = editor.session.entry_id().map(str::to_string);
        if let Some(id) = &entry {
            self.vm
                .show_entry(self.state.read(cx), &Self::surroundings(), id);
        }
        self.settle(window, cx);
        // The page comes up where the bar was, and a second press on "Save"
        // is none on what stands there now.
        let rests = &mut self.noticed.rests;
        (rests.entry, rests.buttons) = (QUESTION_RESTS, QUESTION_RESTS);
        self.search_follows(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        self.draw_all(cx);
        if let Some(words) = self.what_became_of(&saving.done, cx) {
            self.say(words, cx);
        }
        if let Some(then) = editor.asks.take() {
            then(self, window, cx);
            return;
        }
        let step = entry.and_then(|id| self.state.read(cx).open_step(&id));
        let focus = match step {
            Some(_) if saving.rolled && editor.session.kind() == EditKind::Sap => &self.step_focus,
            Some(_) if saving.rolled => &self.action_focus,
            _ => &self.edit_focus,
        };
        window.focus(focus, cx);
    }

    /// What a save did besides saving, for the head of the list.
    fn what_became_of(&self, done: &EditDone, cx: &gpui::App) -> Option<SharedString> {
        let name = |id: &String| self.folder_name_of(id, cx);
        if let Some(folder) = &done.moved_to
            && done.new_entry.is_some()
        {
            return Some(tr!("editor.saved.as_new", folder = name(folder)));
        }
        if let Some(folder) = &done.moved_to
            && done.brought_back
        {
            return Some(tr!("editor.saved.back", folder = name(folder)));
        }
        let folder = done.found_in.as_ref()?;
        Some(tr!("editor.saved.moved_elsewhere", folder = name(folder)))
    }
}
