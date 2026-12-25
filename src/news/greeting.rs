//! The one quiet line after an update, "New in version 1.0": when it comes and
//! when it goes. And what FerrisPass writes down for it: which version ran
//! here, and which one was there before.
//!
//! The line comes with the first unlock after an update. It goes when the page
//! has been opened, when somebody hides it, after seven days, or when there is
//! a newer version. For the same version it never comes back.
//!
//! What is remembered stands in a file of its own beside the settings and not
//! in them. FerrisPass 0.9 rewrites the settings with only the fields it
//! knows, and somebody who tries it once more would be greeted again.
//!
//! The line waits until the file is written. Otherwise a Mac on which it
//! cannot be written would show it for good.

use semver::Version;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::page::Before;
use super::version::release;

const DAY: i64 = 24 * 60 * 60;
/// How long the line stays for somebody who does not touch it.
const STAYS: i64 = 7 * DAY;
/// A clock can be put right by a bit. If it is set back by more than this,
/// nobody knows how long the line has been there.
const PUT_RIGHT: i64 = DAY;

/// What the file says.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Record {
    /// The release this is about, without what makes it a test build.
    #[serde(with = "as_text")]
    version: Version,
    #[serde(with = "as_words")]
    before: Before,
    /// The first unlock with this version, in seconds since 1970.
    first_unlock: Option<i64>,
    /// The line for this version is not wanted any more.
    over: bool,
    /// The highest version a vault was unlocked with. Who goes back and comes
    /// again has seen its line.
    #[serde(default, with = "as_text_if_any")]
    highest: Option<Version>,
}

/// What was found when FerrisPass started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Record(Record),
    /// There is a file, and it cannot be read.
    Damaged,
    /// There is none. `used_before` is whether FerrisPass has left anything
    /// else here: then it was a version from before there was this file.
    Nothing {
        used_before: bool,
    },
}

/// The line, and what is known of the version before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Greeting {
    record: Record,
    /// A test build nobody has written words for. It leaves no trace, so the
    /// version it becomes greets like any other.
    silent: bool,
    /// The file does not have this yet.
    unwritten: bool,
    /// The file has the first unlock.
    unlock_is_written: bool,
    /// The page was opened while the line was there, and is still open.
    leads_to_the_page: bool,
}

impl Greeting {
    /// `has_words` is whether there is a page about `running`.
    pub fn start(found: Found, running: &Version, has_words: bool) -> Self {
        let now = release(running);
        let first = |before, over| Record {
            version: now.clone(),
            before,
            first_unlock: None,
            over,
            highest: None,
        };
        let (record, unwritten) = match found {
            Found::Record(record) if record.version == now => (record, false),
            Found::Record(record) => (record.followed_by(&now), true),
            Found::Damaged => (first(Before::Unknown, true), true),
            Found::Nothing { used_before: true } => (first(Before::V0_9, false), true),
            Found::Nothing { used_before: false } => (first(Before::None, true), true),
        };
        Self {
            unlock_is_written: !unwritten && record.first_unlock.is_some(),
            unwritten: unwritten && has_words,
            silent: !has_words,
            record,
            leads_to_the_page: false,
        }
    }

    /// Of an app that has not looked what was here before, such as one in a
    /// test.
    pub fn none() -> Self {
        let found = Found::Nothing { used_before: false };
        Self::start(found, &super::running(), false)
    }

    /// The version somebody had before the one that runs.
    pub fn before(&self) -> &Before {
        &self.record.before
    }

    /// What has to be written into the file, until [`Self::written`].
    pub fn to_write(&self) -> Option<&Record> {
        self.unwritten.then_some(&self.record)
    }

    pub fn written(&mut self) {
        self.unwritten = false;
        self.unlock_is_written = self.record.first_unlock.is_some();
    }

    /// Whether the line is there while a vault is open. `now` is in seconds
    /// since 1970.
    pub fn is_there(&self, now: i64) -> bool {
        self.leads_to_the_page || self.is_wanted(now)
    }

    /// Whether it is the chosen place, because its page is open.
    pub fn leads_to_the_page(&self) -> bool {
        self.leads_to_the_page
    }

    fn is_wanted(&self, now: i64) -> bool {
        !self.silent
            && !self.record.over
            && self.unlock_is_written
            && self
                .record
                .first_unlock
                .is_some_and(|at| is_in_time(at, now))
    }

    /// A vault was unlocked.
    pub fn unlocked(&mut self, now: i64) {
        if self.silent {
            return;
        }
        if self.record.first_unlock.is_none() {
            self.record.first_unlock = Some(now);
            let highest = self.record.highest.take();
            self.record.highest = highest.max(Some(self.record.version.clone()));
            self.unwritten = true;
        }
        self.time_passes(now);
    }

    /// Ends the line when its time is over, so that no change of the clock
    /// brings it back.
    pub fn time_passes(&mut self, now: i64) {
        if self
            .record
            .first_unlock
            .is_some_and(|at| !is_in_time(at, now))
        {
            self.end();
        }
    }

    /// The page about this version was opened. The line stays as the chosen
    /// place until somebody leaves it, if it was there.
    pub fn page_opened(&mut self, now: i64) {
        self.leads_to_the_page = self.is_there(now);
        self.end();
    }

    /// The page was left, also because everything was locked.
    pub fn page_left(&mut self) {
        self.leads_to_the_page = false;
    }

    /// Somebody does not want the line.
    pub fn hidden(&mut self) {
        self.leads_to_the_page = false;
        self.end();
    }

    /// There is a version after this one.
    pub fn a_newer_one_is_there(&mut self) {
        self.end();
    }

    fn end(&mut self) {
        if !self.silent && !self.record.over {
            self.record.over = true;
            self.unwritten = true;
        }
    }
}

impl Record {
    /// Another version runs now, a newer one or an older one that was put back.
    fn followed_by(self, now: &Version) -> Self {
        // A version nobody has unlocked a vault with is none they had.
        let had = match self.first_unlock {
            Some(_) => Before::Version(self.version),
            None => self.before,
        };
        let before = match had {
            // What an older version had before, nobody knows.
            Before::Version(had) if had >= *now => Before::Unknown,
            had => had,
        };
        let is_seen = self.highest.as_ref().is_some_and(|highest| now <= highest);
        Self {
            // Without a version before it is a new installation still.
            over: is_seen || before == Before::None,
            before,
            first_unlock: None,
            highest: self.highest,
            version: now.clone(),
        }
    }
}

fn is_in_time(first_unlock: i64, now: i64) -> bool {
    let since = now.saturating_sub(first_unlock);
    (-PUT_RIGHT..STAYS).contains(&since)
}

mod as_text {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        version: &Version,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(version)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Version, D::Error> {
        let text = String::deserialize(deserializer)?;
        Version::parse(&text).map_err(serde::de::Error::custom)
    }
}

mod as_text_if_any {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        version: &Option<Version>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let text = version.as_ref().map(Version::to_string);
        text.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Version>, D::Error> {
        let text = Option::<String>::deserialize(deserializer)?;
        text.map(|text| Version::parse(&text).map_err(serde::de::Error::custom))
            .transpose()
    }
}

/// "none", "0.9", "unknown", or the version. A word of a later FerrisPass is
/// one nobody knows here.
mod as_words {
    use super::*;

    const NONE: &str = "none";
    const V0_9: &str = "0.9";
    const UNKNOWN: &str = "unknown";

    pub(super) fn serialize<S: Serializer>(
        before: &Before,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match before {
            Before::None => serializer.serialize_str(NONE),
            Before::V0_9 => serializer.serialize_str(V0_9),
            Before::Unknown => serializer.serialize_str(UNKNOWN),
            Before::Version(version) => serializer.collect_str(version),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Before, D::Error> {
        let text = String::deserialize(deserializer)?;
        Ok(match text.as_str() {
            NONE => Before::None,
            V0_9 => Before::V0_9,
            text => Version::parse(text).map_or(Before::Unknown, Before::Version),
        })
    }
}
