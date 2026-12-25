//! What FerrisPass says about its own versions: the page "New in version
//! 1.0", the line in the sidebar that leads to it, and the page about a
//! version that is not installed yet. Nothing here knows a window.
//!
//! - `words`: the sentences of each version, from `news/` and from the signed
//!   manifest of an update.
//! - `page`: which of them one person gets.
//! - `greeting`: when the line comes and goes, and what is remembered.
//! - `offer`: the state of an update.
//! - `version`: what a version is called.

mod greeting;
mod offer;
mod page;
mod version;
mod words;

#[cfg(test)]
mod random_tests;

use std::io;
use std::path::Path;

use semver::Version;

pub use greeting::{Found, Greeting, Record};
pub use offer::{About, Act, Offer, percent};
pub use page::{
    Before, BigThing, Brings, Change, Earlier, Head, Line, Notice, Page, Reader, Text, VaultFacts,
    brings, closes_a_hole, page,
};
pub use version::{release, shown, shown_text};
#[cfg(test)]
pub(crate) use words::tests::texts;
pub use words::{Open, Release, ThingId, from_manifest, inside};

/// Beside the settings, see `greeting`.
const FILE_NAME: &str = "version-seen.json";

/// What a FerrisPass from before that file leaves in its folder. One of them
/// is there as soon as somebody has opened a vault or closed the window.
const LEFT_BY_0_9: [&str; 5] = [
    "settings.json",
    "recent.json",
    "biometric.json",
    "pending-whats-new.json",
    "sync",
];

/// What FerrisPass knows when it starts. Without a folder it knows nothing,
/// and then nobody is greeted.
pub fn look_back() -> Greeting {
    let running = running();
    let found = crate::update::app_support_dir().map_or(Found::Damaged, |dir| found_in(&dir));
    let words = inside();
    let has_words = words.iter().any(|words| words.version == release(&running));
    Greeting::start(found, &running, has_words)
}

#[cfg(test)]
thread_local! {
    /// The version the tests of this thread run in, instead of the one of the
    /// package.
    pub(crate) static RUNS: std::cell::Cell<Option<(u64, u64, u64)>> =
        const { std::cell::Cell::new(None) };
}

/// The version of this app.
pub fn running() -> Version {
    #[cfg(test)]
    if let Some((major, minor, patch)) = RUNS.get() {
        return Version::new(major, minor, patch);
    }
    // Cargo does not build a crate with any other.
    Version::parse(crate::app::APP_VERSION).unwrap_or(Version::new(0, 0, 0))
}

/// Writes down what has changed. If that does not work, the next change tries
/// again.
pub fn write_down(greeting: &mut Greeting) {
    if let Some(record) = greeting.to_write()
        && save(record)
    {
        greeting.written();
    }
}

fn found_in(dir: &Path) -> Found {
    match std::fs::read_to_string(dir.join(FILE_NAME)) {
        Ok(text) => serde_json::from_str(&text).map_or(Found::Damaged, Found::Record),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Found::Nothing {
            used_before: LEFT_BY_0_9.iter().any(|name| dir.join(name).exists()),
        },
        Err(_) => Found::Damaged,
    }
}

#[cfg(not(test))]
fn save(record: &Record) -> bool {
    crate::update::app_support_dir().is_ok_and(|dir| save_in(&dir, record))
}

/// All tests of one run share one folder, and two of them at once would get
/// into each other's way.
#[cfg(test)]
fn save(_: &Record) -> bool {
    !DISK_IS_FULL.get()
}

#[cfg(test)]
thread_local! {
    pub(crate) static DISK_IS_FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// How often the open vaults were asked for their [`VaultFacts`].
    pub(crate) static VAULTS_ASKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn save_in(dir: &Path, record: &Record) -> bool {
    crate::update::write_json(dir, FILE_NAME, record).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    /// Everything an app of another version needs to know goes through the
    /// file.
    #[test]
    fn the_file_carries_it_from_one_version_to_the_next() {
        let dir = tempfile::tempdir().expect("a folder");
        let start = |running: &str| Greeting::start(found_in(dir.path()), &version(running), true);
        let keep = |greeting: &mut Greeting| {
            let record = greeting.to_write().expect("something to write");
            assert!(save_in(dir.path(), record));
            greeting.written();
        };
        std::fs::write(dir.path().join("settings.json"), "{}").expect("an old file");

        let mut first = start("1.0.0");
        assert_eq!(*first.before(), Before::V0_9);
        first.unlocked(1_000);
        assert!(!first.is_there(1_000), "not before the file has it");
        keep(&mut first);
        assert!(first.is_there(1_000));
        assert_eq!(start("1.0.0"), first, "the same after a restart");

        let mut second = start("1.0.1");
        assert_eq!(*second.before(), Before::Version(version("1.0.0")));
        second.unlocked(2_000);
        keep(&mut second);
        assert!(second.is_there(2_000));
        second.hidden();
        keep(&mut second);
        assert!(!start("1.0.1").is_there(2_000));
    }

    #[test]
    fn a_new_installation_an_old_one_and_a_damaged_file_are_three_things() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(found_in(dir.path()), Found::Nothing { used_before: false });
        for name in LEFT_BY_0_9 {
            let one = tempfile::tempdir().expect("a folder");
            std::fs::create_dir(one.path().join(name)).expect("something in it");
            assert_eq!(found_in(one.path()), Found::Nothing { used_before: true });
        }
        for damaged in ["", "{", "{}", "[]", r#"{"version":"new"}"#] {
            std::fs::write(dir.path().join(FILE_NAME), damaged).expect("a file");
            assert_eq!(found_in(dir.path()), Found::Damaged, "{damaged}");
        }
        std::fs::write(dir.path().join(FILE_NAME), [0xff, 0xfe]).expect("a file");
        assert_eq!(found_in(dir.path()), Found::Damaged);
        std::fs::remove_file(dir.path().join(FILE_NAME)).expect("gone");
        std::fs::create_dir(dir.path().join(FILE_NAME)).expect("a folder in its place");
        assert_eq!(found_in(dir.path()), Found::Damaged);
    }

    /// Nobody knows then whether they have seen it.
    #[test]
    fn a_damaged_file_brings_no_line_and_is_written_anew() {
        let mut greeting = Greeting::start(Found::Damaged, &version("1.0.0"), true);
        assert_eq!(*greeting.before(), Before::Unknown);
        assert!(greeting.to_write().is_some());
        greeting.unlocked(10);
        greeting.written();
        assert!(!greeting.is_there(10));
    }

    /// Otherwise the release it becomes would count as seen.
    #[test]
    fn a_test_build_without_words_is_silent_and_leaves_no_trace() {
        let found = Found::Nothing { used_before: true };
        let mut greeting = Greeting::start(found, &version("1.1.0-pre.1"), false);
        assert_eq!(greeting.to_write(), None);
        greeting.unlocked(10);
        greeting.a_newer_one_is_there();
        assert_eq!(greeting.to_write(), None);

        // The file can be from the test build before, which had words.
        let text = r#"{"version":"1.1.0","before":"1.0.0","first_unlock":5,
            "over":false,"highest":"1.1.0"}"#;
        let record: Record = serde_json::from_str(text).expect("a record");
        let mut greeting = Greeting::start(Found::Record(record), &version("1.1.0-pre.2"), false);
        assert!(!greeting.is_there(6));
        greeting.page_opened(6);
        assert_eq!((greeting.is_there(6), greeting.to_write()), (false, None));
    }

    /// Who has never had 0.9 would read that FerrisPass speaks German now, and
    /// of a hole that was closed before their time.
    #[test]
    fn an_older_version_that_is_put_back_did_not_come_from_0_9() {
        let text = r#"{"version":"1.1.0","before":"1.0.0","first_unlock":5,
            "over":true,"highest":"1.1.0"}"#;
        let record: Record = serde_json::from_str(text).expect("a record");
        let put_back = Greeting::start(Found::Record(record), &version("1.0.0"), true);
        assert_eq!(*put_back.before(), Before::Unknown);
        // The version after it does not know either. Nothing was unlocked with
        // the one in between.
        let text = serde_json::to_string(put_back.to_write().expect("a record")).expect("a text");
        assert!(text.contains(r#""before":"unknown""#), "{text}");
        let record: Record = serde_json::from_str(&text).expect("a record");
        let next = Greeting::start(Found::Record(record), &version("1.2.0"), true);
        assert_eq!(*next.before(), Before::Unknown);

        let found = Found::Nothing { used_before: true };
        let old = Greeting::start(found, &version("1.0.0"), true);
        let text = serde_json::to_string(old.to_write().expect("a record")).expect("a text");
        assert!(text.contains(r#""before":"0.9""#), "{text}");
        let record: Record = serde_json::from_str(&text).expect("a record");
        let next = Greeting::start(Found::Record(record), &version("1.0.1"), true);
        assert_eq!(*next.before(), Before::V0_9, "with nothing unlocked yet");
    }

    /// It was started and put aside before anybody was in a vault. So nobody
    /// has seen its line, and it is none that somebody had.
    #[test]
    fn a_version_nobody_has_unlocked_anything_with_does_not_count() {
        let text = r#"{"version":"1.0.0","before":"0.9","first_unlock":5,
            "over":true,"highest":"1.0.0"}"#;
        let mut record: Record = serde_json::from_str(text).expect("a record");
        let mut start = |running: &str, unlocks: bool| {
            let found = Found::Record(record.clone());
            let mut greeting = Greeting::start(found, &version(running), true);
            if unlocks {
                greeting.unlocked(100);
            }
            let text = serde_json::to_string(greeting.to_write().expect("something new"));
            record = serde_json::from_str(&text.expect("a text")).expect("a record");
            greeting.written();
            (greeting.is_there(100), greeting.before().clone())
        };
        let first = Before::Version(version("1.0.0"));
        assert_eq!(start("1.1.0", false), (false, first.clone()));
        assert_eq!(start("1.0.0", true), (false, Before::Unknown), "seen");
        assert_eq!(start("1.1.0", true), (true, first), "for the first time");
        assert_eq!(start("1.0.0", true).0, false);
        assert_eq!(start("1.1.0", true).0, false, "and not again");
    }

    /// 0.9 looks for none of this and a later version may know more.
    #[test]
    fn a_file_with_more_in_it_is_still_read() {
        let text = r#"{"version":"1.0.0","before":"something new","first_unlock":5,
            "over":false,"highest":"1.0.0","and":{"more":1}}"#;
        let record: Record = serde_json::from_str(text).expect("a record");
        let greeting = Greeting::start(Found::Record(record), &version("1.0.0"), true);
        assert_eq!(*greeting.before(), Before::Unknown);
        assert!(greeting.is_there(5));
    }

    #[test]
    fn a_file_that_cannot_be_written_brings_no_line() {
        let dir = tempfile::tempdir().expect("a folder");
        let blocked = dir.path().join("blocked");
        std::fs::write(&blocked, "a file and no folder").expect("a file");
        let found = Found::Nothing { used_before: true };
        let mut greeting = Greeting::start(found, &version("1.0.0"), true);
        greeting.unlocked(10);
        assert!(!save_in(
            &blocked,
            greeting.to_write().expect("something to write")
        ));
        assert!(!greeting.is_there(10));
        assert!(greeting.to_write().is_some(), "and it is tried again");
    }
}
