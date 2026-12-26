//! The page about a question in the window: which secrets show and for how
//! long, what a copy takes, and when an answer counts.

use std::collections::HashMap;

use zeroize::Zeroizing;

use super::super::differences::{Press, Stops};
use super::*;
use crate::app::actions::{CopyPassword, CopyUsername, MainShowPassword};
use crate::app::differences::made_up::MadeUp;
use crate::app::services::one_time_code::{self, test_clock};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, What};
use crate::keepass::one_time_code_at;
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::main::Apart;
use crate::ui::vm::main::tests::differences as asked;
use crate::ui::vm::question::QUESTION_RESTS;

const SIDES: [Side; 2] = [Side::Local, Side::Remote];

/// Longer than an answer has to stand there.
pub(super) const A_MOMENT: Duration = Duration::from_millis(400);

/// The window with these questions, the first of them on the page.
pub(super) fn asks(cx: &mut TestAppContext, questions: Vec<Question>) -> App {
    let (vault, _) = asked::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.is_asked(cx, questions, HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    app.wait(cx, A_MOMENT);
    app
}

/// This question and another one that stays open: the last answer would put two
/// vaults together that do not have it.
fn and_another(question: Question) -> Vec<Question> {
    vec![question, asked::settings(false)]
}

impl App {
    /// A press on the page, by a key.
    pub(in crate::ui::windows::main) fn presses(&self, cx: &mut TestAppContext, press: Press) {
        self.with(cx, |view, window, cx| {
            view.press_in_question(press, &ClickEvent::default(), window, cx);
        });
    }

    fn eye_of(&self, cx: &mut TestAppContext, side: Side) {
        self.presses(cx, Press::Show(What::Password, side));
    }

    /// The passwords that show: on this Mac and on the other side.
    fn passwords_that_show(&self, cx: &mut TestAppContext) -> [Option<Zeroizing<String>>; 2] {
        self.view.read_with(cx, |view, cx| {
            SIDES.map(|side| view.side_that_shows(&What::Password, side, cx))
        })
    }

    #[track_caller]
    fn shows_passwords(&self, cx: &mut TestAppContext, here: bool, there: bool) {
        let shown = self.passwords_that_show(cx);
        let expected = [(here, "s3cret-here"), (there, "s3cret-there")];
        for (side, (shows, secret)) in shown.iter().zip(expected) {
            let is_it = side.as_deref().map(|side| side == secret);
            assert_eq!(is_it, shows.then_some(true));
        }
        let drawn = self.at(cx, "fp-field-secret").is_some();
        assert_eq!(drawn, here || there, "and that is what is drawn");
    }

    /// Puts the keyboard on the button that copies this side, as Tab does.
    fn focus_copy_of(&self, cx: &mut TestAppContext, what: &What, side: Side) {
        self.keys(cx, "tab");
        self.with(cx, |view, window, cx| {
            let pane = view.page_pane.read(cx);
            let stop = pane.decides.side_focus(what, side).expect("the stop");
            let stop = stop.clone();
            window.focus(&stop, cx);
        });
    }

    pub(super) fn in_a_small_window(&self, cx: &mut TestAppContext) {
        let least = gpui::size(px(LEAST_SIZE.0), px(LEAST_SIZE.1));
        self.see(cx).simulate_resize(least);
        cx.run_until_parked();
    }

    /// Puts the keyboard on "3 more", as Tab does.
    pub(super) fn focus_the_verb_that_leads_on(&self, cx: &mut TestAppContext) {
        self.keys(cx, "tab");
        self.with(cx, |view, window, cx| {
            let more = view.page_pane.read(cx).decides.stops().more.clone();
            window.focus(&more, cx);
        });
    }

    fn is_at(&self, cx: &mut TestAppContext, stop: fn(&Stops) -> &FocusHandle) -> bool {
        self.with(cx, |view, window, cx| {
            stop(view.page_pane.read(cx).decides.stops()).is_focused(window)
        })
    }

    pub(super) fn answer_on_the_page(&self, cx: &mut TestAppContext) -> Option<Side> {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.difference().expect("a question");
            let mut answers = page.answers.iter();
            answers.find(|answer| answer.chosen).map(|it| it.side)
        })
    }

    pub(super) fn is_on_the_list(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, _| view.list_focus.is_focused(window))
    }

    /// What the page is about and what differs.
    pub(super) fn page_says(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.difference()?;
            Some(format!("{}: {}", page.name, page.what))
        })
    }
}

/// Each row has its page, with both answers, and Tab reaches them. The keyboard
/// is in the list, so that the arrow keys go on with the next one.
#[gpui::test]
fn every_row_has_its_page(cx: &mut TestAppContext) {
    let (_, questions) = asked::one_of_each();
    let app = asks(cx, questions);
    let pages = [
        "Buchladen: Two different passwords",
        "Filme: Deleted here, changed in iCloud Drive",
        "Mail: Changed here, deleted in iCloud Drive",
        "NHP 100: Two different passwords",
        "NHP 100: Two different passwords",
        "Haushalt: Two different names",
        "Earlier versions per entry: Two different numbers",
    ];
    for says in pages {
        assert_eq!(app.page_says(cx).as_deref(), Some(says));
        assert!(app.is_on_the_list(cx));
        let heard = heard::again(&mut app.see(cx));
        let named = |name: &str| heard.iter().filter(|node| node.name == name).count();
        assert_eq!(named("Later"), 1, "{says}");
        assert!(app.at(cx, "fp-answer-0").is_some() && app.at(cx, "fp-answer-1").is_some());
        app.keys(cx, "down");
    }
}

/// Each eye shows its side alone, so both can be compared.
#[gpui::test]
fn each_side_has_its_eye(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords()]);
    app.shows_passwords(cx, false, false);
    app.eye_of(cx, Side::Remote);
    app.shows_passwords(cx, false, true);
    app.eye_of(cx, Side::Local);
    app.shows_passwords(cx, true, true);
    app.eye_of(cx, Side::Remote);
    app.shows_passwords(cx, true, false);

    app.wait(cx, Duration::from_secs(30));
    app.eye_of(cx, Side::Remote);
    app.wait(cx, Duration::from_secs(29));
    app.shows_passwords(cx, true, true);
    app.wait(cx, Duration::from_secs(2));
    app.shows_passwords(cx, false, true);
    app.wait(cx, Duration::from_secs(30));
    app.shows_passwords(cx, false, false);
}

/// Whatever covers the secret of an entry covers both sides, and none of them
/// comes back by itself.
#[gpui::test]
fn whatever_comes_covers_both(cx: &mut TestAppContext) {
    let (_, questions) = asked::one_of_each();
    let app = asks(cx, questions);
    type Comes = fn(&App, &mut TestAppContext);
    let comes: [(&str, Comes); 7] = [
        ("another question", |app, cx| app.keys(cx, "down up")),
        ("a search", |app, cx| {
            app.keys(cx, "x");
            app.keys(cx, "escape");
        }),
        ("the way back", |app, cx| {
            app.presses(cx, Press::Later);
            app.with(cx, |view, window, cx| {
                view.open_differences(None, window, cx)
            });
        }),
        ("another app", |app, cx| {
            app.see(cx).deactivate_window();
            app.with(cx, |_, window, _| window.activate_window());
            cx.run_until_parked();
        }),
        ("a dialog", |app, cx| {
            app.open_dialog(cx);
            app.close_dialog(cx);
        }),
        ("the lock", |app, cx| {
            app.with(cx, |view, _, cx| view.hide_secrets(cx))
        }),
        ("another password on one side", |app, cx| {
            app.is_asked(cx, vec![asked::two_secrets()], HashMap::new());
        }),
    ];
    for (what, comes) in comes {
        app.wait(cx, A_MOMENT);
        for side in SIDES {
            app.eye_of(cx, side);
        }
        app.shows_passwords(cx, true, true);
        comes(&app, cx);
        let shown = app.passwords_that_show(cx);
        assert!(shown.iter().all(Option::is_none), "{what}");
    }
}

/// Nothing is drawn under the lock screen, not even for one frame.
#[gpui::test]
fn nothing_shows_under_a_cover(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords()]);
    app.eye_of(cx, Side::Local);
    app.view.update(cx, |view, cx| {
        view.covered = true;
        let shown = view.side_that_shows(&What::Password, Side::Local, cx);
        assert!(shown.is_none());
        view.covered = false;
    });
    app.lock(cx);
    let shown = app.passwords_that_show(cx);
    assert!(shown.iter().all(Option::is_none));
    let left = app.view.read_with(cx, |view, cx| {
        let state = view.state.read(cx);
        view.vm.value_of_side(state, &What::Password, Side::Local)
    });
    assert!(left.is_none(), "nothing is left of the question");
}

/// ⌘Y is a look at both passwords. It never cuts short what an eye started,
/// and is not offered where there is no password.
#[gpui::test]
fn a_key_shows_both_for_a_look(cx: &mut TestAppContext) {
    let (_, questions) = asked::one_of_each();
    let app = asks(cx, questions);
    app.eye_of(cx, Side::Local);
    app.keys(cx, "cmd-y");
    app.shows_passwords(cx, true, true);
    app.wait(cx, Duration::from_secs(5));
    app.shows_passwords(cx, true, true);
    app.wait(cx, Duration::from_secs(2));
    app.shows_passwords(cx, true, false);

    let is_offered = |cx: &mut TestAppContext, command: &dyn gpui::Action| {
        app.with(cx, |_, window, cx| window.is_action_available(command, cx))
    };
    let offers = [(); 7].map(|()| {
        let row: [&dyn gpui::Action; 3] = [&MainShowPassword, &CopyPassword, &CopyUsername];
        let row = row.map(|command| is_offered(cx, command));
        app.keys(cx, "down");
        row
    });
    // Only the first one has a user, and two of them one password.
    let (two, one, none) = (
        [true, false, false],
        [true, true, false],
        [false, false, false],
    );
    assert_eq!(
        offers,
        [[true, false, true], one, one, two, two, none, none]
    );
}

/// A button copies its side and nothing of the other one. The line says it,
/// and once another question is on the page the head of the list does.
#[gpui::test]
fn a_copy_is_from_its_side(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords(), asked::settings(false)]);
    for (side, secret, name) in [
        (Side::Remote, "s3cret-there", "Password from iCloud Drive"),
        (Side::Local, "s3cret-here", "Password from this Mac"),
    ] {
        app.presses(cx, Press::Copy(What::Password, side));
        assert!(app.copied().as_deref() == Some(secret));
        assert!(app.is_on_the_list(cx), "after a click");
        let other = SIDES.into_iter().find(|other| *other != side);
        app.view.read_with(cx, |view, cx| {
            let face = |side| view.copy_of_side(&What::Password, side, cx).0;
            assert!(matches!(face(side), copy::Face::Running(_)));
            assert_eq!(face(other.expect("two")), copy::Face::Nothing);
            assert!(view.copy_elsewhere(cx).is_none(), "its line says it");
        });
        app.keys(cx, "down");
        let said = app.view.read_with(cx, |view, cx| {
            let (copied, _) = view.copy_elsewhere(cx).expect("the head says it");
            copied.label.clone()
        });
        assert_eq!(said, name);
        app.keys(cx, "up");
        app.wait(cx, A_MOMENT);
    }
    app.state.read_with(cx, |state, _| {
        let VaultStatus::Open { last_used, .. } = state.vault_status() else {
            panic!("a vault is open");
        };
        assert!(last_used.is_empty(), "trying a password is no use of it");
    });
}

/// "Clear now" takes the copy away and leaves the keyboard on the button it was
/// made with.
#[gpui::test]
fn the_keyboard_comes_back_to_the_copy(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords()]);
    app.focus_copy_of(cx, &What::Password, Side::Remote);
    app.tap(cx, "space");
    assert!(app.copied().as_deref() == Some("s3cret-there"));
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| view.clear_copy(window, cx));
    let is_there = app.with(cx, |view, window, cx| {
        let pane = view.page_pane.read(cx);
        let stop = pane.decides.side_focus(&What::Password, Side::Remote);
        stop.expect("the stop").is_focused(window)
    });
    assert!(is_there);
}

/// ⇧⌘C copies the password whose buttons have the keyboard, and nothing while
/// it is somewhere else. ⌘C copies the user, which both sides share.
#[gpui::test]
fn the_keys_copy_what_they_can_name(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords()]);
    let is_offered = |cx: &mut TestAppContext| {
        app.with(cx, |_, window, cx| {
            window.is_action_available(&CopyPassword, cx)
        })
    };
    assert!(!is_offered(cx), "which one?");
    app.keys(cx, "cmd-shift-c");
    assert!(app.copied().is_none());
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied().as_deref(), Some("nora"));
    for (side, secret) in SIDES.into_iter().zip(["s3cret-here", "s3cret-there"]) {
        app.focus_copy_of(cx, &What::Password, side);
        app.see(cx).update(|window, cx| window.draw(cx).clear(cx));
        assert!(is_offered(cx));
        app.keys(cx, "cmd-shift-c");
        assert!(app.copied().as_deref() == Some(secret));
    }
    // The search field has the user as well, as on the page of an entry.
    app.keys(cx, "cmd-f");
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied().as_deref(), Some("nora"));
}

/// Of an entry one side has deleted there is one password, so the key means
/// that from the list too.
#[gpui::test]
fn the_only_password_has_its_key(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::deleted(true)]);
    app.keys(cx, "cmd-shift-c");
    assert!(app.copied().as_deref() == Some("s3cret-here"));
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied().as_deref(), Some("nora"));
}

/// Where the user differs, no key can say which one is meant.
#[gpui::test]
fn a_user_that_differs_has_no_key(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::all_different()]);
    app.keys(cx, "cmd-c");
    app.dispatch(cx, &CopyUsername);
    assert!(app.copied().is_none());
}

/// A copy of a one-time code is the code of this side as it runs, and never
/// the key it is made from. In its last seconds it waits for the next one.
#[gpui::test]
fn a_code_is_copied_and_never_its_key(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::all_different()]);
    let of = |cx: &mut TestAppContext, key: &str| {
        let now = cx.update(|cx| one_time_code::now(cx));
        let code = one_time_code_at(key, now).expect("a code").code;
        code.replace(char::is_whitespace, "")
    };
    let keys = asked::CODE_KEYS;
    assert!(of(cx, keys[0]) != of(cx, keys[1]));
    for (side, key) in SIDES.into_iter().zip(keys) {
        app.presses(cx, Press::Copy(What::OneTimeKey, side));
        assert!(app.copied() == Some(of(cx, key)));
        let key = app.view.read_with(cx, |view, cx| {
            let state = view.state.read(cx);
            view.vm.value_of_side(state, &What::OneTimeKey, side)
        });
        assert!(key.is_none());
    }
    app.presses(cx, Press::Show(What::OneTimeKey, Side::Local));
    app.view.read_with(cx, |view, cx| {
        let shown = view.side_that_shows(&What::OneTimeKey, Side::Local, cx);
        assert!(shown.is_none());
    });

    let before = app.copied();
    cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
    app.presses(cx, Press::Copy(What::OneTimeKey, Side::Remote));
    let waits = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.waits_for_code());
    assert!(waits(cx) && app.copied() == before);
    app.wait(cx, Duration::from_secs(5));
    assert!(!waits(cx) && app.copied() == Some(of(cx, keys[1])));
}

/// A wait for the next code ends with its question.
#[gpui::test]
fn no_code_comes_after_its_question(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::all_different(), asked::settings(false)]);
    cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
    app.presses(cx, Press::Copy(What::OneTimeKey, Side::Remote));
    app.keys(cx, "down");
    app.wait(cx, Duration::from_secs(6));
    assert!(app.copied().is_none());
}

/// The ring of a code goes on by itself and draws neither the list nor the
/// sidebar. Behind a dialog it stands still.
#[gpui::test]
fn a_ring_draws_only_its_page(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::all_different()]);
    let drawn = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let beside = (
                view.sidebar_pane.read(cx).drawn,
                view.list_pane.read(cx).drawn,
            );
            (beside, view.page_pane.read(cx).drawn)
        })
    };
    let rings = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.page_pane.read(cx).decides.rings())
    };
    assert_eq!(rings(cx), 2, "one on each side");
    let (beside, page) = drawn(cx);
    app.wait(cx, Duration::from_secs(2));
    let after = drawn(cx);
    assert_eq!(after.0, beside);
    assert!(after.1 > page + 10, "it moves");
    app.open_dialog(cx);
    assert_eq!(rings(cx), 0);
    app.close_dialog(cx);
    assert_eq!(rings(cx), 2);
}

/// An answer counts once its question has stood there for a moment. It can be
/// changed, and nothing of the vault is.
#[gpui::test]
fn an_answer_is_for_what_was_read(cx: &mut TestAppContext) {
    let (_, questions) = asked::one_of_each();
    let app = asks(cx, questions);
    let entries = app.vault_entries(cx);
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
    assert!(app.is_on_the_list(cx));
    // The second half of a double click.
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
    app.wait(cx, QUESTION_RESTS);
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote));

    app.keys(cx, "down");
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), None, "nobody has read it yet");
    app.wait(cx, QUESTION_RESTS);
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote));
    app.keys(cx, "up");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote), "it is kept");
    assert!(app.vault_entries(cx) == entries);
}

/// A press that was on its way when a side changed answers nothing.
#[gpui::test]
fn an_answer_is_not_for_what_came_since(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords()]);
    let vault = app.vault_id(cx);
    app.with(cx, |view, window, cx| {
        // Nobody has drawn it yet.
        view.state.update(cx, |state, _| {
            state.make_up(vault, MadeUp::new(vec![asked::two_passwords()]));
        });
        let click = ClickEvent::default();
        for press in [
            Press::Answer(Side::Remote),
            Press::Copy(What::Password, Side::Remote),
            Press::Show(What::Password, Side::Remote),
        ] {
            view.press_in_question(press, &click, window, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(app.answer_on_the_page(cx), None);
    assert!(app.copied().is_none());
    app.shows_passwords(cx, false, false);
}

/// Where a side would be gone, an answer waits until all of it was on the
/// screen. A click on it leads on, and another question begins anew.
#[gpui::test]
fn an_answer_waits_for_the_rest(cx: &mut TestAppContext) {
    let long = asked::all_different_without_versions();
    let app = asks(cx, vec![long, asked::settings(true)]);
    app.in_a_small_window(cx);
    let goes_on = |cx: &mut TestAppContext| app.at(cx, "fp-more-below").is_some();
    let mut presses = 0;
    while goes_on(cx) {
        app.wait(cx, A_MOMENT);
        app.click_on(cx, "fp-answer-1");
        assert_eq!(app.answer_on_the_page(cx), None);
        presses += 1;
        assert!(presses < 10, "it leads on");
    }
    assert!(presses > 1, "this page is longer than two views");
    // The second half of a double click. The question has been there for long,
    // but not its answers.
    app.wait(cx, Duration::from_millis(200));
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), None, "nobody has read the end");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote));
    // The answer is the same question, so nobody has to go down again.
    app.wait(cx, A_MOMENT);
    app.scroll_page(cx, -4_000.);
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
}

/// The verb that says how much is hidden goes once nothing is. The keyboard was
/// on it, so it goes to the first answer, and a press right after that was
/// still for the verb.
#[track_caller]
fn goes_on_to_the_answers(cx: &mut TestAppContext, question: Question) {
    let app = asks(cx, and_another(question));
    app.in_a_small_window(cx);
    app.wait(cx, A_MOMENT);
    app.focus_the_verb_that_leads_on(cx);
    let mut presses = 0;
    while app.is_at(cx, |stops| &stops.more) {
        app.tap(cx, "space");
        presses += 1;
        assert!(presses < 10, "it leads on");
    }
    assert!(presses > 1, "this page is longer than two views");
    assert!(app.at(cx, "fp-more-below").is_none());
    assert!(app.is_at(cx, |stops| &stops.first_answer));
    app.tap(cx, "space");
    assert_eq!(app.answer_on_the_page(cx), None);
    app.wait(cx, A_MOMENT);
    app.tap(cx, "space");
    assert!(app.answer_on_the_page(cx).is_some());
}

#[gpui::test]
fn the_keyboard_goes_on_to_answers_that_waited(cx: &mut TestAppContext) {
    goes_on_to_the_answers(cx, asked::all_different_without_versions());
}

#[gpui::test]
fn the_keyboard_goes_on_to_answers_that_did_not_wait(cx: &mut TestAppContext) {
    goes_on_to_the_answers(cx, asked::all_different());
}

/// The same when the wheel takes the verb away. Where it stays, the keyboard
/// does, and what the wheel does is nothing to a keyboard somewhere else.
#[gpui::test]
fn the_wheel_does_not_leave_the_keyboard_on_nothing(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::all_different()]);
    app.in_a_small_window(cx);
    app.focus_the_verb_that_leads_on(cx);
    app.scroll_page(cx, 40.);
    assert!(app.is_at(cx, |stops| &stops.more));
    app.scroll_page(cx, 4_000.);
    assert!(app.is_at(cx, |stops| &stops.first_answer));

    app.scroll_page(cx, -4_000.);
    app.focus_copy_of(cx, &What::Password, Side::Remote);
    app.scroll_page(cx, 4_000.);
    assert!(!app.is_at(cx, |stops| &stops.first_answer));
}

/// While somebody compares both passwords, a sync brings another one that is as
/// long. The page looks the same with it, and nothing that was done there is
/// about the new one: nothing shows, no line speaks of a copy, no code comes
/// out of another key, and an answer that loses something waits again.
#[gpui::test]
fn another_password_begins_the_page_anew(cx: &mut TestAppContext) {
    let [before, after] = asked::a_secret_changes(asked::LATER_PASSWORD);
    let app = asks(cx, and_another(before));
    app.scroll_page(cx, 4_000.);
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote));
    app.keys(cx, "cmd-y");
    app.shows_passwords(cx, true, true);
    app.presses(cx, Press::Copy(What::Password, Side::Remote));
    let face = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let (at_the_line, _) = view.copy_of_side(&What::Password, Side::Remote, cx);
            (at_the_line, view.copy_elsewhere(cx).map(|(_, face)| face))
        })
    };
    let (running, elsewhere) = face(cx);
    assert!(matches!(running, copy::Face::Running(_)) && elsewhere.is_none());

    app.is_asked(cx, and_another(after), HashMap::new());
    app.shows_passwords(cx, false, false);
    assert_eq!(face(cx), (copy::Face::Nothing, Some(running)));
    app.wait(cx, A_MOMENT);
    assert!(app.at(cx, "fp-more-below").is_some(), "it is at its top");
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), None, "not all of it was seen");
}

/// Somebody is at the answers with the keyboard when another question comes in
/// the place of theirs. Return would answer what nobody has read, so the
/// keyboard goes to the list.
#[gpui::test]
fn the_keyboard_leaves_the_answers_of_another_question(cx: &mut TestAppContext) {
    let [before, after] = asked::a_secret_changes(asked::LATER_PASSWORD);
    let app = asks(cx, and_another(before));
    app.focus_the_answers(cx);
    assert!(!app.is_on_the_list(cx));
    app.is_asked(cx, and_another(after), HashMap::new());
    assert!(app.is_on_the_list(cx));
}

/// With an answer that loses nothing the other one can still lose something,
/// so whoever comes back to it has to see all of it again.
#[gpui::test]
fn an_answer_that_was_given_does_not_spare_the_rest(cx: &mut TestAppContext) {
    let mut question = asked::all_different_without_versions();
    question.other_stays.here = true;
    let app = asks(cx, vec![question, asked::settings(false)]);
    app.scroll_page(cx, 4_000.);
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote));
    app.keys(cx, "down up");
    let goes_on = |cx: &mut TestAppContext| app.at(cx, "fp-more-below").is_some();
    assert!(goes_on(cx));
    for _ in 0..10 {
        app.wait(cx, A_MOMENT);
        if !goes_on(cx) {
            break;
        }
        app.click_on(cx, "fp-answer-0");
        assert_eq!(app.answer_on_the_page(cx), Some(Side::Remote));
    }
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
}

/// A menu that goes by itself was over the page. The click that was on its way
/// to it means neither the page nor its answers.
#[gpui::test]
fn a_click_was_for_what_lay_over_the_page(cx: &mut TestAppContext) {
    let app = asks(cx, and_another(asked::two_passwords()));
    app.with(cx, |view, window, cx| view.menu_goes(false, window, cx));
    app.eye_of(cx, Side::Local);
    app.shows_passwords(cx, false, false);
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), None);
    app.wait(cx, A_MOMENT);
    app.eye_of(cx, Side::Local);
    app.shows_passwords(cx, true, false);
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
}

/// A sync can leave no line that tells about a copy: the other side has
/// deleted the entry, or there are two users now and none has a button. Then
/// the head of the list says it, with the way to clear it.
#[gpui::test]
fn a_copy_is_always_told_about(cx: &mut TestAppContext) {
    let two = asked::two_passwords();
    let mut one = asked::deleted(false);
    let mut users = asked::all_different();
    (one.thing, users.thing) = (two.thing.clone(), two.thing.clone());
    let mut settled = one.settled.iter();
    let there = settled
        .any(|(what, shown)| *what == What::Password && *shown == two.differences[0].values.there);
    assert!(there, "it holds the password of the other side");
    let app = asks(cx, vec![two.clone()]);
    let elsewhere = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.copy_elsewhere(cx).is_some())
    };
    for (number, (what, side, after)) in [
        (What::Password, Side::Remote, one),
        (What::User, Side::Local, users),
    ]
    .into_iter()
    .enumerate()
    {
        app.is_asked(cx, vec![two.clone()], HashMap::new());
        app.wait(cx, A_MOMENT);
        app.presses(cx, Press::Copy(what, side));
        assert!(app.copied().is_some());
        assert!(!elsewhere(cx), "case {number}: its line says it");
        app.is_asked(cx, vec![after], HashMap::new());
        assert!(elsewhere(cx), "case {number}: the head of the list does");
    }
}

/// The rings are those of the page. Behind that of an entry none goes on, also
/// where the entry has one of its own.
#[gpui::test]
fn no_ring_goes_on_behind_an_entry(cx: &mut TestAppContext) {
    let vault = vault(|root| {
        for name in ["Buchladen", "Mail"] {
            new(name).code().add(root);
        }
    });
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let shop = app.pick(cx, "Buchladen");
    app.is_asked(cx, vec![asked::all_different()], HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    let rings = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.page_pane.read(cx).decides.rings())
    };
    assert_eq!(rings(cx), 2);
    app.keys(cx, "cmd-f m a i l");
    app.wait(cx, A_MOMENT);
    assert!(app.shown(cx).is_some(), "an entry is on the page");
    assert_eq!(rings(cx), 0);
    app.keys(cx, "escape");
    assert_eq!(rings(cx), 2);
    // With nothing drawn between the question and the entry.
    app.presses(cx, Press::Later);
    assert_eq!(app.shown(cx), Some(shop));
    assert_eq!(rings(cx), 0);
}

/// Whoever comes to a question that is far down sees its row: the one they
/// asked for, or the first that is open.
#[gpui::test]
fn the_row_of_the_question_is_in_view(cx: &mut TestAppContext) {
    let (vault, _) = asked::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let questions: Vec<Question> = (10..90)
        .map(|number| {
            let mut question = asked::two_passwords();
            question.name = format!("Entry {number}");
            question
        })
        .collect();
    let last = questions.last().expect("many").thing.clone();
    let answered = questions.iter().map(|one| (one.thing.clone(), Side::Local));
    let mut answered: HashMap<_, _> = answered.collect();
    answered.remove(&last);
    for (at, answers) in [(Some(last.clone()), HashMap::new()), (None, answered)] {
        app.is_asked(cx, questions.clone(), answers);
        app.with(cx, |view, window, cx| {
            view.open_differences(at.as_ref(), window, cx)
        });
        app.wait(cx, A_MOMENT);
        assert!(
            app.page_says(cx)
                .is_some_and(|says| says.starts_with("Entry 89"))
        );
        let list = app.at(cx, "fp-entry-list").expect("the list");
        let (top, bottom) = app.view.read_with(cx, |view, cx| {
            view.rows_pane.read(cx).place_of(view.vm.selected())
        });
        assert!(list.top() <= top && bottom <= list.bottom());
        app.keys(cx, "escape");
        assert_eq!(app.apart(cx), None);
    }
}

/// A copy that waits for the next code is of the key that was there.
#[gpui::test]
fn no_code_comes_out_of_another_key(cx: &mut TestAppContext) {
    let [before, after] = asked::a_secret_changes(asked::LATER_CODE_KEY);
    let app = asks(cx, vec![before]);
    cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
    app.presses(cx, Press::Copy(What::OneTimeKey, Side::Remote));
    assert!(app.view.read_with(cx, |view, _| view.waits_for_code()));
    app.is_asked(cx, vec![after], HashMap::new());
    assert!(!app.view.read_with(cx, |view, _| view.waits_for_code()));
    app.wait(cx, Duration::from_secs(6));
    assert!(app.copied().is_none());
}

/// The next question begins at its top, whatever was done on the one before.
#[gpui::test]
fn the_next_one_begins_at_its_top(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::all_different(), asked::settings(false)]);
    let top = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            view.page_pane.read(cx).scroll_handle().offset()
        })
    };
    app.scroll_page(cx, 300.);
    assert!(top(cx).y < px(0.));
    app.keys(cx, "down up");
    assert_eq!(top(cx).y, px(0.));
}

/// "Later" decides nothing and leads back to where somebody came from, with
/// the keyboard. A press that comes after that means nothing there.
#[gpui::test]
fn later_leads_back(cx: &mut TestAppContext) {
    let (vault, questions) = asked::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let shop = app.pick(cx, "Buchladen");
    app.keys(cx, "cmd-f");
    app.is_asked(cx, questions, HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    assert!(app.is_on_the_list(cx));
    assert_eq!(app.shown(cx), None);
    app.wait(cx, A_MOMENT);
    app.presses(cx, Press::Later);
    assert_eq!(app.apart(cx), None);
    assert_eq!(app.shown(cx), Some(shop.clone()));
    let is_back = app.with(cx, |view, window, cx| view.search_has_focus(window, cx));
    assert!(is_back, "the keyboard was in the search");
    app.with(cx, |view, window, cx| view.open_security(window, cx));
    app.presses(cx, Press::Later);
    assert_eq!(app.apart(cx), Some(Apart::Security), "it is not its page");
}

/// The question on the page is gone, and nobody here has done that. The
/// keyboard was on a button of it and goes on in the list.
#[gpui::test]
fn the_keyboard_does_not_stay_on_what_is_gone(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords(), asked::settings(false)]);
    app.focus_copy_of(cx, &What::Password, Side::Local);
    app.is_asked(cx, vec![asked::settings(false)], HashMap::new());
    assert!(app.is_on_the_list(cx));
    assert!(
        app.page_says(cx)
            .is_some_and(|says| says.contains("numbers"))
    );
    app.is_asked(cx, vec![], HashMap::new());
    assert_eq!(app.page_says(cx), None);
    assert!(app.is_on_the_list(cx));
}

/// Once a question has an answer, Return leads to the next one without, and
/// after the last to those above. The keyboard stays in the list, and never is
/// on an answer nobody has given.
#[gpui::test]
fn return_goes_on_with_the_next(cx: &mut TestAppContext) {
    let (_, questions) = asked::one_of_each();
    let count = questions.len();
    let app = asks(cx, questions);
    let first = app.page_says(cx);
    app.keys(cx, "enter");
    assert_eq!(app.page_says(cx), first, "nothing is decided yet");
    app.keys(cx, "down down");
    let mut seen = vec![app.page_says(cx)];
    for _ in 1..count {
        app.wait(cx, QUESTION_RESTS);
        app.presses(cx, Press::Answer(Side::Local));
        app.keys(cx, "enter");
        assert_eq!(
            app.page_says(cx),
            seen.last().cloned().flatten(),
            "too soon"
        );
        app.wait(cx, QUESTION_RESTS);
        app.keys(cx, "enter");
        assert!(app.is_on_the_list(cx));
        assert_eq!(app.answer_on_the_page(cx), None);
        let says = app.page_says(cx);
        assert!(
            !seen.contains(&says) || says.as_deref() == Some("NHP 100: Two different passwords")
        );
        seen.push(says);
    }
    assert_eq!(seen[count - 2], first, "from the last one to the top");
}

/// The button that leads on comes up with an answer. The second half of a
/// double click on the answer does not press it, and the first press on the
/// next page answers nothing there.
#[gpui::test]
fn the_button_leads_to_the_next(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords(), asked::settings(false)]);
    assert!(app.at(cx, "fp-main-action").is_none());
    app.click_on(cx, "fp-answer-0");
    let first = app.page_says(cx);
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.page_says(cx), first);
    app.wait(cx, QUESTION_RESTS);
    app.click_on(cx, "fp-main-action");
    assert!(
        app.page_says(cx)
            .is_some_and(|says| says.contains("numbers"))
    );
    assert!(app.is_on_the_list(cx));
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answer_on_the_page(cx), None);
}

/// Return on the answer that was given goes on as well, and on the other one
/// it changes the answer. The space bar only answers.
#[gpui::test]
fn return_on_the_answer_goes_on(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords(), asked::settings(false)]);
    let first = app.page_says(cx);
    // Past the website, to the first answer.
    app.focus_copy_of(cx, &What::Password, Side::Remote);
    app.keys(cx, "tab tab");
    for (side, key) in [
        (Side::Local, "enter"),
        (Side::Local, "space"),
        (Side::Remote, "enter"),
        (Side::Remote, "space"),
    ] {
        let to = match side {
            Side::Local => "left",
            Side::Remote => "right",
        };
        app.keys(cx, to);
        app.tap(cx, key);
        assert_eq!(app.answer_on_the_page(cx), Some(side));
        assert_eq!(app.page_says(cx), first);
        assert!(!app.is_on_the_list(cx));
        app.wait(cx, QUESTION_RESTS);
    }
    app.tap(cx, "enter");
    assert_ne!(app.page_says(cx), first);
    assert!(app.is_on_the_list(cx));
}

/// While a form is open over the page, no key and no press means the question
/// behind it, and what was copied from it is said elsewhere.
#[gpui::test]
fn a_form_is_over_the_question(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords(), asked::settings(false)]);
    app.presses(cx, Press::Copy(What::Password, Side::Local));
    app.view
        .read_with(cx, |view, cx| assert!(view.copy_elsewhere(cx).is_none()));
    app.presses(cx, Press::Answer(Side::Local));
    app.wait(cx, A_MOMENT);
    let first = app.page_says(cx);
    app.keys(cx, "cmd-n");
    assert!(app.is_editing(cx));
    app.view.read_with(cx, |view, cx| {
        assert!(view.the_question().is_none());
        assert!(view.copy_elsewhere(cx).is_some());
    });
    for press in [
        Press::Answer(Side::Remote),
        Press::GoOn,
        Press::Later,
        Press::Show(What::Password, Side::Local),
    ] {
        app.presses(cx, press);
        assert!(app.is_editing(cx));
        assert_eq!(app.page_says(cx), first);
        assert_eq!(app.answer_on_the_page(cx), Some(Side::Local));
    }
    app.shows_passwords(cx, false, false);
    app.keys(cx, "a b c");
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    assert!(app.is_editing(cx) && app.asks_to_save(cx));
}

/// How wide the widest label of an answer is in the font of the app, measured
/// on a Mac at both text sizes. The tests have a font of their own, in which
/// every letter is as wide as an M.
const WIDEST_LABEL: [(TextSize, f32); 2] = [(TextSize::Standard, 112.), (TextSize::Large, 127.)];

/// In the smallest window the usual question is on the screen with both sides
/// and both answers, in both languages and at the large text size too. There
/// is room for the answers beside each other.
#[gpui::test]
fn the_usual_question_fits_the_smallest_window(cx: &mut TestAppContext) {
    let _mode = ds::tests::lock_mode();
    let window = gpui::size(px(LEAST_SIZE.0), px(LEAST_SIZE.1));
    let app = asks(cx, vec![asked::two_passwords()]);
    app.see(cx).simulate_resize(window);
    for (language, (text, widest)) in [Language::English, Language::German]
        .into_iter()
        .flat_map(|language| WIDEST_LABEL.map(|label| (language, label)))
    {
        let look = Appearance {
            choice: ThemeChoice::Light,
            prefs: A11yPrefs::default(),
            text_size: ds::text_size_points(text),
        };
        cx.update(|cx| ds::apply(cx, look));
        shown_in::with(language, || {
            app.is_asked(cx, vec![asked::two_passwords()], HashMap::new());
            // The last covered line is that of the other side.
            let other = app.at(cx, "fp-field-dots").expect("a password");
            let asks = app.at(cx, "fp-question").expect("the question");
            let answers = app.at(cx, "fp-answers").expect("the answers");
            assert!(other.bottom() < asks.top(), "{language:?}, {text:?}");
            assert!(answers.bottom() <= window.height, "{language:?}, {text:?}");
            let gap = px(8. * look.text_size / 13.);
            let half = (asks.size.width - gap) / 2.;
            let room = half - px(widest) - px(2. * 13.);
            assert!(room > px(0.), "{language:?}, {text:?}: {room:?}");
        });
    }
}

/// The website of the entry opens, and nothing is copied for it.
#[gpui::test]
fn the_website_opens_to_try_one(cx: &mut TestAppContext) {
    let app = asks(cx, vec![asked::two_passwords()]);
    app.presses(cx, Press::OpenWebsite);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://buch.example/konto")
    );
    assert!(app.copied().is_none());
}
