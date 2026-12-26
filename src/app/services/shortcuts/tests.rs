//! The rules in the module docs, one by one, and then all of them at once
//! under a random run of whatever a person, macOS and another app can do.

use std::time::Duration;

use global_hotkey::{GlobalHotKeyEvent, HotKeyState};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, Keystroke, Modifiers, Render, TestAppContext,
    VisualContext as _, VisualTestContext, Window,
};
use gpui_component::{
    Root,
    input::{Input, InputState},
};
use proptest::prelude::*;

use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::services::settings::{change_in_memory, keep_in_memory};
use crate::app::shortcuts::combo;
use crate::autotype::hotkey::fake as os;
use crate::platform::keyboard::fake as keys;
use crate::ui::windows::panel;

const QUICK: Shortcut = Shortcut::QuickAccess;
const TYPING: Shortcut = Shortcut::AutoType;

/// An app with an open vault, an empty window in front and both shortcuts
/// switched on.
fn start(cx: &mut TestAppContext) -> &mut VisualTestContext {
    keys::reset();
    cx.update(keep_in_memory);
    let _ = panel::tests::open_app_without_a_window(cx, &[panel::tests::entry("Salesforce")]);
    cx.update(|cx| {
        change_in_memory(cx, |settings| settings.auto_type_enabled = true);
        hotkeys::follow_the_settings(cx);
    });
    let cx = cx.add_empty_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx
}

fn listen_to(field: Shortcut, cx: &mut VisualTestContext) {
    cx.update(|window, cx| listen(field, window, cx));
}

fn shows(field: Shortcut, cx: &mut VisualTestContext) -> Field {
    cx.update(|_, cx| super::field(field, cx))
}

/// The key goes down in the window, unless macOS keeps the shortcut for
/// itself because FerrisPass has registered it.
fn press(combo: Combo, cx: &mut VisualTestContext) {
    let registered = cx.update(|_, cx| hotkeys::registered(cx));
    if [registered.quick_access, registered.auto_type].contains(&Some(combo.id())) {
        press_anywhere(combo, cx);
    } else {
        press_in_window(combo, false, cx);
    }
}

fn press_in_window(combo: Combo, repeats: bool, cx: &mut VisualTestContext) {
    let keystroke = keystroke(combo, repeats);
    cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx));
    cx.run_until_parked();
}

fn keystroke(combo: Combo, repeats: bool) -> Keystroke {
    let held = combo.held();
    keys::press(Pressed {
        code: combo.code().expect("a key of the table"),
        held,
        repeats,
    });
    Keystroke {
        modifiers: Modifiers {
            control: held.control,
            alt: held.option,
            shift: held.shift,
            platform: held.command,
            function: false,
        },
        key: combo
            .keys()
            .last()
            .expect("a key")
            .to_lowercase()
            .replace("esc", "escape"),
        key_char: None,
    }
}

/// What macOS reports for a registered shortcut, whatever is in front.
fn press_anywhere(combo: Combo, cx: &mut VisualTestContext) {
    press_unseen(combo);
    look_at_the_presses(cx);
}

/// The same, before the loop has looked. It does so 30 times a second.
fn press_unseen(combo: Combo) {
    os::send(GlobalHotKeyEvent {
        id: combo.id(),
        state: HotKeyState::Pressed,
    });
}

fn look_at_the_presses(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
}

fn set_in_settings(cx: &mut VisualTestContext) -> (Option<String>, String) {
    cx.update(|_, cx| {
        let settings = SettingsStore::handle(cx).read(cx).get();
        (
            settings
                .quick_access_hotkey_enabled
                .then(|| settings.quick_access_hotkey.clone()),
            settings.auto_type_hotkey.clone(),
        )
    })
}

fn listening(still: &str, refused: Option<(&str, Refusal)>) -> Field {
    Field::Listening {
        still: Some(combo(still)),
        refused: refused.map(|(keys, why)| Refused {
            combo: Some(combo(keys)),
            why,
        }),
    }
}

#[gpui::test]
fn a_new_shortcut_applies_at_once_and_says_when_it_worked(cx: &mut TestAppContext) {
    let cx = start(cx);
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌃⌥⌘P")));

    listen_to(QUICK, cx);
    assert_eq!(shows(QUICK, cx), listening("⌃⌥⌘P", None));
    assert_eq!(shows(TYPING, cx), Field::Set(combo("⌃⌥⌘V")));

    press(combo("⌥⌘K"), cx);
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌥⌘K")));
    assert_eq!(set_in_settings(cx).0.as_deref(), Some("alt+super+KeyK"));
    let calls = os::calls();
    assert_eq!(calls.registered.last(), Some(&combo("⌥⌘K").id()));
    assert_eq!(calls.unregistered, [combo("⌃⌥⌘P").id()]);

    press_anywhere(combo("⌥⌘K"), cx);
    assert_eq!(shows(QUICK, cx), Field::Worked(combo("⌥⌘K")));
    cx.update(|_, cx| page_closed(cx));
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌥⌘K")));
}

#[gpui::test]
fn a_refused_shortcut_changes_nothing_and_the_field_goes_on(cx: &mut TestAppContext) {
    let cx = start(cx);
    let before = set_in_settings(cx);
    let calls = os::calls();
    listen_to(QUICK, cx);
    for (keys, why) in [
        ("⌘C", Refusal::Copies),
        ("⇧⌘S", Refusal::ManyApps),
        ("⌥V", Refusal::Types("√".into())),
        (
            "K",
            Refusal::TooFew {
                one_is_enough: false,
            },
        ),
    ] {
        press(combo(keys), cx);
        assert_eq!(shows(QUICK, cx), listening("⌃⌥⌘P", Some((keys, why))));
    }
    press(combo("Esc"), cx);
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌃⌥⌘P")));
    assert_eq!(set_in_settings(cx), before);
    assert_eq!(os::calls(), calls, "macOS was asked for something");
}

/// The key left of Y on a German keyboard, which `global-hotkey` lacks.
#[gpui::test]
fn a_key_that_no_shortcut_can_have_is_refused_too(cx: &mut TestAppContext) {
    let cx = start(cx);
    listen_to(QUICK, cx);
    keys::press(Pressed {
        code: 0x0a,
        held: combo("⌃⌥⌘P").held(),
        repeats: false,
    });
    cx.update(|window, cx| {
        window.dispatch_keystroke(
            Keystroke::parse_with_os("ctrl-alt-cmd-<", gpui::OperatingSystem::Mac).unwrap(),
            cx,
        )
    });
    assert_eq!(
        shows(QUICK, cx),
        Field::Listening {
            still: Some(combo("⌃⌥⌘P")),
            refused: Some(Refused {
                combo: None,
                why: Refusal::NoSuchKey
            })
        }
    );
}

/// macOS refuses after every rule of ours was content. The old shortcut is
/// still registered, and at no moment was there none.
#[gpui::test]
fn the_old_shortcut_stays_when_macos_refuses_the_new_one(cx: &mut TestAppContext) {
    let cx = start(cx);
    os::refuse("alt+super+KeyK");
    let before = set_in_settings(cx);
    listen_to(QUICK, cx);
    press(combo("⌥⌘K"), cx);
    assert_eq!(
        shows(QUICK, cx),
        listening("⌃⌥⌘P", Some(("⌥⌘K", Refusal::NotRegistered)))
    );
    assert_eq!(set_in_settings(cx), before);
    assert!(os::calls().unregistered.is_empty());
    press(combo("Esc"), cx);
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert!(cx.update(|_, cx| panel::is_open(cx)));
}

/// Both shortcuts of FerrisPass come past the window. Pressed while a field
/// listens they are keys like any other: nothing opens, nothing is typed.
#[gpui::test]
fn our_own_shortcuts_are_only_keys_while_a_field_listens(cx: &mut TestAppContext) {
    let cx = start(cx);
    listen_to(QUICK, cx);
    press(combo("⌃⌥⌘V"), cx);
    assert_eq!(
        shows(QUICK, cx),
        listening("⌃⌥⌘P", Some(("⌃⌥⌘V", Refusal::Other)))
    );
    press(combo("⌃⌥⌘P"), cx);
    assert_eq!(
        shows(QUICK, cx),
        Field::Set(combo("⌃⌥⌘P")),
        "the one it has is no new one"
    );
    assert!(!cx.update(|_, cx| panel::is_open(cx)));
    press(combo("⌃⌥⌘P"), cx);
    assert!(cx.update(|_, cx| panel::is_open(cx)));
}

/// The press is on its way when the field stops listening. It was meant for
/// the field, however that ended.
#[gpui::test]
fn a_press_from_before_the_end_of_listening_is_not_carried_out(cx: &mut TestAppContext) {
    let cx = start(cx);
    type End = fn(&mut VisualTestContext);
    let ends: [(&str, End); 6] = [
        ("Escape", |cx| press_in_window(combo("Esc"), false, cx)),
        ("new keys", |cx| press_in_window(combo("⌃⇧J"), false, cx)),
        ("another window", |cx| cx.deactivate_window()),
        ("the page closed", |cx| cx.update(|_, cx| page_closed(cx))),
        ("cancelled", |cx| cx.update(|_, cx| cancel(cx))),
        ("a lock", |cx| {
            cx.update(|_, cx| lock_all(LockReason::Session, cx))
        }),
    ];
    for (name, end) in ends {
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        listen_to(TYPING, cx);
        press_unseen(combo("⌃⌥⌘P"));
        end(cx);
        assert!(!cx.update(|_, cx| is_listening(cx)), "{name}");
        look_at_the_presses(cx);
        assert!(!cx.update(|_, cx| panel::is_open(cx)), "{name}");
    }
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert!(cx.update(|_, cx| panel::is_open(cx)), "that one counts");
}

/// Both arrive in one look: the first ends the listening, and the second was
/// pressed before anybody could know.
#[gpui::test]
fn a_press_right_after_the_one_that_was_taken_is_not_carried_out(cx: &mut TestAppContext) {
    let cx = start(cx);
    listen_to(TYPING, cx);
    press_unseen(combo("⌃⌥⌘V"));
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert_eq!(shows(TYPING, cx), Field::Set(combo("⌃⌥⌘V")));
    assert!(!cx.update(|_, cx| panel::is_open(cx)));

    // With no field that listens, both count.
    press_unseen(combo("⌃⌥⌘V"));
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert!(cx.update(|_, cx| panel::is_open(cx)));
}

/// The window stays in front, and what comes next is the master password.
/// Nothing but the lock itself tells the field, since no page is drawn here.
#[gpui::test]
fn a_lock_gives_the_keys_back(cx: &mut TestAppContext) {
    let cx = start(cx);
    let ran = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = ran.clone();
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "k",
            crate::app::actions::CloseWindow,
            None,
        )]);
        cx.on_action(move |_: &crate::app::actions::CloseWindow, _| count.set(count.get() + 1));
    });
    let before = set_in_settings(cx);
    listen_to(QUICK, cx);
    press(combo("K"), cx);
    assert_eq!(ran.get(), 0, "the test needs the key to go to the field");
    cx.update(|_, cx| {
        lock_all(LockReason::Idle, cx);
        assert!(!is_listening(cx), "the lock left it to somebody else");
    });
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌃⌥⌘P")));
    press(combo("K"), cx);
    assert_eq!(ran.get(), 1, "the key did not reach the window");
    press(combo("⌥⌘K"), cx);
    assert_eq!(set_in_settings(cx), before);
}

/// Another vault that asks for its password, chosen from the app menu.
#[gpui::test]
fn another_vault_gives_the_keys_back_too(cx: &mut TestAppContext) {
    keys::reset();
    cx.update(keep_in_memory);
    let (state, _) = panel::tests::open_app_without_a_window(cx, &[]);
    let cx = cx.add_empty_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    listen_to(QUICK, cx);
    state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(cx.update(|_, cx| is_listening(cx)), "nothing happened yet");
    state.update(cx, |state, cx| {
        state.request_password("/nonexistent/ferrispass-tests/Other.kdbx".into(), cx);
    });
    cx.run_until_parked();
    assert!(!cx.update(|_, cx| is_listening(cx)));
}

/// ⌘W is bound in the app. While the field listens it closes nothing, and a
/// shortcut FerrisPass uses in its window is refused.
#[gpui::test]
fn every_key_of_the_window_goes_to_the_field(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "ctrl-shift-j",
            crate::app::actions::Quit,
            None,
        )]);
    });
    let ran = std::rc::Rc::new(std::cell::Cell::new(0));
    cx.update(|_, cx| {
        let count = ran.clone();
        cx.on_action(move |_: &crate::app::actions::CloseWindow, _| count.set(count.get() + 1));
        let count = ran.clone();
        cx.on_action(move |_: &crate::app::actions::Quit, _| count.set(count.get() + 1));
    });
    listen_to(QUICK, cx);
    press(combo("⌘W"), cx);
    press(combo("⌃⇧J"), cx);
    assert_eq!(ran.get(), 0, "a key ran a command");
    assert_eq!(
        shows(QUICK, cx),
        listening("⌃⌥⌘P", Some(("⌃⇧J", Refusal::InFerrisPass)))
    );
    press(combo("Esc"), cx);
    press(combo("⌘W"), cx);
    assert_eq!(ran.get(), 1, "the test needs ⌘W to do something otherwise");
}

/// The finger is still on ⌥⌘K when the field has stopped listening.
#[gpui::test]
fn a_key_held_down_after_it_was_taken_does_nothing_else(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new(
            "escape",
            crate::app::actions::CloseWindow,
            None,
        )]);
    });
    let ran = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = ran.clone();
    cx.update(|_, cx| {
        cx.on_action(move |_: &crate::app::actions::CloseWindow, _| count.set(count.get() + 1));
    });
    listen_to(QUICK, cx);
    press_in_window(combo("Esc"), false, cx);
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌃⌥⌘P")));
    press_in_window(combo("Esc"), true, cx);
    assert_eq!(ran.get(), 0, "the held Escape closed something");
    press_in_window(combo("Esc"), false, cx);
    assert_eq!(ran.get(), 1);
}

/// GPUI Kit binds these four in every text field. No shortcut of the app has
/// them, and a field that listens hears them first.
#[gpui::test]
fn the_keys_of_a_text_field_do_nothing_while_a_shortcut_field_listens(cx: &mut TestAppContext) {
    let _ = start(cx);
    cx.update(|cx| {
        let keys = cx.key_bindings();
        for key in ["ctrl-b", "ctrl-f", "ctrl-h", "ctrl-k"] {
            let key = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
            let bound = keys.borrow();
            let bound = bound.all_bindings_for_input(std::slice::from_ref(&key));
            let names: Vec<_> = bound.iter().map(|one| one.action().name()).collect();
            assert!(
                names.iter().all(|name| name.starts_with("input::")),
                "{names:?}"
            );
            assert_eq!(names.len(), 1, "{names:?}");
        }
    });
    let mut state = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value("abc", window, cx);
            input.focus(window, cx);
            input
        });
        state = Some(input.clone());
        Root::new(cx.new(|_| Page(input)), window, cx)
    });
    let state = state.expect("the text field");
    let has = |cx: &mut VisualTestContext| {
        state.read_with(cx, |state, _| (state.value().to_string(), state.cursor()))
    };
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("cmd-right ctrl-b");
    assert_eq!(has(cx), ("abc".into(), 2));

    listen_to(QUICK, cx);
    let why = Refusal::TooFew {
        one_is_enough: false,
    };
    for keys in ["⌃B", "⌃F", "⌃H", "⌃K"] {
        press(combo(keys), cx);
        assert_eq!(has(cx), ("abc".into(), 2), "{keys}");
        let refused = listening("⌃⌥⌘P", Some((keys, why.clone())));
        assert_eq!(shows(QUICK, cx), refused);
    }
    press(combo("Esc"), cx);
    press(combo("⌃H"), cx);
    assert_eq!(has(cx), ("ac".into(), 1), "nothing listens any more");
}

struct Page(Entity<InputState>);

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Input::new(&self.0)
    }
}

#[gpui::test]
fn listening_ends_when_another_window_comes_to_the_front(cx: &mut TestAppContext) {
    let cx = start(cx);
    listen_to(QUICK, cx);
    cx.deactivate_window();
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌃⌥⌘P")));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    press(combo("⌥⌘K"), cx);
    assert_eq!(shows(QUICK, cx), Field::Set(combo("⌃⌥⌘P")));
}

/// A key can reach a window that is not in front, as with the panel.
#[gpui::test]
fn a_key_in_another_window_is_not_for_the_field(cx: &mut TestAppContext) {
    let other = cx.add_empty_window().window_handle();
    let cx = start(cx);
    listen_to(QUICK, cx);
    let keystroke = keystroke(combo("⌥⌘K"), false);
    cx.update_window(other, |_, window, cx| {
        window.dispatch_keystroke(keystroke, cx);
    })
    .expect("the other window is there");
    assert_eq!(shows(QUICK, cx), listening("⌃⌥⌘P", None));
    assert_eq!(
        set_in_settings(cx).0.as_deref(),
        Some("ctrl+alt+super+KeyP")
    );
}

/// The keys are written down and registered later, so nobody can try them.
#[gpui::test]
fn typing_in_that_is_switched_off_takes_keys_for_later(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| {
        change_in_memory(cx, |settings| settings.auto_type_enabled = false);
        hotkeys::follow_the_settings(cx);
    });
    // macOS would refuse them, and is not asked before they are used.
    os::refuse(&combo("⌥⌘K").to_setting());
    listen_to(TYPING, cx);
    press(combo("⌥⌘K"), cx);
    assert_eq!(shows(TYPING, cx), Field::Set(combo("⌥⌘K")));
    cx.update(|_, cx| {
        assert!(!hotkeys::registered(cx).holds(TYPING));
        change_in_memory(cx, |settings| settings.auto_type_enabled = true);
        hotkeys::follow_the_settings(cx);
    });
    assert_eq!(shows(TYPING, cx), Field::NotSetUp(combo("⌥⌘K")));
}

/// The shortcut can change without the field.
#[gpui::test]
fn trying_counts_for_the_keys_that_were_tried(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| ask_to_try(TYPING, cx));
    press_anywhere(combo("⌃⌥⌘V"), cx);
    assert_eq!(shows(TYPING, cx), Field::Worked(combo("⌃⌥⌘V")));
    cx.update(|_, cx| {
        change_in_memory(cx, |settings| {
            settings.auto_type_hotkey = "alt+shift+KeyV".into();
        });
        hotkeys::follow_the_settings(cx);
    });
    assert_eq!(shows(TYPING, cx), Field::Set(combo("⌥⇧V")));
}

#[gpui::test]
fn the_quick_access_shortcut_can_go_and_come_back(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| remove_quick_access(cx));
    assert_eq!(shows(QUICK, cx), Field::Off);
    assert_eq!(set_in_settings(cx).0, None);
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert!(!cx.update(|_, cx| panel::is_open(cx)));

    listen_to(QUICK, cx);
    assert_eq!(
        shows(QUICK, cx),
        Field::Listening {
            still: None,
            refused: None
        }
    );
    press(combo("⌃⌥⌘P"), cx);
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌃⌥⌘P")));
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert_eq!(shows(QUICK, cx), Field::Worked(combo("⌃⌥⌘P")));
}

/// ⌃⌥⌘V is free while typing in is switched off. Switched on again, it finds
/// its keys gone and says who has them.
#[gpui::test]
fn typing_in_that_comes_back_late_says_who_has_its_keys(cx: &mut TestAppContext) {
    let cx = start(cx);
    let typing = |on: bool, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            change_in_memory(cx, |settings| settings.auto_type_enabled = on);
            hotkeys::follow_the_settings(cx);
        });
    };
    typing(false, cx);
    listen_to(QUICK, cx);
    press(combo("⌃⌥⌘V"), cx);
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌃⌥⌘V")));
    typing(true, cx);
    assert_eq!(shows(TYPING, cx), Field::SameAsOther(combo("⌃⌥⌘V")));
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌃⌥⌘V")));

    listen_to(TYPING, cx);
    press(combo("⌃⌥⌘T"), cx);
    assert_eq!(shows(TYPING, cx), Field::Fresh(combo("⌃⌥⌘T")));
}

/// The first start asks people to try the shortcut that is there already.
#[gpui::test]
fn a_shortcut_nobody_changed_can_be_tried_as_well(cx: &mut TestAppContext) {
    let cx = start(cx);
    cx.update(|_, cx| ask_to_try(QUICK, cx));
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌃⌥⌘P")));
    cx.update(|_, cx| page_closed(cx));
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌃⌥⌘P")));
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert_eq!(shows(QUICK, cx), Field::Worked(combo("⌃⌥⌘P")));
}

/// What the page of the first start says about the shortcut, from an app it
/// can only read: the keys to hold, the last one, the signs, and whether it
/// came through since the page is there.
#[gpui::test]
fn the_first_start_can_name_the_shortcut_and_see_it_work(cx: &mut TestAppContext) {
    fn page(cx: &App) -> Option<(Vec<String>, String, String, bool)> {
        let field = field(QUICK, cx);
        field.in_force().map(|combo| {
            (
                combo.held_names(),
                combo.key_name().to_string(),
                combo.text().to_string(),
                field.has_worked(),
            )
        })
    }
    let cx = start(cx);
    let names = |worked| {
        let held = ["Control", "Option", "Command"].map(String::from).to_vec();
        Some((held, "P".into(), "⌃⌥⌘P".into(), worked))
    };
    press_anywhere(combo("⌃⌥⌘P"), cx);
    assert_eq!(cx.update(|_, cx| page(cx)), names(false), "nobody asked");
    for _ in 0..2 {
        cx.update(|_, cx| ask_to_try(QUICK, cx));
        assert_eq!(cx.update(|_, cx| page(cx)), names(false));
        press_anywhere(combo("⌃⌥⌘P"), cx);
        assert_eq!(cx.update(|_, cx| page(cx)), names(true));
        // The settings can be open beside it, and go first.
        cx.update(|_, cx| page_closed(cx));
        assert_eq!(cx.update(|_, cx| page(cx)), names(true));
        cx.update(|_, cx| asks_no_more(cx));
        assert_eq!(cx.update(|_, cx| page(cx)), names(false));
    }
    // And the other way round, while somebody presses new keys there.
    cx.update(|_, cx| ask_to_try(QUICK, cx));
    listen_to(QUICK, cx);
    cx.update(|_, cx| asks_no_more(cx));
    assert!(cx.update(|_, cx| is_listening(cx)));
    cx.update(|_, cx| page_closed(cx));
    assert!(!cx.update(|_, cx| is_listening(cx)));
    cx.update(|_, cx| remove_quick_access(cx));
    assert_eq!(cx.update(|_, cx| page(cx)), None);
}

#[gpui::test]
fn a_shortcut_that_could_not_be_registered_at_the_start_says_so(cx: &mut TestAppContext) {
    let cx = start(cx);
    os::refuse("ctrl+shift+KeyJ");
    cx.update(|_, cx| {
        change_in_memory(cx, |settings| {
            settings.quick_access_hotkey = "ctrl+shift+KeyJ".into();
        });
        hotkeys::follow_the_settings(cx);
    });
    assert_eq!(shows(QUICK, cx), Field::NotSetUp(combo("⌃⇧J")));
    listen_to(QUICK, cx);
    let listening = Field::Listening {
        still: None,
        refused: None,
    };
    assert_eq!(shows(QUICK, cx), listening, "it does not still apply");
    press(combo("⌥⌘J"), cx);
    assert_eq!(shows(QUICK, cx), Field::Fresh(combo("⌥⌘J")));
}

#[derive(Clone, Debug)]
enum Step {
    Listen(bool),
    Press(usize),
    PressAnywhere(usize),
    /// Shortcuts that come in only after the step that follows them here.
    Late(Vec<usize>, Box<Step>),
    Lock,
    Escape,
    Remove,
    Typing(bool),
    /// From here on another app has these keys for itself.
    Taken(usize),
    LookAway,
    Close,
}

/// A few of each sort: good ones, refused ones, and the two of FerrisPass.
const SOME: [&str; 10] = [
    "⌃⌥⌘P",
    "⌃⌥⌘V",
    "⌥⌘K",
    "⌃⇧J",
    "⇧⌘Space",
    "⌃F1",
    "⌘C",
    "⇧⌘S",
    "⌥L",
    "K",
];

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        4 => any::<bool>().prop_map(Step::Listen),
        6 => (0..SOME.len()).prop_map(Step::Press),
        3 => (0..SOME.len()).prop_map(Step::PressAnywhere),
        1 => Just(Step::Escape),
        1 => Just(Step::Remove),
        2 => any::<bool>().prop_map(Step::Typing),
        1 => (2..SOME.len()).prop_map(Step::Taken),
        1 => Just(Step::LookAway),
        1 => Just(Step::Close),
        1 => Just(Step::Lock),
    ];
    let late = proptest::collection::vec(0..4usize, 1..4);
    let step = (proptest::option::weighted(0.3, late), step).prop_map(|(late, step)| match late {
        Some(late) => Step::Late(late, Box::new(step)),
        None => step,
    });
    proptest::collection::vec(step, 1..40)
}

/// Whatever happens in whatever order:
/// - what macOS has registered is what the settings say, never more, and less
///   only for a field that says so;
/// - a shortcut that worked once in a field is registered in every later
///   state until somebody changes it;
/// - at most one field listens, and while it does no panel opens, and none
///   opens afterwards for a press from before;
/// - after a lock none listens;
/// - neither field ever gets keys that the rules refuse.
fn holds_under(steps: &[Step], cx: &mut TestAppContext) -> Result<(), TestCaseError> {
    let cx = start(cx);
    for step in steps {
        let listened = [QUICK, TYPING]
            .into_iter()
            .any(|field| matches!(shows(field, cx), Field::Listening { .. }));
        let open = cx.update(|_, cx| panel::is_open(cx));
        let before = set_in_settings(cx);
        let step = match step {
            Step::Late(late, step) => {
                late.iter().for_each(|at| press_unseen(combo(SOME[*at])));
                step
            }
            step => step,
        };
        match step {
            Step::Late(..) => unreachable!("one step comes late at a time"),
            Step::Lock => cx.update(|_, cx| lock_all(LockReason::Idle, cx)),
            Step::Listen(quick) => listen_to(if *quick { QUICK } else { TYPING }, cx),
            Step::Press(at) => press(combo(SOME[*at]), cx),
            Step::PressAnywhere(at) => press_anywhere(combo(SOME[*at]), cx),
            Step::Escape => press(combo("Esc"), cx),
            Step::Remove => cx.update(|_, cx| remove_quick_access(cx)),
            Step::Typing(on) => cx.update(|_, cx| {
                change_in_memory(cx, |settings| settings.auto_type_enabled = *on);
                hotkeys::follow_the_settings(cx);
            }),
            Step::Taken(at) => os::refuse(&combo(SOME[*at]).to_setting()),
            Step::LookAway => cx.deactivate_window(),
            Step::Close => cx.update(|_, cx| page_closed(cx)),
        }
        let locked = matches!(step, Step::Lock);
        prop_assert!(!(locked && cx.update(|_, cx| is_listening(cx))));
        look_at_the_presses(cx);

        if listened {
            prop_assert_eq!(
                cx.update(|_, cx| panel::is_open(cx)),
                open,
                "the panel moved while a field listened"
            );
        }
        if cx.update(|_, cx| panel::is_open(cx)) {
            cx.update(|_, cx| panel::close(cx));
            cx.update(|window, _| window.activate_window());
            cx.run_until_parked();
        }

        let after = set_in_settings(cx);
        let may_change = listened && matches!(step, Step::Press(_) | Step::PressAnywhere(_));
        prop_assert!(
            before == after || may_change || matches!(step, Step::Remove),
            "{step:?} changed {before:?} to {after:?}"
        );

        let (registered, typing_is_on) = cx.update(|_, cx| {
            let on = SettingsStore::handle(cx).read(cx).get().auto_type_enabled;
            (hotkeys::registered(cx), on)
        });
        let quick = after.0.as_deref().and_then(Combo::from_setting);
        let typing = Combo::from_setting(&after.1).filter(|_| typing_is_on);
        let mut listening = 0;
        for (field, wanted, id) in [
            (QUICK, quick, registered.quick_access),
            (TYPING, typing, registered.auto_type),
        ] {
            let state = shows(field, cx);
            listening += usize::from(matches!(state, Field::Listening { .. }));
            if field == QUICK || typing_is_on {
                prop_assert_eq!(
                    state.in_force().map(Combo::id),
                    id,
                    "{:?} {:?}",
                    field,
                    step
                );
            }
            match id {
                Some(id) => {
                    prop_assert_eq!(Some(id), wanted.map(Combo::id), "{:?} {:?}", field, step);
                    prop_assert!(!matches!(
                        state,
                        Field::NotSetUp(_) | Field::SameAsOther(_) | Field::Off
                    ));
                }
                None => prop_assert!(
                    wanted.is_none()
                        || matches!(
                            state,
                            Field::NotSetUp(_) | Field::SameAsOther(_) | Field::Listening { .. }
                        ),
                    "{field:?} says {state:?} and is not registered after {step:?}"
                ),
            }
            if let Some(combo) = wanted {
                prop_assert_eq!(check(combo, None), Ok(()), "{:?} has {:?}", field, combo);
            }
        }
        prop_assert!(listening <= 1);
    }
    Ok(())
}

#[test]
fn the_fields_the_settings_and_macos_never_disagree() {
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 96,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    runner
        .run(&steps(), |steps| {
            let mut cx = TestAppContext::single();
            let outcome = holds_under(&steps, &mut cx);
            cx.quit();
            outcome
        })
        .unwrap_or_else(|failure| panic!("{failure}"));
}
