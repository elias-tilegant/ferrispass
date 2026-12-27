//! The display as the app opens it, over a main window that is in front or
//! not, or without one.

use std::path::Path;
use std::time::SystemTime;

use gpui::{Entity, Modifiers, MouseButton, MouseUpEvent, TestAppContext, VisualTestContext};

use super::*;
use crate::app::services::activity;
use crate::app::services::lock::{self, LockReason};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::platform::activation;
use crate::ui::ds::components::probe;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::hud::Why;
use crate::ui::windows::panel::tests::{
    entry, is_test_source, open_app, open_app_without_a_window,
};

const REST: Duration = crate::ui::vm::question::QUESTION_RESTS;

fn start(cx: &mut TestAppContext) {
    open_app_without_a_window(cx, &[entry("Zq entry")]);
    floating::fake::take_shown();
    floating::fake::refuse(false);
    activation::fake::came_forward();
}

/// Something is typed now, and this is what became of it.
fn told(cx: &mut TestAppContext, said: Said) -> Run {
    let run = cx.update(|cx| {
        let run = begin(cx);
        say(run, said, cx);
        run
    });
    cx.run_until_parked();
    run
}

fn said(cx: &mut TestAppContext) -> Option<Said> {
    cx.update(|cx| said_for_test(cx))
}

fn window(cx: &mut TestAppContext) -> AnyWindowHandle {
    let window = cx.update(|cx| Some(cx.try_global::<Display>()?.shown.as_ref()?.window));
    window.expect("the display")
}

fn wait(cx: &mut TestAppContext, time: Duration) {
    // In steps, as a clock runs: a task sets its next timer when it wakes up.
    let step = Duration::from_millis(50);
    for _ in 0..time.as_millis() / step.as_millis() {
        cx.executor().advance_clock(step);
        cx.run_until_parked();
    }
}

const LOCKED: Said = Said::Not(Why::Locked);
const NONE_FITS: Said = Said::Not(Why::NoneFits);

/// As far as a test can see it: the window is a panel that is opened without
/// the focus and without being shown, `platform::floating` shows it, and
/// neither it nor FerrisPass comes to the front of anything.
#[gpui::test]
fn it_takes_neither_the_keyboard_nor_the_front(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Zq entry")]);
    floating::fake::take_shown();
    activation::fake::came_forward();
    let options = cx.update(|cx| window_options(cx));
    assert_eq!(options.kind, WindowKind::PopUp);
    assert!(!options.focus, "it would be the key window");
    assert!(!options.show, "a click would make it the key window");
    assert!(options.titlebar.is_none());

    let active = cx.update(|cx| cx.active_window());
    told(cx, NONE_FITS);
    assert_eq!(floating::fake::take_shown().len(), 1);
    assert_ne!(window(cx), app.main);
    assert_eq!(cx.update(|cx| cx.active_window()), active);
    assert!(!activation::fake::came_forward());
    assert!(activation::fake::shown().is_empty());
}

/// A window that would take the keyboard is not left there.
#[gpui::test]
fn without_a_window_that_leaves_the_keyboard_there_is_none(cx: &mut TestAppContext) {
    start(cx);
    floating::fake::refuse(true);
    told(cx, NONE_FITS);
    assert_eq!(said(cx), None);
    assert!(cx.update(|cx| cx.windows()).is_empty());
    // What is counted down to is typed all the same.
    let token = CancellationToken::new();
    let run = cx.update(|cx| count_down(Duration::from_secs(3), token, cx));
    wait(cx, Duration::from_secs(3));
    assert!(cx.update(|cx| cx.windows()).is_empty());
    assert!(cx.update(|cx| is_newest(run, cx)));
    floating::fake::refuse(false);
}

#[gpui::test]
fn there_is_one_at_a_time(cx: &mut TestAppContext) {
    start(cx);
    told(cx, NONE_FITS);
    let first = window(cx);
    told(cx, LOCKED);
    assert_eq!(said(cx), Some(LOCKED));
    assert_ne!(window(cx), first);
    assert_eq!(cx.update(|cx| cx.windows()), [window(cx)]);
    // The same if one run has two things to say.
    cx.update(|cx| {
        let run = begin(cx);
        say(run, LOCKED, cx);
        say(run, NONE_FITS, cx);
    });
    cx.run_until_parked();
    assert_eq!(said(cx), Some(NONE_FITS));
    assert_eq!(cx.update(|cx| cx.windows()), [window(cx)]);
    // The next typing takes it away before there is something to say.
    cx.update(begin);
    assert!(cx.update(|cx| cx.windows()).is_empty());
}

/// AppKit still lists a window that was closed, and could show it once more in
/// the place of the new one: old words that nobody ever takes away.
#[gpui::test]
fn a_closed_display_never_comes_back(cx: &mut TestAppContext) {
    start(cx);
    told(cx, NONE_FITS);
    let old = window(cx);
    let shown = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        let shown = floating::fake::take_shown().into_iter();
        shown.map(|(window, _)| window).collect::<Vec<_>>()
    };
    assert_eq!(shown(cx), [old]);
    // The next typing fails at once.
    told(cx, LOCKED);
    assert_ne!(window(cx), old);
    assert_eq!(shown(cx), [window(cx)]);
    // Two that fail in one turn.
    cx.update(|cx| {
        for said in [NONE_FITS, LOCKED] {
            let run = begin(cx);
            say(run, said, cx);
        }
    });
    assert_eq!(shown(cx), [window(cx)]);
    // One that AppKit did not show keeps no title either.
    floating::fake::refuse(true);
    told(cx, NONE_FITS);
    floating::fake::refuse(false);
    told(cx, LOCKED);
    assert_eq!(shown(cx), [window(cx)]);
}

/// "Search for the entry in Quick Access": whoever does that, by whatever way,
/// has read it. The run is not over by that.
#[gpui::test]
fn quick_access_takes_it_away_when_it_opens(cx: &mut TestAppContext) {
    start(cx);
    for open in [panel::open, panel::toggle] {
        let run = told(cx, NONE_FITS);
        cx.update(open);
        cx.run_until_parked();
        assert!(cx.update(|cx| panel::is_open(cx)));
        assert_eq!(said(cx), None);
        assert!(cx.update(|cx| is_newest(run, cx)));
        // What is said while it is open stays.
        let words = Said::Not(Why::QuickAccessIsOpen);
        told(cx, words.clone());
        assert_eq!(said(cx), Some(words));
        cx.update(panel::close);
        cx.run_until_parked();
    }
}

/// Neither what an older run says late nor its timer touches a newer one.
#[gpui::test]
fn an_older_run_changes_nothing_about_a_newer_one(cx: &mut TestAppContext) {
    start(cx);
    let older = cx.update(begin);
    told(cx, NONE_FITS);
    let newer = window(cx);
    cx.update(|cx| say(older, Said::Typed, cx));
    cx.run_until_parked();
    assert_eq!((said(cx), window(cx)), (Some(NONE_FITS), newer));

    told(cx, Said::Typed);
    wait(cx, HOLD_HUD_SUCCESS - Duration::from_millis(500));
    told(cx, LOCKED);
    wait(cx, HOLD_HUD_SUCCESS * 2);
    assert_eq!(said(cx), Some(LOCKED), "the timer was the older one's");
}

#[gpui::test]
fn a_success_goes_by_itself_and_a_failure_stays(cx: &mut TestAppContext) {
    start(cx);
    told(cx, Said::Typed);
    wait(cx, HOLD_HUD_SUCCESS - Duration::from_millis(50));
    assert_eq!(said(cx), Some(Said::Typed));
    wait(cx, Duration::from_millis(50));
    assert_eq!(said(cx), None);
    assert!(cx.update(|cx| cx.windows()).is_empty());

    told(cx, NONE_FITS);
    cx.executor().advance_clock(Duration::from_secs(3600));
    cx.run_until_parked();
    assert_eq!(said(cx), Some(NONE_FITS));
}

/// What is left to do in another app stays while that can be done. Neither the
/// main window nor the settings take it away: one of them may be in front until
/// the other app has started.
#[gpui::test]
fn a_reminder_stays_while_it_holds(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Zq entry")]);
    let holds = Rc::new(Cell::new(true));
    let remind = |cx: &mut TestAppContext| {
        holds.set(true);
        let still = holds.clone();
        let lasts = Duration::from_secs(30);
        cx.update(|cx| remind(Said::PasswordToPaste, lasts, move |_| still.get(), cx));
        cx.run_until_parked();
        assert_eq!(said(cx), Some(Said::PasswordToPaste));
    };
    remind(cx);
    for front in [Some(app.main), None, Some(app.main)] {
        put_in_front(cx, front);
        assert_eq!(said(cx), Some(Said::PasswordToPaste));
    }
    wait(cx, Duration::from_secs(29));
    assert_eq!(said(cx), Some(Said::PasswordToPaste));
    wait(cx, Duration::from_secs(1) + TICK);
    assert_eq!(said(cx), None, "its time is over");

    type End = fn(&mut TestAppContext, &Cell<bool>);
    let ends: [(&str, End); 4] = [
        ("it holds no more", |cx, holds| {
            holds.set(false);
            wait(cx, TICK);
        }),
        ("a click", |cx, _| {
            cx.update(|cx| press_for_test(Press::Ok, cx))
        }),
        ("a lock", |cx, _| {
            cx.update(|cx| lock::lock_all(LockReason::Menu, cx));
        }),
        ("quick access", |cx, _| cx.update(panel::open)),
    ];
    for (name, end) in ends {
        remind(cx);
        end(cx, &holds);
        cx.run_until_parked();
        assert_eq!(said(cx), None, "{name}");
    }
}

/// The settings come to the front just as it was asked for, before its window
/// is there.
#[gpui::test]
fn a_reminder_comes_although_a_window_came_first(cx: &mut TestAppContext) {
    start(cx);
    cx.update(|cx| {
        let lasts = Duration::from_secs(30);
        remind(Said::PasswordToPaste, lasts, |_| true, cx);
        a_window_came_to_the_front(cx);
    });
    cx.run_until_parked();
    assert_eq!(said(cx), Some(Said::PasswordToPaste));
}

/// ⌘V pastes what was copied last. So it goes with the next copy, also with
/// one of FerrisPass, and once the copy is cleared.
#[gpui::test]
fn what_is_to_paste_is_the_copy_made_for_it(cx: &mut TestAppContext) {
    start(cx);
    let write = |cx: &mut TestAppContext, words: &str| {
        cx.update(|cx| {
            ClipboardService::handle(cx).update(cx, |service, cx| {
                let words = zeroize::Zeroizing::new(words.to_string());
                service.write_secret(words, None, cx).expect("the copy");
            });
        });
    };
    type End = fn(&mut TestAppContext, &dyn Fn(&mut TestAppContext, &str));
    let ends: [(&str, End); 3] = [
        ("another copy", |cx, write| write(cx, "another")),
        ("it is cleared", |cx, _| {
            cx.update(|cx| ClipboardService::handle(cx).update(cx, |it, cx| it.clear_owned(cx)));
        }),
        ("another sign-in", |cx, _| cx.update(nothing_to_paste)),
    ];
    for (name, end) in ends {
        write(cx, "for SAP GUI");
        cx.update(password_to_paste);
        wait(cx, TICK * 2);
        assert_eq!(said(cx), Some(Said::PasswordToPaste), "{name}");
        end(cx, &write);
        wait(cx, TICK);
        assert_eq!(said(cx), None, "{name}");
    }
}

/// Another sign-in takes away a reminder and nothing else.
#[gpui::test]
fn another_sign_in_leaves_a_countdown(cx: &mut TestAppContext) {
    start(cx);
    let token = CancellationToken::new();
    let run = cx.update(|cx| count_down(Duration::from_secs(3), token, cx));
    cx.run_until_parked();
    cx.update(nothing_to_paste);
    assert!(cx.update(|cx| is_newest(run, cx)));
}

/// The next typing takes its place, and its end takes nothing of that away.
#[gpui::test]
fn a_reminder_gives_way_to_the_next_typing(cx: &mut TestAppContext) {
    start(cx);
    let lasts = Duration::from_secs(10);
    cx.update(|cx| remind(Said::PasswordToPaste, lasts, |_| true, cx));
    cx.run_until_parked();
    told(cx, NONE_FITS);
    wait(cx, lasts * 2);
    assert_eq!(said(cx), Some(NONE_FITS));
}

/// A lock takes it away before it returns, and what was typed for the vault
/// that is locked now has nothing more to say.
#[gpui::test]
fn a_lock_takes_it_away_at_once(cx: &mut TestAppContext) {
    start(cx);
    let run = told(cx, NONE_FITS);
    cx.update(|cx| {
        lock::lock_all(LockReason::Menu, cx);
        assert!(cx.windows().is_empty());
        say(run, Said::Typed, cx);
        assert!(cx.windows().is_empty());
    });
    // Also in the moment before AppKit is asked to show it.
    cx.update(|cx| {
        let run = begin(cx);
        say(run, NONE_FITS, cx);
        floating::fake::take_shown();
        lock::lock_all(LockReason::Menu, cx);
    });
    cx.run_until_parked();
    assert!(floating::fake::take_shown().is_empty());
}

/// Presses and lets go the button `part`, `held` after it went down.
fn click(cx: &mut TestAppContext, part: &'static str, held: Duration) {
    nth_click(cx, part, 1, held);
}

/// The same, as the `nth` of several clicks that macOS takes together.
fn nth_click(cx: &mut TestAppContext, part: &'static str, nth: usize, held: Duration) {
    let window = window(cx);
    let mut cx = VisualTestContext::from_window(window, cx);
    let place = cx
        .debug_bounds("fp-hud-buttons")
        .expect("the buttons are drawn");
    let y = place.center().y;
    let x = match part {
        "ok" => place.right() - px(8.),
        _ => place.left() + px(8.),
    };
    let position = gpui::point(x, y);
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: nth,
        first_mouse: false,
    });
    cx.executor().advance_clock(held);
    let up = MouseUpEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: nth,
    };
    cx.simulate_event(up);
    cx.run_until_parked();
}

/// The press has to begin once the words have been there for a moment. One
/// that began earlier was meant for the app below, however late it ends.
#[gpui::test]
fn a_click_means_what_was_on_the_screen(cx: &mut TestAppContext) {
    start(cx);
    told(cx, NONE_FITS);
    cx.executor().advance_clock(REST - Duration::from_millis(1));
    click(cx, "ok", REST * 2);
    assert_eq!(said(cx), Some(NONE_FITS));
    click(cx, "ok", Duration::ZERO);
    assert_eq!(said(cx), None);
}

/// A double click in the app below, and the display comes up under the pointer
/// before its first half. The second half comes late enough for a press of its
/// own, and is none.
#[gpui::test]
fn the_second_half_of_a_double_click_presses_nothing(cx: &mut TestAppContext) {
    start(cx);
    told(cx, NONE_FITS);
    let ms = Duration::from_millis;
    cx.executor().advance_clock(ms(100));
    nth_click(cx, "ok", 1, ms(50));
    cx.executor().advance_clock(ms(170));
    nth_click(cx, "ok", 2, ms(50));
    assert_eq!(said(cx), Some(NONE_FITS));
    click(cx, "ok", Duration::ZERO);
    assert_eq!(said(cx), None);
}

/// Whoever clicks it is there, so it counts for the auto-lock.
#[gpui::test]
fn ok_does_no_more_than_close_it(cx: &mut TestAppContext) {
    start(cx);
    told(cx, NONE_FITS);
    cx.executor().advance_clock(REST);
    let hour = Duration::from_secs(3600);
    activity::reset(SystemTime::now() - hour);
    click(cx, "ok", Duration::ZERO);
    assert!(activity::idle_for(SystemTime::now()) < hour);
    assert!(cx.update(|cx| cx.windows()).is_empty());
    assert!(!activation::fake::came_forward());
}

/// The button opens quick access, and leaves one alone that is open: it never
/// closes it.
#[gpui::test]
fn open_quick_access_opens_it_or_leaves_it_open(cx: &mut TestAppContext) {
    start(cx);
    for open_already in [false, true] {
        cx.update(|cx| {
            panel::close(cx);
            if open_already {
                panel::open(cx);
            }
        });
        cx.run_until_parked();
        let before = cx.update(|cx| panel::for_test(cx).0);
        assert_eq!(before.is_some(), open_already);
        told(cx, LOCKED);
        cx.executor().advance_clock(REST);
        click(cx, "help", Duration::ZERO);
        assert_eq!(said(cx), None);
        let after = cx.update(|cx| panel::for_test(cx).0);
        assert!(after.is_some());
        assert!(!open_already || after == before, "the same panel");
    }
}

/// The way to the permission leads to the settings, which open in front.
#[gpui::test]
fn the_settings_come_to_the_front(cx: &mut TestAppContext) {
    open_app(cx, &[entry("Zq entry")]);
    activation::fake::came_forward();
    told(cx, Said::Not(Why::NotAllowed));
    cx.executor().advance_clock(REST);
    click(cx, "help", Duration::ZERO);
    assert_eq!(said(cx), None);
    assert!(!cx.update(|cx| panel::is_open(cx)));
    assert!(settings::tests::is_open(cx));
    let settings = settings::tests::handle(cx);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(settings));
}

fn view_heard(cx: &App) -> SharedString {
    let shown = cx.global::<Display>().shown.as_ref().expect("the display");
    shown.view.upgrade().expect("it").read(cx).heard.clone()
}

fn put_in_front(cx: &mut TestAppContext, window: Option<AnyWindowHandle>) {
    match window {
        Some(window) => {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
        None => cx.update(|cx| cx.active_window()).map_or((), |window| {
            VisualTestContext::from_window(window, cx).deactivate_window();
        }),
    }
    cx.run_until_parked();
}

/// The seconds count down in one window, and only while another one is in
/// front. What VoiceOver hears stays as it was.
#[gpui::test]
fn a_countdown_is_where_somebody_looks(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Zq entry")]);
    put_in_front(cx, Some(app.main));
    let token = CancellationToken::new();
    cx.update(|cx| count_down(Duration::from_secs(3), token.clone(), cx));
    wait(cx, Duration::from_millis(500));
    assert_eq!(said(cx), None, "the main window says it");
    put_in_front(cx, None);
    wait(cx, TICK);
    assert_eq!(said(cx), Some(Said::Starts(3)));
    let first = window(cx);
    let heard = |cx: &mut TestAppContext| cx.update(|cx| view_heard(cx));
    let words = heard(cx);
    wait(cx, Duration::from_secs(1));
    assert_eq!(said(cx), Some(Said::Starts(2)));
    wait(cx, Duration::from_secs(1));
    assert_eq!(said(cx), Some(Said::Starts(1)));
    assert_eq!((window(cx), heard(cx)), (first, words));
    put_in_front(cx, Some(app.main));
    wait(cx, TICK);
    assert_eq!(said(cx), None, "somebody came back");
    put_in_front(cx, None);
    wait(cx, Duration::from_secs(1));
    assert_eq!(said(cx), None, "the time is up");
}

/// A busy Mac, where it takes longer to make a window than to the next look at
/// the time. The display that is on its way is not called off for the next
/// second: it comes, once.
#[gpui::test]
fn a_countdown_waits_for_a_display_that_comes_late(cx: &mut TestAppContext) {
    start(cx);
    let dispatcher = cx.dispatcher.clone();
    let _slow = cx.update(|cx| {
        cx.observe_new::<HudView>(move |_, _, _| {
            dispatcher.scheduler().clock().advance(TICK + TICK / 2);
            // The next look is due before the window is there.
            while dispatcher.tick(true) {}
        })
    });
    let token = CancellationToken::new();
    cx.update(|cx| count_down(Duration::from_secs(3), token.clone(), cx));
    wait(cx, TICK);
    assert_eq!(said(cx), Some(Said::Starts(3)));
    assert_eq!(floating::fake::take_shown().len(), 1);
    assert_eq!(cx.update(|cx| cx.windows()), [window(cx)]);
    token.cancel();
    wait(cx, TICK);
    assert!(cx.update(|cx| cx.windows()).is_empty());
}

/// Another window that opens first holds the display up. By then the seconds
/// are fewer, or the typing has failed: that is what it says, once.
#[gpui::test]
fn a_display_that_is_held_up_says_the_newest(cx: &mut TestAppContext) {
    start(cx);
    let second = Duration::from_secs(1);
    let hold_up = |cx: &mut TestAppContext, lasts: Duration| {
        cx.update(|cx| {
            in_turn(cx, async move |cx| {
                cx.background_executor().timer(lasts).await;
            });
        });
    };
    let lasts = second * 3;
    hold_up(cx, second + TICK / 2);
    cx.update(|cx| count_down(lasts, CancellationToken::new(), cx));
    wait(cx, second);
    assert_eq!(said(cx), None);
    wait(cx, TICK);
    assert_eq!(said(cx), Some(Said::Starts(2)));
    assert_eq!(cx.update(|cx| view_heard(cx)), Said::Starts(2).whole());
    assert_eq!(floating::fake::take_shown().len(), 1);

    hold_up(cx, second * 4);
    cx.update(|cx| count_down(lasts, CancellationToken::new(), cx));
    wait(cx, lasts);
    assert_eq!(said(cx), None);
    told(cx, NONE_FITS);
    assert_eq!(said(cx), None);
    wait(cx, second);
    assert_eq!(said(cx), Some(NONE_FITS));
    assert_eq!(floating::fake::take_shown().len(), 1);
    assert_eq!(cx.update(|cx| cx.windows()), [window(cx)]);
}

/// The last instant is still a second, and never "in 0 seconds".
#[gpui::test]
fn no_countdown_says_zero(cx: &mut TestAppContext) {
    start(cx);
    let lasts = Duration::from_secs(1) + TICK + Duration::from_nanos(1);
    cx.update(|cx| count_down(lasts, CancellationToken::new(), cx));
    cx.run_until_parked();
    let mut seconds = vec![said(cx)];
    while said(cx).is_some() {
        cx.executor().advance_clock(TICK);
        cx.run_until_parked();
        seconds.push(said(cx));
    }
    seconds.dedup();
    let [two, one] = [2, 1].map(|left| Some(Said::Starts(left)));
    assert_eq!(seconds, [two, one, None]);
}

/// Whoever goes to a window of FerrisPass does what the display asks for, and
/// it would lie over that window until a click. The run is not over by that. A
/// countdown stays beside a window that says nothing about it.
#[gpui::test]
fn it_goes_when_a_window_of_ferrispass_comes_to_the_front(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Zq entry")]);
    let before = cx.update(|cx| cx.windows());
    cx.update(|cx| settings::open(None, cx));
    cx.run_until_parked();
    let after = cx.update(|cx| cx.windows()).into_iter();
    let new = after.filter(|window| !before.contains(window));
    let [settings] = new.collect::<Vec<_>>()[..] else {
        panic!("one window of the settings");
    };
    for front in [app.main, settings] {
        put_in_front(cx, None);
        let run = told(cx, NONE_FITS);
        assert_eq!(said(cx), Some(NONE_FITS));
        put_in_front(cx, Some(front));
        assert_eq!(said(cx), None);
        assert!(cx.update(|cx| is_newest(run, cx)));
    }
    put_in_front(cx, None);
    cx.update(|cx| count_down(Duration::from_secs(3), CancellationToken::new(), cx));
    cx.run_until_parked();
    let first = window(cx);
    put_in_front(cx, Some(settings));
    assert_eq!((said(cx), window(cx)), (Some(Said::Starts(3)), first));
    // At once, and not with the next tick.
    put_in_front(cx, Some(app.main));
    assert_eq!(said(cx), None);
}

/// The display would go on lying over a window that does not follow, and
/// whoever makes a new one learns it here. The two that float themselves are
/// quick access, which takes the display away as it opens, and the display.
#[test]
fn every_window_that_is_opened_follows() {
    let mut files = Vec::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    probe::rust_files(&root.join("src"), &mut files);
    let (mut opened, mut follow) = (Vec::new(), Vec::new());
    for file in files.iter().filter(|file| !is_test_source(file)) {
        let code = probe::code_only(&std::fs::read_to_string(file).expect("read source"));
        let times = |call: &str| vec![file.clone(); code.matches(call).count()];
        if !code.contains("WindowKind::PopUp") {
            opened.extend(times("cx.open_window("));
        }
        follow.extend(times("input::follow("));
    }
    assert!(opened.len() > 3, "{opened:#?}");
    assert_eq!(opened.len(), follow.len(), "{opened:#?} {follow:#?}");
}

/// ⇧⌘T by mistake can be stopped. Nothing of that run is typed, the next one
/// can be, and the app in front stays there. The button is where it was with
/// each second.
#[gpui::test]
fn cancel_calls_off_what_was_to_be_typed(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Zq entry")]);
    put_in_front(cx, None);
    activation::fake::came_forward();
    let token = app
        .state
        .read_with(cx, |state, _| state.auto_type_cancellation());
    let run = cx.update(|cx| count_down(Duration::from_secs(3), token.clone(), cx));
    wait(cx, TICK);
    let button = |cx: &mut TestAppContext| {
        let window = window(cx);
        let cx = &mut VisualTestContext::from_window(window, cx);
        cx.debug_bounds("fp-hud-buttons").expect("the button")
    };
    let first = button(cx);
    wait(cx, Duration::from_millis(2500));
    assert_eq!(said(cx), Some(Said::Starts(1)));
    assert_eq!(button(cx), first, "the button moved");

    click(cx, "cancel", Duration::ZERO);
    assert!(!cx.update(|cx| is_newest(run, cx)), "it would be typed");
    // The token is for all typing until the next lock.
    assert!(!token.is_cancelled(), "nothing is ever typed again");
    assert_eq!(cx.update(|cx| cx.windows()), [app.main]);
    assert_eq!(cx.update(|cx| cx.active_window()), None);
    assert!(!activation::fake::came_forward());
}

/// Once the typing has begun, all of it is typed, and its end is said.
#[gpui::test]
fn a_cancel_that_comes_too_late_stops_nothing(cx: &mut TestAppContext) {
    start(cx);
    let token = CancellationToken::new();
    let counted = cx.update(|cx| count_down(Duration::from_secs(3), token.clone(), cx));
    wait(cx, Duration::from_secs(3));
    assert_eq!(said(cx), None);
    cx.update(|cx| {
        assert!(is_newest(counted, cx), "it is typed now");
        let typing = begin(cx);
        carry_out(counted, Press::Cancel, cx);
        assert!(is_newest(typing, cx) && !token.is_cancelled());
        say(typing, Said::Typed, cx);
    });
    cx.run_until_parked();
    assert_eq!(said(cx), Some(Said::Typed));
}

/// A lock, or quick access that opens, calls off what was to be typed.
#[gpui::test]
fn a_countdown_ends_with_what_it_counts_to(cx: &mut TestAppContext) {
    start(cx);
    let token = CancellationToken::new();
    cx.update(|cx| count_down(Duration::from_secs(3), token.clone(), cx));
    wait(cx, TICK);
    assert_eq!(said(cx), Some(Said::Starts(3)));
    token.cancel();
    wait(cx, TICK);
    assert_eq!(said(cx), None);

    // One that is over does not take away what came after it.
    let token = CancellationToken::new();
    cx.update(|cx| count_down(Duration::from_secs(3), token.clone(), cx));
    wait(cx, TICK);
    told(cx, NONE_FITS);
    token.cancel();
    wait(cx, Duration::from_secs(4));
    assert_eq!(said(cx), Some(NONE_FITS));
}

fn natural(cx: &mut TestAppContext, view: &Entity<HudView>) -> Size<Pixels> {
    view.read_with(cx, |view, _| view.takes.get())
}

/// The window is made as large as what it says takes, at both text sizes, and
/// what it says fits into it afterwards.
#[gpui::test]
fn it_is_as_large_as_what_it_says(cx: &mut TestAppContext) {
    start(cx);
    for text_size in [TextSize::Standard, TextSize::Large] {
        cx.update(|cx| {
            ds::apply(
                cx,
                Appearance {
                    choice: ThemeChoice::Light,
                    prefs: A11yPrefs::default(),
                    text_size: ds::text_size_points(text_size),
                },
            );
        });
        for words in [Said::Typed, NONE_FITS, Said::Not(Why::NotUsedInABrowser)] {
            told(cx, words.clone());
            let shown = floating::fake::take_shown();
            let [(_, size)] = shown[..] else {
                panic!("it was shown {} times", shown.len());
            };
            let view = cx.update(|cx| {
                let shown = cx.global::<Display>().shown.as_ref().expect("the display");
                shown.view.upgrade().expect("its view")
            });
            let takes = natural(cx, &view);
            assert!(takes.width > px(100.) && takes.height > px(30.));
            assert_eq!(size.width, f64::from(f32::from(takes.width).ceil()));
            assert_eq!(size.height, f64::from(f32::from(takes.height).ceil()));

            let handle = window(cx);
            let room = gpui::size(px(size.width as f32), px(size.height as f32));
            VisualTestContext::from_window(handle, cx).simulate_resize(room);
            cx.run_until_parked();
            assert_eq!(natural(cx, &view), takes, "{words:?}");
        }
    }
}
