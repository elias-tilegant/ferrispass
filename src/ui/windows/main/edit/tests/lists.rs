//! The lists that hang in the form.

use gpui::px;

use super::*;
use crate::app::actions::MoveEntryToGroup;
use crate::app::editor::EditKind;
use crate::app::services::settings::SettingsStore;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::password_rule::RuleKind;
use crate::ui::ds;
use crate::ui::ds::components::main_window::{PlacePick, RuleKind as RuleRow, RulePick, heard};
use crate::ui::windows::main::tests::path;
use crate::ui::windows::panel::tests::run_in_own_home;

impl App {
    fn list_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.list_is_open())
    }

    fn open_places(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| view.open_places(window, cx));
        assert!(self.list_is_open(cx));
    }

    /// The name of the folder the form has.
    fn folder_in_the_form(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            view.folder_name(editor.session.folder(), cx)
        })
    }

    fn kind(&self, cx: &mut TestAppContext) -> EditKind {
        self.form(cx, |form| form.session.kind())
    }
}

/// Two rings say to the eye that others get to the vault. VoiceOver hears it at the
/// place of the entry and in the list of the places.
#[gpui::test]
fn the_place_in_a_shared_vault_says_so(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_place_in_a_shared_vault_says_so") {
        return;
    }
    let app = open(cx, family());
    let shown = path("Work");
    for (is_shared, vault) in [(true, "Work, shared"), (false, "Work")] {
        match is_shared {
            true => AppState::share_for_test(&shown),
            false => AppState::share_no_more_for_test(&shown),
        }
        app.edit_entry(cx, "Mailbox");
        app.open_places(cx);
        let heard = heard::again(&mut app.see(cx));
        let place = format!("{}, {vault}", tr!("main.edit.place_name"));
        for name in [place.as_str(), vault] {
            assert!(heard.iter().any(|node| node.name == name), "{name}");
        }
        app.keys(cx, "escape");
        app.keys(cx, "escape");
        assert!(!app.is_editing(cx));
    }
}

/// "Move" opens the form with the list of the places in it. The arrows go
/// through it, and Return takes one.
#[gpui::test]
fn moving_opens_the_places(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.pick(cx, "Mailbox");
    app.dispatch(cx, &MoveEntryToGroup);
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.is_editing(cx) && app.list_is_open(cx));
    app.keys(cx, "down enter");
    assert!(!app.list_is_open(cx));
    assert_eq!(app.folder_in_the_form(cx).as_deref(), Some("Bank"));
    assert!(app.focus_of(cx, |focus| &focus.place));
    assert_eq!(app.form(cx, |form| form.changes().len()), 1);
    app.keys(cx, "cmd-s");
    app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let bank = &vault.snapshot().root.groups[0];
        assert!(bank.entries.iter().any(|entry| entry.id == key.as_str()));
    });
}

/// A folder that was searched for says which ones it is in, and no mark in
/// their names turns the line around.
#[gpui::test]
fn a_folder_that_was_found_says_where_it_is(cx: &mut TestAppContext) {
    let vault = vault(|root| {
        new("Mailbox").add(root);
        folder(root, "Har\u{202e}bor", |inside| {
            folder(inside, "Cards", |_| {});
        });
    });
    let app = open(cx, vault);
    app.edit_entry(cx, "Mailbox");
    app.open_places(cx);
    app.with(cx, |view, window, cx| {
        let search = view.editor.as_ref().expect("open").folder_search.clone();
        search.update(cx, |search, cx| search.set_value("Cards", window, cx));
    });
    let said = heard::again(&mut app.see(cx));
    // The sidebar has a row of that name as well.
    let mut found = said.iter().filter(|it| it.name == "Cards");
    assert!(found.any(|it| it.description == "Harbor"));
}

/// Escape closes the list and nothing else.
#[gpui::test]
fn escape_closes_one_list_at_a_time(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.open_places(cx);
    app.keys(cx, "escape");
    assert!(!app.list_is_open(cx) && !app.asks_to_save(cx));
    assert!(app.focus_of(cx, |focus| &focus.place));
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx));
}

/// A folder that is not there yet is made from the list, inside the one the
/// keys were on, and the entry goes into it.
#[gpui::test]
fn a_folder_is_made_from_the_list(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.open_places(cx);
    app.keys(cx, "down shift-cmd-n");
    assert!(
        app.list_is_open(cx),
        "it asks for the name in the same place"
    );
    app.typed(cx, "Letters");
    app.keys(cx, "enter");
    assert!(!app.list_is_open(cx));
    assert_eq!(app.folder_in_the_form(cx).as_deref(), Some("Letters"));
    app.keys(cx, "cmd-s");
    app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let bank = &vault.snapshot().root.groups[0];
        let letters = bank.groups.iter().find(|folder| folder.name == "Letters");
        assert_eq!(letters.expect("the folder").entries.len(), 1);
    });
}

/// The mouse on its way over the list does not change where a new folder
/// goes.
#[gpui::test]
fn a_new_folder_goes_beside_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.open_places(cx);
    let home = app.at(cx, "fp-drop-row-3").expect("a folder").center();
    app.see(cx)
        .simulate_mouse_move(home, None, Modifiers::default());
    app.with(cx, |view, window, cx| {
        assert!(matches!(
            view.editor.as_ref().and_then(|editor| editor.open.as_ref()),
            Some(Open::Places { at: 3, .. })
        ));
        view.pick_place(PlacePick::NewFolder, window, cx);
    });
    app.typed(cx, "Cards");
    app.keys(cx, "enter");
    let inside = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let bank = &vault.snapshot().root.groups[0];
        bank.groups.iter().any(|folder| folder.name == "Cards")
    });
    assert!(inside);
}

/// Another kind keeps what was typed, and the arrow takes it back.
#[gpui::test]
fn the_kind_is_chosen_and_taken_back(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.open_kinds(Some(0), window, cx);
    });
    app.keys(cx, "down enter");
    assert_eq!(app.kind(cx), EditKind::Note);
    assert!(app.focus_of(cx, |focus| &focus.kinds));
    assert_eq!(app.value(cx, EntryField::Password), "pw-mail", "it is kept");
    app.with(cx, |view, window, cx| {
        view.take_change_back(&FormField::Kind, window, cx);
    });
    assert_eq!(app.kind(cx), EditKind::Login);
    assert!(app.form(cx, |form| form.changes().is_empty()));
}

/// Each choice of a rule makes a password by it, and the rule is remembered
/// for entries of this kind only.
#[gpui::test]
fn a_rule_is_remembered_for_its_kind(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.open_rule(Some(0), window, cx);
        view.pick_rule(RulePick::Kind(RuleRow::Digits), window, cx);
        view.pick_rule(RulePick::Length(9), window, cx);
    });
    let password = app.value(cx, EntryField::Password);
    assert_eq!(password.len(), 9);
    assert!(password.bytes().all(|byte| byte.is_ascii_digit()));
    assert!(app.list_is_open(cx), "there may be more to choose");
    let rule = |cx: &mut TestAppContext, kind| {
        cx.update(|cx| {
            let settings = SettingsStore::handle(cx);
            settings.read(cx).get().password_rules.get(kind).kind()
        })
    };
    assert_eq!(rule(cx, EditKind::Login), RuleKind::Digits);
    assert_ne!(rule(cx, EditKind::Server), RuleKind::Digits);
    app.keys(cx, "escape");
    assert!(app.focus_of(cx, |focus| &focus.rule));
}

/// The switch under the length rolls a new password without look-alikes, and
/// the next entry of this kind gets one as well. Another kind of password
/// begins without it.
#[gpui::test]
fn look_alikes_can_be_left_out(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let looks_alike = |password: &str| password.contains(|c| "0Oo1lIiZzSsbGBq".contains(c));
    for (title, at_once) in [("Mailbox", false), ("Savings", true)] {
        app.edit_entry(cx, title);
        app.with(cx, |view, window, cx| {
            view.open_rule(Some(0), window, cx);
            assert_eq!(
                view.editor
                    .as_ref()
                    .expect("the form")
                    .rule
                    .avoids_look_alikes(),
                Some(at_once)
            );
        });
        cx.run_until_parked();
        if !at_once {
            let row = app.at(cx, "fp-rule-no-look-alikes").expect("the switch");
            app.click(cx, gpui::point(row.right() - px(20.), row.center().y));
        }
        for _ in 0..20 {
            app.with(cx, |view, window, cx| {
                view.pick_rule(RulePick::Kind(RuleRow::Mixed), window, cx);
            });
            assert!(!looks_alike(&app.value(cx, EntryField::Password)));
        }
        app.keys(cx, "escape");
        app.leave_the_editor(cx);
    }
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.open_rule(Some(0), window, cx);
        view.pick_rule(RulePick::Kind(RuleRow::Words), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(app.at(cx, "fp-rule-no-look-alikes"), None);
}

/// In the smallest window with large text too, the words of a switch do not
/// push it out of the list.
#[gpui::test]
fn the_switches_of_a_rule_fit(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.see(cx).simulate_resize(gpui::size(px(900.), px(600.)));
    cx.update(|cx| ds::apply_choice(ThemeChoice::Light, TextSize::Large, None, cx));
    app.edit_entry(cx, "Mailbox");
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            app.with(cx, |view, window, cx| {
                view.open_rule(Some(0), window, cx);
                view.pick_rule(RulePick::Kind(RuleRow::Mixed), window, cx);
            });
            cx.run_until_parked();
            let row = app.at(cx, "fp-rule-no-look-alikes").expect("the row");
            let track = app.at(cx, "fp-switch-track").expect("the last track");
            assert!(row.contains(&track.center()), "{language:?}: another one");
            assert!(track.right() <= row.right(), "{language:?}: outside");
        });
    }
}

/// The choices of a field, by keyboard.
#[gpui::test]
fn a_role_is_picked_from_its_list(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHQ 100");
    let role = FormField::from(EntryField::Extra("SAP_ROLE".into()));
    let key = Key::Field(role.clone());
    app.with(cx, |view, window, cx| {
        view.go_to_field(&key, window, cx);
    });
    app.tap(cx, "enter");
    assert!(app.list_is_open(cx), "Return opens it");
    app.keys(cx, "home enter");
    assert_eq!(app.value(cx, role), "SBX");
    assert!(app.cursor_is_in(cx, key), "the focus is back at the field");
}

/// Something else in front, or a dialog over the window: no list is left.
#[gpui::test]
fn a_list_does_not_wait_behind_another_window(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.open_places(cx);
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!app.list_is_open(cx));
}

/// "Move to Folder…" of the menu bar, with the form open already: its own
/// folders open, wherever the cursor is, and what was typed stays.
#[gpui::test]
fn the_command_to_move_opens_the_folders_of_the_form(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.dispatch(cx, &MoveEntryToGroup);
    assert!(app.chooses_a_place(cx) && !app.asks_to_save(cx));
    app.keys(cx, "escape");
    assert!(app.is_editing(cx) && !app.chooses_a_place(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    app.is_beside_the_fields(cx);
    app.dispatch(cx, &MoveEntryToGroup);
    assert!(app.chooses_a_place(cx));
}
