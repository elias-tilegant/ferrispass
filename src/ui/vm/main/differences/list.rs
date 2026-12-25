//! "Differences" as a list of the window: one row for each question, in the
//! order they are put.
//!
//! A row stands for a thing, which can be an entry, a folder or a setting of
//! the vault, and an entry can be gone on this Mac. So the key of a row is
//! that of no entry, also where the thing is one: whatever the window does
//! with the entry that is selected finds nothing under it.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher as _, RandomState};
use std::rc::Rc;
use std::sync::LazyLock;

use gpui::SharedString;

use super::super::index::{Index, Indexed, ListKind};
use super::super::rows::ListItem;
use super::super::{EntryKey, names};
use super::decided::LeftBehind;
use super::{
    DifferenceLine, GoesTo, Next, Overview, answered, between, line_in, many, order, waits,
};
use crate::app::differences::{Differences, Other, Phase};
use crate::app::kinds::Sid;
use crate::app::read::VaultSession;
use crate::domain::FaviconImage;
use crate::i18n::fmt;
use crate::keepass::merge::question::{Question, Shown, Thing, What};
use crate::tr;
use crate::ui::ds::components::main_window::TileLetter;

/// What the list says, worked out once for each state of the questions. The
/// pictures are not in it: those of the entries are in the index of the vault.
pub struct DifferencesVm {
    /// Under the head of the list: between which two places, or how many are
    /// answered.
    pub line: SharedString,
    /// The same where a verb beside it needs the room.
    pub in_short: SharedString,
    rows: Vec<Asked>,
    /// So many of the rows are about a secret and stand first, under a head of
    /// their own.
    secrets: Option<usize>,
    /// There are so many entries that each sort of them has its turn.
    are_many: bool,
    /// The secrets have their answers, and one is offered for what is left.
    is_down_to_the_rest: bool,
    /// The page before the first question, with many of them.
    pub(in super::super) overview: Option<Rc<Overview>>,
    other: Other,
    /// Somebody can still answer.
    is_asking: bool,
}

#[derive(Clone)]
struct Asked {
    line: DifferenceLine,
    /// Its answer is in the file.
    is_saved: bool,
    /// The side the answer leaves, if the entry keeps it.
    left: Option<LeftBehind>,
    /// One answer for all is about it as well.
    is_meant: bool,
    /// Somebody has to look at it: one of a few secrets, or something no
    /// single answer can be about.
    is_looked_at: bool,
    /// The picture of an entry this vault does not have.
    otherwise: Picture,
}

/// One row of the list.
#[derive(Clone, PartialEq)]
pub struct DifferenceRow {
    pub key: EntryKey,
    /// Of an entry. A folder and the vault have their own.
    pub picture: Option<Picture>,
    pub line: DifferenceLine,
    /// It is marked while somebody is asked about all at once.
    pub is_meant: bool,
    /// Its answer is in the file.
    pub is_saved: bool,
}

/// What the tile of an entry shows.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub kind: ListKind,
    pub sid: Option<Sid>,
    pub icon: Option<FaviconImage>,
    pub letter: Option<TileLetter>,
    pub production: bool,
}

impl Picture {
    fn of(entry: &Indexed) -> Self {
        Self {
            kind: entry.kind,
            sid: entry.sid.clone(),
            icon: entry.icon.clone(),
            letter: entry.letter(),
            production: entry.production,
        }
    }

    /// As far as the question knows the entry: a website has its letter.
    fn of_what_is_asked(question: &Question) -> Self {
        let mut settled = question.settled.iter();
        let is_set =
            |(what, shown): &(What, Shown)| *what == What::Website && *shown != Shown::NotSet;
        let differs = question.differences.iter();
        let has_website =
            settled.any(is_set) || differs.map(|one| &one.what).any(|it| *it == What::Website);
        let (kind, letter) = if has_website {
            let name = names::some_name(&question.name);
            (ListKind::Web, name.and_then(|name| TileLetter::of(&name)))
        } else {
            (ListKind::Password, None)
        };
        Self {
            kind,
            sid: None,
            icon: None,
            letter,
            production: false,
        }
    }
}

impl EntryKey {
    /// The key of the row about `thing`. A number stands in it, another one in
    /// every run of the app: the name of a setting can be in the thing, and a
    /// key gets printed.
    pub fn of_a_thing(vault: VaultSession, thing: &Thing) -> Self {
        static NUMBERS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        Self::new(vault, &format!("asked-{:016x}", NUMBERS.hash_one(thing)))
    }
}

impl DifferencesVm {
    pub fn of(all: Differences<'_>) -> Self {
        let (order, secrets) = order(all.questions());
        let questions: Vec<&Question> = order.iter().map(|at| &all.questions()[*at]).collect();
        let mut named: HashMap<SharedString, usize> = HashMap::new();
        for question in &questions {
            *named.entry(super::name_of(question)).or_default() += 1;
        }
        let left = many::left(all);
        let meant = left.at_once().iter();
        let meant: HashSet<&Thing> = meant.map(|question| &question.thing).collect();
        let rows = questions.into_iter().map(|question| {
            // Two customers can both have an NHP 100.
            let is_one_of_many = named[&super::name_of(question)] > 1;
            let place = is_one_of_many.then(|| way_to(question)).flatten();
            let answer = all.answer(&question.thing);
            Asked {
                line: line_in(question, answer, all.other(), place),
                is_saved: false,
                left: LeftBehind::of(question, answer, all.other()),
                is_meant: meant.contains(&question.thing),
                is_looked_at: left.is_looked_at(question),
                otherwise: Picture::of_what_is_asked(question),
            }
        });
        let rows: Vec<Asked> = rows.collect();
        let open = rows.iter().filter(|row| row.line.from.is_none()).count();
        let line = match rows.len() {
            1 => between(all.other()),
            many => answered(open, many),
        };
        Self {
            in_short: match rows.len() - open {
                0 => line.clone(),
                answered => tr!(
                    "differences.answered.in_short",
                    answered = fmt::count(answered)
                ),
            },
            line,
            rows,
            secrets,
            are_many: many::are_many(all.questions()),
            is_down_to_the_rest: left.before_the_rest().is_some(),
            overview: left.overview(all).map(Rc::new),
            other: all.other(),
            is_asking: all.phase() == Phase::Asking,
        }
    }

    /// The same list once the answers are in the file: all of them, if each row
    /// has one and it is among `things`.
    pub(super) fn all_saved(&self, things: &[Thing]) -> Option<Self> {
        let is_saved = |row: &Asked| row.line.from.is_some() && things.contains(&row.line.thing);
        if !self.rows.iter().all(is_saved) {
            return None;
        }
        let rows = self.rows.iter().map(|row| {
            let mut row = row.clone();
            let line = &mut row.line;
            line.says = tr!(
                "differences.row.saved",
                name = line.name,
                what = line.what,
                from = line.from.clone().unwrap_or_default()
            );
            row.is_saved = true;
            row
        });
        Some(Self {
            line: self.line.clone(),
            in_short: self.line.clone(),
            rows: rows.collect(),
            secrets: self.secrets,
            are_many: self.are_many,
            is_down_to_the_rest: false,
            overview: None,
            other: self.other,
            is_asking: false,
        })
    }

    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn only_one(&self) -> Option<&Thing> {
        match &self.rows[..] {
            [one] => Some(&one.line.thing),
            _ => None,
        }
    }

    pub(super) fn left_behind(&self) -> Vec<&LeftBehind> {
        self.rows
            .iter()
            .filter_map(|row| row.left.as_ref())
            .collect()
    }

    /// How many there are, for the head of the list. Of one it says nothing.
    pub fn number(&self) -> Option<usize> {
        Some(self.rows.len()).filter(|rows| *rows > 1)
    }

    pub fn offers_all_at_once(&self) -> bool {
        self.rows.iter().any(|row| row.is_meant)
    }

    /// What the verb for that is called, here and on the page it begins with.
    pub fn at_once(&self) -> SharedString {
        many::at_once(self.is_down_to_the_rest)
    }

    /// What one answer for all is about.
    pub(super) fn meant_at_once(&self) -> Vec<Thing> {
        let meant = self.rows.iter().filter(|row| row.is_meant);
        meant.map(|row| row.line.thing.clone()).collect()
    }

    /// The sentence under the list of the vault called `vault`, while it waits
    /// for somebody.
    pub fn waits(&self, vault: &SharedString) -> Option<SharedString> {
        self.is_asking.then(|| waits(self.other, vault))
    }

    /// The row to begin with: the first one without an answer.
    pub fn first(&self, vault: VaultSession) -> Option<EntryKey> {
        let open = self.rows.iter().find(|row| row.line.from.is_none());
        let first = open.or(self.rows.first())?;
        Some(EntryKey::of_a_thing(vault, &first.line.thing))
    }

    pub(in super::super) fn has(&self, key: &EntryKey, vault: VaultSession) -> bool {
        let mut things = self.rows.iter().map(|row| &row.line.thing);
        things.any(|thing| EntryKey::of_a_thing(vault, thing) == *key)
    }

    /// What to go on with after the question about `thing`: the next one below
    /// it without an answer, and after the last one the first of them.
    ///
    /// With many entries whoever is at one that has to be looked at goes on to
    /// the others of its group, then to those of the other one, and last to
    /// one answer for the rest.
    pub(in super::super) fn next_after(&self, thing: &Thing, vault: VaultSession) -> Option<Next> {
        let at = self.rows.iter().position(|row| row.line.thing == *thing)?;
        let is_open = |row: &usize| self.rows[*row].line.from.is_none();
        let mut others = (at + 1..self.rows.len()).chain(0..at).filter(is_open);
        let is_secret = |row: usize| self.secrets.is_some_and(|secrets| row < secrets);
        let is_beside = |row: usize| is_secret(row) == is_secret(at);
        // Among more secrets than somebody looks at, the next one is a secret.
        let is_looked_at =
            |row: usize| self.rows[row].is_looked_at || is_secret(row) && is_secret(at);
        let next = if self.are_many && is_looked_at(at) {
            let looked_at = others.clone().filter(|row| is_looked_at(*row));
            // The first of those that are beside it, or else of the others.
            let next = looked_at.min_by_key(|row| !is_beside(*row));
            if next.is_none() && self.offers_all_at_once() {
                return Some(Next {
                    to: GoesTo::AllAtOnce,
                    label: if self.is_down_to_the_rest {
                        tr!("differences.at_once.rest.go_on")
                    } else {
                        self.at_once()
                    },
                });
            }
            next
        } else {
            None
        };
        let next = &self.rows[next.or_else(|| others.next())?].line;
        Some(Next {
            to: GoesTo::Row(EntryKey::of_a_thing(vault, &next.thing)),
            label: tr!("security.saved.next", entry = next.name),
        })
    }

    /// `index` is the one of this vault.
    pub(in super::super) fn items(&self, index: &Index) -> Vec<ListItem> {
        let mut items = Vec::with_capacity(self.rows.len() + 2);
        for (at, row) in self.rows.iter().enumerate() {
            match self.secrets {
                Some(_) if at == 0 => {
                    items.push(ListItem::Head(tr!("differences.head.secrets")));
                }
                Some(secrets) if at == secrets => {
                    items.push(ListItem::Head(tr!("differences.head.others")));
                }
                _ => {}
            }
            let line = row.line.clone();
            let picture = match &line.thing {
                Thing::Entry(id) => {
                    let entry = index.get(&index.key(&id.to_string()));
                    Some(entry.map_or_else(|| row.otherwise.clone(), Picture::of))
                }
                Thing::Folder(_) | Thing::Setting(_) => None,
            };
            items.push(ListItem::Difference(Box::new(DifferenceRow {
                key: EntryKey::of_a_thing(index.id.session(), &line.thing),
                picture,
                line,
                is_meant: row.is_meant,
                is_saved: row.is_saved,
            })));
        }
        items
    }
}

/// The folders a thing is in on this Mac, from the top down.
fn way_to(question: &Question) -> Option<SharedString> {
    let folders = question.folders.iter();
    let named: Vec<SharedString> = folders.filter_map(|name| names::some_name(name)).collect();
    (!named.is_empty()).then(|| named.join(", ").into())
}
