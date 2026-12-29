//! The pages "Security" and "When someone leaves" as places of the window:
//! what their list holds, what stands beside it, and which vault is shown.

use std::rc::Rc;

use proptest::prelude::*;

use super::*;
use crate::app::OpenVaultId;
use crate::ui::vm::after_leave::notices_looked_for;
use crate::ui::vm::security::names;
use crate::ui::windows::panel::tests::run_in_own_home;

/// Long and not a word.
const STRONG: &str = "kGx7#pQ!v2Lm9Rt";

/// Fills a new vault. Its entries are older than every day in these tests:
/// a new one has the time of the Mac, which is not [`now`].
pub(super) fn database(fill: impl FnOnce(&mut GroupMut<'_>)) -> Database {
    let mut database = Database::new();
    fill(&mut database.root_mut());
    let long_ago = Some((now() - Duration::days(900)).naive_utc());
    database.foreach_entry_mut(|mut entry| {
        entry.times.creation = long_ago;
        entry.times.last_modification = long_ago;
    });
    database
}

/// Two vaults, each in a window's worth of its own. The one that opens last
/// is shown.
pub(super) struct Two {
    pub(super) window: Window,
    first: OpenVaultId,
    second: OpenVaultId,
}

/// A consultant's vault and one's own: an expired system in production, two
/// that share a password across the vaults, and some that are easy to guess.
pub(super) fn two_vaults() -> Two {
    let mut state = AppState::default();
    let first = state.open_in_front_for_test(
        &PathBuf::from(VAULT),
        database(|root| {
            folder(root, "Nordhafen AG", |nordhafen| {
                new("NHP 100")
                    .login("N.WEISS")
                    .password(STRONG)
                    .server("nhp.nordhafen.example")
                    .field("SAP_CLIENT", "100")
                    .expires(at(20, 8, 0))
                    .add(nordhafen);
                new("Ticketportal")
                    .login("n.weiss")
                    .password("monkey12")
                    .url("https://tickets.example")
                    .add(nordhafen);
                new("Portal")
                    .login("n.weiss")
                    .password("Wz4%tB8&nH1@yCe")
                    .url("https://portal.example")
                    .add(nordhafen);
            });
            new("Safe")
                .login("nora")
                .password("uP6^sJ3*fD0(aXq")
                .add(root);
        }),
    );
    let second = state.open_in_front_for_test(
        &PathBuf::from(OTHER_VAULT),
        database(|root| {
            new("Shop")
                .login("nora")
                .password("Wz4%tB8&nH1@yCe")
                .url("https://shop.example")
                .add(root);
        }),
    );
    state.estimate_for_test(usize::MAX);
    Two {
        window: Window::of(state),
        first,
        second,
    }
}

/// A shared vault with these entries, each with a password that is easy to
/// guess. `name` is the file: what this Mac keeps about a vault goes by that,
/// and the tests run at the same time.
pub(super) fn one_vault(name: &str, titles: &[&str]) -> (Window, OpenVaultId) {
    let path = format!("/nonexistent/ferrispass-window-tests/{name}.kdbx");
    let path = PathBuf::from(path);
    AppState::share_for_test(&path);
    let mut state = AppState::default();
    let vault = state.open_in_front_for_test(
        &path,
        database(|root| {
            for (at, title) in titles.iter().enumerate() {
                let password = format!("monkey{at}");
                new(title).login("nora").password(&password).add(root);
            }
        }),
    );
    state.estimate_for_test(usize::MAX);
    (Window::of(state), vault)
}

impl Window {
    fn of(state: AppState) -> Self {
        let mut window = Self {
            state,
            vm: MainWindowVm::default(),
            around: Surroundings {
                now: now(),
                sap_gui: SapGui::Installed,
                typing: false,
            },
        };
        window.refresh();
        window
    }

    /// Saves a good password for an entry of the vault on screen, as the
    /// editor does, and waits for its estimate.
    pub(super) fn give_a_password(&mut self, title: &str) {
        let key = self.key(title);
        self.vm.password_saved(&key, now());
        let password = format!("{STRONG}{title}");
        self.change(|document| {
            document.change_entry(key.as_str(), |draft| draft.password = password.into())
        })
        .expect("changed");
        self.state.estimate_for_test(usize::MAX);
        self.refresh();
    }

    pub(super) fn go_to_security(&mut self) {
        self.vm.go_to_security();
        self.refresh();
    }

    fn listed(&self, title: &str) -> EntryKey {
        self.first_row(title).key.clone()
    }

    /// Does what the view does after a press on a row: shows the vault the
    /// entry is in.
    fn follow(&mut self) {
        if let Some(vault) = self.vm.wants_vault() {
            self.state.show_for_test(vault);
            self.refresh();
        }
    }

    pub(super) fn pick_listed(&mut self, title: &str) {
        let key = self.listed(title);
        self.vm.pick(&key);
        self.refresh();
        self.follow();
        assert_eq!(self.vm.selected(), Some(&key));
        assert_eq!(self.entry().key, key);
    }

    /// The rows with what the page says about them.
    fn labels(&self) -> Vec<String> {
        let rows = self.list().rows().map(|row| {
            let apart = row.apart.as_ref().expect("a row of the page");
            let vault = apart.names_vault.then(|| format!(" in {}", apart.vault));
            let second = row.second_line.as_deref().unwrap_or("-");
            let says = row.says().unwrap_or_default();
            format!(
                "{} / {second}{} / {says}",
                row.title,
                vault.unwrap_or_default()
            )
        });
        rows.collect()
    }
}

/// The rows are those of the window, with the reason in their second line
/// and the vault only where it is not the one of the others.
#[test]
fn the_list_says_why_and_in_which_vault() {
    let mut window = two_vaults().window;
    window.go_to_security();
    let lines = [
        "[Expired]",
        "NHP 100",
        "[Reused]",
        "Portal",
        "Shop",
        "[Easy to guess]",
        "Ticketportal",
    ];
    assert_eq!(window.lines(), lines);
    let labels = window.labels();
    assert!(labels[0].starts_with("NHP 100 / "));
    assert!(!labels[0].contains(" in Beratung"));
    assert!(labels[2].contains(" in Privat"));
    // Its second line is the user, so VoiceOver hears the reason besides.
    assert!(labels[3].contains("Easy to guess"));
    let nhp = window.first_row("NHP 100");
    assert_eq!(nhp.kind, ListKind::Sap);
    assert!(nhp.production, "with the role it has everywhere");
    assert!(nhp.role_word().is_some());

    // To see an entry of the other vault changes the vault and no label.
    window.pick_listed("NHP 100");
    assert_eq!(window.lines(), lines);
    assert_eq!(window.labels(), labels);
}

#[test]
fn the_overview_shows_until_an_entry_is_chosen() {
    let mut window = two_vaults().window;
    window.go_to_security();
    assert_eq!(window.vm.selected(), None);
    assert_eq!(window.page(), &Page::Apart);
    assert_eq!(window.vm.advice(), None);
    window.vm.step(1);
    window.refresh();
    window.follow();
    assert_eq!(window.entry().title, "NHP 100", "down begins at the top");
    let notice = window.vm.advice().expect("a notice");
    assert!(notice.headline.contains("3"), "{}", notice.headline);
    assert!(window.vm.go_back());
    window.refresh();
    assert_eq!(window.page(), &Page::Apart);
    assert!(window.vm.go_back(), "to the place that was there before");
    window.refresh();
    assert_eq!(window.vm.apart(), None);
    assert!(!window.vm.go_back(), "which is no step");
}

/// A folder that comes back is no way out of the page, although the window
/// showed that folder before.
#[test]
fn a_folder_that_was_the_place_stays_behind_the_page() {
    let Two {
        mut window, first, ..
    } = two_vaults();
    window.state.show_for_test(first);
    window.refresh();
    window.go_to_folder("Nordhafen AG");
    window.go_to_security();
    let start = Instant::now();
    window.delete_folder("Nordhafen AG", start);
    assert_eq!(window.vm.apart(), Some(Apart::Security));
    assert!(matches!(
        window.vm.undo_step(start),
        Some(Step::Trashed { place: None, .. })
    ));
}

/// The overview has a row for the vault, and the head of the list says it
/// where there is none.
#[test]
fn a_failed_save_is_said_beside_the_overview_only_without_its_row() {
    let Two {
        mut window, second, ..
    } = two_vaults();
    window.go_to_security();
    window.state.fail_save_for_test(SaveTrouble::NoRoom);
    window.refresh();
    assert!(window.vm.unsaved_beside_the_page().is_some());
    window.state.fail_vault_save_for_test(second);
    window.refresh();
    assert!(window.vm.unsaved().is_some());
    assert_eq!(window.vm.unsaved_beside_the_page(), None);
}

/// Whoever is on this page changes passwords. A key that signs in belongs to
/// the places of the vault.
#[test]
fn return_does_nothing_in_the_model() {
    let mut window = two_vaults().window;
    window.go_to_security();
    window.pick_listed("NHP 100");
    let now = std::time::Instant::now();
    assert_eq!(window.vm.press(PressedBy::Return, now), Press::Nothing);
    assert!(!window.vm.asks());
    assert!(matches!(
        window.vm.press(PressedBy::Click, now),
        Press::Asked
    ));
    assert!(window.vm.asks(), "a click asks, as it does everywhere");
}

/// The next one is not chosen by itself: it is another entry with another
/// notice, and a Return that is on its way would mean it.
#[test]
fn an_entry_that_is_gone_leads_to_the_overview() {
    let mut window = two_vaults().window;
    window.go_to_security();
    window.pick_listed("Ticketportal");
    let key = window.vm.selected().expect("selected").clone();
    window
        .change(|document| document.delete_entry(key.as_str()))
        .expect("deleted");
    window.vm.was_deleted(&key, std::time::Instant::now());
    window.refresh();
    assert_eq!(window.vm.selected(), None);
    assert_eq!(window.page(), &Page::Apart);
    assert!(!window.titles().contains(&"Ticketportal"));
}

/// The page knows an entry of another vault by its place among all entries. A
/// vault that loses some, or that is closed, moves the ones behind it, and the
/// places have to be new ones before the list asks for them.
#[test]
fn a_vault_that_is_not_shown_can_lose_entries_and_be_closed() {
    let mut two = two_vaults();
    two.window.go_to_security();
    let all = ["NHP 100", "Portal", "Shop", "Ticketportal"];
    let titles = |window: &Window| {
        let mut titles: Vec<String> = window.titles().iter().map(ToString::to_string).collect();
        titles.sort_unstable();
        titles
    };
    assert_eq!(titles(&two.window), all);

    let gone = ["NHP 100", "Ticketportal"].map(|title| two.window.listed(title));
    two.window.state.show_for_test(two.first);
    for key in gone {
        two.window
            .change(|document| document.delete_entry_permanent(key.as_str()))
            .expect("deleted");
    }
    two.window.state.show_for_test(two.second);
    two.window.refresh();
    assert_eq!(titles(&two.window), ["Portal", "Shop"]);

    two.window.state.close_for_test(two.first);
    two.window.refresh();
    assert_eq!(two.window.vm.apart(), Some(Apart::Security));
    assert_eq!(
        titles(&two.window),
        [""; 0],
        "its password is in no other vault"
    );
}

#[test]
fn a_search_goes_through_the_vault_and_comes_back() {
    let mut window = two_vaults().window;
    window.go_to_security();
    window.pick_listed("Ticketportal");
    window.search("safe");
    assert_eq!(window.vm.apart(), None);
    assert_eq!(window.titles(), ["Safe"]);
    assert_eq!(window.entry().title, "Safe");
    assert_eq!(window.vm.advice(), None);
    window.vm.clear_search();
    window.refresh();
    assert_eq!(window.vm.apart(), Some(Apart::Security));
    assert_eq!(window.entry().title, "Ticketportal");
}

#[test]
fn only_what_changed_is_built() {
    let mut window = two_vaults().window;
    window.go_to_security();
    window.pick_listed("NHP 100");
    let since = |window: &Window, before: Builds| {
        let after = window.vm.builds();
        [
            after.sidebar - before.sidebar,
            after.list - before.list,
            after.page - before.page,
        ]
    };
    let before = window.vm.builds();
    for _ in 0..20 {
        assert!(!window.refresh().any());
    }
    assert_eq!(since(&window, before), [0, 0, 0]);
    window.vm.step(1);
    window.refresh();
    assert_eq!(window.entry().title, "Portal");
    assert_eq!(since(&window, before), [0, 0, 1], "the rows are the same");

    // The page beside the list says nothing about the evening.
    window.vm.go_back();
    window.refresh();
    let before = window.vm.builds();
    window.around.now = at(23, 22, 0);
    window.refresh();
    assert_eq!(since(&window, before)[2], 0);
}

/// A vault that is locked ends the page about it, and the last one takes
/// everything along.
#[test]
fn the_pages_end_with_their_vaults() {
    let path = PathBuf::from("/nonexistent/ferrispass-window-tests/Geteilt.kdbx");
    AppState::share_for_test(&path);
    let mut state = AppState::default();
    let shared = state.open_in_front_for_test(
        &path,
        database(|root| {
            new("Shop").login("nora").password(STRONG).add(root);
        }),
    );
    state.estimate_for_test(usize::MAX);
    let mut window = Window::of(state);
    window.go_to_security();
    let ends = window.lines();
    assert_eq!(ends, ["> When someone leaves"], "nothing else to do");
    window.vm.go_to_leaving(shared);
    window.refresh();
    assert_eq!(window.vm.apart(), Some(Apart::Leaving(shared)));
    assert_eq!(window.titles(), ["Shop"]);
    assert!(window.vm.leaving().is_some());

    window.state.lock_for_test();
    window.refresh();
    assert_eq!(window.vm.apart(), None);
    assert!(window.vm.leaving().is_none());
    assert!(window.vm.security().is_none());
    assert_eq!(
        format!("{:?}", window.vm.care),
        format!("{:?}", Care::default())
    );
}

/// Whoever comes to "Security" from another place begins a new visit. What
/// was done before, on the last one or elsewhere, is not in the list then.
#[test]
fn from_another_place_a_visit_begins() {
    let saved = |window: &Window| {
        let rows = window.list().rows();
        rows.filter(|row| row.apart.as_ref().is_some_and(|apart| apart.done))
            .count()
    };
    let mut window = one_vault("visit", &["Shop", "Radio"]).0;
    window.go_to_security();
    window.pick_listed("Shop");
    window.give_a_password("Shop");
    assert_eq!(saved(&window), 1);
    // Its own row in the sidebar leads to the overview and ends nothing.
    window.go_to_security();
    assert_eq!(saved(&window), 1);
    window.vm.set_query("rad");
    window.refresh();
    window.vm.clear_search();
    window.refresh();
    assert_eq!(saved(&window), 1, "neither does a search");
    window.go_to(Place::AllItems);
    window.go_to_security();
    assert_eq!(saved(&window), 0);
    assert_eq!(window.titles(), ["Radio"]);
    // The other places change passwords too.
    window.go_to(Place::AllItems);
    window.give_a_password("Radio");
    window.go_to_security();
    assert_eq!(saved(&window), 0, "that was before this visit");
    assert_eq!(window.titles(), [""; 0]);
}

/// "When someone leaves" belongs to the visit: the way back leads to the list
/// as it was.
#[test]
fn the_way_back_from_when_someone_leaves_stays_in_the_visit() {
    let (mut window, vault) = one_vault("way-back", &["Shop", "Radio"]);
    window.go_to_security();
    window.give_a_password("Shop");
    let before = window.lines();
    window.vm.go_to_leaving(vault);
    window.refresh();
    assert_ne!(window.lines(), before);
    window.go_to_security();
    assert_eq!(window.lines(), before);
}

/// Behind each of the two pages is one vault, or several of them. An entry
/// that reads like another one says its folder, as in a search.
#[test]
fn entries_that_read_the_same_are_told_apart() {
    let path = PathBuf::from("/nonexistent/ferrispass-window-tests/Gleich.kdbx");
    AppState::share_for_test(&path);
    let mut state = AppState::default();
    let vault = state.open_in_front_for_test(
        &path,
        database(|root| {
            for (customer, password) in [("Nordhafen", "monkey12"), ("Brenner", "qwertz99")] {
                folder(root, customer, |group| {
                    new("Portal").login("nora").password(password).add(group);
                });
            }
        }),
    );
    state.estimate_for_test(usize::MAX);
    let mut window = Window::of(state);
    let both = ["Brenner · nora", "Nordhafen · nora"];
    let under = |window: &Window| {
        let rows = window.list().rows();
        let mut lines: Vec<_> = rows
            .map(|row| {
                let folder = row.folder.as_deref().expect("a folder");
                let name = row.accessible_name(&"".into());
                assert!(name.contains(folder), "VoiceOver hears it");
                row.second_line.clone().expect("a line").to_string()
            })
            .collect();
        lines.sort_unstable();
        lines
    };
    window.go_to_security();
    assert_eq!(under(&window), both);
    window.vm.go_to_leaving(vault);
    window.refresh();
    assert_eq!(under(&window), both);
}

/// Two rings say to the eye that others get to the vault of a row. VoiceOver hears
/// it where the row draws them.
#[test]
fn a_row_of_a_shared_vault_says_so() {
    if !run_in_own_home(module_path!(), "a_row_of_a_shared_vault_says_so") {
        return;
    }
    AppState::share_for_test(&PathBuf::from(OTHER_VAULT));
    let Two { mut window, .. } = two_vaults();
    window.go_to_security();
    let mut seen = [0, 0];
    for row in window.list().rows() {
        let apart = row.apart.as_ref().expect("a row of this page");
        let is_shown = apart.names_vault && apart.shared;
        let name = row.accessible_name(&"".into());
        let says = name.contains(&*tr!("main.place.in_shared_vault", vault = apart.vault));
        assert_eq!(says, is_shown, "{name}");
        seen[usize::from(is_shown)] += 1;
    }
    assert!(seen.iter().all(|rows| *rows > 0), "{seen:?}");
}

/// The pages take the folders from the entry, since only the vault on screen
/// has an index. Both say the same of any entry.
#[test]
fn a_folder_reads_the_same_everywhere() {
    let mut state = AppState::default();
    state.open_in_front_for_test(
        &PathBuf::from(VAULT),
        database(|root| {
            let put = |group: &mut GroupMut<'_>| {
                new("Shop").password("monkey12").add(group);
            };
            put(root);
            folder(root, " Kunden ", |customers| {
                put(customers);
                folder(customers, "Nordhafen", |nordhafen| {
                    put(nordhafen);
                    folder(nordhafen, "SAP", put);
                });
            });
            folder(root, "Privat", |own| {
                put(own);
                folder(own, "Customers", |customers| {
                    folder(customers, "Brenner", put);
                });
                folder(own, "  ", put);
            });
        }),
    );
    let window = Window::of(state);
    let index = window.vm.index.as_ref().expect("an index");
    let open = window.state.open_vault().expect("open").id().session();
    let health = window.state.vault_health().expect("open");
    let entries = health.findings(&now()).entries;
    assert_eq!(entries, 7);
    for at in 0..entries {
        let entry = health.entry(at);
        let indexed = index.get(&EntryKey::new(open, &entry.id)).expect("indexed");
        assert_eq!(names::folder(entry), index.folder_name(indexed));
    }
}

/// The end of a check of the passwords changes the number in the sidebar at
/// most. "When someone leaves" says nothing about how good a password is, so
/// neither the page nor its list are built again.
#[test]
fn a_check_does_not_build_when_someone_leaves_again() {
    let (mut window, vault) = one_vault("check", &["Shop", "Radio", "Mail"]);
    let today = Some(now().date_naive());
    window.state.keep_last_day(vault, today).expect("kept");
    window.state.document_for_test().forget_strengths();
    window.vm.go_to_leaving(vault);
    window.refresh();
    let page = Rc::clone(window.vm.leaving().expect("the page"));
    let before = window.vm.builds().list;
    window.state.estimate_for_test(usize::MAX);
    window.refresh();
    assert!(Rc::ptr_eq(&page, window.vm.leaving().expect("the page")));
    assert_eq!(window.vm.builds().list, before);

    // What it does say brings another one.
    window.give_a_password("Shop");
    assert!(!Rc::ptr_eq(&page, window.vm.leaving().expect("the page")));
    assert_eq!(window.vm.builds().list, before + 1);
    window.give_a_password("Radio");
    window.give_a_password("Mail");
    let page = Rc::clone(window.vm.leaving().expect("the page"));
    window.state.fail_vault_save_for_test(vault);
    window.refresh();
    assert!(!Rc::ptr_eq(&page, window.vm.leaving().expect("the page")));
    let page = Rc::clone(window.vm.leaving().expect("the page"));
    window.state.keep_last_day(vault, None).expect("kept");
    window.refresh();
    assert!(!Rc::ptr_eq(&page, window.vm.leaving().expect("the page")));
}

/// Whether an entry has a notice is looked up once, also when the answer is
/// that it has none, and again when the answer can be another one.
#[test]
fn a_notice_is_looked_for_once() {
    let (mut window, vault) = one_vault("notice", &["Shop", "Radio"]);
    window.vm.go_to_leaving(vault);
    window.refresh();
    window.pick_listed("Shop");
    for day in [None, Some(now().date_naive())] {
        window.state.keep_last_day(vault, day).expect("kept");
        window.refresh();
        assert_eq!(window.vm.advice().is_some(), day.is_some());
        let before = notices_looked_for();
        for _ in 0..20 {
            assert!(!window.refresh().any());
        }
        assert_eq!(notices_looked_for(), before, "{day:?}");
    }
    let before = notices_looked_for();
    window.around.typing = !window.around.typing;
    window.refresh();
    assert_eq!(notices_looked_for(), before + 1, "a verb can come or go");
}

/// Unlocking another vault from the page comes back to it. When everything
/// locks before that, the next unlock begins like every other.
#[test]
fn a_lock_forgets_the_way_back() {
    let open = |window: &mut Window| {
        let document = database(|root| {
            new("Shop").login("nora").password(STRONG).add(root);
        });
        let path = PathBuf::from(OTHER_VAULT);
        window.state.open_in_front_for_test(&path, document);
        window.refresh();
    };
    let mut window = two_vaults().window;
    window.go_to_security();
    window.vm.unlocks_a_vault();
    open(&mut window);
    assert_eq!(window.vm.apart(), Some(Apart::Security));

    window.vm.unlocks_a_vault();
    window.state.lock_for_test();
    window.refresh();
    open(&mut window);
    assert_eq!(window.vm.apart(), None);
}

// ------------------------------------------------- any visit whatsoever --

/// What somebody can do, with a number where there is something to choose.
#[derive(Clone, Debug)]
enum Act {
    Security,
    Back,
    Step(isize),
    Pick(usize),
    /// A row was pressed and its vault is not shown: it was locked meanwhile,
    /// or the password screen came up.
    PickAndStay(usize),
    Place(usize),
    Search(&'static str),
    ClearSearch,
    Hide(bool),
    ShowHidden,
    OtherVault,
    Delete,
    NewPassword,
    Tomorrow,
}

fn an_act() -> impl Strategy<Value = Act> {
    prop_oneof![
        4 => Just(Act::Security),
        2 => Just(Act::Back),
        3 => prop_oneof![Just(-1), Just(1), Just(3)].prop_map(Act::Step),
        5 => (0..8_usize).prop_map(Act::Pick),
        1 => (0..8_usize).prop_map(Act::PickAndStay),
        1 => (0..4_usize).prop_map(Act::Place),
        1 => prop_oneof![Just("nh"), Just("shop"), Just("zz")].prop_map(Act::Search),
        2 => Just(Act::ClearSearch),
        2 => any::<bool>().prop_map(Act::Hide),
        1 => Just(Act::ShowHidden),
        1 => Just(Act::OtherVault),
        1 => Just(Act::Delete),
        2 => Just(Act::NewPassword),
        1 => Just(Act::Tomorrow),
    ]
}

fn act(two: &mut Two, act: &Act) {
    let window = &mut two.window;
    match act {
        Act::Security => window.vm.go_to_security(),
        Act::Back => {
            window.vm.go_back();
        }
        Act::Step(by) => window.vm.step(*by),
        Act::Pick(at) | Act::PickAndStay(at) => {
            let rows: Vec<_> = window.list().rows().map(|row| row.key.clone()).collect();
            if let Some(key) = rows.get(at % rows.len().max(1)) {
                window.vm.pick(key);
            }
        }
        Act::Place(at) => {
            let places = [
                Place::AllItems,
                Place::Favorites,
                Place::RecentlyUsed,
                Place::Trash,
            ];
            window.vm.go_to(places[*at].clone());
        }
        Act::Search(query) => window.vm.set_query(*query),
        Act::ClearSearch => window.vm.clear_search(),
        Act::Hide(hidden) => {
            let shown = window.vm.page().and_then(Page::entry);
            if let Some(key) = shown.and_then(|page| page.key.in_vault()) {
                window.state.hide_here_for_test(&key, *hidden);
            }
        }
        Act::ShowHidden => window.vm.show_hidden(),
        Act::OtherVault => {
            let shown = window.state.open_vault().map(|vault| vault.id().session());
            let other = if shown == Some(two.first.session()) {
                two.second
            } else {
                two.first
            };
            window.vm.switches_the_vault();
            window.state.show_for_test(other);
        }
        Act::Delete => {
            if let Some(key) = window.vm.selected().cloned() {
                window
                    .change(|document| document.delete_entry(key.as_str()))
                    .expect("deleted");
                window.vm.was_deleted(&key, std::time::Instant::now());
            }
        }
        Act::NewPassword => {
            if let Some(key) = window.vm.selected().cloned() {
                window.vm.password_saved(&key, now());
                window
                    .change(|document| {
                        document.change_entry(key.as_str(), |draft| {
                            draft.password =
                                zeroize::Zeroizing::new(format!("{STRONG}{}", key.as_str()));
                        })
                    })
                    .expect("changed");
                window.state.estimate_for_test(usize::MAX);
            }
        }
        Act::Tomorrow => window.around.now += Duration::days(1),
    }
    window.refresh();
    if !matches!(act, Act::PickAndStay(_)) {
        window.follow();
    }
}

fn check(two: &Two) -> Result<(), TestCaseError> {
    let window = &two.window;
    let vm = &window.vm;
    let shown = window.state.open_vault().expect("open").id().session();
    let apart = vm.apart();
    prop_assert!(apart.is_none() || !vm.is_searching());

    // What is selected is in the vault that is shown, and in the list. Only a
    // match that was picked stays once the search is over, also in a place
    // that does not have it.
    if let Some(key) = vm.selected() {
        prop_assert_eq!(key.vault, shown);
        let is_listed = window.list().row(key).is_some();
        let stays = apart.is_none() && vm.is_picked();
        prop_assert!(is_listed || stays, "it is in the list");
    }
    match (apart, vm.page().expect("a page")) {
        (Some(_), Page::Entry(page)) => {
            prop_assert_eq!(Some(&page.key), vm.selected());
            prop_assert!(!page.in_trash);
        }
        (Some(_), Page::Apart) => prop_assert_eq!(vm.selected(), None),
        (Some(_), other) => prop_assert!(false, "{:?}", other),
        (None, page) => prop_assert_ne!(page, &Page::Apart),
    }

    // A notice stands with the entry it is about, and only on the page.
    let advice = vm.advice();
    prop_assert!(advice.is_none() || apart.is_some());
    if apart == Some(Apart::Security) && vm.selected().is_some() {
        prop_assert!(advice.is_some());
    }
    prop_assert!(vm.notice_is_hidden().is_none() || advice.is_some());

    // The list is the page's, with a reason for each row, or the vault's.
    for row in window.list().rows() {
        match &row.apart {
            Some(apart_row) => {
                prop_assert!(apart.is_some());
                prop_assert!(apart_row.says.is_some());
                prop_assert_eq!(apart_row.vault.is_empty(), false);
            }
            None => {
                prop_assert!(apart.is_none());
                prop_assert_eq!(row.key.vault, shown);
            }
        }
    }

    // One row of the sidebar is the current one, whatever the way was.
    let sidebar = vm.sidebar().expect("a sidebar");
    let current: Vec<_> = sidebar.rows.iter().filter(|row| row.current).collect();
    prop_assert!(current.len() <= 1);
    let on_security = current.iter().any(|row| row.item == SidebarItem::Security);
    // A search that began there does not move it.
    let visits = vm.care.shown.is_some();
    prop_assert_eq!(on_security, visits);
    prop_assert!(apart.is_some() || !visits || vm.is_searching());

    // Its number is the one of the page.
    let row = sidebar
        .rows
        .iter()
        .find(|row| row.item == SidebarItem::Security);
    let count = vm.security().and_then(|page| page.count);
    prop_assert_eq!(row.expect("its row").words.is_some(), count.is_some());
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 192, ..ProptestConfig::default() })]

    #[test]
    fn any_visit_keeps_the_window_in_order(acts in prop::collection::vec(an_act(), 1..24)) {
        let mut two = two_vaults();
        for one in &acts {
            act(&mut two, one);
            check(&two).map_err(|error| TestCaseError::fail(format!("after {one:?}: {error}")))?;
            let refreshed = two.window.refresh();
            prop_assert!(!refreshed.any(), "a second look finds nothing new after {:?}", one);
        }
    }
}
