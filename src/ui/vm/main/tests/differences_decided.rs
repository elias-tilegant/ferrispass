//! "All decided": what the page and the list say once every answer is in the
//! file, and what ends that.

use super::super::differences::{AllDecided, Behind};
use super::super::sidebar::EndSign;
use super::differences::{
    a_folder, deleted, one_of_each, settings, two_folders, two_passwords, two_secrets,
};
use super::differences_at_once::{another, window_with};
use super::differences_elsewhere::about;
use super::differences_list::asked;
use super::*;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing};

const SHOP: &str = "Haushalt/Buchladen";

impl Window {
    /// Every question gets this answer, and the window has seen that.
    pub(super) fn answers_everything(&mut self, side: Side) {
        let (vault, all) = (self.shown_vault(), self.to_decide());
        let things: Vec<Thing> = all.questions.iter().map(|one| one.thing.clone()).collect();
        let stamp = self.state.differences(vault).expect("questions").stamp();
        self.state.answer_for_test(vault, &things, side, stamp);
        self.refresh();
    }

    /// The answers get into the file, and the window hears of it.
    pub(super) fn is_saved(&mut self) -> Refreshed {
        let vault = self.shown_vault();
        self.state.made_up_is_saved(vault);
        let things = self.state.take_settled(vault);
        self.vm.settled(vault, &things);
        self.refresh()
    }

    fn decided(&self) -> Option<&AllDecided> {
        self.vm.all_decided().map(|page| &**page)
    }

    /// What stands at the end of the row "Differences", if there is one.
    fn sign_of_the_row(&self) -> Option<Option<EndSign>> {
        let rows = &self.vm.sidebar().expect("a sidebar").rows;
        let row = rows.iter().find(|row| row.item == SidebarItem::Differences);
        row.map(|row| row.end)
    }
}

/// Everything answered and saved.
fn all_decided(questions: Vec<Question>, side: Side) -> Window {
    let mut window = window_with(questions);
    window.answers_everything(side);
    window.is_saved();
    window
}

/// The list stays, with a check on every row and none of them selected, and the
/// row in the sidebar stays with it.
#[test]
fn the_list_stays_once_all_is_decided() {
    let mut window = asked();
    window.go_to_differences();
    let lines = window.lines();
    window.answers_everything(Side::Remote);
    assert!(window.decided().is_none(), "the file does not have it yet");
    assert_eq!(window.sign_of_the_row(), Some(None));
    let asked = window.vm.the_question();

    assert!(window.is_saved().any());
    let page = window.decided().expect("the page");
    assert_eq!(page.title, "All decided");
    assert_eq!(page.says, "Your 7 answers are saved.");
    assert_eq!(page.goes_on, "Go to all entries");
    assert_eq!(window.lines(), lines);
    for item in window.list().items.iter() {
        let ListItem::Difference(row) = item else {
            panic!("only what was asked");
        };
        assert!(row.is_saved && !row.is_meant);
        assert!(row.line.says.ends_with(", from iCloud Drive, saved"));
    }
    assert!(window.vm.selected().is_none() && window.vm.difference().is_none());
    assert_eq!(window.sign_of_the_row(), Some(Some(EndSign::Decided)));
    assert!(
        window
            .vm
            .the_question()
            .is_some_and(|now| Some(now) != asked)
    );
    assert!(!window.refresh().any(), "it stays that way");

    // Neither a key nor a click asks about one of them again.
    window.vm.pick_first();
    assert!(window.decided().is_some() && window.vm.difference().is_none());
    window.refresh();
    assert!(window.vm.selected().is_none() && window.decided().is_some());
}

/// Many answers are looked through once, and not once more for each row.
#[test]
fn thousands_of_answers_are_saved_at_once() {
    let question = two_passwords();
    let all = (0..20_000).map(|at| another(&question, &format!("Eintrag {at:05}")));
    let mut window = window_with(all.collect());
    window.answers_everything(Side::Local);
    let vault = window.shown_vault();
    window.state.made_up_is_saved(vault);
    let mut things = window.state.take_settled(vault);
    // The last one is as far away as it can be.
    things.reverse();
    let started = std::time::Instant::now();
    window.vm.settled(vault, &things);
    let took = started.elapsed();
    window.refresh();
    let page = window.decided().expect("the page");
    assert_eq!(page.says, "Your 20,000 answers are saved.");
    assert!(took.as_millis() < 1_000);
}

/// The page says where the other sides are, and only of those that are there.
#[test]
fn the_page_says_where_the_others_are() {
    let named = |name| another(&two_secrets(), name);
    let not_kept = |mut question: Question| {
        question.other_stays.here = false;
        question
    };
    let cases = [
        (
            vec![two_passwords()],
            "Your answer is saved.",
            Some("If it doesn’t work: the one from this Mac is under “Earlier versions”."),
        ),
        (
            vec![two_secrets()],
            "Your answer is saved.",
            Some("For Buchladen the other one is under “Earlier versions”."),
        ),
        (
            vec![two_passwords(), settings(false)],
            "Your 2 answers are saved.",
            Some("For Buchladen the other one is under “Earlier versions”."),
        ),
        (
            vec![not_kept(two_passwords())],
            "Your answer is saved.",
            None,
        ),
        (vec![deleted(true)], "Your answer is saved.", None),
        (vec![two_folders()], "Your answer is saved.", None),
        (
            vec![named("A"), named("B"), named("C"), deleted(false)],
            "Your 4 answers are saved.",
            Some("For A, B and C the other one is under “Earlier versions”."),
        ),
        (
            vec![named("A"), named("B"), named("C"), named("D")],
            "Your 4 answers are saved.",
            Some("For 4 entries the other one is under “Earlier versions”."),
        ),
    ];
    for (case, (questions, says, look_up)) in cases.into_iter().enumerate() {
        // The side that is left is the one of this Mac.
        let window = all_decided(questions, Side::Remote);
        let page = window.decided().expect("the page");
        assert_eq!(page.says, says, "case {case}");
        assert_eq!(page.look_up.as_deref(), look_up, "case {case}");
    }
}

/// One entry leads back to that entry, as long as the vault has it.
#[test]
fn one_entry_goes_on_with_that_entry() {
    let mut window = asked();
    let entry = window.key(SHOP);
    window.is_asked(vec![about(&two_passwords(), &entry)]);
    window.go_to_differences();
    assert!(!window.vm.comes_from(&entry), "from no entry");
    window.answers_everything(Side::Local);
    window.is_saved();
    assert_eq!(
        window.decided().expect("the page").goes_on,
        "Go to the entry"
    );
    assert_eq!(window.vm.decided_entry(), Some(&entry));
    assert_eq!(window.vm.selected(), None, "the page is about no row");
    let row = window.list().keys().next().expect("a row").clone();
    let behind = window.vm.behind_a_decided_row(&row);
    assert!(behind == Some(Behind::Entry(entry)));

    window.delete(SHOP);
    window.refresh();
    let page = window.decided().expect("the page");
    assert_eq!(page.goes_on, "Go to all entries", "it is in the trash");
    assert_eq!(window.vm.decided_entry(), None);
    assert!(window.vm.go_back());
    window.refresh();
    assert!(window.vm.apart().is_none() && window.sign_of_the_row().is_none());

    // An entry and a folder this vault never had, and something that is neither.
    let folder = a_folder(|folder, side| folder.name = side.to_string());
    for question in [two_passwords(), folder, settings(false)] {
        let window = all_decided(vec![question], Side::Local);
        assert_eq!(window.vm.decided_entry(), None);
        let row = window.list().keys().next().expect("a row");
        assert!(window.vm.behind_a_decided_row(row).is_none());
    }
}

/// Whoever came from the entry goes back to it, and no other one is meant.
#[test]
fn the_way_back_leads_to_the_entry() {
    let mut window = asked();
    let entry = window.key(SHOP);
    window.pick(SHOP);
    window.go_to_differences();
    assert!(window.vm.comes_from(&entry));
    let other = window.key("Haushalt/Mail");
    assert!(!window.vm.comes_from(&other));
}

/// It is said about these questions, in this language and on this page, and to
/// somebody who has seen the last answer. Otherwise the page ends as it does
/// when the questions go for another reason.
#[test]
fn what_is_over_says_nothing() {
    let begin = || {
        let mut window = window_with(vec![two_passwords(), settings(false)]);
        window.answers_everything(Side::Local);
        window
    };
    let is_gone = |window: &Window| window.decided().is_none() && window.vm.apart().is_none();

    // Another question.
    let mut window = begin();
    window.is_saved();
    window.is_asked(vec![two_secrets()]);
    window.refresh();
    assert!(window.decided().is_none() && window.vm.difference().is_some());
    window.decide(|all| all.questions.clear());
    assert!(is_gone(&window), "it does not come back");

    // Another place.
    let mut window = begin();
    window.is_saved();
    window.vm.go_to(Place::AllItems);
    window.refresh();
    assert!(is_gone(&window) && window.sign_of_the_row().is_none());

    // The questions went without having been decided here.
    let mut window = begin();
    window.decide(|all| all.questions.clear());
    assert!(is_gone(&window));

    // Not all of them were decided.
    let mut window = begin();
    let vault = window.shown_vault();
    let first = window.to_decide().questions[0].thing.clone();
    window.vm.settled(vault, std::slice::from_ref(&first));
    assert!(window.decided().is_none());

    // Another vault is in front by then, and holds the same.
    let mut window = begin();
    let questions = window.to_decide().questions.into_iter();
    let things: Vec<Thing> = questions.map(|one| one.thing).collect();
    window.state.park_for_test();
    let other = PathBuf::from(OTHER_VAULT);
    window.state.open_for_test(other, household());
    window.vm.settled(window.shown_vault(), &things);
    assert!(window.decided().is_none());

    // Somebody was elsewhere by then.
    let mut window = begin();
    window.vm.go_to(Place::AllItems);
    window.refresh();
    window.is_saved();
    assert!(is_gone(&window));

    // The words are of one language.
    let mut window = begin();
    window.is_saved();
    in_german(|| window.refresh());
    assert!(is_gone(&window));
}

/// A search over the page comes back to it.
#[test]
fn a_search_comes_back_to_the_end() {
    let mut window = all_decided(vec![two_passwords(), settings(false)], Side::Local);
    window.search("mail");
    assert!(window.decided().is_none(), "the page shows what was found");
    window.search("");
    assert!(window.decided().is_some() && window.vm.selected().is_none());
}

/// The page has names out of the vault, and no value.
#[test]
fn the_end_says_no_secret() {
    let (_, questions) = one_of_each();
    for side in [Side::Local, Side::Remote] {
        let window = all_decided(questions.clone(), side);
        let page = window.decided().expect("the page");
        let says = [&page.title, &page.says, &page.goes_on].into_iter();
        for words in says.chain(&page.look_up) {
            assert!(!words.contains(super::differences::SECRET));
        }
        let printed = format!("{page:?}");
        assert!(!printed.contains("Buchladen"));
    }
}
