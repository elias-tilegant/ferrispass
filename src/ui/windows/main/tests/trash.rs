//! Deleting, taking back, and what the keys do to an entry in the trash.

use gpui_component::input;

use super::menu::MenuKind;
use super::*;
use crate::app::LibrarySelection;
use crate::app::actions::{
    CopyUrl, DeleteEntry, DuplicateEntry, EditEntry, MoveEntryToGroup, PerformAutoTypeForSelected,
};
use crate::autotype::typer::fake::take_typed;
use crate::tr;

impl App {
    fn news(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.view.read_with(cx, |view, _| view.news.clone())
    }

    /// Whether the head of the list offers to take an entry back.
    fn offers_undo(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            matches!(view.says(cx), Some(list::Says::InTrash))
        })
    }

    /// Deletes the entry and shows it in the trash.
    fn show_in_trash(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        let key = self.pick(cx, title);
        self.keys(cx, "cmd-backspace");
        self.with(cx, |view, window, cx| {
            view.go_to(Place::Trash, window, cx);
            view.pick(&key, window, cx);
        });
        assert_eq!(self.shown(cx).as_ref(), Some(&key));
        key
    }

    fn used(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.update(cx, |state, cx| {
            state.select_library(LibrarySelection::RecentlyUsed, cx);
            let used = state.vault_browser().expect("a vault");
            let used = used.entries.iter();
            used.map(|entry| entry.title.clone()).collect()
        })
    }
}

/// The entry is on the screen, so silence would look like a key that is
/// broken. The head of the list says what to do first.
#[gpui::test]
fn a_key_says_why_it_does_nothing_in_the_trash(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.show_in_trash(cx, "NHQ 100");
    let why = tr!("main.action.restore_first");
    type Press = fn(&App, &mut TestAppContext);
    let keys: [(&str, Press); 11] = [
        ("copy the user", |app, cx| app.keys(cx, "cmd-c")),
        ("copy the password", |app, cx| app.keys(cx, "cmd-shift-c")),
        ("copy the code", |app, cx| app.keys(cx, "alt-cmd-c")),
        ("copy the address", |app, cx| app.dispatch(cx, &CopyUrl)),
        ("show the password", |app, cx| app.keys(cx, "cmd-y")),
        ("star", |app, cx| app.keys(cx, "cmd-d")),
        ("edit", |app, cx| app.dispatch(cx, &EditEntry)),
        ("move", |app, cx| app.dispatch(cx, &MoveEntryToGroup)),
        ("duplicate", |app, cx| app.dispatch(cx, &DuplicateEntry)),
        ("type", |app, cx| {
            app.dispatch(cx, &PerformAutoTypeForSelected);
        }),
        ("copy the user from the search", |app, cx| {
            app.keys(cx, "cmd-f cmd-c");
        }),
    ];
    for (name, press) in keys {
        app.view.update(cx, |view, _| view.news = None);
        press(&app, cx);
        assert_eq!(app.news(cx).as_ref(), Some(&why), "{name}");
        assert_eq!(app.copied(), None, "{name}");
        assert_eq!(app.overlay(cx), Overlay::None, "{name}");
        let now = cx.executor().now();
        let shows = app
            .view
            .read_with(cx, |view, _| view.vm.revealed(now).is_some());
        assert!(!shows, "{name}");
        assert_eq!(app.shown(cx).as_ref(), Some(&key), "{name}");
    }
    app.wait(cx, Duration::from_secs(4));
    assert_eq!(take_typed(), "", "no countdown ran");

    // It is where it goes already, so there is nothing to say.
    app.view.update(cx, |view, _| view.news = None);
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.news(cx), None);
}

/// A click on the sign of a line is meant, also in the trash. It does not
/// count as using the entry.
#[gpui::test]
fn a_click_copies_in_the_trash_and_uses_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.show_in_trash(cx, "NHQ 100");
    app.with(cx, |view, window, cx| {
        view.copy(&key, FieldId::Password, window, cx);
    });
    assert_eq!(app.copied().as_deref(), Some("pw-nhq"));
    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx);
    });
    app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-shift-c");
    app.state.update(cx, |state, cx| {
        state.restore_entry(key.as_str(), cx).expect("it is back");
    });
    assert_eq!(app.used(cx), ["Mailbox"]);
}

/// The menu hangs on the entry it is about, so choosing there is no press of
/// a hand that meant another one.
#[gpui::test]
fn to_the_trash_in_the_menu_of_an_entry_does_not_wait(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    let neighbor = app.shown(cx).expect("the next one");
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &neighbor), Some(false), "the key waits");
    app.open_menu(cx, MenuKind::Entry);
    app.click_on(cx, "fp-main-menu-row-2");
    assert_eq!(app.in_trash(cx, &neighbor), Some(true));

    // The first match of a search, by the menu as well.
    app.keys(cx, "cmd-f n h d");
    let found = app.shown(cx).expect("the test system");
    app.open_menu(cx, MenuKind::Entry);
    app.click_on(cx, "fp-main-menu-row-2");
    assert_eq!(app.in_trash(cx, &found), Some(true));
}

#[gpui::test]
fn the_undo_stays_when_a_second_key_is_refused(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    assert!(app.offers_undo(cx), "it offers to take it back");
    app.keys(cx, "cmd-backspace");
    assert!(app.offers_undo(cx), "and still does");
}

/// Taking back does not work: the head says so, and offers it again.
#[gpui::test]
fn a_failed_undo_is_seen_and_can_be_tried_again(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        // The state has not heard of the entry, and the view not of that.
        view.state.update(cx, |state, cx| {
            state
                .delete_entry_permanent(key.as_str(), cx)
                .expect("the sync removes it");
        });
        view.undo_delete(window, cx);
        assert!(view.news.is_some(), "it says what went wrong");
        assert_ne!(view.shown(), Some(&key));
    });
}

/// ⌘Z with the keyboard in the search field, after "Delete Entry" of the menu
/// bar. The field has an undo of its own, for what was typed after that.
#[gpui::test]
fn undo_takes_the_entry_back_from_the_search(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f t i c");
    let key = app.shown(cx).expect("the portal");
    app.dispatch(cx, &DeleteEntry);
    assert_eq!(app.in_trash(cx, &key), Some(true));
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(false));
    assert_eq!(app.shown(cx).as_ref(), Some(&key));

    // Something was typed since: that goes, and the entry stays there.
    app.keys(cx, "cmd-f");
    app.dispatch(cx, &DeleteEntry);
    app.keys(cx, "x");
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(true));

    // "Undo" of the menu bar means the entry too, from the list.
    app.with(cx, |view, window, cx| view.take_focus(window, cx));
    app.dispatch(cx, &input::Undo);
    assert_eq!(app.in_trash(cx, &key), Some(false));
}

/// ⌘D held down is one press. It would set the star, take it away and save
/// the vault with every repeat.
#[gpui::test]
fn a_held_key_changes_the_entry_once(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.hold(cx, "cmd-d", 3);
    let starred = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let entry = vault.snapshot().find_entry(key.as_str());
        entry.is_some_and(|entry| entry.starred)
    });
    assert!(starred, "once, and not four times");
}
