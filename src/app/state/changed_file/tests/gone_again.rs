//! The file is gone, and somebody asks for it to be made again. While a try
//! is still under way it comes back for a moment, as with a cloud folder that
//! is putting itself in order.

use super::*;
use crate::app::services::save_retry::LONGEST_PAUSE;

/// The press was for a vault without a file. Once there was one, it is over:
/// whatever comes of the save that met it, no later one makes the file by
/// itself.
#[gpui::test]
fn a_press_ends_with_the_file_that_was_there(cx: &mut TestAppContext) {
    let app = bench(cx);
    let mut left_alone = 0;
    // Before the file comes, or while it is there.
    for is_late in [false, true] {
        for comes in 0..STEPS {
            for goes in 1..STEPS {
                let case = format!("late {is_late}, comes {comes}, goes {goes}");
                let file = app.open(&format!("{is_late}-{comes}-{goes}.kdbx"), cx);
                let mut theirs = file.saved();
                add_entry(&mut theirs, "Theirs");
                let theirs = bytes_of(&theirs, PASSWORD);
                fs::remove_file(&file.path).expect("the file goes");
                app.edit(file.bank, "ours", cx);
                assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing), "{case}");

                let press = |cx: &mut TestAppContext| {
                    app.state
                        .update(cx, |state, cx| state.make_the_file_again(cx));
                };
                app.state
                    .update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
                if !is_late {
                    press(cx);
                }
                let runs = (0..comes).all(|_| cx.executor().tick());
                if !runs {
                    // Everything was through before the file came.
                    break;
                }
                file.write(&theirs);
                if is_late {
                    press(cx);
                }
                let runs = (0..goes).all(|_| cx.executor().tick());
                fs::remove_file(&file.path).expect("it goes again");
                cx.run_until_parked();

                let is_made = file.path.exists();
                let waits = app.trouble(cx) == Some(SaveTrouble::Missing);
                left_alone += usize::from(waits && !is_made);
                for _ in 0..2 {
                    cx.executor().advance_clock(LONGEST_PAUSE);
                    cx.run_until_parked();
                }
                assert_eq!(file.path.exists(), is_made, "{case}: nobody asked");
                if !runs {
                    break;
                }
            }
        }
    }
    assert!(left_alone > 0, "the file was never missing at the end");
}

/// The same where the file comes back as it was, so that the try under way can
/// save to it. The save after that finds none again and says so.
#[gpui::test]
fn a_press_ends_with_the_save_that_worked(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let away = file.path.with_extension("away");
    fs::rename(&file.path, &away).expect("the file goes");
    app.edit(file.bank, "ours", cx);
    app.state.update(cx, |state, cx| {
        state.retry_unpersisted_vault_saves(cx);
        state.make_the_file_again(cx);
    });
    fs::rename(&away, &file.path).expect("the file comes back");
    while username(&file.saved(), file.bank).as_deref() != Some("ours") {
        assert!(cx.executor().tick(), "nothing was written");
    }
    fs::remove_file(&file.path).expect("it goes again");
    cx.run_until_parked();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    assert!(!file.path.exists(), "nobody asked");
}

/// The sync writes to the file as well, here what somebody has settled. That
/// save can only fail, and a press meanwhile is for the one after it.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_press_while_a_sync_writes_is_not_lost(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_press_while_a_sync_writes_is_not_lost") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    app.connect(&file, drive.path(), cx);
    fs::remove_file(&file.path).expect("the file goes");
    app.edit(file.bank, "ours", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));

    app.state.update(cx, |state, cx| {
        let vault = state.sync_session_for(&file.path).expect("it is synced");
        let merged = state.database_clone_for(&file.path).expect("the vault");
        let generation = state.document_for_test().generation();
        let etag = "settled".to_string();
        state.commit_merged_for(&file.path, vault, merged, etag, 0, true, generation, cx);
        assert!(state.saves_in_flight.contains_key(&file.path));
        state.make_the_file_again(cx);
    });
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let user = username(&file.saved(), file.bank);
    assert_eq!(user.as_deref(), Some("ours"));
}
