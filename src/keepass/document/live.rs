//! The database of an open vault, and whether somebody has changed it since it
//! was last looked at.
//!
//! An entry with an unsaved edit is kept twice, with the edit and without it,
//! and whatever happens to the one has to happen to the other. That is no list
//! of kinds of change that somebody has to keep: nobody gets to change the
//! database without a mark here, `VaultDocument::refresh_snapshot` is the only
//! one to take it away, and there both are brought up to date by what is
//! different now. A change that leaves without that is caught by the first
//! test that reads the document after it.

use std::ops::{Deref, DerefMut};

use keepass::Database;

/// How the database differs from the one that was looked at last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Since {
    Same,
    Changed,
    /// The files of its entries may have other numbers now, or be gone, so
    /// nothing that was kept from before can be put back into it that names
    /// one: another database took its place, or an entry was taken out for
    /// good and its files with it.
    Replaced,
}

pub(super) struct LiveDatabase {
    database: Database,
    since: Since,
    /// As many entries as there were when it was looked at.
    entries: usize,
}

impl LiveDatabase {
    pub(super) fn new(database: Database) -> Self {
        Self {
            since: Since::Same,
            entries: database.num_entries(),
            database,
        }
    }

    pub(super) fn replace(&mut self, database: Database) {
        self.database = database;
        self.since = Since::Replaced;
    }

    pub(super) fn since(&self) -> Since {
        if self.database.num_entries() < self.entries {
            Since::Replaced
        } else {
            self.since
        }
    }

    /// Everything that keeps something about it knows how it is now.
    pub(super) fn is_seen(&mut self) {
        self.since = Since::Same;
        self.entries = self.database.num_entries();
    }
}

impl Deref for LiveDatabase {
    type Target = Database;

    fn deref(&self) -> &Database {
        &self.database
    }
}

/// Whoever gets this can change anything, so it counts as a change.
impl DerefMut for LiveDatabase {
    fn deref_mut(&mut self) -> &mut Database {
        if self.since == Since::Same {
            self.since = Since::Changed;
        }
        &mut self.database
    }
}
