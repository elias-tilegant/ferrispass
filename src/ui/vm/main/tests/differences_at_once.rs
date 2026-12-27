//! One answer for all open entries: what it covers, what it leaves alone and
//! what the page says about both.

use uuid::Uuid;

use super::super::differences::{AllAtOnce, Other};
use super::apart::one_vault;
use super::differences::{
    SECRET, a_folder, details, one_of_each, one_password, two_passwords, two_secrets,
};
use super::differences_list::asked;
use super::*;
use crate::app::differences::Phase;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing};

/// The same question about another entry.
pub(super) fn another(question: &Question, name: &str) -> Question {
    let mut question = question.clone();
    question.thing = Thing::Entry(Uuid::new_v4());
    question.name = name.into();
    question
}

pub(super) fn window_with(questions: Vec<Question>) -> Window {
    let (document, _) = one_of_each();
    let mut window = open(document);
    window.is_asked(questions);
    window.go_to_differences();
    window
}

impl Window {
    fn asks_about_all(&mut self) {
        self.vm.ask_about_all();
        self.refresh();
    }

    fn all(&self) -> Option<&AllAtOnce> {
        self.vm.all_at_once().map(|page| &**page)
    }

    /// The names on the rows the page is about.
    fn meant(&self) -> Vec<String> {
        let rows = self.list().items.iter().filter_map(|item| match item {
            ListItem::Difference(row) if row.is_meant => Some(row.line.name.to_string()),
            _ => None,
        });
        rows.collect()
    }

    /// The number, the name and the reason of each kind.
    fn kinds(&self) -> Vec<String> {
        let kinds = self.all().expect("the page").kinds.iter();
        let says = |number, name: &str, why: &str| format!("{number} {name}: {why}");
        kinds
            .map(|kind| says(kind.number, &kind.name, &kind.why))
            .collect()
    }
}

/// The page counts what it is about and says what it leaves open. Whoever
/// comes to it has answered nothing.
#[test]
fn the_page_says_what_one_answer_is_about() {
    let mut window = asked();
    window.go_to_differences();
    assert!(window.vm.offers_all_at_once());
    window.asks_about_all();
    assert_eq!(window.vm.selected(), None);
    assert!(window.to_decide().answers.is_empty());
    assert_eq!(window.meant(), ["Buchladen", "NHP 100", "NHP 100"]);
    assert_eq!(
        window.kinds(),
        ["3 Passwords: FerrisPass can’t tell which ones work."]
    );
    let page = window.all().expect("the page");
    assert_eq!(
        page.about,
        "This is about the 3 entries that are marked in the list."
    );
    assert_eq!(page.asks, "Which passwords should stay?");
    assert_eq!(
        page.stays_open.as_deref(),
        Some(
            "Filme, Mail, Haushalt and 1 more. Not everything you don’t take there stays under \
              “Earlier versions”, so FerrisPass asks separately."
        )
    );
    let answers = page.answers.each_ref();
    assert_eq!(
        answers.map(|answer| answer.label.as_ref()),
        ["All 3 from this Mac", "All 3 from iCloud Drive"]
    );
    assert_eq!(
        page.fate.join(" "),
        "What you don’t take stays with its entry under “Earlier versions”. All answers \
         are saved after the last one. Until then you can change all of them."
    );
}

/// A folder, a setting, an entry that was deleted and one that lies in two
/// folders are asked about one at a time, even if both sides of it stay.
#[test]
fn one_answer_is_never_about_these() {
    let (_, mut each) = one_of_each();
    let mut moved = two_passwords();
    moved.place = moved.content;
    assert!(moved.place.is_some());
    each.push(moved);
    for question in &mut each {
        question.other_stays.here = true;
        question.other_stays.there = true;
    }
    let is_meant: Vec<bool> = each.iter().map(Question::loses_nothing).collect();
    let passwords = [true, false, false, true, true];
    assert_eq!(is_meant, [&passwords[..], &[false, false, false]].concat());
}

/// A folder that stays open has its reason. When nothing does, the answer is
/// the last one, and nothing can be changed after it.
#[test]
fn the_last_answer_is_said_to_be_the_last() {
    let passwords = ["Eins", "Zwei"].map(|name| another(&two_passwords(), name));
    let mut all = passwords.to_vec();
    let mut window = window_with(all.clone());
    window.asks_about_all();
    let page = window.all().expect("the page");
    assert_eq!(page.stays_open, None);
    assert_eq!(
        page.fate.join(" "),
        "What you don’t take stays with its entry under “Earlier versions”. With this answer \
         FerrisPass saves all 2."
    );
    let mut folder = a_folder(|folder, side| folder.name = side.into());
    all.push(folder.clone());
    let mut window = window_with(all.clone());
    window.asks_about_all();
    let page = window.all().expect("the page");
    let why = page.stays_open.as_deref().expect("the folder");
    assert_eq!(
        why,
        "The folder “here”. Folders have no earlier versions, so FerrisPass asks about it on its own."
    );
    // Of a folder one side has deleted something else is asked.
    folder.deleted = one_of_each().1[1].deleted;
    assert!(folder.deleted.is_some());
    all[2] = folder;
    let mut window = window_with(all);
    window.asks_about_all();
    let page = window.all().expect("the page");
    let why = page.stays_open.as_deref().expect("the folder");
    assert!(why.starts_with("here. Not everything you don’t take"));
}

/// A password, another secret and everything else are counted apart, each
/// entry once. What differs is called by its names, the one most of them have
/// first.
#[test]
fn the_kinds_are_counted_apart() {
    let password = two_passwords();
    let both = two_secrets();
    let mut pin = both.clone();
    pin.differences.remove(0);
    let user = details(&["user"]);
    let user_and_notes = details(&["user", "notes"]);
    let of = |questions: &[&Question]| {
        let all = questions.iter().map(|question| another(question, "One"));
        let mut window = window_with(all.collect());
        window.asks_about_all();
        window.kinds()
    };
    assert_eq!(
        of(&[&password, &both, &pin, &user_and_notes, &user]),
        [
            "2 Passwords: FerrisPass can’t tell which ones work.",
            "1 other secret: PIN.",
            "2 other details: User name and Notes.",
        ]
    );
    assert_eq!(of(&[&pin, &pin]), ["2 Secrets: PIN."]);
    assert_eq!(of(&[&user, &user]), ["2 Details: User name."]);
    // What most of them have comes first.
    let notes = details(&["notes"]);
    assert_eq!(
        of(&[&user_and_notes, &notes]),
        ["2 Details: Notes and User name."]
    );
    assert_eq!(
        of(&[&password, &user]),
        [
            "1 Password: FerrisPass can’t tell which one works.",
            "1 other detail: User name.",
        ]
    );
}

/// Of a password that only one side has nobody can say "which one works". It is
/// one more secret that differs, and its name says which.
#[test]
fn a_password_on_one_side_is_no_two() {
    let of = |questions: &[&Question]| {
        let all = questions.iter().map(|question| another(question, "One"));
        let mut window = window_with(all.collect());
        window.asks_about_all();
        window.kinds()
    };
    let (here, there) = (one_password(Side::Local), one_password(Side::Remote));
    assert_eq!(of(&[&here, &there]), ["2 Secrets: Password."]);
    assert_eq!(
        of(&[&two_passwords(), &here]),
        [
            "1 Password: FerrisPass can’t tell which one works.",
            "1 other secret: Password.",
        ]
    );
}

/// The question speaks of passwords only while nothing else differs.
#[test]
fn it_is_asked_about_what_differs() {
    let of = |questions: [Question; 2]| {
        let all = questions.iter().map(|question| another(question, "One"));
        let mut window = window_with(all.collect());
        window.asks_about_all();
        window.all().expect("the page").asks.clone()
    };
    let details = || details(&["user"]);
    assert_eq!(
        of([two_passwords(), two_passwords()]),
        "Which passwords should stay?"
    );
    for others in [
        [two_passwords(), details()],
        [two_passwords(), two_secrets()],
        [details(), details()],
        [two_passwords(), one_password(Side::Local)],
    ] {
        assert_eq!(of(others), "Which details should stay?");
    }
}

/// With one entry there is nothing to do at once, and one answer for many is
/// never about something that would be gone.
#[test]
fn it_is_offered_only_where_nothing_is_lost() {
    let entry = |name: &str| another(&two_passwords(), name);
    let keeps = |name: &str, here: bool, there: bool| {
        let mut question = entry(name);
        question.other_stays.here = here;
        question.other_stays.there = there;
        question
    };
    for (case, others, offered) in [
        ("one entry", vec![], 0),
        ("two", vec![entry("Zwei")], 2),
        ("one side goes", vec![keeps("Zwei", false, true)], 0),
        ("the other side goes", vec![keeps("Zwei", true, false)], 0),
        (
            "two of three keep both",
            vec![keeps("Zwei", false, false), entry("Drei")],
            2,
        ),
    ] {
        let mut questions = vec![entry("Eins")];
        questions.extend(others);
        let mut window = window_with(questions);
        assert_eq!(window.vm.offers_all_at_once(), offered > 0, "{case}");
        assert_eq!(window.meant().len(), offered, "{case}");
        window.asks_about_all();
        assert_eq!(window.all().is_some(), offered > 0, "{case}");
        assert_eq!(window.vm.selected().is_none(), offered > 0, "{case}");
    }
}

/// Whichever questions have an answer already, one for all is about the open
/// entries that lose nothing. The others keep the answer they had, or none,
/// and one of the open ones is asked next.
#[test]
fn an_answer_for_all_changes_no_other() {
    let mut window = asked();
    window.go_to_differences();
    let questions = window.to_decide().questions.clone();
    let is_free = |question: &Question| {
        matches!(question.thing, Thing::Entry(_)) && question.deleted.is_none()
    };
    for answered in 0..1_u32 << questions.len() {
        let mut before = HashMap::new();
        for (at, question) in questions.iter().enumerate() {
            if answered >> at & 1 == 1 {
                before.insert(question.thing.clone(), Side::Local);
            }
        }
        window.decide(|all| {
            all.answers = before.clone();
            all.phase = Phase::Asking;
        });
        window.vm.pick_first();
        window.refresh();
        window.asks_about_all();
        if window.all().is_some() {
            window.answers(Side::Remote);
        }
        window.refresh();
        let open = questions
            .iter()
            .filter(|question| !before.contains_key(&question.thing) && is_free(question));
        let mut expected = before.clone();
        if open.clone().count() > 1 {
            expected.extend(open.map(|question| (question.thing.clone(), Side::Remote)));
        }
        let after = window.to_decide().answers;
        assert!(after == expected, "{answered:b}");
        assert!(window.all().is_none());
        let next = window.vm.difference().expect("a question is on the page");
        let is_open = !expected.contains_key(&next.thing);
        let was_asked = expected.len() > before.len();
        let is_left = expected.len() < questions.len();
        assert!(!was_asked || is_open == is_left, "{answered:b}");
    }
}

/// Others get the answers of a shared vault, and only of one. With an account that
/// may only read they stay on this Mac. Both can come out while the page is there.
#[test]
fn a_page_says_who_gets_the_answers() {
    let names = ["Kino", "Mail"];
    for count in 1..=names.len() {
        let (mut window, vault) = one_vault("only reads", &["Buchladen"]);
        let questions = names[..count].iter();
        window.is_asked(
            questions
                .map(|name| another(&two_passwords(), name))
                .collect(),
        );
        window.go_to_differences();
        window.asks_about_all();
        assert_eq!(window.all().is_some(), count > 1);
        let is_for_everyone = |window: &Window| {
            let one = || window.vm.difference()?.saved.clone();
            let all = window.all().map(|page| page.fate[1].clone());
            let says = all.or_else(one).expect("when it is saved");
            says.contains("for everyone in “only reads”")
        };
        assert!(is_for_everyone(&window), "{count}");
        let path = window.state.open_vault_path(vault).expect("it is open");
        let path = path.to_path_buf();
        // Microsoft says who gets to the file after the unlock.
        AppState::share_no_more_for_test(&path);
        assert!(window.refresh().any(), "{count}");
        assert!(!is_for_everyone(&window), "{count}");
        AppState::share_for_test(&path);
        assert!(window.refresh().any(), "{count}");
        assert!(is_for_everyone(&window), "{count}");

        window.state.may_only_read_for_test(&path);
        assert!(window.refresh().any(), "{count}");
        assert!(!is_for_everyone(&window), "{count}");
    }
}

/// Back leads to the question somebody came from, and from there to what was
/// before. A row in the list leads to its question.
#[test]
fn the_page_leads_back_to_where_somebody_was() {
    let mut window = asked();
    window.go_to_differences();
    window.vm.pick_last();
    window.refresh();
    let last = window.vm.selected().cloned();
    window.asks_about_all();
    assert!(window.vm.go_back());
    window.refresh();
    assert_eq!(window.vm.selected().cloned(), last);
    assert!(window.vm.all_at_once().is_none());

    window.asks_about_all();
    window.vm.step(1);
    window.refresh();
    assert_eq!(window.vm.selected(), window.list().keys().next());
    assert!(window.vm.all_at_once().is_none());
    assert!(window.vm.go_back(), "what was before the place");
    window.refresh();
    assert_eq!(window.vm.apart(), None);
}

/// Another place, a lock and a second visit begin with a question.
#[test]
fn the_page_does_not_come_back_by_itself() {
    let mut window = asked();
    for leaves in ["another page", "a place", "the same page", "a lock"] {
        window.go_to_differences();
        window.asks_about_all();
        assert!(window.all().is_some(), "{leaves}");
        match leaves {
            "another page" => window.vm.go_to_security(),
            "a place" => window.vm.go_to(Place::Favorites),
            "a lock" => {
                window.vm.close();
                assert!(
                    window.vm.care.at_once.is_none(),
                    "it has words of the vault"
                );
            }
            _ => {}
        }
        window.refresh();
        if leaves != "the same page" {
            assert!(window.vm.care.at_once.is_none(), "{leaves}: nothing of it");
        }
        window.go_to_differences();
        assert!(window.all().is_none(), "{leaves}");
        assert!(window.vm.difference().is_some(), "{leaves}");
    }
}

/// Everything can be decided on the other side while somebody is at the page.
/// It leads back to "Security", and nothing is left of it.
#[test]
fn the_page_goes_when_all_is_decided() {
    let mut window = asked();
    window.vm.go_to_security();
    window.refresh();
    window.go_to_differences();
    window.asks_about_all();
    assert!(window.all().is_some());
    window.decide(|all| all.questions.clear());
    window.refresh();
    assert_eq!(window.vm.apart(), Some(Apart::Security));
    assert!(
        window.vm.care.at_once.is_none(),
        "it has words of the vault"
    );
}

/// A search goes through the vault, and the page is there again after it.
#[test]
fn a_search_comes_back_to_the_page() {
    let mut window = asked();
    window.go_to_differences();
    window.asks_about_all();
    for query in ["nhp", "no such entry"] {
        window.search(query);
        assert!(window.all().is_none() && window.vm.the_question().is_none());
        assert!(!window.vm.offers_all_at_once());
    }
    window.answers(Side::Local);
    assert!(window.to_decide().answers.is_empty(), "it is not there");
    window.search("");
    assert!(window.all().is_some());
    assert_eq!(window.vm.selected(), None);
}

/// What changes meanwhile changes the page. Without anything left that one
/// answer could be about, a question is there in its place.
#[test]
fn the_page_goes_by_what_is_open() {
    let mut window = asked();
    window.go_to_differences();
    window.asks_about_all();
    let before = window.vm.the_question();
    window.decide(|all| all.other = Other::File);
    let page = window.all().expect("the page");
    assert_eq!(page.answers[1].label, "All 3 from the file");
    assert!(
        before != window.vm.the_question(),
        "a press meant the other"
    );
    assert!(!window.refresh().any(), "nothing is worked out twice");
    let german = shown_in::with(Language::German, || {
        assert!(window.refresh().any(), "another language is another page");
        window.all().expect("the page").answers[1].label.clone()
    });
    assert_eq!(german, "Alle 3 aus der Datei");
    window.refresh();

    let things: Vec<Thing> = window
        .to_decide()
        .questions
        .iter()
        .map(|it| it.thing.clone())
        .collect();
    window.decide(|all| {
        all.answers
            .extend(things.iter().take(5).map(|it| (it.clone(), Side::Local)))
    });
    assert!(window.all().is_none());
    assert!(window.vm.difference().is_some());
}

/// The page names details and entries, and no value. A log gets numbers.
#[test]
fn the_page_says_no_secret() {
    let mut folder = a_folder(|folder, side| folder.name = side.into());
    folder.name = "Haushalt".into();
    let mut window = window_with(vec![
        another(&two_secrets(), "Buchladen"),
        another(&details(&["user"]), "Filme"),
        folder,
    ]);
    window.asks_about_all();
    let AllAtOnce {
        title,
        about,
        kinds,
        stays_open,
        asks,
        answers,
        fate,
    } = window.all().expect("the page");
    let mut said = vec![title, about, asks];
    said.extend(kinds.iter().flat_map(|kind| [&kind.name, &kind.why]));
    said.extend(stays_open);
    said.extend(
        answers
            .iter()
            .flat_map(|answer| [&answer.label, &answer.says]),
    );
    said.extend(fate);
    assert!(said.iter().any(|text| text.contains("Haushalt")));
    assert!(!said.iter().any(|text| text.contains(SECRET)));
    let printed = format!("{:?} {:?}", window.all(), window.vm);
    for name in ["Haushalt", "Buchladen", "Filme", SECRET] {
        assert!(!printed.contains(name));
    }
}
