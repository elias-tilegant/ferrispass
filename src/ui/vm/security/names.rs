//! What a vault or an entry is called where another one reads the same.
//!
//! The pages "Security" and "When someone leaves" can name entries of several
//! vaults in one list and in one sentence. Two vaults with one name get their
//! folder, as in the sidebar, and two entries with one title get the folder
//! they are in, as in a search.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::SharedString;

use crate::app::{AppState, OpenVaultId, VaultHealth};
use crate::domain::VaultEntry;
use crate::tr;
use crate::ui::vm::lock::shown_name;
use crate::ui::vm::panel::display_untrusted;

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
    let holds_customers = |name: &str| matches!(name, "customers" | "kunden");
    let folders = match &entry.group_path[..] {
        [first, rest @ ..] if !rest.is_empty() && holds_customers(&first.trim().to_lowercase()) => {
            rest
        }
        all => all,
    };
    let names = folders.iter().map(|folder| {
        let name = display_untrusted(folder.trim());
        if name.is_empty() {
            tr!("main.place.unnamed_folder")
        } else {
            name
        }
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

/// The entries among `all` whose title another one has as well, by their
/// number. Large and small letters make no difference to somebody who reads
/// in a hurry.
pub(in crate::ui::vm) fn alike<'a>(
    all: impl Iterator<Item = (OpenVaultId, &'a VaultEntry)>,
) -> HashMap<usize, Needs> {
    let mut by_title: HashMap<String, Vec<(usize, OpenVaultId, &VaultEntry)>> = HashMap::new();
    for (at, (vault, entry)) in all.enumerate() {
        let title = display_untrusted(&entry.title).to_lowercase();
        by_title.entry(title).or_default().push((at, vault, entry));
    }
    let mut found = HashMap::new();
    for same in by_title.into_values().filter(|same| same.len() > 1) {
        // Under each folder the vaults that have one of that name.
        let mut folders: HashMap<Option<SharedString>, HashSet<OpenVaultId>> = HashMap::new();
        let placed: Vec<_> = same
            .iter()
            .map(|(at, vault, entry)| (*at, *vault, folder(entry)))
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
}

impl Names {
    /// `entries` is how many of them `health` has.
    pub fn of(state: &AppState, health: &VaultHealth<'_>, entries: usize) -> Self {
        let all = (0..entries).map(|at| (health.vault_of(at).id, health.entry(at)));
        Self {
            vaults: VaultNames::of(state),
            alike: alike(all),
        }
    }

    pub fn vault(&self, path: &Path) -> SharedString {
        self.vaults.name(path)
    }

    /// Whether the row of an entry has to say its folder.
    pub fn needs_folder(&self, at: usize) -> bool {
        self.alike.get(&at).is_some_and(|needs| needs.folder)
    }

    /// The title, with the folder or the vault where it takes them.
    pub fn entry(&self, health: &VaultHealth<'_>, at: usize) -> SharedString {
        let title = title(health, at);
        let needs = self.alike.get(&at).copied().unwrap_or_default();
        let folder = folder(health.entry(at)).filter(|_| needs.folder);
        let vault = needs.vault.then(|| self.vault(health.vault_of(at).path));
        let place: Vec<SharedString> = folder.into_iter().chain(vault).collect();
        if place.is_empty() {
            return title;
        }
        tr!("security.entry_in", entry = title, place = place.join(", "))
    }
}

/// The title as the app shows names.
pub(super) fn title(health: &VaultHealth<'_>, at: usize) -> SharedString {
    display_untrusted(&health.entry(at).title)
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
