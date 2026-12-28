//! "All at once" in the window: how somebody gets there and back, what the
//! list marks, and when the one answer for all counts.

use std::collections::HashMap;

use uuid::Uuid;

use super::*;
use crate::app::differences::Phase;
use crate::app::differences::made_up::MadeUp;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing};
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::main::tests::differences::{one_of_each, settings, two_passwords};
use crate::ui::vm::main::{Apart, ListItem};

/// Longer than an answer has to stand there.
pub(super) const A_MOMENT: Duration = Duration::from_millis(400);

fn asks(cx: &mut TestAppContext, questions: Vec<Question>) -> App {
    let (vault, _) = one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.is_asked(cx, questions, HashMap::new());
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    app.wait(cx, A_MOMENT);
    app
}

impl App {
    /// A click on the verb at the end of the second line over the list.
    fn click_all_at_once(&self, cx: &mut TestAppContext) {
        let line = self.at(cx, "fp-list-voice").expect("the line");
        let at = point(line.right() - px(20.), line.center().y);
        self.click(cx, at);
    }

    pub(super) fn asks_about_all(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.asks_about_all())
    }

    /// What is selected, by the names VoiceOver reads for the rows.
    pub(super) fn marked(&self, cx: &mut TestAppContext) -> Vec<String> {
        let rows = heard::again(&mut self.see(cx)).into_iter();
        let rows = rows.filter(|node| node.role == gpui::Role::ListBoxOption);
        let marked = rows.filter(|node| node.selected == Some(true));
        let mut names: Vec<String> = marked.map(|node| node.name).collect();
        // The list builds the first one twice, to know how wide a row is.
        names.dedup();
        names
    }

    /// Who has an answer, by the rows.
    pub(super) fn answered(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.view.read_with(cx, |view, _| {
            let items = view.vm.list().expect("the list").items.clone();
            let rows = items.iter().filter_map(|item| match item {
                ListItem::Difference(row) => Some(&row.line),
                _ => None,
            });
            let says = |from: &SharedString, name: &SharedString| format!("{name} {from}");
            rows.filter_map(|line| Some(says(line.from.as_ref()?, &line.name)))
                .collect()
        })
    }

    pub(super) fn selected_name(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.difference()?;
            Some(page.name.to_string())
        })
    }
}

/// The verb over the list opens the page and answers nothing. The list marks
/// what the page is about and has the keyboard, and Escape leads back to the
/// question that was there.
#[gpui::test]
fn the_verb_leads_to_the_page_and_escape_back(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.keys(cx, "down");
    assert_eq!(app.selected_name(cx).as_deref(), Some("Filme"));
    assert_eq!(app.marked(cx), ["Filme, Deleted on this Mac, open"]);
    app.click_all_at_once(cx);
    assert!(app.asks_about_all(cx));
    assert!(app.list_has_the_keys(cx));
    assert_eq!(
        app.marked(cx),
        [
            "Buchladen, Password, open",
            "NHP 100, Password · Haushalt, open",
            "NHP 100, Password · Urlaub, open",
        ]
    );
    assert_eq!(app.answered(cx), Vec::<String>::new());
    let heard = heard::again(&mut app.see(cx));
    let names = heard::names(&heard);
    for name in ["Back", "All 3 from this Mac", "All 3 from iCloud Drive"] {
        assert_eq!(
            names.iter().filter(|heard| **heard == name).count(),
            1,
            "{name}"
        );
    }
    // The verb over the list is still there. It is marked and does nothing.
    let verb = |cx: &mut TestAppContext| {
        let heard = heard::again(&mut app.see(cx)).into_iter();
        let mut verbs = heard.filter(|node| node.name == "All at once…");
        verbs.next().expect("the verb").toggled
    };
    assert_eq!(verb(cx), Some(gpui::accesskit::Toggled::True));
    app.keys(cx, "tab");
    assert!(!app.list_has_the_keys(cx));
    app.click_all_at_once(cx);
    assert!(app.asks_about_all(cx));
    app.with(cx, |view, window, cx| {
        // A press that began before the page was there.
        view.ask_about_all(window, cx);
    });
    assert!(!app.list_has_the_keys(cx), "the page does not begin anew");

    app.keys(cx, "escape");
    assert!(!app.asks_about_all(cx));
    assert_eq!(verb(cx), None);
    assert_eq!(app.selected_name(cx).as_deref(), Some("Filme"));
    assert!(app.list_has_the_keys(cx));
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None, "what was there before the place");
}

/// Whoever opens the page with the space bar has the keyboard in the list: the
/// verb is marked then and takes no press.
#[gpui::test]
fn the_keyboard_does_not_stay_on_the_verb(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    let keyboard = |cx: &mut TestAppContext| app.with(cx, |_, window, cx| window.focused(cx));
    // The verb stands before the list, and something else before the verb.
    app.keys(cx, "shift-tab");
    let verb = keyboard(cx);
    app.keys(cx, "shift-tab");
    let before = keyboard(cx);
    assert!(before.is_some() && before != verb);
    app.keys(cx, "tab");
    assert!(keyboard(cx) == verb && !app.list_has_the_keys(cx));
    app.tap(cx, "space");
    assert!(app.asks_about_all(cx));
    assert!(app.list_has_the_keys(cx));
    app.keys(cx, "shift-tab");
    assert!(keyboard(cx) == before, "Tab passes it by");
}

/// "Back" does what Escape does, and an arrow key goes to a row. "Later" stands
/// where "Back" was, and the second half of a double click does not mean it.
#[gpui::test]
fn there_are_other_ways_out(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.click_all_at_once(cx);
    app.wait(cx, A_MOMENT);
    let back = app.at(cx, "fp-quiet-verb").expect("the verb").center();
    app.click(cx, back);
    assert!(!app.asks_about_all(cx));
    assert_eq!(app.selected_name(cx).as_deref(), Some("Buchladen"));
    app.wait(cx, Duration::from_millis(200));
    app.click(cx, back);
    assert_eq!(app.selected_name(cx).as_deref(), Some("Buchladen"));
    app.wait(cx, A_MOMENT);
    app.click(cx, back);
    assert_eq!(app.apart(cx), None, "they stand in the same place");
    app.with(cx, |view, window, cx| {
        view.open_differences(None, window, cx)
    });
    // Escape is no click, and always means the page that is there.
    app.click_all_at_once(cx);
    app.keys(cx, "escape");
    assert_eq!(app.selected_name(cx).as_deref(), Some("Buchladen"));
    app.click_all_at_once(cx);
    app.keys(cx, "end");
    assert!(!app.asks_about_all(cx));
    assert_eq!(
        app.selected_name(cx).as_deref(),
        Some("Earlier versions per entry")
    );
}

/// The answer counts for what has stood on the screen for a moment. It is for
/// the marked ones, and the next that is open comes up with the keyboard on
/// its row. A second press right after it answers nothing there.
#[gpui::test]
fn one_answer_is_for_all_that_are_marked(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.click_all_at_once(cx);
    app.click_on(cx, "fp-answer-1");
    assert!(app.asks_about_all(cx), "nobody has read it");
    assert_eq!(app.answered(cx), Vec::<String>::new());
    app.wait(cx, A_MOMENT);
    let back = app.at(cx, "fp-quiet-verb").expect("the verb").center();
    app.click_on(cx, "fp-answer-1");
    let answered = [
        "Buchladen from iCloud Drive",
        "NHP 100 from iCloud Drive",
        "NHP 100 from iCloud Drive",
    ];
    assert_eq!(app.answered(cx), answered);
    assert!(!app.asks_about_all(cx));
    assert_eq!(app.selected_name(cx).as_deref(), Some("Filme"));
    assert!(app.list_has_the_keys(cx));
    for answer in ["fp-answer-0", "fp-answer-1"] {
        app.click_on(cx, answer);
    }
    // "Later" stands where "Back" was, and what is under the mouse is another
    // page by now.
    app.click(cx, back);
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    assert_eq!(app.answered(cx), answered);
    let mut heard = heard::again(&mut app.see(cx)).into_iter();
    let verb = heard.any(|node| node.name == "All at once…");
    assert!(!verb, "there is nothing left to do at once");
    app.wait(cx, A_MOMENT);
    app.click(cx, back);
    assert_eq!(app.apart(cx), None);
}

/// What is asked next can stand far down the list. Its row is in view.
#[gpui::test]
fn the_next_one_is_in_view(cx: &mut TestAppContext) {
    let entries = (10..60).map(|number| {
        let mut question = two_passwords();
        question.name = format!("Entry {number}");
        question.thing = Thing::Entry(Uuid::from_u128(number));
        question
    });
    let app = asks(cx, entries.chain([settings(true)]).collect());
    app.click_all_at_once(cx);
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answered(cx).len(), 50);
    assert_eq!(app.selected_name(cx).as_deref(), Some("Vault settings"));
    let list = app.at(cx, "fp-entry-list").expect("the list");
    let (top, bottom) = app.view.read_with(cx, |view, cx| {
        view.rows_pane.read(cx).place_of(view.vm.selected())
    });
    assert!(list.top() <= top && bottom <= list.bottom());
}

/// With the keyboard the answer has the focus and goes with the page.
#[gpui::test]
fn the_keyboard_does_not_stay_on_the_answer(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.click_all_at_once(cx);
    app.wait(cx, A_MOMENT);
    // "Back" comes first.
    app.keys(cx, "tab tab");
    app.tap(cx, "space");
    assert_eq!(app.answered(cx).len(), 3);
    assert!(app.list_has_the_keys(cx));
    app.keys(cx, "down");
    assert_eq!(app.selected_name(cx).as_deref(), Some("Mail"));
}

/// What came from the other side meanwhile is another page. A press that was
/// on its way does not mean it, and without anything to do at once a question
/// is there, with the keyboard on its row.
#[gpui::test]
fn an_answer_is_not_for_what_came_since(cx: &mut TestAppContext) {
    let questions = one_of_each().1;
    let app = asks(cx, questions.clone());
    app.click_all_at_once(cx);
    app.wait(cx, A_MOMENT);
    app.is_asked(cx, questions.clone(), HashMap::new());
    assert!(app.asks_about_all(cx));
    app.click_on(cx, "fp-answer-0");
    assert_eq!(app.answered(cx), Vec::<String>::new());
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "tab tab");
    assert!(!app.list_has_the_keys(cx));
    app.is_asked(cx, vec![two_passwords()], HashMap::new());
    assert!(!app.asks_about_all(cx));
    assert_eq!(app.selected_name(cx).as_deref(), Some("Buchladen"));
    assert!(app.list_has_the_keys(cx), "not on an answer that is gone");
}

/// A click on an answer can be for nothing, because something else is on the
/// page by now or because the app takes no answer. The keyboard goes to the
/// list then, as after one that came too early.
#[gpui::test]
fn an_answer_for_nothing_leaves_the_keyboard_in_the_list(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    let clicks = |cx: &mut TestAppContext| {
        app.keys(cx, "tab tab");
        assert!(!app.list_has_the_keys(cx));
        app.with(cx, |view, window, cx| {
            let click = ClickEvent::Mouse(Default::default());
            view.answer_all(Side::Local, &click, window, cx);
        });
        assert_eq!(app.answered(cx), Vec::<String>::new());
        assert!(app.list_has_the_keys(cx));
    };
    // There is a question.
    clicks(cx);
    assert_eq!(app.selected_name(cx).as_deref(), Some("Buchladen"));

    // The app takes no answer while others are on their way to the file.
    app.has_to_decide(
        cx,
        MadeUp {
            phase: Phase::Saving,
            ..MadeUp::new(one_of_each().1)
        },
    );
    app.with(cx, |view, window, cx| {
        view.ask_about_all(window, cx);
        view.say("from an earlier press", cx);
    });
    app.wait(cx, A_MOMENT);
    clicks(cx);
    assert!(app.asks_about_all(cx), "nothing is answered");
    assert!(app.view.read_with(cx, |view, _| view.news.is_none()));

    // Whoever came with Tab stays on the answer.
    app.keys(cx, "tab tab");
    let keyboard = |cx: &mut TestAppContext| app.with(cx, |_, window, cx| window.focused(cx));
    let answer = keyboard(cx);
    app.tap(cx, "space");
    assert!(app.asks_about_all(cx) && app.answered(cx).is_empty());
    assert!(keyboard(cx) == answer && !app.list_has_the_keys(cx));
}

/// A sync takes the last question away while the keyboard is on the page. It
/// goes to the list and not with the button.
#[gpui::test]
fn the_keyboard_does_not_go_with_the_page(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.click_all_at_once(cx);
    app.keys(cx, "tab tab");
    assert!(!app.list_has_the_keys(cx));
    app.is_asked(cx, vec![], HashMap::new());
    assert!(!app.asks_about_all(cx));
    assert_eq!(app.selected_name(cx), None);
    assert!(app.list_has_the_keys(cx));
}

/// The form for a new entry is over the page. Nothing is marked behind it, and
/// the verb asks before anything typed is lost.
#[gpui::test]
fn a_form_is_over_the_page(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.click_all_at_once(cx);
    app.wait(cx, A_MOMENT);
    app.keys(cx, "cmd-n");
    assert!(app.is_editing(cx));
    assert!(!app.asks_about_all(cx));
    assert_eq!(app.marked(cx), Vec::<String>::new());
    app.with(cx, |view, window, cx| {
        view.answer_all(Side::Local, &ClickEvent::default(), window, cx);
    });
    assert_eq!(app.answered(cx), Vec::<String>::new());
    app.keys(cx, "a b c");
    app.click_all_at_once(cx);
    assert!(app.is_editing(cx) && app.asks_to_save(cx));
}

/// Under the list stands what waits, there and nowhere else.
#[gpui::test]
fn the_list_says_what_waits(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    let says = |cx: &mut TestAppContext| {
        let heard = heard::again(&mut app.see(cx)).into_iter();
        let mut all = heard.map(|node| node.value);
        all.find(|value| value.starts_with("Until you decide"))
    };
    let vault = app.view.read_with(cx, |view, _| view.vault_name());
    let waits = format!("Until you decide, “{vault}” does not sync.");
    assert_eq!(says(cx), Some(waits));
    let (list, foot) = (app.at(cx, "fp-entry-list"), app.at(cx, "fp-list-foot"));
    let (list, foot) = (list.expect("the list"), foot.expect("the sentence"));
    assert_eq!(list.bottom(), foot.top(), "the rows end above it");
    app.keys(cx, "cmd-f n");
    assert_eq!(says(cx), None, "a search is about the vault");
    app.keys(cx, "escape");
    assert!(matches!(app.apart(cx), Some(Apart::Differences(_))));
    app.keys(cx, "escape");
    assert_eq!(says(cx), None);
}

/// With large text in the smallest window what stays open is behind the
/// answers. A verb on the line says that the page goes on and leads there, and
/// is gone at the end. The keyboard goes to the first answer then.
#[gpui::test]
fn what_stays_open_can_be_read(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
    app.in_a_small_window(cx);
    let goes_on = |cx: &mut TestAppContext| app.at(cx, "fp-more-below").is_some();
    let is_hidden = |cx: &mut TestAppContext| {
        let note = app.at(cx, "fp-side-note").expect("what stays open");
        let answers = app.at(cx, "fp-held-block").expect("the answers");
        note.bottom() > answers.top() + px(4.)
    };
    let mut hidden = Vec::new();
    for language in [Language::English, Language::German] {
        for text in [TextSize::Standard, TextSize::Large] {
            cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
            shown_in::with(language, || {
                app.is_asked(cx, one_of_each().1, HashMap::new());
                app.with(cx, |view, window, cx| view.ask_about_all(window, cx));
                app.wait(cx, A_MOMENT);
                let is_hidden = is_hidden(cx);
                assert_eq!(goes_on(cx), is_hidden, "{language:?}, {text:?}");
                hidden.extend(is_hidden.then_some((language, text)));
            });
        }
    }
    assert_eq!(hidden, [(Language::German, TextSize::Large)]);

    shown_in::with(Language::German, || {
        let heard = heard::again(&mut app.see(cx));
        assert!(heard::names(&heard).contains(&"Weiterlesen"));
        app.focus_the_verb_that_leads_on(cx);
        for _ in 0..8 {
            if goes_on(cx) {
                app.tap(cx, "space");
                app.wait(cx, A_MOMENT);
            }
        }
        assert!(!goes_on(cx) && !is_hidden(cx));
        assert!(app.asks_about_all(cx), "nothing is answered");
        app.wait(cx, A_MOMENT);
        app.tap(cx, "space");
        let answered = app.answered(cx);
        assert_eq!(answered[0], "Buchladen von diesem Mac");
    });
}

/// Title, numbers and answers stand on one line from the top down, and the
/// answers are whole in the smallest window, in both languages and at both
/// sizes of the text.
#[gpui::test]
fn the_page_fits_the_smallest_window(cx: &mut TestAppContext) {
    let app = asks(cx, one_of_each().1);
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
                app.is_asked(cx, one_of_each().1, HashMap::new());
                app.with(cx, |view, window, cx| view.ask_about_all(window, cx));
                let case = format!("{language:?}, {text:?}, {width}");
                let at = |cx: &mut TestAppContext, part| app.at(cx, part).expect("it is drawn");
                let head = at(cx, "fp-page-head");
                let answers = at(cx, "fp-answers");
                assert!(answers.bottom() <= px(height), "{case}");
                assert!(head.top() < answers.top(), "{case}");
                let question = at(cx, "fp-question");
                for part in ["fp-answer-0", "fp-fate"] {
                    assert_eq!(at(cx, part).left(), question.left(), "{case}: {part}");
                }
                if width > 1000. {
                    assert_eq!(head.left(), question.left(), "{case}");
                    assert_eq!(at(cx, "fp-line-title").left(), question.left(), "{case}");
                }
            });
        }
    }
}
