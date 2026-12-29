//! Entries that come from the export of another program, all in one step.

use chrono::NaiveDateTime;

use super::*;

#[cfg(test)]
mod tests;

/// An entry the vault does not have yet. There is no `Debug`: its password is
/// in here.
#[derive(Clone)]
pub struct NewEntry {
    pub draft: EntryDraft,
    /// When its password was made. `None` where the export does not say it.
    /// The entry then has no such time either: with the time of the import, a
    /// password from years ago would pass for one that came after somebody
    /// left (see `app/health/leaving.rs`).
    pub created: Option<NaiveDateTime>,
    /// When its password was changed last. `None` is now, as for any change.
    pub changed: Option<NaiveDateTime>,
}

impl VaultDocument {
    /// Adds all of `entries` or none. They go into a new folder below the top,
    /// or without one to the top itself. Says which folder that is.
    ///
    /// A folder that has the name already is left alone, and the new one gets a
    /// number. Caller is expected to schedule one background save afterwards.
    pub fn add_entries(
        &mut self,
        folder: Option<&str>,
        entries: &[NewEntry],
    ) -> Result<String, MutationError> {
        // Whatever can fail comes before the first change.
        let mut drafts = Vec::with_capacity(entries.len());
        for entry in entries {
            drafts.push(entry.draft.checked()?);
        }
        let folder = match folder {
            Some(name) => {
                let name = self.free_name(name);
                self.make_group(self.database.root().id(), &name)?
            }
            None => self.database.root().id(),
        };
        let mut group = self
            .database
            .group_mut(folder)
            .ok_or(MutationError::GroupNotFound)?;
        for (draft, new) in drafts.iter().zip(entries) {
            let mut entry = add_filled(&mut group, draft);
            entry.times.creation = new.created;
            if let Some(changed) = new.changed {
                entry.times.last_modification = Some(changed);
            }
        }
        self.refresh_snapshot();
        Ok(folder.to_string())
    }

    /// `name`, or with the first number that no folder below the top has.
    fn free_name(&self, name: &str) -> String {
        let name = as_in_a_file(name);
        let name = name.trim();
        let root = self.database.root();
        let is_free = |name: &String| root.groups().all(|group| group.name != *name);
        let numbered = (2..).map(|number| format!("{name} {number}"));
        let mut names = std::iter::once(name.to_string()).chain(numbered);
        names.find(is_free).unwrap_or_default()
    }
}
