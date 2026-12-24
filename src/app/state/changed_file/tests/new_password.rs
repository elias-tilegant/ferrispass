//! A new master password on its way into a file that another program has
//! written. It goes along with the merge or with the answer, or the old one
//! stays, for the file and for the vault alike.

use std::cell::Cell;
use std::rc::Rc;

use super::*;
use crate::app::PasswordChange;
use crate::ui::vm::settings::vault::Facts;

const NEW: &str = "new";

/// The file with the password it has now, and with nothing else.
fn opened(file: &File) -> (&'static str, Database) {
    let with = |password| Database::parse(&file.read(), key(password)).ok();
    match (with(PASSWORD), with(NEW)) {
        (Some(database), None) => (PASSWORD, database),
        (None, Some(database)) => (NEW, database),
        _ => panic!("the file opens with neither"),
    }
}

impl Bench {
    fn start_change(&self, file: &File, cx: &mut TestAppContext) {
        let new = zeroize::Zeroizing::new(NEW.to_string());
        let judge = |_: &str, _: &[&str]| Ok::<_, ()>(());
        self.state
            .update(cx, |state, cx| {
                state.change_master_password(&file.path, PASSWORD, new, &[], judge, cx)
            })
            .expect("it begins");
    }

    fn change_of(&self, file: &File, cx: &TestAppContext) -> PasswordChange {
        let change = self
            .state
            .read_with(cx, |state, _| state.password_change(&file.path));
        change.expect("one was begun")
    }

    fn answer(&self, side: Side, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.set_all_conflict_picks(side, cx);
            state.apply_file_conflict(cx);
        });
        cx.run_until_parked();
    }

    /// The change went through: the vault and the file have the new password
    /// and the same content, and nothing waits any more.
    fn has_the_new_password(&self, file: &File, cx: &mut TestAppContext) -> Database {
        let change = self.change_of(file, cx);
        assert!(matches!(change, PasswordChange::Done { .. }), "{change:?}");
        let (password, saved) = opened(file);
        assert_eq!(password, NEW);
        assert_eq!((self.trouble(cx), self.unsaved(cx)), (None, 0));
        self.state.update(cx, |state, _| {
            assert!(state.key_changes.is_empty() && state.saves_in_flight.is_empty());
            let document = state.document_for_test();
            assert!(document.is_opened_by(NEW) && !document.is_opened_by(PASSWORD));
            let vault = document.database();
            assert!(!has_something_new(vault, &saved), "the file lacks some");
            assert!(!has_something_new(&saved, vault), "the vault lacks some");
        });
        saved
    }

    /// The change failed for `trouble`: the vault has the old password, and
    /// `unsaved` says whether it has something that is not in its file.
    fn has_the_old_password(
        &self,
        file: &File,
        trouble: SaveTrouble,
        unsaved: bool,
        cx: &mut TestAppContext,
    ) {
        assert_eq!(self.change_of(file, cx), PasswordChange::Failed(trouble));
        assert_eq!(self.unsaved(cx), usize::from(unsaved));
        self.state.read_with(cx, |state, _| {
            assert!(state.key_changes.is_empty() && state.saves_in_flight.is_empty());
            let session = state.vault_session_id_for(&file.path);
            // Behind the lock it has none that anybody may ask for.
            if let Some(session) = session {
                let document = state.document_for_session(&file.path, session);
                assert!(document.expect("it is open").is_opened_by(PASSWORD));
                let status = state.save_status_for_session(session);
                let failed = matches!(status, Some(SaveStatus::Failed(_)));
                assert_eq!(failed, unsaved, "{status:?}");
            }
        });
    }
}

/// Bank is saved with "ours", and a program that had the file open from before
/// writes it with "theirs". Nothing says which is newer, and the vault itself
/// has nothing unsaved.
fn overwritten(app: &Bench, name: &str, cx: &mut TestAppContext) -> (File, Vec<u8>) {
    let file = app.open(name, cx);
    let mut theirs = file.saved();
    app.edit(file.bank, "ours", cx);
    let ours = file.saved();
    let bank = ours.entry(file.bank).expect("the entry");
    let at = bank.times.last_modification.expect("a time");
    rename_user(&mut theirs, file.bank, "theirs", at);
    let bytes = file.write(&bytes_of(&theirs, PASSWORD));
    (file, bytes)
}

/// The other program writes at every point of the change, with the old
/// password, which is the only one it knows.
#[gpui::test]
fn a_merge_takes_the_new_password_along(cx: &mut TestAppContext) {
    let app = bench(cx);
    let mut met = 0;
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        app.start_change(&file, cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        let in_time = opened(&file).0 == PASSWORD;
        if in_time {
            met += 1;
            file.change(|theirs| {
                add_entry(theirs, "Theirs");
            });
        }
        cx.run_until_parked();
        let saved = app.has_the_new_password(&file, cx);
        assert_eq!(titles(&saved).contains("Theirs"), in_time, "step {step}");
        app.edit(file.bank, "later", cx);
        let saved = app.has_the_new_password(&file, cx);
        assert_eq!(username(&saved, file.bank).as_deref(), Some("later"));
    }
    assert!(met > 1, "it was never in time");
}

/// Somebody goes on working meanwhile. The file can have the new password
/// before the vault has what came with it, and the next round has to read it.
#[gpui::test]
fn an_edit_during_that_merge_loses_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_change(&file, cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.edit(file.mail, "meanwhile", cx);
        let saved = app.has_the_new_password(&file, cx);
        assert!(titles(&saved).contains("Theirs"), "step {step}");
        assert_eq!(username(&saved, file.mail).as_deref(), Some("meanwhile"));
    }
}

/// The merge is on its way, without the new password, which is typed only
/// now. Nothing else asks for a save after it.
#[gpui::test]
fn a_change_begun_during_a_merge_gets_a_save_of_its_own(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_edit(file.bank, "ours", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.start_change(&file, cx);
        cx.run_until_parked();
        let saved = app.has_the_new_password(&file, cx);
        assert!(titles(&saved).contains("Theirs"), "step {step}");
        assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    }
}

/// The file waits as the other program wrote it, and the save of the answer
/// has the new password in it. It makes no difference whether it was typed
/// before the question or under it.
#[gpui::test]
fn the_answer_takes_the_new_password_along(cx: &mut TestAppContext) {
    let app = bench(cx);
    for (side, stays) in [(Side::Local, "ours"), (Side::Remote, "theirs")] {
        for before in [true, false] {
            let file = app.open(&format!("{stays}-{before}.kdbx"), cx);
            app.change_the_same_thing(&file, cx);
            let theirs = file.read();
            if before {
                app.start_change(&file, cx);
                cx.run_until_parked();
                assert!(app.asks(cx));
            } else {
                app.save(cx);
                assert!(app.asks(cx));
                app.start_change(&file, cx);
                cx.run_until_parked();
            }
            assert_eq!(app.change_of(&file, cx), PasswordChange::Running);
            assert_eq!(file.read(), theirs, "it was not asked for that");
            app.answer(side, cx);
            let saved = app.has_the_new_password(&file, cx);
            assert_eq!(username(&saved, file.bank).as_deref(), Some(stays));
        }
    }
}

/// The answer is in the vault and does not get into the file. The new password
/// has failed with that, and the answer waits with the old one.
#[gpui::test]
fn an_answer_that_is_not_saved_waits_with_the_old_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (file, _) = overwritten(&app, "work.kdbx", cx);
    app.start_change(&file, cx);
    cx.run_until_parked();
    let away = file.path.with_extension("away");
    fs::rename(&file.path, &away).expect("the file moves");
    app.answer(Side::Remote, cx);
    app.has_the_old_password(&file, SaveTrouble::Missing, true, cx);
    fs::rename(&away, &file.path).expect("the file comes back");
    app.save(cx);
    app.is_saved(&file, cx);
    assert_eq!(
        username(&file.saved(), file.bank).as_deref(),
        Some("theirs")
    );
}

/// Whatever takes the question away without an answer ends the change, and
/// says so. If the new password was all that was not in the file, nothing
/// waits for a save after that, and no lock waits either.
#[gpui::test]
fn without_an_answer_the_old_password_stays(cx: &mut TestAppContext) {
    let app = bench(cx);
    type Way = fn(&Bench, &mut TestAppContext);
    let ways: [(&str, Way); 5] = [
        ("later", |app, cx| {
            app.state.update(cx, |state, cx| state.close_overlay(cx));
        }),
        ("another sheet", |app, cx| {
            app.state
                .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
        }),
        ("another vault", |app, cx| {
            let other = app.folder.path().join("other.kdbx");
            app.state
                .update(cx, |state, cx| state.request_password(other, cx));
        }),
        // At once, and not only when the download has ended.
        ("a file from iCloud Drive", |app, cx| {
            let drive = app.folder.path().join("Drive");
            fs::create_dir_all(&drive).expect("a folder");
            crate::sync::icloud::fake_drive::add(&drive);
            let other = drive.join("Other.kdbx");
            fs::write(&other, "a vault").expect("a file");
            app.state.update(cx, |state, cx| {
                state.open_vault_file(other, app.folder.path(), cx);
                assert_eq!(state.overlay, Overlay::Connect);
                assert!(state.key_changes.is_empty(), "it still waits");
                state.close_overlay(cx);
            });
        }),
        ("a lock", |app, cx| app.lock(cx)),
    ];
    let trouble = SaveTrouble::BothChanged;
    for (way, go) in ways {
        for unsaved in [false, true] {
            let name = format!("{way}-{unsaved}.kdbx");
            let (file, theirs) = if unsaved {
                let file = app.open(&name, cx);
                app.change_the_same_thing(&file, cx);
                app.state.update(cx, |state, cx| state.save_async(cx));
                let theirs = file.read();
                (file, theirs)
            } else {
                overwritten(&app, &name, cx)
            };
            app.start_change(&file, cx);
            cx.run_until_parked();
            assert!(app.asks(cx), "{way}");
            go(&app, cx);
            cx.run_until_parked();
            app.has_the_old_password(&file, trouble, unsaved, cx);
            assert_eq!(file.read(), theirs, "{way}");
            app.lock(cx);
            app.state.update(cx, |state, cx| {
                let waits = matches!(state.vault, VaultStatus::LockedPendingSave);
                assert_eq!(waits, unsaved, "{way}");
                if waits {
                    state.discard_deferred_saves_and_lock(cx);
                }
                assert!(matches!(state.vault, VaultStatus::Empty), "{way}");
            });
        }
    }
}

/// Another password, no vault at all, and a program that writes without an
/// end. The file stays the other program's, the vault keeps its password, and
/// nothing is left over that would be tried again or hold up a lock.
#[gpui::test]
fn a_file_nobody_can_merge_with_keeps_its_password(cx: &mut TestAppContext) {
    let app = bench(cx);
    let other_key = |file: &File| file.write(&bytes_of(&file.saved(), "another"));
    let no_vault = |file: &File| file.write(b"no vault");
    type Write<'a> = &'a dyn Fn(&File) -> Vec<u8>;
    let cases: [(SaveTrouble, Write); 2] = [
        (SaveTrouble::OtherKey, &other_key),
        (SaveTrouble::NoVault, &no_vault),
    ];
    for (trouble, write) in cases {
        let file = app.open(&format!("{trouble:?}.kdbx"), cx);
        let theirs = write(&file);
        app.start_change(&file, cx);
        cx.run_until_parked();
        app.has_the_old_password(&file, trouble, false, cx);
        assert_eq!(file.read(), theirs);
    }

    let file = app.open("busy.kdbx", cx);
    let write = |written: usize| {
        file.change(|theirs| {
            add_entry(theirs, &format!("Their {written}"));
        });
    };
    let mut written = 0;
    write(written);
    app.start_change(&file, cx);
    while cx.executor().tick() {
        written += 1;
        write(written);
        assert!(written < 10 * STEPS, "the rounds have no end");
    }
    app.has_the_old_password(&file, SaveTrouble::JustChanged, false, cx);
    let theirs = file.read();
    cx.executor().advance_clock(FIRST_PAUSE * 100);
    cx.run_until_parked();
    assert_eq!(file.read(), theirs, "somebody tried again");
    app.lock(cx);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty));
    });
}

/// A lock at every point of it. It ends by itself, and the file has both sides
/// and the password that is said to be the one.
#[gpui::test]
fn a_lock_in_the_middle_of_it_ends(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_change(&file, cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.lock(cx);
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "step {step}");
        });
        let change = app.change_of(&file, cx);
        assert!(matches!(change, PasswordChange::Done { .. }), "{change:?}");
        let (password, saved) = opened(&file);
        assert_eq!(password, NEW);
        assert!(titles(&saved).contains("Theirs"), "step {step}");
    }
}

/// The same with a question at its end that nobody will see.
#[gpui::test]
fn a_lock_before_the_question_ends_the_change(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let (file, theirs) = overwritten(&app, &format!("{step}.kdbx"), cx);
        app.start_change(&file, cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.lock(cx);
        app.has_the_old_password(&file, SaveTrouble::BothChanged, false, cx);
        assert_eq!(file.read(), theirs, "step {step}");
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "step {step}");
        });
    }
}

/// With a copy in iCloud Drive that another Mac has changed, still with the
/// old password. At the end all of it is in both, with the new one.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_cloud_gets_the_new_password_with_the_merge(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_cloud_gets_the_new_password_with_the_merge",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        cloud.change(|theirs| {
            add_entry(theirs, "Another Mac");
        });
        app.start_change(&file, cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        let in_time = opened(&file).0 == PASSWORD;
        if in_time {
            file.change(|theirs| {
                add_entry(theirs, "KeePassXC");
            });
        }
        cx.run_until_parked();
        cx.executor().advance_clock(FIRST_PAUSE);
        cx.run_until_parked();
        app.edit(file.mail, "ours", cx);
        let saved = app.has_the_new_password(&file, cx);
        let (password, copy) = opened(&cloud);
        assert_eq!(password, NEW, "step {step}");
        for saved in [saved, copy] {
            assert!(titles(&saved).contains("Another Mac"), "step {step}");
            assert_eq!(titles(&saved).contains("KeePassXC"), in_time);
            assert_eq!(username(&saved, file.mail).as_deref(), Some("ours"));
        }
        app.state.update(cx, |state, _| {
            assert!(matches!(state.sync_status, SyncStatus::Synced { .. }));
            let document = state.document_for_test();
            assert!(!document.the_cloud_may_have_an_old_key());
        });
    }
}

/// Where the sync of the vault at `path` stands, in front or not.
fn sync_of(state: &AppState, path: &Path) -> SyncStatus {
    if state.is_active_vault(path) {
        return state.sync_status.clone();
    }
    state.parked[path].sync_status.clone()
}

/// Every way in which a question goes without an answer and the vault stays
/// unlocked.
type Way = fn(&Bench, &mut TestAppContext);
const AWAY: [(&str, Way); 3] = [
    ("later", |app, cx| {
        app.state.update(cx, |state, cx| state.close_overlay(cx));
    }),
    ("another sheet", |app, cx| {
        app.state
            .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
    }),
    ("another vault", |app, cx| {
        let other = app.folder.path().join("other.kdbx");
        app.state
            .update(cx, |state, cx| state.request_password(other, cx));
    }),
];

/// The save before it has left its push to the new password. If that ends
/// without an answer, nobody is told that the cloud has everything, and no
/// sync is started that would only find a file nobody has read. The next save
/// brings it there.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_cloud_is_not_forgotten_without_an_answer(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_cloud_is_not_forgotten_without_an_answer",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for (way, go) in AWAY {
        let file = app.open(&format!("{way}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        let mut theirs = file.saved();
        app.start_edit(file.bank, "ours", cx);
        app.start_change(&file, cx);
        while app.state.read_with(cx, |state, _| {
            state.saves_in_flight[&file.path].pending_session.is_some()
        }) {
            assert!(cx.executor().tick(), "the change did not follow");
        }
        let ours = file.saved();
        let bank = ours.entry(file.bank).expect("the entry");
        let at = bank.times.last_modification.expect("a time");
        rename_user(&mut theirs, file.bank, "theirs", at);
        file.write(&bytes_of(&theirs, PASSWORD));
        let before = cloud.read();
        cx.run_until_parked();
        assert!(app.asks(cx));
        assert_eq!(cloud.read(), before, "it was left to the change");
        go(&app, cx);
        cx.run_until_parked();
        app.has_the_old_password(&file, SaveTrouble::BothChanged, false, cx);
        assert_eq!(cloud.read(), before);
        app.state.read_with(cx, |state, _| {
            let status = sync_of(state, &file.path);
            assert!(matches!(status, SyncStatus::Waiting), "{way}: {status:?}");
        });
        app.state.update(cx, |state, cx| {
            state.close_overlay(cx);
            state.request_password(file.path.clone(), cx);
        });
        app.save(cx);
        assert!(app.asks(cx), "{way}");
        app.answer(Side::Local, cx);
        cx.executor().advance_clock(FIRST_PAUSE);
        cx.run_until_parked();
        assert_eq!(cloud.read(), file.read(), "{way}");
        let bank = username(&file.saved(), file.bank);
        assert_eq!(bank.as_deref(), Some("ours"), "{way}");
        app.state.read_with(cx, |state, _| {
            let status = state.sync_status();
            assert!(matches!(status, SyncStatus::Synced { .. }), "{status:?}");
        });
    }
}

/// The cloud has everything that was saved here. Then a change that ends
/// without an answer leaves the sync as it was, also if a sync had stopped for
/// the question.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_question_that_goes_leaves_a_vault_in_sync_alone(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_question_that_goes_leaves_a_vault_in_sync_alone",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for (way, go) in AWAY {
        for waits in [false, true] {
            let file = app.open(&format!("{way}-{waits}.kdbx"), cx);
            let cloud = app.connect(&file, drive.path(), cx);
            let mut theirs = file.saved();
            app.edit(file.bank, "ours", cx);
            let ours = file.saved();
            assert_eq!(cloud.read(), file.read(), "it is in sync");
            let bank = ours.entry(file.bank).expect("the entry");
            let at = bank.times.last_modification.expect("a time");
            rename_user(&mut theirs, file.bank, "theirs", at);
            file.write(&bytes_of(&theirs, PASSWORD));
            app.start_change(&file, cx);
            cx.run_until_parked();
            assert!(app.asks(cx), "{way}");
            if waits {
                cloud.change(|theirs| {
                    add_entry(theirs, "Another Mac");
                });
                app.state.update(cx, |state, cx| {
                    let session = state.sync_session_for(&file.path).expect("it is synced");
                    let etag = "of the other Mac".to_string();
                    let copy = cloud.read();
                    state.handle_remote_conflict_for(&file.path, session, copy, etag, true, cx);
                });
                cx.run_until_parked();
                let status = app
                    .state
                    .read_with(cx, |state, _| state.sync_status.clone());
                assert!(matches!(status, SyncStatus::Waiting), "{status:?}");
            }
            go(&app, cx);
            cx.run_until_parked();
            app.has_the_old_password(&file, SaveTrouble::BothChanged, false, cx);
            app.state.read_with(cx, |state, _| {
                let status = sync_of(state, &file.path);
                let is_as_before = match status {
                    SyncStatus::Synced { .. } => !waits,
                    SyncStatus::Idle => waits,
                    _ => false,
                };
                assert!(is_as_before, "{way}, {waits}: {status:?}");
            });
            app.state.update(cx, |state, cx| {
                state.close_overlay(cx);
            });
        }
    }

    // The same without a question: with that file nobody can merge.
    let file = app.open("other key.kdbx", cx);
    app.connect(&file, drive.path(), cx);
    file.write(&bytes_of(&file.saved(), "another"));
    app.start_change(&file, cx);
    cx.run_until_parked();
    app.has_the_old_password(&file, SaveTrouble::OtherKey, false, cx);
    app.state.read_with(cx, |state, _| {
        let status = state.sync_status();
        assert!(matches!(status, SyncStatus::Idle), "{status:?}");
    });
}

impl Bench {
    /// A second session of `file`, behind the lock, as it is in the file now.
    fn hold_another(&self, file: &File, cx: &mut TestAppContext) -> VaultSessionId {
        let again = KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
        self.state.update(cx, |state, _| {
            let other = VaultSessionId::next();
            let session = DeferredSaveSession {
                path: file.path.clone(),
                document: Box::new(again),
                save_status: SaveStatus::Idle,
            };
            state.deferred_lock_sessions.insert(other, session);
            state.mark_vault_session_unpersisted(other);
            other
        })
    }

    /// The second session is of no use any more: a file with a new password
    /// is closed to it. A lock has waited for nothing else.
    fn the_other_one_goes(
        &self,
        other: VaultSessionId,
        locks: bool,
        when: &str,
        cx: &mut TestAppContext,
    ) {
        self.state.update(cx, |state, _| {
            state.mark_vault_session_persisted(other);
            state.finish_deferred_lock_if_ready();
            let is_locked = matches!(state.vault, VaultStatus::Empty);
            assert_eq!(is_locked, locks, "{when}");
        });
    }

    /// What a page about the vault has drawn last of the change. It draws
    /// when it is told that there is something new.
    fn page_of(&self, file: &File, cx: &mut TestAppContext) -> Rc<Cell<Option<PasswordChange>>> {
        let page = Rc::new(Cell::new(None));
        let (path, drawn) = (file.path.clone(), page.clone());
        cx.update(|cx| {
            cx.observe(&self.state, move |state, cx| {
                drawn.set(state.read(cx).password_change(&path));
            })
            .detach();
        });
        page
    }

    /// The change has come to its end, and what is said about it is so.
    fn is_settled(&self, file: &File, when: &str, cx: &mut TestAppContext) {
        let change = self.change_of(file, cx);
        self.state.read_with(cx, |state, _| {
            assert!(state.key_changes.is_empty(), "{when}: {change:?}");
        });
        let has_the_new_one = opened(file).0 == NEW;
        match change {
            PasswordChange::Done { .. } => assert!(has_the_new_one, "{when}"),
            PasswordChange::Failed(_) => assert!(!has_the_new_one, "{when}"),
            PasswordChange::Running => panic!("{when}: it goes on for ever"),
        }
    }
}

/// Somebody's answer cannot be put in while another session of the file is
/// just writing a new password. That save is not theirs to end: it goes
/// through, and its vault has the password the file has.
#[gpui::test]
fn an_answer_that_fails_leaves_another_save_alone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert!(app.asks(cx));
    let other = app.hold_another(&file, cx);
    app.state.update(cx, |state, cx| {
        let document = state.document_for_session(&file.path, other);
        let new = document.expect("just held").new_key(NEW);
        state.start_key_change(&file.path, other, new, NEW.to_string().into());
        state.start_save(file.path.clone(), other, true, cx);
        let conflict = state.file_conflict.as_mut().expect("a question");
        let report = Arc::get_mut(&mut conflict.report).expect("nobody else has it");
        report.conflicts[0].id = "no entry".into();
        state.apply_file_conflict(cx);
    });
    cx.run_until_parked();
    assert_eq!(opened(&file).0, NEW, "it was written");
    app.is_settled(&file, "after the other save", cx);
    // Here the changes still wait.
    assert_eq!(app.trouble(cx), Some(SaveTrouble::ChangedElsewhere));
    assert_eq!(app.unsaved(cx), 1);
}

/// A save, or a merge, that comes back and finds its slot gone. Whatever
/// happened to that: the file has the new password or it has not, and the
/// vault goes with the file.
#[cfg(unix)]
#[gpui::test]
fn a_save_without_its_slot_settles_the_password(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = bench(cx);
    let folder = |mode| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    };
    let mut ends = BTreeSet::new();
    for merges in [false, true] {
        for works in [true, false] {
            for step in 0..STEPS {
                let when = format!("{merges}-{works}-{step}");
                let file = app.open(&format!("{when}.kdbx"), cx);
                let page = app.page_of(&file, cx);
                app.edit(file.bank, "earlier", cx);
                if merges {
                    file.change(|theirs| {
                        add_entry(theirs, "Theirs");
                    });
                }
                app.start_change(&file, cx);
                if !works {
                    folder(0o500);
                }
                for _ in 0..step {
                    cx.executor().tick();
                }
                app.state
                    .update(cx, |state, _| state.saves_in_flight.remove(&file.path));
                cx.run_until_parked();
                folder(0o700);
                app.is_settled(&file, &when, cx);
                assert_eq!(page.get(), Some(app.change_of(&file, cx)), "{when}");
                let (password, _) = opened(&file);
                app.state.update(cx, |state, _| {
                    assert!(state.document_for_test().is_opened_by(password), "{when}");
                });
                ends.insert((merges, password));
            }
        }
    }
    assert_eq!(ends.len(), 4, "each with both ends: {ends:?}");
}

/// The vault is gone from memory in the middle of it, and no lock has ended
/// the change. Somebody can still ask for another save of it.
#[gpui::test]
fn a_change_whose_vault_is_gone_has_an_end(cx: &mut TestAppContext) {
    let app = bench(cx);
    for merges in [false, true] {
        for step in 0..STEPS {
            let when = format!("{merges}-{step}");
            let file = app.open(&format!("{when}.kdbx"), cx);
            let page = app.page_of(&file, cx);
            let again = KeePassRepository::open_with_password(&file.path, PASSWORD);
            let again = again.expect("it opens");
            if merges {
                file.change(|theirs| {
                    add_entry(theirs, "Theirs");
                });
            }
            app.start_change(&file, cx);
            for _ in 0..step {
                cx.executor().tick();
            }
            app.state.update(cx, |state, cx| {
                let gone = state.active_vault_session_id.expect("it is open");
                state.open_for_test(file.path.clone(), again);
                state.start_save(file.path.clone(), gone, false, cx);
            });
            cx.run_until_parked();
            app.is_settled(&file, &when, cx);
            assert_eq!(page.get(), Some(app.change_of(&file, cx)), "{when}");
        }
    }

    // While it waits for the save of another session.
    let file = app.open("queued.kdbx", cx);
    let again = KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
    let other = app.hold_another(&file, cx);
    app.state.update(cx, |state, cx| {
        state.start_save(file.path.clone(), other, false, cx);
    });
    app.start_change(&file, cx);
    app.state.update(cx, |state, _| {
        state.open_for_test(file.path.clone(), again);
    });
    cx.run_until_parked();
    app.is_settled(&file, "queued", cx);

    // While somebody is asked.
    let (file, _) = overwritten(&app, "asked.kdbx", cx);
    let again = KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
    app.start_change(&file, cx);
    cx.run_until_parked();
    assert!(app.asks(cx));
    app.state.update(cx, |state, _| {
        state.open_for_test(file.path.clone(), again);
    });
    app.answer(Side::Local, cx);
    app.is_settled(&file, "asked", cx);
}

/// The change failed because another program has given the file another key.
/// The page of the locked vault sends people to that one, but not while
/// changes wait behind the lock: they come back with the key from before.
#[gpui::test]
fn the_page_names_no_key_that_does_not_fit(cx: &mut TestAppContext) {
    let app = bench(cx);
    for (unsaved, ends) in [
        (
            false,
            "Unlock the vault with the password or key file it has now.",
        ),
        (
            true,
            "Unlock the vault to see your changes, or discard them.",
        ),
    ] {
        let file = app.open(&format!("{unsaved}.kdbx"), cx);
        file.write(&bytes_of(&file.saved(), "another"));
        if unsaved {
            app.start_edit(file.bank, "ours", cx);
            cx.run_until_parked();
        }
        app.start_change(&file, cx);
        cx.run_until_parked();
        app.state.update(cx, |state, cx| {
            assert_eq!(state.lock_vault(cx), !unsaved);
            assert_eq!(state.held_key(&file.path).is_some(), unsaved);
        });
        let page = cx.update(|cx| Facts::read(&file.path, &app.state, cx).page());
        let said = page.unlock.expect("it is locked").result;
        let said = said.expect("it says what became of the change");
        assert!(said.text.ends_with(ends), "{said:?}");
    }
}

/// The change begins while a save or a merge of the vault runs, and then
/// another session of the file asks for a save. The change comes after that
/// and is not forgotten, also if the first save fails or a lock comes.
#[cfg(unix)]
#[gpui::test]
fn a_change_keeps_its_turn_when_another_session_asks(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = bench(cx);
    let folder = |mode| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    };
    for merges in [false, true] {
        for (works, locks) in [(true, false), (true, true), (false, false)] {
            for step in 0..STEPS {
                let when = format!("{merges}-{works}-{locks}-{step}");
                let file = app.open(&format!("{when}.kdbx"), cx);
                app.edit(file.bank, "earlier", cx);
                if merges {
                    file.change(|theirs| {
                        add_entry(theirs, "Theirs");
                    });
                }
                let other = app.hold_another(&file, cx);
                if !works {
                    folder(0o500);
                }
                app.start_edit(file.mail, "first", cx);
                for _ in 0..step {
                    cx.executor().tick();
                }
                app.start_change(&file, cx);
                app.state.update(cx, |state, cx| {
                    state.start_save(file.path.clone(), other, false, cx);
                    if locks {
                        assert!(!state.lock_vault(cx), "{when}: it waits");
                    }
                });
                folder(0o700);
                cx.run_until_parked();
                app.is_settled(&file, &when, cx);
                if works {
                    assert_eq!(opened(&file).0, NEW, "{when}");
                }
                app.the_other_one_goes(other, locks, &when, cx);
            }
        }
    }
}

/// The same behind the save of another session, when that one or a third one
/// asks for a save after the change. A merge takes along what its own session
/// has asked for, so that nobody waits behind it when it ends.
#[gpui::test]
fn a_change_keeps_its_turn_behind_the_saves_of_others(cx: &mut TestAppContext) {
    let app = bench(cx);
    for merges in [false, true] {
        for asks_again in [false, true] {
            for step in 0..STEPS {
                let when = format!("{merges}-{asks_again}-{step}");
                let file = app.open(&format!("{when}.kdbx"), cx);
                let page = app.page_of(&file, cx);
                let first = app.hold_another(&file, cx);
                let last = if asks_again {
                    first
                } else {
                    app.hold_another(&file, cx)
                };
                if merges {
                    file.change(|theirs| {
                        add_entry(theirs, "Theirs");
                    });
                }
                app.state.update(cx, |state, cx| {
                    state.start_save(file.path.clone(), first, false, cx);
                });
                for _ in 0..step {
                    cx.executor().tick();
                }
                app.start_change(&file, cx);
                app.state.update(cx, |state, cx| {
                    state.start_save(file.path.clone(), last, false, cx);
                });
                cx.run_until_parked();
                app.is_settled(&file, &when, cx);
                assert_eq!(opened(&file).0, NEW, "{when}");
                assert_eq!(page.get(), Some(app.change_of(&file, cx)), "{when}");
                for other in [first, last] {
                    app.the_other_one_goes(other, false, &when, cx);
                }
            }
        }
    }
}

/// A change is to reach the cloud as well. Another session of the file cannot
/// read it any more: it asks for a save, fails, and has asked once more
/// meanwhile, in the place the change had.
#[gpui::test]
fn a_change_that_lost_its_place_reaches_the_cloud(cx: &mut TestAppContext) {
    use crate::sync::auth::AccessToken;
    use crate::sync::config::{SyncConfig, local_revision};
    use crate::sync::test_cloud::TestCloud;

    let app = bench(cx);
    let mut met = 0;
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        let other = app.hold_another(&file, cx);
        let copy = file.read();
        let mut config = SyncConfig::new_icloud(
            file.path.clone(),
            "/nowhere/personal.kdbx".into(),
            "not a bookmark".into(),
            local_revision(&copy),
        );
        config.last_etag = local_revision(&copy);
        let cloud = TestCloud::with(copy);
        app.state.update(cx, |state, _| {
            state.sync = Some(SyncBinding {
                config,
                access_token: AccessToken::provider_placeholder(),
            });
            state.sync_status = SyncStatus::Idle;
        });
        app.start_change(&file, cx);
        cx.run_until_parked();
        assert!(Database::parse(&cloud.copy(), key(NEW)).is_ok(), "{step}");

        let ask = |cx: &mut TestAppContext| {
            app.state.update(cx, |state, cx| {
                state.start_save(file.path.clone(), other, false, cx);
            });
        };
        ask(cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        let it_still_tries = app.state.read_with(cx, |state, _| {
            let running = state.saves_in_flight.get(&file.path);
            running.is_some_and(|running| running.owner == other)
        });
        if !it_still_tries {
            break;
        }
        met += 1;
        let back = zeroize::Zeroizing::new(PASSWORD.to_string());
        let judge = |_: &str, _: &[&str]| Ok::<_, ()>(());
        let begun = app.state.update(cx, |state, cx| {
            state.change_master_password(&file.path, NEW, back, &[], judge, cx)
        });
        begun.expect("it begins");
        ask(cx);
        cx.run_until_parked();
        assert_eq!(opened(&file).0, PASSWORD, "{step}");
        let in_the_cloud = Database::parse(&cloud.copy(), key(PASSWORD));
        assert!(in_the_cloud.is_ok(), "{step}: the copy has the old one");
        app.the_other_one_goes(other, false, &step.to_string(), cx);
    }
    assert!(met > 2, "{met}");
}

/// Whatever it was that took its place: a change nobody writes is found when
/// the next save of the file ends, also when nobody waits behind that one.
#[gpui::test]
fn a_change_without_a_place_is_found(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let other = app.hold_another(&file, cx);
    app.state.update(cx, |state, cx| {
        state.start_save(file.path.clone(), other, false, cx);
    });
    app.start_change(&file, cx);
    app.state.update(cx, |state, _| {
        let running = state.saves_in_flight.get_mut(&file.path);
        let waits = running.and_then(|running| running.pending_session.take());
        assert!(waits.is_some_and(|waits| waits != other));
    });
    cx.run_until_parked();
    app.is_settled(&file, "found", cx);
    assert_eq!(opened(&file).0, NEW);
    app.the_other_one_goes(other, false, "found", cx);
}

/// Somebody changes the password while a merge is written, and locks right
/// after that. The change still gets into the file, and then the lock ends.
#[gpui::test]
fn a_lock_waits_for_a_change_behind_a_merge(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let when = format!("{step}");
        let file = app.open(&format!("{when}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_edit(file.bank, "ours", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.start_change(&file, cx);
        app.state.update(cx, |state, cx| state.lock_vault(cx));
        cx.run_until_parked();
        app.is_settled(&file, &when, cx);
        assert_eq!(opened(&file).0, NEW, "{when}");
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "{when}");
        });
    }
}

/// Whoever puts the vaults behind the lock without asking first whether there
/// is anything to save.
#[gpui::test]
fn nothing_waits_behind_the_lock_for_a_question(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (file, _) = overwritten(&app, "work.kdbx", cx);
    app.start_change(&file, cx);
    cx.run_until_parked();
    assert!(app.asks(cx));
    app.state.update(cx, |state, _| {
        state.quarantine_sessions_for_deferred_lock();
        assert!(!state.has_unpersisted_save_work());
        assert!(state.deferred_lock_sessions.is_empty(), "nothing waits");
    });
    app.is_settled(&file, "behind the lock", cx);
}
