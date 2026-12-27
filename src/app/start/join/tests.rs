use std::time::Duration;

use proptest::prelude::*;

use super::*;
use crate::i18n::{Language, shown_in};

const LINK: &str = "https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD?e=1";
const OTHER: &str = "https://hafenbau.sharepoint.com/:u:/s/Umbau/EaBcD?e=1";

fn code() -> Code {
    Code {
        code: "KTRW4HPQ".into(),
        address: "https://microsoft.com/devicelogin".into(),
        valid_until: SystemTime::now() + Duration::from_secs(900),
    }
}

pub(crate) fn account() -> Account {
    Account {
        address: "n.weiss@nordhafen.example".into(),
        is_guest: false,
        one_drive: None,
    }
}

fn file(name: &str, folder: &str) -> DriveItemHit {
    DriveItemHit {
        item_id: name.into(),
        site_id: String::new(),
        drive_id: "drive".into(),
        name: format!("{name}.kdbx"),
        web_url: format!("https://nordhafen.sharepoint.com/sites/{folder}/{name}.kdbx"),
        path: String::new(),
        last_modified: "2026-12-23T08:12:00Z".into(),
    }
}

fn at_the_code() -> Join {
    let mut join = Join::new();
    join.type_link(LINK);
    assert_eq!(join.link_done(), None);
    join.sign_in().unwrap();
    join.code_came(code());
    join
}

fn at_the_facts() -> Join {
    let mut join = at_the_code();
    join.signed_in(account()).unwrap();
    join.found(file("Team", "Beratung"));
    join
}

fn at_the_list() -> Join {
    let mut join = Join::new();
    join.no_link();
    join.sign_in().unwrap();
    join.code_came(code());
    assert_eq!(join.signed_in(account()), Some(Ask::List));
    join.listed(three());
    join
}

fn three() -> Vec<DriveItemHit> {
    vec![
        file("Team Beratung", "Beratung/Dokumente"),
        file("Projekt Hafen", "Projekte/Zug%C3%A4nge"),
        file("Umzug", "Verwaltung/Shared%20Documents"),
    ]
}

/// Every page on the way to a file for a vault that is open here. Whoever has signed
/// in is called `name`, and so are the files.
pub(crate) fn every_page_to_choose(name: &str) -> Vec<Join> {
    type Step<'a> = &'a dyn Fn(&mut Join);
    let account = || Account {
        address: name.into(),
        ..account()
    };
    let mut all = Vec::new();
    let mut at = |steps: &[Step]| {
        let mut join = Join::with_account(account());
        join.no_link();
        steps.iter().for_each(|step| step(&mut join));
        all.push(join);
    };
    let one = || file(name, name);
    let listed: Step = &|join| join.listed((0..12).map(|_| one()).collect());
    let nothing: Step = &|join| join.listed(Vec::new());
    let paste: Step = &|join| join.other_link();
    let link: Step = &|join| {
        join.type_link(LINK);
        join.link_done();
    };
    let anew: Step = &|join| join.sign_in_anew();
    let sign_in: Step = &|join| {
        join.sign_in();
    };
    let has_code: Step = &|join| join.code_came(code());
    let gone: Step = &|join| {
        join.take();
        join.failed(Stop::NoVault);
    };
    at(&[]);
    at(&[listed]);
    at(&[listed, &|join| join.type_search("nowhere")]);
    at(&[listed, gone]);
    at(&[nothing]);
    at(&[listed, paste]);
    at(&[listed, paste, &|join| join.type_link(LINK)]);
    at(&[listed, paste, &|join| {
        join.type_link("example.invalid");
        join.link_done();
    }]);
    at(&[listed, paste, link]);
    at(&[listed, paste, link, &|join| join.failed(Stop::NoVault)]);
    for stop in [Stop::NoAccess, Stop::Offline, Stop::Busy, Stop::Other] {
        at(&[&|join| join.failed(stop)]);
        at(&[listed, paste, link, &|join| join.failed(stop)]);
    }
    let to_the_sign_in: [&[Step]; 2] = [
        &[listed, anew],
        &[listed, paste, link, &|join| {
            join.signed_out();
        }],
    ];
    for before in to_the_sign_in {
        at(before);
        for ends in [
            Stop::Declined,
            Stop::CodeExpired,
            Stop::Offline,
            Stop::Blocked,
        ] {
            at(&[before, &[sign_in]].concat());
            at(&[before, &[sign_in, has_code]].concat());
            at(&[before, &[sign_in, has_code, &|join| join.failed(ends)]].concat());
        }
        at(&[before, &[sign_in, has_code, &|join| join.browser_says_no()]].concat());
    }
    for stop in [Stop::NoAccess, Stop::Offline, Stop::Busy, Stop::Other] {
        at(&[&|join| join.failed(stop), &|join| {
            join.try_again();
        }]);
    }
    all
}

/// Somebody who has signed in for the copy is not asked again, whatever the link.
#[test]
fn an_account_that_is_signed_in_is_tried_first() {
    let mut join = Join::with_account(account());
    assert_eq!(join.no_link(), Some(Ask::List));
    join.listed(three());
    for link in [LINK, OTHER] {
        join.other_link();
        join.type_link(link);
        assert!(matches!(join.link_done(), Some(Ask::Look(_))));
        join.failed(Stop::NoAccess);
    }
    // From then on it is the one for this link and for no other one.
    join.sign_in_anew();
    assert!(join.sign_in().is_some());
    join.code_came(code());
    join.signed_in(account());
    join.back();
    join.type_link(LINK);
    assert_eq!(join.link_done(), None);
    assert_eq!(join.page(), Page::SignIn);
}

/// Whoever wants to paste a link after all finds the list again.
#[test]
fn from_the_link_back_to_the_list() {
    let mut join = Join::with_account(account());
    join.no_link();
    join.listed(three());
    join.type_search("umzug");
    join.other_link();
    join.type_link(LINK);
    assert!(join.back_to_the_list());
    assert_eq!((join.page(), join.search()), (Page::Which, "umzug"));
    assert_eq!(join.choices().len(), 1);
    assert_eq!(join.take(), Some(Ask::Fetch(Box::new(three().remove(2)))));
    join.fetch_is_over();
    assert!(!join.back_to_the_list(), "there is nothing before it");

    // The page for a link is before what the link leads to.
    join.other_link();
    join.type_link(LINK);
    join.link_done();
    join.failed(Stop::NoAccess);
    assert!(join.back_to_the_list());
    assert_eq!(join.page(), Page::Link);

    // The list was that of another account.
    join.link_done();
    join.signed_out();
    join.sign_in();
    join.code_came(code());
    join.signed_in(account());
    join.back();
    assert!(!join.back_to_the_list());
}

/// Every way back ends outside, from every page.
#[test]
fn whoever_goes_back_while_choosing_gets_out() {
    for mut join in every_page_to_choose("Haus") {
        let page = join.page();
        let steps = (0..5).take_while(|_| join.back_to_the_list()).count();
        assert!(steps < 5, "{page:?}");
    }
}

#[test]
fn with_a_link() {
    let mut join = Join::new();
    join.type_link(LINK);
    assert_eq!(join.link_done(), None);
    assert_eq!(join.page(), Page::SignIn);
    // At the organization of the link. Somebody invited from outside gets in
    // only there.
    let tenant = Some("nordhafen.onmicrosoft.com".into());
    assert_eq!(join.sign_in(), Some(Ask::Code { tenant }));
    assert_eq!(join.page(), Page::SignIn, "until the code is there");
    join.code_came(code());
    assert_eq!(join.page(), Page::Code);
    let look = join.signed_in(account()).unwrap();
    assert!(matches!(look, Ask::Look(link) if Some(&link) == join.link()));
    // The code has done its work, and nobody waits for the browser any more.
    assert_eq!((join.page(), join.code()), (Page::Looking, None));
    assert!(join.is_waiting() && join.sign_in().is_none());
    join.browser_says_no();
    assert_eq!(join.page(), Page::Looking);
    join.found(file("Team", "Beratung"));
    assert_eq!(join.page(), Page::Found);
    assert_eq!(join.code(), None);
    let taken = join.take().unwrap();
    assert_eq!(taken, Ask::Fetch(Box::new(file("Team", "Beratung"))));
    assert_eq!(join.take(), None, "once is enough");
    join.fetch_is_over();
    assert_eq!((join.page(), join.is_waiting()), (Page::Found, false));
}

#[test]
fn a_link_that_leads_nowhere_is_said_when_it_is_pasted_or_sent() {
    let mut join = Join::new();
    assert_eq!(join.link_done(), None);
    join.type_link("   ");
    join.link_done();
    assert!(!join.link_is_odd(), "an empty field is no odd link");
    join.type_link("");
    for (typed, odd) in [("h", false), ("ht", false), ("https://example.com", true)] {
        join.type_link(typed);
        assert_eq!(join.link_is_odd(), odd, "{typed}");
    }
    join.type_link("https://example.co");
    assert!(!join.link_is_odd());
    join.link_done();
    assert!(join.link_is_odd());
    join.type_link(LINK);
    assert!(!join.link_is_odd());
}

#[test]
fn a_changed_link_is_not_answered_with_the_one_before() {
    let mut join = at_the_facts();
    assert!(join.back());
    assert!(matches!(join.link_done(), Some(Ask::Look(_))));
    let (asked, waited) = (join.question(), join.is_waiting());
    join.type_link(OTHER);
    assert!(waited && !join.is_waiting());
    assert_ne!(
        join.question(),
        asked,
        "an answer to the first link is late"
    );
    join.link_done();
    assert_eq!(join.page(), Page::SignIn, "it is another organization");
}

#[test]
fn without_a_link_there_is_a_list_to_search() {
    let mut join = at_the_list();
    assert_eq!(join.page(), Page::Which);
    let names =
        |join: &Join| -> Vec<String> { join.choices().iter().map(|it| it.name.clone()).collect() };
    join.choose(2);
    assert_eq!(join.chosen(), 2);
    // Also by its folders, and in any order.
    join.type_search("zugänge  pro");
    assert_eq!(names(&join), ["Projekt Hafen.kdbx"]);
    assert_eq!(join.chosen(), 0);
    let taken = join.take();
    assert!(matches!(taken, Some(Ask::Fetch(file)) if file.item_id == "Projekt Hafen"));

    // And by what the line says: the library has two names.
    let mut join = at_the_list();
    for (search, language) in [
        ("shared umzug", Language::German),
        ("dokumente umzug", Language::German),
        ("documents umzug", Language::English),
    ] {
        join.type_search(search);
        let found = shown_in::with(language, || names(&join));
        assert_eq!(found, ["Umzug.kdbx"], "{search}");
    }

    let mut join = at_the_list();
    join.type_search("gibt es nicht");
    assert!(join.choices().is_empty());
    assert_eq!(join.take(), None);
}

/// Something held "Use this one" up. Once that is out of the way the same vault
/// is fetched, and once only.
#[test]
fn what_was_held_up_is_taken_again() {
    let (mut join, file) = held_up();
    assert_eq!(join.take_held_up(), Some(Ask::Fetch(file)));
    assert_eq!(join.take_held_up(), None, "it is on its way");
    join.fetch_is_over();
    assert_eq!(join.take_held_up(), None, "nobody wants it any more");
}

/// By the time nothing is in the way any more, somebody can want something
/// else. Being on the same page again is not the same as having pressed there.
#[test]
fn what_nobody_wants_any_more_is_not_taken() {
    type Since = fn(&mut Join);
    let since: [(&str, Since); 5] = [
        ("another one", |join| join.choose(2)),
        ("left", |join| {
            join.back();
        }),
        ("left, and back", |join| {
            join.back();
            join.listed(three());
            join.choose(1);
        }),
        ("taken by hand", |join| {
            join.take().expect("it can be pressed again");
        }),
        ("taken by hand, and that is over", |join| {
            join.take().expect("it can be pressed again");
            join.fetch_is_over();
        }),
    ];
    for (what, since) in since {
        let (mut join, _) = held_up();
        since(&mut join);
        assert_eq!(join.take_held_up(), None, "{what}");
    }
}

/// The second vault of the list was taken, and something came first.
fn held_up() -> (Join, Box<DriveItemHit>) {
    let mut join = at_the_list();
    join.choose(1);
    let Some(Ask::Fetch(file)) = join.take() else {
        panic!("there is a vault to take");
    };
    join.is_held_up((*file).clone());
    (join, file)
}

#[test]
fn an_empty_list_can_be_asked_for_again() {
    let mut join = at_the_list();
    join.listed(Vec::new());
    assert_eq!(join.page(), Page::Nothing);
    assert_eq!(join.try_again(), Some(Ask::List));
    assert_eq!(join.page(), Page::Looking);
    join.listed(vec![file("Team", "Beratung")]);
    assert_eq!(join.page(), Page::Which);
}

/// Somebody moved it after the list was there.
#[test]
fn a_vault_that_is_gone_from_the_list_brings_a_new_list() {
    let mut join = at_the_list();
    assert_eq!(join.try_again(), None, "there is nothing wrong with it");
    join.take().unwrap();
    join.failed(Stop::NoVault);
    assert_eq!(
        (join.page(), join.trouble()),
        (Page::Which, Some(Stop::NoVault))
    );
    assert_eq!(join.try_again(), Some(Ask::List));
}

/// Without a link, the page for the link is no place to try again.
#[test]
fn a_search_that_failed_can_be_tried_again() {
    let mut join = at_the_list();
    join.back();
    for first in [true, false] {
        let ask = match first {
            true => join.no_link(),
            false => join.try_again(),
        };
        assert_eq!(ask, Some(Ask::List));
        join.failed(Stop::Offline);
        assert_eq!(
            (join.page(), join.trouble()),
            (Page::Looking, Some(Stop::Offline))
        );
    }
    // What went wrong is known until something else comes of it.
    join.try_again();
    assert_eq!(join.trouble(), None);
    assert_eq!(join.trouble_so_far(), Some(Stop::Offline));
    join.failed(Stop::Other);
    assert_eq!(join.trouble_so_far(), Some(Stop::Other));
    join.try_again();
    join.listed(Vec::new());
    assert_eq!(join.trouble_so_far(), None);
    join.try_again();
    assert_eq!(
        join.trouble_so_far(),
        None,
        "nothing went wrong before that"
    );
}

/// Whoever has no link after all does not wait until the one in the field was looked at.
#[test]
fn without_a_link_nobody_waits_for_the_look() {
    // Signed in before, so any link is tried and the list can be asked for at once.
    let mut join = Join::with_account(account());
    join.type_link(LINK);
    assert!(matches!(join.link_done(), Some(Ask::Look(_))));
    let of_the_link = join.question();
    assert_eq!(join.no_link(), Some(Ask::List));
    assert_eq!(join.page(), Page::Looking);
    assert_ne!(join.question(), of_the_link, "its answer is late");

    // Signed in for the link, so the list takes one more sign-in.
    let mut join = at_the_facts();
    join.back();
    assert!(matches!(join.link_done(), Some(Ask::Look(_))));
    let of_the_link = join.question();
    assert_eq!(join.no_link(), None);
    assert_eq!((join.page(), join.is_waiting()), (Page::SignIn, false));
    assert_ne!(join.question(), of_the_link, "its answer is late");
    assert!(join.sign_in().is_some());
}

#[test]
fn a_refusal_says_who_refused_what() {
    let mut join = at_the_code();
    join.browser_says_no();
    assert_eq!(join.refusal(), Some(Refusal::InTheBrowser));
    join.back();
    assert_eq!(join.refusal(), None);
    let mut join = at_the_code();
    join.failed(Stop::Blocked);
    assert_eq!(join.refusal(), Some(Refusal::ForTheAdministrator));

    let mut join = at_the_code();
    join.signed_in(account());
    join.failed(Stop::NoAccess);
    assert_eq!(join.refusal(), Some(Refusal::ToOpen));
    let mut join = at_the_list();
    join.take();
    join.failed(Stop::NoAccess);
    assert_eq!(join.refusal(), Some(Refusal::ToOpen), "one of the list");
    join.try_again();
    join.failed(Stop::NoAccess);
    assert_eq!(join.refusal(), Some(Refusal::ToSearch));
}

#[test]
fn every_stop_has_its_page() {
    let after = |stop| {
        let mut join = at_the_code();
        join.failed(stop);
        (join.page(), join.trouble())
    };
    assert_eq!(after(Stop::Blocked), (Page::Blocked, None));
    assert_eq!(after(Stop::Declined), (Page::SignIn, None));
    assert_eq!(
        after(Stop::CodeExpired),
        (Page::Code, Some(Stop::CodeExpired))
    );
    assert_eq!(after(Stop::Offline), (Page::SignIn, Some(Stop::Offline)));

    // Signed in, and then the file.
    let after = |stop| {
        let mut join = at_the_code();
        join.signed_in(account()).unwrap();
        join.failed(stop);
        (join.page(), join.trouble(), join.link_is_odd())
    };
    assert_eq!(after(Stop::NoAccess), (Page::NoAccess, None, false));
    assert_eq!(after(Stop::NoVault), (Page::Link, None, true));
    assert_eq!(after(Stop::Busy), (Page::Looking, Some(Stop::Busy), false));
    let expired = after(Stop::CodeExpired);
    assert_eq!(expired, (Page::Looking, Some(Stop::Other), false));
}

#[test]
fn a_new_code_comes_as_soon_as_somebody_asks_for_it() {
    let mut expired = at_the_code();
    expired.failed(Stop::CodeExpired);
    // Microsoft is still asked about this one, or a request hangs.
    let waits = at_the_code();
    for mut join in [waits, expired] {
        let asked = join.question();
        assert!(matches!(join.sign_in(), Some(Ask::Code { .. })));
        assert_ne!(join.question(), asked, "the old code counts no more");
        assert!(join.is_waiting() && join.trouble().is_none());
        assert_eq!(join.page(), Page::Code);
        assert!(!join.code().unwrap().is_there());
        assert_eq!(join.sign_in(), None, "one is on its way");
        let new = code();
        join.code_came(new.clone());
        assert_eq!(join.code(), Some(&new));
        assert!(join.signed_in(account()).is_some());
    }
}

/// Without a code there is nothing to type, and no button for another one.
#[test]
fn the_page_never_stays_without_a_code() {
    let mut join = at_the_code();
    join.failed(Stop::CodeExpired);
    assert_eq!(join.page(), Page::Code, "the old one is still there");
    join.sign_in().unwrap();
    join.failed(Stop::CodeExpired);
    assert_eq!(join.page(), Page::SignIn);
    assert!(join.sign_in().is_some());
}

#[test]
fn a_lock_forgets_everything_but_the_count() {
    let mut join = at_the_facts();
    join.take().unwrap();
    let asked = join.question();
    join.forget();
    assert_eq!((join.page(), join.typed()), (Page::Link, ""));
    assert!(join.account().is_none() && !join.is_waiting());
    assert!(join.question() > asked);
}

#[test]
fn the_same_organization_needs_no_second_sign_in() {
    let mut join = at_the_facts();
    join.other_link();
    assert_eq!((join.page(), join.typed()), (Page::Link, ""));
    join.type_link(LINK);
    assert!(matches!(join.link_done(), Some(Ask::Look(_))));
    // Another one does.
    let mut join = at_the_facts();
    join.other_link();
    join.type_link(OTHER);
    assert_eq!(join.link_done(), None);
    assert_eq!(join.page(), Page::SignIn);
}

#[test]
fn another_account_can_have_what_this_one_has_not() {
    let mut join = at_the_code();
    join.signed_in(account()).unwrap();
    join.failed(Stop::NoAccess);
    assert_eq!(join.account(), Some(&account()), "the page names it");
    assert!(matches!(join.try_again(), Some(Ask::Look(_))));
    join.failed(Stop::NoAccess);
    join.sign_in_anew();
    assert_eq!((join.page(), join.account()), (Page::SignIn, None));
}

#[test]
fn a_code_does_not_show_in_a_log() {
    assert!(!format!("{:?}", code()).contains("KTRW"));
}

#[derive(Clone, Debug)]
enum Act {
    Type(&'static str),
    LinkDone,
    NoLink,
    SignIn,
    BrowserSaysNo,
    Anew,
    Search(&'static str),
    Choose(usize),
    Take,
    TryAgain,
    OtherLink,
    Back,
    Lock,
    /// Microsoft answers what was asked last.
    Answer(u8),
    Fail(Stop),
}

fn act() -> impl Strategy<Value = Act> {
    let stop = proptest::sample::select(vec![
        Stop::Blocked,
        Stop::NoAccess,
        Stop::NoVault,
        Stop::CodeExpired,
        Stop::Declined,
        Stop::Offline,
        Stop::Busy,
        Stop::Other,
    ]);
    prop_oneof![
        3 => proptest::sample::select(vec![LINK, OTHER, "", "x"]).prop_map(Act::Type),
        3 => Just(Act::LinkDone),
        2 => Just(Act::NoLink),
        4 => Just(Act::SignIn),
        1 => Just(Act::BrowserSaysNo),
        1 => Just(Act::Anew),
        1 => proptest::sample::select(vec!["", "umzug", "nichts"]).prop_map(Act::Search),
        1 => (0usize..4).prop_map(Act::Choose),
        2 => Just(Act::Take),
        2 => Just(Act::TryAgain),
        1 => Just(Act::OtherLink),
        2 => Just(Act::Back),
        1 => Just(Act::Lock),
        9 => (0u8..3).prop_map(Act::Answer),
        2 => stop.prop_map(Act::Fail),
    ]
}

proptest! {
    /// Whatever somebody presses and whatever Microsoft says: the page has
    /// what it shows, the code is gone with its page, nothing is fetched
    /// that was not looked at, and no page is a dead end.
    #[test]
    fn a_walk_never_gets_lost(acts in proptest::collection::vec(act(), 1..60)) {
        let mut join = Join::new();
        let mut open: Option<(u64, Ask)> = None;
        for act in acts {
            let page = join.page();
            let before = join.question();
            let asked = match act {
                Act::Type(text) => { join.type_link(text); None }
                Act::LinkDone => join.link_done(),
                Act::NoLink => join.no_link(),
                Act::SignIn => join.sign_in(),
                Act::BrowserSaysNo => { join.browser_says_no(); None }
                Act::Anew => { join.sign_in_anew(); None }
                Act::Search(text) => { join.type_search(text); None }
                Act::Choose(n) => { join.choose(n); None }
                Act::Take => join.take(),
                Act::TryAgain => join.try_again(),
                Act::OtherLink => { join.other_link(); None }
                Act::Back => { join.back(); None }
                Act::Lock => { join.forget(); None }
                Act::Answer(n) => match open.take() {
                    Some((question, ask)) if question == join.question() => match ask {
                        Ask::Code { tenant } if !join.code().is_some_and(Code::is_there) => {
                            join.code_came(code());
                            open = Some((question, Ask::Code { tenant }));
                            None
                        }
                        Ask::Code { .. } => join.signed_in(account()),
                        Ask::Look(_) => { join.found(file("Team", "Beratung")); None }
                        Ask::List => {
                            join.listed((0..n).map(|n| file(&format!("Umzug {n}"), "a")).collect());
                            None
                        }
                        Ask::Fetch(_) => {
                            match n {
                                0 => join.failed(Stop::Offline),
                                _ => join.fetch_is_over(),
                            }
                            None
                        }
                    },
                    _ => None,
                },
                Act::Fail(stop) => {
                    if let Some((question, _)) = open.take() && question == join.question() {
                        join.failed(stop);
                    }
                    None
                }
            };
            prop_assert!(join.question() >= before, "a number is there twice");
            if let Some(ask) = asked {
                if matches!(ask, Ask::Fetch(_)) {
                    prop_assert!(matches!(page, Page::Found | Page::Which));
                }
                open = Some((join.question(), ask));
            }

            let is_open = open.as_ref().is_some_and(|(question, _)| *question == join.question());
            prop_assert_eq!(join.is_waiting(), is_open, "on {:?}", join.page());
            prop_assert_eq!(join.code().is_some(), join.page() == Page::Code);
            if join.code().is_some_and(|code| !code.is_there()) {
                prop_assert!(join.is_waiting(), "nobody asks for the new code");
            }
            prop_assert_eq!(join.file().is_some(), join.page() == Page::Found);
            if matches!(
                join.page(),
                Page::Looking | Page::Found | Page::Which | Page::Nothing | Page::NoAccess
            ) {
                prop_assert!(join.account().is_some());
            }
            if join.page() == Page::Looking {
                prop_assert!(join.is_waiting() != join.trouble().is_some(), "nothing goes on");
            }
            let is_refused = matches!(join.page(), Page::Blocked | Page::NoAccess);
            prop_assert_eq!(join.refusal().is_some(), is_refused);
            if join.trouble() == Some(Stop::NoVault) {
                prop_assert_eq!(join.page(), Page::Which);
            }
            // Three times back is out, from everywhere.
            let mut left = 0;
            let mut out = Join { page: join.page, ..Join::new() };
            while out.back() { left += 1; prop_assert!(left < 3); }
        }
    }
}
