//! Somebody opens the MacBook and unlocks before the Wi-Fi is there, so the sign-in
//! cannot be used. FerrisPass tries again by itself, but only where that helps. Time
//! is the test's own.

use std::time::Duration;

use super::*;
use crate::app::services::restore_retry::{self, FIRST_PAUSE, LONGEST_PAUSE};
use crate::app::services::settings::{change_in_memory, keep_in_memory};

const MOMENT: Duration = Duration::from_millis(1);

/// The settings as the app starts with them, and the service. The vault is locked,
/// and the others have changed the file since.
fn locked(cx: &mut TestAppContext) -> All {
    cx.update(keep_in_memory);
    let all = All::new(3, cx);
    all.reader.lock(cx);
    all.others_add("Theirs");
    cx.update(|cx| restore_retry::install(&all.reader.state, cx));
    all.onedrive.done();
    all.onedrive.sign_ins.set(0);
    all
}

fn after(time: Duration, cx: &mut TestAppContext) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

fn waiting(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| restore_retry::waiting(cx))
}

/// Everything the page of the vault says from now on, one after the other.
fn heard(mac: &Mac, cx: &mut TestAppContext) -> Rc<RefCell<Vec<SyncStage>>> {
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (all, vault) = (heard.clone(), mac.vault.clone());
    cx.update(|cx| {
        cx.observe(&mac.state, move |state, cx| {
            let open = state.read(cx).unlocked_vault(&vault);
            let stage = open.and_then(|open| open.sync).map(|sync| sync.stage);
            let mut all = all.borrow_mut();
            if let Some(stage) = stage.filter(|stage| all.last() != Some(stage)) {
                all.push(stage);
            }
        })
        .detach();
    });
    heard
}

const OFFLINE: SyncStage = SyncStage::Failed(SyncFailure::Offline);

/// The first try after five seconds, and then more and more seldom. Nobody hears of
/// one before it works, in front and behind another vault.
#[gpui::test]
fn a_vault_without_a_network_syncs_once_it_is_there(cx: &mut TestAppContext) {
    at_home!("a_vault_without_a_network_syncs_once_it_is_there");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    for is_parked in [false, true] {
        onedrive.go_offline(true);
        reader.unlock(cx);
        if is_parked {
            reader.act(cx, |state, _| state.park_active());
        }
        let heard = heard(reader, cx);
        assert_eq!(reader.page(cx).stage, OFFLINE, "{is_parked}");
        assert_eq!(onedrive.sign_ins.take(), 1, "{is_parked}");
        for pause in [5, 10, 20, 40, 80, 160, 300, 300, 300] {
            assert_eq!(waiting(cx), 1, "{is_parked} {pause}");
            after(Duration::from_secs(pause) - MOMENT, cx);
            assert_eq!(onedrive.sign_ins.get(), 0, "{is_parked} {pause}");
            after(MOMENT, cx);
            assert_eq!(onedrive.sign_ins.take(), 1, "{is_parked} {pause}");
            assert_eq!(reader.page(cx).stage, OFFLINE, "{is_parked} {pause}");
        }
        onedrive.go_offline(false);
        after(LONGEST_PAUSE, cx);
        assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
        assert!(reader.is_up_to_date(cx), "{is_parked}");
        assert!(!heard.borrow().contains(&SyncStage::Connecting));
        assert_eq!(heard.borrow().first(), Some(&OFFLINE), "{is_parked}");
        assert_eq!(waiting(cx), 0, "{is_parked}");
        onedrive.sign_ins.take();
        after(LONGEST_PAUSE * 2, cx);
        assert_eq!(onedrive.sign_ins.get(), 0, "{is_parked}");
        reader.lock(cx);
        all.others_add("Theirs as well");
    }
}

/// What was saved without a network goes out as soon as there is one.
#[gpui::test]
fn what_was_saved_meanwhile_is_sent(cx: &mut TestAppContext) {
    at_home!("what_was_saved_meanwhile_is_sent");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    onedrive.go_offline(true);
    reader.unlock(cx);
    reader.edit("Entry 01", "mine", cx);
    assert_eq!(waiting(cx), 1);
    onedrive.go_offline(false);
    after(FIRST_PAUSE, cx);
    let sent = [Done::Overtaken, Done::Fetched, Done::Uploaded];
    assert_eq!(onedrive.done(), sent);
    assert!(reader.has("Theirs", cx) && reader.is_up_to_date(cx));
    assert_eq!(all.there(|db| username(db, "Entry 01")), "mine");
}

/// Only what passes by itself is tried again. Everything else needs somebody, and a
/// keychain that said no would ask them every time.
#[gpui::test]
fn nothing_else_is_tried_again(cx: &mut TestAppContext) {
    at_home!("nothing_else_is_tried_again");
    const REFUSED: &str = r#"{"error": "invalid_grant"}"#;
    const NOT_THE_APP: &str = r#"{"error": "unauthorized_client"}"#;
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let other = SyncStage::Failed(SyncFailure::Other);
    for (answer, stage, tries_again) in [
        ((500, "<html>"), other, true),
        (
            (503, r#"{"error": "temporarily_unavailable"}"#),
            other,
            true,
        ),
        ((400, REFUSED), SyncStage::SignInNeeded, false),
        // Whatever the number in front of it.
        ((500, REFUSED), SyncStage::SignInNeeded, false),
        ((400, NOT_THE_APP), other, false),
        ((429, "<html>"), other, false),
        ((200, "<html>"), other, false),
    ] {
        onedrive.sign_in.replace(Some(answer));
        reader.unlock(cx);
        assert_eq!(reader.page(cx).stage, stage, "{answer:?}");
        assert_eq!(waiting(cx), usize::from(tries_again), "{answer:?}");
        onedrive.sign_ins.take();
        after(LONGEST_PAUSE, cx);
        assert_eq!(onedrive.sign_ins.take() > 0, tries_again, "{answer:?}");
        onedrive.sign_in.take();
        reader.lock(cx);
    }

    // Somebody pressed "Deny", or nobody signed in.
    for (stage, is_missing) in [(other, false), (SyncStage::SignInNeeded, true)] {
        let keychain = match is_missing {
            false => keychain::denied(),
            true => keychain::empty(),
        };
        reader.unlock(cx);
        assert_eq!(reader.page(cx).stage, stage, "{is_missing}");
        let reads = keychain.reads();
        assert_eq!(waiting(cx), 0, "{is_missing}");
        after(LONGEST_PAUSE, cx);
        assert_eq!(keychain.reads(), reads, "{is_missing}");
        reader.lock(cx);
    }

    // Settings nobody can read.
    let settings = config::config_path_for(&reader.vault).unwrap();
    fs::write(settings, "{").unwrap();
    reader.unlock(cx);
    assert_eq!(reader.page(cx).stage, other);
    assert_eq!(waiting(cx), 0);
    assert_eq!(onedrive.sign_ins.get(), 0);
}

/// Neither a lock nor the end of the sync leaves a timer behind.
#[gpui::test]
fn no_try_outlives_the_vault_or_its_sync(cx: &mut TestAppContext) {
    at_home!("no_try_outlives_the_vault_or_its_sync");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.go_offline(true);
    for disconnects in [false, true] {
        reader.unlock(cx);
        assert_eq!(waiting(cx), 1, "{disconnects}");
        match disconnects {
            false => reader.lock(cx),
            true => reader.act(cx, |state, cx| {
                state
                    .disconnect_sync_for(&reader.vault, cx)
                    .expect("it ends");
            }),
        }
        assert_eq!(waiting(cx), 0, "{disconnects}");
        onedrive.sign_ins.take();
        after(LONGEST_PAUSE, cx);
        assert_eq!(onedrive.sign_ins.get(), 0, "{disconnects}");
    }
}

/// It is a part of the automatic check, which somebody can turn off and on again
/// while the vault waits.
#[gpui::test]
fn never_means_no_try_either(cx: &mut TestAppContext) {
    at_home!("never_means_no_try_either");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let every = |secs, cx: &mut TestAppContext| {
        cx.update(|cx| change_in_memory(cx, |settings| settings.auto_sync_secs = secs));
        cx.run_until_parked();
    };
    onedrive.go_offline(true);
    every(None, cx);
    reader.unlock(cx);
    assert_eq!(waiting(cx), 0);
    onedrive.sign_ins.take();
    after(LONGEST_PAUSE, cx);
    assert_eq!(onedrive.sign_ins.get(), 0);
    every(Some(900), cx);
    assert_eq!(waiting(cx), 1);
    every(None, cx);
    assert_eq!(waiting(cx), 0);
    every(Some(900), cx);
    onedrive.go_offline(false);
    after(FIRST_PAUSE, cx);
    assert!(reader.has("Theirs", cx));
}

/// Somebody who presses "Sync now" sees that FerrisPass connects, and the pauses
/// start small again.
#[gpui::test]
fn a_try_somebody_asks_for_shows(cx: &mut TestAppContext) {
    at_home!("a_try_somebody_asks_for_shows");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.go_offline(true);
    reader.unlock(cx);
    for pause in [5, 10, 20] {
        after(Duration::from_secs(pause), cx);
    }
    let heard = heard(reader, cx);
    reader.sync_now(cx);
    assert_eq!(*heard.borrow(), [SyncStage::Connecting, OFFLINE]);
    onedrive.sign_ins.take();
    after(FIRST_PAUSE, cx);
    assert_eq!(onedrive.sign_ins.take(), 1);
}

/// Goes on until the sign-in of the try that has begun has its answer. Nobody has
/// read that answer yet.
fn is_answered(onedrive: &OneDrive, cx: &mut TestAppContext) {
    while onedrive.sign_ins.get() == 0 {
        assert!(cx.executor().tick(), "no try began");
    }
}

/// As the service does it. The clock of the test would not stop halfway.
fn tries_quietly(mac: &Mac, cx: &mut TestAppContext) {
    mac.act(cx, |state, cx| {
        let waits = state.unrestored_syncs().pop().expect("it waits");
        state.restore_sync_again(&waits, cx);
    });
}

/// Somebody presses "Sync now" while an earlier try is on its way, a quiet one or
/// the one of the unlock. That one fails, and says nothing about the one they wait
/// for.
#[gpui::test(iterations = 8)]
fn an_earlier_try_does_not_say_that_it_failed(cx: &mut TestAppContext) {
    at_home!("an_earlier_try_does_not_say_that_it_failed");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    for is_quiet in [true, false] {
        onedrive.go_offline(true);
        reader.hurries.set(!is_quiet);
        reader.unlock(cx);
        let heard = if is_quiet {
            onedrive.sign_ins.take();
            reader.hurries.set(true);
            let heard = heard(reader, cx);
            tries_quietly(reader, cx);
            heard
        } else {
            heard(reader, cx)
        };
        is_answered(onedrive, cx);
        reader.sync_now(cx);
        onedrive.go_offline(false);
        reader.hurries.set(false);
        cx.run_until_parked();
        let heard = heard.take();
        assert!(!heard.contains(&OFFLINE), "{is_quiet}: {heard:?}");
        assert!(reader.has("Theirs", cx) && reader.is_up_to_date(cx));
        assert_eq!(waiting(cx), 0, "{is_quiet}");
        reader.lock(cx);
        onedrive.sign_ins.take();
    }
}

/// The other way round: the quiet try has worked, and the one somebody has asked
/// for since then does not. The vault syncs all the same.
#[gpui::test(iterations = 8)]
fn a_try_that_works_counts_whatever_the_next_one_says(cx: &mut TestAppContext) {
    at_home!("a_try_that_works_counts_whatever_the_next_one_says");
    let all = locked(cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.go_offline(true);
    reader.unlock(cx);
    onedrive.sign_ins.take();
    onedrive.go_offline(false);
    reader.hurries.set(true);
    tries_quietly(reader, cx);
    is_answered(onedrive, cx);
    onedrive.sign_in.replace(Some((500, "<html>")));
    reader.act(cx, AppState::retry_sync_restore);
    reader.hurries.set(false);
    cx.run_until_parked();
    assert_eq!(onedrive.sign_ins.take(), 2);
    assert!(reader.has("Theirs", cx) && reader.is_up_to_date(cx));
    assert_eq!(waiting(cx), 0);
}

/// The settings of the vault go while a try is under way, and not because somebody
/// has disconnected it in this app. Whatever the try finds, they stay deleted.
#[gpui::test]
fn a_try_does_not_bring_settings_back_that_are_gone(cx: &mut TestAppContext) {
    at_home!("a_try_does_not_bring_settings_back_that_are_gone");
    for (works, asks_again) in [(false, true), (false, false), (true, true), (true, false)] {
        let case = format!("works: {works}, asks again: {asks_again}");
        let all = locked(cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.go_offline(!works);
        reader.hurries.set(true);
        reader.unlock(cx);
        is_answered(onedrive, cx);
        let settings = config::config_path_for(&reader.vault).unwrap();
        fs::remove_file(&settings).unwrap();
        if asks_again {
            reader.act(cx, AppState::retry_sync_restore);
        }
        cx.run_until_parked();
        let open = |state: &AppState, _: &_| state.unlocked_vault(&reader.vault);
        let open = reader.state.read_with(cx, open).expect("it is unlocked");
        assert!(open.sync.is_none(), "{case}");
        assert!(!settings.exists(), "{case}");
        assert_eq!(waiting(cx), 0, "{case}");
    }
}
