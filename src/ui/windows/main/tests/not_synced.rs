//! A press on the line of the sync does what helps. Another try helps only where it
//! can end differently.

use super::*;
use crate::app::{SaveStatus, SyncFailure, SyncStatus};
use crate::ui::windows::settings::{self, Place};

#[gpui::test]
fn a_press_leads_to_why_it_is_not_synced(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let work = path("Work");
    for (why, tries_again) in [
        (SyncFailure::Other, true),
        (SyncFailure::Offline, true),
        (SyncFailure::Paused, false),
        (SyncFailure::FileGone, false),
        (SyncFailure::NoAccess, false),
        (SyncFailure::MayNotChange, false),
        (SyncFailure::NoRoom, false),
        (SyncFailure::CopyUnreadable, false),
        (SyncFailure::CannotMerge, false),
    ] {
        app.state.update(cx, |state, cx| {
            state.set_status_for_test(SaveStatus::Idle, SyncStatus::Failed(why.into()));
            cx.notify();
        });
        app.wait(cx, Duration::from_millis(400));
        assert!(!settings::tests::is_open(cx), "{why:?}");
        app.click_on(cx, "fp-sync-line");
        assert_eq!(settings::tests::is_open(cx), !tries_again, "{why:?}");
        if !tries_again {
            assert_eq!(settings::tests::place(cx), Place::Vault(work.clone()));
            assert!(cx.update(settings::close_in_front));
            cx.run_until_parked();
        }
    }
}
