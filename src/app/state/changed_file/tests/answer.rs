//! The question about two versions of the same thing: that an answer counts
//! whatever happens next to it.

use super::in_the_window::about;
use super::*;

impl Bench {
    /// The question about all three things is up, and `side` has just been the
    /// answer to each of them.
    fn answer_all_three(&self, name: &str, side: Side, cx: &mut TestAppContext) -> File {
        let file = self.open(name, cx);
        self.change_three_things(&file, cx);
        self.save(cx);
        assert_eq!(self.start_answer(side, cx), 3);
        file
    }
}

impl File {
    /// What the file has of the three things.
    fn three_things(&self) -> [Option<String>; 3] {
        let saved = self.saved();
        let folder = saved.group(self.old_folder).expect("the folder");
        [
            username(&saved, self.bank),
            Some(folder.name.clone()),
            saved.meta.database_name.clone(),
        ]
    }

    fn has_the_answer(&self, side: Side, when: &str) {
        let name = match side {
            Side::Local => "ours",
            Side::Remote => "theirs",
        };
        let expected = [name; 3].map(|it| Some(it.to_string()));
        assert_eq!(self.three_things(), expected, "{when}");
    }
}

/// Somebody goes on working while their answer is written. The answer is in
/// the vault by then, so what they change comes on top of it, and nobody asks
/// the same thing again.
#[gpui::test]
fn an_edit_right_after_an_answer_keeps_it(cx: &mut TestAppContext) {
    let app = bench(cx);
    let note = |entry: EntryId, cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            let document = state.document_for_test();
            document
                .change_entry(&entry.to_string(), |draft| draft.notes = "new".to_string())
                .expect("the entry is there");
            state.save_async(cx);
        });
    };
    for (side, step) in [Side::Local, Side::Remote]
        .into_iter()
        .flat_map(|side| (0..STEPS).map(move |step| (side, step)))
    {
        for what in ["another entry", "the same entry", "the folder"] {
            let when = format!("{what}, {side:?}, step {step}");
            let file = app.answer_all_three(&format!("{when}.kdbx"), side, cx);
            for _ in 0..step {
                cx.executor().tick();
            }
            match what {
                "another entry" => note(file.mail, cx),
                "the same entry" => note(file.bank, cx),
                _ => app.state.update(cx, |state, cx| {
                    state.toggle_group_expanded(&file.old_folder.to_string(), cx);
                }),
            }
            cx.run_until_parked();
            assert!(!app.asks(cx), "asked again: {when}");
            assert_eq!(app.trouble(cx), None, "{when}");
            app.is_saved(&file, cx);
            file.has_the_answer(side, &when);
            let saved = file.saved();
            let vault = app
                .state
                .update(cx, |state, _| state.document_for_test().database().clone());
            let folder = |database: &Database| {
                let folder = database.group(file.old_folder).expect("the folder");
                folder.is_expanded
            };
            assert_eq!(folder(&saved), folder(&vault), "{when}");
            for (entry, name) in [(file.mail, "another entry"), (file.bank, "the same entry")] {
                let entry = saved.entry(entry).expect("the entry");
                let noted = entry.get(fields::NOTES) == Some("new");
                assert_eq!(noted, what == name, "{when}");
            }
        }
    }
}

/// The other program writes once more while the answer is written. The answer
/// replaces only what was read when it was asked for, so that change is still
/// there at the end.
#[gpui::test]
fn a_write_right_after_an_answer_is_not_replaced(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let when = format!("step {step}");
        let file = app.answer_all_three(&format!("{step}.kdbx"), Side::Remote, cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        file.change(|theirs| {
            add_entry(theirs, "Meanwhile");
        });
        cx.run_until_parked();
        assert!(!app.asks(cx), "asked again: {when}");
        assert!(titles(&file.saved()).contains("Meanwhile"), "{when}");
        app.edit(file.mail, "later", cx);
        app.is_saved(&file, cx);
        assert!(titles(&file.saved()).contains("Meanwhile"), "{when}");
        file.has_the_answer(Side::Remote, &when);
    }
}

/// The file says that the entry was changed in the year after next. No answer
/// looks newer than that, so the save after it must not compare the two once
/// more, or it would ask for ever. The file was also encrypted anew, and that
/// stays as well.
#[gpui::test]
fn an_answer_about_a_time_to_come_is_the_last_word(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    file.change(|theirs| {
        let mut bank = theirs.entry_mut(file.bank).expect("the entry");
        bank.times.last_modification = Some(Times::now() + Duration::days(600));
        theirs.config.kdf_config = KdfConfig::Aes { rounds: 2_000 };
    });
    app.save(cx);
    app.answer(Side::Local, cx);
    assert!(!app.asks(cx), "asked again");
    app.is_saved(&file, cx);
    for when in ["after the answer", "after another edit"] {
        let saved = file.saved();
        assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
        assert_eq!(
            saved.config.kdf_config,
            KdfConfig::Aes { rounds: 2_000 },
            "{when}"
        );
        app.edit(file.mail, "later", cx);
        app.is_saved(&file, cx);
    }
}

/// A lock that comes while the answer is written waits for it, and "Discard"
/// behind the lock leaves the file as the other program wrote it.
#[gpui::test]
fn an_answer_is_written_or_discarded_behind_the_lock(cx: &mut TestAppContext) {
    let app = bench(cx);
    for (discard, step) in [false, true]
        .into_iter()
        .flat_map(|discard| (0..STEPS).map(move |step| (discard, step)))
    {
        let when = format!("discard {discard}, step {step}");
        let file = app.answer_all_three(&format!("{when}.kdbx"), Side::Remote, cx);
        let theirs = file.read();
        for _ in 0..step {
            cx.executor().tick();
        }
        cx.update(|cx| lock_all(LockReason::Key, cx));
        let gone = discard
            && app
                .state
                .update(cx, |state, _| state.discard_deferred_saves_and_lock_now());
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "{when}");
            assert!(state.saves_in_flight.is_empty(), "{when}");
            assert!(state.deferred_lock_sessions.is_empty(), "{when}");
        });
        // Later on it depends on the order of the tasks whether the write has
        // begun, but before the first of them it has not.
        assert!(gone || !discard || step > 0, "nothing to discard: {when}");
        if gone {
            assert_eq!(file.read(), theirs, "{when}");
        } else {
            assert_ne!(file.read(), theirs, "{when}");
        }
        file.has_the_answer(Side::Remote, &when);
        assert!(titles(&file.saved()).contains("Papers"), "{when}");
    }
}

/// A sync ends while the question is up. What somebody has answered by then
/// stays, and what the cloud has new comes with the last answer.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_sync_waits_for_the_answer(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_sync_waits_for_the_answer") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_three_things(&file, cx);
    cloud.change(|theirs| {
        add_entry(theirs, "Another Mac");
    });
    app.save(cx);
    app.decide(&about(file.bank), Side::Remote, cx);
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("it is synced");
        state.apply_sync_status_for_session(&file.path, session, SyncStatus::Syncing, cx);
        let etag = "of the other Mac".to_string();
        state.handle_remote_conflict_for(&file.path, session, cloud.read(), etag, cx);
    });
    cx.run_until_parked();
    assert!(matches!(app.sync_status(cx), SyncStatus::Waiting));
    let trouble = Some(SaveTrouble::BothChanged);
    assert_eq!(app.trouble(cx), trouble, "a timer runs under the question");
    assert_eq!(app.answer(Side::Remote, cx), 2, "the first one stays");
    app.is_saved(&file, cx);
    assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
    for copy in [&file, &cloud] {
        assert!(titles(&copy.saved()).contains("Another Mac"));
        copy.has_the_answer(Side::Remote, "after the sync");
    }
}

/// The question of a sync, about the same three things here and in the cloud.
/// Somebody goes on working while their answer is written, and the answer is
/// in the vault by then as well: nobody asks again, and both copies have it.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_edit_right_after_an_answer_to_the_sync_keeps_it(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_edit_right_after_an_answer_to_the_sync_keeps_it",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for (side, step) in [Side::Local, Side::Remote]
        .into_iter()
        .flat_map(|side| (0..STEPS).map(move |step| (side, step)))
    {
        let when = format!("{side:?}, step {step}");
        let file = app.open(&format!("{when}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.change_three_things(&cloud, cx);
        app.save(cx);
        assert_eq!(app.start_answer(side, cx), 3, "{when}");
        for _ in 0..step {
            cx.executor().tick();
        }
        app.state.update(cx, |state, cx| {
            for entry in [file.bank, file.mail] {
                state
                    .document_for_test()
                    .change_entry(&entry.to_string(), |draft| draft.notes = "new".to_string())
                    .expect("the entry is there");
            }
            state.save_async(cx);
        });
        cx.run_until_parked();
        app.is_saved(&file, cx);
        assert!(!app.asks(cx), "asked again: {when}");
        let status = app.sync_status(cx);
        assert!(matches!(status, SyncStatus::Synced { .. }), "{when}");
        for copy in [&file, &cloud] {
            copy.has_the_answer(side, &when);
            let saved = copy.saved();
            for entry in [file.bank, file.mail] {
                let entry = saved.entry(entry).expect("the entry");
                assert_eq!(entry.get(fields::NOTES), Some("new"), "{when}");
            }
        }
    }
}

/// The answer is in the file and on its way into the cloud when somebody saves
/// something else. That goes out after it, and not beside it, where it would
/// meet the cloud as it was before the answer.
#[cfg(target_os = "macos")]
#[gpui::test(iterations = 5)]
fn what_is_saved_while_an_answer_goes_out_follows_it(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "what_is_saved_while_an_answer_goes_out_follows_it",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("vault.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_three_things(&cloud, cx);
    app.save(cx);
    assert_eq!(app.start_answer(Side::Remote, cx), 3);
    let is_written = |state: &AppState, _: &gpui::App| state.saves_in_flight.is_empty();
    assert!(!app.state.read_with(cx, is_written), "not yet");
    while !app.state.read_with(cx, is_written) {
        assert!(cx.executor().tick(), "the save never ended");
    }
    app.state.read_with(cx, |state, _| {
        assert!(state.syncs_in_flight.contains_key(&file.path));
    });
    app.edit(file.mail, "later", cx);
    app.is_saved(&file, cx);
    assert!(!app.asks(cx), "asked again");
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.sync_status, SyncStatus::Synced { .. }));
        assert!(state.syncs_in_flight.is_empty());
    });
    for copy in [&file, &cloud] {
        copy.has_the_answer(Side::Remote, "after the edit");
        assert_eq!(username(&copy.saved(), file.mail).as_deref(), Some("later"));
    }
}

/// The other way round: something else is on its way into the cloud when the
/// answer has been written. The answer follows it into the cloud.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_waits_for_what_is_on_its_way(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "an_answer_waits_for_what_is_on_its_way") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for (side, knows_the_cloud) in [Side::Local, Side::Remote]
        .into_iter()
        .flat_map(|side| [false, true].map(|knows| (side, knows)))
    {
        let when = format!("{side:?}, knows the cloud: {knows_the_cloud}");
        let file = app.open(&format!("{side:?} {knows_the_cloud}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.change_three_things(&cloud, cx);
        app.save(cx);
        let theirs = cloud.read();
        let owner = app.state.update(cx, |state, cx| {
            let owner = state.sync_session_for(&file.path).expect("it is synced");
            let first = QueuedSync::new(owner);
            state.syncs_in_flight.insert(file.path.clone(), first);
            assert_eq!(state.answer_all_for_test(side, cx), 3, "{when}");
            owner
        });
        cx.run_until_parked();
        assert_eq!(cloud.read(), theirs, "it went out beside the other: {when}");
        app.state.update(cx, |state, cx| {
            if knows_the_cloud {
                let binding = state.sync.as_mut().expect("it is synced");
                binding.config.last_etag = crate::sync::icloud::revision(&theirs);
            }
            let first = state.push_came_back(&file.path, owner, cx);
            let waiting = first.expect("it is on its way").expect("the answer waits");
            state.start_queued_sync(&file.path, waiting, cx);
        });
        cx.run_until_parked();
        app.is_saved(&file, cx);
        assert!(!app.asks(cx), "still asks: {when}");
        app.state.read_with(cx, |state, _| {
            let status = &state.sync_status;
            assert!(matches!(status, SyncStatus::Synced { .. }), "{when}");
            assert!(state.syncs_in_flight.is_empty(), "{when}");
        });
        for copy in [&file, &cloud] {
            copy.has_the_answer(side, &when);
        }
    }
}

/// Whoever takes what the cloud has leaves nothing to send, also if the answer
/// had to wait first. The question has its end then as well.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_with_nothing_to_send_ends_the_question(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_answer_with_nothing_to_send_ends_the_question",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("vault.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    // Only the name of the vault: an entry would bring its earlier version.
    let at = Times::now();
    let rename = |database: &mut Database, name: &str| {
        database.meta.database_name = Some(name.to_string());
        database.meta.database_name_changed = Some(at);
    };
    let theirs = cloud.change(|theirs| rename(theirs, "theirs"));
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let mut ours = document.database().clone();
        rename(&mut ours, "ours");
        let ours = DecodedDatabase::new(ours, document.known_icons());
        document.replace_database(ours);
    });
    app.save(cx);
    let owner = app.state.update(cx, |state, cx| {
        let owner = state.sync_session_for(&file.path).expect("it is synced");
        let first = QueuedSync::new(owner);
        state.syncs_in_flight.insert(file.path.clone(), first);
        assert_eq!(state.answer_all_for_test(Side::Remote, cx), 1);
        owner
    });
    cx.run_until_parked();
    app.state.update(cx, |state, cx| {
        let first = state.push_came_back(&file.path, owner, cx);
        let waiting = first.expect("it is on its way").expect("the answer waits");
        state.start_queued_sync(&file.path, waiting, cx);
    });
    cx.run_until_parked();
    assert_eq!(cloud.read(), theirs, "there was nothing to send");
    let name = file.saved().meta.database_name.clone();
    assert_eq!(name.as_deref(), Some("theirs"));
    assert!(!app.asks(cx), "still asks");
    assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
}

/// A merge nobody had to decide about is saved, and a third Mac was faster and
/// left something that only a person can decide. That waits as any question.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_merge_can_end_with_a_question(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_merge_can_end_with_a_question") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for behind_another in [false, true] {
        let file = app.open(&format!("{behind_another}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        let before = cloud.read();
        app.change_three_things(&cloud, cx);
        app.state.update(cx, |state, cx| {
            let owner = state.sync_session_for(&file.path).expect("it is synced");
            if behind_another {
                let first = QueuedSync::new(owner);
                state.syncs_in_flight.insert(file.path.clone(), first);
            }
            // What the background has fetched, a moment before the third Mac.
            let revision = crate::sync::icloud::revision(&before);
            state.handle_remote_conflict_for(&file.path, owner, before, revision, cx);
        });
        cx.run_until_parked();
        app.is_saved(&file, cx);
        if behind_another {
            app.state.update(cx, |state, cx| {
                let owner = state.sync_session_for(&file.path).expect("it is synced");
                let first = state.push_came_back(&file.path, owner, cx);
                let waiting = first.expect("it is on its way").expect("the merge waits");
                state.start_queued_sync(&file.path, waiting, cx);
            });
            cx.run_until_parked();
        }
        assert!(app.asks(cx), "{behind_another}");
        assert!(matches!(app.sync_status(cx), SyncStatus::Waiting));
    }
}

/// What waits behind a push holds the bytes of the vault, and a lock takes
/// them away, also one that waits for a save. The push keeps its turn.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_lock_drops_what_waits_behind_a_push(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_lock_drops_what_waits_behind_a_push") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for saves in [false, true] {
        let file = app.open(&format!("{saves}.kdbx"), cx);
        let _cloud = app.connect(&file, drive.path(), cx);
        app.state.update(cx, |state, _| {
            let owner = state.sync_session_for(&file.path).expect("it is synced");
            let first = QueuedSync::new(owner);
            state.syncs_in_flight.insert(file.path.clone(), first);
        });
        app.edit(file.mail, "later", cx);
        app.state.read_with(cx, |state, _| {
            let first = &state.syncs_in_flight[&file.path];
            assert!(first.pending.is_some(), "the edit waits for its turn");
            // Nothing else may bring the cloud into the vault now.
            assert!(matches!(state.sync_status, SyncStatus::Syncing));
        });
        if saves {
            app.start_edit(file.mail, "last", cx);
        }
        cx.update(|cx| lock_all(LockReason::Key, cx));
        app.state.read_with(cx, |state, _| {
            assert_eq!(state.has_unpersisted_save_work(), saves);
            let first = &state.syncs_in_flight[&file.path];
            assert!(first.pending.is_none(), "it is still there");
        });
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            let first = &state.syncs_in_flight[&file.path];
            assert!(first.pending.is_none(), "the save brought it back");
        });
    }
}

/// What changed in the vault while the sync had a question is not replaced by
/// the answer.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_to_the_sync_counts_only_for_what_was_asked(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_answer_to_the_sync_counts_only_for_what_was_asked",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("vault.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_three_things(&cloud, cx);
    app.save(cx);
    app.state.update(cx, |state, _| {
        let mail = file.mail.to_string();
        state
            .document_for_test()
            .change_entry(&mail, |draft| draft.username = "meanwhile".to_string())
            .expect("the entry is there");
    });
    assert_eq!(app.answer(Side::Remote, cx), 3);
    app.is_saved(&file, cx);
    for copy in [&file, &cloud] {
        copy.has_the_answer(Side::Remote, "after the answer");
        let kept = username(&copy.saved(), file.mail);
        assert_eq!(kept.as_deref(), Some("meanwhile"));
    }
}

/// An answer to the sync that can't be written stays in the vault and is
/// saved with the next try, and one that is discarded behind the lock leaves
/// both copies as they were.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_to_the_sync_is_kept_until_it_is_written(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_answer_to_the_sync_is_kept_until_it_is_written",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let answered = |name: &str, cx: &mut TestAppContext| {
        let file = app.open(name, cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.change_three_things(&cloud, cx);
        app.save(cx);
        let away = file.path.with_extension("away");
        fs::rename(&file.path, &away).expect("the file moves");
        assert_eq!(app.start_answer(Side::Remote, cx), 3);
        (file, cloud, away)
    };
    let (file, cloud, away) = answered("kept.kdbx", cx);
    cx.run_until_parked();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    app.state.update(cx, |state, _| {
        let vault = state.document_for_test().database();
        assert_eq!(username(vault, file.bank).as_deref(), Some("theirs"));
    });
    fs::rename(&away, &file.path).expect("the file comes back");
    app.save(cx);
    app.is_saved(&file, cx);
    for copy in [&file, &cloud] {
        copy.has_the_answer(Side::Remote, "after the second try");
    }

    let (file, cloud, away) = answered("discarded.kdbx", cx);
    cx.run_until_parked();
    fs::rename(&away, &file.path).expect("the file comes back");
    let before = [file.read(), cloud.read()];
    cx.update(|cx| lock_all(LockReason::Key, cx));
    let gone = app
        .state
        .update(cx, |state, _| state.discard_deferred_saves_and_lock_now());
    assert!(gone, "the first try failed, so it can be given up");
    cx.run_until_parked();
    assert_eq!([file.read(), cloud.read()], before);
}
