//! Which entries have a new password that still has to be changed on the
//! website or in the system.
//!
//! This is a reminder for the person at this Mac. It stands next to the
//! database and not in it, so no save and no merge can carry it into a file,
//! and it is gone with the document when the vault locks.

use zeroize::Zeroizing;

use super::VaultDocument;

#[derive(Clone)]
pub(super) struct OpenSince {
    /// The state of the vault that has the new password.
    generation: u64,
    /// The password this is about. If a sync brings another one, nothing is
    /// left to be done for this one.
    pub(super) password: Zeroizing<String>,
}

impl OpenSince {
    pub(super) fn new(generation: u64, password: &str) -> Self {
        Self {
            generation,
            password: Zeroizing::new(password.to_string()),
        }
    }

    /// Whether the vault had the password by then.
    pub(super) fn is_in(&self, generation: u64) -> bool {
        self.generation <= generation
    }
}

impl VaultDocument {
    /// Whether the entry has such a password and the file has it too. Before
    /// that nobody should change it anywhere else.
    pub(crate) fn has_open_step(&self, entry_id: &str) -> bool {
        let Some(since) = self.open_steps.get(entry_id) else {
            return false;
        };
        let password = self.password_for_entry(entry_id);
        since.is_in(self.in_file) && password.is_some_and(|it| *it == *since.password)
    }

    /// Closes it: the password is changed there as well.
    pub(crate) fn finish_step(&mut self, entry_id: &str) {
        self.put_step(entry_id, None);
        // It is the one the entry has in the file as well, or it would not
        // have been shown.
        if let Some(edit) = self.unsaved.get_mut(entry_id) {
            edit.step = None;
        }
    }

    pub(super) fn step_of(&self, entry_id: &str) -> Option<OpenSince> {
        self.open_steps.get(entry_id).cloned()
    }

    pub(super) fn put_step(&mut self, entry_id: &str, step: Option<OpenSince>) {
        match step {
            Some(since) => self.open_steps.insert(entry_id.to_string(), since),
            None => self.open_steps.remove(entry_id),
        };
    }
}
