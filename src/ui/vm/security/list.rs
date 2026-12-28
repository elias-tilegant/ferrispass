//! The list and the overview beside it.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::{DateTime, Days, NaiveDate, NaiveTime, Utc};
use gpui::SharedString;

use super::names::{Names, shown_user, title};
use super::{
    Around, Beside, EndRow, Item, KnownBy, Place, Row, RowState, Saved, SecurityVm, Visit, notice,
};
use crate::app::health::leaving::{Standing, end_of};
use crate::app::health::{Due, Finding, Findings, Reason, SOON_DAYS, Shared};
use crate::app::kinds::{EntryKind, classify};
use crate::app::{AppState, EntryInVault, FileState, OpenVaultId, VaultHealth};
use crate::domain::ByName;
use crate::i18n::fmt;
use crate::keepass::SaveTrouble;
use crate::ui::vm::save::{InTheBar, not_saved};
use crate::{tp, tr};

/// What there is to do, large the first of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Overview {
    pub title: SharedString,
    /// How much was checked.
    pub line: Option<SharedString>,
    pub first: Option<First>,
    /// Vaults whose last changes are not in the file, a new password perhaps.
    pub unsaved: Vec<UnsavedVault>,
    pub locked: Vec<LockedVault>,
    /// The reasons that have entries, with their number.
    pub counts: Vec<Count>,
    /// Only when nothing is left to do.
    pub checks: Vec<Check>,
    pub unchecked: Unchecked,
}

impl Overview {
    /// Whether every check is done and none of them has found something. Ferris
    /// is on the page then. He is not beside a hidden notice, a vault that is
    /// locked or changes that are only in memory.
    pub fn all_is_well(&self) -> bool {
        self.first.is_none()
            && self.unsaved.is_empty()
            && self.locked.is_empty()
            && self.counts.is_empty()
            && !self.checks.is_empty()
            && (self.checks.iter()).all(|check| matches!(check, Check::Fine { .. }))
    }
}

/// The entry to start with.
#[derive(Clone, PartialEq, Eq)]
pub struct First {
    pub key: EntryInVault,
    pub label: SharedString,
    pub title: SharedString,
    pub reason: SharedString,
    pub verb: SharedString,
}

#[derive(Clone, PartialEq, Eq)]
pub struct UnsavedVault {
    /// Its name.
    pub title: SharedString,
    /// What went wrong and what becomes of it, as everywhere in the window.
    pub why: SharedString,
    /// Leads to what can be done about it. The window does that for the vault
    /// it shows only.
    pub verb: Option<SharedString>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct LockedVault {
    pub path: PathBuf,
    pub title: SharedString,
    pub why: SharedString,
    pub verb: SharedString,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Count {
    pub reason: Reason,
    pub number: usize,
    pub name: SharedString,
    pub why: SharedString,
}

/// One line of an overview with nothing left to do.
#[derive(Clone, PartialEq, Eq)]
pub enum Check {
    /// With a check mark.
    Fine {
        title: SharedString,
        why: SharedString,
    },
    /// Without one: there is something, and its notice is hidden.
    Hidden {
        title: SharedString,
        why: SharedString,
        verb: SharedString,
    },
}

/// What FerrisPass never looks at. Always said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unchecked {
    pub title: SharedString,
    pub why: SharedString,
}

/// What the checks found, for everything that is said about it.
#[derive(Default)]
pub(super) struct Looked {
    found: Findings,
    checking: bool,
    names: Names,
    /// Which passwords of a vault came after a moment, for the moments
    /// somebody has asked about since the checks.
    came: RefCell<HashMap<(OpenVaultId, DateTime<Utc>), CameAfter>>,
}

/// The entries whose password came after a moment, and since when each has it.
type CameAfter = HashMap<String, Option<DateTime<Utc>>>;

/// Before any vault of KeePass.
const LONG_AGO: DateTime<Utc> = NaiveDate::from_ymd_opt(1990, 1, 1)
    .expect("a day")
    .and_time(NaiveTime::MIN)
    .and_utc();

impl Looked {
    /// Every check is done and in the files, and what is left is hidden.
    fn nothing_left(&self, files: &Files) -> bool {
        !self.checking && self.found.shown.is_empty() && files.all_written()
    }
}

/// How far an entry with a new password is that has no notice any more.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Progress {
    NotSaved(SaveTrouble),
    Saving,
    /// It is in the file, and nobody knows yet how easy it is to guess.
    Checking,
    Done,
}

pub(super) fn build(
    state: &AppState,
    health: &VaultHealth<'_>,
    around: &Around,
    visit: &mut Visit,
    complete: &mut BTreeSet<OpenVaultId>,
) -> (SecurityVm, Looked) {
    let mut found = health.findings(&around.now);
    if found.pending == 0 {
        *complete = health.vaults.iter().map(|vault| vault.id).collect();
    }
    let all_known = health
        .vaults
        .iter()
        .all(|vault| complete.contains(&vault.id));
    // An entry somebody has just changed is estimated again in a moment. The
    // page goes on meanwhile, but it does not say that nothing is left.
    let checking = found.pending > 0 && (!all_known || found.shown.is_empty());
    // The passwords of a vault that are easy to guess come all at once.
    found.shown.retain(|finding| {
        finding.reason() != Reason::Guessable || complete.contains(&health.vault_of(finding.at).id)
    });
    let looked = Looked {
        names: Names::of(state, health, found.entries),
        found,
        checking,
        came: RefCell::default(),
    };
    let (found, names) = (&looked.found, &looked.names);

    keep_what_is_so(state, health, found, visit);
    let mut groups = groups(state, health, &looked, visit);
    name_the_other_vaults(&mut groups);
    visit.order = groups
        .iter()
        .flat_map(|(place, rows)| rows.iter().map(|row| (*place, row.key.clone())))
        .collect();

    let mut items = Vec::new();
    for (place, rows) in groups {
        items.push(Item::Group(match place {
            Place::Under(reason) => name(reason),
            // Without the ones that have a new password. They stay in their
            // place, and so does a heading above them.
            Place::Hidden if found.hidden.is_empty() => tr!("security.hidden.changed"),
            Place::Hidden => tp!("security.hidden.count", found.hidden.len()),
        }));
        items.extend(rows.into_iter().map(|row| Item::Entry(Box::new(row))));
    }
    let files = Files::of(state, health, names);
    let mut ends = Vec::new();
    // Beside an empty list the overview says it, once it names every check.
    let said_beside = items.is_empty() && looked.nothing_left(&files);
    if !found.hidden.is_empty() && !visit.shows_hidden && !said_beside {
        ends.push(EndRow::Hidden {
            text: tp!("security.hidden.count", found.hidden.len()),
            verb: tr!("security.hidden.show"),
        });
    }
    ends.extend(someone_leaves(health, names));
    let items: Rc<[Item]> = items.into();
    let vaults = visit.order.iter().map(|(_, key)| key.vault).collect();
    let vm = SecurityVm {
        title: tr!("security.title"),
        count: Some(found.shown.len()).filter(|count| *count > 0),
        line: head_line(&looked, &files),
        beside: beside(state, health, around, &looked, &items, visit),
        items,
        vaults,
        ends,
    };
    (vm, looked)
}

/// One row for each vault other people read, to say who has left it. With
/// several each says its vault, and their order is not that of `health`, which
/// begins with the one on screen: showing an entry changes that, and the rows
/// would change places under the pointer.
fn someone_leaves(health: &VaultHealth<'_>, names: &Names) -> Vec<EndRow> {
    let shared = health.vaults.iter().filter(|vault| vault.shared);
    let mut shared: Vec<_> = shared
        .map(|vault| (names.vault(vault.path), vault.path, vault.id))
        .collect();
    shared.sort_by_cached_key(|(name, path, _)| (ByName::of(name), *path));
    let several = shared.len() > 1;
    let rows = shared
        .into_iter()
        .map(|(name, _, vault)| EndRow::SomeoneLeaves {
            vault,
            text: if several {
                tr!("after_leave.row_of", vault = name)
            } else {
                tr!("after_leave.row")
            },
        });
    rows.collect()
}

/// Brings what is known of the new passwords up to date. One that the entry
/// does not have any more is forgotten.
fn keep_what_is_so(
    state: &AppState,
    health: &VaultHealth<'_>,
    found: &Findings,
    visit: &mut Visit,
) {
    let shows_hidden = visit.shows_hidden;
    let mut came = HashMap::new();
    visit.saved.retain_mut(|saved| {
        // It went to the Trash, its vault was closed, or the password was
        // taken away.
        let there = health.find(&saved.key);
        let Some(at) = there.filter(|at| health.entry(*at).has_password) else {
            return false;
        };
        let vault = saved.key.vault;
        let day_before = saved.at.date_naive().checked_sub_days(Days::new(1));
        let came = came.entry((vault, day_before)).or_insert_with(|| {
            let end = |day| end_of(day, &saved.at.timezone());
            day_before.map_or_else(HashMap::new, |day| came_after(state, vault, end(day)))
        });
        let since = came.get(&*saved.key.id).copied();
        let waits = health.is_easy_or_waiting(at);
        saved.known_by = match (saved.known_by, since) {
            (KnownBy::Nothing, Some(since)) => KnownBy::Since(since),
            (KnownBy::Nothing, None) => KnownBy::TheEntry { estimated: !waits },
            (KnownBy::Since(then), Some(since)) if then == since => KnownBy::Since(then),
            (KnownBy::TheEntry { estimated }, None) if !(estimated && waits) => {
                KnownBy::TheEntry { estimated: !waits }
            }
            _ => return false,
        };
        saved.in_file |= state.file_state(vault) == Some(FileState::Written);
        // Its row stands where its notice does.
        if let Some(finding) = notice_of(found, at) {
            saved.place = match health.is_hidden(at) {
                false => Place::Under(finding.reason()),
                true if shows_hidden => Place::Hidden,
                true => return false,
            };
        }
        true
    });
}

/// The entries of a vault whose password came after `moment`, as far as the
/// vault shows it. This looks through all of its passwords.
fn came_after(state: &AppState, vault: OpenVaultId, moment: DateTime<Utc>) -> CameAfter {
    #[cfg(test)]
    READ.set(READ.get() + 1);
    let Some(passwords) = state.vault_passwords(vault) else {
        return HashMap::new();
    };
    let standings = passwords.standings_from(Some(moment)).into_iter();
    let new = standings.filter_map(|(entry, standing)| match standing {
        Some(Standing::New(since)) => Some((entry.id.clone(), since)),
        _ => None,
    });
    new.collect()
}

#[cfg(test)]
thread_local! {
    static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often a test has looked through the passwords of a vault so far.
#[cfg(test)]
pub(super) fn passwords_looked_through() -> usize {
    READ.get()
}

/// Whether the password of an expired entry is known to be younger than the
/// date: it was saved on this visit, or the vault shows that it came after
/// the time that has passed, also when that was today.
fn is_younger_than_its_date(
    state: &AppState,
    health: &VaultHealth<'_>,
    looked: &Looked,
    finding: &Finding,
    visit: &Visit,
) -> bool {
    let key = health.key(finding.at);
    if visit.saved.iter().any(|saved| saved.key == key) {
        return true;
    }
    let entry = health.entry(finding.at);
    if !(matches!(finding.due, Some(Due::Since(_))) && entry.has_password) {
        return false;
    }
    health.expires_at(finding.at).is_some_and(|expired| {
        let mut came = looked.came.borrow_mut();
        let mut after = |moment| {
            came.entry((key.vault, moment))
                .or_insert_with(|| came_after(state, key.vault, moment))
                .get(&*key.id)
                .copied()
        };
        // One look through the vault says since when each entry has its
        // password. That is before the date for most of those that have
        // expired, whatever their dates are. An entry without the time of
        // its last change needs the look for its own date.
        let is_older = entry.updated.is_some()
            && expired > LONG_AGO
            && after(LONG_AGO).is_none_or(|since| since.is_some_and(|since| since < expired));
        !is_older && after(expired).is_some()
    })
}

/// Whether what the checks looked at is in the files.
struct Files {
    saving: bool,
    unsaved: Vec<UnsavedVault>,
}

impl Files {
    fn of(state: &AppState, health: &VaultHealth<'_>, names: &Names) -> Self {
        let states = || {
            let vaults = health.vaults.iter();
            vaults.map(|vault| (vault, state.file_state(vault.id)))
        };
        let unsaved = states().filter_map(|(vault, file)| match file {
            Some(FileState::Failed(trouble)) => Some(UnsavedVault {
                title: names.vault(vault.path),
                why: not_saved(trouble, false).in_full(),
                verb: vault.shown.then(|| InTheBar::of(trouble).label()),
            }),
            _ => None,
        });
        Self {
            saving: states().any(|(_, file)| file == Some(FileState::Writing)),
            unsaved: unsaved.collect(),
        }
    }

    fn all_written(&self) -> bool {
        !self.saving && self.unsaved.is_empty()
    }
}

fn head_line(looked: &Looked, files: &Files) -> SharedString {
    let Looked {
        found, checking, ..
    } = looked;
    if *checking {
        tr!("security.head.checking")
    } else if !found.shown.is_empty() {
        tr!("security.head.urgent_first")
    } else if files.saving {
        tr!("security.head.saving")
    } else if !files.unsaved.is_empty() {
        tr!("security.head.not_saved")
    } else if !found.hidden.is_empty() {
        tp!("security.hidden.count", found.hidden.len())
    } else {
        tr!("security.head.no_notices")
    }
}

type Group = (Place, Vec<Row>);

/// The rows by their reason, the hidden ones last. An entry with a new
/// password that has no notice any more stays in the group it was in.
fn groups(
    state: &AppState,
    health: &VaultHealth<'_>,
    looked: &Looked,
    visit: &Visit,
) -> Vec<Group> {
    let (found, names) = (&looked.found, &looked.names);
    let mut places: Vec<Place> = Reason::ALL.into_iter().map(Place::Under).collect();
    if visit.shows_hidden {
        places.push(Place::Hidden);
    }
    let mut groups = Vec::new();
    for place in places {
        let findings = match place {
            Place::Under(_) => &found.shown,
            Place::Hidden => &found.hidden,
        };
        let stands_here = |finding: &&Finding| match place {
            Place::Under(reason) => finding.reason() == reason,
            Place::Hidden => true,
        };
        let here = findings.iter().filter(stands_here);
        let mut rows: Vec<Row> = here.map(|finding| row(health, names, finding)).collect();
        for saved in visit.saved.iter().filter(|saved| saved.place == place) {
            if let Some(at) = health.find(&saved.key)
                && notice_of(found, at).is_none()
            {
                rows.push(changed_row(state, health, names, at, saved));
            }
        }
        let rows = in_the_old_order(rows, place, &visit.order);
        if !rows.is_empty() {
            groups.push((place, rows));
        }
    }
    groups
}

/// The rows that are not in the vault most of them are in say where they are.
/// Of two with as many it is the one that was opened first.
fn name_the_other_vaults(groups: &mut [Group]) {
    let mut rows: Vec<&mut Row> = groups.iter_mut().flat_map(|(_, rows)| rows).collect();
    let mut counts: BTreeMap<OpenVaultId, usize> = BTreeMap::new();
    for row in &rows {
        *counts.entry(row.key.vault).or_default() += 1;
    }
    let most = counts.into_iter().rev().max_by_key(|(_, count)| *count);
    for row in &mut rows {
        row.names_vault = most.is_some_and(|(most, _)| row.key.vault != most);
    }
}

fn notice_of(found: &Findings, at: usize) -> Option<&Finding> {
    let mut all = found.shown.iter().chain(&found.hidden);
    all.find(|finding| finding.at == at)
}

/// A new password is done when it is in the file and is not one that is easy
/// to guess. While either is not known, nothing says that it is.
fn progress(state: &AppState, health: &VaultHealth<'_>, at: usize, saved: &Saved) -> Progress {
    match state.file_state(saved.key.vault) {
        Some(FileState::Failed(trouble)) if !saved.in_file => Progress::NotSaved(trouble),
        _ if !saved.in_file => Progress::Saving,
        _ if health.is_easy_or_waiting(at) => Progress::Checking,
        _ => Progress::Done,
    }
}

/// Puts `rows` in the order they had, so that nothing moves under the pointer.
/// A row that is new in the group comes behind the one it follows in `rows`.
fn in_the_old_order(rows: Vec<Row>, place: Place, order: &[(Place, EntryInVault)]) -> Vec<Row> {
    let stood: HashMap<&EntryInVault, usize> = order
        .iter()
        .enumerate()
        .filter(|(_, (stood_in, _))| *stood_in == place)
        .map(|(at, (_, key))| (key, at + 1))
        .collect();
    let mut behind = 0;
    let mut placed: Vec<(usize, Row)> = rows
        .into_iter()
        .map(|row| {
            behind = stood.get(&row.key).copied().unwrap_or(behind);
            (behind, row)
        })
        .collect();
    // Rows behind the same one keep their order, and that one is the first of
    // them.
    placed.sort_by_key(|(behind, _)| *behind);
    placed.into_iter().map(|(_, row)| row).collect()
}

fn row(health: &VaultHealth<'_>, names: &Names, finding: &Finding) -> Row {
    let second_line = match finding.reason() {
        Reason::Expired | Reason::ExpiresSoon => finding.due.map(due_in_a_row),
        Reason::Reused => finding
            .shared
            .as_ref()
            .and_then(|shared| same_as(health, names, shared)),
        Reason::Guessable => shown_user(health.entry(finding.at)),
    };
    let reason = finding.reason();
    // The date alone would not say whether something expired or will.
    let says = match (reason, &second_line) {
        (Reason::Expired | Reason::ExpiresSoon, Some(due)) => {
            format!("{}, {due}", name(reason)).into()
        }
        (Reason::Reused, Some(same_as)) => same_as.clone(),
        _ => name(reason),
    };
    Row {
        second_line,
        hidden: health.is_hidden(finding.at),
        ..plain_row(health, names, finding.at, says)
    }
}

fn changed_row(
    state: &AppState,
    health: &VaultHealth<'_>,
    names: &Names,
    at: usize,
    saved: &Saved,
) -> Row {
    let progress = progress(state, health, at, saved);
    let says = match progress {
        Progress::NotSaved(_) => tr!("security.row.not_saved"),
        Progress::Saving => tr!("security.row.saving"),
        Progress::Checking => tr!("security.row.checking"),
        Progress::Done => tr!("security.row.saved", time = fmt::time(&saved.at)),
    };
    Row {
        second_line: Some(says.clone()),
        state: if progress == Progress::Done {
            RowState::Saved
        } else {
            RowState::NotDone
        },
        ..plain_row(health, names, at, says)
    }
}

fn plain_row(health: &VaultHealth<'_>, names: &Names, at: usize, says: SharedString) -> Row {
    let entry = health.entry(at);
    let vault = health.vault_of(at);
    let role = match classify(entry, None) {
        EntryKind::Sap(sap) => sap.role,
        _ => None,
    };
    Row {
        key: health.key(at),
        title: title(health, at),
        second_line: None,
        says,
        state: RowState::NeedsCare,
        role,
        folder: names.folder(entry),
        names_folder: names.needs_folder(at),
        vault: names.vault(vault.path),
        shared: vault.others_get_to_it,
        names_vault: false,
        hidden: false,
        at,
    }
}

fn due_in_a_row(due: Due) -> SharedString {
    match due {
        Due::Since(0) => tr!("security.row.expired.today"),
        Due::Since(1) => tr!("security.row.expired.yesterday"),
        Due::Since(days) => tr!("security.row.expired.days", count = days),
        Due::In(0) => tr!("security.row.expires.today"),
        Due::In(1) => tr!("security.row.expires.tomorrow"),
        Due::In(days) => tr!("security.row.expires.days", count = days),
    }
}

fn same_as(health: &VaultHealth<'_>, names: &Names, shared: &Shared) -> Option<SharedString> {
    let mut with = shared.with.iter().map(|at| names.entry(health, *at));
    let first = with.next()?;
    Some(match with.next() {
        None => tr!("security.row.same_as.single", first = first),
        Some(second) => {
            let rest = if shared.others == 2 {
                second
            } else {
                tp!("security.row.same_as.others", shared.others - 1)
            };
            tr!("security.row.same_as.several", first = first, rest = rest)
        }
    })
}

pub(super) fn name(reason: Reason) -> SharedString {
    match reason {
        Reason::Expired => tr!("security.reason.expired.name"),
        Reason::ExpiresSoon => tr!("security.reason.expires_soon.name"),
        Reason::Reused => tr!("security.reason.reused.name"),
        Reason::Guessable => tr!("security.reason.guessable.name"),
    }
}

pub(super) fn why(reason: Reason) -> SharedString {
    match reason {
        Reason::Expired => tr!("security.reason.expired.why"),
        Reason::ExpiresSoon => tr!("security.reason.expires_soon.why", days = SOON_DAYS),
        Reason::Reused => tr!("security.reason.reused.why"),
        Reason::Guessable => tr!("security.reason.guessable.why"),
    }
}

/// What stands beside `items`. Drops a selection that is not one of them.
pub(super) fn beside(
    state: &AppState,
    health: &VaultHealth<'_>,
    around: &Around,
    looked: &Looked,
    items: &[Item],
    visit: &mut Visit,
) -> Beside {
    let listed = |key: &EntryInVault| rows(items).any(|row| row.key == *key);
    if visit.selected.as_ref().is_some_and(|key| !listed(key)) {
        visit.selected = None;
    }
    let selected = visit.selected.as_ref();
    let selected = selected.and_then(|key| Some((key, health.find(key)?)));
    let is_younger =
        |finding: &Finding| is_younger_than_its_date(state, health, looked, finding, visit);
    let names = &looked.names;
    let overview = || {
        let first = looked.found.shown.first();
        let is_younger = first.is_some_and(is_younger);
        let files = Files::of(state, health, names);
        Beside::Overview(overview(health, looked, files, is_younger))
    };
    let Some((key, at)) = selected else {
        return overview();
    };
    let finding = notice_of(&looked.found, at);
    let saved = visit.saved.iter().find(|saved| saved.key == *key);
    let progress = saved.map(|saved| progress(state, health, at, saved));
    let notice = match (finding, progress) {
        // That it is not in the file comes before what else is wrong with it.
        (_, Some(progress @ Progress::NotSaved(_))) | (None, Some(progress)) => {
            let next = next(items, key).and_then(|key| {
                let title = names.entry(health, health.find(key)?);
                Some((key.clone(), title))
            });
            notice::after_a_new_password(health, at, progress, next)
        }
        // The old date is there whatever the new password is, so it does not
        // say that nothing else is left before that is known.
        (Some(finding), Some(progress @ (Progress::Saving | Progress::Checking)))
            if notice::is_only_a_date(health, finding) =>
        {
            notice::after_a_new_password(health, at, progress, None)
        }
        (Some(finding), _) => notice::of(health, names, finding, around, is_younger(finding)),
        // Every row has one of the two.
        (None, None) => return overview(),
    };
    Beside::Entry {
        key: key.clone(),
        notice,
        hidden: finding.map(|finding| health.is_hidden(finding.at)),
    }
}

fn rows(items: &[Item]) -> impl Iterator<Item = &Row> {
    items.iter().filter_map(|item| match item {
        Item::Entry(row) => Some(&**row),
        Item::Group(_) => None,
    })
}

/// The entry to go on with after `key`: the next other one in the list that
/// still needs care, from the top again after the last one.
fn next<'a>(items: &'a [Item], key: &EntryInVault) -> Option<&'a EntryInVault> {
    let behind = rows(items).skip_while(|row| row.key != *key);
    let mut from_here = behind.chain(rows(items));
    let next =
        from_here.find(|row| row.state == RowState::NeedsCare && !row.hidden && row.key != *key);
    next.map(|row| &row.key)
}

/// `is_younger` says that the password of the first entry is known to be younger
/// than its date.
fn overview(health: &VaultHealth<'_>, looked: &Looked, files: Files, is_younger: bool) -> Overview {
    let Looked {
        found,
        checking,
        names,
        ..
    } = looked;
    let locked = health.locked.iter().map(|path| locked(path, names));
    let locked: Vec<LockedVault> = locked.collect();
    let nothing_left = looked.nothing_left(&files);
    let title = if !found.shown.is_empty() {
        tr!("security.overview.title")
    } else if *checking {
        tr!("security.head.checking")
    } else if files.saving {
        tr!("security.head.saving")
    } else if locked.is_empty() && found.hidden.is_empty() && files.unsaved.is_empty() {
        tr!("security.calm.nothing")
    } else {
        tr!("security.calm.nothing_else")
    };
    // Also for the one entry that was just changed: it is not checked yet.
    let line = match (found.shown.len(), found.pending > 0) {
        (0, true) => None,
        (_, true) => Some(tr!("security.head.checking")),
        (0, false) => Some(tp!("security.calm.count", found.entries)),
        (shown, false) => Some(tp!("security.overview.count", found.entries, found = shown)),
    };
    let first = found.shown.first().map(|finding| First {
        key: health.key(finding.at),
        label: tr!("security.overview.first"),
        title: names.entry(health, finding.at),
        reason: notice::on_the_overview(health, finding, is_younger),
        verb: tr!("security.overview.start"),
    });
    let counts = Reason::ALL.into_iter().filter_map(|reason| {
        let shown = found.shown.iter();
        let number = shown.filter(|finding| finding.reason() == reason).count();
        (number > 0).then(|| Count {
            reason,
            number,
            name: name(reason),
            why: why(reason),
        })
    });
    Overview {
        title,
        line,
        first,
        unsaved: files.unsaved,
        locked,
        counts: counts.collect(),
        checks: if nothing_left {
            checks(found)
        } else {
            Vec::new()
        },
        unchecked: Unchecked {
            title: tr!("security.unchecked.title"),
            why: tr!("security.unchecked.stolen"),
        },
    }
}

fn locked(path: &Path, names: &Names) -> LockedVault {
    LockedVault {
        path: path.to_path_buf(),
        title: tr!("security.unchecked.locked", vault = names.vault(path)),
        why: tr!("security.unchecked.locked_why"),
        verb: tr!("security.unchecked.unlock"),
    }
}

/// What is fine when nothing is left to do. A hidden notice is something, so
/// each of its reasons is named in the place of the check, also one that is
/// not its most urgent.
fn checks(found: &Findings) -> Vec<Check> {
    let hidden = |reason: Reason| {
        let with_it = found.hidden.iter();
        let count = with_it.filter(|finding| finding.reasons.contains(&reason));
        let count = count.count();
        (count > 0).then(|| Check::Hidden {
            title: name(reason),
            why: tp!("security.hidden.notices", count),
            verb: tr!("security.hidden.show"),
        })
    };
    let fine = |title, why| Check::Fine { title, why };
    // One line says that nothing expired and that nothing will soon.
    let mut checks: Vec<Check> = [Reason::Expired, Reason::ExpiresSoon]
        .into_iter()
        .filter_map(hidden)
        .collect();
    if checks.is_empty() {
        checks.push(fine(
            tr!("security.calm.expired.title"),
            tr!("security.calm.expired.why", days = SOON_DAYS),
        ));
    }
    checks.push(hidden(Reason::Reused).unwrap_or_else(|| {
        fine(
            tr!("security.calm.reused.title"),
            tr!("security.calm.reused.why"),
        )
    }));
    checks.push(hidden(Reason::Guessable).unwrap_or_else(|| {
        fine(
            tr!("security.calm.guessable.title"),
            tr!("security.calm.guessable.why"),
        )
    }));
    checks
}
