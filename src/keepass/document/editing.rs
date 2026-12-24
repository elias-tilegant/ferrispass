//! An edit that may take more than one try to reach the file.
//!
//! A save goes into the open vault at once and into its file a moment later,
//! and that second step can fail. The person then goes on typing and saves
//! again, or gives up. Meanwhile anything can happen to the entry: it is
//! starred, moved, deleted, or a sync changes it. So the vault remembers of
//! such an entry what it would be without the edit, see [`Unsaved`]:
//!
//! - What an editor counts as changed is compared with that.
//! - Every try is an ordinary save on top of what is in the open vault, as
//!   [`VaultDocument::save_edit`] makes it. Only the earlier versions are put
//!   right afterwards: the last one is the entry without the edit. A try the
//!   file never got is none of them, or it would offer an "earlier password"
//!   nobody has ever used anywhere.
//! - Giving up takes out what the tries changed and leaves everything else.
//!
//! `save_edit` writes all of an edit or nothing. What comes after it, and
//! giving up, can't fail halfway. So there is no try to take back when another
//! one is refused.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDateTime;
use keepass::db::{Entry, EntryId, GroupId, History, Icon, Times, Value};

use super::entry_edit::{FieldQuestion, OpenedEntry, draft_of, merge_tags};
use super::files::merge_files;
use super::{
    Deleted, EditDone, EditOutcome, EntryDraft, EntryField, EntryFile, MutationError, OpenSince,
    VaultDocument, find_entry_id,
};
use crate::keepass::repository::standard_icon;

#[cfg(test)]
mod random;
#[cfg(test)]
mod tests;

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
    is_unsaved: bool,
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

    /// The open step of the entry once it has `password`, which opens the step
    /// `new` if it is another one than before. `now` is the step it has in the
    /// open vault, and `in_file` the one it has without the edit.
    fn next_step(
        &self,
        password: &str,
        now: Option<OpenSince>,
        in_file: Option<OpenSince>,
        new: Option<OpenSince>,
    ) -> Option<OpenSince> {
        let has_it = |entry: &Option<OpenedEntry>| {
            entry.as_ref().map_or("", |it| &it.fields().password) == password
        };
        if has_it(&self.in_vault) {
            now
        } else if has_it(&self.in_file) {
            in_file
        } else {
            new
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

/// An entry with an edit that is in the open vault and not in the file. It
/// goes with the document when the vault locks.
pub(super) struct Unsaved {
    /// What the entry would be by now if nobody had made the edit. `None` if
    /// the edit made the entry.
    without: Option<Held>,
    /// The entry as the last try left it.
    after: Held,
    /// The state of the vault with that try in it.
    pub(super) generation: u64,
    /// Nothing else is waiting for the file.
    only_change: bool,
    /// The open step the entry has without the edit.
    pub(super) step: Option<OpenSince>,
}

/// What an editor can change about an entry, and what comes with that. The
/// protected values are wiped when it is dropped, as those of the open vault
/// are.
#[derive(Clone, PartialEq, Eq)]
struct Held {
    written: Written,
    files: Vec<EntryFile>,
    times: Times,
    /// The earlier versions.
    history: Option<History>,
    group: GroupId,
    was_in_trash: bool,
    previous_group: Option<GroupId>,
}

/// The part of it that an earlier version shows as well.
#[derive(Clone, PartialEq, Eq)]
struct Written {
    fields: HashMap<String, Value<String>>,
    tags: Vec<String>,
    expiry: (Option<bool>, Option<NaiveDateTime>),
}

/// What is known about an entry before an editor saves it once more.
struct Before {
    /// `None` for an entry the file does not have.
    without: Option<Held>,
    only_change: bool,
    step: Option<OpenSince>,
}

/// `now` as it would be if nobody had turned `before` into `after`. What was
/// changed after that stays.
fn take_out<T: PartialEq + Clone>(before: &T, after: &T, now: &T) -> T {
    if now == after { before } else { now }.clone()
}

/// The same for a field. Its text and whether it is protected are two things:
/// a field that was protected elsewhere still has the text of the edit.
fn take_out_of_field(
    before: Option<&Value<String>>,
    after: Option<&Value<String>>,
    now: Option<&Value<String>>,
) -> Option<Value<String>> {
    let text = |value: Option<&Value<String>>| value.map(|value| value.get().clone());
    if text(now) != text(after) {
        return now.cloned();
    }
    let before = before?;
    let is_protected = |value: Option<&Value<String>>| value.map(Value::is_protected);
    if is_protected(now) == is_protected(after) {
        return Some(before.clone());
    }
    let protect = is_protected(now).unwrap_or_default();
    let text = before.get().clone();
    Some(if protect {
        Value::protected(text)
    } else {
        Value::unprotected(text)
    })
}

impl Written {
    fn of(entry: &Entry) -> Self {
        Self {
            fields: entry.fields.clone(),
            tags: entry.tags.clone(),
            expiry: (entry.times.expires, entry.times.expiry),
        }
    }

    /// See [`take_out`].
    fn take_out(before: &Self, after: &Self, now: &Self) -> Self {
        let keys: BTreeSet<&String> = [before, after, now]
            .iter()
            .flat_map(|written| written.fields.keys())
            .collect();
        let fields = keys.into_iter().filter_map(|key| {
            let [before, after, now] = [before, after, now].map(|it| it.fields.get(key));
            Some((key.clone(), take_out_of_field(before, after, now)?))
        });
        Self {
            fields: fields.collect(),
            tags: merge_tags(&after.tags, &before.tags, &now.tags)
                .unwrap_or_else(|| now.tags.clone()),
            expiry: take_out(&before.expiry, &after.expiry, &now.expiry),
        }
    }
}

/// A folder, whether it is in the Trash, and the folder an entry was in before
/// it was deleted.
type Place = (GroupId, bool, Option<GroupId>);

impl Held {
    /// Whether `version` was made of this one.
    fn is_version(&self, version: &Entry) -> bool {
        is_of(version, self.times.last_modification, &self.written)
    }

    fn place(&self) -> Place {
        (self.group, self.was_in_trash, self.previous_group)
    }

    /// Whether the two differ in nothing but their times and versions.
    fn is_same_as(&self, other: &Self) -> bool {
        self.place() == other.place() && self.written == other.written && self.files == other.files
    }

    fn opened(&self, entry_id: &str) -> OpenedEntry {
        let Written {
            fields,
            tags,
            expiry: (expires, expiry),
        } = &self.written;
        let expires = expires.unwrap_or(false).then_some(*expiry).flatten();
        let draft = EntryDraft {
            files: self.files.clone(),
            ..draft_of(fields, tags, expires)
        };
        OpenedEntry::new(entry_id, self.group, self.was_in_trash, draft)
    }
}

impl Unsaved {
    /// Where the entry is without the edit: its folder, whether that is in the
    /// Trash, and the folder it goes back to from there. `bin` is the Trash.
    fn place_without(&self, before: &Held, now: &Held, bin: Option<GroupId>) -> Place {
        let after = &self.after;
        if after.place() == before.place() {
            return now.place();
        }
        // It was deleted where the edit had put it. That says nothing about an
        // entry the edit had taken out of the Trash: it is where it was.
        // Only deleting writes down where it came from. Moving it into a
        // folder that lies in the Trash leaves what was written there before.
        let is_in_bin = Some(now.group) == bin;
        let names_it = |held: &Held| held.previous_group == Some(after.group);
        let was_deleted = now.was_in_trash && names_it(now) && (is_in_bin || !names_it(after));
        let is_back = was_deleted && before.was_in_trash && is_in_bin;
        if now.group == after.group || is_back {
            return before.place();
        }
        // It has left the Trash for the folder the edit had put it into before
        // it was deleted.
        if after.was_in_trash
            && !now.was_in_trash
            && after.previous_group == Some(now.group)
            && let Some(folder) = before.previous_group
        {
            return (folder, false, None);
        }
        let came_from = if was_deleted && !before.was_in_trash {
            Some(before.group)
        } else if was_deleted {
            before.previous_group
        } else {
            // The edit clears it when it takes an entry out of the Trash.
            take_out(
                &before.previous_group,
                &after.previous_group,
                &now.previous_group,
            )
        };
        (now.group, now.was_in_trash, came_from)
    }

    /// The entry without the edit, when it is `now` with it.
    fn take_out(&self, before: &Held, now: &Held, bin: Option<GroupId>) -> Held {
        let after = &self.after;
        let written = Written::take_out(&before.written, &after.written, &now.written);
        let mut files = now.files.clone();
        merge_files(&after.files, &before.files, &now.files).apply_to(&mut files);
        let mut times = now.times.clone();
        (times.expires, times.expiry) = written.expiry;
        let (group, was_in_trash, previous_group) = self.place_without(before, now, bin);
        let clean = Held {
            files,
            times,
            written,
            history: after.history.clone(),
            group,
            was_in_trash,
            previous_group,
        };
        // If nothing else has changed it, it is the one from before with its
        // times. That one is no earlier version of itself.
        if clean.is_same_as(before) {
            before.clone()
        } else {
            clean
        }
    }

    /// The vault has another database, or lost files that only an earlier
    /// version had. The earlier versions kept here point into the old one, so
    /// they are taken anew from the entry as it is `now`. `was` is how it was
    /// just before, with a version for each thing that happened since the
    /// edit. Those have the edit in them and are left out.
    fn versions_from(&mut self, was: &Held, now: &Held) {
        let earlier = keep_versions(now.history.as_ref(), |version| {
            let since_the_edit =
                has_version(&was.history, version) && !has_version(&self.after.history, version);
            !since_the_edit && !was.is_version(version)
        });
        if let Some(before) = &mut self.without {
            let history = keep_versions(earlier.as_ref(), |version| !before.is_version(version));
            before.history = history;
        }
        self.after.history = earlier;
    }

    /// The entry was deleted for good, and a merge has brought it back as
    /// `now` from a copy that has never seen the edit.
    fn is_gone_from(&mut self, now: &Held) {
        self.after.history.clone_from(&now.history);
        self.without = Some(now.clone());
    }
}

fn has_version(history: &Option<History>, version: &Entry) -> bool {
    let mut versions = history.iter().flat_map(|history| history.get_entries());
    versions.any(|it| is_of(version, it.times.last_modification, &Written::of(it)))
}

/// Whether `version` is the state of an entry that had `written` since
/// `modified`. A merge that somebody had to decide may have dated it back to
/// the beginning of time, so that it loses.
fn is_of(version: &Entry, modified: Option<NaiveDateTime>, written: &Written) -> bool {
    let time = version.times.last_modification;
    (time == modified || time == Some(Times::epoch())) && Written::of(version) == *written
}

/// Takes out of `seen`, or puts back into it, what the last try has added or
/// removed and something else has undone.
fn overwritten<T: Clone>(
    seen: &mut Vec<T>,
    now: &[T],
    in_file: &[T],
    is_same: impl Fn(&T, &T) -> bool,
) {
    let has = |list: &[T], it: &T| list.iter().any(|other| is_same(other, it));
    seen.retain(|it| has(now, it) || has(in_file, it));
    let back = in_file.iter().filter(|it| has(now, it) && !has(seen, it));
    let back: Vec<T> = back.cloned().collect();
    seen.extend(back);
}

fn keep_versions(history: Option<&History>, keep: impl Fn(&Entry) -> bool) -> Option<History> {
    let mut kept = History::default();
    // Each is added in front of the others.
    for version in history?.get_entries().iter().rev() {
        if keep(version) {
            kept.add_entry(version.clone());
        }
    }
    Some(kept)
}

impl VaultDocument {
    /// Opens an entry for an editor. For a new one there is
    /// [`Editing::default`]. An edit that did not reach the file is still one,
    /// also if its editor was closed.
    pub fn edit_entry(&self, entry_id: &str) -> Option<Editing> {
        let opened = self.open_entry(entry_id)?;
        let is_unsaved = self.unsaved.contains_key(entry_id);
        let in_file = if is_unsaved {
            let before = self.before_the_edit(entry_id, &self.held(entry_id)?);
            before.without.map(|entry| self.opened_as(entry_id, &entry))
        } else {
            Some(opened.clone())
        };
        Some(Editing {
            in_file,
            in_vault: Some(opened),
            is_unsaved,
        })
    }

    /// Notes that the last save has reached the file, if it has.
    pub fn settle_editing(&self, editing: &mut Editing) {
        let Some(in_vault) = &editing.in_vault else {
            return;
        };
        if editing.is_unsaved && !self.unsaved.contains_key(in_vault.entry_id()) {
            editing.is_unsaved = false;
            editing.in_file.clone_from(&editing.in_vault);
        }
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
        let only_change = self.is_in_file();
        let Some(seen) = &editing.in_vault else {
            let folder = self.folder_outside_trash(folder)?.to_string();
            let id = self.create_entry(&folder, mine)?;
            let new = opens_a_step.then(|| self.now_open(&mine.password));
            self.put_step(&id, editing.next_step(&mine.password, None, None, new));
            self.note_new_entry(editing, &id, only_change);
            return Ok(EditOutcome::Done(EditDone {
                fields_changed: true,
                moved_to: Some(folder),
                new_entry: Some(id),
                ..EditDone::default()
            }));
        };
        let id = seen.entry_id().to_string();
        let Some(now) = self.held(&id) else {
            let outcome = self.save_edit(seen, mine, Some(folder), bring_back)?;
            if let EditOutcome::Done(EditDone {
                new_entry: Some(new_entry),
                ..
            }) = &outcome
            {
                // The step of the one that was deleted is that of this one.
                let open = |step: OpenSince| self.now_open(&step.password);
                let now = self.step_of(&id);
                let in_file = match self.unsaved.get(&id) {
                    Some(gone) => gone.step.clone(),
                    None => now.clone(),
                };
                let new = opens_a_step.then(|| self.now_open(&mine.password));
                let (now, in_file) = (now.map(open), in_file.map(open));
                let step = editing.next_step(&mine.password, now, in_file, new);
                self.unsaved.remove(&id);
                self.put_step(&id, None);
                self.put_step(new_entry, step);
                self.note_new_entry(editing, new_entry, only_change);
            }
            return Ok(outcome);
        };

        let before = self.before_the_edit(&id, &now);
        let last_try = self.unsaved.get(&id);
        let is_first_try = last_try.is_none();
        let was_touched = last_try.is_some_and(|edit| edit.after != now);
        let compared_with = self.compared_with(editing, seen, &now);
        let last_icon = seen.fields().standard_icon;
        if is_first_try {
            // From here on nothing is thrown away that the entry needs to be
            // as it was.
            let edit = self.an_unsaved_edit(&before, now);
            self.unsaved.insert(id.clone(), edit);
        }
        let outcome = self.save_edit(&compared_with, mine, Some(folder), bring_back);
        let done = match &outcome {
            Ok(EditOutcome::Done(done)) => done,
            _ => {
                if is_first_try {
                    self.unsaved.remove(&id);
                }
                return outcome;
            }
        };
        let is_new = before.without.is_none();
        let has_another_icon = is_new && self.put_icon(&id, last_icon, mine.standard_icon);
        let was_written = done.wrote() || has_another_icon;
        let mut done = EditDone {
            found_in: done.found_in.clone(),
            ..EditDone::default()
        };
        // A sync may have made a version of the last try. If nobody wants that
        // try any more, nothing is written, and the version goes all the same.
        if was_written || was_touched {
            let saved = self.held(&id).ok_or(MutationError::EntryNotFound)?;
            match &before.without {
                Some(without) if without.is_same_as(&saved) => {
                    // Typed back to what the file has.
                    self.put(&id, without);
                    self.unsaved.remove(&id);
                    self.refresh_snapshot();
                    if before.only_change {
                        self.note_in_file(self.generation);
                    }
                }
                _ => {
                    let saved = if is_first_try {
                        saved
                    } else {
                        self.put_on_top(&id, before.without.as_ref(), saved)
                    };
                    let edit = self.an_unsaved_edit(&before, saved);
                    self.unsaved.insert(id.clone(), edit);
                    if let Ok(EditOutcome::Done(all)) = outcome {
                        done = all;
                    }
                }
            }
        } else if is_first_try {
            self.unsaved.remove(&id);
        }
        let new = opens_a_step.then(|| self.now_open(&mine.password));
        let step = editing.next_step(&mine.password, self.step_of(&id), before.step, new);
        self.put_step(&id, step);
        editing.in_file = before.without.map(|entry| self.opened_as(&id, &entry));
        editing.in_vault = self.open_entry(&id);
        editing.is_unsaved = self.unsaved.contains_key(&id);
        Ok(EditOutcome::Done(done))
    }

    /// Gives up what this editor saved and the file does not have. What
    /// something else changed about the entry stays, and the rest is as the
    /// file has it afterwards. Does nothing to the vault if the file has it
    /// all.
    ///
    /// A new entry goes away, or into the Trash if something else changed it.
    pub fn discard_editing(&mut self, editing: &mut Editing) -> Result<GivenUp, MutationError> {
        self.settle_editing(editing);
        let Some(seen) = &editing.in_vault else {
            return Ok(GivenUp::All);
        };
        let id = seen.entry_id().to_string();
        let Some(now) = self.held(&id) else {
            // Deleted for good. The next save asks about that.
            self.unsaved.remove(&id);
            editing.is_unsaved = false;
            editing.in_vault.clone_from(&editing.in_file);
            return Ok(GivenUp::All);
        };
        let mut given_up = GivenUp::All;
        if let Some(edit) = self.unsaved.get(&id) {
            let is_untouched = edit.after == now;
            let before = self.before_the_edit(&id, &now);
            if let Some(without) = &before.without {
                let mut without = without.clone();
                if !self.can_go_into(&without, now.group) {
                    // The move stays, and the version before it with it.
                    given_up = GivenUp::ButTheFolder;
                    without.history = edit.after.history.clone();
                    without.times.location_changed = now.times.location_changed;
                }
                self.put(&id, &without);
            } else if is_untouched {
                self.remove_entry(&id);
            } else {
                self.delete_entry(&id)?;
                self.put_history(&id, None);
            }
            self.unsaved.remove(&id);
            self.refresh_snapshot();
            if before.only_change && given_up == GivenUp::All {
                self.note_in_file(self.generation);
            }
            self.put_step(&id, before.step.clone());
            if given_up == GivenUp::ButTheFolder
                && let Some(stays) = self.held(&id)
            {
                let edit = self.an_unsaved_edit(&before, stays);
                self.unsaved.insert(id.clone(), edit);
            }
            let is_new = before.without.is_none();
            editing.in_file = before.without.map(|entry| self.opened_as(&id, &entry));
            editing.in_vault = self.open_entry(&id).filter(|_| !is_new);
        } else {
            editing.in_vault = self.open_entry(&id);
            editing.in_file.clone_from(&editing.in_vault);
        }
        editing.is_unsaved = self.unsaved.contains_key(&id);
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

    fn note_new_entry(&mut self, editing: &mut Editing, id: &str, only_change: bool) {
        let before = Before {
            without: None,
            only_change,
            step: None,
        };
        // It has no earlier version, whatever its first one was made from.
        self.put_history(id, None);
        if let Some(saved) = self.held(id) {
            let edit = self.an_unsaved_edit(&before, saved);
            self.unsaved.insert(id.to_string(), edit);
        }
        editing.in_file = None;
        editing.in_vault = self.open_entry(id);
        editing.is_unsaved = true;
    }

    fn an_unsaved_edit(&self, before: &Before, after: Held) -> Unsaved {
        Unsaved {
            without: before.without.clone(),
            after,
            generation: self.generation,
            only_change: before.only_change,
            step: before.step.clone(),
        }
    }

    /// `now` is the entry as the vault has it.
    fn before_the_edit(&self, id: &str, now: &Held) -> Before {
        let Some(edit) = self.unsaved.get(id) else {
            return Before {
                without: Some(now.clone()),
                only_change: self.is_in_file(),
                step: self.step_of(id),
            };
        };
        let bin = self.database.recycle_bin().map(|bin| bin.id());
        let without = edit.without.as_ref();
        Before {
            without: without.map(|before| edit.take_out(before, now, bin)),
            only_change: edit.only_change && self.generation == edit.generation,
            step: edit.step.clone(),
        }
    }

    /// The entry to compare the next try with: as the editor saw it last, with
    /// the last try in it. Where something else has overwritten a value of
    /// that try since, typing it again would be no change, and it would be
    /// lost without a word. There it is the value from the file.
    fn compared_with(&self, editing: &Editing, seen: &OpenedEntry, now: &Held) -> OpenedEntry {
        let id = seen.entry_id();
        let Some(edit) = self.unsaved.get(id) else {
            return seen.clone();
        };
        let blank = EntryDraft::default();
        let in_file = editing.in_file.as_ref();
        let group = in_file.map_or(seen.group_id(), OpenedEntry::group_id);
        let in_file = in_file.map_or(&blank, OpenedEntry::fields);
        let after = edit.after.opened(id);
        let now = now.opened(id);
        let mut compared = seen.fields().clone();

        let extras = seen
            .fields()
            .custom_fields
            .iter()
            .chain(&in_file.custom_fields);
        let extras = extras.map(|extra| EntryField::Extra(extra.key.clone()));
        for field in EntryField::OF_EVERY_ENTRY.into_iter().chain(extras) {
            let [seen, after, now] = [seen, &after, &now].map(|entry| {
                let value = entry.fields().value(&field);
                value.map(|value| value.text)
            });
            if seen == after && now != after {
                compared.put(&field, in_file.value(&field));
            }
        }
        let now_has = now.fields();
        overwritten(
            &mut compared.tags,
            &now_has.tags,
            &in_file.tags,
            |one, other| one.to_lowercase() == other.to_lowercase(),
        );
        overwritten(
            &mut compared.files,
            &now_has.files,
            &in_file.files,
            |one, other| one == other,
        );
        let was_moved = seen.group_id() == after.group_id() && now.group_id() != after.group_id();
        let group = if was_moved { group } else { seen.group_id() };
        seen.with(group, compared)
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

    /// Makes `without` the last earlier version of the entry that is `saved`
    /// now.
    fn put_on_top(&mut self, id: &str, without: Option<&Held>, saved: Held) -> Held {
        let Some(without) = without else {
            self.put_history(id, None);
            return Held {
                history: None,
                ..saved
            };
        };
        self.put(
            id,
            &Held {
                group: saved.group,
                previous_group: saved.previous_group,
                ..without.clone()
            },
        );
        let Some(entry_id) = self.entry_id(id) else {
            return saved;
        };
        if let Some(mut entry) = self.database.entry_mut(entry_id) {
            entry.track_changes();
        }
        let entry = self.database.entry(entry_id);
        let saved = Held {
            history: entry.and_then(|entry| entry.history.clone()),
            ..saved
        };
        self.put(id, &saved);
        self.refresh_snapshot();
        saved
    }

    /// Gives an entry the file does not have the icon of what it has become.
    /// `was` is the one the last try gave it. If it has another by now,
    /// somebody has chosen that one, and it stays. Returns whether anything
    /// changed.
    fn put_icon(&mut self, id: &str, was: Option<usize>, icon: Option<usize>) -> bool {
        let Some(id) = self.entry_id(id).filter(|_| was != icon) else {
            return false;
        };
        let Some(mut entry) = self.database.entry_mut(id) else {
            return false;
        };
        let has_a_picture = matches!(entry.icon(), Some(Icon::Custom(_)));
        if has_a_picture || standard_icon(&entry) != was {
            return false;
        }
        match icon {
            Some(number) => entry.set_icon_builtin(number),
            None => entry.set_icon_none(),
        }
        self.refresh_snapshot();
        true
    }

    /// The entry as `held` has it, with the icon it has now: no edit changes
    /// the icon of an entry the file has.
    fn opened_as(&self, id: &str, held: &Held) -> OpenedEntry {
        let opened = held.opened(id);
        let entry = self.entry_id(id).and_then(|id| self.database.entry(id));
        let fields = EntryDraft {
            standard_icon: entry.and_then(|entry| standard_icon(&entry)),
            ..opened.fields().clone()
        };
        opened.with(opened.group_id(), fields)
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
        self.replacing(|document| {
            if let Some(id) = document.entry_id(id)
                && let Some(entry) = document.database.entry_mut(id)
            {
                entry.remove();
            }
        });
    }

    /// Makes a change after which the earlier versions of an entry can't be
    /// put back as they were before it, see [`Unsaved::versions_from`].
    pub(super) fn replacing<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> T {
        let ids = self.unsaved.keys();
        let were: Vec<_> = ids.map(|id| (id.clone(), self.held(id))).collect();
        let changed = change(self);
        for (id, was) in were {
            if let Some(now) = self.held(&id)
                && let Some(edit) = self.unsaved.get_mut(&id)
            {
                match was {
                    Some(was) => edit.versions_from(&was, &now),
                    None => edit.is_gone_from(&now),
                }
            }
        }
        changed
    }
}
