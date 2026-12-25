//! Folders as something to act on: one in the trash, one that is about to go
//! for good, and one that gets a name.
//!
//! A folder that was deleted is one line of the trash, and the page beside it
//! says what is in it. It is selected like an entry, by the same keys, so its
//! key is an [`EntryKey`] too: the vault gives no id twice. Every command on
//! an entry asks the page for one ([`Page::entry`](super::Page::entry)) and
//! gets none.

use gpui::SharedString;

use super::index::Index;
use super::{EntryKey, MainWindowVm, Place, SidebarItem};
use crate::app::AppState;
use crate::app::read::VaultStanding;
use crate::domain::VaultGroup;
use crate::ui::ds::components::RowParts;
use crate::{tp, tr};

/// What gets a name in the sidebar, in the place where it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Naming {
    /// A folder that is not there yet. It is made once it has a name.
    New {
        /// The folder it comes into, or `None` for the vault itself.
        inside: Option<SharedString>,
    },
    /// This folder gets another name.
    Folder(SharedString),
}

/// Where an entry can be taken with the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goal {
    /// A folder by its id, or the vault itself by that of its first one.
    Folder(SharedString),
    Trash,
}

/// What is in a folder, at any depth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    pub entries: usize,
    pub folders: usize,
}

impl Holds {
    fn of(group: &VaultGroup) -> Self {
        group.groups.iter().map(Self::of).fold(
            Self {
                entries: group.entries.len(),
                folders: group.groups.len(),
            },
            |sum, below| Self {
                entries: sum.entries + below.entries,
                folders: sum.folders + below.folders,
            },
        )
    }

    /// "12 entries, 3 folders", or that it is empty.
    pub fn words(self) -> SharedString {
        let entries = (self.entries > 0).then(|| tp!("main.folder.entries", self.entries));
        let folders = (self.folders > 0).then(|| tp!("main.folder.folders", self.folders));
        match (entries, folders) {
            (Some(entries), Some(folders)) => format!("{entries}, {folders}").into(),
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => tr!("main.folder.empty"),
        }
    }
}

/// What goes when somebody says yes to deleting for good, as the vault had it
/// when they were asked. When it has another name, is somewhere else, or
/// holds something else by then, they have not said yes to that.
///
/// No `Debug`, since the name is somebody's own.
#[derive(Clone, PartialEq, Eq)]
pub struct ToDelete {
    key: EntryKey,
    name: SharedString,
    /// The folder it is in, or `None` in the trash.
    inside: Option<SharedString>,
    /// The ids of all that is in a folder, sorted.
    holds: Vec<String>,
}

impl ToDelete {
    pub fn key(&self) -> &EntryKey {
        &self.key
    }

    pub fn in_trash(&self) -> bool {
        self.inside.is_none()
    }
}

fn all_ids(group: &VaultGroup, ids: &mut Vec<String>) {
    ids.extend(group.entries.iter().map(|entry| entry.id.clone()));
    for folder in &group.groups {
        ids.push(folder.id.clone());
        all_ids(folder, ids);
    }
}

/// A folder somebody deleted. The folders in it came along, and come back
/// with it.
#[derive(Clone)]
pub(super) struct Deleted {
    pub key: EntryKey,
    pub own_name: SharedString,
    pub holds: Holds,
}

impl Deleted {
    pub fn of(key: EntryKey, group: &VaultGroup) -> Self {
        Self {
            key,
            own_name: super::names::name(&group.name),
            holds: Holds::of(group),
        }
    }

    pub fn name(&self) -> SharedString {
        shown_name(&self.own_name)
    }
}

/// What the window calls a folder that has this name in the vault.
pub fn folder_name(name: &str) -> SharedString {
    shown_name(&super::names::name(name))
}

/// The name, or the words for a folder without one that can be read.
pub(super) fn shown_name(own_name: &SharedString) -> SharedString {
    if own_name.is_empty() {
        tr!("main.place.unnamed_folder")
    } else {
        own_name.clone()
    }
}

/// A deleted folder in the list of the trash.
#[derive(Clone, PartialEq)]
pub struct FolderRow {
    pub key: EntryKey,
    pub name: SharedString,
    pub holds: Holds,
}

impl FolderRow {
    /// What VoiceOver reads: what it is, its name, and the vault.
    pub fn parts(&self, vault: &SharedString) -> RowParts {
        RowParts::new(tr!("main.folder.deleted"), self.name.clone()).vault(vault.clone())
    }

    pub(super) fn of(folder: &Deleted) -> Self {
        Self {
            key: folder.key.clone(),
            name: folder.name(),
            holds: folder.holds,
        }
    }
}

/// The page of a folder: one in the trash, or one that somebody deletes in a
/// vault without a trash and is asked about.
#[derive(Clone, PartialEq)]
pub struct FolderPage {
    pub key: EntryKey,
    pub name: SharedString,
    pub holds: Holds,
    pub in_trash: bool,
    /// The vault it is in, as the page of an entry says it.
    pub vault: SharedString,
}

impl FolderPage {
    /// "Deleted folder", or that it is one.
    pub fn what(&self) -> SharedString {
        if self.in_trash {
            tr!("main.folder.deleted")
        } else {
            tr!("main.folder.word")
        }
    }

    /// The question whether to delete it for good. What is in the folder goes
    /// with it, and the page says how much that is.
    pub fn question(&self) -> SharedString {
        let asks = if self.holds == Holds::default() {
            tr!("main.folder.delete_forever", folder = self.name)
        } else {
            tr!("main.folder.delete_with_all", folder = self.name)
        };
        if self.in_trash {
            asks
        } else {
            format!("{} {asks}", tr!("main.action.trash_is_off")).into()
        }
    }
}

impl MainWindowVm {
    /// Where an entry goes that is dropped on this row, if it takes one. The
    /// row of the shown vault stands for the vault without a folder.
    pub fn goal_of(&self, item: &SidebarItem) -> Option<Goal> {
        match item {
            SidebarItem::Place(Place::Group(id)) => Some(Goal::Folder(id.clone().into())),
            SidebarItem::Place(Place::Trash) => Some(Goal::Trash),
            SidebarItem::Vault {
                standing: VaultStanding::Shown,
                ..
            } => self.top_folder().map(Goal::Folder),
            _ => None,
        }
    }

    /// Whether the entry can go there: it is not in the trash and not there
    /// already.
    pub fn goes_to(&self, key: &EntryKey, goal: &Goal) -> bool {
        let Some(index) = &self.index else {
            return false;
        };
        let Some(from) = self.folder_of(key) else {
            return false;
        };
        match goal {
            Goal::Folder(to) => from != *to && index.folder(to).is_some(),
            Goal::Trash => !self.trash_is_off(),
        }
    }

    /// The key of something in the open vault with this id.
    pub fn key_of(&self, id: &str) -> Option<EntryKey> {
        let index = self.index.as_ref()?;
        let key = index.key(id);
        index.get(&key).is_some().then_some(key)
    }

    /// What goes when `key` is deleted for good now: something in the trash,
    /// or anything in a vault without one.
    pub fn to_delete(&self, state: &AppState, key: &EntryKey) -> Option<ToDelete> {
        let index = self.index.as_ref()?;
        let vault = state.open_vault().filter(|vault| vault.id() == index.id)?;
        let mut holds = Vec::new();
        let (name, inside) = if let Some(entry) = index.get(key) {
            (entry.title(), self.folder_of(key))
        } else {
            all_ids(vault.snapshot().find_group(key.as_str())?, &mut holds);
            holds.sort_unstable();
            match index.deleted_folder(key) {
                Some(folder) => (folder.name(), None),
                None => {
                    let folder = &index.folders[index.at_key(key)?];
                    let parent = &index.folders[folder.parent?];
                    (folder.name(), Some(parent.id.clone()))
                }
            }
        };
        (inside.is_none() || index.trash_is_off).then(|| ToDelete {
            key: key.clone(),
            name,
            inside,
            holds,
        })
    }

    /// Unfolds a folder for as long as something is carried over it. The
    /// vault is not told.
    pub fn unfold_for_a_drag(&mut self, folder: SharedString) {
        self.unfolded_for_a_drag.push(folder);
    }

    /// The drag is over. Says whether that folds anything.
    pub fn fold_back(&mut self) -> bool {
        !std::mem::take(&mut self.unfolded_for_a_drag).is_empty()
    }
}

impl Index {
    /// The page of the folder with this key, if it has one. One that is not
    /// in the trash has it only to ask whether to delete it for good, in a
    /// vault without a trash.
    pub fn folder_page(&self, key: &EntryKey, vault: SharedString) -> Option<FolderPage> {
        if let Some(deleted) = self.deleted_folder(key) {
            return Some(FolderPage {
                key: key.clone(),
                name: deleted.name(),
                holds: deleted.holds,
                in_trash: true,
                vault,
            });
        }
        let at = self.at_key(key).filter(|_| self.trash_is_off)?;
        let folder = &self.folders[at];
        Some(FolderPage {
            key: key.clone(),
            name: folder.name(),
            holds: Holds {
                entries: folder.all.len(),
                folders: folder.end - at - 1,
            },
            in_trash: false,
            vault,
        })
    }

    /// Where the live folder with this key stands. The vault itself is none.
    fn at_key(&self, key: &EntryKey) -> Option<usize> {
        let at = self.place_of_folder(key.as_str())?;
        let folder = &self.folders[at];
        (folder.depth > 0 && self.key(&folder.id) == *key).then_some(at)
    }

    /// Whether what `key` is about is in the trash. `None` when it is gone, and
    /// for a folder that has no page.
    pub fn is_in_trash(&self, key: &EntryKey) -> Option<bool> {
        if let Some(entry) = self.get(key) {
            return Some(entry.in_trash);
        }
        if self.deleted_folder(key).is_some() {
            return Some(true);
        }
        self.at_key(key)
            .filter(|_| self.trash_is_off)
            .map(|_| false)
    }

    /// The folders somebody has to unfold to see what is in the live folder
    /// `id`. The one with the customers never hides them.
    pub fn folded_on_the_way(&self, id: &str) -> Vec<SharedString> {
        self.way_to(id)
            .into_iter()
            .map(|at| &self.folders[at])
            .filter(|folder| !folder.expanded && !folder.holds_customers)
            .map(|folder| folder.id.clone())
            .collect()
    }

    /// The live folder `id` and those around it, from the outside in, without
    /// the vault itself.
    pub fn way_to(&self, id: &str) -> Vec<usize> {
        let mut way = Vec::new();
        let mut at = self.place_of_folder(id);
        while let Some(here) = at.filter(|at| self.folders[*at].depth > 0) {
            way.push(here);
            at = self.folders[here].parent;
        }
        way.reverse();
        way
    }
}

impl std::fmt::Debug for FolderRow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FolderRow")
            .field("key", &self.key)
            .field("holds", &self.holds)
            .finish()
    }
}

impl std::fmt::Debug for FolderPage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FolderPage")
            .field("key", &self.key)
            .field("holds", &self.holds)
            .field("in_trash", &self.in_trash)
            .finish()
    }
}
