//! The question on the page: which one it is, which of its secrets show, and
//! what a copy gets.

use std::collections::HashMap as Map;
use std::time::Instant;

use proptest::prelude::*;
use uuid::Uuid;

use super::super::differences::{Other, Outcome, TheQuestion, Value};
use super::differences::{
    LATER_CODE_KEY, LATER_PASSWORD, a_secret_changes, all_different, deleted, one_of_each,
    settings, two_passwords, two_secrets,
};
use super::*;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Reason, Shown, Thing, What};
use crate::ui::vm::save;

const SIDES: [Side; 2] = [Side::Local, Side::Remote];

fn seconds(seconds: u64) -> std::time::Duration {
    std::time::Duration::from_secs(seconds)
}

/// The window on "Differences" with these questions.
fn asks(questions: Vec<Question>) -> Window {
    let mut window = open(one_of_each().0);
    window.is_asked(questions);
    window.go_to_differences();
    window
}

impl Window {
    fn is_value(&self, what: &What, side: Side, value: &str) -> bool {
        let held = self.vm.value_of_side(&self.state, what, side);
        held.is_some_and(|held| *held == value)
    }

    fn shown_passwords(&self, now: Instant) -> [bool; 2] {
        SIDES.map(|side| self.vm.shows_side(&What::Password, side, now))
    }

    /// What tells whether a side still has the value it had.
    fn values(&self) -> [Option<u64>; 4] {
        let of = |what| SIDES.map(|side| self.vm.fingerprint_of_side(&self.state, what, side));
        let ([a, b], [c, d]) = (of(&What::Password), of(&What::OneTimeKey));
        [a, b, c, d]
    }

    fn number(&self) -> u64 {
        self.vm.difference_number().expect("a question")
    }
}

/// Each side has its own value, what both have is there once, and the key of a
/// one-time code is with neither.
#[test]
fn a_copy_gets_the_value_of_its_side() {
    let window = asks(vec![all_different()]);
    assert!(window.is_value(&What::Password, Side::Local, "s3cret-here"));
    assert!(window.is_value(&What::Password, Side::Remote, "s3cret-there"));
    assert!(window.is_value(&What::User, Side::Local, "nora"));
    assert!(window.is_value(&What::User, Side::Remote, "nora.lind"));
    for side in SIDES {
        let key = window
            .vm
            .value_of_side(&window.state, &What::OneTimeKey, side);
        assert!(key.is_none());
        let period = window.vm.period_of_side(&window.state, side);
        assert_eq!(period, Some(seconds(30)));
    }
    let codes = SIDES.map(|side| window.vm.code_of_side(&window.state, side, seconds(5)));
    let [Some(here), Some(there)] = codes else {
        panic!("a code on each side");
    };
    assert!(here.code != there.code);

    let window = asks(vec![two_passwords()]);
    let page = window.vm.difference().expect("the page");
    assert!(page.has_one(&What::User) && page.has_a_password());
    assert!(!page.has_one(&What::Password));
    assert!(window.is_value(&What::User, Side::Local, "nora"));
    let name = |what: What, side| page.name_of(&what, side).map(|name| name.to_string());
    let named = SIDES.map(|side| name(What::Password, side));
    let expected = ["Password from this Mac", "Password from iCloud Drive"];
    assert_eq!(named, expected.map(|name| Some(name.to_string())));
    assert_eq!(name(What::User, Side::Local).as_deref(), Some("User name"));
    assert_eq!(name(What::Notes, Side::Local), None);

    let page = asks(vec![settings(false)]);
    let page = page.vm.difference().expect("the page");
    assert!(!page.has_one(&What::User) && !page.has_a_password());
}

/// The page keeps the place of its question, since every line asks for its
/// value in every frame. Another one can go before it, and then it is at
/// another place. Until the page is built again it has no values: they would be
/// those of another question.
#[test]
fn a_page_has_the_values_of_its_own_question() {
    let [_, other] = a_secret_changes(LATER_PASSWORD);
    let mut question = two_passwords();
    question.thing = Thing::Entry(Uuid::new_v4());
    let mut window = asks(vec![other, question]);
    let password = |window: &Window| {
        let is = |value| window.is_value(&What::Password, Side::Remote, value);
        [is("s3cret-other"), is("s3cret-there")]
    };
    assert_eq!(password(&window), [true, false]);
    window.vm.step(1);
    window.refresh();
    assert_eq!(password(&window), [false, true]);

    window.changes(|all| drop(all.questions.remove(0)));
    assert_eq!(password(&window), [false, false], "it is not built yet");
    window.refresh();
    assert_eq!(password(&window), [false, true]);
}

/// Only what is covered can be shown, and what is no secret never counts.
#[test]
fn only_a_secret_shows() {
    let mut window = asks(vec![all_different()]);
    let now = Instant::now();
    for what in [What::User, What::OneTimeKey, What::Notes, What::Icon] {
        for side in SIDES {
            window.vm.toggle_side(&what, side, now);
            assert!(!window.vm.shows_side(&what, side, now), "{what:?}");
        }
    }
    let pin = What::Own("PIN".into());
    window.vm.toggle_side(&pin, Side::Remote, now);
    assert!(window.vm.shows_side(&pin, Side::Remote, now));
    assert!(!window.vm.shows_side(&pin, Side::Local, now));
    assert_eq!(window.shown_passwords(now), [false, false]);
    assert_eq!(window.vm.next_end(), Some(now + SHOWN_BY_BUTTON));
}

/// The key never cuts short what a button started, and lengthens nothing it did
/// not.
#[test]
fn a_look_by_key_is_short() {
    let mut window = asks(vec![two_passwords()]);
    let now = Instant::now();
    window.vm.toggle_side(&What::Password, Side::Local, now);
    window.vm.show_both_passwords(now + seconds(57));
    let at = |after| window.shown_passwords(now + seconds(after));
    assert_eq!(at(59), [true, true]);
    assert_eq!(at(62), [true, true]);
    assert_eq!(at(63), [false, false]);
    assert!(!window.vm.end(now + seconds(62)));
    assert!(window.vm.end(now + seconds(63)));
    assert_eq!(window.vm.next_end(), None);
}

/// An answer changes what the page says and not what it asks: what shows goes
/// on showing, and it is no question that has just come up. A press that began
/// before the answer means nothing any more.
#[test]
fn an_answer_is_no_other_question() {
    let mut window = asks(vec![two_passwords(), settings(false)]);
    let now = Instant::now();
    window.vm.toggle_side(&What::Password, Side::Local, now);
    let (number, seen) = (window.number(), window.vm.the_question());
    let refreshed = {
        window.answers(Side::Remote);
        window.refresh()
    };
    assert!(refreshed.any(), "it is drawn");
    assert_eq!(window.number(), number);
    assert_eq!(window.shown_passwords(now), [true, false]);
    assert!(window.vm.the_question() != seen);
    let again = window.vm.the_question();
    window.answers(Side::Remote);
    assert!(!window.refresh().any(), "the same answer is none");
    assert!(window.vm.the_question() == again);

    window.decide(|all| all.questions[0] = two_secrets());
    assert_ne!(window.number(), number, "a PIN differs as well");
    assert_eq!(window.shown_passwords(now), [false, false]);
}

/// A sync can bring another secret while its page is there. The page says the
/// same as before, since both are covered, and nobody has seen the new one: it
/// does not show, and all of it has to be read again. With the same secrets it
/// stays the question it was.
#[test]
fn another_secret_is_another_question() {
    for (case, secret) in [LATER_PASSWORD, LATER_CODE_KEY].into_iter().enumerate() {
        let [before, after] = a_secret_changes(secret);
        let mut window = asks(vec![before.clone()]);
        let now = Instant::now();
        window.vm.show_both_passwords(now);
        assert_eq!(window.shown_passwords(now), [true, true]);
        let page = window.vm.difference().expect("a page").clone();
        let (number, held) = (window.number(), window.values());

        window.decide(|all| all.questions[0] = before.clone());
        assert_eq!(window.number(), number, "case {case}: nothing changed");
        assert_eq!(window.shown_passwords(now), [true, true]);

        let refreshed = window.decide(|all| all.questions[0] = after);
        assert!(window.vm.difference() == Some(&page), "it says the same");
        assert!(refreshed.page, "case {case}: and yet it is drawn");
        assert_ne!(window.number(), number, "case {case}");
        assert_ne!(window.values(), held, "case {case}");
        assert_eq!(window.shown_passwords(now), [false, false], "case {case}");

        window.decide(|all| all.questions[0] = before);
        assert_eq!(window.values(), held, "case {case}");
        assert_eq!(window.shown_passwords(now), [false, false], "case {case}");
    }
}

/// What can be lost belongs to the question, also where both sides are what
/// they were. What only stands beside it does not.
#[test]
fn what_can_be_lost_is_a_part_of_the_question() {
    type Change = fn(&mut Question);
    let another: [(&str, Question, Change); 5] = [
        ("one side goes", two_passwords(), |question| {
            question.other_stays.there = false;
        }),
        ("a folder as well", two_passwords(), |question| {
            question.place = question.content;
        }),
        ("the other side deleted it", deleted(true), |question| {
            question.deleted.as_mut().expect("it is deleted").on = Side::Local;
        }),
        ("there is more in it", deleted(true), |question| {
            question.deleted.as_mut().expect("it is deleted").entries += 1;
        }),
        ("there is no trash", deleted(true), |question| {
            question.deleted.as_mut().expect("it is deleted").to_trash = false;
        }),
    ];
    let the_same: [(&str, Question, Change); 2] = [
        ("a star", two_passwords(), |question| {
            let star = (What::Tags, Shown::Names(vec!["Favorite".into()]));
            question.settled.push(star);
        }),
        ("another reason", two_passwords(), |question| {
            question.content.as_mut().expect("a reason").reason = Reason::StillOpen;
        }),
    ];
    let now = Instant::now();
    let all = another.into_iter().map(|case| (case, true));
    let all = all.chain(the_same.into_iter().map(|case| (case, false)));
    for ((case, question, change), is_another) in all {
        let mut window = asks(vec![question]);
        window.vm.show_both_passwords(now);
        let (number, shown) = (window.number(), window.shown_passwords(now));
        assert!(shown.contains(&true), "{case}");
        window.decide(|all| change(&mut all.questions[0]));
        assert_eq!(window.number() != number, is_another, "{case}");
        let expected = if is_another { [false; 2] } else { shown };
        assert_eq!(window.shown_passwords(now), expected, "{case}");
    }
}

/// Of what there is only one of, no other side has a line. A copy that was
/// made of the other side is one no line tells about.
#[test]
fn only_a_line_that_copies_tells_of_a_copy() {
    let window = asks(vec![deleted(true)]);
    let page = window.vm.difference().expect("a page");
    let password = What::Password;
    assert!(page.name_of(&password, Side::Local).is_some());
    assert_eq!(page.name_of(&password, Side::Remote), None);
    assert!(page.copies(&password, Side::Local));
    assert!(!page.copies(&password, Side::Remote));

    let window = asks(vec![two_passwords()]);
    let page = window.vm.difference().expect("a page");
    assert!(SIDES.iter().all(|side| page.copies(&password, *side)));
    assert!(page.copies(&What::User, Side::Local));
    assert!(page.copies(&What::Website, Side::Local));

    // Two of them stand there to be compared, without a button.
    let window = asks(vec![all_different()]);
    let page = window.vm.difference().expect("a page");
    for side in SIDES {
        assert!(page.copies(&What::OneTimeKey, side));
        assert!(!page.copies(&What::User, side));
        assert!(!page.copies(&What::Notes, side));
    }
}

/// Until the page is built again, nothing is handed out of a question that has
/// changed.
#[test]
fn no_value_is_from_a_question_nobody_has_seen() {
    let [before, after] = a_secret_changes(LATER_PASSWORD);
    let mut window = asks(vec![before]);
    assert!(window.is_value(&What::Password, Side::Remote, "s3cret-there"));
    window.changes(|all| all.questions = vec![after]);
    for side in SIDES {
        assert!(
            window
                .vm
                .value_of_side(&window.state, &What::Password, side)
                .is_none()
        );
        assert!(
            window
                .vm
                .code_of_side(&window.state, side, seconds(5))
                .is_none()
        );
    }
    window.refresh();
    assert!(window.is_value(&What::Password, Side::Remote, LATER_PASSWORD.1));
}

/// Nothing is asked in a search, and what showed before it does not come back.
#[test]
fn a_search_asks_nothing() {
    let mut window = asks(vec![two_passwords()]);
    let (now, number) = (Instant::now(), window.number());
    window.vm.toggle_side(&What::Password, Side::Local, now);
    window.search("mail");
    assert!(window.vm.difference().is_none() && window.vm.the_question().is_none());
    assert_eq!(window.vm.next_end(), None);
    window.answers(Side::Local);
    window.search("");
    let page = window.vm.difference().expect("it is there again");
    assert!(page.answers.iter().all(|answer| !answer.chosen));
    assert_ne!(window.number(), number, "it has to be read again");
    assert_eq!(window.shown_passwords(now), [false, false]);
}

impl Window {
    fn outcome(&self) -> Option<&Outcome> {
        self.vm.difference().expect("a page").outcome.as_ref()
    }

    pub(super) fn at_the_foot(&self) -> Option<SharedString> {
        self.vm.sidebar().expect("a sidebar").sync_text.clone()
    }
}

/// With the last answer the page stays until the file has all of them. What
/// was taken can be seen, and nothing can be answered or waits for that any
/// more, also not where the save that met the questions had failed.
#[test]
fn nothing_can_be_answered_while_it_is_saved() {
    let mut window = asks(vec![two_passwords(), settings(false)]);
    window.answers(Side::Local);
    window.refresh();
    window.vm.pick_last();
    window.refresh();
    let vault = window.shown_vault();
    let waits = |window: &Window| {
        let list = window.vm.differences().expect("the list");
        list.waits(&"Work".into()).is_some()
    };
    assert!(window.outcome().is_none() && waits(&window));

    let (now, number) = (Instant::now(), window.number());
    window.answers(Side::Remote);
    for failed_before in [false, true] {
        if failed_before {
            window.state.fail_save_for_test(SaveTrouble::BothChanged);
        }
        window.refresh();
        let page = window.vm.difference().expect("a page");
        assert!(page.outcome == Some(Outcome::Saving) && page.next.is_none());
        assert!(page.fate.is_empty() && page.saved.is_none() && page.look_first.is_none());
        let chosen = page.answers.iter().filter(|answer| answer.chosen);
        assert!(chosen.map(|answer| answer.side).eq([Side::Remote]));
        assert!(
            SIDES
                .iter()
                .all(|side| window.vm.answering(*side).is_none())
        );
        assert!(!waits(&window) && window.vm.unsaved().is_none());
        assert_eq!(window.at_the_foot().as_deref(), Some("Saving…"));
        assert_eq!(window.number(), number, "it is the same question");
    }

    window.vm.pick_first();
    window.refresh();
    window.vm.toggle_side(&What::Password, Side::Local, now);
    assert_eq!(window.shown_passwords(now), [true, false]);
    window.state.made_up_is_saved(vault);
    assert!(window.refresh().any());
    assert!(window.vm.difference().is_none());
}

/// The reason stands on the page of the question, with a button only where one
/// more try can help. It is the same page as before.
#[test]
fn the_page_says_why_it_is_not_saved() {
    let mut window = asks(vec![two_passwords()]);
    let number = window.number();
    window.answers(Side::Local);
    window.refresh();
    for trouble in save::tests::ALL {
        window.state.fail_save_for_test(trouble);
        window.refresh();
        if trouble == SaveTrouble::BothChanged {
            // That is what somebody has just decided.
            assert!(window.outcome() == Some(&Outcome::Saving));
            continue;
        }
        let helps = trouble.remedy().saving_again_helps();
        let expected = Outcome::NotSaved {
            says: save::not_saved(trouble, false).in_full(),
            again: helps.then(|| tr!("save.again")),
            trying: false,
        };
        assert!(window.outcome() == Some(&expected), "{trouble:?}");
        let elsewhere = window.vm.unsaved_beside_the_page();
        assert!(elsewhere.is_none(), "{trouble:?}: once is enough");
        assert_eq!(window.number(), number);
        assert!(window.vm.answering(Side::Remote).is_none());

        // One more try dims the button, and the reason stays.
        let (tries, sync) = (SaveStatus::Saving, SyncStatus::Idle);
        window.state.set_status_for_test(tries, sync);
        assert!(window.refresh().any(), "{trouble:?}");
        let Some(Outcome::NotSaved { says, trying, .. }) = window.outcome() else {
            panic!("{trouble:?}");
        };
        assert_eq!(*says, save::not_saved(trouble, false).in_full());
        assert!(*trying, "{trouble:?}");
    }
}

/// With the last answer it can turn out that the two copies do not go
/// together. Then nobody is asked any more, and the window says what the save
/// says.
#[test]
fn two_versions_that_do_not_go_together_are_no_question() {
    let mut window = asks(vec![two_passwords()]);
    let why = SaveTrouble::ChangedElsewhere;
    window.state.fail_save_for_test(why);
    window.decide(|all| all.questions.clear());
    assert!(window.vm.difference().is_none() && window.vm.all_decided().is_none());
    let unsaved = window.vm.unsaved_beside_the_page();
    assert_eq!(unsaved.map(|unsaved| unsaved.trouble), Some(why));
}

/// What is asked about the file is why nothing gets into it. The page says that
/// in its own words, so the line over the list does not say it once more, and
/// the foot does. Any other reason is said as everywhere.
#[test]
fn the_question_about_the_file_is_why_it_is_not_saved() {
    let mut window = asks(vec![two_passwords(), settings(false)]);
    window.decide(|all| all.other = Other::File);
    for (trouble, is_why) in [
        (SaveTrouble::BothChanged, true),
        (SaveTrouble::NoRoom, false),
    ] {
        window.state.fail_save_for_test(trouble);
        window.refresh();
        assert_eq!(window.vm.question_is_why(), is_why, "{trouble:?}");
        assert_eq!(window.vm.unsaved_beside_the_page().is_none(), is_why);
        assert_eq!(window.at_the_foot().as_deref(), Some("Not saved"));
    }
    window.state.fail_save_for_test(SaveTrouble::BothChanged);
    window.vm.close();
    window.refresh();
    assert!(!window.vm.question_is_why());
    assert!(window.vm.unsaved_beside_the_page().is_some());
}

/// The page says "Today", so it is built anew on another day, and in another
/// language.
#[test]
fn the_page_is_of_today() {
    let mut window = asks(vec![two_passwords()]);
    let says = |window: &Window| window.vm.difference().expect("a page").clone();
    let (before, number) = (says(&window), window.number());
    window.around.now += Duration::days(1);
    assert!(window.refresh().any());
    assert!(says(&window) != before);
    assert_eq!(window.number(), number, "it asks the same");
    let german = shown_in::with(Language::German, || {
        window.refresh();
        says(&window)
    });
    assert!(german != before);
}

#[derive(Clone, Debug)]
enum Turn {
    Down,
    Up,
    Eye(usize),
    Both,
    Answer(usize),
    Waits(u64),
    Search(bool),
    Back,
    Opens,
    /// The question at this place gets another one's sides.
    Changes(usize),
    Goes(usize),
}

fn a_turn() -> impl Strategy<Value = Turn> {
    prop_oneof![
        Just(Turn::Down),
        Just(Turn::Up),
        (0..2_usize).prop_map(Turn::Eye),
        Just(Turn::Both),
        (0..2_usize).prop_map(Turn::Answer),
        (1..70_u64).prop_map(Turn::Waits),
        any::<bool>().prop_map(Turn::Search),
        Just(Turn::Back),
        Just(Turn::Opens),
        (0..7_usize).prop_map(Turn::Changes),
        (0..7_usize).prop_map(Turn::Goes),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// Whatever somebody does: the page is about the row that is selected, only
    /// what was asked for shows and no longer than it may, nothing goes on
    /// showing for another question, and there is no answer nobody has given.
    /// Once the file has all answers nothing shows, wherever somebody is then,
    /// and on that page no row is selected.
    #[test]
    fn a_page_is_about_its_row(turns in prop::collection::vec(a_turn(), 1..40)) {
        let (_, questions) = one_of_each();
        let mut window = asks(questions);
        let mut now = Instant::now();
        let mut answers: Map<Thing, Side> = Map::new();
        // Until when each side of the page may show at the most.
        let mut until: [Option<Instant>; 2] = [None, None];
        let mut number = window.vm.difference_number();
        let mut seen: Option<TheQuestion> = window.vm.the_question();
        for turn in turns {
            let page = window.vm.difference().cloned();
            let mut is_the_same = true;
            match &turn {
                Turn::Down => window.vm.step(1),
                Turn::Up => window.vm.step(-1),
                Turn::Eye(at) => {
                    let showed = window.vm.shows_side(&What::Password, SIDES[*at], now);
                    window.vm.toggle_side(&What::Password, SIDES[*at], now);
                    until[*at] = (!showed).then_some(now + SHOWN_BY_BUTTON);
                }
                Turn::Both => {
                    window.vm.show_both_passwords(now);
                    for until in &mut until {
                        *until = (*until).max(Some(now + SHOWN_BY_KEY));
                    }
                }
                Turn::Answer(at) => {
                    window.answers(SIDES[*at]);
                    // After the last answer they are saved, and none counts.
                    let asks = page.as_ref().filter(|page| page.outcome.is_none());
                    if let Some(page) = asks {
                        is_the_same = answers.insert(page.thing.clone(), SIDES[*at]) == Some(SIDES[*at]);
                    }
                }
                Turn::Waits(time) => {
                    now += seconds(*time);
                    window.vm.end(now);
                }
                Turn::Search(is_on) => window.search(if *is_on { "mail" } else { "" }),
                Turn::Back => { window.vm.go_back(); }
                Turn::Opens => window.go_to_differences(),
                Turn::Changes(at) => {
                    let has_it = *at < window.to_decide().questions.len();
                    if has_it {
                        window.decide(|all| {
                            let thing = all.questions[*at].thing.clone();
                            all.questions[*at] = two_secrets();
                            all.questions[*at].thing = thing;
                        });
                        is_the_same = false;
                    }
                }
                Turn::Goes(at) => {
                    let has_it = *at < window.to_decide().questions.len();
                    if has_it {
                        window.decide(|all| {
                            let gone = all.questions.remove(*at);
                            all.answers.remove(&gone.thing);
                            answers.remove(&gone.thing);
                        });
                        is_the_same = false;
                    }
                }
            }
            window.refresh();
            prop_assert!(!window.refresh().any(), "a second look after {:?}", turn);

            let page = window.vm.difference().cloned();
            let is_apart = matches!(window.vm.apart(), Some(Apart::Differences(_)));
            let row = window.vm.selected().filter(|_| is_apart);
            let row = row.and_then(|key| window.vm.list()?.difference(key));
            let row = row.map(|row| row.line.thing.clone());
            prop_assert_eq!(page.as_ref().map(|page| page.thing.clone()), row);

            let is_another = window.vm.difference_number() != number;
            if is_another {
                until = [None, None];
            }
            number = window.vm.difference_number();
            for (at, side) in SIDES.into_iter().enumerate() {
                let shows = window.vm.shows_side(&What::Password, side, now);
                let may = until[at].is_some_and(|until| now < until);
                let has_one = page.as_ref().is_some_and(|page| {
                    // Of an entry one side has deleted there is one.
                    let mut once = page.once.iter().filter(|_| side == Side::Local);
                    if once.any(|one| one.what == What::Password) {
                        return true;
                    }
                    let field = page.fields.iter().find(|field| field.what == What::Password);
                    field.is_some_and(|field| {
                        field.sides.iter().any(|it| it.side == side && it.value == Value::Secret)
                    })
                });
                prop_assert_eq!(shows, may && has_one, "side {} after {:?}", at, turn);
            }

            let now_seen = window.vm.the_question();
            if !is_the_same && now_seen.is_some() {
                prop_assert!(now_seen != seen, "after {:?}", turn);
            }
            seen = now_seen;
            prop_assert!(window.to_decide().answers == answers);
            if let Some(page) = &page {
                let chosen = page.answers.iter().find(|answer| answer.chosen);
                let chosen = chosen.map(|answer| answer.side);
                prop_assert_eq!(chosen, answers.get(&page.thing).copied());
            }
        }

        if window.to_decide().questions.is_empty() {
            return Ok(());
        }
        window.answers_everything(Side::Local);
        window.is_saved();
        for back in [false, true] {
            if back {
                window.search("");
            }
            let is_apart = matches!(window.vm.apart(), Some(Apart::Differences(_)));
            prop_assert!(!is_apart || window.vm.selected().is_none());
            prop_assert!(window.vm.difference().is_none());
            prop_assert_eq!(window.shown_passwords(now), [false; 2]);
        }
    }
}
