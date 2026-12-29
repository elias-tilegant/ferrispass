//! What is known since the vault and its copy in the cloud were last the same:
//! when that was, and what somebody has not decided yet. Both save a question
//! or keep one, and neither may be older than what the two copies are.

use super::in_the_window::about;
use super::*;
use crate::keepass::StoppedClock;
use crate::keepass::merge::Known;
use crate::sync::config::{self, SyncConfig, local_revision};
use crate::sync::service;

impl Bench {
    /// Changes something nobody else looks at, and saves and sends it.
    pub(super) fn sync_once(&self, file: &File, username: &str, cx: &mut TestAppContext) {
        self.start_sync(file, username, cx);
        cx.run_until_parked();
        self.is_synced(cx);
    }

    pub(super) fn start_sync(&self, file: &File, username: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let document = state.document_for_test();
            let papers = file.papers.to_string();
            let changed = document.change_entry(&papers, |draft| draft.username = username.into());
            changed.expect("the entry");
            state.save_on_request(cx);
        });
    }

    pub(super) fn is_synced(&self, cx: &mut TestAppContext) {
        let status = self.sync_status(cx);
        assert!(matches!(status, SyncStatus::Synced { .. }), "{status:?}");
    }

    fn look_again(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| state.auto_sync_all(cx));
        cx.run_until_parked();
    }

    fn last_exchange(&self, cx: &mut TestAppContext) -> LastExchange {
        self.state.read_with(cx, |state, _| {
            let binding = state.sync.as_ref().expect("a sync");
            binding.config.last_exchange.clone()
        })
    }

    /// As 0.9.6 leaves the settings.
    fn forget_the_last_exchange(&self, file: &File, cx: &mut TestAppContext) {
        let settings = self.state.update(cx, |state, _| {
            let binding = state.sync.as_mut().expect("a sync");
            binding.config.last_exchange = LastExchange::default();
            binding.config.clone()
        });
        config::delete(&file.path).expect("the settings go");
        config::save(&settings).expect("the settings");
    }

    pub(super) fn known(&self, file: &File, cx: &mut TestAppContext) -> Known {
        let vault = self.vault(cx).0;
        self.state.read_with(cx, |state, _| {
            state.known_about_the_cloud(&file.path, vault)
        })
    }
}

pub(super) fn on_disk(file: &File) -> SyncConfig {
    let settings = config::load(&file.path).expect("the settings");
    settings.expect("a sync")
}

/// As a program does it that keeps no earlier versions.
fn replace_password(database: &mut Database, entry: EntryId, password: &str) {
    let mut entry = database.entry_mut(entry).expect("the entry");
    entry.history = None;
    entry.set_protected(fields::PASSWORD, password);
    entry.times.last_modification = Some(Times::now());
}

/// Only the cloud has a new password since both were the same, and no version
/// says so. 0.9.6 leaves the time out when it writes the settings. Then nobody
/// knows, and somebody is asked.
#[gpui::test]
fn what_only_one_side_has_changed_is_no_question(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "what_only_one_side_has_changed_is_no_question",
    ) {
        return;
    }
    for is_known in [true, false] {
        let app = bench(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        if !is_known {
            app.forget_the_last_exchange(&file, cx);
        }
        cloud.change(|theirs| replace_password(theirs, file.bank, "theirs"));
        app.look_again(cx);
        let page = app.page(cx);
        assert_eq!(page.is_none(), is_known, "{page:?}");
        if is_known {
            app.is_synced(cx);
            let saved = file.saved();
            let bank = saved.entry(file.bank).expect("the entry");
            assert_eq!(bank.get_password(), Some("theirs"));
        }
        app.lock(cx);
    }
}

/// A push says when both were the same, and so does a pull, whoever has asked
/// for it: not later than the change that comes next. It is in the settings, so
/// the next start knows it.
#[gpui::test]
fn every_sync_says_when_both_were_the_same(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "every_sync_says_when_both_were_the_same") {
        return;
    }
    let clock = StoppedClock::stop();
    clock.goes_on(-86_400);
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    assert_eq!(app.known(&file, cx).together, None, "there was no sync yet");
    let last_change = |cx: &mut TestAppContext| {
        app.sync_once(&file, "now", cx);
        app.state.update(cx, |state, _| {
            let papers = state.document_for_test().database().entry(file.papers);
            papers.expect("the entry").times.last_modification
        })
    };
    let first = last_change(cx).expect("a time");
    assert_eq!(app.known(&file, cx).together, Some(first), "a push");
    for (at, title) in [(1, "by the timer"), (2, "by hand")] {
        clock.goes_on(60);
        cloud.change(|theirs| {
            add_entry(theirs, title);
        });
        if title == "by the timer" {
            app.look_again(cx);
        } else {
            app.state.update(cx, |state, cx| state.sync_now(cx));
            cx.run_until_parked();
        }
        app.is_synced(cx);
        assert!(titles(&file.saved()).contains(title));
        let now = first + Duration::seconds(at * 60);
        assert_eq!(app.known(&file, cx).together, Some(now), "{title}");
        let on_disk = config::load(&file.path).expect("the settings");
        let on_disk = on_disk.expect("a sync").last_exchange;
        assert_eq!(on_disk, app.last_exchange(cx));
        assert_eq!(on_disk, LastExchange::at(Some(now)));
    }
}

/// A merge is on its way to the cloud, and meets a copy there that holds just
/// that. Nothing is sent then, and both were the same all the same.
#[gpui::test]
fn a_push_that_finds_the_same_says_so(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_push_that_finds_the_same_says_so") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    cloud.change(|theirs| {
        add_entry(theirs, "Theirs");
    });
    app.start_sync(&file, "ours", cx);
    let is_merged = |cx: &mut TestAppContext| {
        let sends = |state: &AppState| state.syncs_in_flight.contains_key(&file.path);
        titles(&file.saved()).contains("Theirs") && app.state.read_with(cx, |it, _| sends(it))
    };
    while !is_merged(cx) {
        assert!(cx.executor().tick(), "the merge is not sent");
    }
    let there = cloud.write(&bytes_of(&file.saved(), PASSWORD));
    cx.run_until_parked();
    app.is_synced(cx);
    assert!(cloud.read() == there, "nothing is sent");
    assert!(app.last_exchange(cx).time().is_some());
}

/// The very first copy is the same as the vault, whichever of the two was made
/// of the other. A copy of a file the vault does not know says nothing.
#[gpui::test]
fn a_new_copy_says_when_both_were_the_same(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_new_copy_says_when_both_were_the_same") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let vault = app.vault(cx).0;
    for (bytes, is_known) in [(file.read(), true), (b"another".to_vec(), false)] {
        app.state.update(cx, |state, cx| {
            let mut binding = state.sync.take().expect("a sync");
            binding.config.last_exchange = LastExchange::default();
            binding.config.uploaded_local_revision = Some(local_revision(&bytes));
            let (copy, _) = state.a_copy_begins(&file.path);
            let made = Ok(Some((binding, KeyNumber::default())));
            let _ = state.copy_came(copy, vault, made, cx);
            let known = state.known_about_the_cloud(&file.path, vault);
            assert_eq!(known.together.is_some(), is_known);
            if is_known {
                let on_disk = config::load(&file.path).expect("the settings");
                let on_disk = on_disk.expect("a sync").last_exchange;
                assert_eq!(on_disk.time(), known.together, "for the next start");
            }
        });
        cx.run_until_parked();
    }

    let before = Times::now();
    let fetched = service::prepare_icloud_connect(&cloud.path, &file.path).expect("the copy");
    let at = fetched.config.last_exchange.time().expect("a time");
    assert!(before <= at && at <= Times::now());
}

/// FerrisPass has been quit since, and somebody has given the entry a star. It
/// has the later time by that, and is asked about all the same. The settings
/// name what is open by its id alone.
#[gpui::test]
fn what_is_open_is_known_after_a_restart(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "what_is_open_is_known_after_a_restart") {
        return;
    }
    for is_known in [true, false] {
        let app = bench(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        app.change_two(&file, &cloud, cx);
        app.save(cx);
        assert_eq!(app.page(cx).expect("questions").open, 2);
        let on_disk = on_disk(&file).last_exchange;
        assert_eq!(on_disk.in_question.len(), 2);
        let written = serde_json::to_string(&on_disk).expect("the settings");
        for word in ["Bank", "ours", "theirs"] {
            assert!(!written.contains(word), "{written}");
        }

        app.state.update(cx, |state, _| {
            state.decisions.forget();
            if !is_known {
                let binding = state.sync.as_mut().expect("a sync");
                binding.config.last_exchange.in_question.clear();
            }
            let document = state.document_for_test();
            let bank = file.bank.to_string();
            document.toggle_starred(&bank).expect("the entry");
        });
        app.save(cx);
        let page = app.page(cx).expect("a question");
        assert_eq!(page.open, if is_known { 2 } else { 1 });
        app.lock(cx);
    }
}

/// The command line has synced since the window has read the settings. Theirs
/// are the newer ones, and stay as they are.
#[gpui::test]
fn what_is_open_does_not_replace_newer_settings(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "what_is_open_does_not_replace_newer_settings",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    let newer = SyncConfig {
        last_etag: "of the command line".into(),
        uploaded_local_revision: Some(local_revision(b"another file")),
        last_exchange: LastExchange::at(Some(Times::now())),
        ..on_disk(&file)
    };
    config::save(&newer).expect("the settings");
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    assert_eq!(app.page(cx).expect("questions").open, 2);
    assert_eq!(app.last_exchange(cx).in_question.len(), 2);
    assert_eq!(on_disk(&file), newer);
}

/// Somebody goes on while a question is open, and that makes another one.
#[gpui::test]
fn a_second_question_is_written_down_as_well(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_second_question_is_written_down_as_well") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    cloud.change(|theirs| {
        for entry in [file.bank, file.mail] {
            replace_password(theirs, entry, "theirs");
        }
    });
    for (entry, open) in [(file.bank, 1), (file.mail, 2)] {
        app.state.update(cx, |state, cx| {
            let document = state.document_for_test();
            let changed = document.change_entry(&entry.to_string(), |draft| {
                draft.password = "ours".to_string().into();
            });
            changed.expect("the entry");
            state.save_on_request(cx);
        });
        cx.run_until_parked();
        assert_eq!(app.page(cx).expect("questions").open, open);
        assert_eq!(on_disk(&file).last_exchange.in_question.len(), open);
    }
}

/// Nobody knows when both were the same, so somebody is asked. Then the cloud
/// gets back the very copy it had before. By their names nothing has happened,
/// and nothing is open any more.
#[gpui::test]
fn nothing_is_open_if_the_cloud_has_the_same_again(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "nothing_is_open_if_the_cloud_has_the_same_again",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    app.forget_the_last_exchange(&file, cx);
    let before = cloud.read();
    cloud.change(|theirs| replace_password(theirs, file.bank, "theirs"));
    app.look_again(cx);
    assert_eq!(app.page(cx).expect("the question").open, 1);
    assert_eq!(on_disk(&file).last_exchange.in_question.len(), 1);
    cloud.write(&before);
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    app.is_synced(cx);
    assert_eq!(app.page(cx), None);
    assert!(on_disk(&file).last_exchange.in_question.is_empty());
}

/// Once the answers are in the file nothing is open any more, also if the cloud
/// cannot be reached. FerrisPass can be quit before they get there. And also if
/// nobody knows when both were the same.
#[gpui::test]
fn what_is_decided_is_not_open(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "what_is_decided_is_not_open") {
        return;
    }
    for (is_there, is_known) in [(true, true), (false, true), (false, false)] {
        let app = bench(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.sync_once(&file, "first", cx);
        if !is_known {
            app.forget_the_last_exchange(&file, cx);
        }
        app.change_two(&file, &cloud, cx);
        app.save(cx);
        assert_eq!(app.last_exchange(cx).in_question.len(), 2);
        if !is_there {
            let away = cloud.path.with_extension("away");
            fs::rename(&cloud.path, &away).expect("the copy moves");
        }
        app.decide(&about(file.bank), Side::Remote, cx);
        assert_eq!(app.last_exchange(cx).in_question.len(), 2);
        app.decide(&about(file.mail), Side::Remote, cx);
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let is_synced = matches!(app.sync_status(cx), SyncStatus::Synced { .. });
        assert_eq!(is_synced, is_there);
        let known = app.last_exchange(cx);
        assert!(known.in_question.is_empty(), "{is_there}");
        assert_eq!(known.at.is_some(), is_known);
        assert_eq!(on_disk(&file).last_exchange, known);
        app.lock(cx);
    }
}

/// The vault has something another program has written into its file, with a
/// time from before the last sync. The cloud has never heard of it, so the time
/// of that sync says nothing until both are the same again.
#[gpui::test]
fn what_comes_from_another_file_ends_what_is_known(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "what_comes_from_another_file_ends_what_is_known",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    assert!(app.known(&file, cx).together.is_some());
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert!(app.known(&file, cx).together.is_some(), "it is not in yet");

    let away = file.path.with_extension("away");
    fs::rename(&file.path, &away).expect("the file moves");
    app.decide(&about(file.bank), Side::Remote, cx);
    cx.run_until_parked();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    assert_eq!(app.known(&file, cx).together, None);

    fs::rename(&away, &file.path).expect("the file comes back");
    app.save(cx);
    app.is_saved(&file, cx);
    app.is_synced(cx);
    assert!(app.known(&file, cx).together.is_some());
}

/// Another program has taken an entry out of the trash in the file, at a time
/// from before the last sync, and the vault has that by now. In the cloud the
/// trash was emptied after that sync, and nobody there has heard of it.
#[gpui::test]
fn a_deletion_did_not_know_what_came_from_another_file(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_deletion_did_not_know_what_came_from_another_file",
    ) {
        return;
    }
    let clock = StoppedClock::stop();
    clock.goes_on(-86_400);
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.state.update(cx, |state, cx| {
        let thrown_away = state.delete_entry(&file.mail.to_string(), cx);
        thrown_away.expect("the trash");
    });
    cx.run_until_parked();
    clock.goes_on(120);
    app.sync_once(&file, "first", cx);

    file.change(|theirs| {
        let top = theirs.root().id();
        let mut mail = theirs.entry_mut(file.mail).expect("the entry");
        mail.move_to(top).expect("the top folder");
        let thrown_away = mail.times.location_changed.expect("a time");
        mail.times.location_changed = Some(thrown_away + Duration::seconds(60));
    });
    clock.goes_on(60);
    let there = KeePassRepository::open_with_password(&cloud.path, PASSWORD);
    let mut there = there.expect("it opens");
    let emptied = there.delete_entry_permanent(&file.mail.to_string());
    emptied.expect("the entry was in the trash");
    cloud.write(&bytes_of(there.database(), PASSWORD));

    clock.goes_on(60);
    app.edit(file.bank, "ours", cx);
    assert!(file.saved().entry(file.mail).is_some());
    let page = app.page(cx).expect("the question");
    assert_eq!(page.open, 1);
    app.decide(&about(file.mail), Side::Local, cx);
    cx.run_until_parked();
    app.is_synced(cx);
    assert!(cloud.saved().entry(file.mail).is_some());
}

/// The same while somebody is asked about the cloud. What is open stays open,
/// but the time from when it was asked does not.
#[gpui::test]
fn a_question_does_not_keep_the_time(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_question_does_not_keep_the_time") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.sync_once(&file, "first", cx);
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    let known = app.known(&file, cx);
    assert!(known.together.is_some());

    file.change(|theirs| {
        add_entry(theirs, "Elsewhere");
    });
    app.save(cx);
    assert!(titles(&file.saved()).contains("Elsewhere"));
    assert_eq!(app.page(cx).expect("the questions").open, 2);
    let now = app.known(&file, cx);
    assert_eq!(now.together, None);
    assert_eq!(now.open, known.open);
}
