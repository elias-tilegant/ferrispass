//! The first start against the real state, with files in a folder of the test
//! process. Making a vault costs nothing here.

use std::cell::RefCell;
use std::fs;

use gpui::TestAppContext;

use super::super::emergency_sheet::system::{PRINTED, answer_the_dialog};
use super::super::incoming;
use super::super::join::tests::{LINK, microsoft};
use super::*;
use crate::app::actions::main_window;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::start::flow::{FileTrouble, ToCopy};
use crate::app::start::home;
use crate::app::start::join::{Join, Page};
use crate::app::{Overlay, VaultStatus, share_state_for_test};
use crate::keepass::KeePassRepository;
use crate::keepass::create::CreateError;
use crate::sync::icloud::fake_drive;
use crate::ui::windows::panel::tests::open_app_without_a_window;

mod another;
#[cfg(target_os = "macos")]
mod fetched;
mod places;

/// The settings, as far as the last page knows them.
#[derive(Default)]
struct Settings {
    log: RefCell<Vec<&'static str>>,
    no_switch: bool,
}

impl LastPage for Settings {
    fn shortcut(&self, _: &App) -> Shortcut {
        Shortcut::NotSetUp
    }

    fn has_menu_bar_icon(&self, _: &App) -> bool {
        true
    }

    fn on_page(&self, shown: bool, _: &mut App) {
        self.log.borrow_mut().push(match shown {
            true => "shown",
            false => "left",
        });
    }

    fn can_open_at_login(&self) -> bool {
        !self.no_switch
    }

    fn open_at_login(&self, on: bool, _: &mut App) {
        self.log.borrow_mut().push(match on {
            true => "opens at login",
            false => "does not open at login",
        });
    }
}

struct Bench {
    state: Entity<AppState>,
    service: Entity<FirstStartService>,
    settings: Rc<Settings>,
}

fn bench(cx: &mut TestAppContext) -> Bench {
    bench_with(Settings::default(), cx)
}

fn bench_with(settings: Settings, cx: &mut TestAppContext) -> Bench {
    fs::create_dir_all(home()).unwrap();
    let state = cx.new(|_| AppState::default());
    let settings = Rc::new(settings);
    let service = cx.update(|cx| {
        share_state_for_test(cx, state.clone());
        begin(&state, Purpose::First, settings.clone(), cx)
    });
    Bench {
        state,
        service,
        settings,
    }
}

impl Bench {
    /// The dialog needs a window to be on, and that one in front.
    fn print(&self, cx: &mut TestAppContext) {
        let window = match cx.update(|cx| cx.windows()).first() {
            Some(window) => *window,
            None => cx.add_empty_window().update(|window, _| {
                window.activate_window();
                window.window_handle()
            }),
        };
        cx.run_until_parked();
        self.act(cx, |service, cx| service.print_sheet(window, cx));
    }

    fn save_pdf(&self, cx: &mut TestAppContext, file: PathBuf) {
        let service = self.service.downgrade();
        let sheet = self.act(cx, |service, _| service.sheet()).unwrap();
        cx.update(|cx| FirstStartService::save_sheet(service, &sheet, file, cx));
    }

    fn act<R>(
        &self,
        cx: &mut TestAppContext,
        what: impl FnOnce(&mut FirstStartService, &mut Context<FirstStartService>) -> R,
    ) -> R {
        self.service.update(cx, what)
    }

    fn flow<R>(&self, cx: &mut TestAppContext, read: impl FnOnce(&FirstStart) -> R) -> R {
        self.service
            .read_with(cx, |service, _| read(service.flow()))
    }

    fn step(&self, cx: &mut TestAppContext) -> Step {
        self.flow(cx, FirstStart::step)
    }

    /// Up to the button that makes the vault. Every test needs a name of its
    /// own, they share a home folder.
    fn up_to_the_button(&self, name: &str, cx: &mut TestAppContext) -> String {
        self.act(cx, |service, cx| {
            service.act(cx, |flow| {
                flow.new_vault();
                flow.type_name(name);
            });
            service.place_done(cx);
            let words = service.flow().words().unwrap().password().to_owned();
            service.act(cx, |flow| {
                flow.words_done();
                flow.recall_mut().unwrap().type_text(&words);
            });
            words
        })
    }

    fn is_open(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::Open { .. })
        })
    }

    fn watched(&self, cx: &mut TestAppContext) -> bool {
        self.state
            .read_with(cx, |state, _| state.has_anything_to_lock())
    }
}

/// What the pages of a shared vault say at their end.
fn joined(copy: &Path) -> Joined {
    Joined {
        copy: copy.to_path_buf(),
        was_here: false,
    }
}

fn file(name: &str) -> PathBuf {
    home().join("FerrisPass").join(format!("{name}.kdbx"))
}

#[gpui::test]
fn from_nothing_to_an_unlocked_vault_and_a_sheet(cx: &mut TestAppContext) {
    let app = bench(cx);
    assert!(app.state.read_with(cx, |state, _| is_due(state)));
    let words = app.up_to_the_button("Neu", cx);
    cx.run_until_parked();
    assert!(!file("Neu").exists(), "nothing before the words were typed");
    assert!(app.watched(cx), "a lock has something to wipe");

    app.act(cx, FirstStartService::check);
    assert!(app.flow(cx, FirstStart::is_making));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Sheet);
    assert!(app.is_open(cx));
    KeePassRepository::open_with_password(file("Neu"), &words).unwrap();
    assert!(!app.state.read_with(cx, |state, _| is_due(state)));
    // It counts from here on.
    assert!(
        !app.state
            .read_with(cx, |state, _| state.may_offer_touch_id(&file("Neu")))
    );

    app.print(cx);
    cx.run_until_parked();
    let on = cx.update(|cx| cx.windows()[0]);
    assert_eq!(PRINTED.take(), [("Emergency sheet Neu".to_owned(), on)]);
    answer_the_dialog(true);
    cx.run_until_parked();
    assert!(app.flow(cx, FirstStart::has_sheet));
    app.act(cx, |service, cx| {
        service.act(cx, |flow| flow.show_secret(true))
    });
    app.flow(cx, |flow| match flow.secret_to_copy() {
        Some(ToCopy::Words(shown)) => assert_eq!(shown.password(), words),
        _ => panic!("no words to copy down"),
    });

    app.act(cx, |service, cx| {
        service.act(cx, FirstStart::sheet_done);
        service.act(cx, FirstStart::ready_done);
        service.finish(cx);
    });
    assert_eq!(
        *app.settings.log.borrow(),
        ["shown", "left", "opens at login"]
    );
    cx.update(end);
    assert!(app.is_open(cx));
    assert!(cx.update(|cx| running(cx).is_none()));
}

#[gpui::test]
fn a_pdf_is_written_where_the_dialog_said(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Blatt", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();

    let nowhere = home().join("no such folder/a.pdf");
    app.save_pdf(cx, nowhere);
    cx.run_until_parked();
    assert!(app.flow(cx, |flow| flow.pdf_failed() && !flow.has_sheet()));

    let pdf = home().join("Blatt.pdf");
    app.save_pdf(cx, pdf.clone());
    cx.run_until_parked();
    assert!(app.flow(cx, |flow| !flow.pdf_failed() && flow.has_sheet()));
    assert!(fs::read(pdf).unwrap().starts_with(b"%PDF-"));
}

/// AppKit ends the app at the second dialog, and the words are gone with it.
#[gpui::test]
fn one_dialog_at_a_time_and_only_paper_counts(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Papier", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    let nowhere = home().join("no such folder/a.pdf");
    app.save_pdf(cx, nowhere);
    cx.run_until_parked();

    for prints in [false, true] {
        app.print(cx);
        app.print(cx);
        cx.run_until_parked();
        app.print(cx);
        cx.run_until_parked();
        assert_eq!(PRINTED.take().len(), 1);
        assert!(!app.flow(cx, FirstStart::has_sheet), "it is only open");
        answer_the_dialog(prints);
        cx.run_until_parked();
        assert_eq!(app.flow(cx, FirstStart::has_sheet), prints);
        assert_eq!(app.flow(cx, FirstStart::pdf_failed), !prints);
    }
}

/// The dialog comes up a moment later. Somebody may have gone on by then, and
/// the next page has nothing to do with paper.
#[gpui::test]
fn no_print_dialog_comes_up_over_the_next_page(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Weitergegangen", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    app.act(cx, |service, _| assert!(service.sheet().is_some()));
    app.print(cx);
    app.act(cx, |service, cx| service.act(cx, FirstStart::sheet_done));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Ready);
    assert!(PRINTED.take().is_empty());
    assert!(!app.act(cx, |service, _| service.is_printing));
}

#[gpui::test]
fn a_lock_wipes_the_words_and_locks_the_new_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Pause", cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Place);
    assert!(!app.watched(cx));

    app.act(cx, |service, cx| service.act(cx, FirstStart::back));
    app.up_to_the_button("Pause", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Sheet);
    assert!(!app.flow(cx, FirstStart::holds_a_secret));
    assert!(!app.is_open(cx));
}

#[gpui::test]
fn a_vault_that_was_made_behind_a_lock_is_known_and_locked(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Dahinter", cx);
    app.act(cx, FirstStartService::check);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert!(file("Dahinter").exists());
    assert!(!app.is_open(cx));
    assert_eq!(app.step(cx), Step::Sheet);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.recents()[0].path, file("Dahinter"));
        assert!(!state.may_offer_touch_id(&file("Dahinter")));
    });

    // The page at the end says so, and the way on is its lock screen.
    app.act(cx, |service, cx| service.act(cx, FirstStart::sheet_done));
    assert_eq!(app.step(cx), Step::Ready);
    assert!(
        app.service
            .read_with(cx, |service, cx| service.is_locked(cx))
    );
    app.act(cx, FirstStartService::finish);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(file("Dahinter")));
    });
}

/// FerrisPass works with the copy on this Mac. The file in iCloud Drive would
/// be a second vault, and two Macs would write over each other in it.
#[gpui::test]
fn a_new_vault_in_icloud_drive_goes_on_with_its_copy(cx: &mut TestAppContext) {
    let drive = home().join("Wolke der Probe");
    fs::create_dir_all(&drive).unwrap();
    fake_drive::add(&drive);
    for name in ["In der Wolke", "In der Wolke gesperrt"] {
        let app = bench(cx);
        app.act(cx, |service, cx| {
            service.act(cx, FirstStart::new_vault);
            service.folder_chosen(drive.clone(), cx);
        });
        app.up_to_the_button(name, cx);
        app.act(cx, FirstStartService::check);
        cx.run_until_parked();
        assert_eq!(app.flow(cx, FirstStart::failure), None);
        app.act(cx, |service, cx| service.act(cx, FirstStart::sheet_done));
        assert!(drive.join(name).with_extension("kdbx").exists());
        let copy = file(name);
        let is_locked = |cx: &mut TestAppContext| {
            app.service
                .read_with(cx, |service, cx| service.is_locked(cx))
        };
        assert!(!is_locked(cx), "the page says it is locked");
        let locks = name.ends_with("gesperrt");
        if locks {
            cx.update(|cx| lock_all(LockReason::Session, cx));
            cx.run_until_parked();
            assert!(is_locked(cx));
        }
        app.act(cx, FirstStartService::finish);
        assert_eq!(app.is_open(cx), !locks, "it asks for a password");
        app.state.read_with(cx, |state, _| {
            let asks_for = state.pending_unlock_path();
            assert_eq!(asks_for, locks.then(|| copy.clone()));
            assert_eq!(state.recents()[0].path, copy);
            let mut known = state.recents().iter();
            assert!(!known.any(|vault| vault.path.starts_with(&drive)));
        });
        cx.update(end);
    }
}

#[gpui::test]
fn the_page_at_the_end_hears_of_a_lock(cx: &mut TestAppContext) {
    let app = bench(cx);
    let words = app.up_to_the_button("Fertig", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    app.act(cx, |service, cx| service.act(cx, FirstStart::sheet_done));
    let is_locked = |cx: &mut TestAppContext| {
        app.service
            .read_with(cx, |service, cx| service.is_locked(cx))
    };
    assert!(!is_locked(cx));
    let told = Rc::new(std::cell::Cell::new(false));
    let hears = told.clone();
    let _watch = cx.update(|cx| {
        cx.observe(&app.service, move |service, cx| {
            hears.set(service.read(cx).is_locked(cx));
        })
    });
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert!(is_locked(cx) && told.get(), "the page is drawn again");

    // It is opened from the panel, which the pages have no part in.
    let vault = file("Fertig");
    let document = KeePassRepository::open_with_password(&vault, &words).unwrap();
    app.state.update(cx, |state, cx| {
        state.request_password(vault.clone(), cx);
        state.begin_open(vault.clone(), cx);
        assert!(state.finish_open_attempt(vault.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    assert!(!is_locked(cx) && !told.get(), "the page is drawn again");
}

#[gpui::test]
fn closing_the_window_loses_no_vault_and_keeps_no_words(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Zu", cx);
    app.act(cx, FirstStartService::check);
    cx.update(end);
    let Bench { state, service, .. } = app;
    assert!(!service.read_with(cx, |service, _| service.flow().holds_a_secret()));
    drop(service);
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert_eq!(state.recents()[0].path, file("Zu"));
        assert!(!state.has_any_unlocked());
        assert!(!state.has_anything_to_lock());
    });
}

#[gpui::test]
fn a_file_from_the_finder_waits_for_the_new_vault(cx: &mut TestAppContext) {
    let other = old_vault("Dazwischen");
    open_app_without_a_window(cx, &[]);
    let app = bench(cx);
    let has_main_window = |cx: &mut TestAppContext| cx.update(|cx| main_window(cx).is_some());
    app.up_to_the_button("Davor", cx);
    app.act(cx, FirstStartService::check);
    assert!(app.flow(cx, FirstStart::is_making));
    // A picture that comes after it is no reason to forget the vault.
    for file in [other.clone(), home().join("Katze.jpg")] {
        cx.update(|cx| incoming::open(file, cx));
    }
    assert!(!has_main_window(cx));
    cx.run_until_parked();

    assert_eq!(app.step(cx), Step::Sheet);
    assert!(has_main_window(cx));
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(other));
        assert!(state.is_unlocked_path(&file("Davor")));
    });
    // The button at the end leads to the new one all the same.
    app.act(cx, |service, cx| {
        service.act(cx, FirstStart::sheet_done);
        service.finish(cx);
    });
    let on_screen = app
        .state
        .read_with(cx, |state, _| state.current_vault_path());
    assert_eq!(on_screen, Some(file("Davor")));
}

#[gpui::test]
fn without_a_new_vault_the_page_says_why_and_no_file_comes(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Kein Platz", cx);
    app.act(cx, FirstStartService::check);
    // It comes while the key is being made.
    fs::create_dir_all(home().join("FerrisPass")).unwrap();
    fs::write(file("Kein Platz"), "another one").unwrap();
    assert!(app.act(cx, |service, cx| service.take_file(file("Neu"), cx)));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Place);
    assert!(app.flow(cx, |flow| flow.failure().is_some()));
    assert!(app.act(cx, |service, _| service.waiting.is_none()));
}

/// The vault is made a moment before it is on the list. Whatever is heard of
/// the vaults in between, nobody has removed it.
#[gpui::test]
fn a_new_vault_that_is_not_on_the_list_yet_was_not_removed(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (state, mut tells) = (app.state.clone(), true);
    cx.update(|cx| {
        cx.observe(&app.service, move |service, cx| {
            if service.read(cx).flow().step() == Step::Sheet && std::mem::take(&mut tells) {
                assert!(state.read(cx).known_vaults().is_empty());
                state.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    });
    app.up_to_the_button("Noch nicht", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Sheet);
    assert!(app.is_open(cx));
}

/// Whoever went on wants no print dialog over the next page.
#[gpui::test]
fn a_print_dialog_is_for_the_page_with_the_sheet(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Schon weiter", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    app.print(cx);
    app.act(cx, |service, cx| service.act(cx, FirstStart::sheet_done));
    cx.run_until_parked();
    assert!(PRINTED.take().is_empty());
}

/// The main window must not come up over the first pages.
#[gpui::test]
fn before_there_is_a_vault_every_file_is_for_this_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    let photo = PathBuf::from("/drive/Urlaub.jpg");
    let takes =
        |cx: &mut TestAppContext| app.act(cx, |service, cx| service.take_file(photo.clone(), cx));
    assert!(takes(cx));
    let trouble = app.flow(cx, |flow| flow.file_trouble().cloned());
    assert_eq!(trouble, Some(FileTrouble::NotKeePass("Urlaub.jpg".into())));
    app.act(cx, |service, cx| service.act(cx, FirstStart::back));
    app.up_to_the_button("Bild", cx);
    assert!(takes(cx));
    assert_eq!(app.step(cx), Step::Confirm);
    app.act(cx, FirstStartService::check);
    assert!(takes(cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Sheet);
    assert!(!takes(cx), "from here on there is the main window");
}

/// Somebody opens a file in iCloud Drive that has no copy on this Mac yet,
/// and does not wait for it. It is not there, so the download fails later.
fn start_a_download_that_fails(app: &Bench, name: &str, cx: &mut TestAppContext) {
    let [remote, copy] = ["Wolke", "Kopie"].map(|kind| home().join(format!("{name} {kind}.kdbx")));
    app.act(cx, |service, cx| service.take_file(remote.clone(), cx));
    assert_eq!(app.step(cx), Step::Unlock);
    app.state.update(cx, |state, cx| {
        // It has no lock screen before it is there.
        state.leave_lock_screen(cx);
        state.open_overlay(Overlay::Connect, cx);
        state.connect_icloud_existing(remote, copy, cx)
    });
}

/// Somebody connects another vault in the main window, and that fails. The
/// file of this page is on the Mac all the same.
#[gpui::test]
fn a_failure_elsewhere_leaves_the_lock_screen(cx: &mut TestAppContext) {
    let path = old_vault("Schon hier");
    let app = bench(cx);
    app.act(cx, |service, cx| service.take_file(path.clone(), cx));
    cx.run_until_parked();
    let [remote, copy] = ["Fern", "Nah"].map(|name| home().join(format!("{name}.kdbx")));
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::Connect, cx);
        state.connect_icloud_existing(remote, copy, cx)
    });
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    app.state.read_with(cx, |state, _| {
        assert!(state.fetching_failed());
        assert_eq!(state.overlay(), &Overlay::Connect, "it says so there");
        assert_eq!(state.pending_unlock_path(), Some(path));
    });
}

/// The state has nothing to do for these files, and says nothing.
#[gpui::test]
fn a_file_that_nobody_asks_for_does_not_hold_the_page(cx: &mut TestAppContext) {
    let [open, other] = ["Schon offen", "Nicht jetzt"].map(old_vault);
    let app = bench(cx);
    let take = |file: &Path, cx: &mut TestAppContext| {
        app.act(cx, |service, cx| {
            service.act(cx, FirstStart::existing_file);
            assert!(service.take_file(file.to_path_buf(), cx));
        });
        cx.run_until_parked();
    };
    // Refused in the main window.
    take(&other, cx);
    app.state.update(cx, |state, cx| {
        state.fail_vault_selection(Some(other.clone()), "no", cx)
    });
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Open);

    // Unlocked there, and its last save fails before a lock.
    let document = KeePassRepository::open_with_password(&open, "alt").unwrap();
    app.state.update(cx, |state, cx| {
        state.begin_open(open.clone(), cx);
        assert!(state.finish_open_attempt(open.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    fs::remove_file(&open).unwrap();
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    app.state
        .update(cx, |state, cx| assert!(!state.lock_vault(cx)));
    cx.run_until_parked();
    take(&other, cx);
    assert_eq!(app.step(cx), Step::Open);
}

/// Somebody has unlocked it in the main window already, and it is on screen.
#[gpui::test]
fn a_file_that_is_open_goes_on_to_the_last_pages(cx: &mut TestAppContext) {
    let path = old_vault("Längst offen");
    let app = bench(cx);
    let document = KeePassRepository::open_with_password(&path, "alt").unwrap();
    app.state.update(cx, |state, cx| {
        state.begin_open(path.clone(), cx);
        assert!(state.finish_open_attempt(path.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    app.act(cx, |service, cx| service.take_file(path.clone(), cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Ready);
    app.flow(cx, |flow| {
        assert!(matches!(flow.vault(), Some(Vault::Existing { file, .. }) if *file == path));
    });
}

#[gpui::test]
fn an_older_download_does_not_get_in_the_way(cx: &mut TestAppContext) {
    let path = old_vault("Lieber der");
    let app = bench(cx);
    start_a_download_that_fails(&app, "Erst", cx);
    app.act(cx, |service, cx| service.take_file(path.clone(), cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    assert_eq!(app.flow(cx, |flow| flow.file_trouble().cloned()), None);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(path));
    });

    // Without another file it says that it failed.
    start_a_download_that_fails(&app, "Dann", cx);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Open);
    let trouble = app.flow(cx, |flow| flow.file_trouble().cloned());
    assert_eq!(
        trouble,
        Some(FileTrouble::NotFetched { from_icloud: false })
    );
}

#[gpui::test]
fn a_closed_window_leaves_no_lock_screen_and_no_download(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.act(cx, |service, cx| service.take_file(old_vault("Offen"), cx));
    cx.run_until_parked();
    cx.update(end);
    assert!(app.state.read_with(cx, |state, _| is_due(state)));

    let app = Bench {
        service: cx.update(|cx| begin(&app.state, Purpose::First, app.settings.clone(), cx)),
        ..app
    };
    start_a_download_that_fails(&app, "Zuletzt", cx);
    cx.update(end);
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        assert!(is_due(state) && !state.fetching_failed());
    });
}

#[gpui::test]
fn a_failure_goes_back_to_the_place_and_on_from_there(cx: &mut TestAppContext) {
    let app = bench(cx);
    let words = app.up_to_the_button("Voll", cx);
    // Somebody puts a file there while the words are typed.
    fs::create_dir_all(home().join("FerrisPass")).unwrap();
    fs::write(file("Voll"), "another one").unwrap();
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Place);
    assert_eq!(
        app.flow(cx, FirstStart::failure),
        Some(CreateError::NameTaken)
    );
    assert_eq!(fs::read(file("Voll")).unwrap(), b"another one");

    app.act(cx, |service, cx| {
        service.act(cx, |flow| flow.type_name("Voll 2"));
        service.place_done(cx);
    });
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Sheet);
    KeePassRepository::open_with_password(file("Voll 2"), &words).unwrap();
}

/// A vault somebody has had for years, with one entry in one folder and one
/// more in the trash.
fn old_vault(name: &str) -> PathBuf {
    let path = home().join(format!("{name}.kdbx"));
    fs::create_dir_all(home()).unwrap();
    let mut vault = crate::keepass::create::create_vault(&path, name, String::from("alt").into())
        .expect("a vault to bring along");
    let root = vault.snapshot().root.id.clone();
    let folder = vault.create_group(&root, "Zuhause").unwrap();
    for title in ["Bank", "Alt"] {
        let draft = crate::keepass::EntryDraft {
            title: title.into(),
            ..Default::default()
        };
        let entry = vault.create_entry(&folder, &draft).unwrap();
        if title == "Alt" {
            vault.delete_entry(&entry).unwrap();
        }
    }
    vault.save_payload().save_to(&path).unwrap();
    path
}

#[gpui::test]
fn a_file_that_is_there_already_goes_to_the_lock_screen_and_in(cx: &mut TestAppContext) {
    let path = old_vault("Mitgebracht");
    let app = bench(cx);
    assert!(app.act(cx, |service, cx| service.take_file(path.clone(), cx)));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(path.clone()));
        assert!(state.may_offer_touch_id(&path), "its password is known");
    });

    // The Mac was locked in between. The same file is asked for again.
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(path.clone()));
    });

    let document = KeePassRepository::open_with_password(&path, "alt").unwrap();
    app.state.update(cx, |state, cx| {
        state.begin_open(path.clone(), cx);
        assert!(state.finish_open_attempt(path.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Ready);
    app.flow(cx, |flow| {
        let contents = Contents {
            entries: 1,
            folders: 1,
            sap_systems: 0,
            remote: 0,
            read_only: false,
        };
        assert_eq!(
            flow.vault(),
            Some(&Vault::Existing {
                file: path,
                contents,
                shared: false,
            })
        );
    });
}

#[gpui::test]
fn going_back_from_the_lock_screen_leaves_no_vault_behind(cx: &mut TestAppContext) {
    let path = old_vault("Doch nicht");
    let app = bench(cx);
    app.act(cx, |service, cx| service.take_file(path, cx));
    cx.run_until_parked();
    assert!(app.act(cx, FirstStartService::back));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Open);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.current_vault_path(), None);
        assert!(!state.has_anything_to_lock());
    });
}

#[gpui::test]
fn a_file_that_is_gone_after_a_lock_is_chosen_again(cx: &mut TestAppContext) {
    let path = old_vault("Weg");
    let app = bench(cx);
    app.act(cx, |service, cx| service.take_file(path.clone(), cx));
    cx.run_until_parked();
    fs::remove_file(path).unwrap();
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Open);
    let trouble = app.flow(cx, |flow| flow.file_trouble().cloned());
    assert_eq!(
        trouble,
        Some(FileTrouble::NotFetched { from_icloud: false })
    );
}

#[gpui::test]
fn without_a_switch_no_login_item_is_made(cx: &mut TestAppContext) {
    let settings = Settings {
        no_switch: true,
        ..Settings::default()
    };
    let app = bench_with(settings, cx);
    app.up_to_the_button("Ohne", cx);
    app.act(cx, FirstStartService::check);
    cx.run_until_parked();
    app.act(cx, |service, cx| {
        service.act(cx, FirstStart::sheet_done);
        service.act(cx, FirstStart::ready_done);
        service.finish(cx);
    });
    assert_eq!(*app.settings.log.borrow(), ["shown", "left"]);
}

#[gpui::test]
fn the_window_can_be_opened_again_where_it_was(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.up_to_the_button("Wieder", cx);
    let again = cx.update(|cx| begin(&app.state, Purpose::First, app.settings.clone(), cx));
    assert_eq!(again, app.service);
}

#[gpui::test]
fn the_pages_of_a_shared_vault_live_as_long_as_they_are_needed(cx: &mut TestAppContext) {
    let copy = old_vault("Geteilt");
    let app = bench(cx);
    let join = app.act(cx, FirstStartService::join).unwrap();
    assert_eq!(app.step(cx), Step::Join);
    // Back within the pages first, and then out of them.
    join.update(cx, |join, cx| {
        join.act(cx, |join| {
            join.no_link();
            None
        })
    });
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Join);
    join.update(cx, |_, cx| cx.emit(joined(&copy)));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Join);
    assert!(app.act(cx, |service, _| service.joining()).is_some());
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Welcome);
    assert!(app.act(cx, |service, _| service.joining()).is_none());
}

/// On the page that asks whether this is the right vault, or on its lock
/// screen.
fn with_a_shared_vault(app: &Bench, cx: &mut TestAppContext) -> Entity<JoinService> {
    let join = app.act(cx, FirstStartService::join).unwrap();
    join.update(cx, |join, cx| {
        join.act(cx, |join| {
            join.type_link(LINK);
            join.link_done()
        });
        join.act(cx, Join::sign_in);
    });
    for _ in 0..4 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
    }
    cx.run_until_parked();
    join
}

#[gpui::test]
fn a_window_closed_while_a_shared_vault_comes_leaves_nothing(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Zugemacht", 200);
    let app = bench(cx);
    let join = with_a_shared_vault(&app, cx);
    join.update(cx, |join, cx| {
        assert_eq!(join.join().page(), Page::Found);
        assert!(join.act(cx, Join::take));
    });
    assert!(app.watched(cx), "it holds the sign-in");
    drop(join);
    let Bench { state, service, .. } = app;
    drop(service);
    cx.update(end);
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert!(!state.has_anything_to_lock(), "the sign-in is gone");
        assert!(state.pending_unlock_path().is_none() && state.recents().is_empty());
        assert!(state.connect_flow().is_none());
    });
    assert!(!file("Zugemacht").exists());
}

#[gpui::test]
fn a_shared_vault_that_is_gone_after_a_lock_says_so(cx: &mut TestAppContext) {
    let copy = old_vault("Geteilt und weg");
    let app = bench(cx);
    let join = app.act(cx, FirstStartService::join).unwrap();
    app.state
        .update(cx, |state, cx| state.request_password(copy.clone(), cx));
    join.update(cx, |_, cx| cx.emit(joined(&copy)));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    fs::remove_file(copy).unwrap();
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Join);
    join.read_with(cx, |join, _| {
        assert_eq!(join.join().page(), Page::Link);
        assert_eq!(join.join().trouble(), Some(Stop::Other));
    });
}
