//! Where the selected match of a search is, for the sidebar, and where the
//! window goes when the search is over.
//!
//! A search goes through the whole vault, so while it is on the list shows no
//! place. The sidebar marks the one the selected match is in: the row of its
//! folder, or of the nearest folder above it that has a row. Nothing unfolds
//! for it. The rows would move while somebody goes through the matches.
//!
//! The same row is where the window goes when somebody picked the match and
//! clears the search, unless the place from before lists the entry as well.
//!
//! The rows do not have the mark, it stands beside them. It can move with
//! every letter, and a vault can have thousands of folders.

use super::index::Index;
use super::sidebar::{SidebarItem, SidebarRow};
use super::{EntryKey, Follow, MainWindowVm, Place};
use crate::app::read::OpenVault;

/// How a row of the sidebar stands out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowMark {
    /// The window shows this place.
    Shown,
    /// The selected match of the search is in here.
    HasTheMatch,
}

/// What the sidebar marks. A window compares it with what it saw the last
/// time: the model can have been brought up to date more than once since.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Marked {
    #[default]
    ThePlace,
    /// The place the selected match is in, while there is one.
    TheMatch(Option<Place>),
}

impl MainWindowVm {
    /// Whether a row of the sidebar is marked, and as what. A page that is no
    /// place keeps its mark during a search that began there: that is where
    /// the search leads back to.
    pub fn mark_of(&self, row: &SidebarRow) -> Option<RowMark> {
        match (&self.marked, &row.item) {
            (Marked::TheMatch(place), SidebarItem::Place(own)) => {
                (place.as_ref() == Some(own)).then_some(RowMark::HasTheMatch)
            }
            _ => row.current.then_some(RowMark::Shown),
        }
    }

    pub fn marked(&self) -> &Marked {
        &self.marked
    }

    /// Marks the place of the match that is selected now, or the place that is
    /// shown.
    pub(super) fn mark_a_place(&mut self, index: &Index) {
        self.marked = if self.is_searching() {
            let selected = self.selected();
            Marked::TheMatch(selected.and_then(|key| self.place_with_a_row(index, key)))
        } else {
            Marked::ThePlace
        };
    }

    /// A search was cleared in which somebody picked an entry: goes to the
    /// place it is in, unless the one from before lists it. The rows have to
    /// be those of this state of the vault. Returns whether the place is
    /// another one now.
    pub(super) fn go_to_the_picked(&mut self, index: &Index, vault: &OpenVault<'_>) -> bool {
        if self.follow != Follow::BeforeSearch || self.apart().is_some() || !self.is_picked() {
            return false;
        }
        let Some(key) = self.selected() else {
            return false;
        };
        let mut listed = vault.entries_in(&self.place, "").into_iter();
        if listed.any(|entry| entry.id == key.as_str()) {
            return false;
        }
        let Some(place) = self.place_with_a_row(index, key) else {
            return false;
        };
        self.place = place;
        true
    }

    /// The place of a live entry, as far as the sidebar has a row for it: its
    /// folder, or the nearest one above, or all entries.
    fn place_with_a_row(&self, index: &Index, key: &EntryKey) -> Option<Place> {
        let entry = index.get(key).filter(|entry| !entry.in_trash)?;
        let around = index.way_to(&index.folders[entry.folder].id);
        let around: Vec<&str> = around
            .into_iter()
            .map(|at| index.folders[at].id.as_ref())
            .collect();
        let rows = self.sidebar()?.rows.iter();
        let nearest = rows
            .filter_map(|row| match &row.item {
                SidebarItem::Place(Place::Group(id)) => around.iter().position(|it| it == id),
                _ => None,
            })
            .max();
        Some(nearest.map_or(Place::AllItems, |at| Place::Group(around[at].to_string())))
    }
}
