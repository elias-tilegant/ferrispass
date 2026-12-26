//! The service without a window, over real files in a folder of the test. Time
//! is the test's own.

use std::fs;
use std::path::PathBuf;

use gpui::TestAppContext;
use keepass::DatabaseKey;
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{Database, fields};
use tempfile::TempDir;

use super::*;
use crate::app::actions;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::state::stalled_save_vaults;
use crate::app::{SaveStatus, VaultStatus, share_state_for_test};
use crate::keepass::{KeePassRepository, VaultDocument};
use crate::ui::windows::panel::tests::run_in_own_home;

const MOMENT: Duration = Duration::from_millis(1);

/// A vault file with one entry, whose username the tests change.
struct File {
    path: PathBuf,
    entry: String,
}

struct Bench {
    state: Entity<AppState>,
    session: FakeSessionLock,
    folder: TempDir,
}

/// The app without a window and without a vault.
fn bench(cx: &mut TestAppContext) -> Bench {
    let state = cx.new(|_| AppState::default());
    let session = cx.update(|cx| {
        let session = FakeSessionLock::install(cx);
        share_state_for_test(cx, state.clone());
        session
    });
    cx.run_until_parked();
    Bench {
        state,
        session,
        folder: tempfile::tempdir().expect("a folder for the vaults"),
    }
}

impl Bench {
    /// A new vault file, unlocked and in front.
    fn open(&self, name: &str, cx: &mut TestAppContext) -> File {
        let file = self.new_file(name);
        let path = file.path.clone();
        let document = file.unlocked();
        self.state.update(cx, |state, cx| {
            state.open_for_test(path, document);
            cx.notify();
        });
        cx.run_until_parked();
        file
    }

    fn new_file(&self, name: &str) -> File {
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
            .save(&mut bytes, DatabaseKey::new().with_password("pw"))
            .expect("the vault's bytes");
        let path = self.folder.path().join(name);
        fs::write(&path, bytes).expect("the vault file");
        File { path, entry }
    }

    /// An edit in the vault in front, with the save that follows it.
    fn edit(&self, file: &File, username: &str, cx: &mut TestAppContext) {
        self.start_edit(file, username, cx);
        cx.run_until_parked();
    }

    /// The same, with the save on its way.
    fn start_edit(&self, file: &File, username: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state
                .document_for_test()
                .change_entry(&file.entry, |draft| draft.username = username.to_string())
                .expect("the entry is there");
            state.save_async(cx);
        });
    }

    /// Another vault's unlock screen, which puts the open one behind it.
    fn put_behind(&self, cx: &mut TestAppContext) {
        let other = self.folder.path().join("other.kdbx");
        self.state
            .update(cx, |state, cx| state.request_password(other, cx));
        cx.run_until_parked();
    }

    fn unsaved(&self, cx: &mut TestAppContext) -> Vec<UnsavedVault> {
        self.state.read_with(cx, |state, _| state.unsaved_vaults())
    }

    /// Failed tries in a row of the one vault that waits.
    fn tries(&self, cx: &mut TestAppContext) -> u32 {
        let unsaved = self.unsaved(cx);
        assert_eq!(unsaved.len(), 1, "one vault waits");
        assert_eq!(waiting(cx), 1, "and it has one timer");
        unsaved[0].tries
    }

    fn trouble(&self, cx: &mut TestAppContext) -> Option<SaveTrouble> {
        self.state.read_with(cx, |state, _| state.save_trouble())
    }
}

fn waiting(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| super::waiting(cx))
}

/// Lets `time` pass and then does what is due.
fn after(time: Duration, cx: &mut TestAppContext) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

impl File {
    fn unlocked(&self) -> VaultDocument {
        KeePassRepository::open_with_password(&self.path, "pw").expect("it opens")
    }

    fn away(&self) -> PathBuf {
        self.path.with_extension("away")
    }

    /// The disk gives an error that says nothing more: the name leads to
    /// itself. Trying again can help there.
    fn break_it(&self) {
        fs::rename(&self.path, self.away()).expect("the file moves");
        std::os::unix::fs::symlink(&self.path, &self.path).expect("a name that leads to itself");
    }

    /// Nothing is there any more, and trying alone doesn't bring it back.
    fn take_away(&self) {
        fs::rename(&self.path, self.away()).expect("the file moves");
    }

    fn mend(&self) {
        let _ = fs::remove_file(&self.path);
        fs::rename(self.away(), &self.path).expect("the file comes back");
    }

    /// Another program changes the file. Returns the bytes it has now.
    fn written_with(&self, password: &str, change: impl FnOnce(&mut Database)) -> Vec<u8> {
        let mut theirs = self.saved();
        change(&mut theirs);
        let mut bytes = Vec::new();
        theirs
            .save(&mut bytes, DatabaseKey::new().with_password(password))
            .expect("the other program's bytes");
        fs::write(&self.path, &bytes).expect("the other program writes");
        bytes
    }

    fn saved(&self) -> Database {
        let mut file = fs::File::open(&self.path).expect("the file");
        Database::open(&mut file, DatabaseKey::new().with_password("pw")).expect("it opens")
    }

    fn saved_username(&self) -> String {
        let document = self.unlocked();
        let entry = document.open_entry(&self.entry).expect("the entry");
        entry.fields().username.clone()
    }
}

#[gpui::test]
fn a_failed_save_is_tried_again_after_five_seconds(cx: &mut TestAppContext) {
    let app = bench(cx);
    assert_eq!(waiting(cx), 0, "nothing to wait for");
    let file = app.open("work.kdbx", cx);
    app.edit(&file, "first", cx);
    assert_eq!(file.saved_username(), "first");
    assert_eq!(waiting(cx), 0, "a save that works leaves no timer");

    file.break_it();
    app.edit(&file, "second", cx);
    assert_eq!(app.tries(cx), 1);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Other));
    file.mend();

    after(FIRST_PAUSE - MOMENT, cx);
    assert_eq!(file.saved_username(), "first", "tried too early");
    after(MOMENT, cx);
    assert_eq!(file.saved_username(), "second");
    assert!(app.unsaved(cx).is_empty());
    assert_eq!(waiting(cx), 0, "the service ends with the save");
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.save_status(), &SaveStatus::Saved);
        assert_eq!(state.save_trouble(), None);
    });
}

#[gpui::test]
fn the_pauses_double_up_to_five_minutes(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    app.edit(&file, "new", cx);
    for (failed, secs) in [5, 10, 20, 40, 80, 160, 300, 300].into_iter().enumerate() {
        let failed = failed as u32 + 1;
        assert_eq!(app.tries(cx), failed);
        after(Duration::from_secs(secs) - MOMENT, cx);
        assert_eq!(app.tries(cx), failed, "tried before {secs} s were over");
        after(MOMENT, cx);
        assert_eq!(app.tries(cx), failed + 1, "not tried after {secs} s");
    }
}

/// A change of the state that has nothing to do with the save must neither
/// start the pause anew nor add a second timer.
#[gpui::test]
fn other_changes_do_not_put_the_next_try_off(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    app.edit(&file, "new", cx);
    for _ in 0..4 {
        after(Duration::from_secs(1), cx);
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(app.tries(cx), 1);
    }
    after(Duration::from_secs(1), cx);
    assert_eq!(app.tries(cx), 2);
}

/// Where only a person can help, FerrisPass still looks now and then.
#[gpui::test]
fn a_save_that_cannot_work_alone_is_tried_rarely(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.take_away();
    app.edit(&file, "new", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    after(LONGEST_PAUSE - MOMENT, cx);
    assert_eq!(app.tries(cx), 1, "tried although nothing can have changed");
    after(MOMENT, cx);
    assert_eq!(app.tries(cx), 2);
    file.mend();
    after(LONGEST_PAUSE, cx);
    assert_eq!(file.saved_username(), "new");
}

/// Somebody gave the file another password, so the same save never works
/// there. It is not tried by itself, not over and over and not with a wake-up
/// or a lock. Somebody who asks gets a try all the same.
#[gpui::test]
fn a_file_with_another_password_is_never_written_over(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let theirs = file.written_with("another", |_| ());
    app.edit(&file, "mine", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::OtherKey));
    let failed_once = app.unsaved(cx);
    assert_eq!(waiting(cx), 0, "a timer that can't help");
    after(LONGEST_PAUSE * 2, cx);
    cx.update(try_now);
    cx.run_until_parked();
    let trouble_is_the_same = |cx: &mut TestAppContext| {
        let now = app.unsaved(cx);
        assert_eq!(now.len(), 1, "the changes are still waiting");
        now[0].is_the_same_failure(&failed_once[0])
    };
    assert!(trouble_is_the_same(cx), "tried without anybody asking");
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert!(!trouble_is_the_same(cx), "somebody asked");
    assert_eq!(fs::read(&file.path).expect("the file"), theirs);

    let asked = app.unsaved(cx);
    cx.update(|cx| lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    assert!(app.unsaved(cx)[0].is_the_same_failure(&asked[0]));
    app.state.read_with(cx, |state, _| {
        assert!(!state.saving_again_can_help(), "a button that can't help");
        assert!(state.has_to_be_unlocked_to_save());
        assert!(state.can_discard_deferred_saves(), "and no way out");
    });
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert!(!app.unsaved(cx)[0].is_the_same_failure(&asked[0]));
    assert_eq!(fs::read(&file.path).expect("the file"), theirs);
}

/// The reason and the buttons behind the lock stay the same while a try runs.
/// Otherwise the button under the pointer could become another one.
#[gpui::test]
fn the_screen_behind_the_lock_stays_the_same_while_a_try_runs(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    app.edit(&file, "new", cx);
    cx.update(|cx| lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    let screen = |state: &AppState| {
        (
            state.save_trouble(),
            state.saving_again_can_help(),
            state.deferred_discard_is_offered(),
            state.failed_save_behind_the_lock(),
        )
    };
    app.state.update(cx, |state, cx| {
        let before = screen(state);
        let name = Some("work.kdbx".to_string());
        assert_eq!(before, (Some(SaveTrouble::Other), true, true, name));
        state.retry_unpersisted_vault_saves(cx);
        assert_eq!(state.save_status(), &SaveStatus::Saving, "a try is running");
        assert_eq!(screen(state), before);
    });
}

/// The Mac woke up and the user is back in FerrisPass, so nothing is locked.
#[gpui::test]
fn a_wake_up_tries_at_once(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_wake_up_tries_at_once") {
        return;
    }
    let app = bench(cx);
    let file = app.new_file("work.kdbx");
    app.state.update(cx, |state, cx| {
        let document = file.unlocked();
        state.begin_open(file.path.clone(), cx);
        assert!(state.finish_open_attempt(file.path.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    file.take_away();
    app.edit(&file, "new", cx);
    assert_eq!(app.tries(cx), 1);

    file.mend();
    app.session.wake();
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        assert!(state.has_any_unlocked(), "the user is back");
    });
    assert_eq!(file.saved_username(), "new");
    assert_eq!(waiting(cx), 0);
}

/// Somebody presses Save again. It goes for the vault behind the open one as
/// well, and the pauses start small again.
#[gpui::test]
fn asking_for_a_save_tries_every_vault_at_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    let behind = app.open("behind.kdbx", cx);
    behind.break_it();
    app.edit(&behind, "new", cx);
    app.put_behind(cx);
    let front = app.open("front.kdbx", cx);
    front.break_it();
    app.edit(&front, "new", cx);
    for _ in 0..4 {
        after(LONGEST_PAUSE, cx);
    }
    let unsaved = app.unsaved(cx);
    assert_eq!(unsaved.len(), 2);
    assert!(unsaved.iter().all(|vault| vault.tries > 3), "{unsaved:?}");

    front.mend();
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert_eq!(front.saved_username(), "new");
    assert_eq!(app.tries(cx), 1, "the count starts anew");
    behind.mend();
    after(FIRST_PAUSE, cx);
    assert_eq!(behind.saved_username(), "new");
}

#[gpui::test]
fn a_vault_behind_another_one_is_tried_too(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    app.edit(&file, "new", cx);
    app.put_behind(cx);
    after(FIRST_PAUSE, cx);
    assert_eq!(app.tries(cx), 2, "a failure behind another vault is heard");
    file.mend();
    after(FIRST_PAUSE * 2, cx);
    assert_eq!(file.saved_username(), "new");
    assert_eq!(waiting(cx), 0);
}

/// The save starts for a vault in front and fails when it is behind another.
#[gpui::test]
fn a_save_that_fails_behind_another_vault_is_heard(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    let other = app.folder.path().join("other.kdbx");
    app.start_edit(&file, "new", cx);
    app.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert_eq!(app.tries(cx), 1);
}

/// The lock is there at once, and it ends as soon as a try works: the vault
/// leaves memory without anybody coming back to it.
#[gpui::test]
fn a_try_behind_the_lock_ends_the_wait(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    app.edit(&file, "new", cx);
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    app.state.read_with(cx, |state, _| {
        assert!(!state.has_any_unlocked(), "the lock waited for a try");
        assert!(matches!(
            state.vault_status(),
            VaultStatus::LockedPendingSave
        ));
    });
    cx.run_until_parked();
    assert_eq!(app.tries(cx), 1, "the lock tried, and the count began anew");
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Other));

    file.mend();
    after(FIRST_PAUSE, cx);
    assert_eq!(file.saved_username(), "new");
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault_status(), VaultStatus::Empty));
    });
    assert_eq!(waiting(cx), 0);
}

#[gpui::test]
fn nothing_is_tried_after_a_discard(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.break_it();
    app.edit(&file, "given up", cx);
    cx.update(|cx| lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    app.state
        .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
    cx.run_until_parked();
    assert_eq!(waiting(cx), 0);
    file.mend();
    after(LONGEST_PAUSE, cx);
    app.session.wake();
    after(LONGEST_PAUSE, cx);
    assert_eq!(file.saved_username(), "before");
}

/// A try that hangs, as one on a dead network folder does, must not close the
/// ways out that the failed save had opened: giving the changes up, and
/// quitting without them.
#[gpui::test]
fn a_running_try_leaves_the_ways_out_open(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_running_try_leaves_the_ways_out_open") {
        return;
    }
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.start_edit(&file, "new", cx);
    assert_eq!(
        stalled_save_vaults(),
        [""; 0],
        "the first save only has to end"
    );
    cx.run_until_parked();

    file.break_it();
    app.edit(&file, "given up", cx);
    assert_eq!(stalled_save_vaults(), ["work.kdbx"]);
    cx.update(|cx| lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    file.mend();
    // The writer has its bytes and has not been given any time yet.
    app.state.update(cx, |state, cx| {
        state.retry_unpersisted_vault_saves(cx);
        assert!(state.unsaved_vaults().is_empty(), "a try is running");
        assert_eq!(stalled_save_vaults(), ["work.kdbx"]);
        assert!(state.can_discard_deferred_saves());
        state.discard_deferred_saves_and_lock(cx);
        assert!(matches!(state.vault_status(), VaultStatus::Empty));
    });
    cx.run_until_parked();
    assert_eq!(
        file.saved_username(),
        "new",
        "the discarded bytes were written"
    );
}

/// Quitting over a failed save is refused once, with what it costs. A failure
/// after everything had been saved is told anew.
#[gpui::test]
fn quitting_asks_again_after_every_new_failure(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "quitting_asks_again_after_every_new_failure",
    ) {
        return;
    }
    // The main window opens to say why.
    cx.update(gpui_component::init);
    cx.update(actions::init);
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let held_back = |cx: &mut TestAppContext| cx.update(actions::quit_waits_for_a_save);
    assert!(!held_back(cx));
    assert!(cx.windows().is_empty());

    file.break_it();
    app.edit(&file, "new", cx);
    assert!(held_back(cx), "the first one is told");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    let [said, _] = crate::ui::windows::main::tests::window_says(cx);
    assert_eq!(
        said,
        Some(crate::tr!("save.quit_loses", vault = "work.kdbx"))
    );
    file.mend();
    after(FIRST_PAUSE, cx);
    assert_eq!(file.saved_username(), "new");

    file.break_it();
    app.edit(&file, "newer", cx);
    assert!(held_back(cx), "nobody was told about this one");
    // Trying the same once more changes nothing about what is lost.
    after(FIRST_PAUSE, cx);
    assert_eq!(app.tries(cx), 2);
    assert!(!held_back(cx), "told once, asked again");
}

/// The file is written, and only macOS's word about its folder is missing.
/// Asking for that again must not write the file again, which would send it
/// to every other device each time, and must not take the own file for one
/// that somebody else wrote.
#[gpui::test]
fn a_file_that_waits_for_its_confirmation_is_not_written_again(cx: &mut TestAppContext) {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.edit(&file, "first", cx);
    let folder = |mode: u32| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode))
            .expect("the folder's permissions");
    };
    let inode = || fs::metadata(&file.path).expect("the file").ino();
    // Files can be made and renamed in it, and it can't be opened.
    folder(0o300);
    app.edit(&file, "second", cx);
    let written = inode();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Unconfirmed));
    for failed in 1..5 {
        assert_eq!(app.tries(cx), failed);
        after(FIRST_PAUSE * (1 << (failed - 1)), cx);
        assert_eq!(app.trouble(cx), Some(SaveTrouble::Unconfirmed));
        assert_eq!(inode(), written, "written again");
    }
    // A change makes it an ordinary save again.
    app.edit(&file, "third", cx);
    let changed = inode();
    assert_ne!(changed, written);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Unconfirmed));

    folder(0o700);
    after(LONGEST_PAUSE, cx);
    assert_eq!(waiting(cx), 0);
    assert_eq!(inode(), changed);
    assert_eq!(file.saved_username(), "third");

    // Somebody else writes the file before macOS has confirmed ours.
    folder(0o300);
    app.edit(&file, "fourth", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Unconfirmed));
    file.written_with("pw", |database| {
        database.root_mut().add_group().name = "Theirs".to_string();
    });
    folder(0o700);
    after(FIRST_PAUSE, cx);
    assert_eq!(app.trouble(cx), None);
    assert_eq!(file.saved_username(), "fourth");
    assert_eq!(file.saved().root().groups().count(), 1);
}
