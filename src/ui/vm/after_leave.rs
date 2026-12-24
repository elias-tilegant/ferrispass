//! The page "When someone leaves": which passwords of a shared vault that
//! person still knows, and what to do in which order.
//!
//! It is there only for a vault other people read as well
//! ([`AppState::shared_vaults`]), and it opens from the last row of the list
//! on the page "Security". Only the last day is kept, on this Mac.
//!
//! The first and the last step cannot be checked, so they never get a check
//! mark. The password of the vault gets one when the file says that it was
//! changed after that day, and the passwords of the entries when every single
//! one is new. Neither gets it before the file has the last changes: whoever
//! left can still open the file as it is. An entry the vault knows too little
//! about is not new. In a
//! vault that keeps no earlier versions that is every one that changed, and
//! the third step says so, since it can never get its check mark there.

use std::cmp::Reverse;
use std::collections::HashMap;

use chrono::{DateTime, Datelike, Local, NaiveDate, TimeZone, Utc};
use gpui::SharedString;

use super::panel::display_untrusted;
use super::save::not_saved;
use super::security::names::{self, VaultNames};
use super::security::{Around, Notice};
use crate::app::health::leaving::Standing;
use crate::app::kinds::{EntryKind, SapRole, classify};
use crate::app::{AppState, EntryInVault, FileState, OpenVaultId};
use crate::domain::VaultEntry;
use crate::i18n::{self, fmt};
use crate::keepass::SaveTrouble;
use crate::{tp, tr};

/// What the app can do about the steps today. A button it cannot keep its
/// word with is not there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Abilities {
    /// Opens the file in SharePoint, in the browser.
    pub open_in_sharepoint: bool,
    /// Changes the password of the vault.
    pub change_team_password: bool,
}

/// The page in words.
#[derive(Clone, PartialEq, Eq)]
pub struct AfterLeaveVm {
    pub vault: OpenVaultId,
    /// The vault's name, above the list.
    pub name: SharedString,
    /// How many entries have a password of their own.
    pub entries: usize,
    /// How many of them are old, unknown and new.
    pub line: SharedString,
    pub back: SharedString,
    pub groups: Vec<Group>,
    pub title: SharedString,
    pub why: SharedString,
    pub day: Day,
    pub steps: [Step; 4],
}

#[derive(Clone, PartialEq, Eq)]
pub struct Group {
    pub title: SharedString,
    pub rows: Vec<Row>,
    /// How the passwords of its entries stand, once there is a day.
    pub(super) standing: Option<GroupStanding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupStanding {
    /// That person knows it, or nobody can tell.
    ToChange,
    New,
}

impl Group {
    /// What VoiceOver reads at the end of a row: how its password stands, and
    /// since when. The user is a part of its name already.
    pub fn says(&self, row: &Row) -> Option<SharedString> {
        let since = row.second_line.as_ref();
        Some(match (self.standing?, since) {
            (GroupStanding::New, Some(since)) => format!("{}, {since}", self.title).into(),
            _ => self.title.clone(),
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Row {
    pub key: EntryInVault,
    pub title: SharedString,
    /// The user, or the day of the change for a new password.
    pub second_line: Option<SharedString>,
    pub role: Option<SapRole>,
    /// The folders it is in, for VoiceOver.
    pub folder: Option<SharedString>,
    /// Another entry has the same title, so the row shows the folder too.
    pub names_folder: bool,
}

impl Row {
    /// What stands under the title, as on the page "Security".
    pub fn under_the_title(&self) -> Option<SharedString> {
        let folder = self.folder.as_ref().filter(|_| self.names_folder);
        names::under_the_title(folder, self.second_line.as_ref())
    }
}

/// The field with the last day.
#[derive(Clone, PartialEq, Eq)]
pub struct Day {
    pub label: SharedString,
    pub chosen: Option<NaiveDate>,
    /// The day in words, or what to do in the empty field.
    pub text: SharedString,
    pub kept: SharedString,
    /// In the calendar, while a day is chosen.
    pub remove: Option<SharedString>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Step {
    /// The number, or a check mark once FerrisPass can see that it is done.
    pub number: usize,
    pub done: bool,
    pub title: SharedString,
    pub why: SharedString,
    pub verb: Option<(SharedString, StepAction)>,
    pub progress: Option<Progress>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepAction {
    OpenInSharePoint,
    ChangeTeamPassword,
}

/// The bar under the third step.
#[derive(Clone, PartialEq, Eq)]
pub struct Progress {
    pub new: usize,
    pub all: usize,
    /// What VoiceOver reads.
    pub spoken: SharedString,
}

impl AfterLeaveVm {
    /// What to do about an entry of the list, which its page says above the
    /// fields. `None` for one with a new password, and while no day is chosen.
    pub fn notice(&self, state: &AppState, key: &EntryInVault, around: &Around) -> Option<Notice> {
        #[cfg(test)]
        LOOKED.set(LOOKED.get() + 1);
        let has = |group: &&Group| group.rows.iter().any(|row| row.key == *key);
        let group = self.groups.iter().find(has)?;
        if group.standing != Some(GroupStanding::ToChange) {
            return None;
        }
        Notice::to_change(state, key, group.title.clone(), around)
    }
}

#[cfg(test)]
thread_local! {
    static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often a test has looked through the entries for a notice so far.
#[cfg(test)]
pub(crate) fn notices_looked_for() -> usize {
    LOOKED.get()
}

/// The page for an open vault. `None` for one that is not open or that nobody
/// else reads.
pub fn after_leave(
    state: &AppState,
    vault: OpenVaultId,
    abilities: Abilities,
    now: DateTime<Local>,
) -> Option<AfterLeaveVm> {
    page(state, vault, abilities, &now)
}

fn page<Tz: TimeZone>(
    state: &AppState,
    vault: OpenVaultId,
    abilities: Abilities,
    now: &DateTime<Tz>,
) -> Option<AfterLeaveVm> {
    let passwords = state.vault_passwords(vault)?;
    if !state.is_shared(passwords.path) {
        return None;
    }
    let zone = now.timezone();
    let in_words = |day: NaiveDate| {
        if day.year() == now.year() {
            fmt::day(day)
        } else {
            fmt::day_and_year(day)
        }
    };
    let local_day = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive();
    // Every text for a day costs a formatter of macOS, and many entries change
    // on the same day.
    let mut texts: HashMap<NaiveDate, SharedString> = HashMap::new();
    let mut changed_on = |at: DateTime<Utc>| {
        let day = local_day(at);
        let text = texts.entry(day).or_insert_with(|| in_words(day).into());
        text.clone()
    };

    let day = passwords.last_day;
    let mut all = Vec::new();
    let mut old = Vec::new();
    let mut unknown = Vec::new();
    let mut new = Vec::new();
    let standings = passwords.standings(day, &zone);
    let alike = names::alike(standings.iter().map(|(entry, _)| (vault, *entry)));
    for (at, (entry, standing)) in standings.into_iter().enumerate() {
        let row = Row {
            names_folder: alike.get(&at).is_some_and(|needs| needs.folder),
            ..row(vault, entry)
        };
        match standing {
            None => all.push(row),
            Some(Standing::Old) => old.push(row),
            Some(Standing::Unknown) => unknown.push(row),
            Some(Standing::New(since)) => {
                let changed = since.map(&mut changed_on);
                let row = Row {
                    second_line: changed.or(row.second_line),
                    ..row
                };
                new.push((Reverse(since), row));
            }
        }
    }
    // The last change first. The rest as somebody would go about it:
    // production, then by title.
    let by_title = |row: &Row| row.title.to_lowercase();
    new.sort_by_cached_key(|(since, row)| (*since, by_title(row)));
    let new: Vec<Row> = new.into_iter().map(|(_, row)| row).collect();
    for rows in [&mut all, &mut old, &mut unknown] {
        rows.sort_by_cached_key(|row| (row.role != Some(SapRole::Prd), by_title(row)));
    }

    let counts = Counts {
        old: old.len(),
        unknown: unknown.len(),
        new: new.len(),
    };
    let entries = all.len() + counts.all();
    let since = day.map(in_words);
    let to_change = Some(GroupStanding::ToChange);
    let mut groups = vec![
        (tr!("after_leave.group.all"), None, all),
        (tr!("after_leave.group.old"), to_change, old),
        (tr!("after_leave.group.unknown"), to_change, unknown),
    ];
    if let Some(since) = &since {
        let title = tr!("after_leave.group.new", day = since);
        groups.push((title, Some(GroupStanding::New), new));
    }
    groups.retain(|(_, _, rows)| !rows.is_empty());

    let changed = passwords.master_key_changed_at;
    let changed = changed.filter(|_| {
        // The day itself does not count: that person may have been there.
        day.is_some_and(|day| passwords.master_key_is_new(day, &zone))
    });
    let not_yet = NotYet::of(state, vault);
    Some(AfterLeaveVm {
        vault,
        name: VaultNames::of(state).name(passwords.path),
        entries,
        line: match (day, not_yet) {
            (None, _) => tr!("after_leave.count.no_day"),
            // The new passwords are not in the file, however few there are.
            (_, Some(failed @ NotYet::NotSaved(_))) if counts.new > 0 => failed.in_short(),
            (_, Some(not_yet)) if counts.all_new() => not_yet.in_short(),
            _ => counts.in_words(),
        },
        back: tr!("after_leave.back"),
        groups: groups
            .into_iter()
            .map(|(title, standing, rows)| Group {
                title,
                rows,
                standing,
            })
            .collect(),
        title: tr!("after_leave.title"),
        why: tr!("after_leave.why"),
        day: Day {
            label: tr!("after_leave.day.title"),
            chosen: day,
            text: match day {
                Some(day) => fmt::day_and_year(day).into(),
                None => tr!("after_leave.day.choose"),
            },
            kept: tr!("after_leave.day.kept"),
            remove: day.map(|_| tr!("after_leave.day.remove")),
        },
        steps: [
            Step {
                verb: abilities.open_in_sharepoint.then(|| {
                    let word = tr!("after_leave.step.access.open");
                    (word, StepAction::OpenInSharePoint)
                }),
                ..step(
                    1,
                    tr!("after_leave.step.access.title"),
                    tr!("after_leave.step.access.why"),
                )
            },
            team_password(
                changed.map(|at| in_words(local_day(at))),
                abilities.change_team_password,
                not_yet,
            ),
            entries_step(&counts, since.as_deref(), passwords.keeps_versions, not_yet),
            step(
                4,
                tr!("after_leave.step.versions.title"),
                tr!("after_leave.step.versions.why"),
            ),
        ],
    })
}

/// Why what was changed does not count yet: it is not in the file.
#[derive(Clone, Copy)]
enum NotYet {
    Saving,
    NotSaved(SaveTrouble),
}

impl NotYet {
    /// `None` when the file has everything.
    fn of(state: &AppState, vault: OpenVaultId) -> Option<Self> {
        match state.file_state(vault)? {
            FileState::Written => None,
            FileState::Writing => Some(Self::Saving),
            FileState::Failed(trouble) => Some(Self::NotSaved(trouble)),
        }
    }

    /// As the page "Security" says it above its list.
    fn in_short(self) -> SharedString {
        match self {
            Self::Saving => tr!("security.head.saving"),
            Self::NotSaved(_) => tr!("security.head.not_saved"),
        }
    }

    /// Under a step. What becomes of a save that failed stands in a line of
    /// its own on the page.
    fn why(self) -> SharedString {
        match self {
            Self::Saving => self.in_short(),
            Self::NotSaved(trouble) => not_saved(trouble, false).said,
        }
    }
}

struct Counts {
    old: usize,
    unknown: usize,
    new: usize,
}

impl Counts {
    fn all(&self) -> usize {
        self.old + self.unknown + self.new
    }

    /// There are some, and every one is new.
    fn all_new(&self) -> bool {
        self.new > 0 && self.new == self.all()
    }

    fn in_words(&self) -> SharedString {
        if self.all() == 0 {
            return tr!("after_leave.count.none");
        }
        if self.all_new() {
            return tr!("after_leave.count.all_new");
        }
        let number = |count: usize| fmt::integer(count as u64, i18n::current_language());
        let some = |count: usize| (count > 0).then(|| number(count));
        let parts = [
            some(self.old).map(|number| tr!("after_leave.count.old", number = number)),
            some(self.unknown).map(|number| tr!("after_leave.count.unknown", number = number)),
            some(self.new).map(|number| tr!("after_leave.count.new", number = number)),
        ];
        let parts: Vec<SharedString> = parts.into_iter().flatten().collect();
        parts.join(", ").into()
    }
}

fn step(number: usize, title: SharedString, why: SharedString) -> Step {
    Step {
        number,
        done: false,
        title,
        why,
        verb: None,
        progress: None,
    }
}

/// `changed` is the day on which the password of the vault was changed, when
/// that was after the last day.
fn team_password(changed: Option<String>, can_change: bool, not_yet: Option<NotYet>) -> Step {
    let is_new = changed.is_some();
    let why = match (changed, not_yet) {
        (Some(_), Some(not_yet)) => not_yet.why(),
        (Some(day), None) => tr!("after_leave.step.team_password.done", day = day),
        (None, _) => tr!("after_leave.step.team_password.why"),
    };
    Step {
        done: is_new && not_yet.is_none(),
        verb: (can_change && !is_new).then(|| {
            let word = tr!("after_leave.step.team_password.change");
            (word, StepAction::ChangeTeamPassword)
        }),
        ..step(2, tr!("after_leave.step.team_password.title"), why)
    }
}

/// `since` is the last day in words, `None` while none is chosen.
fn entries_step(
    counts: &Counts,
    since: Option<&str>,
    keeps_versions: bool,
    not_yet: Option<NotYet>,
) -> Step {
    let (new, all) = (counts.new, counts.all());
    // How many are new says something only where there are some and the vault
    // can show it.
    let is_counted = since.is_some() && all > 0 && keeps_versions;
    let why = match since {
        None => tr!("after_leave.step.entries.choose_first"),
        Some(_) if all == 0 => tr!("after_leave.step.entries.none"),
        Some(_) if !keeps_versions => {
            let group = tr!("after_leave.group.unknown");
            tr!("after_leave.step.entries.no_versions", group = group)
        }
        Some(since) if counts.all_new() => match not_yet {
            Some(not_yet) => not_yet.why(),
            None => tp!("after_leave.step.entries.done", all, day = since),
        },
        Some(_) => tp!("after_leave.step.entries.progress", new, all = all),
    };
    let progress = (is_counted && !counts.all_new()).then(|| Progress {
        new,
        all,
        spoken: tr!("after_leave.step.entries.bar", new = new, all = all),
    });
    Step {
        done: is_counted && counts.all_new() && not_yet.is_none(),
        progress,
        ..step(3, tr!("after_leave.step.entries.title"), why)
    }
}

fn row(vault: OpenVaultId, entry: &VaultEntry) -> Row {
    let role = match classify(entry, None) {
        EntryKind::Sap(sap) => sap.role,
        EntryKind::Remote(_) | EntryKind::Web(_) => None,
    };
    let user = entry.username.trim();
    Row {
        key: EntryInVault {
            vault,
            id: entry.id.clone().into(),
        },
        title: display_untrusted(&entry.title),
        second_line: (!user.is_empty()).then(|| display_untrusted(user)),
        role,
        folder: names::folder(entry),
        names_folder: false,
    }
}

#[cfg(test)]
mod tests;
