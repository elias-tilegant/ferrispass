//! The page about a version where no vault is open: over the lock screen.

use std::time::Duration;

use gpui::TestAppContext;

use super::*;
use crate::app::actions::OpenWhatsNew;
use crate::app::with_shared_shell;
use crate::app::{SaveStatus, VaultStatus};
use crate::news::{Found, RUNS};
use crate::tr;
use crate::ui::windows::main::tests::{App as Opened, consultant, open, window_says};
use crate::update::{UpdateStatus, fake};

/// The app with everything locked, after an update from 0.9 and the first
/// unlock since.
fn locked(cx: &mut TestAppContext) -> Opened {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.state.update(cx, |state, cx| {
        state.pretend_an_update_from(Found::Nothing { used_before: true });
        cx.notify();
    });
    app.lock(cx);
    app
}

fn is_there(app: &Opened, cx: &mut TestAppContext) -> bool {
    assert_eq!(
        app.at(cx, "fp-news").is_some(),
        matches!(app.overlay(cx), Overlay::News(_)),
        "it is drawn, and nothing else says that it is there"
    );
    app.at(cx, "fp-news").is_some()
}

fn greets(app: &Opened, cx: &mut TestAppContext) -> (bool, bool) {
    app.state.read_with(cx, |state, _| {
        (state.is_greeted(), state.greeting().leads_to_the_page())
    })
}

fn update_is(app: &Opened, cx: &mut TestAppContext, status: UpdateStatus) {
    app.state
        .update(cx, |state, cx| state.pretend_the_update_is(status, cx));
    cx.run_until_parked();
}

fn ask_for(app: &Opened, cx: &mut TestAppContext, version: &str) {
    let about = About::Update(Box::new(fake::info(version)));
    app.state
        .update(cx, |state, cx| state.ask_for_news(about, cx));
    cx.run_until_parked();
}

fn title_has_the_keys(cx: &mut TestAppContext) -> bool {
    let main = cx.update(|cx| crate::app::actions::main_window(cx));
    main.expect("the window")
        .update(cx, |_, window, cx| {
            let title = with_shared_shell(cx, |shell, cx| {
                let (_, pane) = shell.news_alone.as_ref().expect("the page");
                pane.read(cx).title()
            });
            title.expect("the shell").is_focused(window)
        })
        .expect("the window")
}

/// Whoever has read the page over the lock screen has read it.
#[gpui::test]
fn read_over_the_lock_screen_is_read(cx: &mut TestAppContext) {
    let app = locked(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert!(is_there(&app, cx));
    assert_eq!(greets(&app, cx), (false, true));
    app.keys(cx, "escape");
    assert!(!is_there(&app, cx));
    app.unlock(cx, "Work", consultant());
    assert_eq!(greets(&app, cx), (false, false));
}

/// The page about an update takes its place, and it has been read then too.
#[gpui::test]
fn another_page_in_its_place_ends_it(cx: &mut TestAppContext) {
    let app = locked(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(greets(&app, cx), (false, true));
    update_is(&app, cx, UpdateStatus::Available(fake::info("1.0.1")));
    ask_for(&app, cx, "1.0.1");
    assert!(is_there(&app, cx));
    assert_eq!(greets(&app, cx), (false, false));
}

/// An update that was withdrawn has no page. The one that is there stays.
#[gpui::test]
fn what_was_withdrawn_takes_no_page_away(cx: &mut TestAppContext) {
    let app = locked(cx);
    ask_for(&app, cx, "1.0.1");
    assert!(!is_there(&app, cx), "nor does it open one");
    app.dispatch(cx, &OpenWhatsNew);
    ask_for(&app, cx, "1.0.1");
    assert!(is_there(&app, cx));
    assert_eq!(app.overlay(cx), Overlay::News(About::Running));
    assert_eq!(greets(&app, cx), (false, true));
    assert!(title_has_the_keys(cx));
}

/// Nobody sees an answer behind the page, and later nobody knows what it was
/// about. FerrisPass that does not quit also says so there.
#[gpui::test]
fn the_page_makes_room_for_an_answer(cx: &mut TestAppContext) {
    let app = locked(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert!(is_there(&app, cx));
    app.dispatch(cx, &CopyCode);
    assert!(!is_there(&app, cx));
    assert_eq!(window_says(cx), [Some(tr!("typing.unlock_first")), None]);
}

/// Whoever makes the page dark goes on reading. Words come only where nothing
/// can be seen, and what they said before is not there any more afterwards.
#[gpui::test]
fn a_look_that_can_be_seen_leaves_the_page(cx: &mut TestAppContext) {
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = open(cx, consultant());
    for is_locked in [false, true] {
        if is_locked {
            app.lock(cx);
        }
        // macOS is light in a test.
        for (look, is_seen) in [("Light", false), ("Dark", true), ("System", true)] {
            app.dispatch(cx, &OpenWhatsNew);
            assert!(app.at(cx, "fp-news").is_some());
            app.keys(cx, "cmd-shift-d");
            let what = format!("{look}, locked: {is_locked}");
            assert_eq!(app.at(cx, "fp-news").is_some(), is_seen, "{what}");
            let words = (!is_seen).then(|| format!("Appearance: {look}").into());
            assert_eq!(window_says(cx), [words, None], "{what}");
        }
        app.keys(cx, "escape");
        assert_eq!(window_says(cx), [None, None]);
    }
}

/// The lock screen fades over the vault, and the page is there below it: one
/// that was open before the vault, and one somebody asks for meanwhile.
#[gpui::test]
fn the_page_is_there_while_the_lock_screen_fades(cx: &mut TestAppContext) {
    let app = locked(cx);
    let fades = |cx: &mut TestAppContext| {
        let fades = cx.update(|cx| with_shared_shell(cx, |shell, _| shell.lock_screen_fades()));
        fades.expect("the shell")
    };
    app.unlock(cx, "Work", consultant());
    assert!(fades(cx));
    app.dispatch(cx, &OpenWhatsNew);
    assert!(fades(cx));
    assert!(app.at(cx, "fp-news").is_some());

    app.lock(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert!(is_there(&app, cx));
    app.unlock(cx, "Work", consultant());
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.at(cx, "fp-news").is_some());
}

/// The keyboard is on the page, also after the button it was on is gone. A
/// Return that is held down since before installs nothing.
#[gpui::test]
fn the_keyboard_is_on_the_page(cx: &mut TestAppContext) {
    let app = locked(cx);
    update_is(&app, cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.with(cx, |_, window, cx| window.blur(cx));
    ask_for(&app, cx, "1.0.1");
    assert!(title_has_the_keys(cx));
    app.repeat(cx, "enter", 2);
    assert_eq!(fake::installed().len(), 0);

    app.keys(cx, "tab");
    assert!(!title_has_the_keys(cx), "on the button");
    let info = fake::info("1.0.1");
    let progress = 0.2;
    update_is(&app, cx, UpdateStatus::Downloading { info, progress });
    // The button is gone, and its keys belong to the page.
    update_is(&app, cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.wait(cx, Duration::from_secs(1));
    app.down(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
}

/// A lock that waits for a save says so, and nothing covers that.
#[gpui::test]
fn nothing_covers_a_lock_that_waits(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.state.update(cx, |state, cx| state.save_async(cx));
    app.lock(cx);
    app.wait(cx, Duration::from_secs(1));
    app.state.read_with(cx, |state, _| {
        let status = state.vault_status();
        assert!(matches!(status, VaultStatus::LockedPendingSave));
        assert!(matches!(state.save_status(), SaveStatus::Failed(_)));
    });
    app.dispatch(cx, &OpenWhatsNew);
    assert!(!is_there(&app, cx));
}
