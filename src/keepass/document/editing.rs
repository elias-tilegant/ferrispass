//! An edit that may take more than one try to reach the file.
//!
//! A save goes into the open vault at once and into its file a moment later,
//! and that second step can fail. The person then goes on typing and saves
//! again, or gives up. Meanwhile anything can happen to the entry: it is
//! starred, moved, deleted, or a sync changes it. So the vault keeps such an
//! entry twice, with the edit and without it, see [`unsaved`]:
//!
//! - What an editor counts as changed is compared with the one without.
//! - Every try is an ordinary save on top of what is in the open vault, as
//!   [`VaultDocument::save_edit`] makes it. Only the earlier versions are put
//!   right afterwards: the last one is the entry without the edit. A try the
//!   file never got is none of them, or it would offer an "earlier password"
//!   nobody has ever used anywhere.
//! - Giving up puts the one without the edit in place.
//!
//! An editor knows its edit by a number. If the vault has none of that number
//! any more, that alone does not say that the file has it: a sync can have put
//! something else over it, or another editor has given it up. So the editor
//! looks at what of its own is still there, and the rest is a change once more,
//! see [`VaultDocument::settle_editing`].
//!
//! `save_edit` writes all of an edit or nothing. What comes after it, and
//! giving up, can't fail halfway. So there is no try to take back when another
//! one is refused.

use keepass::db::{EntryId, GroupId, History, Icon};

use super::entry_edit::{FieldQuestion, OpenedEntry};
use super::files::merge_files;
use super::live::Since;
use super::{
    Deleted, EditDone, EditOutcome, EntryDraft, MutationError, OpenSince, VaultDocument,
    find_entry_id, next_change_time,
};
use crate::keepass::history::{archive, enforce_limit};
use crate::keepass::repository::standard_icon;
pub(super) use unsaved::Unsaved;
use unsaved::{Held, Written};

#[cfg(test)]
mod random;
#[cfg(test)]
mod tests;
mod unsaved;

/// An entry while an editor holds it: as the file has it, and as the open
/// vault has it.
#[derive(Debug, Default)]
pub struct Editing {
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

impl Editing {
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

impl VaultDocument {
    /// Opens an entry for an editor. For a new one there is
    /// [`Editing::default`]. An edit that did not reach the file is still one,
    /// also if its editor was closed. One that something else was put over is
    /// none any more: what was typed there is an earlier version now.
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
        })
    }

    /// Notes what became of the last save, once it does not wait for the file
    /// any more. What the vault still has of it is in the file. What it has
    /// not is a change again, whoever has put something else there.
    pub fn settle_editing(&self, editing: &mut Editing) {
        self.assert_nothing_slipped_by();
        let Some(seen) = editing.in_vault.as_ref().filter(|_| editing.is_unsaved) else {
            return;
        };
        let waits = self
            .unsaved
            .get(seen.entry_id())
            .is_some_and(|edit| editing.has_part_in(edit) && !edit.is_gone() && !edit.is_missing);
        if waits {
            return;
        }
        editing.is_unsaved = false;
        // One that was deleted for good is asked about when it is saved.
        let Some(now) = self.open_entry(seen.entry_id()) else {
            editing.is_replaced = true;
            return;
        };
        let left = seen.as_far_as_still_there(&now, editing.in_file.as_ref());
        // What another editor has saved can be the same, and the file does not
        // have that yet.
        let edit = self.unsaved.get(seen.entry_id());
        let in_file = edit.and_then(|edit| edit.without.as_ref()).map(|without| {
            let without = self.opened_as(seen.entry_id(), without);
            seen.as_far_as_still_there(&without, editing.in_file.as_ref())
        });
        let in_file = in_file.unwrap_or_else(|| left.clone());
        editing.is_replaced = in_file != *seen;
        editing.in_file = Some(in_file);
        editing.in_vault = Some(left);
    }

    /// Saves an edit as [`Self::save_edit`] does, or creates the entry if it
    /// is a new one. `folder` is the one the editor shows, and
    /// `opens_a_step` says of a new password that it has to be changed
    /// somewhere else too, see [`Self::has_open_step`].
    ///
    /// The entry has one earlier version more in the end, however many tries
    /// it takes until the file has the edit.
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
            let id = self.make_entry(&folder, mine)?;
            self.note_new_entry(&id, &mine.password, opens_a_step);
            *editing = self.edit_entry(&id).unwrap_or_default();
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
                *editing = self.edit_entry(new_entry).unwrap_or_default();
            }
            return Ok(outcome);
        };

        let seen = seen.as_far_as_still_there(&now, editing.in_file.as_ref());
        // One that something else was put over is still one for an editor
        // that has shown it, and for nobody else.
        let last = self.unsaved.get(&id);
        let last = last.filter(|edit| !edit.is_gone() || edit.was_shown(editing.as_of));
        let is_first_try = last.is_none();
        let next = self.generation.wrapping_add(1);
        let now = self.held(&id).ok_or(MutationError::EntryNotFound)?;
        let mut edit = match last.cloned() {
            Some(mut edit) => {
                if !edit.was_shown(editing.as_of) {
                    edit.leave_the_versions(&now);
                }
                edit.on_top_of = edit.state_without_it(self.generation);
                edit
            }
            None => Unsaved::of(self.generation, now, self.step_of(&id)),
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
        if edit.without.is_none() && self.put_icon(&id, last_icon, mine.standard_icon) {
            done.fields_changed = true;
        }
        // Something else may have made a version of the last try. If nobody
        // wants that try any more, nothing is written, and the version goes
        // all the same.
        if done.wrote() || edit.is_touched {
            let saved = self.held(&id).ok_or(MutationError::EntryNotFound)?;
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
                self.put_back(&id, &edit, without);
                self.unsaved.remove(&id);
                let was_in_file = edit.on_top_of == Some(self.in_file);
                self.refresh_snapshot();
                if was_in_file {
                    self.note_in_file(self.generation);
                }
                done = EditDone {
                    found_in: done.found_in,
                    ..EditDone::default()
                };
            } else {
                match without {
                    _ if is_first_try => {}
                    Some(without) => self.put_on_top(&id, without, &saved),
                    None => self.put_history(&id, edit.left.clone()),
                }
                let with = self.held(&id).ok_or(MutationError::EntryNotFound)?;
                edit.is_tried_again(next, with);
                self.unsaved.insert(id.clone(), edit);
                self.refresh_snapshot();
            }
        }
        *editing = self.edit_entry(&id).unwrap_or_default();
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
    pub fn discard_editing(&mut self, editing: &mut Editing) -> Result<GivenUp, MutationError> {
        self.settle_editing(editing);
        let Some(seen) = &editing.in_vault else {
            return Ok(GivenUp::All);
        };
        let id = seen.entry_id().to_string();
        let edit = self.unsaved.get(&id);
        let edit = edit.filter(|edit| {
            let has_seen_it = editing.has_part_in(edit) && editing.as_of >= edit.generation;
            has_seen_it && (!edit.is_gone() || edit.was_shown(editing.as_of))
        });
        let edit = edit.cloned();
        let Some(now) = self.held(&id) else {
            // Deleted for good. The next save asks about that.
            if let Some(edit) = edit {
                self.unsaved.remove(&id);
                self.put_step(&id, edit.step);
            }
            *editing = Editing {
                in_vault: editing.in_file.clone(),
                in_file: editing.in_file.take(),
                ..Editing::default()
            };
            return Ok(GivenUp::All);
        };
        let Some(mut edit) = edit else {
            *editing = self.edit_entry(&id).unwrap_or_default();
            return Ok(GivenUp::All);
        };
        if !edit.was_shown(editing.as_of) {
            edit.leave_the_versions(&now);
        }
        let on_top_of = edit.state_without_it(self.generation);
        let is_new = edit.without.is_none();
        let mut given_up = GivenUp::All;
        match &edit.without {
            None if edit.is_touched => {
                self.delete_entry(&id)?;
                self.put_history(&id, edit.left.clone());
            }
            None => self.remove_entry(&id),
            Some(without) if self.can_go_into(without, now.group) => {
                self.put_back(&id, &edit, without);
            }
            Some(without) => {
                // The move stays, and the version before it with it.
                let mut stays = Held {
                    group: now.group,
                    previous_group: now.previous_group,
                    ..without.clone()
                };
                stays.times.location_changed = now.times.location_changed;
                self.put_on_top(&id, without, &stays);
                given_up = GivenUp::ButTheFolder;
            }
        }
        self.put_step(&id, edit.step.clone());
        self.unsaved.remove(&id);
        if given_up == GivenUp::ButTheFolder
            && let Some(with) = self.held(&id)
        {
            edit.on_top_of = None;
            edit.is_tried_again(self.generation.wrapping_add(1), with);
            self.unsaved.insert(id.clone(), edit);
        }
        self.refresh_snapshot();
        // If its folder has gone, something has changed since, and there is no
        // such state.
        if on_top_of == Some(self.in_file) {
            self.note_in_file(self.generation);
        }
        // Of a new one there is nothing left to edit, not even in the Trash.
        let left = self.edit_entry(&id).filter(|_| !is_new);
        *editing = left.unwrap_or_default();
        Ok(given_up)
    }

    /// Whether the vault is in its file, with everything in it.
    pub fn is_in_file(&self) -> bool {
        self.generation == self.in_file
    }

    /// The file has the vault as it was at `generation`.
    pub(crate) fn note_in_file(&mut self, generation: u64) {
        self.in_file = self.in_file.max(generation);
        let in_file = self.in_file;
        self.unsaved.retain(|_, edit| edit.generation > in_file);
    }

    /// Ends every change: whatever has happened to an entry with an unsaved
    /// edit happens to it without the edit as well, and an open step goes with
    /// its password.
    pub(super) fn follow_the_entries(&mut self) {
        let is_replaced = self.database.since() == Since::Replaced;
        let mut unsaved = std::mem::take(&mut self.unsaved);
        for (id, edit) in &mut unsaved {
            edit.follow(self.held(id), is_replaced, self);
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
        let next = self.generation.wrapping_add(1);
        if let Some(saved) = self.held(id) {
            let edit = Unsaved::new(self.generation, saved);
            self.unsaved.insert(id.to_string(), edit);
        }
        let step = opens_a_step.then(|| OpenSince::new(next, password));
        self.put_step(id, step);
        self.refresh_snapshot();
    }

    fn held(&self, id: &str) -> Option<Held> {
        let id = self.entry_id(id)?;
        let entry = self.database.entry(id)?;
        let group = entry.parent().id();
        Some(Held {
            written: Written::of(&entry),
            files: self.held_files(id),
            times: entry.times.clone(),
            history: entry.history.clone(),
            group,
            was_in_trash: self.is_in_trash(group),
            previous_group: entry.previous_parent_group,
        })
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

    /// Makes the entry what `held` says. It stays in its folder if it can't go
    /// into that of `held`.
    fn put(&mut self, id: &str, held: &Held) {
        let (Some(id), Some(now)) = (self.entry_id(id), self.held(id)) else {
            return;
        };
        let can_move = self.can_go_into(held, now.group);
        let files = merge_files(&now.files, &held.files, &now.files);
        let Some(mut entry) = self.database.entry_mut(id) else {
            return;
        };
        for name in &files.removed {
            entry.remove_attachment_by_name(name);
        }
        for file in &files.added {
            entry.add_attachment(file.name(), file.value());
        }
        entry.fields.clone_from(&held.written.fields);
        entry.tags.clone_from(&held.written.tags);
        entry.times = held.times.clone();
        entry.history.clone_from(&held.history);
        if can_move && entry.move_to(held.group).is_ok() {
            entry.previous_parent_group = held.previous_group;
        }
    }

    /// Makes the entry what it is `without` the edit. It has as many earlier
    /// versions as the file then, also if the vault would keep fewer, unless
    /// something else has added one.
    fn put_back(&mut self, id: &str, edit: &Unsaved, without: &Held) {
        self.put(id, without);
        let entry = self.entry_id(id).filter(|_| edit.has_added_versions);
        if let Some(mut entry) = entry.and_then(|id| self.database.entry_mut(id)) {
            enforce_limit(&mut entry);
        }
    }

    /// Makes `without` the last earlier version of the entry that is `saved`
    /// now.
    fn put_on_top(&mut self, id: &str, without: &Held, saved: &Held) {
        self.put(
            id,
            &Held {
                group: saved.group,
                previous_group: saved.previous_group,
                ..without.clone()
            },
        );
        let Some(entry_id) = self.entry_id(id) else {
            return;
        };
        if let Some(mut entry) = self.database.entry_mut(entry_id) {
            archive(&mut entry);
        }
        let entry = self.database.entry(entry_id);
        let mut saved = Held {
            history: entry.and_then(|entry| entry.history.clone()),
            ..saved.clone()
        };
        // Something else can have been the last to change it, with and without
        // the edit in the same second.
        let version = without.times.last_modification;
        if saved.times.last_modification <= version {
            saved.times.last_modification = Some(next_change_time(version));
        }
        self.put(id, &saved);
    }

    /// Gives an entry the file does not have the icon of what it has become,
    /// and says whether that is another one. `was` is the one the last try
    /// gave it. If it has another by now, somebody has chosen that one, and it
    /// stays.
    fn put_icon(&mut self, id: &str, was: Option<usize>, icon: Option<usize>) -> bool {
        let Some(id) = self.entry_id(id).filter(|_| was != icon) else {
            return false;
        };
        let is_ours = self.database.entry(id).is_some_and(|entry| {
            let has_a_picture = matches!(entry.icon(), Some(Icon::Custom(_)));
            !has_a_picture && standard_icon(&entry) == was
        });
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

    fn put_history(&mut self, id: &str, history: Option<History>) {
        if let Some(id) = self.entry_id(id)
            && let Some(mut entry) = self.database.entry_mut(id)
        {
            entry.history = history;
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
