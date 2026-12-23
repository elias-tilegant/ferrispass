//! The right-click menu, built from numbers and times alone. Nothing that
//! carries a name is within reach here, so none can end up in the menu.

use std::time::Instant;

use chrono::{DateTime, Local};
use gpui::SharedString;

use super::copy::OurCopy;
use crate::app::registry::{self, CommandCtx, CommandId, Enablement, Surface};
use crate::app::{SyncOverview, SyncTrouble};
use crate::i18n;
use crate::platform::status_item::{Menu, MenuRow};
use crate::{tp, tr};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Facts {
    /// How many vaults are unlocked.
    pub unlocked: usize,
    pub sync: SyncOverview,
    pub copy: OurCopy,
}

/// The tag of each command's row and the group it stands in. AppKit keeps the
/// tag while its menu is open. The next menu can already have different rows
/// by the time the listener receives it.
const COMMANDS: [(u32, u8, CommandId); 7] = [
    (1, 0, CommandId::APP_QUICK_ACCESS),
    (2, 0, CommandId::APP_OPEN),
    (6, 1, CommandId::APP_SYNC_NOW),
    (7, 1, CommandId::APP_CLEAR_COPY),
    (3, 1, CommandId::APP_LOCK_ALL),
    (4, 2, CommandId::APP_SETTINGS),
    (5, 2, CommandId::APP_QUIT),
];

pub(super) fn command_for(id: u32) -> Option<CommandId> {
    COMMANDS
        .iter()
        .find(|(tag, ..)| *tag == id)
        .map(|&(.., command)| command)
}

#[cfg(test)]
pub(super) fn row_id(command: CommandId) -> u32 {
    COMMANDS
        .iter()
        .find(|(.., cmd)| *cmd == command)
        .map_or(0, |&(id, ..)| id)
}

/// The menu as it reads at one moment: `now` for the time a copy has left and
/// `today` for the time since the last sync.
pub(super) fn build(facts: &Facts, now: Instant, today: DateTime<Local>) -> Menu {
    let mut status = vec![if facts.unlocked == 0 {
        tr!("menubar.status.all_locked")
    } else {
        tp!("menubar.status.open", facts.unlocked)
    }];
    // What is wrong takes the place of the time: next to "Synced 3 minutes
    // ago" nobody would look for a change that did not get out since.
    match facts.sync {
        SyncOverview { syncs: false, .. } => {}
        SyncOverview {
            trouble: Some(SyncTrouble::Waits),
            ..
        } => status.push(tr!("menubar.status.sync_waits")),
        SyncOverview {
            trouble: Some(SyncTrouble::Failed),
            ..
        } => status.push(tr!("menubar.status.sync_failed")),
        SyncOverview { synced: at, .. } => status.extend(at.map(|at| synced(at, today))),
    }
    let mut groups: Vec<Vec<MenuRow>> = Vec::new();
    let mut last = None;
    for (group, row) in rows(facts, now) {
        match groups.last_mut() {
            Some(rows) if last == Some(group) => rows.push(row),
            _ => groups.push(vec![row]),
        }
        last = Some(group);
    }
    Menu {
        status: status.iter().map(ToString::to_string).collect(),
        groups,
    }
}

fn rows(facts: &Facts, now: Instant) -> impl Iterator<Item = (u8, MenuRow)> {
    let context = CommandCtx {
        locked: facts.unlocked == 0,
        selection: None,
        query_empty: true,
    };
    registry::for_surface(Surface::StatusMenu, &context).filter_map(move |(spec, enablement)| {
        let &(id, group, _) = COMMANDS.iter().find(|(.., command)| *command == spec.id)?;
        let label = match spec.id {
            CommandId::APP_SYNC_NOW if !facts.sync.syncs => return None,
            CommandId::APP_CLEAR_COPY => clear_copy(facts.copy, now, (spec.label)())?,
            _ => (spec.label)(),
        };
        let hint = match enablement {
            Enablement::Enabled => None,
            Enablement::Disabled(reason) => Some(i18n::command_reason(reason).to_string()),
            Enablement::Hidden => return None,
        };
        let key = spec
            .keys
            .first()
            .and_then(|key| key.strip_prefix("cmd-"))
            .and_then(|key| key.parse::<char>().ok());
        Some((
            group,
            MenuRow {
                id,
                label: label.to_string(),
                key,
                enabled: hint.is_none(),
                hint,
            },
        ))
    })
}

/// The row that clears our copy, `None` when there is none to clear.
fn clear_copy(copy: OurCopy, now: Instant, label: SharedString) -> Option<SharedString> {
    match copy {
        OurCopy::None => None,
        OurCopy::Kept => Some(label),
        OurCopy::Running(_) => copy
            .seconds(now)
            .map(|left| tp!("menubar.copy.clear", left)),
    }
}

/// How long ago the last sync was, in the largest unit that has gone by. A
/// clock that was set back does not make it a time to come.
fn synced(at: DateTime<Local>, today: DateTime<Local>) -> SharedString {
    let count = |whole: i64| usize::try_from(whole).unwrap_or(0);
    let ago = today.signed_duration_since(at);
    match (
        count(ago.num_days()),
        count(ago.num_hours()),
        count(ago.num_minutes()),
    ) {
        (0, 0, 0) => tr!("menubar.status.synced.now"),
        (0, 0, minutes) => tp!("menubar.status.synced.minutes", minutes),
        (0, hours, _) => tp!("menubar.status.synced.hours", hours),
        (days, ..) => tp!("menubar.status.synced.days", days),
    }
}
