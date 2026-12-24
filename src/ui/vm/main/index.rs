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
//! extra field. Every text is read through [`names::shown`], which copies
//! neither the notes nor the protected fields nor those that hold a secret
//! nobody marked. From the whole entry come its kind, the role of the system
//! and yes or no: whether it is a production system, whether somebody wrote
//! down that it is a remote access, whether a title says the same as the
//! fields, and whether it is a note and nothing else.

use std::collections::HashMap;
use std::ops::Range;

use chrono::{DateTime, Utc};
use gpui::SharedString;

use super::folders::{Deleted, shown_name};
use super::landscape::{self, System, SystemRole};
use super::{EntryKey, names};
use crate::app::confirmed::SignInTarget;
use crate::app::kinds::{self, EntryKind, RemoteAccess, RemoteProgram, Sid};
use crate::app::read::{OpenVault, SnapshotId};
use crate::app::registry::UrlKind;
use crate::domain::{FaviconImage, VaultEntry, VaultGroup, whole};
use crate::keepass::{EntryTimes, FAVORITE_TAG};
use crate::launch::sap::user_field;
use crate::tr;
use crate::ui::ds::components::main_window::TileLetter;
use crate::ui::vm::readable::entry_title;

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
            EntryKind::Remote(remote)
                if !(remote.source.is_recognised()
                    && (server || only_names_a_maker(remote, entry))) =>
            {
                Self::Remote
            }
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

/// What the list can be narrowed to. A place offers only what tells its
/// entries apart, so nobody without tags or one-time codes sees either.
#[derive(Clone, PartialEq, Eq)]
pub enum Narrow {
    Kind(ListKind),
    /// The entries with a one-time code.
    WithCode,
    Tag(SharedString),
}

impl Narrow {
    pub(super) fn takes(&self, entry: &Indexed) -> bool {
        match self {
            Self::Kind(kind) => entry.kind == *kind,
            Self::WithCode => entry.has_code,
            Self::Tag(tag) => entry.tags.contains(tag),
        }
    }
}

/// A tag is a word somebody wrote, so a log does not have it.
impl std::fmt::Debug for Narrow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Kind(kind) => kind.fmt(formatter),
            Self::WithCode => formatter.write_str("WithCode"),
            Self::Tag(_) => formatter.write_str("Tag"),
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
    /// address or a tag.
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
    /// down, else the user name of the entry. `None` too where `SAP_USER` is
    /// hidden: the user of the entry is not the one who signs in then.
    pub user: Option<SharedString>,
    pub hides_user: bool,
    /// Where it is, for an entry without a user: something has to stand
    /// under its title.
    pub address: Option<SharedString>,
    pub sid: Option<Sid>,
    pub client: Option<SharedString>,
    pub role: Option<SystemRole>,
    /// The name of the system's line, also when a neighbor names it.
    pub line: Option<SharedString>,
    pub production: bool,
    /// What a sign-in goes to, for a production system.
    pub target: Option<SignInTarget>,
    /// The program of a remote access, when something names it.
    pub program: Option<SharedString>,
    pub way_in: Option<WayIn>,
    pub icon: Option<FaviconImage>,
    pub starred: bool,
    pub in_trash: bool,
    /// The deleted folder it is in, in [`Index::deleted`].
    pub deleted_with: Option<usize>,
    pub has_password: bool,
    pub has_code: bool,
    /// Without the one that makes the star, in the order of the alphabet.
    pub tags: Vec<SharedString>,
    pub times: EntryTimes,
    /// Where it stands among the systems of its folder.
    pub(super) in_lines: usize,
    /// Which of the lines of its folder it is in. Those of one line stand next
    /// to each other in [`Index::entries`].
    pub(super) line_at: usize,
}

/// A folder of the vault. The first one is the vault itself.
#[derive(Clone)]
pub(super) struct Folder {
    pub id: SharedString,
    /// Empty for the vault itself, and for a name nothing is left of once it
    /// is cleaned. [`Self::name`] says what the window calls it.
    pub(super) own_name: SharedString,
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

impl Folder {
    /// The name, or the words for a folder without one that can be read. They
    /// are not kept here: the index stays when the language changes.
    pub fn name(&self) -> SharedString {
        shown_name(&self.own_name)
    }
}

pub(super) struct Index {
    pub id: SnapshotId,
    /// See `MainWindowVm::trash_is_off`.
    pub trash_is_off: bool,
    /// The entries in the order of the list, then the ones in the trash in
    /// the order of the vault.
    pub entries: Vec<Indexed>,
    /// Where the trash starts.
    pub live: usize,
    pub folders: Vec<Folder>,
    /// How many of them hold customers.
    pub heads: usize,
    /// The folders somebody deleted, in the order of the vault.
    pub deleted: Vec<Deleted>,
    pub(super) by_key: HashMap<EntryKey, usize>,
    /// Where each folder stands in `folders`, by its id, and each deleted one
    /// in `deleted`.
    pub folder_at: HashMap<SharedString, usize>,
    pub deleted_at: HashMap<EntryKey, usize>,
    /// The entry that is the way into each folder, see [`Self::way_into`].
    pub ways: Vec<Option<usize>>,
    /// When entries expire, sorted, to see that one has since.
    pub(super) expiries: Vec<DateTime<Utc>>,
}

impl Index {
    pub fn build(vault: &OpenVault<'_>) -> Self {
        let times = vault.entry_times();
        let mut index = Self {
            id: vault.id(),
            trash_is_off: vault.trash_is_off(),
            entries: Vec::new(),
            live: 0,
            folders: Vec::new(),
            heads: 0,
            deleted: Vec::new(),
            by_key: HashMap::new(),
            folder_at: HashMap::new(),
            deleted_at: HashMap::new(),
            ways: Vec::new(),
            expiries: Vec::new(),
        };
        let snapshot = vault.snapshot();
        index.walk(&snapshot.root, None, 0, &times);
        index.live = index.entries.len();
        let mut deleted_with = HashMap::new();
        for group in snapshot.trashed_groups() {
            let at = index.deleted.len();
            let folder = Deleted::of(index.key(&group.id), group);
            index.deleted.push(folder);
            for entry in group.entries_recursive() {
                deleted_with.insert(entry.id.as_str(), at);
            }
        }
        for entry in snapshot.trashed_entries() {
            // Where a deleted entry was is not where it is. It belongs to no
            // folder of the window, so it says the vault. One that went with
            // its folder is still in that one.
            let key = index.key(&entry.id);
            let mut read = Indexed::read(key, entry, 0, &times);
            read.deleted_with = deleted_with.get(entry.id.as_str()).copied();
            index.entries.push(read);
        }
        index.by_key = index
            .entries
            .iter()
            .enumerate()
            .map(|(at, entry)| (entry.key.clone(), at))
            .collect();
        // Where two have one id the first one has it.
        for (at, folder) in index.folders.iter().enumerate() {
            index.folder_at.entry(folder.id.clone()).or_insert(at);
        }
        for (at, folder) in index.deleted.iter().enumerate() {
            index.deleted_at.entry(folder.key.clone()).or_insert(at);
        }
        index.ways = index.ways();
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
            .map(|entry| Indexed::read(self.key(&entry.id), entry, at, times))
            .collect();
        let is_head = depth == 1 && self.heads < MOST_HEADS && holds_customers(group);
        self.heads += usize::from(is_head);
        put_in_order(&mut own);
        self.entries.append(&mut own);
        let own = start..self.entries.len();
        self.folders.push(Folder {
            id: group.id.clone().into(),
            own_name: if depth == 0 {
                SharedString::default()
            } else {
                names::name(&group.name)
            },
            parent,
            depth,
            expanded: group.is_expanded,
            holds_customers: is_head,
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

    /// The key of an entry of this vault.
    pub fn key(&self, id: &str) -> EntryKey {
        EntryKey::new(self.id.session(), id)
    }

    pub fn get(&self, key: &EntryKey) -> Option<&Indexed> {
        self.by_key.get(key).map(|at| &self.entries[*at])
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.place_of_folder(id).map(|at| &self.folders[at])
    }

    /// Where the live folder `id` stands in [`Self::folders`].
    pub fn place_of_folder(&self, id: &str) -> Option<usize> {
        self.folder_at.get(id).copied()
    }

    /// The deleted folder with this key.
    pub fn deleted_folder(&self, key: &EntryKey) -> Option<&Deleted> {
        self.deleted_at.get(key).map(|at| &self.deleted[*at])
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
            return entry.deleted_with.map(|at| self.deleted[at].name());
        }
        self.path_below(&self.folders[entry.folder], depth)
    }

    /// The names from the customer or the folder of the first level down to
    /// `folder`, without those down to `depth`.
    pub fn path_below(&self, folder: &Folder, depth: usize) -> Option<SharedString> {
        let mut names = Vec::new();
        let mut at = folder;
        while at.depth > depth && !(at.holds_customers && !names.is_empty()) {
            names.push(at.name());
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
    ///
    /// The vault itself and the folder with the customers are above
    /// everybody. What lies loose in them lies beside everything else there,
    /// and a private VPN is no more this system's than anybody else's: there
    /// is no first step to or from any of it.
    pub fn first_step(&self, entry: &Indexed) -> Option<&Indexed> {
        if entry.in_trash || !matches!(entry.kind, ListKind::Sap | ListKind::Server) {
            return None;
        }
        self.way_into(entry.folder)
    }

    /// The one remote access that leads to what is in the folder at `folder`.
    /// It is the same for every entry in there.
    fn way_into(&self, folder: usize) -> Option<&Indexed> {
        self.ways[folder].map(|at| &self.entries[at])
    }

    /// [`Self::way_into`] for every folder. The entries of each are gone
    /// through once: thousands of folders can be in one with thousands of
    /// entries.
    fn ways(&self) -> Vec<Option<usize>> {
        let own: Vec<Ways> = self.folders.iter().map(|it| self.ways_in(it)).collect();
        let above_everybody = |at: usize| {
            let folder = &self.folders[at];
            folder.depth == 0 || folder.holds_customers
        };
        let way = |(at, folder): (usize, &Folder)| {
            let ways = match own[at] {
                _ if above_everybody(at) => return None,
                Ways::None => folder
                    .parent
                    .filter(|above| !above_everybody(*above))
                    .map(|above| own[above])?,
                ways => ways,
            };
            match ways {
                Ways::Only(at) => Some(at),
                Ways::None | Ways::Several => None,
            }
        };
        self.folders.iter().enumerate().map(way).collect()
    }

    /// The remote accesses of a folder itself that are the way into a
    /// network for certain. One that is written down goes before those that
    /// are only called VPN: "VPN certificate" beside the VPN is no second
    /// way in.
    fn ways_in(&self, folder: &Folder) -> Ways {
        let ways = || {
            let own = folder.own.clone().zip(&self.entries[folder.own.clone()]);
            own.filter(|(_, entry)| entry.kind == ListKind::Remote && entry.way_in.is_some())
        };
        let surest = ways().map(|(_, entry)| entry.way_in).max().flatten();
        let mut surest = ways().filter(|(_, entry)| entry.way_in == surest);
        match (surest.next(), surest.next()) {
            (None, _) => Ways::None,
            (Some((at, _)), None) => Ways::Only(at),
            (Some(_), Some(_)) => Ways::Several,
        }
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
            .filter(|(at, _)| {
                self.way_into(*at)
                    .is_some_and(|first| first.key == remote.key)
            })
            .flat_map(|(_, folder)| &self.entries[folder.own.clone()])
            .filter(|entry| entry.kind == ListKind::Sap && !entry.in_trash)
            .collect()
    }

    /// The SAP systems of the line `entry` is in, from development to
    /// production. For one in the trash there is none.
    pub fn line_of(&self, entry: &Indexed) -> &[Indexed] {
        if entry.in_trash || entry.kind != ListKind::Sap {
            return &[];
        }
        let own = &self.entries[self.folders[entry.folder].own.clone()];
        let order = |other: &Indexed| (other.kind, other.line_at);
        let start = own.partition_point(|other| order(other) < order(entry));
        let end = own.partition_point(|other| order(other) <= order(entry));
        &own[start..end]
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

/// The ways into a network that a folder has itself, by their place in
/// [`Index::entries`].
#[derive(Clone, Copy)]
enum Ways {
    None,
    Only(usize),
    Several,
}

/// How many folders can hold customers. A file can have fifty thousand with
/// that name.
const MOST_HEADS: usize = 20;

/// Whether the folders in a folder of the first level are customers: when
/// somebody called it "Customers", in either language of the app, since a
/// vault has readers with both. This is the one place that decides what a
/// customer is, and it never guesses from the entries. A mark on a single
/// folder would be read here too; the vault has none yet.
///
/// The first [`MOST_HEADS`] of them do in a vault, and the ones after are
/// folders like any other: each has a head in the sidebar with a button of its
/// own.
fn holds_customers(group: &VaultGroup) -> bool {
    let is_called_so = whole(&group.name)
        .is_some_and(|name| matches!(&*name.trim().to_lowercase(), "customers" | "kunden"));
    is_called_so && group.groups.iter().any(|child| !child.in_recycle_bin)
}

/// The entries of one folder in the order of the list.
fn put_in_order(entries: &mut [Indexed]) {
    let sap: Vec<usize> = (0..entries.len())
        .filter(|at| entries[*at].kind == ListKind::Sap)
        .collect();
    let systems: Vec<System> = sap.iter().map(|at| entries[*at].system()).collect();
    let mut place = 0;
    for (line_at, line) in landscape::lines(&systems).into_iter().enumerate() {
        for member in line.members {
            let entry = &mut entries[sap[member]];
            entry.in_lines = place;
            entry.line_at = line_at;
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
    /// `whole` is the entry with everything in it. It says the kind, the role
    /// and yes or no. The title and the user name are cut here, and every other
    /// text comes from what is shown of it.
    pub fn read(
        key: EntryKey,
        whole: &VaultEntry,
        folder: usize,
        times: &HashMap<String, EntryTimes>,
    ) -> Self {
        let entry = &names::shown(whole);
        let kind = kinds::classify(whole, None);
        let list_kind = ListKind::of(&kind, whole);
        let mut indexed = Self {
            key,
            folder,
            kind: list_kind,
            own_title: entry_title(&whole.title).map(|title| names::name(&title)),
            user: names::some_name(&whole.username),
            hides_user: false,
            address: None,
            sid: None,
            client: None,
            role: None,
            line: None,
            production: kind.is_production(),
            target: SignInTarget::of(whole, &kind).filter(|_| kind.is_production()),
            program: None,
            way_in: None,
            icon: None,
            starred: entry.starred,
            in_trash: entry.in_recycle_bin,
            deleted_with: None,
            has_password: entry.has_password,
            has_code: entry.has_otp,
            tags: tags(whole),
            times: times.get(&entry.id).copied().unwrap_or_default(),
            in_lines: 0,
            line_at: 0,
        };
        // What is shown is read as the kind the whole entry is. Where a field
        // is not shown the title says the system or the program instead, and
        // that is a guess: it counts only while the field says the same.
        match &kind {
            EntryKind::Sap(sap) => {
                indexed.role = sap.role.map(SystemRole::from);
                if let Some(field) = user_field(whole) {
                    indexed.hides_user = names::is_secret(field);
                    indexed.user = names::some_name(&field.value).filter(|_| !indexed.hides_user);
                }
                if let EntryKind::Sap(said) = kinds::classify(entry, Some("sap")) {
                    if said.client == sap.client {
                        indexed.client = said.client.as_deref().and_then(names::some_name);
                    }
                    indexed.line = said.line.as_deref().and_then(names::some_name);
                    indexed.sid = said.sid.filter(|sid| Some(sid) == sap.sid.as_ref());
                }
            }
            EntryKind::Remote(remote) if list_kind == ListKind::Remote => {
                indexed.way_in = WayIn::of(remote, &entry.title);
                if let EntryKind::Remote(said) = kinds::classify(entry, Some("remote"))
                    && said.program == remote.program
                {
                    indexed.program = said.program.as_ref().and_then(program_name);
                }
            }
            EntryKind::Remote(_) | EntryKind::Web(_) => {}
        }
        if list_kind == ListKind::Web {
            indexed.icon = entry.favicon.image.clone();
        }
        if indexed.user.is_none() {
            indexed.address = names::address(&whole.url);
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

    /// The letter on the tile of a website. An entry without a title has
    /// none: the words that stand in for the title are not its name.
    pub fn letter(&self) -> Option<TileLetter> {
        let title = self.own_title.as_ref()?;
        (self.kind == ListKind::Web).then(|| TileLetter::of(title))?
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

/// Whether an entry with the address of a website says no more of a remote
/// access than the name of Cisco or Citrix. Both make a lot besides ways into
/// a network: "Cisco Webex" and "Citrix ShareFile" are websites.
fn only_names_a_maker(remote: &RemoteAccess, entry: &VaultEntry) -> bool {
    let says_it = |text: &str| {
        text.split(|sign: char| !sign.is_alphanumeric())
            .any(|word| {
                ["vpn", "anyconnect"]
                    .iter()
                    .any(|known| word.eq_ignore_ascii_case(known))
            })
    };
    matches!(
        remote.program,
        Some(RemoteProgram::Cisco | RemoteProgram::Citrix)
    ) && opens_as_website(entry)
        && !says_it(&entry.title)
        && !says_it(&entry.url)
        && !entry.tags.iter().any(|tag| says_it(tag))
}

/// All of them. A search looks at the first ones only, and what the menu of the
/// list leaves out it counts itself.
fn tags(entry: &VaultEntry) -> Vec<SharedString> {
    let named = entry.tags.iter().filter_map(|tag| names::some_name(tag));
    let is_star = |tag: &SharedString| tag.eq_ignore_ascii_case(FAVORITE_TAG);
    let mut tags: Vec<_> = named.filter(|tag| !is_star(tag)).collect();
    tags.sort();
    tags.dedup();
    tags
}

/// Whether the address of an entry opens as a website.
pub(super) fn opens_as_website(entry: &VaultEntry) -> bool {
    UrlKind::of(&entry.url) == UrlKind::Web
}

/// Whether an entry is a note for certain: it has one, and nothing to sign
/// in with and no field beside it.
fn is_only_a_note(entry: &VaultEntry) -> bool {
    !names::is_blank(&entry.notes)
        && !entry.has_password
        && !entry.has_otp
        && names::is_blank(&entry.username)
        && names::is_blank(&entry.url)
        && entry.custom_fields.is_empty()
}
