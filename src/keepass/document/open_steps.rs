//! Which entries have a new password that still has to be changed on the
//! website or in the system.
//!
//! This is a reminder for the person at this Mac. It stands next to the
//! database and not in it, so no save and no merge can carry it into a file,
//! and it is gone with the document when the vault locks.

use super::VaultDocument;

/// The state of the vault that has the new password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenSince(u64);

impl VaultDocument {
    /// Whether the entry has such a password and the file has it too. Before
    /// that nobody should change it anywhere else.
    pub(crate) fn has_open_step(&self, entry_id: &str) -> bool {
        let since = self.open_steps.get(entry_id);
        since.is_some_and(|OpenSince(generation)| *generation <= self.in_file)
    }

    /// Opens or closes the step for the entry as it is now, and returns what
    /// was there.
    pub(crate) fn mark_step(&mut self, entry_id: &str, is_open: bool) -> Option<OpenSince> {
        let now = is_open.then_some(OpenSince(self.generation));
        self.put_step_back(entry_id, now)
    }

    /// Puts back what [`Self::mark_step`] returned.
    pub(crate) fn put_step_back(
        &mut self,
        entry_id: &str,
        was: Option<OpenSince>,
    ) -> Option<OpenSince> {
        match was {
            Some(since) => self.open_steps.insert(entry_id.to_string(), since),
            None => self.open_steps.remove(entry_id),
        }
    }
}
