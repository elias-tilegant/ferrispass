//! The first start against the real state, with files in a folder of the test
//! process. Making a vault costs nothing here.

use std::cell::RefCell;
use std::fs;

use gpui::TestAppContext;

use super::super::emergency_sheet::system::PRINTED;
use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::start::flow::{FileTrouble, ToCopy};
use crate::app::start::home;
use crate::app::{VaultStatus, share_state_for_test};
use crate::keepass::KeePassRepository;
use crate::keepass::create::CreateError;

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
        begin(&state, settings.clone(), cx)
    });
    Bench {
        state,
        service,
        settings,
    }
}

impl Bench {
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

    app.act(cx, FirstStartService::print_sheet);
    cx.run_until_parked();
    assert_eq!(PRINTED.take(), ["Emergency sheet Neu"]);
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
    app.act(cx, |service, cx| service.save_sheet(nowhere, cx));
    cx.run_until_parked();
    assert!(app.flow(cx, |flow| flow.pdf_failed() && !flow.has_sheet()));

    let pdf = home().join("Blatt.pdf");
    app.act(cx, |service, cx| service.save_sheet(pdf.clone(), cx));
    cx.run_until_parked();
    assert!(app.flow(cx, |flow| !flow.pdf_failed() && flow.has_sheet()));
    assert!(fs::read(pdf).unwrap().starts_with(b"%PDF-"));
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
    assert_eq!(trouble, Some(FileTrouble::NotFetched));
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
    let again = cx.update(|cx| begin(&app.state, app.settings.clone(), cx));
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
    join.update(cx, |_, cx| cx.emit(Joined(copy.clone())));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Join);
    assert!(app.act(cx, |service, _| service.joining()).is_some());
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Welcome);
    assert!(app.act(cx, |service, _| service.joining()).is_none());
}
