//! "Duplicate" opens a copy in the form. Until somebody saves it there is one
//! entry and not two.

use super::*;
use crate::app::EditorState;
use crate::app::actions::DuplicateEntry;
use crate::app::registry::CommandId;
use crate::i18n::{Language, shown_in};
use crate::keepass::MutationError;
use crate::ui::ds::components::main_window::TileLetter;
use crate::ui::errors::mutation_message;
use crate::ui::vm::main::ListKind;
use crate::ui::windows::main::menu::MenuKind;
use crate::ui::windows::main::tests::{change_entry, change_folder};

const TITLES: [&str; 3] = ["Alarm", "Mailbox", "Savings"];

impl App {
    /// Opens a copy of an entry in the form, by the command of the menu bar.
    fn duplicate(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        self.wait(cx, QUESTION_RESTS);
        let key = self.pick(cx, title);
        self.dispatch(cx, &DuplicateEntry);
        assert!(self.is_editing(cx), "a copy of {title} is in the form");
        key
    }

    /// The state the vault is in. It has another one after any change.
    fn generation(&self, cx: &mut TestAppContext) -> u64 {
        self.state
            .update(cx, |state, _| state.document_for_test().generation())
    }

    fn selected(&self, cx: &mut TestAppContext, field: EntryField) -> String {
        self.view.update(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            let field = editor.at(&field.into()).and_then(|field| field.line());
            let line = field.expect("a line").clone();
            line.update(cx, |line, _| line.selected_value().to_string())
        })
    }
}

/// Whichever way somebody comes, the form has all of the entry, and the name
/// is selected so that the next letter takes its place.
fn opens_a_form(cx: &mut TestAppContext, way: impl FnOnce(&App, &mut TestAppContext, &EntryKey)) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "Savings");
    app.wait(cx, QUESTION_RESTS);
    let before = app.generation(cx);
    way(app, cx, &key);
    assert!(app.is_editing(cx));
    assert_eq!(app.edited(cx), None, "it is not in the vault");
    assert_eq!(app.generation(cx), before);
    assert_eq!(app.titles(cx), TITLES);

    assert!(app.cursor_is_in(cx, EntryField::Title));
    assert_eq!(app.selected(cx, EntryField::Title), "Savings - Copy");
    assert_eq!(app.value(cx, EntryField::Username), "4711");
    assert!(app.value(cx, EntryField::Password) == "pw-bank");
    let pin = EntryField::Extra("Phone PIN".into());
    assert!(app.value(cx, pin) == "0000");
    assert!(!app.value(cx, EntryField::OneTimeCode).is_empty());
    app.typed(cx, "Second");
    assert_eq!(app.value(cx, EntryField::Title), "Second");

    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    let titles = ["Alarm", "Mailbox", "Savings", "Second"];
    assert_eq!(app.titles(cx), titles);
    assert_eq!(saved.titles(), titles);
    assert_eq!(app.shown(cx), Some(app.id(cx, "Second")));
}

#[gpui::test]
fn the_menu_bar_opens_a_copy_in_the_form(cx: &mut TestAppContext) {
    opens_a_form(cx, |app, cx, _| app.dispatch(cx, &DuplicateEntry));
}

#[gpui::test]
fn the_three_dots_open_a_copy_in_the_form(cx: &mut TestAppContext) {
    opens_a_form(cx, |app, cx, _| {
        app.open_menu(cx, MenuKind::Entry);
        app.wait(cx, QUESTION_RESTS);
        app.choose(cx, CommandId::ENTRY_DUPLICATE);
    });
}

#[gpui::test]
fn the_menu_of_the_row_opens_a_copy_in_the_form(cx: &mut TestAppContext) {
    opens_a_form(cx, |app, cx, key| {
        let row = app.row_of(cx, key);
        app.right_click(cx, row);
        app.wait(cx, QUESTION_RESTS);
        app.choose(cx, CommandId::ENTRY_DUPLICATE);
    });
}

/// Nothing has changed since the form was filled, so nobody is asked, and
/// there is nothing to clear away. The page is that of the entry again.
#[gpui::test]
fn a_copy_that_is_canceled_leaves_no_trace(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let before = app.generation(cx);
    let key = app.duplicate(cx, "Savings");
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx) && !app.asks_to_save(cx));
    assert_eq!(app.shown(cx), Some(key));
    assert_eq!((app.generation(cx), app.titles(cx).len()), (before, 3));
    assert!(app.list_has_focus(cx), "the arrows go on from there");

    // The same after a letter that is gone again.
    let key = app.duplicate(cx, "Mailbox");
    app.go(cx, EntryField::Username);
    app.typed(cx, "x");
    app.keys(cx, "backspace escape");
    assert!(!app.is_editing(cx) && !app.asks_to_save(cx));
    assert_eq!(app.shown(cx), Some(key));
    assert_eq!(app.generation(cx), before);
}

/// Somebody was at another entry before they searched for this one. "Cancel"
/// goes back to the one the copy is of, and the end of the search leaves them
/// there.
#[gpui::test]
fn a_canceled_copy_shows_the_entry_it_came_from(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Alarm");
    app.keys(cx, "cmd-f s a v");
    app.wait(cx, QUESTION_RESTS);
    let key = app.id(cx, "Savings");
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    app.dispatch(cx, &DuplicateEntry);
    assert!(app.is_editing(cx));
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    app.keys(cx, "cmd-f cmd-a backspace");
    assert_eq!(app.shown(cx), Some(key));
}

/// Whoever has typed something is asked, as in any form.
#[gpui::test]
fn a_copy_somebody_has_changed_is_not_lost(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let before = app.generation(cx);
    let key = app.duplicate(cx, "Savings");
    app.typed(cx, "Second");
    app.keys(cx, "escape");
    assert!(app.is_editing(cx) && app.asks_to_save(cx));
    app.answers(cx, "escape");
    assert_eq!(app.value(cx, EntryField::Title), "Second");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| view.pick(&alarm, window, cx));
    assert!(app.asks_to_save(cx));
    app.answers(cx, "escape");
    app.leave_the_editor(cx);
    assert_eq!(app.shown(cx), Some(key));
    assert_eq!(app.generation(cx), before);
    assert_eq!(app.titles(cx), TITLES);
}

/// Some want just that: a second one. It has a name, so the button works at
/// once.
#[gpui::test]
fn a_copy_can_be_saved_as_it_is(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.duplicate(cx, "Savings");
    assert!(app.form(cx, |form| form.calm().is_none()));
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    let titles = ["Alarm", "Mailbox", "Savings", "Savings - Copy"];
    assert_eq!(saved.titles(), titles);
    let copy = app.id(cx, "Savings - Copy");
    assert_eq!(app.shown(cx).as_ref(), Some(&copy));
    let (folder, versions) = app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let folder = document.snapshot().find_entry_group_id(copy.as_str());
        let versions = document.versions(copy.as_str(), 10).expect("the copy");
        (folder, versions.count)
    });
    let source = app.id(cx, "Savings");
    let next_to_it = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("open").snapshot();
        vault.find_entry_group_id(source.as_str())
    });
    assert_eq!(folder, next_to_it);
    assert_eq!(versions, 0, "no earlier version");
}

/// The title is in the language of the app.
#[gpui::test]
fn the_name_of_a_copy_says_so_in_both_languages(cx: &mut TestAppContext) {
    let app = open(cx, family());
    for (language, title) in [
        (Language::English, "Savings - Copy"),
        (Language::German, "Savings - Kopie"),
    ] {
        shown_in::with(language, || app.duplicate(cx, "Savings"));
        assert_eq!(app.value(cx, EntryField::Title), title);
        app.keys(cx, "escape");
    }
}

/// The form is what somebody sees. So it stays, whatever a sync does to the
/// other entry, and that is what is saved.
fn stays_when(cx: &mut TestAppContext, change: impl FnOnce(&App, &mut TestAppContext, &EntryKey)) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.duplicate(cx, "Savings");
    change(app, cx, &key);
    assert!(app.is_editing(cx));
    assert_eq!(app.selected(cx, EntryField::Title), "Savings - Copy");
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    let copy = app.id(cx, "Savings - Copy");
    let (user, branch) = app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let entry = document.open_entry(copy.as_str()).expect("the copy");
        let branch = entry.fields().value(&EntryField::Extra("Branch".into()));
        let branch = branch.map(|branch| branch.text.to_string());
        (entry.fields().username.clone(), branch)
    });
    assert_eq!(user, "4711");
    assert_eq!(branch.as_deref(), Some("Harbor"));
}

#[gpui::test]
fn a_copy_stays_when_a_sync_changes_the_other_entry(cx: &mut TestAppContext) {
    stays_when(cx, |app, cx, _| {
        app.the_sync_does(cx, |database| {
            change_entry(database, "Savings", |mut entry| {
                entry.set_unprotected("UserName", "theirs");
            });
        });
    });
}

#[gpui::test]
fn a_copy_stays_when_the_other_entry_goes_to_the_trash(cx: &mut TestAppContext) {
    stays_when(cx, |app, cx, key| {
        app.state.update(cx, |state, cx| {
            state.delete_entry(key.as_str(), cx).expect("deleted");
        });
        cx.run_until_parked();
    });
}

#[gpui::test]
fn a_copy_stays_when_a_sync_deletes_the_other_entry(cx: &mut TestAppContext) {
    stays_when(cx, |app, cx, _| {
        app.the_sync_does(cx, |database| {
            change_entry(database, "Savings", |entry| entry.remove());
        });
    });
}

/// With a form open there is no page to copy. Whoever goes to another entry
/// for its menu is asked about what they have typed, and nothing is added.
#[gpui::test]
fn an_open_form_is_not_left_for_a_copy(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.lock_screen_is_gone(cx);
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let before = app.generation(cx);
    app.dispatch(cx, &DuplicateEntry);
    assert_eq!(app.edited(cx).as_ref(), Some(&key), "the same form");
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    let alarm = app.id(cx, "Alarm");
    let row = app.row_of(cx, &alarm);
    app.right_click(cx, row);
    assert!(app.asks_to_save(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    assert_eq!(app.generation(cx), before);
}

/// The folder is gone by the time somebody saves. The line over the fields
/// says so, and nothing of the copy is in the vault.
#[gpui::test]
fn a_copy_whose_folder_is_gone_waits_for_another_one(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.duplicate(cx, "Savings");
    app.the_sync_does(cx, |database| {
        change_folder(database, "Bank", |bank| bank.remove());
    });
    let before = app.generation(cx);
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx));
    let says = app.form(cx, |form| form.failure(None));
    assert_eq!(says, Some(tr!("start.place.error.folder_missing")));
    assert_eq!(app.generation(cx), before);
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox"]);

    let top = app.view.read_with(cx, |view, cx| view.top_folder(cx));
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_folder(&top);
        view.form_changed(window, cx);
    });
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(saved.titles(), ["Alarm", "Mailbox", "Savings - Copy"]);
}

/// The first save does not get into the file. Whoever gives it up has one
/// entry again.
#[gpui::test]
fn a_copy_the_file_never_got_can_be_given_up(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.duplicate(cx, "Savings");
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    let state = app.form(cx, |form| form.state);
    assert!(matches!(state, EditorState::NotSaved(_)));
    assert_eq!(app.titles(cx).len(), 4, "the vault has it");
    app.leave_the_editor(cx);
    assert_eq!(app.titles(cx), TITLES);
    saved.disk_works(true);
    assert!(app.keyboard_is_on_something(cx));
}

/// A lock takes the form along. A copy nobody has touched is nothing to ask
/// about, and one that somebody has is.
#[gpui::test]
fn a_lock_takes_the_copy_along(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.duplicate(cx, "Savings");
    let would_be_lost =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, cx| view.loses_at_a_lock(cx));
    assert!(!would_be_lost(cx));
    app.typed(cx, "S");
    assert!(would_be_lost(cx));
    app.lock(cx);
    assert!(!app.is_editing(cx));
}

/// The form could not show all of it, and nobody could change the copy. So
/// there is none, and the window says why.
#[gpui::test]
fn an_entry_with_too_much_in_it_is_not_copied(cx: &mut TestAppContext) {
    let tags: Vec<String> = (0..1_001).map(|tag| format!("tag {tag}")).collect();
    let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
    let app = open(
        cx,
        vault(|root| {
            new("Archive").login("nora", "pw").tags(&tags).add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Archive");
    app.dispatch(cx, &DuplicateEntry);
    assert!(!app.is_editing(cx));
    let words = mutation_message(&MutationError::TooMuchToEdit);
    assert_eq!(app.says(cx), Some(words.into()));
    assert_eq!(app.titles(cx), ["Archive"]);
}

/// The head of the form is that of the entry it came from: its icon, or its
/// letter without one.
#[gpui::test]
fn a_copy_looks_like_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.duplicate(cx, "Savings");
    let looks = |cx: &mut TestAppContext| {
        app.form(cx, |form| {
            let icon = form.icon_now().is_some();
            (form.kind_now(), form.letter_now(), icon)
        })
    };
    let letter = TileLetter::of("Savings");
    assert!(looks(cx) == (ListKind::Web, letter, false));
    app.keys(cx, "escape");
    app.the_sync_does(cx, |database| {
        change_entry(database, "Savings", |mut entry| {
            entry.set_icon_custom_new(crate::custom_icon::tests::png(32, 32));
        });
    });
    app.duplicate(cx, "Savings");
    assert!(looks(cx).2);
    // It is a new entry all the same, and an empty one shows what it will be.
    app.keys(cx, "escape cmd-n");
    assert!(looks(cx) == (ListKind::Web, None, false));
}
