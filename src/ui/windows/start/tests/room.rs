//! Every page in German with the longest names that get through, at both text
//! sizes and on a display with little room. The title and the main action are
//! always there, and nothing lies behind them: what has no room between them
//! scrolls.
//!
//! Letters are wider in a test than in the app, so a line breaks earlier here
//! and a page is longer.
//!
//! Where a page scrolls, somebody has to see it: a line that follows shows
//! through the fade above the main action. By chance the edge can fall between
//! two parts all the same. Each such page is named here, so that no other joins
//! them unseen.

use std::cell::RefCell;

use gpui::{ScrollDelta, ScrollEvent};

use super::*;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::app::start::Place;
use crate::app::unlock::failure::UnlockFailure;
use crate::i18n::Language;
use crate::i18n::shown_in::with;
use crate::keepass::create::CreateError;
use crate::sync::graph::DriveItemHit;
use crate::sync::shared_vault::{Account, OneDrive, Stop};
use crate::ui::ds;
use crate::ui::ds::components::main_window::{FOLD, GONE_ROWS};
use crate::ui::ds::components::start::goes_on;
use crate::ui::ds::tokens::{TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};
use crate::ui::ds::typography::u;

/// Longer than anything a page shows of a name.
const LONG: &str = "Zugänge für den Umbau Nordhafen, Halle sieben bis elf, mit allen Baustellen";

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

/// Every page but these shows that it goes on. They do not in the wide letters
/// of a test. In the letters of the app each of them cuts a line.
#[track_caller]
fn all_tell_that_they_go_on_but(these: &[&str]) {
    assert_eq!(WITHOUT_A_SIGN.take(), these);
}

/// The page has its title and its main action, whatever is between them.
#[track_caller]
fn has_room(app: &Start, cx: &mut TestAppContext, what: &str) {
    for (text, width, height) in WINDOWS {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
        let mut cx = app.see(cx);
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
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
        assert!(title.left() > sheet.left() && title.right() < sheet.right());
        // Enough to read by, and to see that there is more.
        assert!(middle.size.height > px(100.), "{about}: {middle:?}");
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
        let Some(foot) = bounds("fp-start-foot") else {
            assert!(middle.bottom() <= sheet.bottom(), "{about}");
            continue;
        };
        assert!(middle.bottom() <= foot.top(), "{about}");
        assert!(foot.bottom() <= sheet.bottom(), "{about}");
        let action = bounds("fp-main-action").expect("the main action");
        assert!(foot.contains(&action.center()), "{about}");
    }
}

fn in_german(test: impl FnOnce()) {
    with(Language::German, test);
}

#[gpui::test]
fn a_new_vault_has_room(cx: &mut TestAppContext) {
    in_german(|| {
        let app = start(cx);
        has_room(&app, cx, "the welcome");
        let folder = home().join(format!("Neu, {LONG}"));
        fs::create_dir_all(&folder).unwrap();
        app.keys(cx, "1");
        let far = Place::Folder(folder);
        app.with(cx, |view, _, cx| {
            view.act(cx, |flow| {
                flow.type_name(LONG);
                flow.choose_place(far);
            });
        });
        has_room(&app, cx, "the place");
        app.keys(cx, "enter");
        app.on(cx, Step::Words);
        has_room(&app, cx, "the words");
        let words = app.flow(cx, |flow| flow.words().unwrap().password().to_owned());
        app.keys(cx, "enter");
        app.type_text(cx, "eins zwei drei vier fünf");
        app.keys(cx, "enter");
        has_room(&app, cx, "the words that were others");

        app.with(cx, |view, _, cx| {
            view.act(cx, FirstStart::look_again);
            view.act(cx, FirstStart::make_up_own);
        });
        app.type_text(cx, "Sommer2026");
        has_room(&app, cx, "an easy password");
        app.with(cx, |view, _, cx| {
            view.act(cx, |flow| flow.type_own("Regen tuba blechdach sieben"));
        });
        app.keys(cx, "enter");
        app.on(cx, Step::Confirm);
        app.type_text(cx, "nein");
        app.keys(cx, "enter");
        has_room(&app, cx, "an own password that was another one");

        app.with(cx, |view, _, cx| {
            view.act(cx, FirstStart::look_again);
            view.act(cx, FirstStart::use_words);
        });
        app.on(cx, Step::Words);
        let now = app.flow(cx, |flow| flow.words().unwrap().password().to_owned());
        assert_eq!(now, words);
        app.keys(cx, "enter");
        app.type_text(cx, &words);
        app.keys(cx, "enter");
        cx.run_until_parked();
        app.on(cx, Step::Sheet);
        has_room(&app, cx, "the sheet");
        app.with(cx, |view, _, cx| {
            view.act(cx, |flow| {
                flow.show_secret(true);
                flow.pdf_saved(false);
            });
        });
        has_room(&app, cx, "the sheet with the words");
        cx.update(|cx| lock_all(LockReason::Idle, cx));
        cx.run_until_parked();
        has_room(&app, cx, "the sheet after a lock");
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::sheet_done));
        has_room(&app, cx, "the new vault");
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::ready_done));
        has_room(&app, cx, "the shortcut");
        all_tell_that_they_go_on_but(&[]);
    });
}

/// When the words open, what hides them is in view as a whole, with large text in
/// a low window as well. Whoever has scrolled down to "Show" does not have to
/// scroll back. So it is for an own password.
#[gpui::test]
fn what_hides_the_words_is_in_view(cx: &mut TestAppContext) {
    for own in [false, true] {
        in_german(|| {
            let app = start(cx);
            let name = if own {
                "Eigenes offen"
            } else {
                "Wörter offen"
            };
            let mut typed = app.up_to_the_words(cx, name);
            if own {
                typed = "Regen tuba blechdach sieben".into();
                app.with(cx, |view, _, cx| {
                    view.act(cx, FirstStart::look_again);
                    view.act(cx, FirstStart::make_up_own);
                });
                app.type_text(cx, &typed);
                app.keys(cx, "enter");
                app.on(cx, Step::Confirm);
            }
            app.type_text(cx, &typed);
            app.keys(cx, "enter");
            cx.run_until_parked();
            app.on(cx, Step::Sheet);
            for (text, width, height) in WINDOWS {
                cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
                app.see(cx).simulate_resize(size(px(width), px(height)));
                app.with(cx, |view, _, cx| {
                    view.act(cx, |flow| flow.show_secret(false));
                });
                scroll(&app, cx, -900.);
                app.with(cx, |view, _, cx| {
                    view.act(cx, |flow| flow.show_secret(true));
                });
                cx.run_until_parked();
                let mut cx = app.see(cx);
                let [row, title, middle] = ["fp-start-row", "fp-start-title", "fp-start-middle"]
                    .map(|part| cx.debug_bounds(part).expect(part));
                let about = format!("{own}, {width} by {height}: {row:?} in {middle:?}");
                assert!(row.top() >= middle.top(), "{about}");
                assert!(row.bottom() <= middle.bottom(), "{about}");
                assert_eq!((row.left(), row.right()), (title.left(), title.right()));
            }
            app.close(cx);
        });
    }
}

/// Turns the wheel over the page, up with a plus.
fn scroll(app: &Start, cx: &mut TestAppContext, by: f32) {
    let mut window = app.see(cx);
    let middle = window.debug_bounds("fp-start-middle").expect("the middle");
    window.simulate_event(ScrollEvent {
        position: middle.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

/// A PDF that could not be saved is said in the middle of the page. It can be
/// read as a whole, wherever somebody has scrolled to before, and when the
/// window gets another width.
#[gpui::test]
fn what_went_wrong_with_the_sheet_is_clear_of_the_fades(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Zuhause");
    app.on(cx, Step::Sheet);
    for (text, width, height) in WINDOWS {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
        app.see(cx).simulate_resize(size(px(width), px(height)));
        for shows in [false, true] {
            for wheel in [0., 900.] {
                app.with(cx, |view, _, cx| {
                    view.act(cx, |flow| {
                        flow.show_secret(shows);
                        flow.pdf_saved(true);
                    });
                });
                for by in [900., -wheel] {
                    scroll(&app, cx, by);
                }
                app.with(cx, |view, _, cx| {
                    view.act(cx, |flow| flow.pdf_saved(false));
                });
                // A wider window has fewer lines above it.
                for wide in [width, width + 71.] {
                    app.see(cx).simulate_resize(size(px(wide), px(height)));
                    let about = format!("{shows}, {wheel} in a window of {wide} by {height}");
                    the_error_is_clear_of_the_fades(&app, cx, &about);
                }
                app.see(cx).simulate_resize(size(px(width), px(height)));
            }
        }
    }
}

/// Somebody has gone on with Tab when it is said, down to the last thing on the
/// page or past it.
#[gpui::test]
fn what_went_wrong_is_clear_wherever_the_keyboard_is(cx: &mut TestAppContext) {
    let app = start(cx);
    app.with_a_vault(cx, "Weiter mit Tab");
    app.on(cx, Step::Sheet);
    app.with(cx, |view, _, cx| {
        view.act(cx, |flow| flow.show_secret(true));
    });
    for (text, width, height) in WINDOWS {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
        app.see(cx).simulate_resize(size(px(width), px(height)));
        for n in 0..6 {
            app.with(cx, |view, _, cx| {
                view.act(cx, |flow| flow.pdf_saved(true));
            });
            app.keys(cx, "tab");
            app.with(cx, |_, window, cx| window.simulate_next_frame(cx));
            app.with(cx, |view, _, cx| {
                view.act(cx, |flow| flow.pdf_saved(false));
            });
            let about = format!("{n} in a window of {width} by {height}");
            the_error_is_clear_of_the_fades(&app, cx, &about);
        }
    }
}

#[track_caller]
fn the_error_is_clear_of_the_fades(app: &Start, cx: &mut TestAppContext, about: &str) {
    // The first frame knows where the line is, the next one shows it, and the
    // others leave it there.
    for _ in 0..3 {
        app.with(cx, |_, window, cx| window.simulate_next_frame(cx));
    }
    let mut window = app.see(cx);
    let [middle, says, end] = ["fp-start-middle", "fp-start-hint", "fp-start-end"]
        .map(|part| window.debug_bounds(part).expect(part));
    let rem = window.update(|window, _| window.rem_size());
    let [gone, more] = [GONE_ROWS, FOLD].map(|high| u(high).to_pixels(rem));
    // There is no fade at an end of the page.
    let is_at_the_end = end.bottom() <= middle.bottom() + px(1.);
    let more = if is_at_the_end { px(0.) } else { more };
    let about = format!("{about}: {says:?} in {middle:?}");
    assert!(says.top() + px(1.) >= middle.top() + gone, "{about}");
    assert!(says.bottom() <= middle.bottom() - more + px(1.), "{about}");
}

#[gpui::test]
fn a_place_that_does_not_work_has_room(cx: &mut TestAppContext) {
    in_german(|| {
        let app = start(cx);
        let words = app.up_to_the_words(cx, "Schon vergeben");
        // Somebody else was faster.
        fs::create_dir_all(file("Schon vergeben").parent().unwrap()).unwrap();
        fs::write(file("Schon vergeben"), "another one").unwrap();
        app.type_text(cx, &words);
        app.keys(cx, "enter");
        cx.run_until_parked();
        app.on(cx, Step::Place);
        assert_eq!(
            app.flow(cx, FirstStart::failure),
            Some(CreateError::NameTaken)
        );
        has_room(&app, cx, "a name that is taken");

        // The longest reason: a connected vault whose file is gone.
        let name = "Nicht an seinem Platz";
        fs::remove_file(joined_before(name)).unwrap();
        app.with(cx, |view, window, cx| {
            view.act(cx, |flow| {
                flow.type_name(name);
                flow.choose_place(Place::Folder(home()));
            });
            view.go_on(window, cx);
        });
        let why = app.flow(cx, FirstStart::failure);
        assert_eq!(why, Some(CreateError::FileMissing));
        has_room(&app, cx, "a place that belongs to another vault");
        app.with(cx, |view, _, cx| {
            view.act(cx, |flow| flow.type_name("Schon vergeben"));
        });

        // Whoever pressed the button sees why nothing came of it.
        for (text, width, height) in WINDOWS {
            cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
            app.see(cx).simulate_resize(size(px(width), px(height)));
            app.with(cx, |view, _, cx| {
                view.act(cx, |flow| flow.choose_place(Place::ThisMac));
            });
            assert_eq!(app.flow(cx, FirstStart::failure), None);
            app.with(cx, |view, window, cx| view.go_on(window, cx));
            assert!(app.flow(cx, FirstStart::failure).is_some());
            let mut cx = app.see(cx);
            let middle = cx.debug_bounds("fp-start-middle").expect("the middle");
            let says = cx.debug_bounds("fp-start-hint").expect("what is wrong");
            assert!(middle.contains(&says.center()), "{width} by {height}");
            assert!(says.bottom() <= middle.bottom() + px(1.));
        }
        all_tell_that_they_go_on_but(&[]);
    });
}

#[gpui::test]
fn a_file_that_is_there_has_room(cx: &mut TestAppContext) {
    in_german(|| {
        let app = start(cx);
        app.keys(cx, "2");
        has_room(&app, cx, "an existing file");
        let text = home().join(format!("{LONG}.pdf"));
        cx.update(|cx| incoming::open(text, cx));
        cx.run_until_parked();
        app.on(cx, Step::Open);
        has_room(&app, cx, "a file that is no vault");
        app.with(cx, |view, _, cx| view.act(cx, FirstStart::not_here));
        app.on(cx, Step::Elsewhere);
        has_room(&app, cx, "a file somewhere else");

        let folder = home().join(LONG);
        fs::create_dir_all(&folder).unwrap();
        let vault = folder.join(format!("{LONG}.kdbx"));
        fs::write(&vault, b"some vault").unwrap();
        cx.update(|cx| incoming::open(vault, cx));
        cx.run_until_parked();
        app.on(cx, Step::Unlock);
        has_room(&app, cx, "the lock screen");
        app.with(cx, |view, window, cx| {
            let key_file = home().join(format!("{LONG}.keyx"));
            view.use_key_file(Some(key_file), window, cx);
            view.state.update(cx, |state, cx| {
                let wrong = UnlockFailure::WrongPassword { key_file: true };
                state.set_unlock_error(wrong, cx);
            });
        });
        has_room(&app, cx, "a key file that does not fit");
        all_tell_that_they_go_on_but(&[]);
    });
}

/// An error comes in under the field somebody has just typed in. The field goes
/// up by the air the page gives away and, if that is not enough, by what the
/// page scrolls to show the error. It never goes out of view.
#[gpui::test]
fn a_field_stays_in_view_beside_an_error(cx: &mut TestAppContext) {
    /// What the page gives away at most above a field, in points: over the
    /// title, and between the words and the field.
    const GIVES: f32 = 14. + 9.9;
    let where_is = |app: &Start, cx: &mut TestAppContext, field: &'static str| {
        let mut cx = app.see(cx);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let [field, lead, middle] = [field, "fp-start-lead", "fp-start-middle"]
            .map(|part| cx.debug_bounds(part).unwrap_or_else(|| panic!("{part}")));
        assert!(field.top() >= middle.top() && field.bottom() <= middle.bottom());
        (field.top(), middle.top() - lead.top())
    };
    let stays = |app: &Start,
                 cx: &mut TestAppContext,
                 field: &'static str,
                 types: &dyn Fn(&mut TestAppContext),
                 is_wrong: &dyn Fn(&mut TestAppContext)| {
        for (text, width, height) in WINDOWS {
            cx.update(|cx| ds::apply_choice(ThemeChoice::Light, text, None, cx));
            app.see(cx).simulate_resize(size(px(width), px(height)));
            types(cx);
            let (before, _) = where_is(app, cx, field);
            is_wrong(cx);
            let (after, scrolled) = where_is(app, cx, field);
            let gives = px(GIVES * width / 460. + 0.5);
            let about = format!("{field} in a window of {width} by {height}");
            let up = before - after;
            assert!(up >= px(-0.5), "{about}: {before} to {after}");
            assert!(up <= gives + scrolled, "{about}: {up}, {scrolled} scrolled");
        }
    };
    in_german(|| {
        let app = start(cx);
        app.keys(cx, "1");
        fs::create_dir_all(file("Vergeben").parent().unwrap()).unwrap();
        fs::write(file("Vergeben"), "another one").unwrap();
        stays(
            &app,
            cx,
            "fp-start-part-0",
            &|cx| {
                app.type_name(cx, "Vergeben");
                assert_eq!(app.flow(cx, FirstStart::failure), None);
            },
            &|cx| {
                app.keys(cx, "enter");
                assert!(app.flow(cx, FirstStart::failure).is_some());
            },
        );

        let vault = home().join("Haushalt.kdbx");
        fs::write(&vault, b"some vault").unwrap();
        cx.update(|cx| incoming::open(vault, cx));
        cx.run_until_parked();
        app.on(cx, Step::Unlock);
        let says = |cx: &mut TestAppContext, wrong: Option<UnlockFailure>| {
            app.with(cx, |view, _, cx| {
                view.state.update(cx, |state, cx| match wrong {
                    Some(wrong) => state.set_unlock_error(wrong, cx),
                    None => state.clear_unlock_error(cx),
                });
            });
        };
        stays(&app, cx, "fp-capsule-field", &|cx| says(cx, None), &|cx| {
            says(cx, Some(UnlockFailure::WrongPassword { key_file: true }))
        });
    });
}

/// Ferris comes with his plug once nobody answers, and the page makes room for
/// him. It does so once: it stays there while somebody tries it again and again.
#[gpui::test]
fn the_page_moves_once_while_nobody_answers(cx: &mut TestAppContext) {
    with(Language::English, || {
        let app = start(cx);
        app.keys(cx, "3");
        let account = Account {
            address: "nora@nordhafen.example".into(),
            is_guest: false,
            one_drive: None,
        };
        let join = |cx: &mut TestAppContext, what: &dyn Fn(&mut Join)| {
            app.with(cx, |view, _, cx| {
                view.join_act(cx, |join| {
                    what(join);
                    None
                });
            });
            assert_eq!(app.page(cx), Page::Join(JoinPage::Looking));
            let mut cx = app.see(cx);
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
            let sheet = cx.debug_bounds("fp-start-sheet").expect("the sheet");
            (sheet, cx.debug_bounds("fp-start-beside"))
        };
        join(cx, &|join| {
            join.no_link();
            join.signed_in(account.clone());
        });
        let stopped = join(cx, &|join| join.failed(Stop::Offline));
        let him = stopped.1.expect("he is there");
        assert!(him.left() > px(0.) && him.bottom() <= stopped.0.top() + px(1.));
        for _ in 0..2 {
            assert_eq!(join(cx, &|join| drop(join.try_again())), stopped);
            assert_eq!(join(cx, &|join| join.failed(Stop::Offline)), stopped);
        }
    });
}

#[gpui::test]
fn a_shared_vault_has_room(cx: &mut TestAppContext) {
    in_german(|| {
        let _microsoft = microsoft("Raum", 200);
        let app = start(cx);
        app.keys(cx, "3");
        app.type_text(cx, "https://nordhafen.sharepoint.com/:f:/s/Beratung/EaBcD");
        has_room(&app, cx, "an odd link");
        app.with(cx, |view, _, cx| {
            view.join_act(cx, |join| {
                join.type_link(LINK);
                None
            });
        });
        app.keys(cx, "enter");
        has_room(&app, cx, "the sign-in");
        app.keys(cx, "enter");
        cx.run_until_parked();
        assert_eq!(app.page(cx), Page::Join(JoinPage::Code));
        has_room(&app, cx, "the code");

        // What Microsoft says, without asking it.
        let join = |cx: &mut TestAppContext, what: &dyn Fn(&mut Join)| {
            app.with(cx, |view, _, cx| {
                view.join_act(cx, |join| {
                    what(join);
                    None
                });
            });
            app.page(cx)
        };
        let account = |is_guest| Account {
            address: format!("{}@nordhafen.example", "vorname.nachname".repeat(4)),
            is_guest,
            one_drive: Some(OneDrive {
                organization: format!("{}.sharepoint.com", "nordhafen".repeat(6)),
                of: "vorname".into(),
            }),
        };
        let found = |n: usize| DriveItemHit {
            item_id: format!("{n}"),
            site_id: String::new(),
            drive_id: "drive".into(),
            name: format!("{LONG} {n}.kdbx"),
            web_url: format!(
                "https://{}.sharepoint.com/sites/{LONG}/{LONG}/{n}.kdbx",
                "hafenbau".repeat(6)
            ),
            path: String::new(),
            last_modified: "2026-12-23T08:12:00Z".into(),
        };
        let page = join(cx, &|join| drop(join.signed_in(account(false))));
        assert_eq!(page, Page::Join(JoinPage::Looking));
        has_room(&app, cx, "the search");
        let page = join(cx, &|join| join.found(found(1)));
        assert_eq!(page, Page::Join(JoinPage::Found));
        has_room(&app, cx, "what was found");
        let page = join(cx, &|join| join.failed(Stop::Blocked));
        assert_eq!(page, Page::Join(JoinPage::Blocked));
        has_room(&app, cx, "a refusal");
        let page = join(cx, &|join| {
            join.signed_in(account(false));
            join.failed(Stop::NoAccess);
        });
        assert_eq!(page, Page::Join(JoinPage::NoAccess));
        has_room(&app, cx, "a file for others");

        join(cx, &|join| {
            join.other_link();
            join.no_link();
            join.signed_in(account(true));
        });
        let page = join(cx, &|join| join.listed((0..12).map(found).collect()));
        assert_eq!(page, Page::Join(JoinPage::Which));
        has_room(&app, cx, "the list");
        let list = app.see(cx).debug_bounds("fp-vault-rows").expect("the list");
        let middle = app.see(cx).debug_bounds("fp-start-middle").unwrap();
        assert!(list.bottom() <= middle.bottom(), "the list scrolls itself");
        let [above, below] =
            [GONE_ROWS, FOLD].map(|high| px(high * TEXT_SIZE_LARGE / TEXT_SIZE_STANDARD));
        // The arrows go down to the last vault and back, and the chosen one is
        // never under the fade that says there is more.
        let there = (1..12).map(|n| (1, n));
        let back = (0..11).rev().map(|n| (-1, n));
        for (by, n) in there.chain(back) {
            app.with(cx, |view, _, cx| assert!(view.move_vault(by, cx)));
            cx.run_until_parked();
            let row = app.see(cx).debug_bounds(format!("fp-vault-{n}").leak());
            let row = row.expect("the chosen vault");
            assert!(n == 0 || row.top() >= list.top() + above, "{n}");
            assert!(n == 11 || row.bottom() <= list.bottom() - below, "{n}");
        }
        let page = join(cx, &|join| join.listed(Vec::new()));
        assert_eq!(page, Page::Join(JoinPage::Nothing));
        has_room(&app, cx, "an empty list");
        all_tell_that_they_go_on_but(&[]);
    });
}
