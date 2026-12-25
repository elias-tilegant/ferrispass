//! Every page with the longest names that get through, in both languages, at
//! both text sizes and on a display with little room. The title and the main
//! action are always there, and nothing lies behind them: what has no room
//! between them scrolls.
//!
//! Letters are wider in a test than in the app, so a line breaks earlier here
//! and a page is longer.

use gpui::{px, size};

use super::*;
use crate::app::connect::{again, copy};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::Language;
use crate::i18n::shown_in::with as speaking;
use crate::sync::config::{SyncConfig, SyncProvider};
use crate::ui::ds;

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

/// The page has its title and its main action, whatever is between them.
#[track_caller]
fn has_room(cx: &mut TestAppContext, what: &str) {
    for (text, width, height) in WINDOWS {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
        let mut cx = see(cx);
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        let about = format!("{what} in a window of {width} by {height}");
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
            let content = bounds("fp-start-content").expect("the content");
            let room = px(12. * width / 460.);
            assert!(content.bottom() - line.bottom() > room - px(0.5), "{about}");
        }
    }
}

/// What the app would know of a vault with names like these.
fn facts(at: At, key_file: bool) -> Facts {
    let has_a_copy = match at {
        At::Copy(page) => matches!(page, CopyPage::Done | CopyPage::Late | CopyPage::Syncing),
        At::Again(_) | At::Elsewhere => true,
    };
    let address = format!("https://nordhafen-my.sharepoint.com/personal/a/Documents/{LONG}.kdbx");
    Facts {
        name: LONG.into(),
        file: format!("/Users/n/{LONG}/{LONG}.kdbx").into(),
        is_listed: true,
        in_icloud: false,
        is_open: true,
        has_a_page: true,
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
    app.end();
}

#[gpui::test]
fn the_steps_for_another_mac_have_room(cx: &mut TestAppContext) {
    let app = haus("room-elsewhere", cx);
    ask_for(About::Elsewhere, app.vault(), cx);
    in_both_languages(|| looks_at(&mut cx.clone(), "another Mac"));
    app.end();
}
