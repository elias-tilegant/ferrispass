//! Creating, editing, moving and deleting entries and groups.

use super::*;

impl AppState {
    /// Makes an entry in the given folder, shows it and saves. Returns its id.
    pub fn create_entry(
        &mut self,
        group_id: &str,
        draft: EntryDraft,
        cx: &mut Context<Self>,
    ) -> Result<String, MutationError> {
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Err(MutationError::EntryNotFound);
        };
        let new_id = document.create_entry(group_id, &draft)?;
        self.ask_to_show(new_id.clone());
        cx.notify();
        self.save_async(cx);
        Ok(new_id)
    }

    /// Copies an entry next to itself, shows the copy and saves.
    pub fn duplicate_entry(
        &mut self,
        entry_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, MutationError> {
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Err(MutationError::EntryNotFound);
        };
        // Told apart from the other one in the list.
        let ending = format!(" {}", crate::tr!("main.entry.copy"));
        let new_id = document.duplicate_entry(entry_id, &ending)?;
        self.ask_to_show(new_id.clone());
        cx.notify();
        self.save_async(cx);
        Ok(new_id)
    }

    /// An edit was written. An entry that it made is shown.
    pub(super) fn show_what_was_made(&mut self, done: &EditDone, cx: &mut Context<Self>) {
        if let Some(new_entry) = &done.new_entry {
            self.ask_to_show(new_entry.clone());
        }
        cx.notify();
    }

    /// Move an entry to the recycle bin (creating one if necessary).
    pub fn delete_entry(
        &mut self,
        entry_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_entry_mutation(cx, |doc| doc.delete_entry(entry_id))
    }

    /// Permanent (unrecoverable) delete. Use only after a confirmation step in
    /// the UI - `save_async` flushes the result to disk and the entry is gone.
    pub fn delete_entry_permanent(
        &mut self,
        entry_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_entry_mutation(cx, |doc| doc.delete_entry_permanent(entry_id))
    }

    /// Restore an entry from the recycle bin to the vault root.
    pub fn restore_entry(
        &mut self,
        entry_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_entry_mutation(cx, |doc| doc.restore_entry(entry_id))
    }

    /// Moves an entry into another folder.
    pub fn move_entry(
        &mut self,
        entry_id: &str,
        target_group_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_entry_mutation(cx, |doc| doc.move_entry(entry_id, target_group_id))
    }

    /// Makes a folder inside another one, or at the top of the vault, and
    /// returns its id. What is shown stays: whoever makes a folder may want to
    /// put into it what is in the list now.
    pub fn add_folder(
        &mut self,
        inside: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, MutationError> {
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Err(MutationError::GroupNotFound);
        };
        let folder = document.create_group(inside, name)?;
        cx.notify();
        self.save_async(cx);
        Ok(folder)
    }

    /// Gives a folder another name.
    pub fn rename_group(
        &mut self,
        group_id: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_group_mutation(cx, |document| document.rename_group(group_id, name))
    }

    /// Move a group and everything under it into the Recycle Bin.
    pub fn delete_group(
        &mut self,
        group_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_group_mutation(cx, |document| document.delete_group(group_id))
    }

    /// Deletes a folder for good, with everything in it. Only after a
    /// question: nothing brings it back.
    pub fn delete_group_permanent(
        &mut self,
        group_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_group_mutation(cx, |document| document.delete_group_permanent(group_id))
    }

    /// Lift a deleted group back out of the Recycle Bin, subtree included.
    pub fn restore_group(
        &mut self,
        group_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_group_mutation(cx, |document| document.restore_group(group_id))
    }

    /// Changes a folder, then tells the windows and saves.
    fn run_group_mutation<F>(
        &mut self,
        cx: &mut Context<Self>,
        mutate: F,
    ) -> Result<(), MutationError>
    where
        F: FnOnce(&mut VaultDocument) -> Result<(), MutationError>,
    {
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Err(MutationError::GroupNotFound);
        };
        mutate(document)?;
        cx.notify();
        self.save_async(cx);
        Ok(())
    }

    /// Puts the star on an entry or takes it off. It is a tag in the vault.
    pub fn toggle_starred(
        &mut self,
        entry_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        self.run_entry_mutation(cx, |doc| doc.toggle_starred(entry_id).map(drop))
    }

    /// Changes an entry, then tells the windows and saves.
    fn run_entry_mutation<F>(
        &mut self,
        cx: &mut Context<Self>,
        mutate: F,
    ) -> Result<(), MutationError>
    where
        F: FnOnce(&mut VaultDocument) -> Result<(), MutationError>,
    {
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Err(MutationError::EntryNotFound);
        };
        mutate(document)?;
        cx.notify();
        self.save_async(cx);
        Ok(())
    }
}
