//! A merge that comes into the vault while its file still lacks an edit.
//!
//! Such an edit can be given up afterwards, and then there has to be what the
//! merge would have made of the vault if nobody had made the edit. The merged
//! vault does not say that any more: which side of an entry has won, and
//! which versions it has, came of times and values the edit had a part in. So
//! the merge runs a second time, for the vault without the edits.

use keepass::{Database, DatabaseKey};

use super::super::files::Contents;
use super::super::{CustomIcons, DecodedDatabase, VaultDocument};
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::merge::question::Thing;
use crate::keepass::merge::{Answers, ApplyError, Known, Side, apply, compare};

#[cfg(test)]
mod tests;

impl VaultDocument {
    /// What the vault becomes after a merge with a question in it, for
    /// [`Self::replace_database`]. The caller owes this:
    ///
    /// - `merged` is what [`apply`] has made of this very document as it is now,
    ///   `theirs` and `answers`. If anything has changed since the person was
    ///   asked, there is nothing to install.
    /// - `answers` has a side for each question there was, and `known` is what
    ///   the two were compared with.
    /// - It is put in place at once, before the document changes again.
    ///
    /// Nobody was asked what only the merge without the edits has to ask. One
    /// rule for that: `theirs` stands, and ours is an earlier version. The
    /// edit was the only reason to leave theirs out, and it is only without
    /// the edit that this counts. An answer that was given about the edit is
    /// none about what the entry is without it. Whether an entry stays that is
    /// deleted elsewhere is no question about the edit, so that answer counts.
    ///
    /// The second merge can fail where the first works, for two changes of one
    /// second in the Trash for one. Then the entry without the edit is worked
    /// out from what is different afterwards, as after a change that is no
    /// merge. Nothing of theirs is lost then, but what has lost against the edit
    /// is an earlier version, also if it is later than what is there without the
    /// edit.
    pub(crate) fn answered(
        &self,
        merged: Database,
        theirs: &Database,
        answers: &Answers,
        known: &Known,
        icons: CustomIcons,
    ) -> DecodedDatabase {
        let is_plain = self.unsaved.is_empty();
        DecodedDatabase {
            without: (!is_plain).then(|| self.merged_without_the_edits(theirs, answers, known)),
            ..DecodedDatabase::of_known(merged, icons)
        }
    }

    fn merged_without_the_edits(
        &self,
        theirs: &Database,
        answers: &Answers,
        known: &Known,
    ) -> Result<Database, ApplyError> {
        let ours = self.without_the_edits();
        let report = compare(&ours.database, theirs, known);
        let mut answers = answers.clone();
        for question in report.questions() {
            let edit = match &question.thing {
                Thing::Entry(id) => self.unsaved.get(&id.to_string()),
                _ => None,
            };
            let is_about_the_edit =
                question.deleted.is_none() && edit.is_some_and(|edit| !edit.is_gone());
            if is_about_the_edit || answers.of(&question.thing).is_none() {
                answers.settle(question.thing.clone(), Side::Remote);
            }
        }
        apply(&ours.database, theirs, &answers, &report)
    }

    /// The vault as it would be if every edit that its file lacks was given
    /// up. Nobody opens or saves this one.
    pub(in crate::keepass::document) fn without_the_edits(&self) -> VaultDocument {
        let mut copy = Self::to_look_at(self.database.clone());
        for (id, edit) in &self.unsaved {
            match &edit.without {
                Some(without) => {
                    // Without the edit it is there, also if nobody could put it
                    // there now: the folder can have gone into the Trash.
                    let entry = copy.entry_id(id);
                    if let Some(mut entry) = entry.and_then(|id| copy.database.entry_mut(id)) {
                        let _ = entry.move_to(without.group);
                    }
                    copy.put(id, without, edit.earlier());
                }
                None => copy.remove_entry(id),
            }
        }
        copy
    }

    /// The edits that wait for the file learn from the merge that has just
    /// been put in place what their entries are without them. `without` is what
    /// it has made of the vault without the edits, and `before` is the vault as
    /// it was.
    pub(in crate::keepass::document) fn follow_the_merge(
        &mut self,
        without: Result<Database, ApplyError>,
        before: &Database,
    ) {
        let without = without.map(Self::to_look_at).ok();
        let mut unsaved = std::mem::take(&mut self.unsaved);
        for (id, edit) in &mut unsaved {
            let mut contents = Contents::of(edit.files());
            let now = self.look_at(id, &mut contents);
            let result = without.as_ref();
            let mut entry = result.and_then(|it| it.look_at(id, &mut contents));
            if let Some(((held, versions), without)) = entry.as_mut().zip(result) {
                // If the vault had no trash, each of the two merges has made one.
                let trash = self.database.recycle_bin().map(|trash| trash.id());
                if held.was_in_trash && self.database.group(held.group).is_none() {
                    held.group = trash.unwrap_or(held.group);
                }
                let icons = versions.iter_mut().map(|version| &mut version.icon);
                for icon in icons.chain([&mut held.rest.icon]) {
                    *icon = self.icon_from(&without.database, icon.take());
                }
            } else {
                // The merge drops a picture that only the edit still has.
                for icon in edit.icons() {
                    *icon = self.icon_from(before, icon.take());
                }
            }
            if without.is_some() {
                edit.follow_a_merge(now, entry, self.next_generation());
            } else {
                edit.follow_a_merge_alone(now, self);
            }
        }
        self.unsaved = unsaved;
    }

    fn to_look_at(database: Database) -> VaultDocument {
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        Self::new_with_key(database, snapshot, None, DatabaseKey::new())
    }
}
