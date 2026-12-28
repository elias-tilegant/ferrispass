//! Folders: their names, the trash they go to, and the way back.

use std::time::{Duration, Instant};

use super::sidebar::rows;
use super::*;

impl Window {
    /// The id of a live folder.
    fn folder_id(&self, name: &str) -> SharedString {
        match self.folder(name) {
            Place::Group(id) => id.into(),
            place => panic!("{place:?} is no folder"),
        }
    }

    fn folder_key(&self, name: &str) -> EntryKey {
        self.vm
            .folder_key(&self.folder_id(name))
            .expect("a live folder")
    }

    /// Deletes a folder as the view does.
    pub(super) fn delete_folder(&mut self, name: &str, now: Instant) -> EntryKey {
        let key = self.folder_key(name);
        self.change(|document| document.delete_group(key.as_str()))
            .expect("deleted");
        self.vm.was_deleted(&key, now);
        self.refresh();
        key
    }

    fn name(&mut self, naming: Naming) {
        self.vm.name_folder(Some(naming));
        self.refresh();
    }

    /// The part of the sidebar that scrolls, between three places above it
    /// and "Security" and the trash below.
    fn middle(&self) -> Vec<String> {
        let rows = rows(self);
        rows[4..rows.len() - 2].to_vec()
    }
}

/// Customers, one of them with a folder that is folded in, beside a folder of
/// the first level.
fn customers() -> VaultDocument {
    vault(|root| {
        folder(root, "Kunden", |customers| {
            folder(customers, "Nordhafen AG", |nordhafen| {
                nordhafen.is_expanded = false;
                folder(nordhafen, "SAP", |sap| {
                    new("NHP 100").login("N.WEISS").add(sap);
                });
                new("Portal").login("nora").add(nordhafen);
            });
        });
        folder(root, "Familie", |family| {
            new("WLAN").password("pw").add(family);
        });
    })
}

// --------------------------------------------------------------- the names --

/// A new folder gets its name at the head of those it comes among, and the
/// folder it comes into opens for that without the vault keeping it so.
#[test]
fn a_new_folder_is_named_where_it_comes() {
    let mut window = open(customers());
    window.name(Naming::New { inside: None });
    assert_eq!(
        window.middle(),
        [
            "[Kunden]",
            "Nordhafen AG 2 Folded",
            "[Folders]",
            "New folder ...",
            "Familie 1",
            "[Vaults]",
            "Add vault",
        ]
    );

    let inside = Some(window.folder_id("Kunden"));
    window.name(Naming::New { inside });
    assert_eq!(
        window.middle()[..3],
        ["[Kunden]", "New folder ...", "Nordhafen AG 2 Folded"]
    );

    let sap = window.folder_id("SAP");
    window.name(Naming::New { inside: Some(sap) });
    assert_eq!(
        window.middle()[1..4],
        ["Nordhafen AG 2 Unfolded", "  SAP 1", "    New folder ..."]
    );
    let nordhafen = window.folder_id("Nordhafen AG");
    assert_eq!(
        window.vm.folded_on_the_way(&window.folder_id("SAP")),
        [nordhafen],
        "the vault still says folded"
    );

    window.vm.name_folder(None);
    window.refresh();
    assert_eq!(
        window.middle()[1..3],
        ["Nordhafen AG 2 Folded", "[Folders]"]
    );
}

/// A folder that is there gets its new name in its own row.
#[test]
fn a_folder_is_renamed_in_its_row() {
    let mut window = open(customers());
    let family = window.folder_id("Familie");
    window.name(Naming::Folder(family.clone()));
    assert_eq!(window.middle()[2..4], ["[Folders]", "Familie 1 ..."]);
    assert_eq!(window.vm.folder_name(&family).as_deref(), Some("Familie"));

    // The folder with the customers has no row, so its head takes the name.
    let customers = window.folder_id("Kunden");
    window.name(Naming::Folder(customers.clone()));
    let sidebar = window.vm.sidebar().expect("a sidebar");
    let named: Vec<_> = sidebar.rows.iter().filter(|row| row.naming).collect();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].folder(), Some(customers.as_ref()));
    assert!(matches!(named[0].item, SidebarItem::Head(_)));
}

/// The first folder of a vault gets its name under a head of its own, also in
/// a vault without anything.
#[test]
fn the_first_folder_is_named_under_its_head() {
    let mut window = open(vault(|_| {}));
    window.name(Naming::New { inside: None });
    assert_eq!(
        window.middle(),
        ["[Folders]", "New folder ...", "[Vaults]", "Add vault"]
    );
}

/// A sync that takes the folder away ends its naming, and so does a lock. No
/// other folder gets the name.
#[test]
fn a_folder_that_is_gone_is_not_named() {
    let mut window = open(customers());
    let sap = window.folder_id("SAP");
    for naming in [
        Naming::Folder(sap.clone()),
        Naming::New { inside: Some(sap) },
    ] {
        window.name(naming);
        assert!(window.vm.naming().is_some());
        let key = window.folder_key("Nordhafen AG");
        window
            .change(|document| document.delete_group(key.as_str()))
            .expect("deleted");
        window.refresh();
        assert_eq!(window.vm.naming(), None);
        window
            .change(|document| document.restore_group(key.as_str()))
            .expect("restored");
        window.refresh();
    }
    window.name(Naming::New { inside: None });
    window.state = AppState::default();
    window.refresh();
    assert_eq!(window.vm.naming(), None);
}

// --------------------------------------------------------------- the trash --

/// A deleted folder is one line of the trash with all that is in it. Its
/// entries are listed too, and say which folder they went with.
#[test]
fn the_trash_lists_deleted_folders_before_the_entries() {
    in_german(|| {
        let mut window = open(consultant());
        window.delete("Postfach");
        window.delete_folder("Brenner GmbH", Instant::now());
        window.go_to(Place::Trash);
        assert_eq!(
            window.lines(),
            [
                "[Ordner]",
                "Brenner GmbH/",
                "[Einträge]",
                "Postfach",
                "NHP 100",
                "NHQ 100",
            ]
        );
        assert_eq!(window.list().head.count, 4);
        assert_eq!(window.row("trash/Postfach").folder, None);
        let with_it = window.row("trash/NHP 100");
        assert_eq!(with_it.folder.as_deref(), Some("Brenner GmbH"));
        assert_eq!(
            with_it.second_line.as_deref(),
            Some("Brenner GmbH · NWEISS")
        );
        // A choice of a kind is one among the entries.
        window.vm.narrow(Some(Narrow::Kind(ListKind::Sap)));
        window.refresh();
        assert_eq!(window.lines(), ["NHP 100", "NHQ 100"]);
    });
}

/// The arrow keys come to a deleted folder like to an entry, and its page
/// says what is in it. No command on an entry finds one there.
#[test]
fn the_page_of_a_deleted_folder_says_what_is_in_it() {
    let mut window = open(customers());
    window.delete_folder("Nordhafen AG", Instant::now());
    window.go_to(Place::Trash);
    window.vm.pick_first();
    window.refresh();
    let page = window.page().folder().expect("the page of a folder");
    assert_eq!(page.name, "Nordhafen AG");
    assert_eq!(page.holds.words(), "2 entries, 1 folder");
    assert_eq!(page.what(), "Deleted folder");
    assert!(page.in_trash);
    assert_eq!(window.page().entry(), None);
    let key = page.key.clone();
    assert_eq!(
        window.vm.press(PressedBy::Return, Instant::now()),
        Press::Run(key, Does::Restore)
    );

    window.vm.step(1);
    window.refresh();
    assert_eq!(window.entry().title, "Portal", "the first entry under it");
    window.vm.step(-1);
    window.refresh();
    assert!(window.page().folder().is_some());
}

/// A trash with an empty folder in it is not empty.
#[test]
fn an_empty_folder_is_something_in_the_trash() {
    let mut window = open(vault(|root| {
        new("Mail").login("nora").add(root);
        folder(root, "Leer", |_| {});
    }));
    window.go_to(Place::Trash);
    assert!(matches!(window.page(), Page::EmptyPlace(_)));
    window.delete_folder("Leer", Instant::now());
    assert_eq!(window.lines(), ["Leer/"], "one kind of row needs no head");
    assert!(matches!(window.page(), Page::NothingSelected(_)));
    window.vm.pick_first();
    window.refresh();
    let page = window.page().folder().expect("the page of a folder");
    assert_eq!(page.holds.words(), "Empty");
    assert_eq!(page.question(), "Delete the folder “Leer” forever?");
}

/// When a deleted folder leaves the trash, the line after it is selected, as
/// with an entry.
#[test]
fn the_next_line_is_selected_when_a_folder_leaves_the_trash() {
    let mut window = open(consultant());
    let start = Instant::now();
    let brenner = window.delete_folder("Brenner GmbH", start);
    let nordhafen = window.delete_folder("Nordhafen AG", start);
    window.go_to(Place::Trash);
    window.vm.pick(&brenner);
    window.refresh();
    window
        .change(|document| document.restore_group(brenner.as_str()))
        .expect("restored");
    window.vm.was_restored(&brenner, start);
    window.refresh();
    assert_eq!(window.vm.selected(), Some(&nordhafen));
    assert!(window.vm.is_picked());
}

/// In a vault without a trash the page asks about a folder that is still
/// there, and says that nothing goes to a trash. The page counts what is in
/// it at any depth.
#[test]
fn a_live_folder_has_a_page_to_ask_about_it() {
    in_german(|| {
        let mut window = open(customers());
        let key = window.folder_key("Nordhafen AG");
        window.go_to_folder("Nordhafen AG");
        window.vm.pick(&key);
        window.refresh();
        assert!(window.page().folder().is_none(), "there is a trash");
        window.change(|document| {
            document.synced_for_test(|vault| vault.meta.recyclebin_enabled = Some(false));
        });
        window.refresh();
        window.vm.pick(&key);
        window.refresh();
        let page = window.page().folder().expect("the page of a folder");
        assert!(!page.in_trash);
        assert_eq!(page.what(), "Ordner");
        assert_eq!(page.holds.words(), "2 Einträge, 1 Ordner");
        assert_eq!(
            page.question(),
            "In diesem Tresor ist der Papierkorb ausgeschaltet. Den Ordner „Nordhafen AG“ \
             mit allem darin endgültig löschen?"
        );
        assert_eq!(
            window.vm.press(PressedBy::Return, Instant::now()),
            Press::Nothing,
            "Return is no answer"
        );
        window.vm.pick_nothing();
        window.refresh();
        assert!(window.page().folder().is_none());
        // The vault itself has none.
        let top = window.vm.top_folder().expect("a top");
        assert_eq!(window.vm.folder_key(&top), None);
    });
}

// -------------------------------------------------------------- taking back --

/// ⌘Z takes back what was done in a row, whatever it was: the last one first.
#[test]
fn what_was_done_in_a_row_is_taken_back_in_turn() {
    let mut window = open(consultant());
    let start = Instant::now();
    let mail = window.key("Postfach");
    let (top, brenner) = (
        window.vm.top_folder().expect("a top"),
        window.folder_id("Brenner GmbH"),
    );
    window
        .change(|document| document.move_entry(mail.as_str(), &brenner))
        .expect("moved");
    window
        .vm
        .was_moved(&mail, top.clone(), brenner.clone(), start);
    window.refresh();
    assert_eq!(
        window.vm.undo_words(start).as_deref(),
        Some("Now in Brenner GmbH: Postfach")
    );
    let folder = window.delete_folder("Nordhafen AG", start);
    assert_eq!(
        window.vm.undo_words(start).as_deref(),
        Some("In the trash: Nordhafen AG")
    );
    assert_eq!(window.vm.undoable(start), Some(&folder));

    window
        .change(|document| document.restore_group(folder.as_str()))
        .expect("restored");
    window.vm.was_restored(&folder, start);
    window.refresh();
    let moved = Step::Moved {
        key: mail.clone(),
        from: top.clone(),
        to: brenner,
    };
    assert_eq!(window.vm.undo_step(start), Some(&moved));
    window
        .change(|document| document.move_entry(mail.as_str(), &top))
        .expect("moved back");
    window.vm.was_taken_back(&moved, start);
    window.refresh();
    assert_eq!(window.vm.undoable(start), None);
}

/// The head over what is in no folder is no name for a place in a sentence.
#[test]
fn what_was_put_into_no_folder_is_said_in_a_sentence_of_its_own() {
    let mut window = open(consultant());
    let start = Instant::now();
    let system = window.key("Brenner GmbH/NHP 100");
    let brenner = window.folder_id("Brenner GmbH");
    let top = window.vm.top_folder().expect("a top");
    window
        .change(|document| document.move_entry(system.as_str(), &top))
        .expect("moved");
    window.vm.was_moved(&system, brenner, top, start);
    window.refresh();
    let says = || window.vm.undo_words(start);
    assert_eq!(says().as_deref(), Some("Now in no folder: NHP 100"));
    let german = in_german(says);
    assert_eq!(german.as_deref(), Some("Jetzt in keinem Ordner: NHP 100"));
}

/// A step that stands no more is not offered: a sync has moved the entry on,
/// or the folder it came from is gone.
#[test]
fn a_move_that_stands_no_more_is_not_taken_back() {
    let mut window = open(consultant());
    let start = Instant::now();
    let key = window.key("Brenner GmbH/NHP 100");
    let from = window.vm.folder_of(&key).expect("its folder");
    let to = window.folder_id("Nordhafen AG");
    window
        .change(|document| document.move_entry(key.as_str(), &to))
        .expect("moved");
    window.vm.was_moved(&key, from.clone(), to, start);
    window.refresh();
    assert!(window.vm.undo_step(start).is_some());
    assert!(
        window.vm.undo_step(start + UNDO).is_none(),
        "the time is up"
    );
    window
        .change(|document| document.delete_group(&from))
        .expect("deleted");
    window.refresh();
    assert_eq!(window.vm.undo_step(start + Duration::from_secs(1)), None);
}

/// A folder that comes back is the place again when it was the one the window
/// showed, or when that was in it. Without it the window shows everything.
#[test]
fn a_deleted_folder_was_the_place() {
    let mut window = open(customers());
    let start = Instant::now();
    window.go_to_folder("SAP");
    let shown = window.vm.place().clone();
    window.delete_folder("Nordhafen AG", start);
    assert_eq!(*window.vm.place(), Place::AllItems);
    assert!(matches!(
        window.vm.undo_step(start),
        Some(Step::Trashed { place: Some(place), .. }) if *place == shown
    ));

    let mut window = open(customers());
    window.go_to_folder("Familie");
    window.delete_folder("Nordhafen AG", start);
    assert!(matches!(window.vm.place(), Place::Group(_)));
    assert!(matches!(
        window.vm.undo_step(start),
        Some(Step::Trashed { place: None, .. })
    ));
}

/// The page of a folder that is not in the trash was there for a question.
/// A search ends that, and the page does not come back after it.
#[test]
fn a_search_leaves_no_page_of_a_live_folder_behind() {
    let mut window = open(customers());
    window.change(|document| {
        document.synced_for_test(|vault| vault.meta.recyclebin_enabled = Some(false));
    });
    window.refresh();
    let key = window.folder_key("Nordhafen AG");
    window.vm.pick(&key);
    window.refresh();
    assert!(window.page().folder().is_some());
    window.search("nhd");
    window.search("");
    assert!(window.page().folder().is_none());
}

/// What a folder holds goes by the things in it and not by how many there
/// are, and a folder goes for good only from the trash or without one.
#[test]
fn what_goes_for_good_is_what_somebody_was_asked_about() {
    let mut window = open(customers());
    let key = window.folder_key("Nordhafen AG");
    assert!(window.vm.to_delete(&window.state, &key).is_none());
    let start = Instant::now();
    window.delete_folder("Nordhafen AG", start);
    let asked = window.vm.to_delete(&window.state, &key).expect("a folder");
    assert!(asked.in_trash());
    let same = window.vm.to_delete(&window.state, &key);
    assert!(same.as_ref() == Some(&asked));
    window.change(|document| {
        document.synced_for_test(|vault| {
            let id = vault
                .iter_all_groups()
                .find(|group| group.name == "Nordhafen AG")
                .map(|group| group.id());
            let mut folder = vault
                .group_mut(id.expect("the folder"))
                .expect("it is there");
            folder.add_group().name = "Neu".into();
        });
    });
    window.refresh();
    let more = window.vm.to_delete(&window.state, &key);
    assert!(more.is_some() && more != Some(asked));
}

/// Somebody drags the entry that is shown out of the folder, or takes back
/// that it was dragged into it. The one next to it is what they go on with, as
/// after the trash. A sync that does the same takes nothing off the page.
#[test]
fn the_next_entry_is_shown_after_one_was_moved_away() {
    let start = Instant::now();
    let mut window = open(consultant());
    window.go_to_folder("Nordhafen AG");
    window.pick("Nordhafen AG/NHP 100");
    let key = window.key("Nordhafen AG/NHP 100");
    let (from, to) = (
        window.folder_id("Nordhafen AG"),
        window.folder_id("Brenner GmbH"),
    );
    window
        .change(|document| document.move_entry(key.as_str(), &to))
        .expect("moved");
    window.vm.was_moved(&key, from.clone(), to.clone(), start);
    window.refresh();
    assert_eq!(window.entry().title, "BWP 200", "the row under it");
    assert!(window.vm.is_picked());

    // And back, seen from the folder it was dragged to.
    window.go_to_folder("Brenner GmbH");
    window.vm.pick(&key);
    window.refresh();
    let step = window.vm.undo_step(start).expect("the move").clone();
    window
        .change(|document| document.move_entry(key.as_str(), &from))
        .expect("moved back");
    window.vm.was_taken_back(&step, start);
    window.refresh();
    let shown = window.entry().key.clone();
    assert!(shown != key && window.list().row(&shown).is_some());

    // The only one in a folder leaves none to show.
    let mut window = open(vault(|root| {
        folder(root, "One", |one| {
            new("Mail").login("nora").add(one);
        });
        folder(root, "Two", |_| {});
    }));
    window.go_to_folder("One");
    window.pick("One/Mail");
    let key = window.key("One/Mail");
    let (from, to) = (window.folder_id("One"), window.folder_id("Two"));
    window
        .change(|document| document.move_entry(key.as_str(), &to))
        .expect("moved");
    window.vm.was_moved(&key, from, to, start);
    window.refresh();
    assert!(matches!(window.page(), Page::EmptyPlace(_)));
    assert_eq!(window.vm.selected(), None);
}

/// ⌘Z takes back the step it names and leaves the others: an entry can have
/// several, and a sync can have undone the last of them.
#[test]
fn only_the_step_that_was_taken_back_is_over() {
    let start = Instant::now();
    let mut window = open(consultant());
    let key = window.key("Postfach");
    let top = window.vm.top_folder().expect("the vault");
    let (one, two) = (
        window.folder_id("Nordhafen AG"),
        window.folder_id("Brenner GmbH"),
    );
    let put = |window: &mut Window, to: &SharedString| {
        window
            .change(|document| document.move_entry(key.as_str(), to))
            .expect("moved");
        window.refresh();
    };
    put(&mut window, &one);
    window.vm.was_moved(&key, top.clone(), one.clone(), start);
    put(&mut window, &two);
    window.vm.was_moved(&key, one.clone(), two.clone(), start);
    // A sync has it in the first folder again.
    put(&mut window, &one);
    let step = window.vm.undo_step(start).expect("the first step").clone();
    assert_eq!(
        step,
        Step::Moved {
            key: key.clone(),
            from: top.clone(),
            to: one.clone()
        }
    );
    put(&mut window, &top);
    window.vm.was_taken_back(&step, start);
    window.refresh();
    assert_eq!(window.vm.undo_step(start), None);
    put(&mut window, &one);
    assert_eq!(window.vm.undo_step(start), None, "that one is over");
    put(&mut window, &two);
    assert!(window.vm.undo_step(start).is_some(), "the other is not");
}

/// The row that gets a name is there, also when a sync folds the folder
/// around it meanwhile.
#[test]
fn a_folder_that_gets_a_name_stays_in_sight() {
    let mut window = open(customers());
    let (around, inside) = (window.folder_id("Nordhafen AG"), window.folder_id("SAP"));
    let folds = |window: &mut Window, open: bool| {
        window
            .change(|document| document.set_group_expanded(&around, open))
            .expect("folded");
        window.refresh();
    };
    folds(&mut window, true);
    window.name(Naming::Folder(inside.clone()));
    folds(&mut window, false);
    let named = |window: &Window| {
        let sidebar = window.vm.sidebar().expect("a sidebar");
        sidebar.rows.iter().filter(|row| row.naming).count()
    };
    assert_eq!(named(&window), 1);
    window.vm.name_folder(None);
    window.refresh();
    assert_eq!(named(&window), 0);
    let sidebar = window.vm.sidebar().expect("a sidebar");
    assert!(
        sidebar
            .rows
            .iter()
            .all(|row| row.folder() != Some(&*inside)),
        "it is folded as the vault says"
    );
}
