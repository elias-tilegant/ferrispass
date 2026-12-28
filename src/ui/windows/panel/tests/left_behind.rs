//! What is open in the main window when a search goes on in another vault. The
//! panel lies over it, and whoever presses Return there does not see it. So
//! nothing that was typed is lost without a word, and nothing that was about
//! one vault acts on the next. An entry that is not saved is in
//! `other_vaults.rs`.

use ::keepass::db::MAX_GROUP_DEPTH;

use super::apps::sales;
use super::other_vaults::{finds_nothing, place, shown, unlocked};
use super::*;
use crate::app::Overlay;

/// See [`run_in_own_home`]. A vault that comes to the front is the first in the
/// list of recent vaults, which is a file.
fn own_home(test: &str) -> bool {
    run_in_own_home(module_path!(), test)
}

/// The names of the folders in the vault, which comes to the front for that.
fn folders(app: &Harness, cx: &mut TestAppContext, vault: &str) -> Vec<String> {
    app.state.update(cx, |state, cx| {
        assert!(state.switch_to_unlocked(&place(vault), cx));
    });
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let mut names = Vec::new();
        let mut look = vec![&vault.snapshot().root];
        while let Some(group) = look.pop() {
            for folder in group.groups.iter().filter(|folder| !folder.in_recycle_bin) {
                names.push(folder.name.clone());
                look.push(folder);
            }
        }
        names.sort();
        names
    })
}

/// "Work" is shown with a folder in it, and "Club" is unlocked besides.
fn two(cx: &mut TestAppContext) -> Harness {
    let customer = sales().in_folder(&["Customers"]);
    unlocked(cx, &[("Club", &[]), ("Work", &[customer])])
}

/// The panel goes on from "Work" to "Club".
fn goes_on(app: &Harness, cx: &mut TestAppContext) {
    let panel = finds_nothing(app, cx, "zzz");
    keys(cx, panel, "enter");
    assert_eq!(shown(app, cx), "Club");
}

/// Somebody was writing the name of a folder. A click on the other vault in
/// the sidebar would have kept it, and so does the panel: a new folder, another
/// name, and also under a dialog, where the name waits. The next vault gets
/// none of it.
#[gpui::test]
fn the_name_of_a_folder_goes_into_its_own_vault(cx: &mut TestAppContext) {
    if !own_home("the_name_of_a_folder_goes_into_its_own_vault") {
        return;
    }
    let app = two(cx);
    unsaved::begin_a_folder(cx, app.main, None, "Berlin");
    goes_on(&app, cx);
    assert!(!unsaved::is_naming(cx));
    assert_eq!(folders(&app, cx, "Work"), ["Berlin", "Customers"]);

    cx.update(close);
    unsaved::rename_a_folder(cx, app.main, "Customers", "Clients");
    goes_on(&app, cx);
    assert_eq!(folders(&app, cx, "Work"), ["Berlin", "Clients"]);

    cx.update(close);
    unsaved::begin_a_folder(cx, app.main, Some("Berlin"), "Mitte");
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::VaultSwitcher, cx)
    });
    cx.run_until_parked();
    assert!(unsaved::is_naming(cx), "it waits under the dialog");
    goes_on(&app, cx);
    assert_eq!(folders(&app, cx, "Work"), ["Berlin", "Clients", "Mitte"]);
    assert_eq!(folders(&app, cx, "Club"), [""; 0]);
}

/// Folders in folders, as deep as a vault may have them.
static DEEP: [&str; MAX_GROUP_DEPTH] = {
    let mut names = ["Folder"; MAX_GROUP_DEPTH];
    names[MAX_GROUP_DEPTH - 1] = "Deepest";
    names
};

/// The vault does not take the name. The panel does not go on then, for the
/// answer would go with the vault: it shows the main window, which says why.
#[gpui::test]
fn a_name_the_vault_does_not_take_keeps_it_in_front(cx: &mut TestAppContext) {
    if !own_home("a_name_the_vault_does_not_take_keeps_it_in_front") {
        return;
    }
    let deep = sales().in_folder(&DEEP);
    let app = unlocked(cx, &[("Club", &[]), ("Work", &[deep])]);
    unsaved::begin_a_folder(cx, app.main, Some("Deepest"), "Deeper");
    let panel = finds_nothing(&app, cx, "zzz");
    keys(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Work");
    assert!(!panel_is_open(cx));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(app.main));
    assert_eq!(window_says(cx)[0], Some(tr!("refused.too_deep")));

    // It was said. The next press goes on.
    goes_on(&app, cx);
}

/// The main window asks whether to delete an entry for good, and the next
/// vault is a copy of this one, with the same entry in its trash. The question
/// goes with its vault, and what answered it there does nothing here.
#[gpui::test]
fn a_question_about_deleting_goes_with_its_vault(cx: &mut TestAppContext) {
    if !own_home("a_question_about_deleting_goes_with_its_vault") {
        return;
    }
    let app = unlocked(cx, &[("Work", &[sales()])]);
    let id = app.id(cx, "Salesforce");
    let deleted = app
        .state
        .update(cx, |state, cx| state.delete_entry(&id, cx));
    assert!(deleted.is_ok());
    let copy = app.database(cx);
    app.state.update(cx, |state, _| state.park_for_test());
    app.put_database(cx, &place("Club").to_string_lossy(), copy);
    let in_trash = |cx: &mut TestAppContext, vault: &str| {
        app.state.update(cx, |state, cx| {
            assert!(state.switch_to_unlocked(&place(vault), cx));
        });
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            vault
                .snapshot()
                .find_entry(&id)
                .map(|entry| entry.in_recycle_bin)
        })
    };
    assert_eq!(in_trash(cx, "Work"), Some(true));

    unsaved::ask_to_delete(cx, app.main, &id);
    goes_on(&app, cx);
    assert!(!unsaved::asks_to_delete(cx));
    cx.update(close);
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    cx.simulate_keystrokes(app.main, "cmd-backspace enter");
    cx.run_until_parked();
    for vault in ["Club", "Work"] {
        assert_eq!(in_trash(cx, vault), Some(true), "{vault}");
    }
}
