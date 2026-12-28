//! A vault that is locked with changes that never got into its file, and the
//! file is gone. It is in memory and nowhere else, so every way to the lock
//! has to have a way back to it that does without the file.

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::rc::Rc;
use std::time::SystemTime;

use super::key_file::write_vault_with_key;
use super::*;
use crate::app::SaveStatus;
use crate::app::actions::quit_waits_for_a_save;
use crate::app::services::activity;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::app::services::save_retry;
use crate::app::unlock::locked_panel::{Kind, kind};
use crate::keepass::KeePassRepository;
use crate::tr;
use crate::ui::vm::lock_waits;

/// What became of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gone {
    Deleted,
    /// The disk it was on, or a folder of the cloud.
    WithItsFolder,
    /// It is there, and nobody may read it.
    NotAllowed,
    /// Something else has its name.
    NoVault,
}

#[derive(Clone, Copy, Debug)]
enum By {
    Hand,
    /// Nobody was at the Mac for a while.
    Itself,
}

/// A vault with a change that is in no file, on the screen or behind another
/// one that is.
struct Held {
    lock: Lock,
    /// Holds what does not go away with the file: the key file and the other
    /// vault.
    stays: tempfile::TempDir,
    gone: Gone,
}

impl Held {
    fn new(cx: &mut TestAppContext, touch_id: TouchId, has_key_file: bool, gone: Gone) -> Self {
        let lock = lock(cx, touch_id, false);
        let stays = tempfile::tempdir().expect("a second folder");
        write_vault(&stays.path().join("other.kdbx"));
        let key_file = has_key_file.then(|| stays.path().join("nordhafen.keyx"));
        let mut key = DatabaseKey::new().with_password("pw");
        if let Some(path) = &key_file {
            fs::write(path, [7; 32]).expect("the key file");
            let mut file = fs::File::open(path).expect("the key file");
            key = key.with_keyfile(&mut file).expect("a key");
        }
        let mut database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..DatabaseConfig::default()
        });
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(keepass::db::fields::TITLE, "Bank");
        let mut file = fs::File::create(&lock.path).expect("the file");
        database.save(&mut file, key).expect("the vault");

        let document = KeePassRepository::open(
            &lock.path,
            zeroize::Zeroizing::new("pw".to_string()),
            key_file.as_deref(),
        )
        .expect("the vault opens");
        cx.update(|cx| save_retry::install(&lock.state, cx));
        lock.state.update(cx, |state, cx| {
            state.open_for_test(lock.path.clone(), document);
            state.list_behind(lock.path.clone(), cx);
            cx.notify();
        });
        cx.run_until_parked();
        Self { lock, stays, gone }
    }

    fn folder(&self) -> &std::path::Path {
        self.lock.path.parent().expect("a folder")
    }

    /// Changes the user name, which no file has, and takes the file away
    /// before the save.
    fn change(&self, cx: &mut TestAppContext) {
        self.edit(cx);
        self.take_the_file();
        self.save(cx);
    }

    fn edit(&self, cx: &mut TestAppContext) {
        self.lock.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let entry = document.database().iter_all_entries().next();
            let id = entry.expect("the entry").id().to_string();
            document
                .change_entry(&id, |draft| draft.username = "ours".into())
                .expect("the change");
        });
    }

    fn save(&self, cx: &mut TestAppContext) {
        self.lock.state.update(cx, |state, cx| state.save_async(cx));
        cx.run_until_parked();
    }

    fn away(&self) -> PathBuf {
        match self.gone {
            Gone::WithItsFolder => self.folder().with_extension("away"),
            _ => self.lock.path.with_extension("away"),
        }
    }

    fn take_the_file(&self) {
        let path = &self.lock.path;
        match self.gone {
            Gone::Deleted => fs::rename(path, self.away()).expect("the file goes"),
            Gone::WithItsFolder => fs::rename(self.folder(), self.away()).expect("the disk goes"),
            Gone::NotAllowed => self.allow(0o000),
            Gone::NoVault => {
                fs::copy(path, self.away()).expect("a copy");
                fs::write(path, "no vault at all").expect("the file");
            }
        }
    }

    fn give_the_file_back(&self) {
        match self.gone {
            Gone::Deleted | Gone::NoVault => {
                fs::rename(self.away(), &self.lock.path).expect("the file");
            }
            Gone::WithItsFolder => fs::rename(self.away(), self.folder()).expect("the disk"),
            Gone::NotAllowed => self.allow(0o700),
        }
    }

    fn allow(&self, mode: u32) {
        let allowed = fs::Permissions::from_mode(mode);
        fs::set_permissions(self.folder(), allowed).expect("the rights");
    }

    fn other(&self) -> PathBuf {
        self.stays.path().join("other.kdbx")
    }

    /// Unlocks the other vault, which then stands before this one.
    fn show_the_other(&self, cx: &mut TestAppContext) {
        let other = self.other();
        self.lock.state.update(cx, |state, cx| {
            state.list_behind(other.clone(), cx);
            state.request_password(other, cx);
        });
        cx.run_until_parked();
        self.lock.send(cx, "pw", Input::Keyboard);
        assert_eq!(self.shown(cx), Some(self.other()));
        assert!(self.lock.is_open(cx));
    }

    fn lock_everything(&self, by: By, cx: &mut TestAppContext) {
        match by {
            By::Hand => cx.simulate_keystrokes(self.lock.handle(), "cmd-l"),
            By::Itself => {
                activity::reset(SystemTime::now() - Duration::from_secs(600));
                cx.executor()
                    .advance_clock(Duration::from_secs(lock_service::IDLE_CHECK_SECS));
            }
        }
        cx.run_until_parked();
        assert!(!self.lock.is_open(cx));
    }

    fn shown(&self, cx: &TestAppContext) -> Option<PathBuf> {
        cx.read(|cx| self.lock.state.read(cx).current_vault_path())
    }

    /// The page behind the lock, as long as that waits for a save.
    fn waits(&self, cx: &mut TestAppContext) -> Option<lock_waits::Stage> {
        self.lock.in_window(cx, |shell, _, cx| {
            shell.waiting_lock(cx).map(|screen| screen.facts.stage())
        })
    }

    fn assert_waits(&self, case: &str, cx: &mut TestAppContext) {
        let stage = self.waits(cx);
        assert!(
            matches!(stage, Some(lock_waits::Stage::Failed { .. })),
            "{case}: {stage:?}"
        );
    }

    /// The vault is open again, as it was at the lock.
    fn assert_is_back(&self, case: &str, cx: &mut TestAppContext) {
        assert!(self.lock.is_open(cx), "{case}: {:?}", self.lock.stage(cx));
        assert_eq!(self.shown(cx).as_ref(), Some(&self.lock.path), "{case}");
        let user = self.lock.state.update(cx, |state, _| {
            let database = state.document_for_test().database();
            let entry = database.iter_all_entries().next();
            entry.and_then(|entry| entry.get(keepass::db::fields::USERNAME).map(str::to_string))
        });
        assert_eq!(user.as_deref(), Some("ours"), "{case}");
    }

    fn has_the_changes(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| {
            self.lock
                .state
                .read(cx)
                .holds_unsaved_changes_of(&self.lock.path)
        })
    }
}

impl Drop for Held {
    /// So that the folder can be deleted.
    fn drop(&mut self) {
        if self.gone == Gone::NotAllowed {
            self.allow(0o700);
        }
        let _ = fs::remove_dir_all(self.folder().with_extension("away"));
    }
}

const ALL: [Gone; 4] = [
    Gone::Deleted,
    Gone::WithItsFolder,
    Gone::NotAllowed,
    Gone::NoVault,
];

/// From every lock there is a way to the changes: over "Unlock…", with the
/// password and nothing else. A typing mistake is one, and no word about a
/// file that has nothing to do with it.
#[gpui::test]
fn the_password_brings_the_changes_back_without_the_file(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::the_password_brings_the_changes_back_without_the_file") {
        return;
    }
    app(cx);
    let _macos = cx.update(FakeSessionLock::install);
    for gone in ALL {
        for (is_shown, by, has_key_file) in [
            (true, By::Hand, false),
            (true, By::Itself, true),
            (false, By::Hand, true),
            (false, By::Itself, false),
        ] {
            let case =
                &format!("{gone:?}, shown {is_shown}, locked by {by:?}, key file {has_key_file}");
            let held = Held::new(cx, TouchId::NoSensor, has_key_file, gone);
            held.change(cx);
            if !is_shown {
                held.show_the_other(cx);
            }
            held.lock_everything(by, cx);
            held.assert_waits(case, cx);
            let lock = &held.lock;

            // Return does what the copper button says, and that is no help
            // here.
            lock.key(cx, "enter");
            held.assert_waits(case, cx);
            lock.press(cx, "Unlock…");

            let ask = lock.ask(cx);
            assert!(ask.password.is_some(), "{case}");
            assert!(lock.password_has_focus(cx), "{case}");
            assert_eq!(ask.error, None, "{case}");
            let is_missing = matches!(gone, Gone::Deleted | Gone::WithItsFolder);
            let note = is_missing.then(|| tr!("lock.changes_without_file"));
            assert_eq!(ask.note, note, "{case}");

            lock.type_and_return(cx, "wrong");
            let ask = lock.ask(cx);
            let mistyped = if has_key_file {
                tr!("lock.error.with_key_file")
            } else {
                tr!("vault_settings.touch_id.wrong")
            };
            assert_eq!(ask.error, Some(mistyped), "{case}");
            assert!(held.has_the_changes(cx), "{case}");

            lock.type_and_return(cx, "pw");
            held.assert_is_back(case, cx);
            // The save that follows cannot work either, and says so.
            cx.read(|cx| {
                assert!(lock.state.read(cx).save_advice().is_some(), "{case}");
            });
        }
    }
}

/// The same with a finger, which Return asks for on the lock screen.
#[gpui::test]
fn touch_id_brings_the_changes_back_without_the_file(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::touch_id_brings_the_changes_back_without_the_file") {
        return;
    }
    app(cx);
    let _macos = cx.update(FakeSessionLock::install);
    for gone in ALL {
        for (is_shown, by) in [(true, By::Hand), (false, By::Itself)] {
            let case = &format!("{gone:?}, shown {is_shown}, locked by {by:?}");
            let held = Held::new(cx, TouchId::Ready, false, gone);
            held.change(cx);
            if !is_shown {
                held.show_the_other(cx);
            }
            held.lock_everything(by, cx);
            held.assert_waits(case, cx);
            held.lock.press(cx, "Unlock…");
            if !held.lock.is_open(cx) {
                held.lock.key(cx, "enter");
            }
            held.assert_is_back(case, cx);
        }
    }
}

/// Another vault took the place of the file, so only somebody who looks can
/// help, and then the disk went as well.
#[gpui::test]
fn a_file_that_goes_after_it_was_replaced_leaves_the_field(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::a_file_that_goes_after_it_was_replaced_leaves_the_field") {
        return;
    }
    app(cx);
    let held = Held::new(cx, TouchId::NoSensor, false, Gone::Deleted);
    let lock = &held.lock;
    held.edit(cx);
    write_vault(&lock.path);
    held.save(cx);
    held.take_the_file();
    held.lock_everything(By::Hand, cx);
    let stage = held.waits(cx);
    assert!(
        matches!(
            stage,
            Some(lock_waits::Stage::Failed {
                way: lock_waits::Way::Unlock,
                second: None,
                ..
            })
        ),
        "{stage:?}"
    );

    lock.key(cx, "enter");
    let note = tr!("lock.changes_without_file");
    assert_eq!(lock.ask(cx).note, Some(note.clone()));
    assert!(lock.password_has_focus(cx));
    lock.draw(cx);
    assert!(lock.control(cx, &tr!("lock.choose_vault")).is_none());
    // Ferris is not where something can be lost.
    let figure = lock.in_window(cx, |shell, window, cx| {
        shell.lock_screen(window, cx).map(|screen| screen.figure)
    });
    assert_eq!(figure, Some(Figure::Away));

    // Back, and here again.
    lock.key(cx, "escape");
    held.assert_waits("after Escape", cx);
    lock.key(cx, "enter");
    assert_eq!(lock.ask(cx).note, Some(note));
    lock.type_and_return(cx, "pw");
    held.assert_is_back("the password", cx);
}

/// A key file that went with the disk is asked for. Without it nobody has
/// shown the key.
#[gpui::test]
fn a_key_file_that_went_with_the_disk_can_be_chosen_again(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::a_key_file_that_went_with_the_disk_can_be_chosen_again") {
        return;
    }
    app(cx);
    let held = Held::new(cx, TouchId::NoSensor, true, Gone::Deleted);
    let lock = &held.lock;
    held.change(cx);
    held.lock_everything(By::Hand, cx);
    let key_file = held.stays.path().join("nordhafen.keyx");
    let kept = held.stays.path().join("copy.keyx");
    fs::rename(&key_file, &kept).expect("the key file goes");
    lock.press(cx, "Unlock…");
    lock.type_and_return(cx, "pw");
    let ask = lock.ask(cx);
    assert_eq!(ask.error, Some(tr!("lock.error.key_file")));
    assert!(ask.password.is_some_and(|field| field.key_file_wrong));

    assert_eq!(lock.key_file(cx).as_deref(), Some(&*key_file));

    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(kept));
    lock.type_and_return(cx, "pw");
    held.assert_is_back("with the copy", cx);
}

/// Somebody has given the file another key file since. That one opens the file
/// and not the changes, which the screen says, and it goes back to the one
/// that opens them.
#[gpui::test]
fn the_changes_open_with_the_key_file_they_had(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::the_changes_open_with_the_key_file_they_had") {
        return;
    }
    app(cx);
    let held = Held::new(cx, TouchId::NoSensor, true, Gone::Deleted);
    let lock = &held.lock;
    held.edit(cx);
    let [had, new] = ["nordhafen.keyx", "new.keyx"].map(|name| held.stays.path().join(name));
    fs::write(&new, [9; 32]).expect("the other key file");
    write_vault_with_key(&lock.path, Some("pw"), &new);
    held.save(cx);
    held.lock_everything(By::Hand, cx);
    lock.press(cx, "Unlock…");
    assert_eq!(lock.key_file(cx).as_ref(), Some(&had));

    lock.press(cx, &tr!("lock.key_file.another_key_file"));
    lock.answers(cx, Some(new.clone()));
    assert_eq!(lock.key_file(cx), Some(new));
    lock.type_and_return(cx, "pw");
    assert_eq!(lock.ask(cx).error, Some(tr!("lock.error.only_the_file")));
    assert_eq!(lock.key_file(cx), Some(had));
    lock.type_and_return(cx, "pw");
    held.assert_is_back("with the one before", cx);
}

/// The file is back: "Save again" writes the changes and the lock is one like
/// any other.
#[gpui::test]
fn a_file_that_comes_back_gets_the_changes(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::a_file_that_comes_back_gets_the_changes") {
        return;
    }
    app(cx);
    for gone in ALL {
        let case = &format!("{gone:?}");
        let held = Held::new(cx, TouchId::NoSensor, false, gone);
        held.change(cx);
        held.lock_everything(By::Hand, cx);
        held.give_the_file_back();
        held.lock.key(cx, "enter");
        assert!(held.waits(cx).is_none(), "{case}");
        assert!(!held.has_the_changes(cx), "{case}");

        let path = held.lock.path.clone();
        held.lock
            .state
            .update(cx, |state, cx| state.request_password(path, cx));
        cx.run_until_parked();
        assert_eq!(held.lock.ask(cx).note, None, "{case}");
        held.lock.type_and_return(cx, "pw");
        held.assert_is_back(case, cx);
    }
}

/// The file comes back while the lock screen asks for the password, and
/// FerrisPass saves by itself. Nothing on the screen speaks of a missing file
/// or of changes any more, and the field stays.
#[gpui::test]
fn a_file_that_comes_back_under_the_lock_screen_is_noticed(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::a_file_that_comes_back_under_the_lock_screen_is_noticed") {
        return;
    }
    app(cx);
    let held = Held::new(cx, TouchId::NoSensor, false, Gone::Deleted);
    let lock = &held.lock;
    held.change(cx);
    held.lock_everything(By::Hand, cx);
    lock.press(cx, "Unlock…");
    assert!(lock.ask(cx).note.is_some());

    held.give_the_file_back();
    cx.executor().advance_clock(save_retry::LONGEST_PAUSE);
    cx.run_until_parked();
    assert!(!held.has_the_changes(cx), "they are saved");
    assert_eq!(lock.ask(cx).note, None);
    assert!(lock.password_has_focus(cx));
    lock.type_and_return(cx, "pw");
    held.assert_is_back("from the file", cx);
}

/// Every way from the page that asks for the password back to the one that
/// waits, and FerrisPass tries by itself on some of them. "Save again" is dimmed
/// for as long as a save runs, and can be pressed after that.
#[gpui::test]
fn save_again_can_be_pressed_after_every_way_back(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::save_again_can_be_pressed_after_every_way_back") {
        return;
    }
    #[derive(Clone, Copy, Debug)]
    enum Back {
        Escape,
        Lock,
        ItLocksItself,
        TheScreenLocks,
        OverAnotherVault,
        OverTheVault,
    }
    #[derive(Clone, Copy, Debug)]
    enum Try {
        None,
        /// It failed while the page asked for the password.
        IsOver,
        /// It is under way when somebody goes back.
        Runs,
    }
    app(cx);
    let macos = cx.update(FakeSessionLock::install);
    for back in [
        Back::Escape,
        Back::Lock,
        Back::ItLocksItself,
        Back::TheScreenLocks,
        Back::OverAnotherVault,
        Back::OverTheVault,
    ] {
        for tries in [Try::None, Try::IsOver, Try::Runs] {
            let case = &format!("{back:?}, a try: {tries:?}");
            let held = Held::new(cx, TouchId::NoSensor, false, Gone::Deleted);
            let lock = &held.lock;
            held.change(cx);
            held.lock_everything(By::Hand, cx);
            let seen = Rc::new(RefCell::new(Vec::new()));
            let sees = seen.clone();
            let _watch = cx.update(|cx| {
                cx.observe(&lock.state, move |state, cx| {
                    let state = state.read(cx);
                    let waits = matches!(state.vault_status(), VaultStatus::LockedPendingSave);
                    let is_dimmed = !matches!(state.save_status(), SaveStatus::Failed(_));
                    if waits && is_dimmed {
                        // Those that nobody writes.
                        sees.borrow_mut().push(state.unsaved_vaults().len());
                    }
                })
            });
            lock.press(cx, "Unlock…");
            assert!(lock.password_has_focus(cx), "{case}");
            match tries {
                Try::None => {}
                Try::IsOver => {
                    cx.executor().advance_clock(save_retry::LONGEST_PAUSE);
                    cx.run_until_parked();
                }
                Try::Runs => cx.update(save_retry::try_now),
            }
            match back {
                Back::Escape => lock.key(cx, "escape"),
                Back::Lock => held.lock_everything(By::Hand, cx),
                Back::ItLocksItself => {
                    cx.simulate_input(lock.handle(), "half");
                    held.lock_everything(By::Itself, cx);
                }
                Back::TheScreenLocks => {
                    macos.lock();
                    cx.run_until_parked();
                }
                Back::OverAnotherVault => {
                    held.show_the_other(cx);
                    held.lock_everything(By::Hand, cx);
                }
                Back::OverTheVault => {
                    lock.type_and_return(cx, "pw");
                    held.assert_is_back(case, cx);
                    held.lock_everything(By::Hand, cx);
                }
            }
            let stage = held.waits(cx);
            assert!(
                matches!(
                    stage,
                    Some(lock_waits::Stage::Failed {
                        way: lock_waits::Way::SaveAgain,
                        can_press: true,
                        second: Some(lock_waits::Way::Unlock),
                        ..
                    })
                ),
                "{case}: {stage:?}"
            );
            assert!(!seen.borrow().is_empty(), "{case}: the lock tries as well");
            assert!(
                seen.borrow().iter().all(|idle| *idle == 0),
                "{case}: {seen:?}"
            );

            held.give_the_file_back();
            lock.press(cx, "Save again");
            assert!(held.waits(cx).is_none(), "{case}");
            assert!(!held.has_the_changes(cx), "{case}: they are saved");
        }
    }
}

/// Another vault can be unlocked first. The list of vaults leads back.
#[gpui::test]
fn the_list_of_vaults_leads_back_to_the_changes(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::the_list_of_vaults_leads_back_to_the_changes") {
        return;
    }
    app(cx);
    let held = Held::new(cx, TouchId::NoSensor, false, Gone::WithItsFolder);
    let lock = &held.lock;
    held.change(cx);
    held.lock_everything(By::Hand, cx);
    lock.press(cx, "Unlock…");
    held.show_the_other(cx);
    assert!(held.has_the_changes(cx));

    let path = lock.path.clone();
    lock.state
        .update(cx, |state, cx| state.request_password(path, cx));
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).note, Some(tr!("lock.changes_without_file")));
    lock.type_and_return(cx, "pw");
    held.assert_is_back("over the list", cx);
}

/// Quick access: while the page waits, its button leads to FerrisPass, and
/// from the lock screen on Touch ID opens the vault. It never says that the
/// file is missing, which here is only half of it.
#[gpui::test]
fn quick_access_does_not_ask_for_the_file(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::quick_access_does_not_ask_for_the_file") {
        return;
    }
    app(cx);
    for gone in ALL {
        let held = Held::new(cx, TouchId::Ready, false, gone);
        held.change(cx);
        held.lock_everything(By::Hand, cx);
        let offers = |cx: &TestAppContext| cx.read(|cx| kind(held.lock.state.read(cx), true));
        assert_eq!(offers(cx), Kind::NeedsMainWindow, "{gone:?}");
        held.lock.state.update(cx, |state, cx| {
            state.unlock_unsaved_vault(cx);
            // Not the prompt that comes by itself.
            state.require_biometric_confirmation();
        });
        cx.run_until_parked();
        let touch_id = Kind::TouchId {
            device_password: false,
        };
        assert_eq!(offers(cx), touch_id, "{gone:?}");
    }
}

/// Quitting says once what it costs, on every page on the way.
#[gpui::test]
fn quitting_warns_on_the_way_back_as_well(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::quitting_warns_on_the_way_back_as_well") {
        return;
    }
    app(cx);
    for unlocks in [false, true] {
        let held = Held::new(cx, TouchId::NoSensor, false, Gone::Deleted);
        held.change(cx);
        held.lock_everything(By::Hand, cx);
        if unlocks {
            held.lock.press(cx, "Unlock…");
        }
        assert!(cx.update(quit_waits_for_a_save), "{unlocks}");
        assert!(held.has_the_changes(cx));
        assert!(!cx.update(quit_waits_for_a_save), "asked twice, {unlocks}");
    }
}

/// All the way back, for a file that is gone for good: over "Unlock…" to the
/// changes, over the sheet to a file in the old place, and from then on it is
/// a vault like any other. Behind the lock nobody is offered the file.
#[gpui::test]
fn a_file_that_is_gone_for_good_is_made_again_after_the_lock(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("unsaved::a_file_that_is_gone_for_good_is_made_again_after_the_lock") {
        return;
    }
    app(cx);
    for has_key_file in [true, false] {
        let case = &format!("key file {has_key_file}");
        let held = Held::new(cx, TouchId::NoSensor, has_key_file, Gone::Deleted);
        let lock = &held.lock;
        let create_again = tr!("save.create_again");
        held.change(cx);
        held.lock_everything(By::Hand, cx);
        held.assert_waits(case, cx);
        assert!(lock.control(cx, &create_again).is_none(), "{case}");
        lock.key(cx, "enter");
        cx.executor().advance_clock(save_retry::LONGEST_PAUSE);
        cx.run_until_parked();
        assert!(!lock.path.exists(), "{case}: nobody has asked for it");

        lock.press(cx, "Unlock…");
        assert!(lock.control(cx, &create_again).is_none(), "{case}");
        lock.type_and_return(cx, "pw");
        held.assert_is_back(case, cx);
        lock.in_window(cx, AppShell::show_save_advice);
        cx.run_until_parked();
        lock.press(cx, &create_again);
        assert!(lock.path.exists(), "{case}");
        assert!(!held.has_the_changes(cx), "{case}: they are saved");
        cx.read(|cx| assert!(lock.state.read(cx).save_advice().is_none(), "{case}"));

        if has_key_file {
            // Next to the vault the lock screen finds it by itself.
            let key_file = held.stays.path().join("nordhafen.keyx");
            fs::copy(key_file, lock.path.with_extension("keyx")).expect("the key file");
        }
        held.lock_everything(By::Hand, cx);
        assert!(held.waits(cx).is_none(), "{case}: the lock has to wait");
        let ask = lock.ask(cx);
        assert!(ask.password.is_some(), "{case}");
        assert_eq!((ask.note, ask.error), (None, None), "{case}");
        lock.type_and_return(cx, "pw");
        held.assert_is_back(case, cx);
    }
}
