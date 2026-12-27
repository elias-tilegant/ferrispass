//! Where the sidebar says a match is, and where the window goes with it.

use super::super::the_match::RowMark;
use super::*;

/// The rows that are marked. The one with the match has an arrow.
fn marked(window: &Window) -> Vec<String> {
    let rows = window.vm.sidebar().expect("a sidebar").rows.iter();
    rows.filter_map(|row| match window.vm.mark_of(row)? {
        RowMark::Shown => Some(row.name.to_string()),
        RowMark::HasTheMatch => Some(format!("> {}", row.name)),
    })
    .collect()
}

/// The place whose row has the match.
#[track_caller]
fn place_with_the_match(window: &Window) -> Place {
    let rows = window.vm.sidebar().expect("a sidebar").rows.iter();
    let mut rows = rows.filter(|row| window.vm.mark_of(row) == Some(RowMark::HasTheMatch));
    let row = rows.next().expect("a marked row");
    assert!(rows.next().is_none(), "one row");
    let SidebarItem::Place(place) = &row.item else {
        panic!("a match is in a place");
    };
    place.clone()
}

/// Customers with an entry beside them, and a trip to Japan in a folder that
/// is folded.
fn around_the_world() -> VaultDocument {
    vault(|root| {
        new("Postfach").login("nora").add(root);
        folder(root, "Kunden", |customers| {
            new("Angebotsvorlage").notes("Text").add(customers);
            folder(customers, "Nordhafen AG", |nordhafen| {
                new("NHP 100").login("NWEISS").add(nordhafen);
            });
        });
        folder(root, "Reisen", |trips| {
            trips.is_expanded = false;
            new("Bahn").login("nora").add(trips);
            folder(trips, "Japan", |japan| {
                new("Ryokan Kyoto").login("nora").add(japan);
            });
        });
    })
}

/// The mark goes with the selected match and not with the place from before,
/// and it is worked out without the rows.
#[test]
fn the_sidebar_marks_the_place_of_the_selected_match() {
    let mut window = open(consultant());
    window.go_to_folder("Brenner GmbH");
    assert_eq!(marked(&window), ["Brenner GmbH"]);
    let rows = window.vm.builds().sidebar;

    window.search("ticket");
    assert_eq!(marked(&window), ["> Nordhafen AG"]);
    window.search("nhp");
    let mut seen = marked(&window);
    window.vm.step(1);
    let before = window.vm.marked().clone();
    window.refresh();
    assert!(window.vm.marked() != &before, "the next match is elsewhere");
    seen.extend(marked(&window));
    seen.sort();
    assert_eq!(seen, ["> Brenner GmbH", "> Nordhafen AG"]);
    window.search("nordhafen");
    let before = window.vm.marked().clone();
    window.vm.step(1);
    window.refresh();
    assert!(window.vm.marked() == &before, "it is in the same folder");
    window.search("postfach");
    assert_eq!(marked(&window), ["> All entries"], "it is in no folder");
    window.search("no such thing");
    assert_eq!(marked(&window), [""; 0]);
    window.search("");
    assert_eq!(marked(&window), ["Brenner GmbH"]);
    assert_eq!(window.vm.builds().sidebar, rows);

    // Somebody puts the match somewhere else.
    window.search("ticket");
    let key = window.key("Nordhafen AG/Ticketportal");
    let to = window.folder("Brenner GmbH");
    window
        .change(|document| {
            document.move_entry(key.as_str(), to.group_id().expect("the id of a folder"))
        })
        .expect("moved");
    window.refresh();
    assert_eq!(marked(&window), ["> Brenner GmbH"]);
}

/// A folder without a row is folded away, and nothing unfolds for a match.
#[test]
fn a_match_in_a_folded_folder_is_marked_at_the_one_around_it() {
    let mut window = open(around_the_world());
    let rows = window.vm.sidebar().expect("a sidebar").rows.len();
    for (search, place) in [
        ("ryokan", "> Reisen"),
        ("bahn", "> Reisen"),
        ("nhp", "> Nordhafen AG"),
        ("angebot", "> All customers"),
        ("postfach", "> All entries"),
    ] {
        window.search(search);
        assert_eq!(marked(&window), [place], "{search}");
    }
    assert_eq!(window.vm.sidebar().expect("a sidebar").rows.len(), rows);

    window.search("ryokan");
    let trips = window.folder("Reisen");
    window
        .change(|document| {
            document.set_group_expanded(trips.group_id().expect("the id of a folder"), true)
        })
        .expect("unfolded");
    window.refresh();
    assert_eq!(marked(&window), ["> Japan"], "it has a row now");
}

/// A click on the marked row. Somebody can have picked the match or not, and
/// have been in that very place when they began to search.
#[test]
fn the_marked_place_opens_with_the_match_selected() {
    for (search, title) in [
        ("ryokan", "Ryokan Kyoto"),
        ("nhp", "NHP 100"),
        ("angebot", "Angebotsvorlage"),
        ("postfach", "Postfach"),
    ] {
        for picked in [false, true] {
            for was_there in [false, true] {
                let when = format!("{search}, picked: {picked}, there before: {was_there}");
                let mut window = open(around_the_world());
                window.go_to(Place::Favorites);
                window.search(search);
                if was_there {
                    window.go_to(place_with_the_match(&window));
                    window.vm.pick_nothing();
                    window.search(search);
                }
                if picked {
                    let key = window.vm.selected().expect("a match").clone();
                    window.vm.pick(&key);
                    window.refresh();
                }
                let place = place_with_the_match(&window);
                window.go_to(place.clone());
                assert!(!window.vm.is_searching(), "{when}");
                assert_eq!(*window.vm.place(), place, "{when}");
                assert_eq!(window.selected_title().as_deref(), Some(title), "{when}");
                let key = window.vm.selected().expect("an entry");
                assert!(window.list().row(key).is_some(), "{when}: listed");
                let row = marked(&window);
                assert!(
                    row.len() == 1 && !row[0].starts_with('>'),
                    "{when}: {row:?}"
                );
            }
        }
    }
}

/// What the sidebar shows after a search is cleared, from every kind of place
/// and with every match: where it began if nobody picked anything or the place
/// has the entry, and else the place that was marked. The search after that
/// comes back to where it began in turn.
#[test]
fn a_cleared_search_ends_where_the_picked_match_is() {
    type At = fn(&Window) -> Place;
    // Each place, and whether it has: Ticketportal, NHP 100 of Nordhafen,
    // Postfach.
    let places: [(&str, At, [bool; 3]); 8] = [
        ("all entries", |_| Place::AllItems, [true; 3]),
        ("favorites", |_| Place::Favorites, [false, true, false]),
        (
            "a tag",
            |_| Place::Tag(FAVORITE_TAG.into()),
            [false, true, false],
        ),
        ("used", |_| Place::RecentlyUsed, [true, false, false]),
        ("the trash", |_| Place::Trash, [false; 3]),
        ("codes", |_| Place::TotpEnabled, [true, false, false]),
        (
            "its folder",
            |window| window.folder("Nordhafen AG"),
            [true, true, false],
        ),
        (
            "another folder",
            |window| window.folder("Brenner GmbH"),
            [false; 3],
        ),
    ];
    let matches: [(&str, &str, At); 3] = [
        ("ticket", "Nordhafen AG/Ticketportal", |window| {
            window.folder("Nordhafen AG")
        }),
        ("nordhafen nhp", "Nordhafen AG/NHP 100", |window| {
            window.folder("Nordhafen AG")
        }),
        ("postfach", "Postfach", |_| Place::AllItems),
    ];
    for (name, place, has) in places {
        for ((search, path, home), has) in matches.into_iter().zip(has) {
            let when = format!("{search} from {name}");
            let mut window = open(consultant());
            let used = window.key("Nordhafen AG/Ticketportal");
            window.state.use_entry_for_test(used.as_str(), now());
            window.delete("Brenner GmbH/NHQ 100");
            let place = place(&window);
            window.go_to(place.clone());

            // Nobody picked anything.
            window.search(search);
            window.search("");
            assert_eq!(*window.vm.place(), place, "{when}, not picked");
            assert_eq!(window.vm.selected(), None, "{when}, not picked");

            window.search(search);
            window.pick(path);
            window.search("");
            let after = if has { place.clone() } else { home(&window) };
            assert_eq!(*window.vm.place(), after, "{when}");
            let key = window.key(path);
            assert_eq!(window.vm.selected(), Some(&key), "{when}");
            assert!(window.list().row(&key).is_some(), "{when}: listed");

            // The same twice in a row.
            window.search("nhd");
            window.search("");
            assert_eq!(*window.vm.place(), after, "{when}, then another search");
            assert_eq!(window.vm.selected(), Some(&key), "{when}, then another");
        }
    }
}

/// A chosen kind ends with the search, as it always did: the place has the
/// match then, and stays.
#[test]
fn a_search_from_a_chosen_kind_stays_in_the_place() {
    let mut window = open(consultant());
    window.go_to_folder("Nordhafen AG");
    let place = window.vm.place().clone();
    for narrow in [Narrow::Kind(ListKind::Sap), Narrow::WithCode] {
        for picks in [false, true] {
            window.vm.narrow(Some(narrow.clone()));
            window.refresh();
            window.search("wartung");
            assert_eq!(window.vm.filter(), None);
            if picks {
                window.pick("Nordhafen AG/Wartungsfenster");
            }
            window.search("");
            assert_eq!(*window.vm.place(), place);
            assert_eq!(window.vm.filter(), None);
            let selected = window.selected_title();
            assert_eq!(selected.is_some(), picks);
            if let Some(key) = window.vm.selected() {
                assert!(window.list().row(key).is_some());
            }
            window.vm.pick_nothing();
        }
    }
}

/// A folder that is folded away has no row to be marked. The window goes to
/// the one that was marked for it, which lists the entry too.
#[test]
fn a_picked_match_in_a_folded_folder_ends_at_the_row_that_was_marked() {
    let mut window = open(around_the_world());
    window.go_to_folder("Nordhafen AG");
    window.search("ryokan");
    window.pick("Japan/Ryokan Kyoto");
    window.search("");
    assert_eq!(marked(&window), ["Reisen"]);
    assert_eq!(window.selected_title().as_deref(), Some("Ryokan Kyoto"));
    let key = window.vm.selected().expect("an entry");
    assert!(window.list().row(key).is_some());
}

/// "Security" is no place. Its row stays marked during a search that began
/// there, and the search leads back to it.
#[test]
fn a_page_that_is_no_place_keeps_its_mark() {
    let mut window = open(consultant());
    window.go_to_folder("Brenner GmbH");
    window.vm.go_to_security();
    window.refresh();
    assert_eq!(marked(&window), ["Security"]);
    window.search("ticket");
    assert_eq!(marked(&window), ["> Nordhafen AG", "Security"]);
    window.pick("Nordhafen AG/Ticketportal");
    window.search("");
    assert_eq!(marked(&window), ["Security"]);
    assert_eq!(*window.vm.place(), window.folder("Brenner GmbH"));

    // Its row leads out of there as well.
    window.search("ticket");
    window.go_to(place_with_the_match(&window));
    assert_eq!(marked(&window), ["Nordhafen AG"]);
    assert_eq!(window.selected_title().as_deref(), Some("Ticketportal"));
}

/// Whoever takes a match away here goes on with the one next to it, and that
/// is where the window ends. What a sync takes away picks nothing.
#[test]
fn the_neighbor_of_a_match_that_is_gone_counts_only_by_hand() {
    for by_hand in [true, false] {
        let mut window = open(consultant());
        window.go_to(Place::Favorites);
        window.search("nhq");
        assert_eq!(window.titles(), ["NHQ 100", "NHQ 100"]);
        let gone = window.vm.selected().expect("a match").clone();
        window.vm.pick(&gone);
        window.refresh();
        if by_hand {
            window.vm.takes_away(&gone);
        }
        window
            .change(|document| document.delete_entry(gone.as_str()))
            .expect("deleted");
        window.refresh();
        let next = place_with_the_match(&window);
        window.search("");
        let after = if by_hand { next } else { Place::Favorites };
        assert_eq!(*window.vm.place(), after, "by hand: {by_hand}");
        assert_eq!(window.vm.selected().is_some(), by_hand);
    }
}

/// What a sync brings while somebody clears the search counts already: the
/// folder is folded away by then, or has a row now.
#[test]
fn a_search_ends_at_a_row_that_is_there_now() {
    for (was_folded, row) in [(false, "Reisen"), (true, "Japan")] {
        let mut window = open(around_the_world());
        let trips = window.folder("Reisen");
        let trips = trips.group_id().expect("the id of a folder").to_string();
        window
            .change(|document| document.set_group_expanded(&trips, !was_folded))
            .expect("changed");
        window.go_to(Place::Favorites);
        window.search("ryokan");
        window.pick("Japan/Ryokan Kyoto");
        window
            .change(|document| document.set_group_expanded(&trips, was_folded))
            .expect("changed");
        window.search("");
        assert_eq!(marked(&window), [row], "folded before: {was_folded}");
        assert_eq!(*window.vm.place(), window.folder(row));
    }
}

/// The picked match goes to the trash, by a sync, just as somebody clears the
/// search. There is no folder to go to then.
#[test]
fn a_picked_match_in_the_trash_leads_nowhere() {
    let mut window = open(consultant());
    window.go_to(Place::Favorites);
    window.search("ticket");
    window.pick("Nordhafen AG/Ticketportal");
    let gone = window.key("Nordhafen AG/Ticketportal");
    window
        .change(|document| document.delete_entry(gone.as_str()))
        .expect("deleted");
    window.search("");
    assert_eq!(*window.vm.place(), Place::Favorites);
    assert_eq!(marked(&window), ["Favorites"]);
    assert_eq!(window.vm.selected(), None);
}
