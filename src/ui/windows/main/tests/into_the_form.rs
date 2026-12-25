//! The ways into the form of an entry, and what the keys of the window mean
//! while it is open. What the form does itself is tested beside it.

use super::edit::tests::Saved;
use super::folders::with_folders;
use super::menu::MenuKind;
use super::*;
use crate::app::actions::MoveEntryToGroup;
use crate::app::registry::CommandId;
use crate::keepass::EntryField;
use crate::ui::vm::main::{Does, Naming, SidebarItem};

const STRONG: &str = "kGx7#pQ!v2Lm9Rt";

fn extra(name: &str) -> EntryField {
    EntryField::Extra(name.into())
}

impl App {
    /// The folder an entry is in, by the name of both.
    fn folder_of(&self, cx: &mut TestAppContext, title: &str) -> String {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let mut look = vec![&vault.snapshot().root];
            while let Some(group) = look.pop() {
                if group.entries.iter().any(|entry| entry.title == title) {
                    return group.name.clone();
                }
                look.extend(&group.groups);
            }
            panic!("no entry {title}");
        })
    }
}

/// "Add it" and "Correct it" on the page of a system that cannot be signed in
/// to lead to the field the page has just named.
#[gpui::test]
fn what_is_missing_has_the_cursor(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("NHA 100")
                .login("N.WEISS", "pw")
                .field("SAP_INSTANCE", "00")
                .add(root);
            new("NHB 100")
                .login("N.WEISS", "pw")
                .field("SAP_HOST", "nhb.nordhafen.example")
                .add(root);
            new("NHC 100")
                .login("N.WEISS", "")
                .system("nhc.nordhafen.example", "100")
                .add(root);
            new("NHD 100")
                .login("N&W", "pw")
                .system("nhd.nordhafen.example", "100")
                .add(root);
            new("NHE 100")
                .login("N.WEISS", "pw")
                .system("nhe.nordhafen.example", "1&0")
                .add(root);
        }),
    );
    for (title, field) in [
        ("NHA 100", extra("SAP_HOST")),
        ("NHB 100", extra("SAP_INSTANCE")),
        ("NHC 100", EntryField::Password),
        ("NHD 100", EntryField::Username),
        ("NHE 100", extra("SAP_CLIENT")),
    ] {
        let key = app.pick(cx, title);
        app.wait(cx, QUESTION_RESTS);
        app.with(cx, |view, window, cx| {
            let page = view.vm.page().and_then(Page::entry).expect("its page");
            let second = page.second.as_ref().map(|second| second.does);
            assert_eq!(second, Some(Does::Complete), "{title}");
            view.run(&key, Does::Complete, window, cx);
        });
        assert_eq!(app.edited(cx), Some(key), "{title}");
        assert_eq!(app.field_with_the_cursor(cx), Some(field), "{title}");
        assert_eq!(app.overlay(cx), Overlay::None, "{title}");
        app.keys(cx, "escape");
        assert!(!app.is_editing(cx), "nothing was typed");
    }
}

/// The large button on "Security" says what is to be done, and that is where
/// the cursor goes: to the password, or to the day that is over.
#[gpui::test]
fn the_advice_leads_to_its_field(cx: &mut TestAppContext) {
    let over = chrono::Utc::now().naive_utc() - chrono::TimeDelta::days(9);
    let app = open(
        cx,
        vault(|root| {
            new("Garden").login("nora", "monkey12").add(root);
            new("Gym").login("nora", "").expires(Some(over)).add(root);
        }),
    );
    for (title, field) in [
        ("Garden", EntryField::Password),
        ("Gym", EntryField::Expires),
    ] {
        app.with(cx, |view, window, cx| {
            view.open_row(&SidebarItem::Security, &ClickEvent::default(), window, cx);
        });
        let key = app.pick(cx, title);
        app.wait(cx, Duration::from_secs(2));
        app.keys(cx, "enter");
        assert_eq!(app.edited(cx), Some(key), "{title}");
        assert_eq!(app.field_with_the_cursor(cx), Some(field), "{title}");
        if title == "Gym" {
            // The next day is typed over the one that is over.
            app.typed(cx, "3");
            assert_eq!(app.stands_in(cx, EntryField::Expires), "3");
            app.answers(cx, "escape");
            app.answers(cx, "cmd-backspace");
        } else {
            app.keys(cx, "escape");
        }
        assert!(!app.is_editing(cx), "{title}");
    }
}

/// The new password is in the vault as soon as somebody saves, and "Security"
/// has a check mark for it once the file has it too. Return goes on from there.
#[gpui::test]
fn a_new_password_is_checked_off(cx: &mut TestAppContext) {
    let saved = Saved::open(
        cx,
        vault(|root| {
            new("Garden").login("nora", "monkey12").add(root);
            new("Mail").login("nora", "monkey13").add(root);
        }),
    );
    let app = &saved.app;
    app.with(cx, |view, window, cx| {
        view.open_row(&SidebarItem::Security, &ClickEvent::default(), window, cx);
    });
    app.pick(cx, "Garden");
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    app.typed(cx, STRONG);
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx), "the file has it");
    let done = |cx: &mut TestAppContext, title: &str| {
        app.view.read_with(cx, |view, _| {
            let list = view.vm.list().expect("a list");
            let mut rows = list.rows();
            let row = rows.find(|row| row.title == title).expect("its row");
            row.apart.as_ref().is_some_and(|apart| apart.done)
        })
    };
    assert!(done(cx, "Garden"));
    assert!(!done(cx, "Mail"));
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    let shown = app.view.read_with(cx, |view, _| view.shown_title());
    assert_eq!(shown.as_deref(), Some("Mail"));
}

/// "Move to folder…" opens the form with the list of the places, whoever asks
/// for it. Nothing has moved before the form is saved.
#[gpui::test]
fn moving_opens_the_list_of_the_places(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 3] = [
        ("the menu bar", |app, cx| {
            app.dispatch(cx, &MoveEntryToGroup)
        }),
        ("the menu of the page", |app, cx| {
            app.open_menu(cx, MenuKind::Entry);
            app.wait(cx, QUESTION_RESTS);
            app.choose(cx, CommandId::ENTRY_MOVE);
        }),
        ("the menu of the row", |app, cx| {
            let key = app.id(cx, "Mailbox");
            let row = app.row_of(cx, &key);
            app.right_click(cx, row);
            app.choose(cx, CommandId::ENTRY_MOVE);
        }),
    ];
    for (name, way) in ways {
        let key = app.pick(cx, "Mailbox");
        app.wait(cx, QUESTION_RESTS);
        way(&app, cx);
        assert_eq!(app.edited(cx), Some(key), "{name}");
        assert!(app.chooses_a_place(cx), "{name}");
        assert_eq!(app.overlay(cx), Overlay::None, "{name}");
        app.keys(cx, "escape");
        assert!(app.is_editing(cx) && !app.chooses_a_place(cx), "{name}");
        // The list opens in a form that is there as well.
        app.dispatch(cx, &MoveEntryToGroup);
        assert!(app.chooses_a_place(cx), "{name}");
        app.keys(cx, "escape escape");
        assert!(!app.is_editing(cx), "{name}");
    }
    app.dispatch(cx, &MoveEntryToGroup);
    app.keys(cx, "down enter");
    let before = app.folder_of(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-s");
    let after = app.folder_of(cx, "Mailbox");
    assert_ne!(before, after);
    assert_eq!(after, "Private", "the first one in the list");
}

/// ⇧⌘N makes a folder where the list of the places would, while that is open.
/// Beside the form it makes one in the sidebar, and the form stays as it is.
#[gpui::test]
fn the_key_for_a_new_folder_means_the_list_that_is_open(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.pick(cx, "Wiki");
    app.dispatch(cx, &MoveEntryToGroup);
    app.keys(cx, "cmd-shift-n");
    assert_eq!(app.naming(cx), None, "not in the sidebar");
    app.typed(cx, "Garage");
    app.keys(cx, "enter");
    let (_, inside) = app.folder(cx, "Garage").expect("the new folder");
    assert_eq!(inside, "Work", "beside the entry");
    assert!(app.is_editing(cx) && !app.chooses_a_place(cx));
    app.answers(cx, "cmd-s");
    assert_eq!(app.folder_of(cx, "Wiki"), "Garage");
    app.keys(cx, "escape");

    app.pick(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-e");
    app.typed(cx, "X");
    app.keys(cx, "cmd-shift-n");
    assert_eq!(app.naming(cx), Some(Naming::New { inside: None }));
    app.typed(cx, "Boat");
    app.keys(cx, "enter");
    assert!(app.folder(cx, "Boat").is_some());
    assert!(app.is_editing(cx) && !app.asks_to_save(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
}

/// In the sidebar the keys mean the folder they are on, also with a form
/// beside it. None of them loses what was typed there, and ⌘Z goes by where
/// the keyboard is.
#[gpui::test]
fn the_keys_of_the_sidebar_leave_the_form_alone(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.pick(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-e");
    app.typed(cx, "X");
    let stays = |cx: &mut TestAppContext, why: &str| {
        assert!(app.is_editing(cx) && !app.asks_to_save(cx), "{why}");
        assert_eq!(app.value(cx, EntryField::Title), "MailboxX", "{why}");
    };
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-e");
    assert!(matches!(app.naming(cx), Some(Naming::Folder(_))));
    app.typed(cx, "Office");
    app.keys(cx, "enter");
    assert!(app.folder(cx, "Office").is_some());
    stays(cx, "a new name");

    app.keys_to_folder(cx, "Office");
    app.keys(cx, "cmd-backspace");
    assert!(app.folder(cx, "Office").is_none(), "it is in the trash");
    stays(cx, "a folder less");
    app.keys(cx, "cmd-z");
    assert!(app.folder(cx, "Office").is_some());
    stays(cx, "it is back");

    // The same from the form is about the letter.
    app.keys_to_folder(cx, "Office");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        assert!(view.focus_the_editor(window, cx));
    });
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, EntryField::Title), "Mailbox");
    assert!(app.folder(cx, "Office").is_none());

    // A folder to go to is a way out.
    app.typed(cx, "Y");
    app.keys_to_folder(cx, "Private");
    app.keys(cx, "enter");
    assert!(app.asks_to_save(cx));
}

/// The entry in the form has no menu in the list: its commands are about what
/// is saved, and the form has something else by now.
#[gpui::test]
fn the_edited_entry_has_no_menu(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.pick(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-e");
    let row = app.row_of(cx, &key);
    app.right_click(cx, row);
    assert!(!app.menu_is_open(cx));
    assert!(app.is_editing(cx));
    app.view.read_with(cx, |view, _| {
        assert!(!view.menu_is_open(MenuKind::Row));
    });
}
