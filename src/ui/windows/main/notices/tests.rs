//! The slip in the window it belongs to: under the sheet, over an empty vault
//! and on the lock screen.

use std::path::PathBuf;

use gpui::{Modifiers, MouseUpEvent, Point, TestAppContext, accesskit};

use super::*;
use crate::app::actions;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::services::settings::{SettingsEvent, SettingsStore, keep_in_memory};
use crate::platform::finder::shown;
use crate::ui::ds::components::main_window::heard::{self, Heard};
use crate::ui::windows::main::tests::{App, consultant, new, open, open_locked, vault};

const COPY: &str = "/nowhere/Vaults/Copy.kdbx";
const ANSWER: &str = "That is no vault.";

/// Nothing else could: there is no list, and so no head of one.
#[gpui::test]
fn it_answers_in_a_vault_without_an_entry(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    answer(&app, cx);
    assert_eq!(says(&app, cx).as_deref(), Some(ANSWER));

    let mut cx = cx.new_app();
    let cx = &mut cx;
    let app = open(cx, consultant());
    answer(&app, cx);
    assert_eq!(says(&app, cx), None, "the head of the list says it");
}

/// What has waited is there again once the answer is over, and is not new.
#[gpui::test]
fn an_answer_lies_before_what_waits(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    leave(&app, cx, "one", About::Nothing);
    leave(&app, cx, "two", About::Nothing);
    assert!(counts(&app, cx, 1));
    type Ends = fn(&App, &mut TestAppContext);
    let ways: [(&str, Ends); 3] = [
        ("the cross", press_the_cross),
        ("Escape", |app, cx| {
            tab_to_the_slip(app, cx);
            look(app, cx);
            app.keys(cx, "escape");
        }),
        ("the next press", |app, cx| {
            app.with(cx, |view, window, cx| view.acted(window, cx));
        }),
    ];
    for (what, ends) in ways {
        answer(&app, cx);
        answer(&app, cx);
        assert_eq!(says(&app, cx).as_deref(), Some(ANSWER), "{what}");
        assert!(read_out(&app, cx, ANSWER), "{what}");
        assert!((1..4).all(|waiting| !counts(&app, cx, waiting)), "{what}");
        ends(&app, cx);
        assert_eq!(says(&app, cx).as_deref(), Some("one"), "{what}");
        assert!(counts(&app, cx, 1) && !read_out(&app, cx, "one"), "{what}");
    }
}

/// Nobody has heard of it yet.
#[gpui::test]
fn what_came_behind_an_answer_is_read_out_after_it(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    // Both between two frames.
    app.view.update(cx, |view, cx| {
        view.state.update(cx, |state, cx| {
            state.leave_notice("unseen", About::Nothing);
            cx.notify();
        });
        view.say(ANSWER, cx);
    });
    cx.run_until_parked();
    assert_eq!(says(&app, cx).as_deref(), Some(ANSWER));
    press_the_cross(&app, cx);
    assert!(read_out(&app, cx, "unseen"));
    press_the_cross(&app, cx);

    for text in ["one", "two"] {
        answer(&app, cx);
        leave(&app, cx, text, About::Nothing);
        assert_eq!(says(&app, cx).as_deref(), Some(ANSWER));
        match text {
            "one" => press_the_cross(&app, cx),
            _ => app.lock(cx),
        }
        assert!(read_out(&app, cx, text), "{text}");
        press_the_cross(&app, cx);
    }
}

/// VoiceOver reads a text that is new, and one with the same words only if it
/// is another one to GPUI.
#[gpui::test]
fn the_same_answer_is_read_out_again(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    let text = |cx: &mut TestAppContext| {
        answer(&app, cx);
        let heard = heard(&app, cx);
        let text = heard.into_iter().find(|node| node.value == ANSWER);
        text.expect("the slip says it")
    };
    let (first, second) = (text(cx), text(cx));
    assert_eq!(second.live, Some(accesskit::Live::Polite));
    assert_ne!(first.key, second.key);
}

/// It is about what somebody did in this vault, and can name something in it.
#[gpui::test]
fn an_answer_goes_with_its_vault(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    type Goes = fn(&App, &mut TestAppContext);
    let ways: [(&str, Goes); 3] = [
        ("a lock", |app, cx| app.lock(cx)),
        ("another vault", |app, cx| {
            app.unlock(cx, "Home", vault(|_| {}))
        }),
        ("the first entry", |app, cx| {
            app.the_sync_does(cx, |database| {
                new("Mailbox").add(&mut database.root_mut());
            });
        }),
    ];
    for (what, goes) in ways {
        answer(&app, cx);
        assert_eq!(says(&app, cx).as_deref(), Some(ANSWER), "{what}");
        // The window can draw the lock screen before the view hears of it.
        app.with(cx, |view, _, cx| {
            let notices = view.host.notices.read(cx);
            assert!(notices.first(LiesOn::Paper, cx).is_none(), "{what}");
        });
        goes(&app, cx);
        let is_there = |cx: &mut TestAppContext| {
            let said = heard(&app, cx);
            said.iter()
                .flat_map(Heard::texts)
                .any(|text| text == ANSWER)
        };
        assert!(!is_there(cx), "{what}");
        app.unlock(cx, what, vault(|_| {}));
        assert!(!is_there(cx), "{what}, and not afterwards");
    }
}

/// One press can end an answer and give the next, with no frame in between.
#[gpui::test]
fn what_was_read_stays_read(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    leave(&app, cx, "one", About::Nothing);
    assert!(read_out(&app, cx, "one"));
    answer(&app, cx);
    app.with(cx, |view, window, cx| {
        view.acted(window, cx);
        view.say(ANSWER, cx);
    });
    assert_eq!(says(&app, cx).as_deref(), Some(ANSWER));
    press_the_cross(&app, cx);
    assert_eq!(says(&app, cx).as_deref(), Some("one"));
    assert!(!read_out(&app, cx, "one"));
}

/// It can name something in the vault.
#[gpui::test]
fn nothing_keeps_the_words_of_an_answer(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    let is_kept = |cx: &mut TestAppContext| {
        app.with(cx, |view, _, cx| {
            let notices = view.host.notices.read(cx);
            notices.answer.is_some() || notices.drawn.what().is_some()
        })
    };
    type Ends = fn(&App, &mut TestAppContext);
    let ways: [(&str, Ends); 3] = [
        ("the cross", press_the_cross),
        ("the next press", |app, cx| {
            app.with(cx, |view, window, cx| view.acted(window, cx));
        }),
        ("a lock", |app, cx| app.lock(cx)),
    ];
    for (what, ends) in ways {
        answer(&app, cx);
        assert!(is_kept(cx), "{what}");
        ends(&app, cx);
        assert!(!is_kept(cx), "{what}");
    }
}

/// The keyboard was on the slip, and there is none any more.
#[gpui::test]
fn the_keyboard_has_a_place_after_an_answer(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    answer(&app, cx);
    tab_to_the_slip(&app, cx);
    look(&app, cx);
    app.keys(cx, "escape");
    assert_eq!(says(&app, cx), None);
    let on_the_button = |view: &mut MainView, window: &mut Window, _: &mut Context<_>| {
        view.start_focus.is_focused(window)
    };
    assert!(app.with(cx, on_the_button));
}

/// What waited comes up in the same place.
#[gpui::test]
fn a_press_on_an_answer_is_for_nothing_else(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    leave(&app, cx, "one", About::Nothing);
    look(&app, cx);

    // It was on its way when the answer went.
    answer(&app, cx);
    look(&app, cx);
    app.with(cx, |view, window, cx| {
        let now = cx.background_executor().now();
        let is_meant = |view: &MainView, cx: &gpui::App| {
            let notices = view.host.notices.read(cx);
            notices.is_meant(LiesOn::Ground, now, cx)
        };
        assert!(is_meant(view, cx));
        view.acted(window, cx);
        assert!(!is_meant(view, cx));
    });
    assert_eq!(says(&app, cx).as_deref(), Some("one"));

    // And the second half of a double click.
    answer(&app, cx);
    press_the_cross(&app, cx);
    look(&app, cx);
    let cross = the_cross(&app, cx);
    click_once_more(&app, cx, cross);
    assert_eq!(says(&app, cx).as_deref(), Some("one"));
}

/// The window says it as an answer to something somebody has just done.
fn answer(app: &App, cx: &mut TestAppContext) {
    app.view.update(cx, |view, cx| view.say(ANSWER, cx));
    cx.run_until_parked();
}

fn leave(app: &App, cx: &mut TestAppContext, text: &'static str, about: About) {
    app.state.update(cx, |state, cx| {
        state.leave_notice(text, about);
        cx.notify();
    });
    cx.run_until_parked();
}

fn heard(app: &App, cx: &mut TestAppContext) -> Vec<Heard> {
    heard::again(&mut app.see(cx))
}

/// The text on the slip, if there is one.
fn says(app: &App, cx: &mut TestAppContext) -> Option<String> {
    app.at(cx, "fp-slip")?;
    let first = app.with(cx, |view, _, cx| {
        let on = match view.session {
            Some(_) => LiesOn::Ground,
            None => LiesOn::Paper,
        };
        let first = view.host.notices.read(cx).first(on, cx);
        first.map(|(notice, _)| notice.text.to_string())
    });
    let first = first.expect("a slip has something to say");
    let heard = heard(app, cx);
    assert!(heard.iter().any(|node| node.value == first), "it says it");
    Some(first)
}

fn read_out(app: &App, cx: &mut TestAppContext, text: &str) -> bool {
    let heard = heard(app, cx);
    let aloud = heard::read_out(&heard);
    aloud.contains(&(text, accesskit::Live::Polite))
}

/// As long as somebody needs to see what is there.
fn look(app: &App, cx: &mut TestAppContext) {
    app.wait(cx, QUESTION_RESTS);
}

#[track_caller]
fn the_cross(app: &App, cx: &mut TestAppContext) -> Point<Pixels> {
    let slip = app.at(cx, "fp-slip").expect("the slip");
    slip.top_right() + gpui::point(px(-24.), px(24.))
}

fn press_the_cross(app: &App, cx: &mut TestAppContext) {
    look(app, cx);
    let cross = the_cross(app, cx);
    app.click(cx, cross);
}

fn press_the_verb(app: &App, cx: &mut TestAppContext) {
    look(app, cx);
    app.click_on(cx, "fp-quiet-verb");
}

/// The second half of a double click.
fn click_once_more(app: &App, cx: &mut TestAppContext, position: Point<Pixels>) {
    let mut window = app.see(cx);
    window.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    window.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
    cx.run_until_parked();
}

fn still_listed() -> About {
    About::StillListed {
        vault: "/nowhere/Vaults/Summer.kdbx".into(),
        file: None,
    }
}

/// Puts the keyboard on its first button with Tab, as somebody does.
#[track_caller]
fn tab_to_the_slip(app: &App, cx: &mut TestAppContext) {
    for _ in 0..80 {
        if on_the_slip(app, cx) {
            return;
        }
        app.keys(cx, "tab");
    }
    panic!("Tab never comes to the slip");
}

fn on_the_slip(app: &App, cx: &mut TestAppContext) -> bool {
    app.with(cx, |view, window, cx| {
        view.host.notices.read(cx).has_the_keyboard(window, cx)
    })
}

/// It takes its room from the sheet and has its edges, and it takes neither
/// the keyboard nor the entry somebody reads.
#[gpui::test]
fn it_lies_under_the_sheet(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let entry = app.pick(cx, "NHP 100");
    let of = |cx: &mut TestAppContext, name| app.at(cx, name).expect(name);
    let before = of(cx, "fp-sheet");
    leave(&app, cx, "one", About::Nothing);
    let (sheet, slip) = (of(cx, "fp-sheet"), of(cx, "fp-slip"));
    assert_eq!((slip.left(), slip.right()), (sheet.left(), sheet.right()));
    assert_eq!(slip.top() - sheet.bottom(), px(GROUND_MARGIN));
    assert_eq!(slip.bottom(), before.bottom());
    assert_eq!(app.shown(cx), Some(entry));
    assert!(app.keyboard_is_on_something(cx) && !on_the_slip(&app, cx));
    app.click_on(cx, "fp-sheet-entry");
    assert!(says(&app, cx).is_some(), "a click elsewhere closes nothing");
}

/// VoiceOver says one as it comes, and not again on another screen, back on the
/// first one or while the window is drawn anew.
#[gpui::test]
fn it_is_read_out_where_it_came(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    leave(&app, cx, "one", About::Nothing);
    leave(&app, cx, "two", About::Nothing);
    assert!(read_out(&app, cx, "one") && !read_out(&app, cx, "two"));
    type Goes = fn(&App, &mut TestAppContext);
    let ways: [(&str, Goes); 3] = [
        ("a lock", |app, cx| app.lock(cx)),
        ("the vault again", |app, cx| {
            app.unlock(cx, "Home", consultant());
            app.lock_screen_is_gone(cx);
        }),
        ("another lock", |app, cx| app.lock(cx)),
    ];
    for (what, goes) in ways {
        goes(&app, cx);
        assert_eq!(says(&app, cx).as_deref(), Some("one"), "{what}");
        assert!(!read_out(&app, cx, "one"), "{what}");
    }
    press_the_cross(&app, cx);
    assert!(read_out(&app, cx, "two"), "it comes up here");
}

/// The window hears of it, and the lock screen is there before the next frame:
/// nobody has heard it yet.
#[gpui::test]
fn what_no_frame_has_shown_is_read_out_after_a_lock(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    cx.update(|cx| {
        app.state.update(cx, |state, _| {
            state.leave_notice("one", About::Nothing);
        });
        let notices = app.view.read(cx).host.notices.clone();
        let hears = app.window.update(cx, |_, window, cx| {
            notices.update(cx, |notices, cx| notices.follow(LiesOn::Ground, window, cx));
        });
        hears.expect("the window");
        lock_all(LockReason::Menu, cx);
    });
    cx.run_until_parked();
    assert!(read_out(&app, cx, "one"));
}

/// It is the only word somebody gets of a copy, a disconnect or a lock that has
/// ended, so it stays until they close it, also while another window is in
/// front.
#[gpui::test]
fn it_stays_until_somebody_closes_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    leave(&app, cx, "The new copy is still there.", About::Nothing);
    app.wait(cx, std::time::Duration::from_secs(600));
    assert_eq!(
        says(&app, cx).as_deref(),
        Some("The new copy is still there.")
    );
}

/// Other words are another thing to read, on whichever screen they come. The
/// second half of a double click does not mean them, nor what moved with them.
#[gpui::test]
fn other_words_are_another_notice(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    leave(&app, cx, "one", still_listed());
    look(&app, cx);
    let entry = app.at(cx, "fp-sheet-entry").expect("the page").center();
    let row = app.at(cx, "fp-entry-row").expect("a row").center();
    app.click(cx, entry);
    let shown = app.shown(cx);
    leave(&app, cx, "now two", still_listed());
    click_once_more(&app, cx, row);
    assert_eq!(app.shown(cx), shown);
    app.click(cx, row);
    assert_ne!(app.shown(cx), shown, "the test needs another row");

    app.lock(cx);
    assert!(!read_out(&app, cx, "now two"));
    leave(&app, cx, "and three", still_listed());
    assert!(read_out(&app, cx, "and three"));
}

/// Each verb goes with what it was for. The keyboard does not stay on it, and
/// it does not get onto the one that comes in its place.
#[gpui::test]
fn the_keyboard_on_a_verb_that_goes_is_on_the_cross(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let is_on = |cx: &mut TestAppContext, which: fn(&Notices) -> &FocusHandle| {
        app.with(cx, |view, window, cx| {
            which(view.host.notices.read(cx)).is_focused(window)
        })
    };
    let copy = || About::File(COPY.into());
    for (first, next) in [
        (copy(), About::Nothing),
        (copy(), still_listed()),
        (still_listed(), copy()),
    ] {
        leave(&app, cx, "one", first);
        leave(&app, cx, "two", next);
        tab_to_the_slip(&app, cx);
        assert!(!is_on(cx, |it| &it.cross), "the verb comes first");
        look(&app, cx);
        app.keys(cx, "escape");
        assert_eq!(says(&app, cx).as_deref(), Some("two"));
        assert!(is_on(cx, |it| &it.cross));
        look(&app, cx);
        app.keys(cx, "escape");
        assert_eq!(says(&app, cx), None);
    }

    // One that is there for the next one as well keeps it.
    leave(&app, cx, "one", copy());
    leave(&app, cx, "two", About::File("/nowhere/Other.kdbx".into()));
    tab_to_the_slip(&app, cx);
    look(&app, cx);
    app.keys(cx, "escape");
    assert!(is_on(cx, |it| &it.shows));
}

/// Its settings lead on from there. With the file that is in the way it can be
/// shown.
#[gpui::test]
fn a_vault_that_is_still_connected_has_only_its_file(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let names = |cx: &mut TestAppContext| {
        let heard = heard(&app, cx);
        let has = |name: gpui::SharedString| heard.iter().any(|node| node.name == *name);
        (
            has(tr!("vault_settings.file.show")),
            has(tr!("vault_settings.remove.again")),
        )
    };
    let connected = |file: Option<&str>| About::StillConnected {
        vault: "/nowhere/Vaults/Summer.kdbx".into(),
        file: file.map(|file| InTheWay {
            file: file.into(),
            without: "one".into(),
        }),
    };
    leave(&app, cx, "one", connected(None));
    assert_eq!(names(cx), (false, false));
    leave(&app, cx, "one, and a file", connected(Some(COPY)));
    assert_eq!(names(cx), (true, false));
    shown::there_is(&[COPY]);
    press_the_verb(&app, cx);
    assert_eq!(shown::take(), [Path::new(COPY)]);
}

/// Escape belongs to what the keyboard is on. Closing the last slip gives the
/// keyboard back.
#[gpui::test]
fn escape_closes_it_only_from_the_slip(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    leave(&app, cx, "one", About::Nothing);
    leave(&app, cx, "two", About::Nothing);
    app.keys(cx, "cmd-f n h escape escape");
    assert_eq!(says(&app, cx).as_deref(), Some("one"));
    tab_to_the_slip(&app, cx);
    look(&app, cx);
    app.keys(cx, "escape");
    assert_eq!(says(&app, cx).as_deref(), Some("two"));
    assert!(on_the_slip(&app, cx), "for the next one");
    look(&app, cx);
    app.keys(cx, "escape");
    assert_eq!(says(&app, cx), None);
    assert!(app.keyboard_is_on_something(cx));
    let shown = app.shown(cx);
    app.keys(cx, "down");
    assert_ne!(app.shown(cx), shown, "the list has the keyboard");
}

/// It comes under a hand that is about to press something else. Only what
/// began after somebody could see it is meant for it.
#[gpui::test]
fn a_press_that_was_on_its_way_does_nothing_to_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    leave(&app, cx, "a copy", About::File(COPY.into()));
    shown::there_is(&[COPY]);
    let almost = QUESTION_RESTS - std::time::Duration::from_millis(1);
    app.wait(cx, almost);
    app.click_on(cx, "fp-quiet-verb");
    let cross = the_cross(&app, cx);
    app.click(cx, cross);
    tab_to_the_slip(&app, cx);
    app.keys(cx, "escape enter space");
    assert!(shown::take().is_empty());
    assert_eq!(says(&app, cx).as_deref(), Some("a copy"));

    // Another sentence about the same matter is another one to read.
    look(&app, cx);
    leave(&app, cx, "now this", About::File(COPY.into()));
    app.click(cx, cross);
    assert_eq!(says(&app, cx).as_deref(), Some("now this"));
    press_the_cross(&app, cx);
    assert_eq!(says(&app, cx), None);
}

/// The screen of a lock that waits for a save has no slip. Once that is over it
/// has just come, however old the notice is.
#[gpui::test]
fn a_slip_that_comes_back_is_to_be_seen_anew(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    leave(&app, cx, "one", About::Nothing);
    look(&app, cx);
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    look(&app, cx);
    assert!(app.at(cx, "fp-slip").is_none());
    (app.state).update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
    cx.run_until_parked();
    let cross = the_cross(&app, cx);
    app.click(cx, cross);
    assert_eq!(says(&app, cx).as_deref(), Some("one"));
    press_the_cross(&app, cx);
    assert_ne!(says(&app, cx).as_deref(), Some("one"));
}

/// The next one lies in the same place, and nobody has read it yet. After the
/// last one the sheet lies there, and the click is not for that either.
#[gpui::test]
fn a_double_click_closes_one(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let entry = app.pick(cx, "NHP 100");
    let other = app.at(cx, "fp-entry-row").map(|row| row.center());
    leave(&app, cx, "one", About::Nothing);
    leave(&app, cx, "two", About::Nothing);
    press_the_cross(&app, cx);
    let cross = the_cross(&app, cx);
    look(&app, cx);
    click_once_more(&app, cx, cross);
    assert_eq!(says(&app, cx).as_deref(), Some("two"));

    press_the_cross(&app, cx);
    assert_eq!(says(&app, cx), None);
    let row = other.expect("a row");
    click_once_more(&app, cx, row);
    assert_eq!(app.shown(cx), Some(entry.clone()));
    app.click(cx, row);
    assert_ne!(app.shown(cx), Some(entry), "a click of its own counts");
}

/// macOS sends a key that is held again and again.
#[gpui::test]
fn a_held_escape_closes_one(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    leave(&app, cx, "one", About::Nothing);
    leave(&app, cx, "two", About::Nothing);
    tab_to_the_slip(&app, cx);
    look(&app, cx);
    app.down(cx, "escape");
    app.repeat(cx, "escape", 9);
    assert_eq!(says(&app, cx).as_deref(), Some("two"));
}

/// The path is the button's and stands in no sentence.
#[gpui::test]
fn a_copy_that_stays_is_shown_in_finder(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    leave(&app, cx, "a copy", About::File(COPY.into()));
    shown::there_is(&[COPY]);
    press_the_verb(&app, cx);
    assert_eq!(shown::take(), [Path::new(COPY)]);
    assert!(says(&app, cx).is_some(), "until somebody closes it");
    let said = heard(&app, cx);
    let texts = || said.iter().flat_map(Heard::texts);
    assert!(texts().all(|text| !text.contains("nowhere")));

    // The disk with it is not there. That is no reason to forget it.
    shown::there_is(&[]);
    press_the_verb(&app, cx);
    assert!(shown::take().is_empty());
    assert!(says(&app, cx).is_some());
    let why = tr!("start.existing.not_reached");
    let said = heard(&app, cx);
    assert!(said.iter().any(|node| node.value == why));
}

/// How many wait behind this one stands beside the sentence, and it gets less
/// with each that is closed.
#[gpui::test]
fn it_says_how_many_more_wait(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    for text in ["one", "two", "three"] {
        leave(&app, cx, text, About::Nothing);
    }
    for more in [2, 1] {
        assert!(counts(&app, cx, more), "{more}");
        press_the_cross(&app, cx);
        assert!(!counts(&app, cx, more), "{more}");
    }
}

fn counts(app: &App, cx: &mut TestAppContext, more: usize) -> bool {
    let count = tp!("notice.more", more);
    let said = heard(app, cx);
    said.iter().flat_map(Heard::texts).any(|it| it == &*count)
}

/// A removal that does not even begin says why, on the same slip.
#[gpui::test]
fn a_vault_that_cannot_be_removed_now_says_why(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let vault = app
        .state
        .read_with(cx, |state, _| state.current_vault_path());
    let vault = vault.expect("the open vault");
    let still = About::StillListed {
        vault: vault.clone(),
        file: None,
    };
    app.pick(cx, "NHP 100");
    app.keys(cx, "cmd-e x");
    leave(&app, cx, "still there", still.clone());
    press_the_verb(&app, cx);
    cx.run_until_parked();
    let now = says(&app, cx).expect("a slip");
    assert_ne!(now, "still there");
    app.state.read_with(cx, |state, _| {
        let (notice, waiting) = state.notice().expect("a notice");
        assert_eq!((&notice.about, waiting), (&still, 1));
    });

    // Whoever presses once more hears it once more: VoiceOver reads a text that
    // is new, and one with the same words only if it is another one to GPUI.
    let text = |cx: &mut TestAppContext| {
        let heard = heard(&app, cx);
        let text = heard.into_iter().find(|node| node.value == now);
        text.expect("the slip says it")
    };
    let before = text(cx);
    press_the_verb(&app, cx);
    let after = text(cx);
    assert_eq!(after.live, Some(accesskit::Live::Polite));
    assert_ne!(before.key, after.key);
}

/// The button does what the settings do, and the slip goes with its reason.
#[gpui::test]
fn a_vault_that_is_still_listed_is_removed_again(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let vault = PathBuf::from("/nowhere/Vaults/Summer.kdbx");
    let still = About::StillListed {
        vault: vault.clone(),
        file: None,
    };
    app.state
        .update(cx, |state, _| state.remember_for_test(&vault));
    leave(&app, cx, "still there", still);
    app.click_on(cx, "fp-quiet-verb");
    assert_eq!(says(&app, cx).as_deref(), Some("still there"));
    press_the_verb(&app, cx);
    cx.run_until_parked();
    assert_eq!(says(&app, cx), None);
    let listed = app.state.read_with(cx, |state, _| {
        state.recents().iter().any(|it| it.path == vault)
    });
    assert!(!listed);
}

/// Over a vault without entries Ferris makes room and is never cut.
#[gpui::test]
fn ferris_is_there_whole_or_not_at_all(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    let ferris = |cx: &mut TestAppContext| app.at(cx, "fp-ferris");
    assert!(ferris(cx).is_some());
    let long = "A sentence that goes on for quite a while and needs its lines. ".repeat(3);
    app.state.update(cx, |state, cx| {
        state.leave_pending_notice(long);
        cx.notify();
    });
    cx.run_until_parked();
    let (mut with, mut without) = (0, 0);
    for height in (300..760).step_by(20) {
        app.see(cx)
            .simulate_resize(gpui::size(px(900.), px(height as f32)));
        cx.run_until_parked();
        let sheet = app.at(cx, "fp-sheet").expect("the sheet");
        match ferris(cx) {
            Some(ferris) => {
                assert!(ferris.top() >= sheet.top(), "at {height}: {ferris:?}");
                with += 1;
            }
            None => without += 1,
        }
        let words = app.at(cx, "fp-welcome").expect("the words");
        assert!(words.top() >= sheet.top());
    }
    assert!(
        with > 0 && without > 0,
        "{with} with him, {without} without"
    );
}

/// On the lock screen it lies at the foot, on what is left of the window
/// everything else has its place, and the field keeps the keyboard.
#[gpui::test]
fn it_lies_at_the_foot_of_the_lock_screen(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    let folder = tempfile::tempdir().expect("a folder");
    let vault = folder.path().join("Work.kdbx");
    std::fs::write(&vault, "a vault").expect("a file");
    app.state
        .update(cx, |state, cx| state.request_password(vault, cx));
    cx.run_until_parked();
    leave(&app, cx, "one", About::Nothing);
    let slip = app.at(cx, "fp-slip").expect("the slip");
    let window = app.see(cx).update(|window, _| window.viewport_size());
    let margin = px(GROUND_MARGIN);
    assert_eq!((slip.left(), slip.right()), (margin, window.width - margin));
    assert_eq!(slip.bottom(), window.height - margin);
    let field = app.at(cx, "fp-capsule-field").expect("the field");
    assert!(field.bottom() < slip.top());
    cx.simulate_input(app.window, "typed");
    tab_to_the_slip(&app, cx);
    let above = app.at(cx, "fp-capsule-field").expect("the field").top();
    look(&app, cx);
    app.keys(cx, "escape");
    assert_eq!(says(&app, cx), None);
    let field = app.at(cx, "fp-capsule-field").expect("still this vault");
    assert!(
        field.top() > above,
        "the slip took its room from the window"
    );
}

/// A lock that asks nobody takes along what is typed in a form, and the lock
/// screen says so. A form that is only open loses nothing, and what is in the
/// vault and not in its file waits behind the lock. After the idle time it also
/// says why and where to change that, which would be wrong after a sleep.
#[gpui::test]
fn a_lock_says_so_only_if_something_is_lost(cx: &mut TestAppContext) {
    let page = tr!("app_settings.page.locking");
    let after = [
        (
            LockReason::Idle,
            tr!("notice.lost_draft_idle", page = &page),
        ),
        (LockReason::Session, tr!("notice.lost_draft")),
    ];
    let forms = [("", false), ("x", true), ("x cmd-s", false)];
    for ((reason, lost), (keys, is_lost)) in
        (after.iter()).flat_map(|after| forms.map(|form| (after, form)))
    {
        let cx = &mut cx.new_app();
        let app = open(cx, consultant());
        app.pick(cx, "NHP 100");
        app.keys(cx, "cmd-e");
        assert!(app.is_editing(cx));
        if !keys.is_empty() {
            app.keys(cx, keys);
        }
        cx.update(|cx| lock_all(*reason, cx));
        cx.run_until_parked();
        assert!(!app.is_open(cx));
        let says = says(&app, cx);
        assert_eq!(says.is_some(), is_lost, "{reason:?} after {keys:?}");
        if let Some(says) = says {
            assert_eq!(says, **lost, "{reason:?}");
            let names_the_page = says.contains(&*page);
            assert_eq!(names_the_page, *reason == LockReason::Idle, "{reason:?}");
        }
    }
}

/// A setting that did not get into its file. With the next change it is
/// written again, so the word about it goes.
#[gpui::test]
fn settings_that_are_not_saved_are_a_notice(cx: &mut TestAppContext) {
    cx.update(keep_in_memory);
    let app = open(cx, consultant());
    let store = cx.update(SettingsStore::handle);
    store.update(cx, |_, cx| {
        let error = "a full disk".to_owned();
        cx.emit(SettingsEvent::NotSaved { error });
    });
    cx.run_until_parked();
    let said = tr!("notice.settings_not_saved");
    assert_eq!(says(&app, cx).as_deref(), Some(&*said));
    tab_to_the_slip(&app, cx);
    store.update(cx, |store, cx| {
        store.update(|settings| settings.theme = settings.theme.next(), cx);
    });
    cx.run_until_parked();
    assert_eq!(says(&app, cx), None);
    assert!(app.keyboard_is_on_something(cx));
}

/// What answers a press comes in place and takes no slip: the head of the
/// list.
#[gpui::test]
fn an_answer_is_no_notice(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    cx.update(|cx| actions::notify_main_window(None, "said in place", cx));
    cx.run_until_parked();
    assert!(app.at(cx, "fp-slip").is_none());
    let heard = heard(&app, cx);
    assert!(heard.iter().any(|node| node.value == "said in place"));
}
