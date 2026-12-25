//! The files of an entry, or of one of its earlier versions, as a page names
//! them and as somebody saves one.

use std::sync::Arc;

use keepass::db::EntryRef;
use zeroize::Zeroizing;

use super::EntryFile;
use crate::domain::{start_of, whole};
use crate::keepass::document::{HistorySeen, VaultDocument, find_entry_id};
use crate::keepass::history;

impl VaultDocument {
    /// Tells `each` the names of the first `most` files, by the alphabet, and
    /// whether there is nothing in them. Returns how many files there are.
    /// `version` is the number of an earlier version, and `None` the entry as
    /// it is.
    ///
    /// An entry can have a hundred thousand files, so a page asks for a few.
    pub fn name_files(
        &self,
        entry_id: &str,
        version: Option<usize>,
        most: usize,
        mut each: impl FnMut(String, bool),
    ) -> usize {
        let count = self.look_into(entry_id, version, |entry| {
            let mut files: Vec<_> = entry.named_attachments().collect();
            let count = files.len();
            if count > most {
                files.select_nth_unstable_by_key(most, |(name, _)| *name);
                files.truncate(most);
            }
            files.sort_unstable_by_key(|(name, _)| *name);
            for (name, file) in files {
                each(shown(name), file.data.get().is_empty());
            }
            count
        });
        count.unwrap_or(0)
    }

    /// One file, for a button somebody pressed: the one at the place `at` of
    /// [`Self::name_files`], if that is still the one with this `name`. A sync
    /// can put another file there between the frame and the press. The number
    /// of an earlier version counts only as long as the entry is as it was
    /// `seen`.
    pub fn file(
        &self,
        entry_id: &str,
        version: Option<(usize, HistorySeen)>,
        at: usize,
        name: &str,
    ) -> Option<EntryFile> {
        if let Some((_, seen)) = version
            && self.versions(entry_id, 0)?.seen != seen
        {
            return None;
        }
        let number = version.map(|(number, _)| number);
        let file = self.look_into(entry_id, number, |entry| {
            let mut files: Vec<_> = entry.named_attachments().collect();
            if at >= files.len() {
                return None;
            }
            let (_, (whole_name, file), _) =
                files.select_nth_unstable_by_key(at, |(name, _)| *name);
            (shown(whole_name) == name).then(|| EntryFile {
                name: whole_name.to_string(),
                contents: Arc::new(Zeroizing::new(file.data.get().clone())),
                is_protected: file.data.is_protected(),
            })
        });
        file.flatten()
    }

    fn look_into<R>(
        &self,
        entry_id: &str,
        version: Option<usize>,
        look: impl FnOnce(&EntryRef<'_>) -> R,
    ) -> Option<R> {
        let entry = self
            .database
            .entry(find_entry_id(&self.database, entry_id)?)?;
        let Some(number) = version else {
            return Some(look(&entry));
        };
        let version = entry.historical(history::place_of(&entry, number)?)?;
        Some(look(&version))
    }
}

/// A name for a page. In a file it can have millions of letters.
fn shown(name: &str) -> String {
    match whole(name) {
        Some(name) => name.to_string(),
        None => format!("{}\u{2026}", start_of(name)),
    }
}

#[cfg(test)]
mod tests {
    use keepass::Database;
    use keepass::db::{EntryMut, Value};

    use super::*;
    use crate::keepass::repository::snapshot_from_database;

    /// An entry whose files are changed by one of `steps` after the other,
    /// each of which leaves an earlier version.
    fn grown(steps: &[fn(&mut EntryMut<'_>)]) -> (VaultDocument, String) {
        let mut database = Database::new();
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        for (at, step) in steps.iter().enumerate() {
            if at > 0 {
                history::append(&mut entry);
            }
            step(&mut entry);
        }
        let id = entry.id().uuid().to_string();
        let snapshot = snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, "pw".into(), None);
        (document, id)
    }

    fn put(entry: &mut EntryMut<'_>, name: &str, contents: &str) {
        entry.remove_attachment_by_name(name);
        entry.add_attachment(name, Value::protected(contents.as_bytes().to_vec()));
    }

    fn named(
        document: &VaultDocument,
        id: &str,
        version: Option<usize>,
        most: usize,
    ) -> (Vec<(String, bool)>, usize) {
        let mut names = Vec::new();
        let count = document.name_files(id, version, most, |name, empty| {
            names.push((name, empty));
        });
        (names, count)
    }

    /// The first few by the alphabet, whatever order the file has them in, and
    /// how many there are.
    #[test]
    fn the_first_files_are_named() {
        let (document, id) = grown(&[|entry| {
            for at in 0..40 {
                put(entry, &format!("{:02}.pdf", at * 7 % 41), "x");
            }
            put(entry, "00.txt", "");
        }]);
        let mut expected: Vec<_> = (0..40)
            .map(|at| (format!("{:02}.pdf", at * 7 % 41), false))
            .chain([("00.txt".to_string(), true)])
            .collect();
        expected.sort();
        for most in [0, 1, 5, 40, 41, 100] {
            let (names, count) = named(&document, &id, None, most);
            assert_eq!(count, 41, "{most}");
            assert_eq!(names, expected[..most.min(41)], "{most}");
        }
        for (at, (name, _)) in expected.iter().enumerate() {
            let file = document.file(&id, None, at, name).expect("a file");
            assert_eq!(file.name(), name);
        }
        assert!(document.file(&id, None, 41, "39.pdf").is_none());
        assert_eq!(named(&document, "no entry", None, 5), (Vec::new(), 0));
    }

    /// A version has the files it had then, with what was in them.
    #[test]
    fn a_version_has_its_own_files() {
        let (document, id) = grown(&[
            |entry| put(entry, "a.txt", "one"),
            |entry| put(entry, "a.txt", "two"),
            |entry| {
                put(entry, "a.txt", "");
                put(entry, "b.txt", "three");
            },
        ]);
        let seen = document.versions(&id, 0).expect("an entry").seen;
        let contents = |version: Option<usize>, at, name| {
            let version = version.map(|number| (number, seen));
            let file = document.file(&id, version, at, name);
            file.map(|file| file.contents().to_vec())
        };
        assert_eq!(contents(None, 0, "a.txt").as_deref(), Some(&b""[..]));
        assert_eq!(contents(None, 1, "b.txt").as_deref(), Some(&b"three"[..]));
        assert_eq!(contents(Some(0), 0, "a.txt").as_deref(), Some(&b"two"[..]));
        assert_eq!(contents(Some(1), 0, "a.txt").as_deref(), Some(&b"one"[..]));
        assert_eq!(contents(Some(0), 1, "b.txt"), None);
        assert_eq!(contents(Some(2), 0, "a.txt"), None);
        assert_eq!(named(&document, &id, Some(0), 5).1, 1);
        assert_eq!(named(&document, &id, Some(2), 5).1, 0);
    }

    /// Whatever changed since the button was drawn: it gives the file it was
    /// drawn for or none.
    #[test]
    fn a_button_means_the_file_it_was_drawn_for() {
        let (mut document, id) = grown(&[
            |entry| put(entry, "b.txt", "then"),
            |entry| put(entry, "b.txt", "now"),
        ]);
        let seen = document.versions(&id, 0).expect("an entry").seen;
        assert!(document.file(&id, None, 0, "b.txt").is_some());
        assert!(document.file(&id, Some((0, seen)), 0, "b.txt").is_some());

        let entry = find_entry_id(&document.database, &id).expect("the entry");
        let mut entry = document.database.entry_mut(entry).expect("the entry");
        put(&mut entry, "a.txt", "from elsewhere");
        document.refresh_snapshot();
        assert!(document.file(&id, None, 0, "b.txt").is_none());
        assert!(document.file(&id, None, 1, "b.txt").is_some());
        assert!(document.file(&id, Some((0, seen)), 0, "b.txt").is_none());
    }

    /// Two names that only differ where a page cuts them are two files.
    #[test]
    fn a_name_nobody_reads_to_its_end_is_cut() {
        let (document, id) = grown(&[|entry| {
            for end in ["a", "b"] {
                put(entry, &format!("{}{end}", "x".repeat(1_000_000)), end);
            }
        }]);
        let (names, _) = named(&document, &id, None, 5);
        assert!(names.iter().all(|(name, _)| name.len() < 20_000));
        let second = document.file(&id, None, 1, &names[1].0).expect("a file");
        assert_eq!(second.contents(), b"b");
        assert_eq!(second.name().len(), 1_000_001);
    }
}
