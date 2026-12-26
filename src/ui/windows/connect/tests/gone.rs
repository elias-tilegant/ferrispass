//! What the window talks about can go away while it is there, and somebody can
//! want it for something else in the same moment.

use std::cell::Cell;
use std::rc::Rc;

use super::turning::shows_again;
use super::*;
use crate::app::VaultStatus;
use crate::sync::config::{self, SyncProvider};

/// The settings of a copy of "Haus" in iCloud Drive at `there`.
fn is_tied_to(there: &str, app: &copies::Bench, cx: &mut TestAppContext) {
    let none = String::new();
    let settings = SyncConfig::new_icloud(app.vault(), there.into(), none.clone(), none);
    config::save(&settings).unwrap();
    tells(app, cx);
}

/// Something in the app has changed.
fn tells(app: &copies::Bench, cx: &mut TestAppContext) {
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

type Ends = (About, fn(&mut TestAppContext), At);

/// The pages that say how a vault gets to another Mac.
const LAST_PAGES: [Ends; 4] = [
    (About::Elsewhere, |_| {}, At::Elsewhere),
    (
        About::Copy,
        |cx| shows_a_copy(CopyPage::Done, cx),
        At::Copy(CopyPage::Done),
    ),
    (
        About::Copy,
        |cx| {
            let pages = files::tests::every_page(Cloud::ICloudDrive, false, "Haus");
            let is_it = |there: &There| there.page() == TherePage::Done;
            shows_a_file(pages.into_iter().find(is_it).unwrap(), "Haus", cx);
        },
        At::There(TherePage::Done),
    ),
    (
        About::SignInAgain,
        |cx| shows_again(AgainPage::Done, cx),
        At::Again(AgainPage::Done),
    ),
];

#[gpui::test]
fn the_last_pages_go_with_the_copy(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-gone", cx);
    for (about, show, page) in LAST_PAGES {
        is_tied_to("/drive/FerrisPass/Haus.kdbx", &app, cx);
        ask_for(about, app.vault(), cx);
        show(cx);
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
    for (about, show, page) in LAST_PAGES {
        is_tied_to("/drive/FerrisPass/Haus.kdbx", &app, cx);
        ask_for(about, app.vault(), cx);
        show(cx);
        let settings = app.settings().expect("they are there");
        config::save(&SyncConfig {
            provider: SyncProvider::SharePoint,
            ..settings
        })
        .unwrap();
        tells(&app, cx);
        assert_eq!(handle(cx), None, "{page:?}");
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
