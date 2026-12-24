//! Bringing an earlier version of an entry back.

use super::*;
use crate::keepass::{BroughtBack, HistorySeen};

impl AppState {
    /// Gives an entry of the vault on screen back what its earlier version
    /// `number` holds. What is written, and when nothing is, is decided in
    /// `VaultDocument::bring_back`. A save starts only when something was
    /// written.
    pub fn bring_back_version(
        &mut self,
        entry_id: &str,
        number: usize,
        seen: HistorySeen,
        lose_now: bool,
        cx: &mut Context<Self>,
    ) -> Result<BroughtBack, MutationError> {
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Err(MutationError::EntryNotFound);
        };
        let came = document.bring_back(entry_id, number, seen, lose_now)?;
        if came == BroughtBack::Done {
            self.show_edited_entry(entry_id, &EditDone::default(), cx);
            self.save_async(cx);
        }
        Ok(came)
    }
}
