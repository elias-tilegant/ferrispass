//! Presses that were on their way when something else came up, and keys that
//! are held: neither is meant for what stands there now.

use std::time::Duration;

use gpui::{
    EntityInputHandler as _, KeyDownEvent, Keystroke, Modifiers, MouseButton, PlatformInput, point,
    px,
};

use super::super::lists::OwnVerb;
use super::*;
use crate::app::EditorState;
use crate::app::editor::{Addition, EditKind};
use crate::keepass::EntryDraft;

const REPLACED: EditorState = EditorState::Replaced { is_gone: false };

impl App {
    fn state_of_the_form(&self, cx: &mut TestAppContext) -> EditorState {
        self.form(cx, |form| form.state)
    }

    fn asked(&self, cx: &mut TestAppContext) -> answer::Asked {
        self.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            editor.asked(view.state.read(cx))
        })
    }

    /// A sync puts another name over what was saved here.
    fn a_sync_replaces(&self, cx: &mut TestAppContext, key: &EntryKey) {
        self.state.update(cx, |state, cx| {
            let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
            state.pretend_a_sync_came(key.as_str(), theirs, cx);
        });
        cx.run_until_parked();
    }

    /// The form of an entry whose change did not get into the file.
    fn fails_to_save(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        let key = self.edit_entry(cx, title);
        self.typed(cx, "X");
        self.keys(cx, "cmd-s");
        assert!(self.has_failed(cx));
        key
    }

    /// Whether macOS would type the key now: nothing in the window has taken
    /// it.
    fn would_be_typed(&self, cx: &mut TestAppContext, key: &str, is_held: bool) -> bool {
        let press = KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key"),
            is_held,
            prefer_character_input: false,
        };
        self.window
            .update(cx, |_, window, cx| {
                window
                    .dispatch_event(PlatformInput::KeyDown(press), cx)
                    .propagate
            })
            .expect("the window")
    }

    fn has_failed(&self, cx: &mut TestAppContext) -> bool {
        matches!(self.state_of_the_form(cx), EditorState::NotSaved(_))
    }
}

/// The vault does not have what was saved here any more, and the next save
/// writes it over what is there now. Nobody has read that yet who pressed ⌘S
/// before it came up.
#[gpui::test]
fn a_replaced_save_is_read_before_the_next(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.begins_to_save(cx);
    app.a_sync_replaces(cx, &key);
    assert_eq!(app.state_of_the_form(cx), REPLACED);
    app.keys(cx, "cmd-s");
    assert_eq!(app.state_of_the_form(cx), REPLACED, "it was on its way");
    let bar = app.at(cx, "fp-edit-bar").expect("the bar");
    let save = point(bar.right() - px(20.), bar.center().y);
    app.press_times(cx, save, 1);
    assert_eq!(app.state_of_the_form(cx), REPLACED, "so was the click");
    // This one is a press of its own, and the vault asks about the name.
    app.answers(cx, "cmd-s");
    assert_eq!(app.form(cx, |form| form.questions.len()), 1);
    app.answers(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// The same after a save that failed: the line at the top is another one then,
/// and a question on leaving was asked about something else.
#[gpui::test]
fn a_failed_save_that_is_replaced_is_news(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.fails_to_save(cx, "Mailbox");
    app.go(cx, EntryField::Title);
    app.typed(cx, "Y");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx));
    app.wait(cx, QUESTION_RESTS);
    app.a_sync_replaces(cx, &key);
    assert_eq!(app.state_of_the_form(cx), REPLACED);
    assert!(!app.asks_to_save(cx));
    app.keys(cx, "escape");
    assert!(app.is_editing(cx) && !app.asks_to_save(cx), "too early");
    app.answers(cx, "escape");
    assert!(app.asks_to_save(cx));
}

/// A second try can fail at once, for another reason. That is news as well.
#[gpui::test]
fn a_second_failure_is_read_first(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.fails_to_save(cx, "Mailbox");
    let first = app.asked(cx);
    app.answers(cx, "cmd-s");
    assert!(app.has_failed(cx));
    app.keys(cx, "escape");
    assert!(app.is_editing(cx), "it was pressed before that");
    // Also when it fails so quickly that no frame is drawn in between.
    assert!(app.asked(cx) != first);
    app.answers(cx, "escape");
    assert!(!app.is_editing(cx));
}

/// The menu of a folder is open beside the form, and a sync takes the folder
/// away. The press that was on its way to the menu saves nothing.
#[gpui::test]
fn a_press_for_a_menu_that_went_is_none_for_the_bar(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.wait(cx, QUESTION_RESTS);
    let bar = app.at(cx, "fp-edit-bar").expect("the bar");
    let save = point(bar.right() - px(20.), bar.center().y);
    app.with(cx, |view, window, cx| view.menu_goes(false, window, cx));
    app.press_times(cx, save, 1);
    assert!(!app.has_failed(cx));
    app.wait(cx, QUESTION_RESTS);
    app.press_times(cx, save, 1);
    assert!(app.has_failed(cx), "a press of its own");
}

/// ⌘S that is held asks, or saves and fails, and answers nothing after that,
/// however long somebody holds it.
#[gpui::test]
fn a_held_save_answers_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    // Something else has changed the same field.
    let key = app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Username);
    app.typed(cx, "1");
    app.edit(cx, &key, |mine| mine.username = "elsewhere".into());
    app.down(cx, "cmd-s");
    let asks = |form: &Editor| form.questions.len() == 1;
    assert!(app.form(cx, asks));
    app.repeat(cx, "cmd-s", 20);
    assert!(app.form(cx, asks));
    app.leave_the_editor(cx);

    // The entry is in the trash.
    let key = app.edit_entry(cx, "Alarm");
    app.typed(cx, "X");
    app.state.update(cx, |state, cx| {
        state.delete_entry(key.as_str(), cx).expect("it goes");
    });
    cx.run_until_parked();
    app.down(cx, "cmd-s");
    let asks = |form: &Editor| form.deleted.is_some();
    assert!(app.form(cx, asks));
    app.repeat(cx, "cmd-s", 20);
    assert!(app.form(cx, asks));
    app.leave_the_editor(cx);

    // The bar asks whether to save first.
    app.edit_entry(cx, "Savings");
    app.typed(cx, "X");
    app.keys(cx, "escape");
    app.repeat(cx, "cmd-s", 20);
    assert!(app.asks_to_save(cx));
    app.answers(cx, "escape");

    // The save has failed.
    app.down(cx, "cmd-s");
    let tries = app.form(cx, |form| form.times_asked);
    app.repeat(cx, "cmd-s", 20);
    assert!(app.has_failed(cx));
    assert_eq!(app.form(cx, |form| form.times_asked), tries);
}

/// Whoever leaves while the file is written has no form any more. When a sync
/// then brings a later version, the one from here is in the vault all the
/// same, as an earlier version.
#[gpui::test]
fn leaving_during_a_save_loses_nothing(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.begins_to_save(cx);
    app.window
        .update(cx, |_, window, cx| {
            app.view.update(cx, |view, cx| {
                view.answer(Answer::Leave, None, window, cx);
                assert!(!view.is_editing());
            });
            app.state.update(cx, |state, cx| {
                let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
                state.pretend_a_sync_came(key.as_str(), theirs, cx);
            });
        })
        .expect("the window");
    cx.run_until_parked();
    let (now, before) = app.state.update(cx, |state, _| {
        let database = state.document_for_test().database();
        let mut entries = database.iter_all_entries();
        let entry = entries
            .find(|entry| entry.id().uuid().to_string() == key.as_str())
            .expect("the entry");
        let history = entry.history.iter().flat_map(|it| it.get_entries());
        let before: Vec<_> = history
            .filter_map(|entry| entry.get_title().map(str::to_string))
            .collect();
        (entry.get_title().map(str::to_string), before)
    });
    assert_eq!(now.as_deref(), Some("Post"));
    assert!(before.contains(&"MailboxX".to_string()), "{before:?}");
}

/// Half a letter does not take a question back, since nobody has heard of it
/// yet. The save gets into the file, and the form is there for the letter. So
/// nobody is asked any more.
#[gpui::test]
fn no_question_is_left_over_after_a_save(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.wants_another_vault(cx);
    assert!(app.asks_to_save(cx));
    app.wait(cx, QUESTION_RESTS);
    app.begins_to_save(cx);
    app.compose(cx, EntryField::Title, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "^", None, window, cx);
    });
    assert_eq!(app.state_of_the_form(cx), EditorState::InFile);
    assert!(!app.chooses_a_vault(cx) && app.is_editing(cx));
    assert!(!app.asks_to_save(cx));
}

/// An eye answers nothing. A second click on it hides what it showed, however
/// quickly it comes.
#[gpui::test]
fn a_quick_second_click_closes_the_eye(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Password);
    app.typed(cx, "mine");
    app.edit(cx, &key, |mine| {
        mine.password = "theirs".to_string().into();
    });
    app.keys(cx, "cmd-s");
    let shows = |cx: &mut TestAppContext| app.form(cx, |form| form.other_shown.is_some());
    let other = app.at(cx, "fp-other-version").expect("the other version");
    let points = (1..60).map(|step| point(other.left() + px(8. * step as f32), other.center().y));
    let eye = points.into_iter().find(|at| {
        app.press_times(cx, *at, 1);
        shows(cx)
    });
    let eye = eye.expect("the eye is there at once");
    app.press_times(cx, eye, 2);
    assert!(!shows(cx));
}

/// The cross takes a line away, and the next one stands there with its own. The
/// second half of a double click is not meant for that, however slow somebody
/// has set theirs.
#[gpui::test]
fn a_slow_double_click_removes_one_field(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.wait(cx, QUESTION_RESTS);
    let own = |cx: &mut TestAppContext| app.form(cx, |form| form.own.len());
    assert_eq!(own(cx), 2);
    let branch = app.form(cx, |form| {
        let own = form.own.iter().find(|own| own.name == "Branch");
        let key = Key::OwnValue(own.expect("it").number);
        form.at(&key).and_then(|field| field.seen.get())
    });
    let line = branch.expect("it is drawn");
    let points = (1..60).map(|step| point(line.right() - px(4. * step as f32), line.center().y));
    let cross = points.into_iter().find(|at| {
        app.press_times(cx, *at, 1);
        own(cx) == 1
    });
    let cross = cross.expect("the cross");
    // However long the button stays down, it went down too early.
    app.see(cx)
        .simulate_mouse_down(cross, MouseButton::Left, Modifiers::none());
    app.wait(cx, QUESTION_RESTS * 2);
    app.see(cx)
        .simulate_mouse_up(cross, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(own(cx), 1);
    app.press_times(cx, cross, 2);
    assert_eq!(own(cx), 1);
    app.press_times(cx, cross, 1);
    assert_eq!(own(cx), 0, "a press of its own");
}

/// What a key opens is not answered by its repeats, in any of the lists, and
/// the arrows change nothing but the mark.
#[gpui::test]
fn held_keys_choose_nothing(cx: &mut TestAppContext) {
    type Find = fn(&Editor) -> FocusHandle;
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let openers: [(&str, Find); 4] = [
        ("the kinds", |form| form.focus.kinds.clone()),
        ("the places", |form| form.focus.place.clone()),
        ("the rule", |form| form.focus.rule.clone()),
        ("the menu of a field", |form| {
            let own = form.own.iter().find(|own| own.name == "Branch");
            let key = Key::OwnValue(own.expect("it").number);
            form.at(&key).expect("its box").ends.list.clone()
        }),
    ];
    for (name, find) in openers {
        for key in ["enter", "space"] {
            let opener = app.form(cx, find);
            app.with(cx, |_, window, cx| window.focus(&opener, cx));
            // It opens when the key comes up, or when it goes down.
            app.hold(cx, key, 9);
            if !app.view.read_with(cx, |view, _| view.list_is_open()) {
                app.tap(cx, key);
            }
            let is_open = app.view.read_with(cx, |view, _| view.list_is_open());
            assert!(is_open, "{name}, {key}");
            for held in ["enter", "space", "escape", "tab", "1", "backspace"] {
                app.repeat(cx, held, 5);
                let is_open = app.view.read_with(cx, |view, _| view.list_is_open());
                assert!(is_open, "{name}: {held}");
            }
            for held in ["down", "up", "right", "left"] {
                app.repeat(cx, held, 5);
            }
            assert!(app.form(cx, |form| form.changes().is_empty()), "{name}");
            app.with(cx, |view, window, cx| view.close_list(false, window, cx));
        }
    }
}

/// In a new entry the kinds stand there as words, and each arrow takes the
/// next one. One that is held takes one.
#[gpui::test]
fn a_held_arrow_takes_one_kind(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.keys(cx, "cmd-n");
    let kind = |cx: &mut TestAppContext| app.form(cx, |form| form.session.kind());
    assert_eq!(kind(cx), EditKind::Login);
    let word = app.at(cx, "fp-kind-0").expect("the first word");
    app.press_times(cx, word.center(), 1);
    app.hold(cx, "right", 9);
    assert_eq!(kind(cx), EditKind::Note);
    app.hold(cx, "left", 9);
    assert_eq!(kind(cx), EditKind::Login);
}

/// Backspace is held over the first halves of two letters in a hidden
/// password. They go, and the password under them stays.
#[gpui::test]
fn a_held_backspace_stops_at_the_dots(cx: &mut TestAppContext) {
    const PASSWORD: EntryField = EntryField::Password;
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.go(cx, PASSWORD);
    app.compose(cx, PASSWORD, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "\u{b4}^", None, window, cx);
    });
    // The input takes them out by itself, as macOS tells it to.
    for left in ["\u{b4}", ""] {
        app.compose(cx, PASSWORD, |state, window, cx| {
            state.replace_and_mark_text_in_range(None, left, None, window, cx);
        });
    }
    app.compose(cx, PASSWORD, |state, window, cx| {
        state.unmark_text(window, cx);
    });
    app.repeat(cx, "backspace", 9);
    assert_eq!(app.value(cx, PASSWORD), "pw-mail");
}

/// A space takes a row of a list, and the field the choice goes into has the
/// keyboard then. The repeats are not typed there.
#[gpui::test]
fn a_held_space_types_nothing_after_a_choice(cx: &mut TestAppContext) {
    let program = EntryField::Extra(crate::app::kinds::KEY_REMOTE_CLIENT.into());
    let app = open(
        cx,
        vault(|root| {
            new("Office")
                .login("nora", "pw-office")
                .field(crate::app::kinds::KEY_REMOTE_CLIENT, "TeamViewer")
                .add(root);
        }),
    );
    app.edit_entry(cx, "Office");
    app.go(cx, program.clone());
    let key = Key::from(program.clone());
    app.with(cx, |view, window, cx| {
        view.open_picks(&key, Some(0), window, cx);
    });
    app.down(cx, "home");
    app.down(cx, "space");
    assert!(!app.view.read_with(cx, |view, _| view.list_is_open()));
    assert_ne!(app.value(cx, program.clone()), "TeamViewer");
    assert!(app.cursor_is_in(cx, program));
    assert!(!app.would_be_typed(cx, "space", true));
    // The next press of it is, and its repeats are.
    assert!(app.would_be_typed(cx, "space", false));
    assert!(app.would_be_typed(cx, "space", true));
}

/// The own field goes, and with it the menu that a key has opened.
#[gpui::test]
fn a_held_key_removes_one_field(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.add(cx, Addition::OwnField);
    app.wait(cx, Duration::from_secs(1));
    let number = app.form(cx, |form| form.own[0].number);
    app.with(cx, |view, window, cx| {
        view.open_picks(&Key::OwnValue(number), Some(0), window, cx);
    });
    let last = OwnVerb::ALL.len() - 1;
    app.with(cx, |view, _, cx| view.move_in_picks(last, cx));
    app.hold(cx, "enter", 9);
    assert!(app.form(cx, |form| form.own.is_empty()));
    assert_eq!(app.value(cx, EntryField::Notes), "Since May");
    assert!(app.form(cx, |form| form.changes().is_empty()));
}
