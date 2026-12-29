//! Passwords from another program go into a vault that is open.
//!
//! The entries are held by whoever shows them. A vault gets them all in one
//! change with one save, or none.

use super::*;
use crate::app::import::{Standing, compare};
use crate::keepass::NewEntry;

#[cfg(test)]
mod tests;

/// A vault that is open, and what an import has to know of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportTarget<'a> {
    pub vault: OpenVaultId,
    pub path: &'a Path,
    /// `false` for an older KeePass format, which is only read. Nothing can go
    /// into it.
    pub can_be_written: bool,
    /// Other people can read it, or nobody knows that they can't.
    pub is_shared: bool,
    /// There is nothing in it the entries could be mixed up with, so they need
    /// no folder of their own.
    pub is_empty: bool,
}

impl AppState {
    /// The open vaults, the one on screen first.
    pub fn import_targets(&self) -> Vec<ImportTarget<'_>> {
        let open = self.open_documents().into_iter();
        open.map(|(vault, path, document)| {
            let contents = Contents::of(document.snapshot());
            ImportTarget {
                vault,
                path,
                can_be_written: document.can_be_written(),
                is_shared: self.is_shared(path),
                is_empty: contents.entries == 0 && contents.folders == 0,
            }
        })
        .collect()
    }

    /// Where an import goes until somebody says something else: into the vault on
    /// screen. If others can read that one, one of their own comes first. The
    /// passwords of a browser are seldom meant for a team.
    pub fn first_import_target(&self) -> Option<ImportTarget<'_>> {
        let targets = self.import_targets();
        let takes_them = |target: &&ImportTarget<'_>| target.can_be_written;
        let own = targets
            .iter()
            .filter(takes_them)
            .find(|target| !target.is_shared);
        let any = own.or_else(|| targets.iter().find(takes_them));
        any.or(targets.first()).copied()
    }

    /// How `entries` stand to an open vault. `None` once it is locked.
    pub fn compare_import(
        &self,
        vault: OpenVaultId,
        entries: &[NewEntry],
    ) -> Option<Vec<Standing>> {
        let (_, document) = self.open_document(vault)?;
        Some(compare(entries, &document.held_entries()))
    }

    /// Adds all of `entries` to an open vault, to a new folder or without one
    /// to the top, and saves once. Says which folder they are in. A vault that
    /// cannot be written takes none: they would be gone with the next lock.
    ///
    /// Whether the save worked is in [`Self::file_state`].
    pub fn import(
        &mut self,
        vault: OpenVaultId,
        folder: Option<&str>,
        entries: &[NewEntry],
        cx: &mut Context<Self>,
    ) -> Result<String, MutationError> {
        let path = self.open_vault_path(vault).map(Path::to_path_buf);
        let path = path.ok_or(MutationError::GroupNotFound)?;
        let document = self
            .document_mut_for_session(&path, vault.0)
            .filter(|document| document.can_be_written())
            .ok_or(MutationError::GroupNotFound)?;
        let folder = document.add_entries(folder, entries)?;
        self.request_save_for_session(path, vault.0, true, cx);
        cx.notify();
        Ok(folder)
    }
}
