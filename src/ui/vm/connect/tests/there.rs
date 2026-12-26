//! The pages for a file that is there already, and for choosing one.

use super::*;
use crate::app::connect::there::{Check, Page as TherePage, There, tests as there_steps};
use crate::app::start::join::{Join, Page as JoinPage, tests as join_steps};
use crate::ui::vm::connect::there::Shown;

fn shown(there: &There) -> Shown {
    let is_there = there.why_not().is_some();
    Shown {
        second: "Haus 2.kdbx".into(),
        place: Some("In iCloud Drive, folder FerrisPass".into()),
        belongs_to: is_there.then(|| "Büro".into()),
        ..Shown::default()
    }
}

fn page_of(there: &There, facts: &Facts, shown: &Shown) -> Page {
    crate::ui::vm::connect::there::page(there, facts, shown, None)
}

fn of_the_file(there: &There, facts: &Facts) -> Page {
    let typed = Shown {
        is_typed: there.check() != Check::None,
        ..shown(there)
    };
    page_of(there, facts, &typed)
}

fn every_page(name: &str) -> Vec<There> {
    let mut all = Vec::new();
    for cloud in [Cloud::ICloudDrive, Cloud::OneDrive] {
        for is_chosen in [false, true] {
            all.extend(there_steps::every_page(cloud, is_chosen, name));
        }
    }
    all
}

#[test]
fn every_page_of_a_file_that_is_there_is_whole() {
    let strange = Facts {
        name: display_untrusted(STRANGE),
        ..facts()
    };
    let mut seen = BTreeSet::new();
    for there in every_page(STRANGE) {
        use TherePage::{Decide, Done, Late, NotSignedIn};
        let is_over = matches!(there.page(), Decide | Done | Late | NotSignedIn);
        for facts in ways_to_open(strange.clone()) {
            for is_open in [true, false] {
                let facts = Facts {
                    is_open,
                    ..facts.clone()
                };
                let page = || of_the_file(&there, &facts);
                let texts = whole(&[STRANGE_SHOWN], || texts(&page()));
                holds(&page(), is_over);
                for word in ["SharePoint", "IT ", "organization", "company"] {
                    assert!(!texts.has(word), "{word:?} on {:?}", there.page());
                }
            }
        }
        seen.insert(format!("{:?}", there.page()));
    }
    // Whoever has to sign in again does that on other pages.
    assert_eq!(seen.len(), 10, "a page that no test sees");
}

/// It is a promise, and from the tie on it would not be true.
#[test]
fn only_before_the_tie_the_page_says_that_nothing_has_changed() {
    for there in every_page("Haus") {
        let says = german(|| texts(&of_the_file(&there, &facts())));
        let promises = [
            "ändert wurde nichts",
            "noch nichts geändert",
            "wird dabei nichts",
            "in Ordnung und unverändert",
        ];
        let promises = promises.iter().any(|promise| says.has(promise));
        // Some pages before the tie have no room for it: what is wrong with a password
        // for a file that nobody has pointed to, and the one that names the next step.
        let is_wrong = matches!(there.check(), Check::Wrong | Check::KeyFileDoesNotFit);
        let is_next = there.page() == TherePage::Same && !there.is_typed();
        let is_silent = is_wrong && !there.is_chosen() || is_next && there.is_chosen();
        let is_tied = there.page().is_tied();
        assert_eq!(promises, !is_tied && !is_silent, "{:?}", there.page());
    }
}

/// From the tie on it holds there too, so whoever has other Macs has to know.
#[test]
fn what_opens_the_file_afterwards_is_said_where_it_changes() {
    let [password, both, key_file] = ways_to_open(facts());
    for there in every_page("Haus") {
        let page = there.page();
        let changes = there.is_typed() && matches!(page, TherePage::Same | TherePage::Done);
        for (facts, what) in [
            (&password, "as Master-Passwort von hier"),
            (&both, "as Master-Passwort von hier"),
            (&key_file, "Schlüsseldatei"),
        ] {
            let says = german(|| texts(&of_the_file(&there, facts)));
            let asks_others = says.has("anderen Macs brauchen") || says.has("Brauchen jetzt");
            assert_eq!(asks_others, changes, "{page:?}");
            assert!(!changes || says.has(what), "{page:?}");
        }
    }
}

#[test]
fn the_way_out_says_what_it_does() {
    for there in every_page("Haus") {
        let page = of_the_file(&there, &facts());
        let is_checked = there.check() == Check::Runs;
        let way_out = match there.page() {
            TherePage::Joining if there.can_cancel() => Some(WayOut::Cancel),
            TherePage::DoesNotOpen if is_checked => Some(WayOut::Cancel),
            at if at.is_tied() => None,
            _ => Some(WayOut::Back),
        };
        assert_eq!(page.way_out, way_out, "{:?}", there.page());
        let says = german(|| texts(&of_the_file(&there, &facts())));
        let can_cancel = there.page() == TherePage::Joining && there.can_cancel();
        assert_eq!(says.has("Brichst du beim Vergleichen ab"), can_cancel);
    }
}

/// Pressing it costs as much time as an unlock.
#[test]
fn the_button_for_a_password_waits_for_one() {
    let steps = there_steps::every_page(Cloud::ICloudDrive, false, "Haus");
    let mut asks = steps
        .iter()
        .filter(|it| it.page() == TherePage::DoesNotOpen);
    let there = asks.next().expect("the page with the field");
    for is_typed in [false, true] {
        let shown = Shown {
            is_typed,
            ..shown(there)
        };
        let main = page_of(there, &facts(), &shown).main;
        let main = main.expect("the button");
        assert_eq!((main.act, main.has_return), (Some(Act::Check), is_typed));
        assert_eq!(main.why_not.is_none(), is_typed);
    }
    let runs = asks.find(|it| it.check() == Check::Runs).expect("a try");
    let main = of_the_file(runs, &facts()).main.expect("the button");
    assert_eq!((main.act, main.has_return), (None, false), "one at a time");
}

/// The look has worked, so that is not what the page says. And a file that does not open
/// can need a key file: whether it has another password, nobody knows.
#[test]
fn a_page_says_only_what_is_known() {
    let stops = || there_steps::every_page(Cloud::OneDrive, true, "Haus").into_iter();
    for there in stops().filter(|it| it.page() == TherePage::Stopped) {
        let says = german(|| texts(&of_the_file(&there, &facts())));
        let is_about_the_tie = says.has("konnte den Abgleich mit dieser Datei nicht einrichten");
        assert_eq!(is_about_the_tie, there.was_the_tie());
        assert!(!says.has("nicht in die Datei sehen") || !there.was_the_tie());
    }
    let shut = stops().find(|it| it.page() == TherePage::DoesNotOpen);
    let shut = shut.expect("the page with the field");
    let [password, both, key_file] = ways_to_open(facts());
    for (facts, has_a_password) in [(password, true), (both, true), (key_file, false)] {
        let says = german(|| texts(&of_the_file(&shut, &facts)));
        assert!(!says.has("anderes Master-Passwort"));
        assert_eq!(says.has("älteren oder neueren"), has_a_password);
    }
}

/// The first page of a way that ends in a press is there before what it needs.
#[test]
fn a_press_too_soon_is_answered() {
    let mut answers = Vec::new();
    let mut ask = |page: Page| {
        let Some(why_not) = page.main.as_ref().and_then(|main| main.why_not.clone()) else {
            return assert!(page.clone().pressed_too_soon() == page, "it does something");
        };
        let after = page.clone().pressed_too_soon();
        let is_answer = |block: &Block| *block == Block::Attention(why_not.clone());
        let is_silent = Block::Small(why_not.clone());
        assert!(!after.blocks.contains(&is_silent), "said twice");
        answers.push((page != after, after.blocks.iter().any(is_answer)));
    };
    for there in every_page("Haus") {
        ask(page_of(&there, &facts(), &shown(&there)));
    }
    for join in join_steps::every_page_to_choose("Haus") {
        ask(to_choose(&join, false));
    }
    // A link that is none has said so itself.
    let silent = answers.iter().filter(|answer| **answer == (false, false));
    assert_eq!(silent.count(), 2);
    assert!(answers.iter().all(|(turns, says)| turns == says));
    assert!(answers.len() > 10);
}

/// What somebody can do about a file with the name of the new copy, and about one
/// they have pointed to.
#[test]
fn a_file_that_does_not_fit_leaves_a_way_on() {
    for there in every_page("Haus") {
        use TherePage::{DoesNotOpen, NotThis, Same, Stopped};
        let page = of_the_file(&there, &facts());
        let acts = page.acts();
        if !matches!(there.page(), DoesNotOpen | NotThis | Same | Stopped) {
            continue;
        }
        let (is_chosen, is_same) = (there.is_chosen(), there.page() == Same);
        assert_eq!(acts.contains(&Act::SecondCopy), !is_chosen);
        assert_eq!(acts.contains(&Act::AnotherFile), is_chosen && !is_same);
        let has_folders = there.cloud() == Cloud::ICloudDrive && !is_chosen && !is_same;
        assert_eq!(acts.contains(&Act::OtherFolder), has_folders);
        assert_eq!(acts.contains(&Act::SyncWithIt), is_same);
    }
}

#[test]
fn a_file_that_has_changed_was_looked_at_again() {
    for there in every_page("Haus") {
        let says = german(|| texts(&of_the_file(&there, &facts())));
        let is_said = there.page() == TherePage::Same && there.is_again();
        assert_eq!(says.has("hat sich gerade geändert"), is_said);
    }
}

#[test]
fn what_came_from_there_is_counted_only_if_something_did() {
    let mut counted = Vec::new();
    for there in there_steps::every_page(Cloud::OneDrive, true, "Haus") {
        if there.page() == TherePage::Done {
            let says = german(|| texts(&of_the_file(&there, &facts())));
            counted.push((there.came(), says.has("Eintr"), says.has("1 Eintrag ")));
        }
    }
    assert_eq!(
        counted,
        [(0, false, false), (1, true, true), (3, true, false)]
    );
}

/// The tie stays, whatever has stopped the first sync. Another try is offered where
/// nobody has to do anything first.
#[test]
fn a_first_sync_that_has_stopped_says_what_helps() {
    let last = there_steps::every_page(Cloud::OneDrive, true, "Haus");
    let late = last.iter().find(|it| it.page() == TherePage::Late).unwrap();
    for stage in STAGES {
        let facts = syncs(SyncProvider::SharePoint, ONE_DRIVE, stage);
        let page = || of_the_file(late, &facts);
        whole(&[STRANGE_SHOWN], || texts(&page()));
        holds(&page(), true);
        use SyncFailure::{
            CannotMerge, CopyUnreadable, FileGone, MayNotChange, NoAccess, NoRoom, Paused,
        };
        let helps = match stage {
            SyncStage::Failed(
                FileGone | NoAccess | MayNotChange | NoRoom | CopyUnreadable | CannotMerge,
            )
            | SyncStage::Question(SyncQuestion::OtherPassword) => Act::Settings,
            SyncStage::Conflict | SyncStage::Question(_) => Act::MainWindow,
            // Another try would come too early.
            SyncStage::Failed(Paused) => {
                assert_eq!(page().acts(), [Act::Done]);
                continue;
            }
            _ => Act::TryAgain,
        };
        assert_eq!(page().acts(), [helps, Act::Done], "{stage:?}");
    }
}

/// Whether FerrisPass goes on by itself is a setting.
#[test]
fn a_first_sync_that_has_stopped_says_who_goes_on() {
    let last = there_steps::every_page(Cloud::OneDrive, true, "Haus");
    let late = last.iter().find(|it| it.page() == TherePage::Late).unwrap();
    for (why, pause) in [
        (SyncFailure::Offline, ""),
        (SyncFailure::Paused, "OneDrive bittet um eine Pause. "),
    ] {
        let facts = syncs(SyncProvider::SharePoint, ONE_DRIVE, SyncStage::Failed(why));
        for (by_itself, then) in [
            (true, "FerrisPass versucht es von selbst wieder."),
            (false, "Gleiche später noch einmal ab."),
        ] {
            let shown = Shown {
                by_itself,
                ..shown(late)
            };
            let says = german(|| page_of(late, &facts, &shown).lead);
            let expected = format!("Die Kopie ist da und der Abgleich eingerichtet. {pause}{then}");
            assert_eq!(says.expect("a sentence"), expected);
        }
    }
}

/// A site of SharePoint is looked at in the same way as a OneDrive, and nobody should
/// look for their vault in the wrong one of the two.
#[test]
fn every_page_names_the_place_the_file_is_in() {
    for there in there_steps::every_page(Cloud::OneDrive, true, "Haus") {
        for (is_on_a_site, name, other) in [
            (false, "OneDrive", "SharePoint"),
            (true, "SharePoint", "OneDrive"),
        ] {
            let at = Shown {
                place: Some("Haus".into()),
                is_on_a_site,
                ..shown(&there)
            };
            let page = || page_of(&there, &facts(), &at);
            let Stage::Route(route) = page().stage else {
                panic!("the way");
            };
            assert_eq!(route.place.as_deref(), Some(name), "{:?}", there.page());
            for language in Language::ALL {
                let says = with(language, || texts(&page()));
                assert!(!says.has(other), "{:?}", there.page());
            }
        }
    }
}

/// The check is the promise that both files are the same.
#[test]
fn the_check_stands_only_at_the_end() {
    for there in every_page("Haus") {
        let Stage::Route(route) = of_the_file(&there, &facts()).stage else {
            panic!("the way");
        };
        let is_done = there.page() == TherePage::Done;
        assert_eq!(route.first == Leg::Connected, is_done, "{:?}", there.page());
        assert!(route.is_there, "the file is there from the beginning");
    }
}

// Choosing it.

fn to_choose(join: &Join, is_in_browser: bool) -> Page {
    let shown = which::Shown {
        is_in_browser,
        ..which::Shown::default()
    };
    which::page(join, &facts(), shown, SystemTime::now())
}

#[test]
fn every_page_to_choose_a_file_is_whole() {
    let mut seen = BTreeSet::new();
    for join in join_steps::every_page_to_choose(STRANGE) {
        for is_in_browser in [false, true] {
            let page = || to_choose(&join, is_in_browser);
            whole(&[STRANGE_SHOWN], || texts(&page()));
            holds(&page(), false);
        }
        seen.insert(join.page() as u8);
    }
    // One that a link leads to is looked into at once.
    assert_eq!(seen.len(), 8, "a page that no test sees");
}

/// FerrisPass looks what the file is, and does not only take it.
#[test]
fn choosing_a_file_says_what_comes_next() {
    for join in join_steps::every_page_to_choose("Haus") {
        let page = german(|| to_choose(&join, false));
        let acts = page.acts();
        let has_some = !join.choices().is_empty();
        let is_a_list = join.page() == JoinPage::Which;
        assert_eq!(acts.contains(&Act::TakeIt), is_a_list);
        let takes = page.main.as_ref().is_some_and(|main| main.has_return);
        assert!(!is_a_list || takes == has_some);
        let says = texts(&page).has("ob es derselbe Tresor ist wie hier");
        assert_eq!(says, is_a_list && has_some && join.trouble().is_none());
        // A link that is none leads nowhere.
        if join.page() == JoinPage::Link {
            let is_good = join.link().is_some() && !join.link_is_odd();
            assert_eq!(takes, is_good && !join.is_waiting());
        }
    }
}
