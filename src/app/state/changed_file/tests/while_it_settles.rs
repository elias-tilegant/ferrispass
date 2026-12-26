//! A save has met two versions of the same thing, and by now nothing is left
//! to choose. The next save puts both together. Until it has ended the vault
//! is not saved, and there is nothing to say about the two versions any more.

use std::cell::RefCell;

use super::in_the_window::window;
use super::*;
use crate::app::{FileState, OpenVaultId};

/// What the state says at one moment, and what a lock and quitting go by.
#[derive(Clone, Debug, PartialEq)]
struct Moment {
    failed: Option<SaveTrouble>,
    is_asked: bool,
    said: Option<SaveTrouble>,
    file: Option<FileState>,
    is_settled: bool,
}

impl Moment {
    fn of(state: &AppState, vault: OpenVaultId) -> Self {
        Self {
            failed: state.trouble_of(vault.0),
            is_asked: state.differences(vault).is_some(),
            said: state.trouble_to_say(vault.0),
            file: state.file_state(vault),
            is_settled: state.saves_the_answers(vault),
        }
    }
}

type Moments = Rc<RefCell<Vec<Moment>>>;

impl Bench {
    /// Every change of the state from now on, until the second one goes.
    fn watch(&self, vault: OpenVaultId, cx: &mut TestAppContext) -> (Moments, gpui::Subscription) {
        let seen = Moments::default();
        let sees = Rc::clone(&seen);
        let watch = cx.update(|cx| {
            cx.observe(&self.state, move |state, cx| {
                sees.borrow_mut().push(Moment::of(state.read(cx), vault));
            })
        });
        (seen, watch)
    }

    fn now(&self, vault: OpenVaultId, cx: &mut TestAppContext) -> Moment {
        self.state
            .read_with(cx, |state, _| Moment::of(state, vault))
    }

    #[cfg(unix)]
    fn can_be_written(&self, can: bool) {
        use std::os::unix::fs::PermissionsExt as _;

        let mode = if can { 0o700 } else { 0o500 };
        fs::set_permissions(self.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    }
}

impl File {
    /// Bank is changed on both sides, and with what comes back the other
    /// program can take its change back.
    fn both_change_it(&self, app: &Bench, cx: &mut TestAppContext) -> Vec<u8> {
        let before = self.read();
        app.change_the_same_thing(self, cx);
        app.save(cx);
        before
    }

    /// The other program has taken its change back and changed something else,
    /// so nobody has to be asked.
    fn is_settled(&self, before: &[u8]) {
        self.write(before);
        self.change(|theirs| rename_user(theirs, self.mail, "theirs", an_hour_ago()));
    }
}

/// "Not saved" and "Choose" would lead nowhere for as long as that save runs,
/// also for a vault that is not in front. If it fails, its reason is said, and
/// a lock goes by the first one until then.
#[cfg(unix)]
#[gpui::test]
fn nothing_is_said_about_two_versions_once_they_are_settled(cx: &mut TestAppContext) {
    for in_front in [true, false] {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let app = window(cx);
        let file = app.open("work.kdbx", cx);
        let vault = app.vault(cx);
        let before = file.both_change_it(&app, cx);
        let asks = Moment {
            failed: Some(SaveTrouble::BothChanged),
            is_asked: true,
            said: Some(SaveTrouble::BothChanged),
            file: Some(FileState::Failed(SaveTrouble::BothChanged)),
            is_settled: false,
        };
        assert_eq!(app.now(vault, cx), asks);
        if !in_front {
            app.state.update(cx, |state, _| state.park_for_test());
            app.open("other.kdbx", cx);
            assert_eq!(app.now(vault, cx), asks);
        }

        file.is_settled(&before);
        app.can_be_written(false);
        let (seen, watch) = app.watch(vault, cx);
        app.save(cx);
        let settles = Moment {
            is_asked: false,
            said: None,
            file: Some(FileState::Writing),
            is_settled: true,
            ..asks.clone()
        };
        let (on_the_way, others): (Vec<_>, Vec<_>) = seen.take().into_iter().partition(|moment| {
            moment.failed == Some(SaveTrouble::BothChanged) && !moment.is_asked
        });
        assert!(!on_the_way.is_empty(), "{in_front}");
        for moment in on_the_way {
            assert_eq!(moment, settles, "{in_front}");
        }
        for moment in others {
            assert_eq!(moment.said, moment.failed, "{in_front}");
            assert!(!moment.is_settled, "{in_front}");
        }
        let ends = app.now(vault, cx);
        assert_ne!(ends.failed, asks.failed);
        assert!(ends.failed.is_some() && ends.said == ends.failed);
        assert_eq!(ends.file, ends.failed.map(FileState::Failed));
        assert!(!ends.is_settled);
        drop(watch);

        app.can_be_written(true);
        app.save(cx);
        assert_eq!(app.now(vault, cx).file, Some(FileState::Written));
        assert_eq!(app.now(vault, cx).failed, None);
        assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
    }
}

/// The window before has no page. It asks once its save has ended, and says so
/// for as long as it did.
#[gpui::test]
fn without_a_page_it_is_said_until_the_save_has_ended(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    let before = file.both_change_it(&app, cx);
    assert!(app.asks(cx));
    app.state.update(cx, |state, cx| {
        let _ = state.close_overlay(cx);
    });
    file.is_settled(&before);
    let (seen, _watch) = app.watch(vault, cx);
    app.save(cx);
    app.is_saved(&file, cx);
    let seen = seen.take();
    let both_changed = |moment: &&Moment| moment.failed == Some(SaveTrouble::BothChanged);
    assert!(seen.iter().any(|moment| both_changed(&moment)));
    for moment in seen.iter().filter(both_changed) {
        assert_eq!(moment.said, moment.failed);
        assert_eq!(moment.file, moment.failed.map(FileState::Failed));
        assert!(!moment.is_settled);
    }
}

/// A lock comes while the save runs that somebody has asked for. Its screen
/// says that it saves, and what can be done about the vault stays: it is not
/// saved. Once the save has met the two versions again, the screen says that.
#[gpui::test]
fn a_lock_says_it_once_its_save_has_ended(cx: &mut TestAppContext) {
    let app = window(cx);
    let file = app.open("work.kdbx", cx);
    file.both_change_it(&app, cx);
    let both_changed = Some(SaveTrouble::BothChanged);
    let waits = |says: Option<SaveTrouble>, cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::LockedPendingSave));
            assert_eq!(state.save_trouble_to_say(), says);
            assert_eq!(state.save_trouble(), both_changed);
            assert!(state.has_to_be_unlocked_to_save());
            assert!(state.can_discard_deferred_saves());
            assert!(!state.deferred_save_is_stuck());
            assert_eq!(state.stalled_vaults().len(), 1);
        });
    };
    app.start_edit(file.mail, "since then", cx);
    cx.update(|cx| lock_all(LockReason::Key, cx));
    waits(None, cx);
    cx.run_until_parked();
    waits(both_changed, cx);
}
