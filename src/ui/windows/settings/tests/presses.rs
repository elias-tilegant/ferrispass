//! A press is for what somebody saw when they pressed, and what the window
//! says is still so.

use gpui::{
    InputEvent as _, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    Pixels, Point,
};

use super::*;
use crate::app::services::hotkeys;
use crate::ui::ds::motion::{self, Input};
use crate::ui::ds::tokens::TEXT_SIZE_LARGE;
use crate::update::{Trouble, UpdateInfo, UpdateStatus};

/// Where the first answer of the question is on the screen, once the page has
/// scrolled to it.
pub(super) fn first_answer(cx: &mut TestAppContext) -> Point<Pixels> {
    let mut before = None;
    let answers = loop {
        with(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
        let now = see(cx).debug_bounds("fp-question-answers");
        let now = now.expect("a question");
        if before.replace(now) == Some(now) {
            break now;
        }
    };
    point(answers.left() + px(24.), answers.bottom() - px(14.))
}

/// Runs `first` in the view and then clicks at `at`, before the window has
/// been drawn again.
fn click_in_the_same_picture(
    cx: &mut TestAppContext,
    at: Point<Pixels>,
    first: impl FnOnce(&mut SettingsView, &mut Window, &mut Context<SettingsView>),
) {
    let own = handle(cx);
    own.update(cx, |_, window, cx| {
        let view = cx.global::<SettingsWindow>().view.upgrade();
        let view = view.expect("the view");
        view.update(cx, |view, cx| first(view, window, cx));
        let (button, modifiers, click_count) = (MouseButton::Left, Modifiers::default(), 1);
        let down = MouseDownEvent {
            button,
            position: at,
            modifiers,
            click_count,
            first_mouse: false,
        };
        let up = MouseUpEvent {
            button,
            position: at,
            modifiers,
            click_count,
        };
        window.dispatch_event(down.to_platform_input(), cx);
        window.dispatch_event(up.to_platform_input(), cx);
    })
    .expect("the window");
    cx.run_until_parked();
}

/// An answer counts for the vault it was asked about, and only while it is
/// asked.
#[gpui::test]
fn an_answer_is_about_the_vault_that_was_asked_about(cx: &mut TestAppContext) {
    use vault_vm::Act;
    let _keychain = crate::sync::tokens::fake::empty();
    let app = bench(cx);
    for name in ["Home", "Work"] {
        app.unlock(cx, name);
        app.state.update(cx, |state, cx| {
            state.sync_for_test(&path(name), SyncStatus::Idle, cx);
        });
    }
    let all_is_there = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            ["Home", "Work"].map(|name| {
                let listed = state.recents().iter().any(|known| known.path == path(name));
                (listed, state.stored_for(&path(name)).sync)
            })
        })
    };
    assert_eq!(all_is_there(cx), [(true, true); 2]);
    for act in [Act::Remove, Act::Disconnect] {
        for asks_again in [false, true] {
            app.open(cx, vault("Work"));
            press_on(cx, &Stop::Act(act));
            let answer = first_answer(cx);
            click_in_the_same_picture(cx, answer, |view, window, cx| {
                view.go_to(vault("Home"), window, cx);
                if asks_again {
                    view.run(act, &path("Home"), window, cx);
                }
            });
            assert_eq!(all_is_there(cx), [(true, true); 2], "{act:?}, {asks_again}");
            press(cx, "escape");
        }
    }
    // The same click with nothing in between.
    press_on(cx, &Stop::Act(Act::Remove));
    let answer = first_answer(cx);
    click_in_the_same_picture(cx, answer, |_, _, _| {});
    let left = app
        .state
        .read_with(cx, |state, _| state.recents()[0].path.clone());
    assert_eq!(left, path("Work"));
}

/// What GPUI tells the presses apart by belongs to what the button does and
/// to the vault, so a press that began on one never ends on another.
#[gpui::test]
fn a_press_ends_on_what_it_began_on(cx: &mut TestAppContext) {
    let app = bench(cx);
    for name in ["Third", "Home", "Work"] {
        app.unlock(cx, name);
    }
    let key_of = |cx: &mut TestAppContext, name: &str| {
        let said = said(cx);
        let mut nodes = said.iter().filter(|node| node.pressable);
        let node = nodes.find(|node| node.name == name);
        let node = node.unwrap_or_else(|| panic!("{name}: {said:?}"));
        node.key.clone().expect("a control has an id")
    };
    app.open(cx, Place::App(Page::Locking));
    let names = ["Work", "Touch ID for Work"];
    let before = names.map(|name| key_of(cx, name));
    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Third"), cx).expect("it goes");
        state.remove_vault(&path("Home"), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert_eq!(names.map(|name| key_of(cx, name)), before);
}

/// On a small display the form for a new password can be higher than the page.
/// Tab goes to nothing in it that cannot be seen.
#[gpui::test]
fn the_form_comes_along_in_a_small_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    let small = size_for(TEXT_SIZE_STANDARD, Some(size(px(1024.), px(300.))));
    see(cx).simulate_resize(small);
    cx.run_until_parked();
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    // Three fields, each with the eye in it, and two answers.
    let there_and_back = [["tab"; 7], ["shift-tab"; 7]].concat();
    for (at, keys) in there_and_back.into_iter().enumerate() {
        press(cx, keys);
        for _ in 0..2 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            with(cx, |_, window, _| window.refresh());
            cx.run_until_parked();
        }
        assert!(matches!(step(cx), Some(Step::NewPassword(_))));
        let view = with(cx, |view, _, _| view.scroll.bounds());
        let form = see(cx).debug_bounds("fp-unfolds").expect("the form");
        assert!(form.size.height > view.size.height, "no room for all of it");
        let ring = see(cx).debug_bounds("fp-focus-ring");
        let ring = ring.expect("something in the form has the focus");
        assert!(
            ring.top() >= view.top() && ring.bottom() <= view.bottom(),
            "{at}, {keys}: {ring:?} in {view:?}"
        );
    }
}

/// The question before the end stands in the last row of a page that is mostly
/// longer than the window. All of it comes into view, with the ring around the
/// answer that has the keyboard, whether a key or the pointer opened it.
#[gpui::test]
fn a_question_is_seen_whole(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    let remove = vault_vm::Act::Remove;
    for (text_size, points) in [
        (TextSize::Standard, TEXT_SIZE_STANDARD),
        (TextSize::Large, TEXT_SIZE_LARGE),
    ] {
        make_the_text(cx, text_size);
        app.open(cx, vault("Work"));
        let small = size_for(points, Some(size(px(1024.), px(420.))));
        see(cx).simulate_resize(small);
        cx.run_until_parked();
        for with_a_key in [true, false] {
            with(cx, |view, _, _| view.scroll.set_offset(Point::default()));
            if with_a_key {
                press_on(cx, &Stop::Act(remove));
            } else {
                with(cx, |view, window, cx| {
                    motion::note_input(Input::Pointer, cx);
                    view.run(remove, &path("Work"), window, cx);
                });
            }
            first_answer(cx);
            let view = with(cx, |view, _, _| {
                assert!(view.scroll.offset().y < px(0.), "it was below");
                view.scroll.bounds()
            });
            for part in ["fp-question", "fp-focus-ring"] {
                let part = see(cx).debug_bounds(part).expect("the question");
                let is_seen = part.top() >= view.top() && part.bottom() <= view.bottom();
                assert!(is_seen, "{points}, {with_a_key}: {part:?} in {view:?}");
            }
            press(cx, "enter");
            assert_eq!(step(cx), None);
        }
    }
}

/// The form unfolds from its top, and what is wrong with it can be read where
/// the keyboard is, at the end of it.
#[gpui::test]
fn the_form_and_its_errors_are_seen_in_a_small_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    let small = size_for(TEXT_SIZE_STANDARD, Some(size(px(1024.), px(340.))));
    see(cx).simulate_resize(small);
    cx.run_until_parked();
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..2 {
            cx.executor()
                .advance_clock(std::time::Duration::from_secs(1));
            with(cx, |_, window, _| window.refresh());
            cx.run_until_parked();
        }
        with(cx, |view, _, _| view.scroll.bounds())
    };
    press_on(cx, &Stop::Act(vault_vm::Act::ChangePassword));
    let view = settle(cx);
    let form = see(cx).debug_bounds("fp-unfolds").expect("the form");
    assert!(form.size.height > view.size.height, "no room for all of it");
    assert!(form.top() > view.top(), "{form:?} in {view:?}");
    let is_seen = |what: &str, cx: &mut TestAppContext| {
        settle(cx);
        let note = see(cx).debug_bounds("fp-row-note").expect("the error");
        assert!(
            note.top() >= view.top() && note.bottom() <= view.bottom(),
            "{what}: {note:?} in {view:?}"
        );
    };
    // Somebody has looked at the rows above meanwhile.
    let look_up = |cx: &mut TestAppContext| {
        with(cx, |view, _, _| {
            view.scroll.set_offset(point(px(0.), px(0.)));
        });
        settle(cx);
    };
    for text in [PASSWORD, "wide awake gravel"] {
        write(cx, text);
        press(cx, "enter");
    }
    write(cx, "wide awake pebble");
    look_up(cx);
    press(cx, "enter");
    is_seen("at a field", cx);
    look_up(cx);
    with(cx, |view, window, cx| {
        view.is_wrong(None, "Not now.".into(), window, cx);
    });
    is_seen("about all of them", cx);
}

/// Somebody scrolls away from an error and presses Return once more. Nothing
/// about it has changed, and they have to see why nothing happens.
#[gpui::test]
fn the_same_error_is_seen_again(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    let new = Stop::Act(vault_vm::Act::ChangePassword);
    let new_ones: &[&str] = &[PASSWORD, "wide awake gravel", "wide awake pebble"];
    let forms = [
        (vault("Work"), new, new_ones),
        (Place::App(Page::Locking), touch_id_of("Work"), &["not it"]),
    ];
    app.open(cx, None);
    let small = size_for(TEXT_SIZE_STANDARD, Some(size(px(1024.), px(340.))));
    see(cx).simulate_resize(small);
    let is_seen = |cx: &mut TestAppContext| {
        for _ in 0..2 {
            let second = std::time::Duration::from_secs(1);
            cx.executor().advance_clock(second);
            with(cx, |_, window, _| window.refresh());
            cx.run_until_parked();
        }
        let view = with(cx, |view, _, _| view.scroll.bounds());
        let note = see(cx).debug_bounds("fp-row-note").expect("the error");
        note.top() >= view.top() && note.bottom() <= view.bottom()
    };
    for (page, stop, texts) in forms {
        app.open(cx, page.clone());
        press_on(cx, &stop);
        for text in texts {
            write(cx, text);
            press(cx, "enter");
        }
        assert!(is_seen(cx), "{page:?}");
        let ends = with(cx, |view, _, _| [px(0.), -view.scroll.max_offset().y]);
        let is_away = ends.into_iter().any(|end| {
            with(cx, |view, _, _| view.scroll.set_offset(point(px(0.), end)));
            !is_seen(cx)
        });
        assert!(is_away, "{page:?}");
        press(cx, "enter");
        assert!(is_seen(cx), "{page:?}, again");
    }
}

/// A finger goes down on the page of one vault. When it comes up, the next
/// picture has the same button in the same place, on the page of another.
#[gpui::test]
fn a_press_does_not_end_on_another_page(cx: &mut TestAppContext) {
    use vault_vm::Act;
    let app = bench(cx);
    for name in ["Home", "Work"] {
        app.unlock(cx, name);
    }
    for (then, left) in [("Home", 2), ("Work", 1)] {
        app.open(cx, vault("Work"));
        press_on(cx, &Stop::Act(Act::Remove));
        let at = first_answer(cx);
        see(cx).simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        with(cx, |view, window, cx| {
            view.go_to(vault(then), window, cx);
            view.run(Act::Remove, &path(then), window, cx);
        });
        assert_eq!(first_answer(cx), at);
        see(cx).simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            assert_eq!(state.recents().len(), left, "{then}");
        });
    }
}

/// The same for the button of the updates, which says something else once
/// there is an update.
#[gpui::test]
fn the_update_buttons_are_different_ones(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.open(cx, None);
    let mut known: Vec<(Option<gpui::ElementId>, String)> = Vec::new();
    let info = || UpdateInfo {
        notes: "Something new.".into(),
        ..crate::update::fake::info("99.1.0")
    };
    let failed = UpdateStatus::LookFailed {
        trouble: Trouble::NotReached,
        reason: String::new(),
    };
    for status in [
        UpdateStatus::Idle,
        failed,
        UpdateStatus::Available(info()),
        UpdateStatus::ReadyToRestart(info()),
    ] {
        app.state.update(cx, |state, cx| {
            state.set_update_status_for_test(status);
            cx.notify();
        });
        cx.run_until_parked();
        for node in said(cx).iter().filter(|node| node.pressable) {
            let is_new = known.iter().all(|(key, _)| *key != node.key);
            if is_new {
                known.push((node.key.clone(), node.name.clone()));
            }
            let (_, name) = known.iter().find(|(key, _)| *key == node.key).expect("it");
            assert_eq!(*name, node.name);
        }
    }
    assert!(known.iter().any(|(_, name)| name.contains("Restart")));
}

/// The first Escape says why the order is refused. The same press, held, does
/// not throw it away.
#[gpui::test]
fn a_held_escape_leaves_the_refusal_there(cx: &mut TestAppContext) {
    let app = bench(cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_type_enabled = true));
    app.open(cx, Place::App(Page::Quick));
    press_on(cx, &Stop::Order);
    with(cx, |view, window, cx| {
        view.choose_order(OrderChoice::Own, window, cx);
    });
    with(cx, |view, window, cx| {
        view.fields.order.update(cx, |input, cx| {
            input.set_value("{NOPE}", window, cx);
        });
    });
    for held in [false, true, true] {
        see(cx).simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse_with_os("escape", gpui::OperatingSystem::Mac)
                .expect("a key"),
            is_held: held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        assert_eq!(step(cx), Some(Step::Order { own: true }), "held: {held}");
        assert!(with(cx, |view, _, _| view.wrong.is_some()));
    }
    press(cx, "escape");
    assert_eq!(step(cx), None, "the next one leaves without it");
}

/// An order that is changed in another place shows in the field, and leaving
/// it writes no old one over that.
#[gpui::test]
fn an_order_from_elsewhere_stays(cx: &mut TestAppContext) {
    const OWN: &str = "{PASSWORD}{TAB}";
    let app = bench(cx);
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_type_enabled = true));
    app.open(cx, Place::App(Page::Quick));
    let order = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let settings = SettingsStore::handle(cx).read(cx).get();
            settings.auto_type_sequence.clone()
        })
    };
    let standard = order(cx);
    for (elsewhere, own) in [(OWN, true), (standard.as_str(), false)] {
        press_on(cx, &Stop::Order);
        with(cx, |view, window, cx| {
            view.choose_order(OrderChoice::Own, window, cx);
        });
        with(cx, |view, window, cx| {
            view.fields.order.update(cx, |input, cx| {
                input.set_value("{PASSWORD}", window, cx);
            });
        });
        press(cx, "enter");
        assert_eq!(order(cx), "{PASSWORD}");
        assert_eq!(step(cx), Some(Step::Order { own: true }));
        cx.update(|cx| {
            change_in_memory(cx, |settings| {
                settings.auto_type_sequence = elsewhere.into()
            });
        });
        cx.run_until_parked();
        assert_eq!(step(cx), Some(Step::Order { own }));
        let shown = with(cx, |view, _, cx| view.fields.order.read(cx).value());
        assert_eq!(shown, elsewhere);
        press(cx, "escape");
        assert_eq!((order(cx).as_str(), step(cx)), (elsewhere, None));
    }
}

/// Why something was refused goes once it is no longer so, and not before.
#[gpui::test]
fn a_refusal_goes_with_its_reason(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    unsaved::begin(cx, app.main);
    app.open(cx, vault("Work"));
    press_on(cx, &Stop::Act(vault_vm::Act::Remove));
    press(cx, "shift-tab");
    press(cx, "enter");
    let refused = tr!("vault_settings.remove.unsaved");
    assert!(says(cx, &refused));
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(says(cx, &refused), "it is still so");
    unsaved::leave(cx, app.main);
    for window in [app.main, handle(cx)] {
        window
            .update(cx, |_, window, _| window.activate_window())
            .expect("the window");
        cx.run_until_parked();
    }
    assert!(!says(cx, &refused));
}

/// The way to a sync leads to the vault it was asked for. If that one is
/// locked by then, its lock screen is all there is.
#[gpui::test]
fn nothing_is_set_up_for_a_vault_that_is_locked_meanwhile(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    let own = handle(cx);
    own.update(cx, |_, window, cx| {
        let view = cx.global::<SettingsWindow>().view.upgrade();
        view.expect("the view").update(cx, |view, cx| {
            view.run(vault_vm::Act::SetUpSync, &path("Work"), window, cx);
        });
        app.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
    })
    .expect("the window");
    cx.run_until_parked();
    let overlay = app.state.read_with(cx, |state, _| state.overlay().clone());
    assert_eq!(overlay, crate::app::Overlay::None);
}

/// The focus comes back to a control on its own page only.
#[gpui::test]
fn the_focus_goes_to_nothing_on_another_page(cx: &mut TestAppContext) {
    let app = bench(cx);
    let typing = |cx: &mut TestAppContext, on| {
        cx.update(|cx| change_in_memory(cx, |settings| settings.auto_type_enabled = on));
        cx.run_until_parked();
    };
    typing(cx, true);
    app.open(cx, Place::App(Page::Quick));
    with(cx, |view, window, cx| {
        let focus = view.stop(Stop::Order, cx);
        window.focus(&focus, cx);
    });
    typing(cx, false);
    app.open(cx, Place::App(Page::General));
    // As a click beside everything does.
    with(cx, |view, window, cx| window.focus(&view.focus, cx));
    typing(cx, true);
    assert!(!has_focus(cx, &Stop::Order));
    press(cx, "cmd-2");
    assert_eq!(place(cx), Place::App(Page::Locking), "the keys still work");

    // What is on one page is not on the next.
    app.unlock(cx, "Work");
    for (page, is_there) in [(Page::Locking, true), (Page::General, false)] {
        app.open(cx, Place::App(page));
        let finds = with(cx, |view, _, cx| view.is_there(&touch_id_of("Work"), cx));
        assert_eq!(finds, is_there);
    }

    // Two vaults have the same button. The one that waits is not the other.
    let sync_now = Stop::Act(vault_vm::Act::SyncNow);
    let syncs = |cx: &mut TestAppContext, name: &str, status| {
        app.state.update(cx, |state, cx| {
            state.sync_for_test(&path(name), status, cx);
            cx.notify();
        });
        cx.run_until_parked();
    };
    for name in ["Home", "Work"] {
        app.unlock(cx, name);
        syncs(cx, name, SyncStatus::Idle);
    }
    for (then, comes_back) in [("Work", true), ("Home", false)] {
        app.open(cx, vault("Work"));
        with(cx, |view, window, cx| {
            let focus = view.stop(sync_now.clone(), cx);
            window.focus(&focus, cx);
        });
        syncs(cx, "Work", SyncStatus::Syncing);
        assert!(!has_focus(cx, &sync_now), "it is away while it syncs");
        app.open(cx, vault(then));
        with(cx, |view, window, cx| window.focus(&view.focus, cx));
        syncs(cx, "Work", SyncStatus::Idle);
        assert_eq!(has_focus(cx, &sync_now), comes_back, "{then}");
    }
}

/// A button can go while it has the keyboard, as "Check now" does once
/// FerrisPass checks. The keys of the window work on.
#[gpui::test]
fn the_keys_outlive_a_button(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.open(cx, None);
    // Backwards from the sidebar, past what is below the updates.
    let checks = |cx: &mut TestAppContext, status| {
        app.state.update(cx, |state, cx| {
            state.set_update_status_for_test(status);
            cx.notify();
        });
        cx.run_until_parked();
    };
    for stops in 0..12 {
        for _ in 0..stops {
            press(cx, "tab");
        }
        checks(cx, UpdateStatus::Checking);
        press(cx, "cmd-2");
        assert_eq!(place(cx), Place::App(Page::Locking), "after {stops}");
        checks(cx, UpdateStatus::Idle);
        press(cx, "cmd-1");
    }
}

/// A keyboard with a sensor can be pulled out. The rows go then, and what was
/// typed in one of them.
#[gpui::test]
fn a_field_goes_with_its_row(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, Place::App(Page::Locking));
    press_on(cx, &touch_id_of("Work"));
    write(cx, PASSWORD);
    app.keychain.unplug();
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!((typed(cx), step(cx)), (String::new(), None));
    assert!(!app.keys.held());
}

/// A control and the note under it are two things to GPUI and to VoiceOver.
#[gpui::test]
fn a_note_is_not_taken_for_its_control(cx: &mut TestAppContext) {
    let app = bench(cx);
    login_item::fake::change(login_item::LoginItem::NeedsApproval);
    let settings = cx.update(|cx| SettingsStore::handle(cx).read(cx).get().clone());
    crate::autotype::hotkey::fake::refuse(&settings.quick_access_hotkey);
    cx.update(hotkeys::follow_the_settings);
    for page in [Page::General, Page::Quick] {
        app.open(cx, Place::App(page));
        let said = said(cx);
        for node in said.iter().filter(|node| node.key.is_some()) {
            let same = said.iter().filter(|other| other.key == node.key);
            assert_eq!(same.count(), 1, "{node:?}");
        }
    }
}

/// A field that listens for a shortcut takes every key of the window. It
/// stops at a lock, with its own row, and when something else unfolds.
#[gpui::test]
fn nothing_goes_on_listening(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    type Way = fn(&mut TestAppContext);
    let ways: [(&str, Way); 3] = [
        ("a lock", |cx| {
            cx.update(|cx| {
                let reason = crate::app::services::lock::LockReason::Idle;
                crate::app::services::lock::lock_all(reason, cx);
            });
        }),
        ("its row", |cx| {
            cx.update(|cx| crate::ui::vm::settings::quick::switch_typing(false, cx));
        }),
        ("the order", |cx| {
            with(cx, |view, window, cx| view.unfold_order(window, cx));
        }),
    ];
    for (what, go) in ways {
        cx.update(|cx| change_in_memory(cx, |settings| settings.auto_type_enabled = true));
        app.open(cx, Place::App(Page::Quick));
        with(cx, |_, window, cx| {
            shortcuts::listen(Shortcut::AutoType, window, cx);
        });
        assert!(cx.update(|cx| shortcuts::is_listening(cx)), "{what}");
        go(cx);
        cx.run_until_parked();
        assert!(!cx.update(|cx| shortcuts::is_listening(cx)), "{what}");
        app.open(cx, Place::App(Page::General));
    }
}

/// Escape takes a question back wherever the keyboard is on the page.
#[gpui::test]
fn escape_reaches_a_question_from_beside_it(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx, "Work");
    app.open(cx, vault("Work"));
    let remove = Stop::Act(vault_vm::Act::Remove);
    press_on(cx, &remove);
    press(cx, "tab");
    press(cx, "shift-tab");
    press(cx, "shift-tab");
    assert_eq!(step(cx), Some(Step::Remove(path("Work"))));
    press(cx, "escape");
    assert_eq!(step(cx), None);
    assert!(has_focus(cx, &remove) && is_open(cx));
}
