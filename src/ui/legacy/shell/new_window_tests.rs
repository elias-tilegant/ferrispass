//! What is left of the old window in the new one.

use std::collections::BTreeSet;

use gpui::TestAppContext;

use super::command_tests::overlays;
use super::lock_tests::{bench, document, lock_over_a_save_that_fails, shell, vault};
use super::*;
use crate::app::VaultStatus;
use crate::ui::screens::drawn;

/// Each has a page of its own that is on its way.
const STILL_THERE: [&str; 3] = ["conflict", "connect", "file_conflict"];

const OLD: [&str; 12] = [
    "about",
    "add_entry",
    "add_group",
    "add_vault",
    "clipboard_pill",
    "conflict",
    "connect",
    "file_conflict",
    "settings",
    "vault",
    "welcome",
    "whats_new",
];

/// What the window can be about.
#[derive(Clone, Copy, Debug)]
enum Shows {
    Nothing,
    NoVaultFile,
    Locked,
    Opening,
    Open,
    LockThatWaits,
}

impl Shows {
    fn is(self, status: &VaultStatus) -> bool {
        match self {
            Self::Nothing => matches!(status, VaultStatus::Empty),
            Self::NoVaultFile => matches!(status, VaultStatus::Error { .. }),
            Self::Locked => matches!(status, VaultStatus::AwaitingPassword { .. }),
            Self::Opening => matches!(status, VaultStatus::Opening { .. }),
            Self::Open => matches!(status, VaultStatus::Open { .. }),
            Self::LockThatWaits => matches!(status, VaultStatus::LockedPendingSave),
        }
    }
}

/// Into the pasteboard of the test.
fn copy_that_is_cleared(cx: &mut App) {
    ClipboardService::handle(cx).update(cx, |service, cx| {
        let clear_after = Some(Duration::from_secs(60));
        service
            .write_secret(Zeroizing::new("hunter2".into()), clear_after, cx)
            .expect("the fake takes every copy")
    });
}

/// The old screens that show in a window, whatever it is about, with every
/// dialog over it, and while a copy waits to be cleared.
fn old_screens(is_new: bool, cx: &mut TestAppContext) -> BTreeSet<&'static str> {
    let app = bench(cx);
    let main = app.open_window(cx);
    let root = app.state.update(cx, |state, _| {
        state.remember_for_test(vault("Work"));
        let vault = state.open_vault().expect("an open vault");
        vault.snapshot().root.id.clone()
    });
    if is_new {
        shell(main, cx, |shell, window, cx| {
            shell.use_new_main_view(window, cx);
        });
    }
    let mut overlays = overlays("entry-Work".into(), root);
    overlays.push(Overlay::News(crate::news::About::Running));
    drawn::take();
    let mut seen = BTreeSet::new();
    let mut look = |cx: &mut TestAppContext, what: String| {
        cx.run_until_parked();
        cx.update(copy_that_is_cleared);
        main.update(cx, |_, window, _| window.refresh()).unwrap();
        cx.run_until_parked();
        let drawn = drawn::take();
        if is_new {
            let old = drawn.iter().filter(|name| !STILL_THERE.contains(name));
            assert_eq!(old.count(), 0, "{what}: {drawn:?}");
        }
        seen.extend(drawn);
    };
    // The lock that waits comes last: nothing leads out of it.
    for about in [
        Shows::Open,
        Shows::Locked,
        Shows::Opening,
        Shows::Nothing,
        Shows::NoVaultFile,
        Shows::LockThatWaits,
    ] {
        for overlay in &overlays {
            // Or it goes back to the lock screen of the vault before.
            shell(main, cx, |shell, _, _| shell.leave_lock_screen());
            app.state.update(cx, |state, cx| {
                if matches!(state.vault_status(), VaultStatus::LockedPendingSave) {
                    return;
                }
                let _ = state.lock_vault(cx);
                state.remove_recent(&vault("Work"), cx);
                match about {
                    Shows::Nothing => {}
                    Shows::NoVaultFile => state.fail_vault_selection(None, "no vault", cx),
                    Shows::Locked => state.request_password(vault("Work"), cx),
                    Shows::Opening => state.begin_open(vault("Work"), cx),
                    Shows::Open | Shows::LockThatWaits => {
                        state.open_for_test(vault("Work"), document());
                    }
                }
                cx.notify();
            });
            let waits = |cx: &TestAppContext| {
                app.state.read_with(cx, |state, _| {
                    matches!(state.vault_status(), VaultStatus::LockedPendingSave)
                })
            };
            if matches!(about, Shows::LockThatWaits) && !waits(cx) {
                lock_over_a_save_that_fails(&app, cx);
            }
            cx.run_until_parked();
            app.state.read_with(cx, |state, _| {
                assert!(about.is(state.vault_status()), "{about:?}")
            });
            app.state
                .update(cx, |state, cx| state.open_overlay(overlay.clone(), cx));
            look(cx, format!("{about:?} under {overlay:?}"));
            app.state.update(cx, |state, cx| {
                state.close_overlay(cx);
            });
            look(cx, format!("{about:?} after {overlay:?}"));
        }
    }
    seen
}

#[gpui::test]
fn the_new_window_draws_nothing_of_the_old_one(cx: &mut TestAppContext) {
    let seen = old_screens(true, cx);
    assert_eq!(seen, BTreeSet::from(STILL_THERE), "or strike it out above");
}

/// Or the test above would look for something that nobody notes.
#[gpui::test]
fn the_old_window_draws_all_of_it(cx: &mut TestAppContext) {
    assert_eq!(old_screens(false, cx), BTreeSet::from(OLD));
}
