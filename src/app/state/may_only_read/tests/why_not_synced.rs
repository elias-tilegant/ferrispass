//! What the row says about a sync that did not work has to be true: who goes on
//! after a pause, and which error it was.

use super::*;

impl Mac {
    /// Another vault comes to the front, and this one stays unlocked behind it.
    fn park(&self, cx: &mut TestAppContext) {
        self.act(cx, |state, _| state.park_active());
    }

    fn pause_is_over(&self, cx: &mut TestAppContext) {
        self.act(cx, |state, _| {
            let wait = state.sync_backoff.get_mut(&self.vault).expect("a wait");
            wait.until = std::time::SystemTime::now();
        });
    }
}

/// "FerrisPass tries again by itself": with the first interval after the pause and
/// not before, in front and behind another vault.
#[gpui::test]
fn a_pause_ends_by_itself(cx: &mut TestAppContext) {
    at_home!("a_pause_ends_by_itself");
    for is_parked in [false, true] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(true);
        onedrive.is_busy.set(true);
        reader.edit("Entry 01", "mine", cx);
        if is_parked {
            reader.park(cx);
        }
        let paused = SyncStage::Failed(SyncFailure::Paused);
        assert_eq!(reader.page(cx).stage, paused, "{is_parked}");
        assert!(reader.page(cx).ahead, "{is_parked}");
        onedrive.is_busy.set(false);
        onedrive.done();
        reader.interval(cx);
        assert_eq!(onedrive.done(), [], "{is_parked}");
        assert_eq!(reader.page(cx).stage, paused, "{is_parked}");
        reader.pause_is_over(cx);
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Uploaded], "{is_parked}");
        assert!(reader.is_up_to_date(cx), "{is_parked}");
        end(reader);
    }
}

/// An error without a name is there for as long as the sync has failed for it. A
/// lock takes it away, and nobody finds it after the next unlock.
#[gpui::test]
fn the_error_itself_goes_with_the_status(cx: &mut TestAppContext) {
    at_home!("the_error_itself_goes_with_the_status");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    onedrive.trouble.set(Some(500));
    reader.edit("Entry 01", "mine", cx);
    let page = reader.page(cx);
    assert_eq!(page.stage, SyncStage::Failed(SyncFailure::Other));
    assert_eq!(page.exactly.as_deref(), Some("graph returned HTTP 500"));

    onedrive.trouble.set(None);
    onedrive.is_busy.set(true);
    reader.sync_now(cx);
    let page = reader.page(cx);
    assert_eq!(page.stage, SyncStage::Failed(SyncFailure::Paused));
    assert_eq!(page.exactly, None, "the pause has a name");

    onedrive.is_busy.set(false);
    onedrive.trouble.set(Some(500));
    reader.sync_now(cx);
    assert!(reader.page(cx).exactly.is_some());
    reader.lock(cx);
    reader.unlock(cx);
    assert_eq!(reader.page(cx).exactly, None);
}

/// A file nobody can read stays as it is there, however often FerrisPass tries and
/// whatever is saved here meanwhile.
#[gpui::test]
fn an_unreadable_copy_is_never_overwritten(cx: &mut TestAppContext) {
    at_home!("an_unreadable_copy_is_never_overwritten");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    let whole = onedrive.file.borrow().clone();
    onedrive.put(b"no vault".to_vec());
    let unreadable = SyncStage::Failed(SyncFailure::CopyUnreadable);
    for round in 0..3 {
        match round {
            0 => reader.interval(cx),
            1 => reader.edit("Entry 01", "mine", cx),
            _ => reader.sync_now(cx),
        }
        assert_eq!(reader.page(cx).stage, unreadable, "{round}");
        assert_eq!(*onedrive.file.borrow(), b"no vault", "{round}");
    }
    // Somebody restores the version from before.
    onedrive.put(whole);
    reader.sync_now(cx);
    assert!(reader.is_up_to_date(cx));
    assert_eq!(reader.username("Entry 01", cx), "mine");
}
