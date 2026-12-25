//! "All decided": what stands beside the list once every answer is in the
//! file, until somebody goes on.
//!
//! The questions have gone from the app by then. So the list stays as it was,
//! with a check on each row, and none of them is selected: there is nothing
//! left to ask. Of a question the page keeps where the side is that nobody
//! took. New questions end the page, and so does another language.

use std::rc::Rc;

use gpui::SharedString;

use super::super::index::Index;
use super::super::named::enumerated;
use super::super::{Apart, EntryKey, MainWindowVm, Place};
use super::at_once::NAMED;
use super::{from, is_only_place, is_only_two, name_of, opposite};
use crate::app::OpenVaultId;
use crate::app::differences::Other;
use crate::i18n::{current_language, fmt};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing, What};
use crate::{tp, tr};

/// The page that says so.
#[derive(Clone, PartialEq, Eq)]
pub struct AllDecided {
    pub title: SharedString,
    pub says: SharedString,
    /// Where the sides are that nobody took.
    pub look_up: Option<SharedString>,
    /// Where it goes on: to the entry, if it was about one, or to all of them.
    pub goes_on: SharedString,
}

/// What a row of that page leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Behind {
    Entry(EntryKey),
    Folder(Place),
}

/// The side of an entry nobody took, which is among its earlier versions now.
#[derive(Clone)]
pub(super) struct LeftBehind {
    name: SharedString,
    from: SharedString,
    is_password: bool,
}

impl LeftBehind {
    pub fn of(question: &Question, answer: Option<Side>, other: Other) -> Option<Self> {
        let left = opposite(answer?);
        let is_there = matches!(question.thing, Thing::Entry(_))
            && question.deleted.is_none()
            && !is_only_place(question)
            && *question.other_stays.on(left);
        is_there.then(|| Self {
            name: name_of(question),
            from: from(other, left),
            is_password: is_only_two(question, &What::Password),
        })
    }
}

/// What the window keeps while the page shows.
pub(in super::super) struct Decided {
    /// What it was about, if that was one entry.
    entry: Option<EntryKey>,
    /// The vault still has it, and not in the trash.
    is_there: bool,
    page: Rc<AllDecided>,
}

fn goes_on(is_there: bool) -> SharedString {
    if is_there {
        tr!("differences.decided.to_the_entry")
    } else {
        tr!("differences.decided.to_all")
    }
}

/// `left` is about the `all` things that were decided.
fn look_up(left: &[&LeftBehind], all: usize) -> Option<SharedString> {
    match left {
        [] => None,
        [one] if all == 1 && one.is_password => {
            Some(tr!("differences.decided.if_it_fails", from = one.from))
        }
        few if few.len() <= NAMED => {
            let names = few.iter().map(|one| one.name.clone());
            let names = enumerated(names.collect(), 0)?;
            Some(tr!("differences.decided.others", names = names))
        }
        many => {
            let count = fmt::integer(many.len() as u64, current_language());
            Some(tr!("differences.decided.many_others", count = count))
        }
    }
}

impl MainWindowVm {
    /// These are in the file for good. The view says so before the refresh that
    /// finds no question any more. If the list shows an answer for each of its
    /// rows and all of them are among `things`, everything is decided. The page
    /// that says so is there after a search that is over it now.
    pub fn settled(&mut self, vault: OpenVaultId, things: &[Thing]) {
        if self.care.vault_in_question() != Some(vault) {
            return;
        }
        let Some(built) = &mut self.care.differences else {
            return;
        };
        let Some(list) = built.page.all_saved(things) else {
            return;
        };
        let count = list.len();
        let entry = match list.only_one() {
            Some(Thing::Entry(id)) => Some(EntryKey::new(vault.session(), &id.to_string())),
            _ => None,
        };
        self.care.decided = Some(Decided {
            entry,
            is_there: false,
            page: Rc::new(AllDecided {
                title: tr!("differences.decided.title"),
                says: tp!("differences.decided.says", count),
                look_up: look_up(&list.left_behind(), count),
                goes_on: goes_on(false),
            }),
        });
        built.page = Rc::new(list);
        self.care.at_once = None;
        if !self.is_searching() {
            self.select(None);
        }
    }

    /// The page that says that all is decided, while it shows.
    pub fn all_decided(&self) -> Option<&Rc<AllDecided>> {
        let decided = self.care.decided.as_ref()?;
        matches!(self.apart(), Some(Apart::Differences(_))).then_some(&decided.page)
    }

    /// The entry the page goes on with.
    pub fn decided_entry(&self) -> Option<&EntryKey> {
        self.all_decided()?;
        let decided = self.care.decided.as_ref()?;
        decided.entry.as_ref().filter(|_| decided.is_there)
    }

    /// What is behind a row of the list while the page shows, if it is still
    /// there. The keys of the rows are those of no entry.
    pub fn behind_a_decided_row(&self, row: &EntryKey) -> Option<Behind> {
        self.all_decided()?;
        let index = self.index.as_ref()?;
        match &self.list()?.difference(row)?.line.thing {
            Thing::Entry(id) => {
                let key = index.key(&id.to_string());
                index.get(&key).is_some().then_some(Behind::Entry(key))
            }
            Thing::Folder(id) => {
                let id = id.to_string();
                index.folder(&id)?;
                Some(Behind::Folder(Place::Group(id)))
            }
            Thing::Setting(_) => None,
        }
    }

    /// Whether going back leads to this entry.
    pub fn comes_from(&self, entry: &EntryKey) -> bool {
        let before = self.care.before.last();
        let choice = before.and_then(|before| before.choice.as_ref());
        choice.is_some_and(|choice| choice.key == *entry)
    }

    /// The entry can go while the page is there. Returns whether the page is
    /// another one.
    pub(in super::super) fn refresh_decided(&mut self, index: &Index) -> bool {
        let Some(decided) = &mut self.care.decided else {
            return false;
        };
        let entry = decided.entry.as_ref().and_then(|entry| index.get(entry));
        let is_there = entry.is_some_and(|entry| !entry.in_trash);
        if decided.is_there == is_there {
            return false;
        }
        decided.is_there = is_there;
        Rc::make_mut(&mut decided.page).goes_on = goes_on(is_there);
        true
    }
}

/// The words are out of a vault.
impl std::fmt::Debug for AllDecided {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AllDecided")
            .field("look_up", &self.look_up.is_some())
            .finish_non_exhaustive()
    }
}
