//! What the window talks about can go away while it is there, and somebody can
//! want it for something else in the same moment.

use std::cell::Cell;
use std::rc::Rc;

use super::turning::shows_again;
use super::*;
use crate::app::VaultStatus;
use crate::sync::config::{self, SyncProvider};

/// The settings of a copy of "Haus" in iCloud Drive at `there`. Nothing in the app
/// hears of it.
fn ties_to(there: &str, app: &copies::Bench) {
    let none = String::new();
    let settings = SyncConfig::new_icloud(app.vault(), there.into(), none.clone(), none);
    config::save(&settings).unwrap();
}

fn is_tied_to(there: &str, app: &copies::Bench, cx: &mut TestAppContext) {
    ties_to(there, app);
    tells(app, cx);
}

/// Something in the app has changed.
fn tells(app: &copies::Bench, cx: &mut TestAppContext) {
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// Leads to a page. Its vault is tied when it comes, and not before.
type Leads = fn(&dyn Fn(), &copies::Bench, &mut TestAppContext);

/// The pages that need a tie: they say how a vault gets to another Mac, or ask for
/// another sign-in for the copy.
const LAST_PAGES: [(Leads, At); 6] = [
    (
        |ties, app, cx| {
            ties();
            ask_for(About::Elsewhere, app.vault(), cx);
        },
        At::Elsewhere,
    ),
    (
        |ties, app, cx| ends_a_copy(CopyPage::Done, ties, app, cx),
        At::Copy(CopyPage::Done),
    ),
    (
        |ties, app, cx| ends_a_copy(CopyPage::NotSignedIn, ties, app, cx),
        At::Copy(CopyPage::NotSignedIn),
    ),
    (
        |ties, app, cx| ends_with_a_file(TherePage::Done, ties, app, cx),
        At::There(TherePage::Done),
    ),
    (
        |ties, app, cx| ends_with_a_file(TherePage::NotSignedIn, ties, app, cx),
        At::There(TherePage::NotSignedIn),
    ),
    (
        |ties, app, cx| {
            ties();
            ask_for(About::SignInAgain, app.vault(), cx);
            shows_again(AgainPage::Done, cx);
        },
        At::Again(AgainPage::Done),
    ),
];

fn ends_a_copy(page: CopyPage, ties: &dyn Fn(), app: &copies::Bench, cx: &mut TestAppContext) {
    ask_for(About::Copy, app.vault(), cx);
    ties();
    shows_a_copy(page, cx);
}

fn ends_with_a_file(
    page: TherePage,
    ties: &dyn Fn(),
    app: &copies::Bench,
    cx: &mut TestAppContext,
) {
    ask_for(About::Copy, app.vault(), cx);
    let mut pages = files::tests::every_page(Cloud::ICloudDrive, false, "Haus");
    let last = pages.iter().position(|there| there.page() == page);
    let last = pages.remove(last.expect("the page"));
    shows_a_file(pages.remove(0), "Haus", cx);
    ties();
    shows_a_file(last, "Haus", cx);
}

#[gpui::test]
fn the_last_pages_go_with_the_copy(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-gone", cx);
    for (leads, page) in LAST_PAGES {
        let ties = || ties_to("/drive/FerrisPass/Haus.kdbx", &app);
        leads(&ties, &app, cx);
        assert_eq!(at(cx), page);
        // Another file of the drive, and still the same copy.
        is_tied_to("/drive/Haus.kdbx", &app, cx);
        assert_eq!(at(cx), page);
        app.state.update(cx, |state, cx| {
            let done = state.disconnect_sync_for(&app.vault(), cx);
            done.expect("nothing else goes on");
        });
        cx.run_until_parked();
        assert_eq!(handle(cx), None, "{page:?}");
    }
    app.end();
}

/// The copy went somewhere else, while the page still named the first place.
#[gpui::test]
fn the_last_pages_go_with_another_copy(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-another", cx);
    for (leads, page) in LAST_PAGES {
        let ties = || ties_to("/drive/FerrisPass/Haus.kdbx", &app);
        leads(&ties, &app, cx);
        let settings = app.settings().expect("they are there");
        config::save(&SyncConfig {
            provider: SyncProvider::SharePoint,
            ..settings
        })
        .unwrap();
        tells(&app, cx);
        assert_eq!(handle(cx), None, "{page:?}");
        config::delete(&app.vault()).unwrap();
    }
    app.end();
}

type Shows = Box<dyn Fn(&mut TestAppContext)>;

/// Everything the window shows for a vault without a sync, and what comes after that.
fn every_page_of_a_copy(vault: PathBuf) -> Vec<Shows> {
    let mut all: Vec<Shows> = Vec::new();
    for number in 0..copy::tests::every_page_of(&vault, "nora").len() {
        let vault = vault.clone();
        all.push(Box::new(move |cx| {
            let copy = copy::tests::every_page_of(&vault, "nora").remove(number);
            with(cx, |view, _, cx| {
                let Steps::Copy(service) = &view.steps else {
                    panic!("a copy");
                };
                service.update(cx, |service, cx| service.show_for_test(copy, cx));
            });
        }));
    }
    for (cloud, is_chosen) in [
        (Cloud::ICloudDrive, false),
        (Cloud::OneDrive, false),
        (Cloud::OneDrive, true),
    ] {
        let every_page = move || files::tests::every_page(cloud, is_chosen, "nora");
        for number in 0..every_page().len() {
            all.push(Box::new(move |cx| {
                shows_a_file(every_page().remove(number), "nora", cx);
            }));
        }
    }
    for number in 0..joins::every_page_to_choose("nora").len() {
        all.push(Box::new(move |cx| {
            let join = joins::every_page_to_choose("nora").remove(number);
            shows_a_choice(join, "nora", cx);
        }));
    }
    all
}

/// Nothing can be done about it here any more. Only what goes on ends first, and a copy
/// that was left somewhere is something to know.
#[gpui::test]
fn no_page_of_a_copy_stays_for_a_vault_that_has_left_the_list(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-list-copy", cx);
    let (mut went, mut stayed) = (0, 0);
    for show in every_page_of_a_copy(app.vault()) {
        ask_for(About::Copy, app.vault(), cx);
        show(cx);
        // A sync that does not run is no page to stay on.
        tells(&app, cx);
        let page = at(cx);
        with(cx, |view, _, _| {
            assert!(view.facts.as_ref().is_some_and(|facts| facts.is_listed));
            view.was_listed = true;
            view.vault = "/nonexistent/Haus.kdbx".into();
        });
        tells(&app, cx);
        let ends_first = matches!(
            page,
            At::Copy(CopyPage::Making | CopyPage::Syncing | CopyPage::MayBeThere)
                | At::There(TherePage::Joining)
        );
        let left = handle(cx).map(|_| at(cx));
        assert_eq!(left, ends_first.then_some(page), "{page:?}");
        *(if ends_first { &mut stayed } else { &mut went }) += 1;
        if ends_first {
            with(cx, |view, window, cx| view.close(window, cx));
        }
    }
    assert!(went > 60 && stayed > 5, "went {went}, stayed {stayed}");
    app.end();
}

/// Another FerrisPass has connected it. No page offers that once more, and none says
/// that it did not work: the one for a vault that syncs comes.
#[gpui::test]
fn a_vault_that_syncs_by_now_is_not_offered_a_sync(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-by-now", cx);
    let (mut turned, mut stayed) = (0, 0);
    for show in every_page_of_a_copy(app.vault()) {
        ask_for(About::Copy, app.vault(), cx);
        show(cx);
        tells(&app, cx);
        let page = at(cx);
        is_tied_to("/drive/FerrisPass/Haus.kdbx", &app, cx);
        let now = handle(cx).map(|_| at(cx));
        use CopyPage::{Late, Making, MayBeThere, Syncing};
        let is_about_a_tie = match page {
            At::Copy(page) => matches!(page, Making | Syncing | Late | MayBeThere),
            At::There(page) => page.is_tied(),
            _ => false,
        };
        let is_last = LAST_PAGES.iter().any(|(_, last)| *last == page);
        let expected = match (is_last, is_about_a_tie) {
            // They were about another copy.
            (true, _) => None,
            (_, true) => Some(page),
            _ => Some(At::Elsewhere),
        };
        assert_eq!(now, expected, "{page:?}");
        *(if now == Some(At::Elsewhere) {
            &mut turned
        } else {
            &mut stayed
        }) += 1;
        config::delete(&app.vault()).unwrap();
        if now.is_some() {
            with(cx, |view, window, cx| view.close(window, cx));
        }
    }
    assert!(
        turned > 60 && stayed > 5,
        "turned {turned}, stayed {stayed}"
    );
    app.end();
}

/// Somebody has pressed something for another page, so a second click is not for the
/// one that comes.
#[gpui::test]
fn the_page_for_a_vault_that_syncs_rests_after_a_press_too(cx: &mut TestAppContext) {
    let app = haus("window-by-now-press", cx);
    ties_to("/drive/FerrisPass/Haus.kdbx", &app);
    assert_eq!(at(cx), At::Copy(CopyPage::Where), "it has not heard of it");
    press(cx, "2");
    assert_eq!(at(cx), At::Elsewhere);
    click(cx, "fp-main-action");
    assert_eq!(at(cx), At::Elsewhere, "too soon");
    read(cx);
    click(cx, "fp-main-action");
    assert_eq!(handle(cx), None);
    config::delete(&app.vault()).unwrap();
    app.end();
}

/// The steps begin anew at once then, and those are for a vault without a sync. That is
/// no reason to stay with another page.
#[gpui::test]
fn a_lock_closes_the_last_pages_too(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-lock-last", cx);
    // It stays on the list then, as every vault that somebody has opened before.
    app.state
        .update(cx, |state, _| state.remember_for_test(app.vault()));
    for (leads, page) in LAST_PAGES {
        if matches!(page, At::Again(_)) {
            continue;
        }
        let ties = || ties_to("/drive/FerrisPass/Haus.kdbx", &app);
        leads(&ties, &app, cx);
        assert_eq!(at(cx), page);
        cx.update(|cx| lock_all(LockReason::Session, cx));
        cx.run_until_parked();
        assert_eq!(handle(cx), None, "{page:?}");
        config::delete(&app.vault()).unwrap();
        app.unlock(cx);
    }
    app.end();
}

/// Behind a lock a vault is on the list as long as FerrisPass remembers it.
#[gpui::test]
fn it_goes_with_a_vault_that_leaves_the_list(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-list", cx);
    is_tied_to("/drive/FerrisPass/Haus.kdbx", &app, cx);
    (app.state).update(cx, |state, _| state.remember_for_test(app.vault()));
    ask_for(About::SignInAgain, app.vault(), cx);
    shows_again(AgainPage::Done, cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(at(cx), At::Again(AgainPage::Done));
    app.state.update(cx, |state, cx| {
        assert!(state.remove_recent(&app.vault(), cx));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(handle(cx), None);
    app.end();
}

/// Somebody is in the browser when the vault leaves the list. The sign-in goes on,
/// and its last page has nothing to say.
#[gpui::test]
fn a_step_that_goes_on_ends_before_the_window_goes(cx: &mut TestAppContext) {
    let app = again("list", cx);
    read(cx);
    press(cx, "enter");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    app.state.update(cx, |state, cx| {
        assert!(state.remove_recent(&app.vault("mine"), cx));
    });
    cx.run_until_parked();
    assert_eq!(at(cx), At::Again(AgainPage::Browser), "it goes on");
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(handle(cx), None);
}

/// A page is about the first sync, whatever comes after it.
#[gpui::test]
fn the_time_of_the_first_sync_stays(cx: &mut TestAppContext) {
    let app = haus("window-time", cx);
    to_the_browser(cx);
    app.microsoft.has_signed_in.set(true);
    wait(cx);
    read(cx);
    press(cx, "enter");
    assert_eq!(at(cx), At::Copy(CopyPage::Done));
    let last = |cx: &mut TestAppContext| {
        let vault = |state: &AppState| state.unlocked_vault(&app.vault());
        let vault = app.state.read_with(cx, |state, _| vault(state));
        vault.and_then(|vault| vault.sync?.last)
    };
    let first = last(cx);
    assert!(first.is_some());
    (app.state).update(cx, |state, cx| state.sync_now_for_path(&app.vault(), cx));
    cx.run_until_parked();
    assert_ne!(last(cx), first, "another one");
    assert_eq!(with(cx, |view, _, _| view.synced_at), first);
    app.end();
}

/// The window that is there is not used for a vault that was locked on the way.
#[gpui::test]
fn a_lock_on_the_way_changes_no_window(cx: &mut TestAppContext) {
    let app = haus("window-on-the-way", cx);
    (app.state).update(cx, |state, _| state.remember_for_test(app.vault()));
    ask_for(About::SignInAgain, app.vault(), cx);
    shows_again(AgainPage::Done, cx);
    for about in [About::Copy, About::Elsewhere] {
        cx.update(|cx| {
            open(about, app.vault(), cx);
            lock_all(LockReason::Session, cx);
        });
        cx.run_until_parked();
        assert_eq!(at(cx), At::Again(AgainPage::Done), "{about:?}");
        app.unlock(cx);
    }
    app.end();
}

/// The lock screen is there already, and the vault is still about to be saved.
#[gpui::test]
fn no_page_of_an_open_vault_comes_behind_a_lock_that_waits(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-waits", cx);
    fs::remove_dir_all(app.vault().parent().unwrap()).unwrap();
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        let status = state.vault_status();
        assert!(matches!(status, VaultStatus::LockedPendingSave));
    });
    for about in [About::Copy, About::Elsewhere] {
        ask_for(about, app.vault(), cx);
        assert_eq!(handle(cx), None, "{about:?}");
    }
    app.end();
}

/// "Done" closes what it stood on, and not what the window is there for by then.
#[gpui::test]
fn a_late_close_leaves_the_next_page_alone(cx: &mut TestAppContext) {
    let app = haus("window-late-close", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    shows_again(AgainPage::Done, cx);
    read(cx);
    with(cx, |view, window, cx| {
        open(About::Elsewhere, view.vault.clone(), cx);
        let last = view.page(None, cx).acts().pop();
        assert_eq!(last, Some(Act::Done));
        view.run(Act::Done, window, cx);
    });
    assert_eq!(at(cx), At::Elsewhere);
    app.end();
}

/// The row in the settings that leads back to the window asks for what it is
/// about whenever the state has changed.
#[gpui::test]
fn the_others_hear_what_it_is_about_now(cx: &mut TestAppContext) {
    let app = haus("window-others", cx);
    let heard = Rc::new(Cell::new(None));
    cx.update(|cx| {
        let (heard, vault) = (heard.clone(), app.vault());
        cx.observe(&app.state, move |_, cx| {
            heard.set(Some(window::is_about(&vault, cx)));
        })
        .detach();
    });
    for (about, is_a_copy) in [(About::Elsewhere, false), (About::Copy, true)] {
        ask_for(about, app.vault(), cx);
        assert_eq!(heard.take(), Some(is_a_copy), "{about:?}");
    }
    press(cx, "escape");
    assert_eq!(heard.take(), Some(false), "it is closed");
    app.end();
}
