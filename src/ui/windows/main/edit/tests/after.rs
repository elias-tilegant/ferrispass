//! After ⌘S the change is in the open vault, and the form has nothing to lose
//! any more. Whether it gets into the file is the vault's to look after, also
//! when somebody goes away meanwhile: one test for each way.

use gpui::EntityInputHandler as _;

use super::*;
use crate::app::EditorState;
use crate::app::actions::{
    self, CopyCode, CopyPassword, CopyUrl, CopyUsername, DeleteEntry, DuplicateEntry, EditEntry,
    LockVault, MoveEntryToGroup, OpenSettings, PerformAutoTypeForSelected, RestartToUpdate,
};
use crate::app::editor::Addition;
use crate::keepass::EntryDraft;

impl App {
    /// Saves, and stops while the file is being written.
    pub(super) fn begins_to_save(&self, cx: &mut TestAppContext) {
        self.window
            .update(cx, |_, window, cx| {
                self.view.update(cx, |view, cx| {
                    view.answer(Answer::Save, None, window, cx);
                    let editor = view.editor.as_ref().expect("the form stays");
                    assert_eq!(editor.state, EditorState::OnItsWay);
                });
            })
            .expect("the window");
    }

    pub(super) fn unsaved(&self, cx: &mut TestAppContext) -> usize {
        self.state
            .read_with(cx, |state, _| state.unsaved_vaults().len())
    }
}

/// The form of an entry with a change that did not get into the file.
pub(super) fn failed(cx: &mut TestAppContext) -> App {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    let state = app.form(cx, |form| form.state);
    assert!(matches!(state, EditorState::NotSaved(_)));
    app
}

/// The same while the file is being written.
fn on_its_way(cx: &mut TestAppContext) -> Saved {
    let saved = Saved::open(cx, family());
    saved.app.edit_entry(cx, "Mailbox");
    saved.app.typed(cx, "X");
    saved.app.begins_to_save(cx);
    saved
}

const WITH_THE_CHANGE: [&str; 3] = ["Alarm", "MailboxX", "Savings"];

/// A sync comes while the file is written. Whoever waits for the save sees at
/// the top that it did not work out, and the next step is Save.
#[gpui::test]
fn a_sync_during_a_save_is_not_missed(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, consultant());
    let app = &saved.app;
    let small = gpui::size(gpui::px(900.), gpui::px(600.));
    app.see(cx).simulate_resize(small);
    let system = app.id(cx, "NHQ 100");
    app.edit_entry(cx, "NHQ 100");
    app.typed(cx, "X");
    app.go(cx, EntryField::Notes);
    app.keys(cx, "cmd-l");
    assert!(app.asks_to_save(cx));
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_ref().expect("open");
        let end = -editor.scroll.max_offset().y;
        editor.scroll.set_offset(gpui::point(gpui::px(0.), end));
    });
    let far_down = app.form(cx, |form| form.scroll.offset().y);
    assert!(far_down < gpui::px(0.));
    app.begins_to_save(cx);
    app.state.update(cx, |state, cx| {
        let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
        state.pretend_a_sync_came(system.as_str(), theirs, cx);
    });
    cx.run_until_parked();
    let state = app.form(cx, |form| form.state);
    assert_eq!(state, EditorState::Replaced { is_gone: false });
    assert_eq!(app.value(cx, EntryField::Title), "NHQ 100X");
    assert!(app.is_open(cx) && !app.asks_to_save(cx), "nobody leaves");
    assert!(app.form(cx, |form| form.saving.is_none()));
    assert_eq!(app.form(cx, |form| form.scroll.offset().y), gpui::px(0.));
    assert!(app.is_focused(cx, |view| {
        view.editor.as_ref().expect("open").focus.save.clone()
    }));
}

#[gpui::test]
fn a_lock_by_hand_waits_for_the_file(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.keys(cx, "cmd-l");
    assert!(!app.is_open(cx) && !app.is_editing(cx));
    assert_eq!(app.unsaved(cx), 1, "it is behind the lock");
    app.state.read_with(cx, |state, _| {
        assert!(
            state.failed_save_behind_the_lock().is_some(),
            "which says so"
        );
    });
}

#[gpui::test]
fn a_lock_by_hand_does_not_stop_a_save(cx: &mut TestAppContext) {
    let saved = on_its_way(cx);
    let app = &saved.app;
    app.window
        .update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(LockVault), cx);
        })
        .expect("the window");
    cx.run_until_parked();
    assert!(!app.is_open(cx) && !app.is_editing(cx));
    assert_eq!(app.unsaved(cx), 0);
    assert_eq!(saved.titles(), WITH_THE_CHANGE);
}

#[gpui::test]
fn quitting_waits_for_the_file(cx: &mut TestAppContext) {
    let app = failed(cx);
    assert!(!cx.update(actions::quit_from_anywhere), "it says so first");
    cx.run_until_parked();
    assert_eq!(app.titles(cx), WITH_THE_CHANGE);
}

#[gpui::test]
fn quitting_does_not_stop_a_save(cx: &mut TestAppContext) {
    let saved = on_its_way(cx);
    assert!(!cx.update(actions::quit_from_anywhere));
    cx.run_until_parked();
    assert_eq!(saved.titles(), WITH_THE_CHANGE);
}

/// Closing the window hides it, which nothing can do in a test. So these end
/// where it does not close.
#[gpui::test]
fn closing_the_window_waits_for_the_file(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.keys(cx, "cmd-w");
    assert!(app.is_open(cx));
    assert_eq!(app.titles(cx), WITH_THE_CHANGE);
}

#[gpui::test]
fn closing_the_window_does_not_stop_a_save(cx: &mut TestAppContext) {
    let saved = on_its_way(cx);
    cx.update(actions::close_main_window);
    cx.run_until_parked();
    assert!(saved.app.is_open(cx));
    assert_eq!(saved.titles(), WITH_THE_CHANGE);
}

/// A restart asks what quitting asks.
#[gpui::test]
fn an_update_waits_for_the_file(cx: &mut TestAppContext) {
    let app = failed(cx);
    cx.update(|cx| cx.dispatch_action(&RestartToUpdate));
    cx.run_until_parked();
    let waits = cx.update(actions::quit_waits_for_a_save);
    assert!(!waits, "it was said, so the next one goes through");
    assert_eq!(app.titles(cx), WITH_THE_CHANGE);
}

#[gpui::test]
fn an_update_does_not_stop_a_save(cx: &mut TestAppContext) {
    let saved = on_its_way(cx);
    cx.update(|cx| cx.dispatch_action(&RestartToUpdate));
    cx.run_until_parked();
    assert!(saved.app.is_open(cx));
    assert_eq!(saved.titles(), WITH_THE_CHANGE);
}

/// Another vault takes the window, and the one before stays open behind it
/// with what is not in its file.
#[gpui::test]
fn another_vault_leaves_the_change_where_it_is(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.state.update(cx, |state, cx| {
        state.request_password("/nowhere/Other.kdbx".into(), cx);
    });
    cx.run_until_parked();
    assert!(!app.is_open(cx) && !app.is_editing(cx));
    assert_eq!(app.unsaved(cx), 1);
}

#[gpui::test]
fn another_vault_does_not_stop_a_save(cx: &mut TestAppContext) {
    let saved = on_its_way(cx);
    saved.app.state.update(cx, |state, cx| {
        state.request_password("/nowhere/Other.kdbx".into(), cx);
    });
    cx.run_until_parked();
    assert_eq!(saved.app.unsaved(cx), 0);
    assert_eq!(saved.titles(), WITH_THE_CHANGE);
}

/// What the menu bar offers for an entry does nothing with the one behind the
/// settings or a dialog, whether it is edited or read.
#[gpui::test]
fn no_command_reaches_the_entry_behind_a_dialog(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let commands: [&dyn gpui::Action; 9] = [
        &EditEntry,
        &DeleteEntry,
        &DuplicateEntry,
        &MoveEntryToGroup,
        &PerformAutoTypeForSelected,
        &CopyUsername,
        &CopyPassword,
        &CopyUrl,
        &CopyCode,
    ];
    let key = app.pick(cx, "Mailbox");
    for edited in [false, true] {
        for over in [Overlay::Settings, Overlay::VaultSwitcher] {
            for command in commands {
                let name = command.name();
                if edited && !app.is_editing(cx) {
                    app.edit_entry(cx, "Mailbox");
                    app.typed(cx, "X");
                }
                app.state
                    .update(cx, |state, cx| state.open_overlay(over.clone(), cx));
                cx.run_until_parked();
                app.dispatch(cx, command);
                assert_eq!(app.overlay(cx), over, "{name}");
                assert_eq!(app.is_editing(cx), edited, "{name}");
                assert_eq!(app.copied(), None, "{name}");
                assert_eq!(app.in_trash(cx, &key), Some(false), "{name}");
                assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"], "{name}");
                assert!(!app.asks_to_save(cx), "{name}");
                app.close_dialog(cx);
            }
        }
    }
    assert!(crate::autotype::typer::fake::take_typed().is_empty());
}

/// Whoever asks for another entry in the panel sees the question, also when
/// something lay over the form. With nothing to lose the keyboard stays with
/// what lies over it.
#[gpui::test]
fn a_request_from_the_panel_is_asked_where_it_shows(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let alarm = app.id(cx, "Alarm");
    app.edit_entry(cx, "Mailbox");
    app.open_dialog(cx);
    let asks_for_it = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            state.select_entry(alarm.as_str().to_string(), cx);
        });
        cx.run_until_parked();
    };
    asks_for_it(cx);
    assert!(!app.is_editing(cx) && !app.list_has_focus(cx));
    app.close_dialog(cx);
    assert_eq!(app.shown(cx), Some(alarm.clone()));

    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.open_dialog(cx);
    asks_for_it(cx);
    assert!(app.asks_to_save(cx));
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.focus_of(cx, |focus| &focus.keep));
}

/// A save that ends while something lies over the window takes nobody's
/// keyboard, whatever came of it and wherever it leads.
#[gpui::test]
fn a_save_that_ends_behind_a_dialog_takes_no_focus(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    for (works, leaves) in [(true, false), (true, true), (false, false), (false, true)] {
        if !works {
            // Without its folder the file cannot be written.
            let _ = std::fs::remove_dir_all(saved.folder.path());
        }
        app.edit_entry(cx, "Savings");
        app.go(cx, EntryField::Username);
        app.typed(cx, "1");
        if leaves {
            let alarm = app.id(cx, "Alarm");
            app.with(cx, |view, window, cx| view.pick(&alarm, window, cx));
            app.wait(cx, QUESTION_RESTS);
        }
        app.begins_to_save(cx);
        app.window
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(OpenSettings), cx);
            })
            .expect("the window");
        cx.run_until_parked();
        assert_eq!(app.overlay(cx), Overlay::Settings);
        assert_eq!(app.is_editing(cx), !works);
        let in_the_view = app.view.read_with(cx, |view, _| {
            let mut there = vec![view.edit_focus.clone(), view.list_focus.clone()];
            there.extend(view.editor.as_ref().map(|editor| editor.focus.save.clone()));
            there
        });
        for focus in in_the_view {
            let there = app.is_focused(cx, |_| focus);
            assert!(!there, "works {works}, leaves {leaves}");
        }
        app.close_dialog(cx);
        if !works {
            app.leave_the_editor(cx);
        }
    }
}

/// Who typed on and took it back has nothing more to save, so the form closes
/// with the save. Who has typed something else keeps it.
#[gpui::test]
fn a_form_closes_unless_somebody_goes_on(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.begins_to_save(cx);
    app.with(cx, |view, _, _| {
        view.editor.as_mut().expect("open").touched = true;
    });
    assert!(!app.is_editing(cx));

    app.edit_entry(cx, "MailboxX");
    app.typed(cx, "Y");
    app.begins_to_save(cx);
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_text(EntryField::Username, "nora");
        editor.touched = true;
    });
    assert!(app.is_editing(cx));
    assert_eq!(app.value(cx, EntryField::Username), "nora");
    assert_eq!(saved.titles(), ["Alarm", "MailboxXY", "Savings"]);
    app.leave_the_editor(cx);

    // Half a letter is somebody who goes on, and so is a field without a name.
    let goes_on: [fn(&App, &mut TestAppContext); 2] = [
        |app, cx| {
            app.compose(cx, EntryField::Title, |state, window, cx| {
                state.replace_and_mark_text_in_range(None, "^", None, window, cx);
            });
        },
        |app, cx| app.add(cx, Addition::OwnField),
    ];
    for goes_on in goes_on {
        app.edit_entry(cx, "Alarm");
        app.go(cx, EntryField::Notes);
        app.typed(cx, "Z");
        app.go(cx, EntryField::Title);
        app.begins_to_save(cx);
        goes_on(app, cx);
        assert_eq!(app.form(cx, |form| form.state), EditorState::InFile);
        assert!(app.is_editing(cx));
        app.leave_the_editor(cx);
    }
}

/// The vault refuses a folder that is gone. What it had asked before is still
/// open then, and the keyboard is on something that is there.
#[gpui::test]
fn a_refused_save_keeps_the_question(cx: &mut TestAppContext) {
    let app = open(cx, family());
    for (user, takes_the_other) in [("first", false), ("second", true)] {
        let key = app.edit_entry(cx, "Mailbox");
        app.go(cx, EntryField::Username);
        app.typed(cx, "1");
        app.edit(cx, &key, |mine| mine.username = user.into());
        app.keys(cx, "cmd-s");
        let home = app.form(cx, |form| form.session.folder().to_string());
        app.with(cx, |view, _, _| {
            let editor = view.editor.as_mut().expect("open");
            editor.session.set_folder("no folder");
        });
        app.answers(cx, "cmd-s");
        assert!(app.form(cx, |form| form.refused.is_some()));
        assert_eq!(app.form(cx, |form| form.questions.len()), 1);
        app.with(cx, |view, _, _| {
            let editor = view.editor.as_mut().expect("open");
            editor.session.set_folder(&home);
        });
        if takes_the_other {
            // Command-S said "mine" before it was refused, and nothing was
            // written. The other answer counts all the same.
            app.wait(cx, QUESTION_RESTS);
            app.with(cx, |view, window, cx| {
                let takes = Answer::TakeOther(EntryField::Username);
                view.answer(takes, None, window, cx);
            });
            assert_eq!(app.value(cx, EntryField::Username), user);
            assert!(app.form(cx, |form| form.changes().is_empty()));
        }
        app.answers(cx, "cmd-s");
        if app.is_editing(cx) {
            assert!(app.form(cx, |form| form.refused.is_none()));
            assert!(app.form(cx, |form| form.questions.is_empty()));
            app.leave_the_editor(cx);
        }
    }
}

/// "Discard" can be refused as well, and its verb is gone then.
#[gpui::test]
fn a_refusal_can_be_read_and_answered(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.typed(cx, "X");
    app.keys(cx, "escape");
    assert!(app.focus_of(cx, |focus| &focus.keep));
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_ref().expect("open");
        editor
            .scroll
            .set_offset(gpui::point(gpui::px(0.), gpui::px(-80.)));
        view.refuse(&crate::keepass::MutationError::GroupNotFound, window, cx);
    });
    assert!(!app.asks_to_save(cx));
    assert!(app.form(cx, |form| form.failure().is_some()));
    assert_eq!(app.form(cx, |form| form.scroll.offset().y), gpui::px(0.));
    assert!(app.focus_of(cx, |focus| &focus.save));
}
