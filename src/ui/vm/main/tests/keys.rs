//! What is selected, what the keys may do with it, and what ends by itself.

use std::time::{Duration, Instant};

use super::*;

// ------------------------------------------------------ what is selected --

#[test]
fn nothing_is_selected_when_a_vault_opens() {
    let window = open(consultant());
    assert_eq!(window.vm.selected(), None);
    assert!(matches!(window.page(), Page::NothingSelected(_)));
}

/// Who deletes an entry goes on with the one next to it. One that a sync puts
/// there is another matter, and the view has to know which it was.
#[test]
fn a_deleted_entry_gives_way_to_its_neighbor() {
    let mut window = open(consultant());
    let now = Instant::now();
    window.go_to_folder("Nordhafen AG");
    window.pick("Nordhafen AG/NHD 100");
    let key = window.key("Nordhafen AG/NHD 100");
    window.vm.was_deleted(&key, now);
    window.delete("Nordhafen AG/NHD 100");
    assert_eq!(window.selected_title().as_deref(), Some("NHQ 100"));
    assert!(window.vm.is_picked());
    let action = window.entry().action.clone().expect("an action");
    assert!(action.takes_return());
    assert!(window.vm.reveal(FieldId::Password, RevealBy::Key, now));

    window.delete("Nordhafen AG/NHQ 100");
    assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
    assert!(!window.vm.is_picked());
    window.vm.step(1);
    window.refresh();
    assert!(window.vm.is_picked());
}

/// The button has the Return key on it wherever Return acts, in the trash too.
#[test]
fn a_button_takes_return_exactly_when_return_acts() {
    let mut window = open(consultant());
    window.delete("Postfach");
    window.delete("Nordhafen AG/mw-db02");
    window.go_to(Place::Trash);
    let key = window.key("trash/mw-db02");
    window.vm.pick(&key);
    window.refresh();
    let agree = |window: &mut Window| {
        let action = window.entry().action.clone().expect("an action");
        let run = matches!(
            window.vm.press(PressedBy::Return, Instant::now()),
            Press::Run(..)
        );
        assert_eq!(action.takes_return(), run);
        assert_eq!(action.reason.is_none(), run);
        run
    };
    assert!(agree(&mut window));
    window
        .change(|document| document.delete_entry_permanent(key.as_str()))
        .expect("deleted");
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("Postfach"));
    assert!(agree(&mut window));
}

#[test]
fn the_neighbor_of_the_last_row_is_the_one_above() {
    let mut window = open(consultant());
    window.go_to_folder("Nordhafen AG");
    window.pick("Nordhafen AG/Wartungsfenster");
    window.delete("Nordhafen AG/Wartungsfenster");
    assert_eq!(window.selected_title().as_deref(), Some("mw-db02"));

    window.go_to(Place::Favorites);
    window.pick("Nordhafen AG/NHP 100");
    window.delete("Nordhafen AG/NHP 100");
    assert_eq!(
        window.vm.selected(),
        None,
        "nothing is left to stand next to"
    );
    assert_eq!(*window.page(), Page::NoFavorites);
}

#[test]
fn two_entries_that_go_at_once_leave_the_next_one_that_stays() {
    let mut window = open(consultant());
    window.go_to_folder("Nordhafen AG");
    window.pick("Nordhafen AG/NHD 100");
    let gone = [
        window.key("Nordhafen AG/NHD 100"),
        window.key("Nordhafen AG/NHQ 100"),
    ];
    window.change(|document| {
        for key in &gone {
            document.delete_entry(key.as_str()).expect("deleted");
        }
    });
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
}

/// A sync moved the entry to another folder, or somebody took its star. It
/// is the same entry, so it stays on the page and stays picked, although
/// the list has no row for it any more.
#[test]
fn an_entry_that_moves_stays_selected_and_picked() {
    let mut window = open(consultant());
    window.go_to_folder("Nordhafen AG");
    window.pick("Nordhafen AG/NHP 100");
    let key = window.key("Nordhafen AG/NHP 100");
    let Place::Group(brenner) = window.folder("Brenner GmbH") else {
        panic!("no folder");
    };
    window
        .change(|document| document.move_entry(key.as_str(), &brenner))
        .expect("moved");
    window.refresh();
    assert_eq!(window.vm.selected(), Some(&key));
    assert!(window.vm.is_picked());
    assert_eq!(window.list().row(&key), None);
    assert_eq!(window.entry().folder.as_deref(), Some("Brenner GmbH"));
}

#[test]
fn an_edited_entry_stays_selected() {
    let mut window = open(consultant());
    window.pick("Nordhafen AG/NHP 100");
    let key = window.key("Nordhafen AG/NHP 100");
    window
        .change(|document| document.toggle_starred(key.as_str()))
        .expect("changed");
    assert!(window.refresh().page);
    assert_eq!(window.vm.selected(), Some(&key));
    assert!(window.vm.is_picked());
    assert!(!window.entry().starred);
}

#[test]
fn another_place_keeps_the_selection_only_when_it_lists_it() {
    let mut window = open(consultant());
    window.pick("Nordhafen AG/NHP 100");
    window.go_to(Place::Favorites);
    assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
    assert!(window.vm.is_picked());
    window.go_to_folder("Brenner GmbH");
    assert_eq!(window.vm.selected(), None);
}

#[test]
fn a_folder_that_is_gone_gives_way_to_all_entries() {
    let mut window = open(consultant());
    window.go_to_folder("Brenner GmbH");
    let Place::Group(id) = window.vm.place().clone() else {
        panic!("no folder");
    };
    window
        .change(|document| document.delete_group(&id))
        .expect("deleted");
    window.refresh();
    assert_eq!(*window.vm.place(), Place::AllItems);
}

#[test]
fn arrow_keys_walk_over_the_heads_and_stop_at_both_ends() {
    let mut window = open(consultant());
    let mut step = |delta| {
        window.vm.step(delta);
        window.refresh();
        (
            window.selected_title().expect("selected"),
            window.vm.is_picked(),
        )
    };
    assert_eq!(step(1), ("NHQ 100".into(), true));
    assert_eq!(step(1), ("NHP 100".into(), true));
    assert_eq!(step(1), ("Nordhafen VPN".into(), true), "over a head");
    assert_eq!(step(-1), ("NHP 100".into(), true));
    assert_eq!(step(-1), ("NHQ 100".into(), true));
    assert_eq!(step(-1), ("NHQ 100".into(), true));
    window.vm.pick_last();
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("Postfach"));
    window.vm.step(1);
    assert_eq!(window.selected_title().as_deref(), Some("Postfach"));
    window.vm.pick_first();
    assert_eq!(window.selected_title().as_deref(), Some("NHQ 100"));
}

#[test]
fn a_neighbor_in_the_system_line_opens_without_leaving_the_list() {
    let mut window = open(consultant());
    window.go_to(Place::Favorites);
    window.pick("Nordhafen AG/NHP 100");
    let quality = window.entry().line.as_ref().expect("a line").stops[1].systems[0]
        .key
        .clone();
    window.vm.pick(&quality);
    window.refresh();
    assert_eq!(window.entry().title, "NHQ 100");
    assert_eq!(*window.vm.place(), Place::Favorites);
    assert_eq!(window.titles(), ["NHP 100"]);

    window.vm.pick(&EntryKey::new(Default::default(), "nobody"));
    assert_eq!(window.vm.selected(), Some(&quality));
}

#[test]
fn an_entry_shown_from_elsewhere_is_found_wherever_it_is() {
    let mut window = open(consultant());
    window.go_to_folder("Brenner GmbH");
    window.search("vpn");
    let key = window.key("Nordhafen AG/NHP 100");
    window
        .vm
        .show_entry(&window.state, &window.around, key.as_str());
    assert_eq!(*window.vm.place(), Place::AllItems);
    assert_eq!(window.vm.query(), "");
    assert_eq!(window.entry().key, key);
    assert!(window.vm.is_picked());

    let key = window.delete("Postfach");
    window
        .vm
        .show_entry(&window.state, &window.around, key.as_str());
    assert_eq!(*window.vm.place(), Place::Trash);

    window
        .vm
        .show_entry(&window.state, &window.around, "nobody");
    assert_eq!(window.vm.selected(), Some(&key), "nothing to show");
}

/// The last place comes back with its vault, and nothing else does.
#[test]
fn a_vault_comes_back_to_its_last_place_and_forgets_the_rest() {
    let mut window = open(consultant());
    window.go_to_folder("Brenner GmbH");
    let place = window.vm.place().clone();
    window.search("nhp");
    window.pick("Brenner GmbH/NHP 100");
    assert!(
        window
            .vm
            .reveal(FieldId::Password, RevealBy::Button, Instant::now())
    );
    let document = window.state.document_for_test().database().clone();

    window.state.park_for_test();
    assert!(window.refresh().any());
    assert!(window.vm.sidebar().is_none());
    assert!(window.vm.list().is_none());
    assert!(window.vm.page().is_none());
    assert_eq!(window.vm.selected(), None);
    assert_eq!(window.vm.query(), "");
    assert_eq!(window.vm.revealed(Instant::now()), None);
    assert!(!window.refresh().any(), "closed is closed");

    let snapshot = snapshot_from_database(&document);
    window.state.open_for_test(
        PathBuf::from(VAULT),
        VaultDocument::new(document, snapshot, "pw".into(), None),
    );
    window.refresh();
    assert_eq!(*window.vm.place(), place);
    assert_eq!(window.vm.selected(), None);

    // Another vault straight after it, without a moment in between.
    window
        .state
        .open_for_test(PathBuf::from(OTHER_VAULT), household());
    window.refresh();
    assert_eq!(*window.vm.place(), Place::AllItems);
    assert_eq!(window.titles().len(), 7);
}

/// A tag is what somebody wrote into the vault, so none is kept over a lock.
/// One that no entry has any more is no place.
#[test]
fn a_tag_is_no_place_to_come_back_to() {
    let mut window = open(vault(|root| {
        // A star is a tag like any other in the file.
        for title in ["Portal", "Router"] {
            new(title).login("nora").starred().add(root);
        }
        new("Postfach").login("nora").add(root);
    }));
    let tag = || Place::Tag(FAVORITE_TAG.into());
    window.go_to(tag());
    assert_eq!(window.titles(), ["Portal", "Router"]);
    window.delete("Portal");
    assert_eq!(*window.vm.place(), tag(), "one is left");
    window.delete("Router");
    assert_eq!(*window.vm.place(), Place::AllItems);

    window
        .change(|document| {
            let id = document.snapshot().trashed_entries()[0].id.clone();
            document.restore_entry(&id)
        })
        .expect("restored");
    window.go_to(tag());
    window.state.park_for_test();
    window.refresh();
    assert!(window.vm.places.is_empty(), "nothing of it is left");
}

/// A copy of a vault has the same entries under the same ids. What somebody
/// picked, saw and agreed to in the one says nothing about the other.
#[test]
fn another_copy_of_the_same_vault_starts_anew() {
    let mut window = open(consultant());
    let copy = window.state.document_for_test().database().clone();
    let key = window.key("Nordhafen AG/NHP 100");
    let start = Instant::now();
    let later = start + Duration::from_secs(1);
    window.pick("Nordhafen AG/NHP 100");
    assert_eq!(window.vm.press(PressedBy::Return, start), Press::Asked);
    window.refresh();
    window.vm.question_drawn(start);
    let run = Press::Run(key.clone(), Does::SignIn);
    assert_eq!(window.vm.press(PressedBy::Return, later), run);
    assert_eq!(window.vm.press(PressedBy::Return, later), run, "once");
    assert!(window.vm.reveal(FieldId::Password, RevealBy::Button, start));
    window.vm.was_deleted(&key, start);

    // No refresh in between: nobody sees the moment without a vault.
    let snapshot = snapshot_from_database(&copy);
    window.state.open_for_test(
        PathBuf::from(OTHER_VAULT),
        VaultDocument::new(copy, snapshot, "pw".into(), None),
    );
    window.refresh();
    assert_eq!(window.vm.selected(), None);
    assert_eq!(window.vm.revealed(start), None);
    assert_eq!(window.vm.next_end(), None);
    assert_eq!(window.vm.press(PressedBy::Return, later), Press::Nothing);
    window.pick("Nordhafen AG/NHP 100");
    assert_eq!(window.entry().key.as_str(), key.as_str(), "the same id");
    assert_eq!(
        window.vm.press(PressedBy::Return, later),
        Press::Asked,
        "this one is another production system"
    );
}

// ------------------------------------------------- after a search --

/// Nobody picks an entry by deleting it. After the search it is not there.
#[test]
fn an_entry_deleted_during_a_search_does_not_come_back_with_its_end() {
    let mut window = open(consultant());
    window.pick("Postfach");
    window.search("ticket");
    window.delete("Postfach");
    window.vm.clear_search();
    window.refresh();
    assert_eq!(window.vm.selected(), None);
    assert!(matches!(window.page(), Page::NothingSelected(_)));
}

#[test]
fn a_search_starts_on_its_first_match_and_ends_where_it_began() {
    let mut window = open(consultant());
    window.pick("Postfach");
    window.search("ticket");
    assert_eq!(window.selected_title().as_deref(), Some("Ticketportal"));
    assert!(!window.vm.is_picked());
    window.search("vpn");
    assert_eq!(window.selected_title().as_deref(), Some("Nordhafen VPN"));
    window.search("no such thing");
    assert_eq!(window.vm.selected(), None);
    window.vm.clear_search();
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("Postfach"));
    assert!(window.vm.is_picked());

    // What was picked among the matches is what the search was for.
    window.search("ticket");
    window.vm.step(1);
    window.pick("Nordhafen AG/Ticketportal");
    window.vm.clear_search();
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("Ticketportal"));

    // It stays in a place without it, and an arrow key goes into the list.
    window.go_to(Place::Favorites);
    assert_eq!(window.vm.selected(), None);
    window.search("ticket");
    window.vm.step(-1);
    window.vm.clear_search();
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("Ticketportal"));
    let ticket = window.vm.selected().expect("an entry");
    assert!(window.list().row(ticket).is_none());
    window.vm.step(1);
    window.refresh();
    assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
}

/// "nhp" and Return: the first match behaves like any other entry. The
/// button takes Return, Return asks, and the next one signs in. "nhp" and
/// one Return must not end in a customer's production.
#[test]
fn return_after_a_search_asks_in_production() {
    in_german(|| {
        let mut window = open(consultant());
        window.search("nhp");
        assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
        assert!(!window.vm.is_picked());
        let action = window.entry().action.clone().expect("an action");
        assert!(action.takes_return());
        assert_eq!(action.reason, None);

        let start = Instant::now();
        assert_eq!(window.vm.press(PressedBy::Return, start), Press::Asked);
        window.refresh();
        let action = window.entry().action.clone().expect("an action");
        assert_eq!(action.label, "Trotzdem in NHP 100 anmelden");
        assert!(action.takes_return());
        window.vm.question_drawn(start);
        let soon = start + Duration::from_millis(299);
        assert_eq!(window.vm.press(PressedBy::Return, soon), Press::Nothing);
        let key = window.key("Nordhafen AG/NHP 100");
        let run = Press::Run(key, Does::SignIn);
        let later = start + Duration::from_millis(300);
        assert_eq!(window.vm.press(PressedBy::Return, later), run);

        // Once per system, for another search as well.
        window.search("nordhafen nhp");
        assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
        assert_eq!(window.vm.press(PressedBy::Return, later), run);
    });
}

/// A Return that was meant for the text must never sign in by itself. So
/// nothing that is typed after the question leaves it open, not even a space
/// that changes no match, and the first match starts without one.
#[test]
fn typing_on_closes_the_question() {
    for typed in ["nhp ", "nhp 1", "nh", "nhp nordhafen", ""] {
        let mut window = open(consultant());
        window.search("nhp");
        let start = Instant::now();
        assert_eq!(window.vm.press(PressedBy::Return, start), Press::Asked);
        window.refresh();
        window.vm.question_drawn(start);

        window.vm.set_query(typed);
        assert!(!window.vm.asks(), "{typed:?}, before it is drawn");
        window.refresh();
        if let Some(page) = window.page().entry() {
            assert_eq!(page.question, None, "{typed:?}");
        }
        window.search("nhp");
        let later = start + Duration::from_secs(5);
        assert_eq!(
            window.vm.press(PressedBy::Return, later),
            Press::Asked,
            "{typed:?}: it asks again"
        );
    }

    // The kinds of the list are part of what is searched for.
    let mut window = open(consultant());
    window.search("nhp");
    let now = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, now), Press::Asked);
    window.vm.narrow(Some(Narrow::Kind(ListKind::Sap)));
    assert!(!window.vm.asks());
}

#[test]
fn return_after_a_search_acts_at_once_outside_production() {
    let mut window = open(consultant());
    window.search("nhd");
    let key = window.key("Nordhafen AG/NHD 100");
    assert!(!window.vm.is_picked());
    assert_eq!(
        window.vm.press(PressedBy::Return, Instant::now()),
        Press::Run(key, Does::SignIn)
    );
}

/// The production in a protected field asks as well.
#[test]
fn a_protected_production_role_asks_too() {
    let mut window = open(vault(|root| {
        new("NHD 100")
            .login("N.WEISS")
            .server("nhd.example")
            .secret("SAP_ROLE", "PRD")
            .add(root);
    }));
    window.search("nhd");
    let now = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, now), Press::Asked);
}

// ------------------------------------------- the question in production --

#[test]
fn the_first_sign_in_to_a_production_system_is_asked_about() {
    in_german(|| {
        let mut window = open(consultant());
        window.pick("Nordhafen AG/NHP 100");
        let key = window.key("Nordhafen AG/NHP 100");
        let start = Instant::now();
        assert_eq!(window.vm.press(PressedBy::Return, start), Press::Asked);
        assert!(window.refresh().page);
        let page = window.entry();
        assert_eq!(
            page.question,
            Some(ProductionQuestion {
                word: "Produktion:".into(),
                asks: "noch einmal \u{23ce} zum Anmelden".into(),
                about: "NHP 100 als N.WEISS".into(),
                says: "Du meldest dich in einem Produktivsystem an: Nordhafen AG, NHP, \
                       Mandant 100."
                    .into(),
            })
        );
        let action = page.action.as_ref().expect("an action");
        assert_eq!(action.label, "Trotzdem in NHP 100 anmelden");
        let second = page.second.as_ref().expect("a second action");
        assert_eq!(
            (second.does, second.label.as_ref()),
            (Does::Cancel, "Abbrechen")
        );

        // A Return that was on its way is no answer.
        window.vm.question_drawn(start);
        let soon = start + Duration::from_millis(299);
        assert_eq!(window.vm.press(PressedBy::Return, soon), Press::Nothing);
        assert!(window.vm.asks());
        let later = start + Duration::from_millis(300);
        let run = Press::Run(key, Does::SignIn);
        assert_eq!(window.vm.press(PressedBy::Return, later), run);
        window.refresh();
        assert_eq!(window.entry().question, None);
        assert_eq!(
            window.vm.press(PressedBy::Click, later),
            run,
            "once per system for as long as the vault is unlocked"
        );

        // Each production system asks for itself.
        window.pick("Nordhafen AG/BWP 200");
        assert_eq!(window.vm.press(PressedBy::Click, later), Press::Asked);
    });
}

/// The yes is for the system a sign-in goes to. A second entry for the same
/// one asks nothing, and an entry that leads to another system by now asks
/// again, whatever it is called.
#[test]
fn the_yes_belongs_to_the_system() {
    let mut window = open(vault(|root| {
        let system = |title: &str, user: &str| {
            new(title)
                .login(user)
                .server("nhp.example")
                .field("SAP_SID", "NHP")
                .field("SAP_CLIENT", "100")
        };
        system("NHP 100", "N.WEISS").add(root);
        system("Production, from the handover", "n.weiss").add(root);
        system("NHP 100, emergency", "FIREFIGHTER").add(root);
    }));
    let start = Instant::now();
    let later = start + Duration::from_secs(1);
    let mut asks = |title: &str| {
        window.pick(title);
        let asks = window.vm.press(PressedBy::Return, start) == Press::Asked;
        if asks {
            window.refresh();
            window.vm.question_drawn(start);
            let yes = window.vm.press(PressedBy::Return, later);
            assert!(matches!(yes, Press::Run(_, Does::SignIn)), "{title}");
        }
        asks
    };
    assert!(asks("NHP 100"));
    assert!(!asks("NHP 100"));
    assert!(!asks("Production, from the handover"), "the same system");
    assert!(asks("NHP 100, emergency"), "another user");
}

/// A click on the button is on the thing it means, so it picks the entry a
/// search only suggested, and Return can answer what the click asked.
#[test]
fn the_question_after_a_click_takes_return() {
    let mut window = open(consultant());
    window.search("nhp");
    let key = window.vm.selected().expect("a suggestion").clone();
    assert!(!window.vm.is_picked());
    let start = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Click, start), Press::Asked);
    window.refresh();
    window.vm.question_drawn(start);
    let page = window.entry();
    assert!(page.question.is_some());
    let action = page.action.as_ref().expect("an action");
    assert!(action.takes_return());
    assert_eq!(action.reason, None);
    assert!(window.vm.is_picked());
    let later = start + Duration::from_millis(300);
    assert_eq!(
        window.vm.press(PressedBy::Return, later),
        Press::Run(key, Does::SignIn)
    );
}

/// Return asks about an entry nobody has picked, the first match of a search
/// or the one a sync has put there, and the answer comes with the mouse or
/// from VoiceOver. It is the answer to that question, and picks the entry.
#[test]
fn a_click_answers_what_return_has_asked() {
    for by_a_sync in [false, true] {
        let mut window = open(consultant());
        if by_a_sync {
            window.go_to_folder("Nordhafen AG");
            window.pick("Nordhafen AG/NHQ 100");
            window.delete("Nordhafen AG/NHQ 100");
        } else {
            window.search("nhp nordhafen");
        }
        assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
        assert!(!window.vm.is_picked());
        let key = window.vm.selected().expect("an entry").clone();
        let start = Instant::now();
        assert_eq!(window.vm.press(PressedBy::Return, start), Press::Asked);
        window.refresh();
        window.vm.question_drawn(start);
        let early = start + Duration::from_millis(299);
        assert_eq!(window.vm.press(PressedBy::Click, early), Press::Nothing);
        window.refresh();
        assert!(window.vm.asks(), "the question stays");
        let later = start + Duration::from_millis(300);
        assert_eq!(
            window.vm.press(PressedBy::Click, later),
            Press::Run(key, Does::SignIn),
            "by a sync: {by_a_sync}"
        );
        assert!(window.vm.is_picked());
    }
}

/// A question belongs to what was on the screen. Another place ends it, also
/// one that lists the same entry, and the place that is shown already does
/// not.
#[test]
fn another_place_takes_the_question_back() {
    let mut window = open(consultant());
    let folder = window.folder("Nordhafen AG");
    for to in [folder, Place::Favorites] {
        window.go_to(Place::AllItems);
        window.pick("Nordhafen AG/NHP 100");
        let now = Instant::now();
        assert_eq!(window.vm.press(PressedBy::Return, now), Press::Asked);
        window.refresh();
        window.vm.question_drawn(now);
        window.go_to(Place::AllItems);
        assert!(window.vm.asks(), "nothing has changed");
        window.go_to(to);
        assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
        assert!(!window.vm.asks() && window.entry().question.is_none());
        let later = now + Duration::from_secs(1);
        assert_eq!(window.vm.press(PressedBy::Return, later), Press::Asked);
        window.vm.answer_no();
    }
}

/// A button that lacks something does nothing, so a click on it picks
/// nothing either.
#[test]
fn a_click_that_does_nothing_picks_nothing() {
    let mut window = open(vault(|root| {
        new("NHP 100").user("N.WEISS").add(root);
    }));
    window.search("nhp");
    let now = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Click, now), Press::Nothing);
    assert!(!window.vm.is_picked());
}

#[test]
fn the_question_goes_with_the_entry_it_was_about() {
    let mut window = open(consultant());
    let now = Instant::now();
    let ask = |window: &mut Window| {
        window.pick("Nordhafen AG/NHP 100");
        assert_eq!(window.vm.press(PressedBy::Click, now), Press::Asked);
        window.refresh();
        assert!(window.entry().question.is_some());
    };
    ask(&mut window);
    window.vm.answer_no();
    window.refresh();
    assert_eq!(window.entry().question, None);

    ask(&mut window);
    window.pick("Postfach");
    assert!(!window.vm.asks());
    window.pick("Nordhafen AG/NHP 100");
    assert_eq!(window.entry().question, None);

    ask(&mut window);
    window.search("nhp nordhafen");
    assert!(!window.vm.asks(), "a search starts anew");

    window.vm.clear_search();
    ask(&mut window);
    window.delete("Nordhafen AG/NHP 100");
    assert!(!window.vm.asks());
}

#[test]
fn a_button_that_lacks_something_does_nothing() {
    let mut window = open(consultant());
    window.pick("Brenner GmbH/NHQ 100");
    let now = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Click, now), Press::Nothing);
    window.pick("Nordhafen AG/Wartungsfenster");
    assert_eq!(window.vm.press(PressedBy::Click, now), Press::Nothing);
}

/// The page is what the person saw. Between a change and the next drawing a
/// press means nothing.
#[test]
fn a_press_acts_only_on_the_entry_the_page_shows() {
    let mut window = open(consultant());
    window.pick("Postfach");
    let other = window.key("Nordhafen AG/NHD 100");
    window.vm.pick(&other);
    let now = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, now), Press::Nothing);
    assert!(!window.vm.reveal(FieldId::Password, RevealBy::Button, now));
    window.refresh();
    assert_eq!(
        window.vm.press(PressedBy::Return, now),
        Press::Run(other, Does::SignIn)
    );
}

// ----------------------------------------------------------------- esc --

#[test]
fn esc_takes_back_one_thing_at_a_time_in_this_order() {
    let mut state = EscState {
        waiting_for_code: true,
        opened_since: false,
        popover: true,
        naming: true,
        question: true,
        editing: true,
        changed: true,
        versions: true,
        searching: true,
        in_list: false,
    };
    assert_eq!(esc(state), EscStep::StopWaiting);
    state.waiting_for_code = false;
    assert_eq!(esc(state), EscStep::ClosePopover);
    state.popover = false;
    assert_eq!(esc(state), EscStep::DropName);
    state.naming = false;
    assert_eq!(esc(state), EscStep::AnswerNo);
    state.question = false;
    assert_eq!(
        esc(state),
        EscStep::AskToSave,
        "a change is never thrown away"
    );
    state.changed = false;
    assert_eq!(esc(state), EscStep::LeaveEditor);
    state.editing = false;
    assert_eq!(esc(state), EscStep::LeaveVersions);
    state.versions = false;
    assert_eq!(esc(state), EscStep::ClearSearch);
    state.searching = false;
    assert_eq!(esc(state), EscStep::GoToList);
    state.in_list = true;
    assert_eq!(esc(state), EscStep::Nothing);
}

/// What was opened last goes first. A menu or a question that came after the
/// wait for a code lies over it.
#[test]
fn esc_closes_what_came_after_the_wait_first() {
    let mut state = EscState {
        waiting_for_code: true,
        opened_since: true,
        popover: true,
        searching: true,
        ..EscState::default()
    };
    assert_eq!(esc(state), EscStep::ClosePopover);
    (state.popover, state.question) = (false, true);
    assert_eq!(esc(state), EscStep::AnswerNo);
    (state.question, state.opened_since) = (false, false);
    assert_eq!(esc(state), EscStep::StopWaiting);
    state.waiting_for_code = false;
    assert_eq!(esc(state), EscStep::ClearSearch);
}

// ------------------------------------------------- what ends by itself --

#[test]
fn a_secret_is_shown_for_60_seconds_by_the_button_and_6_by_the_key() {
    let mut window = open(consultant());
    window.pick("Postfach");
    let key = window.key("Postfach");
    let start = Instant::now();
    for (by, seconds) in [(RevealBy::Key, 6), (RevealBy::Button, 60)] {
        window.vm.hide_secret();
        assert!(window.vm.reveal(FieldId::Password, by, start));
        let end = start + Duration::from_secs(seconds);
        let last = end - Duration::from_millis(1);
        assert_eq!(
            window
                .vm
                .revealed(last)
                .map(|shown| (&shown.key, &shown.field)),
            Some((&key, &FieldId::Password))
        );
        assert_eq!(window.vm.next_end(), Some(end));
        assert!(!window.vm.end(last));
        assert_eq!(
            window.vm.revealed(end),
            None,
            "also when the timer that should end it is late"
        );
        assert!(window.vm.end(end));
        assert_eq!(window.vm.next_end(), None);
    }
}

#[test]
fn a_short_look_does_not_cut_short_what_the_button_shows() {
    let mut window = open(consultant());
    window.pick("Postfach");
    let start = Instant::now();
    assert!(window.vm.reveal(FieldId::Password, RevealBy::Button, start));
    let later = start + Duration::from_secs(10);
    assert!(window.vm.reveal(FieldId::Password, RevealBy::Key, later));
    assert_eq!(window.vm.next_end(), Some(start + Duration::from_secs(60)));
    let late = start + Duration::from_secs(58);
    assert!(window.vm.reveal(FieldId::Password, RevealBy::Key, late));
    assert_eq!(window.vm.next_end(), Some(late + Duration::from_secs(6)));
}

#[test]
fn a_shown_secret_goes_with_its_entry() {
    let now = Instant::now();
    let shown = || {
        let mut window = open(consultant());
        window.pick("Postfach");
        assert!(window.vm.reveal(FieldId::Password, RevealBy::Button, now));
        window
    };
    let mut window = shown();
    window.pick("Nordhafen AG/Ticketportal");
    assert_eq!(window.vm.revealed(now), None);
    window.pick("Postfach");
    assert_eq!(window.vm.revealed(now), None, "and does not come back");

    let mut window = shown();
    window.search("postfach");
    assert_eq!(window.vm.revealed(now), None, "a search starts anew");

    let mut window = shown();
    window.delete("Postfach");
    assert_eq!(window.vm.revealed(now), None);

    let mut window = shown();
    window.state.park_for_test();
    window.refresh();
    assert_eq!(window.vm.revealed(now), None, "locked");
}

#[test]
fn only_what_is_hidden_can_be_shown() {
    let mut window = open(consultant());
    let now = Instant::now();
    window.pick("Nordhafen AG/Ticketportal");
    let mut reveal = |field| window.vm.reveal(field, RevealBy::Button, now);
    assert!(reveal(FieldId::Password));
    assert!(reveal(FieldId::Code));
    assert!(!reveal(FieldId::User));
    assert!(!reveal(FieldId::Custom("nobody".into())));
    window.pick("Nordhafen AG/Wartungsfenster");
    assert!(!window.vm.reveal(FieldId::Password, RevealBy::Button, now));
}

#[test]
fn an_entry_can_be_taken_back_for_8_seconds() {
    let mut window = open(consultant());
    window.pick("Postfach");
    let start = Instant::now();
    let key = window.key("Postfach");
    let delete = |window: &mut Window| {
        window.vm.was_deleted(&key, start);
        window.delete("Postfach");
    };
    delete(&mut window);
    let last = start + Duration::from_millis(7_999);
    let end = start + Duration::from_secs(8);
    assert_eq!(window.vm.next_end(), Some(end));
    assert_eq!(window.vm.undoable(last), Some(&key));
    assert_eq!(window.vm.undoable(end), None);
}

/// Three in a row come back one after another, the last one first, and each
/// that comes back leaves as much time for the one before it.
#[test]
fn entries_are_taken_back_one_after_another() {
    let mut window = open(consultant());
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let paths = [
        "Postfach",
        "Nordhafen AG/mw-db02",
        "Nordhafen AG/Ticketportal",
    ];
    let keys = paths.map(|path| window.key(path));
    for (path, second) in paths.into_iter().zip([0, 7, 14]) {
        window.vm.was_deleted(&window.key(path), at(second));
        window.delete(path);
    }
    let mut back = |key: &EntryKey, second| {
        window
            .change(|document| document.restore_entry(key.as_str()))
            .expect("restored");
        window.vm.was_restored(key, at(second));
        window.refresh();
        window.vm.undoable(at(second + 7)).cloned()
    };
    assert_eq!(back(&keys[2], 21).as_ref(), Some(&keys[1]));
    assert_eq!(back(&keys[1], 28).as_ref(), Some(&keys[0]));
    assert_eq!(back(&keys[0], 35), None);

    // One that was deleted long after the others stands alone.
    window.vm.was_deleted(&keys[0], at(40));
    window.delete("Postfach");
    window.vm.was_deleted(&keys[1], at(48));
    window.delete("Nordhafen AG/mw-db02");
    window
        .change(|document| document.restore_entry(keys[1].as_str()))
        .expect("restored");
    window.refresh();
    assert_eq!(window.vm.undoable(at(49)), None);
}

/// An offer that is over does not come back because of another entry, and one
/// that still stands gets no more time from it.
#[test]
fn another_entry_out_of_the_trash_changes_no_offer() {
    let mut window = open(consultant());
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let old = window.delete("Nordhafen AG/mw-db02");
    let deleted = window.key("Postfach");
    let restore = |window: &mut Window, now| {
        window
            .change(|document| document.restore_entry(old.as_str()))
            .expect("restored");
        window.vm.was_restored(&old, now);
        window.refresh();
    };
    window.vm.was_deleted(&deleted, start);
    window.delete("Postfach");
    restore(&mut window, at(4));
    assert_eq!(window.vm.undoable(at(7)), Some(&deleted));
    assert_eq!(window.vm.undoable(at(8)), None, "no more time");

    window.delete("Nordhafen AG/mw-db02");
    restore(&mut window, at(9));
    assert_eq!(window.vm.undoable(at(10)), None, "it was over");
    assert_eq!(window.vm.next_end(), None);
}

/// Only a vault that says so has its trash switched off. One that says nothing
/// gets a trash with its first deletion.
#[test]
fn the_vault_says_whether_its_trash_is_off() {
    for (enabled, off) in [(None, false), (Some(true), false), (Some(false), true)] {
        let mut database = keepass::Database::new();
        new("Postfach").login("nora").add(&mut database.root_mut());
        database.meta.recyclebin_enabled = enabled;
        let snapshot = snapshot_from_database(&database);
        let window = open(VaultDocument::new(database, snapshot, "pw".into(), None));
        assert_eq!(window.vm.trash_is_off(), off, "{enabled:?}");
    }
}

#[test]
fn an_entry_that_is_not_in_the_trash_cannot_be_taken_back() {
    let now = Instant::now();
    let deleted = || {
        let mut window = open(consultant());
        let key = window.delete("Postfach");
        window.vm.was_deleted(&key, now);
        assert!(window.vm.undoable(now).is_some());
        (window, key)
    };
    let (mut window, key) = deleted();
    window
        .change(|document| document.restore_entry(key.as_str()))
        .expect("restored");
    window.refresh();
    assert_eq!(window.vm.undoable(now), None, "it is back already");

    let (mut window, key) = deleted();
    window
        .change(|document| document.delete_entry_permanent(key.as_str()))
        .expect("deleted");
    window.refresh();
    assert_eq!(window.vm.undoable(now), None, "it is gone for good");

    let (mut window, _) = deleted();
    window.state.park_for_test();
    window.refresh();
    assert_eq!(window.vm.undoable(now), None, "locked");
}

#[test]
fn a_copy_is_said_in_one_place_only() {
    let mut window = open(consultant());
    window.pick("Postfach");
    let key = window.key("Postfach");
    assert_eq!(window.vm.copy_shown(&key), CopyShown::AtTheField);
    window.pick("Nordhafen AG/NHP 100");
    assert_eq!(window.vm.copy_shown(&key), CopyShown::InTheListHead);
}

/// The page asks in the words of quick access. The word it begins with stands
/// apart, so both languages need one.
#[test]
fn the_question_is_the_one_of_quick_access() {
    let ask = || {
        let (window, ..) = asked();
        let question = window.entry().question.clone().expect("a question");
        let ProductionQuestion { word, asks, .. } = question;
        assert!(word.ends_with(':'), "{word:?}");
        assert_eq!(
            format!("{word} {asks}"),
            crate::tr!("quick.question.sign_in", keys = "\u{23ce}").as_ref()
        );
    };
    in_german(ask);
    shown_in::with(Language::English, ask);
}

// ------------------------------- what the question belongs to --

/// The window with the question about Nordhafen's production system on it.
fn asked() -> (Window, EntryKey, Instant) {
    let mut window = open(consultant());
    window.pick("Nordhafen AG/NHP 100");
    let key = window.key("Nordhafen AG/NHP 100");
    let start = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, start), Press::Asked);
    window.refresh();
    assert!(window.entry().question.is_some());
    (window, key, start)
}

/// A hand that presses Return twice has not read what it answers. How long
/// the window took to draw the question does not count.
#[test]
fn a_question_nobody_saw_takes_no_answer() {
    let mut window = open(consultant());
    window.pick("Nordhafen AG/NHP 100");
    let key = window.key("Nordhafen AG/NHP 100");
    let start = Instant::now();
    let after = |millis| start + Duration::from_millis(millis);
    let press = |window: &mut Window, by, millis| window.vm.press(by, after(millis));
    assert_eq!(press(&mut window, PressedBy::Return, 0), Press::Asked);
    window.vm.question_drawn(after(100));
    assert_eq!(
        press(&mut window, PressedBy::Return, 500),
        Press::Nothing,
        "the page that was drawn does not have it yet"
    );
    window.refresh();
    for by in [PressedBy::Return, PressedBy::Click] {
        assert_eq!(
            press(&mut window, by, 600),
            Press::Nothing,
            "it was not drawn"
        );
    }
    window.vm.question_drawn(after(700));
    window.vm.question_drawn(after(900));
    assert_eq!(press(&mut window, PressedBy::Return, 999), Press::Nothing);
    assert_eq!(
        press(&mut window, PressedBy::Return, 1_000),
        Press::Run(key, Does::SignIn),
        "the first time it was drawn counts, not every frame"
    );
}

/// The question is about the entry as it was. After any change of it, of how
/// it was picked or of what signing in needs, it has to be asked again.
#[test]
fn a_change_takes_the_question_back() {
    let gone = |window: &mut Window, what: &str| {
        window.refresh();
        assert!(!window.vm.asks(), "{what}");
        assert_eq!(window.entry().question, None, "{what}");
        let second = window.entry().second.as_ref().map(|second| second.does);
        assert_ne!(second, Some(Does::Cancel), "{what}");
    };
    let set = |window: &mut Window, key: &EntryKey, name: &str, value: &str| {
        window
            .change(|document| {
                document.change_entry(key.as_str(), |draft| {
                    draft.custom_fields.retain(|field| field.key != name);
                    draft.custom_fields.push(crate::domain::CustomField {
                        key: name.into(),
                        value: value.into(),
                        protected: false,
                    });
                })
            })
            .expect("changed");
    };

    let (mut window, key, _) = asked();
    set(&mut window, &key, "SAP_HOST", "other.example");
    gone(&mut window, "another server");

    let (mut window, key, _) = asked();
    set(&mut window, &key, "SAP_HOST", "");
    gone(&mut window, "no server");
    let action = window.entry().action.clone().expect("an action");
    assert!(action.lacks.is_some());

    let (mut window, key, _) = asked();
    set(&mut window, &key, "SAP_ROLE", "DEV");
    gone(&mut window, "a development system by now");

    let (mut window, _, _) = asked();
    window.around.sap_gui = SapGui::Missing;
    gone(&mut window, "no SAP GUI");

    // Another search puts the same entry first.
    let mut window = open(consultant());
    window.search("nordhafen nh");
    window.pick("Nordhafen AG/NHP 100");
    let now = Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, now), Press::Asked);
    window.refresh();
    window.search("nordhafen nhp");
    assert_eq!(window.selected_title().as_deref(), Some("NHP 100"));
    gone(&mut window, "a suggestion");
}

// ------------------------------------------- a key of another vault --

/// A copy of a vault has the same entries under the same ids. A key that is
/// left from the one means nothing in the other, and nothing after a lock.
#[test]
fn a_key_of_another_vault_matches_nothing() {
    let mut window = open(consultant());
    let copy = window.state.document_for_test().database().clone();
    let key = window.key("Postfach");
    window.pick("Postfach");
    assert_eq!(window.vm.copy_shown(&key), CopyShown::AtTheField);
    let snapshot = snapshot_from_database(&copy);
    window.state.open_for_test(
        PathBuf::from(OTHER_VAULT),
        VaultDocument::new(copy, snapshot, "pw".into(), None),
    );
    window.refresh();
    let own = window.key("Postfach");
    assert_eq!(own.as_str(), key.as_str());
    assert_ne!(own, key);

    window.vm.pick(&key);
    assert_eq!(window.vm.selected(), None);
    window.pick("Postfach");
    assert_eq!(window.vm.copy_shown(&key), CopyShown::InTheListHead);
    assert_eq!(window.vm.copy_shown(&own), CopyShown::AtTheField);

    window.delete("Postfach");
    let now = Instant::now();
    window.vm.was_deleted(&key, now);
    assert_eq!(window.vm.undoable(now), None);
    window.vm.was_deleted(&own, now);
    assert_eq!(window.vm.undoable(now), Some(&own));
}
