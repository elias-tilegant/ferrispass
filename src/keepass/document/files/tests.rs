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
        let file = file(name, "x").with_free_name(taken.iter().copied());
        assert_eq!(file.name(), expected);
    }
}

/// A vault with an entry that has one file under many names. Other programs
/// write a file only once, whoever has it.
fn one_file_under(names: usize, size: usize) -> (VaultDocument, String) {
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
    let (mut document, entry) = one_file_under(51, 20_000_000);
    let opened = document.open_entry(&entry).expect("the entry");
    assert!(opened.is_too_much_to_edit());
    let copied = document.duplicate_entry(&entry, " copy");
    assert!(matches!(copied, Err(MutationError::FilesTooLarge)));
    assert_eq!(document.snapshot().entries_recursive().len(), 1);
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
    for text in [
        format!("{secret:?}"),
        format!("{writes:?}"),
        format!("{trouble:?}"),
    ] {
        assert!(
            !text.contains("north") && !text.contains("geheim"),
            "{text}"
        );
    }
}

/// Checked at compile time, as for `EntryDraft`.
const _: fn(&EntryFile) = |file| {
    fn wipes_on_drop(_: &Arc<Zeroizing<Vec<u8>>>) {}
    wipes_on_drop(&file.contents);
};
