use super::*;
use crate::domain::VaultGroup;

fn folder(name: &str, groups: Vec<VaultGroup>) -> VaultGroup {
    VaultGroup {
        id: name.to_lowercase(),
        name: name.into(),
        groups,
        ..VaultGroup::default()
    }
}

fn vault(groups: Vec<VaultGroup>) -> VaultSnapshot {
    let mut snapshot = VaultSnapshot::new(folder("Work", groups));
    snapshot.recycle_bin_id = Some("trash".into());
    snapshot
}

/// Name, how far in, and what it is in.
fn rows(list: &FolderList) -> Vec<(&str, usize, &str)> {
    let mut rows = Vec::new();
    for folder in &list.folders {
        rows.push((folder.name.as_str(), folder.depth, folder.inside.as_str()));
    }
    rows
}

#[test]
fn every_folder_is_there_except_the_trash() {
    let snapshot = vault(vec![
        folder(
            "North",
            vec![folder("Portals", vec![folder("Test", vec![])])],
        ),
        folder("Trash", vec![folder("Old", vec![])]),
        folder("South", vec![]),
    ]);
    let list = FolderList::of(&snapshot, "");
    assert_eq!(list.top, "work");
    assert_eq!(
        rows(&list),
        [
            ("North", 0, ""),
            ("Portals", 1, "North"),
            ("Test", 2, "North, Portals"),
            ("South", 0, ""),
        ]
    );
    assert_eq!(list.folders[2].id, "test");
}

#[test]
fn a_result_says_what_it_is_in() {
    let test = || vec![folder("Test systems", vec![])];
    let snapshot = vault(vec![
        folder("North", vec![folder("Portals", test())]),
        folder("South", test()),
        folder("Trash", test()),
    ]);
    let list = FolderList::of(&snapshot, "test");
    assert_eq!(
        rows(&list),
        [
            ("Test systems", 2, "North, Portals"),
            ("Test systems", 1, "South"),
        ]
    );
    let list = FolderList::of(&snapshot, "south te");
    assert_eq!(rows(&list), [("Test systems", 1, "South")]);
    // The vault is no folder, also when the search has its name.
    assert!(FolderList::of(&snapshot, "work").folders.is_empty());
}

#[test]
fn more_than_eight_folders_are_a_tree() {
    let many = |count: usize| {
        let folders = (0..count).map(|at| folder(&format!("F{at}"), vec![]));
        let mut folders: Vec<_> = folders.collect();
        folders.push(folder("Trash", vec![folder("Old", vec![])]));
        vault(folders)
    };
    assert!(!FolderList::of(&many(0), "").is_tree);
    assert!(!FolderList::of(&many(8), "").is_tree);
    assert!(FolderList::of(&many(9), "").is_tree);
    let one = FolderList::of(&many(9), "F3");
    assert_eq!(rows(&one), [("F3", 0, "")]);
    assert!(one.is_tree, "the search line stays");
}
