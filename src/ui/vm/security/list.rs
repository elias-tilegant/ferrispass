//! The list and the overview beside it.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use gpui::SharedString;

use super::{Around, Beside, EndRow, HideNotice, Item, Row, SecurityVm, Visit, notice};
use crate::app::health::{Due, Finding, Findings, Reason, SOON_DAYS, Shared};
use crate::app::kinds::{EntryKind, classify};
use crate::app::{AppState, EntryInVault, OpenVaultId, VaultHealth};
use crate::i18n::fmt;
use crate::ui::vm::panel::{display_untrusted, vault_name};
use crate::{tp, tr};

/// What there is to do, large the first of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overview {
    pub title: SharedString,
    /// How much was checked.
    pub line: Option<SharedString>,
    pub first: Option<First>,
    pub locked: Vec<LockedVault>,
    /// The reasons that have entries, with their number.
    pub counts: Vec<Count>,
    /// Only when nothing is left to do.
    pub checks: Vec<Check>,
    pub unchecked: Unchecked,
}

/// The entry to start with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct First {
    pub key: EntryInVault,
    pub label: SharedString,
    pub title: SharedString,
    pub reason: SharedString,
    pub verb: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedVault {
    pub path: PathBuf,
    pub title: SharedString,
    pub why: SharedString,
    pub verb: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    pub reason: Reason,
    pub number: usize,
    pub name: SharedString,
    pub why: SharedString,
}

/// One line of an overview with nothing left to do.
#[derive(Clone, Debug, PartialEq, Eq)]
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

pub(super) fn build(
    state: &AppState,
    health: &VaultHealth<'_>,
    around: &Around,
    visit: &mut Visit,
    complete: &mut BTreeSet<OpenVaultId>,
) -> SecurityVm {
    let mut found = health.findings(&around.now);
    if found.pending == 0 {
        *complete = health.vaults.iter().map(|vault| vault.id).collect();
    }
    let known = health
        .vaults
        .iter()
        .all(|vault| complete.contains(&vault.id));
    // An entry somebody has just changed is estimated again in a moment. The
    // page goes on meanwhile, but it does not say that nothing is left.
    let checking = found.pending > 0 && (!known || found.shown.is_empty());
    if checking {
        // A group appears when it is complete.
        found
            .shown
            .retain(|finding| finding.reason() != Reason::Guessable);
    }

    forget_what_is_gone(health, &found, visit);
    let groups = groups(health, &found, visit);
    visit.order = groups
        .iter()
        .flat_map(|(reason, rows)| rows.iter().map(|row| (*reason, row.key.clone())))
        .collect();

    let beside = beside(state, health, around, &found, checking, &groups, visit);
    let mut items = Vec::new();
    for (reason, rows) in groups {
        items.push(Item::Group(name(reason)));
        items.extend(rows.into_iter().map(|row| Item::Entry(Box::new(row))));
    }
    let mut ends = Vec::new();
    if !found.hidden.is_empty() {
        let text = tp!("security.hidden.count", found.hidden.len());
        if visit.shows_hidden {
            items.push(Item::Group(text));
            let rows = found.hidden.iter().map(|finding| row(health, finding));
            items.extend(rows.map(|row| Item::Entry(Box::new(row))));
        } else if !items.is_empty() {
            // With an empty list the page beside it says it.
            ends.push(EndRow::Hidden {
                text,
                verb: tr!("security.hidden.show"),
            });
        }
    }
    if health.vaults.iter().any(|vault| vault.shared) {
        ends.push(EndRow::SomeoneLeaves(tr!("after_leave.row")));
    }
    SecurityVm {
        title: tr!("security.title"),
        count: Some(found.shown.len()).filter(|count| *count > 0),
        line: head_line(&found, checking),
        items,
        ends,
        beside,
    }
}

fn head_line(found: &Findings, checking: bool) -> SharedString {
    if checking {
        tr!("security.head.checking")
    } else if !found.shown.is_empty() {
        tr!("security.head.urgent_first")
    } else if !found.hidden.is_empty() {
        tp!("security.hidden.count", found.hidden.len())
    } else {
        tr!("security.head.no_notices")
    }
}

/// Drops the marks of entries that went to the Trash or whose vault was
/// closed, and a selection that is not in the list any more.
fn forget_what_is_gone(health: &VaultHealth<'_>, found: &Findings, visit: &mut Visit) {
    visit
        .saved
        .retain(|saved| health.find(&saved.key).is_some());
    let listed = |key: &EntryInVault| {
        let mut listed: Vec<&Finding> = found.shown.iter().collect();
        if visit.shows_hidden {
            listed.extend(&found.hidden);
        }
        listed.iter().any(|finding| health.key(finding.at) == *key)
            || (visit.saved.iter()).any(|saved| saved.key == *key)
    };
    if visit.selected.as_ref().is_some_and(|key| !listed(key)) {
        visit.selected = None;
    }
}

type Group = (Reason, Vec<Row>);

/// The rows by their reason. An entry with a new password that needs nothing
/// more stays in the group it was in.
fn groups(health: &VaultHealth<'_>, found: &Findings, visit: &Visit) -> Vec<Group> {
    let mut groups = Vec::new();
    for reason in Reason::ALL {
        let mut rows: Vec<Row> = found
            .shown
            .iter()
            .filter(|finding| finding.reason() == reason)
            .map(|finding| row(health, finding))
            .collect();
        let needs_nothing = |at: usize| {
            let mut all = found.shown.iter().chain(&found.hidden);
            !all.any(|finding| finding.at == at)
        };
        for saved in visit.saved.iter().filter(|saved| saved.reason == reason) {
            if let Some(at) = health.find(&saved.key)
                && needs_nothing(at)
            {
                let time = fmt::time(&saved.at);
                rows.push(Row {
                    second_line: Some(tr!("security.row.saved", time = time)),
                    saved: true,
                    ..plain_row(health, at)
                });
            }
        }
        let rows = in_the_old_order(rows, reason, &visit.order);
        if !rows.is_empty() {
            groups.push((reason, rows));
        }
    }
    groups
}

/// Puts `rows` in the order they had, so that nothing moves under the pointer.
/// A row that is new in the group comes behind the one it follows in `rows`.
fn in_the_old_order(rows: Vec<Row>, reason: Reason, order: &[(Reason, EntryInVault)]) -> Vec<Row> {
    let stood: HashMap<&EntryInVault, usize> = order
        .iter()
        .enumerate()
        .filter(|(_, (stood_in, _))| *stood_in == reason)
        .map(|(at, (_, key))| (key, at + 1))
        .collect();
    let mut place = 0;
    let mut placed: Vec<(usize, Row)> = rows
        .into_iter()
        .map(|row| {
            place = stood.get(&row.key).copied().unwrap_or(place);
            (place, row)
        })
        .collect();
    // Rows with one place keep their order, and the one that stood there is
    // the first of them.
    placed.sort_by_key(|(place, _)| *place);
    placed.into_iter().map(|(_, row)| row).collect()
}

fn row(health: &VaultHealth<'_>, finding: &Finding) -> Row {
    let second_line = match finding.reason() {
        Reason::Expired | Reason::ExpiresSoon => finding.due.map(due_in_a_row),
        Reason::Reused => finding
            .shared
            .as_ref()
            .and_then(|shared| same_as(health, shared)),
        Reason::Guessable => {
            let user = health.entry(finding.at).username.trim();
            (!user.is_empty()).then(|| display_untrusted(user))
        }
    };
    Row {
        second_line,
        hidden: health.is_hidden(finding.at),
        ..plain_row(health, finding.at)
    }
}

fn plain_row(health: &VaultHealth<'_>, at: usize) -> Row {
    let entry = health.entry(at);
    let vault = health.vault_of(at);
    let role = match classify(entry, None) {
        EntryKind::Sap(sap) => sap.role,
        EntryKind::Remote(_) | EntryKind::Web(_) => None,
    };
    Row {
        key: health.key(at),
        title: title(health, at),
        second_line: None,
        saved: false,
        role,
        vault: (!vault.shown).then(|| vault_name(vault.path)),
        hidden: false,
    }
}

pub(super) fn title(health: &VaultHealth<'_>, at: usize) -> SharedString {
    display_untrusted(&health.entry(at).title)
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

fn same_as(health: &VaultHealth<'_>, shared: &Shared) -> Option<SharedString> {
    let mut with = shared.with.iter().map(|at| title(health, *at));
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

fn beside(
    state: &AppState,
    health: &VaultHealth<'_>,
    around: &Around,
    found: &Findings,
    checking: bool,
    groups: &[Group],
    visit: &Visit,
) -> Beside {
    let selected = visit.selected.as_ref();
    let selected = selected.and_then(|key| Some((key, health.find(key)?)));
    let Some((key, at)) = selected else {
        return Beside::Overview(overview(health, found, checking));
    };
    let mut findings = found.shown.iter().chain(&found.hidden);
    let finding = findings.find(|finding| finding.at == at);
    let was_saved = visit.saved.iter().any(|saved| saved.key == *key);
    let notice = match finding {
        Some(finding) => notice::of(health, finding, around, was_saved),
        None => notice::saved(health, at, state.file_state(key.vault), next(groups, key)),
    };
    Beside::Entry {
        key: key.clone(),
        notice,
        hide: finding.map(|finding| HideNotice {
            word: tr!("security.hidden.hide"),
            on: health.is_hidden(finding.at),
        }),
    }
}

/// The entry to go on with after `key`: the next in the list that still needs
/// care, from the top again after the last one.
fn next(groups: &[Group], key: &EntryInVault) -> Option<(EntryInVault, SharedString)> {
    let rows = || groups.iter().flat_map(|(_, rows)| rows);
    let behind = rows().skip_while(|row| row.key != *key);
    let next = behind.chain(rows()).find(|row| !row.saved);
    next.map(|row| (row.key.clone(), row.title.clone()))
}

fn overview(health: &VaultHealth<'_>, found: &Findings, checking: bool) -> Overview {
    let locked: Vec<LockedVault> = health.locked.iter().map(|path| locked(path)).collect();
    let nothing_left = !checking && found.shown.is_empty();
    let all_of_it = locked.is_empty() && found.hidden.is_empty();
    let title = match (found.shown.is_empty(), checking) {
        (false, _) => tr!("security.overview.title"),
        (true, true) => tr!("security.head.checking"),
        (true, false) if all_of_it => tr!("security.calm.nothing"),
        (true, false) => tr!("security.calm.nothing_else"),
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
        title: self::title(health, finding.at),
        reason: notice::headline(health, finding),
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

fn locked(path: &Path) -> LockedVault {
    LockedVault {
        path: path.to_path_buf(),
        title: tr!("security.unchecked.locked", vault = vault_name(path)),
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
