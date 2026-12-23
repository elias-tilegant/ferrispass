//! The password an entry had before the one it has now.
//!
//! Whoever changes a password on a website is asked for the old one, and by
//! then FerrisPass has the new one already.

use keepass::db::Entry;
use zeroize::Zeroizing;

use super::{VaultDocument, find_entry_id, history_cap};

#[cfg(test)]
mod tests;

impl VaultDocument {
    /// The password of the newest earlier version that has another one than
    /// the entry has now. An edit after the password was changed leaves a
    /// version with the new password in it, which is no help to anybody.
    ///
    /// The place says which version is the newest: the last one, as in every
    /// file. The times can come from a clock that was wrong.
    pub fn previous_password(&self, entry_id: &str) -> Option<Zeroizing<String>> {
        self.with_previous(entry_id, |password| Zeroizing::new(password.to_string()))
    }

    /// Whether [`Self::previous_password`] has one, without taking it out.
    pub fn has_previous_password(&self, entry_id: &str) -> bool {
        self.with_previous(entry_id, |_| ()).is_some()
    }

    fn with_previous<Out>(&self, entry_id: &str, read: impl FnOnce(&str) -> Out) -> Option<Out> {
        let id = find_entry_id(&self.database, entry_id)?;
        let entry = self.database.entry(id)?;
        previous_in(&entry).map(read)
    }

    /// Whether a password that is replaced stays among the earlier versions. A
    /// vault can be set to keep none.
    pub fn keeps_earlier_versions(&self) -> bool {
        history_cap(&self.database) != Some(0)
    }
}

fn previous_in(entry: &Entry) -> Option<&str> {
    let now = entry.get_password().unwrap_or_default();
    let earlier = entry.history.as_ref()?.get_entries().iter().rev();
    earlier
        .filter_map(Entry::get_password)
        .find(|password| !password.is_empty() && *password != now)
}
