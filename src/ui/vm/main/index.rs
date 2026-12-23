//! What the window knows of every entry, worked out once for each state of
//! the vault.
//!
//! One walk over the snapshot reads every entry, puts the entries into the
//! order of the list and notes the folders. The sidebar, the list and the
//! page of an entry are all made from it, so none of them walks the vault or
//! works out a kind again when a place, a search or the selection changes.
//!
//! # The order
//!
//! The entries of one folder stand next to each other. The folders of a level
//! stand by name, customers in front of the others, as in the sidebar. Inside a folder the way into the network comes first,
//! then the SAP systems by line, each from development to production, then
//! websites, servers, passwords and notes, each by title. The entries of a
//! place are a piece of this order or a selection from it, so an entry has
//! the same neighbors wherever it is listed.
//!
//! # What it holds
//!
//! Nothing here is a password, a one-time code or the value of a protected
//! extra field. An entry is read through `shown_fields`, which copies neither
//! its notes nor its protected fields. The whole entry is asked for yes or no
//! only: whether a protected role makes it a production system, and whether
//! it holds a note and nothing else.

use std::collections::HashMap;
use std::ops::Range;

use chrono::{DateTime, Utc};
use gpui::SharedString;

use super::landscape::{self, System, SystemRole};
use super::{EntryKey, names};
use crate::app::kinds::{self, EntryKind, RemoteAccess, RemoteProgram, SapRole, Sid};
use crate::app::read::{OpenVault, SnapshotId};
use crate::app::registry::UrlKind;
use crate::domain::{FaviconImage, VaultEntry, VaultGroup};
use crate::keepass::EntryTimes;
use crate::keepass::repository::UNTITLED;
use crate::tr;
use crate::ui::vm::panel::{shown_fields, vault_name};

/// What an entry is, in the order the list shows the kinds of one folder.
///
/// `app::kinds` tells SAP systems and remote access from everything else,
/// which it calls a web login. Until it knows more, the rest is told apart
/// here by what the entry has: a server by the address of one, a website by
/// an address a browser opens, a password by a password, and a note by a note
/// and nothing else. A Wi-Fi password is no web login. What is none of these
/// is `Other`, and the window claims nothing about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ListKind {
    Remote,
    Sap,
    Web,
    Server,
    Password,
    Note,
    Other,
}

impl ListKind {
    pub const ALL: [ListKind; 7] = [
        Self::Remote,
        Self::Sap,
        Self::Web,
        Self::Server,
        Self::Password,
        Self::Note,
        Self::Other,
    ];

    fn of(kind: &EntryKind, entry: &VaultEntry) -> Self {
        let server = matches!(
            names::scheme(&entry.url).as_deref(),
            Some("rdp" | "ssh" | "vnc")
        );
        match kind {
            EntryKind::Sap(_) => Self::Sap,
            // A word in the title makes a remote access only while the
            // address does not say what it really is.
            EntryKind::Remote(remote) if !(server && remote.source.is_recognised()) => Self::Remote,
            EntryKind::Remote(_) | EntryKind::Web(_) => {
                if server {
                    Self::Server
                } else if opens_as_website(entry) {
                    Self::Web
                } else if entry.has_password {
                    Self::Password
                } else if is_only_a_note(entry) {
                    Self::Note
                } else {
                    Self::Other
                }
            }
        }
    }
}

/// How certain it is that a remote access is the way into a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum WayIn {
    /// Its title says VPN.
    Named,
    /// Somebody wrote the program down in `REMOTE_CLIENT`.
    Stated,
}

impl WayIn {
    /// `None` for an entry that only names a program, or says VPN in its
    /// address or a tag. "Cisco Webex" and "Citrix ShareFile" are websites.
    fn of(remote: &RemoteAccess, title: &str) -> Option<Self> {
        let says_vpn = || {
            title
                .split(|sign: char| !sign.is_alphanumeric() && sign != '_')
                .any(|word| word.eq_ignore_ascii_case("vpn"))
        };
        if !remote.source.is_recognised() {
            Some(Self::Stated)
        } else {
            says_vpn().then_some(Self::Named)
        }
    }
}

/// What signing in to an SAP system still needs, in the order it is asked
/// for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SignInField {
    Server,
    SystemNumber,
    Password,
}

/// An entry as the list and the sidebar need it.
#[derive(Clone)]
pub(super) struct Indexed {
    pub key: EntryKey,
    /// Where its folder stands in [`Index::folders`].
    pub folder: usize,
    pub kind: ListKind,
    /// `None` for an entry without a title, see [`Self::title`].
    pub own_title: Option<SharedString>,
    /// Who signs in: for an SAP system `SAP_USER`, where that is written
    /// down, else the user name of the entry.
    pub user: Option<SharedString>,
    /// Where it is, for an entry without a user: something has to stand
    /// under its title.
    pub address: Option<SharedString>,
    pub sid: Option<Sid>,
    pub client: Option<SharedString>,
    pub role: Option<SystemRole>,
    /// The name of the system's line, also when a neighbor names it.
    pub line: Option<SharedString>,
    pub production: bool,
    /// The program of a remote access, when something names it.
    pub program: Option<SharedString>,
    pub way_in: Option<WayIn>,
    pub icon: Option<FaviconImage>,
    pub starred: bool,
    pub in_trash: bool,
    pub has_password: bool,
    pub has_code: bool,
    pub times: EntryTimes,
    /// Where it stands among the systems of its folder.
    pub(super) in_lines: usize,
}

/// A folder of the vault. The first one is the vault itself.
#[derive(Clone)]
pub(super) struct Folder {
    pub id: SharedString,
    /// Empty for the vault itself.
    pub name: SharedString,
    pub parent: Option<usize>,
    /// 0 for the vault itself, 1 for the folders of the first level.
    pub depth: usize,
    /// Whether the vault keeps it unfolded, for every program that opens it.
    pub expanded: bool,
    /// The folders in it are customers.
    pub holds_customers: bool,
    /// The folder after the last one below this one.
    pub end: usize,
    /// Its own entries, in [`Index::entries`].
    pub own: Range<usize>,
    /// Its own entries and those of all folders below it.
    pub all: Range<usize>,
}

pub(super) struct Index {
    pub id: SnapshotId,
    pub vault: SharedString,
    /// The entries in the order of the list, then the ones in the trash in
    /// the order of the vault.
    pub entries: Vec<Indexed>,
    /// Where the trash starts.
    pub live: usize,
    pub folders: Vec<Folder>,
    pub(super) by_key: HashMap<EntryKey, usize>,
    /// When entries expire, sorted, to see that one has since.
    pub(super) expiries: Vec<DateTime<Utc>>,
}

impl Index {
    pub fn build(vault: &OpenVault<'_>) -> Self {
        let times = vault.entry_times();
        let mut index = Self {
            id: vault.id(),
            vault: vault_name(vault.path()),
            entries: Vec::new(),
            live: 0,
            folders: Vec::new(),
            by_key: HashMap::new(),
            expiries: Vec::new(),
        };
        let snapshot = vault.snapshot();
        index.walk(&snapshot.root, None, 0, &times);
        index.live = index.entries.len();
        for entry in snapshot.trashed_entries() {
            // Where a deleted entry was is not where it is. It belongs to no
            // folder of the window, so it says the vault.
            index.entries.push(Indexed::read(entry, 0, &times));
        }
        index.by_key = index
            .entries
            .iter()
            .enumerate()
            .map(|(at, entry)| (entry.key.clone(), at))
            .collect();
        index.expiries = index
            .entries
            .iter()
            .filter_map(|entry| entry.times.expires_at)
            .collect();
        index.expiries.sort_unstable();
        index
    }

    fn walk(
        &mut self,
        group: &VaultGroup,
        parent: Option<usize>,
        depth: usize,
        times: &HashMap<String, EntryTimes>,
    ) {
        let at = self.folders.len();
        let start = self.entries.len();
        let mut own: Vec<Indexed> = group
            .entries
            .iter()
            .filter(|entry| !entry.in_recycle_bin)
            .map(|entry| Indexed::read(entry, at, times))
            .collect();
        put_in_order(&mut own);
        self.entries.append(&mut own);
        let own = start..self.entries.len();
        self.folders.push(Folder {
            id: group.id.clone().into(),
            name: if depth == 0 {
                SharedString::default()
            } else {
                names::name(&group.name)
            },
            parent,
            depth,
            expanded: group.is_expanded,
            holds_customers: depth == 1 && holds_customers(group),
            end: at + 1,
            all: own.clone(),
            own,
        });
        let mut children: Vec<&VaultGroup> = group
            .groups
            .iter()
            .filter(|child| !child.in_recycle_bin)
            .collect();
        if depth == 0 {
            children.sort_by_key(|child| !holds_customers(child));
        }
        for child in children {
            self.walk(child, Some(at), depth + 1, times);
        }
        let end = self.folders.len();
        let folder = &mut self.folders[at];
        folder.all.end = self.entries.len();
        folder.end = end;
    }

    pub fn get(&self, key: &EntryKey) -> Option<&Indexed> {
        self.by_key.get(key).map(|at| &self.entries[*at])
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    /// Where `entry` is, from the customer or the folder of the first level
    /// down to the folder that holds it: "Nordhafen AG, SAP". `None` for one
    /// that is in no folder.
    ///
    /// All of them are named and not only the last one. Two customers can
    /// both have a folder "SAP" with an NHP 100 in it, and whoever signs in
    /// has to read whose it is. The folder the customers are in says nothing
    /// about one of them and is left out.
    pub fn folder_name(&self, entry: &Indexed) -> Option<SharedString> {
        self.folder_below(entry, 0)
    }

    /// The part of [`Self::folder_name`] below the folder at `depth`, which
    /// something above the entry names already.
    pub fn folder_below(&self, entry: &Indexed, depth: usize) -> Option<SharedString> {
        if entry.in_trash {
            return None;
        }
        let mut names = Vec::new();
        let mut at = &self.folders[entry.folder];
        while at.depth > depth && !(at.holds_customers && !names.is_empty()) {
            // Nothing is left of a name that was only control characters.
            if !at.name.is_empty() {
                names.push(at.name.clone());
            }
            at = &self.folders[at.parent?];
        }
        names.reverse();
        (!names.is_empty()).then(|| names.join(", ").into())
    }

    /// How many entries have expired by `now`. Together with the day it says
    /// whether a state word can have changed.
    pub fn expired_by(&self, now: DateTime<Utc>) -> usize {
        self.expiries.partition_point(|at| *at <= now)
    }

    /// The remote access to sign in to before `entry` can be reached: the
    /// only one in its folder or, when that has none, the only one in the
    /// folder above. Two of them say nothing, and neither does one further
    /// away. Only SAP systems and servers stand behind a network of their
    /// own as a rule; a website does not.
    pub fn first_step(&self, entry: &Indexed) -> Option<&Indexed> {
        if entry.in_trash || !matches!(entry.kind, ListKind::Sap | ListKind::Server) {
            return None;
        }
        let folder = &self.folders[entry.folder];
        let mut ways = self.ways_in(folder);
        if ways.is_empty() {
            // The vault itself and the folder with the customers are above
            // everybody. What lies loose in them, a private VPN say, is no
            // more this system's than anybody else's.
            let above = &self.folders[folder.parent?];
            if above.depth == 0 || above.holds_customers {
                return None;
            }
            ways = self.ways_in(above);
        }
        match ways[..] {
            [only] => Some(only),
            _ => None,
        }
    }

    /// The remote accesses of a folder itself that are the way into a
    /// network for certain. One that is written down goes before those that
    /// are only called VPN: "VPN certificate" beside the VPN is no second
    /// way in.
    fn ways_in(&self, folder: &Folder) -> Vec<&Indexed> {
        let ways = || {
            self.entries[folder.own.clone()]
                .iter()
                .filter(|entry| entry.kind == ListKind::Remote && entry.way_in.is_some())
        };
        let surest = ways().map(|entry| entry.way_in).max().flatten();
        ways().filter(|entry| entry.way_in == surest).collect()
    }

    /// The SAP systems that `remote` is the first step to.
    pub fn behind(&self, remote: &Indexed) -> Vec<&Indexed> {
        if remote.in_trash || remote.kind != ListKind::Remote {
            return Vec::new();
        }
        self.folders
            .iter()
            .enumerate()
            .filter(|(at, folder)| *at == remote.folder || folder.parent == Some(remote.folder))
            .flat_map(|(_, folder)| &self.entries[folder.own.clone()])
            .filter(|entry| entry.kind == ListKind::Sap)
            .filter(|entry| {
                self.first_step(entry)
                    .is_some_and(|first| first.key == remote.key)
            })
            .collect()
    }

    /// The SAP systems of the folder `entry` is in, as the landscape reads
    /// them.
    pub fn systems_around(&self, entry: &Indexed) -> Vec<&Indexed> {
        if entry.in_trash {
            return Vec::new();
        }
        self.entries[self.folders[entry.folder].own.clone()]
            .iter()
            .filter(|entry| entry.kind == ListKind::Sap)
            .collect()
    }

    /// The SAP systems of the customer or the folder of the first level that
    /// `entry` is in, with all folders below: where the ones that belong
    /// together may be, even if they are not in one folder. For an entry in
    /// no folder that is the whole vault.
    pub fn systems_near(&self, entry: &Indexed) -> Vec<System> {
        let mut top = &self.folders[entry.folder];
        while let Some(parent) = top.parent.map(|at| &self.folders[at])
            && parent.depth > 0
            && !parent.holds_customers
        {
            top = parent;
        }
        self.entries[top.all.clone()]
            .iter()
            .filter(|entry| entry.kind == ListKind::Sap)
            .map(Indexed::system)
            .collect()
    }
}

/// Whether the folders in a folder of the first level are customers: when
/// somebody called it "Customers", in either language of the app, since a
/// vault has readers with both. This is the one place that decides what a
/// customer is, and it never guesses from the entries. A mark on a single
/// folder would be read here too; the vault has none yet.
fn holds_customers(group: &VaultGroup) -> bool {
    matches!(
        group.name.trim().to_lowercase().as_str(),
        "customers" | "kunden"
    ) && group.groups.iter().any(|child| !child.in_recycle_bin)
}

/// The entries of one folder in the order of the list.
fn put_in_order(entries: &mut [Indexed]) {
    let sap: Vec<usize> = (0..entries.len())
        .filter(|at| entries[*at].kind == ListKind::Sap)
        .collect();
    let systems: Vec<System> = sap.iter().map(|at| entries[*at].system()).collect();
    let mut place = 0;
    for line in landscape::lines(&systems) {
        for member in line.members {
            let entry = &mut entries[sap[member]];
            entry.in_lines = place;
            entry.line = line.name.clone().map(|name| names::name(&name));
            place += 1;
        }
    }
    entries.sort_by_cached_key(|entry| {
        (
            entry.kind,
            entry.in_lines,
            entry.own_title.is_none(),
            entry.own_title.as_ref().map(|title| title.to_lowercase()),
            entry.key.clone(),
        )
    });
}

impl Indexed {
    fn read(entry: &VaultEntry, folder: usize, times: &HashMap<String, EntryTimes>) -> Self {
        let shown = shown_fields(entry);
        let kind = kinds::classify(&shown, None);
        // A production role in a protected field makes a production system
        // and nothing takes it away, as in quick access.
        let production = kind.is_production() || kinds::classify(entry, None).is_production();
        let list_kind = ListKind::of(&kind, entry);
        let mut indexed = Self {
            key: EntryKey::new(&entry.id),
            folder,
            kind: list_kind,
            own_title: names::some_name(&shown.title).filter(|_| shown.title != UNTITLED),
            user: names::some_name(&shown.username),
            address: None,
            sid: None,
            client: None,
            role: None,
            line: None,
            production,
            program: None,
            way_in: None,
            icon: None,
            starred: entry.starred,
            in_trash: entry.in_recycle_bin,
            has_password: entry.has_password,
            has_code: entry.has_otp,
            times: times.get(&entry.id).copied().unwrap_or_default(),
            in_lines: 0,
        };
        match kind {
            EntryKind::Sap(sap) => {
                indexed.role = sap.role.map(SystemRole::from);
                if production {
                    indexed.role = Some(SapRole::Prd.into());
                }
                indexed.client = sap.client.as_deref().and_then(names::some_name);
                if let Some(user) = sap.user.as_deref().and_then(names::some_name) {
                    indexed.user = Some(user);
                }
                indexed.line = sap.line.as_deref().and_then(names::some_name);
                indexed.sid = sap.sid;
            }
            EntryKind::Remote(remote) => {
                indexed.way_in = WayIn::of(&remote, &shown.title);
                indexed.program = remote.program.as_ref().and_then(program_name);
            }
            EntryKind::Web(_) => {}
        }
        if list_kind == ListKind::Web {
            indexed.icon = shown.favicon.image;
        }
        if indexed.user.is_none() {
            indexed.address = names::address(&shown.url);
        }
        indexed
    }

    /// The title, or the words for an entry without one. They are not kept
    /// here: the index stays when the language changes.
    pub fn title(&self) -> SharedString {
        self.own_title
            .clone()
            .unwrap_or_else(|| tr!("main.entry.untitled"))
    }

    /// The entry as the landscape reads it.
    pub fn system(&self) -> System {
        System {
            key: self.key.clone(),
            folder: self.folder.to_string().into(),
            sid: self.sid.clone(),
            client: self.client.clone(),
            role: self.role,
            line: self.line.clone(),
        }
    }

    /// The system by its id and client, "NHP 100", as people say it.
    pub fn system_name(&self) -> Option<SharedString> {
        let sid = self.sid.as_ref()?.as_str();
        Some(match &self.client {
            Some(client) => format!("{sid} {client}").into(),
            None => sid.to_string().into(),
        })
    }
}

/// The name of a program, which is the same in every language.
fn program_name(program: &RemoteProgram) -> Option<SharedString> {
    let name = match program {
        RemoteProgram::GlobalProtect => "GlobalProtect",
        RemoteProgram::Cisco => "Cisco",
        RemoteProgram::Forti => "FortiClient",
        RemoteProgram::Citrix => "Citrix",
        RemoteProgram::Workspot => "Workspot",
        RemoteProgram::Other(name) => return names::some_name(name),
    };
    Some(SharedString::new_static(name))
}

/// Whether the address of an entry opens as a website.
pub(super) fn opens_as_website(entry: &VaultEntry) -> bool {
    UrlKind::of(&entry.url) == UrlKind::Web
}

/// Whether an entry is a note for certain: it has one, and nothing to sign
/// in with and no field beside it.
fn is_only_a_note(entry: &VaultEntry) -> bool {
    !entry.notes.trim().is_empty()
        && !entry.has_password
        && !entry.has_otp
        && entry.username.trim().is_empty()
        && entry.url.trim().is_empty()
        && entry.custom_fields.is_empty()
}
