//! What the page about a version says to one person: the head, what is left to
//! do, what works differently, what is new, and the updates before.
//!
//! It depends on what is known of the version before and of the vaults that are
//! open. A sentence that is not true for whoever reads it is not there.

use chrono::NaiveDate;
use semver::Version;

use super::version::release;
use super::words::{Hole, OnlyFor, Open, Release, ThingId, Words};
use crate::i18n::Language;

/// The first version that writes down which one it is.
const FIRST_KNOWN: Version = Version::new(1, 0, 0);
/// So many of the updates before are on the page. All of them are on GitHub.
const EARLIER: usize = 6;

/// What is known of the version somebody had before this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// There was none: this is the first one on this Mac.
    None,
    /// A FerrisPass 0.9, which did not write down which one it was.
    V0_9,
    /// There was one, and nobody knows which: an older version was put back, or
    /// what was written down cannot be read.
    Unknown,
    /// The last one a vault was unlocked with.
    Version(Version),
}

/// What an open vault says about the rows that are not for everybody.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VaultFacts {
    /// What is deleted goes to its trash.
    pub trash: bool,
    /// It keeps earlier versions of its entries.
    pub earlier_versions: bool,
    /// It has a master password and not only a key file.
    pub master_password: bool,
    /// It has an entry for an SAP system.
    pub sap: bool,
    /// It is synced with SharePoint.
    pub sharepoint: bool,
}

/// What is said while everything is locked: nearly every vault has a master
/// password, and of the rest nobody knows.
const LOCKED: VaultFacts = VaultFacts {
    trash: false,
    earlier_versions: false,
    master_password: true,
    sap: false,
    sharepoint: false,
};

/// Who reads the page.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a> {
    pub language: Language,
    /// The open vaults, none while everything is locked.
    pub vaults: &'a [VaultFacts],
}

impl Reader<'_> {
    /// Whether there is an open vault for which all of it holds. One that has a
    /// trash beside another one on SharePoint is no vault with both.
    fn is_one_of(&self, only_for: &[OnlyFor]) -> bool {
        let holds = |condition: &OnlyFor, vault: &VaultFacts| match condition {
            OnlyFor::English => self.language == Language::English,
            OnlyFor::German => self.language == Language::German,
            OnlyFor::Trash => vault.trash,
            OnlyFor::EarlierVersions => vault.earlier_versions,
            OnlyFor::MasterPassword => vault.master_password,
            OnlyFor::Sap => vault.sap,
            OnlyFor::Sharepoint => vault.sharepoint,
            OnlyFor::Unknown => false,
        };
        let vaults: &[VaultFacts] = if self.vaults.is_empty() {
            &[LOCKED]
        } else {
            self.vaults
        };
        let fits = |vault: &VaultFacts| only_for.iter().all(|condition| holds(condition, vault));
        vaults.iter().any(fits)
    }

    fn read(&self, words: &Words) -> Option<String> {
        words.in_language(self.language).map(str::to_owned)
    }

    fn all(&self, words: &Option<Words>) -> Option<String> {
        words.as_ref().and_then(|words| self.read(words))
    }
}

/// The page about the version that runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub version: Version,
    pub head: Head,
    pub notices: Vec<Notice>,
    /// What is left to do, if no notice says it.
    pub to_do: Vec<String>,
    pub changed: Vec<Change>,
    pub things: Vec<BigThing>,
    pub rows: Vec<Line>,
    pub earlier: Vec<Earlier>,
}

/// What stands under the title, and with it whether Ferris is there. He is
/// not beside a security hole, nor beside something that could be lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    /// A new installation. He sits on the chest.
    Started,
    /// Much is different, and it is known that nothing else has to be said
    /// first. He carries the chest.
    Moved(String),
    /// Small corrections, and there is nothing to do. He holds a broom.
    Swept,
    /// The sentence of the version, without Ferris.
    Plain(String),
    /// The notice below says what matters.
    SecurityFirst,
    /// Everything since this version.
    Since(Version),
    /// Nobody has written anything about this version. It is a test build.
    Bare,
}

/// A closed security hole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// `None` when its words cannot be read. That there is one is said then
    /// by a title for any of them.
    pub title: Option<String>,
    pub text: Option<String>,
    /// What is left to do. The last notice has it.
    pub to_do: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub keys: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BigThing {
    pub id: Option<ThingId>,
    pub name: String,
    pub text: String,
    /// Whether it can be tried right now: not while everything is locked.
    pub has_button: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub label: String,
    pub text: String,
    pub open: Option<Open>,
}

/// One of the updates before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub version: Version,
    pub date: Option<NaiveDate>,
    pub headline: Option<String>,
    /// What unfolds, a sentence or two each. Without any it does not unfold.
    pub texts: Vec<Text>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    /// What it is about, for a sentence that does not say it itself.
    pub label: Option<String>,
    pub text: String,
}

/// The page about `running` for somebody who had `before`. `words` are those
/// of all versions, oldest first.
pub fn page(running: &Version, before: &Before, words: &[Release], reader: Reader<'_>) -> Page {
    let now = release(running);
    let until_now = || words.iter().filter(|words| words.version <= now);
    let since: Vec<&Release> = match before {
        // Somebody who starts with 1.0.3 has no use for what 1.0.3 repairs,
        // but for what FerrisPass can do.
        Before::None => until_now()
            .rfind(|words| !things(&[*words], &reader).is_empty())
            .into_iter()
            .collect(),
        Before::V0_9 => until_now()
            .filter(|words| words.version >= FIRST_KNOWN)
            .collect(),
        Before::Unknown => Vec::new(),
        Before::Version(before) => until_now()
            .filter(|words| words.version > release(before))
            .collect(),
    };
    // Nobody knows what came since, or it is a version from before anything
    // was written down: then it is about this one alone.
    let since = if since.is_empty() && *before != Before::None {
        until_now().filter(|words| words.version == now).collect()
    } else {
        since
    };
    let from_0_9 = || {
        let is_from_there = *before == Before::V0_9;
        let words = since.iter().filter(move |_| is_from_there);
        words.filter_map(|words| words.from_0_9.as_ref())
    };
    let is_an_update = *before != Before::None;

    let mut to_do = Vec::new();
    let mut notices = Vec::new();
    if is_an_update {
        let things_to_do = from_0_9().flat_map(|words| &words.to_do);
        for words in things_to_do.chain(since.iter().flat_map(|words| &words.to_do)) {
            push_new(&mut to_do, reader.read(words));
        }
        let holes = from_0_9().filter_map(|words| words.security.as_ref());
        for hole in holes.chain(since.iter().filter_map(|words| words.security.as_ref())) {
            notices.push(Notice {
                title: reader.all(&hole.title),
                text: reader.all(&hole.text),
                to_do: Vec::new(),
            });
        }
    }
    let head = match before {
        Before::None => Head::Started,
        Before::V0_9 if from_0_9().next().is_some() => from_0_9()
            .find_map(|words| reader.all(&words.sentence))
            .map_or(Head::Bare, Head::Plain),
        _ => match &since[..] {
            [] => Head::Bare,
            [one] => head_of(one, &reader),
            _ => match before {
                Before::Version(before) => Head::Since(before.clone()),
                Before::None | Before::V0_9 | Before::Unknown => Head::Bare,
            },
        },
    };
    if let Some(last) = notices.last_mut() {
        last.to_do = std::mem::take(&mut to_do);
    }

    Page {
        version: running.clone(),
        head,
        notices,
        to_do,
        changed: if is_an_update {
            changes(&since, &reader)
        } else {
            Vec::new()
        },
        things: things(&since, &reader),
        rows: rows(&since, &reader),
        earlier: until_now()
            .rev()
            .filter(|words| words.version < now)
            .filter(|words| since.iter().all(|shown| shown.version != words.version))
            .take(EARLIER)
            .map(|words| earlier(words, &reader))
            .collect(),
    }
}

/// The head of an update from the version right before. It goes by what this
/// reader gets to see: what works differently for somebody else is a small
/// version to them. That nothing is left to do is said only if there is
/// nothing for anybody.
fn head_of(words: &Release, reader: &Reader<'_>) -> Head {
    let one = [words];
    let is_different = !things(&one, reader).is_empty() || !changes(&one, reader).is_empty();
    let sentence = reader.all(&words.sentence);
    if words.security.is_some() {
        Head::SecurityFirst
    } else if !words.to_do.is_empty() {
        sentence.map_or(Head::Bare, Head::Plain)
    } else if is_different {
        sentence.map_or(Head::Bare, Head::Moved)
    } else {
        sentence.map_or(Head::Swept, Head::Plain)
    }
}

/// Of two sentences about the same keys only the newer one is still true.
fn changes(since: &[&Release], reader: &Reader<'_>) -> Vec<Change> {
    let mut all: Vec<Change> = Vec::new();
    for change in since.iter().flat_map(|words| &words.changed) {
        let Some(text) = reader.read(&change.text) else {
            continue;
        };
        if !reader.is_one_of(&change.only_for) {
            continue;
        }
        let keys = change.keys.clone();
        all.retain(|earlier| earlier.keys.is_none() || earlier.keys != keys);
        all.push(Change { keys, text });
    }
    all
}

fn things(since: &[&Release], reader: &Reader<'_>) -> Vec<BigThing> {
    let things = since.iter().flat_map(|words| &words.things);
    things
        .filter(|thing| reader.is_one_of(&thing.only_for))
        .filter_map(|thing| {
            Some(BigThing {
                id: thing.id,
                name: reader.read(&thing.name)?,
                text: reader.read(&thing.text)?,
                has_button: thing.id.is_some() && !reader.vaults.is_empty(),
            })
        })
        .collect()
}

fn rows(since: &[&Release], reader: &Reader<'_>) -> Vec<Line> {
    let rows = since.iter().flat_map(|words| &words.rows);
    rows.filter(|row| reader.is_one_of(&row.only_for))
        .filter_map(|row| {
            Some(Line {
                label: reader.read(&row.label)?,
                text: reader.read(&row.text)?,
                open: row.open.filter(|_| !reader.vaults.is_empty()),
            })
        })
        .collect()
}

fn earlier(words: &Release, reader: &Reader<'_>) -> Earlier {
    let hole = words.security.as_ref();
    let hole = hole.and_then(|hole| Some(Text::alone(reader.all(&hole.text)?)));
    let one = [words];
    let things = things(&one, reader).into_iter().map(|thing| Text {
        label: Some(thing.name),
        text: thing.text,
    });
    // A thing is worth nothing without its name. The others are whole sentences.
    let rows = rows(&one, reader)
        .into_iter()
        .map(|row| Text::alone(row.text));
    Earlier {
        version: words.version.clone(),
        date: words.date.map(|day| day.0),
        headline: reader.all(&words.headline),
        texts: hole.into_iter().chain(things).chain(rows).collect(),
    }
}

impl Text {
    fn alone(text: String) -> Self {
        Self { label: None, text }
    }
}

/// What a version brings that is not installed yet. Words only: its pictures
/// and its buttons come with it. What works differently is not said either,
/// because it does not yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brings {
    /// How many security holes it closes. The signed manifest says so.
    pub holes: usize,
    /// What is known about them.
    pub about_the_holes: Vec<String>,
    pub to_do: Vec<String>,
    pub rows: Vec<Line>,
}

/// What `offered` brings to whoever runs `running`: also what the versions
/// between the two have brought. `words` came with the signed manifest.
pub fn brings(
    running: &Version,
    offered: &Version,
    words: &[Release],
    reader: Reader<'_>,
) -> Brings {
    let since = between(running, offered, words);
    let holes: Vec<&Hole> = since
        .iter()
        .filter_map(|words| words.security.as_ref())
        .collect();
    let mut to_do = Vec::new();
    for words in since.iter().flat_map(|words| &words.to_do) {
        push_new(&mut to_do, reader.read(words));
    }
    let things = things(&since, &reader).into_iter().map(|thing| Line {
        label: thing.name,
        text: thing.text,
        open: None,
    });
    let rows = rows(&since, &reader)
        .into_iter()
        .map(|row| Line { open: None, ..row });
    Brings {
        holes: holes.len(),
        about_the_holes: holes
            .iter()
            .filter_map(|hole| reader.all(&hole.still_open))
            .collect(),
        to_do,
        rows: things.chain(rows).collect(),
    }
}

/// Whether `offered` closes a security hole `running` has.
pub fn closes_a_hole(running: &Version, offered: &Version, words: &[Release]) -> bool {
    between(running, offered, words)
        .iter()
        .any(|words| words.security.is_some())
}

/// Only what is newer than this version and no newer than the one on offer.
fn between<'a>(running: &Version, offered: &Version, words: &'a [Release]) -> Vec<&'a Release> {
    let (running, offered) = (release(running), release(offered));
    words
        .iter()
        .filter(|words| words.version > running && words.version <= offered)
        .collect()
}

fn push_new(to: &mut Vec<String>, text: Option<String>) {
    if let Some(text) = text
        && !to.contains(&text)
    {
        to.push(text);
    }
}

#[cfg(test)]
#[path = "page_tests.rs"]
mod tests;
