use super::*;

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
    let contents = contents_of(slow).expect("it is read");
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
        let file = file(name, "x").with_free_name(taken.iter().copied());
        assert_eq!(file.name(), expected);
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
