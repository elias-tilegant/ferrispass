//! An entry the way its file has it.

use keepass::db::Entry;

use super::parts::is_kept;
use crate::keepass::history::history_of;

/// Without the fields that have nothing in them. A new entry has some, but whoever
/// reads the file again doesn't find them.
pub(crate) fn as_saved(open: &Entry) -> Entry {
    let mut entry = open.clone();
    entry.fields.retain(|_, value| is_kept(value));
    if let Some(history) = &open.history {
        let versions = history.get_entries().iter().map(as_saved);
        entry.history = Some(history_of(versions.collect()));
    }
    entry
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepass::db::fields;
    use keepass::{Database, DatabaseKey};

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
        let fields_of = |entry: &Entry| {
            let earlier = entry.history.as_ref().unwrap().get_entries();
            (entry.fields.clone(), earlier[0].fields.clone())
        };
        let open = open.iter_all_entries().next().unwrap();
        let read = read.iter_all_entries().next().unwrap();
        assert!(fields_of(&open) != fields_of(&read));
        let saved = as_saved(&open);
        assert!(fields_of(&saved) == fields_of(&read));
        assert_eq!(fields_of(&saved).0.len(), 3);
        assert_eq!(fields_of(&saved).1.len(), 3);
    }
}
