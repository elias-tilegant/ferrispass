//! The vaults to choose from in the switcher (Command+O), and which of them
//! Return takes.
//!
//! - The list is that of the sidebar: every vault FerrisPass knows, by name,
//!   with the same names. Below it stand the ways to one it does not know.
//! - The mark begins on the vault somebody most likely wants: another one that
//!   is unlocked, else one that is locked. The vault that is shown already is
//!   never it.
//! - What is typed is looked for in the name and in the folder of a vault. A
//!   name that fits comes before a folder that does.

use std::path::{Path, PathBuf};

use gpui::SharedString;

use crate::app::read::{KnownVault, VaultStanding};
use crate::ui::vm::main::vaults_by_name;
use crate::ui::vm::panel::display_untrusted;

/// A place the mark can stand on, and what Return does there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Vault(PathBuf),
    /// Makes one, in the window for it.
    NewVault,
    /// Chooses the file of a vault on this Mac.
    OpenFile,
    /// Joins one that somebody shares, in the same window.
    SharePoint,
}

/// The ways to a vault that is not in the list.
pub const WAYS: [Stop; 3] = [Stop::NewVault, Stop::OpenFile, Stop::SharePoint];

pub struct Row {
    pub path: PathBuf,
    pub name: SharedString,
    /// Where its file is.
    pub folder: SharedString,
    pub standing: VaultStanding,
    /// Others get to it as well.
    pub shared: bool,
}

pub struct Switcher {
    pub rows: Vec<Row>,
    ways: &'static [Stop],
    /// Where the mark begins.
    first: Stop,
}

impl Switcher {
    /// `ways` are those of [`WAYS`] there are here, one at least. `home` is
    /// the home folder, which a path shows as `~`.
    pub fn new(
        vaults: &[KnownVault],
        ways: &'static [Stop],
        query: &str,
        home: Option<&Path>,
    ) -> Self {
        let query = query.trim().to_lowercase();
        let fits = |text: &str| text.to_lowercase().contains(&query);
        let mut rows: Vec<Row> = vaults_by_name(vaults)
            .into_iter()
            .map(|(vault, name)| Row {
                path: vault.path.clone(),
                name,
                folder: folder(&vault.path, home),
                standing: vault.standing,
                shared: vault.shared,
            })
            .filter(|row| fits(&row.name) || fits(&row.folder))
            .collect();
        rows.sort_by_key(|row| !fits(&row.name));
        let first = if query.is_empty() {
            let stands = |standing| rows.iter().find(|row| row.standing == standing);
            stands(VaultStanding::Unlocked).or_else(|| stands(VaultStanding::Locked))
        } else {
            rows.first()
        };
        Self {
            first: first.map_or(ways[0].clone(), |row| Stop::Vault(row.path.clone())),
            rows,
            ways,
        }
    }

    /// Where the mark stands: where somebody has put it, as long as that is
    /// still there.
    pub fn marked(&self, put: Option<&Stop>) -> Stop {
        put.filter(|put| self.stops().any(|stop| stop == **put))
            .unwrap_or(&self.first)
            .clone()
    }

    /// The next stop from `at`. It ends at both ends.
    pub fn step(&self, at: &Stop, delta: isize) -> Stop {
        let stops: Vec<Stop> = self.stops().collect();
        let now = stops.iter().position(|stop| stop == at).unwrap_or(0);
        let next = now.saturating_add_signed(delta).min(stops.len() - 1);
        stops[next].clone()
    }

    fn stops(&self) -> impl Iterator<Item = Stop> + '_ {
        let vaults = self.rows.iter().map(|row| Stop::Vault(row.path.clone()));
        vaults.chain(self.ways.iter().cloned())
    }
}

/// The folder a vault's file is in. Its path is a text from the disk.
fn folder(path: &Path, home: Option<&Path>) -> SharedString {
    let Some(folder) = path.parent() else {
        return SharedString::default();
    };
    let shown = match home.and_then(|home| folder.strip_prefix(home).ok()) {
        Some(inside) if inside.as_os_str().is_empty() => "~".to_string(),
        Some(inside) => format!("~/{}", inside.display()),
        None => folder.display().to_string(),
    };
    // Each folder on its own, so that a long path is not cut like a name.
    let parts: Vec<String> = shown
        .split('/')
        .map(|part| display_untrusted(part).to_string())
        .collect();
    parts.join("/").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(vaults: &[(&str, VaultStanding)]) -> Vec<KnownVault> {
        vaults
            .iter()
            .map(|(path, standing)| KnownVault {
                path: PathBuf::from(path),
                standing: *standing,
                signed_out: false,
                decides: false,
                shared: false,
            })
            .collect()
    }

    fn names(switcher: &Switcher) -> Vec<&str> {
        switcher.rows.iter().map(|row| &*row.name).collect()
    }

    const VAULTS: [(&str, VaultStanding); 4] = [
        ("/Users/nora/Team/Work.kdbx", VaultStanding::Shown),
        ("/Users/nora/Personal.kdbx", VaultStanding::Unlocked),
        ("/Users/nora/Old/Archive.kdbx", VaultStanding::Locked),
        ("/Volumes/Share/Family.kdbx", VaultStanding::Locked),
    ];

    /// Command+O and Return go to the other vault that is unlocked, and back
    /// again: with two of them that is one key each way.
    #[test]
    fn the_mark_begins_on_another_vault() {
        let first = |vaults: &[(&str, VaultStanding)]| {
            Switcher::new(&known(vaults), &WAYS, "", None).marked(None)
        };
        let vault = |path: &str| Stop::Vault(path.into());
        assert_eq!(first(&VAULTS), vault("/Users/nora/Personal.kdbx"));
        let locked = [VAULTS[0], VAULTS[2], VAULTS[3]];
        assert_eq!(first(&locked), vault("/Users/nora/Old/Archive.kdbx"));
        assert_eq!(first(&VAULTS[..1]), Stop::NewVault, "it is shown already");
        assert_eq!(first(&[]), Stop::NewVault);
    }

    #[test]
    fn a_search_looks_at_the_name_first_and_then_at_the_folder() {
        let vaults = known(&[
            ("/Users/nora/Archive/Family.kdbx", VaultStanding::Locked),
            ("/Users/nora/Old/Work archive.kdbx", VaultStanding::Locked),
            ("/Users/nora/Personal.kdbx", VaultStanding::Unlocked),
        ]);
        let found = Switcher::new(&vaults, &WAYS, " ARCHIVE ", None);
        assert_eq!(names(&found), ["Work archive", "Family"]);
        let first = Stop::Vault("/Users/nora/Old/Work archive.kdbx".into());
        assert_eq!(found.marked(None), first);
        let nothing = Switcher::new(&vaults, &WAYS, "xyz", None);
        assert!(nothing.rows.is_empty());
        assert_eq!(nothing.marked(None), Stop::NewVault, "the ways stay");
    }

    #[test]
    fn the_mark_stops_at_both_ends_and_stays_while_its_vault_is_there() {
        let switcher = Switcher::new(&known(&VAULTS), &WAYS, "", None);
        let first = Stop::Vault(switcher.rows[0].path.clone());
        assert_eq!(switcher.step(&first, -1), first);
        assert_eq!(switcher.step(&Stop::NewVault, 1), Stop::OpenFile);
        assert_eq!(switcher.step(&Stop::OpenFile, 1), Stop::SharePoint);
        assert_eq!(switcher.step(&Stop::SharePoint, 1), Stop::SharePoint);
        let last = Stop::Vault(switcher.rows[3].path.clone());
        assert_eq!(switcher.step(&Stop::NewVault, -1), last);

        assert_eq!(switcher.marked(Some(&last)), last);
        let fewer = Switcher::new(&known(&VAULTS[..2]), &WAYS, "", None);
        let gone = Stop::Vault(VAULTS[2].0.into());
        assert_eq!(fewer.marked(Some(&gone)), fewer.marked(None));
    }

    /// The home folder is `~`, and a sign that turns the writing direction
    /// does not get onto the screen.
    #[test]
    fn a_folder_is_shown_as_a_person_would_write_it() {
        let home = Some(Path::new("/Users/nora"));
        let of = |path: &str| folder(Path::new(path), home).to_string();
        assert_eq!(of("/Users/nora/Personal.kdbx"), "~");
        assert_eq!(of("/Users/nora/Team/Work.kdbx"), "~/Team");
        assert_eq!(of("/Users/noras/Work.kdbx"), "/Users/noras");
        assert_eq!(of("/Volumes/Sh\u{202e}are/Work.kdbx"), "/Volumes/Share");
    }
}
