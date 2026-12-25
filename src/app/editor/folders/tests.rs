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

/// A folder without a name that can be read has words in that line, or two of
/// them would look like one level less.
#[test]
fn a_folder_without_a_name_is_named_in_the_line() {
    for blank in ["", " ", "\u{200b}"] {
        let inside = folder("Work", vec![folder("Papers", vec![])]);
        let mut above = folder("blank", vec![inside]);
        above.name = blank.into();
        let snapshot = vault(vec![above]);
        let list = FolderList::of(&snapshot, "papers");
        let words = tr!("main.place.unnamed_folder");
        assert_eq!(
            list.folders[0].inside,
            format!("{words}, Work"),
            "{blank:?}"
        );
        let says = folder_is_gone(&snapshot, "blank");
        assert!(says.contains(&*words), "{blank:?}");
    }
}

/// Each of them has a line with the names of all it is in. Written out, those
/// of a hundred folders in each other are fifty times what the vault has.
#[test]
fn folders_with_long_names_do_not_fill_the_memory() {
    let mut tree = folder("Deep", vec![]);
    for number in 0..100 {
        let mut above = folder(&number.to_string(), vec![tree]);
        above.name = "\u{c4}".repeat(20_000);
        tree = above;
    }
    let snapshot = vault(vec![tree]);
    let list = FolderList::of(&snapshot, "");
    assert_eq!(list.folders.len(), 101);
    for folder in &list.folders {
        assert!(folder.name.len() <= 10_000 && folder.inside.len() <= 1_003);
    }
    // Each line has the room it needs and not that of the name it was cut from.
    let room = list.folders.iter().map(|folder| folder.inside.capacity());
    assert!(room.max() <= Some(2_100));
    let deep = list.folders.last().expect("the last one");
    assert_eq!(deep.name, "Deep");
    assert!(deep.inside.starts_with('\u{c4}') && deep.inside.ends_with('\u{2026}'));
}

/// Folders need no name, and a line that is full takes no more of them.
#[test]
fn a_full_line_ends() {
    let long = "a".repeat(1_000);
    let commas = in_a_line(&[""; 10_000]);
    assert!(commas.len() <= 1_003 && commas.ends_with('\u{2026}'));
    for (names, line) in [
        (vec![&*long], long.clone()),
        (vec![&long, "b"], format!("{long}\u{2026}")),
        (vec![&long, ""], format!("{long}\u{2026}")),
        (vec![&long[..998], "b"], format!("{}\u{2026}", &long[..998])),
        (vec![&long[..997], "b"], format!("{}, b", &long[..997])),
        (
            vec![&long[..997], "bc"],
            format!("{}, b\u{2026}", &long[..997]),
        ),
        // Half of a letter is none.
        (
            vec![&long[..997], "\u{e4}"],
            format!("{}\u{2026}", &long[..997]),
        ),
        (vec!["", "North", ""], ", North, ".into()),
        (vec![], String::new()),
    ] {
        assert_eq!(in_a_line(&names), line);
    }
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
