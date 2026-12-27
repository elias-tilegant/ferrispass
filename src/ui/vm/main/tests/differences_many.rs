//! A hundred entries and more: the page before the first question, the secrets
//! that come first, and one answer for the rest.

use std::rc::Rc;

use proptest::prelude::*;

use super::super::differences::{DecidesAbout, GoesTo, LeadsTo, Overview};
use super::differences::{
    SECRET, a_folder, deleted, details, one_of_each, one_password, settings, two_passwords,
    two_secrets,
};
use super::differences_at_once::{another, window_with};
use super::*;
use crate::app::differences::made_up::MadeUp;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{
    Difference, Kind, Question, Reason, Thing, What, Which, Why,
};

/// So many secrets come first, and one more of them does not.
const FEW: usize = 20;

fn some(count: usize, of: &Question, name: &str) -> Vec<Question> {
    let all = 0..count;
    all.map(|at| another(of, &format!("{name} {at:04}")))
        .collect()
}

/// `passwords` entries with two passwords and `others` with two user names.
fn many(passwords: usize, others: usize) -> Vec<Question> {
    let mut all = some(others, &details(&["user"]), "Angabe");
    all.extend(some(passwords, &two_passwords(), "Passwort"));
    all
}

/// One an answer for all is never about: one side would be gone.
fn that_loses(mut question: Question) -> Question {
    question.other_stays.there = false;
    question
}

impl Window {
    fn overview(&self) -> Option<&Rc<Overview>> {
        self.vm.overview()
    }

    fn first_words(&self) -> [String; 3] {
        let page = self.overview().expect("the page");
        [&page.title, &page.says, &page.verb].map(|words| words.to_string())
    }

    fn counts(&self) -> Vec<String> {
        let kinds = self.overview().expect("the page").kinds.iter();
        kinds
            .map(|kind| format!("{} {}: {}", kind.number, kind.name, kind.why))
            .collect()
    }

    /// Return in the list. Does what the window does with it.
    fn goes_on(&mut self) {
        match self.vm.goes_on_to().expect("somewhere to go") {
            GoesTo::Row(key) => self.vm.pick(&key),
            GoesTo::AllAtOnce => self.vm.ask_about_all(),
        }
        self.refresh();
    }

    fn takes(&mut self, side: Side) {
        self.answers(side);
        self.refresh();
    }

    fn asks(&self) -> Option<String> {
        Some(self.vm.difference()?.name.to_string())
    }
}

/// The page says how many there are and how few somebody has to look at. It is
/// about no question, answers nothing and leads to the first password.
#[test]
fn many_begin_with_how_many_they_are() {
    let mut window = window_with(many(4, 5_008));
    assert_eq!(
        window.first_words(),
        [
            "5,012 entries are different",
            "You only have to look at 4 of them.",
            "Look at the passwords",
        ]
    );
    assert_eq!(
        window.counts(),
        [
            "4 Passwords: You only notice a wrong one when you sign in.",
            "5008 other details: You can answer these all at once afterwards.",
        ]
    );
    assert_eq!(window.vm.selected(), None);
    assert!(window.vm.difference().is_none() && window.vm.all_at_once().is_none());
    assert_eq!(window.vm.decides_about(), Some(DecidesAbout::Overview));
    assert!(!window.vm.offers_all_at_once(), "the passwords come first");
    assert!(!window.refresh().any(), "nothing is worked out twice");
    window.goes_on();
    assert_eq!(window.asks().as_deref(), Some("Passwort 0000"));
    assert!(window.overview().is_none());

    let german = shown_in::with(Language::German, || {
        let mut window = window_with(many(1, 5_011));
        window.refresh();
        window.first_words()
    });
    assert_eq!(
        german,
        [
            "5.012 Einträge unterscheiden sich",
            "Nur einen davon musst du dir ansehen.",
            "Passwort ansehen",
        ]
    );
}

/// With fewer than a hundred entries the place begins with a question, and one
/// answer for all is there from the start. Folders and settings count for
/// nothing here.
#[test]
fn ninety_nine_begin_with_a_question() {
    let mut questions = many(4, 95);
    questions.push(a_folder(|folder, side| folder.name = side.into()));
    questions.push(settings(true));
    let window = window_with(questions);
    assert!(window.overview().is_none());
    assert_eq!(window.asks().as_deref(), Some("Angabe 0000"));
    assert!(window.vm.offers_all_at_once());
}

/// Up to twenty secrets come first. With more, one answer is there from the
/// start, as it is without any, and the page says how many can have it.
#[test]
fn a_few_secrets_come_first_and_many_do_not() {
    let all = "You can answer all of them at once.";
    for (to_look_at, says, verb, leads_to) in [
        (0, all, "All at once…", LeadsTo::AllAtOnce),
        (
            1,
            "You only have to look at one of them.",
            "Look at the password",
            LeadsTo::TheFirst,
        ),
        (
            FEW,
            "You only have to look at 20 of them.",
            "Look at the passwords",
            LeadsTo::TheFirst,
        ),
        (FEW + 1, all, "All at once…", LeadsTo::AllAtOnce),
        (98, all, "All at once…", LeadsTo::AllAtOnce),
    ] {
        let mut window = window_with(many(to_look_at, 100 - to_look_at));
        assert_eq!(window.first_words()[1..], [says, verb], "{to_look_at}");
        let page = window.overview().expect("the page");
        assert_eq!(page.leads_to, leads_to, "{to_look_at}");
        let is_offered = leads_to == LeadsTo::AllAtOnce;
        assert_eq!(window.vm.offers_all_at_once(), is_offered, "{to_look_at}");
        window.goes_on();
        assert_eq!(
            window.vm.all_at_once().is_some(),
            is_offered,
            "{to_look_at}"
        );
        assert_eq!(window.vm.difference().is_none(), is_offered, "{to_look_at}");
        if is_offered {
            let page = window.vm.all_at_once().expect("the page");
            assert_eq!(page.title, "Answer all at once");
            let list = window.vm.differences().expect("the list");
            assert_eq!(list.at_once(), verb);
            let counted = page.kinds.iter().map(|kind| kind.number);
            let expected = [to_look_at, 100 - to_look_at].into_iter();
            assert!(counted.eq(expected.filter(|count| *count > 0)));
        }
    }
}

/// One answer for all that was there from the start does not go away again
/// because somebody has answered some of the secrets one by one.
#[test]
fn many_secrets_do_not_become_a_few() {
    let mut window = window_with(many(FEW + 2, 100));
    for _ in 0..3 {
        window.vm.step(1);
        window.refresh();
        assert!(window.asks().is_some_and(|of| of.starts_with("Passwort")));
        window.takes(Side::Local);
        assert!(window.vm.offers_all_at_once());
    }
    window.go_to_differences();
    let page = window.overview().expect("the page");
    assert_eq!(page.leads_to, LeadsTo::AllAtOnce);
    let kinds = window.counts();
    assert!(kinds[0].starts_with("19 Passwords") && kinds[1].starts_with("100 "));
}

/// Nobody has to find out which one works where only one side has a password.
/// It is a secret like others.
#[test]
fn a_password_on_one_side_is_not_to_be_tried() {
    let mut questions = many(0, 99);
    questions.push(another(&one_password(Side::Local), "Karte"));
    let window = window_with(questions);
    assert_eq!(window.first_words()[2], "Look at the secret");
    assert_eq!(window.counts()[0], "1 Secret: Password.");
}

/// A one-time key and a hidden field are secrets as well. The words speak of
/// passwords only while there is nothing else.
#[test]
fn other_secrets_come_first_as_well() {
    let mut pin = two_secrets();
    pin.differences.remove(0);
    let mut questions = many(1, 98);
    questions.push(another(&pin, "Karte"));
    let mut window = window_with(questions);
    assert_eq!(
        window.first_words()[1..],
        ["You only have to look at 2 of them.", "Look at the secrets"]
    );
    assert_eq!(
        window.counts(),
        [
            "1 Password: You only notice a wrong one when you sign in.",
            "1 other secret: PIN.",
            "98 other details: You can answer these all at once afterwards.",
        ]
    );
    for _ in 0..2 {
        window.goes_on();
        window.takes(Side::Local);
    }
    window.goes_on();
    let rest = window.vm.all_at_once().expect("the rest");
    assert_eq!(
        rest.about,
        "The 2 secrets are answered and stay as they are."
    );
}

/// What one answer can't be about is called by its name, and counts for what
/// somebody has to look at.
#[test]
fn the_others_are_called_by_their_names() {
    let mut questions = many(2, 200);
    questions.push(another(&deleted(true), "Filme"));
    questions.push(another(&that_loses(two_passwords()), "Bank"));
    let window = window_with(questions.clone());
    assert_eq!(window.first_words()[0], "204 entries are different");
    assert_eq!(
        window.first_words()[1],
        "You only have to look at 4 of them."
    );
    let kinds = window.counts();
    assert!(kinds[0].starts_with("3 Passwords") && kinds[1].starts_with("200 "));
    let apart = |window: &Window| {
        let page = window.overview().expect("the page");
        page.one_by_one.as_ref().map(|says| says.to_string())
    };
    assert!(apart(&window).is_some_and(|says| says.starts_with("Filme. Not everything")));

    questions.push(a_folder(|folder, side| folder.name = side.into()));
    let mut window = window_with(questions.clone());
    assert_eq!(
        window.first_words()[1],
        "You only have to look at 5 of them."
    );
    assert!(apart(&window).is_some_and(|says| says.starts_with("Filme and here. Not")));

    // So many are not only a few any more.
    questions.extend(some(16, &deleted(false), "Weg"));
    window = window_with(questions);
    assert_eq!(window.first_words()[1], "You have to look at 21 of them.");

    // Without a secret the page says how many can have one answer.
    let mut questions = many(0, 200);
    questions.extend(some(3, &deleted(false), "Weg"));
    let window = window_with(questions);
    assert_eq!(
        window.first_words()[1],
        "You can answer 200 of them at once."
    );
    assert!(apart(&window).is_some_and(|says| says.starts_with("Weg 0000, Weg 0001")));
}

/// How many there are, by the title and by the head of the list, how many have
/// to be looked at, and how many questions somebody goes through: a folder and
/// a setting count everywhere, and where one of them is open the title does not
/// speak of entries.
#[test]
fn a_folder_counts_like_an_entry() {
    let folders = |count| {
        let folder = a_folder(|folder, side| folder.name = side.into());
        (0..count).map(move |at| {
            let mut folder = folder.clone();
            (folder.name, folder.thing) =
                (format!("Ordner {at}"), Thing::Folder(uuid::Uuid::new_v4()));
            folder
        })
    };
    for (passwords, details, others, title, says) in [
        (
            0,
            100,
            0,
            "100 entries are different",
            "You can answer all of them at once.",
        ),
        (
            0,
            100,
            2,
            "102 differences",
            "You can answer 100 of them at once.",
        ),
        (
            2,
            98,
            2,
            "102 differences",
            "You only have to look at 4 of them.",
        ),
        (
            FEW,
            80,
            0,
            "100 entries are different",
            "You only have to look at 20 of them.",
        ),
        (
            FEW,
            80,
            1,
            "101 differences",
            "You have to look at 21 of them.",
        ),
    ] {
        let mut questions = many(passwords, details);
        questions.extend(folders(others));
        let all = questions.len();
        let mut window = window_with(questions);
        assert_eq!(window.first_words()[..2], [title, says]);
        assert_eq!(window.list().head.count, all, "{title}");
        let mut looked_at = 0;
        while window.to_decide().answers.len() < all {
            let page = window.vm.difference().cloned();
            if page.is_some_and(|page| page.answers.iter().all(|one| !one.chosen)) {
                looked_at += 1;
                window.takes(Side::Local);
            } else if window.vm.all_at_once().is_some() {
                window.takes(Side::Local);
            } else {
                window.goes_on();
            }
        }
        assert_eq!(looked_at, passwords + others, "{title}");
    }

    let mut questions = many(2, 100);
    questions.push(settings(true));
    let mut window = window_with(questions.clone());
    window.goes_on();
    window.takes(Side::Local);
    window.go_to_differences();
    assert_eq!(window.first_words()[0], "102 differences are still open");
    let german = shown_in::with(Language::German, || {
        window.refresh();
        let still_open = window.first_words()[0].clone();
        [window_with(questions).first_words()[0].clone(), still_open]
    });
    assert_eq!(
        german,
        ["103 Unterschiede", "102 Unterschiede sind noch offen"]
    );
}

/// Without two entries one answer could be about, the page would lead nowhere.
#[test]
fn where_each_has_to_be_looked_at_there_is_no_page() {
    let lost = that_loses(details(&["user"]));
    for others in [0, 1] {
        let mut questions = some(120, &lost, "Weg");
        questions.extend(many(4, others));
        let window = window_with(questions);
        assert!(window.overview().is_none(), "{others}");
        assert_eq!(window.asks().as_deref(), Some("Passwort 0000"));
        assert!(!window.vm.offers_all_at_once());
    }
}

/// From one password to the next, past the end of them to those before, and
/// after the last one to the page about the rest. It leaves their answers.
#[test]
fn after_the_passwords_comes_the_rest() {
    let mut window = window_with(many(3, 200));
    window.goes_on();
    window.vm.step(1);
    window.refresh();
    let mut asked = Vec::new();
    for side in [Side::Local, Side::Remote, Side::Local] {
        assert!(!window.vm.offers_all_at_once());
        asked.push(window.asks().expect("a question"));
        window.takes(side);
        let page = window.vm.difference().expect("the question").clone();
        let next = page.next.as_ref().expect("more to answer");
        let is_last = asked.len() == 3;
        assert_eq!(next.label == "Continue with the rest", is_last);
        assert_eq!(next.to == GoesTo::AllAtOnce, is_last);
        if !is_last {
            window.goes_on();
        }
    }
    assert_eq!(asked, ["Passwort 0001", "Passwort 0002", "Passwort 0000"]);
    assert!(window.vm.offers_all_at_once());
    let passwords = window.to_decide().answers;

    window.goes_on();
    let page = window.vm.all_at_once().expect("the rest");
    assert_eq!(page.title, "Answer the rest at once");
    // It is called the same over the list.
    let list = window.vm.differences().expect("the list");
    assert_eq!(list.at_once(), "The rest at once…");
    assert_eq!(
        page.about,
        "The 3 passwords are answered and stay as they are."
    );
    let kinds = page.kinds.iter();
    let kinds: Vec<String> = kinds
        .map(|kind| format!("{} {}: {}", kind.number, kind.name, kind.why))
        .collect();
    assert_eq!(kinds, ["200 other details: User name."]);
    assert_eq!(page.answers[0].label, "All 200 from this Mac");
    assert!(page.fate[1].ends_with("With this answer FerrisPass saves all 203."));
    assert!(window.vm.go_back());
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Passwort 0000"));

    // Whoever comes again finds the page before it, about what is open.
    window.go_to_differences();
    assert_eq!(
        window.first_words(),
        [
            "200 entries are still open",
            "You can answer all of them at once.",
            "The rest at once…",
        ]
    );
    window.goes_on();
    window.takes(Side::Remote);
    let answers = window.to_decide().answers;
    assert_eq!(answers.len(), 203);
    assert!(
        passwords
            .iter()
            .all(|(thing, side)| answers[thing] == *side)
    );
    assert!(window.overview().is_none() && window.vm.all_at_once().is_none());
}

/// Then comes what no single answer can be about, and one answer for the rest
/// is the last step. It saves all of them.
#[test]
fn what_is_left_out_comes_before_the_rest() {
    let left_out = || {
        let folder = |name: &str| {
            let mut folder = a_folder(|folder, side| folder.name = side.into());
            (folder.name, folder.thing) = (name.into(), Thing::Folder(uuid::Uuid::new_v4()));
            folder
        };
        [
            another(&deleted(true), "Filme"),
            another(&that_loses(details(&["user"])), "Radio"),
            folder("Haushalt"),
        ]
    };
    let answers_all = |window: &mut Window, begins: &str| {
        let mut asked = Vec::new();
        while let Some(name) = window.asks() {
            asked.push(name);
            assert!(asked.len() < 20, "{begins}: one after the other");
            window.takes(Side::Local);
            let next = window.vm.difference().and_then(|page| page.next.clone());
            let next = next.expect("it goes on");
            let is_last = next.to == GoesTo::AllAtOnce;
            assert_eq!(is_last, next.label == "Continue with the rest");
            window.goes_on();
        }
        assert!(
            window
                .vm
                .all_at_once()
                .expect("the rest")
                .stays_open
                .is_none()
        );
        window.takes(Side::Local);
        assert_eq!(window.to_decide().answers.len(), 106);
        asked
    };
    let questions = || {
        let mut questions = many(3, 100);
        let at = [0, 50, 100];
        for (at, question) in at.into_iter().zip(left_out()) {
            questions.insert(at, question);
        }
        questions
    };
    let passwords = ["Passwort 0000", "Passwort 0001", "Passwort 0002"];
    let others = ["Filme", "Radio", "Haushalt"];

    let mut window = window_with(questions());
    assert_eq!(
        window.first_words()[1],
        "You only have to look at 6 of them."
    );
    window.goes_on();
    let all = [&passwords[..], &others].concat();
    assert_eq!(answers_all(&mut window, "at the first"), all);

    // From the last of the others it goes to those above it, and then to the
    // passwords that were passed by.
    let mut window = window_with(questions());
    let vault = window.shown_vault();
    let folder = window.to_decide().questions[100].thing.clone();
    window.vm.go_to_differences(vault, Some(&folder));
    window.refresh();
    let all = [&["Haushalt", "Filme", "Radio"], &passwords[..]].concat();
    assert_eq!(answers_all(&mut window, "at the folder"), all);

    // A detail that somebody has picked goes on to the one beside it.
    let mut window = window_with(questions());
    let vault = window.shown_vault();
    let detail = window.to_decide().questions[60].thing.clone();
    window.vm.go_to_differences(vault, Some(&detail));
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0058"));
    window.takes(Side::Local);
    window.goes_on();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0059"));
}

/// Without a secret, and with more of them than somebody looks at, one answer
/// is there from the start. What it leaves out leads back to it.
#[test]
fn what_is_left_out_leads_to_one_answer_for_all() {
    for to_look_at in [0, FEW + 1] {
        let mut questions = many(to_look_at, 100);
        let lost = that_loses(details(&["user"]));
        questions.splice(5..5, some(2, &lost, "Weg"));
        let left_out = questions[5].thing.clone();
        let mut window = window_with(questions);
        let vault = window.shown_vault();
        window.vm.go_to_differences(vault, Some(&left_out));
        window.refresh();
        let mut goes_on = String::new();
        for name in ["Weg 0000", "Weg 0001"] {
            assert_eq!(window.asks().as_deref(), Some(name), "{to_look_at}");
            window.takes(Side::Local);
            let page = window.vm.difference().expect("the question");
            goes_on = page
                .next
                .as_ref()
                .expect("more to answer")
                .label
                .to_string();
            window.goes_on();
        }
        // It is called the same over the list.
        assert_eq!(goes_on, "All at once…", "{to_look_at}");
        let list = window.vm.differences().expect("the list");
        assert_eq!(list.at_once(), goes_on, "{to_look_at}");
        let page = window.vm.all_at_once().expect("the page");
        assert_eq!(page.title, "Answer all at once", "{to_look_at}");
        assert!(page.stays_open.is_none(), "{to_look_at}");
    }
}

/// Among more secrets than somebody looks at, the last one goes on to those
/// that were passed by, and not to a detail.
#[test]
fn a_secret_leads_to_the_next_secret() {
    let mut window = window_with(many(FEW + 1, 100));
    let last = window
        .to_decide()
        .questions
        .last()
        .map(|one| one.thing.clone());
    let vault = window.shown_vault();
    window.vm.go_to_differences(vault, last.as_ref());
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Passwort 0020"));
    window.takes(Side::Local);
    window.goes_on();
    assert_eq!(window.asks().as_deref(), Some("Passwort 0000"));
}

/// One detail that is left has no answer with others, so the last password
/// leads to its question.
#[test]
fn a_single_one_that_is_left_is_a_question() {
    let mut window = window_with(many(1, 100));
    let details = window.to_decide().questions[..99].to_vec();
    window.decide(|all| {
        let answered = details.iter().map(|one| (one.thing.clone(), Side::Local));
        all.answers = answered.collect();
    });
    assert_eq!(window.asks().as_deref(), Some("Passwort 0000"));
    window.takes(Side::Local);
    window.goes_on();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0099"));
}

/// With fewer entries each leads to the one beside it, as in any list.
#[test]
fn among_a_few_nothing_has_its_turn() {
    let mut questions = many(1, 20);
    questions.splice(5..5, some(1, &that_loses(details(&["user"])), "Weg"));
    let left_out = questions[5].thing.clone();
    let mut window = window_with(questions);
    let vault = window.shown_vault();
    window.vm.go_to_differences(vault, Some(&left_out));
    window.refresh();
    window.takes(Side::Local);
    window.goes_on();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0005"));
}

/// Whoever goes through the rest one by one after the passwords is led from
/// one to the next, and not to the answer for all after each of them.
#[test]
fn the_rest_can_be_answered_one_by_one() {
    let mut window = window_with(many(1, 200));
    window.goes_on();
    window.takes(Side::Local);
    window.vm.step(1);
    window.refresh();
    for at in 0..2 {
        assert_eq!(window.asks(), Some(format!("Angabe {at:04}")));
        window.takes(Side::Remote);
        window.goes_on();
    }
    assert!(window.vm.offers_all_at_once() && window.vm.all_at_once().is_none());
}

/// A password that is another one by now has no answer any more. Until it has
/// one, nothing is offered for the rest, and the page about it is gone.
#[test]
fn a_password_that_is_open_again_comes_first_again() {
    let mut window = window_with(many(2, 200));
    window.goes_on();
    window.takes(Side::Local);
    window.goes_on();
    window.takes(Side::Local);
    let last = window.vm.selected().cloned();
    window.goes_on();
    assert!(window.vm.all_at_once().is_some());
    let thing = window.to_decide().answers.into_keys().next();
    let thing = thing.expect("an answer");
    window.decide(|all| {
        all.answers.remove(&thing);
    });
    assert!(window.vm.all_at_once().is_none() && !window.vm.offers_all_at_once());
    assert_eq!(window.first_words()[0], "201 entries are still open");
    assert_eq!(
        window.first_words()[1],
        "You only have to look at one of them."
    );
    assert_ne!(window.vm.selected().cloned(), last);
}

/// Back from the page for all of them leads to this one, if somebody came from
/// it, and from here out of the place. A row ends it, and a search does not.
#[test]
fn it_is_there_while_nothing_is_selected() {
    let mut window = window_with(many(0, 100));
    window.goes_on();
    assert!(window.vm.all_at_once().is_some() && window.overview().is_none());
    assert!(window.vm.go_back());
    window.refresh();
    assert!(window.overview().is_some());

    window.search("nhp");
    assert!(window.overview().is_none() && window.vm.decides_about().is_none());
    window.search("");
    assert!(window.overview().is_some());

    window.vm.step(1);
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0000"));
    window.search("nhp");
    window.search("");
    assert_eq!(window.asks().as_deref(), Some("Angabe 0000"));

    window.go_to_differences();
    assert!(window.overview().is_some(), "a second visit begins with it");
    window.vm.go_to_security();
    window.refresh();
    assert!(window.overview().is_none());
    assert!(window.vm.go_back());
    window.refresh();
    assert!(window.overview().is_some());
    assert!(window.vm.go_back());
    window.refresh();
    assert_eq!(window.vm.apart(), None);
}

/// A sync can take away what was there before the page for all of them: the
/// hundredth entry, or the one somebody came from. Then the first question
/// comes up, and the page is never empty.
#[test]
fn back_leads_to_a_question_if_what_was_before_is_gone() {
    let mut window = window_with(many(0, 100));
    window.goes_on();
    window.decide(|all| drop(all.questions.remove(0)));
    assert!(window.vm.all_at_once().is_some());
    assert!(window.vm.go_back());
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0001"));

    let mut window = window_with(many(0, 10));
    window.vm.step(1);
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0001"));
    window.vm.ask_about_all();
    window.refresh();
    window.decide(|all| drop(all.questions.remove(1)));
    assert!(window.vm.all_at_once().is_some());
    assert!(window.vm.go_back());
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0000"));
}

/// Whoever comes from an entry sees the question about it.
#[test]
fn a_way_to_one_question_leads_there() {
    let mut window = window_with(many(4, 200));
    let thing = window.to_decide().questions[7].thing.clone();
    let vault = window.shown_vault();
    window.vm.go_to_differences(vault, Some(&thing));
    window.refresh();
    assert_eq!(window.asks().as_deref(), Some("Angabe 0007"));
    // It is gone by itself. The one beside it is asked, and not all of them.
    window.decide(|all| all.questions.retain(|one| one.thing != thing));
    assert_eq!(window.asks().as_deref(), Some("Angabe 0008"));
}

/// The reason stands there only if it is one for all of them.
#[test]
fn why_there_are_so_many() {
    let with = |reason: Option<Reason>, other: Option<Reason>| {
        let mut questions = many(0, 150);
        for (at, question) in questions.iter_mut().enumerate() {
            let reason = if at == 100 { other } else { reason };
            let times = question.content.expect("a reason").times;
            question.content = reason.map(|reason| Why { reason, times });
        }
        let window = window_with(questions);
        let page = window.overview().expect("the page");
        page.why_so_many.as_ref().map(|says| says.to_string())
    };
    let of_all = |reason| with(Some(reason), Some(reason));
    let cannot_tell = "So FerrisPass can’t tell what is newer.";
    for (reason, says) in [
        (
            Reason::Future(Which::There),
            "In iCloud Drive all of them are dated in the future.",
        ),
        (
            Reason::Future(Which::BothSides),
            "On both sides all of them are dated in the future.",
        ),
        (
            Reason::NoTime(Which::Here),
            "On this Mac none of them has a time.",
        ),
        (
            Reason::SameTime,
            "All of them have the same time on both sides.",
        ),
    ] {
        assert_eq!(of_all(reason), Some(format!("{says} {cannot_tell}")));
        let another = Some(Reason::Future(Which::Here));
        assert_eq!(with(Some(reason), another), None, "{reason:?}");
        assert_eq!(with(Some(reason), None), None, "{reason:?}");
    }
    assert_eq!(of_all(Reason::BothChanged), None);
    assert_eq!(of_all(Reason::StillOpen), None);
    assert_eq!(with(None, None), None);

    // It is said of the folders as well, since the title counts them.
    let why = |of: Reason| {
        let mut questions = many(0, 100);
        questions.push(a_folder(|folder, side| folder.name = side.into()));
        for question in &mut questions {
            let is_entry = matches!(question.thing, Thing::Entry(_));
            let reason = if is_entry { Reason::SameTime } else { of };
            question.content.as_mut().expect("a reason").reason = reason;
        }
        let window = window_with(questions);
        window.overview().expect("the page").why_so_many.is_some()
    };
    assert!(why(Reason::SameTime) && !why(Reason::BothChanged));
}

/// The page names entries and details, and no value. A log gets numbers.
#[test]
fn it_says_no_secret() {
    let mut questions = many(1, 100);
    questions.push(another(&two_secrets(), "Buchladen"));
    questions.push(another(&deleted(true), "Filme"));
    let window = window_with(questions);
    let Overview {
        title,
        says,
        verb,
        leads_to: _,
        kinds,
        one_by_one,
        why_so_many,
    } = &**window.overview().expect("the page");
    let mut said = vec![title, says, verb];
    said.extend(kinds.iter().flat_map(|kind| [&kind.name, &kind.why]));
    said.extend(one_by_one);
    said.extend(why_so_many);
    assert!(said.iter().any(|text| text.contains("Filme")));
    assert!(!said.iter().any(|text| text.contains(SECRET)));
    let printed = format!("{:?} {:?}", window.overview(), window.vm);
    for name in ["Filme", "Buchladen", SECRET] {
        assert!(!printed.contains(name));
    }
}

/// What a page is made of holds the name of the next entry and of the vault.
#[test]
fn a_verb_that_goes_on_does_not_print_a_name() {
    let mut window = window_with(some(3, &two_passwords(), "Buchladen"));
    window.takes(Side::Local);
    let page = window.vm.difference().expect("the question");
    let next = page.next.as_ref().expect("more to answer");
    assert_eq!(next.label, "Continue with Buchladen 0001");
    let printed = format!("{next:?} {:?}", window.vm);
    assert!(!printed.contains("Buchladen"));
}

/// Other programs put fields of their own into every entry, and each can have
/// another name. The page counts them and is there at once.
#[test]
fn thousands_of_names_are_counted_at_once() {
    let mut questions = many(0, 5_000);
    for (at, question) in questions.iter_mut().enumerate() {
        let one = question.differences[0].clone();
        let fields = (0..8).map(|field| Difference {
            what: What::Own(format!("Feld {at} {field}").into()),
            ..one.clone()
        });
        question.differences = fields.collect();
    }
    let started = std::time::Instant::now();
    let mut window = window_with(questions);
    assert_eq!(
        window.counts(),
        ["5000 Details: Feld 0 0, Feld 0 1, Feld 0 2 and 39,997 more."]
    );
    window.vm.step(1);
    window.refresh();
    window.takes(Side::Local);
    assert!(started.elapsed().as_secs() < 2);
}

/// Which of the made-up questions a place holds, and whether it has an answer.
fn a_question() -> impl Strategy<Value = (usize, bool)> {
    (0..7_usize, prop::bool::weighted(0.2))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Whatever is open: the page is there only with a hundred entries and
    /// more, its numbers add up to all of them, one answer for all never covers
    /// a secret that should have come first or something that would be gone, and
    /// each step leads to something that is open.
    #[test]
    fn the_numbers_add_up(
        others in 0..130_usize,
        some in prop::collection::vec(a_question(), 0..45),
        answered in prop::collection::vec(any::<bool>(), 0..60),
    ) {
        let made = [
            two_passwords(),
            two_secrets(),
            that_loses(two_passwords()),
            details(&["user"]),
            that_loses(details(&["notes"])),
            deleted(true),
            one_of_each().1.remove(5),
        ];
        let mut questions = many(0, others);
        let mut answers = HashMap::new();
        for (question, is_answered) in questions.iter().zip(answered) {
            if is_answered {
                answers.insert(question.thing.clone(), Side::Local);
            }
        }
        for (of, is_answered) in some {
            let mut question = another(&made[of], "Eins");
            if !matches!(made[of].thing, Thing::Entry(_)) {
                question.thing = Thing::Folder(uuid::Uuid::new_v4());
            }
            if is_answered {
                answers.insert(question.thing.clone(), Side::Local);
            }
            questions.push(question);
        }
        prop_assume!(!questions.is_empty());
        let is_entry = |one: &&Question| matches!(one.thing, Thing::Entry(_));
        let is_secret = |one: &&Question| one.kind() == Kind::Secret;
        let is_many = questions.iter().filter(is_entry).count() >= 100;
        let few = questions.iter().filter(is_secret).count() <= FEW;
        // The first number in a sentence.
        let number = |words: &str| -> Option<usize> {
            let word = words.split(' ').find(|word| word.parse::<usize>().is_ok());
            word?.parse().ok()
        };
        // How many have to be looked at, and how many questions came since.
        let mut way: Option<(usize, usize)> = None;

        let mut window = window_with(questions.clone());
        window.decide(|all| all.answers = answers);
        window.go_to_differences();
        for step in 0..60 {
            let open = |window: &Window| -> Vec<Question> {
                let MadeUp { questions, answers, .. } = window.to_decide();
                let open = questions.into_iter();
                open.filter(|one| !answers.contains_key(&one.thing)).collect()
            };
            let left = open(&window);
            let entries = left.iter().filter(is_entry).count();
            let secrets = left.iter().filter(is_secret).count();
            let waits = is_many && few && secrets > 0;
            let can = left.iter().filter(|one| one.loses_nothing());
            let can = can.filter(|one| !waits || !is_secret(one)).count();
            prop_assert_eq!(window.vm.offers_all_at_once(), !waits && can > 1, "{}", step);
            if step == 0 {
                prop_assert_eq!(window.overview().is_some(), entries >= 100 && can > 1);
            }
            if let Some(page) = window.overview() {
                let counted: usize = page.kinds.iter().map(|kind| kind.number).sum();
                prop_assert!(counted <= entries);
                prop_assert_eq!(counted < left.len(), page.one_by_one.is_some());
                let leads = if waits { LeadsTo::TheFirst } else { LeadsTo::AllAtOnce };
                prop_assert_eq!(page.leads_to, leads);
                prop_assert_eq!(number(&page.title), Some(left.len()));
                prop_assert_eq!(page.title.contains("entries"), entries == left.len());
                let looked_at = left.len() - can;
                let says = match looked_at {
                    0 => None,
                    // "Only one of them."
                    1 if waits => None,
                    many if waits => Some(many),
                    _ => Some(can),
                };
                prop_assert_eq!(number(&page.says), says);
                prop_assert_eq!(page.says.contains("all of them"), looked_at == 0);
                way = waits.then_some((looked_at, 0));
                window.goes_on();
                prop_assert!(window.overview().is_none());
                continue;
            }
            if let Some(page) = window.vm.all_at_once() {
                let counted: usize = page.kinds.iter().map(|kind| kind.number).sum();
                prop_assert_eq!(counted, can);
                if let Some((looked_at, came)) = way.take() {
                    prop_assert_eq!(came, looked_at);
                }
                window.takes(Side::Remote);
                prop_assert_eq!(open(&window).len(), left.len() - can);
                continue;
            }
            let Some(thing) = window.vm.difference().map(|page| page.thing.clone()) else {
                prop_assert!(false, "nothing is on the page");
                return Ok(());
            };
            let asked = questions.iter().find(|one| one.thing == thing);
            prop_assert!(!waits || asked.is_some_and(|one| is_secret(&one)));
            if let Some((_, came)) = &mut way {
                *came += 1;
            }
            let has_its_turn = asked.is_some_and(|one| !one.loses_nothing() || few && is_secret(&one));
            window.takes(Side::Remote);
            let open_now = open(&window);
            let leads_to_all = window.vm.goes_on_to() == Some(GoesTo::AllAtOnce);
            if leads_to_all {
                prop_assert!(is_many && open_now.iter().all(Question::loses_nothing), "it is the last step");
            } else if is_many && has_its_turn && open_now.len() > 1 {
                let is_left = |one: &Question| !one.loses_nothing() || few && is_secret(&one);
                prop_assert!(open_now.iter().any(is_left), "nothing else is left");
            }
            match window.vm.goes_on_to() {
                Some(_) => window.goes_on(),
                None => {
                    prop_assert!(open(&window).is_empty());
                    return Ok(());
                }
            }
        }
    }
}
