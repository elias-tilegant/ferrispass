//! What a person is asked about two copies of a vault, and what they answer.
//!
//! Data only. Nothing here knows how it is drawn, no text is in a language,
//! and nothing prints what a vault holds.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::hash::{BuildHasher as _, Hash, RandomState};
use std::ops::Deref;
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
    /// Questions that were put and not answered, and what they were about.
    /// They stay questions, also when a time would settle them by now, until
    /// both sides hold the same or one side knows the other.
    pub open: HashMap<Thing, Open>,
    /// Which parts of an entry these questions were about, as long as the app
    /// remembers it. It is not written down: a field can have a name that says
    /// something.
    pub(super) parts: HashMap<Thing, BTreeSet<Part<String>>>,
}

/// Numbers only. What it holds are ids and names of fields.
impl fmt::Debug for Known {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Known")
            .field("together", &self.together)
            .field("open", &self.open.len())
            .finish_non_exhaustive()
    }
}

/// What one question is about. Each stays open on its own: a new note says
/// nothing about the folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Open {
    /// What it holds. A setting has nothing else.
    pub content: bool,
    /// Which folder it is in.
    pub place: bool,
    /// Whether it goes for good.
    pub deletion: bool,
    /// What somebody has answered to that.
    pub said: Option<Said>,
}

/// An answer that was given while another question was still open. The vault
/// does not have it yet, so its versions do not say it. It counts all the same:
/// what they would settle against it is asked about once more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Takes(Side),
    /// What one side has deleted stays.
    Keeps,
    /// It goes.
    Deletes,
}

impl Open {
    /// Whatever is open about something, it does not go for good without a
    /// question.
    pub(super) fn is_any(self) -> bool {
        self != Self::default()
    }

    /// Whether somebody has taken the other side.
    pub(super) fn is_against(self, winner: Side) -> bool {
        matches!(self.said, Some(Said::Takes(taken)) if taken != winner)
    }
}

impl Known {
    /// What is written down: when both were the same, and the ids of what was
    /// asked about and not answered.
    pub fn new(
        together: Option<NaiveDateTime>,
        open: impl IntoIterator<Item = (Thing, Open)>,
    ) -> Self {
        Self {
            together,
            open: open.into_iter().collect(),
            ..Self::default()
        }
    }

    /// The open questions as they are written down: an id, and a letter for
    /// each of what it holds, where it is and whether it goes. What another
    /// program keeps in the vault has a name in place of an id, so that one is
    /// left out.
    pub fn in_writing(&self) -> Vec<String> {
        let mut written: Vec<String> = self.open.iter().filter_map(in_writing).collect();
        written.sort();
        written
    }

    /// What [`Self::in_writing`] has written. The settings of a sync are a file
    /// that anybody can change, so whatever is something else is left out.
    pub fn read<'a>(
        together: Option<NaiveDateTime>,
        written: impl IntoIterator<Item = &'a String>,
    ) -> Self {
        let read = written.into_iter().filter_map(|one| read(one));
        Self::new(together, read)
    }

    /// Hold on to what is asked now, for the next time the two copies are
    /// compared, and to the `answers` that wait. What a command changes in the
    /// meantime does not become part of a question, and does not take anything
    /// out of it.
    pub fn keep(&mut self, report: &ConflictReport, answers: &Answers) {
        let questions = || report.questions().iter();
        let open = questions().map(|question| {
            let open = Open {
                content: question.content.is_some(),
                place: question.place.is_some(),
                deletion: question.deleted.is_some(),
                said: answers.of(&question.thing).map(|side| question.says(side)),
            };
            (question.thing.clone(), open)
        });
        self.open = open.collect();
        let parts = questions().map(|one| (one.thing.clone(), one.parts.iter().cloned().collect()));
        self.parts = parts.collect();
    }

    /// What is open about this. Nothing, if nobody was asked.
    pub(super) fn open_about(&self, thing: &Thing) -> Open {
        self.open.get(thing).copied().unwrap_or_default()
    }
}

const SETTINGS: [(&str, Setting); 6] = [
    ("name", Setting::Name),
    ("description", Setting::Description),
    ("user", Setting::DefaultUser),
    ("trash", Setting::Trash),
    ("templates", Setting::Templates),
    ("rest", Setting::Rest),
];

fn in_writing((thing, open): (&Thing, &Open)) -> Option<String> {
    let letters = [(open.content, 'c'), (open.place, 'p'), (open.deletion, 'd')];
    let letters: String = letters.iter().filter(|it| it.0).map(|it| it.1).collect();
    Some(match thing {
        Thing::Entry(id) => format!("entry:{letters}:{id}"),
        Thing::Folder(id) => format!("folder:{letters}:{id}"),
        Thing::Setting(Setting::IconName(id)) => format!("icon:{letters}:{id}"),
        Thing::Setting(setting) => {
            let (name, _) = SETTINGS.iter().find(|(_, it)| it == setting)?;
            format!("setting:{letters}:{name}")
        }
    })
}

fn read(written: &str) -> Option<(Thing, Open)> {
    let mut parts = written.splitn(3, ':');
    let (kind, letters, id) = (parts.next()?, parts.next()?, parts.next()?);
    let uuid = || Uuid::parse_str(id).ok();
    let thing = match kind {
        "entry" => Thing::Entry(uuid()?),
        "folder" => Thing::Folder(uuid()?),
        "icon" => Thing::Setting(Setting::IconName(uuid()?)),
        "setting" => {
            let (_, setting) = SETTINGS.iter().find(|(name, _)| *name == id)?;
            Thing::Setting(setting.clone())
        }
        _ => return None,
    };
    let open = Open {
        content: letters.contains('c'),
        place: letters.contains('p'),
        deletion: letters.contains('d'),
        said: None,
    };
    open.is_any().then_some((thing, open))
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
    OtherProgram(Named),
}

/// The name of something in a vault, given by a person or by another program.
/// It can say as much as a value, so it is never printed.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Named(String);

impl<T: Into<String>> From<T> for Named {
    fn from(name: T) -> Self {
        Self(name.into())
    }
}

impl Deref for Named {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Named {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("..")
    }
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

/// Changed or moved on one side, deleted for good on the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deletion {
    /// The side that has deleted it. Taking that side puts it into the trash.
    pub on: Side,
    pub at: Option<NaiveDateTime>,
    /// What is in it is new to whoever has deleted it.
    pub is_changed: bool,
    /// It lies in another folder now, and whoever has deleted it did not know.
    /// If neither is set, somebody has decided to keep it, or it was asked
    /// about before.
    pub is_moved: bool,
    /// When the other side has changed it, or moved it if that is all.
    pub changed: Option<NaiveDateTime>,
    /// `false` if the vault is not going to have a trash. Then it is deleted
    /// for good.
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
    /// When the other side got what is asked about, and what somebody has
    /// answered there. It can hold the same as before because a person has
    /// decided so, and their word counts as much as the one given here.
    decided_there: BTreeMap<u64, u64>,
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

    pub(super) fn note_decided_there(&mut self, what: impl Hash, when: impl Hash) {
        self.decided_there.insert(mark(what), mark(when));
    }

    /// Only what is asked now or was asked then. A star, another icon or
    /// another folder is no reason to ask again, if nobody asks about it.
    /// `here` is the side that this one has had since then.
    fn changed_since(&self, earlier: &Self, here: Side) -> Both<bool> {
        let differs = |side: usize, then: usize| {
            let mut asked = self.asked.union(&earlier.asked);
            asked.any(|what| self.sides[side].get(what) != earlier.sides[then].get(what))
        };
        let is_decided_since = self.decided_there.iter().any(|(what, now)| {
            let then = earlier.decided_there.get(what);
            then.is_some_and(|then| then != now)
        });
        let changed = [
            differs(0, usize::from(here == Side::Remote)),
            differs(1, 1) || is_decided_since,
        ];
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

    /// The side that still has it, if the question is about a deletion.
    pub fn who_has_it(&self) -> Option<Side> {
        let deletion = self.deleted?;
        Some(match deletion.on {
            Side::Local => Side::Remote,
            Side::Remote => Side::Local,
        })
    }

    fn says(&self, side: Side) -> Said {
        match self.deleted {
            None => Said::Takes(side),
            Some(deletion) if deletion.on == side => Said::Deletes,
            Some(_) => Said::Keeps,
        }
    }

    /// Whether nothing is gone with either answer: only what is in an entry
    /// differs, and the version of the side that is not taken stays among the
    /// earlier ones.
    pub fn loses_nothing(&self) -> bool {
        matches!(self.thing, Thing::Entry(_))
            && self.deleted.is_none()
            && self.place.is_none()
            && self.other_stays.here
            && self.other_stays.there
    }

    /// Which side is another one now than it was in this earlier question
    /// about the same thing. An answer to that one still counts if neither is.
    pub fn changed_since(&self, earlier: &Self) -> Both<bool> {
        self.marks.changed_since(&earlier.marks, Side::Local)
    }

    /// The same, if this vault has taken a side by then. That is no change.
    pub(crate) fn changed_since_the_answer(&self, earlier: &Self, taken: Side) -> Both<bool> {
        self.marks.changed_since(&earlier.marks, taken)
    }

    /// A number for what both sides hold of all that is asked about, secrets
    /// too. It is another one as soon as one of them is, and says nothing
    /// outside of this run of the program.
    pub fn fingerprint(&self) -> u64 {
        let Marks { sides, asked, .. } = &self.marks;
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
    Own(Named),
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
    given: HashMap<Thing, Given>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Given {
    side: Side,
    by_somebody: bool,
}

impl Answers {
    pub fn give(&mut self, thing: Thing, side: Side) {
        let by_somebody = true;
        self.given.insert(thing, Given { side, by_somebody });
    }

    /// The same by a rule, where nobody is there to answer. The vault does not
    /// say then that somebody has decided it.
    pub fn settle(&mut self, thing: Thing, side: Side) {
        let by_somebody = false;
        self.given.insert(thing, Given { side, by_somebody });
    }

    pub(super) fn is_from_somebody(&self, thing: &Thing) -> bool {
        self.given.get(thing).is_some_and(|given| given.by_somebody)
    }

    pub fn take_back(&mut self, thing: &Thing) {
        self.given.remove(thing);
    }

    pub fn of(&self, thing: &Thing) -> Option<Side> {
        self.given.get(thing).map(|given| given.side)
    }

    pub fn count(&self) -> usize {
        self.given.len()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// What was asked about is known again after a restart, by ids alone. A
    /// name another program has given something is not written down, and
    /// neither is anything read that nobody has written.
    #[test]
    fn open_questions_are_written_down_as_ids() {
        let id = Uuid::new_v4;
        let open = |content, place, deletion| Open {
            content,
            place,
            deletion,
            said: None,
        };
        let one = open(true, false, false);
        let settings = SETTINGS.map(|(_, setting)| (Thing::Setting(setting), one));
        let kept: HashMap<Thing, Open> = settings
            .into_iter()
            .chain([
                (Thing::Entry(id()), one),
                (Thing::Entry(id()), open(false, true, true)),
                (Thing::Folder(id()), open(true, true, false)),
                (Thing::Setting(Setting::IconName(id())), one),
            ])
            .collect();
        let other = Setting::OtherProgram("a name that says something".into());
        let all = kept
            .clone()
            .into_iter()
            .chain([(Thing::Setting(other), one)]);
        let written = Known::new(None, all).in_writing();
        assert_eq!(written.len(), kept.len());
        assert!(!written.iter().any(|it| it.contains("says something")));
        assert_eq!(Known::read(None, &written).open, kept);

        let odd = [
            "",
            "entry",
            "entry:c",
            "entry:c:Mail",
            "entry::6ba7b810-9dad-11d1-80b4-00c04fd430c8",
            "setting:c:password",
            "secret:c:6ba7b810-9dad-11d1-80b4-00c04fd430c8",
        ];
        let odd = odd.map(str::to_string);
        assert!(Known::read(None, &odd).open.is_empty());
    }
}
