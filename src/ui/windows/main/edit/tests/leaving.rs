//! The ways in and out.

use gpui::{px, size};

use super::*;
use crate::app::actions::{
    self, GeneratePassword, MoveEntryToGroup, OpenAddVault, OpenConnect, OpenReconnect, OpenVault,
    OpenVaultSwitcher,
};
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::app::{OpenVaultId, VaultStatus};
use crate::keepass::repository::snapshot_from_database;
use crate::ui::AppShell;
use crate::ui::ds;
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::typography::TextStyle;
use crate::ui::vm::main::{EndDoes, Place};
use crate::ui::vm::start::no_vault;
use crate::ui::vm::switcher::Stop;
use crate::ui::windows::connect::{self, About};
use crate::ui::windows::main::tests::change_entry;
use crate::ui::windows::settings::tests as settings;
use crate::{tp, tr};

/// The form stands where the page was. The cursor is at the end of the name,
/// and Escape goes back without a question while nothing has changed.
#[gpui::test]
fn the_form_takes_the_place_of_the_page(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Savings");
    assert!(app.at(cx, "fp-edit-bar").is_some());
    assert_eq!(app.input(cx, EntryField::Title), "Savings");
    app.typed(cx, "!");
    assert_eq!(app.value(cx, EntryField::Title), "Savings!");
    app.keys(cx, "backspace escape");
    assert!(!app.is_editing(cx) && !app.asks_to_save(cx));
    assert_eq!(app.shown(cx), Some(key));
    assert!(app.list_has_focus(cx), "the arrows go on from there");
}

/// What was searched for is the name, and the folder on the screen the place.
/// An empty form goes without a question.
#[gpui::test]
fn a_new_entry_begins_where_somebody_is(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.with(cx, |view, window, cx| {
        let sidebar = view.vm.sidebar().expect("places");
        let place = sidebar.rows.iter().find_map(|row| match &row.item {
            crate::ui::vm::main::SidebarItem::Place(place) if row.name == "Bank" => {
                Some(place.clone())
            }
            _ => None,
        });
        view.go_to(place.expect("the folder"), window, cx);
    });
    app.keys(cx, "cmd-n");
    assert_eq!(app.overlay(cx), Overlay::None);
    let folder = app.form(cx, |form| form.session.folder().to_string());
    let name = app
        .view
        .read_with(cx, |view, cx| view.folder_name(&folder, cx));
    assert_eq!(name.as_deref(), Some("Bank"));
    assert!(app.cursor_is_in(cx, EntryField::Title));
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx));

    app.keys(cx, "cmd-f z o o cmd-n");
    assert_eq!(app.value(cx, EntryField::Title), "zoo");
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx), "nobody typed anything into the form");
}

/// The commands that bring up another vault wait for the answer too.
#[gpui::test]
fn another_vault_waits_for_the_answer(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let commands: [&dyn gpui::Action; 2] = [&OpenVault, &OpenAddVault];
    for command in commands {
        app.dispatch(cx, command);
        assert!(app.asks_to_save(cx), "{}", command.name());
        assert_eq!(app.overlay(cx), Overlay::None);
        app.answers(cx, "escape");
        assert!(app.is_editing(cx) && !app.asks_to_save(cx));
    }
}

/// The window for the sync stands beside this one, and the form stays as it is.
#[gpui::test]
fn the_window_for_the_sync_leaves_the_form_alone(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    for (command, about) in [
        (&OpenConnect as &dyn gpui::Action, About::Copy),
        (&OpenReconnect, About::SignInAgain),
    ] {
        app.dispatch(cx, command);
        let shown = cx.update(|cx| connect::shown_for_test(cx));
        assert_eq!(shown.map(|(about, _)| about), Some(about));
        assert!(app.is_editing(cx) && !app.asks_to_save(cx));
        cx.update(crate::app::actions::close_main_window);
        cx.run_until_parked();
    }
}

/// There is no such file, and nobody gets further than its lock screen.
const OTHER_VAULT: &str = "/nonexistent/ferrispass-main-window-tests/Club.kdbx";

fn asks_to_unlock(app: &App, cx: &mut TestAppContext) -> bool {
    app.state.read_with(cx, |state, _| {
        let path = match state.vault_status() {
            VaultStatus::AwaitingPassword { path, .. } => path,
            _ => return false,
        };
        path.as_os_str() == OTHER_VAULT
    })
}

impl App {
    pub(super) fn shell(
        &self,
        cx: &mut TestAppContext,
        does: impl FnOnce(&mut AppShell, &mut Window, &mut Context<AppShell>),
    ) {
        self.window
            .update(cx, |_, window, cx| {
                crate::app::with_shared_shell(cx, |shell, cx| does(shell, window, cx))
            })
            .expect("the window")
            .expect("its shell");
        cx.run_until_parked();
    }
}

/// Everything that leads away from a changed entry asks first, does nothing
/// after "Keep editing", and after "Discard" goes where somebody wanted to.
#[gpui::test]
fn whoever_leaves_is_asked_and_gets_there(cx: &mut TestAppContext) {
    type Way = fn(&App, &mut TestAppContext);
    type There = fn(&App, &mut TestAppContext) -> bool;
    let ways: [(&str, Way, There); 14] = [
        (
            "a file from the Finder",
            |app, cx| {
                app.shell(cx, |shell, window, cx| {
                    shell.open_vault_from_outside(OTHER_VAULT.into(), window, cx);
                });
            },
            |app, cx| asks_to_unlock(app, cx),
        ),
        (
            "a vault of the switcher",
            |app, cx| {
                let overlay = Overlay::VaultSwitcher;
                app.state
                    .update(cx, |state, cx| state.open_overlay(overlay, cx));
                app.shell(cx, |shell, window, cx| {
                    let vault = Stop::Vault(OTHER_VAULT.into());
                    shell.choose_vault(vault, window, cx);
                });
            },
            |app, cx| asks_to_unlock(app, cx),
        ),
        (
            "a locked vault on Security",
            |app, cx| {
                app.with(cx, |view, window, cx| {
                    view.unlock_a_vault(OTHER_VAULT.into(), window, cx);
                });
            },
            |app, cx| asks_to_unlock(app, cx),
        ),
        (
            "another entry",
            |app, cx| {
                let key = app.id(cx, "Alarm");
                app.with(cx, |view, window, cx| view.pick(&key, window, cx));
            },
            |app, cx| app.shown(cx) == Some(app.id(cx, "Alarm")),
        ),
        (
            "an arrow in the list",
            |app, cx| {
                app.with(cx, |view, window, cx| {
                    let focus = view.list_focus.clone();
                    window.focus(&focus, cx);
                });
                app.keys(cx, "home");
            },
            |app, cx| app.shown(cx) != Some(app.id(cx, "Mailbox")),
        ),
        (
            "a place",
            |app, cx| {
                app.with(cx, |view, window, cx| {
                    view.go_to(Place::Favorites, window, cx);
                });
            },
            |app, cx| {
                app.view.read_with(cx, |view, _| {
                    let list = view.vm.list();
                    list.is_some_and(|list| list.rows().next().is_none())
                })
            },
        ),
        (
            "a new entry",
            |app, cx| app.keys(cx, "cmd-n"),
            |app, cx| app.is_editing(cx) && app.form(cx, |form| form.session.is_new()),
        ),
        (
            "a new password from the panel",
            |app, cx| app.dispatch(cx, &GeneratePassword),
            |app, cx| app.is_editing(cx) && !app.value(cx, EntryField::Password).is_empty(),
        ),
        (
            "a request from the panel",
            |app, cx| {
                let key = app.id(cx, "Alarm");
                app.state.update(cx, |state, cx| {
                    state.select_entry(key.as_str().to_string(), cx);
                });
                cx.run_until_parked();
            },
            |app, cx| app.shown(cx) == Some(app.id(cx, "Alarm")),
        ),
        (
            "the lock",
            |app, cx| app.keys(cx, "cmd-l"),
            |app, cx| !app.is_open(cx),
        ),
        (
            "the lock in the sidebar",
            |app, cx| {
                app.with(cx, |view, window, cx| {
                    let lock = view.host.lock.clone();
                    window.defer(cx, move |window, cx| {
                        lock(&ClickEvent::default(), window, cx);
                    });
                });
            },
            |app, cx| !app.is_open(cx),
        ),
        (
            "the lock from the menu bar",
            |app, cx| {
                cx.update(crate::app::services::menubar::lock_all);
                cx.run_until_parked();
                let _ = app;
            },
            |app, cx| !app.is_open(cx),
        ),
        (
            "the other vaults",
            |app, cx| app.dispatch(cx, &OpenVaultSwitcher),
            |app, cx| app.overlay(cx) == Overlay::VaultSwitcher,
        ),
        (
            "one more vault",
            |app, cx| app.dispatch(cx, &OpenAddVault),
            |app, cx| app.overlay(cx) == Overlay::VaultSwitcher,
        ),
    ];
    let app = open(cx, family());
    for (name, way, there) in ways {
        app.close_dialog(cx);
        app.unlock(cx, "Other", family());
        app.lock_screen_is_gone(cx);
        assert!(
            app.is_open(cx) && app.overlay(cx) == Overlay::None,
            "{name}"
        );
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        for back in ["escape", "enter"] {
            way(&app, cx);
            assert!(app.asks_to_save(cx), "{name} asks");
            assert!(app.focus_of(cx, |focus| &focus.keep), "{name}");
            assert!(app.is_open(cx), "{name}");
            assert_eq!(app.overlay(cx), Overlay::None, "{name}");
            app.wait(cx, QUESTION_RESTS);
            app.tap(cx, back);
            assert!(app.is_editing(cx) && !app.asks_to_save(cx), "{name}");
            assert!(app.cursor_is_in(cx, EntryField::Title), "{name}");
            assert_eq!(app.value(cx, EntryField::Title), "MailboxX", "{name}");
        }
        way(&app, cx);
        app.answers(cx, "cmd-backspace");
        assert!(there(&app, cx), "{name} gets there");
        if app.is_open(cx) {
            assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"], "{name}");
        }
    }
}

/// The same after "Save", once the file has it.
#[gpui::test]
fn saving_on_the_way_out_gets_there_as_well(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let key = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| view.pick(&key, window, cx));
    assert!(app.asks_to_save(cx));
    app.answers(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx), Some(key));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);

    app.edit_entry(cx, "Alarm");
    app.typed(cx, "Y");
    app.keys(cx, "cmd-l");
    assert!(app.is_open(cx));
    app.answers(cx, "cmd-s");
    assert!(!app.is_open(cx), "it locks after the save");
    assert_eq!(saved.titles(), ["AlarmY", "MailboxX", "Savings"]);
}

/// The field somebody was in is gone after the answer, and what they wanted
/// need not take the keyboard. The list has it then.
#[gpui::test]
fn the_keyboard_is_there_as_well(cx: &mut TestAppContext) {
    type Way = fn(&mut MainView, &mut Window, &mut Context<MainView>);
    let ways: [(&str, Way); 6] = [
        ("nothing", |view, window, cx| {
            view.leave_then(|_, _, _| {}, window, cx);
        }),
        ("Security", MainView::open_security),
        ("when someone leaves", |view, window, cx| {
            let shown = view.session.expect("a vault").session();
            let leaves = EndDoes::SomeoneLeaves(OpenVaultId::of(shown).expect("a vault"));
            view.press_end(leaves, &ClickEvent::default(), window, cx);
        }),
        ("a deleted folder", |view, window, cx| {
            let vault = view.state.read(cx).open_vault().expect("a vault");
            let folder = vault.snapshot().root.groups[0].id.clone();
            view.delete_folder(&folder.into(), window, cx);
        }),
        ("a place", |view, window, cx| {
            view.go_to(Place::Favorites, window, cx);
        }),
        ("a command of the menu bar", |view, _, cx| {
            assert!(view.holds_back(|_| {}, cx) || !view.has_unsaved_entry(cx));
        }),
    ];
    // Without a trash a folder goes after a question on its page.
    let mut database = family().database().clone();
    database.meta.recyclebin_enabled = Some(false);
    let snapshot = snapshot_from_database(&database);
    let document = VaultDocument::new(database, snapshot, "pw".into(), None);
    let saved = Saved::open(cx, document);
    let app = &saved.app;
    for (name, way) in ways {
        for answer in ["cmd-s", "cmd-backspace"] {
            app.with(cx, |view, window, cx| {
                view.go_to(Place::AllItems, window, cx);
            });
            app.edit_entry(cx, "Alarm");
            app.go(cx, EntryField::Notes);
            app.typed(cx, "!");
            app.with(cx, way);
            assert!(app.asks_to_save(cx), "{name}");
            app.answers(cx, answer);
            assert!(!app.is_editing(cx), "{name}, {answer}");
            assert!(app.list_has_focus(cx), "{name}, {answer}");
        }
    }
}

/// A save that fails on the way out leaves the form open and goes nowhere.
#[gpui::test]
fn a_failed_save_on_the_way_out_goes_nowhere(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-l");
    app.answers(cx, "cmd-s");
    assert!(app.is_open(cx) && app.is_editing(cx) && !app.asks_to_save(cx));
    assert!(app.form(cx, Editor::failure).is_some());
}

/// Closing the window hides it, which nothing can do in a test. So this one
/// ends with the question.
#[gpui::test]
fn closing_the_window_asks(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-w");
    assert!(app.is_open(cx) && app.asks_to_save(cx));
    app.answers(cx, "escape");
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
}

/// Quit waits for the answer and quits then by itself.
#[gpui::test]
fn quitting_waits_for_the_answer(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    assert!(!cx.update(actions::quit_from_anywhere));
    cx.run_until_parked();
    assert!(app.asks_to_save(cx));
    app.answers(cx, "escape");
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");

    // What lies over the question goes, or nobody could answer it.
    app.open_dialog(cx);
    assert!(!cx.update(actions::quit_from_anywhere));
    cx.run_until_parked();
    assert!(app.asks_to_save(cx));
    assert_eq!(app.overlay(cx), Overlay::None);
}

/// The settings have a window of their own, and nothing is lost in the form
/// beside it, or under a dialog.
#[gpui::test]
fn a_dialog_over_the_form_asks_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-,");
    assert!(settings::is_open(cx));
    assert_eq!(app.overlay(cx), Overlay::None);
    app.open_dialog(cx);
    app.keys(cx, "cmd-e");
    assert_eq!(app.overlay(cx), Overlay::VaultSwitcher);
    app.close_dialog(cx);
    assert!(!app.asks_to_save(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    assert!(app.cursor_is_in(cx, EntryField::Title));

    // From there a new entry comes after the question as well, and so does
    // the lock.
    for keys in ["cmd-n", "cmd-l"] {
        app.open_dialog(cx);
        app.keys(cx, keys);
        assert!(app.asks_to_save(cx), "{keys}");
        assert_eq!(app.overlay(cx), Overlay::None, "{keys}");
        assert!(app.is_open(cx), "{keys}");
        app.answers(cx, "escape");
    }
}

/// A lock that comes by itself asks nobody, and says what it took. Another
/// folder is a change like any other.
#[gpui::test]
fn a_lock_by_itself_does_not_ask(cx: &mut TestAppContext) {
    let app = open(cx, family());
    for is_moved in [false, true] {
        app.unlock(cx, "Other", family());
        app.lock_screen_is_gone(cx);
        if is_moved {
            app.pick(cx, "Mailbox");
            app.dispatch(cx, &MoveEntryToGroup);
            app.keys(cx, "down enter");
        } else {
            app.edit_entry(cx, "Mailbox");
            app.typed(cx, "X");
        }
        cx.update(|cx| lock_all(LockReason::Idle, cx));
        cx.run_until_parked();
        assert!(!app.is_open(cx) && !app.is_editing(cx));
        app.state.update(cx, |state, cx| {
            let (notice, _) = state.notice().expect("it says so");
            assert_eq!(notice.text, tr!("notice.lost_draft"), "{is_moved}");
            let number = notice.number;
            state.close_notice(number, cx);
        });
    }
}

/// Another folder is a change like any other for whoever leaves, too.
#[gpui::test]
fn another_folder_alone_is_asked_about(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.pick(cx, "Mailbox");
    app.dispatch(cx, &MoveEntryToGroup);
    let folder = |cx: &mut TestAppContext| app.form(cx, |form| form.session.folder().to_string());
    let before = folder(cx);
    app.keys(cx, "down enter");
    assert_ne!(folder(cx), before);
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert!(app.is_editing(cx) && app.asks_to_save(cx));
    app.answers(cx, "cmd-backspace");
    assert!(!app.is_editing(cx));
    app.edit_entry(cx, "Mailbox");
    assert_eq!(folder(cx), before, "it is where it was");
}

/// A command in the same moment as such a lock has nothing to wait for: the
/// form goes with the vault.
#[gpui::test]
fn nothing_is_held_back_once_the_vault_is_locked(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let view = app.view.clone();
    let held = cx.update(|cx| {
        lock_all(LockReason::Idle, cx);
        view.update(cx, |view, cx| view.holds_back(|_| {}, cx))
    });
    assert!(!held);
    cx.run_until_parked();
    assert!(!app.is_editing(cx) && !app.asks_to_save(cx));
}

/// Typing into the search does not leave the form, and Escape there belongs to
/// the search.
#[gpui::test]
fn searching_leaves_the_form_open(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-f a l a");
    assert!(app.is_editing(cx) && !app.asks_to_save(cx));
    app.keys(cx, "escape");
    assert!(app.is_editing(cx) && !app.asks_to_save(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    app.keys(cx, "cmd-f a l a down");
    assert!(app.asks_to_save(cx), "a hit is another entry");
}

/// The commands that use the entry do nothing with a form over it: what is in
/// the form is not what is saved.
#[gpui::test]
fn no_command_uses_the_entry_that_is_edited(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    for keys in [
        "cmd-shift-c",
        "alt-cmd-c",
        "cmd-y",
        "cmd-d",
        "cmd-backspace",
    ] {
        app.keys(cx, keys);
        assert_eq!(app.copied(), None, "{keys}");
        assert!(app.is_editing(cx), "{keys}");
    }
    let key = app.id(cx, "Mailbox");
    assert_eq!(app.in_trash(cx, &key), Some(false));
    assert_eq!(app.titles(cx).len(), 3);
}

/// Escape that is held asks and does not answer.
#[gpui::test]
fn a_held_escape_does_not_answer(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.hold(cx, "escape", 5);
    assert!(app.asks_to_save(cx));
}

/// A value in an own field that has no name yet is something to lose as well,
/// for whoever leaves or locks and for a sync that comes.
#[gpui::test]
fn a_value_without_a_name_is_not_lost(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.add(cx, crate::app::editor::Addition::OwnField);
    let number = app.form(cx, |form| form.own.last().expect("the field").number);
    app.go(cx, Key::OwnValue(number));
    app.typed(cx, "4711");
    app.state.update(cx, |state, cx| {
        let theirs = |fields: &mut crate::keepass::EntryDraft| fields.notes = "theirs".into();
        state.pretend_a_sync_came(mailbox.as_str(), theirs, cx);
    });
    cx.run_until_parked();
    let is_there = |cx: &mut TestAppContext| {
        assert_eq!(app.input(cx, Key::OwnValue(number)), "4711");
        assert!(
            app.view
                .read_with(cx, |view, cx| view.has_unsaved_entry(cx))
        );
    };
    is_there(cx);
    for keys in ["escape", "cmd-l"] {
        app.keys(cx, keys);
        assert!(app.is_open(cx) && app.asks_to_save(cx), "{keys}");
        app.answers(cx, "escape");
        is_there(cx);
    }
    // It cannot be saved without a name, so nobody gets away with "Save".
    app.keys(cx, "cmd-l");
    app.answers(cx, "cmd-s");
    assert!(app.is_open(cx));
    assert!(app.cursor_is_in(cx, Key::OwnName(number)));
    is_there(cx);
}

/// The bar counts it like everything else that a save would have to take
/// along, or it would ask about something it has never spoken of.
#[gpui::test]
fn a_value_without_a_name_is_counted(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    let says = |cx: &mut TestAppContext, changes: usize| {
        let words = tp!("main.edit.changes", changes);
        let said = heard::again(&mut app.see(cx));
        said.iter().any(|it| it.texts().contains(&&*words))
    };
    app.add(cx, crate::app::editor::Addition::OwnField);
    assert!(!says(cx, 1), "it is empty");
    let number = app.form(cx, |form| form.own.last().expect("the field").number);
    app.go(cx, Key::OwnValue(number));
    app.typed(cx, "4711");
    assert!(says(cx, 1));
    // A name that nobody can see is counted once, and not as a name as well.
    for name in ["\u{200b}", "Room"] {
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_mut().expect("the form");
            let row = editor.row(number).expect("the field");
            let mut field = editor.session.fields().custom_fields[row].clone();
            field.key = name.into();
            editor.session.set_extra(row, field);
            view.form_changed(window, cx);
        });
        assert!(says(cx, 1), "{name:?}");
    }
}

/// Of several fields with one name a save could only take the last. If that is
/// as in the file, nothing would be different, and what the others have would
/// be gone.
#[gpui::test]
fn a_field_under_a_name_that_is_there_is_not_lost(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Savings");
    for value in ["Quay", "Harbor"] {
        app.add(cx, crate::app::editor::Addition::OwnField);
        app.typed(cx, "Branch");
        app.keys(cx, "enter");
        app.typed(cx, value);
    }
    let words = tp!("main.edit.changes", 2_usize);
    let said = heard::again(&mut app.see(cx));
    assert!(said.iter().any(|it| it.texts().contains(&&*words)));

    app.keys(cx, "cmd-s");
    let refused = app.form(cx, |form| form.refused.clone());
    let why = tr!("editor.field_name.twice", field = "Branch");
    assert_eq!(refused, Some(why));
    let other = app.id(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.pick(&other, window, cx));
    assert!(app.asks_to_save(cx));
    app.answers(cx, "escape");
    assert_eq!(app.form(cx, |form| form.entry.clone()), Some(key));
}

/// One that the file has without a name is not from here, and nobody is asked
/// about it.
#[gpui::test]
fn a_value_the_file_has_without_a_name_asks_nothing(cx: &mut TestAppContext) {
    let odd = vault(|root| {
        new("Alarm").add(root);
        new("Odd").field("", "4711").add(root);
    });
    let app = open(cx, odd);
    app.pick(cx, "Alarm");
    let odd = app.id(cx, "Odd");
    app.with(cx, |view, window, cx| {
        let session = view.state.read(cx).open_editor(odd.as_str());
        view.begin(session.expect("the entry"), window, cx);
    });
    app.typed(cx, "X");
    app.keys(cx, "backspace escape");
    assert!(!app.is_editing(cx) && !app.asks_to_save(cx));
}

/// The same value once more in a field added here is not the one in the file.
/// It is asked about, and a save goes to the name that is missing.
#[gpui::test]
fn a_second_value_without_a_name_is_not_lost(cx: &mut TestAppContext) {
    let odd = vault(|root| {
        new("Alarm").add(root);
        new("Odd").field("", "4711").add(root);
    });
    let app = open(cx, odd);
    app.pick(cx, "Alarm");
    let odd = app.id(cx, "Odd");
    app.with(cx, |view, window, cx| {
        let session = view.state.read(cx).open_editor(odd.as_str());
        view.begin(session.expect("the entry"), window, cx);
    });
    app.add(cx, crate::app::editor::Addition::OwnField);
    let number = app.form(cx, |form| {
        assert_eq!(form.own.len(), 2);
        let added = form.own.iter().max_by_key(|own| own.row);
        added.expect("the field").number
    });
    app.go(cx, Key::OwnValue(number));
    app.typed(cx, "4711");
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx));
    app.answers(cx, "cmd-s");
    assert!(app.is_editing(cx));
    assert!(app.cursor_is_in(cx, Key::OwnName(number)));
    assert_eq!(app.input(cx, Key::OwnValue(number)), "4711");
}

/// Why there is no form is said once and nowhere else. A small list has two
/// lines for it, and the rows begin under them.
#[gpui::test]
fn what_cannot_be_done_is_not_cut(cx: &mut TestAppContext) {
    let tags: Vec<String> = (0..1_001).map(|tag| format!("tag {tag}")).collect();
    let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
    let app = open(
        cx,
        vault(|root| {
            new("Archive").login("nora", "pw").tags(&tags).add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    cx.update(|cx| ds::apply_choice(ThemeChoice::Light, TextSize::Large, None, cx));
    app.see(cx).simulate_resize(size(px(900.), px(600.)));
    app.pick(cx, "Archive");
    let row = |cx: &mut TestAppContext| app.at(cx, "fp-entry-row").expect("a row").top();
    let before = row(cx);
    app.keys(cx, "cmd-e");
    let text = app.at(cx, "fp-list-refusal").expect("the sentence");
    let head = app.at(cx, "fp-list-head").expect("the head");
    let line = px(TextStyle::Callout.line_height()) * (15. / 13.);
    let lines = text.size.height / line;
    assert!((lines - 2.).abs() < 0.1, "{lines}");
    assert!(text.right() <= head.right() - px(8.), "{text:?} {head:?}");
    assert!(text.bottom() <= head.bottom(), "{text:?} {head:?}");
    assert!(row(cx) >= head.bottom() && row(cx) > before);

    // Something else to do takes it away again.
    app.with(cx, |view, window, cx| view.acted(window, cx));
    assert_eq!(row(cx), before);
}

/// The form goes over the whole entry with every key, so one with too much in
/// it can only be read. The window says so on every way into the form, and
/// says nothing about an entry that a sync has just taken away.
#[gpui::test]
fn an_entry_with_too_much_in_it_is_only_read(cx: &mut TestAppContext) {
    let tags: Vec<String> = (0..1_001).map(|tag| format!("tag {tag}")).collect();
    let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
    let document = vault(|root| {
        new("Archive").login("nora", "pw").tags(&tags).add(root);
    });
    let app = open(cx, document);
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Archive");
    let ways = [
        Begin::Name,
        Begin::In(EntryField::Password),
        Begin::In(EntryField::Expires),
        Begin::Places,
    ];
    for way in ways {
        app.with(cx, |view, window, cx| {
            view.news = None;
            view.edit_shown(way, window, cx);
        });
        assert!(!app.is_editing(cx));
        assert_eq!(app.says(cx), Some(tr!("editor.too_much")));
    }
    app.with(cx, |view, _, _| view.news = None);
    app.keys(cx, "cmd-e");
    assert_eq!(app.says(cx), Some(tr!("editor.too_much")));

    app.with(cx, |view, _, _| view.news = None);
    app.the_sync_brings(cx, |database| {
        change_entry(database, "Archive", |entry| entry.remove());
    });
    app.with(cx, |view, window, cx| {
        view.edit_shown(Begin::Name, window, cx);
        assert!(!view.is_editing());
        assert_eq!(view.news, None);
    });
}

/// A file that cannot be a vault does not take the place of the open one, so
/// the form asks nothing. The head of the list says what is wrong with it.
#[gpui::test]
fn a_file_that_is_no_vault_asks_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let vault = app.vault_shown(cx);
    let says = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.news.clone());
    for edited in [false, true] {
        if edited {
            app.edit_entry(cx, "Mailbox");
            app.typed(cx, "X");
        }
        assert_eq!(says(cx), None);
        app.shell(cx, |shell, window, cx| {
            shell.open_vault_from_outside("/nonexistent/Rechnung.pdf".into(), window, cx);
        });
        assert_eq!(says(cx), Some(no_vault("Rechnung.pdf")));
        assert_eq!(app.vault_shown(cx), vault);
        assert_eq!(app.is_editing(cx), edited);
        assert!(!app.asks_to_save(cx));
        app.with(cx, |view, window, cx| view.acted(window, cx));
    }
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
}
