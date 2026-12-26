//! What an entry holds, taken apart into what can change on its own.
//!
//! Two versions are the same when all their parts are. What programs write by
//! themselves is no part: generated plugin data, markers, the protection of an
//! attachment and of the usual five fields, and the two ways to write down
//! that nothing is set. Neither is what the open vault has and its file not.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDateTime;
use keepass::db::{AutoType, Color, CustomDataValue, EntryRef, Value, fields};
use sha2::{Digest as _, Sha256};
use uuid::Uuid;

use super::common::Story;
use super::{
    Contents, DEFAULT_ENTRY_ICON, IconShown, Side, compared_key, expiry_in_force,
    keepassxc_default_autotype,
};

/// One part of an entry. `S` is `&str` while two versions are compared and
/// `String` where a decision about them is kept.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(test, derive(Debug))]
pub(super) enum Part<S> {
    Field(S),
    /// Whether an own field is hidden. There only if it is.
    Hidden(S),
    /// All fields that make one-time codes, whichever program wrote them. The
    /// key of one side with the settings of the other gives wrong codes.
    OneTimeKey,
    /// All fields of a passkey, for the same reason.
    Passkey,
    Tags,
    Attachment(S),
    Icon,
    Typing,
    TextColor,
    BackgroundColor,
    OtherUrl,
    PasswordQuality,
    Expires,
    PluginData(S),
}

impl Part<&str> {
    pub(super) fn owned(self) -> Part<String> {
        match self {
            Self::Field(key) => Part::Field(key.to_string()),
            Self::Hidden(key) => Part::Hidden(key.to_string()),
            Self::Attachment(name) => Part::Attachment(name.to_string()),
            Self::PluginData(key) => Part::PluginData(key.to_string()),
            Self::OneTimeKey => Part::OneTimeKey,
            Self::Passkey => Part::Passkey,
            Self::Tags => Part::Tags,
            Self::Icon => Part::Icon,
            Self::Typing => Part::Typing,
            Self::TextColor => Part::TextColor,
            Self::BackgroundColor => Part::BackgroundColor,
            Self::OtherUrl => Part::OtherUrl,
            Self::PasswordQuality => Part::PasswordQuality,
            Self::Expires => Part::Expires,
        }
    }
}

/// What one part holds. It has no `Debug`: this is what somebody keeps in a
/// password manager.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Held<'a> {
    Text(&'a str),
    Texts(BTreeMap<&'a str, &'a str>),
    Names(BTreeSet<&'a str>),
    Digest([u8; 32]),
    Icon(usize),
    /// A picture this file refers to and does not hold.
    MissingPicture(Uuid),
    Typing(Typing<'a>),
    Color([u8; 3]),
    Switch(bool),
    Time(NaiveDateTime),
    Data(&'a [u8]),
}

type Typing<'a> = (bool, Option<&'a str>, bool, Vec<(&'a str, &'a str)>);

pub(super) type Parts<'a> = BTreeMap<Part<&'a str>, Held<'a>>;

const USUAL: [&str; 5] = [
    fields::TITLE,
    fields::USERNAME,
    fields::PASSWORD,
    fields::URL,
    fields::NOTES,
];

pub(super) fn is_usual(key: &str) -> bool {
    USUAL.contains(&key)
}

/// The counter of a one-time key that has no clock.
const COUNTER: &str = "HmacOtp-Counter";

/// Whether somebody has decided if this field is hidden. What the others say
/// about that is up to the program that wrote them.
pub(super) fn has_a_cover_of_its_own(key: &str) -> bool {
    matches!(part_of_field(key), Part::Field(key) if !is_usual(key))
}

/// Which part a field belongs to.
pub(super) fn part_of_field(key: &str) -> Part<&str> {
    // The counter goes up with every code, so it is not the key.
    let one_time = key == fields::OTP
        || ["TOTP Seed", "TOTP Settings"].contains(&key)
        || key.starts_with("TimeOtp-")
        || (key.starts_with("HmacOtp-") && key != COUNTER);
    if one_time {
        Part::OneTimeKey
    } else if key.starts_with("KPEX_PASSKEY_") {
        Part::Passkey
    } else {
        Part::Field(key)
    }
}

/// Whether a field is still there when the file is read again. The library
/// leaves out one with nothing in it, and one with blanks alone, unless those
/// are encrypted. A new entry has such fields in memory, and next to its own
/// copy they would look like something somebody has changed.
pub(crate) fn is_kept(value: &Value<String>) -> bool {
    let text = value.get();
    if value.is_protected() {
        !text.is_empty()
    } else {
        !text.trim().is_empty()
    }
}

/// Whether a field is hidden. One with nothing in it is not: the file has no
/// such field.
pub(super) fn is_hidden(value: &Value<String>) -> bool {
    value.is_protected() && is_kept(value)
}

/// Whether there is something for the other side's cover to hide.
pub(super) fn is_open(value: &Value<String>) -> bool {
    !value.is_protected() && is_kept(value)
}

/// Those that stand in fields. All that can be a secret is among them.
pub(super) fn parts_in_fields<'a>(version: &'a EntryRef<'_>) -> Parts<'a> {
    let mut parts = Parts::new();
    for (key, value) in version.fields.iter().filter(|(_, value)| is_kept(value)) {
        let text = value.get().as_str();
        match part_of_field(key) {
            Part::Field(key) => {
                parts.insert(Part::Field(key), Held::Text(text));
                if value.is_protected() && !is_usual(key) {
                    parts.insert(Part::Hidden(key), Held::Switch(true));
                }
            }
            unit => {
                let held = parts.entry(unit).or_insert(Held::Texts(BTreeMap::new()));
                if let Held::Texts(texts) = held {
                    texts.insert(key, text);
                }
            }
        }
    }
    parts
}

/// The parts of one version, with what is known of the contents of the
/// database it is from.
pub(super) fn parts<'a>(version: &'a EntryRef<'_>, contents: &mut Contents) -> Parts<'a> {
    let mut parts = parts_in_fields(version);
    if !version.tags.is_empty() {
        let tags = version.tags.iter().map(String::as_str).collect();
        parts.insert(Part::Tags, Held::Names(tags));
    }
    for (name, attachment) in version.named_attachments() {
        let digest = contents.attachments.entry(attachment.id());
        let digest = digest.or_insert_with(|| Sha256::digest(attachment.data.get()).into());
        parts.insert(Part::Attachment(name), Held::Digest(*digest));
    }
    if let Some(icon) = icon(version, contents) {
        parts.insert(Part::Icon, icon);
    }
    let typing = version.autotype.as_ref();
    if let Some(typing) = typing.filter(|typing| **typing != keepassxc_default_autotype()) {
        parts.insert(Part::Typing, Held::Typing(typing_of(typing)));
    }
    let mut color = |part, color: &Option<Color>| {
        if let Some(color) = color {
            parts.insert(part, Held::Color([color.r, color.g, color.b]));
        }
    };
    color(Part::TextColor, &version.foreground_color);
    color(Part::BackgroundColor, &version.background_color);
    let url = version.override_url.as_deref();
    if let Some(url) = url.filter(|url| !url.is_empty()) {
        parts.insert(Part::OtherUrl, Held::Text(url));
    }
    if version.quality_check == Some(false) {
        parts.insert(Part::PasswordQuality, Held::Switch(false));
    }
    if let Some(at) = expiry_in_force(&version.times) {
        parts.insert(Part::Expires, Held::Time(at));
    }
    for (key, item) in &version.custom_data {
        if !compared_key(key) {
            continue;
        }
        let held = match &item.value {
            Some(CustomDataValue::String(text)) => Held::Text(text),
            Some(CustomDataValue::Binary(bytes)) => Held::Data(bytes),
            None => Held::Switch(false),
        };
        parts.insert(Part::PluginData(key), held);
    }
    parts
}

fn icon(version: &EntryRef<'_>, contents: &mut Contents) -> Option<Held<'static>> {
    let custom = version.custom_icon();
    let shown = IconShown::of(version.icon(), custom.as_deref(), DEFAULT_ENTRY_ICON);
    match (shown, &custom) {
        (IconShown::Default, _) => None,
        (IconShown::BuiltIn(index), _) => Some(Held::Icon(index)),
        (IconShown::Unresolved(id), _) => Some(Held::MissingPicture(id.uuid())),
        (IconShown::Picture(picture), icon) => {
            let digest = || Sha256::digest(&picture).into();
            let digest = icon.as_ref().map_or_else(digest, |icon| {
                *contents
                    .pictures
                    .entry(icon.id())
                    .or_insert_with(|| Sha256::digest(&icon.data).into())
            });
            Some(Held::Digest(digest))
        }
    }
}

fn typing_of(typing: &AutoType) -> Typing<'_> {
    let windows = typing.associations.iter();
    (
        typing.enabled,
        typing.default_sequence.as_deref(),
        typing.data_transfer_obfuscation.unwrap_or(false),
        windows
            .map(|one| (one.window.as_str(), one.sequence.as_str()))
            .collect(),
    )
}

/// Whether nobody may be left without a word about what this part held: the
/// password, what makes one-time codes, a passkey, and every field that is
/// hidden in one of these versions.
pub(super) fn is_secret(part: Part<&str>, versions: &[&EntryRef<'_>]) -> bool {
    match part {
        Part::OneTimeKey | Part::Passkey => true,
        Part::Field(key) => {
            key == fields::PASSWORD
                || versions
                    .iter()
                    .filter_map(|version| version.fields.get(key))
                    .any(is_hidden)
        }
        _ => false,
    }
}

/// How two versions become one.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Mix<S> {
    /// Which side each part that differs comes from.
    pub picks: BTreeMap<Part<S>, Side>,
    /// The tags, where both sides have changed them. Those changes go
    /// together.
    pub tags: Option<Vec<String>>,
}

impl<S> Default for Mix<S> {
    fn default() -> Self {
        Self {
            picks: BTreeMap::new(),
            tags: None,
        }
    }
}

impl<S> Mix<S> {
    /// The side that lacks nothing the other one has changed.
    pub(super) fn one_side(&self) -> Option<Side> {
        if self.tags.is_some() {
            return None;
        }
        let all_from = |side| self.picks.values().all(|from| *from == side);
        [Side::Local, Side::Remote]
            .into_iter()
            .find(|side| all_from(*side))
    }
}

/// What comes out of [`weigh`].
pub(super) struct Weighed<'a> {
    pub mix: Mix<&'a str>,
    /// What a person has to decide.
    pub asked: BTreeSet<Part<&'a str>>,
}

/// Every part that is not the same on both sides.
pub(super) fn differing<'a>(ours: &Parts<'a>, theirs: &Parts<'a>) -> Vec<Part<&'a str>> {
    let every: BTreeSet<Part<&'a str>> = ours.keys().chain(theirs.keys()).copied().collect();
    let differs = |part: &Part<&'a str>| ours.get(part) != theirs.get(part);
    every.into_iter().filter(differs).collect()
}

/// Bring together what each side has made of what the other one knew.
///
/// What only one side has changed comes from that side. Where both have
/// changed one part to two things, or have taken two things knowing the other
/// one, a secret is asked about. Everything else goes by the `later` side, and
/// is asked about if no time tells.
///
/// So does everything of which `about` tells nothing. A secret is asked about
/// there too. But if only one side has been `changed` since the two copies were
/// last the same, it comes from that one.
pub(super) fn weigh<'a>(
    [ours, theirs]: [&Parts<'a>; 2],
    (later, changed): (Option<Side>, Option<Side>),
    secret: &dyn Fn(Part<&str>) -> bool,
    mut about: impl FnMut(Part<&'a str>, bool) -> Option<Story<'a>>,
) -> Weighed<'a> {
    let mut picks: BTreeMap<Part<&'a str>, Side> = BTreeMap::new();
    let mut tags = None;
    let mut asked: BTreeSet<Part<&'a str>> = BTreeSet::new();
    for part in differing(ours, theirs) {
        let is_secret = secret(part);
        let side = match about(part, is_secret) {
            Some(Story {
                ahead: Some(side), ..
            }) => Some(side),
            // Codes of one key were made on both devices.
            _ if part == Part::Field(COUNTER) => Some(further(ours, theirs)),
            Some(story) if part == Part::Tags => {
                let had = story.had.as_ref();
                tags = Some(tags_together(had, ours.get(&part), theirs.get(&part)));
                continue;
            }
            Some(_) => later.filter(|_| !is_secret),
            None => changed.or(later.filter(|_| !is_secret)),
        };
        match side {
            Some(side) => drop(picks.insert(part, side)),
            None => drop(asked.insert(part)),
        }
    }
    let mix = Mix { picks, tags };
    Weighed { mix, asked }.with_what_belongs_to_it()
}

impl Part<&str> {
    /// A password belongs to its user name. Somebody who has to choose between
    /// two of them chooses between two ways to sign in. Whether a field is
    /// hidden goes with what it holds, or a hidden value would come out open.
    /// And a counter goes with its key.
    fn belongs_to(&self) -> Option<Self> {
        match self {
            Part::Field(fields::USERNAME) => Some(Part::Field(fields::PASSWORD)),
            Part::Field(COUNTER) => Some(Part::OneTimeKey),
            Part::Hidden(key) => Some(Part::Field(key)),
            _ => None,
        }
    }
}

impl<'a> Weighed<'a> {
    /// What comes out if each part that is asked about is from the side that
    /// got it `later`. What belongs together comes from one side. Nothing, if
    /// that says nothing about one of them.
    pub(super) fn by_what_came_later(
        &self,
        mut later: impl FnMut(Part<&'a str>) -> Option<Side>,
    ) -> Option<Mix<&'a str>> {
        let picks = self.asked.iter().map(|part| {
            let owner = part.belongs_to().filter(|owner| self.asked.contains(owner));
            Some((*part, later(owner.unwrap_or(*part))?))
        });
        let picks: Vec<_> = picks.collect::<Option<_>>()?;
        let mut mix = self.mix.clone();
        mix.picks.extend(picks);
        Some(mix)
    }

    /// Ask about these parts too.
    pub(super) fn ask(mut self, parts: &[Part<&'a str>]) -> Self {
        for part in parts {
            self.mix.picks.remove(part);
        }
        self.asked.extend(parts);
        self.with_what_belongs_to_it()
    }

    /// What belongs to something that is asked about is asked about with it.
    fn with_what_belongs_to_it(mut self) -> Self {
        let Mix { picks, .. } = &mut self.mix;
        let belongs = |part: &Part<&'a str>| {
            let to = part.belongs_to();
            to.is_some_and(|to| self.asked.contains(&to))
        };
        let with: Vec<_> = picks.keys().copied().filter(belongs).collect();
        for part in &with {
            picks.remove(part);
        }
        self.asked.extend(with);
        // Nobody is asked about the cover of a value that is settled. It would
        // look like a question about the value.
        let covered = |part: &Part<&'a str>| {
            let hidden = matches!(part, Part::Hidden(_)).then_some(*part)?;
            Some((hidden, *picks.get(&hidden.belongs_to()?)?))
        };
        let settled: Vec<_> = self.asked.iter().filter_map(covered).collect();
        for (part, side) in settled {
            self.asked.remove(&part);
            picks.insert(part, side);
        }
        let key = picks.get(&Part::OneTimeKey).copied();
        if let (Some(key), Some(side)) = (key, picks.get_mut(&Part::Field(COUNTER))) {
            *side = key;
        }
        self
    }
}

/// The side whose counter is the higher one. A code from before it works
/// nowhere any more.
fn further(ours: &Parts<'_>, theirs: &Parts<'_>) -> Side {
    let [ours, theirs] = [ours, theirs].map(|side| match side.get(&Part::Field(COUNTER)) {
        Some(Held::Text(text)) => text.trim().parse::<u64>().ok(),
        _ => None,
    });
    if ours >= theirs {
        Side::Local
    } else {
        Side::Remote
    }
}

/// The tags after both sides have changed them: all that one of them has
/// added, without those one of them has taken away. Sorted, so both devices
/// come to the same list.
fn tags_together(
    had: Option<&Held<'_>>,
    ours: Option<&Held<'_>>,
    theirs: Option<&Held<'_>>,
) -> Vec<String> {
    let names = |held: Option<&Held<'_>>| -> BTreeSet<String> {
        match held {
            Some(Held::Names(names)) => names.iter().map(ToString::to_string).collect(),
            _ => BTreeSet::new(),
        }
    };
    let [had, ours, theirs] = [names(had), names(ours), names(theirs)];
    let every = ours.union(&theirs);
    every
        .filter(|tag| (ours.contains(*tag) && theirs.contains(*tag)) || !had.contains(*tag))
        .cloned()
        .collect()
}
