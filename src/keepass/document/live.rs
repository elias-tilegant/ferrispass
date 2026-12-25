//! The database of an open vault, and whether somebody has changed it since it
//! was last looked at.
//!
//! An entry with an unsaved edit is kept twice, with the edit and without it,
//! and whatever happens to the one has to happen to the other. That is no list
//! of kinds of change that somebody has to keep: nobody gets to change the
//! database without a mark here, `VaultDocument::refresh_snapshot` is the only
//! one to take it away, and there both are brought up to date by what is
//! different now. Only a merge says itself what has become of them, see
//! `VaultDocument::answered`. A change that leaves without that is caught by
//! the first test that reads the document after it.

use std::ops::{Deref, DerefMut};

use keepass::Database;

pub(super) struct LiveDatabase {
    database: Database,
    is_changed: bool,
}

impl LiveDatabase {
    pub(super) fn new(database: Database) -> Self {
        Self {
            is_changed: false,
            database,
        }
    }

    /// Since somebody has called [`Self::is_seen`].
    pub(super) fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// Everything that keeps something about it knows how it is now.
    pub(super) fn is_seen(&mut self) {
        self.is_changed = false;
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
        self.is_changed = true;
        &mut self.database
    }
}
