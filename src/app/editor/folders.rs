//! The folders an entry can be put into, for the list behind the place word.

use crate::app::search::match_groups;
use crate::domain::VaultSnapshot;
use crate::tr;

#[cfg(test)]
mod tests;

/// Up to this many are read faster than searched.
const PLAIN_LIST: usize = 8;

/// The folders of one vault. The Trash is not among them, nor is what is in
/// it.
pub struct FolderList {
    /// Stands for "no folder": the id of the vault's top.
    pub top: String,
    /// In the order of the tree, or the best result first.
    pub folders: Vec<Folder>,
    /// The vault has so many that they are shown as a tree with a search line,
    /// and not as a plain list. A search doesn't change this.
    pub is_tree: bool,
}

/// It has no `Debug`: the names are the person's own text.
pub struct Folder {
    pub id: String,
    pub name: String,
    /// How far in it is in the tree, from 0.
    pub depth: usize,
    /// The folders it is in, the outermost first, as in "North, Portals".
    /// Behind a result it tells two folders of the same name apart. Empty for
    /// one at the top.
    pub inside: String,
}

impl FolderList {
    /// All folders for an empty `query`. Otherwise those whose name, together
    /// with the names of the folders they are in, has every word of it.
    pub(in crate::app) fn of(snapshot: &VaultSnapshot, query: &str) -> Self {
        let root = &snapshot.root;
        let trash = snapshot.recycle_bin_id.as_deref();
        let folders = |query: &str| {
            let found = match_groups(root, trash, query).into_iter();
            let folders = found.filter(|found| found.group.id != root.id);
            let folder = folders.map(|found| Folder {
                id: found.group.id.clone(),
                name: found.group.name.clone(),
                depth: found.depth.saturating_sub(1),
                inside: found.parents.join(", "),
            });
            folder.collect::<Vec<_>>()
        };
        Self {
            top: root.id.clone(),
            folders: folders(query),
            is_tree: folders("").len() > PLAIN_LIST,
        }
    }
}

/// After an edit was given up and the entry could not go back where it was.
pub(in crate::app) fn folder_is_gone(snapshot: &VaultSnapshot, stays_in: &str) -> String {
    let folder = snapshot.find_group(stays_in);
    match folder.filter(|folder| folder.id != snapshot.root.id) {
        Some(folder) => tr!("editor.discard.folder_gone", folder = folder.name).to_string(),
        None => tr!("editor.discard.folder_gone_no_folder").to_string(),
    }
}
