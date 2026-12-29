//! Saving, and what the vault and the file have to say about it.

use gpui::{App, Context, SharedString, Window};

use super::draw::an_example_of_a_day;
use super::{Editor, Key, MainView};
use crate::app::editor::{EditKind, Unready};
use crate::app::{EditorSave, EditorState};
use crate::domain::CustomField;
use crate::keepass::{Deleted, EditDone, EntryField, MutationError, SaveTrouble};
use crate::tr;
use crate::ui::errors;
use crate::ui::vm::main::{Unsaved, field_name};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::vm::readable::can_be_read;
use crate::ui::vm::save::{InTheBar, action, leads_on, not_saved};

/// A save that is in the vault and on its way to the file.
pub(super) struct Saving {
    done: EditDone,
    /// It has a new password from the die in the place of another one.
    rolled: bool,
}

impl Saving {
    /// This one after `before`, which did not get into the file. What the
    /// first try did is still news, whether the second one wrote more or not.
    /// The folder is the one the entry is in by now.
    fn after(before: Option<Self>, mut done: EditDone, mut rolled: bool) -> Self {
        if let Some(Self {
            done: before,
            rolled: before_rolled,
        }) = before
        {
            rolled |= before_rolled;
            let now = done.moved_to.clone().or_else(|| done.found_in.clone());
            if before.brought_back || before.new_entry.is_some() {
                done.moved_to = now.or(before.moved_to);
                done.brought_back |= before.brought_back;
                done.new_entry = done.new_entry.or(before.new_entry);
            } else if now.is_none() {
                done.found_in = before.found_in;
            }
        }
        Self { done, rolled }
    }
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
        if self.is_on_its_way() {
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
        // The vault says what is wrong with a field that is left out.
        let session = &self.session;
        let nothing = !session.has_changes()
            && session.left_out() == 0
            && !session.is_unsaved()
            && !session.is_new_copy();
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
    /// `unsaved` is what the window knows about it.
    pub(super) fn failure(&self, unsaved: Option<Unsaved>) -> Option<SharedString> {
        if let Some(words) = &self.refused {
            return Some(words.clone());
        }
        let trouble = self.trouble_to_show()?;
        let unsaved = unsaved.filter(|unsaved| unsaved.trouble == trouble);
        Some(unsaved.map_or_else(
            || not_saved(trouble, false).in_full(),
            |unsaved| unsaved.in_full(),
        ))
    }

    /// Why the last save is not in the file.
    pub(super) fn trouble(&self) -> Option<SaveTrouble> {
        match self.state {
            EditorState::NotSaved(trouble) => Some(trouble),
            _ => None,
        }
    }

    /// The same, also while FerrisPass tries again by itself. What stands there
    /// because of it would come and go with every try, and the fields under it would
    /// jump up and down.
    pub(super) fn trouble_to_show(&self) -> Option<SaveTrouble> {
        let told = self.told.filter(|_| self.is_on_its_way());
        self.trouble().or(told)
    }

    /// What the button in the bar says that saves, or that leads to what helps
    /// instead. `None` where the same save can never work, whatever is in the
    /// form: the line over the fields says what helps, and the bar has
    /// "Discard" and "Close".
    pub(super) fn save_words(&self) -> Option<SharedString> {
        match self.deleted {
            Some(Deleted::InTrash(_)) => return Some(tr!("editor.deleted.put_back")),
            Some(Deleted::ForGood) => return Some(tr!("editor.deleted.save_as_new")),
            None => {}
        }
        let is_the_answer = self.asks.is_some() || !self.questions.is_empty();
        let trouble = match self.trouble() {
            Some(trouble) if !is_the_answer => trouble,
            _ => return Some(tr!("main.edit.save")),
        };
        if self.has_a_way_out(trouble) {
            // First the vault gets what was typed since then.
            return Some(match self.touched {
                true => tr!("main.edit.save"),
                false => InTheBar::of(trouble).label(),
            });
        }
        // Whoever has just taken a large file or a long text out of this entry
        // may have made room.
        let made_room =
            self.touched && matches!(trouble, SaveTrouble::TooLarge | SaveTrouble::TooMuch);
        action(trouble).or_else(|| made_room.then(|| tr!("main.edit.save_again")))
    }

    /// Whether the way out of `trouble` is somewhere else, as on the page of the
    /// entry: the question about two versions, or the sheet that has the
    /// encrypted copy and makes a file again that is gone.
    fn has_a_way_out(&self, trouble: SaveTrouble) -> bool {
        self.can_make_the_file_again || leads_on(trouble)
    }

    /// The vault has everything, and another save alone does not bring it into
    /// the file. So the button leads to what does.
    fn leads_on(&self) -> bool {
        self.trouble().is_some_and(|it| self.has_a_way_out(it))
            && !self.touched
            && self.deleted.is_none()
            && self.asks.is_none()
            && self.questions.is_empty()
    }

    /// The same for a narrow entry. A button that leads somewhere says so
    /// there as well.
    pub(super) fn save_words_in_short(&self, words: SharedString) -> SharedString {
        let trouble = self.trouble().filter(|_| self.deleted.is_none());
        if trouble.is_some_and(|it| self.has_a_way_out(it)) {
            words
        } else {
            tr!("main.edit.save")
        }
    }

    /// What the button says in the bar as wide as it is now.
    fn save_words_here(&self) -> Option<SharedString> {
        let words = self.save_words()?;
        Some(match self.narrow {
            Some(true) => self.save_words_in_short(words),
            _ => words,
        })
    }

    /// The keyboard goes to the next step: the button that saves, or "Close"
    /// where there is none.
    pub(super) fn focus_the_next_step(&self, window: &mut Window, cx: &mut App) {
        let focus = match self.save_words() {
            Some(_) => &self.focus.save,
            None => &self.focus.close,
        };
        window.focus(focus, cx);
    }

    /// What the line says when the vault does not have what was saved here any
    /// more. Whoever types everything back has nothing left to save.
    pub(super) fn replaced(&self) -> Option<SharedString> {
        let EditorState::Replaced { is_gone } = self.state else {
            return None;
        };
        let words = if is_gone {
            tr!("editor.deleted.for_good")
        } else {
            tr!("main.edit.saved_is_replaced")
        };
        (!self.changes().is_empty()).then_some(words)
    }

    /// Why the vault refused what is in the form.
    pub(super) fn why_not(&self, error: &MutationError) -> SharedString {
        match error {
            MutationError::GroupNotFound | MutationError::GroupInRecycleBin => {
                tr!("start.place.error.folder_missing")
            }
            MutationError::FieldNameTwice => {
                let rows = &self.session.fields().custom_fields;
                let names = rows.iter().map(|row| row.key.trim());
                let twice = names.clone().enumerate().find(|(at, name)| {
                    !name.is_empty() && names.clone().take(*at).any(|it| it == *name)
                });
                match twice {
                    Some((_, name)) => tr!("editor.field_name.twice", field = field_name(name)),
                    None => errors::mutation_message(error).into(),
                }
            }
            error => errors::mutation_message(error).into(),
        }
    }

    /// Whether somebody goes on with the form after a save. A field they have
    /// just added has neither name nor value yet.
    fn goes_on(&self, cx: &App) -> bool {
        let mut own = self.session.fields().custom_fields.iter();
        let is_new = |own: &CustomField| !can_be_read(&own.key) && own.value.is_empty();
        self.touched && (self.has_more() || own.any(is_new))
            || self.boxes.iter().any(|field| field.is_typed_in(cx))
    }
}

impl MainView {
    /// ⌘S, and "Save" in the bar. When it cannot save it goes to the field
    /// that is missing or wrong.
    pub(super) fn save_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_list(false, window, cx);
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.take_all(window, cx);
        if editor.leads_on() {
            self.about_the_failed_save(window, cx);
            return;
        }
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
        let questions = std::mem::take(&mut editor.questions);
        for question in &questions {
            editor.session.answer(question, false);
        }
        let bring_back = editor.deleted.take();
        editor.other_shown = None;
        let rolled = editor.session.rolled().is_some()
            && !editor.session.fields_in_file().password.is_empty();
        let saved = self.state.update(cx, |state, cx| {
            state.save_editor(&mut editor.session, bring_back, cx)
        });
        match saved {
            Ok(EditorSave::Done(done)) => {
                editor.touched = false;
                editor.told = None;
                editor.before_roll = None;
                let id = editor.session.entry_id().filter(|_| done.new_password);
                let id = id.map(str::to_string);
                editor.saving = Some(Saving::after(editor.saving.take(), done, rolled));
                if let Some(id) = id {
                    self.password_saved(&id, cx);
                }
                self.leaves_after_the_save(window, cx);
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
            Ok(EditorSave::OtherVault) => self.close_editor(window, cx),
            // Nothing was saved, so what was asked is still open.
            Ok(EditorSave::Unready(_) | EditorSave::StillSaving) => {
                (editor.questions, editor.deleted) = (questions, bring_back);
            }
            Err(error) => {
                (editor.questions, editor.deleted) = (questions, bring_back);
                self.refuse(&error, window, cx);
            }
        }
        self.draw_page(cx);
    }

    /// The vault refused what somebody wanted. The line at the top says why,
    /// and the verb they pressed may be gone.
    pub(super) fn refuse(
        &mut self,
        error: &MutationError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.asks = None;
            editor.refused = Some(editor.why_not(error));
            editor.scroll.set_offset(gpui::Point::default());
            if editor.cursor.is_none() {
                editor.focus_the_next_step(window, cx);
            }
        }
        self.draw_page(cx);
    }

    /// The line over the fields asks something. It is at the top, and the next
    /// save is the answer.
    fn show_what_is_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.times_asked += 1;
            editor.scroll.set_offset(gpui::Point::default());
            editor.focus_the_next_step(window, cx);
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
        let Some(editor) = self.form_at_hand(window, cx) else {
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
        editor.other_shown = None;
        editor.focus_the_next_step(window, cx);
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
    /// unless somebody typed on meanwhile. What lies over the window keeps the
    /// keyboard, whatever comes of it.
    pub(super) fn look_at_the_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let above = window.focused(cx).filter(|_| self.covered);
        self.follow_the_save(window, cx);
        if let Some(above) = above {
            window.focus(&above, cx);
        }
    }

    fn follow_the_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let before = editor.state;
        let state = self.state.read(cx);
        editor.state = state.editor_state(&mut editor.session);
        // A sync can put something else in the place of a part of a save that
        // still waits for the file. Only the form has that part then, as if
        // somebody had just typed it.
        if editor.session.is_unsaved() && !editor.is_in_the_vault(state) {
            editor.touched = true;
        }
        match editor.state {
            // Nothing may be left to choose by now, and then the line over the
            // fields does not ask for it.
            EditorState::OnItsWay => {
                editor.told = editor.told.and(state.trouble_for_editor(&editor.session));
            }
            // The view hears of the lock as well and forgets everything. This
            // is for a vault that went without one.
            EditorState::Locked => self.close_editor(window, cx),
            EditorState::InFile => {
                let goes_on = editor.goes_on(cx);
                match editor.saving.take() {
                    Some(saving) if goes_on => {
                        // Whoever types on stays, also with half a letter that
                        // the form has not heard of yet. A question about what
                        // they typed since is still open.
                        editor.then = None;
                        self.say_what_became_of(&saving.done, cx);
                    }
                    Some(saving) => self.saved(&saving, window, cx),
                    // The save was that of a form that is closed. Whoever
                    // opened the entry again has given up what they typed.
                    None => {
                        if let Some(then) = editor.then.take().filter(|_| !goes_on) {
                            self.close_editor(window, cx);
                            then(self, window, cx);
                        }
                    }
                }
            }
            // FerrisPass tries again by itself every few minutes. When that
            // fails for the reason that is there already, it is news only to
            // somebody who waits for the save.
            EditorState::NotSaved(trouble) => {
                // With another word on the button the verbs beside it move, and
                // a press that began before is not meant for them. Without one
                // nothing has changed for whoever presses.
                let said = editor.save_words_here();
                editor.can_make_the_file_again =
                    state.the_file_can_be_made_again_for(&editor.session);
                let says_another = editor.save_words_here() != said;
                let is_news = editor.told.replace(trouble) != Some(trouble);
                let was_asked = editor.asks.is_some();
                let waits = editor.then.is_some();
                if is_news || waits {
                    editor.times_asked += 1;
                    editor.stays();
                    editor.scroll.set_offset(gpui::Point::default());
                    // Somebody who typed on stays where they are, unless that
                    // was at the question, which is gone.
                    if was_asked || waits || !editor.touched {
                        editor.focus_the_next_step(window, cx);
                    }
                } else if says_another {
                    editor.times_asked += 1;
                }
            }
            // Only the form has it by now, as if it had never been saved. A
            // sync comes at any time: the keyboard stays where it is, unless
            // somebody waits for the save.
            EditorState::Replaced { .. } => {
                editor.saving = None;
                if before != editor.state {
                    let was_asked = editor.asks.is_some();
                    let waits =
                        editor.then.is_some() || before == EditorState::OnItsWay && !editor.touched;
                    editor.times_asked += 1;
                    editor.stays();
                    if was_asked || waits {
                        editor.scroll.set_offset(gpui::Point::default());
                        editor.focus_the_next_step(window, cx);
                    }
                }
                editor.touched = true;
            }
        }
    }

    /// The file has it. The page shows the entry, and the keyboard is where
    /// the next step is.
    fn saved(&mut self, saving: &Saving, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        editor.empty(window, cx);
        let entry = editor.session.entry_id().map(str::to_string);
        if let Some(id) = &entry {
            self.vm
                .show_entry(self.state.read(cx), &Self::surroundings(), id);
        }
        self.settle(window, cx);
        self.let_the_page_rest();
        self.search_follows(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        self.draw_all(cx);
        self.say_what_became_of(&saving.done, cx);
        if let Some(then) = editor.then.take().or(editor.asks.take()) {
            then(self, window, cx);
            return;
        }
        // There Return in the list goes on with the next entry.
        if self.vm.apart().is_some() {
            self.focus_list(window, cx);
            return;
        }
        let step = entry.and_then(|id| self.state.read(cx).open_step(&id));
        let focus = match step {
            Some(_) if saving.rolled && editor.session.kind() == EditKind::Sap => &self.step_focus,
            // With a password there is a button.
            Some(_) if saving.rolled => &self.action_focus,
            _ => &self.edit_focus,
        };
        window.focus(focus, cx);
    }

    /// The page comes up where the bar was, and a second press on a verb of
    /// that is none on what stands there now.
    pub(super) fn let_the_page_rest(&mut self) {
        let rests = &mut self.noticed.rests;
        rests.entry = QUESTION_RESTS;
        rests.for_the_mouse();
    }

    fn say_what_became_of(&mut self, done: &EditDone, cx: &mut Context<Self>) {
        if let Some(words) = self.what_became_of(done, cx) {
            self.say(words, cx);
        }
    }

    /// What a save did besides saving, for the head of the list.
    fn what_became_of(&self, done: &EditDone, cx: &App) -> Option<SharedString> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The try that works at last writes nothing new, and still says what the
    /// first one did.
    #[test]
    fn a_second_try_keeps_the_news_of_the_first() {
        let moved = |to: &str| EditDone {
            moved_to: Some(to.into()),
            brought_back: true,
            ..EditDone::default()
        };
        let first = Saving::after(None, moved("Bank"), true);
        let again = Saving::after(Some(first), EditDone::default(), false);
        assert_eq!(again.done, moved("Bank"));
        assert!(again.rolled);
        let other = Saving::after(Some(again), moved("Home"), false);
        assert_eq!(other.done, moved("Home"));
        assert!(other.rolled, "its password is not in the file before this");

        // The second try can have something of its own to write.
        let more = || EditDone {
            fields_changed: true,
            ..EditDone::default()
        };
        let back = Saving::after(Some(other), more(), false).done;
        assert!(back.brought_back && back.fields_changed);
        assert_eq!(back.moved_to.as_deref(), Some("Home"));
        let found = |folder: &str| EditDone {
            found_in: Some(folder.into()),
            ..EditDone::default()
        };
        let first = Saving::after(None, found("Bank"), false);
        let then = Saving::after(Some(first), more(), false);
        assert_eq!(then.done.found_in.as_deref(), Some("Bank"));
        // Where it is by now counts, and not where it was at the first try.
        let elsewhere = Saving::after(Some(then), found("Home"), false).done;
        assert_eq!(elsewhere.found_in.as_deref(), Some("Home"));
        let first = Saving::after(None, moved("Bank"), false);
        let back = Saving::after(Some(first), found("Home"), false).done;
        assert_eq!(back.moved_to.as_deref(), Some("Home"));
    }
}
