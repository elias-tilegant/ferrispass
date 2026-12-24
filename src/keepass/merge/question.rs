//! What a person is asked about two copies of a vault, and what they answer.
//!
//! Data only. Nothing here knows how it is drawn, no text is in a language,
//! and nothing prints what a vault holds.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use chrono::NaiveDateTime;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{ConflictReport, Side};

/// What the caller knows and the two files do not say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// When this copy and the other one were last the same, by the clock of
    /// this Mac. Used where the versions say nothing: no common version is
    /// left, or another program has deleted something.
    pub together: Option<NaiveDateTime>,
    /// Questions that were put and not answered. They stay questions, also
    /// when a time would settle them by now, until both sides hold the same
    /// or one side knows the other.
    pub open: HashSet<Thing>,
}

/// What a question is about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Thing {
    Entry(Uuid),
    Folder(Uuid),
    Setting(Setting),
}

/// The settings of a vault, as far as each has a time of its own in the file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Setting {
    Name,
    Description,
    DefaultUser,
    Trash,
    Templates,
    /// Number, size and age of earlier versions, the color, the hidden fields
    /// and the reminders about the key. They share one time in the file.
    Rest,
    /// The name of a picture somebody has added.
    IconName(Uuid),
    /// One value another program keeps in the vault.
    OtherProgram(String),
}

/// Something for each side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Both<T> {
    pub here: T,
    pub there: T,
}

impl<T> Both<T> {
    pub(super) fn of([here, there]: [T; 2]) -> Self {
        Self { here, there }
    }

    pub fn on(&self, side: Side) -> &T {
        match side {
            Side::Local => &self.here,
            Side::Remote => &self.there,
        }
    }
}

/// Why a question is asked, and the times that belong to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Why {
    pub reason: Reason,
    pub times: Both<Option<NaiveDateTime>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    SameTime,
    NoTime(Which),
    /// Dated further ahead than two clocks can be apart.
    Future(Which),
    /// Both sides have a time, and both have changed it since they were last
    /// the same. The later one need not be the right one.
    BothChanged,
    /// It would be settled by now. Somebody was asked before that.
    StillOpen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Here,
    There,
    BothSides,
}

impl Which {
    pub(super) fn of(sides: [bool; 2]) -> Option<Self> {
        match sides {
            [true, true] => Some(Self::BothSides),
            [true, false] => Some(Self::Here),
            [false, true] => Some(Self::There),
            [false, false] => None,
        }
    }
}

/// Changed or taken out of the trash on one side, deleted for good on the
/// other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deletion {
    /// The side that has deleted it. Taking that side puts it into the trash.
    pub on: Side,
    pub at: Option<NaiveDateTime>,
    /// When the other side has changed it.
    pub changed: Option<NaiveDateTime>,
    /// `false` in a vault whose trash is switched off. There it is deleted.
    pub to_trash: bool,
    /// How many entries the answer is about: those in a folder, or one.
    pub entries: usize,
}

/// One question. An answer is a side, and counts for everything in
/// `differences` and for nothing else.
#[derive(Clone, PartialEq, Eq)]
pub struct Question {
    pub thing: Thing,
    /// The title of the entry or the name of the folder on this side. Of a
    /// setting only what the file calls it: the icon or the key.
    pub name: String,
    /// The folders above it on this side, from the top.
    pub folders: Vec<String>,
    /// What is in it differs.
    pub content: Option<Why>,
    /// The folder it is in differs. If only this is set, only the folder is
    /// asked about.
    pub place: Option<Why>,
    pub deleted: Option<Deletion>,
    /// What the answer decides. The folder first, then what is secret.
    pub differences: Vec<Difference>,
    /// Everything else that is set, as it is going to be with either answer.
    pub settled: Vec<(What, Shown)>,
    /// Whether the version of a side stays among the earlier ones if the other
    /// side is taken.
    pub other_stays: Both<bool>,
    /// What each side holds, as a number that says nothing outside of this
    /// run of the program.
    pub(super) marks: Both<u64>,
}

/// For counts and for groups in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Secret,
    Other,
}

impl Question {
    pub fn kind(&self) -> Kind {
        if self.differences.iter().any(Difference::is_secret) {
            Kind::Secret
        } else {
            Kind::Other
        }
    }

    /// The side with the later time, where both times are known.
    pub fn later(&self) -> Option<Side> {
        let why = self.content.or(self.place)?;
        super::timestamp_winner(why.times.here, why.times.there)
    }

    /// Which side is another one now than it was in this earlier question
    /// about the same thing. An answer to that one still counts if neither is.
    pub fn changed_since(&self, earlier: &Self) -> Both<bool> {
        Both {
            here: self.marks.here != earlier.marks.here,
            there: self.marks.there != earlier.marks.there,
        }
    }
}

impl fmt::Debug for Question {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what: Vec<&What> = self.differences.iter().map(|one| &one.what).collect();
        formatter
            .debug_struct("Question")
            .field("thing", &self.thing)
            .field("content", &self.content)
            .field("place", &self.place)
            .field("deleted", &self.deleted)
            .field("differences", &what)
            .field("other_stays", &self.other_stays)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Difference {
    pub what: What,
    pub values: Both<Shown>,
}

impl Difference {
    pub fn is_secret(&self) -> bool {
        let is_hidden = |shown: &Shown| matches!(shown, Shown::Text(text) if text.is_hidden());
        matches!(self.what, What::Password | What::OneTimeKey | What::Passkey)
            || is_hidden(&self.values.here)
            || is_hidden(&self.values.there)
    }
}

impl fmt::Debug for Difference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Difference({:?})", self.what)
    }
}

/// Which value is meant. In the order a page lists them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum What {
    /// The folder something is in.
    Folder,
    Password,
    OneTimeKey,
    Passkey,
    /// The title of an entry, the name of a folder, of a vault or of an icon.
    Name,
    User,
    Website,
    Notes,
    Expires,
    Tags,
    /// An own field, with its name.
    Own(String),
    Attachments,
    Icon,
    TypingOn,
    TypingSequence,
    TypingWindows,
    TypingInTwoWays,
    TextColor,
    BackgroundColor,
    /// The address that is opened in place of the website.
    OtherUrl,
    PasswordQuality,
    Searchable,
    /// Data of other programs that nobody can read here.
    OtherPrograms,
    Description,
    DefaultUser,
    TrashOn,
    TrashFolder,
    TemplatesFolder,
    EarlierVersions,
    EarlierVersionsSize,
    EarlierVersionsDays,
    Color,
    HiddenFields,
    KeyReminderDays,
    KeyForcedDays,
}

/// A value, ready to be drawn. The words come from whoever draws it.
#[derive(Clone, PartialEq, Eq)]
pub enum Shown {
    NotSet,
    Text(Text),
    Time(NaiveDateTime),
    Switch(bool),
    /// A switch that is left to the folder above.
    AsAbove,
    Number(u64),
    /// In bytes.
    Size(u64),
    Unlimited,
    /// The folders from the top. Empty for the top itself.
    Folder(Vec<String>),
    Names(Vec<String>),
    Attachments {
        count: usize,
        /// Name and size of those the two sides do not share.
        differing: Vec<(String, usize)>,
    },
    StandardIcon,
    BuiltInIcon(usize),
    Picture(Arc<[u8]>),
    Color([u8; 3]),
    /// It is there, and nobody can read it.
    Present,
}

/// Only what kind of value it is.
impl fmt::Debug for Shown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NotSet => "NotSet",
            Self::Text(_) => "Text",
            Self::Time(_) => "Time",
            Self::Switch(_) => "Switch",
            Self::AsAbove => "AsAbove",
            Self::Number(_) => "Number",
            Self::Size(_) => "Size",
            Self::Unlimited => "Unlimited",
            Self::Folder(_) => "Folder",
            Self::Names(_) => "Names",
            Self::Attachments { .. } => "Attachments",
            Self::StandardIcon => "StandardIcon",
            Self::BuiltInIcon(_) => "BuiltInIcon",
            Self::Picture(_) => "Picture",
            Self::Color(_) => "Color",
            Self::Present => "Present",
        })
    }
}

/// A text out of a vault. It is wiped when it is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Text {
    value: Zeroizing<String>,
    hidden: bool,
}

impl Text {
    pub(super) fn new(value: &str, hidden: bool) -> Self {
        Self {
            value: Zeroizing::new(value.to_string()),
            hidden,
        }
    }

    /// Whether it stands behind dots until somebody asks to see it. The dots
    /// are always the same number.
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }

    pub fn reveal(&self) -> &str {
        &self.value
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(if self.hidden { "Hidden" } else { "Text" })
    }
}

/// What somebody has answered. A question without an answer stays one: it is
/// missing, and nothing is merged.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    given: HashMap<Thing, Side>,
}

impl Answers {
    pub fn give(&mut self, thing: Thing, side: Side) {
        self.given.insert(thing, side);
    }

    pub fn take_back(&mut self, thing: &Thing) {
        self.given.remove(thing);
    }

    pub fn of(&self, thing: &Thing) -> Option<Side> {
        self.given.get(thing).copied()
    }

    /// What is still to be answered, in the order of the questions.
    pub fn missing(&self, report: &ConflictReport) -> Vec<Thing> {
        let questions = report.questions().iter().map(|question| &question.thing);
        questions
            .filter(|thing| !self.given.contains_key(thing))
            .cloned()
            .collect()
    }
}
