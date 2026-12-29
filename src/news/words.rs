//! The words of each version: what FerrisPass tells people about it.
//!
//! They are in `news/` at the root of the repository, one file for each
//! version, with English and German side by side. The app has all of them
//! inside. The release build also puts the last ones into the signed
//! `update.json`, so that a version can be described before it is installed.
//! `news/README.md` says how to write them.
//!
//! Both are read here, and one from the network is read with care although it
//! is signed: it can come from a later FerrisPass that knows more. What cannot
//! be read is left out, the rest stays. Two things are never left out quietly.
//! A row whose condition cannot be read is dropped, because nobody could say
//! for whom it is true. A security hole that cannot be read still counts as
//! one. No address is ever taken from there.

use chrono::NaiveDate;
use semver::Version;
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::domain::shows_nothing;
use crate::i18n::Language;

/// The files in `news/`. A test checks that none is missing.
const INSIDE: &[(&str, &str)] = &[
    ("0.9.4", include_str!("../../news/0.9.4.json")),
    ("0.9.5", include_str!("../../news/0.9.5.json")),
    ("0.9.6", include_str!("../../news/0.9.6.json")),
    ("1.0.0", include_str!("../../news/1.0.0.json")),
    ("1.0.1", include_str!("../../news/1.0.1.json")),
];

/// So many versions are read of a manifest. An installed app never learns to
/// read more, and somebody can be far behind: a security hole that was closed
/// long ago still has to be found.
const RELEASES: usize = 60;
/// So many rows and sentences are read of one version.
const MOST: usize = 12;
/// The longest sentence or two that are shown, in letters.
const LONGEST: usize = 400;
/// The same for a title and for a word in front of a row.
const LONGEST_NAME: usize = 80;

/// The words of all versions inside this app, oldest first.
pub fn inside() -> Vec<Release> {
    let mut all: Vec<Release> = INSIDE
        .iter()
        .filter_map(|(_, text)| serde_json::from_str(text).ok())
        .collect();
    all.sort_by(|one, other| one.version.cmp(&other.version));
    all
}

/// The words that came with an update, oldest first. Of two about the same
/// version the first counts.
pub fn from_manifest(news: Value) -> Vec<Release> {
    let mut all: Vec<Release> = list(news, RELEASES);
    all.sort_by(|one, other| one.version.cmp(&other.version));
    all.dedup_by(|later, earlier| later.version == earlier.version);
    all
}

/// What is said about one version.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Release {
    /// Always a release and never a test build of one.
    #[serde(deserialize_with = "a_release")]
    #[serde(serialize_with = "as_text")]
    pub version: Version,
    /// The day of its tag. Missing until there is one.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<Day>,
    /// The version in a few words, for the list of earlier updates.
    #[serde(default, deserialize_with = "name")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headline: Option<Words>,
    /// Stands under the title. A version without one is a small one.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence: Option<Words>,
    /// Only for whoever comes from 0.9, which did not write down which
    /// version it was.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_0_9: Option<From09>,
    /// The security hole it closes.
    #[serde(default, deserialize_with = "hole")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<Hole>,
    /// What is left to do after the update, sentence by sentence.
    #[serde(default, deserialize_with = "lenient_list")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to_do: Vec<Words>,
    /// What works differently now.
    #[serde(default, deserialize_with = "lenient_list")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<Changed>,
    /// Two things worth trying at most, each with a picture.
    #[serde(default, deserialize_with = "lenient_list")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub things: Vec<Thing>,
    /// Everything else, a sentence or two for each.
    #[serde(default, deserialize_with = "lenient_list")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct From09 {
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentence: Option<Words>,
    #[serde(default, deserialize_with = "hole")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub security: Option<Hole>,
    #[serde(default, deserialize_with = "lenient_list")]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to_do: Vec<Words>,
}

/// A security hole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Hole {
    #[serde(default, deserialize_with = "name")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<Words>,
    /// What could happen and what could not, once it is closed.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<Words>,
    /// The same for whoever has not installed the version yet.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub still_open: Option<Words>,
}

/// Something that works differently now.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Changed {
    /// As the key bindings write them, such as `cmd-shift-c`. They stand in
    /// front of the sentence.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    pub text: Words,
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_for: Vec<OnlyFor>,
}

/// Something worth trying.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Thing {
    /// Its picture and its button.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<ThingId>,
    #[serde(deserialize_with = "a_name")]
    pub name: Words,
    pub text: Words,
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_for: Vec<OnlyFor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThingId {
    QuickAccess,
    Security,
}

/// One more thing, in a sentence or two.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Row {
    #[serde(deserialize_with = "a_name")]
    pub label: Words,
    pub text: Words,
    #[serde(default)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only_for: Vec<OnlyFor>,
    /// What its button opens.
    #[serde(default, deserialize_with = "lenient")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Open {
    /// The page of a vault in the settings.
    EmergencySheet,
    /// The page General in the settings.
    TextSize,
}

/// For whom something is true. All of them have to hold, and for one vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlyFor {
    English,
    German,
    /// A vault that is open puts what is deleted into its trash.
    Trash,
    /// It keeps earlier versions of its entries.
    EarlierVersions,
    /// It has a master password and not only a key file.
    MasterPassword,
    /// It has an entry for an SAP system.
    Sap,
    /// It is synced with SharePoint.
    Sharepoint,
    /// A condition of a later FerrisPass.
    #[serde(other)]
    Unknown,
}

/// A text in both languages. One that is only true in one language has only
/// that one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Words {
    #[serde(skip_serializing_if = "Option::is_none")]
    de: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    en: Option<String>,
}

impl Words {
    pub fn in_language(&self, language: Language) -> Option<&str> {
        match language {
            Language::German => self.de.as_deref(),
            Language::English => self.en.as_deref(),
        }
    }

    /// Those of its languages that are no longer than a name may be. The other
    /// one is as good as missing.
    fn if_a_name(self) -> Option<Self> {
        let fits = |text: &String| text.chars().nth(LONGEST_NAME).is_none();
        let words = Self {
            de: self.de.filter(fits),
            en: self.en.filter(fits),
        };
        (words.de.is_some() || words.en.is_some()).then_some(words)
    }
}

impl<'de> Deserialize<'de> for Words {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let text = |language: Language| readable(value.get(language.code())?.as_str()?);
        let words = Self {
            de: text(Language::German),
            en: text(Language::English),
        };
        if words.de.is_none() && words.en.is_none() {
            return Err(D::Error::custom("no words"));
        }
        Ok(words)
    }
}

/// A text as it is, or none at all: half a sentence can say the opposite of
/// the whole one. Neither may it hold a sign that nobody sees, above all none
/// that turns the writing direction.
fn readable(text: &str) -> Option<String> {
    let text = text.trim_matches(shows_nothing);
    let room = LONGEST * char::MAX_LEN_UTF8;
    if text.is_empty() || text.len() > room || text.chars().nth(LONGEST).is_some() {
        return None;
    }
    let is_space = |c| matches!(c, ' ' | '\u{a0}' | '\u{202f}');
    let hides = text.chars().any(|c| shows_nothing(c) && !is_space(c));
    (!hides).then(|| text.to_owned())
}

/// The day of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day(pub NaiveDate);

const DAY: &str = "%Y-%m-%d";

impl<'de> Deserialize<'de> for Day {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        NaiveDate::parse_from_str(&text, DAY)
            .map(Self)
            .map_err(D::Error::custom)
    }
}

impl Serialize for Day {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0.format(DAY))
    }
}

fn a_release<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Version, D::Error> {
    let version = Version::parse(&String::deserialize(deserializer)?).map_err(D::Error::custom)?;
    if version == super::version::release(&version) {
        Ok(version)
    } else {
        Err(D::Error::custom("words are for a release"))
    }
}

fn as_text<S: Serializer>(version: &Version, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(version)
}

/// What cannot be read is not there.
fn lenient<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).ok())
}

fn lenient_list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(list(Value::deserialize(deserializer)?, MOST))
}

fn list<T: DeserializeOwned>(value: Value, most: usize) -> Vec<T> {
    let Value::Array(items) = value else {
        return Vec::new();
    };
    items
        .into_iter()
        .take(most)
        .filter_map(|item| serde_json::from_value(item).ok())
        .collect()
}

/// A hole that says nothing readable is one all the same.
fn hole<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Hole>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Null | Value::Bool(false) => None,
        value => Some(serde_json::from_value(value).unwrap_or_default()),
    })
}

fn a_name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Words, D::Error> {
    let words = Words::deserialize(deserializer)?.if_a_name();
    words.ok_or_else(|| D::Error::custom("too long for a name"))
}

fn name<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Words>, D::Error> {
    let words: Option<Words> = lenient(deserializer)?;
    Ok(words.and_then(Words::if_a_name))
}

#[cfg(test)]
#[path = "words_tests.rs"]
pub(super) mod tests;
