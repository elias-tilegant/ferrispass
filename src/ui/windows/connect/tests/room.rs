//! Every page with the longest names that get through, in both languages, at
//! both text sizes and on a display with little room. The title and the main
//! action are always there, and nothing lies behind them: what has no room
//! between them scrolls.
//!
//! Letters are wider in a test than in the app, so a line breaks earlier here
//! and a page is longer.
//!
//! Where a page scrolls, somebody has to see it, as on the pages of the first
//! start. Those where the edge falls between two parts are named here.

use std::cell::RefCell;

use gpui::{px, size};

use super::*;
use crate::app::connect::{again, copy};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::app::start::join::tests as joins;
use crate::i18n::Language;
use crate::i18n::shown_in::with as speaking;
use crate::sync::config::{SyncConfig, SyncProvider};
use crate::sync::shared_vault::Stop;
use crate::ui::ds;
use crate::ui::ds::components::start::goes_on;

/// Longer than anything a page shows of a name.
const LONG: &str = "Zugänge für den Umbau Nordhafen, Halle sieben bis elf, mit allen Baustellen";
const ACCOUNT: &str = "annegret.von-der-heiden-weissenfels@zugaenge.nordhafen-umbau.example";

/// The window at both text sizes, and as high as it is on a display of 1024
/// by 640 with a menu bar and a Dock.
const WINDOWS: [(TextSize, f32, f32); 4] = [
    (TextSize::Standard, 460., 580.),
    (TextSize::Large, 531., 669.),
    (TextSize::Standard, 460., 530.),
    (TextSize::Large, 531., 530.),
];

thread_local! {
    /// The pages that go on below without a sign of it.
    static WITHOUT_A_SIGN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Every page but these shows that it goes on. They are named with names as long
/// as they get and in the wide letters of a test. In the letters of the app each
/// of them cuts a line.
#[track_caller]
fn all_tell_that_they_go_on_but(these: &[&str]) {
    assert_eq!(WITHOUT_A_SIGN.take(), these);
}

/// The sheet slides to where the page needs it. On the way it has the room of the
/// page before, and that is not what somebody reads.
fn comes_to_rest(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// The page has its title and its main action, whatever is between them.
#[track_caller]
fn has_room(cx: &mut TestAppContext, what: &str) {
    for (text, width, height) in WINDOWS {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
        let mut cx = see(cx);
        cx.simulate_resize(size(px(width), px(height)));
        comes_to_rest(&mut cx);
        let about = format!("{what} in a window of {width} by {height}");
        if goes_on::is_not_to_be_seen(&mut cx) {
            WITHOUT_A_SIGN.with_borrow_mut(|pages| {
                if !pages.contains(&about) {
                    pages.push(about.clone());
                }
            });
        }
        let mut bounds = |part: &'static str| cx.debug_bounds(part);
        let sheet = bounds("fp-start-sheet").expect("the sheet");
        let title = bounds("fp-start-title").expect("the title");
        let middle = bounds("fp-start-middle").expect("the middle");
        assert!(sheet.bottom() < px(height), "{about}");
        assert!(title.top() > sheet.top(), "{about}");
        assert!(title.bottom() <= middle.top(), "{about}");
        // As far from one side as from the other.
        assert_eq!(
            title.left() - sheet.left(),
            sheet.right() - title.right(),
            "{about}"
        );
        // Three lines are enough to see that there is more. The way of the
        // file and the longer words above them take the rest.
        assert!(middle.size.height > px(70.), "{about}: {middle:?}");
        // Ferris beside what went wrong is there as a whole and takes only room
        // that the page does not need, or he is not there at all.
        if let Some(him) = bounds("fp-start-beside").filter(|him| him.left() < px(width)) {
            assert!(
                him.top() > px(44. * width / 460.) - px(1.),
                "{about}: {him:?}"
            );
            assert!(him.bottom() <= sheet.top() + px(1.), "{about}: {him:?}");
            let page = bounds("fp-start-end").expect("the end");
            assert!(page.bottom() <= middle.bottom() + px(1.), "{about}");
        }
        // Steps to follow are of more use than the picture over them.
        if bounds("fp-start-scene").is_some() && bounds("fp-step-0").is_some() {
            let end = bounds("fp-start-end").expect("the end");
            assert!(end.bottom() <= middle.bottom() + px(1.), "{about}");
        }
        let Some(foot) = bounds("fp-start-foot") else {
            assert!(middle.bottom() <= sheet.bottom(), "{about}");
            continue;
        };
        assert!(middle.bottom() <= foot.top(), "{about}");
        assert!(foot.bottom() <= sheet.bottom(), "{about}");
        let action = bounds("fp-main-action").expect("the main action");
        assert!(foot.contains(&action.center()), "{about}");
        // A line that stands last does not sit on the button.
        if let Some(line) = bounds("fp-connect-line") {
            let content = bounds("fp-start-end").expect("the end");
            let room = px(12. * width / 460.);
            assert!(content.bottom() - line.bottom() > room - px(0.5), "{about}");
        }
    }
}

/// What the app would know of a vault with names like these.
fn facts(at: At, key_file: bool) -> Facts {
    let has_a_copy = match at {
        At::Copy(page) => matches!(page, CopyPage::Done | CopyPage::Late | CopyPage::Syncing),
        At::There(page) => page.is_tied(),
        At::Which(_) => false,
        At::Again(_) | At::Elsewhere => true,
    };
    let address = format!("https://nordhafen-my.sharepoint.com/personal/a/Documents/{LONG}.kdbx");
    Facts {
        name: LONG.into(),
        file: format!("/Users/n/{LONG}/{LONG}.kdbx").into(),
        is_listed: true,
        in_icloud: false,
        is_open: true,
        has_the_last_save: true,
        has_password: true,
        key_file: key_file.then(|| format!("/Users/n/{LONG}.keyx").into()),
        size: Some(1_234_567),
        settings: has_a_copy.then(|| SyncConfig {
            provider: SyncProvider::SharePoint,
            remote_url: address.replace(' ', "%20"),
            account_email: ACCOUNT.into(),
            ..SyncConfig::new_icloud("/v".into(), "/there".into(), String::new(), String::new())
        }),
        sync: None,
        others: vec![LONG.into(), "Haus".into(), LONG.into()],
        now: chrono::Local::now(),
    }
}

/// Shows the page there is now with those names, and looks at it.
fn looks_at(cx: &mut TestAppContext, what: &str) {
    // A page that says that FerrisPass looks comes a moment later.
    cx.executor().advance_clock(SOON);
    cx.run_until_parked();
    for key_file in [false, true] {
        with(cx, |view, _, cx| {
            view.facts = Some(facts(view.at, key_file));
            cx.notify();
        });
        has_room(cx, &format!("{what}, key file {key_file}"));
    }
}

fn in_both_languages(test: impl Fn()) {
    for language in Language::ALL {
        speaking(language, &test);
    }
}

#[gpui::test]
fn every_page_of_a_copy_has_room(cx: &mut TestAppContext) {
    let app = haus("room", cx);
    in_both_languages(|| {
        let mut cx = cx.clone();
        for copy in copy::tests::every_page(LONG) {
            // The window has turned to the file that has the name.
            if copy.page() == CopyPage::Taken {
                continue;
            }
            let what = format!("{:?} {:?}", copy.page(), copy.cloud());
            with(&mut cx, |view, _, cx| {
                let Steps::Copy(service) = &view.steps else {
                    panic!("a copy");
                };
                service.update(cx, |service, cx| service.show_for_test(copy, cx));
            });
            looks_at(&mut cx, &what);
        }
    });
    all_tell_that_they_go_on_but(&[
        "Plan ICloudDrive, key file false in a window of 531 by 530",
        "Plan ICloudDrive, key file true in a window of 531 by 530",
        "Plan ICloudDrive, key file false in a window of 460 by 530",
        "Done ICloudDrive, key file true in a window of 460 by 530",
        "MayBeThere OneDrive, key file false in a window of 531 by 530",
        "MayBeThere OneDrive, key file true in a window of 531 by 530",
    ]);
    app.end();
}

#[gpui::test]
fn every_page_about_a_file_that_is_there_has_room(cx: &mut TestAppContext) {
    let app = haus("room-there", cx);
    let files = [
        (Cloud::ICloudDrive, false),
        (Cloud::OneDrive, false),
        (Cloud::OneDrive, true),
    ];
    in_both_languages(|| {
        let mut cx = cx.clone();
        for (cloud, is_chosen) in files {
            for (n, there) in files::tests::every_page(cloud, is_chosen, LONG)
                .into_iter()
                .enumerate()
            {
                let what = format!("{n} {:?} {cloud:?} {is_chosen}", there.page());
                shows_a_file(there, LONG, &mut cx);
                looks_at(&mut cx, &what);
            }
        }
    });
    // In the letters of the app these two cut a line. What does not is the page of
    // somebody's own OneDrive in English, where less than a third of the next line
    // is to be seen.
    all_tell_that_they_go_on_but(&[
        "5 Same OneDrive false, key file false in a window of 531 by 530",
        "5 Same OneDrive false, key file true in a window of 531 by 530",
    ]);
    app.end();
}

#[gpui::test]
fn every_page_for_choosing_a_file_has_room(cx: &mut TestAppContext) {
    let app = haus("room-which", cx);
    in_both_languages(|| {
        let mut cx = cx.clone();
        for (n, join) in joins::every_page_to_choose(LONG).into_iter().enumerate() {
            let what = format!("{n} {:?}", join.page());
            shows_a_choice(join, LONG, &mut cx);
            looks_at(&mut cx, &what);
        }
    });
    all_tell_that_they_go_on_but(&[]);
    app.end();
}

/// Ferris comes with his plug once nobody answers, and the page makes room for
/// him. It does so once: it stays there while somebody tries it again and again.
#[gpui::test]
fn the_page_moves_once_while_nobody_answers(cx: &mut TestAppContext) {
    let app = haus("room-offline", cx);
    for (text, width, height) in WINDOWS {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
        let mut looks = |fails: usize, is_waiting: bool| {
            let mut join = Join::with_account(joins::account());
            join.no_link();
            for n in 0..fails {
                join.failed(Stop::Offline);
                if is_waiting || n + 1 < fails {
                    join.try_again();
                }
            }
            shows_a_choice(join, LONG, cx);
            let mut cx = see(cx);
            cx.simulate_resize(size(px(width), px(height)));
            comes_to_rest(&mut cx);
            let sheet = cx.debug_bounds("fp-start-sheet").expect("the sheet");
            (sheet, cx.debug_bounds("fp-start-beside"))
        };
        let stopped = looks(1, false);
        for (fails, is_waiting) in [(1, true), (2, false), (2, true)] {
            let about = format!("{fails} times, waits: {is_waiting}, {width} by {height}");
            assert_eq!(looks(fails, is_waiting), stopped, "{about}");
        }
    }
    app.end();
}

/// Whoever presses the button too soon sees what is missing, wherever that is.
#[gpui::test]
fn what_is_missing_comes_into_view(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-room-missing", cx);
    ask_for(About::Copy, app.vault(), cx);
    type Shows = fn(&mut TestAppContext);
    let pages: [(At, Shows); 3] = [
        (At::There(TherePage::DoesNotOpen), |cx| {
            let mut pages = files::tests::every_page(Cloud::OneDrive, true, LONG).into_iter();
            let page = pages.find(|there| there.page() == TherePage::DoesNotOpen);
            shows_a_file(page.expect("the page"), ACCOUNT, cx);
        }),
        (At::Which(JoinPage::Which), |cx| {
            let mut pages = joins::every_page_to_choose(LONG).into_iter();
            let page = pages.find(|join| join.page() == JoinPage::Which);
            shows_a_choice(page.expect("the page"), ACCOUNT, cx);
            see(cx).simulate_input("nowhere");
        }),
        (At::Which(JoinPage::Link), |cx| {
            let mut pages = joins::every_page_to_choose(LONG).into_iter();
            let page = pages.find(|join| join.page() == JoinPage::Link);
            shows_a_choice(page.expect("the page"), ACCOUNT, cx);
        }),
    ];
    let mut had_to_scroll = 0;
    for (page_at, shows) in pages {
        for (text, width, height) in WINDOWS {
            cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
            see(cx).simulate_resize(size(px(width), px(height)));
            with(cx, |view, window, cx| {
                view.begin(About::Copy, false, window, cx)
            });
            shows(cx);
            read(cx);
            comes_to_rest(&mut see(cx));
            let about = format!("{page_at:?} in a window of {width} by {height}");
            assert_eq!(at(cx), page_at, "{about}");
            let begins = |cx: &mut TestAppContext| {
                let lead = see(cx).debug_bounds("fp-start-lead");
                lead.expect("the first sentence").top()
            };
            let before = begins(cx);
            click(cx, "fp-main-action");
            for _ in 0..3 {
                comes_to_rest(&mut see(cx));
            }
            let mut window = see(cx);
            let [middle, line] = ["fp-start-middle", "fp-connect-line"]
                .map(|part| window.debug_bounds(part).expect(part));
            assert!(line.bottom() <= middle.bottom() + px(1.), "{about}");
            assert!(line.top() >= middle.top(), "{about}");
            had_to_scroll += usize::from(begins(cx) < before - px(1.));
        }
    }
    assert!(had_to_scroll > 0, "every page has room for it");
    app.end();
}

#[gpui::test]
fn every_page_of_signing_in_again_has_room(cx: &mut TestAppContext) {
    let app = haus("room-again", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    in_both_languages(|| {
        let mut cx = cx.clone();
        for again in again::tests::every_page(ACCOUNT) {
            let what = format!("{:?}", again.page());
            with(&mut cx, |view, _, cx| {
                let Steps::Again(service) = &view.steps else {
                    panic!("signing in again");
                };
                service.update(cx, |service, cx| service.show_for_test(again, cx));
            });
            looks_at(&mut cx, &what);
        }
    });
    all_tell_that_they_go_on_but(&[]);
    app.end();
}

/// Where the steps have room below it, the picture of the way is there, and it
/// comes back with the room.
#[gpui::test]
fn the_picture_of_the_way_goes_before_a_step(cx: &mut TestAppContext) {
    let app = haus("room-picture", cx);
    ask_for(About::Elsewhere, app.vault(), cx);
    with(cx, |view, _, cx| {
        view.facts = Some(facts(view.at, false));
        cx.notify();
    });
    let mut cx = see(cx);
    for (height, is_there) in [(900., true), (530., false), (900., true)] {
        cx.simulate_resize(size(px(460.), px(height)));
        comes_to_rest(&mut cx);
        let scene = cx.debug_bounds("fp-start-scene");
        assert_eq!(scene.is_some(), is_there, "{height}");
        let sheet = cx.debug_bounds("fp-start-sheet").expect("the sheet");
        assert_eq!(sheet.top() < px(60.), !is_there, "{height}");
        assert!(cx.debug_bounds("fp-step-3").is_some(), "{height}");
    }
    app.end();
}

#[gpui::test]
fn the_steps_for_another_mac_have_room(cx: &mut TestAppContext) {
    let app = haus("room-elsewhere", cx);
    ask_for(About::Elsewhere, app.vault(), cx);
    in_both_languages(|| looks_at(&mut cx.clone(), "another Mac"));
    all_tell_that_they_go_on_but(&["another Mac, key file true in a window of 460 by 530"]);
    app.end();
}
