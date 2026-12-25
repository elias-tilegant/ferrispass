//! One more vault beside the main window, as far as no window is needed.

use super::*;
use crate::app::services::settings::{SettingsStore, keep_in_memory};
use crate::app::start::purpose::Way;
use crate::app::unlock::failure::UnlockFailure;
use crate::keepass::VaultDocument;
use crate::keepass::damaged_files::{PASSWORD, file_with_an_unreadable_color};
use crate::keepass::limits::KdfCost;

const FRONT: &str = "/nonexistent/ferrispass-another/Vorn.kdbx";

pub(super) fn some_vault() -> VaultDocument {
    VaultDocument::new(
        ::keepass::Database::new(),
        crate::domain::VaultSnapshot::new(crate::domain::VaultGroup::default()),
        "pw".into(),
        None,
    )
}

/// With a vault in front.
pub(super) fn beside(way: Way, cx: &mut TestAppContext) -> Bench {
    fs::create_dir_all(home()).unwrap();
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, _| {
        state.open_for_test(FRONT.into(), some_vault());
    });
    let settings = Rc::new(Settings::default());
    let service = cx.update(|cx| {
        share_state_for_test(cx, state.clone());
        begin(&state, Purpose::Another(way), settings.clone(), cx)
    });
    Bench {
        state,
        service,
        settings,
    }
}

impl Bench {
    pub(super) fn to_show(&self, cx: &mut TestAppContext) -> Option<PathBuf> {
        self.service
            .read_with(cx, |service, _| service.to_show().map(Path::to_path_buf))
    }

    #[track_caller]
    pub(super) fn front_is_as_it_was(&self, cx: &mut TestAppContext) {
        let on_screen = self.state.read_with(cx, |state, _| state.vault_on_screen());
        assert_eq!(on_screen, (Some(FRONT.into()), true));
        assert!(
            self.state
                .read_with(cx, |state, _| state.connect_flow().is_none())
        );
    }

    /// The main window begins with no vault, and has none on its lock screen.
    pub(super) fn has_nothing_open(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.lock_for_test();
            state.leave_lock_screen(cx);
        });
    }

    /// The folder of the vault in front is not there.
    fn cannot_save(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| state.save_async(cx));
        cx.run_until_parked();
    }

    /// A lock that nobody here has heard of yet.
    fn waits_for_the_save(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            assert!(!state.lock_vault(cx), "it waits");
        });
    }

    pub(super) fn knows(&self, vault: &Path, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            state.recents().iter().any(|recent| recent.path == vault)
        })
    }

    /// Unlocks the vault on the page. True if the password was wrong.
    pub(super) fn unlock(&self, password: &str, cx: &mut TestAppContext) -> gpui::Task<bool> {
        self.act(cx, |service, cx| {
            service.unlock(password.to_owned().into(), None, cx)
        })
    }

    pub(super) fn failure(&self, cx: &mut TestAppContext) -> Option<UnlockFailure> {
        self.service
            .read_with(cx, |service, cx| service.prompt(cx)?.error)
    }

    fn cost(&self, cx: &mut TestAppContext) -> Option<KdfCost> {
        self.service
            .read_with(cx, |service, cx| service.prompt(cx)?.kdf_confirmation)
    }
}

/// A new vault at `place`, up to its emergency sheet.
pub(super) fn make_one(app: &Bench, name: &str, place: Option<&Path>, cx: &mut TestAppContext) {
    app.act(cx, |service, cx| {
        if service.flow().step() == Step::Welcome {
            service.act(cx, FirstStart::new_vault);
        }
        service.act(cx, |flow| flow.type_name(name));
        if let Some(folder) = place {
            service.folder_chosen(folder.to_path_buf(), cx);
        }
        service.place_done(cx);
        let words = service.flow().words().unwrap().password().to_owned();
        service.act(cx, |flow| {
            flow.words_done();
            flow.recall_mut().unwrap().type_text(&words);
        });
        service.check(cx);
    });
    cx.run_until_parked();
    assert_eq!(app.flow(cx, FirstStart::failure), None);
    assert_eq!(app.step(cx), Step::Sheet);
}

/// FerrisPass works with the copy on this Mac. That one is unlocked, and that
/// one is what the main window shows, not the file in iCloud Drive.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_vault_in_icloud_drive_ends_with_its_copy_on_this_mac(cx: &mut TestAppContext) {
    let drive = home().join("Drive des Tests");
    fs::create_dir_all(&drive).unwrap();
    crate::sync::icloud::fake_drive::add(&drive);

    let app = bench(cx);
    make_one(&app, "Wolke eins", Some(&drive), cx);
    let copy = file("Wolke eins");
    assert!(copy.exists() && drive.join("Wolke eins.kdbx").exists());
    app.service.read_with(cx, |service, cx| {
        assert!(!service.is_locked(cx), "it was just made");
    });
    app.act(cx, |service, cx| {
        service.sheet_done(cx);
        service.finish(cx);
    });
    let on_screen = |app: &Bench, cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| state.vault_on_screen())
    };
    assert_eq!(on_screen(&app, cx), (Some(copy), true));
    assert_eq!(cx.update(end), None, "it is there already");

    let app = beside(Way::New, cx);
    make_one(&app, "Wolke zwei", Some(&drive), cx);
    app.act(cx, FirstStartService::sheet_done);
    assert_eq!(app.step(cx), Step::Over);
    let copy = file("Wolke zwei");
    assert_eq!(app.to_show(cx), Some(copy.clone()));
    assert!((app.state).read_with(cx, |state, _| state.is_unlocked_path(&copy)));
    app.front_is_as_it_was(cx);
}

/// A lock between the last page and the main window: that asks for the vault
/// that was in front, and does not go anywhere.
#[gpui::test]
fn a_lock_takes_the_way_to_the_new_vault_back(cx: &mut TestAppContext) {
    let app = beside(Way::New, cx);
    make_one(&app, "Doch gesperrt", None, cx);
    app.act(cx, FirstStartService::sheet_done);
    assert_eq!(app.to_show(cx), Some(file("Doch gesperrt")));
    cx.update(|cx| lock_all(LockReason::Session, cx));
    assert_eq!(cx.update(end), None);
}

/// The first vault gets a name to begin with. The second one gets it only if
/// nobody has a vault of that name.
#[gpui::test]
fn the_name_to_begin_with_is_a_free_one(cx: &mut TestAppContext) {
    let name =
        |app: &Bench, cx: &mut TestAppContext| app.flow(cx, |flow| flow.typed_name().to_owned());
    let app = beside(Way::New, cx);
    let first = name(&app, cx);
    assert!(!first.is_empty());
    cx.update(end);
    let elsewhere = PathBuf::from(format!("/Volumes/Stick/{}.kdbx", first.to_uppercase()));
    let begins = |app: &Bench, cx: &mut TestAppContext| {
        let service = cx.update(|cx| {
            let settings = app.settings.clone();
            begin(&app.state, Purpose::Another(Way::New), settings, cx)
        });
        let name = service.read_with(cx, |service, _| service.flow().typed_name().to_owned());
        cx.update(end);
        name
    };
    assert_eq!(begins(&app, cx), first);
    app.state.update(cx, |state, _| {
        state.park_for_test();
        state.open_for_test(elsewhere.clone(), some_vault());
    });
    assert_eq!(begins(&app, cx), "", "one of that name is unlocked");
    let app = beside(Way::Join, cx);
    cx.update(end);
    app.state
        .update(cx, |state, _| state.remember_for_test(elsewhere));
    assert_eq!(begins(&app, cx), "", "one of that name is on the list");
}

/// Somebody closes the window, goes back or locks while the shared vault is
/// still on its way. Nothing of it comes, and the main window goes on.
#[gpui::test]
fn a_shared_vault_that_nobody_waits_for_does_not_come(cx: &mut TestAppContext) {
    type Leave = fn(&Bench, &mut TestAppContext);
    let ways: [(&'static str, bool, Leave); 3] = [
        ("Nicht mehr A", true, |_, cx| {
            cx.update(end);
        }),
        ("Nicht mehr B", true, |app, cx| {
            app.act(cx, FirstStartService::back);
        }),
        ("Nicht mehr C", false, |_, cx| {
            cx.update(|cx| lock_all(LockReason::Session, cx));
        }),
    ];
    for (name, stays_open, leave) in ways {
        let _keychain = crate::sync::tokens::fake::empty();
        let _microsoft = microsoft(name, 200);
        let app = beside(Way::Join, cx);
        let join = with_a_shared_vault(&app, cx);
        join.update(cx, |join, cx| assert!(join.act(cx, Join::take)));
        drop(join);
        leave(&app, cx);
        cx.run_until_parked();
        assert!(!file(name).exists(), "{name}");
        assert!(!app.knows(&file(name), cx), "{name}");
        assert_eq!(cx.update(end), None);
        if stays_open {
            app.front_is_as_it_was(cx);
        }
    }
}

/// The last vault is removed, and the main window goes. What is on its way then
/// comes to the lock screen of the app, for there is no other one any more.
#[gpui::test]
fn a_shared_vault_on_its_way_is_the_first_one_then(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Der erste geteilte", 200);
    let app = beside(Way::Join, cx);
    let join = with_a_shared_vault(&app, cx);
    app.has_nothing_open(cx);
    join.update(cx, |join, cx| assert!(join.act(cx, Join::take)));
    app.act(cx, FirstStartService::becomes_the_first);
    cx.run_until_parked();
    let copy = file("Der erste geteilte");
    assert_eq!(app.step(cx), Step::Unlock);
    let asks_for = app
        .state
        .read_with(cx, |state, _| state.pending_unlock_path());
    assert_eq!(asks_for, Some(copy.clone()));
    assert!(app.knows(&copy, cx));
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Join);
}

/// A download that fails is said on the page and nowhere else.
#[gpui::test]
fn a_shared_vault_that_does_not_come_says_why(cx: &mut TestAppContext) {
    let _keychain = crate::sync::tokens::fake::empty();
    let _microsoft = microsoft("Kommt nicht", 403);
    let app = beside(Way::Join, cx);
    let join = with_a_shared_vault(&app, cx);
    join.update(cx, |join, cx| assert!(join.act(cx, Join::take)));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Join);
    join.read_with(cx, |join, _| {
        assert_eq!(join.join().page(), Page::NoAccess);
    });
    app.front_is_as_it_was(cx);
    assert!(!app.knows(&file("Kommt nicht"), cx));
}

/// The lock screen of the page: a wrong password, a lock while the key is
/// made, and somebody who goes back during that.
#[gpui::test]
async fn the_lock_screen_beside_the_main_window(cx: &mut TestAppContext) {
    let vault = old_vault("Daneben");
    let app = beside(Way::Join, cx);
    let comes = |app: &Bench, cx: &mut TestAppContext| {
        let join = app.act(cx, |service, _| service.joining()).unwrap();
        join.update(cx, |_, cx| cx.emit(joined(&vault)));
        cx.run_until_parked();
        assert_eq!(app.step(cx), Step::Unlock);
    };
    comes(&app, cx);
    assert!(app.watched(cx), "a lock closes the page");

    let wrong = app.unlock("neu", cx);
    let is_opening =
        |app: &Bench, cx: &mut TestAppContext| app.service.read_with(cx, |s, cx| s.is_opening(cx));
    assert!(is_opening(&app, cx));
    let again = app.unlock("alt", cx);
    cx.run_until_parked();
    assert!(wrong.await && !again.await);
    assert!(!is_opening(&app, cx));
    assert!(
        app.failure(cx)
            .is_some_and(UnlockFailure::is_wrong_password)
    );
    app.front_is_as_it_was(cx);

    // Going back is a no to the unlock that is under way.
    let late = app.unlock("alt", cx);
    assert!(app.act(cx, FirstStartService::back));
    cx.run_until_parked();
    assert!(!late.await);
    let unlocked = |app: &Bench, cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.is_unlocked_path(&vault))
    };
    assert!(!unlocked(&app, cx));
    assert_eq!(app.step(cx), Step::Join);

    // Also if the same vault is there again before the key is made.
    comes(&app, cx);
    let late = app.unlock("alt", cx);
    assert!(app.act(cx, FirstStartService::back));
    let join = app.act(cx, |service, _| service.joining()).unwrap();
    join.update(cx, |_, cx| cx.emit(joined(&vault)));
    cx.run_until_parked();
    assert!(!late.await);
    assert!(!unlocked(&app, cx));
    assert_eq!(app.step(cx), Step::Unlock);

    // And so is a lock.
    assert_eq!(app.failure(cx), None, "it begins anew");
    let late = app.unlock("alt", cx);
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert!(!late.await);
    assert!(!unlocked(&app, cx));
    assert_eq!((app.step(cx), app.to_show(cx)), (Step::Over, None));
    assert!(!app.watched(cx), "and there is nothing left to lock");
}

/// Somebody shares a vault that no password opens. The page says so, and what
/// is in front stays as it is.
#[gpui::test]
fn a_damaged_vault_beside_the_main_window_is_not_a_wrong_password(cx: &mut TestAppContext) {
    let vault = old_vault("Daneben beschädigt");
    fs::write(&vault, file_with_an_unreadable_color("a word from inside")).unwrap();
    let app = beside(Way::Join, cx);
    let join = app.act(cx, |service, _| service.joining()).unwrap();
    join.update(cx, |_, cx| cx.emit(joined(&vault)));
    cx.run_until_parked();
    let _opening = app.unlock(PASSWORD, cx);
    cx.run_until_parked();
    assert_eq!(app.failure(cx), Some(UnlockFailure::Damaged));
    assert_eq!(app.step(cx), Step::Unlock);
    app.front_is_as_it_was(cx);
    assert!(app.act(cx, FirstStartService::back), "and a way out");
}

/// The page that asks for a password is something to lock, also when no vault
/// is unlocked any more.
#[gpui::test]
fn a_page_that_asks_can_be_locked(cx: &mut TestAppContext) {
    let vault = old_vault("Daneben allein");
    let app = beside(Way::Join, cx);
    app.has_nothing_open(cx);
    let join = app.act(cx, |service, _| service.joining()).unwrap();
    join.update(cx, |_, cx| cx.emit(joined(&vault)));
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    assert!(app.watched(cx));
}

/// So is every other page, also one with nothing but a name or a link on it.
#[gpui::test]
fn every_page_can_be_locked(cx: &mut TestAppContext) {
    for way in [Way::New, Way::Join] {
        let app = beside(way, cx);
        app.has_nothing_open(cx);
        assert!(app.watched(cx), "a Mac that goes to sleep closes the page");
        cx.update(|cx| lock_all(LockReason::Session, cx));
        assert_eq!(app.step(cx), Step::Over);
        assert!(!app.watched(cx));
        cx.update(end);
        let app = beside(way, cx);
        app.has_nothing_open(cx);
        cx.update(end);
        assert!(!app.watched(cx), "the window is closed");
    }
}

/// The main window could not save something, so its lock waits, and no vault
/// comes in behind that. The pages end as with any lock: nothing is ready.
#[gpui::test]
fn a_lock_that_waits_lets_nothing_in(cx: &mut TestAppContext) {
    let vault = old_vault("Daneben zu spaet");
    let app = beside(Way::Join, cx);
    let join = app.act(cx, |service, _| service.joining()).unwrap();
    join.update(cx, |_, cx| cx.emit(joined(&vault)));
    app.cannot_save(cx);
    let late = app.unlock("alt", cx);
    app.waits_for_the_save(cx);
    cx.run_until_parked();
    drop(late);
    assert_eq!((app.step(cx), app.to_show(cx)), (Step::Over, None));
    assert_eq!(cx.update(end), None);

    let app = beside(Way::New, cx);
    app.cannot_save(cx);
    let name = "Neu zu spaet";
    app.act(cx, |service, cx| {
        service.act(cx, |flow| flow.type_name(name));
        service.place_done(cx);
        let words = service.flow().words().unwrap().password().to_owned();
        service.act(cx, |flow| {
            flow.words_done();
            flow.recall_mut().unwrap().type_text(&words);
        });
        service.check(cx);
    });
    app.waits_for_the_save(cx);
    cx.run_until_parked();
    assert_eq!((app.step(cx), app.to_show(cx)), (Step::Over, None));
    assert!(file(name).exists() && app.knows(&file(name), cx));
    assert_eq!(cx.update(end), None);
}

/// With the right password it is unlocked behind the vault in front.
#[gpui::test]
async fn the_right_password_leads_to_the_main_window(cx: &mut TestAppContext) {
    let vault = old_vault("Daneben auf");
    let app = beside(Way::Join, cx);
    let join = app.act(cx, |service, _| service.joining()).unwrap();
    join.update(cx, |_, cx| cx.emit(joined(&vault)));
    let answer = app.unlock("alt", cx);
    cx.run_until_parked();
    assert!(!answer.await);
    app.front_is_as_it_was(cx);
    assert!(
        app.state
            .read_with(cx, |state, _| state.is_unlocked_path(&vault))
    );
    assert_eq!(app.step(cx), Step::Over);
    assert_eq!(cx.update(end), Some(vault));
}

const MEMORY: u64 = 1024 * 1024 * 1024;

/// Raises what the key costs in the header of the vault. It cannot be opened
/// any more after that, but only its header is read here.
fn make_it_slow(vault: &Path) {
    let mut bytes = fs::read(vault).unwrap();
    // Two numbers of eight bytes with a name of one letter: how much memory,
    // and how often.
    for (name, number) in [(b'M', MEMORY), (b'I', 40)] {
        let begin = [5, 1, 0, 0, 0, name, 8, 0, 0, 0];
        let at = bytes.windows(begin.len()).position(|part| part == begin);
        let at = at.expect("Argon2") + begin.len();
        bytes[at..at + 8].copy_from_slice(&number.to_le_bytes());
    }
    fs::write(vault, bytes).unwrap();
}

/// A vault that needs much time or memory asks here as well, and the answer
/// is kept.
#[gpui::test]
fn a_slow_vault_asks_on_the_page(cx: &mut TestAppContext) {
    let vault = old_vault("Daneben langsam");
    make_it_slow(&vault);
    let app = beside(Way::Join, cx);
    cx.update(keep_in_memory);
    let join = app.act(cx, |service, _| service.joining()).unwrap();
    join.update(cx, |_, cx| cx.emit(joined(&vault)));
    app.act(cx, FirstStartService::check_cost);
    cx.run_until_parked();
    let cost = app.cost(cx).expect("the question");
    assert_eq!(cost.memory, MEMORY);
    app.front_is_as_it_was(cx);

    app.act(cx, FirstStartService::allow_cost);
    assert_eq!(app.cost(cx), None);
    let allowed = cx.update(|cx| {
        let settings = SettingsStore::handle(cx);
        settings.read(cx).get().confirmed_kdf_costs.contains(&cost)
    });
    assert!(allowed);
}
