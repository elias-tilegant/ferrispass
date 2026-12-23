//! What stands in the place of an entry when none is shown.

use chrono::{DateTime, Days, Duration, Local, NaiveDate, TimeZone, Timelike as _};
use gpui::SharedString;

use super::index::{Index, ListKind};
use super::rows::{self, EntryRow};
use super::sidebar::named;
use super::{DetailVm, EntryKey, Place, names};
use crate::app::read::{KnownVault, OpenVault, VaultStanding};
use crate::i18n::fmt;
use crate::tr;

/// How many of the entries used last the page lists.
const RECENT: usize = 6;

/// The hours in which Ferris sleeps, on the clock on the wall.
const EVENING_FROM: u32 = 21;
const EVENING_TO: u32 = 5;

/// The right side of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Entry(Box<DetailVm>),
    NothingSelected(NothingSelected),
    /// The vault has no entry at all.
    NewVault,
    NoFavorites,
    /// Another place without entries, with the sentence that says so.
    EmptyPlace(SharedString),
    NoMatch(NoMatch),
}

impl Page {
    pub fn entry(&self) -> Option<&DetailVm> {
        match self {
            Self::Entry(entry) => Some(entry),
            _ => None,
        }
    }
}

/// The entries used last on one day.
#[derive(Clone, PartialEq)]
pub struct RecentDay {
    pub word: SharedString,
    pub rows: Vec<EntryRow>,
}

#[derive(Clone, PartialEq)]
pub struct NothingSelected {
    /// The last six entries used since the vault was unlocked, by day.
    pub days: Vec<RecentDay>,
    /// The kind of the entry used last, which Ferris holds.
    pub holds: Option<ListKind>,
    /// It is late, and he sleeps.
    pub asleep: bool,
    /// The line under the head. Once per evening it says that it is late.
    pub hint: SharedString,
}

/// A vault in the page of a search without a match.
#[derive(Clone, PartialEq, Eq)]
pub struct NamedVault {
    pub path: std::path::PathBuf,
    pub name: SharedString,
}

#[derive(Clone, PartialEq)]
pub struct NoMatch {
    /// What was searched for, for the head and for a new entry.
    pub query: SharedString,
    pub searched: Vec<NamedVault>,
    /// Unlocked, and not part of the search: it goes through one vault.
    pub not_searched: Vec<NamedVault>,
    pub locked: Vec<NamedVault>,
    /// Ferris turned everything upside down. Only when he really has: with a
    /// vault he did not look into, the page is the plain one.
    pub ferris: bool,
    /// What was searched, in his words or in plain ones.
    pub sentence: SharedString,
}

pub(super) fn no_match(query: &str, vaults: &[KnownVault]) -> NoMatch {
    let of = |standing: VaultStanding| -> Vec<NamedVault> {
        named(vaults)
            .into_iter()
            .filter(|(vault, _)| vault.standing == standing)
            .map(|(vault, name)| NamedVault {
                path: vault.path.clone(),
                name,
            })
            .collect()
    };
    let not_searched = of(VaultStanding::Unlocked);
    let locked = of(VaultStanding::Locked);
    let ferris = not_searched.is_empty() && locked.is_empty();
    NoMatch {
        query: names::name(query),
        searched: of(VaultStanding::Shown),
        not_searched,
        locked,
        ferris,
        sentence: if ferris {
            tr!("main.no_match.playful.searched")
        } else {
            tr!("main.no_match.searched")
        },
    }
}

/// The page of a place without entries, or `None` when the place has some.
pub(super) fn empty_place(index: &Index, place: &Place, count: usize) -> Option<Page> {
    if count > 0 {
        return None;
    }
    Some(match place {
        Place::Trash => Page::EmptyPlace(tr!("main.empty.trash")),
        _ if index.live == 0 => Page::NewVault,
        Place::Favorites => Page::NoFavorites,
        Place::RecentlyUsed => Page::EmptyPlace(tr!("main.empty.recent")),
        Place::TotpEnabled => Page::EmptyPlace(tr!("main.empty.codes")),
        Place::AllItems | Place::Group(_) | Place::Tag(_) => {
            Page::EmptyPlace(tr!("main.empty.folder"))
        }
    })
}

/// The evening `now` is in, by the day it began on. An evening ends at five
/// in the morning, so two o'clock belongs to the evening before.
pub fn evening<Tz: TimeZone>(now: &DateTime<Tz>) -> Option<NaiveDate> {
    let hour = now.hour();
    let day = now.date_naive();
    if hour >= EVENING_FROM {
        Some(day)
    } else if hour < EVENING_TO {
        day.checked_sub_days(Days::new(1))
    } else {
        None
    }
}

/// `says_evening` is whether this is the time in the evening that the line
/// about it stands there.
pub(super) fn nothing_selected(
    index: &Index,
    vault: &OpenVault<'_>,
    now: &DateTime<Local>,
    says_evening: bool,
) -> NothingSelected {
    let mut days: Vec<(NaiveDate, RecentDay)> = Vec::new();
    let mut holds = None;
    for entry in vault
        .entries_in(&Place::RecentlyUsed, "")
        .into_iter()
        .take(RECENT)
    {
        let (Some(used), Some(entry)) = (
            vault.last_used(&entry.id),
            index.get(&EntryKey::new(&entry.id)),
        ) else {
            continue;
        };
        holds = holds.or(Some(entry.kind));
        let day = used.date_naive();
        let row = rows::lone_row(index, entry, now);
        match days.last_mut() {
            Some((last, group)) if *last == day => group.rows.push(row),
            _ => days.push((
                day,
                RecentDay {
                    word: day_word(&used, now),
                    rows: vec![row],
                },
            )),
        }
    }
    // Right after unlocking there is nothing to go on with.
    let nothing_used = days.is_empty();
    NothingSelected {
        days: days.into_iter().map(|(_, day)| day).collect(),
        holds,
        asleep: evening(now).is_some(),
        hint: if says_evening {
            tr!("main.recent.playful.evening")
        } else if nothing_used {
            tr!("main.recent.fresh_hint")
        } else {
            tr!("main.recent.hint")
        },
    }
}

fn day_word(at: &DateTime<Local>, now: &DateTime<Local>) -> SharedString {
    match now.date_naive() - at.date_naive() {
        days if days == Duration::zero() => tr!("main.recent.today"),
        days if days == Duration::days(1) => tr!("main.recent.yesterday"),
        _ => fmt::date(at).into(),
    }
}

impl std::fmt::Debug for NothingSelected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let rows: Vec<usize> = self.days.iter().map(|day| day.rows.len()).collect();
        formatter
            .debug_struct("NothingSelected")
            .field("rows", &rows)
            .field("holds", &self.holds)
            .field("asleep", &self.asleep)
            .finish()
    }
}

impl std::fmt::Debug for NoMatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NoMatch")
            .field("query_chars", &self.query.chars().count())
            .field("searched", &self.searched.len())
            .field("not_searched", &self.not_searched.len())
            .field("locked", &self.locked.len())
            .field("ferris", &self.ferris)
            .finish()
    }
}
