//! Deleting, taking back, and what the keys do to an entry in the trash.

use gpui_component::input;

use super::folders::with_folders;
use super::menu::MenuKind;
use super::*;
use crate::app::actions::{
    CopyUrl, DeleteEntry, DuplicateEntry, EditEntry, MoveEntryToGroup, PerformAutoTypeForSelected,
};
use crate::autotype::typer::fake::take_typed;
use crate::i18n::{Language, shown_in};
use crate::tr;
use crate::ui::ds::components::main_window::heard;

impl App {
    fn news(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.view.read_with(cx, |view, _| view.news.clone())
    }

    /// Whether the head of the list offers to take an entry back.
    fn offers_undo(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            matches!(view.says(cx), Some(list::Says::TakesBack(_)))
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

    /// The titles of the entries that count as used.
    pub(super) fn used(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("a vault");
            let used = vault.entries_in(&Place::RecentlyUsed, "").into_iter();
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
        assert!(!app.is_editing(cx), "{name}");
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

/// The first match of a search, which nobody has picked.
#[gpui::test]
fn the_menu_of_a_suggested_entry_takes_it_to_the_trash(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h d");
    let found = app.shown(cx).expect("the test system");
    app.open_menu(cx, MenuKind::Entry);
    app.click_on(cx, "fp-main-menu-row-3");
    assert_eq!(app.in_trash(cx, &found), Some(true));
}

/// As in a list of mail: each ⌘⌫ takes the entry that is shown then, and ⌘Z
/// brings them back, the last one first. One that is held down takes one.
#[gpui::test]
fn undo_brings_back_what_went_in_a_row(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHD 200");
    let mut gone = Vec::new();
    for _ in 0..3 {
        gone.extend(app.shown(cx));
        app.hold(cx, "cmd-backspace", 3);
        assert!(app.offers_undo(cx));
        assert_eq!(app.in_trash(cx, &gone[gone.len() - 1]), Some(true));
        let next = app.shown(cx).expect("the next one");
        assert_eq!(app.in_trash(cx, &next), Some(false), "a held key takes one");
    }
    while let Some(last) = gone.pop() {
        assert!(app.offers_undo(cx));
        app.keys(cx, "cmd-z");
        assert_eq!(app.in_trash(cx, &last), Some(false));
        assert_eq!(app.shown(cx).as_ref(), Some(&last), "and it is shown");
        for other in &gone {
            assert_eq!(app.in_trash(cx, other), Some(true), "one at a time");
        }
    }
    assert!(!app.offers_undo(cx), "all of them are back");
}

// ------------------------------------------------- the trash is off --

pub(super) fn without_a_trash() -> VaultDocument {
    let mut database = consultant().database().clone();
    new("Door")
        .notes("It sticks.")
        .add(&mut database.root_mut());
    database.meta.recyclebin_enabled = Some(false);
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

impl App {
    fn trash_is_off(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            state.open_vault().expect("a vault").trash_is_off()
        })
    }

    fn asks_for_good(&self, cx: &mut TestAppContext, key: &EntryKey) -> bool {
        self.view.read_with(cx, |view, _| view.asks_to_delete(key))
    }
}

/// Whoever keeps the vault has switched its trash off. Deleting asks first and
/// leaves that setting alone, also for a note, which has no button else.
#[gpui::test]
fn without_a_trash_the_page_asks_first(cx: &mut TestAppContext) {
    let app = open(cx, without_a_trash());
    for title in ["NHP 100", "Door"] {
        let key = app.pick(cx, title);
        app.keys(cx, "cmd-backspace");
        assert!(app.asks_for_good(cx, &key), "{title}");
        assert_eq!(app.in_trash(cx, &key), Some(false));

        // Neither the same key nor Return in the list is an answer.
        app.wait(cx, Duration::from_secs(1));
        app.keys(cx, "cmd-backspace enter");
        assert_eq!(app.in_trash(cx, &key), Some(false), "{title} is there");
        app.keys(cx, "escape");
        assert!(!app.asks_for_good(cx, &key), "Escape takes it back");

        app.keys(cx, "cmd-backspace");
        app.click_on(cx, "fp-main-action");
        assert_eq!(app.in_trash(cx, &key), Some(false), "nobody has read it");
        app.wait(cx, Duration::from_millis(300));
        app.click_on(cx, "fp-main-action");
        assert_eq!(app.in_trash(cx, &key), None, "{title} is gone for good");
        assert!(!app.offers_undo(cx));
    }
    assert!(app.trash_is_off(cx), "the setting is as it was");
}

/// The menu says what the row does in such a vault, and a trash that a sync
/// switches on takes the question with it.
#[gpui::test]
fn the_menu_says_that_there_is_no_trash(cx: &mut TestAppContext) {
    let app = open(cx, without_a_trash());
    let key = app.pick(cx, "NHQ 100");
    let row = app.view.read_with(cx, |view, _| {
        let rows = view.menu_rows(MenuKind::Entry);
        rows.last().expect("a row").label.clone()
    });
    assert_eq!(row, tr!("main.action.delete_forever"));
    app.open_menu(cx, MenuKind::Entry);
    app.click_on(cx, "fp-main-menu-row-3");
    assert!(app.asks_for_good(cx, &key));

    app.state.update(cx, |state, cx| {
        let document = state.document_for_test();
        let mut database = document.database().clone();
        database.meta.recyclebin_enabled = Some(true);
        let snapshot = snapshot_from_database(&database);
        *document = VaultDocument::new(database, snapshot, "pw".to_string(), None);
        state.toggle_starred(key.as_str(), cx).expect("a change");
    });
    cx.run_until_parked();
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    assert!(!app.asks_for_good(cx, &key));
}

/// What is restored leaves the list, which goes on to its neighbor. The head
/// says where it is now, until somebody does the next thing. "Undo" shows the
/// entry itself, and its page has the folder.
#[gpui::test]
fn what_is_restored_says_where_it_is(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    for (title, says) in [
        ("Bank", "Back in Private: Bank"),
        ("Portal", "Back in Family: Portal"),
        ("Mailbox", "Back, not in a folder: Mailbox"),
    ] {
        let key = app.pick(cx, title);
        app.keys(cx, "cmd-backspace cmd-z");
        assert_eq!(app.in_trash(cx, &key), Some(false));
        assert_eq!(app.news(cx), None, "{title}");
        let key = app.show_in_trash(cx, title);
        app.wait(cx, Duration::from_secs(1));
        app.click_on(cx, "fp-main-action");
        assert_eq!(app.in_trash(cx, &key), Some(false));
        assert_eq!(app.news(cx).as_deref(), Some(says));
        app.with(cx, |view, window, cx| {
            view.go_to(Place::AllItems, window, cx)
        });
        assert_eq!(app.news(cx), None, "{title}");
    }
    for (name, says) in [
        ("Family", "Back in Private: Family"),
        ("Private", "Back in the sidebar: Private"),
    ] {
        let id = app.folder_id(cx, name);
        let key = app.with(cx, |view, _, _| view.vm.folder_key(&id));
        let key = key.expect("a folder");
        app.state.update(cx, |state, cx| {
            state.delete_group(&id, cx).expect("it goes to the trash");
        });
        cx.run_until_parked();
        app.with(cx, |view, window, cx| {
            view.go_to(Place::Trash, window, cx);
            view.run(&key, crate::ui::vm::main::Does::Restore, window, cx);
        });
        assert!(app.folder(cx, name).is_some(), "{name} is back");
        assert_eq!(app.news(cx).as_deref(), Some(says));
    }
}

/// An entry that never was in a folder is back where it was. Nothing sounds
/// as if something was lost.
#[gpui::test]
fn what_was_in_no_folder_is_simply_back(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.show_in_trash(cx, "Mailbox");
    let words = shown_in::with(Language::German, || {
        app.with(cx, |view, window, cx| {
            view.run(&key, crate::ui::vm::main::Does::Restore, window, cx);
        });
        app.news(cx)
    });
    let says = "Wieder da, in keinem Ordner: Mailbox";
    assert_eq!(words.as_deref(), Some(says));
}

/// Two long names would fill the head of the list. Each is cut in its middle,
/// and VoiceOver has all of both.
#[gpui::test]
fn long_names_leave_the_head_of_the_list_low(cx: &mut TestAppContext) {
    const TITLE: &str = "Customer portal of the harbor authority for the old warehouse, read only";
    const FOLDER: &str = "Everything about the move of the office in 2026 and the years after it";
    const TITLE_DRAWN: &str = "Customer portal of…rehouse, read only";
    const FOLDER_DRAWN: &str = "Everything about t…the years after it";
    let document = vault(|root| {
        new("Short").login("nora", "pw-short").add(root);
        folder(root, FOLDER, |group| {
            new(TITLE).login("nora", "pw-long").add(group);
            new("Mail").login("nora", "pw-mail").add(group);
        });
    });
    let app = open(cx, document);
    let height = |cx: &mut TestAppContext| {
        let head = app.at(cx, "fp-list-refusal");
        head.expect("the sentence").size.height
    };
    let mut heights = Vec::new();
    for (title, drawn, whole) in [
        ("Short", "Back, not in a folder: Short".to_string(), None),
        (
            "Mail",
            format!("Back in {FOLDER_DRAWN}: Mail"),
            Some(format!("Back in {FOLDER}: Mail")),
        ),
        (
            TITLE,
            format!("Back in {FOLDER_DRAWN}: {TITLE_DRAWN}"),
            Some(format!("Back in {FOLDER}: {TITLE}")),
        ),
    ] {
        app.show_in_trash(cx, title);
        app.wait(cx, Duration::from_secs(1));
        app.click_on(cx, "fp-main-action");
        let whole = whole.unwrap_or_else(|| drawn.clone());
        let says = app.view.read_with(cx, |view, cx| match view.says(cx) {
            Some(list::Says::News(words, says)) => [words.to_string(), says.to_string()],
            _ => panic!("it says nothing"),
        });
        assert_eq!(says, [drawn, whole.clone()]);
        let heard = heard::again(&mut app.see(cx));
        let read_out = heard::read_out(&heard);
        assert!(read_out.iter().any(|(words, _)| *words == whole));
        heights.push(height(cx));
    }
    assert!(heights[2] <= heights[0] * 3., "{heights:?}");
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
        view.run(&key, crate::ui::vm::main::Does::Restore, window, cx);
        assert!(view.news.is_some(), "it says what went wrong");
        assert_ne!(view.shown(), Some(&key));
    });
}

/// ⌘Z with the keyboard in the search field, after "Move Entry to Trash" of the menu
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

/// Without an entry the page of a new vault takes the place of the list, and
/// with it goes the offer to take the last one back. ⌘Z still does.
#[gpui::test]
fn the_last_entry_comes_back_as_well(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw").add(root);
        }),
    );
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace");
    assert!(app.view.read_with(cx, |view, _| view.starts()));
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(false));
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
}
