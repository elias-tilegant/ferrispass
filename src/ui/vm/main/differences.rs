//! What two copies of a vault do not agree about, one thing at a time: the
//! line of it in the list, and the page that asks which side stays.
//!
//! Everything here follows from one [`Question`] of the model and from what
//! was answered so far. It says nothing the model does not know: no device, no
//! person, and no time that is missing. A secret never comes here, only that
//! there is one.

mod at_once;
mod at_the_entry;
mod decided;
mod list;
mod many;
mod shown;
mod values;

use chrono::{DateTime, Datelike as _, Days, Local, NaiveDate, NaiveDateTime};
use gpui::SharedString;

use super::named::enumerated;
use super::{EntryKey, names};
use crate::app::differences::{Differences, Phase};
pub use crate::app::differences::{Other, Then};
use crate::app::{AppState, OpenVaultId, SaveStatus};
use crate::domain::ByName;
use crate::i18n::{current_language, fmt};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{
    Both, Deletion, Difference, Kind, Question, Reason, Setting, Shown, Thing, What, Which, Why,
};
use crate::ui::vm::save::not_saved;
use crate::{tp, tr};

pub(super) use at_once::AskedAtOnce;
pub use at_once::{AllAtOnce, Counted};
pub use at_the_entry::Undecided;
pub(super) use at_the_entry::{
    are_being_saved, mark_of_the_questions, open_differences, undecided,
};
pub(super) use decided::Decided;
pub use decided::{AllDecided, Behind};
pub use list::{DifferenceRow, DifferencesVm, Picture};
pub use many::{LeadsTo, Overview};
pub use shown::{Answering, DecidesAbout, TheQuestion};
pub(super) use shown::{OnThePage, ShownSide};
pub use values::Value;

/// So many fields are named in one heading. Of more the first three.
const NAMED: usize = 4;

/// So many differences of one thing have a row. Nobody compares more by hand,
/// and a damaged file can have a hundred thousand.
const MOST_ROWS: usize = 200;

/// From so many entries on, those with another password or another secret
/// come first, and the place begins with a page about all of them.
const MANY: usize = 100;

/// Tells one state of the questions from the next. The stamp of the app is the
/// same before the answers are saved, while they are and after that has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    stamp: u64,
    phase: Phase,
    /// It has failed, and is tried once more.
    trying: bool,
    /// Others see the vault too. Microsoft can answer that while the page is there.
    is_shared: bool,
    /// The account may only read, so nobody else gets the answers.
    stays_here: bool,
}

/// What there is to decide in `vault`. The app keeps a comparison for a moment
/// after its last question has gone.
pub(super) fn asked_in(state: &AppState, vault: OpenVaultId) -> Option<Differences<'_>> {
    let all = state.differences(vault)?;
    (!all.questions().is_empty()).then_some(all)
}

impl Mark {
    pub(super) fn of(state: &AppState, all: Differences<'_>) -> Self {
        let phase = all.phase();
        let is_saving = matches!(state.save_status(), SaveStatus::Saving);
        let vault = state.open_vault();
        Self {
            stamp: all.stamp(),
            phase,
            trying: is_saving && matches!(phase, Phase::Failed(_)),
            is_shared: vault.is_some_and(|vault| state.is_shared(vault.path())),
            stays_here: vault.is_some_and(|vault| state.stays_on_this_mac(vault.path())),
        }
    }
}

/// What a page says besides what the question holds.
#[derive(Clone)]
pub struct Around {
    pub other: Other,
    pub now: DateTime<Local>,
    pub answer: Option<Side>,
    /// The side that is another one now than when somebody answered.
    pub again: Both<bool>,
    /// What somebody wanted to do with the entry, which goes on after the
    /// answer.
    pub then: Option<Then>,
    /// How many questions have no answer yet, and how many there are.
    pub open: usize,
    pub all: usize,
    /// The name of a vault others see too.
    pub shared: Option<SharedString>,
    /// They do not get what is saved here.
    pub stays_here: bool,
    /// Where it goes on once there is an answer.
    pub next: Option<Next>,
    pub outcome: Option<Outcome>,
}

/// What becomes of the answers once all of them are given. Until they are in
/// the file the page stays, and nothing on it can be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Saving,
    NotSaved {
        /// What happened, where the changes are and what helps.
        says: SharedString,
        /// The button for one more try, where that can help.
        again: Option<SharedString>,
        /// It is tried again just now.
        trying: bool,
    },
}

impl Outcome {
    fn of(mark: Mark) -> Option<Self> {
        let trouble = match mark.phase {
            Phase::Asking => return None,
            Phase::Saving => return Some(Self::Saving),
            Phase::Failed(trouble) => trouble,
        };
        let again = trouble.remedy().saving_again_helps();
        Some(Self::NotSaved {
            says: not_saved(trouble, false).in_full(),
            again: again.then(|| tr!("save.again")),
            trying: mark.trying,
        })
    }
}

/// What to go on with.
#[derive(Clone, PartialEq, Eq)]
pub struct Next {
    pub to: GoesTo,
    /// "Continue with Photo album".
    pub label: SharedString,
}

/// Where a verb leads that goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoesTo {
    /// The question of this row.
    Row(EntryKey),
    /// One answer for all that is left.
    AllAtOnce,
}

/// One line of the list.
#[derive(Clone, PartialEq, Eq)]
pub struct DifferenceLine {
    pub thing: Thing,
    pub name: SharedString,
    /// What differs: "Password and 3 more".
    pub what: SharedString,
    /// "from this Mac", once it is answered.
    pub from: Option<SharedString>,
    /// The whole line, for VoiceOver.
    pub says: SharedString,
}

/// The page about one thing.
#[derive(Clone, PartialEq)]
pub struct DifferencePage {
    pub thing: Thing,
    pub name: SharedString,
    /// The folder it is in, unless that is what differs.
    pub place: Option<SharedString>,
    pub what: SharedString,
    /// Why somebody is asked, sentence by sentence.
    pub why: Vec<SharedString>,
    pub fields: Vec<TwoSides>,
    /// How many differences have no row.
    pub left_out: usize,
    /// What there is only one value of: of something deleted all that would
    /// go, and otherwise what holds with either answer and helps to try one.
    pub once: Vec<OnceVm>,
    /// Whether `once` holds with either answer, so that it stands under a head
    /// that says so.
    pub is_either_way: bool,
    pub doubt: Option<DoubtVm>,
    pub question: SharedString,
    pub answers: [AnswerVm; 2],
    /// What becomes of the side nobody takes, where there is something to say
    /// about it.
    pub fate: Vec<SharedString>,
    /// Something is gone after the answer that was given or, before there is
    /// one, after one of them. The first sentence says it and has a sign.
    pub loses: bool,
    /// Something can be gone after an answer, whichever was given. The answers
    /// wait until all of the page was on the screen, and until then this
    /// sentence stands before the others.
    pub look_first: Option<SharedString>,
    /// When an answer is saved. It stands last, once one can be given.
    pub saved: Option<SharedString>,
    /// Only with an answer.
    pub next: Option<Next>,
    /// There is no answer to give any more. It stands in the place of what an
    /// answer would do.
    pub outcome: Option<Outcome>,
}

/// One field with both of its values.
#[derive(Clone, PartialEq, Eq)]
pub struct TwoSides {
    pub what: What,
    pub name: SharedString,
    pub sides: [SideVm; 2],
}

/// What helps to find out which of two passwords works.
#[derive(Clone, PartialEq, Eq)]
pub struct DoubtVm {
    pub word: SharedString,
    pub helps: Vec<SharedString>,
    /// The website of the entry is there to try one.
    pub opens_website: bool,
}

/// One field with one value.
#[derive(Clone, PartialEq, Eq)]
pub struct OnceVm {
    pub what: What,
    pub name: SharedString,
    pub value: Value,
}

/// The value of one side.
#[derive(Clone, PartialEq, Eq)]
pub struct SideVm {
    pub side: Side,
    pub label: SharedString,
    /// "Password from this Mac", where it stands without the other side.
    pub name: SharedString,
    pub value: Value,
    pub show: SharedString,
    pub hide: SharedString,
    pub copy: SharedString,
}

#[derive(Clone, PartialEq, Eq)]
pub struct AnswerVm {
    pub side: Side,
    pub label: SharedString,
    /// What VoiceOver reads for it.
    pub says: SharedString,
    pub chosen: bool,
}

const SIDES: [Side; 2] = [Side::Local, Side::Remote];

fn opposite(side: Side) -> Side {
    match side {
        Side::Local => Side::Remote,
        Side::Remote => Side::Local,
    }
}

/// The name of a side, over its value.
fn side(other: Other, side: Side) -> SharedString {
    match (other, side) {
        (Other::Cloud(_), Side::Local) => tr!("differences.side.mac"),
        (Other::Cloud(place), Side::Remote) => place.name().into(),
        (Other::File, Side::Local) => tr!("differences.side.app"),
        (Other::File, Side::Remote) => tr!("differences.side.file"),
    }
}

/// "from this Mac".
fn from(other: Other, side: Side) -> SharedString {
    match (other, side) {
        (Other::Cloud(_), Side::Local) => tr!("differences.from.mac"),
        (Other::Cloud(place), Side::Remote) => {
            tr!("differences.from.cloud", place = place.name())
        }
        (Other::File, Side::Local) => tr!("differences.from.app"),
        (Other::File, Side::Remote) => tr!("differences.from.file"),
    }
}

/// "on this Mac", in the middle of a sentence.
fn on(other: Other, side: Side) -> SharedString {
    match (other, side) {
        (Other::Cloud(_), Side::Local) => tr!("differences.on.mac"),
        (Other::Cloud(place), Side::Remote) => {
            tr!("differences.on.cloud", place = place.name())
        }
        (Other::File, Side::Local) => tr!("differences.on.app"),
        (Other::File, Side::Remote) => tr!("differences.on.file"),
    }
}

/// The same next to the name of the other side: this one is "here".
fn here_or_on(other: Other, side: Side) -> SharedString {
    match side {
        Side::Local => tr!("differences.on.here"),
        Side::Remote => on(other, side),
    }
}

/// "On this Mac", at the start of one.
fn on_first(other: Other, side: Side) -> SharedString {
    match (other, side) {
        (Other::Cloud(_), Side::Local) => tr!("differences.on_first.mac"),
        (Other::Cloud(place), Side::Remote) => {
            tr!("differences.on_first.cloud", place = place.name())
        }
        (Other::File, Side::Local) => tr!("differences.on_first.app"),
        (Other::File, Side::Remote) => tr!("differences.on_first.file"),
    }
}

/// The day and the time of a change, as this Mac counts them. The model has
/// the time of the world.
#[derive(PartialEq)]
struct Moment {
    day: NaiveDate,
    today: NaiveDate,
    time: String,
}

impl Moment {
    fn of(at: NaiveDateTime, now: DateTime<Local>) -> Self {
        let at = at.and_utc().with_timezone(&now.timezone());
        Self {
            day: at.date_naive(),
            today: now.date_naive(),
            // "1:40 PM" is one word for a line of text.
            time: fmt::time(&at).replace(' ', "\u{a0}"),
        }
    }

    fn is_yesterday(&self) -> bool {
        Some(self.day) == self.today.checked_sub_days(Days::new(1))
    }

    /// "today at 10:42".
    fn when(&self) -> SharedString {
        let time = &self.time;
        if self.day == self.today {
            tr!("differences.when.today", time = time)
        } else if self.is_yesterday() {
            tr!("differences.when.yesterday", time = time)
        } else {
            let date = in_words(self.day, self.today);
            tr!("differences.when.day", date = date, time = time)
        }
    }

    /// The same after `before`, whose day is not said again.
    fn when_after(&self, before: &Self) -> SharedString {
        if self.day == before.day {
            tr!("differences.when.that_day", time = &self.time)
        } else {
            self.when()
        }
    }
}

/// "20. Dezember", and with its year in another one.
fn in_words(day: NaiveDate, today: NaiveDate) -> String {
    if day.year() == today.year() {
        fmt::day(day)
    } else {
        fmt::day_and_year(day)
    }
}

/// The line under the head of the list.
pub fn between(other: Other) -> SharedString {
    match other {
        Other::Cloud(place) => tr!("differences.between.cloud", place = place.name()),
        Other::File => tr!("differences.between.file"),
    }
}

/// How far somebody is, where there is more than one question.
pub fn answered(open: usize, all: usize) -> SharedString {
    match all.saturating_sub(open) {
        0 => tr!("differences.answered.none"),
        _ if open == 0 => tr!("differences.answered.all"),
        answered => tr!(
            "differences.answered.some",
            answered = fmt::count(answered),
            all = fmt::count(all)
        ),
    }
}

/// The sentence under the list.
pub fn waits(other: Other, vault: &SharedString) -> SharedString {
    match other {
        Other::Cloud(_) => tr!("differences.waits.cloud", vault = vault),
        Other::File => tr!("differences.waits.file"),
    }
}

/// The questions in the order of the list, by their place in `questions`: as
/// they come, by name, with folders and settings after the entries. Two of the
/// same name stand in the order of their folders. With many entries those with
/// a secret come first, and the second number says how many they are.
pub fn order(questions: &[Question]) -> (Vec<usize>, Option<usize>) {
    let mut order: Vec<usize> = (0..questions.len()).collect();
    let kind = |at: &usize| std::mem::discriminant(&questions[*at].thing);
    let of_one_name = |one: &usize, other: &usize| {
        questions[*one].name == questions[*other].name && kind(one) == kind(other)
    };
    for same in order.chunk_by_mut(of_one_name) {
        same.sort_by_cached_key(|at| {
            let folders = questions[*at].folders.iter();
            folders.map(|folder| ByName::of(folder)).collect::<Vec<_>>()
        });
    }
    if !many::are_many(questions) {
        return (order, None);
    }
    let has_none = |at: &usize| questions[*at].kind() != Kind::Secret;
    order.sort_by_key(has_none);
    let secrets = order.iter().filter(|at| !has_none(at)).count();
    (order, Some(secrets).filter(|secrets| *secrets > 0))
}

#[cfg(test)]
pub fn line(question: &Question, answer: Option<Side>, other: Other) -> DifferenceLine {
    line_in(question, answer, other, None)
}

/// `place` is where the thing is, for one whose name others have as well.
fn line_in(
    question: &Question,
    answer: Option<Side>,
    other: Other,
    place: Option<SharedString>,
) -> DifferenceLine {
    let name = name_of(question);
    let mut what = in_short(question, other);
    if let Some(place) = place {
        what = format!("{what} · {place}").into();
    }
    let from = answer.map(|side| from(other, side));
    DifferenceLine {
        thing: question.thing.clone(),
        says: match &from {
            None => tr!("differences.row.open", name = name, what = what),
            Some(from) => {
                tr!(
                    "differences.row.answered",
                    name = name,
                    what = what,
                    from = from
                )
            }
        },
        name,
        what,
        from,
    }
}

/// The title of an entry, the name of a folder, or what a setting is called.
fn name_of(question: &Question) -> SharedString {
    let named = || names::some_name(&question.name);
    match &question.thing {
        Thing::Entry(_) => named().unwrap_or_else(|| tr!("main.entry.untitled")),
        Thing::Folder(_) => {
            named().unwrap_or_else(|| tr!("save.two_versions.value.unnamed_folder"))
        }
        Thing::Setting(setting) => match setting {
            Setting::Name => tr!("save.two_versions.field.vault_name"),
            Setting::Description => tr!("save.two_versions.field.description"),
            Setting::DefaultUser => tr!("save.two_versions.field.default_username"),
            Setting::Trash => tr!("differences.field.trash"),
            Setting::Templates => tr!("save.two_versions.field.templates"),
            Setting::Rest => match &question.differences[..] {
                [one] => values::name(&one.what, &question.thing),
                _ => tr!("save.two_versions.settings"),
            },
            Setting::IconName(_) => tr!("save.two_versions.field.icon_name"),
            Setting::OtherProgram(key) => match names::some_name(key) {
                Some(key) => tr!("differences.field.other_program", key = key),
                None => tr!("differences.field.other_programs"),
            },
        },
    }
}

fn in_short(question: &Question, other: Other) -> SharedString {
    let is_folder = matches!(question.thing, Thing::Folder(_));
    if let Some(Deletion { on: side, .. }) = question.deleted {
        let on = on(other, side);
        return if is_folder {
            tr!("differences.row.folder_deleted", on = on)
        } else {
            tr!("differences.row.deleted", on = on)
        };
    }
    if matches!(question.thing, Thing::Setting(_)) {
        return tr!("differences.row.setting");
    }
    let count = question.differences.len();
    let what = names_of(question, if count > 2 { 1 } else { 2 });
    if is_folder {
        // An entry says "Folder" when it is the folder it is in that differs.
        tr!("differences.row.folder", what = what)
    } else {
        what
    }
}

/// The first of what differs by their names, and how many more there are.
fn names_of(question: &Question, first: usize) -> SharedString {
    let mut parts: Vec<SharedString> = Vec::new();
    for difference in question.differences.iter().take(first) {
        let name = values::name(&difference.what, &question.thing);
        // An own field can be called like a usual one.
        if !parts.contains(&name) {
            parts.push(name);
        }
    }
    let more = question.differences.len() - parts.len();
    enumerated(parts, more).unwrap_or_default()
}

/// Whether nothing but this is asked about.
fn is_only(question: &Question, what: &What) -> bool {
    question.deleted.is_none() && matches!(&question.differences[..], [one] if one.what == *what)
}

/// Whether each side has one, so that there are two of them to speak of.
fn are_two(one: &Difference) -> bool {
    let mut both = [&one.values.here, &one.values.there].into_iter();
    both.all(|value| !matches!(value, Shown::NotSet | Shown::Unlimited))
}

/// Whether it is about two passwords, two names or two numbers and nothing
/// else.
fn is_only_two(question: &Question, what: &What) -> bool {
    is_only(question, what) && question.differences.iter().all(are_two)
}

fn is_only_place(question: &Question) -> bool {
    is_only(question, &What::Folder)
}

pub fn page(question: &Question, around: &Around) -> DifferencePage {
    let other = around.other;
    let fields = question.differences.iter().take(MOST_ROWS);
    let fields: Vec<TwoSides> = fields
        .map(|difference| two_sides(difference, question, around))
        .collect();
    let (says, loses) = fate(question, around.other, around.answer);
    let (_, can_lose) = fate(question, around.other, None);
    let page = DifferencePage {
        thing: question.thing.clone(),
        name: name_of(question),
        place: place(question),
        what: heading(question, other),
        why: why(question, around),
        left_out: question.differences.len() - fields.len(),
        fields,
        doubt: doubt(question, around.shared.is_some()),
        once: once(question, around.now),
        is_either_way: question.deleted.is_none(),
        question: asks(question),
        answers: answers(question, around),
        fate: says,
        loses,
        look_first: can_lose.then(|| tr!("differences.fate.look_first")),
        saved: Some(saved(
            around.answer.is_some() || around.open > 1,
            around.all,
            around.shared.as_ref().filter(|_| !around.stays_here),
        )),
        next: around.next.clone().filter(|_| around.answer.is_some()),
        outcome: None,
    };
    if around.outcome.is_none() {
        return page;
    }
    // Nothing on it speaks of an answer somebody could still give.
    DifferencePage {
        fate: Vec::new(),
        loses: false,
        look_first: None,
        saved: None,
        next: None,
        outcome: around.outcome.clone(),
        ..page
    }
}

fn place(question: &Question) -> Option<SharedString> {
    let differs = |one: &Difference| one.what == What::Folder;
    if question.differences.iter().any(differs) {
        return None;
    }
    names::some_name(question.folders.last()?)
}

fn two_sides(difference: &Difference, question: &Question, around: &Around) -> TwoSides {
    let name = values::name(&difference.what, &question.thing);
    let values = values::both(difference, around.other, around.now);
    let sides = SIDES.map(|at| {
        let from = from(around.other, at);
        SideVm {
            side: at,
            label: side(around.other, at),
            name: tr!("differences.of_a_side", field = name, from = from),
            value: values.on(at).clone(),
            show: tr!("differences.show", field = name, from = from),
            hide: tr!("differences.hide", field = name, from = from),
            copy: tr!("differences.copy", field = name, from = from),
        }
    });
    TwoSides {
        what: difference.what.clone(),
        name,
        sides,
    }
}

/// What somebody needs to try a password: the user and the website, where
/// both answers leave them as they are. Of a deleted entry all it holds, apart
/// from its title, its folder and its icon, which the head of the page has.
fn once(question: &Question, now: DateTime<Local>) -> Vec<OnceVm> {
    if !matches!(question.thing, Thing::Entry(_)) || is_only_place(question) {
        return Vec::new();
    }
    let is_deleted = question.deleted.is_some();
    let is_meant = |what: &What| match what {
        What::User | What::Website => true,
        What::Name | What::Folder | What::Icon => false,
        _ => is_deleted,
    };
    let settled = question.settled.iter();
    settled
        .filter(|(what, shown)| is_meant(what) && *shown != Shown::NotSet)
        .take(MOST_ROWS)
        .map(|(what, shown)| OnceVm {
            what: what.clone(),
            name: values::name(what, &question.thing),
            value: values::value(what, shown, now),
        })
        .collect()
}

/// Trying one of two passwords tells which works. For an SAP system it is
/// better to ask: a few wrong ones, and nobody signs in any more.
fn doubt(question: &Question, is_shared: bool) -> Option<DoubtVm> {
    let is_entry = matches!(question.thing, Thing::Entry(_));
    let mut differences = question.differences.iter();
    let has_two = differences.any(|one| one.what == What::Password && are_two(one));
    if !is_entry || !has_two {
        return None;
    }
    let is_for_sap = |what: &What| matches!(what, What::Own(key) if names::is_read_for_sap(key));
    let mut differ = question.differences.iter().map(|one| &one.what);
    let mut settled = question.settled.iter().map(|(what, _)| what);
    let word = tr!("differences.doubt.word");
    if settled.any(is_for_sap) || differ.any(is_for_sap) {
        let ask = is_shared.then(|| tr!("differences.doubt.ask_the_team"));
        let locks = tr!("differences.doubt.sap_locks");
        return Some(DoubtVm {
            word,
            helps: ask.into_iter().chain([locks]).collect(),
            opens_website: false,
        });
    }
    let mut websites = question.settled.iter();
    let website = websites.find(|(what, _)| *what == What::Website);
    Some(DoubtVm {
        word,
        helps: vec![tr!("differences.doubt.try_one")],
        opens_website: website.is_some_and(|(_, shown)| values::is_an_address(shown)),
    })
}

fn heading(question: &Question, other: Other) -> SharedString {
    if let Some(deletion) = &question.deleted {
        let on = on(other, Side::Remote);
        // What is in it counts for more than where it is.
        let is_new = (deletion.is_changed, deletion.is_moved);
        return match (deletion.on, is_new) {
            (Side::Remote, (true, _)) => tr!("differences.what.deleted_there.changed", on = on),
            (Side::Remote, (false, true)) => tr!("differences.what.deleted_there.moved", on = on),
            (Side::Remote, (false, false)) => tr!("differences.what.deleted_there.kept", on = on),
            (Side::Local, (true, _)) => tr!("differences.what.deleted_here.changed", on = on),
            (Side::Local, (false, true)) => tr!("differences.what.deleted_here.moved", on = on),
            (Side::Local, (false, false)) => tr!("differences.what.deleted_here.kept", on = on),
        };
    }
    match &question.differences[..] {
        [one] => match one.what {
            What::Folder => tr!("differences.what.folders"),
            What::Password if are_two(one) => tr!("differences.what.passwords"),
            What::Name if are_two(one) => tr!("differences.what.names"),
            What::EarlierVersions if are_two(one) => tr!("differences.what.numbers"),
            _ => tr!(
                "differences.what.field",
                field = values::name(&one.what, &question.thing)
            ),
        },
        // Their names are whole sentences, and stand over the values.
        all if matches!(question.thing, Thing::Setting(_)) => {
            tr!("differences.what.settings", count = in_letters(all.len()))
        }
        all => {
            let first = if all.len() > NAMED { NAMED - 1 } else { NAMED };
            tr!(
                "differences.what.several",
                fields = names_of(question, first)
            )
        }
    }
}

/// A number at the start of a heading. One question has seven settings at the
/// most.
fn in_letters(count: usize) -> SharedString {
    match count {
        2 => tr!("differences.number.two"),
        3 => tr!("differences.number.three"),
        4 => tr!("differences.number.four"),
        5 => tr!("differences.number.five"),
        6 => tr!("differences.number.six"),
        7 => tr!("differences.number.seven"),
        _ => fmt::integer(count as u64, current_language()).into(),
    }
}

/// Why somebody is asked: what comes first, what is known about the time, and
/// how much one answer decides.
fn why(question: &Question, around: &Around) -> Vec<SharedString> {
    let mut says = Vec::new();
    says.extend(what_comes_after(around));
    let changed = SIDES.into_iter().find(|side| *around.again.on(*side));
    says.extend(changed.map(|side| {
        let on_first = on_first(around.other, side);
        tr!("differences.why.again", on_first = on_first)
    }));
    if let Some(deletion) = &question.deleted {
        says.push(deleted(deletion, around));
        if matches!(question.thing, Thing::Folder(_)) && deletion.entries > 0 {
            says.push(tp!("differences.why.folder_holds", deletion.entries));
        }
        return says;
    }
    if is_only(question, &What::EarlierVersions) {
        says.push(tr!("differences.why.versions_kept"));
    }
    if let Some(why) = question.content.or(question.place) {
        says.extend(times(question, why, around));
    }
    says.extend(about_these(question));
    match question.differences.len() {
        0 | 1 => {}
        2 => says.push(tr!("differences.why.for_both")),
        count => says.push(tr!("differences.why.for_all", count = fmt::count(count))),
    }
    says
}

/// What somebody wanted to do goes on once every question has an answer. If the
/// answers did not get into the file, nothing is left to decide first.
fn what_comes_after(around: &Around) -> Option<SharedString> {
    let then = around.then?;
    if matches!(around.outcome, Some(Outcome::NotSaved { .. })) {
        return None;
    }
    let is_the_last = around.open <= usize::from(around.answer.is_none());
    Some(match (then, is_the_last) {
        (Then::Edit, true) => tr!("differences.why.edit_first"),
        (Then::Edit, false) => tr!("differences.why.edit_after_all"),
        (Then::ChangePassword, true) => tr!("differences.why.password_first"),
        (Then::ChangePassword, false) => tr!("differences.why.password_after_all"),
    })
}

fn deleted(deletion: &Deletion, around: &Around) -> SharedString {
    let has_it = opposite(deletion.on);
    let moment = |at: NaiveDateTime| Moment::of(at, around.now);
    // Of an entry somebody has kept before, the time of its last change is
    // no reason to ask.
    let is_new = deletion.is_changed || deletion.is_moved;
    let changed = deletion.changed.filter(|_| is_new);
    match (changed.map(moment), deletion.at.map(moment)) {
        (Some(changed), Some(gone)) if deletion.is_changed => tr!(
            "differences.why.changed_and_deleted",
            on = here_or_on(around.other, has_it),
            when = changed.when(),
            on_there = here_or_on(around.other, deletion.on),
            when_there = gone.when_after(&changed)
        ),
        (Some(moved), Some(gone)) => tr!(
            "differences.why.moved_and_deleted",
            on = here_or_on(around.other, has_it),
            when = moved.when(),
            on_there = here_or_on(around.other, deletion.on),
            when_there = gone.when_after(&moved)
        ),
        (None, Some(gone)) => tr!(
            "differences.why.deleted",
            on_first = on_first(around.other, deletion.on),
            when = gone.when()
        ),
        (_, None) => tr!("differences.why.cannot_tell_folder"),
    }
}

/// What is known about the time, and what follows from it.
fn times(question: &Question, why: Why, around: &Around) -> Vec<SharedString> {
    let Around { other, now, .. } = *around;
    let cannot_tell = if is_only_place(question) {
        tr!("differences.why.cannot_tell_folder")
    } else if is_only_two(question, &What::Password) {
        tr!("differences.why.cannot_tell_password")
    } else if is_only_two(question, &What::EarlierVersions) {
        tr!("differences.why.cannot_tell_number")
    } else {
        tr!("differences.why.cannot_tell")
    };
    let one_time = |side: Side, at: NaiveDateTime| {
        tr!(
            "differences.why.one_time",
            on = here_or_on(other, side),
            when = Moment::of(at, now).when(),
            on_there = here_or_on(other, opposite(side))
        )
    };
    let first = match (why.reason, why.times.here, why.times.there) {
        (Reason::Future(which), here, there) => {
            let at = side_of(which).and_then(|side| {
                let at = if side == Side::Local { here } else { there };
                Some((side, at?))
            });
            match at {
                Some((side, at)) => {
                    let day = at.and_utc().with_timezone(&now.timezone()).date_naive();
                    tr!(
                        "differences.why.future",
                        on_first = on_first(other, side),
                        date = in_words(day, now.date_naive())
                    )
                }
                None => tr!("differences.why.both_future"),
            }
        }
        // That nothing is written down says no more than what follows from it.
        (_, None, None) => return vec![cannot_tell],
        (_, None, Some(there)) => one_time(Side::Remote, there),
        (_, Some(here), None) => one_time(Side::Local, here),
        (_, Some(here), Some(there)) => {
            let [here, there] = [here, there].map(|at| Moment::of(at, now));
            if here != there {
                return vec![
                    two_times(other, &here, &there),
                    tr!("differences.why.later"),
                ];
            }
            // That of a setting is the time of all of them.
            if matches!(question.thing, Thing::Setting(_)) {
                return vec![cannot_tell];
            }
            tr!("differences.why.same_time", when = here.when())
        }
    };
    vec![first, cannot_tell]
}

/// "Changed today: here at 10:42, in iCloud Drive at 9:15." The day is said
/// once where it is one for both.
fn two_times(other: Other, here: &Moment, there: &Moment) -> SharedString {
    let [on, on_there] = SIDES.map(|side| here_or_on(other, side));
    let (when, when_there) = (here.when(), there.when());
    if here.day != there.day {
        return tr!(
            "differences.why.two_days",
            on = on,
            when = when,
            on_there = on_there,
            when_there = when_there
        );
    }
    let [when, when_there] = [here, there].map(|at| at.when_after(here));
    if here.day == here.today {
        tr!(
            "differences.why.one_day.today",
            on = on,
            when = when,
            on_there = on_there,
            when_there = when_there
        )
    } else if here.is_yesterday() {
        tr!(
            "differences.why.one_day.yesterday",
            on = on,
            when = when,
            on_there = on_there,
            when_there = when_there
        )
    } else {
        tr!(
            "differences.why.one_day.day",
            date = in_words(here.day, here.today),
            on = on,
            when = when,
            on_there = on_there,
            when_there = when_there
        )
    }
}

/// The one side that is meant, or `None` for both.
fn side_of(which: Which) -> Option<Side> {
    match which {
        Which::Here => Some(Side::Local),
        Which::There => Some(Side::Remote),
        Which::BothSides => None,
    }
}

/// What a value is about where its name does not say it, and what a folder
/// passes on to its entries.
fn about_these(question: &Question) -> Vec<SharedString> {
    let has = |what: What| question.differences.iter().any(|one| one.what == what);
    let mut says = Vec::new();
    if let [one] = &question.differences[..]
        && let Shown::Attachments { count: here, .. } = &one.values.here
        && let Shown::Attachments { count: there, .. } = &one.values.there
        && here == there
    {
        says.push(tr!("differences.why.same_count"));
    }
    if !matches!(question.thing, Thing::Folder(_)) {
        return says;
    }
    if has(What::Folder) {
        says.push(tr!("differences.why.folder_moves"));
    }
    if has(What::Searchable) {
        says.push(tr!("differences.why.folder_search"));
    }
    if has(What::TypingOn) || has(What::TypingSequence) {
        says.push(tr!("differences.why.folder_typing"));
    }
    let looks = |one: &Difference| matches!(one.what, What::Name | What::Notes | What::Icon);
    if question.differences.iter().all(looks) {
        says.push(tr!("differences.why.folder_only"));
    }
    says
}

fn asks(question: &Question) -> SharedString {
    let is_folder = matches!(question.thing, Thing::Folder(_));
    if question.deleted.is_some() {
        return if is_folder {
            tr!("differences.question.folder_stays")
        } else {
            tr!("differences.question.entry_stays")
        };
    }
    match &question.differences[..] {
        [one] => match one.what {
            What::Folder if is_folder => tr!("differences.question.folder_place"),
            What::Folder => tr!("differences.question.entry_place"),
            What::Password if are_two(one) => tr!("differences.question.password"),
            What::Name if are_two(one) => tr!("differences.question.name"),
            What::Attachments => tr!("differences.question.attachments"),
            What::EarlierVersions if are_two(one) => tr!("differences.question.number"),
            _ => tr!("differences.question.anything"),
        },
        _ if matches!(question.thing, Thing::Setting(_)) => {
            tr!("differences.question.settings")
        }
        _ => tr!("differences.question.several"),
    }
}

/// The two answers: this side first, and of something deleted the one that
/// keeps it.
fn answers(question: &Question, around: &Around) -> [AnswerVm; 2] {
    let answer = |side: Side, label: SharedString, says: SharedString| AnswerVm {
        side,
        label,
        says,
        chosen: around.answer == Some(side),
    };
    if let Some(deletion) = &question.deleted {
        let keep = if matches!(question.thing, Thing::Folder(_)) {
            tr!("differences.answer.keep_folder")
        } else {
            tr!("differences.answer.keep_entry")
        };
        let goes = if deletion.to_trash {
            tr!("differences.answer.to_trash")
        } else {
            tr!("differences.answer.delete")
        };
        return [
            answer(opposite(deletion.on), keep.clone(), keep),
            answer(deletion.on, goes.clone(), goes),
        ];
    }
    let other = around.other;
    SIDES.map(|side| {
        if is_only_place(question) {
            let label = tr!("differences.answer.as_on", on = on(other, side));
            let says = tr!("differences.answer.says_folder", from = from(other, side));
            return answer(side, label, says);
        }
        let label = match (other, side) {
            (Other::Cloud(_), Side::Local) => tr!("differences.answer.mac"),
            (Other::Cloud(place), Side::Remote) => {
                tr!("differences.answer.cloud", place = place.name())
            }
            (Other::File, Side::Local) => tr!("differences.answer.app"),
            (Other::File, Side::Remote) => tr!("differences.answer.file"),
        };
        let from = from(other, side);
        let says = match &question.differences[..] {
            [one] if one.what == What::Password && are_two(one) => {
                tr!("differences.answer.says_password", from = from)
            }
            _ => tr!("differences.answer.says_details", from = from),
        };
        answer(side, label, says)
    })
}

/// What becomes of the side nobody takes, and whether something is gone then.
fn fate(question: &Question, other: Other, answer: Option<Side>) -> (Vec<SharedString>, bool) {
    if let Some(deletion) = &question.deleted {
        return if deletion.to_trash {
            (vec![tr!("differences.fate.from_the_trash")], false)
        } else {
            (vec![tr!("differences.fate.no_trash")], true)
        };
    }
    if is_only_place(question) {
        return (vec![tr!("differences.fate.can_move")], false);
    }
    match &question.thing {
        Thing::Entry(_) => {
            let all_stay = question.other_stays.here && question.other_stays.there;
            if question.place.is_some() && all_stay {
                return (vec![tr!("differences.fate.stay_but_folder")], false);
            }
            let (says, lost) = fate_of_an_entry(question, other, answer);
            let place = question.place.map(|_| tr!("differences.fate.folder_goes"));
            ([says].into_iter().chain(place).collect(), lost)
        }
        Thing::Folder(_) => {
            let gone = tr!("differences.fate.gone");
            (vec![gone, tr!("msg.folder_no_history")], true)
        }
        // Nobody can type in again what another program has put there.
        Thing::Setting(Setting::OtherProgram(_)) => (vec![tr!("differences.fate.gone")], true),
        // The other value can be set again at any time. Only versions of
        // entries can be gone.
        Thing::Setting(_) => {
            let says: Vec<_> = oldest_go(question).into_iter().collect();
            let lost = !says.is_empty();
            (says, lost)
        }
    }
}

fn fate_of_an_entry(
    question: &Question,
    other: Other,
    answer: Option<Side>,
) -> (SharedString, bool) {
    let is_one = question.differences.len() == 1;
    let gone = || (tr!("differences.fate.gone_too_few"), true);
    let stays = |side: Side| *question.other_stays.on(side);
    if let Some(taken) = answer {
        let left = opposite(taken);
        let from = from(other, left);
        return match (stays(left), is_one) {
            (true, true) => (tr!("differences.fate.stays_from", from = from), false),
            (true, false) => (tr!("differences.fate.stay_from", from = from), false),
            (false, _) => gone(),
        };
    }
    match SIDES.map(stays) {
        [true, true] if is_one => (tr!("differences.fate.stays"), false),
        [true, true] => (tr!("differences.fate.stay"), false),
        [false, false] => gone(),
        [here, _] => {
            let goes = if here { Side::Remote } else { Side::Local };
            let from = from(other, goes);
            (tr!("differences.fate.gone_from_too_few", from = from), true)
        }
    }
}

/// Two numbers of earlier versions to keep: with the smaller one some go.
fn oldest_go(question: &Question) -> Option<SharedString> {
    let mut all = question.differences.iter();
    let one = all.find(|one| one.what == What::EarlierVersions)?;
    let number = |shown: &Shown| match shown {
        Shown::Number(number) => Some(*number),
        _ => None,
    };
    let two = [number(&one.values.here), number(&one.values.there)];
    let fewer = two.into_iter().flatten().min()?;
    let count = fmt::integer(fewer, current_language());
    Some(tr!("differences.fate.oldest_go", count = count))
}

/// When an answer goes into the file: at once, unless something `is_left` of
/// the questions, `all` of them.
fn saved(is_left: bool, all: usize, shared: Option<&SharedString>) -> SharedString {
    if is_left {
        return tr!("differences.saved.after_the_last");
    }
    let count = || fmt::count(all);
    match (shared, all > 1) {
        (None, false) => tr!("differences.saved.at_once"),
        (Some(vault), false) => tr!("differences.saved.at_once_for", vault = vault),
        (None, true) => tr!("differences.saved.all", count = count()),
        (Some(vault), true) => tr!("differences.saved.all_for", count = count(), vault = vault),
    }
}

/// Numbers and kinds only: the words are out of a vault.
impl std::fmt::Debug for DifferencePage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DifferencePage")
            .field("fields", &self.fields.len())
            .field("left_out", &self.left_out)
            .field("once", &self.once.len())
            .field("loses", &self.look_first.is_some())
            .finish_non_exhaustive()
    }
}

/// Only where it leads: the label has the name of an entry in it.
impl std::fmt::Debug for Next {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Next")
            .field("to", &self.to)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for DifferenceLine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DifferenceLine")
            .field("answered", &self.from.is_some())
            .finish_non_exhaustive()
    }
}
