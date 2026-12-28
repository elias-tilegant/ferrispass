//! What becomes of a typed master password while somebody does something else.

use gpui::{
    ClipboardItem, Focusable as _, KeyDownEvent, KeyUpEvent, Keystroke, Role, WindowVisibility,
    accesskit,
};
use gpui_component::input::Undo;

use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::settings::AppSettings;
use crate::i18n::{Language, shown_in};
use crate::platform::key_repeat;
use crate::platform::minimized::TO_THE_DOCK;

/// Unfolds the field that turns Touch ID on for "Work" and types into it.
fn type_for_touch_id(app: &Bench, cx: &mut TestAppContext) {
    app.open(cx, Place::App(Page::Locking));
    press_on(cx, &touch_id_of("Work"));
    write(cx, PASSWORD);
    assert_eq!(typed(cx), PASSWORD);
}

/// The same for a new master password.
fn type_for_a_new_one(app: &Bench, cx: &mut TestAppContext) {
    app.open(cx, vault("Work"));
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    write(cx, PASSWORD);
    assert_eq!(typed(cx), PASSWORD);
}

fn is_covered(cx: &mut TestAppContext) -> bool {
    with(cx, |view, _, cx| {
        let input = view.fields.password(Field::Current).read(cx);
        input.presentation().is_masked()
    })
}

/// Somebody may look the password up in another place, so it stays. Nobody
/// reads it over there.
#[gpui::test]
fn a_shown_password_is_covered_behind_another_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    with(cx, |view, window, cx| {
        let input = view.fields.password(Field::Current).clone();
        input.update(cx, |input, cx| input.set_masked(false, window, cx));
    });
    assert!(!is_covered(cx));
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.run_until_parked();
    assert!(is_covered(cx));
    assert_eq!(typed(cx), PASSWORD);
    assert_eq!(step(cx), Some(Step::TouchId(path("Work"))));
}

/// In the Dock nobody looks anything up. A window that another one covers is
/// not there. macOS can say that nothing of it shows before it says that it is
/// in the Dock.
#[gpui::test]
fn minimizing_takes_the_password_away(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    let a_moment = std::time::Duration::from_secs(2);
    type Way = fn(&mut TestAppContext, std::time::Duration);
    let ways: [(&str, Way); 4] = [
        ("⌘M", |cx, _| {
            let own = handle(cx);
            cx.simulate_keystrokes(own, "cmd-m");
        }),
        (
            "the yellow button, and macOS says so late",
            |cx, a_moment| {
                see(cx).simulate_visibility_change(WindowVisibility::Hidden);
                cx.run_until_parked();
                minimized::fake::put(Some(&title()));
                assert_eq!(typed(cx), PASSWORD, "nobody knows yet");
                cx.executor().advance_clock(a_moment);
            },
        ),
        ("the yellow button on a busy Mac", |cx, _| {
            see(cx).simulate_visibility_change(WindowVisibility::Hidden);
            for pause in &TO_THE_DOCK[..2] {
                cx.run_until_parked();
                cx.executor().advance_clock(*pause);
            }
            cx.run_until_parked();
            minimized::fake::put(Some(&title()));
            assert_eq!(typed(cx), PASSWORD, "it is still on its way");
            cx.executor().advance_clock(TO_THE_DOCK[2]);
        }),
        ("the yellow button", |cx, a_moment| {
            see(cx).simulate_visibility_change(WindowVisibility::Hidden);
            cx.run_until_parked();
            cx.executor().advance_clock(a_moment);
            cx.run_until_parked();
            assert_eq!(typed(cx), PASSWORD, "covered by another window");
            see(cx).simulate_visibility_change(WindowVisibility::Visible);
            minimized::fake::put(Some(&title()));
            for pause in TO_THE_DOCK {
                cx.executor().advance_clock(pause);
                cx.run_until_parked();
            }
            assert_eq!(typed(cx), PASSWORD, "nobody looks at one that shows");
            see(cx).simulate_visibility_change(WindowVisibility::Hidden);
        }),
    ];
    for (what, go) in ways {
        minimized::fake::put(None);
        type_for_touch_id(&app, cx);
        see(cx).simulate_visibility_change(WindowVisibility::Visible);
        go(cx, a_moment);
        cx.run_until_parked();
        assert_eq!((typed(cx), step(cx)), (String::new(), None), "{what}");
        assert!(!app.keys.held(), "{what}");
        app.open(cx, Place::App(Page::General));
    }
}

/// AppKit is asked by the name of the window, which is another one after the
/// language was changed in it.
#[gpui::test]
fn minimizing_takes_it_away_in_another_language(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    shown_in::with(Language::German, || {
        said(cx);
        cx.run_until_parked();
        let name = see(cx).window_title();
        assert_eq!(name.as_deref(), Some("Einstellungen"));
        see(cx).simulate_visibility_change(WindowVisibility::Hidden);
        minimized::fake::put(name.as_deref());
        for pause in TO_THE_DOCK {
            cx.run_until_parked();
            cx.executor().advance_clock(pause);
        }
        cx.run_until_parked();
        assert_eq!(typed(cx), "");
    });
}

/// The Dock keeps the last picture of the window, so it does not go there in
/// the step that takes the password away.
#[gpui::test]
fn the_picture_in_the_dock_has_no_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    let own = handle(cx);
    cx.simulate_keystrokes(own, "cmd-m");
    assert_eq!(typed(cx), "");
    assert_eq!(minimized::fake::take(), (1, 0), "with the old picture");
}

/// Goes from the field to every control after it, uses that, and returns how
/// many of them changed a setting. Each of those took the password away.
fn use_the_other_rows(
    app: &Bench,
    cx: &mut TestAppContext,
    begin: fn(&Bench, &mut TestAppContext),
) -> usize {
    let holds = |cx: &mut TestAppContext| {
        let settings = cx.update(|cx| SettingsStore::handle(cx).read(cx).get().clone());
        (settings, app.uses_touch_id(cx, "Home"))
    };
    let mut changes = 0;
    for stops in 1..=15 {
        cx.update(|cx| change_in_memory(cx, |settings| *settings = AppSettings::default()));
        app.state.update(cx, |state, cx| {
            assert!(state.forget_biometric(&path("Work"), cx));
            let on = state.turn_on_touch_id(&path("Home"), PASSWORD, cx);
            on.expect("Touch ID for Home");
        });
        cx.run_until_parked();
        begin(app, cx);
        let before = holds(cx);
        for _ in 0..stops {
            press(cx, "tab");
        }
        assert_eq!(typed(cx), PASSWORD, "{stops}: nobody has used anything");
        press(cx, "space");
        let said = said(cx);
        let mut picks = said.iter().filter(|node| node.role == Role::ComboBox);
        if picks.any(|pick| pick.expanded == Some(true)) {
            press(cx, "up");
            press(cx, "enter");
        }
        if holds(cx) != before {
            changes += 1;
            assert_eq!((typed(cx), step(cx)), (String::new(), None), "{stops}");
            assert!(!app.keys.held(), "{stops}");
        }
        press(cx, "cmd-1");
    }
    changes
}

/// Whoever uses another row is done with the field: Touch ID of another
/// vault, the Mac password, the time and the place for the lock, the lock when
/// the window closes, and the time for a copy.
#[gpui::test]
fn another_row_takes_the_password_away(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Home");
    app.unlock(cx, "Work");
    assert_eq!(use_the_other_rows(&app, cx, type_for_touch_id), 6);
}

/// The same on the page of a vault, where the buttons lead out of the window.
#[gpui::test]
fn another_row_of_a_vault_takes_the_password_away(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Home");
    app.unlock(cx, "Work");
    type_for_a_new_one(&app, cx);
    with(cx, |view, window, cx| {
        view.run(vault_vm::Act::ShowFile, &path("Work"), window, cx);
    });
    assert_eq!(finder::shown::take(), [path("Work")]);
    assert_eq!((typed(cx), step(cx)), (String::new(), None));
    app.state.update(cx, |state, cx| {
        state.sync_for_test(&path("Work"), SyncStatus::Idle, cx);
    });
    assert_eq!(use_the_other_rows(&app, cx, type_for_a_new_one), 1);
}

/// From the field of one vault straight to that of another: the focus stays
/// in the same field, and the keys stay kept from other programs.
#[gpui::test]
fn the_next_field_keeps_the_keys_as_well(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Home");
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    assert!(app.keys.held());
    with(cx, |view, window, cx| {
        view.switch_touch_id(&path("Home"), true, window, cx);
    });
    assert_eq!(step(cx), Some(Step::TouchId(path("Home"))));
    assert_eq!(typed(cx), "");
    assert!(app.keys.held());
}

/// Once macOS keeps the keys, nothing says that it does not.
#[gpui::test]
fn a_refusal_is_said_until_it_is_over(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.keys.api.refuse_enables(OsStatus(-1));
    type_for_a_new_one(&app, cx);
    let refused = tr!("lock.secure_input_refused");
    assert!(says(cx, &refused));
    app.keys.api.allow_enables();
    press(cx, "enter");
    assert!(app.keys.held(), "the next field has the keyboard");
    assert!(!says(cx, &refused));
}

/// Undo brings back nothing that was wiped, neither here nor in the field of
/// another vault.
#[gpui::test]
fn a_wiped_password_cannot_be_undone(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Home");
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    press(cx, "escape");
    press_on(cx, &touch_id_of("Home"));
    for _ in 0..3 {
        let own = handle(cx);
        cx.dispatch_action(own, Undo);
        cx.run_until_parked();
        assert_eq!(typed(cx), "");
    }
}

/// Return that is held sends once. The switch gets the keyboard then, and the
/// same press does not turn it off again.
#[gpui::test]
fn a_held_return_sends_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    let enter = Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac).expect("a key");
    for held in [false, true, true, true] {
        key_repeat::fake::set_held(held);
        see(cx).simulate_event(KeyDownEvent {
            keystroke: enter.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    }
    key_repeat::fake::set_held(false);
    assert!(has_focus(cx, &touch_id_of("Work")));
    see(cx).simulate_event(KeyUpEvent { keystroke: enter });
    cx.run_until_parked();
    assert!(app.uses_touch_id(cx, "Work"));
    // The next press is one of its own.
    press(cx, "enter");
    assert!(!app.uses_touch_id(cx, "Work"));
}

/// Nor does a held Return ask for the password again and again, or go on from
/// one field to the next.
#[gpui::test]
fn a_held_return_stays_in_its_field(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type_for_a_new_one(&app, cx);
    key_repeat::fake::set_held(true);
    press(cx, "enter");
    key_repeat::fake::set_held(false);
    let is_in = |cx: &mut TestAppContext, field| {
        with(cx, |view, window, cx| {
            let input = view.fields.password(field).read(cx);
            input.focus_handle(cx).is_focused(window)
        })
    };
    assert!(is_in(cx, Field::Current));
    press(cx, "enter");
    assert!(is_in(cx, Field::New));
}

fn paste(cx: &mut TestAppContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    press(cx, "cmd-v");
}

/// Which of the fields says that it did not take a paste of several lines, by
/// how often the sentence is there.
fn hints(cx: &mut TestAppContext) -> usize {
    let sentence = tr!("common.pasted.lines");
    let said = said(cx);
    let hints = said.iter().filter(|node| node.value == *sentence);
    hints.clone().for_each(|hint| {
        assert_eq!(hint.live, Some(accesskit::Live::Polite), "it is no error");
    });
    hints.count()
}

/// Nothing is made up in a master password: one with a line break in the
/// middle is not taken, and the field says so in the line under it. Whoever
/// sends what stands there still reads that it was wrong.
#[gpui::test]
fn a_password_of_two_lines_is_not_taken(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type_for_touch_id(&app, cx);
    paste(cx, "one\r\ntwo");
    assert_eq!(typed(cx), PASSWORD);
    assert_eq!(hints(cx), 1);
    write(cx, "x");
    assert_eq!(hints(cx), 0);
    paste(cx, "one\ntwo");
    press(cx, "enter");
    assert!(with(cx, |view, _, _| view.wrong.is_some()));
    assert_eq!(hints(cx), 1, "beside what is wrong");
    press(cx, "cmd-a");
    paste(cx, &format!("{PASSWORD}\r\n"));
    assert_eq!(typed(cx), PASSWORD);
    assert_eq!(hints(cx), 0);

    paste(cx, "one\ntwo");
    cx.update(|cx| lock_all(LockReason::Menu, cx));
    cx.run_until_parked();
    app.unlock(cx, "Work");
    type_for_a_new_one(&app, cx);
    assert_eq!(hints(cx), 0, "after a lock");
    // Each of the three says it for itself.
    paste(cx, "one\ntwo");
    press(cx, "enter");
    assert_eq!(hints(cx), 1);
    paste(cx, "one\ntwo");
    assert_eq!(hints(cx), 2);
    press(cx, "escape");
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    assert_eq!(hints(cx), 0, "it went with the fields");
}

/// Behind the settings is the main window, and a key that finds nothing to do
/// in a field gets nowhere near it.
#[gpui::test]
fn a_key_with_nothing_to_do_in_a_field_does_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    let try_all = |cx: &mut TestAppContext| {
        cx.write_to_clipboard(ClipboardItem::new_string("from elsewhere".into()));
        let step = step(cx);
        assert!(step.is_some());
        for key in ["cmd-c", "cmd-x", "cmd-z", "cmd-shift-z"] {
            press(cx, key);
            let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
            assert!(clipboard.as_deref() == Some("from elsewhere"), "{key}");
            assert_eq!(self::step(cx), step, "{key}");
        }
    };
    app.open(cx, Place::App(Page::Locking));
    press_on(cx, &touch_id_of("Work"));
    try_all(cx);
    app.open(cx, vault("Work"));
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    try_all(cx);
    press(cx, "enter");
    try_all(cx);
}

/// An order of one's own is one line of words.
#[gpui::test]
fn an_order_takes_two_lines_as_one(cx: &mut TestAppContext) {
    let app = bench(cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_type_enabled = true));
    app.open(cx, Place::App(Page::Quick));
    press_on(cx, &Stop::Order);
    with(cx, |view, window, cx| {
        view.choose_order(OrderChoice::Own, window, cx);
        view.fields.order.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
    });
    paste(cx, "{USERNAME}\r\n{PASSWORD}\r\n");
    let order = with(cx, |view, _, cx| view.fields.order.read(cx).value());
    assert_eq!(order, "{USERNAME} {PASSWORD}");
}
