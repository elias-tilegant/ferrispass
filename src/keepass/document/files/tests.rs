use super::*;
use crate::keepass::MutationError;
use crate::keepass::repository::snapshot_from_database;

fn file(name: &str, contents: &str) -> EntryFile {
    let contents = Zeroizing::new(contents.as_bytes().to_vec());
    EntryFile::new(name, contents).expect("it is small")
}

fn names(files: &[EntryFile]) -> Vec<&str> {
    files.iter().map(EntryFile::name).collect()
}

impl EntryFile {
    /// Where its contents are. Two files that share them are in one place.
    pub(in crate::keepass::document) fn place(&self) -> usize {
        Arc::as_ptr(&self.contents).addr()
    }
}

#[test]
fn a_file_may_have_ten_megabytes_and_no_more() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("Scan.pdf");
    let limit = usize::try_from(MAX_NEW_FILE_BYTES).expect("a small number");
    std::fs::write(&path, vec![b'x'; limit]).expect("written");
    let scan = EntryFile::read(&path).expect("it fits");
    assert_eq!((scan.name(), scan.size()), ("Scan.pdf", MAX_NEW_FILE_BYTES));

    std::fs::write(&path, vec![b'x'; limit + 1]).expect("written");
    let too_large = Err(FileTrouble::TooLarge("Scan.pdf".into()));
    assert_eq!(EntryFile::read(&path), too_large);
    let contents = Zeroizing::new(vec![b'x'; limit + 1]);
    assert_eq!(EntryFile::new("Scan.pdf", contents), too_large);
}

#[test]
fn only_a_file_can_be_read() {
    let folder = tempfile::tempdir().expect("a folder");
    let inside = |name: &str| folder.path().join(name);
    std::fs::create_dir(inside("Report.pages")).expect("a folder");
    assert_eq!(
        EntryFile::read(&inside("Report.pages")),
        Err(FileTrouble::NotAFile("Report.pages".into()))
    );
    assert_eq!(
        EntryFile::read(&inside("gone.txt")),
        Err(FileTrouble::Unreadable("gone.txt".into()))
    );
    std::fs::write(inside("Icon\r"), "x").expect("written");
    let icon = EntryFile::read(&inside("Icon\r")).expect("it is small");
    assert_eq!(icon.name(), "Icon_");
}

#[test]
fn files_with_numbers_stand_as_in_finder() {
    let mut files = ["Scan 10.pdf", "Scan 9.pdf", "scan 11.pdf"].map(|name| file(name, "x"));
    sort(&mut files);
    assert_eq!(names(&files), ["Scan 9.pdf", "Scan 10.pdf", "scan 11.pdf"]);
}

/// A list that has to grow is copied, and nobody wipes the memory it had
/// before.
#[test]
fn a_file_is_read_into_one_place() {
    struct Slow {
        left: usize,
        given: usize,
        place: Option<usize>,
        was_interrupted: bool,
    }
    impl io::Read for Slow {
        fn read(&mut self, room: &mut [u8]) -> io::Result<usize> {
            let place = (room.as_ptr() as usize).wrapping_sub(self.given);
            assert_eq!(*self.place.get_or_insert(place), place, "it has moved");
            // A signal can come at any time, and it is no failure.
            self.was_interrupted = !self.was_interrupted;
            if self.was_interrupted {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let size = room.len().min(1_000).min(self.left);
            room[..size].fill(b'x');
            self.left -= size;
            self.given += size;
            Ok(size)
        }
    }

    let slow = Slow {
        left: 100_000,
        given: 0,
        place: None,
        was_interrupted: false,
    };
    let contents = contents_of(slow, MAX_NEW_FILE_BYTES as usize).expect("it is read");
    assert_eq!(*contents, vec![b'x'; 100_000]);
}

#[test]
fn a_file_has_a_name_the_vault_can_write() {
    for (name, expected) in [
        ("Scan.pdf", "Scan.pdf"),
        ("a\0b\u{7}.txt", "a_b_.txt"),
        ("a\u{ffff}b\u{fffe}", "a_b_"),
        ("", "_"),
    ] {
        assert_eq!(file(name, "x").name(), expected);
    }
}

/// A pipe is no file, and asking must not wait for somebody to write into it.
#[test]
#[cfg(unix)]
fn a_pipe_is_not_waited_for() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("pipe");
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(made.expect("mkfifo runs").success());
    let trouble = Err(FileTrouble::NotAFile("pipe".into()));
    assert_eq!(EntryFile::read(&path), trouble);
}

#[test]
fn a_second_file_with_a_name_gets_another_one() {
    for (name, taken, expected) in [
        ("Scan.pdf", &["Plan.pdf"][..], "Scan.pdf"),
        ("Scan.pdf", &["Scan.pdf"], "Scan 2.pdf"),
        ("Scan.pdf", &["Scan.pdf", "Scan 2.pdf"], "Scan 3.pdf"),
        ("a.tar.gz", &["a.tar.gz"], "a.tar 2.gz"),
        ("README", &["README"], "README 2"),
        (".env", &[".env"], ".env 2"),
    ] {
        let file = file(name, "x").with_free_name(|name| taken.contains(&name));
        assert_eq!(file.name(), expected);
    }
}

/// A vault with an entry that has one file under many names. Other programs
/// write a file only once, whoever has it.
pub(in crate::keepass::document) fn one_file_under(
    names: usize,
    size: usize,
) -> (VaultDocument, String) {
    let mut database = keepass::Database::new();
    let entry = database.root_mut().add_entry().id();
    for name in 0..names {
        let mut entry = database.entry_mut(entry).expect("the entry");
        let contents = Value::protected(vec![b'x'; size]);
        entry.add_attachment(format!("{name}.pdf"), contents);
        if name % 10 == 9 {
            database.share_equal_attachments();
        }
    }
    database.share_equal_attachments();
    let snapshot = snapshot_from_database(&database);
    let document = VaultDocument::new(database, snapshot, "pw".into(), None);
    (document, entry.to_string())
}

/// An editor that copied it for each name would need more memory than the Mac
/// has.
#[test]
fn a_file_under_many_names_is_copied_once() {
    let (document, entry) = one_file_under(30, 100);
    let id = crate::keepass::document::find_entry_id(document.database(), &entry);
    let files = document.held_files(id.expect("the entry"));
    assert_eq!(files.len(), 30);
    for file in &files {
        assert!(Arc::ptr_eq(&file.contents, &files[0].contents));
    }
}

/// The library keeps a copy of its own for each name of a new entry, and so
/// does the file.
#[test]
fn files_that_are_too_large_together_are_neither_edited_nor_copied() {
    let half = MAX_FILES_OF_AN_ENTRY / 2;
    assert!(!are_too_large([half, half].into_iter()));
    assert!(are_too_large([half, half, 1].into_iter()));
    assert!(are_too_large([u64::MAX, u64::MAX].into_iter()));

    // Fifty times this is what an entry can have.
    let (document, entry) = one_file_under(51, 20_000_000);
    let opened = document.open_entry(&entry).expect("the entry");
    assert!(opened.is_too_much_to_edit());
    let copied = document.copy_of(&entry, " copy");
    assert!(matches!(copied, Err(MutationError::FilesTooLarge)));
}

/// Ten times the files take ten times as long and not a hundred times, in an
/// edit that is about something else.
#[test]
fn many_files_nobody_touched_are_not_compared_with_each_other() {
    let best_of_five = |count: usize| {
        let files: Vec<_> = (0..count)
            .map(|number| file(&number.to_string(), ""))
            .collect();
        let ask = || {
            let start = std::time::Instant::now();
            assert!(merge_files(&files, &files.clone(), &files).is_empty());
            start.elapsed()
        };
        (0..5).map(|_| ask()).min().expect("five rounds")
    };
    let (many, more) = (best_of_five(1_000), best_of_five(10_000));
    assert!(more < 40 * many, "{more:?} after {many:?}");
}

/// How long the fastest of five rounds of `ask` takes.
fn best_of_five(ask: impl Fn()) -> std::time::Duration {
    let round = |_| {
        let start = std::time::Instant::now();
        ask();
        start.elapsed()
    };
    (0..5).map(round).min().expect("five rounds")
}

/// The same with files somebody touched.
#[test]
fn many_files_are_merged_by_their_names() {
    let merge = |count: usize| {
        let numbered = |number: usize| match number {
            1 => file("a", ""),
            _ => file(&format!("a {number}"), ""),
        };
        let files: Vec<_> = (1..=count).map(numbered).collect();
        let without_the_last = files[..count - 1].to_vec();
        let new = [file("a", "new")];
        best_of_five(|| {
            let writes = merge_files(&files, &without_the_last, &files);
            assert_eq!((writes.removed.len(), writes.added.len()), (1, 0));
            // The first free number is behind all the others.
            let writes = merge_files(&[], &new, &files);
            assert_eq!(names(&writes.added), [format!("a {}", count + 1)]);
            let mut left = files.clone();
            merge_files(&files, &[], &files).apply_to(&mut left);
            assert!(left.is_empty());
        })
    };
    let (many, more) = (merge(1_000), merge(10_000));
    assert!(more < 40 * many, "{more:?} after {many:?}");
}

/// The vault can have one large file under many names, and it is read again
/// for each merge. Looked at once for each name, it would hang the app.
#[test]
fn a_file_under_many_names_is_compared_once() {
    let under = |names: usize| {
        let contents = Arc::new(Zeroizing::new(vec![b'x'; 20_000_000]));
        let name = |number: usize| EntryFile {
            name: number.to_string(),
            contents: Arc::clone(&contents),
            is_protected: true,
        };
        (0..names).map(name).collect::<Vec<_>>()
    };
    let (opened, current) = (under(1_000), under(1_000));
    let once = best_of_five(|| assert!(opened[0].contents == current[0].contents));
    let merged = best_of_five(|| {
        let writes = merge_files(&opened, &opened[1..], &current);
        assert_eq!((writes.removed.len(), writes.added.len()), (1, 0));
    });
    assert!(merged < 50 * once, "{merged:?} after {once:?}");
    // Nothing is compared with itself.
    let untouched = best_of_five(|| {
        assert!(merge_files(&opened, &opened.clone(), &current).is_empty());
    });
    assert!(untouched < 50 * once, "{untouched:?} after {once:?}");
}

/// What [`merge_files`] does, without a thought for how long it takes.
fn merge_plainly(opened: &[EntryFile], mine: &[EntryFile], current: &[EntryFile]) -> FileWrites {
    let mut writes = FileWrites::default();
    let mut taken = Vec::new();
    for file in current {
        if opened.contains(file) && !mine.contains(file) {
            writes.removed.push(file.name.clone());
        } else {
            taken.push(file.name.clone());
        }
    }
    for file in mine {
        if opened.contains(file) || current.contains(file) {
            continue;
        }
        let mut name = file.name.clone();
        for number in 2.. {
            if !taken.contains(&name) {
                break;
            }
            name = format!("{} {number}", file.name);
        }
        taken.push(name.clone());
        writes.added.push(EntryFile {
            name,
            ..file.clone()
        });
    }
    writes
}

proptest::proptest! {
    /// Few names and few contents, so that they often meet.
    #[test]
    fn files_are_merged_as_if_each_was_looked_at(
        versions in proptest::collection::vec(
            proptest::collection::btree_map("a( [2-4])?|b", "[xy]", 0..5), 3,
        ),
    ) {
        let files = |version: &std::collections::BTreeMap<String, String>| {
            let files = version.iter().map(|(name, contents)| file(name, contents));
            files.collect::<Vec<_>>()
        };
        let [opened, mine, current] = [0, 1, 2].map(|at| files(&versions[at]));
        let writes = merge_files(&opened, &mine, &current);
        proptest::prop_assert!(writes == merge_plainly(&opened, &mine, &current));
        let mut merged = current;
        let new: Vec<_> = writes.added.clone();
        writes.apply_to(&mut merged);
        proptest::prop_assert!(new.iter().all(|file| merged.contains(file)));
        let mut one_each = names(&merged);
        one_each.dedup();
        proptest::prop_assert_eq!(one_each.len(), merged.len());
    }
}

#[test]
fn files_are_merged_without_a_question() {
    let (old, key) = (file("a.pdf", "old"), file("b.key", "key"));
    let opened = [old.clone(), key.clone()];

    // Each side does something else.
    let mine = [old.clone(), key.clone(), file("c.txt", "mine")];
    let writes = merge_files(&opened, &mine, std::slice::from_ref(&old));
    assert!(writes.removed.is_empty(), "the key is gone already");
    assert_eq!(names(&writes.added), ["c.txt"], "and does not come back");

    // Removed here, and replaced elsewhere.
    let current = [file("a.pdf", "new"), key.clone()];
    let writes = merge_files(&opened, std::slice::from_ref(&key), &current);
    assert!(writes.is_empty(), "nobody here has seen the new one");
    let writes = merge_files(&opened, std::slice::from_ref(&key), &opened);
    assert_eq!(writes.removed, ["a.pdf"]);

    // The same name on both sides.
    let mine = [old.clone(), key.clone(), file("c.txt", "mine")];
    let current = [old.clone(), key.clone(), file("c.txt", "theirs")];
    let writes = merge_files(&opened, &mine, &current);
    assert_eq!(names(&writes.added), ["c 2.txt"]);
    assert!(
        merge_files(&opened, &mine, &mine).is_empty(),
        "the same file"
    );

    // Replaced here: the old one goes, so its name is free.
    let mine = [file("a.pdf", "new"), key];
    let writes = merge_files(&opened, &mine, &opened);
    assert_eq!(writes.removed, ["a.pdf"]);
    assert_eq!(names(&writes.added), ["a.pdf"]);
    let mut files = opened.to_vec();
    writes.apply_to(&mut files);
    assert_eq!(files, mine);
}

/// The list can hold other files than the one the writes were made for.
#[test]
fn a_list_of_files_follows_what_was_written() {
    let mut files = vec![file("a.pdf", "a"), file("b.key", "old")];
    let writes = |removed: &[&str], added| FileWrites {
        removed: removed.iter().map(|name| (*name).to_string()).collect(),
        added,
    };
    writes(&["a.pdf", "never there"], vec![]).apply_to(&mut files);
    assert_eq!(names(&files), ["b.key"]);
    writes(&[], vec![file("b.key", "new"), file("a.txt", "x")]).apply_to(&mut files);
    assert_eq!(files, [file("a.txt", "x"), file("b.key", "new")]);
}

#[test]
fn a_file_prints_neither_name_nor_contents() {
    let secret = file("contract-with-north.pdf", "geheim");
    let writes = FileWrites {
        removed: vec!["contract-with-north.pdf".into()],
        added: vec![secret.clone()],
    };
    let trouble = FileTrouble::NotAFile("contract-with-north.pdf".into());
    for (what, text) in [
        ("a file", format!("{secret:?}")),
        ("the writes", format!("{writes:?}")),
        ("a trouble", format!("{trouble:?}")),
    ] {
        assert!(
            !text.contains("north") && !text.contains("geheim"),
            "{what}"
        );
    }
}

/// Checked at compile time, as for `EntryDraft`.
const _: fn(&EntryFile) = |file| {
    fn wipes_on_drop(_: &Arc<Zeroizing<Vec<u8>>>) {}
    wipes_on_drop(&file.contents);
};
