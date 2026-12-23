//! An edit that may take more than one try to reach the file.
//!
//! A save goes into the open vault at once and into its file a moment later,
//! and that second step can fail. The person then goes on typing and saves
//! again, or gives up. For both it matters what the file has, and not what the
//! open vault has by then:
//!
//! - What an editor counts as changed is compared with the file.
//! - The next try replaces the one that failed. Written on top of it, the file
//!   would get a version that never was in it, and with that an "earlier
//!   password" nobody has ever used anywhere.
//! - Giving up puts back what the file has.
//!
//! [`Editing`] keeps the entry for this. What is written, and when there is a
//! question instead, is still decided by [`VaultDocument::save_edit`].

use keepass::db::{Entry, EntryId, GroupId};

use super::entry_edit::{FieldQuestion, OpenedEntry};
use super::{
    Deleted, EditDone, EditOutcome, EntryDraft, MutationError, VaultDocument, find_entry_id,
};

#[cfg(test)]
mod tests;

/// An entry while an editor holds it: as the file has it, and as the open
/// vault has it.
#[derive(Debug, Default)]
pub struct Editing {
    /// `None` for a new entry until it is in the file.
    in_file: Option<OpenedEntry>,
    /// The entry as this editor last saw it in the open vault, which the next
    /// save is compared with. `None` for a new entry nobody saved yet.
    in_vault: Option<OpenedEntry>,
    unsaved: Option<Unsaved>,
}

/// What the last save of an editor did to the open vault, for as long as it is
/// not in the file.
struct Unsaved {
    /// The entry before that save, as an editor sees it and as it is. `None`
    /// if the save made the entry.
    before: Option<(OpenedEntry, HeldEntry)>,
    after: HeldEntry,
    /// The state of the vault with that save in it.
    generation: u64,
    /// See [`VaultDocument::replaced`].
    replaced: u64,
    /// Nothing else was waiting for the file at that time.
    only_change: bool,
}

/// It holds a whole entry, so it says nothing about it.
impl std::fmt::Debug for Unsaved {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Unsaved")
            .field("is_new", &self.before.is_none())
            .field("only_change", &self.only_change)
            .finish_non_exhaustive()
    }
}

/// An entry with its earlier versions and the folder it is in. Its protected
/// values are wiped when it is dropped, as those of the open vault are.
#[derive(Clone, PartialEq, Eq)]
struct HeldEntry {
    entry: Box<Entry>,
    group: GroupId,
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
        self.unsaved.is_some()
    }

    /// The person answered a question, see [`OpenedEntry::answered`]. The
    /// other value is the one in the file, whatever the answer was.
    pub fn answered(&mut self, question: &FieldQuestion, took_other: bool) {
        if let Some(in_vault) = &mut self.in_vault {
            in_vault.answered(question, took_other);
        }
        if let Some(in_file) = &mut self.in_file {
            in_file.answered(question, true);
        }
    }
}

impl VaultDocument {
    /// Opens an entry for an editor. For a new one there is
    /// [`Editing::default`].
    pub fn edit_entry(&self, entry_id: &str) -> Option<Editing> {
        let opened = self.open_entry(entry_id)?;
        Some(Editing {
            in_file: Some(opened.clone()),
            in_vault: Some(opened),
            unsaved: None,
        })
    }

    /// Notes that the last save has reached the file, if it has.
    pub fn settle_editing(&self, editing: &mut Editing) {
        let written = |last: &mut Unsaved| last.generation <= self.in_file;
        if editing.unsaved.take_if(written).is_some() {
            editing.in_file.clone_from(&editing.in_vault);
        }
    }

    /// Saves an edit as [`Self::save_edit`] does, or creates the entry if it
    /// is a new one. `folder` is the one the editor shows.
    ///
    /// A save that did not reach the file is taken back first, so the entry
    /// has one earlier version more in the end, however many tries it takes.
    /// That is done only while the entry is as that save left it. If something
    /// else changed it since, this is an ordinary save on top.
    pub fn save_editing(
        &mut self,
        editing: &mut Editing,
        mine: &EntryDraft,
        folder: &str,
        bring_back: Option<Deleted>,
    ) -> Result<EditOutcome, MutationError> {
        self.settle_editing(editing);
        let Some(in_vault) = editing.in_vault.clone() else {
            return self.save_new_entry(editing, mine, folder);
        };
        let last = editing
            .unsaved
            .take_if(|last| self.can_take_back(&in_vault, last));
        let id = in_vault.entry_id().to_string();
        let only_change = match &last {
            Some(last) => self.take_back(&id, last)?,
            None => self.is_in_file(),
        };
        let base = match &last {
            Some(Unsaved {
                before: Some((before, _)),
                ..
            }) => before,
            _ => &in_vault,
        };
        let now = self.open_entry(&id).zip(self.held_entry(&id));

        let outcome = self.save_edit(base, mine, Some(folder), bring_back);
        let Ok(EditOutcome::Done(done)) = &outcome else {
            if let Some(last) = last {
                self.put_entry(&id, &last.after)?;
                self.refresh_snapshot();
                editing.unsaved = Some(Unsaved {
                    generation: self.generation,
                    only_change,
                    ..last
                });
            }
            return outcome;
        };
        if let Some(new_entry) = &done.new_entry {
            editing.in_file = None;
            self.note_unsaved(editing, new_entry, None, only_change);
            return outcome;
        }
        if last.as_ref().is_some_and(|last| last.before.is_none()) {
            // What the entry was before is a try that failed.
            if let Some(entry) = self.entry_id(&id)
                && let Some(mut entry) = self.database.entry_mut(entry)
            {
                entry.history = None;
            }
            self.refresh_snapshot();
            self.note_unsaved(editing, &id, None, only_change);
            return outcome;
        }
        if let (Some(in_file), Some((now, _))) = (&mut editing.in_file, &now) {
            in_file.follow(base, now);
        }
        if done.wrote() {
            self.note_unsaved(editing, &id, now, only_change);
        } else {
            editing.in_vault = self.open_entry(&id);
        }
        outcome
    }

    fn save_new_entry(
        &mut self,
        editing: &mut Editing,
        mine: &EntryDraft,
        folder: &str,
    ) -> Result<EditOutcome, MutationError> {
        let only_change = self.is_in_file();
        let folder = self.folder_outside_trash(folder)?.to_string();
        let id = self.create_entry(&folder, mine)?;
        self.note_unsaved(editing, &id, None, only_change);
        Ok(EditOutcome::Done(EditDone {
            fields_changed: true,
            moved_to: Some(folder),
            new_entry: Some(id),
            ..EditDone::default()
        }))
    }

    /// Gives up what this editor saved and the file does not have, and leaves
    /// the entry as the file has it. Does nothing if the file has it all.
    ///
    /// If something else changed the entry since, that stays, and only the
    /// values this editor wrote are written back.
    pub fn discard_editing(&mut self, editing: &mut Editing) -> Result<(), MutationError> {
        self.settle_editing(editing);
        let Some(last) = editing.unsaved.take() else {
            return Ok(());
        };
        let Some(in_vault) = editing.in_vault.take() else {
            return Ok(());
        };
        let id = &in_vault.entry_id().to_string();
        let taken_back = self.can_take_back(&in_vault, &last);
        let only_change = taken_back && self.take_back(id, &last)?;
        match (last.before, &mut editing.in_file) {
            (None, _) if taken_back => {
                if let Some(entry) = self.entry_id(id)
                    && let Some(entry) = self.database.entry_mut(entry)
                {
                    entry.remove();
                    self.replaced = self.replaced.wrapping_add(1);
                }
                self.refresh_snapshot();
                if only_change {
                    self.in_file = self.generation;
                }
            }
            (_, None) => {
                if self.held_entry(id).is_some() {
                    self.delete_entry(id)?;
                }
            }
            (before, Some(in_file)) => {
                let seen = match before {
                    Some((before, _)) if taken_back => before,
                    _ => in_vault,
                };
                if let Some(now) = self.open_entry(id) {
                    in_file.follow(&seen, &now);
                }
                let folder = in_file.group_id();
                let folder = self.folder_outside_trash(folder).is_ok().then_some(folder);
                self.save_edit(&seen, in_file.fields(), folder, None)?;
                editing.in_vault = self.open_entry(id);
            }
        }
        Ok(())
    }

    /// Whether the vault is in its file, with everything in it.
    pub fn is_in_file(&self) -> bool {
        self.generation == self.in_file
    }

    /// The file has the vault as it was at `generation`.
    pub(crate) fn note_in_file(&mut self, generation: u64) {
        self.in_file = self.in_file.max(generation);
    }

    fn note_unsaved(
        &self,
        editing: &mut Editing,
        entry_id: &str,
        before: Option<(OpenedEntry, HeldEntry)>,
        only_change: bool,
    ) {
        editing.in_vault = self.open_entry(entry_id);
        editing.unsaved = self.held_entry(entry_id).map(|after| Unsaved {
            before,
            after,
            generation: self.generation,
            replaced: self.replaced,
            only_change,
        });
    }

    fn can_take_back(&self, in_vault: &OpenedEntry, last: &Unsaved) -> bool {
        self.replaced == last.replaced
            && self.held_entry(in_vault.entry_id()).as_ref() == Some(&last.after)
    }

    /// Puts the entry back as it was before `last`. One that did not exist
    /// stays, for the caller to write over or remove. Says whether the file
    /// lacks nothing else.
    fn take_back(&mut self, entry_id: &str, last: &Unsaved) -> Result<bool, MutationError> {
        let only_change = last.only_change && self.generation == last.generation;
        if let Some((_, before)) = &last.before {
            self.put_entry(entry_id, before)?;
            self.refresh_snapshot();
            if only_change {
                self.in_file = self.generation;
            }
        }
        Ok(only_change)
    }

    fn held_entry(&self, entry_id: &str) -> Option<HeldEntry> {
        let entry = self.database.entry(self.entry_id(entry_id)?)?;
        Some(HeldEntry {
            entry: Box::new(Entry::clone(&entry)),
            group: entry.parent().id(),
        })
    }

    fn entry_id(&self, entry_id: &str) -> Option<EntryId> {
        find_entry_id(&self.database, entry_id)
    }

    fn put_entry(&mut self, entry_id: &str, held: &HeldEntry) -> Result<(), MutationError> {
        let id = self
            .entry_id(entry_id)
            .ok_or(MutationError::EntryNotFound)?;
        let entry = self.database.entry_mut(id);
        let mut entry = entry.ok_or(MutationError::EntryNotFound)?;
        entry
            .move_to(held.group)
            .map_err(|_| MutationError::GroupNotFound)?;
        *entry = Entry::clone(&held.entry);
        Ok(())
    }
}
