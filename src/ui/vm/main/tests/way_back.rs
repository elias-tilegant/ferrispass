//! The way back out of "Security", "When someone leaves" and "Differences":
//! what was there before is there again as it was, one page after the other.

use proptest::prelude::*;

use super::apart::{database, one_vault, two_vaults};
use super::differences::one_of_each;
use super::*;
use crate::app::OpenVaultId;

/// What somebody sees of a place, and what they had chosen in it.
#[derive(Clone, PartialEq, Debug)]
struct Seen {
    apart: Option<Apart>,
    query: String,
    place: Place,
    filter: Option<Narrow>,
    selected: Option<EntryKey>,
    lines: Vec<String>,
}

impl Window {
    fn seen(&self) -> Seen {
        Seen {
            apart: self.vm.apart(),
            query: self.vm.query().to_string(),
            place: self.vm.place().clone(),
            filter: self.vm.filter().cloned(),
            selected: self.vm.selected().cloned(),
            lines: self.lines(),
        }
    }

    fn go_back(&mut self) -> bool {
        let is_back = self.vm.go_back();
        self.refresh();
        is_back
    }

    fn go_to_leaving(&mut self, vault: OpenVaultId) {
        self.vm.go_to_leaving(vault);
        self.refresh();
    }

    fn title(&self) -> Option<&str> {
        let page = self.vm.page()?.entry()?;
        Some(page.title.as_ref())
    }

    /// Another Mac takes the entry away.
    fn is_taken_away(&mut self, title: &str) {
        self.change(|document| {
            document.synced_for_test(|database| {
                let ids = database.iter_all_entries();
                let mut ids = ids.filter(|entry| entry.get_title() == Some(title));
                let id = ids.next().expect("the entry").id();
                drop(ids);
                database.entry_mut(id).expect("the entry").remove();
            });
        });
        self.refresh();
    }
}

const TITLES: [&str; 6] = ["Bank", "Garden", "Mail", "Radio", "Radio two", "Shop"];

#[test]
fn a_place_is_there_again_as_it_was() {
    let (mut window, vault) = one_vault("way-place", &TITLES);
    type Way = fn(&mut Window);
    let ways: [(&str, Way); 4] = [
        ("nothing is selected", |_| {}),
        ("an entry is", |window| window.pick("Mail")),
        ("a match is", |window| {
            window.search("radio");
            window.pick("Radio two");
        }),
        ("a kind is chosen", |window| {
            let kind = window.first_row("Bank").kind;
            window.vm.narrow(Some(Narrow::Kind(kind)));
            window.refresh();
        }),
    ];
    for (name, way) in ways {
        way(&mut window);
        let before = window.seen();
        window.go_to_security();
        assert_ne!(window.seen(), before, "{name}");
        window.pick("Bank");
        assert!(window.go_back(), "to the overview");
        assert_eq!(window.vm.apart(), Some(Apart::Security), "{name}");
        assert!(window.go_back(), "and out of the page");
        assert_eq!(window.seen(), before, "{name}");
        assert!(!window.go_back(), "a place has no way back");

        window.go_to_security();
        window.go_to_leaving(vault);
        assert_eq!(window.vm.steps_back(), 2);
        window.go_back();
        assert_eq!(window.vm.apart(), Some(Apart::Security), "{name}");
        window.go_back();
        assert_eq!(window.seen(), before, "{name}");

        window.vm.clear_search();
        window.vm.narrow(None);
        window.go_to(Place::Favorites);
        window.go_to(Place::AllItems);
    }
}

/// From an entry of "Security" somebody can go to its question, and comes back
/// to the entry with its notice.
#[test]
fn a_page_leads_back_to_the_one_before() {
    let (mut window, _) = one_vault("way-page", &TITLES);
    window.pick("Garden");
    window.is_asked(one_of_each().1);
    window.go_to_security();
    window.pick("Mail");
    let before = window.seen();
    window.go_to_differences();
    assert_eq!(window.vm.steps_back(), 2);
    assert!(window.go_back());
    assert_eq!(window.seen(), before);
    assert!(window.vm.advice().is_some());

    // The page that is on the way already is where it goes back to, so the
    // way does not grow with every turn.
    for _ in 0..3 {
        window.go_to_differences();
        window.go_to_security();
    }
    assert_eq!(window.vm.steps_back(), 1);
    window.go_back();
    assert_eq!(window.title(), Some("Garden"));
}

/// A sync can take the entry away, or put it in the trash, while somebody is
/// on the page. The one next to it is selected then, as it is in the place.
#[test]
fn an_entry_that_is_gone_leaves_its_neighbor() {
    for (title, next) in [("Garden", "Mail"), ("Shop", "Radio two")] {
        let (mut window, _) = one_vault("way-gone", &TITLES);
        window.pick(title);
        window.go_to_security();
        window.is_taken_away(title);
        assert_eq!(window.vm.apart(), Some(Apart::Security));
        assert!(window.go_back());
        assert_eq!(window.title(), Some(next));
        assert!(!window.titles().contains(&title));
    }
}

/// The last question is answered on the other Mac. Nobody pressed "Back", and
/// what was there before is there again.
#[test]
fn a_page_without_a_question_ends_by_itself() {
    let (mut window, _) = one_vault("way-ends", &TITLES);
    window.search("radio");
    window.pick("Radio two");
    let before = window.seen();
    window.is_asked(one_of_each().1);
    window.go_to_differences();
    let refreshed = window.decide(|all| all.questions.clear());
    assert_eq!(window.seen(), before);
    assert_eq!((refreshed.list, refreshed.came_back), (true, Some(0)));
    assert_eq!(window.refresh(), Refreshed::default(), "it is said once");
}

/// Somebody who searches meanwhile goes on with that.
#[test]
fn a_page_that_ends_behind_a_search_leaves_it_alone() {
    let (mut window, _) = one_vault("way-search", &TITLES);
    window.pick("Garden");
    window.is_asked(one_of_each().1);
    window.go_to_differences();
    window.search("shop");
    let refreshed = window.decide(|all| all.questions.clear());
    assert_eq!((window.vm.query(), window.title()), ("shop", Some("Shop")));
    assert_eq!(refreshed.came_back, None);
    window.search("");
    assert_eq!(window.vm.apart(), None);
    assert_eq!(window.title(), Some("Garden"));
}

/// An entry of "Security" can be in another vault, which is shown then. The way
/// ends there: nothing of the vault it began in is in this one.
#[test]
fn another_vault_has_a_way_of_its_own() {
    let two = two_vaults();
    let mut window = two.window;
    window.pick("Shop");
    window.go_to_security();
    window.pick_listed("NHP 100");
    assert_eq!(window.vm.steps_back(), 0);
    assert!(window.go_back(), "to the overview");
    assert!(window.go_back(), "to the place");
    assert_eq!((window.vm.apart(), window.vm.selected()), (None, None));
    assert!(window.titles().contains(&"Safe"));

    window.go_to_security();
    window.state.lock_for_test();
    window.refresh();
    assert_eq!(window.vm.steps_back(), 0, "a lock keeps nothing of it");
}

/// A lock that comes right after the step back: the list of the vault that is
/// open next begins at its top.
#[test]
fn a_lock_forgets_where_the_rows_were() {
    let (mut window, _) = one_vault("way-lock", &TITLES);
    window.go_to_security();
    assert!(window.vm.go_back());
    window.state.lock_for_test();
    window.refresh();
    let other = PathBuf::from("/nonexistent/ferrispass-window-tests/way-next.kdbx");
    let next = database(|root| {
        new("Lamp").login("nora").add(root);
    });
    window.state.open_in_front_for_test(&other, next);
    let refreshed = window.refresh();
    assert!(refreshed.list && window.titles() == ["Lamp"]);
    assert_eq!(refreshed.came_back, None);
}

/// "When someone leaves" can be about a vault the window does not show. An entry
/// of it brings that vault, and the way back still goes over "Security".
#[test]
fn leaving_leads_back_to_security_in_another_vault_too() {
    let (mut window, shared) = one_vault("way-leaving", &TITLES);
    let other = PathBuf::from("/nonexistent/ferrispass-window-tests/way-other.kdbx");
    let other_vault = database(|root| {
        new("Lamp").login("nora").add(root);
    });
    window.state.open_in_front_for_test(&other, other_vault);
    window.refresh();
    window.go_to_security();
    window.go_to_leaving(shared);
    window.pick_listed("Shop");
    assert_eq!(window.vm.steps_back(), 0);
    assert!(window.go_back(), "to the overview");
    assert_eq!(window.vm.apart(), Some(Apart::Leaving(shared)));
    assert!(window.go_back());
    assert_eq!(window.vm.apart(), Some(Apart::Security));
    assert!(window.go_back());
    assert_eq!(window.vm.apart(), None);
}

/// A way back that ends with a lock brings nothing back.
#[test]
fn a_lock_right_after_the_way_back_says_nothing_of_it() {
    let (mut window, _) = one_vault("way-lock-after", &TITLES);
    window.go_to_security();
    assert!(window.vm.go_back());
    window.state.lock_for_test();
    assert_eq!(window.refresh().came_back, None);
}

/// "Differences" behind "Security" is on the way of the same visit, so what was
/// done there is still said.
#[test]
fn the_visit_goes_on_behind_another_page() {
    let (mut window, _) = one_vault("way-visit", &TITLES);
    window.go_to_security();
    window.give_a_password("Shop");
    let before = window.lines();
    window.is_asked(one_of_each().1);
    window.go_to_differences();
    assert_ne!(window.lines(), before);
    window.go_to_security();
    assert_eq!(window.lines(), before);
}

/// A page to go to, and what somebody does on it.
#[derive(Clone, Debug)]
enum Turn {
    Security,
    Leaving,
    Differences,
    Pick(usize),
    Search(&'static str),
    ClearSearch,
}

fn a_turn() -> impl Strategy<Value = Turn> {
    prop_oneof![
        2 => Just(Turn::Security),
        2 => Just(Turn::Leaving),
        2 => Just(Turn::Differences),
        3 => (0..8_usize).prop_map(Turn::Pick),
        1 => prop_oneof![Just("ra"), Just("zz")].prop_map(Turn::Search),
        1 => Just(Turn::ClearSearch),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    /// Whatever pages somebody goes through, "Back" ends in the place they
    /// began in, as it was, after no more steps than there are pages.
    #[test]
    fn any_way_leads_back(
        query in prop_oneof![Just(""), Just("radio"), Just("a")],
        first in prop::option::of(0..6_usize),
        turns in prop::collection::vec(a_turn(), 1..12),
    ) {
        let (mut window, vault) = one_vault("way-any", &TITLES);
        window.is_asked(one_of_each().1);
        let pick = |window: &mut Window, at: usize| {
            let keys: Vec<_> = window.list().keys().cloned().collect();
            if !keys.is_empty() {
                window.vm.pick(&keys[at % keys.len()]);
                window.refresh();
            }
        };
        window.search(query);
        if let Some(first) = first {
            pick(&mut window, first);
        }
        let before = window.seen();
        window.go_to_security();
        for turn in &turns {
            match turn {
                Turn::Security => window.go_to_security(),
                Turn::Leaving => window.go_to_leaving(vault),
                Turn::Differences => window.go_to_differences(),
                Turn::Pick(at) => pick(&mut window, *at),
                Turn::Search(query) => window.search(query),
                Turn::ClearSearch => window.search(""),
            }
            prop_assert!(window.vm.steps_back() <= 3);
            prop_assert!(!window.refresh().any(), "a second look after {:?}", turn);
        }
        window.search("");
        let mut steps = 0;
        while window.vm.steps_back() > 0 {
            // Escape ends a search first, which can have been on when somebody
            // went on to the next page.
            match window.vm.apart() {
                Some(_) => prop_assert!(window.go_back()),
                None => window.search(""),
            }
            steps += 1;
            prop_assert!(steps <= 9, "a search, an entry and a page, three times");
        }
        prop_assert_eq!(window.seen(), before);
        prop_assert_eq!(window.vm.steps_back(), 0);
    }
}
