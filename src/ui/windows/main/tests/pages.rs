//! What stands in the window when no entry does, and what a press there does.

use super::super::list::Says;
use super::*;
use crate::keepass::SaveTrouble;

/// A household has no word of a customer or a system anywhere, and a vault
/// without a folder has no zone for them.
#[gpui::test]
fn a_new_vault_has_one_button_and_return_presses_it(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    assert!(app.at(cx, "fp-welcome").is_some());
    assert!(app.at(cx, "fp-entry-list").is_none(), "no empty list");
    assert!(app.at(cx, "fp-sidebar").is_some(), "with its places");
    let focused = app.with(cx, |view, window, _| view.start_focus.is_focused(window));
    assert!(focused, "the button has the keyboard");
    app.keys(cx, "enter");
    let keystroke = gpui::Keystroke::parse("enter").expect("a key");
    app.see(cx).simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::AddEntry);
}

#[gpui::test]
fn no_favorites_leads_to_all_entries(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Garden").login("nora", "pw").add(root);
        }),
    );
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Favorites, window, cx);
    });
    assert!(app.at(cx, "fp-welcome").is_some());
    app.click_on(cx, "fp-quiet-verb");
    let place = app.view.read_with(cx, |view, _| view.vm.place().clone());
    assert_eq!(place, Place::AllItems);
    assert!(app.at(cx, "fp-entry-row").is_some());
}

/// The page says that nothing was found, so the head of the list does not say
/// "All 0" as well.
#[gpui::test]
fn a_search_without_a_match_has_no_heading(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h p");
    assert!(app.at(cx, "fp-kind-word").is_some());
    assert!(app.at(cx, "fp-list-voice").is_some(), "where it searched");
    app.keys(cx, "z z q");
    assert!(app.at(cx, "fp-shelf").is_some(), "the page without a match");
    assert!(app.at(cx, "fp-kind-word").is_none());
    assert!(app.at(cx, "fp-list-voice").is_none());
}

/// Ferris comes to the page without a match once the typing rests, and never
/// while a letter follows the other.
#[gpui::test]
fn ferris_waits_until_the_typing_rests(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f z z q");
    let rested = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.rested);
    assert!(app.at(cx, "fp-shelf").is_some(), "his room is there");
    assert!(app.at(cx, "fp-ferris").is_none(), "and he is not");
    app.wait(cx, Duration::from_millis(300));
    app.keys(cx, "z");
    app.wait(cx, Duration::from_millis(300));
    assert!(!rested(cx), "another letter came");
    assert!(app.at(cx, "fp-ferris").is_none());
    app.wait(cx, Duration::from_millis(150));
    assert!(rested(cx) && app.at(cx, "fp-ferris").is_some());
}

/// Whoever may have lost something does not want to be cheered up. The pages
/// he is on say the same without him while a save has failed, and he is back
/// once one works.
#[gpui::test]
fn ferris_stays_away_from_a_failed_save(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let ferris = |cx: &mut TestAppContext| app.at(cx, "fp-ferris").is_some();
    let go_to = |cx: &mut TestAppContext, place| {
        app.with(cx, |view, window, cx| view.go_to(place, window, cx));
    };
    assert!(ferris(cx));
    let portal = app.id(cx, "Ticket portal");
    // The folder of the vault does not exist.
    app.state.update(cx, |state, cx| {
        let starred = state.toggle_starred(portal.as_str(), cx);
        starred.expect("no star any more");
    });
    cx.run_until_parked();
    assert_eq!(app.shown(cx), None);
    assert!(!ferris(cx) && app.at(cx, "fp-blank-title").is_some());
    go_to(cx, Place::Favorites);
    assert!(app.at(cx, "fp-welcome").is_some() && !ferris(cx));
    app.keys(cx, "cmd-f z z q");
    app.wait(cx, Duration::from_millis(400));
    assert!(app.at(cx, "fp-axis-bare").is_some() && !ferris(cx));

    app.state.update(cx, |state, cx| {
        state.save_for_test(portal.in_vault().expect("open").vault);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(ferris(cx), "it is in the file now");
    app.keys(cx, "escape");
    assert!(ferris(cx));
}

/// The same in a vault without an entry.
#[gpui::test]
fn a_new_vault_that_was_not_saved_has_its_button(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    app.state.update(cx, |state, cx| {
        state.fail_save_for_test(SaveTrouble::NoRoom);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(app.at(cx, "fp-welcome").is_some());
    assert!(app.at(cx, "fp-main-action").is_some());
    assert!(app.at(cx, "fp-ferris").is_none());
    // Without a list only the foot of the sidebar can say it.
    app.click_on(cx, "fp-sync-line");
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
}

/// Ferris sits on one line. The first line of text below it has none of its
/// own: the two would lie next to each other and look like a thicker one.
#[gpui::test]
fn there_is_one_line_under_ferris(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f z z q");
    let shelf = app.at(cx, "fp-shelf").expect("his line");
    let first = app.at(cx, "fp-axis-bare").expect("a line without its own");
    let next = app.at(cx, "fp-axis-line").expect("the one after it");
    assert_eq!(first.top(), shelf.bottom());
    assert_eq!(next.top(), first.bottom());
}

/// While a dialog lies over the window, Tab stays in it. Everything behind it
/// can be seen at its sides, and a Return there would press it.
#[gpui::test]
fn tab_stays_in_the_dialog(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHD 200");
    let entry_id = key.as_str().to_string();
    let folder = app.state.read_with(cx, |state, _| {
        let browser = state.vault_browser().expect("a vault");
        browser.snapshot.root.id.clone()
    });
    let focused = |cx: &mut TestAppContext| app.with(cx, |_, window, cx| window.focused(cx));
    let tabs = |cx: &mut TestAppContext, key: &str| {
        (0..40)
            .filter_map(|_| {
                app.keys(cx, key);
                focused(cx)
            })
            .collect::<Vec<_>>()
    };
    let behind = tabs(cx, "tab");
    assert!(behind.len() > 5, "the window has its stops");
    for overlay in [
        Overlay::AddEntry,
        Overlay::EditEntry { entry_id },
        Overlay::AddGroup {
            parent_group_id: folder.clone(),
        },
        Overlay::RenameGroup { group_id: folder },
        Overlay::VaultSwitcher,
        Overlay::AddVault,
        Overlay::About,
        Overlay::WhatsNew {
            info: crate::update::UpdateInfo {
                version: "1.0.0".into(),
                notes: "- A new window".into(),
                pub_date: None,
                candidate_id: None,
                news: Vec::new(),
            },
        },
    ] {
        let name = format!("{overlay:?}");
        app.state
            .update(cx, |state, cx| state.open_overlay(overlay, cx));
        cx.run_until_parked();
        for key in ["tab", "shift-tab"] {
            for stop in tabs(cx, key) {
                assert!(!behind.contains(&stop), "{name}: {key} leaves it");
            }
        }
        app.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        cx.run_until_parked();
        assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    }
}

/// Tab goes from the search into the list, and past a list without a row.
#[gpui::test]
fn a_list_without_a_row_is_no_stop(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let in_list = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, _| view.list_focus.is_focused(window))
    };
    let goes_in = |cx: &mut TestAppContext| {
        (0..8).any(|_| {
            app.keys(cx, "tab");
            in_list(cx)
        })
    };
    app.keys(cx, "cmd-f n h q");
    assert!(goes_in(cx), "one match");
    app.keys(cx, "cmd-f z z q");
    assert!(!goes_in(cx), "none");
}

/// Every way out of the window's own screens leaves the keyboard in the
/// list: a dialog that closes, and an unlock.
#[gpui::test]
fn the_list_has_the_keyboard_when_nothing_else_has(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let in_list = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, _| view.list_focus.is_focused(window))
    };
    assert!(in_list(cx), "after unlocking");
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::About, cx));
    cx.run_until_parked();
    app.state.update(cx, |state, cx| {
        state.close_overlay(cx);
    });
    cx.run_until_parked();
    assert!(in_list(cx), "after a dialog");
    app.lock(cx);
    app.unlock(cx, "Work", consultant());
    assert!(in_list(cx), "after a lock");
}

/// The editor and the dialog of a folder are still the old ones. They lie
/// over this window as a dialog does and do not bring the old one with them;
/// only a screen of its own takes its place, below the strip.
#[gpui::test]
fn the_editor_lies_over_the_window(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHD 200");
    let entry_id = key.as_str().to_string();
    let folder = app.state.read_with(cx, |state, _| {
        let browser = state.vault_browser().expect("a vault");
        browser.snapshot.root.id.clone()
    });
    for overlay in [
        Overlay::AddEntry,
        Overlay::EditEntry { entry_id },
        Overlay::AddGroup {
            parent_group_id: folder,
        },
    ] {
        let name = format!("{overlay:?}");
        app.state
            .update(cx, |state, cx| state.open_overlay(overlay, cx));
        cx.run_until_parked();
        assert!(app.at(cx, "fp-main-window").is_some(), "{name}");
        assert!(app.at(cx, "shell-strip").is_none(), "{name}");
        app.keys(cx, "down");
        assert_eq!(app.shown(cx).as_ref(), Some(&key), "{name}: no key below");
        app.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        cx.run_until_parked();
    }
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
    cx.run_until_parked();
    assert!(app.at(cx, "fp-main-window").is_none(), "the settings");
    assert!(app.at(cx, "shell-strip").is_some(), "the settings");
}

/// The window that opens without the switch is the old one: no view, none of
/// its keys, no strip.
#[gpui::test]
fn without_the_switch_the_old_window_opens(cx: &mut TestAppContext) {
    assert!(!new_main_window(), "tests turn it on by hand");
    let app = panel_app(cx);
    assert!(app.see(cx).debug_bounds("fp-main-window").is_none());
    assert!(app.see(cx).debug_bounds("shell-strip").is_none());
}

fn panel_app(cx: &mut TestAppContext) -> OldWindow {
    use crate::ui::windows::panel::tests::{entry, open_app};
    OldWindow(open_app(cx, &[entry("Garden")]).main)
}

struct OldWindow(AnyWindowHandle);

impl OldWindow {
    fn see(&self, cx: &mut TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.0, cx)
    }
}

/// Without an entry on the page the head of the list says why the last save
/// failed, also with the sidebar hidden, and leads to the sheet with all of
/// it. The foot of the sidebar leads there too.
#[gpui::test]
fn a_failed_save_is_said_where_no_entry_is_shown(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.id(cx, "Ticket portal");
    let trouble = |cx: &mut TestAppContext| {
        app.with(cx, |view, _, cx| {
            matches!(view.says(cx), Some(Says::NotSaved(_)))
        })
    };
    assert!(!trouble(cx));
    // The folder of the vault does not exist.
    app.edit(cx, &key, |draft| draft.username = "n.weiss2".into());
    assert_eq!(app.shown(cx), None);
    assert!(trouble(cx));
    let leads_to_the_sheet = |cx: &mut TestAppContext, part| {
        let there = app.at(cx, part).expect(part);
        // The button is at the end of the line.
        app.click(cx, point(there.right() - px(16.), there.center().y));
        assert_eq!(app.overlay(cx), Overlay::NotSaved, "{part}");
        assert!(app.at(cx, "not-saved").is_some(), "{part}");
        assert!(app.at(cx, "fp-main-window").is_some(), "{part}: over it");
        app.keys(cx, "escape");
        assert_eq!(app.overlay(cx), Overlay::None, "{part}");
        let listens = app.with(cx, |view, window, _| view.list_focus.is_focused(window));
        assert!(listens, "{part}: the keyboard is back");
    };
    leads_to_the_sheet(cx, "fp-list-voice");
    let foot = |cx: &mut TestAppContext| app.at(cx, "fp-sync-line").is_some();
    assert!(!foot(cx), "the foot does not say it again");
    // It does while the line over the list says something else.
    app.with(cx, |view, _, cx| view.say("something else", cx));
    assert!(foot(cx) && !trouble(cx));
    leads_to_the_sheet(cx, "fp-sync-line");
    app.keys(cx, "down up");
    app.with(cx, |view, window, cx| {
        view.vm.pick_nothing();
        view.acted(window, cx);
    });
    assert!(trouble(cx) && !foot(cx));
    app.keys(cx, "ctrl-cmd-s");
    assert!(
        app.at(cx, "fp-sync-line").is_none(),
        "the sidebar is hidden"
    );
    assert!(trouble(cx));
    leads_to_the_sheet(cx, "fp-list-voice");
    // The page of an entry has room for all of it.
    app.pick(cx, "Mailbox");
    assert!(!trouble(cx), "said once");
    assert!(app.at(cx, "fp-notice").is_some());
    app.keys(cx, "ctrl-cmd-s");
    assert!(!foot(cx), "the page says it");
}

/// The keyboard in a list without a selected row shows on the first one, and
/// only when Tab or Escape led there. An arrow key selects that row. The list
/// has no ring around itself.
#[gpui::test]
fn tab_rings_the_first_row_and_not_the_list(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let ring = |cx: &mut TestAppContext| app.at(cx, "fp-focus-ring-inside");
    app.keys(cx, "ctrl-cmd-s ctrl-cmd-s");
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    assert_eq!(app.shown(cx), None);
    assert_eq!(ring(cx), None, "nobody came with Tab");

    app.keys(cx, "cmd-f");
    for _ in 0..12 {
        app.keys(cx, "tab");
        if app.with(cx, |view, window, _| view.list_focus.is_focused(window)) {
            break;
        }
    }
    let first = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("the list");
        list.keys().next().cloned().expect("an entry")
    });
    let row = ring(cx).expect("the ring");
    let list = app.at(cx, "fp-entry-list").expect("the list");
    assert!(row.contains(&app.row_of(cx, &first)), "on the first row");
    assert!(
        row.size.height < list.size.height / 2.,
        "and not around all"
    );
    assert_eq!(app.shown(cx), None, "nothing is selected yet");
    app.keys(cx, "down");
    assert_eq!(app.shown(cx), Some(first.clone()));

    // What was selected is gone, and nobody came with Tab since.
    app.with(cx, |view, window, cx| {
        view.vm.pick_nothing();
        view.settle(window, cx);
    });
    cx.run_until_parked();
    assert_eq!(ring(cx), None, "that was another time");

    app.keys(cx, "cmd-f");
    app.keys(cx, "escape");
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    assert_eq!(app.shown(cx), None);
    let row = ring(cx).expect("Escape led there as well");
    assert!(row.contains(&app.row_of(cx, &first)));
    app.lock(cx);
    app.unlock(cx, "Work", consultant());
    app.lock_screen_is_gone(cx);
    assert_eq!(ring(cx), None, "a vault that opens is calm");
}

/// The page says why the last save failed and has the button for another try.
/// The keyboard is back in the list after a click on it, and what stands
/// under the notice stays where it is.
#[gpui::test]
fn a_failed_save_is_tried_again_from_the_page(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "Ticket portal");
    assert_eq!(app.at(cx, "fp-notice"), None);
    // The folder of the vault does not exist.
    app.edit(cx, &key, |draft| draft.username = "n.weiss2".into());
    let failure = |cx: &mut TestAppContext| {
        let unsaved = app.state.read_with(cx, |state, _| state.unsaved_vaults());
        *unsaved.first().expect("a vault that waits")
    };
    let first = failure(cx);
    let places = |cx: &mut TestAppContext| {
        ["fp-notice", "fp-main-action"].map(|part| app.at(cx, part).expect(part))
    };
    let [notice, action] = places(cx);
    // The button stands beside the first line of the notice.
    let verb = point(notice.right() - px(16.), notice.top() + px(14.));
    app.click(cx, verb);
    assert!(
        !failure(cx).is_the_same_failure(&first),
        "nothing was tried"
    );
    assert_eq!(places(cx), [notice, action]);
    let listens = app.with(cx, |view, window, _| view.list_focus.is_focused(window));
    assert!(listens, "the keyboard went with the button");
}

/// A vault without an entry has no list that could say it. The foot of the
/// sidebar does, which that page always has beside it.
#[gpui::test]
fn a_failed_save_is_said_in_a_vault_without_an_entry(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            folder(root, "Work", |_| {});
        }),
    );
    assert!(app.view.read_with(cx, |view, _| view.starts()));
    assert!(app.at(cx, "fp-sync-line").is_none());
    let work = app.folder_id(cx, "Work");
    app.state.update(cx, |state, cx| {
        // The folder of the vault does not exist.
        state.rename_group(&work, "Club", cx).expect("a name");
    });
    cx.run_until_parked();
    app.click_on(cx, "fp-sync-line");
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
}
