//! The places at the side: what the window can show, and the vaults.
//!
//! A flat list of rows, folded folders left out, so the view draws what is
//! there and works nothing out. Only what can be opened has a row.
//!
//! The vault that is shown comes first, where nothing scrolls it away: all
//! entries, the folders and the trash are in that one. The others stand below
//! the folders, and none stands in both places.
//!
//! A folder gets its name where it stands: one that is there already in its
//! own row, a new one in a row at the head of those it comes among, which is
//! gone again if it gets none.
//!
//! The folders of the first level stand under "Folders". Only when somebody
//! called one of them "Customers" do the folders in it stand under a head of
//! their own, in front of the others. The head says what that folder is
//! called, in the person's word and not in the language of the app, and it is
//! where that folder gets another name.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui::SharedString;

use super::Place;
use super::apart::Apart;
use super::folders::Naming;
use super::index::Index;
use crate::app::read::{KnownVault, VaultStanding};
use crate::app::{SyncFailure, SyncQuestion, SyncStatus};
use crate::domain::ByName;
use crate::i18n::fmt;
use crate::ui::ds::components::main_window::neighbors;
use crate::ui::vm::lock::shown_name;
use crate::ui::vm::news::NewsLine;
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
    /// A head over the rows below it. A click does nothing. What can be added
    /// under it has a button at its end.
    Head(Option<Adds>),
    /// Begins a new folder, in a vault without one.
    NewFolder,
    /// Adds a vault to the only one there is.
    AddVault,
    /// The folder somebody is about to make.
    Draft,
    /// Shows this place.
    Place(Place),
    /// Shows what needs care in all open vaults.
    Security,
    /// Shows what two copies of this vault do not agree about.
    Differences,
    /// A vault. The one that is shown leads to the others, or opens all its
    /// entries while there is no other. An unlocked one is switched to, a
    /// locked one asks to be unlocked.
    Vault {
        path: std::path::PathBuf,
        standing: VaultStanding,
    },
}

impl SidebarItem {
    /// The folder it stands for: that of a row, or the one with the customers
    /// in it, which is a head.
    pub fn folder(&self) -> Option<&str> {
        match self {
            Self::Place(Place::Group(id)) => Some(id),
            Self::Head(Some(Adds::Folder(Some(id)))) => Some(id),
            _ => None,
        }
    }
}

/// What the button at the end of a head adds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Adds {
    /// A folder in this one, or in the vault itself.
    Folder(Option<SharedString>),
    /// Another vault.
    Vault,
}

/// The sign at the right end of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSign {
    /// The shut chest: this vault is locked.
    ShutChest,
    /// The sync or the save of this vault needs somebody.
    Attention,
    /// Microsoft wants somebody to sign in again for this vault.
    SignIn,
    /// Everything on this page is decided.
    Decided,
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
    /// notices". Where there is no room for it the number stands alone.
    pub words: Option<SharedString>,
    /// The place the window shows, or showed before the search that is on.
    /// [`MainWindowVm::mark_of`](super::MainWindowVm::mark_of) says which row
    /// stands out.
    pub current: bool,
    /// The vault the window shows, where there is another one to tell it from
    /// and to go to.
    pub shown: bool,
    /// Others get to this vault as well.
    pub shared: bool,
    pub end: Option<EndSign>,
    /// Somebody writes the name of this folder.
    pub naming: bool,
    /// Which place the row has among those in the same folder, and how many
    /// they are.
    pub among: (usize, usize),
}

/// The rows under one head, or those of a zone without one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarGroup {
    pub zone: Zone,
    /// Where the head stands among all rows, and where the others do.
    pub head: Option<usize>,
    pub rows: Range<usize>,
}

fn grouped(rows: &mut [SidebarRow]) -> Vec<SidebarGroup> {
    let mut groups: Vec<SidebarGroup> = Vec::new();
    // The vault is not one of the places in it.
    let is_the_vault =
        |row: &SidebarRow| row.zone == Zone::Top && matches!(row.item, SidebarItem::Vault { .. });
    for (at, row) in rows.iter().enumerate() {
        let is_head = matches!(row.item, SidebarItem::Head(_));
        let begins = is_head || (at > 0 && is_the_vault(&rows[at - 1]));
        match groups.last_mut() {
            Some(group) if group.zone == row.zone && !begins => group.rows.end = at + 1,
            _ => groups.push(SidebarGroup {
                zone: row.zone,
                head: is_head.then_some(at),
                rows: at + usize::from(is_head)..at + 1,
            }),
        }
    }
    for group in &groups {
        let rows = &mut rows[group.rows.clone()];
        let depths: Vec<usize> = rows.iter().map(|row| row.indent).collect();
        for (row, among) in rows.iter_mut().zip(neighbors(&depths)) {
            row.among = among;
        }
    }
    groups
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
            shown: false,
            shared: false,
            end: None,
            naming: false,
            among: (0, 1),
        }
    }

    /// The folder the row stands for, or the head with the customers in it.
    pub fn folder(&self) -> Option<&str> {
        self.item.folder()
    }

    /// The name with what the row says besides, for VoiceOver.
    pub fn accessible_name(&self) -> SharedString {
        let sign = match self.end {
            Some(EndSign::ShutChest) => Some(tr!("main.place.vault_locked")),
            Some(EndSign::Attention) => Some(tr!("main.place.vault_attention")),
            Some(EndSign::SignIn) => Some(tr!("main.sync.sign_in_needed")),
            Some(EndSign::Decided) => Some(tr!("differences.decided.title")),
            Some(EndSign::Folded) => Some(tr!("main.place.folder_closed")),
            Some(EndSign::Unfolded) | None => None,
        };
        let shared = self.shared.then(|| tr!("main.place.vault_shared"));
        let shown = self.shown.then(|| tr!("main.line.shown"));
        let said: Vec<SharedString> = [Some(self.name.clone()), shared, shown, sign]
            .into_iter()
            .flatten()
            .collect();
        said.join(", ").into()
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
    /// Somebody has decided what stays, and that is on its way to the file.
    /// The sync goes on after it.
    Saving,
    SignInNeeded,
    /// The sync has a question that the settings of the vault answer.
    Asks(SyncQuestion),
    /// It waits for the answers in "Differences". The row there says how many,
    /// and nothing is wrong.
    Undecided,
    /// It goes on with the next save, and there is nothing to do for it.
    Waiting,
    /// There is no network, or nobody answers. The sync goes on with the next
    /// save or when somebody asks for it, and nothing is wrong.
    Offline,
    Failed(SyncFailure),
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
            SyncStatus::Waiting => Self::Waiting,
            SyncStatus::Connecting | SyncStatus::Restoring | SyncStatus::Syncing => Self::Running,
            SyncStatus::Synced { at, .. } => Self::UpToDate(*at),
            SyncStatus::Question { about, .. } => Self::Asks(*about),
            SyncStatus::Failed(failed) if failed.why == SyncFailure::Offline => Self::Offline,
            SyncStatus::Failed(failed) => Self::Failed(failed.why),
            SyncStatus::Reconnect => Self::SignInNeeded,
        }
    }

    /// Somebody has to do something.
    pub fn needs_somebody(self) -> bool {
        match self {
            Self::Silent | Self::UpToDate(_) | Self::Running | Self::Saving => false,
            Self::Waiting | Self::Undecided | Self::Offline => false,
            Self::Failed(SyncFailure::Paused) => false,
            Self::SignInNeeded | Self::Asks(_) => true,
            Self::Failed(_) | Self::NotSaved => true,
        }
    }

    pub fn text(self) -> Option<SharedString> {
        Some(match self {
            Self::Silent => return None,
            Self::UpToDate(at) => tr!("main.sync.up_to_date", time = fmt::time(&at)),
            Self::Running => tr!("main.sync.running"),
            Self::Saving => tr!("main.sync.saving"),
            Self::SignInNeeded => tr!("main.sync.sign_in_needed"),
            Self::Asks(SyncQuestion::Cost { .. }) => {
                tr!("main.sync.decision")
            }
            // Nobody can choose anything here: the copy has a password this
            // vault does not know.
            Self::Failed(_) | Self::Asks(SyncQuestion::OtherPassword) => tr!("main.sync.failed"),
            Self::Waiting => tr!("main.sync.waiting"),
            Self::Undecided => tr!("main.sync.undecided"),
            Self::Offline => tr!("main.sync.offline"),
            Self::NotSaved => tr!("main.sync.not_saved"),
        })
    }

    /// The same in fewer words, the longest first. Beside the two tools at the
    /// foot not all of [`Self::text`] fits at every size.
    pub fn shorter(self) -> Vec<SharedString> {
        match self {
            Self::UpToDate(_) => vec![tr!("main.sync.short.up_to_date")],
            Self::Running => vec![tr!("main.sync.short.running")],
            Self::Saving => vec![tr!("main.sync.short.saving")],
            Self::SignInNeeded => vec![tr!("main.sync.short.sign_in")],
            Self::Asks(SyncQuestion::Cost { .. }) => vec![tr!("main.sync.short.decision")],
            Self::Failed(_) | Self::Asks(SyncQuestion::OtherPassword) => vec![
                tr!("main.sync.short.failed"),
                tr!("main.sync.shortest.failed"),
            ],
            Self::Waiting | Self::Undecided => {
                vec![tr!("main.sync.undecided"), tr!("main.sync.short.waiting")]
            }
            Self::NotSaved => vec![tr!("main.sync.short.not_saved")],
            Self::Silent | Self::Offline => Vec::new(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct SidebarVm {
    pub rows: Rc<[SidebarRow]>,
    pub groups: Vec<SidebarGroup>,
    /// What the shown vault is called, here and everywhere else in the
    /// window: its name, and the folder it is in where another one FerrisPass
    /// knows has the same. A row's spoken name takes it.
    pub vault: SharedString,
    /// Others get to that vault as well.
    pub shared: bool,
    pub sync: SyncState,
    /// The words of `sync`, or `None` where the foot has nothing to say.
    pub sync_text: Option<SharedString>,
    /// The line about a version of FerrisPass.
    pub news: Option<NewsLine>,
}

/// What the rows "Differences" and "Security" say.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CareRows {
    /// How many differences of this vault nobody has answered. Without a
    /// question there is no row.
    pub open: Option<usize>,
    /// All of it is decided and saved, and the page that says so is there. The
    /// row stays that long.
    pub decided: bool,
    /// How many entries need care. While none does, or nobody knows yet, the
    /// row says nothing of it.
    pub count: Option<usize>,
    /// The page the window shows in the place of a list of entries.
    pub shown: Option<Apart>,
}

pub(super) fn build(
    index: &Index,
    place: &Place,
    care: CareRows,
    vaults: &[KnownVault],
    sync: SyncState,
    naming: Option<&Naming>,
    carried_over: &[SharedString],
) -> SidebarVm {
    let mut rows = Vec::new();
    let place_row = |zone, target: Place, name, count| {
        let mut row = SidebarRow::new(zone, SidebarItem::Place(target.clone()), name);
        row.current = *place == target && care.shown.is_none();
        row.count = count;
        row
    };
    let mut others = Vec::new();
    let (mut shown, mut shared) = (SharedString::default(), false);
    for (vault, name) in vaults_by_name(vaults) {
        let is_shown = vault.standing == VaultStanding::Shown;
        let zone = if is_shown { Zone::Top } else { Zone::Middle };
        let item = SidebarItem::Vault {
            path: vault.path.clone(),
            standing: vault.standing,
        };
        let mut row = SidebarRow::new(zone, item, name.clone());
        row.shown = is_shown && vaults.len() > 1;
        row.shared = vault.shared;
        row.end = match vault.standing {
            VaultStanding::Locked => Some(EndSign::ShutChest),
            // It says what the foot says.
            VaultStanding::Shown if sync == SyncState::SignInNeeded => Some(EndSign::SignIn),
            VaultStanding::Shown if sync.needs_somebody() => Some(EndSign::Attention),
            VaultStanding::Unlocked if vault.signed_out => Some(EndSign::SignIn),
            // Its questions show once it is the one that is shown.
            VaultStanding::Unlocked if vault.decides => Some(EndSign::Attention),
            VaultStanding::Shown | VaultStanding::Unlocked => None,
        };
        if is_shown {
            (shown, shared) = (name, vault.shared);
            rows.push(row);
        } else {
            others.push(row);
        }
    }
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

    // The row that gets a name is there, whatever is folded: the folder a new
    // one comes into shows what is in it, and so do those around another.
    let mut opened = match naming {
        Some(Naming::New {
            inside: Some(inside),
        }) => index.way_to(inside),
        Some(Naming::Folder(id)) => {
            let mut around = index.way_to(id);
            around.retain(|at| index.folders[*at].id != *id);
            around
        }
        _ => Vec::new(),
    };
    opened.extend(carried_over.iter().flat_map(|id| index.way_to(id)));
    let is_open = |at: usize| index.folders[at].expanded || opened.contains(&at);
    let next_shown = |at: usize| {
        if is_open(at) {
            at + 1
        } else {
            index.folders[at].end
        }
    };
    let drafts_in = |id: Option<&SharedString>| matches!(naming, Some(Naming::New { inside }) if inside.as_ref() == id);
    let draft = |indent: usize| {
        let name = tr!("main.folder.new");
        let mut row = SidebarRow::new(Zone::Middle, SidebarItem::Draft, name);
        row.indent = indent;
        row.naming = true;
        row
    };
    let is_named =
        |at: usize| matches!(naming, Some(Naming::Folder(id)) if *id == index.folders[at].id);
    let folder_row = |at: usize, top: usize| {
        let folder = &index.folders[at];
        let mut row = place_row(
            Zone::Middle,
            Place::Group(folder.id.to_string()),
            folder.name(),
            Some(folder.all.len()),
        );
        row.indent = folder.depth - top;
        row.naming = is_named(at);
        row.end = (folder.end > at + 1).then_some(if is_open(at) {
            EndSign::Unfolded
        } else {
            EndSign::Folded
        });
        row
    };
    // The row of a folder, and under it the one that comes into it.
    let with_draft = |rows: &mut Vec<SidebarRow>, at: usize, top: usize| {
        let row = folder_row(at, top);
        let below = row.indent + 1;
        rows.push(row);
        if drafts_in(Some(&index.folders[at].id)) {
            rows.push(draft(below));
        }
    };
    let head = |name, adds| SidebarRow::new(Zone::Middle, SidebarItem::Head(adds), name);
    let mut customers = Vec::new();
    let mut folders = Vec::new();
    folders.extend(drafts_in(None).then(|| draft(0)));
    let mut at = 1;
    while let Some(folder) = index.folders.get(at) {
        if folder.holds_customers {
            let adds = Adds::Folder(Some(folder.id.clone()));
            let mut called = head(folder.name(), Some(adds));
            called.naming = is_named(at);
            customers.push(called);
            customers.extend(drafts_in(Some(&folder.id)).then(|| draft(0)));
            // Entries beside the customers, which no customer's row shows.
            if !folder.own.is_empty() {
                let mut all = folder_row(at, folder.depth);
                all.name = tr!("main.place.all_customers");
                all.end = None;
                all.naming = false;
                customers.push(all);
            }
            let mut below = at + 1;
            while below < folder.end {
                with_draft(&mut customers, below, folder.depth + 1);
                below = next_shown(below);
            }
            at = folder.end;
        } else {
            with_draft(&mut folders, at, 1);
            at = next_shown(at);
        }
    }
    // A vault without folders offers the first one, once there is an entry to
    // put into it.
    if customers.is_empty() && folders.is_empty() && !live.is_empty() {
        folders.push(SidebarRow::new(
            Zone::Middle,
            SidebarItem::NewFolder,
            tr!("main.folder.new"),
        ));
    }
    rows.append(&mut customers);
    if !folders.is_empty() {
        let offers = folders[0].item == SidebarItem::NewFolder;
        let adds = (!offers).then_some(Adds::Folder(None));
        rows.push(head(tr!("main.place.folders"), adds));
        rows.append(&mut folders);
    }

    // Without another one there is a row to add it, as for the first folder.
    if others.is_empty() {
        rows.push(head(tr!("main.place.vaults"), None));
        others.push(SidebarRow::new(
            Zone::Middle,
            SidebarItem::AddVault,
            tr!("main.sidebar.add_vault"),
        ));
    } else {
        rows.push(head(tr!("main.place.other_vaults"), Some(Adds::Vault)));
    }
    rows.append(&mut others);

    if let Some(open) = care.open.or(care.decided.then_some(0)) {
        let (item, name) = (SidebarItem::Differences, tr!("differences.name"));
        let mut differences = SidebarRow::new(Zone::Foot, item, name);
        // With every answer given the row stays until all of it is saved.
        differences.count = Some(open).filter(|open| *open > 0);
        differences.words = differences.count.map(|open| tp!("differences.open", open));
        differences.current = matches!(care.shown, Some(Apart::Differences(_)));
        differences.end = care.decided.then_some(EndSign::Decided);
        rows.push(differences);
    }
    let mut security = SidebarRow::new(Zone::Foot, SidebarItem::Security, tr!("security.title"));
    security.count = care.count;
    security.words = care.count.map(|count| tp!("security.sidebar", count));
    security.current = care.shown.is_some_and(Apart::is_care);
    rows.push(security);
    let trash = index.entries.len() - index.live + index.deleted.len();
    rows.push(place_row(
        Zone::Foot,
        Place::Trash,
        tr!("glossary.trash"),
        Some(trash),
    ));
    SidebarVm {
        groups: grouped(&mut rows),
        rows: rows.into(),
        vault: shown,
        shared,
        sync,
        sync_text: sync.text(),
        news: None,
    }
}

/// The vaults by name, called what the lock screen calls them. The sidebar puts
/// the one that is shown on top and leaves the others in this order.
pub fn vaults_by_name(vaults: &[KnownVault]) -> Vec<(&KnownVault, SharedString)> {
    let mut sorted: Vec<&KnownVault> = vaults.iter().collect();
    sort_by_name(&mut sorted, |vault| &vault.path);
    let known = || vaults.iter().map(|vault| vault.path.as_path());
    sorted
        .into_iter()
        .map(|vault| (vault, shown_name(&vault.path, known())))
        .collect()
}

/// Puts vaults into the order they have in every list. The one used last comes
/// first in none of them: what stands somewhere stays there. Only the shown one
/// has a place of its own, over the others in the sidebar.
pub fn sort_by_name<T>(vaults: &mut [T], path: impl Fn(&T) -> &Path) {
    vaults.sort_by_cached_key(|vault| {
        let path = path(vault);
        (ByName::of(&vault_name(path)), path.to_path_buf())
    });
}

impl std::fmt::Debug for SidebarItem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Head(None) => formatter.write_str("Head"),
            Self::Head(Some(adds)) => write!(formatter, "Head({adds:?})"),
            Self::NewFolder => formatter.write_str("NewFolder"),
            Self::AddVault => formatter.write_str("AddVault"),
            Self::Draft => formatter.write_str("Draft"),
            Self::Place(Place::Tag(_)) => formatter.write_str("Place(Tag)"),
            Self::Place(place) => write!(formatter, "Place({place:?})"),
            Self::Differences => formatter.write_str("Differences"),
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
            .field("shown", &self.shown)
            .field("shared", &self.shared)
            .field("end", &self.end)
            .field("naming", &self.naming)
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
