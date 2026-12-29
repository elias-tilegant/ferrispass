//! Saving, and what can stand in its way.

use std::time::Duration;

use gpui::{VisualTestContext, px, size};

use super::*;
use crate::app::EditorState;
use crate::app::actions::EditEntry;
use crate::keepass::EntryDraft;
use crate::ui::ds::components::main_window::heard;
use crate::ui::windows::panel::tests::launches;

/// The form closes once the file has it, and the page shows the entry.
#[gpui::test]
fn a_change_is_saved_and_shown(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, " 2");
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx), Some(key));
    assert_eq!(saved.titles(), ["Alarm", "Mailbox 2", "Savings"]);
    assert!(app.is_focused(cx, |view| view.edit_focus.clone()));
}

#[gpui::test]
fn a_new_entry_is_saved_and_shown(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.keys(cx, "cmd-n");
    app.typed(cx, "Library");
    app.go(cx, EntryField::Password);
    app.typed(cx, "pw-books");
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx), Some(app.id(cx, "Library")));
    assert_eq!(saved.titles(), ["Alarm", "Library", "Mailbox", "Savings"]);
}

/// The button says why it is calm, and ⌘S goes to the field it is about.
#[gpui::test]
fn a_save_that_cannot_be_goes_to_the_reason(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.keys(cx, "cmd-n");
    app.go(cx, EntryField::Username);
    app.typed(cx, "nora");
    app.keys(cx, "cmd-s");
    assert!(app.cursor_is_in(cx, EntryField::Title));
    assert!(app.is_editing(cx));
    app.keys(cx, "cmd-backspace escape");
    app.answers(cx, "cmd-backspace");
    assert!(!app.is_editing(cx));
    app.wait(cx, QUESTION_RESTS);

    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(crate::app::editor::Addition::ValidUntil, window, cx);
    });
    app.typed(cx, "soon");
    app.go(cx, EntryField::Title);
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    assert!(app.cursor_is_in(cx, EntryField::Expires));
    assert_eq!(app.input(cx, EntryField::Expires), "soon");
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"]);

    app.keys(cx, "escape");
    app.answers(cx, "cmd-backspace");
    app.wait(cx, QUESTION_RESTS);
    app.edit_entry(cx, "Mailbox");
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx), "there is nothing to save");
}

/// Nothing is lost when the file cannot be written: the form stays, says so,
/// and takes the next try or gives up.
#[gpui::test]
fn a_failed_save_keeps_the_form(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    assert!(matches!(
        app.form(cx, |form| form.state),
        EditorState::NotSaved(_)
    ));
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    assert_eq!(app.form(cx, |form| form.changes().len()), 1);
    let save = |view: &MainView| view.editor.as_ref().expect("open").focus.save.clone();
    assert!(app.is_focused(cx, save), "the next try is one key away");

    // "Close" leaves the change in the open vault, and does not ask.
    app.answers(cx, "escape");
    assert!(!app.is_editing(cx));
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings"]);

    app.edit_entry(cx, "Alarm");
    app.typed(cx, "Y");
    app.keys(cx, "cmd-s");
    app.leave_the_editor(cx);
    assert!(!app.is_editing(cx));
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings"]);
}

/// A sync brings another name while the own one is in the open vault only. The
/// form says so and keeps what was typed, and nobody loses it without a word.
#[gpui::test]
fn what_a_sync_replaced_is_a_change_again(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let mailbox = app.id(cx, "Mailbox");
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    app.go(cx, EntryField::Username);
    app.state.update(cx, |state, cx| {
        let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
        state.pretend_a_sync_came(mailbox.as_str(), theirs, cx);
    });
    cx.run_until_parked();
    let state = app.form(cx, |form| form.state);
    assert_eq!(state, EditorState::Replaced { is_gone: false });
    assert!(app.form(cx, |form| form.failure(None)).is_none());
    assert!(app.form(cx, Editor::replaced).is_some());
    assert!(app.at(cx, "fp-edit-says-sign").is_some(), "it says so");
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    assert_eq!(app.titles(cx), ["Alarm", "Post", "Savings"]);
    assert!(
        app.cursor_is_in(cx, EntryField::Username),
        "nobody is moved"
    );

    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx));
    app.answers(cx, "cmd-s");
    assert_eq!(app.form(cx, |form| form.questions.len()), 1);
    assert!(app.form(cx, Editor::replaced).is_some());
    app.answers(cx, "cmd-s");
    let state = app.form(cx, |form| form.state);
    assert!(
        matches!(state, EditorState::NotSaved(_)),
        "the file is as it was"
    );
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings"]);
}

/// Whoever types back what was there before has nothing left to save, and is
/// told nothing any more.
#[gpui::test]
fn what_a_sync_replaced_can_be_typed_back(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let mailbox = app.id(cx, "Mailbox");
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    app.state.update(cx, |state, cx| {
        let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
        state.pretend_a_sync_came(mailbox.as_str(), theirs, cx);
    });
    cx.run_until_parked();
    let words = app.form(cx, Editor::replaced).expect("it says so");
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_mut().expect("open");
        let seen = std::mem::replace(&mut editor.state, EditorState::Replaced { is_gone: true });
        assert_ne!(editor.replaced(), Some(words), "an entry that is gone");
        editor.state = seen;
    });
    app.go(cx, EntryField::Title);
    app.keys(cx, "cmd-a");
    app.typed(cx, "Mailbox");
    assert!(app.form(cx, Editor::replaced).is_none());
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx), "and nothing is asked");
    assert_eq!(app.titles(cx), ["Alarm", "Post", "Savings"]);
}

/// Who types on while the file is written is not taken out of the field when
/// that fails.
#[gpui::test]
fn a_failed_save_leaves_the_cursor_to_who_types_on(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Save, None, window, cx);
        view.editor.as_mut().expect("open").touched = true;
    });
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    assert!(app.cursor_is_in(cx, EntryField::Title));
}

/// What did not get into the file is still a change when the entry is opened
/// again. It can go, and it can stay.
#[gpui::test]
fn what_is_not_in_the_file_is_still_a_change(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    app.answers(cx, "escape");
    app.edit_entry(cx, "MailboxX");
    assert_eq!(app.form(cx, |form| form.changes().len()), 1);
    assert!(
        app.form(cx, |form| form.failure(None)).is_some(),
        "it says so at once"
    );
    app.answers(cx, "escape");
    assert!(!app.is_editing(cx), "nothing was typed here");
    app.edit_entry(cx, "MailboxX");
    app.leave_the_editor(cx);
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"]);
}

/// The same field was changed elsewhere: the form says so and shows both, and
/// a press that was on its way is no answer.
#[gpui::test]
fn a_change_from_elsewhere_is_asked_about(cx: &mut TestAppContext) {
    let app = open(cx, family());
    for takes_it in [false, true] {
        app.unlock(cx, "Other", family());
        let key = app.edit_entry(cx, "Mailbox");
        app.go(cx, EntryField::Username);
        app.typed(cx, "1");
        app.edit(cx, &key, |mine| mine.username = "elsewhere".into());
        app.keys(cx, "cmd-s");
        assert_eq!(app.form(cx, |form| form.questions.len()), 1);
        app.keys(cx, "cmd-s");
        assert_eq!(app.form(cx, |form| form.questions.len()), 1, "too early");
        app.wait(cx, QUESTION_RESTS);
        if takes_it {
            app.with(cx, |view, window, cx| {
                let other = Answer::TakeOther(EntryField::Username);
                view.answer(other, None, window, cx);
            });
            assert_eq!(app.value(cx, EntryField::Username), "elsewhere");
        } else {
            app.keys(cx, "cmd-s");
            let user = app.state.update(cx, |state, _| {
                let opened = state.document_for_test().open_entry(key.as_str());
                opened.expect("the entry").fields().username.clone()
            });
            assert_eq!(user, "nora@example.org1");
        }
    }
}

/// An entry can grow without end elsewhere while its form is open. A text is
/// laid out whole, so the form draws the start of it, and takes all of it.
#[gpui::test]
fn a_long_value_from_elsewhere_shows_its_start(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Username);
    app.typed(cx, "1");
    let long = "elsewhere ".repeat(20_000);
    app.edit(cx, &key, |mine| mine.username.clone_from(&long));
    app.keys(cx, "cmd-s");
    assert_eq!(app.form(cx, |form| form.questions.len()), 1);
    let said = heard::again(&mut app.see(cx));
    let longest = said
        .iter()
        .map(|it| it.name.len().max(it.value.len()))
        .max();
    assert!(longest.expect("the form says something") < 2_000);
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        let other = Answer::TakeOther(EntryField::Username);
        view.answer(other, None, window, cx);
    });
    assert_eq!(app.value(cx, EntryField::Username), long);
}

/// The name and the folder stand over the fields, so what is asked about them
/// comes before the first field and does not repeat what stands there.
#[gpui::test]
fn a_name_from_elsewhere_stands_under_the_head(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "1");
    // It is shown as on the page, without the mark that turns the direction.
    app.edit(cx, &key, |mine| mine.title = "Else\u{202e}where".into());
    app.keys(cx, "cmd-s");
    assert_eq!(app.form(cx, |form| form.questions.len()), 1);
    let said = heard::again(&mut app.see(cx));
    let texts = said.iter().flat_map(|it| [&*it.name, &*it.value]);
    let there = texts
        .filter(|text| text.contains("where"))
        .collect::<Vec<_>>();
    assert!(there.iter().any(|text| text.contains("Elsewhere")));
    assert!(!there.iter().any(|text| text.contains('\u{202e}')));
    let first = app.form(cx, |form| {
        let field = form.boxes.get(1).expect("the first field");
        field.seen.get().expect("it is drawn")
    });
    let mut window = VisualTestContext::from_window(app.window, cx);
    let other = window.debug_bounds("fp-other-version");
    let other = other.expect("the name from elsewhere");
    assert!(other.bottom() <= first.top());
}

/// The entry went to the trash meanwhile: a second save brings it back.
#[gpui::test]
fn a_deleted_entry_comes_back(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Savings");
    app.typed(cx, "X");
    app.state.update(cx, |state, cx| {
        state.delete_entry(key.as_str(), cx).expect("it is deleted");
    });
    cx.run_until_parked();
    assert!(app.is_editing(cx), "what is in the form is not lost");
    assert!(
        app.form(cx, |form| form.kind_now()) == crate::ui::vm::main::ListKind::Web,
        "it still looks like itself"
    );
    app.keys(cx, "cmd-s");
    assert!(app.form(cx, |form| form.deleted.is_some()));
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(app.in_trash(cx, &key), Some(false));
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "SavingsX"]);
    let says = app.says(cx).expect("it says where the entry is");
    assert_eq!(says, "Saved. The entry is out of the trash and in “Bank”.");
}

/// Somebody moves the entry on another Mac while it is edited here. It stays
/// where it was moved to, and the save says so.
#[gpui::test]
fn a_move_elsewhere_is_said_after_the_save(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, " 2");
    app.state.update(cx, |state, cx| {
        let bank = &state.open_vault().expect("open").snapshot().root.groups[0];
        let bank = bank.id.clone();
        state.move_entry(key.as_str(), &bank, cx).expect("moved");
    });
    cx.run_until_parked();
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    let says = app.says(cx).expect("it says where the entry is");
    assert_eq!(
        says,
        "Saved. The entry was moved in the meantime and is in “Bank” now."
    );

    // Nobody has moved it since.
    app.wait(cx, QUESTION_RESTS);
    app.edit_entry(cx, "Mailbox 2");
    app.typed(cx, "3");
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_ne!(app.says(cx), Some(says));
}

/// After a new password the page says where else to change it, with the way
/// to the one before.
#[gpui::test]
fn a_rolled_password_leaves_a_step_open(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    let rolled = app.value(cx, EntryField::Password);
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert!(app.is_focused(cx, |view| view.action_focus.clone()));
    let step = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.open_step(key.as_str()))
    };
    assert!(step(cx).is_some_and(|step| step.has_previous));
    app.with(cx, |view, window, cx| view.copy_previous(&key, window, cx));
    assert_eq!(app.copied().as_deref(), Some("pw-mail"));
    app.view.read_with(cx, |view, cx| {
        let (copied, _) = view.copy_elsewhere(cx).expect("the head says so");
        assert_eq!(copied.label, crate::tr!("main.password.previous"));
        let at_the_line = view.copy_at(&key, &crate::ui::vm::main::FieldId::Password, None);
        assert!(!at_the_line.1, "the new one was not copied");
    });
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some(rolled.as_str()));

    // "Done" stands beside the button that copies the one before.
    app.with(cx, |view, window, cx| {
        let focus = view.step_focus.clone();
        window.focus(&focus, cx);
    });
    app.keys(cx, "tab");
    app.tap(cx, "enter");
    assert_eq!(step(cx), None);
    assert!(app.list_has_focus(cx));
}

/// On the page Security the notice of a new password begins as the step does.
/// So only the way on is left of it, until the step is done.
#[gpui::test]
fn on_the_page_security_a_new_password_is_said_once(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.go_to_security(cx);
    let key = app.pick(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "enter");
    assert!(app.is_editing(cx));
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-s");
    app.wait(cx, Duration::from_secs(2));
    assert_eq!(app.shown(cx), Some(key.clone()));
    let drawn = |cx: &mut TestAppContext| {
        ["fp-notice", "fp-advice", "fp-main-action"].map(|part| app.at(cx, part).is_some())
    };
    assert_eq!(app.headline(cx).as_deref(), Some("New password saved"));
    assert_eq!(drawn(cx), [true, false, true]);
    app.state
        .update(cx, |state, cx| state.finish_step(key.as_str(), cx));
    cx.run_until_parked();
    assert_eq!(drawn(cx), [false, true, true]);
    app.keys(cx, "enter");
    assert_ne!(app.shown(cx), Some(key), "Return goes on");
}

/// In a small window the button to the next entry says "Continue", and not half
/// a name.
#[gpui::test]
fn the_button_to_the_next_entry_is_not_cut(cx: &mut TestAppContext) {
    const LONG: &str = "Homeowners of 12 to 18 Harbor Street, administration";
    let saved = Saved::open(
        cx,
        vault(|root| {
            for title in ["Mailbox", LONG] {
                new(title)
                    .login("nora@example.org", "1234")
                    .url("https://mail.example.org")
                    .add(root);
            }
        }),
    );
    let app = &saved.app;
    app.see(cx).simulate_resize(size(px(900.), px(600.)));
    app.go_to_security(cx);
    app.pick(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "enter");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-s");
    app.wait(cx, Duration::from_secs(2));
    assert!(app.at(cx, "fp-action-words-0").is_none());
    assert!(app.at(cx, "fp-action-words-1").is_some());
    let said = heard::again(&mut app.see(cx));
    let name = format!("Continue with {LONG}");
    assert!(said.iter().any(|node| node.name == name));
}

/// That a change is not in the file comes before what the last save left to
/// do.
#[gpui::test]
fn a_failed_save_is_said_before_the_open_step(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-s");
    let step = app
        .state
        .read_with(cx, |state, _| state.open_step(key.as_str()));
    assert!(step.is_some());
    let _ = std::fs::remove_dir_all(saved.folder.path());
    app.edit(cx, &key, |mine| mine.username = "nora2".into());
    app.wait(cx, QUESTION_RESTS);
    let failure = |cx: &mut TestAppContext| {
        let unsaved = app.state.read_with(cx, |state, _| state.unsaved_vaults());
        *unsaved.first().expect("a vault that waits")
    };
    let first = failure(cx);
    // Its button is another try.
    let notice = app.at(cx, "fp-notice").expect("the notice");
    let verb = gpui::point(notice.right() - gpui::px(16.), notice.top() + gpui::px(14.));
    app.click(cx, verb);
    assert!(!failure(cx).is_the_same_failure(&first));
}

/// The other Mac has changed the password too. Which one stays comes before
/// what the last save left to do, as the new one may be the one that goes.
#[gpui::test]
fn two_passwords_are_said_before_the_open_step(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-s");
    assert!(app.at(cx, "fp-notice").is_some(), "what is still to do");
    app.is_asked_about(cx, &key);
    assert!(app.at(cx, "fp-asked-what").is_some());
    assert!(app.at(cx, "fp-notice").is_none());
    assert!(app.keyboard_is_on_something(cx));
}

/// SAP GUI would get a password the system does not know yet, so Return in
/// the list does not sign in. A press on the button does.
#[gpui::test]
fn return_does_not_sign_in_with_a_password_nobody_knows_yet(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, consultant());
    let app = &saved.app;
    app.edit_entry(cx, "NHQ 100");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-s");
    assert!(app.is_focused(cx, |view| view.step_focus.clone()));
    // The button came up where the bar was. A second press on "Save" is none
    // on it.
    app.click_on(cx, "fp-main-action");
    assert!(launches().is_empty());
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.tap(cx, "enter");
    assert!(launches().is_empty());
    app.click_on(cx, "fp-main-action");
    assert_eq!(launches().len(), 1, "the button is pressed on purpose");
}

/// An entry of the trash is not edited, and the list says why.
#[gpui::test]
fn an_entry_in_the_trash_is_not_edited(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(crate::ui::vm::main::Place::Trash, window, cx);
        view.pick(&key, window, cx);
    });
    app.dispatch(cx, &EditEntry);
    assert!(!app.is_editing(cx));
    assert!(app.says(cx).is_some());
}
