//! An edit that may take more than one try to reach the file.
//!
//! A save goes into the open vault at once and into its file a moment later,
//! and that second step can fail. The person then goes on typing and saves
//! again, or gives up. Meanwhile anything can happen to the entry: it is
//! starred, moved, deleted, or a sync changes it. So the vault keeps such an
//! entry twice, with the edit and without it, see [`unsaved`]. A sync runs for
//! both, see [`answered`]:
//!
//! - What an editor counts as changed is compared with the one without.
//! - Every try is an ordinary save on top of what is in the open vault, as
//!   [`VaultDocument::save_edit`] makes it. Only the earlier versions are put
//!   right afterwards: the last one is the entry without the edit. A try the
//!   file never got is none of them, or it would offer an "earlier password"
//!   nobody has ever used anywhere.
//! - Giving up puts the one without the edit in place. If nothing else has
//!   happened and the entry is what it was before, to the last version, the
//!   vault has the number of that state again. What the file has only a save
//!   can say.
//!
//! An editor knows its edit by a number. If the vault has none of that number
//! any more, that alone does not say that the file has it: a sync can have put
//! something else over it, or another editor has given it up. It says as
//! little if there is one: another editor can have saved over it since. So the
//! editor looks at what of its own is still there, and the rest is a change
//! once more, see [`VaultDocument::settle_editing`].
//!
//! `save_edit` writes all of an edit or nothing. What comes after it, and
//! giving up, can't fail halfway. So there is no try to take back when another
//! one is refused.

use std::collections::HashMap;

use keepass::Database;
use keepass::db::{Entry, EntryId, EntryMut, EntryRef, GroupId, History, Icon};

use super::entry_edit::{FieldQuestion, OpenedEntry};
use super::files::{ByName, Contents, are_exactly, by_name};
use super::{
    Deleted, EditDone, EditOutcome, EntryDraft, EntryFile, MutationError, OpenSince, VaultDocument,
    find_entry_id, next_change_time,
};
use crate::keepass::history;
use crate::keepass::packed::packed;
use crate::keepass::repository::standard_icon;
pub use copy::EntryCopy;
pub(super) use unsaved::Unsaved;
use unsaved::{Before, Held, Rest, State, Version, Written};

mod answered;
mod copy;
#[cfg(test)]
mod random;
#[cfg(test)]
mod tests;
mod unsaved;

/// An entry while an editor holds it: as the file has it, and as the open
/// vault has it.
#[derive(Debug, Default)]
pub struct Editing {
    /// What a new entry is a copy of. It stays until the editor closes: a save
    /// can be given up, and the next one begins with it again.
    copy: Option<EntryCopy>,
    /// Whether the entry in the vault has a picture of its own.
    has_picture: bool,
    /// `None` for a new entry until it is in the file. What was changed
    /// elsewhere since counts as in the file, because it is no change of this
    /// editor.
    in_file: Option<OpenedEntry>,
    /// The entry as this editor last saw it in the open vault, which the next
    /// save is compared with. `None` for a new entry nobody saved yet.
    in_vault: Option<OpenedEntry>,
    /// The number of the unsaved edit this editor has a part in.
    part_of: Option<u64>,
    /// The state of the vault this editor has last read the whole entry in.
    as_of: u64,
    /// What the file had when the last save came back with questions.
    asked_with: Option<OpenedEntry>,
    is_unsaved: bool,
    is_replaced: bool,
}

packed!(Editing {
    copy,
    has_picture,
    in_file,
    in_vault,
    part_of,
    as_of,
    asked_with,
    is_unsaved,
    is_replaced
});

impl Editing {
    /// The vault was locked meanwhile and read from its file again. That is a
    /// new document, which counts its edits and its states anew. So nothing is
    /// known any more about where the last save is, and
    /// [`VaultDocument::settle_editing`] finds out by what is there.
    pub fn is_of_another_document(&mut self) {
        self.part_of = None;
        self.as_of = 0;
    }

    /// A new entry that is a copy of another one.
    pub fn of_a_copy(copy: EntryCopy) -> Self {
        Self {
            copy: Some(copy),
            ..Self::default()
        }
    }

    /// Whether it is one, saved or not.
    pub fn is_a_copy(&self) -> bool {
        self.copy.is_some()
    }

    /// Whether the icon is a picture and none of the standard ones. No edit
    /// puts another icon in its place.
    pub fn has_a_picture(&self) -> bool {
        match (&self.in_vault, &self.copy) {
            (None, Some(copy)) => copy.has_a_picture(),
            _ => self.has_picture,
        }
    }

    /// The same editor with the entry as it is in the vault now, or without
    /// one.
    fn goes_on_with(&mut self, now: Option<Self>) {
        let copy = self.copy.take();
        *self = Self {
            copy,
            ..now.unwrap_or_default()
        };
    }

    /// The entry in the file, which the changes are counted against. `None`
    /// for a new entry.
    pub fn in_file(&self) -> Option<&OpenedEntry> {
        self.in_file.as_ref()
    }

    /// The entry in the open vault as of the last save. `None` for a new entry
    /// nobody saved yet.
    pub fn in_vault(&self) -> Option<&OpenedEntry> {
        self.in_vault.as_ref()
    }

    /// Whether the last save is in the open vault and not known to be in the
    /// file.
    pub fn is_unsaved(&self) -> bool {
        self.is_unsaved
    }

    /// Whether something of the last save is not in the vault any more,
    /// because something else has taken its place. It counts as changed again.
    pub fn is_replaced(&self) -> bool {
        self.is_replaced
    }

    fn has_part_in(&self, edit: &Unsaved) -> bool {
        self.part_of == Some(edit.number)
    }

    /// Whether this editor knows the last try, so that nobody else has made it
    /// since.
    fn has_seen(&self, edit: &Unsaved) -> bool {
        self.as_of >= edit.generation
    }

    /// The person answered a question, see [`OpenedEntry::answered`]. The
    /// other value can be one that the file does not have either, because
    /// another editor has saved it. So what the field is compared with from
    /// here on is what the file has, whatever the answer was.
    pub fn answered(&mut self, question: &FieldQuestion, took_other: bool) {
        if let Some(in_vault) = &mut self.in_vault {
            in_vault.answered(question, took_other);
        }
        if let (Some(in_file), Some(asked_with)) = (&mut self.in_file, &self.asked_with) {
            in_file.take_from(asked_with, &question.field);
        }
    }
}

/// How far [`VaultDocument::discard_editing`] got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GivenUp {
    /// Nothing that the editor saved is left.
    All,
    /// The folder the entry was in is gone or in the Trash. The entry stays in
    /// the one the editor put it into, and is as before otherwise.
    ButTheFolder,
}

fn is_a_picture(icon: Option<&Icon>) -> bool {
    matches!(icon, Some(Icon::Custom(_)))
}

impl VaultDocument {
    /// Opens an entry for an editor. For a new one there is
    /// [`Editing::default`], and for a copy [`Editing::of_a_copy`]. An edit that
    /// did not reach the file is still one, also if its editor was closed. One
    /// that something else was put over is none any more: what was typed there
    /// is an earlier version now.
    pub fn edit_entry(&self, entry_id: &str) -> Option<Editing> {
        self.assert_nothing_slipped_by();
        let opened = self.open_entry(entry_id)?;
        let edit = self.unsaved.get(entry_id).filter(|edit| !edit.is_gone());
        let in_file = match edit {
            Some(edit) => {
                let without = edit.without.as_ref();
                without.map(|entry| self.opened_as(entry_id, entry))
            }
            None => Some(opened.clone()),
        };
        Some(Editing {
            in_file,
            in_vault: Some(opened),
            part_of: edit.map(|edit| edit.number),
            as_of: self.generation,
            asked_with: None,
            is_unsaved: edit.is_some(),
            is_replaced: false,
            copy: None,
            has_picture: self.has_a_picture(entry_id),
        })
    }

    fn has_a_picture(&self, entry_id: &str) -> bool {
        let entry = self
            .entry_id(entry_id)
            .and_then(|id| self.database.entry(id));
        entry.is_some_and(|entry| is_a_picture(entry.icon()))
    }

    /// Notes what became of the last save, once it does not wait for the file
    /// any more. What the vault still has of it is in the file. What it has
    /// not is a change again, whoever has put something else there. The save
    /// does not wait either once another editor has put something else over it.
    pub fn settle_editing(&self, editing: &mut Editing) {
        self.assert_nothing_slipped_by();
        let Some(seen) = editing.in_vault.as_ref().filter(|_| editing.is_unsaved) else {
            return;
        };
        let edit = self.unsaved.get(seen.entry_id());
        let waits =
            |edit: &&Unsaved| editing.has_part_in(edit) && !edit.is_gone() && !edit.is_missing;
        let waiting = edit.filter(waits);
        if waiting.is_some_and(|edit| editing.has_seen(edit)) {
            return;
        }
        let now = self.open_entry(seen.entry_id());
        let left = now.map(|now| seen.as_far_as_still_there(&now, editing.in_file.as_ref()));
        if waiting.is_some() && left.as_ref() == Some(seen) {
            return;
        }
        editing.is_unsaved = false;
        // One that was deleted for good is asked about when it is saved.
        let Some(left) = left else {
            editing.is_replaced = true;
            return;
        };
        // What another editor has saved can be the same, and the file does not
        // have that yet. Of an entry that is new it has nothing at all.
        let in_file = match edit {
            Some(edit) => edit.without.as_ref().map(|without| {
                let without = self.opened_as(seen.entry_id(), without);
                seen.as_far_as_still_there(&without, editing.in_file.as_ref())
            }),
            None => Some(left.clone()),
        };
        editing.is_replaced = in_file.as_ref() != Some(seen);
        editing.in_file = in_file;
        editing.in_vault = Some(left);
    }

    /// Saves an edit as [`Self::save_edit`] does, or creates the entry if it
    /// is a new one. A copy gets what the form does not show as well. `folder`
    /// is the one the editor shows, and `opens_a_step` says of a new password
    /// that it has to be changed somewhere else too, see
    /// [`Self::has_open_step`].
    ///
    /// The entry has one earlier version more in the end, however many tries
    /// it takes until the file has the edit.
    ///
    /// The caller has to hold this back while a save is running that has an
    /// edit of the entry in it, see [`Self::has_unsaved_edit`]. The document
    /// does not know about saves. If that one works and a later one does not,
    /// giving up would bring back what was there before both, and the password
    /// the file has got would be gone from the vault.
    pub fn save_editing(
        &mut self,
        editing: &mut Editing,
        mine: &EntryDraft,
        folder: &str,
        bring_back: Option<Deleted>,
        opens_a_step: bool,
    ) -> Result<EditOutcome, MutationError> {
        self.settle_editing(editing);
        let Some(seen) = &editing.in_vault else {
            let folder = self.folder_outside_trash(folder)?.to_string();
            let id = match &editing.copy {
                Some(copy) => self.add_copy(copy, &folder, mine)?,
                None => self.make_entry(&folder, mine)?,
            };
            self.note_new_entry(&id, &mine.password, opens_a_step);
            editing.goes_on_with(self.edit_entry(&id));
            return Ok(EditOutcome::Done(EditDone {
                fields_changed: true,
                moved_to: Some(folder),
                new_entry: Some(id),
                ..EditDone::default()
            }));
        };
        let id = seen.entry_id().to_string();
        let Some(now) = self.open_entry(&id) else {
            let outcome = self.write_changes(seen, mine, Some(folder), bring_back)?;
            if let EditOutcome::Done(EditDone {
                new_entry: Some(new_entry),
                ..
            }) = &outcome
            {
                // The step of the one that was deleted is that of this one.
                let without = self.unsaved.remove(&id).and_then(|edit| edit.step);
                let steps = [without, self.open_steps.remove(&id)];
                let mut steps = steps.into_iter().flatten();
                let had_it = steps.any(|step| *step.password == *mine.password);
                let in_file = editing.in_file.as_ref();
                let is_other = in_file.is_none_or(|it| it.fields().password != mine.password);
                let opens = had_it || (opens_a_step && is_other);
                self.note_new_entry(new_entry, &mine.password, opens);
                editing.goes_on_with(self.edit_entry(new_entry));
            }
            return Ok(outcome);
        };

        let seen = seen.as_far_as_still_there(&now, editing.in_file.as_ref());
        // One that something else was put over is still one for an editor
        // that has shown it, and for nobody else.
        let any = self.unsaved.get(&id);
        let is_first_try = any.is_none();
        let last = any.filter(|edit| !edit.is_gone() || edit.was_shown(editing.as_of));
        let next = self.next_generation();
        let mut contents = self.contents_of(&id);
        let mut edit = match last.cloned() {
            Some(mut edit) => {
                if !edit.was_shown(editing.as_of) {
                    edit.leave_the_versions();
                }
                edit.on_top_of = edit.state_before_it(self.generation);
                edit
            }
            None => {
                let now = self.look_at(&id, &mut contents);
                let (now, versions) = now.ok_or(MutationError::EntryNotFound)?;
                let mut edit = Unsaved::of(self.generation, next, now, versions, self.step_of(&id));
                if let Some(gone) = any {
                    edit.comes_after(gone);
                }
                edit
            }
        };
        let last_icon = seen.fields().standard_icon;
        let mut done = match self.write_changes(&seen, mine, Some(folder), bring_back)? {
            EditOutcome::Done(done) => done,
            EditOutcome::Ask(questions) => {
                // The answers are about these.
                let without = edit.without.as_ref();
                editing.asked_with = without.map(|without| self.opened_as(&id, without));
                editing.in_vault = Some(seen);
                return Ok(EditOutcome::Ask(questions));
            }
            deleted => return Ok(deleted),
        };
        if edit.without.is_none() && self.change_icon(&id, last_icon, mine.standard_icon) {
            done.fields_changed = true;
        }
        // Something else may have made a version of the last try. If nobody
        // wants that try any more, nothing is written, and the version goes
        // all the same.
        if done.wrote() || edit.is_touched {
            let saved = self.look_at(&id, &mut contents);
            let (saved, _) = saved.ok_or(MutationError::EntryNotFound)?;
            let password = saved.password();
            let known = [edit.step.clone(), self.step_of(&id)];
            let mut known = known.into_iter().flatten();
            let step = known.find(|step| *step.password == *password);
            let was_there = |entry: &Held| entry.password() == password;
            let is_new = !edit.without.as_ref().is_some_and(was_there);
            let opens = opens_a_step && is_new && *mine.password == *password;
            let step = step.or_else(|| opens.then(|| OpenSince::new(next, password)));
            self.put_step(&id, step);
            let without = edit.without.as_ref();
            if let Some(without) = without.filter(|without| without.is_same_as(&saved)) {
                // Typed back to what the file has.
                self.put(&id, without, edit.earlier());
                self.unsaved.remove(&id);
                self.refresh_snapshot();
                self.can_be_back_in(&id, edit.on_top_of, &mut contents);
                done = EditDone {
                    found_in: done.found_in,
                    ..EditDone::default()
                };
            } else {
                if !is_first_try {
                    self.put_on_top(&id, &edit, saved);
                }
                let with = self.look_at(&id, &mut contents);
                let (with, _) = with.ok_or(MutationError::EntryNotFound)?;
                edit.is_tried_again(next, with);
                self.unsaved.insert(id.clone(), edit);
                self.refresh_snapshot();
            }
        }
        editing.goes_on_with(self.edit_entry(&id));
        Ok(EditOutcome::Done(done))
    }

    /// Gives up what this editor saved and the file does not have. What
    /// something else changed about the entry stays, and the rest is as the
    /// file has it afterwards. Does nothing to the vault if the file has it
    /// all. An edit this editor has no part in stays as well, and so does one
    /// that another editor has tried again since: nobody has asked for that
    /// one, and the editor shows it from then on.
    ///
    /// A new entry goes away, or into the Trash if something else changed it.
    /// Into the Trash goes one as well that was deleted for good elsewhere, and
    /// is only here because of the edit. There it is as it was before that.
    ///
    /// Has to wait for a running save as [`Self::save_editing`] does, as long as
    /// the editor says that its edit is not in the file yet.
    pub fn discard_editing(&mut self, editing: &mut Editing) -> Result<GivenUp, MutationError> {
        self.settle_editing(editing);
        let Some(seen) = &editing.in_vault else {
            return Ok(GivenUp::All);
        };
        let id = seen.entry_id().to_string();
        let edit = self.unsaved.get(&id);
        let edit = edit.filter(|edit| {
            let has_seen_it = editing.has_part_in(edit) && editing.has_seen(edit);
            has_seen_it && (!edit.is_gone() || edit.was_shown(editing.as_of))
        });
        let edit = edit.cloned();
        let Some(now) = self.held(&id) else {
            // Deleted for good. The next save asks about that.
            if let Some(edit) = edit {
                self.unsaved.remove(&id);
                self.put_step(&id, edit.step);
            }
            let in_file = editing.in_file.take();
            editing.goes_on_with(Some(Editing {
                in_vault: in_file.clone(),
                in_file,
                ..Editing::default()
            }));
            return Ok(GivenUp::All);
        };
        let Some(mut edit) = edit else {
            editing.goes_on_with(self.edit_entry(&id));
            return Ok(GivenUp::All);
        };
        if !edit.was_shown(editing.as_of) {
            edit.leave_the_versions();
        }
        let before = edit.state_before_it(self.generation);
        let is_new = edit.without.is_none();
        let mut given_up = GivenUp::All;
        match &edit.without {
            None if edit.is_touched || edit.deleted.is_some() => {
                self.delete_entry(&id)?;
                if let Some(now) = self.held(&id) {
                    let (held, versions) = edit.in_the_trash(now);
                    self.put(&id, &held, &versions);
                }
            }
            None => self.remove_entry(&id),
            Some(without) if self.can_go_into(without, now.group) => {
                self.put(&id, without, edit.earlier());
            }
            Some(without) => {
                // The move stays, and the version before it with it.
                let mut stays = Held {
                    group: now.group,
                    previous_group: now.previous_group,
                    ..without.clone()
                };
                stays.times.location_changed = now.times.location_changed;
                self.put_on_top(&id, &edit, stays);
                given_up = GivenUp::ButTheFolder;
            }
        }
        self.put_step(&id, edit.step.clone());
        self.unsaved.remove(&id);
        let mut contents = Contents::of(edit.files());
        if given_up == GivenUp::ButTheFolder
            && let Some((with, _)) = self.look_at(&id, &mut contents)
        {
            edit.on_top_of = None;
            edit.is_tried_again(self.next_generation(), with);
            self.unsaved.insert(id.clone(), edit);
        }
        self.refresh_snapshot();
        self.can_be_back_in(&id, before, &mut contents);
        // Of a new one there is nothing left to edit, not even in the Trash.
        let left = self.edit_entry(&id).filter(|_| !is_new);
        editing.goes_on_with(left);
        Ok(given_up)
    }

    /// Whether the file has the vault with everything in it. While a save is
    /// running that says what the file has until then.
    pub fn is_in_file(&self) -> bool {
        self.generation == self.in_file
    }

    /// The state of the vault that the file has, as [`Self::generation`] calls
    /// it.
    pub(crate) fn state_in_file(&self) -> u64 {
        self.in_file
    }

    /// The file has been written with the vault as it was at `generation`.
    /// Only a save may say so. The vault can be in a state from before that by
    /// now, if an edit was given up while it was written.
    pub(crate) fn note_in_file(&mut self, generation: u64) {
        self.in_file = generation;
        self.unsaved.retain(|_, edit| edit.generation > generation);
        // See `save_editing`. The file has a part of the edit otherwise, and
        // giving it up would take back all of it.
        let mut left = self.unsaved.values();
        debug_assert!(
            left.all(|edit| edit.number > generation),
            "an edit was tried again while it was written"
        );
    }

    /// Whether the entry has an edit that no file has, even if something else
    /// has taken it back. While a save is running nobody knows what the file
    /// will have of it, so nobody may save over it until that is over.
    pub(crate) fn has_unsaved_edit(&self, entry_id: &str) -> bool {
        self.unsaved.contains_key(entry_id)
    }

    /// Whether any entry has one, see [`Self::has_unsaved_edit`].
    pub(crate) fn has_unsaved_edits(&self) -> bool {
        !self.unsaved.is_empty()
    }

    /// The number of the next state, which there has never been.
    pub(super) fn next_generation(&self) -> u64 {
        self.last_generation.wrapping_add(1)
    }

    /// The change that has just ended has taken back the edit of an entry, and
    /// nothing else has happened since the state `before` that. So the vault is
    /// in that one again if the entry is. It is not if it had more versions
    /// than the vault keeps, for one: then the edit has trimmed the list.
    fn can_be_back_in(&mut self, id: &str, before: Option<Before>, contents: &mut Contents) {
        let Some(before) = before else {
            return;
        };
        if before.is_exactly(self.look_at(id, contents).as_ref()) {
            self.generation = before.generation;
        }
    }

    /// Ends every change: whatever has happened to an entry with an unsaved
    /// edit happens to it without the edit as well, and an open step goes with
    /// its password.
    pub(super) fn follow_the_entries(&mut self) {
        let mut unsaved = std::mem::take(&mut self.unsaved);
        for (id, edit) in &mut unsaved {
            let now = self.look_at(id, &mut Contents::of(edit.files()));
            edit.follow(now, self);
        }
        self.unsaved = unsaved;
        let mut steps = std::mem::take(&mut self.open_steps);
        steps.retain(|id, step| {
            let entry = self.entry_id(id).and_then(|id| self.database.entry(id));
            // One that was deleted for good can come back.
            entry.is_none_or(|entry| entry.get_password() == Some(step.password.as_str()))
        });
        self.open_steps = steps;
    }

    /// Ends the change that has made the entry `id` for an editor.
    fn note_new_entry(&mut self, id: &str, password: &str, opens_a_step: bool) {
        let next = self.next_generation();
        if let Some(saved) = self.held(id) {
            let edit = Unsaved::new(self.generation, next, saved);
            self.unsaved.insert(id.to_string(), edit);
        }
        let step = opens_a_step.then(|| OpenSince::new(next, password));
        self.put_step(id, step);
        self.refresh_snapshot();
    }

    fn held(&self, id: &str) -> Option<Held> {
        let (held, _) = self.look_at(id, &mut self.contents_of(id))?;
        Some(held)
    }

    /// The entry and its earlier versions, the newest one first.
    fn look_at(&self, id: &str, contents: &mut Contents) -> Option<State> {
        let entry = self.database.entry(self.entry_id(id)?)?;
        let mut numbers = HashMap::new();
        let mut files_of = |entry: &EntryRef<'_>| contents.files_of(entry, &mut numbers);
        let group = entry.parent().id();
        let held = Held {
            written: Written::of(&entry),
            files: files_of(&entry),
            times: entry.times.clone(),
            group,
            was_in_trash: self.is_in_trash(group),
            previous_group: entry.previous_parent_group,
            rest: Rest::of(&entry),
        };
        let versions = (0..).map_while(|at| entry.historical(at));
        let versions = versions.map(|version| Version::of(&version, files_of(&version)));
        // In the entry the oldest one stands first.
        let mut versions: Vec<Version> = versions.collect();
        versions.reverse();
        Some((held, versions))
    }

    fn entry_id(&self, entry_id: &str) -> Option<EntryId> {
        find_entry_id(&self.database, entry_id)
    }

    /// Whether an entry that is in the folder `now` can be put where `held`
    /// has it. Nothing goes into the Trash that was not in it.
    fn can_go_into(&self, held: &Held, now: GroupId) -> bool {
        let group = held.group;
        group == now
            || (self.database.group(group).is_some()
                && (held.was_in_trash || !self.is_in_trash(group)))
    }

    /// Makes the entry what `held` says, with these earlier versions. It stays
    /// in its folder if it can't go into that of `held`.
    fn put(&mut self, id: &str, held: &Held, versions: &[Version]) {
        let Some(id) = self.entry_id(id) else {
            return;
        };
        let history = self.history_of(id, versions);
        self.put_files(id, &held.files);
        let Some(entry) = self.database.entry(id) else {
            return;
        };
        let can_move = self.can_go_into(held, entry.parent().id());
        let Some(mut entry) = self.database.entry_mut(id) else {
            return;
        };
        entry.fields.clone_from(&held.written.fields);
        entry.tags.clone_from(&held.written.tags);
        entry.times = held.times.clone();
        held.rest.put_into(&mut entry);
        put_icon(&mut entry, held.rest.icon.as_ref());
        entry.history = Some(history);
        if can_move && entry.move_to(held.group).is_ok() {
            entry.previous_parent_group = held.previous_group;
        }
        history::enforce_limit(&mut entry);
    }

    fn put_files(&mut self, id: EntryId, files: &[EntryFile]) {
        let now = self.held_files(id);
        let Some(mut entry) = self.database.entry_mut(id) else {
            return;
        };
        let is_in = |all: &ByName, file: &EntryFile| {
            let other = all.get(file.name());
            other.is_some_and(|other| other.is_exactly(file))
        };
        let (wanted, held) = (by_name(files), by_name(&now));
        for file in now.iter().filter(|file| !is_in(&wanted, file)) {
            entry.remove_attachment_by_name(file.name());
        }
        for file in files.iter().filter(|file| !is_in(&held, file)) {
            entry.add_attachment(file.name(), file.value());
        }
    }

    /// The versions as the entry keeps them. The vault has a number for each
    /// file, and only an entry can be given one. So a version takes over those
    /// of another state of the entry with the same files, and if there is none,
    /// the entry gets the files for a moment.
    fn history_of(&mut self, id: EntryId, versions: &[Version]) -> History {
        let mut contents = Contents::of(versions.iter().flat_map(|version| &version.files));
        let states = self.look_at(&id.to_string(), &mut contents);
        let (now, mut states) =
            states.map_or_else(Default::default, |(now, versions)| (Some(now), versions));
        // Without its versions, which have secrets too.
        let copy = |entry: &Entry| {
            let mut entry = entry.clone();
            entry.history = None;
            entry
        };
        let entry = self.database.entry(id);
        let entry = entry.map(|entry| copy(&entry));
        let icon = entry.as_ref().and_then(|entry| entry.icon().cloned());
        states.extend(entry.zip(now).map(|(entry, now)| Version {
            entry,
            icon: now.rest.icon,
            files: now.files,
        }));

        let mut oldest_first = Vec::new();
        for version in versions.iter().rev() {
            let is_like_it = |state: &&Version| {
                state.icon == version.icon && are_exactly(&state.files, &version.files)
            };
            let like = states.iter().find(is_like_it).cloned();
            let like = like.or_else(|| {
                self.put_files(id, &version.files);
                let mut entry = self.database.entry_mut(id)?;
                put_icon(&mut entry, version.icon.as_ref());
                let lent = Version {
                    entry: copy(&entry),
                    icon: version.icon.clone(),
                    files: version.files.clone(),
                };
                put_icon(&mut entry, icon.as_ref());
                states.push(lent.clone());
                Some(lent)
            });
            if let Some(like) = like {
                oldest_first.push(version.with_the_numbers_of(like.entry));
            }
        }
        history::history_of(oldest_first)
    }

    /// Makes the entry without the edit the last earlier version of the entry
    /// that is `saved` now.
    fn put_on_top(&mut self, id: &str, edit: &Unsaved, mut saved: Held) {
        let entry = self.entry_id(id).and_then(|id| self.database.entry(id));
        let without = edit.without.as_ref().zip(entry);
        let without = without.map(|(without, entry)| without.version_like(&entry));
        if let Some(without) = &without {
            // Something else can have been the last to change it, with and
            // without the edit in the same second.
            let version = without.time();
            if saved.times.last_modification <= version {
                let after = Some(next_change_time([version]));
                saved.times.last_modification = after.max(saved.times.last_modification);
            }
        }
        let versions: Vec<Version> = without
            .into_iter()
            .chain(edit.earlier().iter().cloned())
            .collect();
        self.put(id, &saved, &versions);
    }

    /// Gives an entry the file does not have the icon of what it has become,
    /// and says whether that is another one. `was` is the one the last try
    /// gave it. If it has another by now, somebody has chosen that one, and it
    /// stays.
    fn change_icon(&mut self, id: &str, was: Option<usize>, icon: Option<usize>) -> bool {
        let Some(id) = self.entry_id(id).filter(|_| was != icon) else {
            return false;
        };
        let is_ours = self
            .database
            .entry(id)
            .is_some_and(|entry| !is_a_picture(entry.icon()) && standard_icon(&entry) == was);
        if is_ours && let Some(mut entry) = self.database.entry_mut(id) {
            match icon {
                Some(number) => entry.set_icon_builtin(number),
                None => entry.set_icon_none(),
            }
        }
        is_ours
    }

    /// The entry as `held` has it, with the icon it has now: no edit changes
    /// the icon of an entry the file has.
    fn opened_as(&self, id: &str, held: &Held) -> OpenedEntry {
        let entry = self.entry_id(id).and_then(|id| self.database.entry(id));
        held.opened(id, entry.and_then(|entry| standard_icon(&entry)))
    }

    /// The icon as this vault has it, with its picture, for one in another
    /// database.
    fn icon_from(&mut self, other: &Database, icon: Option<Icon>) -> Option<Icon> {
        match icon {
            Some(Icon::Custom(picture)) => self
                .database
                .adopt_custom_icon_from(other, picture)
                .map(Icon::Custom),
            icon => icon,
        }
    }

    /// Without a trace: no other copy of the vault has ever seen it.
    fn remove_entry(&mut self, id: &str) {
        if let Some(id) = self.entry_id(id)
            && let Some(entry) = self.database.entry_mut(id)
        {
            entry.remove();
        }
    }
}

/// One that the vault does not have any more is none.
fn put_icon(entry: &mut EntryMut<'_>, icon: Option<&Icon>) {
    match icon {
        Some(Icon::BuiltIn(number)) => entry.set_icon_builtin(*number),
        Some(Icon::Custom(picture)) if entry.set_icon_custom(*picture).is_ok() => {}
        _ => entry.set_icon_none(),
    }
}
