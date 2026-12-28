//! Leaving while the file is being written. Nothing that is on its way can be
//! taken back then, so no word may say that it is, and what somebody types on
//! top of it is asked about for itself.

use gpui::{ClickEvent, EntityInputHandler as _};

use super::*;
use crate::app::EditorState;
use crate::app::editor::Addition;
use crate::keepass::EntryDraft;
use crate::ui::ds::components::main_window::heard;

const NAME: EntryField = EntryField::Title;

impl MainView {
    fn saves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer(Answer::Save, None, window, cx);
        assert_eq!(self.form_state(), EditorState::OnItsWay);
    }

    fn form_state(&self) -> EditorState {
        self.editor.as_ref().expect("the form is open").state
    }

    fn name_is(&self) -> String {
        let editor = self.editor.as_ref().expect("the form is open");
        editor.session.text(NAME).to_string()
    }

    /// Types at the end of the name, or puts `text` in its place.
    fn types(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.types_into(&Editor::name(), text, window, cx);
    }

    fn types_into(&mut self, key: &Key, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.as_ref().expect("the form is open");
        let line = editor.at(key).and_then(|field| field.line());
        line.expect("the field").clone().update(cx, |state, cx| {
            state.replace_text_in_range(None, text, window, cx);
        });
    }

    fn goes_to(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(key, window, cx);
        assert!(self.asks_to_save());
    }

    /// Leaves the form during a save and opens the entry again.
    fn comes_back(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        self.answer(Answer::Leave, None, window, cx);
        assert!(!self.is_editing());
        let session = self.state.read(cx).open_editor(key.as_str());
        self.begin(session.expect("the entry"), window, cx);
        assert_eq!(self.form_state(), EditorState::OnItsWay);
    }

    fn save_has_the_keyboard(&self, window: &Window) -> bool {
        let editor = self.editor.as_ref().expect("the form is open");
        editor.focus.save.is_focused(window)
    }
}

/// The question has its answer. While the file is written nothing asks any
/// more, and no key discards what is on its way.
#[gpui::test]
fn the_question_goes_once_it_is_answered(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| view.goes_to(&alarm, window, cx));
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        assert!(!view.asks_to_save());
        assert!(view.save_has_the_keyboard(window));
        // A second answer comes too late.
        view.answer(Answer::Discard, Some(&ClickEvent::default()), window, cx);
        assert!(view.is_editing());
    });
    assert_eq!(app.shown(cx), Some(alarm), "they get there");
    assert!(!app.is_editing(cx));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// Whoever types on during a save and leaves is asked about that alone.
/// "Discard" takes it away at once, and what was saved gets into the file.
#[gpui::test]
fn discard_takes_away_what_was_typed_since(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
        let editor = view.editor.as_ref().expect("the form is open");
        assert!(editor.asks_about_the_rest, "the question says so");
        view.discard_changes(window, cx);
        assert!(!view.asks_to_save());
        assert_eq!(view.name_is(), "MailboxX");
        assert!(view.save_has_the_keyboard(window));
        assert!(!view.has_unsaved_entry(cx), "nothing holds up the vault");
    });
    assert_eq!(app.shown(cx), Some(alarm), "they get there");
    assert!(!app.is_editing(cx));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// The bar asks, and somebody clicks into the field they have just added
/// before they press "Discard". The field goes, and the keyboard is on "Save".
#[gpui::test]
fn discard_does_not_leave_the_keyboard_in_a_field_that_went(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.add(cx, Addition::OwnField);
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.add_field(Addition::OneTimeCode, window, cx);
        let code = Key::from(EntryField::OneTimeCode);
        view.types_into(&code, "GEZDGNBVGY3TQOJQ", window, cx);
        view.goes_to(&alarm, window, cx);
        view.go_to_field(&code, window, cx);
        assert!(view.asks_to_save(), "it still asks");
        view.discard_changes(window, cx);
        let editor = view.editor.as_ref().expect("the form is open");
        assert!(editor.at(&code).is_none(), "the field is gone");
        assert!(view.save_has_the_keyboard(window));
    });
    assert_eq!(app.shown(cx), Some(alarm), "they get there");
}

/// The same with half a date, which only the form has. It is asked about, and
/// gone after "Discard".
#[gpui::test]
fn half_a_date_is_something_to_lose(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(Addition::ValidUntil, window, cx);
    });
    let day = chrono::NaiveDate::from_ymd_opt(2031, 3, 9).expect("a day");
    app.typed(cx, &written_date(day, current_language()));
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        let editor = view.editor.as_ref().expect("the form is open");
        let date = editor.at(&EntryField::Expires.into());
        let line = date.and_then(|field| field.line()).expect("the date");
        line.clone().update(cx, |state, cx| {
            state.replace_text_in_range(None, "x", window, cx);
        });
        view.goes_to(&alarm, window, cx);
        view.discard_changes(window, cx);
        let editor = view.editor.as_ref().expect("the form is open");
        assert!(editor.odd_date.is_none() && !editor.would_lose(view.state.read(cx)));
    });
    assert_eq!(app.shown(cx), Some(alarm));
}

/// The save fails after that. The form is there with what was saved last and
/// says why, and nobody goes anywhere.
#[gpui::test]
fn a_save_that_fails_after_discard_keeps_what_was_saved(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
        view.discard_changes(window, cx);
    });
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    assert_eq!(app.value(cx, NAME), "MailboxX");
    assert_eq!(app.input(cx, NAME), "MailboxX");
    assert_eq!(app.shown(cx), Some(mailbox));
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings"]);
    app.with(cx, |view, window, _| {
        assert!(view.save_has_the_keyboard(window));
    });
}

/// The save fails while somebody is asked about what they typed since. The
/// question goes for the reason, and the form has all of it.
#[gpui::test]
fn a_save_that_fails_under_the_question_loses_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
    });
    assert!(!app.asks_to_save(cx));
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    assert_eq!(app.value(cx, NAME), "MailboxXY");
    app.with(cx, |view, window, _| {
        assert!(view.save_has_the_keyboard(window));
    });
}

/// A sync puts another name over the one that is saved, while somebody is asked.
/// Then all of it is in the form alone, and the next save asks which counts.
#[gpui::test]
fn a_sync_under_the_question_loses_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
        view.state.update(cx, |state, cx| {
            let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
            state.pretend_a_sync_came(mailbox.as_str(), theirs, cx);
        });
    });
    let state = app.form(cx, |form| form.state);
    assert_eq!(state, EditorState::Replaced { is_gone: false });
    assert!(!app.asks_to_save(cx));
    assert_eq!(app.value(cx, NAME), "MailboxXY");
    app.with(cx, |view, window, _| {
        assert!(view.save_has_the_keyboard(window));
    });
}

/// The same in a form that was opened during the save.
#[gpui::test]
fn whoever_came_back_hears_that_the_save_failed(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.comes_back(&mailbox, window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
    });
    assert!(!app.asks_to_save(cx));
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    assert_eq!(app.value(cx, NAME), "MailboxXY");
    app.with(cx, |view, window, _| {
        assert!(view.save_has_the_keyboard(window));
    });
}

/// Somebody comes back during a save, types on and answers "Discard" on the way
/// elsewhere, and the save fails. They stay, also when a later try gets the
/// change into the file after all.
#[gpui::test]
fn nobody_goes_on_after_a_save_that_failed(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    let here = saved.folder.path().to_path_buf();
    let elsewhere = here.with_extension("elsewhere");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.comes_back(&mailbox, window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
        view.discard_changes(window, cx);
        assert!(!view.asks_to_save());
        std::fs::rename(&here, &elsewhere).expect("the folder is gone");
    });
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    app.with(cx, |view, window, _| {
        assert!(view.save_has_the_keyboard(window));
    });
    std::fs::rename(&elsewhere, &here).expect("the folder is back");
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert_eq!(app.form(cx, |form| form.state), EditorState::InFile);
    assert_eq!(app.shown(cx), Some(mailbox));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// The file has the save before anybody has answered. What was typed since is
/// still not saved, so the question stays, and `key` does what it says.
fn the_question_outlives_the_save(key: &str, name: &str, cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
    });
    assert_eq!(app.form(cx, |form| form.state), EditorState::InFile);
    assert!(app.asks_to_save(cx));
    let said = heard::again(&mut app.see(cx));
    let of = |words: &str| said.iter().any(|it| it.name == words || it.value == words);
    assert!(of("Save the new changes too?") && !of("Save first?"));
    assert!(app.focus_of(cx, |focus| &focus.keep));
    app.answers(cx, key);
    assert_eq!(app.shown(cx), Some(alarm));
    assert!(!app.is_editing(cx));
    assert_eq!(saved.titles(), ["Alarm", name, "Savings"]);
}

#[gpui::test]
fn the_rest_can_be_discarded_after_the_save(cx: &mut TestAppContext) {
    the_question_outlives_the_save("cmd-backspace", "MailboxX", cx);
}

#[gpui::test]
fn the_rest_can_be_saved_after_the_save(cx: &mut TestAppContext) {
    the_question_outlives_the_save("cmd-s", "MailboxXY", cx);
}

/// Nobody is asked about a letter that is gone again.
#[gpui::test]
fn what_was_typed_and_deleted_is_not_asked_about(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        for name in ["MailboxXY", "MailboxX"] {
            let editor = view.editor.as_ref().expect("the form is open");
            let line = editor.at(&Editor::name()).and_then(|field| field.line());
            line.expect("the name").clone().update(cx, |state, cx| {
                state.set_value(name, window, cx);
            });
            view.form_at_hand(window, cx);
            assert_eq!(view.name_is(), name);
        }
        view.pick(&alarm, window, cx);
        assert!(!view.is_editing() && !view.asks_to_save());
    });
    assert_eq!(app.shown(cx), Some(alarm));
}

/// The entry is opened again while its save still runs. "Discard" gets there
/// as well once the file has it.
#[gpui::test]
fn a_form_that_is_opened_during_a_save_can_be_left(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.comes_back(&mailbox, window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
        view.discard_changes(window, cx);
        assert!(!view.asks_to_save());
    });
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx), Some(alarm));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// "Cancel" would not be true during a save, so the verb is "Close", also for
/// VoiceOver. Nothing moves when it changes, and a press that was meant for
/// "Cancel" does nothing.
#[gpui::test]
fn a_save_that_runs_is_closed_and_not_canceled(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let bar = |cx: &mut TestAppContext| {
        let mut window = app.see(cx);
        let said = heard::again(&mut window);
        let of = |word: &str| said.iter().any(|it| it.name == word);
        let width = window.debug_bounds("fp-edit-verbs").expect("the bar");
        (of("Cancel"), of("Close"), width.size.width)
    };
    let (cancel, close, before) = bar(cx);
    assert!(cancel && !close);
    app.wait(cx, QUESTION_RESTS);
    app.window
        .update(cx, |_, window, cx| {
            app.view.update(cx, |view, cx| {
                view.saves(window, cx);
                let click = ClickEvent::default();
                view.answer(Answer::Leave, Some(&click), window, cx);
                assert!(view.is_editing(), "it was for \"Cancel\"");
            });
        })
        .expect("the window");
    let (cancel, close, during) = bar(cx);
    assert_eq!(app.form(cx, |form| form.state), EditorState::OnItsWay);
    assert!(close && !cancel);
    assert_eq!(during, before, "the verbs stay where they are");
    // Escape is for what is there now.
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Leave, None, window, cx);
        assert!(!view.is_editing());
    });
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// Somebody leaves after a save that failed. Only `with_a_sync` that put
/// something over a part of it is there anything to ask.
fn leaves_after_a_failed_save(with_a_sync: bool, cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let bank = app.form(cx, |form| form.session.folder().to_string());
    app.leave_the_editor(cx);
    let key = app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Password);
    app.typed(cx, "mine");
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("the form is open");
        editor.session.set_folder(&bank);
        view.form_changed(window, cx);
    });
    app.keys(cx, "cmd-s");
    let state = |cx: &mut TestAppContext| app.form(cx, |form| form.state);
    assert!(matches!(state(cx), EditorState::NotSaved(_)));
    assert!(!app.form(cx, |form| form.touched), "nothing new was typed");
    if with_a_sync {
        app.state.update(cx, |state, cx| {
            let theirs = |fields: &mut EntryDraft| {
                fields.password = "theirs".to_string().into();
            };
            state.pretend_a_sync_came(key.as_str(), theirs, cx);
        });
        cx.run_until_parked();
        assert!(matches!(state(cx), EditorState::NotSaved(_)));
    }
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Close, None, window, cx);
        assert_eq!(view.asks_to_save(), with_a_sync);
        assert_eq!(view.is_editing(), with_a_sync);
    });
    if with_a_sync {
        // The rest of the save still waits for the file.
        app.answers(cx, "cmd-backspace");
        assert!(!app.is_editing(cx));
        assert_eq!(app.unsaved(cx), 1);
    }
    app.state.update(cx, |state, _| {
        let now = state.document_for_test().open_entry(key.as_str());
        let now = now.expect("the entry");
        assert_eq!(now.group_id(), bank);
        let password = if with_a_sync { "theirs" } else { "mine" };
        assert_eq!(*now.fields().password, *password);
    });
}

#[gpui::test]
fn whoever_leaves_after_a_failed_save_is_not_asked(cx: &mut TestAppContext) {
    leaves_after_a_failed_save(false, cx);
}

/// A save fails, and a sync puts another password over the one from here. The
/// folder of that save still waits for the file, so the bar says "not saved"
/// as before. "Close" asks all the same: the vault does not have everything.
#[gpui::test]
fn whoever_leaves_is_asked_when_a_sync_took_a_part(cx: &mut TestAppContext) {
    leaves_after_a_failed_save(true, cx);
}

/// During a save somebody adds a field with a space for its name and types a
/// value. No save takes that along, so the one that ends does not close the
/// form over it, and answers no question.
fn a_value_without_a_name_outlives_the_save(leaves: bool, cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        view.saves(window, cx);
        view.add_field(Addition::OwnField, window, cx);
        let own = &view.editor.as_ref().expect("the form is open").own;
        let number = own.last().expect("the field").number;
        view.types_into(&Key::OwnName(number), " ", window, cx);
        view.types_into(&Key::OwnValue(number), "4711", window, cx);
        view.form_at_hand(window, cx);
        if leaves {
            view.goes_to(&alarm, window, cx);
        }
    });
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
    assert!(app.is_editing(cx), "the value is nowhere else");
    assert_eq!(app.form(cx, |form| form.state), EditorState::InFile);
    let number = app.form(cx, |form| form.own.last().expect("the field").number);
    assert_eq!(app.input(cx, Key::OwnValue(number)), "4711");
    assert_eq!(app.asks_to_save(cx), leaves);
    assert_eq!(app.shown(cx), Some(mailbox));
}

#[gpui::test]
fn a_value_without_a_name_keeps_the_form_open(cx: &mut TestAppContext) {
    a_value_without_a_name_outlives_the_save(false, cx);
}

#[gpui::test]
fn a_value_without_a_name_keeps_the_question_open(cx: &mut TestAppContext) {
    a_value_without_a_name_outlives_the_save(true, cx);
}

/// Somebody has answered "Discard" during a save and waits for it. A sync takes
/// the password of that save, and the folder is left. Then the save fails, or
/// with `is_gone` another sync takes the entry as well. They hear of it wherever
/// the keyboard is.
fn waits_through_a_sync(is_gone: bool, cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let bank = app.form(cx, |form| form.session.folder().to_string());
    app.leave_the_editor(cx);
    let mailbox = app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Password);
    app.typed(cx, "mine");
    let alarm = app.id(cx, "Alarm");
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("the form is open");
        editor.session.set_folder(&bank);
        view.form_changed(window, cx);
        view.saves(window, cx);
        view.types("Y", window, cx);
        view.goes_to(&alarm, window, cx);
        view.discard_changes(window, cx);
        window.focus(&view.list_focus, cx);
        view.state.update(cx, |state, cx| {
            let theirs = |fields: &mut EntryDraft| {
                fields.password = "theirs".to_string().into();
            };
            state.pretend_a_sync_came(mailbox.as_str(), theirs, cx);
        });
        view.look_at_the_save(window, cx);
        assert_eq!(view.form_state(), EditorState::OnItsWay);
        let editor = view.editor.as_ref().expect("the form is open");
        assert!(editor.then.is_some() && editor.touched);
        if is_gone {
            view.state.update(cx, |state, cx| {
                state.document_for_test().synced_for_test(|vault| {
                    let mut entries = vault.iter_all_entries();
                    let ours = entries.find(|entry| entry.id().to_string() == mailbox.as_str());
                    let ours = ours.map(|entry| entry.id()).expect("the entry");
                    drop(entries);
                    vault.entry_mut(ours).expect("the entry").remove();
                });
                cx.notify();
            });
        }
    });
    let state = app.form(cx, |form| form.state);
    if is_gone {
        assert_eq!(state, EditorState::Replaced { is_gone });
    } else {
        assert!(matches!(state, EditorState::NotSaved(_)), "{state:?}");
    }
    assert!(app.form(cx, |form| form.then.is_none()), "nobody goes");
    assert_eq!(app.value(cx, NAME), "Mailbox");
    assert_eq!(app.value(cx, EntryField::Password), "mine");
    assert!(app.focus_of(cx, |focus| &focus.save));
}

#[gpui::test]
fn whoever_waits_hears_of_a_failure_after_a_sync(cx: &mut TestAppContext) {
    waits_through_a_sync(false, cx);
}

#[gpui::test]
fn whoever_waits_hears_that_the_entry_is_gone(cx: &mut TestAppContext) {
    waits_through_a_sync(true, cx);
}
