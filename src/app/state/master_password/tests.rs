//! Over real files in a folder of the test and a keychain in memory. No test
//! reaches a cloud: where one would send something, it is caught before.

use std::fs;
use std::path::{Path, PathBuf};

use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::fields;

use super::*;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::keepass::KeePassRepository;

const OLD: &str = "SENTINEL-OLD-PASSWORD";
const NEW: &str = "SENTINEL-NEW-PASSWORD";

struct Bench {
    state: Entity<AppState>,
    keychain: Arc<InMemoryBiometricStore>,
    folder: tempfile::TempDir,
}

/// A vault file with one entry, whose username the tests change.
struct File {
    path: PathBuf,
    entry: String,
}

fn bench(cx: &mut TestAppContext) -> Bench {
    let keychain = Arc::new(InMemoryBiometricStore::available());
    let store = keychain.clone();
    Bench {
        state: cx.new(|_| AppState::with_biometric(store, BiometricRegistry::new())),
        keychain,
        folder: tempfile::tempdir().expect("a folder for the vaults"),
    }
}

impl Bench {
    /// A new vault file, unlocked and in front.
    fn open(&self, name: &str, cx: &mut TestAppContext) -> File {
        let mut database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let entry = {
            let mut root = database.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, "Bank");
            entry.set_unprotected(fields::USERNAME, "before");
            entry.id().to_string()
        };
        let mut bytes = Vec::new();
        database
            .save(&mut bytes, DatabaseKey::new().with_password(OLD))
            .expect("the vault's bytes");
        let path = self.folder.path().join(name);
        fs::write(&path, bytes).expect("the vault file");
        let file = File { path, entry };
        self.unlock(&file, OLD, cx);
        file
    }

    fn unlock(&self, file: &File, password: &str, cx: &mut TestAppContext) {
        let document = file.opened_with(password).expect("the password fits");
        self.state.update(cx, |state, cx| {
            state.begin_open(file.path.clone(), cx);
            assert!(state.finish_open_attempt(file.path.clone(), Ok(document), cx));
        });
    }

    /// Touch ID for the vault, with the password it has now.
    fn use_touch_id(&self, file: &File, password: &str, cx: &mut TestAppContext) {
        let id = EnrollmentId::new_random();
        // A refusal that was ordered for later is used up by the first try.
        let _ = self.keychain.enroll(&id, password);
        self.keychain.enroll(&id, password).expect("it is kept");
        self.state.update(cx, |state, _| {
            state.biometric_registry.upsert(
                file.path.clone(),
                BiometricEnrollment {
                    id,
                    keyfile: None,
                    enrolled_at: Local::now(),
                },
            );
        });
    }

    /// What Touch ID would open the vault with.
    fn in_the_keychain(&self, file: &File, cx: &TestAppContext) -> Option<String> {
        let id = self.state.read_with(cx, |state, _| {
            Some(state.biometric_registry.get(&file.path)?.id.clone())
        })?;
        let kept = self.keychain.retrieve(&id, "", Default::default());
        Some(kept.expect("the item is there").to_string())
    }

    /// Asks for the change and leaves it on its way.
    fn start(
        &self,
        file: &File,
        current: &str,
        new: &str,
        cx: &mut TestAppContext,
    ) -> Result<(), PasswordRefused<&'static str>> {
        let judge = |password: &str, about: &[&str]| match password {
            "easy" => Err("a program would find it"),
            name if about.contains(&name) => Err("whoever knows them would try it"),
            _ => Ok(()),
        };
        let new = new.to_string().into();
        self.state.update(cx, |state, cx| {
            state.change_master_password(&file.path, current, new, &["Anna"], judge, cx)
        })
    }

    fn change(&self, file: &File, cx: &mut TestAppContext) -> Option<PasswordChange> {
        self.start(file, OLD, NEW, cx).expect("it begins");
        assert_eq!(self.result(file, cx), Some(PasswordChange::Running));
        cx.run_until_parked();
        self.result(file, cx)
    }

    fn result(&self, file: &File, cx: &TestAppContext) -> Option<PasswordChange> {
        self.state
            .read_with(cx, |state, _| state.password_change(&file.path))
    }

    fn start_edit(&self, file: &File, username: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state
                .document_for_test()
                .change_entry(&file.entry, |draft| draft.username = username.to_string())
                .expect("the entry is there");
            state.save_async(cx);
        });
    }

    /// The vault opens with `password` as the session sees it.
    fn session_has(&self, file: &File, password: &str, cx: &TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            let session = state.vault_session_id_for(&file.path).expect("unlocked");
            let document = state.document_for_session(&file.path, session);
            document.expect("unlocked").is_opened_by(password)
        })
    }

    /// Nothing is unsaved and nothing on its way.
    fn is_settled(&self, cx: &TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            state.unsaved_vaults().is_empty()
                && !state.has_unpersisted_save_work()
                && state.failed_saves.is_empty()
                && state.key_changes.is_empty()
        }) && quit_waits_for().is_none()
    }

    /// Lets the write of the vault begin, and not end.
    fn until_it_writes(&self, file: &File, cx: &mut TestAppContext) {
        assert!(self.state.read_with(cx, |state, _| {
            state.saves_in_flight.contains_key(&file.path)
        }));
    }

    fn lock(&self, cx: &mut TestAppContext) -> bool {
        self.state.update(cx, |state, cx| state.lock_vault(cx))
    }
}

impl File {
    fn opened_with(&self, password: &str) -> Option<VaultDocument> {
        KeePassRepository::open_with_password(&self.path, password).ok()
    }

    fn username(&self, password: &str) -> Option<String> {
        let document = self.opened_with(password)?;
        let entry = document.open_entry(&self.entry).expect("the entry");
        Some(entry.fields().username.clone())
    }

    /// When the entry was changed last, as the file has it.
    fn changed_at(&self, password: &str) -> chrono::NaiveDateTime {
        let document = self.opened_with(password).expect("the password fits");
        let mut entries = document.database().iter_all_entries();
        let entry = entries.find(|entry| entry.id().to_string() == self.entry);
        let times = &entry.expect("it is there").times;
        times.last_modification.expect("it has a time")
    }

    fn away(&self) -> PathBuf {
        self.path.with_extension("away")
    }

    /// The name leads to itself, so every write fails and a later one may not.
    fn break_it(&self) {
        fs::rename(&self.path, self.away()).expect("the file moves");
        std::os::unix::fs::symlink(&self.path, &self.path).expect("a name that leads to itself");
    }

    fn mend(&self) {
        let _ = fs::remove_file(&self.path);
        fs::rename(self.away(), &self.path).expect("the file comes back");
    }
}

fn leftovers(folder: &Path) -> Vec<String> {
    fs::read_dir(folder)
        .expect("the folder")
        .map(|file| {
            file.expect("a file")
                .file_name()
                .into_string()
                .expect("a name")
        })
        .filter(|name| name.ends_with(".tmp"))
        .collect()
}

#[gpui::test]
fn the_new_password_opens_the_vault_and_the_old_one_does_not(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let done = app.change(&file, cx);
    let touch_id = TouchIdAfterwards::NotUsed;
    assert_eq!(done, Some(PasswordChange::Done { touch_id }));
    assert!(file.opened_with(OLD).is_none());
    assert_eq!(file.username(NEW).as_deref(), Some("before"));
    assert!(app.session_has(&file, NEW, cx) && app.is_settled(cx));
    assert_eq!(app.keychain.enroll_calls(), [], "nobody asked for Touch ID");

    // What comes after it is saved with the new one, and it can be changed
    // again.
    app.start_edit(&file, "after", cx);
    cx.run_until_parked();
    assert_eq!(file.username(NEW).as_deref(), Some("after"));
    app.start(&file, NEW, OLD, cx).expect("back again");
    cx.run_until_parked();
    assert_eq!(file.username(OLD).as_deref(), Some("after"));

    app.state.update(cx, |state, cx| {
        state.dismiss_password_change(&file.path, cx)
    });
    assert_eq!(app.result(&file, cx), None);
}

#[gpui::test]
fn a_change_that_is_refused_begins_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let before = fs::read(&file.path).expect("the file");
    for (current, new, refused) in [
        ("wrong", NEW, PasswordRefused::WrongPassword),
        ("", NEW, PasswordRefused::WrongPassword),
        // The current one is looked at first: the others say something about
        // it.
        ("wrong", OLD, PasswordRefused::WrongPassword),
        ("wrong", "easy", PasswordRefused::WrongPassword),
        (OLD, "", PasswordRefused::Empty),
        (OLD, OLD, PasswordRefused::TheSame),
        (
            OLD,
            "easy",
            PasswordRefused::TooEasy("a program would find it"),
        ),
        // The name of the person, and that of the vault.
        (
            OLD,
            "Anna",
            PasswordRefused::TooEasy("whoever knows them would try it"),
        ),
        (
            OLD,
            "personal",
            PasswordRefused::TooEasy("whoever knows them would try it"),
        ),
    ] {
        assert_eq!(app.start(&file, current, new, cx), Err(refused));
        assert_eq!(app.result(&file, cx), None);
        assert!(app.is_settled(cx));
    }
    app.start(&file, OLD, NEW, cx).expect("it begins");
    let second = app.start(&file, OLD, "third", cx);
    assert_eq!(second, Err(PasswordRefused::Running));
    // One that is on its way is not dismissed.
    app.state.update(cx, |state, cx| {
        state.dismiss_password_change(&file.path, cx)
    });
    assert_eq!(app.result(&file, cx), Some(PasswordChange::Running));
    cx.run_until_parked();
    assert!(file.opened_with(NEW).is_some());
    assert_ne!(fs::read(&file.path).expect("the file"), before);

    let _ = app.lock(cx);
    let locked = app.start(&file, NEW, OLD, cx);
    assert_eq!(locked, Err(PasswordRefused::Locked));
}

/// Nothing was unsaved before, and nothing is after: no warning, no retry and
/// nothing that holds up a lock.
#[gpui::test]
fn a_change_that_fails_leaves_everything_with_the_old_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    file.break_it();
    let failed = app.change(&file, cx);
    assert_eq!(failed, Some(PasswordChange::Failed(SaveTrouble::Other)));
    file.mend();
    assert!(app.is_settled(cx));
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.save_status(), &SaveStatus::Idle);
        assert_eq!(state.save_trouble(), None);
    });
    assert_eq!(app.in_the_keychain(&file, cx).as_deref(), Some(OLD));
    assert!(app.session_has(&file, OLD, cx));
    app.start_edit(&file, "after", cx);
    cx.run_until_parked();
    assert_eq!(file.username(OLD).as_deref(), Some("after"));
    assert_eq!(leftovers(app.folder.path()), Vec::<String>::new());
    assert!(app.lock(cx), "nothing to wait for");
}

/// The disk is full, a change waits for the next try, and then the password
/// is changed as well. The change is not tried again, the edit is.
#[gpui::test]
fn an_edit_that_waits_for_its_save_goes_on_with_the_old_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    file.break_it();
    app.start_edit(&file, "after", cx);
    cx.run_until_parked();
    let failed = app.change(&file, cx);
    assert_eq!(failed, Some(PasswordChange::Failed(SaveTrouble::Other)));
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.unsaved_vaults().len(), 1, "the edit still waits");
        assert!(matches!(state.save_status(), SaveStatus::Failed(_)));
    });
    file.mend();
    app.state
        .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
    cx.run_until_parked();
    assert_eq!(file.username(OLD).as_deref(), Some("after"));
    assert!(app.is_settled(cx));

    // Once the file is back, the change takes a waiting edit along.
    file.break_it();
    app.start_edit(&file, "later", cx);
    cx.run_until_parked();
    file.mend();
    app.change(&file, cx);
    assert_eq!(file.username(NEW).as_deref(), Some("later"));
    assert!(app.is_settled(cx));
}

#[gpui::test]
fn a_file_another_program_changed_keeps_its_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let theirs = b"another program wrote this".to_vec();
    fs::write(&file.path, &theirs).expect("the other program");
    let failed = app.change(&file, cx);
    let trouble = SaveTrouble::NoVault;
    assert_eq!(failed, Some(PasswordChange::Failed(trouble)));
    assert_eq!(fs::read(&file.path).expect("the file"), theirs);
    assert!(app.is_settled(cx) && app.session_has(&file, OLD, cx));
}

/// The change waits for the save before it and takes along what comes after.
#[gpui::test]
fn edits_around_the_change_are_all_in_the_file(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.start_edit(&file, "first", cx);
    app.until_it_writes(&file, cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    app.start_edit(&file, "second", cx);
    cx.run_until_parked();
    assert_eq!(file.username(NEW).as_deref(), Some("second"));

    app.start(&file, NEW, OLD, cx).expect("it begins");
    app.until_it_writes(&file, cx);
    app.start_edit(&file, "third", cx);
    cx.run_until_parked();
    assert_eq!(file.username(OLD).as_deref(), Some("third"));
    assert!(app.is_settled(cx) && app.session_has(&file, OLD, cx));
}

/// The save before the change went through, so only the change is lost, and
/// nobody is told that an edit is not saved.
#[gpui::test]
fn a_change_behind_a_save_that_worked_fails_alone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.start_edit(&file, "first", cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    // Until the save of the edit is done and the change is being written.
    while app.state.read_with(cx, |state, _| {
        state.saves_in_flight[&file.path].pending_session.is_some()
    }) {
        assert!(cx.executor().tick(), "the change did not follow");
    }
    file.break_it();
    cx.run_until_parked();
    file.mend();
    let failed = PasswordChange::Failed(SaveTrouble::Other);
    assert_eq!(app.result(&file, cx), Some(failed));
    assert_eq!(file.username(OLD).as_deref(), Some("first"));
    assert!(app.is_settled(cx));
}

#[gpui::test]
fn touch_id_goes_on_with_the_new_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let other = app.open("other.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.use_touch_id(&other, OLD, cx);
    // The one behind the other: its page can be open all the same.
    let done = app.change(&file, cx);
    let touch_id = TouchIdAfterwards::GoesOn;
    assert_eq!(done, Some(PasswordChange::Done { touch_id }));
    assert_eq!(app.in_the_keychain(&file, cx).as_deref(), Some(NEW));
    assert_eq!(app.in_the_keychain(&other, cx).as_deref(), Some(OLD));
    assert_eq!(app.keychain.entry_count(), 2, "and nothing is left behind");
    assert!(file.opened_with(NEW).is_some() && other.opened_with(OLD).is_some());
}

/// A password that opens nothing any more must not stay in the keychain.
#[gpui::test]
fn touch_id_that_cannot_be_renewed_is_off(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.keychain.fail_next_enroll(BiometricError::AuthFailed);
    let done = app.change(&file, cx);
    let touch_id = TouchIdAfterwards::TurnedOff;
    assert_eq!(done, Some(PasswordChange::Done { touch_id }));
    assert_eq!(app.in_the_keychain(&file, cx), None);
    assert_eq!(app.keychain.entry_count(), 0);

    // And if not even that works, it says so and can be tried again.
    app.use_touch_id(&file, NEW, cx);
    app.keychain.fail_next_enroll(BiometricError::AuthFailed);
    app.keychain.fail_next_forget(BiometricError::AuthFailed);
    app.start(&file, NEW, OLD, cx).expect("it begins");
    cx.run_until_parked();
    let touch_id = TouchIdAfterwards::KeepsTheOld;
    assert_eq!(
        app.result(&file, cx),
        Some(PasswordChange::Done { touch_id })
    );
    assert_eq!(app.in_the_keychain(&file, cx).as_deref(), Some(NEW));

    // That stays known, also once the page is read and the vault unlocked
    // again, until it is renewed or deleted.
    let outdated = |cx: &TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.touch_id_is_outdated(&file.path))
    };
    assert!(app.lock(cx));
    app.unlock(&file, OLD, cx);
    assert!(outdated(cx));
    app.start(&file, OLD, NEW, cx).expect("it begins");
    cx.run_until_parked();
    let touch_id = TouchIdAfterwards::GoesOn;
    assert_eq!(
        app.result(&file, cx),
        Some(PasswordChange::Done { touch_id })
    );
    assert!(!outdated(cx), "the keychain has the new one");
    app.state.update(cx, |state, cx| {
        state.note_touch_id_is_outdated(&file.path, true);
        assert!(state.forget_biometric(&file.path, cx));
    });
    assert!(!outdated(cx), "there is none");
    assert_eq!(app.keychain.entry_count(), 0);
}

/// An older copy of the file is back in its place, and Touch ID has opened it.
#[gpui::test]
fn a_password_that_opens_the_vault_is_not_outdated(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.state.update(cx, |state, _| {
        state.note_touch_id_is_outdated(&file.path, true);
    });
    for (by_touch_id, outdated) in [(false, true), (true, false)] {
        assert!(app.lock(cx));
        let document = file.opened_with(OLD).expect("the password fits");
        app.state.update(cx, |state, cx| {
            state.begin_open(file.path.clone(), cx);
            if by_touch_id {
                state.biometric_attempt = BiometricAttempt::InFlight {
                    path: file.path.clone(),
                    generation: 0,
                };
            }
            assert!(state.finish_open_attempt(file.path.clone(), Ok(document), cx));
            assert_eq!(state.touch_id_is_outdated(&file.path), outdated);
        });
    }
}

/// Then nobody needs the new password as text any more.
#[gpui::test]
fn turning_touch_id_off_during_the_change_drops_the_new_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (file, other) = (app.open("personal.kdbx", cx), app.open("other.kdbx", cx));
    for file in [&file, &other] {
        app.use_touch_id(file, OLD, cx);
        app.start(file, OLD, NEW, cx).expect("it begins");
    }
    app.state.update(cx, |state, cx| {
        assert!(state.forget_biometric(&file.path, cx));
        for change in state.key_changes.values() {
            assert_eq!(change.password.is_some(), change.target == other.path);
        }
    });
    cx.run_until_parked();
    let touch_id = TouchIdAfterwards::NotUsed;
    let done = PasswordChange::Done { touch_id };
    assert_eq!(app.result(&file, cx), Some(done));
    assert_eq!(app.in_the_keychain(&other, cx).as_deref(), Some(NEW));
    assert_eq!(app.keychain.entry_count(), 1);
}

/// The lock takes the new password as text at once. The file still gets it,
/// and Touch ID is off after that: there is nothing left to put there.
#[gpui::test]
fn a_lock_in_the_middle_ends_the_change_without_the_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    assert!(!app.lock(cx), "the lock waits for the file");
    app.state.read_with(cx, |state, _| {
        let mut changes = state.key_changes.values();
        assert!(changes.all(|change| change.password.is_none()));
    });
    cx.run_until_parked();
    assert!(file.opened_with(NEW).is_some());
    let touch_id = TouchIdAfterwards::TurnedOff;
    let done = PasswordChange::Done { touch_id };
    assert_eq!(app.result(&file, cx), Some(done));
    assert_eq!(app.keychain.entry_count(), 0);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty), "locked");
    });
    assert!(app.is_settled(cx));
    app.unlock(&file, NEW, cx);
    assert_eq!(app.result(&file, cx), Some(done), "nobody has read it");
}

/// Whoever typed the new password knows that it is the one. That the change
/// failed or that Touch ID is off is something they do not know from that.
#[gpui::test]
fn an_unlock_ends_only_what_it_says_itself(cx: &mut TestAppContext) {
    use TouchIdAfterwards::{GoesOn, KeepsTheOld, NotUsed, TurnedOff};
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let done = |touch_id| PasswordChange::Done { touch_id };
    for (change, stays) in [
        (done(NotUsed), false),
        (done(GoesOn), false),
        (done(TurnedOff), true),
        (done(KeepsTheOld), true),
        (PasswordChange::Failed(SaveTrouble::NoRoom), true),
        (PasswordChange::Running, true),
    ] {
        assert!(app.lock(cx));
        app.state.update(cx, |state, _| {
            state.password_changes.insert(file.path.clone(), change);
        });
        app.unlock(&file, OLD, cx);
        assert_eq!(app.result(&file, cx), stays.then_some(change), "{change:?}");
    }
}

#[gpui::test]
fn a_change_that_fails_behind_the_lock_ends_the_lock(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    file.break_it();
    assert!(!app.lock(cx));
    cx.run_until_parked();
    file.mend();
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty), "locked");
    });
    assert!(app.is_settled(cx));
    let failed = PasswordChange::Failed(SaveTrouble::Other);
    assert_eq!(app.result(&file, cx), Some(failed), "and it can be told");
    assert_eq!(app.in_the_keychain(&file, cx).as_deref(), Some(OLD));
    assert!(file.opened_with(OLD).is_some());
}

/// "Discard changes and lock" gives up the new password too, and the file
/// never gets it.
#[gpui::test]
fn discarding_what_is_unsaved_discards_the_new_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    assert!(!app.lock(cx));
    app.state.update(cx, |state, _| {
        state.deferred_lock_since =
            std::time::Instant::now().checked_sub(DEFERRED_LOCK_STUCK_AFTER);
        assert!(state.discard_deferred_saves_and_lock_now());
    });
    cx.run_until_parked();
    assert!(file.opened_with(OLD).is_some());
    assert_eq!(app.in_the_keychain(&file, cx).as_deref(), Some(OLD));
    let failed = PasswordChange::Failed(SaveTrouble::Other);
    assert_eq!(app.result(&file, cx), Some(failed));
    assert!(app.is_settled(cx));
}

/// The file has the new password already, and the app has not heard of it yet.
/// "Discard" comes too late then, and nobody is told that the old one still
/// opens it.
#[gpui::test]
fn a_new_password_that_is_in_the_file_is_not_discarded(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    assert!(!app.lock(cx));
    while file.opened_with(NEW).is_none() {
        assert!(cx.executor().tick(), "it was not written");
    }
    app.state.update(cx, |state, _| {
        state.deferred_lock_since =
            std::time::Instant::now().checked_sub(DEFERRED_LOCK_STUCK_AFTER);
        assert!(state.deferred_discard_is_offered());
        assert!(!state.discard_deferred_saves_and_lock_now());
    });
    assert_eq!(app.result(&file, cx), Some(PasswordChange::Running));
    cx.run_until_parked();
    let touch_id = TouchIdAfterwards::TurnedOff;
    assert_eq!(
        app.result(&file, cx),
        Some(PasswordChange::Done { touch_id })
    );
    assert_eq!(app.keychain.entry_count(), 0, "the old one is out");
    assert!(app.is_settled(cx));
}

/// The file has the new password, and only macOS's word is missing. The save
/// that asks again must not write it once more, and not with the old one.
#[gpui::test]
fn a_new_password_that_waits_for_macos_is_the_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    let session = app.state.read_with(cx, |state, _| {
        state.vault_session_id_for(&file.path).expect("unlocked")
    });
    // Everything a save does up to the word that is missing.
    app.state.update(cx, |state, cx| {
        let document = state.document_for_session(&file.path, session).expect("it");
        let new = document.new_key(NEW);
        let written = Some(document.generation());
        let payload = document.save_payload().with_key(&new);
        payload.save_to(&file.path).expect("it is in the file");
        state.start_key_change(&file.path, session, new, NEW.to_string().into());
        state.mark_vault_session_unpersisted(session);
        let written = state.the_file_has_the_new_key(session, written, cx);
        state.save_unconfirmed(&file.path, session, written, true, "disk".into(), cx);
        assert!(state.only_confirmation_is_missing(&file.path, session));
    });
    assert!(app.session_has(&file, NEW, cx));
    let written = fs::read(&file.path).expect("the file");
    app.state
        .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
    cx.run_until_parked();
    assert_eq!(fs::read(&file.path).expect("the file"), written);
    assert!(app.is_settled(cx));
}

/// The other way round: the file has everything but macOS's word when somebody
/// changes the password. Asking for that word alone would call the change done
/// while the file still has the old one.
#[gpui::test]
fn a_new_password_is_written_although_only_a_word_was_missing(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.state.update(cx, |state, cx| {
        let session = state.vault_session_id_for(&file.path).expect("unlocked");
        let written = state.document_generation_for_session(&file.path, session);
        state.mark_vault_session_unpersisted(session);
        state.save_unconfirmed(&file.path, session, written, true, "disk".into(), cx);
        assert!(state.only_confirmation_is_missing(&file.path, session));
    });
    let touch_id = TouchIdAfterwards::NotUsed;
    assert_eq!(
        app.change(&file, cx),
        Some(PasswordChange::Done { touch_id })
    );
    assert!(file.opened_with(NEW).is_some());
    assert!(file.opened_with(OLD).is_none());
    assert!(app.is_settled(cx));
}

/// Neither password is in anything that could be printed.
#[gpui::test]
fn a_change_on_its_way_prints_no_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("personal.kdbx", cx);
    app.use_touch_id(&file, OLD, cx);
    app.start(&file, OLD, NEW, cx).expect("it begins");
    app.state.read_with(cx, |state, _| {
        let change = state.key_changes.values().next().expect("on its way");
        assert!(change.password.is_some());
        let said = format!("{change:?} {:?}", state.password_changes);
        assert!(!said.contains("SENTINEL-NEW") && !said.contains("SENTINEL-OLD"));
    });
}

mod cloud;
mod random;
mod random_cloud;
