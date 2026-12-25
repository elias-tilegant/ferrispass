//! The page before the first question, in the window: how somebody gets from it
//! to the passwords and from there to the rest, and when its verb counts.

use std::collections::HashMap;

use super::at_once::A_MOMENT;
use super::*;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::merge::question::{Question, Thing};
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::main::differences::DecidesAbout;
use crate::ui::vm::main::tests::differences::{
    deleted, details, one_of_each, settings, two_passwords,
};

/// So many entries with another user, and before them in the list `passwords`
/// with another password.
fn many(passwords: usize) -> Vec<Question> {
    let named = |of: &Question, name: String| {
        let mut question = of.clone();
        question.thing = Thing::Entry(uuid::Uuid::new_v4());
        question.name = name;
        question
    };
    let (user, password) = (details(&["user"]), two_passwords());
    let others = (0..120).map(|at| named(&user, format!("Angabe {at:03}")));
    let first = (0..passwords).map(|at| named(&password, format!("Passwort {at:03}")));
    others.chain(first).collect()
}

fn asks(cx: &mut TestAppContext, questions: Vec<Question>) -> App {
    let app = open(cx, one_of_each().0);
    app.lock_screen_is_gone(cx);
    app.is_asked(cx, questions, HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    app
}

impl App {
    fn about(&self, cx: &mut TestAppContext) -> Option<DecidesAbout> {
        self.view.read_with(cx, |view, _| view.vm.decides_about())
    }

    fn is_before_all(&self, cx: &mut TestAppContext) -> bool {
        self.about(cx) == Some(DecidesAbout::Overview)
    }

    /// How many have an answer.
    fn has_answers(&self, cx: &mut TestAppContext) -> usize {
        self.answered(cx).len()
    }
}

/// The keyboard is in the list, where nothing is marked. Return does what the
/// verb says once the page has stood there for a moment: the first press may
/// have been for what was there before.
#[gpui::test]
fn return_leads_from_password_to_password_and_to_the_rest(cx: &mut TestAppContext) {
    let app = asks(cx, many(2));
    assert!(app.is_before_all(cx));
    assert!(app.list_has_the_keys(cx));
    assert_eq!(app.marked(cx), Vec::<String>::new());
    app.keys(cx, "enter");
    assert!(app.is_before_all(cx), "nobody has read it");
    app.wait(cx, A_MOMENT);
    app.keys(cx, "enter enter");
    assert_eq!(app.selected_name(cx).as_deref(), Some("Passwort 000"));
    assert!(app.list_has_the_keys(cx));
    assert_eq!(app.has_answers(cx), 0);
    for (answered, next) in [(1, Some("Passwort 001")), (2, None)] {
        app.wait(cx, A_MOMENT);
        app.click_on(cx, "fp-answer-0");
        assert_eq!(app.has_answers(cx), answered);
        app.wait(cx, A_MOMENT);
        app.keys(cx, "enter");
        assert_eq!(app.selected_name(cx).as_deref(), next);
    }
    assert!(app.asks_about_all(cx) && app.list_has_the_keys(cx));
    let heard = heard::again(&mut app.see(cx));
    let is_said = |verb: &str| heard.iter().any(|node| node.name == verb);
    assert!(is_said("The rest at once…") && !is_said("All at once…"));
    assert_eq!(
        app.marked(cx).first().map(|row| &row[..10]),
        Some("Angabe 000")
    );
    // Return answers nothing, and the arrows have the list.
    app.wait(cx, A_MOMENT);
    app.keys(cx, "enter enter");
    assert!(app.asks_about_all(cx));
    assert_eq!(app.has_answers(cx), 2);
    app.keys(cx, "escape");
    assert_eq!(app.selected_name(cx).as_deref(), Some("Passwort 001"));

    // One answer for all of them, while a setting stays open.
    let mut questions = many(0);
    questions.push(settings(false));
    app.is_asked(cx, questions, HashMap::new());
    app.with(cx, |view, window, cx| view.ask_about_all(window, cx));
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-answer-1");
    assert_eq!(app.has_answers(cx), 120);
    assert!(app.list_has_the_keys(cx));
}

/// The second half of a double click is under another page, and does nothing
/// there. "Later" of the question stands where the one of this page did.
#[gpui::test]
fn a_double_click_goes_only_one_step(cx: &mut TestAppContext) {
    let app = asks(cx, many(1));
    let verb = app.at(cx, "fp-main-action").expect("the verb").center();
    let later = app.at(cx, "fp-quiet-verb").expect("the way out").center();
    app.click(cx, verb);
    assert!(app.is_before_all(cx), "nobody has read it");
    app.wait(cx, A_MOMENT);
    app.click(cx, verb);
    assert_eq!(app.selected_name(cx).as_deref(), Some("Passwort 000"));
    app.click(cx, verb);
    app.click(cx, later);
    assert!(app.list_has_the_keys(cx));
    for answer in ["fp-answer-0", "fp-answer-1"] {
        app.click_on(cx, answer);
    }
    assert_eq!(app.selected_name(cx).as_deref(), Some("Passwort 000"));
    assert_eq!(app.has_answers(cx), 0);

    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None);
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    app.wait(cx, A_MOMENT);
    app.click(cx, later);
    assert_eq!(app.apart(cx), None, "it goes back to what was there");
}

/// A click that comes too early does nothing, and it does not leave the
/// keyboard on what was clicked: Return would press that a moment later.
#[gpui::test]
fn a_click_that_comes_too_early_leaves_the_keyboard_in_the_list(cx: &mut TestAppContext) {
    let app = asks(cx, many(1));
    let too_early = |cx: &mut TestAppContext, part| {
        app.click_on(cx, part);
        assert!(app.list_has_the_keys(cx), "{part}");
        assert_eq!(app.has_answers(cx), 0, "{part}");
    };
    too_early(cx, "fp-main-action");
    assert!(app.is_before_all(cx));
    app.keys(cx, "down");
    too_early(cx, "fp-answer-0");
    app.is_asked(cx, many(0), HashMap::new());
    app.with(cx, |view, window, cx| view.ask_about_all(window, cx));
    too_early(cx, "fp-answer-0");
    assert!(app.asks_about_all(cx));
}

/// Without a password the verb leads to the page for all of them, and back is
/// the way it came. The keyboard goes along.
#[gpui::test]
fn the_verb_leads_to_one_answer_for_all(cx: &mut TestAppContext) {
    let app = asks(cx, many(0));
    app.wait(cx, A_MOMENT);
    // Over the list the same verb, then the list, "Later" and this one.
    app.keys(cx, "tab tab");
    assert!(!app.list_has_the_keys(cx));
    app.tap(cx, "space");
    assert!(app.asks_about_all(cx) && app.list_has_the_keys(cx));
    let back = app.at(cx, "fp-quiet-verb").expect("the way back").center();
    app.wait(cx, A_MOMENT);
    app.click(cx, back);
    assert!(app.is_before_all(cx));
    app.click(cx, back);
    assert!(app.is_before_all(cx), "that was for the page before");
    app.keys(cx, "down");
    assert_eq!(app.selected_name(cx).as_deref(), Some("Angabe 000"));
    assert_eq!(app.has_answers(cx), 0);
}

/// What comes from the other side while somebody reads can end the page or
/// lead elsewhere. A press that was on its way does nothing then, and the
/// keyboard goes to the list and not with a button.
#[gpui::test]
fn it_goes_by_what_is_there(cx: &mut TestAppContext) {
    let app = asks(cx, many(0));
    app.wait(cx, A_MOMENT);
    app.keys(cx, "tab tab");
    app.is_asked(cx, many(3), HashMap::new());
    assert!(app.is_before_all(cx));
    app.click_on(cx, "fp-main-action");
    assert!(app.is_before_all(cx), "it leads to the passwords by now");
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "tab tab");
    assert!(!app.list_has_the_keys(cx));
    app.is_asked(cx, vec![two_passwords()], HashMap::new());
    assert_eq!(app.selected_name(cx).as_deref(), Some("Buchladen"));
    assert!(app.list_has_the_keys(cx));

    // One password of many entries is another one again, while somebody is at
    // the page about the rest.
    let questions = many(1);
    let password = questions.last().expect("the password").thing.clone();
    let answers = HashMap::from([(password, crate::keepass::merge::Side::Local)]);
    app.is_asked(cx, questions.clone(), answers);
    app.keys(cx, "home");
    app.keys(cx, "enter");
    app.wait(cx, A_MOMENT);
    app.keys(cx, "enter");
    assert!(app.asks_about_all(cx));
    app.keys(cx, "tab tab");
    app.is_asked(cx, questions, HashMap::new());
    assert!(!app.asks_about_all(cx));
    assert!(app.list_has_the_keys(cx));

    // The first passwords come while somebody is at the page for all of them.
    // It ends, and the page before it is there again.
    app.is_asked(cx, many(0), HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx);
        view.ask_about_all(window, cx);
    });
    assert!(app.asks_about_all(cx));
    app.keys(cx, "tab tab");
    assert!(!app.list_has_the_keys(cx));
    app.is_asked(cx, many(3), HashMap::new());
    assert!(app.is_before_all(cx));
    assert!(app.list_has_the_keys(cx));
}

/// VoiceOver hears the heading, what there is to do, the verb and the numbers,
/// each once.
#[gpui::test]
fn it_says_everything_once(cx: &mut TestAppContext) {
    let mut questions = many(4);
    questions.push(deleted(true));
    let app = asks(cx, questions);
    let heard = heard::again(&mut app.see(cx));
    let says = |node: &heard::Heard| format!("{} {}", node.name, node.value);
    let all: Vec<String> = heard.iter().map(says).collect();
    for words in [
        "125 entries are different",
        "You only have to look at 5 of them.",
        "Look at the passwords",
        "Passwords, 4. You notice",
        "other details, 120. You answer",
        "One by one. Buchladen.",
    ] {
        let times = all.iter().filter(|says| says.contains(words)).count();
        assert_eq!(times, 1, "{words}");
    }
}

/// Everything stands on one line from the top down, and all of it is there
/// without scrolling, in the smallest window too, in both languages and at
/// both sizes of the text.
#[gpui::test]
fn the_page_fits_the_smallest_window(cx: &mut TestAppContext) {
    let _mode = ds::tests::lock_mode();
    let questions = || {
        let mut questions = many(4);
        questions.push(deleted(true));
        questions
    };
    let app = asks(cx, questions());
    for (width, height) in [LEAST_SIZE, (1200., 800.)] {
        app.see(cx)
            .simulate_resize(gpui::size(px(width), px(height)));
        for (language, text) in [Language::English, Language::German]
            .into_iter()
            .flat_map(|language| [TextSize::Standard, TextSize::Large].map(|it| (language, it)))
        {
            let look = Appearance {
                choice: ThemeChoice::Light,
                prefs: A11yPrefs::default(),
                text_size: ds::text_size_points(text),
            };
            cx.update(|cx| ds::apply(cx, look));
            shown_in::with(language, || {
                app.is_asked(cx, questions(), HashMap::new());
                let case = format!("{language:?}, {text:?}, {width}");
                assert!(app.is_before_all(cx), "{case}");
                let at = |cx: &mut TestAppContext, part| app.at(cx, part).expect("it is drawn");
                let head = at(cx, "fp-page-head");
                let verb = at(cx, "fp-main-action");
                let last = at(cx, "fp-side-note");
                assert!(head.bottom() <= verb.top(), "{case}");
                assert!(verb.bottom() < last.top(), "{case}");
                assert!(last.bottom() <= px(height), "{case}");
                assert_eq!(head.left(), verb.left(), "{case}");
                if width > 1000. {
                    assert_eq!(last.left(), verb.left(), "{case}");
                    assert_eq!(at(cx, "fp-line-title").left(), verb.left(), "{case}");
                }
            });
        }
    }
}
