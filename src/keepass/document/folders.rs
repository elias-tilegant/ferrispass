//! Deleting a folder for good, with everything in it.

use chrono::NaiveDateTime;
use keepass::db::GroupRef;
use uuid::Uuid;

use crate::keepass::merge::deleted::{self, Record};

use super::{MutationError, VaultDocument, find_group_id, next_change_time, subtree_contains};

/// What is gone, and since when. Another copy of the vault that still has it
/// goes by that.
type Gone = Vec<(Uuid, NaiveDateTime, Record)>;

impl VaultDocument {
    /// Removes a folder, the folders in it and all their entries from the
    /// database. It does not go through the trash and nothing brings it back,
    /// so somebody has to have said yes to it.
    ///
    /// It works on a folder in the trash, and on one outside it only in a
    /// vault whose trash is switched off: a sync can have brought it back
    /// since somebody was asked. The vault itself, the trash and a folder the
    /// trash is in stay.
    pub fn delete_group_permanent(&mut self, group_id_str: &str) -> Result<(), MutationError> {
        let group_id =
            find_group_id(&self.database, group_id_str).ok_or(MutationError::GroupNotFound)?;
        if group_id == self.database.root().id() {
            return Err(MutationError::CannotDeleteRoot);
        }
        let group = self
            .database
            .group(group_id)
            .ok_or(MutationError::GroupNotFound)?;
        if self
            .database
            .recycle_bin()
            .is_some_and(|bin| subtree_contains(&group, bin.id()))
        {
            return Err(MutationError::CannotDeleteRecycleBin);
        }
        if !self.trash_is_off() && !self.is_in_trash(group_id) {
            return Err(MutationError::GroupNotInRecycleBin);
        }
        let mut gone = Gone::new();
        note_what_goes(&group, &mut gone, false);
        self.database
            .group_mut(group_id)
            .ok_or(MutationError::GroupNotFound)?
            .remove();
        self.replaced = self.replaced.wrapping_add(1);
        let times = gone.iter().map(|(id, at, _)| (*id, Some(*at)));
        self.database.deleted_objects.extend(times);
        let records = gone.into_iter().map(|(id, _, record)| (id, record));
        deleted::note(&mut self.database, records);
        self.refresh_snapshot();
        Ok(())
    }
}

/// Each time is later than the last change of what it is about. A merge that
/// found the deletion older would bring the entry back.
fn note_what_goes(group: &GroupRef<'_>, gone: &mut Gone, is_along: bool) {
    let after = |times: &keepass::db::Times| {
        next_change_time([times.last_modification, times.location_changed])
    };
    let at = after(&group.times);
    let mut record = Record::of_folder(group, at);
    if is_along {
        record = record.with_its_folder();
    }
    gone.push((group.id().uuid(), at, record));
    gone.extend(group.entries().map(|entry| {
        let at = after(&entry.times);
        let record = Record::of_entry(&entry, at).with_its_folder();
        (entry.id().uuid(), at, record)
    }));
    for folder in group.groups() {
        note_what_goes(&folder, gone, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::document::group_is_within;

    /// `Nord` with an entry and a folder with another one in it, beside a
    /// folder that stays. All of it was changed later than this clock says,
    /// as after a few quick edits.
    fn vault() -> (VaultDocument, [Uuid; 4], String) {
        let mut database = keepass::Database::new();
        let late = next_change_time([Some(keepass::db::Times::now())]);
        let mut root = database.root_mut();
        let mut stays = root.add_group();
        stays.name = "Stays".into();
        stays.add_entry();
        let mut nord = root.add_group();
        nord.name = "Nord".into();
        nord.times.last_modification = Some(late);
        let nord_id = nord.id();
        let mut entry = nord.add_entry();
        entry.times.last_modification = Some(late);
        let entry_id = entry.id().uuid();
        let mut sap = nord.add_group();
        sap.name = "SAP".into();
        sap.times.location_changed = Some(late);
        let sap_id = sap.id().uuid();
        let mut below = sap.add_entry();
        below.times.location_changed = Some(late);
        let below_id = below.id().uuid();
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, "pw".into(), None);
        let ids = [nord_id.uuid(), entry_id, sap_id, below_id];
        (document, ids, nord_id.to_string())
    }

    /// Everything in the folder is gone and nothing else, and another copy of
    /// the vault hears of each part of it, with a time after its last change.
    #[test]
    fn a_folder_goes_for_good_with_all_that_is_in_it() {
        let (mut document, ids, nord) = vault();
        document.database.meta.recyclebin_enabled = Some(false);
        let before = document.database.clone();
        document.delete_group_permanent(&nord).expect("delete");

        let after = document.database.clone();
        assert_eq!(before.num_entries(), 3);
        assert_eq!(after.num_entries(), 1);
        assert!(after.root().group_by_name("Stays").is_some());
        assert!(document.snapshot().find_group(&nord).is_none());
        let parts = [
            "the folder",
            "its entry",
            "the one in it",
            "the entry there",
        ];
        for (id, part) in ids.into_iter().zip(parts) {
            let gone = after.deleted_objects.get(&id).copied().flatten();
            let changed =
                |times: &keepass::db::Times| times.last_modification.max(times.location_changed);
            let last = before
                .iter_all_groups()
                .find(|group| group.id().uuid() == id)
                .map(|group| changed(&group.times))
                .or_else(|| {
                    let entry = before
                        .iter_all_entries()
                        .find(|entry| entry.id().uuid() == id);
                    entry.map(|entry| changed(&entry.times))
                })
                .expect("it was there");
            assert!(gone > last, "{part} goes after its last change");
        }
    }

    /// While the vault has a trash, only what is in there goes for good.
    #[test]
    fn a_folder_outside_the_trash_stays_while_there_is_one() {
        let (mut document, _, nord) = vault();
        for says in [None, Some(true)] {
            document.database.meta.recyclebin_enabled = says;
            assert!(matches!(
                document.delete_group_permanent(&nord),
                Err(MutationError::GroupNotInRecycleBin)
            ));
            assert!(document.snapshot().find_group(&nord).is_some());
        }
        document.delete_group(&nord).expect("into the trash");
        document.delete_group_permanent(&nord).expect("for good");
        assert!(document.snapshot().find_group(&nord).is_none());
    }

    /// A sync put the folder into the trash that somebody was about to drop
    /// an entry on, or to rename. Neither happens: the entry would be deleted
    /// by that, and the name would be of a folder nobody sees.
    #[test]
    fn nothing_is_done_with_a_folder_that_is_in_the_trash_by_now() {
        let (mut document, _, nord) = vault();
        let folders = &document.snapshot().root.groups;
        let stays = folders.iter().find(|group| group.name == "Stays");
        let stays = stays.expect("the other folder").clone();
        document.delete_group(&nord).expect("into the trash");
        let entry = &stays.entries[0].id;
        assert!(matches!(
            document.move_entry(entry, &nord),
            Err(MutationError::GroupInRecycleBin)
        ));
        assert_eq!(
            document.snapshot().find_entry_group_id(entry),
            Some(stays.id.clone())
        );
        assert!(matches!(
            document.rename_group(&nord, "Other"),
            Err(MutationError::GroupInRecycleBin)
        ));
        document.restore_group(&nord).expect("back");
        document.move_entry(entry, &nord).expect("moved");
        document.rename_group(&nord, "Other").expect("renamed");
        let other = document.snapshot().find_group(&nord).expect("it is back");
        assert_eq!((other.name.as_str(), other.entries.len()), ("Other", 2));
    }

    /// The vault, its trash, and a folder somebody put the trash into stay.
    #[test]
    fn the_vault_and_its_trash_stay() {
        let (mut document, _, nord) = vault();
        let root = document.snapshot().root.id.clone();
        assert!(matches!(
            document.delete_group_permanent(&root),
            Err(MutationError::CannotDeleteRoot)
        ));
        let entry = document.snapshot().find_group(&nord).expect("Nord").entries[0]
            .id
            .clone();
        document.delete_entry(&entry).expect("into the trash");
        let bin = document.snapshot().recycle_bin_id.clone().expect("a trash");
        assert!(matches!(
            document.delete_group_permanent(&bin),
            Err(MutationError::CannotDeleteRecycleBin)
        ));
        let nord_id = find_group_id(&document.database, &nord).expect("Nord");
        let bin_id = find_group_id(&document.database, &bin).expect("the trash");
        document
            .database
            .group_mut(bin_id)
            .expect("the trash")
            .move_to(nord_id)
            .expect("move");
        assert!(group_is_within(&document.database, bin_id, nord_id));
        assert!(matches!(
            document.delete_group_permanent(&nord),
            Err(MutationError::CannotDeleteRecycleBin)
        ));
        assert!(matches!(
            document.delete_group_permanent("gone"),
            Err(MutationError::GroupNotFound)
        ));
    }
}
