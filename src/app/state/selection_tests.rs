//! What each place of the main window lists (`read::entries_of`). For months
//! deleted entries stood in all entries, in the favorites, under the tags and
//! in the folder at the top, and no test saw it.
use super::*;
use crate::domain::VaultGroup;

/// Every entry shares the "acme" token so a search query reaches all
/// three and the filter is what decides the result, not the ranker.
fn entry(id: &str, trashed: bool) -> VaultEntry {
    VaultEntry {
        id: id.to_string(),
        title: format!("acme {id}"),
        starred: true,
        has_otp: true,
        tags: vec!["Work".to_string()],
        in_recycle_bin: trashed,
        ..VaultEntry::default()
    }
}

/// root -> [live entry "keep", bin -> [entry "direct", deleted group ->
/// entry "nested"]]. The nested entry is the one a `delete_group` produces.
fn snapshot() -> VaultSnapshot {
    let deleted_group = VaultGroup {
        id: "deleted-group".to_string(),
        name: "Deleted".to_string(),
        entries: vec![entry("nested", true)],
        in_recycle_bin: true,
        ..VaultGroup::default()
    };
    let bin = VaultGroup {
        id: "bin".to_string(),
        name: "Recycle Bin".to_string(),
        groups: vec![deleted_group],
        entries: vec![entry("direct", true)],
        in_recycle_bin: true,
        ..VaultGroup::default()
    };
    let root = VaultGroup {
        id: "root".to_string(),
        name: "Root".to_string(),
        groups: vec![bin],
        entries: vec![entry("keep", false)],
        ..VaultGroup::default()
    };
    VaultSnapshot {
        recycle_bin_id: Some("bin".to_string()),
        ..VaultSnapshot::new(root)
    }
}

/// The ids of the entries in `place`, or of those `query` finds, after the
/// entries in `used` were used.
fn listed(place: &LibrarySelection, query: &str, used: &[&str]) -> Vec<String> {
    let mut state = AppState::default();
    let document = VaultDocument::new(Database::new(), snapshot(), "pw".into(), None);
    state.open_for_test(PathBuf::from("/nonexistent/places.kdbx"), document);
    for id in used {
        state.use_entry_for_test(id, Local::now());
    }
    let vault = state.open_vault().expect("open");
    let entries = vault.entries_in(place, query).into_iter();
    entries.map(|entry| entry.id.clone()).collect()
}

fn ids(place: &LibrarySelection) -> Vec<String> {
    listed(place, "", &[])
}

#[test]
fn every_live_selection_hides_deleted_entries() {
    for selection in [
        LibrarySelection::Group("root".to_string()),
        LibrarySelection::AllItems,
        LibrarySelection::Favorites,
        LibrarySelection::TotpEnabled,
        LibrarySelection::Tag("Work".into()),
    ] {
        assert_eq!(
            ids(&selection),
            vec!["keep".to_string()],
            "{selection:?} must not list entries from the Recycle Bin"
        );
    }
}

#[test]
fn trash_lists_the_whole_bin_subtree() {
    let mut listed = ids(&LibrarySelection::Trash);
    listed.sort();
    assert_eq!(
        listed,
        vec!["direct".to_string(), "nested".to_string()],
        "an entry inside a deleted group must be reachable from Trash"
    );
}

#[test]
fn search_does_not_reach_into_the_bin() {
    let hits = listed(&LibrarySelection::AllItems, "acme", &[]);
    assert_eq!(hits, ["keep"], "search is a live-only list");
}

#[test]
fn recently_used_hides_a_deleted_entry_it_remembers() {
    // Copy the password, then delete the entry: the session log still
    // holds the id, but the row must not come back.
    let listed = listed(&LibrarySelection::RecentlyUsed, "", &["nested", "keep"]);
    assert_eq!(listed, ["keep"]);
}
