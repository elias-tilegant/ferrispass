//! Other programs write a vault too, and a name in it can be empty or have
//! nothing in it that shows. A part of the window that is read out by its name
//! panics without one, so the words for "no name" have to get there first.

use super::menu::MenuKind;
use super::security::click;
use super::*;
use crate::app::OpenVaultId;
use crate::ui::vm::main::{EndDoes, SidebarItem};

/// Nothing, a space, a mark that turns the writing direction with a control
/// character, and a mark without a width.
const BLANK: [&str; 4] = ["", " ", "\u{202e}\u{7}", "\u{200b}"];

#[gpui::test]
fn a_field_without_a_name_does_not_end_the_app(cx: &mut TestAppContext) {
    let vault = vault(|root| {
        for (title, name) in [("Empty", ""), ("Unseen", "\u{202e}")] {
            new(title).login("nora", "pw").field(name, "417").add(root);
        }
    });
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "home down end");
    assert!(app.at(cx, "fp-sheet-entry").is_some());
}

/// Every name there is, one kind of blank after the other: of the vault, its
/// folders, tags, entries and fields.
fn nameless(blank: &str) -> VaultDocument {
    vault(|root| {
        for at in 0..2 {
            new(blank)
                .login(blank, "monkey12")
                .url(blank)
                .notes(blank)
                .tag(blank)
                .field(blank, "417")
                .secret(blank, "x")
                .field("Room", blank)
                .add(root);
            folder(root, blank, |folder_| {
                new(blank)
                    .login(blank, "monkey12")
                    .system(blank, blank)
                    .field("SAP_SID", if at == 0 { blank } else { "NHP" })
                    .field("SAP_LINE", blank)
                    .field("SAP_ROLE", blank)
                    .add(folder_);
                new(blank)
                    .login("nora", "monkey13")
                    .url("https://mail.example.org")
                    .field("REMOTE_CLIENT", blank)
                    .code()
                    .starred()
                    .add(folder_);
                folder(folder_, blank, |inner| {
                    new(blank).login("nora", "monkey13").add(inner);
                });
            });
        }
    })
}

impl App {
    /// Shows each entry of the list, and the menu of the last one.
    fn sees_all_of_the_list(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| view.focus_list(window, cx));
        self.keys(cx, "home down down down down down down down down end");
        if self.shown(cx).is_some() {
            self.open_menu(cx, MenuKind::Row);
            self.keys(cx, "down escape");
        }
    }
}

/// Somebody opens such a vault and looks at all of it. It stays open, and
/// whatever is drawn has a name.
#[gpui::test]
fn no_blank_name_ends_the_app(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    for blank in BLANK {
        AppState::share_for_test(&path(blank));
        app.unlock(cx, blank, nameless(blank));
        app.lock_screen_is_gone(cx);
        let places = |cx: &mut TestAppContext| -> Vec<Place> {
            app.view.read_with(cx, |view, _| {
                let rows = &view.vm.sidebar().expect("the places").rows;
                assert!(rows.iter().all(|row| !row.name.is_empty()), "{blank:?}");
                let places = rows.iter().filter_map(|row| match &row.item {
                    SidebarItem::Place(place) => Some(place.clone()),
                    _ => None,
                });
                places.collect()
            })
        };
        for place in places(cx) {
            app.with(cx, |view, window, cx| {
                view.go_to(place.clone(), window, cx);
            });
            app.sees_all_of_the_list(cx);
        }
        app.keys(cx, "cmd-f 4 1 7");
        app.sees_all_of_the_list(cx);
        app.keys(cx, "cmd-f escape");

        // What asks and what tells names the entry and the folder.
        let inside = places(cx)
            .into_iter()
            .find(|place| matches!(place, Place::Group(_)));
        app.with(cx, |view, window, cx| {
            view.go_to(inside.expect("a folder"), window, cx);
            view.focus_list(window, cx);
        });
        app.keys(cx, "home cmd-backspace");
        app.with(cx, |view, window, cx| {
            view.go_to(Place::Trash, window, cx);
        });
        app.sees_all_of_the_list(cx);
        app.keys(cx, "cmd-backspace");
        assert!(app.at(cx, "fp-main-action").is_some(), "it asks");

        app.go_to_security(cx);
        app.sees_all_of_the_list(cx);
        app.with(cx, |view, window, cx| {
            let vault = view.session.expect("an open vault").session();
            let vault = OpenVaultId::of(vault).expect("an open vault");
            view.state.update(cx, |state, cx| {
                let today = chrono::Local::now().date_naive();
                state.set_last_day(vault, Some(today), cx).expect("kept");
            });
            view.press_end(EndDoes::SomeoneLeaves, &click(), window, cx);
        });
        app.sees_all_of_the_list(cx);

        app.keys(cx, "cmd-o");
        assert_eq!(app.overlay(cx), Overlay::VaultSwitcher);
        app.keys(cx, "escape");
        app.state.update(cx, |state, cx| {
            let vault = state.open_vault().expect("an open vault").id();
            state.save_for_test(OpenVaultId::of(vault.session()).expect("an open vault"));
            cx.notify();
        });
        app.lock(cx);
        assert!(!app.is_open(cx), "{blank:?}");
    }
}
