//! A merge settles what was asked and does not get into the vault: something
//! was changed meanwhile, or it can't be saved. Or another question has to be
//! decided first. Whatever comes next is compared with what was asked and
//! answered before, so nobody's answer is lost.

use super::in_the_window::{THERE, about, window};
#[cfg(target_os = "macos")]
use super::since_the_last_sync::on_disk;
use super::*;
use crate::app::differences::{Answered, Other};
use crate::keepass::merge::question::Both;

/// Bank is answered here and Mail is not. By then `other` has both as they are
/// here, so nobody has to be asked. This gives back what it can have after
/// that: a third Mac has taken the other side of both.
fn answer_one(app: &Bench, file: &File, other: &File, cx: &mut TestAppContext) -> Vec<u8> {
    let ours = app
        .state
        .update(cx, |state, _| state.document_for_test().database().clone());
    app.save(cx);
    assert_eq!(app.page(cx).expect("questions").open, 2);
    let marked = Answered::Marked { open: 1 };
    assert_eq!(app.decide(&about(file.bank), Side::Local, cx), marked);
    let of_a_third = other.answered(&ours, Side::Local);
    other.write(&other.answered(&ours, Side::Remote));
    of_a_third
}

/// Bank is asked about again, and says that somebody has decided it there.
fn is_asked_again(app: &Bench, file: &File, cx: &mut TestAppContext) {
    let page = app.page(cx).expect("the question again");
    assert_eq!(page.open, 1);
    assert_eq!(app.again(&about(file.bank), cx), THERE);
}

fn step_until(app: &Bench, cx: &mut TestAppContext, is_there: impl Fn(&AppState) -> bool) {
    while !app.state.read_with(cx, |state, _| is_there(state)) {
        assert!(cx.executor().tick(), "it does not come");
    }
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_stays_when_a_merge_with_the_cloud_is_given_up(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_answer_stays_when_a_merge_with_the_cloud_is_given_up",
    ) {
        return;
    }
    for is_saving in [false, true] {
        let app = window(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        app.change_two(&file, &cloud, cx);
        let of_a_third = answer_one(&app, &file, &cloud, cx);

        app.state.update(cx, |state, cx| state.auto_sync_all(cx));
        let vault = app.vault(cx);
        step_until(&app, cx, |state| match is_saving {
            true => state.differences(vault).is_none(),
            false => state.remote_merges_in_flight.contains_key(&file.path),
        });
        app.change_here(file.papers, "meanwhile", cx);
        cloud.write(&of_a_third);
        cx.run_until_parked();

        is_asked_again(&app, &file, cx);
        assert!(cloud.read() == of_a_third, "somebody has decided that");
        assert_eq!(on_disk(&file).last_exchange.in_question.len(), 1);
        app.lock(cx);
    }
}

/// The same with the file. Either the third Mac is there first, or the folder
/// does not let anybody write.
#[cfg(unix)]
#[gpui::test]
fn an_answer_stays_when_a_merge_with_the_file_is_given_up(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    for can_write in [true, false] {
        let app = window(cx);
        let folder = |mode| {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(app.folder.path(), mode).expect("chmod");
        };
        let file = app.open("work.kdbx", cx);
        app.change_two(&file, &file, cx);
        let of_a_third = answer_one(&app, &file, &file, cx);

        let vault = app.vault(cx);
        app.state.update(cx, |state, cx| state.save_on_request(cx));
        step_until(&app, cx, |state| state.differences(vault).is_none());
        if !can_write {
            folder(0o500);
            cx.run_until_parked();
            assert!(app.trouble(cx).is_some());
            assert_eq!(app.page(cx), None);
            folder(0o700);
        }
        file.write(&of_a_third);
        app.save(cx);

        is_asked_again(&app, &file, cx);
        assert!(file.read() == of_a_third, "somebody has decided that");
        app.lock(cx);
    }
}

/// As above, and another program has written the file as well. The save that
/// follows takes that in, or asks about it, and what was answered about the
/// cloud has nothing to do with either.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_about_the_cloud_stays_when_the_file_is_merged(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_answer_about_the_cloud_stays_when_the_file_is_merged",
    ) {
        return;
    }
    for is_asked in [false, true] {
        let app = window(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        app.change_two(&file, &cloud, cx);
        let of_a_third = answer_one(&app, &file, &cloud, cx);

        app.state.update(cx, |state, cx| state.auto_sync_all(cx));
        step_until(&app, cx, |state| {
            state.remote_merges_in_flight.contains_key(&file.path)
        });
        let at = app.change_here(file.papers, "meanwhile", cx);
        file.change(|theirs| {
            add_entry(theirs, "Of another program");
            if is_asked {
                rename_user(theirs, file.papers, "another program", at);
            }
        });
        cloud.write(&of_a_third);
        cx.run_until_parked();
        if is_asked {
            assert_eq!(app.page(cx).expect("a question").other, Other::File);
            app.decide(&about(file.papers), Side::Local, cx);
            cx.run_until_parked();
        }

        assert!(titles(&file.saved()).contains("Of another program"));
        is_asked_again(&app, &file, cx);
        assert!(cloud.read() == of_a_third, "somebody has decided that");
        app.lock(cx);
    }
}

/// The question about the cloud is still open when another program writes the
/// file, and that has to be decided first. Then it comes back with the answer
/// that waited, or says that a third Mac has decided it.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_about_the_cloud_waits_for_one_about_the_file(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_answer_about_the_cloud_waits_for_one_about_the_file",
    ) {
        return;
    }
    for has_a_third in [false, true] {
        let app = window(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        app.change_two(&file, &cloud, cx);
        let theirs = cloud.read();
        let of_a_third = answer_one(&app, &file, &cloud, cx);
        cloud.write(&theirs);
        let at = app.change_here(file.papers, "meanwhile", cx);
        file.change(|theirs| rename_user(theirs, file.papers, "another program", at));
        app.save(cx);
        let page = app.page(cx).expect("a question about the file");
        assert_eq!((page.other, page.open), (Other::File, 1));

        if has_a_third {
            cloud.write(&of_a_third);
        }
        app.decide(&about(file.papers), Side::Local, cx);
        cx.run_until_parked();
        assert_eq!(
            username(&file.saved(), file.papers).as_deref(),
            Some("meanwhile")
        );
        if has_a_third {
            is_asked_again(&app, &file, cx);
            assert!(cloud.read() == of_a_third, "somebody has decided that");
        } else {
            let page = app.page(cx).expect("the questions about the cloud");
            assert!(matches!(page.other, Other::Cloud(_)));
            assert_eq!(page.open, 1, "Bank has its answer");
            let vault = app.vault(cx);
            app.state.read_with(cx, |state, _| {
                let asked = state.differences(vault).expect("the questions");
                assert_eq!(asked.answer(&about(file.bank)), Some(Side::Local));
            });
            for entry in [file.bank, file.mail] {
                assert_eq!(app.again(&about(entry), cx), Both::default());
            }
            assert!(cloud.read() == theirs, "nothing is sent");
        }
        app.lock(cx);
    }
}

/// The same, and the vault has all answers about the cloud by then. They are
/// decided, and nobody hears of them again.
#[cfg(target_os = "macos")]
#[gpui::test]
fn what_the_vault_has_does_not_come_back_after_the_file(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "what_the_vault_has_does_not_come_back_after_the_file",
    ) {
        return;
    }
    let app = window(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    app.change_two(&file, &cloud, cx);
    let theirs = cloud.read();
    answer_one(&app, &file, &cloud, cx);
    cloud.write(&theirs);
    let at = app.change_here(file.papers, "meanwhile", cx);
    file.change(|theirs| rename_user(theirs, file.papers, "another program", at));
    app.decide(&about(file.mail), Side::Local, cx);
    cx.run_until_parked();
    assert!(app.trouble(cx).is_some(), "the file is another program's");
    app.save(cx);
    let page = app.page(cx).expect("a question about the file");
    assert_eq!((page.other, page.open), (Other::File, 1));
    let is_known = app
        .state
        .read_with(cx, |state, _| state.is_a_question_still_known());
    assert!(!is_known, "the vault has them");

    app.decide(&about(file.papers), Side::Local, cx);
    cx.run_until_parked();
    assert_eq!(app.page(cx), None);
    app.is_synced(cx);
    for entry in [file.bank, file.mail] {
        assert_eq!(username(&cloud.saved(), entry).as_deref(), Some("ours"));
    }
    app.lock(cx);
}

/// The other way round: the merge with the file can't be saved, and before the
/// next try somebody is asked about the cloud. Nothing looks there as long as
/// the file is another program's, so that one has to take back what it wrote.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_about_the_file_stays_when_the_cloud_is_asked_about(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    if !run_in_own_home(
        module_path!(),
        "an_answer_about_the_file_stays_when_the_cloud_is_asked_about",
    ) {
        return;
    }
    let app = window(cx);
    let folder = |mode| {
        let mode = fs::Permissions::from_mode(mode);
        fs::set_permissions(app.folder.path(), mode).expect("chmod");
    };
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    let sent = file.read();
    app.change_two(&file, &file, cx);
    let of_a_third = answer_one(&app, &file, &file, cx);
    let at = app.change_here(file.papers, "here", cx);
    cloud.change(|theirs| rename_user(theirs, file.papers, "in the cloud", at));

    let vault = app.vault(cx);
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    step_until(&app, cx, |state| state.differences(vault).is_none());
    folder(0o500);
    cx.run_until_parked();
    assert!(app.trouble(cx).is_some());
    folder(0o700);
    file.write(&sent);
    app.state.update(cx, |state, cx| state.auto_sync_all(cx));
    cx.run_until_parked();
    let page = app.page(cx).expect("a question about the cloud");
    assert!(matches!(page.other, Other::Cloud(_)));
    file.write(&of_a_third);
    app.save(cx);

    assert_eq!(app.page(cx).expect("a question").other, Other::File);
    is_asked_again(&app, &file, cx);
    assert!(file.read() == of_a_third, "somebody has decided that");
    app.lock(cx);
}

/// The other program takes back what it has written. The next save compares the
/// two all the same, and what comes after that is a new question.
#[cfg(unix)]
#[gpui::test]
fn what_was_asked_goes_when_the_file_is_as_before(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = window(cx);
    let folder = |mode| {
        let mode = fs::Permissions::from_mode(mode);
        fs::set_permissions(app.folder.path(), mode).expect("chmod");
    };
    let file = app.open("work.kdbx", cx);
    let before = file.read();
    app.change_two(&file, &file, cx);
    answer_one(&app, &file, &file, cx);
    let vault = app.vault(cx);
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    step_until(&app, cx, |state| state.differences(vault).is_none());
    folder(0o500);
    cx.run_until_parked();
    folder(0o700);
    file.write(&before);
    app.save(cx);
    app.is_saved(&file, cx);
    assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
    let is_left = app
        .state
        .read_with(cx, |state, _| state.is_a_question_still_known());
    assert!(!is_left);

    let at = app.change_here(file.bank, "ours again", cx);
    file.change(|theirs| rename_user(theirs, file.bank, "theirs", at));
    app.save(cx);
    assert_eq!(app.page(cx).expect("a question").open, 1);
    assert_eq!(app.again(&about(file.bank), cx), Both::default());
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
enum End {
    Disconnected,
    Locked,
    /// The vault leaves the list, and nothing has reached the cloud since.
    Removed,
    /// The cloud has what it had before.
    TheSameAgain,
}

/// A merge was given up, and the copy it was made with goes. The next one has
/// nothing to do with what was asked about that, and nothing of it stays in
/// memory.
#[cfg(target_os = "macos")]
#[gpui::test]
fn what_was_asked_goes_with_the_copy_it_was_about(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "what_was_asked_goes_with_the_copy_it_was_about",
    ) {
        return;
    }
    for end in [
        End::Disconnected,
        End::Locked,
        End::Removed,
        End::TheSameAgain,
    ] {
        let app = window(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        // Without another one a vault that is removed would be a lock.
        app.open("another.kdbx", cx);
        app.state.update(cx, |state, _| state.park_active());
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        let before = cloud.read();
        app.change_two(&file, &cloud, cx);
        answer_one(&app, &file, &cloud, cx);
        app.state.update(cx, |state, cx| state.auto_sync_all(cx));
        let is_decrypting =
            |state: &AppState| state.remote_merges_in_flight.contains_key(&file.path);
        step_until(&app, cx, is_decrypting);
        app.change_here(file.papers, "meanwhile", cx);
        while app.state.read_with(cx, |state, _| is_decrypting(state)) {
            assert!(cx.executor().tick(), "it does not end");
        }
        assert_eq!(app.page(cx), None);
        let vault = app.vault(cx).0;
        app.state.read_with(cx, |state, _| {
            assert!(state.is_a_question_still_known(), "it is given up");
            let known = state.known_about_the_cloud(&file.path, vault);
            assert_eq!(known.open.len(), 2);
            let known = state.known_about_the_file(vault);
            assert!(known.open.is_empty(), "nobody was asked about the file");
        });

        match end {
            End::Disconnected => {
                app.state
                    .update(cx, |state, _| state.forget_sync_relationship(&file.path));
            }
            End::Locked => app.lock(cx),
            End::Removed => {
                fs::rename(&cloud.path, cloud.path.with_extension("away")).expect("it moves");
                cx.run_until_parked();
                app.is_saved(&file, cx);
                app.state.update(cx, |state, _| {
                    assert!(state.is_a_question_still_known(), "nothing has settled it");
                    state.close_vault(&file.path);
                });
            }
            End::TheSameAgain => {
                cloud.write(&before);
                cx.run_until_parked();
                app.is_synced(cx);
                assert!(app.known(&file, cx).open.is_empty());
            }
        }
        let is_left = app
            .state
            .read_with(cx, |state, _| state.is_a_question_still_known());
        assert!(!is_left, "{end:?}");
        app.lock(cx);
    }
}

/// Once the file has the merge nothing of that is left, also if it does not get
/// to the cloud. The next question about Bank is a new one.
#[cfg(target_os = "macos")]
#[gpui::test]
fn what_a_merge_has_settled_is_not_open(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "what_a_merge_has_settled_is_not_open") {
        return;
    }
    let app = window(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    app.change_two(&file, &cloud, cx);
    answer_one(&app, &file, &cloud, cx);
    let vault = app.vault(cx);
    app.start_sync(&file, "to be sent", cx);
    step_until(&app, cx, |state| state.differences(vault).is_none());
    assert_eq!(on_disk(&file).last_exchange.in_question.len(), 2);
    let away = cloud.path.with_extension("away");
    fs::rename(&cloud.path, &away).expect("the copy moves");
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert!(!matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
    assert!(on_disk(&file).last_exchange.in_question.is_empty());

    fs::rename(&away, &cloud.path).expect("the copy comes back");
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    assert_eq!(app.page(cx).expect("questions").open, 2);
    assert_eq!(app.again(&about(file.bank), cx), Both::default());
}
