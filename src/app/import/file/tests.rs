//! Made-up files in a folder of the test.

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::process::Command;
use std::time::{Duration, SystemTime};

use chrono::DateTime;
use tempfile::TempDir;

use super::*;

const CONTENTS: &str = "name,url,username,password,note\nBank,https://bank.example,nora,pw,\n";

fn now() -> NaiveDateTime {
    let now = DateTime::from_timestamp(1_600_000_000, 0);
    now.expect("a time").naive_utc()
}

fn folder() -> (TempDir, PathBuf) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("Chrome Passwords.csv");
    fs::write(&path, CONTENTS).expect("the file");
    (folder, path)
}

#[track_caller]
fn opened(path: &Path) -> ExportFile {
    match open(path, now()) {
        Ok((file, export)) => {
            assert_eq!(export.entries.len(), 1);
            file
        }
        Err(why) => panic!("it is not read: {why:?}"),
    }
}

#[test]
fn the_file_stays_until_somebody_deletes_it() {
    let (_folder, path) = folder();
    let file = opened(&path);
    assert_eq!(fs::read_to_string(&path).expect("it is there"), CONTENTS);
    assert_eq!(file.delete(), Deletion::Done);
    assert!(!path.exists());
    assert_eq!(file.delete(), Deletion::Gone);
}

#[test]
fn another_file_in_its_place_is_not_deleted() {
    let (_folder, path) = folder();
    let file = opened(&path);
    // Written over: longer, and as long as before.
    fs::write(&path, format!("{CONTENTS}{CONTENTS}")).expect("written");
    assert_eq!(file.delete(), Deletion::Changed);
    fs::write(&path, CONTENTS.replace("nora", "jona")).expect("written");
    let later = SystemTime::now() + Duration::from_secs(60);
    let written = fs::File::options().write(true).open(&path);
    written
        .and_then(|file| file.set_modified(later))
        .expect("written later");
    assert_eq!(file.delete(), Deletion::Changed);
    // Replaced by one that says the same.
    let other = path.with_extension("new");
    fs::write(&other, CONTENTS).expect("the other");
    fs::rename(&other, &path).expect("replaced");
    assert_eq!(file.delete(), Deletion::Changed);
    assert!(path.exists());
}

#[test]
fn behind_a_link_the_file_itself_is_deleted() {
    let (folder, path) = folder();
    let link = folder.path().join("link.csv");
    symlink(&path, &link).expect("a link");
    let file = opened(&link);
    assert_eq!(file.delete(), Deletion::Done);
    assert!(!path.exists());
}

#[test]
fn a_file_macos_keeps_is_still_there() {
    let (folder, path) = folder();
    let file = opened(&path);
    let may = |mode| fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode));
    may(0o500).expect("nothing can be deleted there");
    let deletion = file.delete();
    may(0o700).expect("as before");
    assert_eq!(deletion, Deletion::Refused);
    assert!(path.exists());
}

#[test]
fn what_is_no_file_is_out_of_reach() {
    let (folder, path) = folder();
    let missing = path.with_extension("missing");
    // Opening it would wait for somebody who writes into it.
    let pipe = path.with_extension("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status();
    assert!(made.expect("mkfifo runs").success());
    for path in [folder.path(), &missing, &pipe] {
        let why = open(path, now()).err();
        assert_eq!(why, Some(Unreadable::OutOfReach));
    }
}

/// Only as much is read as is needed to know it.
#[test]
fn a_file_that_never_ends_is_too_large() {
    let (_folder, path) = folder();
    let file = fs::File::options().write(true).open(&path);
    file.and_then(|file| file.set_len(1 << 40))
        .expect("a terabyte of nothing");
    assert_eq!(open(&path, now()).err(), Some(Unreadable::TooLarge));
}
