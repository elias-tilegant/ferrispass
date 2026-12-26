//! The pages for a file that is there already, with the bench of the state below
//! them.

use gpui::{AppContext as _, TestAppContext};

use super::*;
use crate::app::connect::there::Check;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::share_state_for_test;
use crate::app::state::PutTogether;
use crate::app::state::file_there::{
    BOTH, Bench, HERE, THERE, add, bench, bytes_with, change, key, titles, tries, vault_with,
};
use crate::keepass::limits::MAX_KDBX_BYTES;
use crate::sync::config::{self, SyncProvider};
use crate::ui::windows::panel::tests::run_in_own_home;

macro_rules! at_home {
    ($test:literal) => {
        if !run_in_own_home(module_path!(), $test) {
            return;
        }
    };
}

/// The window for it.
struct Shown {
    service: Entity<FileThereService>,
}

impl Bench {
    /// The window opens, and nobody has looked yet.
    fn show(&self, cx: &mut TestAppContext) -> Shown {
        cx.update(|cx| {
            share_state_for_test(cx, self.state.clone());
            lock::install(&self.state, cx);
        });
        let (state, vault) = (self.state.clone(), self.vault());
        let (name, at) = ("Haus.kdbx".to_owned(), self.at());
        let service = cx.new(|cx| FileThereService::new(state, vault, name, at, true, cx));
        Shown { service }
    }
}

impl Shown {
    fn read<T>(&self, cx: &TestAppContext, read: impl FnOnce(&There) -> T) -> T {
        self.service
            .read_with(cx, |service, _| read(service.there()))
    }

    fn page(&self, cx: &TestAppContext) -> Page {
        self.read(cx, There::page)
    }

    fn begin(&self, what: fn(&mut There) -> Option<Ask>, cx: &mut TestAppContext) {
        self.service.update(cx, |service, cx| service.act(cx, what));
    }

    fn check(&self, password: &str, cx: &mut TestAppContext) {
        self.service
            .update(cx, |service, cx| service.check(password, cx));
    }

    fn cancel(&self, cx: &mut TestAppContext) {
        self.service.update(cx, |service, cx| service.cancel(cx));
    }

    /// Nothing that has opened the file is left, and nothing of the file.
    fn holds_nothing(&self, cx: &TestAppContext) -> bool {
        self.service.read_with(cx, |service, _| {
            matches!(service.found, Kept::Nothing) && service.typed.is_none()
        })
    }

    /// Runs until the page is `page`, and not further.
    fn until(&self, page: Page, cx: &mut TestAppContext) {
        while self.page(cx) != page {
            assert!(cx.executor().tick(), "it never comes to {page:?}");
        }
    }
}

#[gpui::test]
fn a_file_that_is_the_vault_is_put_together(cx: &mut TestAppContext) {
    at_home!("a_file_that_is_the_vault_is_put_together");
    for provider in BOTH {
        let old = vault_with(2);
        let (mut mine, mut theirs) = (old.clone(), old);
        add(&mut mine, "Mine");
        add(&mut theirs, "Theirs");
        add(&mut theirs, "Theirs too");
        let app = bench(provider, &mine, &theirs, HERE, cx);
        let window = app.show(cx);
        assert_eq!(window.page(cx), Page::Looking);
        app.changes_nothing(|| cx.run_until_parked());
        assert_eq!(window.page(cx), Page::Same);
        let sides = window.read(cx, |there| there.sides().unwrap());
        assert_eq!((sides.here.entries, sides.there.entries), (3, 4));

        window.begin(There::tie, cx);
        let mut seen = vec![PutTogether::Compares];
        while window.page(cx) == Page::Joining {
            let doing = window.read(cx, There::doing);
            if seen.last() != Some(&doing) {
                seen.push(doing);
            }
            assert!(cx.executor().tick(), "it is never done");
        }
        use PutTogether::{Compares, SavesHere, SavesThere};
        assert_eq!(seen, [Compares, SavesHere, SavesThere]);
        assert_eq!(window.page(cx), Page::Done);
        assert_eq!(window.read(cx, There::came), 2);
        assert_eq!(app.here(titles), app.there(HERE, titles));
        assert!(window.holds_nothing(cx));
        // Microsoft is still asked who gets to the file.
        cx.run_until_parked();
        config::delete(&app.vault()).unwrap();
    }
}

/// The file stays here for the next try, and afterwards it has the password of the
/// vault.
#[gpui::test]
fn somebody_types_the_password_of_the_file(cx: &mut TestAppContext) {
    at_home!("somebody_types_the_password_of_the_file");
    for provider in BOTH {
        let mine = vault_with(2);
        let app = bench(provider, &mine, &mine, THERE, cx);
        let window = app.show(cx);
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::DoesNotOpen);
        app.changes_nothing(|| {
            for _ in 0..2 {
                window.check("a guess", cx);
                assert_eq!(window.read(cx, There::check), Check::Runs);
                cx.run_until_parked();
                assert_eq!(window.read(cx, There::check), Check::Wrong);
            }
            window.check(THERE, cx);
            cx.run_until_parked();
        });
        assert_eq!(window.page(cx), Page::Same);
        assert!(window.read(cx, There::is_typed));
        window.begin(There::tie, cx);
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::Done);
        assert_eq!(app.there(HERE, titles).len(), 2);
        assert!(window.holds_nothing(cx));
        config::delete(&app.vault()).unwrap();
    }
}

#[gpui::test]
fn a_check_that_nobody_waits_for_says_nothing(cx: &mut TestAppContext) {
    at_home!("a_check_that_nobody_waits_for_says_nothing");
    let mine = vault_with(1);
    let app = bench(BOTH[0], &mine, &mine, THERE, cx);
    let window = app.show(cx);
    cx.run_until_parked();
    let types_another = |there: &mut There| {
        there.no_check();
        None
    };
    window.check(THERE, cx);
    window.begin(types_another, cx);
    cx.run_until_parked();
    assert_eq!(window.page(cx), Page::DoesNotOpen);
    assert_eq!(window.read(cx, There::check), Check::None);
    // The one after it counts, also while the first is still under way.
    window.check("a guess", cx);
    window.begin(types_another, cx);
    window.check(THERE, cx);
    cx.run_until_parked();
    assert_eq!(window.page(cx), Page::Same);
}

/// Somebody saves the file there while the page says what is in it.
#[gpui::test]
fn a_file_that_has_changed_is_shown_again(cx: &mut TestAppContext) {
    at_home!("a_file_that_has_changed_is_shown_again");
    for provider in BOTH {
        // What opens it, and what opens the one after it.
        for (password, next) in [(HERE, HERE), (THERE, THERE), (THERE, HERE)] {
            let mine = vault_with(1);
            let app = bench(provider, &mine, &mine, password, cx);
            let window = app.show(cx);
            cx.run_until_parked();
            if password == THERE {
                window.check(password, cx);
                cx.run_until_parked();
            }
            let mut theirs = mine.clone();
            add(&mut theirs, "Theirs");
            app.there.put(bytes_with(&theirs, key(next)));
            app.changes_nothing(|| {
                window.begin(There::tie, cx);
                cx.run_until_parked();
            });
            // Nobody has to type it once more.
            assert_eq!(window.page(cx), Page::Same);
            assert!(window.read(cx, There::is_again));
            assert_eq!(window.read(cx, There::is_typed), next == THERE);
            let sides = window.read(cx, |there| there.sides().unwrap());
            assert_eq!(sides.there.entries, 2);
            window.begin(There::tie, cx);
            cx.run_until_parked();
            assert_eq!(window.page(cx), Page::Done);
            config::delete(&app.vault()).unwrap();
        }
    }
}

/// Somebody answers in the main window, and the page here goes on by itself.
#[gpui::test]
fn the_page_says_how_many_questions_are_open(cx: &mut TestAppContext) {
    at_home!("the_page_says_how_many_questions_are_open");
    for provider in BOTH {
        let old = vault_with(3);
        let (mut mine, mut theirs) = (old.clone(), old);
        for title in ["Entry 00", "Entry 01"] {
            change(&mut mine, title, "from here", 5);
            change(&mut theirs, title, "from there", 60);
        }
        let app = bench(provider, &mine, &theirs, HERE, cx);
        let window = app.show(cx);
        cx.run_until_parked();
        window.begin(There::tie, cx);
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::Decide);
        assert_eq!(window.read(cx, There::open), 2);
        assert!(!window.read(cx, There::can_cancel));

        let mut pages = Vec::new();
        for left in [1, 0] {
            app.answer_the_next(cx);
            pages.push(window.page(cx));
            while cx.executor().tick() {
                pages.push(window.page(cx));
            }
            assert_eq!(app.open_questions(cx), left);
        }
        pages.dedup();
        assert_eq!(pages, [Page::Decide, Page::Joining, Page::Done]);
        config::delete(&app.vault()).unwrap();
    }
}

/// Closing the window is "Cancel" while both are compared. After that it is only a
/// closed window.
#[gpui::test]
fn closing_the_window_undoes_the_tie_until_something_is_written(cx: &mut TestAppContext) {
    at_home!("closing_the_window_undoes_the_tie_until_something_is_written");
    for provider in BOTH {
        let mine = vault_with(1);
        let mut theirs = mine.clone();
        add(&mut theirs, "Theirs");
        for steps in 0.. {
            let app = bench(provider, &mine, &theirs, THERE, cx);
            let window = app.show(cx);
            cx.run_until_parked();
            window.check(THERE, cx);
            cx.run_until_parked();
            window.begin(There::tie, cx);
            let runs = (0..steps).all(|_| cx.executor().tick());
            let (page, can_cancel) = window.read(cx, |there| (there.page(), there.can_cancel()));
            window.cancel(cx);
            assert!(window.holds_nothing(cx));
            cx.run_until_parked();
            assert_eq!(app.settings().is_none(), can_cancel, "{steps}: {page:?}");
            let both = match can_cancel {
                true => (1, app.there(THERE, titles).len()),
                false => (2, app.there(HERE, titles).len()),
            };
            assert_eq!((app.here(titles).len(), 2), both, "{steps}: {page:?}");
            assert_eq!(app.notice(cx), None, "{steps}: {page:?}");
            if !can_cancel {
                config::delete(&app.vault()).unwrap();
            }
            if page == Page::Done {
                assert!(steps > 3, "it has several steps");
                break;
            }
            assert!(runs, "it is never done");
        }
    }
}

/// A lock before anything was tied: somebody has pressed "Sync", so they hear that
/// the vault does not.
#[gpui::test]
fn a_lock_ends_the_pages(cx: &mut TestAppContext) {
    at_home!("a_lock_ends_the_pages");
    for provider in BOTH {
        for is_tied in [false, true] {
            let mine = vault_with(1);
            let app = bench(provider, &mine, &mine, HERE, cx);
            let window = app.show(cx);
            cx.run_until_parked();
            window.begin(There::tie, cx);
            while is_tied && app.settings().is_none() {
                assert!(cx.executor().tick(), "it is never tied");
            }
            cx.update(|cx| lock_all(LockReason::Session, cx));
            assert_eq!(window.page(cx), Page::Looking);
            assert!(window.holds_nothing(cx));
            cx.run_until_parked();
            assert_eq!(window.page(cx), Page::Looking, "every answer is late");
            assert_eq!(app.settings().is_some(), is_tied);
            let notice = app.notice(cx);
            assert_eq!(notice.is_some(), !is_tied);
            // The address of the file is on a site.
            let place = match provider {
                SyncProvider::ICloudDrive => "iCloud Drive",
                SyncProvider::SharePoint => "SharePoint",
            };
            assert!(notice.is_none_or(|says| says.contains(place)));
            config::delete(&app.vault()).unwrap();
        }
    }
}

#[gpui::test]
fn a_vault_that_is_disconnected_meanwhile_is_not_tied_any_more(cx: &mut TestAppContext) {
    at_home!("a_vault_that_is_disconnected_meanwhile_is_not_tied_any_more");
    let old = vault_with(1);
    let (mut mine, mut theirs) = (old.clone(), old);
    change(&mut mine, "Entry 00", "from here", 5);
    change(&mut theirs, "Entry 00", "from there", 60);
    for provider in BOTH {
        let app = bench(provider, &mine, &theirs, HERE, cx);
        let window = app.show(cx);
        cx.run_until_parked();
        window.begin(There::tie, cx);
        window.until(Page::Decide, cx);
        app.state.update(cx, |state, cx| {
            (state.disconnect_sync_for(&app.vault(), cx)).expect("nothing else goes on");
        });
        cx.run_until_parked();
        assert_eq!(app.settings(), None);
        assert_eq!(window.page(cx), Page::Same, "it can begin again");
    }
}

/// The tie holds, and the next sync goes on with it.
#[gpui::test]
fn a_first_sync_that_did_not_work_is_tried_again(cx: &mut TestAppContext) {
    at_home!("a_first_sync_that_did_not_work_is_tried_again");
    let old = vault_with(1);
    let (mut mine, mut theirs) = (old.clone(), old);
    add(&mut mine, "Mine");
    add(&mut theirs, "Theirs");
    // Microsoft does not take it once the vault here is written, or cannot be reached
    // before both were compared.
    for is_written in [true, false] {
        let app = bench(BOTH[1], &mine, &theirs, HERE, cx);
        let window = app.show(cx);
        cx.run_until_parked();
        window.begin(There::tie, cx);
        while app.settings().is_none() {
            assert!(cx.executor().tick(), "it is never tied");
        }
        match is_written {
            true => app.there.receives.set(500),
            false => app.there.is_offline.set(true),
        }
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::Late);
        assert_eq!(app.here(titles).len(), if is_written { 3 } else { 2 });
        app.there.receives.set(200);
        app.there.is_offline.set(false);
        // Right away, before the state has said anything: "Cancel" stands there only if
        // it still does something.
        let says = window.service.update(cx, |service, cx| {
            service.act(cx, There::sync_again);
            (service.there.doing(), service.there.can_cancel())
        });
        let expected = match is_written {
            true => (PutTogether::SavesThere, false),
            false => (PutTogether::Compares, true),
        };
        assert_eq!((window.page(cx), says), (Page::Joining, expected));
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::Done);
        assert_eq!(app.there(HERE, titles).len(), 3);
        config::delete(&app.vault()).unwrap();
    }
}

/// What has opened the file is there for the newer one, and for a second try to get
/// that. A page about something else needs nothing of it.
#[gpui::test]
fn what_was_typed_waits_only_for_the_newer_file(cx: &mut TestAppContext) {
    at_home!("what_was_typed_waits_only_for_the_newer_file");
    for provider in BOTH {
        let mine = vault_with(1);
        let mut newer = mine.clone();
        add(&mut newer, "Newer");
        let app = bench(provider, &mine, &mine, THERE, cx);
        let window = app.show(cx);
        cx.run_until_parked();
        window.check(THERE, cx);
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::Same);
        app.there.put(bytes_with(&newer, key(THERE)));
        window.begin(There::tie, cx);
        window.until(Page::Looking, cx);
        assert!(!window.holds_nothing(cx));
        match provider {
            SyncProvider::SharePoint => {
                app.there.is_offline.set(true);
                cx.run_until_parked();
                assert_eq!(window.page(cx), Page::Stopped);
                app.there.is_offline.set(false);
                window.begin(There::look, cx);
                cx.run_until_parked();
                assert_eq!(window.page(cx), Page::Same);
                assert!(window.read(cx, There::is_typed));
            }
            SyncProvider::ICloudDrive => {
                let FileAt::ICloudDrive(file) = app.at() else {
                    panic!("in iCloud Drive");
                };
                let file = std::fs::File::options().write(true).open(file).unwrap();
                file.set_len(MAX_KDBX_BYTES + 1).unwrap();
                cx.run_until_parked();
                assert_eq!(
                    window.read(cx, |there| there.why_not().cloned()),
                    Some(NotThis::TooLarge)
                );
                assert!(window.holds_nothing(cx));
            }
        }
    }
}

/// The file can be on its way for as long as a server takes. No key waits for it: the
/// one counts that the vault has when it is here, and after a lock there is none.
#[gpui::test]
fn no_key_waits_for_the_file(cx: &mut TestAppContext) {
    at_home!("no_key_waits_for_the_file");
    for provider in BOTH {
        let mine = vault_with(1);
        let app = bench(provider, &mine, &mine, "a new one", cx);
        let window = app.show(cx);
        app.opens_with("a new one", cx);
        cx.run_until_parked();
        assert_eq!(window.page(cx), Page::Same);
        assert!(!window.read(cx, There::is_typed));

        for steps in 0.. {
            let app = bench(provider, &mine, &mine, HERE, cx);
            let window = app.show(cx);
            (0..steps).for_each(|_| {
                cx.executor().tick();
            });
            let (page, before) = (window.page(cx), tries());
            cx.update(|cx| lock_all(LockReason::Session, cx));
            cx.run_until_parked();
            assert_eq!(window.page(cx), Page::Looking, "every answer is late");
            assert_eq!(tries(), before, "{steps}");
            assert!(window.holds_nothing(cx));
            if page == Page::Same {
                assert!(steps > 2, "it has several steps");
                break;
            }
        }
    }
}
