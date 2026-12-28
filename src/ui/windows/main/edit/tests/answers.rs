//! What counts as an answer: a press that was meant for the question, and
//! nothing that was on its way before it came up, or a key that is held.

use std::time::Duration;

use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, point, px};

use super::*;
use crate::app::EditorState;
use crate::app::actions::DeleteEntry;

impl App {
    /// A press of the mouse. `count` is 2 for the second half of a double
    /// click.
    pub(super) fn press_times(
        &self,
        cx: &mut TestAppContext,
        position: Point<Pixels>,
        count: usize,
    ) {
        let mut see = self.see(cx);
        see.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: count,
            ..MouseDownEvent::default()
        });
        see.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: count,
            ..MouseUpEvent::default()
        });
        cx.run_until_parked();
    }

    /// Points along the bar, close enough to meet everything in it.
    fn along_the_bar(&self, cx: &mut TestAppContext) -> Vec<Point<Pixels>> {
        let bar = self.at(cx, "fp-edit-bar").expect("the bar");
        let steps = (f32::from(bar.size.width) / 12.) as usize;
        (0..steps)
            .map(|step| point(bar.left() + px(12. * step as f32), bar.center().y))
            .collect()
    }
}

/// The second half of a double click on "Cancel" comes when "Discard" and
/// "Save" are there already, and answers nothing, however slow it is.
#[gpui::test]
fn a_double_click_on_cancel_only_asks(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.wait(cx, QUESTION_RESTS);
    let cancel = app.at(cx, "fp-quiet-verb").expect("cancel").center();
    app.press_times(cx, cancel, 1);
    assert!(app.asks_to_save(cx));
    let bar = app.along_the_bar(cx);
    for at in &bar {
        app.press_times(cx, *at, 1);
        assert!(app.asks_to_save(cx), "{at:?} is too early");
    }
    app.wait(cx, QUESTION_RESTS * 2);
    for at in &bar {
        app.press_times(cx, *at, 2);
        assert!(app.asks_to_save(cx), "{at:?} belongs to the first press");
    }
    // A press of its own does answer. The first verb from the left is
    // "Discard".
    for at in &bar {
        if app.is_editing(cx) {
            app.press_times(cx, *at, 1);
        }
    }
    assert!(!app.is_editing(cx));
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"]);
}

/// The page comes up where the bar was, and its buttons are not what a second
/// press on "Cancel" was meant for.
#[gpui::test]
fn a_double_click_on_cancel_presses_nothing_on_the_page(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    let edit = app.at(cx, "fp-edit-bar").expect("the bar");
    let cancel = app.at(cx, "fp-quiet-verb").expect("cancel").center();
    app.press_times(cx, cancel, 1);
    assert!(!app.is_editing(cx));
    let along = |cx: &mut TestAppContext| {
        for step in 1..60 {
            let at = point(edit.right() - px(8. * step as f32), edit.center().y);
            app.press_times(cx, at, 1);
            if app.is_editing(cx) {
                return true;
            }
        }
        false
    };
    assert!(!along(cx), "nobody has seen the page yet");
    app.wait(cx, QUESTION_RESTS);
    assert!(along(cx), "\"Edit\" stands where the bar was");
}

/// The same for a key that went down before anybody could read the question.
#[gpui::test]
fn a_key_that_was_on_its_way_answers_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    for key in ["escape", "enter", "cmd-backspace", "cmd-s"] {
        app.wants_another_vault(cx);
        app.tap(cx, key);
        assert!(app.asks_to_save(cx), "{key} is too early");
        assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"], "{key}");
    }
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-backspace");
    assert!(app.chooses_a_vault(cx), "they get there");
}

/// The bar has three other verbs once a save has failed. Nobody has pressed
/// one of them who wanted to press what stood there before.
#[gpui::test]
fn a_press_means_no_verb_that_came_up_under_it(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    let failed = |cx: &mut TestAppContext| {
        app.is_editing(cx)
            && app.form(cx, |form| {
                matches!(form.state, EditorState::NotSaved(_)) && form.session.has_changes()
            })
    };
    assert!(failed(cx));
    for at in app.along_the_bar(cx) {
        app.press_times(cx, at, 1);
        assert!(failed(cx), "{at:?}");
    }
    app.keys(cx, "escape");
    assert!(failed(cx), "nor by a key");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx));

    // So does the bar that comes up over the buttons of the page.
    app.pick(cx, "Alarm");
    app.keys(cx, "cmd-e");
    for at in app.along_the_bar(cx) {
        app.press_times(cx, at, 1);
        assert!(app.is_editing(cx), "{at:?}");
    }
}

/// The value from elsewhere comes up with a verb that takes it.
#[gpui::test]
fn the_value_from_elsewhere_is_taken_on_purpose(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Username);
    app.typed(cx, "1");
    app.edit(cx, &key, |mine| mine.username = "elsewhere".into());
    app.keys(cx, "cmd-s");
    let asked = |cx: &mut TestAppContext| app.form(cx, |form| form.questions.len());
    assert_eq!(asked(cx), 1);
    let other = app.at(cx, "fp-other-version").expect("the other version");
    let points: Vec<_> = (1..40)
        .map(|step| point(other.right() - px(8. * step as f32), other.center().y))
        .filter(|at| at.x > other.left())
        .collect();
    for at in &points {
        app.press_times(cx, *at, 1);
        assert_eq!(asked(cx), 1, "{at:?} is too early");
    }
    // Held, ⌘S asks and does not answer.
    app.wait(cx, QUESTION_RESTS);
    app.repeat(cx, "cmd-s", 9);
    assert_eq!(asked(cx), 1, "a held key is no answer");
    for at in &points {
        if asked(cx) == 1 {
            app.press_times(cx, *at, 1);
        }
    }
    assert_eq!(asked(cx), 0);
    assert_eq!(app.value(cx, EntryField::Username), "elsewhere");
}

/// Whoever goes on editing has taken the question back, in whatever way.
#[gpui::test]
fn going_on_takes_the_question_back(cx: &mut TestAppContext) {
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 9] = [
        ("a letter", |app, cx| {
            app.go(cx, EntryField::Username);
            app.typed(cx, "1");
        }),
        ("the die", |app, cx| {
            app.with(cx, |view, window, cx| view.roll(window, cx));
        }),
        ("another kind", |app, cx| {
            app.with(cx, |view, window, cx| {
                let note = crate::ui::ds::components::main_window::KindPick::Kind(1);
                view.pick_kind(note, window, cx);
            });
        }),
        ("a list", |app, cx| {
            app.with(cx, |view, window, cx| view.open_places(window, cx));
        }),
        ("another folder", |app, cx| {
            app.with(cx, |view, window, cx| {
                view.edit_shown(Begin::Places, window, cx)
            });
            app.keys(cx, "down enter");
        }),
        ("one field more", |app, cx| {
            app.with(cx, |view, window, cx| {
                view.add_field(crate::app::editor::Addition::OwnField, window, cx);
            });
        }),
        ("one field less", |app, cx| {
            app.with(cx, |view, window, cx| {
                view.remove_field(&EntryField::Notes.into(), window, cx);
            });
        }),
        ("the arrow of a field", |app, cx| {
            app.with(cx, |view, window, cx| {
                view.take_change_back(&EntryField::Title.into(), window, cx);
            });
        }),
        ("a deleted password", |app, cx| {
            app.go(cx, EntryField::Password);
            app.keys(cx, "backspace");
        }),
    ];
    let app = open(cx, family());
    for (name, goes_on) in ways {
        app.unlock(cx, "Other", family());
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        app.wants_another_vault(cx);
        assert!(app.asks_to_save(cx), "{name}");
        goes_on(&app, cx);
        assert!(app.is_editing(cx), "{name}");
        assert!(!app.asks_to_save(cx), "{name}");
        // What would have been the answer leads nowhere now.
        app.wait(cx, QUESTION_RESTS);
        app.with(cx, |view, window, cx| view.close_list(true, window, cx));
        app.dispatch(cx, &crate::app::actions::SaveVault);
        assert!(!app.chooses_a_vault(cx), "{name}");
        app.wait(cx, QUESTION_RESTS);
        app.leave_the_editor(cx);
    }
}

/// The question goes under the keyboard: it was on "Discard", and somebody takes
/// the roll of the die back or a file comes in.
#[gpui::test]
fn the_keyboard_outlives_every_verb_of_the_question(cx: &mut TestAppContext) {
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 2] = [
        ("the roll", |app, cx| app.keys(cx, "cmd-z")),
        ("a file", |app, cx| {
            app.with(cx, |view, window, cx| view.form_changed(window, cx));
        }),
    ];
    let app = open(cx, family());
    for (name, goes_on) in ways {
        app.unlock(cx, "Other", family());
        app.edit_entry(cx, "Mailbox");
        app.with(cx, |view, window, cx| view.roll(window, cx));
        app.wants_another_vault(cx);
        app.answers(cx, "shift-tab");
        assert!(app.asks_to_save(cx), "{name}");
        let on = |focus: fn(&Handles) -> &FocusHandle, cx: &mut _| app.focus_of(cx, focus);
        assert!(!on(|it| &it.keep, cx) && !on(|it| &it.save, cx), "{name}");
        assert!(!app.form(cx, |form| form.cursor.is_some()), "{name}");
        goes_on(&app, cx);
        assert!(!app.asks_to_save(cx), "{name}");
        assert!(app.cursor_is_in(cx, EntryField::Title), "{name}");
        app.leave_the_editor(cx);
    }
}

/// Another wish takes the place of the one somebody is asked about. The answer
/// that was on its way was not for that one.
#[gpui::test]
fn an_answer_is_for_one_wish_only(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let (alarm, savings) = (app.id(cx, "Alarm"), app.id(cx, "Savings"));
    app.with(cx, |view, window, cx| view.pick(&alarm, window, cx));
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.pick(&savings, window, cx);
        view.answer(Answer::Discard, None, window, cx);
        assert!(view.is_editing() && view.asks_to_save());
    });
    app.answers(cx, "cmd-backspace");
    assert_eq!(app.shown(cx), Some(savings));
}

/// "Move to Trash" in the menu bar is about an entry. While one is edited it
/// does nothing, and it never means "Discard". Neither does ⌘⌫ while somebody
/// types: that deletes what is before the cursor.
#[gpui::test]
fn the_trash_is_no_answer(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.dispatch(cx, &DeleteEntry);
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    app.wants_another_vault(cx);
    app.wait(cx, QUESTION_RESTS);
    app.dispatch(cx, &DeleteEntry);
    assert!(app.is_editing(cx) && app.asks_to_save(cx));
    assert_eq!(app.in_trash(cx, &key), Some(false));

    app.go(cx, EntryField::Title);
    app.keys(cx, "cmd-backspace");
    assert!(app.is_open(cx) && app.is_editing(cx));
    assert_eq!(app.value(cx, EntryField::Title), "");

    app.wants_another_vault(cx);
    app.wait(cx, QUESTION_RESTS);
    app.repeat(cx, "cmd-backspace", 9);
    assert!(!app.chooses_a_vault(cx), "a held key is no answer");
    app.keys(cx, "cmd-backspace");
    assert!(app.chooses_a_vault(cx));
}

/// Backspace takes the dots away. It goes on coming while it is held, and
/// what it took is still there for ⌘Z.
#[gpui::test]
fn a_held_backspace_leaves_the_way_back(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Password);
    // As the keyboard sends it before the next frame is drawn.
    app.window
        .update(cx, |_, window, cx| {
            let backspace =
                Keystroke::parse_with_os("backspace", gpui::OperatingSystem::Mac).expect("a key");
            for _ in 0..5 {
                window.dispatch_keystroke(backspace.clone(), cx);
            }
        })
        .expect("the window");
    cx.run_until_parked();
    assert_eq!(app.value(cx, EntryField::Password), "");
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, EntryField::Password), "pw-mail");

    // Also after somebody has begun to type another one and changed their
    // mind twice.
    app.typed(cx, "ab");
    app.keys(cx, "backspace backspace");
    app.typed(cx, "c");
    app.keys(cx, "backspace cmd-z cmd-z");
    assert_eq!(app.value(cx, EntryField::Password), "pw-mail");
}

/// In a list a held key moves the mark and does nothing else.
#[gpui::test]
fn a_held_key_only_moves(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    let at = |cx: &mut TestAppContext| {
        app.form(cx, |form| match form.open {
            Some(Open::Rule(at)) => Some(at),
            _ => None,
        })
    };
    app.with(cx, |view, window, cx| view.open_rule(Some(0), window, cx));
    app.repeat(cx, "down", 2);
    assert_eq!(at(cx), Some(2));
    for key in ["enter", "space", "escape"] {
        app.repeat(cx, key, 3);
        assert_eq!(at(cx), Some(2), "{key}");
        assert_eq!(app.value(cx, EntryField::Password), "pw-mail", "{key}");
    }
    // What closes a list opens it again when it is let go of, unless its
    // repeats are nothing to the word that has the keyboard then.
    app.keys(cx, "escape");
    app.with(cx, |view, window, cx| view.open_kinds(Some(0), window, cx));
    app.hold(cx, "space", 5);
    assert!(!app.view.read_with(cx, |view, _| view.list_is_open()));
}

/// Escape closes the editor, and goes on coming while it is held. What was
/// searched for before stays.
#[gpui::test]
fn a_held_escape_takes_back_one_thing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.keys(cx, "cmd-f m a i l enter");
    app.edit_entry(cx, "Mailbox");
    app.hold(cx, "escape", 9);
    assert!(!app.is_editing(cx));
    assert!(app.view.read_with(cx, |view, _| view.vm.is_searching()));
}

/// ⌘Z that is held takes back letter after letter, and stops at the die. In
/// the search it is about what was typed there.
#[gpui::test]
fn a_held_undo_stops_at_the_die(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    let rolled = app.value(cx, EntryField::Password);
    app.repeat(cx, "cmd-z", 3);
    assert_eq!(app.value(cx, EntryField::Password), rolled);
    app.keys(cx, "cmd-f a l cmd-z");
    assert_eq!(app.value(cx, EntryField::Password), rolled);
    app.with(cx, |view, window, cx| view.take_focus(window, cx));
    app.keys(cx, "cmd-z");
    assert_eq!(app.value(cx, EntryField::Password), "pw-mail");
}

/// The list of the rule shows the password it makes, and never the one the
/// entry has.
#[gpui::test]
fn the_rule_shows_only_what_was_rolled(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.open_rule(Some(0), window, cx));
    assert!(app.at(cx, "fp-drop-list").is_some());
    assert!(app.at(cx, "fp-edit-secret").is_none());
    app.keys(cx, "enter");
    assert!(app.at(cx, "fp-edit-secret").is_some());
    app.keys(cx, "escape");
    app.wait(cx, Duration::from_millis(500));
    assert!(app.at(cx, "fp-edit-secret").is_none());
}
