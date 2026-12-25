//! What a person is asked about two copies of a vault, and what they answer.
//!
//! Data only. Nothing here knows how it is drawn, no text is in a language,
//! and nothing prints what a vault holds.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::hash::{BuildHasher as _, Hash, RandomState};
use std::sync::{Arc, OnceLock};

use chrono::NaiveDateTime;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::parts::Part;
use super::{ConflictReport, Side};

/// What the caller knows and the two files do not say.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// When this copy and the other one were last the same, by the clock of
    /// this Mac. Used where the versions say nothing: no common version is
    /// left, or another program has deleted something.
    pub together: Option<NaiveDateTime>,
    /// Questions that were put and not answered. They stay questions, also
    /// when a time would settle them by now, until both sides hold the same
    /// or one side knows the other.
    pub open: HashSet<Thing>,
    /// What these questions were about, as long as the app remembers it. It
    /// is not written down: a field can have a name that says something.
    pub(super) asked: HashMap<Thing, Asked>,
    /// What somebody has moved on this Mac while its folder was asked about,
    /// with the folder it had on the other side then.
    pub(super) moved: HashMap<Thing, u64>,
}

/// Numbers only. What it holds are ids and names of fields.
impl fmt::Debug for Known {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Known")
            .field("together", &self.together)
            .field("open", &self.open.len())
            .field("moved", &self.moved.len())
            .finish_non_exhaustive()
    }
}

/// What one question was about.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Asked {
    pub content: bool,
    /// Of an entry, the parts of its content.
    pub parts: Vec<Part<String>>,
    pub place: bool,
}

impl Known {
    /// What is written down: when both were the same, and the ids of what was
    /// asked about and not answered.
    pub fn new(together: Option<NaiveDateTime>, open: impl IntoIterator<Item = Thing>) -> Self {
        Self {
            together,
            open: open.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Hold on to what is asked now, for the next time the two copies are
    /// compared. What a command changes in the meantime does not become part
    /// of a question, and does not take anything out of it.
    pub fn keep(&mut self, report: &ConflictReport) {
        let questions = report.questions().iter();
        self.asked = questions
            .map(|question| {
                let asked = Asked {
                    content: question.content.is_some(),
                    parts: question.parts.clone(),
                    place: question.place.is_some(),
                };
                (question.thing.clone(), asked)
            })
            .collect();
        self.open = self.asked.keys().cloned().collect();
    }

    /// Somebody has moved on this Mac what this question asks a folder for.
    /// That is the answer "here" to this part of it, whatever the clocks say,
    /// until the other side puts it into another folder.
    pub fn moved_here(&mut self, question: &Question) {
        if question.place.is_some() {
            let there = question.marks.folder(Side::Remote);
            self.moved.insert(question.thing.clone(), there);
        }
    }

    /// Whether it is open where something belongs. If only the id is left of
    /// the question, it was about the folder `unless` something else differs.
    pub(super) fn is_place_open(&self, thing: &Thing, unless: bool) -> bool {
        let asked = self.asked.get(thing);
        asked.map_or(!unless && self.open.contains(thing), |asked| asked.place)
    }

    /// Whether a move on this Mac has said where it belongs, with the folder
    /// it is in on the other side.
    pub(super) fn is_place_answered(&self, thing: &Thing, there: Option<Uuid>) -> bool {
        self.moved.get(thing) == there.map(mark).as_ref()
    }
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
    /// Of an entry, the parts of its content that are asked about.
    pub(super) parts: Vec<Part<String>>,
    pub(super) marks: Marks,
}

/// What each side holds, one by one, as numbers that say nothing outside of
/// this run of the program.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Marks {
    sides: [BTreeMap<u64, u64>; 2],
    /// Which of them the answer is about.
    asked: BTreeSet<u64>,
}

/// A number for what one side holds. It is another one in every run, so
/// nobody can test a guess against it.
pub(super) fn mark(of: impl Hash) -> u64 {
    static SEED: OnceLock<RandomState> = OnceLock::new();
    SEED.get_or_init(RandomState::new).hash_one(of)
}

impl Marks {
    pub(super) fn note(&mut self, side: Side, what: impl Hash, held: impl Hash) {
        let at = usize::from(side == Side::Remote);
        self.sides[at].insert(mark(what), mark(held));
    }

    pub(super) fn ask(&mut self, what: impl Hash) {
        self.asked.insert(mark(what));
    }

    /// The folder something is in on one side.
    fn folder(&self, side: Side) -> u64 {
        let held = &self.sides[usize::from(side == Side::Remote)];
        held.get(&mark(What::Folder)).copied().unwrap_or_default()
    }

    /// Only what is asked now or was asked then. A star, another icon or
    /// another folder is no reason to ask again, if nobody asks about it.
    fn changed_since(&self, earlier: &Self) -> Both<bool> {
        let differs = |side: usize| {
            let mut asked = self.asked.union(&earlier.asked);
            asked.any(|what| self.sides[side].get(what) != earlier.sides[side].get(what))
        };
        let changed = [0, 1].map(differs);
        // More is asked than before, although both hold what they held: a time
        // says less by now. The answer was not about that.
        if changed == [false; 2] && !self.asked.is_subset(&earlier.asked) {
            return Both::of([true; 2]);
        }
        Both::of(changed)
    }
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
        self.marks.changed_since(&earlier.marks)
    }

    /// A number for what both sides hold of all that is asked about, secrets
    /// too. It is another one as soon as one of them is, and says nothing
    /// outside of this run of the program.
    pub fn fingerprint(&self) -> u64 {
        let Marks { sides, asked } = &self.marks;
        let held = asked
            .iter()
            .map(|what| (what, sides.each_ref().map(|side| side.get(what))));
        mark(held.collect::<Vec<_>>())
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
#[derive(Clone, PartialEq, Eq, Hash)]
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

impl Shown {
    /// A number for it, a secret too, which says nothing outside of this run
    /// of the program.
    pub fn fingerprint(&self) -> u64 {
        mark(self)
    }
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

impl Hash for Text {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.reveal(), self.hidden).hash(state);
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
