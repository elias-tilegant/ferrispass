//! What somebody has answered, written down next to what it is about.
//!
//! Times and contents do not say whether a version was decided on by a person
//! or came from a clock that is ahead. So an answer leaves a marker in the
//! plugin data of its entry or folder. It holds times only, and never anything
//! an entry holds.
//!
//! One key for each answer, by its own time. So the answers of two devices
//! stand next to each other, also after a merge by a version that knows
//! nothing of them.
//!
//! A marker belongs to the entry and not to one of its versions. FerrisPass
//! takes it out of the versions it archives. KeePassXC leaves it there when it
//! brings two files together, so it is read from them as well.
//!
//! A damaged marker says nothing. One that somebody has made up on purpose, with
//! times that could be real, counts like an answer. Whoever can write it has
//! opened the vault with its password, and can replace the passwords in it as
//! well. In a vault that keeps no earlier versions nothing is left of what such
//! a marker decides against.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, NaiveDateTime};
use keepass::db::{CustomDataItem, CustomDataValue, Database, EntryRef, GroupRef};
use uuid::Uuid;

use super::Side;
use super::common::told;

const KEY: &str = "FerrisPass.Answer.";
/// Followed by the time of a deletion an entry has outlived in the trash.
const STAYED: &str = "FerrisPass.Stayed.";

/// How many answers stay with one entry. KeePassXC shows a line for each.
const MOST: usize = 5;

/// The last second a file can hold, at the end of the year 9999.
const LAST_SECOND: i64 = 253_402_300_799;

/// How many words of a marker are read. This app writes fewer.
const WORDS: usize = 100;

pub(in crate::keepass) type PluginData = HashMap<String, CustomDataItem>;

/// A time as the file has it, with 0 for one that says nothing.
pub(super) fn seconds(time: Option<NaiveDateTime>) -> i64 {
    told(time).map_or(0, |time| time.and_utc().timestamp())
}

/// One of two things was taken, and named by the time it was made at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Choice {
    pub took: i64,
    pub against: i64,
}

impl Choice {
    fn between([ours, theirs]: [i64; 2], took: Side) -> Self {
        let (took, against) = match took {
            Side::Local => (ours, theirs),
            Side::Remote => (theirs, ours),
        };
        Self { took, against }
    }

    fn names(&self, time: i64) -> bool {
        [self.took, self.against].contains(&time)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Answer {
    /// Two versions of an entry.
    pub content: Option<Choice>,
    /// Two folders, by when it was moved there.
    pub folder: Option<Choice>,
    /// The deletion it was kept in spite of.
    pub kept: Option<i64>,
    /// The deletion somebody has agreed to.
    pub gone: Option<i64>,
}

impl Answer {
    /// Two versions, by when they were made.
    pub(super) fn about_versions(times: [i64; 2], took: Side) -> Self {
        Self {
            content: Some(Choice::between(times, took)),
            ..Self::default()
        }
    }

    /// Two folders, by when it was moved there.
    pub(super) fn about_folders(moved: [Option<NaiveDateTime>; 2], took: Side) -> Self {
        Self {
            folder: Some(Choice::between(moved.map(seconds), took)),
            ..Self::default()
        }
    }
}

/// What is written down about one entry or folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Answered {
    /// All answers, by when they were given.
    given: BTreeMap<i64, BTreeSet<Answer>>,
    /// The deletions an entry has outlived in the trash, because it had a
    /// version they did not know. Nobody has said so, and it is no answer. But
    /// that version can be gone everywhere soon. Then a device that had known
    /// all the others would delete the entry again and this one bring it back,
    /// for ever.
    stayed: BTreeSet<i64>,
}

impl Answered {
    pub(super) fn of_entry(entry: &EntryRef<'_>) -> Self {
        let mut answered = Self::default();
        answered.read(&entry.custom_data);
        let earlier = entry.history.iter().flat_map(|list| list.get_entries());
        for version in earlier {
            answered.read(&version.custom_data);
        }
        answered.keep_the_latest();
        answered
    }

    pub(super) fn of_folder(folder: &GroupRef<'_>) -> Self {
        let mut answered = Self::default();
        answered.read(&folder.custom_data);
        answered.keep_the_latest();
        answered
    }

    pub(super) fn add(&mut self, at: NaiveDateTime, answer: Answer) {
        self.given
            .entry(seconds(Some(at)))
            .or_default()
            .insert(answer);
    }

    fn unite(&mut self, other: Self) {
        for (at, answers) in other.given {
            self.given.entry(at).or_default().extend(answers);
        }
        self.stayed.extend(other.stayed);
    }

    /// Only what is said about deletions the vault still knows of, and about
    /// the last one. That can be one by another program, which leaves nothing.
    fn forget_old_deletions(&mut self, id: Uuid, recorded: &HashSet<(Uuid, i64)>) {
        let last = self.stayed.last().copied();
        let is_known = |at: &i64| recorded.contains(&(id, *at));
        self.stayed.retain(|at| Some(*at) == last || is_known(at));
    }

    fn keep_the_latest(&mut self) {
        while self.given.len() > MOST {
            self.given.pop_first();
        }
    }

    fn read(&mut self, data: &PluginData) {
        // Not one no calendar has. It would push the others out.
        let is_a_time = |at: &i64| *at > 0 && DateTime::from_timestamp(*at, 0).is_some();
        let named = |key: &str, kind| {
            let at = key.strip_prefix(kind).and_then(|at| at.parse().ok());
            at.filter(is_a_time)
        };
        for (key, item) in data {
            self.stayed.extend(named(key, STAYED));
            if let Some(at) = named(key, KEY)
                && let Some(CustomDataValue::String(text)) = &item.value
            {
                let answers = read(text);
                // One that says nothing would take the place of another one.
                if !answers.is_empty() {
                    self.given.entry(at).or_default().extend(answers);
                }
            }
        }
    }

    fn all(&self) -> impl Iterator<Item = &Answer> {
        self.given.values().flatten()
    }

    pub(super) fn choices(&self, time: i64) -> impl Iterator<Item = &Choice> {
        let answers = self.given.get(&time).into_iter().flatten();
        answers.filter_map(|answer| answer.content.as_ref())
    }

    /// Every version somebody has decided about, and what came out of it. The
    /// latest is last.
    pub(super) fn times(&self) -> BTreeSet<i64> {
        let about = self.given.keys().flat_map(|at| {
            let choices = self.choices(*at);
            choices.flat_map(|it| [*at, it.took, it.against])
        });
        about.filter(|time| *time != 0).collect()
    }

    /// When somebody has decided here what the `other` one says about its
    /// version of this time.
    pub(super) fn same_as(&self, other: &Self, time: i64) -> Vec<i64> {
        let same = |at: &i64| {
            let mut choices = other.choices(time);
            choices.any(|choice| self.choices(*at).any(|own| own == choice))
        };
        self.given.keys().copied().filter(same).collect()
    }

    /// How many versions can have been made in this second. If somebody has
    /// taken one of two that were made in one second, nothing says which one.
    /// Then somebody else can have taken the other one.
    pub(super) fn made_in(&self, time: i64) -> usize {
        let made = |choice: &Choice| if choice.took == choice.against { 2 } else { 1 };
        self.choices(time).map(made).sum::<usize>().max(1)
    }

    /// Whether the `other` side, if it has decided about a version of this
    /// time, means the one that was made here. Two people can have decided two
    /// things in one second, or one has decided in the second in which the
    /// other one has changed something. Then each has to know the answers of
    /// the other one, or one has decided between the two.
    pub(super) fn is_meant_by(&self, other: &Self, time: i64) -> bool {
        let answers = || other.all().filter_map(|answer| answer.content.as_ref());
        let is_known =
            |choice: &Choice| choice.took != choice.against && answers().any(|it| it == choice);
        answers().any(|it| [it.took, it.against] == [time; 2])
            || (self.choices(time).all(is_known)
                && self.has_heard_of(other, time)
                && self.made_in(time) == 1)
    }

    /// Whether it knows what the `other` side has decided in its version of
    /// this time.
    pub(super) fn has_heard_of(&self, other: &Self, time: i64) -> bool {
        let is_known = |choice: &Choice| {
            self.all()
                .any(|answer| answer.content.as_ref() == Some(choice))
        };
        other.choices(time).all(is_known)
    }

    /// Whether it knows all the `other` side has decided. What had to make
    /// room here for later answers does not count.
    pub(super) fn knows_all_of(&self, other: &Self) -> bool {
        let is_full = self.given.len() >= MOST;
        let first = self.given.keys().next().filter(|_| is_full);
        let times = other.given.keys();
        let mut later = times.filter(|at| first.is_none_or(|first| *at >= first));
        later.all(|at| self.has_heard_of(other, *at))
    }

    /// What was answered here in one way and there in the other, and neither
    /// side has heard of that. The times are those of the two versions that
    /// have come out of it.
    pub(super) fn opposed_to(&self, other: &Self) -> Vec<[i64; 2]> {
        let given = |side: &Self| -> BTreeMap<Choice, i64> {
            let every = side.given.iter().flat_map(|(at, answers)| {
                let choices = answers.iter().filter_map(|answer| answer.content);
                choices.map(|choice| (choice, *at))
            });
            every.collect()
        };
        let [here, there] = [given(self), given(other)];
        let unheard = here
            .iter()
            .filter(|(choice, _)| !there.contains_key(choice));
        let opposed = unheard.filter_map(|(choice, at)| {
            let opposite = Choice {
                took: choice.against,
                against: choice.took,
            };
            let is_unheard = *choice != opposite && !here.contains_key(&opposite);
            let other_at = there.get(&opposite).filter(|_| is_unheard)?;
            Some([*at, *other_at])
        });
        opposed.collect()
    }

    fn moves(&self, time: i64) -> impl Iterator<Item = &Choice> {
        let answers = self.given.get(&time).into_iter().flatten();
        answers.filter_map(|answer| answer.folder.as_ref())
    }

    /// Whether it was moved at this time by an answer.
    pub(super) fn has_moved(&self, time: i64) -> bool {
        self.moves(time).next().is_some()
    }

    /// Whether somebody has decided here about what the other side has moved
    /// at this time, or it was that answer itself.
    pub(super) fn knows_move(&self, other: &Self, time: i64) -> bool {
        let mut folders = self.all().filter_map(|answer| answer.folder.as_ref());
        // The two stand in two folders. If both were moved there in one second,
        // two answers that sound the same are two.
        let is_clear = |choice: &Choice| choice.took != choice.against;
        folders.any(|choice| {
            let mut same = other.moves(time).filter(|move_| *move_ == choice);
            choice.names(time) || same.any(is_clear)
        })
    }

    /// Whether somebody has decided here to keep it in spite of this deletion.
    pub(super) fn has_kept(&self, deletion: i64) -> bool {
        self.all().any(|answer| answer.kept == Some(deletion))
    }

    /// Whether it has outlived this one deletion in the trash. A later one
    /// counts, and outside the trash somebody is asked.
    pub(super) fn has_stayed(&self, deletion: i64) -> bool {
        self.stayed.contains(&deletion)
    }

    /// Whether it was kept here in spite of a deletion somebody has agreed to
    /// on the other side, and neither has heard of the other one.
    pub(super) fn is_against(&self, other: &Self) -> bool {
        let agreed = |side: &Self, deletion| side.all().any(|it| it.gone == Some(deletion));
        let mut kept = self.all().filter_map(|answer| answer.kept);
        kept.any(|deletion| {
            agreed(other, deletion) && !agreed(self, deletion) && !other.has_kept(deletion)
        })
    }

    fn write(&self, data: &mut PluginData) {
        drop_answers(data);
        let mut say = |kind: &str, at: i64, text: String| {
            let time = DateTime::from_timestamp(at, 0);
            let item = CustomDataItem {
                value: Some(CustomDataValue::String(text)),
                last_modification_time: time.map(|time| time.naive_utc()),
            };
            data.insert(format!("{kind}{at}"), item);
        };
        for (at, answers) in &self.given {
            let words: Vec<String> = answers.iter().map(write).collect();
            say(KEY, *at, words.join(" "));
        }
        for at in &self.stayed {
            say(STAYED, *at, "in the trash".into());
        }
    }
}

/// Whether this key is about one entry or folder, and none of its versions.
pub(in crate::keepass) fn is_answer(key: &str) -> bool {
    key.starts_with(KEY) || key.starts_with(STAYED)
}

/// For whoever copies the plugin data of an entry: into a version of it, or
/// into another entry with the same contents. Nobody was asked about those.
pub(in crate::keepass) fn drop_answers(data: &mut PluginData) {
    data.retain(|key, _| !is_answer(key));
}

/// Words this version does not know are left out, so that a later one can add
/// some. What repeats begins another answer: two were given in one second.
///
/// If it names a version with a time none can have, nobody has answered this.
fn read(text: &str) -> Vec<Answer> {
    let mut answers = vec![Answer::default()];
    let mut name = "";
    for word in text.split_ascii_whitespace().take(WORDS) {
        let Ok(time) = word.parse::<i64>() else {
            name = word;
            continue;
        };
        if matches!(name, "took" | "against") && !(0..=LAST_SECOND).contains(&time) {
            return Vec::new();
        }
        let is_next = {
            let last = answers.last().expect("one from the start");
            match name {
                "took" => last.content.is_some(),
                "folder-took" => last.folder.is_some(),
                "kept" => last.kept.is_some(),
                "gone" => last.gone.is_some(),
                _ => false,
            }
        };
        if is_next {
            answers.push(Answer::default());
        }
        let last = answers.last_mut().expect("one from the start");
        let chosen = |took| Choice { took, against: 0 };
        let add = |choice: &mut Option<Choice>| {
            if let Some(choice) = choice {
                choice.against = time;
            }
        };
        match name {
            "took" => last.content = Some(chosen(time)),
            "against" => add(&mut last.content),
            "folder-took" => last.folder = Some(chosen(time)),
            "folder-against" => add(&mut last.folder),
            "kept" => last.kept = Some(time),
            "gone" => last.gone = Some(time),
            _ => {}
        }
    }
    answers.retain(|answer| *answer != Answer::default());
    answers
}

fn write(answer: &Answer) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut say = |name: &str, time: Option<i64>| {
        words.extend(time.map(|time| format!("{name} {time}")));
    };
    for (took, against, choice) in [
        ("took", "against", &answer.content),
        ("folder-took", "folder-against", &answer.folder),
    ] {
        if let Some(choice) = choice {
            say(took, Some(choice.took));
            say(against, Some(choice.against));
        }
    }
    say("kept", answer.kept);
    say("gone", answer.gone);
    words.join(" ")
}

/// What somebody has answered in this merge, by the id of what it is about.
pub(super) type Given = Vec<(Uuid, NaiveDateTime, Answer)>;

/// Give the merged vault the answers of both sides and the new ones, and what
/// has `stayed` in the trash. They stand with the entry, and in none of its
/// earlier versions. A marker nobody can read goes. Two devices that each have
/// another one would write them back and forth.
pub(super) fn unite(
    merged: &mut Database,
    sides: [&Database; 2],
    given: Given,
    stayed: impl Iterator<Item = (Uuid, i64)>,
) {
    let mut new: HashMap<Uuid, Answered> = HashMap::new();
    for (id, at, answer) in given {
        new.entry(id).or_default().add(at, answer);
    }
    for (id, deletion) in stayed {
        new.entry(id).or_default().stayed.insert(deletion);
    }
    let recorded = super::deleted::recorded(merged);
    merged.foreach_entry_mut(|mut entry| {
        let id = entry.id();
        let of_sides = sides.map(|db| db.entry(id).map(|entry| Answered::of_entry(&entry)));
        let mut answered = new.remove(&id.uuid()).unwrap_or_default();
        of_sides
            .into_iter()
            .flatten()
            .for_each(|other| answered.unite(other));
        answered.keep_the_latest();
        answered.forget_old_deletions(id.uuid(), &recorded);
        answered.write(&mut entry.custom_data);
        crate::keepass::history::without_answers(&mut entry);
    });
    let folders: Vec<_> = merged.iter_all_groups().map(|folder| folder.id()).collect();
    for id in folders {
        let of_sides = sides.map(|db| db.group(id).map(|folder| Answered::of_folder(&folder)));
        let mut answered = new.remove(&id.uuid()).unwrap_or_default();
        of_sides
            .into_iter()
            .flatten()
            .for_each(|other| answered.unite(other));
        answered.keep_the_latest();
        answered.forget_old_deletions(id.uuid(), &recorded);
        if let Some(mut folder) = merged.group_mut(id) {
            answered.write(&mut folder.custom_data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> CustomDataItem {
        CustomDataItem {
            value: Some(CustomDataValue::String(text.into())),
            last_modification_time: None,
        }
    }

    #[test]
    fn an_answer_is_read_as_it_was_written() {
        let answer = Answer {
            content: Some(Choice {
                took: 5,
                against: 7,
            }),
            folder: Some(Choice {
                took: -3,
                against: 4,
            }),
            kept: Some(9),
            gone: None,
        };
        let text = write(&answer);
        assert_eq!(
            text,
            "took 5 against 7 folder-took -3 folder-against 4 kept 9"
        );
        assert_eq!(read(&text), [answer]);
    }

    /// Two devices, one second, one key.
    #[test]
    fn two_answers_of_one_second_are_both_kept() {
        let of = |text: &str| {
            let mut answered = Answered::default();
            answered.read(&PluginData::from([(format!("{KEY}20"), item(text))]));
            answered
        };
        let mut both = of("took 5 against 6");
        both.unite(of("took 6 against 5"));
        let mut data = PluginData::new();
        both.write(&mut data);
        let mut again = Answered::default();
        again.read(&data);
        assert_eq!(again.given[&20].len(), 2);
        assert_eq!(again, both);
    }

    /// An older answer had to make room here. That it is not there says
    /// nothing. With room left it would.
    #[test]
    fn an_answer_that_had_to_make_room_is_not_missing() {
        let of = |times: &[i64]| {
            let mut answered = Answered::default();
            for at in times {
                let text = format!("took {} against {}", at - 1, at - 2);
                answered.read(&PluginData::from([(format!("{KEY}{at}"), item(&text))]));
            }
            answered.keep_the_latest();
            answered
        };
        let older = of(&[100, 200]);
        assert!(of(&[200, 300, 400, 500, 600]).knows_all_of(&older));
        assert!(!of(&[200, 300, 400, 500]).knows_all_of(&older));
    }

    /// Whoever can write the file can write anything here.
    #[test]
    fn a_marker_somebody_has_made_up_costs_nothing() {
        let many = format!("took 1 against {}", "2 ".repeat(1_000_000));
        let mut data: PluginData = (0..1_000)
            .map(|at| (format!("{KEY}{at}"), item("took 1 against 2")))
            .collect();
        data.insert(format!("{KEY}{}", i64::MAX), item("took 1 against 2"));
        data.insert(format!("{KEY}5000"), item(&many));
        data.insert(
            format!("{KEY}{}", i64::MIN),
            item("took 99999999999999999999"),
        );
        data.insert(format!("{KEY}never"), item("took 1 against 2"));
        for says_nothing in ["against 3 kept yes later 5 took", ""] {
            let at = 6_000 + says_nothing.len();
            data.insert(format!("{KEY}{at}"), item(says_nothing));
        }
        let mut answered = Answered::default();
        answered.read(&data);
        answered.keep_the_latest();
        assert_eq!(answered.given.len(), MOST);
        let (latest, answers) = answered.given.last_key_value().expect("an answer");
        assert_eq!(*latest, 5000);
        let choice = answers.first().and_then(|answer| answer.content.as_ref());
        assert_eq!(
            choice,
            Some(&Choice {
                took: 1,
                against: 2
            })
        );
        let mut written = PluginData::new();
        answered.write(&mut written);
        assert_eq!(written.len(), MOST);
    }
}
