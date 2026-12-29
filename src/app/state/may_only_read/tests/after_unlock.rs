//! What the others have saved while the vault was locked comes in with the unlock.
//! The interval begins with a pause, and a vault is seldom open for that long.

use super::*;
use crate::app::services::settings::{change_in_memory, keep_in_memory};

/// As the app starts: it looks into the cloud every 15 minutes.
fn all(cx: &mut TestAppContext) -> All {
    cx.update(keep_in_memory);
    All::new(3, cx)
}

impl Mac {
    /// The unlock of the app, with everything that comes of it still on its way.
    fn begins_to_unlock(&self, cx: &mut TestAppContext) {
        self.hurries.set(true);
        self.unlock(cx);
        self.hurries.set(false);
    }
}

/// Once, and with nothing to fetch there is only the look. No timer runs here: this
/// is the state alone.
#[gpui::test]
fn an_unlock_brings_what_the_others_saved(cx: &mut TestAppContext) {
    at_home!("an_unlock_brings_what_the_others_saved");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    assert_eq!(onedrive.done(), [Done::Looked]);
    assert!(reader.is_up_to_date(cx));
    reader.lock(cx);
    all.others_add("Theirs");
    reader.unlock(cx);
    assert!(reader.has("Theirs", cx) && reader.is_up_to_date(cx));
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
}

/// Also into a vault that is behind another one by the time the sign-in is there.
#[gpui::test]
fn a_vault_behind_another_one_looks_too(cx: &mut TestAppContext) {
    at_home!("a_vault_behind_another_one_looks_too");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    reader.lock(cx);
    onedrive.done();
    all.others_add("Theirs");
    reader.begins_to_unlock(cx);
    reader.act(cx, |state, _| state.park_active());
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
    let has_it = reader.state.read_with(cx, |state, _| {
        let session = state.sync_session_for(&reader.vault).expect("unlocked");
        let document = state.document_for_session(&reader.vault, session.vault);
        titles(document.expect("unlocked").database()).contains("Theirs")
    });
    assert!(has_it && reader.is_up_to_date(cx));
}

/// What was saved before the sign-in was there goes first, and that is the look: the
/// upload finds out as well whether somebody else was faster.
#[gpui::test]
fn a_push_that_waited_is_the_look(cx: &mut TestAppContext) {
    at_home!("a_push_that_waited_is_the_look");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    for others in [false, true] {
        reader.lock(cx);
        onedrive.done();
        if others {
            all.others_add("Theirs");
        }
        reader.act(cx, |state, _| {
            state.open_file_for_test(&reader.vault);
            // As the unlock leaves it. The save is faster than the sign-in, and
            // its push asks for that once more.
            state.sync_status = SyncStatus::Restoring;
        });
        reader.add("Mine", cx);
        let done = onedrive.done();
        let expected: &[Done] = match others {
            false => &[Done::Uploaded],
            true => &[Done::Overtaken, Done::Fetched, Done::Uploaded],
        };
        assert_eq!(done, expected, "{others}");
        assert!(reader.is_up_to_date(cx), "{others}");
        assert_eq!(all.there(|db| titles(db).contains("Theirs")), others);
        assert!(all.there(|db| titles(db).contains("Mine")), "{others}");
    }
}

/// Something was saved without a network, and the vault was locked. It does not wait
/// for the next save.
#[gpui::test]
fn what_was_not_sent_goes_out_with_the_unlock(cx: &mut TestAppContext) {
    at_home!("what_was_not_sent_goes_out_with_the_unlock");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    onedrive.go_offline(true);
    reader.edit("Entry 01", "mine", cx);
    reader.lock(cx);
    onedrive.go_offline(false);
    onedrive.done();
    reader.unlock(cx);
    assert_eq!(onedrive.done(), [Done::Uploaded]);
    assert!(reader.is_up_to_date(cx));
    assert_eq!(all.there(|db| username(db, "Entry 01")), "mine");
}

/// Whoever has turned the automatic check off decides alone when FerrisPass looks.
#[gpui::test]
fn never_means_that_an_unlock_does_not_look_either(cx: &mut TestAppContext) {
    at_home!("never_means_that_an_unlock_does_not_look_either");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    cx.update(|cx| change_in_memory(cx, |settings| settings.auto_sync_secs = None));
    reader.lock(cx);
    onedrive.done();
    all.others_add("Theirs");
    reader.unlock(cx);
    assert_eq!(onedrive.done(), []);
    assert!(!reader.has("Theirs", cx));
    reader.sync_now(cx);
    assert!(reader.has("Theirs", cx));
}

/// Microsoft has asked to wait. Locking and unlocking does not make that shorter,
/// however often somebody does it.
#[gpui::test]
fn an_unlock_does_not_end_a_pause(cx: &mut TestAppContext) {
    at_home!("an_unlock_does_not_end_a_pause");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.is_busy.set(true);
    reader.interval(cx);
    onedrive.is_busy.set(false);
    all.others_add("Theirs");
    onedrive.done();
    for _ in 0..3 {
        reader.lock(cx);
        reader.unlock(cx);
        assert_eq!(onedrive.done(), []);
    }
    reader.act(cx, |state, _| {
        let wait = state.sync_backoff.get_mut(&reader.vault).expect("a wait");
        wait.until = std::time::SystemTime::now();
    });
    reader.lock(cx);
    reader.unlock(cx);
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
    assert!(reader.has("Theirs", cx));
}

/// Somebody asks for a sync while the unlock is still at it. The second answer of
/// the sign-in finds the vault connected and begins nothing anew.
#[gpui::test(iterations = 8)]
fn two_sign_ins_at_once_make_one_look(cx: &mut TestAppContext) {
    at_home!("two_sign_ins_at_once_make_one_look");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    reader.lock(cx);
    onedrive.done();
    let before = onedrive.sign_ins.get();
    reader.begins_to_unlock(cx);
    reader.act(cx, AppState::retry_sync_restore);
    assert_eq!(onedrive.sign_ins.get(), before + 2);
    assert_eq!(onedrive.done(), [Done::Looked]);
    assert!(reader.is_up_to_date(cx));
}

/// The look from before a quick lock ends after the one of the next unlock has
/// begun. That one still counts as under way, so no third begins beside it.
#[gpui::test]
fn an_answer_from_before_a_lock_ends_no_other_look(cx: &mut TestAppContext) {
    at_home!("an_answer_from_before_a_lock_ends_no_other_look");
    let all = all(cx);
    let reader = &all.reader;
    reader.hurries.set(true);
    reader.interval(cx);
    reader.lock(cx);
    // The next one has begun, and its answer never comes.
    reader.act(cx, |state, _| {
        state.open_file_for_test(&reader.vault);
        let session = state.sync_session_for(&reader.vault).expect("unlocked");
        (state.auto_sync_in_flight).insert(reader.vault.clone(), session);
    });
    all.onedrive.done();
    cx.run_until_parked();
    assert_eq!(
        all.onedrive.done(),
        [Done::Looked],
        "the first one has ended"
    );
    let is_under_way = reader.state.read_with(cx, |state, _| {
        let session = state.sync_session_for(&reader.vault);
        state.auto_sync_in_flight.get(&reader.vault).copied() == session
    });
    assert!(is_under_way);
}

/// Somebody saves, locks at once and unlocks again. What the lock has cut off
/// arrived all the same. FerrisPass finds its own file there and makes no other
/// version of it.
#[gpui::test(iterations = 4)]
fn an_upload_from_before_a_lock_is_recognized(cx: &mut TestAppContext) {
    at_home!("an_upload_from_before_a_lock_is_recognized");
    let all = all(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    for (title, is_over) in [("First", true), ("Second", false)] {
        onedrive.done();
        reader.hurries.set(true);
        reader.add(title, cx);
        while !onedrive.done.borrow().contains(&Done::Uploaded) {
            assert!(cx.executor().tick(), "{title}: no upload");
        }
        let version = onedrive.version.get();
        reader.lock(cx);
        if is_over {
            cx.run_until_parked();
        }
        reader.begins_to_unlock(cx);
        cx.run_until_parked();
        let done = [Done::Uploaded, Done::Overtaken, Done::Fetched];
        assert_eq!(onedrive.done(), done, "{title}");
        assert_eq!(onedrive.version.get(), version, "{title}");
        assert!(reader.has(title, cx) && reader.is_up_to_date(cx), "{title}");
        reader.hurries.set(false);
        reader.lock(cx);
        reader.unlock(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "{title}");
    }
}
