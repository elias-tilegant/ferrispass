//! The places at the side: what the window can show, and the vaults.
//!
//! A flat list of rows, folded folders left out, so the view draws what is
//! there and works nothing out. Only what can be opened has a row.
//!
//! The folders of the first level stand under "Folders". Only when somebody
//! called one of them "Customers" do the folders in it stand under a head of
//! their own, in front of the others. The head says what that folder is
//! called, in the person's word and not in the language of the app.

use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui::SharedString;

use super::Place;
use super::index::Index;
use crate::app::SyncStatus;
use crate::app::read::{KnownVault, VaultStanding};
use crate::i18n::fmt;
use crate::ui::vm::lock::shown_name;
use crate::ui::vm::panel::vault_name;
use crate::{tp, tr};

/// Which part of the sidebar a row is in. Only the middle one scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Top,
    Middle,
    Foot,
}

/// What a row stands for, and with that what a click on it does.
#[derive(Clone, PartialEq, Eq)]
pub enum SidebarItem {
    /// A head over the rows below it. A click does nothing.
    Head,
    /// Shows this place.
    Place(Place),
    /// Shows what needs care in all open vaults.
    Security,
    /// A vault. The one that is shown opens all its entries, an unlocked one
    /// is switched to, a locked one asks to be unlocked.
    Vault {
        path: std::path::PathBuf,
        standing: VaultStanding,
    },
}

/// The sign at the right end of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSign {
    /// The shut chest: this vault is locked.
    ShutChest,
    /// The sync or the save of this vault needs somebody.
    Attention,
    /// The arrow of a folder with folders in it.
    Folded,
    Unfolded,
}

#[derive(Clone, PartialEq, Eq)]
pub struct SidebarRow {
    pub zone: Zone,
    pub item: SidebarItem,
    pub name: SharedString,
    /// How many levels a folder is set in, 0 for everything else.
    pub indent: usize,
    /// How many entries the place shows. `None` for heads, for the entries
    /// used last, whose number moves with every copy, and for vaults that
    /// are not read.
    pub count: Option<usize>,
    /// What stands in the place of the number, where that needs a word: "7
    /// notices".
    pub words: Option<SharedString>,
    /// The place the window shows.
    pub current: bool,
    pub end: Option<EndSign>,
    /// An entry can be dropped here to move it.
    pub takes_entries: bool,
}

impl SidebarRow {
    fn new(zone: Zone, item: SidebarItem, name: SharedString) -> Self {
        Self {
            zone,
            item,
            name,
            indent: 0,
            count: None,
            words: None,
            current: false,
            end: None,
            takes_entries: false,
        }
    }

    /// The name with what the sign at the end says, for VoiceOver.
    pub fn accessible_name(&self) -> SharedString {
        let said = match self.end {
            Some(EndSign::ShutChest) => tr!("main.place.vault_locked"),
            Some(EndSign::Attention) => tr!("main.place.vault_attention"),
            Some(EndSign::Folded) => tr!("main.place.folder_closed"),
            Some(EndSign::Unfolded) | None => return self.name.clone(),
        };
        format!("{}, {said}", self.name).into()
    }
}

/// How the sync and the save of the shown vault stand, for the foot of the
/// sidebar. The facts only; [`SyncState::text`] words them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState {
    /// The vault is not synced, or has not been since it was unlocked.
    /// Nothing is drawn.
    Silent,
    UpToDate(DateTime<Local>),
    Running,
    SignInNeeded,
    DecisionNeeded,
    Failed,
    /// The last save failed. It comes before everything the sync has to say:
    /// the change is in memory only.
    NotSaved,
}

impl SyncState {
    pub fn of(save_failed: bool, sync: &SyncStatus) -> Self {
        if save_failed {
            return Self::NotSaved;
        }
        match sync {
            SyncStatus::Disconnected | SyncStatus::Idle => Self::Silent,
            SyncStatus::Connecting | SyncStatus::Restoring | SyncStatus::Syncing => Self::Running,
            SyncStatus::Synced { at, .. } => Self::UpToDate(*at),
            SyncStatus::Conflict(_) => Self::DecisionNeeded,
            // The status carries a sentence and no reason, so "offline"
            // cannot be told from other failures here.
            SyncStatus::Failed(_) => Self::Failed,
            SyncStatus::Reconnect { .. } => Self::SignInNeeded,
        }
    }

    /// Somebody has to do something.
    pub fn needs_somebody(self) -> bool {
        matches!(
            self,
            Self::SignInNeeded | Self::DecisionNeeded | Self::Failed | Self::NotSaved
        )
    }

    pub fn text(self) -> Option<SharedString> {
        Some(match self {
            Self::Silent => return None,
            Self::UpToDate(at) => tr!("main.sync.up_to_date", time = fmt::time(&at)),
            Self::Running => tr!("main.sync.running"),
            Self::SignInNeeded => tr!("main.sync.sign_in_needed"),
            Self::DecisionNeeded => tr!("main.sync.decision"),
            Self::Failed => tr!("main.sync.failed"),
            Self::NotSaved => tr!("main.sync.not_saved"),
        })
    }
}

#[derive(Clone, PartialEq)]
pub struct SidebarVm {
    pub rows: Rc<[SidebarRow]>,
    /// What the shown vault is called, here and everywhere else in the
    /// window: its name, and the folder it is in where another one FerrisPass
    /// knows has the same. A row's spoken name takes it.
    pub vault: SharedString,
    pub sync: SyncState,
    /// The words of `sync`, or `None` where the foot has nothing to say.
    pub sync_text: Option<SharedString>,
}

/// What the row "Security" says.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CareRow {
    /// How many entries need care. While none does, or nobody knows yet, the
    /// row says nothing of it.
    pub count: Option<usize>,
    /// It is what the window shows, and no place is.
    pub current: bool,
}

pub(super) fn build(
    index: &Index,
    place: &Place,
    care: CareRow,
    vaults: &[KnownVault],
    sync: SyncState,
) -> SidebarVm {
    let mut rows = Vec::new();
    let place_row = |zone, target: Place, name, count| {
        let mut row = SidebarRow::new(zone, SidebarItem::Place(target.clone()), name);
        row.current = *place == target && !care.current;
        row.count = count;
        row
    };
    let live = &index.entries[..index.live];
    let starred = live.iter().filter(|entry| entry.starred).count();
    rows.push(place_row(
        Zone::Top,
        Place::AllItems,
        tr!("main.place.all"),
        Some(live.len()),
    ));
    rows.push(place_row(
        Zone::Top,
        Place::Favorites,
        tr!("main.place.favorites"),
        Some(starred),
    ));
    rows.push(place_row(
        Zone::Top,
        Place::RecentlyUsed,
        tr!("main.place.recent"),
        None,
    ));

    let folder_row = |at: usize, top: usize| {
        let folder = &index.folders[at];
        let mut row = place_row(
            Zone::Middle,
            Place::Group(folder.id.to_string()),
            folder.name(),
            Some(folder.all.len()),
        );
        row.indent = folder.depth - top;
        row.takes_entries = true;
        row.end = (folder.end > at + 1).then_some(if folder.expanded {
            EndSign::Unfolded
        } else {
            EndSign::Folded
        });
        row
    };
    let head = |name| SidebarRow::new(Zone::Middle, SidebarItem::Head, name);
    let mut customers = Vec::new();
    let mut folders = Vec::new();
    let mut at = 1;
    while let Some(folder) = index.folders.get(at) {
        if folder.holds_customers {
            customers.push(head(folder.name()));
            // Entries beside the customers, which no customer's row shows.
            if !folder.own.is_empty() {
                let mut all = folder_row(at, folder.depth);
                all.name = tr!("main.place.all_customers");
                all.end = None;
                customers.push(all);
            }
            let mut below = at + 1;
            while below < folder.end {
                customers.push(folder_row(below, folder.depth + 1));
                below = next_shown(index, below);
            }
            at = folder.end;
        } else {
            folders.push(folder_row(at, 1));
            at = next_shown(index, at);
        }
    }
    rows.append(&mut customers);
    if !folders.is_empty() {
        rows.push(head(tr!("main.place.folders")));
        rows.append(&mut folders);
    }

    let mut shown = SharedString::default();
    rows.push(head(tr!("main.place.vaults")));
    for (vault, name) in named(vaults) {
        if vault.standing == VaultStanding::Shown {
            shown = name.clone();
        }
        let mut row = SidebarRow::new(
            Zone::Middle,
            SidebarItem::Vault {
                path: vault.path.clone(),
                standing: vault.standing,
            },
            name,
        );
        row.end = match vault.standing {
            VaultStanding::Locked => Some(EndSign::ShutChest),
            VaultStanding::Shown if sync.needs_somebody() => Some(EndSign::Attention),
            VaultStanding::Shown | VaultStanding::Unlocked => None,
        };
        rows.push(row);
    }

    let mut security = SidebarRow::new(Zone::Foot, SidebarItem::Security, tr!("security.title"));
    security.words = care.count.map(|count| tp!("security.sidebar", count));
    security.current = care.current;
    rows.push(security);
    let trash = index.entries.len() - index.live;
    rows.push(place_row(
        Zone::Foot,
        Place::Trash,
        tr!("glossary.trash"),
        Some(trash),
    ));
    SidebarVm {
        rows: rows.into(),
        vault: shown,
        sync,
        sync_text: sync.text(),
    }
}

/// The folder after the one at `at`. A folded one keeps everything below it
/// to itself.
fn next_shown(index: &Index, at: usize) -> usize {
    let folder = &index.folders[at];
    if folder.expanded { at + 1 } else { folder.end }
}

/// The vaults by name, so that switching between them moves no row. They are
/// called what the lock screen calls them.
pub(super) fn named(vaults: &[KnownVault]) -> Vec<(&KnownVault, SharedString)> {
    let mut sorted: Vec<&KnownVault> = vaults.iter().collect();
    sorted.sort_by_cached_key(|vault| (vault_name(&vault.path).to_lowercase(), &vault.path));
    let known = || vaults.iter().map(|vault| vault.path.as_path());
    sorted
        .into_iter()
        .map(|vault| (vault, shown_name(&vault.path, known())))
        .collect()
}

impl std::fmt::Debug for SidebarItem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Head => formatter.write_str("Head"),
            Self::Place(Place::Tag(_)) => formatter.write_str("Place(Tag)"),
            Self::Place(place) => write!(formatter, "Place({place:?})"),
            Self::Security => formatter.write_str("Security"),
            Self::Vault { standing, .. } => write!(formatter, "Vault({standing:?})"),
        }
    }
}

impl std::fmt::Debug for SidebarRow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SidebarRow")
            .field("zone", &self.zone)
            .field("item", &self.item)
            .field("indent", &self.indent)
            .field("count", &self.count)
            .field("current", &self.current)
            .field("end", &self.end)
            .finish()
    }
}

impl std::fmt::Debug for SidebarVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SidebarVm")
            .field("rows", &self.rows)
            .field("sync", &self.sync)
            .finish()
    }
}
