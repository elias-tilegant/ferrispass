//! Somebody is on a page of "Differences" with the keyboard when a sync puts
//! another question in its place. Most buttons are the same ones there, so
//! nothing takes the keyboard away from them but this window.

use std::collections::HashMap;

use uuid::Uuid;

use super::super::decide::DIFFERENCES;
use super::decide::{A_MOMENT, asks};
use super::*;
use crate::app::differences::made_up::MadeUp;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing};
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::tests::differences as asked;

fn another(question: &Question, name: &str) -> Question {
    let mut question = question.clone();
    question.thing = Thing::Entry(Uuid::new_v4());
    question.name = name.into();
    question
}

impl App {
    fn is_on_the_page(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, _| view.keys_were_in(DIFFERENCES, window))
    }

    /// Tab, so many times from the first row of the list. That row is selected
    /// then.
    fn tabs(&self, cx: &mut TestAppContext, times: usize) {
        self.with(cx, |view, window, cx| view.focus_list(window, cx));
        self.keys(cx, "home");
        for _ in 0..times {
            self.keys(cx, "tab");
        }
    }

    /// What can be pressed on the page. "Later" comes first.
    fn buttons_of_the_page(&self, cx: &mut TestAppContext) -> Vec<String> {
        let heard = heard::again(&mut self.see(cx)).into_iter();
        let pressable = heard.filter(|node| node.pressable).map(|node| node.name);
        pressable.skip_while(|name| name != "Later").collect()
    }

    /// On how many buttons of the page Tab stops.
    fn stops(&self, cx: &mut TestAppContext) -> usize {
        self.tabs(cx, 1);
        let mut stops = 0;
        while self.is_on_the_page(cx) {
            stops += 1;
            assert!(stops < 50, "it comes back to the list");
            self.keys(cx, "tab");
        }
        stops
    }

    /// The same as [`App::is_asked`], as what a press here has led to: the app
    /// compares again before it saves.
    fn has_led_to(
        &self,
        cx: &mut TestAppContext,
        questions: Vec<Question>,
        answers: HashMap<Thing, Side>,
    ) {
        let vault = self.vault_id(cx);
        self.with(cx, |view, window, cx| {
            let all = MadeUp {
                answers,
                ..MadeUp::new(questions)
            };
            view.state.update(cx, |state, _| state.make_up(vault, all));
            view.acted(window, cx);
        });
    }

    /// From each stop of the page about the first of `before` the keyboard is
    /// in the list once `after` is what there is to decide, and the space bar
    /// answers nothing.
    #[track_caller]
    fn every_stop_leads_to_the_list(
        &self,
        cx: &mut TestAppContext,
        (before, after): (&[Question], &[Question]),
        answers: &HashMap<Thing, Side>,
    ) {
        self.is_asked(cx, before.to_vec(), answers.clone());
        let stops = self.stops(cx);
        assert_eq!(
            stops,
            self.buttons_of_the_page(cx).len(),
            "Tab comes to each"
        );
        let ways = [Self::is_asked, Self::has_led_to];
        for (stop, comes) in (1..=stops).flat_map(|stop| ways.map(|way| (stop, way))) {
            self.is_asked(cx, before.to_vec(), answers.clone());
            self.tabs(cx, stop);
            assert!(self.is_on_the_page(cx), "stop {stop}");
            comes(self, cx, after.to_vec(), answers.clone());
            assert!(self.is_on_the_list(cx), "stop {stop}");
            let answered = self.answered(cx);
            self.wait(cx, A_MOMENT);
            self.tap(cx, "space");
            assert!(self.answered(cx) == answered, "stop {stop}");
        }
    }
}

/// Both answers, "Later", the eyes, the copies and the way to the website, and
/// with an answer the verb that goes on. The question can have been decided on
/// another Mac, or one of its sides is not what it was.
#[gpui::test]
fn no_button_takes_the_keyboard_to_another_question(cx: &mut TestAppContext) {
    let names = ["Buchladen", "Mail", "Radio"];
    let all = names.map(|name| another(&asked::two_passwords(), name));
    let app = asks(cx, all.to_vec());
    let mut changed = all.clone();
    changed[0].other_stays.there = false;

    let two = all[..2].iter().map(|one| (one.thing.clone(), Side::Local));
    for answers in [HashMap::new(), two.collect()] {
        app.is_asked(cx, all.to_vec(), answers.clone());
        let mut buttons = vec![
            "Later",
            "Show Password from this Mac",
            "Copy Password from this Mac",
            "Show Password from iCloud Drive",
            "Copy Password from iCloud Drive",
            "Open website",
            "Keep the password from this Mac",
            "Keep the password from iCloud Drive",
        ];
        if !answers.is_empty() {
            buttons.push("Continue with Radio");
        }
        buttons.extend(["Copy User name", "Copy Website"]);
        assert_eq!(app.buttons_of_the_page(cx), buttons);
        for after in [&all[1..], &changed] {
            app.every_stop_leads_to_the_list(cx, (&all, after), &answers);
        }
    }
}

/// The same with one-time codes, which draw themselves, and with fields of
/// somebody's own.
#[gpui::test]
fn no_code_takes_the_keyboard_to_another_question(cx: &mut TestAppContext) {
    let all = ["Buchladen", "Mail"].map(|name| another(&asked::all_different(), name));
    let app = asks(cx, all.to_vec());
    app.every_stop_leads_to_the_list(cx, (&all, &all[1..]), &HashMap::new());
}

/// "3 more" leads on down a page that is longer than the window.
#[gpui::test]
fn the_verb_that_leads_on_does_not_take_the_keyboard_along(cx: &mut TestAppContext) {
    let question = asked::all_different_without_versions();
    let all = ["Buchladen", "Mail"].map(|name| another(&question, name));
    let app = asks(cx, all.to_vec());
    app.in_a_small_window(cx);
    app.focus_the_verb_that_leads_on(cx);
    assert!(app.is_on_the_page(cx));
    app.is_asked(cx, all[1..].to_vec(), HashMap::new());
    assert!(app.at(cx, "fp-more-below").is_some());
    assert!(app.is_on_the_list(cx));
}

/// With the hundredth entry the page about all of them goes, and a question
/// comes into its place.
#[gpui::test]
fn the_page_about_many_does_not_take_the_keyboard_along(cx: &mut TestAppContext) {
    let question = asked::details(&["user"]);
    let all = (0..100).map(|at| another(&question, &format!("Angabe {at:03}")));
    let all: Vec<Question> = all.collect();
    let app = asks(cx, all.clone());
    assert_eq!(app.buttons_of_the_page(cx), ["Later", "All at once…"]);
    for stop in 1..=2 {
        app.is_asked(cx, all.clone(), HashMap::new());
        app.with(cx, |view, window, cx| {
            view.open_differences(None, window, cx);
            view.focus_list(window, cx);
        });
        for _ in 0..stop {
            app.keys(cx, "tab");
        }
        assert!(app.is_on_the_page(cx) && app.page_says(cx).is_none());
        app.is_asked(cx, all[1..].to_vec(), HashMap::new());
        assert!(app.page_says(cx).is_some(), "a question");
        assert!(app.is_on_the_list(cx), "stop {stop}");
    }
}
