//! What it takes to put two copies together only to see what comes out.
//!
//! That happens after every change while an answer waits, and a merge of
//! everything takes half a second in a large vault. What becomes of one entry
//! does not depend on another one, except for a folder that only stays because
//! of what is in it. So most entries can be left out.

use std::collections::{HashMap, HashSet};

use keepass::db::{Database, Entry, EntryId, EntryRef, Icon, Value};
use sha2::{Digest as _, Sha256};

use super::ConflictReport;
use super::question::Thing;
use super::waiting::Waiting;

/// The two copies with all folders and deletions, but only with the entries
/// that have a plan or an answer that waits, and those in a folder that only
/// one side has.
///
/// Good for two questions only: where something is afterwards, and which side
/// each part of it is from. Nothing of this may get into a vault.
pub(super) fn copies(
    sides: [&Database; 2],
    report: &ConflictReport,
    waiting: &HashMap<Thing, Waiting>,
) -> [Database; 2] {
    let waits = waiting.keys().filter_map(|thing| match thing {
        Thing::Entry(id) => Some(EntryId::from_uuid(*id)),
        Thing::Folder(_) | Thing::Setting(_) => None,
    });
    let planned = report.plan.entries.iter().map(|plan| plan.id);
    let mut needed: HashSet<EntryId> = planned.chain(waits).collect();
    for (db, other) in [(sides[0], sides[1]), (sides[1], sides[0])] {
        let every = db.iter_all_entries();
        let is_alone = every.filter(|entry| other.group(entry.parent().id()).is_none());
        needed.extend(is_alone.map(|entry| entry.id()));
    }
    let empty = Database::new();
    sides.map(|db| {
        let mut copy = folders(db, empty.clone());
        for entry in needed.iter().filter_map(|id| db.entry(*id)) {
            put(&mut copy, &entry);
        }
        copy
    })
}

/// Nobody can choose the number of the top folder, and two copies with another
/// one each are not put together. So both begin as the same empty vault, and
/// the top folder of `db` is a folder in it. Of a folder only its times say
/// where it is.
fn folders(db: &Database, mut copy: Database) -> Database {
    copy.meta = db.meta.clone();
    copy.deleted_objects.clone_from(&db.deleted_objects);
    let mut next = vec![(copy.root().id(), db.root().id())];
    while let Some((above, id)) = next.pop() {
        if let (Some(folder), Some(mut above)) = (db.group(id), copy.group_mut(above)) {
            above.add_group_with_id(id).times = folder.times.clone();
            next.extend(folder.groups().map(|below| (id, below.id())));
        }
    }
    copy
}

/// The earlier versions have done their part in the plan. An attachment gets a
/// new number, since that is one of its own vault, and a digest in place of
/// what is in it.
fn put(copy: &mut Database, entry: &EntryRef<'_>) {
    if let Some(Icon::Custom(picture)) = entry.icon() {
        copy.adopt_custom_icon_from(entry.database(), *picture);
    }
    let Some(mut folder) = copy.group_mut(entry.parent().id()) else {
        return;
    };
    let mut to = folder.add_entry_with_id(entry.id());
    *to = Entry::clone(entry);
    to.history = None;
    for (name, attachment) in entry.named_attachments() {
        let digest = Sha256::digest(attachment.data.get());
        to.add_attachment(name, Value::unprotected(digest.to_vec()));
    }
}
