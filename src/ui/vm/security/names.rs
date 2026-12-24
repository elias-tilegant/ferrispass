//! What a vault or an entry is called where another one reads the same.
//!
//! The pages "Security" and "When someone leaves" can name entries of several
//! vaults in one list and in one sentence. Two vaults with one name get their
//! folder, as in the sidebar, and two entries with one title get the folder
//! they are in, as in a search.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::SharedString;

use crate::app::{AppState, OpenVaultId, VaultHealth};
use crate::domain::{VaultEntry, whole};
use crate::keepass::repository::UNTITLED;
use crate::tr;
use crate::ui::vm::lock::shown_name;
use crate::ui::vm::panel::{NAME_MAX, display_untrusted};
use crate::ui::vm::readable::{entry_title_in_words, looks_like, readable_up_to};

/// The vaults FerrisPass knows, to tell one from the others.
#[derive(Default)]
pub(in crate::ui::vm) struct VaultNames(Vec<PathBuf>);

impl VaultNames {
    pub fn of(state: &AppState) -> Self {
        let known = state.known_vaults().into_iter();
        Self(known.map(|vault| vault.path).collect())
    }

    /// As the sidebar and the lock screen call it.
    pub fn name(&self, path: &Path) -> SharedString {
        shown_name(path, self.0.iter().map(PathBuf::as_path))
    }
}

/// The folders an entry is in, from the customer down: "Nordhafen AG, SAP".
/// `None` for one that is in no folder. The list of a place says the same,
/// from its own index, which only the vault on screen has.
pub(in crate::ui::vm) fn folder(entry: &VaultEntry) -> Option<SharedString> {
    let holds_customers = |name: &str| {
        whole(name)
            .is_some_and(|name| matches!(&*name.trim().to_lowercase(), "customers" | "kunden"))
    };
    let folders = match &entry.group_path[..] {
        [first, rest @ ..] if !rest.is_empty() && holds_customers(first) => rest,
        all => all,
    };
    let names = folders.iter().map(|folder| {
        readable_up_to(NAME_MAX, folder).unwrap_or_else(|| tr!("main.place.unnamed_folder"))
    });
    let names: Vec<SharedString> = names.collect();
    (!names.is_empty()).then(|| names.join(", ").into())
}

/// What a title needs beside it, so that no other entry reads the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui::vm) struct Needs {
    pub folder: bool,
    pub vault: bool,
}

/// What titles that read the same have in common ([`looks_like`]). Every title
/// of a vault comes by here, and most are shown as they are.
pub(super) fn reads_as(title: &str) -> String {
    let is_shown_as_it_is = |plain: &&str| {
        (1..=NAME_MAX).contains(&plain.len())
            && plain.bytes().all(|byte| matches!(byte, b' '..=b'~'))
    };
    let plain = whole(title).filter(|title| *title != UNTITLED);
    match plain.map(str::trim_ascii).filter(is_shown_as_it_is) {
        Some(plain) => plain.to_ascii_lowercase(),
        None => looks_like(&shown_title(title)),
    }
}

/// The entries among `all` whose title another one has as well, by their
/// number.
pub(in crate::ui::vm) fn alike<'a>(
    all: impl Iterator<Item = (OpenVaultId, &'a VaultEntry)>,
) -> HashMap<usize, Needs> {
    let all: Vec<_> = all.collect();
    // The first one of each title. Only the others need a list.
    let mut firsts: HashMap<String, usize> = HashMap::with_capacity(all.len());
    let mut by_first: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, (_, entry)) in all.iter().enumerate() {
        let first = *firsts.entry(reads_as(&entry.title)).or_insert(at);
        if first != at {
            by_first
                .entry(first)
                .or_insert_with(|| vec![first])
                .push(at);
        }
    }
    let mut found = HashMap::new();
    for same in by_first.into_values() {
        // Under each folder the vaults that have one that looks like it.
        let mut folders: HashMap<Option<String>, HashSet<OpenVaultId>> = HashMap::new();
        let folder = |entry| folder(entry).map(|name| looks_like(&name));
        let placed: Vec<_> = same
            .iter()
            .map(|at| (*at, all[*at].0, folder(all[*at].1)))
            .collect();
        for (_, vault, folder) in &placed {
            folders.entry(folder.clone()).or_default().insert(*vault);
        }
        for (at, _, folder) in placed {
            let needs = Needs {
                folder: folders.len() > 1,
                vault: folders[&folder].len() > 1,
            };
            found.insert(at, needs);
        }
    }
    found
}

/// What the sentences of a page call the vaults and entries it looked at.
#[derive(Default)]
pub(super) struct Names {
    vaults: VaultNames,
    alike: HashMap<usize, Needs>,
    /// What was asked for already. A list has thousands of rows and few vaults
    /// and folders.
    said_vaults: RefCell<HashMap<PathBuf, SharedString>>,
    said_folders: RefCell<HashMap<usize, SaidFolder>>,
}

/// The names of the folders an entry is in, and how they are said. All entries
/// of a folder share the list of the names, so it is found by where that list
/// is. To compare the names would go through a long one for every entry. The
/// list is kept, so that no other one can come to its place.
type SaidFolder = (Arc<[Arc<str>]>, Option<SharedString>);

impl Names {
    /// `entries` is how many of them `health` has.
    pub fn of(state: &AppState, health: &VaultHealth<'_>, entries: usize) -> Self {
        let all = (0..entries).map(|at| (health.vault_of(at).id, health.entry(at)));
        Self {
            vaults: VaultNames::of(state),
            alike: alike(all),
            ..Self::default()
        }
    }

    pub fn vault(&self, path: &Path) -> SharedString {
        let mut said = self.said_vaults.borrow_mut();
        if let Some(name) = said.get(path) {
            return name.clone();
        }
        let name = self.vaults.name(path);
        said.insert(path.to_path_buf(), name.clone());
        name
    }

    /// [`folder`]
    pub fn folder(&self, entry: &VaultEntry) -> Option<SharedString> {
        let mut said = self.said_folders.borrow_mut();
        let place = entry.group_path.as_ptr().addr();
        let (_, folder) = said
            .entry(place)
            .or_insert_with(|| (Arc::clone(&entry.group_path), folder(entry)));
        folder.clone()
    }

    /// Whether the row of an entry has to say its folder.
    pub fn needs_folder(&self, at: usize) -> bool {
        self.alike.get(&at).is_some_and(|needs| needs.folder)
    }

    /// The title, with the folder or the vault where it takes them.
    pub fn entry(&self, health: &VaultHealth<'_>, at: usize) -> SharedString {
        let title = title(health, at);
        let needs = self.alike.get(&at).copied().unwrap_or_default();
        let folder = needs.folder.then(|| self.folder(health.entry(at)));
        let vault = needs.vault.then(|| self.vault(health.vault_of(at).path));
        let place: Vec<SharedString> = folder.flatten().into_iter().chain(vault).collect();
        if place.is_empty() {
            return title;
        }
        tr!("security.entry_in", entry = title, place = place.join(", "))
    }
}

pub(super) fn title(health: &VaultHealth<'_>, at: usize) -> SharedString {
    shown_title(&health.entry(at).title)
}

/// The title of an entry as both pages show it, or the words for one without.
pub(in crate::ui::vm) fn shown_title(title: &str) -> SharedString {
    display_untrusted(&entry_title_in_words(title))
}

/// The user of an entry as both pages show it.
pub(in crate::ui::vm) fn shown_user(entry: &VaultEntry) -> Option<SharedString> {
    readable_up_to(NAME_MAX, &entry.username)
}

/// The second line of a row whose title another entry has too: the folder
/// first, as under a search.
pub(in crate::ui::vm) fn under_the_title(
    folder: Option<&SharedString>,
    line: Option<&SharedString>,
) -> Option<SharedString> {
    let parts: Vec<SharedString> = folder.into_iter().chain(line).cloned().collect();
    (!parts.is_empty()).then(|| parts.join(" · ").into())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn in_folders(names: &[&str]) -> VaultEntry {
        VaultEntry {
            group_path: names.iter().map(|name| Arc::from(*name)).collect(),
            ..VaultEntry::default()
        }
    }

    #[test]
    fn a_folder_is_named_without_the_one_that_holds_all_customers() {
        let spaces = " ".repeat(20_000);
        for (names, said) in [
            (&["Kunden", "Nordhafen AG", "SAP"][..], "Nordhafen AG, SAP"),
            (&[" CUSTOMERS ", "Nordhafen AG"], "Nordhafen AG"),
            (&["Kunden"], "Kunden"),
            (&["\u{202e}", "SAP"], "Untitled folder, SAP"),
            // Behind the blanks there may be more.
            (&["SAP", &spaces], "SAP, \u{2026}"),
        ] {
            let said_so = folder(&in_folders(names)).expect("a folder");
            assert_eq!(
                said_so.split_whitespace().collect::<Vec<_>>().join(" "),
                said
            );
        }
        assert_eq!(folder(&in_folders(&[])), None);
    }

    /// Both pages ask for the folder of every entry that has a title another
    /// one has too. How long it takes here says nothing, only that two hundred
    /// times the name takes no longer.
    #[test]
    fn a_folder_costs_the_same_however_long_its_name_is() {
        let best_of_ten = |letters: usize| {
            let name = "\u{c4}b ".repeat(letters);
            let entry = in_folders(&[&name, &name]);
            let names = Names::default();
            let ask = || {
                let start = Instant::now();
                for _ in 0..20 {
                    folder(&entry);
                    names.folder(&entry);
                }
                start.elapsed()
            };
            (0..10).map(|_| ask()).min().expect("ten rounds")
        };
        let (long, longer) = (best_of_ten(10_000), best_of_ten(2_000_000));
        assert!(longer < 4 * long, "{longer:?} instead of {long:?}");
    }
}
