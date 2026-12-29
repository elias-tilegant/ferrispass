//! The folders an entry can be put into, for the list behind the place word.

use crate::app::search::{match_groups, start_of};
use crate::domain::{VaultGroup, VaultSnapshot, can_be_read};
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
    /// one at the top. More than fits into a line is left out.
    pub inside: String,
}

/// The names of folders, one behind the other. Every folder of a vault has such
/// a line, and folders with long names can be in each other a hundred deep.
fn in_a_line(names: &[&str]) -> String {
    const MOST: usize = 1_000;
    let mut line = String::new();
    for (at, name) in names.iter().enumerate() {
        let between = if at == 0 { "" } else { ", " };
        let room = MOST.saturating_sub(line.len() + between.len());
        // A line that was cut keeps the room of the whole one.
        let fits = name.floor_char_boundary(room);
        let is_whole = room > 0 && fits == name.len();
        if is_whole || fits > 0 {
            line.push_str(between);
            line.push_str(&name[..fits]);
        }
        if !is_whole {
            line.push('\u{2026}');
            break;
        }
    }
    line
}

/// Whether there are more folders in `top` than are read faster than searched.
/// This is asked for every letter of a search, so it stops at the first one
/// too many.
fn are_many(top: &VaultGroup, trash: Option<&str>) -> bool {
    let mut left = vec![top];
    let mut found = 0;
    while let Some(group) = left.pop() {
        if trash == Some(&group.id) {
            continue;
        }
        // The first one is the top, which is no folder.
        found += 1;
        if found > PLAIN_LIST + 1 {
            return true;
        }
        left.extend(&group.groups);
    }
    false
}

/// What a folder is called where its name is one of several, or in a sentence.
fn in_words<'a>(name: &'a str, unnamed: &'a str) -> &'a str {
    if can_be_read(start_of(name)) {
        name
    } else {
        unnamed
    }
}

impl FolderList {
    /// All folders for an empty `query`. Otherwise those whose name, together
    /// with the names of the folders they are in, has every word of it.
    pub(in crate::app) fn of(snapshot: &VaultSnapshot, query: &str) -> Self {
        let root = &snapshot.root;
        let trash = snapshot.recycle_bin_id.as_deref();
        let found = match_groups(root, trash, query).into_iter();
        let folders = found.filter(|found| found.group.id != root.id);
        let unnamed = tr!("main.place.unnamed_folder");
        let folder = folders.map(|found| Folder {
            id: found.group.id.clone(),
            name: start_of(&found.group.name).to_string(),
            depth: found.depth.saturating_sub(1),
            inside: {
                let parents = found.parents().into_iter();
                let names: Vec<_> = parents.map(|name| in_words(name, &unnamed)).collect();
                in_a_line(&names)
            },
        });
        Self {
            top: root.id.clone(),
            folders: folder.collect(),
            is_tree: are_many(root, trash),
        }
    }
}

/// After an edit was given up and the entry could not go back where it was.
pub(in crate::app) fn folder_is_gone(snapshot: &VaultSnapshot, stays_in: &str) -> String {
    let folder = snapshot.find_group(stays_in);
    match folder.filter(|folder| folder.id != snapshot.root.id) {
        Some(folder) => {
            let unnamed = tr!("main.place.unnamed_folder");
            let name = in_words(&folder.name, &unnamed);
            tr!("editor.discard.folder_gone", folder = name).to_string()
        }
        None => tr!("editor.discard.folder_gone_no_folder").to_string(),
    }
}
