use std::cell::Cell;
use std::fs;
use std::future::poll_fn;
use std::slice::from_ref;
use std::task::Poll;
use std::time::SystemTime;

use gpui::{Entity, TestAppContext};
use tempfile::TempDir;

use super::*;

thread_local! {
    static THE_DISK_HANGS: Cell<bool> = const { Cell::new(false) };
}

/// Never comes back while the disk hangs, like a share whose server is gone.
pub(super) async fn the_disk_answers() {
    let hangs = || THE_DISK_HANGS.get();
    poll_fn(|_| {
        if hangs() {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
}

struct Bench {
    state: Entity<AppState>,
    folder: TempDir,
}

fn bench(cx: &mut TestAppContext) -> Bench {
    THE_DISK_HANGS.set(false);
    let state = cx.new(|_| AppState::default());
    let folder = tempfile::tempdir().expect("a folder");
    Bench { state, folder }
}

impl Bench {
    fn place(&self, file: &str) -> PathBuf {
        self.folder.path().join(file)
    }

    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        it: impl FnOnce(&mut AppState, &mut Context<AppState>) -> R,
    ) -> R {
        self.state.update(cx, it)
    }

    /// The copies the lock screen may name.
    fn named(&self, cx: &mut TestAppContext) -> Vec<PathBuf> {
        self.state
            .read_with(cx, |state, _| state.copies_behind_the_lock())
    }

    /// One vault waits behind the lock, and its copy is there.
    fn waits(&self, cx: &mut TestAppContext) -> PathBuf {
        let place = self.place("Kopie.kdbx");
        self.update(cx, |state, cx| {
            unsaved(state, "Haushalt", cx);
            copy(state, &place, cx);
            state.quarantine_sessions_for_deferred_lock();
        });
        wait(cx, AGAIN);
        assert_eq!(self.named(cx), from_ref(&place));
        place
    }
}

fn wait(cx: &mut TestAppContext, time: Duration) {
    cx.run_until_parked();
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

/// A vault that is not saved, and changes with `change`.
fn unsaved(state: &mut AppState, name: &str, cx: &mut Context<AppState>) -> VaultSessionId {
    let path = PathBuf::from(format!("/nonexistent/ferrispass-copies/{name}.kdbx"));
    let document = VaultDocument::new(
        Database::new(),
        VaultSnapshot::new(crate::domain::VaultGroup::default()),
        "pw".to_string(),
        None,
    );
    state.open_for_test(path.clone(), document);
    let session = state.active_vault_session_id.expect("the vault is open");
    state.mark_vault_session_unpersisted(session);
    state.save_failed(&path, session, SaveTrouble::ChangedElsewhere, false, cx);
    session
}

fn change(state: &mut AppState) {
    let vault = state.document_for_test();
    let root = vault.database().root().id().to_string();
    vault.create_group(&root, "Neu").expect("a folder");
}

fn is_written(place: &Path) -> Option<Written> {
    fs::write(place, "a copy").expect("written");
    Written::now_at(place)
}

fn copy(state: &mut AppState, place: &Path, cx: &mut Context<AppState>) {
    let of = state.copy_of_the_open_vault().expect("a copy").of;
    state.copy_is_saved(of, place.to_path_buf(), is_written(place), cx);
}

/// It counts for what was in the vault at the press and no longer than the
/// next change. The vault is as little saved as before.
#[gpui::test]
fn a_copy_has_what_was_there_and_saves_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.update(cx, |state, cx| {
        let session = unsaved(state, "Haushalt", cx);
        assert_eq!(state.saved_copy(), None);
        let place = app.place("Kopie.kdbx");
        copy(state, &place, cx);
        let saved = state.saved_copy().expect("it is known");
        assert!(saved.is_current && saved.place == place);
        assert_eq!(state.save_trouble(), Some(SaveTrouble::ChangedElsewhere));
        assert_eq!(state.unsaved_vaults().len(), 1);
        // One more try that fails changes nothing about it.
        let path = state.path_for_vault_session(session).expect("a path");
        state.save_failed(&path, session, SaveTrouble::ChangedElsewhere, false, cx);
        assert!(state.saved_copy().is_some_and(|copy| copy.is_current));
        change(state);
        assert!(state.saved_copy().is_some_and(|copy| !copy.is_current));
        copy(state, &app.place("Kopie 2.kdbx"), cx);
        assert!(state.saved_copy().is_some_and(|copy| copy.is_current));
        // Saved, and nobody needs a copy or hears of one.
        state.mark_vault_session_persisted(session);
        state.save_worked(session);
        assert_eq!(state.saved_copy(), None);
    });
}

/// A vault that is saved gets no copy: that would be one more file with all
/// of the passwords.
#[gpui::test]
fn there_is_no_copy_of_a_saved_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.update(cx, |state, cx| {
        assert!(state.copy_of_the_open_vault().is_none(), "no vault");
        let session = unsaved(state, "Haushalt", cx);
        let of = state.copy_of_the_open_vault().expect("a copy").of;
        state.mark_vault_session_persisted(session);
        state.save_status = SaveStatus::Saved;
        assert!(state.copy_of_the_open_vault().is_none());
        // A save got through while the copy was written.
        let place = app.place("Kopie.kdbx");
        state.copy_is_saved(of, place.clone(), is_written(&place), cx);
        assert_eq!(state.saved_copy(), None);
    });
}

/// The question before the changes are given up may only name copies if no
/// vault that waits loses anything.
#[gpui::test]
fn behind_the_lock_only_copies_of_everything_count(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.update(cx, |state, cx| {
        unsaved(state, "Haushalt", cx);
        let first = app.place("Haushalt Kopie.kdbx");
        copy(state, &first, cx);
        state.park_for_test();
        let session = unsaved(state, "Verein", cx);
        assert!(state.copies_behind_the_lock().is_empty(), "no lock waits");
        state.quarantine_sessions_for_deferred_lock();
        assert_eq!(state.vaults_behind_the_lock().len(), 2);
        assert!(state.copies_behind_the_lock().is_empty(), "one has none");
        let generation = state.generation_of(session).expect("it waits");
        let of = CopyOf {
            session,
            generation,
        };
        let place = app.place("Verein Kopie.kdbx");
        state.copy_is_saved(of, place.clone(), is_written(&place), cx);
        assert_eq!(state.copies_behind_the_lock(), [first, place]);
    });
}

/// Somebody deletes the copy, puts something else in its place or writes into
/// it, and the changes in memory are the only ones there are. Back in its place,
/// it counts again.
#[gpui::test]
fn a_copy_that_is_gone_is_not_named(cx: &mut TestAppContext) {
    let app = bench(cx);
    let place = app.waits(cx);
    let away = app.place("woanders.kdbx");
    let goes = |place: &Path| fs::rename(place, &away).expect("moved");
    let another_size = |place: &Path| fs::write(place, "another copy").expect("written");
    let another_time = |place: &Path| {
        fs::write(place, "a copy").expect("written");
        let file = fs::File::options()
            .write(true)
            .open(place)
            .expect("it is there");
        let before = SystemTime::now() - Duration::from_secs(3600);
        file.set_modified(before).expect("set");
    };
    let a_folder = |place: &Path| fs::create_dir(place).expect("a folder");
    let instead: [&dyn Fn(&Path); 4] = [&|_| (), &another_size, &another_time, &a_folder];
    for (at, instead) in instead.into_iter().enumerate() {
        goes(&place);
        instead(&place);
        wait(cx, AGAIN);
        assert!(app.named(cx).is_empty(), "{at}");
        let _ = fs::remove_file(&place).or_else(|_| fs::remove_dir(&place));
        fs::rename(&away, &place).expect("back");
        wait(cx, AGAIN);
        assert_eq!(app.named(cx), from_ref(&place), "{at}");
    }
}

/// The open vault says the same of its copy.
#[gpui::test]
fn the_sheet_does_not_send_anybody_to_a_copy_that_is_gone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let place = app.place("Kopie.kdbx");
    app.update(cx, |state, cx| {
        unsaved(state, "Haushalt", cx);
        copy(state, &place, cx);
    });
    let is_known = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.saved_copy().is_some())
    };
    wait(cx, AGAIN);
    assert!(is_known(cx));
    fs::remove_file(&place).expect("it goes");
    wait(cx, AGAIN);
    assert!(!is_known(cx));
}

/// What was seen a moment ago is not enough for the question. It speaks as if
/// there were no copy until the disk has answered it.
#[gpui::test]
fn the_question_has_a_look_of_its_own(cx: &mut TestAppContext) {
    let app = bench(cx);
    let place = app.waits(cx);
    app.update(cx, |state, cx| {
        state.arm_discard_deferred(true, cx);
        assert!(
            state.copies_behind_the_lock().is_empty(),
            "nobody has looked"
        );
    });
    cx.run_until_parked();
    assert_eq!(app.named(cx), from_ref(&place));

    app.update(cx, |state, cx| state.arm_discard_deferred(false, cx));
    fs::remove_file(&place).expect("it goes");
    app.update(cx, |state, cx| state.arm_discard_deferred(true, cx));
    cx.run_until_parked();
    assert!(app.named(cx).is_empty());
}

/// A share that is gone answers nobody. What it said last does not count, and
/// the question waits for it no longer than for anything else.
#[gpui::test]
fn a_disk_that_does_not_answer_has_no_copy(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.waits(cx);
    THE_DISK_HANGS.set(true);
    wait(cx, AGAIN);
    wait(cx, PATIENCE);
    assert!(app.named(cx).is_empty());
    app.update(cx, |state, cx| state.arm_discard_deferred(true, cx));
    wait(cx, Duration::from_secs(60));
    assert!(app.named(cx).is_empty());
}
