//! The other vaults a search can go on in.
//!
//! Quick Access searches the vault that the main window shows. When it finds
//! nothing there, the page in the place of the list has a row for each other
//! vault that is unlocked. The row shows that vault with the same search, here
//! and in the main window, as the vault menu does.
//!
//! The rows stand by name, as vaults do in every list, and no switch changes
//! that. The row that Return takes is the first one this search has not been
//! in, so pressing Return again goes through all of them.

use std::path::{Path, PathBuf};

use gpui::SharedString;

use crate::tr;
use crate::ui::ds::components::GivesWay;
use crate::ui::vm::lock::shown_name;
use crate::ui::vm::main::sort_by_name;

/// The most rows. With more of them, what else there is to do on the page
/// would not be in view.
pub const MOST: usize = 5;

/// A vault that is unlocked and not the one that is searched. No `Debug`: the
/// name is somebody's.
#[derive(Clone, PartialEq)]
pub struct OtherVault {
    pub path: PathBuf,
    name: SharedString,
}

impl OtherVault {
    /// What a press on its row does, and what of that gets shorter where the
    /// room ends.
    pub fn label(&self) -> (SharedString, Vec<GivesWay>) {
        // A stand-in, since a vault can be called what the words around its
        // name say.
        const NAME: char = '\u{E000}';
        let words = tr!("quick.no_match.search_in", vault = NAME);
        let at = words.find(NAME);
        let name = at.map(|at| GivesWay::name(at..at + self.name.len()));
        let words = words.replacen(NAME, &self.name, 1);
        (words.into(), name.into_iter().collect())
    }
}

/// The rows, and where the arrows and this search have been.
#[derive(Clone, Default)]
pub struct OtherVaults {
    rows: Vec<OtherVault>,
    /// How many there are besides.
    more: usize,
    /// The row the arrows went to.
    picked: Option<PathBuf>,
    searched: Vec<PathBuf>,
}

impl OtherVaults {
    /// Reads which vaults are `unlocked` besides the one that is `shown`. Says
    /// whether the rows are others now.
    pub(super) fn read(&mut self, shown: &Path, unlocked: &[PathBuf]) -> bool {
        let known = || unlocked.iter().map(PathBuf::as_path);
        let mut others: Vec<&Path> = known().filter(|path| *path != shown).collect();
        sort_by_name(&mut others, |path| path);
        let rows: Vec<OtherVault> = others
            .iter()
            .take(MOST)
            .map(|path| OtherVault {
                path: path.to_path_buf(),
                name: shown_name(path, known()),
            })
            .collect();
        self.more = others.len() - rows.len();
        let changed = rows != self.rows;
        self.rows = rows;
        changed
    }

    /// Another search begins.
    pub(super) fn begin_again(&mut self) {
        self.picked = None;
        self.searched.clear();
    }

    /// The search goes on from the vault at `path` to another one.
    pub(super) fn went_on_from(&mut self, path: PathBuf) {
        self.picked = None;
        self.searched.push(path);
    }

    pub fn rows(&self) -> &[OtherVault] {
        &self.rows
    }

    /// How many vaults have no row.
    pub fn more(&self) -> usize {
        self.more
    }

    /// The row Return takes.
    pub fn selected(&self) -> Option<usize> {
        let picked = self.picked.as_ref();
        let picked = picked.and_then(|path| self.rows.iter().position(|row| row.path == *path));
        let is_new = |row: &OtherVault| !self.searched.contains(&row.path);
        picked
            .or_else(|| self.rows.iter().position(is_new))
            .or_else(|| (!self.rows.is_empty()).then_some(0))
    }

    /// ↑ (`-1`) or ↓ (`1`). It stops at both ends, as in the results.
    pub(super) fn step(&mut self, delta: isize) {
        let Some(at) = self.selected() else {
            return;
        };
        let next = at.saturating_add_signed(delta).min(self.rows.len() - 1);
        self.picked = Some(self.rows[next].path.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        let path = |name: &&str| PathBuf::from(format!("/vaults/{name}.kdbx"));
        names.iter().map(path).collect()
    }

    fn read(shown: &str, unlocked: &[&str]) -> OtherVaults {
        let mut others = OtherVaults::default();
        others.read(&paths(&[shown])[0], &paths(unlocked));
        others
    }

    fn names(others: &OtherVaults) -> Vec<&str> {
        others.rows().iter().map(|row| row.name.as_ref()).collect()
    }

    fn selected(others: &OtherVaults) -> &str {
        names(others)[others.selected().expect("a row")]
    }

    #[test]
    fn they_stand_by_name_without_the_one_that_is_searched() {
        let others = read("Club", &["Private", "archive", "Club"]);
        assert_eq!(names(&others), ["archive", "Private"]);
        assert_eq!(selected(&others), "archive");
        assert!(read("Club", &["Club"]).selected().is_none());
    }

    /// Two vaults of one name say which folder they are in, here as well as on
    /// the lock screen.
    #[test]
    fn vaults_of_one_name_can_be_told_apart() {
        let unlocked = [
            "/a/Home.kdbx".into(),
            "/b/Home.kdbx".into(),
            "/c/Club.kdbx".into(),
        ];
        let mut others = OtherVaults::default();
        others.read(Path::new("/c/Club.kdbx"), &unlocked);
        let [one, other] = others.rows() else {
            panic!("two rows");
        };
        assert_ne!(one.label().0, other.label().0);
    }

    #[test]
    fn the_arrows_stop_at_both_ends() {
        let mut others = read("D", &["A", "B", "C", "D"]);
        for (delta, at) in [
            (1, "B"),
            (1, "C"),
            (1, "C"),
            (-1, "B"),
            (-1, "A"),
            (-1, "A"),
        ] {
            others.step(delta);
            assert_eq!(selected(&others), at);
        }
        let mut none = read("D", &["D"]);
        none.step(1);
        assert!(none.selected().is_none());
    }

    /// Return again and again: every vault gets its turn before one comes a
    /// second time, and no row changes its place for that.
    #[test]
    fn a_vault_this_search_was_in_comes_last() {
        let mut others = read("B", &["A", "B", "C"]);
        assert_eq!(selected(&others), "A");
        others.went_on_from(paths(&["B"]).remove(0));
        others.read(&paths(&["A"])[0], &paths(&["A", "B", "C"]));
        assert_eq!(names(&others), ["B", "C"]);
        assert_eq!(selected(&others), "C");
        others.went_on_from(paths(&["A"]).remove(0));
        others.read(&paths(&["C"])[0], &paths(&["A", "B", "C"]));
        assert_eq!(selected(&others), "A", "all of them were searched");
        others.step(1);
        assert_eq!(selected(&others), "B");
        others.begin_again();
        assert_eq!(selected(&others), "A");
    }

    #[test]
    fn there_are_no_more_rows_than_the_page_has_room_for() {
        let others = read("Z", &["F", "E", "D", "C", "B", "A", "Z"]);
        assert_eq!(names(&others), ["A", "B", "C", "D", "E"]);
        assert_eq!(others.more(), 1);
        assert_eq!(read("Z", &["A", "Z"]).more(), 0);
    }

    /// The name gets shorter, not what the row does, also when a vault is
    /// called like one of the words around its name.
    #[test]
    fn the_name_gives_way() {
        for (language, name) in [
            (Language::English, "Club"),
            (Language::English, "Search"),
            (Language::English, "in"),
            (Language::German, "In"),
            (Language::German, "suchen"),
        ] {
            shown_in::with(language, || {
                let others = read("Z", &[name, "Z"]);
                let (words, gives) = others.rows()[0].label();
                assert_eq!(words, tr!("quick.no_match.search_in", vault = name));
                let before = words
                    .find(['\u{201c}', '\u{201e}'])
                    .expect("the name is in quotes");
                let start = before + '\u{201c}'.len_utf8();
                assert_eq!(
                    gives,
                    [GivesWay::name(start..start + name.len())],
                    "{name}: {words}"
                );
            });
        }
    }
}
