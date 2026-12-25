//! The open vault the way its file has it.

use keepass::Database;
use keepass::db::{Entry, Value};

use crate::keepass::history::history_of;

/// Without the fields that have nothing in them. A new entry has some, but whoever
/// reads the file again doesn't find them, so next to a file they would look like
/// something that was changed here.
pub(crate) fn as_saved(mut open: Database) -> Database {
    open.foreach_entry_mut(|mut entry| {
        entry.fields.retain(|_, value| is_kept(value));
        let Some(history) = &entry.history else {
            return;
        };
        let versions = history.get_entries();
        if versions.iter().all(is_as_saved) {
            return;
        }
        let mut versions = versions.clone();
        for version in &mut versions {
            version.fields.retain(|_, value| is_kept(value));
        }
        entry.history = Some(history_of(versions));
    });
    open
}

fn is_as_saved(version: &Entry) -> bool {
    version.fields.values().all(is_kept)
}

/// Blanks alone are nothing as well, unless the field is protected: then they are
/// encrypted, and the file has something to read.
fn is_kept(value: &Value<String>) -> bool {
    let text = value.get();
    let text = if value.is_protected() {
        text
    } else {
        text.trim()
    };
    !text.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepass::DatabaseKey;
    use keepass::db::fields;

    /// What it leaves out is just what the file does.
    #[test]
    fn it_says_what_the_file_says() {
        let mut open = Database::new();
        let mut top = open.root_mut();
        let mut entry = top.add_entry();
        entry.set_unprotected(fields::TITLE, "One");
        entry.set_unprotected(fields::USERNAME, "");
        entry.set_unprotected(fields::NOTES, "  \n");
        entry.set_unprotected(fields::URL, " kept ");
        entry.set_protected(fields::PASSWORD, "  ");
        entry.set_protected(fields::OTP, "");
        entry.set_unprotected("Own", "");
        entry.set_protected("Own too", "");
        let earlier = (*entry).clone();
        entry.history = Some(history_of(vec![earlier]));

        let key = || DatabaseKey::new().with_password("a test");
        let mut file = Vec::new();
        open.save(&mut file, key()).unwrap();
        let read = Database::open(&mut file.as_slice(), key()).unwrap();
        let fields_of = |db: &Database| {
            let entry = db.iter_all_entries().next().unwrap();
            let earlier = entry.history.as_ref().unwrap().get_entries();
            (entry.fields.clone(), earlier[0].fields.clone())
        };
        assert!(fields_of(&open) != fields_of(&read));
        let saved = as_saved(open);
        assert!(fields_of(&saved) == fields_of(&read));
        assert_eq!(fields_of(&saved).0.len(), 3);
        assert_eq!(fields_of(&saved).1.len(), 3);
    }
}
