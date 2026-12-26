//! Real files in a folder of the test, and a second writer that changes them
//! as KeePassXC or a cloud folder does: without asking, between our read and
//! our write.

use std::collections::BTreeSet;
use std::fs;

use chrono::{Duration, NaiveDateTime};
use gpui::{AnyWindowHandle, EmptyView, Entity, TestAppContext, WindowVisibility};
use keepass::DatabaseKey;
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{EntryId, GroupId, Times, Value, fields};
use tempfile::TempDir;

use super::*;
use crate::app::actions::MainWindow;
use crate::app::read::VaultSession;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::services::save_retry::FIRST_PAUSE;
use crate::app::share_state_for_test;
use crate::app::unlock::failure::UnlockFailure;
use crate::app::unlock::held::{self, Unlocked};
use crate::keepass::{EntryField, KeePassRepository};
use crate::ui::windows::panel::tests::run_in_own_home;

mod answer;
mod given_up;
mod icons;
mod in_the_window;
#[cfg(target_os = "macos")]
mod interrupted;
mod new_password;
#[cfg(target_os = "macos")]
mod since_the_last_sync;
mod while_it_settles;

const PASSWORD: &str = "pw";

/// More steps than one save with all its rounds takes.
const STEPS: usize = 25;

struct Bench {
    state: Entity<AppState>,
    /// A question comes up only where somebody can see it.
    main: AnyWindowHandle,
    _session: FakeSessionLock,
    folder: TempDir,
}

/// A vault of a hundred days ago: two entries to change, one with an
/// attachment, and an entry and a folder to delete.
struct File {
    path: PathBuf,
    bank: EntryId,
    mail: EntryId,
    papers: EntryId,
    old_entry: EntryId,
    old_folder: GroupId,
}

fn long_ago() -> NaiveDateTime {
    Times::now() - Duration::days(100)
}

fn an_hour_ago() -> NaiveDateTime {
    Times::now() - Duration::hours(1)
}

fn bench(cx: &mut TestAppContext) -> Bench {
    let state = cx.new(|_| AppState::default());
    let session = cx.update(|cx| {
        let session = FakeSessionLock::install(cx);
        share_state_for_test(cx, state.clone());
        session
    });
    let main = cx.add_window(|_, _| EmptyView).into();
    cx.update(|cx| cx.set_global(MainWindow(main)));
    cx.run_until_parked();
    Bench {
        state,
        main,
        _session: session,
        folder: tempfile::tempdir().expect("a folder for the vaults"),
    }
}

fn key(password: &str) -> DatabaseKey {
    DatabaseKey::new().with_password(password)
}

fn bytes_of(database: &Database, password: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    database.save(&mut bytes, key(password)).expect("the bytes");
    bytes
}

fn add_entry(database: &mut Database, title: &str) -> EntryId {
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected(fields::TITLE, title);
    entry.set_unprotected(fields::USERNAME, "before");
    entry.times.last_modification = Some(long_ago());
    entry.times.location_changed = Some(long_ago());
    entry.id()
}

/// The way another program changes an entry: the earlier version goes into
/// its history.
fn rename_user(database: &mut Database, entry: EntryId, username: &str, at: NaiveDateTime) {
    let mut entry = database.entry_mut(entry).expect("the entry");
    crate::keepass::archive(&mut entry);
    entry.set_unprotected(fields::USERNAME, username);
    entry.times.last_modification = Some(at);
}

impl Bench {
    fn new_file(&self, name: &str) -> File {
        let mut database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let [bank, mail, papers, old_entry] =
            ["Bank", "Mail", "Papers", "Old entry"].map(|title| add_entry(&mut database, title));
        database
            .entry_mut(papers)
            .expect("the entry")
            .add_attachment("scan.pdf", Value::Unprotected(b"scan".to_vec()));
        let old_folder = {
            let mut root = database.root_mut();
            let mut folder = root.add_group();
            folder.name = "Old".to_string();
            folder.times.last_modification = Some(long_ago());
            folder.times.location_changed = Some(long_ago());
            folder.id()
        };
        let path = self.folder.path().join(name);
        fs::write(&path, bytes_of(&database, PASSWORD)).expect("the vault file");
        File {
            path,
            bank,
            mail,
            papers,
            old_entry,
            old_folder,
        }
    }

    /// A new vault file, unlocked and in front.
    fn open(&self, name: &str, cx: &mut TestAppContext) -> File {
        let file = self.new_file(name);
        let document =
            KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
        self.state.update(cx, |state, cx| {
            state.open_for_test(file.path.clone(), document);
            cx.notify();
        });
        cx.run_until_parked();
        file
    }

    /// An edit in the vault in front, with its save on the way.
    fn start_edit(&self, entry: EntryId, username: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state
                .document_for_test()
                .change_entry(&entry.to_string(), |draft| {
                    draft.username = username.to_string();
                })
                .expect("the entry is there");
            state.save_async(cx);
        });
    }

    fn edit(&self, entry: EntryId, username: &str, cx: &mut TestAppContext) {
        self.start_edit(entry, username, cx);
        cx.run_until_parked();
    }

    /// Bank is changed here and by the other program, and nothing says which
    /// is newer: both have the time that comes back.
    fn change_the_same_thing(&self, file: &File, cx: &mut TestAppContext) -> NaiveDateTime {
        let here = self.state.update(cx, |state, _| {
            let document = state.document_for_test();
            document
                .change_entry(&file.bank.to_string(), |draft| {
                    draft.username = "ours".to_string();
                })
                .expect("the entry is there");
            let entry = document.database().entry(file.bank).expect("the entry");
            entry.times.last_modification.expect("a time")
        });
        file.change(|theirs| rename_user(theirs, file.bank, "theirs", here));
        here
    }

    /// Bank, the folder and the name of the vault are changed on both sides in
    /// the same second.
    fn change_three_things(&self, file: &File, cx: &mut TestAppContext) {
        let at = self.change_the_same_thing(file, cx);
        let rename = |database: &mut Database, name: &str| {
            let mut folder = database.group_mut(file.old_folder).expect("the folder");
            folder.name = name.to_string();
            folder.times.last_modification = Some(at);
            database.meta.database_name = Some(name.to_string());
            database.meta.database_name_changed = Some(at);
        };
        self.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let mut ours = document.database().clone();
            rename(&mut ours, "ours");
            let ours = DecodedDatabase::new(ours, document.known_icons());
            document.replace_database(ours);
        });
        file.change(|theirs| rename(theirs, "theirs"));
    }

    fn save(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| state.save_on_request(cx));
        cx.run_until_parked();
    }

    fn lock(&self, cx: &mut TestAppContext) {
        cx.update(|cx| lock_all(LockReason::Key, cx));
        cx.run_until_parked();
    }

    /// Syncs the vault in front with a copy of `file` in iCloud Drive, for
    /// which `drive` stands in.
    #[cfg(target_os = "macos")]
    fn connect(&self, file: &File, drive: &Path, cx: &mut TestAppContext) -> File {
        use crate::sync::{config::SyncConfig, icloud};

        icloud::fake_drive::add(drive);
        let cloud = drive.join(file.path.file_name().expect("a name"));
        let synced = file.read();
        fs::write(&cloud, &synced).expect("the copy in the cloud");
        let bookmark = icloud::create_bookmark(&cloud).expect("a bookmark");
        let revision = icloud::revision(&synced);
        let config = SyncConfig::new_icloud(file.path.clone(), cloud.clone(), bookmark, revision);
        self.state.update(cx, |state, _| {
            state.sync = Some(SyncBinding {
                config,
                access_token: AccessToken {
                    access_token: String::new(),
                    refresh_token: String::new(),
                    expires_at: std::time::SystemTime::now(),
                },
            });
            state.sync_status = SyncStatus::Idle;
        });
        File {
            path: cloud,
            ..*file
        }
    }

    /// A new vault whose save has failed once, so that its changes can be
    /// given up. The other program has written the file since, and a lock has
    /// just started the save that merges. With it comes what the file holds.
    fn lock_over_a_merge(&self, name: &str, cx: &mut TestAppContext) -> (File, Vec<u8>) {
        let file = self.open(name, cx);
        let away = file.path.with_extension("away");
        fs::rename(&file.path, &away).expect("the file moves");
        self.edit(file.bank, "ours", cx);
        fs::rename(&away, &file.path).expect("the file comes back");
        let theirs = file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        cx.update(|cx| lock_all(LockReason::Key, cx));
        (file, theirs)
    }

    fn trouble(&self, cx: &mut TestAppContext) -> Option<SaveTrouble> {
        self.state.read_with(cx, |state, _| state.save_trouble())
    }

    fn asks(&self, cx: &mut TestAppContext) -> bool {
        self.state
            .read_with(cx, |state, _| state.file_conflict().is_some())
    }

    fn unsaved(&self, cx: &mut TestAppContext) -> usize {
        self.state
            .read_with(cx, |state, _| state.unsaved_vaults().len())
    }

    /// Types `password` on the lock screen that is up.
    fn unlock(&self, password: &str, cx: &mut TestAppContext) -> bool {
        let state = &self.state;
        let (path, keyfile) = state.read_with(cx, |state, _| match &state.vault {
            VaultStatus::AwaitingPassword { path, keyfile, .. } => (path.clone(), keyfile.clone()),
            other => panic!("no lock screen: {other:?}"),
        });
        let held = state.read_with(cx, |state, _| state.held_key(&path));
        state.update(cx, |state, cx| state.begin_open(path.clone(), cx));
        let password = zeroize::Zeroizing::new(password.to_string());
        let result = held::open(&path, password, keyfile.as_deref(), held);
        let result = result.map_err(|refusal| refusal.failure);
        let opened = state.update(cx, |state, cx| state.finish_open_attempt(path, result, cx));
        cx.run_until_parked();
        opened
    }

    fn unlock_failure(&self, cx: &mut TestAppContext) -> Option<UnlockFailure> {
        self.state.read_with(cx, |state, _| match &state.vault {
            VaultStatus::AwaitingPassword { error, .. } => *error,
            other => panic!("no lock screen: {other:?}"),
        })
    }

    /// Everything is through, and the vault is what the file has.
    fn is_saved(&self, file: &File, cx: &mut TestAppContext) {
        assert_eq!(self.trouble(cx), None);
        assert_eq!(self.unsaved(cx), 0);
        self.state.update(cx, |state, _| {
            assert_eq!(state.save_status(), &SaveStatus::Saved);
            assert!(state.saves_in_flight.is_empty());
            let vault = state.document_for_test();
            assert!(vault.is_in_file(), "the editor would call it unsaved");
            let vault = vault.database();
            let saved = file.saved();
            assert_eq!(titles(vault), titles(&saved));
            for id in [file.bank, file.mail] {
                assert_eq!(username(vault, id), username(&saved, id));
            }
        });
    }
}

impl File {
    fn read(&self) -> Vec<u8> {
        fs::read(&self.path).expect("the file")
    }

    fn saved(&self) -> Database {
        Database::parse(&self.read(), key(PASSWORD)).expect("it opens")
    }

    /// The other program opens the file, changes it and writes it.
    fn change(&self, change: impl FnOnce(&mut Database)) -> Vec<u8> {
        let mut theirs = self.saved();
        change(&mut theirs);
        self.write(&bytes_of(&theirs, PASSWORD))
    }

    fn write(&self, bytes: &[u8]) -> Vec<u8> {
        fs::write(&self.path, bytes).expect("the other program writes");
        bytes.to_vec()
    }
}

fn titles(database: &Database) -> BTreeSet<String> {
    let entries = database.iter_all_entries();
    let entries = entries.filter_map(|entry| entry.get_title().map(str::to_string));
    let folders = database.iter_all_groups();
    entries
        .chain(folders.map(|folder| folder.name.clone()))
        .collect()
}

fn username(database: &Database, entry: EntryId) -> Option<String> {
    let entry = database.entry(entry)?;
    entry.get_username().map(str::to_string)
}

/// Folders are moved on both sides, each as far as a vault allows. Together
/// they are nested deeper than any vault can be, and one like that would never
/// be saved again.
#[gpui::test]
fn folders_moved_on_both_sides_are_never_too_deep_to_save(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let mut chains = Vec::new();
    file.change(|theirs| {
        for _ in 0..3 {
            let mut chain = vec![theirs.root().id()];
            for depth in 0..50 {
                let mut above = theirs.group_mut(chain[depth]).expect("the folder");
                let mut folder = above.add_group();
                folder.times.location_changed = Some(long_ago());
                chain.push(folder.id());
            }
            chains.push(chain.split_off(1));
        }
    });
    app.edit(file.bank, "with the folders", cx);
    app.is_saved(&file, cx);

    app.state.update(cx, |state, _| {
        let [folder, target] = [chains[0][0], chains[1][49]].map(|id| id.to_string());
        let moved = state.document_for_test().move_group(&folder, &target);
        moved.expect("a hundred deep");
    });
    file.change(|theirs| {
        let mut folder = theirs.group_mut(chains[1][0]).expect("the folder");
        folder.move_to(chains[2][49]).expect("a hundred deep");
        folder.times.location_changed = Some(an_hour_ago());
    });
    app.edit(file.bank, "ours", cx);
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert!(chains.iter().flatten().all(|id| saved.group(*id).is_some()));
}

/// An entry, a folder, a deletion and an attachment that only one side has,
/// from both sides, and a change of a different entry each.
#[gpui::test]
fn what_only_one_side_has_stays(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let root = document.database().root().id().to_string();
        // A copy with the attachment, and only the copy stays.
        let papers = file.papers.to_string();
        document.duplicate_entry(&papers, " here").expect("a copy");
        document.delete_entry_permanent(&papers).expect("deleted");
        document
            .create_group(&root, "Folder here")
            .expect("a folder");
    });
    file.change(|theirs| {
        add_entry(theirs, "New elsewhere");
        rename_user(theirs, file.mail, "theirs", an_hour_ago());
        let mut mail = theirs.entry_mut(file.mail).expect("the entry");
        mail.add_attachment("letter.pdf", Value::Unprotected(b"letter".to_vec()));
        let folder = {
            let mut root = theirs.root_mut();
            let mut folder = root.add_group();
            folder.name = "Folder elsewhere".to_string();
            folder.id()
        };
        let mut folder = theirs.group_mut(folder).expect("the folder");
        let mut inside = folder.add_entry();
        inside.set_unprotected(fields::TITLE, "Inside elsewhere");
        let mut gone = theirs.entry_mut(file.old_entry).expect("the entry");
        // The way of another program, not of the app.
        #[allow(clippy::disallowed_methods)]
        gone.track_changes().remove();
        let old = theirs.group_mut(file.old_folder).expect("the folder");
        old.remove();
        let old = file.old_folder.uuid();
        theirs.deleted_objects.insert(old, Some(Times::now()));
    });
    app.edit(file.bank, "ours", cx);

    app.is_saved(&file, cx);
    let saved = file.saved();
    let expected = [
        "",
        "Bank",
        "Mail",
        "Papers here",
        "Folder here",
        "New elsewhere",
        "Folder elsewhere",
        "Inside elsewhere",
    ];
    assert_eq!(titles(&saved), expected.map(str::to_string).into());
    assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    assert_eq!(username(&saved, file.mail).as_deref(), Some("theirs"));
    let attached = |title: &str, name: &str| {
        let entry = saved
            .iter_all_entries()
            .find(|it| it.get_title() == Some(title));
        let entry = entry.expect("the entry");
        let attachment = entry.attachment_by_name(name).expect("the attachment");
        attachment.data.get().clone()
    };
    assert_eq!(attached("Mail", "letter.pdf"), b"letter");
    assert_eq!(attached("Papers here", "scan.pdf"), b"scan");

    // One quiet sentence, once, and nothing to decide.
    app.state.update(cx, |state, _| {
        assert_eq!(state.overlay(), &Overlay::None);
        assert_eq!(state.take_merged_files(), ["work.kdbx"]);
        assert!(state.take_merged_files().is_empty());
    });
    // The next save is an ordinary one.
    app.edit(file.bank, "again", cx);
    app.is_saved(&file, cx);
    assert_eq!(titles(&file.saved()).len(), expected.len());
    app.state.update(cx, |state, _| {
        assert!(state.take_merged_files().is_empty());
    });
}

/// Both changed the same entry at different times. The later one stands, and
/// the other is one of its earlier versions.
#[gpui::test]
fn the_later_change_stands_and_the_other_is_an_earlier_version(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.change(|theirs| rename_user(theirs, file.bank, "theirs", an_hour_ago()));
    app.edit(file.bank, "ours", cx);
    app.is_saved(&file, cx);
    assert!(!app.asks(cx));
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    let entry = saved.entry(file.bank).expect("the entry");
    let earlier = entry.history.as_ref().expect("a history").get_entries();
    let earlier: Vec<_> = earlier.iter().filter_map(|it| it.get_username()).collect();
    assert!(earlier.contains(&"theirs"), "{earlier:?}");
}

/// The other program writes once more, at every point of a save that merges.
/// Whatever it wrote is in the file at the end, without waiting for a timer.
#[gpui::test]
fn a_write_in_between_starts_the_round_again(cx: &mut TestAppContext) {
    let app = bench(cx);
    let mut met = 0;
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "First");
        });
        app.start_edit(file.bank, "ours", cx);
        for _ in 0..step {
            met += usize::from(cx.executor().tick());
        }
        file.change(|theirs| {
            add_entry(theirs, "Second");
        });
        cx.run_until_parked();
        // After our last write it is no part of this save any more.
        let saved = file.saved();
        for title in ["First", "Second"] {
            assert!(titles(&saved).contains(title), "{title}, step {step}");
        }
        if app
            .state
            .read_with(cx, |state, _| state.save_trouble())
            .is_some()
        {
            panic!("not saved, step {step}");
        }
    }
    assert!(met > STEPS, "the steps were none");
}

/// A program that never stops writing ends the save as a failed one, and
/// nothing of either side is lost. Once it stops, the timer brings both
/// together.
#[gpui::test]
fn a_file_that_keeps_changing_waits_for_the_timer(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let write = |written: usize| {
        file.change(|theirs| {
            add_entry(theirs, &format!("Their {written}"));
        });
    };
    let mut written = 0;
    write(written);
    app.start_edit(file.bank, "ours", cx);
    while cx.executor().tick() {
        written += 1;
        write(written);
        assert!(written < 10 * STEPS, "the rounds have no end");
    }
    assert_eq!(app.trouble(cx), Some(SaveTrouble::JustChanged));
    assert_eq!(app.unsaved(cx), 1);
    let theirs = titles(&file.saved());
    assert!(theirs.contains(&format!("Their {written}")));
    assert_ne!(username(&file.saved(), file.bank).as_deref(), Some("ours"));

    cx.executor().advance_clock(FIRST_PAUSE);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(titles(&file.saved()), theirs);
    assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
}

/// Somebody goes on working while the merge is written. The file has the
/// other side then and the vault doesn't, so the save of the new edit must
/// not take it away again.
#[gpui::test]
fn an_edit_during_a_merge_loses_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_edit(file.bank, "first", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.edit(file.mail, "second", cx);
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert!(titles(&saved).contains("Theirs"), "step {step}");
        assert_eq!(username(&saved, file.bank).as_deref(), Some("first"));
        assert_eq!(username(&saved, file.mail).as_deref(), Some("second"));
    }
}

/// The same if the round after that edit can't end: the vault still lacks
/// what the file has, and no later save may forget it.
#[gpui::test]
fn what_the_vault_lacks_after_an_edit_is_never_written_over(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.change(|theirs| {
        add_entry(theirs, "Theirs");
    });
    app.start_edit(file.bank, "first", cx);
    while username(&file.saved(), file.bank).as_deref() != Some("first") {
        assert!(cx.executor().tick(), "nothing was written");
    }
    app.state.read_with(cx, |state, _| {
        assert!(
            state.saves_in_flight.contains_key(&file.path),
            "the state must not know yet that the merge is in the file"
        );
    });
    app.start_edit(file.mail, "second", cx);
    let away = file.path.with_extension("away");
    fs::rename(&file.path, &away).expect("the file moves");
    cx.run_until_parked();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    fs::rename(&away, &file.path).expect("the file comes back");
    app.save(cx);
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert!(titles(&saved).contains("Theirs"));
    assert_eq!(username(&saved, file.bank).as_deref(), Some("first"));
    assert_eq!(username(&saved, file.mail).as_deref(), Some("second"));
}

/// Nothing says which side is newer. The person decides, and until then the
/// file stays as the other program wrote it.
#[gpui::test]
fn the_same_thing_changed_on_both_sides_is_a_question(cx: &mut TestAppContext) {
    let app = bench(cx);
    for (side, stays) in [(Side::Local, "ours"), (Side::Remote, "theirs")] {
        let file = app.open(&format!("{stays}.kdbx"), cx);
        app.change_the_same_thing(&file, cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        let before = file.read();
        app.save(cx);
        assert_eq!(app.trouble(cx), Some(SaveTrouble::BothChanged));
        assert_eq!(file.read(), before);
        app.state.update(cx, |state, cx| {
            assert_eq!(state.overlay(), &Overlay::FileConflict);
            let conflict = state.file_conflict().expect("the question");
            assert_eq!(conflict.report.conflicts.len(), 1);
            assert_eq!(conflict.picks.entries.len(), 1);
            let id = conflict.report.conflicts[0].id.clone();
            state.set_conflict_pick(ConflictKind::Entry, &id, side, cx);
            state.apply_file_conflict(cx);
            assert_eq!(state.overlay(), &Overlay::None);
        });
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert_eq!(username(&saved, file.bank).as_deref(), Some(stays));
        assert!(titles(&saved).contains("Theirs"));
        // They saw the other side themselves.
        app.state.update(cx, |state, _| {
            assert!(state.take_merged_files().is_empty());
        });
    }
}

/// Before the answer the vault or the file can change once more.
#[gpui::test]
fn an_answer_counts_only_for_what_was_asked(cx: &mut TestAppContext) {
    let app = bench(cx);
    let answer = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            state.set_all_conflict_picks(Side::Remote, cx);
            state.apply_file_conflict(cx);
        });
        cx.run_until_parked();
    };
    let file = app.open("vault.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    app.state.update(cx, |state, _| {
        let mail = file.mail.to_string();
        let document = state.document_for_test();
        document
            .change_entry(&mail, |draft| draft.username = "meanwhile".to_string())
            .expect("the entry is there");
    });
    let before = file.read();
    answer(cx);
    assert!(app.asks(cx), "asked again, about the vault as it is now");
    assert_eq!(file.read(), before);
    answer(cx);
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("theirs"));
    assert_eq!(username(&saved, file.mail).as_deref(), Some("meanwhile"));

    let file = app.open("file.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert!(app.asks(cx));
    file.change(|theirs| {
        add_entry(theirs, "Meanwhile");
    });
    answer(cx);
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("theirs"));
    assert!(titles(&saved).contains("Meanwhile"));
}

/// "Later" keeps the changes and forgets what was read. The save the person
/// asks for brings the question up again, and no timer does.
#[gpui::test]
fn a_question_that_is_put_off_comes_back_when_somebody_saves(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    app.state.update(cx, |state, cx| {
        assert!(state.close_overlay(cx));
        assert!(state.file_conflict.is_none(), "a copy nobody needs");
    });
    cx.executor().advance_clock(FIRST_PAUSE * 100);
    cx.run_until_parked();
    assert!(!app.asks(cx));
    assert_eq!(app.trouble(cx), Some(SaveTrouble::BothChanged));
    app.save(cx);
    assert!(app.asks(cx));
}

/// Not over a form, not for a vault behind another one, and not after a save
/// that nobody waits for.
#[gpui::test]
fn a_question_does_not_come_up_over_other_work(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    for overlay in [Overlay::AddEntry, Overlay::Settings, Overlay::Conflict] {
        app.state
            .update(cx, |state, _| state.overlay = overlay.clone());
        app.save(cx);
        app.state.update(cx, |state, _| {
            assert_eq!(state.overlay, overlay);
            assert!(state.file_conflict.is_none());
            state.overlay = Overlay::None;
        });
        assert_eq!(app.trouble(cx), Some(SaveTrouble::BothChanged));
    }

    // The form of the new window lies in the window and is no overlay.
    // One of another vault is not in the way.
    let vault = app.state.read_with(cx, |state, _| {
        state.open_vault().expect("a vault").id().session()
    });
    let another = VaultSession(Some(VaultSessionId::next()));
    for (form, waits) in [(Some(vault), true), (Some(another), false), (None, false)] {
        app.state.update(cx, |state, cx| {
            let _ = state.close_overlay(cx);
            state.ask_for_an_unsaved_form(move |_| form);
        });
        app.save(cx);
        assert_eq!(app.asks(cx), !waits);
    }
    app.state.update(cx, |state, cx| {
        let _ = state.close_overlay(cx);
    });

    let unsaved = app.state.read_with(cx, |state, _| state.unsaved_vaults());
    app.state
        .update(cx, |state, cx| state.save_unsaved_vault(unsaved[0], cx));
    cx.run_until_parked();
    assert!(!app.asks(cx), "nobody asked for that one");

    // The save they asked for is on its way, and they go to another vault.
    let other = app.folder.path().join("other.kdbx");
    app.state.update(cx, |state, cx| {
        state.save_async(cx);
        state.request_password(other, cx);
    });
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::AwaitingPassword { .. }));
        assert_eq!(state.overlay(), &Overlay::None);
        assert!(state.file_conflict.is_none());
        assert_eq!(state.unsaved_vaults()[0].trouble, SaveTrouble::BothChanged);
    });
}

/// Whatever takes the question off the screen takes the copy of the file
/// along.
#[gpui::test]
fn the_question_leaves_nothing_behind(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    let ask = |cx: &mut TestAppContext| {
        app.save(cx);
        assert!(app.asks(cx));
    };
    let nothing = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            assert!(state.file_conflict.is_none());
        });
    };
    ask(cx);
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
    nothing(cx);
    app.state.update(cx, |state, cx| state.close_overlay(cx));
    ask(cx);
    let other = app.folder.path().join("other.kdbx");
    app.state
        .update(cx, |state, cx| state.request_password(other, cx));
    nothing(cx);
    app.state.update(cx, |state, cx| {
        assert!(state.rehydrate_most_recent_park(cx));
    });
    ask(cx);
    app.lock(cx);
    nothing(cx);
    app.state.update(cx, |state, cx| {
        assert_eq!(state.overlay, Overlay::None);
        state.discard_deferred_saves_and_lock(cx);
        assert!(matches!(state.vault, VaultStatus::Empty));
    });
    nothing(cx);
}

/// Behind the lock both sides come together like anywhere else, and the lock
/// ends with it.
#[gpui::test]
fn a_locked_vault_is_merged_without_anybody(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.change(|theirs| {
        add_entry(theirs, "Theirs");
    });
    app.start_edit(file.bank, "ours", cx);
    app.lock(cx);
    app.state.update(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty));
        assert!(state.deferred_lock_sessions.is_empty());
        // Nobody is there to read it yet.
        assert!(state.take_merged_files().is_empty());
    });
    let saved = file.saved();
    assert!(titles(&saved).contains("Theirs"));
    assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
}

/// With something to decide, the vault waits behind the lock. The password it
/// was opened with leads to the question, and "Discard" is not the only way.
#[gpui::test]
fn a_question_waits_behind_the_lock(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_question_waits_behind_the_lock") {
        return;
    }
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    let before = file.read();
    app.state.update(cx, |state, cx| state.save_async(cx));
    app.lock(cx);
    let waits = |cx: &mut TestAppContext| {
        assert_eq!(app.trouble(cx), Some(SaveTrouble::BothChanged));
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::LockedPendingSave));
            assert!(!state.saving_again_can_help());
            assert!(state.has_to_be_unlocked_to_save());
            assert!(state.can_discard_deferred_saves());
            assert!(state.file_conflict.is_none(), "kept behind the lock");
        });
        assert_eq!(file.read(), before);
    };
    waits(cx);

    let unlock_screen = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::AwaitingPassword { .. }));
        });
    };
    unlock_screen(cx);
    assert!(!app.unlock("wrong", cx));
    assert!(matches!(
        app.unlock_failure(cx),
        Some(UnlockFailure::WrongPassword { .. })
    ));
    assert_eq!(app.unsaved(cx), 1, "the changes are still there");
    // Changing one's mind leads back.
    app.lock(cx);
    waits(cx);

    unlock_screen(cx);
    assert!(app.unlock(PASSWORD, cx));
    assert!(app.asks(cx));
    assert_eq!(file.read(), before);
    app.state.update(cx, |state, cx| {
        assert!(state.deferred_lock_sessions.is_empty(), "two of the same");
        let vault = state.document_for_test().database();
        assert_eq!(username(vault, file.bank).as_deref(), Some("ours"));
        state.apply_file_conflict(cx);
    });
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
    app.lock(cx);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty));
    });
}

/// Somebody has changed the password of the file. It is said, nothing is
/// written, and the new password never opens a second copy of the vault next
/// to the one with the changes.
#[gpui::test]
fn a_file_with_another_password_stays_and_so_do_the_changes(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_file_with_another_password_stays_and_so_do_the_changes",
    ) {
        return;
    }
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let theirs = file.write(&bytes_of(&file.saved(), "new"));
    app.edit(file.bank, "ours", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::OtherKey));
    app.lock(cx);
    app.state
        .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
    assert!(!app.unlock("new", cx));
    assert_eq!(app.unlock_failure(cx), Some(UnlockFailure::OnlyTheFile));
    // Not even if the vault only got behind the lock while the file opened.
    let document = KeePassRepository::open_with_password(&file.path, "new").expect("it opens");
    app.state.update(cx, |state, cx| {
        state.begin_open(file.path.clone(), cx);
        let opened = Ok(Unlocked::File(Box::new(document)));
        assert!(!state.finish_open_attempt(file.path.clone(), opened, cx));
    });
    assert_eq!(app.unlock_failure(cx), Some(UnlockFailure::OnlyTheFile));

    assert!(app.unlock(PASSWORD, cx), "the one the vault had");
    app.state.update(cx, |state, _| {
        let vault = state.document_for_test().database();
        assert_eq!(username(vault, file.bank).as_deref(), Some("ours"));
    });
    assert_eq!(app.trouble(cx), Some(SaveTrouble::OtherKey));
    assert_eq!(file.read(), theirs);
}

/// A key file that was added elsewhere is another key as well.
#[gpui::test]
fn a_file_with_a_key_file_stays(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let with_key_file = key(PASSWORD)
        .with_keyfile(&mut &b"a key file"[..])
        .expect("the key");
    let mut theirs = Vec::new();
    file.saved()
        .save(&mut theirs, with_key_file)
        .expect("the bytes");
    file.write(&theirs);
    app.edit(file.bank, "ours", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::OtherKey));
    assert_eq!(file.read(), theirs);
}

/// Half a vault, no vault, an older format and a file that got too expensive
/// to open: nothing is merged and nothing is replaced. Once the vault is back,
/// the changes go into it.
#[gpui::test]
fn what_is_no_vault_of_ours_is_never_replaced(cx: &mut TestAppContext) {
    let app = bench(cx);
    let whole = |file: &File| file.read();
    type Damage = fn(Vec<u8>) -> Vec<u8>;
    let damages: [(&str, Damage, SaveTrouble); 6] = [
        ("empty", |_| Vec::new(), SaveTrouble::NoVault),
        (
            "text",
            |_| b"no vault at all".to_vec(),
            SaveTrouble::NoVault,
        ),
        (
            "half",
            |bytes| bytes[..bytes.len() / 2].to_vec(),
            SaveTrouble::NoVault,
        ),
        (
            "flipped",
            |mut bytes| {
                let last = bytes.len() - 40;
                bytes[last] ^= 1;
                bytes
            },
            SaveTrouble::NoVault,
        ),
        // The major version of KDBX, two bytes after the signature.
        (
            "older",
            |mut bytes| {
                bytes[10] = 3;
                bytes
            },
            SaveTrouble::OldFormat,
        ),
        (
            "older still",
            |mut bytes| {
                bytes[4..8].copy_from_slice(&0xb54b_fb65_u32.to_le_bytes());
                bytes
            },
            SaveTrouble::OldFormat,
        ),
    ];
    for (name, damage, trouble) in damages {
        let file = app.open(&format!("{name}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        let good = whole(&file);
        let theirs = file.write(&damage(good.clone()));
        app.edit(file.bank, "ours", cx);
        assert_eq!(app.trouble(cx), Some(trouble), "{name}");
        assert_eq!(file.read(), theirs, "{name}");
        assert_eq!(app.unsaved(cx), 1, "{name}");
        assert!(!app.asks(cx), "{name}");
        file.write(&good);
        app.save(cx);
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert!(titles(&saved).contains("Theirs"), "{name}");
        assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    }
}

/// The other program set a cost that FerrisPass asks about before it unlocks.
/// Nobody was asked, so the file isn't opened.
#[gpui::test]
fn a_cost_nobody_allowed_is_not_paid(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.change(|theirs| {
        theirs.config = DatabaseConfig::default();
        let KdfConfig::Argon2 {
            iterations, memory, ..
        } = &mut theirs.config.kdf_config
        else {
            panic!("another default: {:?}", theirs.config.kdf_config);
        };
        *iterations = 77;
        *memory = 1024 * 1024;
    });
    // Nobody could wait for a real one, so the number is changed in the
    // header, which is read before anything else.
    let mut theirs = file.read();
    let iterations = 77_u64.to_le_bytes();
    let at = theirs
        .windows(iterations.len())
        .position(|it| it == iterations)
        .expect("the iterations stand in the header");
    theirs[at..at + 8].copy_from_slice(&40_000_u64.to_le_bytes());
    file.write(&theirs);
    app.edit(file.bank, "ours", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::CostQuestion));
    assert_eq!(file.read(), theirs);

    // The lock screen asks, before the password that brings the vault back.
    app.lock(cx);
    app.state
        .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
    assert!(!app.unlock(PASSWORD, cx));
    assert_eq!(app.unlock_failure(cx), Some(UnlockFailure::CostQuestion));
    assert_eq!(app.unsaved(cx), 1, "the changes went with the question");
    assert_eq!(file.read(), theirs);
}

/// How the file is encrypted is up to whoever changed it last. FerrisPass
/// has no setting for it and must not put the old one back.
#[gpui::test]
fn new_encryption_settings_of_the_file_stay(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    file.change(|theirs| theirs.config.kdf_config = KdfConfig::Aes { rounds: 2_000 });
    app.edit(file.bank, "ours", cx);
    app.is_saved(&file, cx);
    let stays = |saved: &Database| match saved.config.kdf_config {
        KdfConfig::Aes { rounds } => rounds,
        _ => 0,
    };
    assert_eq!(stays(&file.saved()), 2_000);
    app.edit(file.bank, "again", cx);
    assert_eq!(stays(&file.saved()), 2_000);
}

/// The other program saved without changing anything, or the file is the old
/// one again. There is nothing to tell.
#[gpui::test]
fn a_file_with_nothing_new_is_not_worth_a_word(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let old = file.read();
    file.change(|_| ());
    app.edit(file.bank, "ours", cx);
    app.is_saved(&file, cx);
    file.write(&old);
    app.edit(file.mail, "ours", cx);
    app.is_saved(&file, cx);
    assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
    app.state.update(cx, |state, _| {
        assert!(state.take_merged_files().is_empty());
    });
}

/// "Discard" can be pressed at every point before the merge goes into the
/// file. Then the file stays the other program's.
#[gpui::test]
fn a_discard_stops_a_merge(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let (file, theirs) = app.lock_over_a_merge(&format!("{step}.kdbx"), cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        let gone = app
            .state
            .update(cx, |state, _| state.discard_deferred_saves_and_lock_now());
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "step {step}");
            assert!(state.saves_in_flight.is_empty());
        });
        // Later on it depends on the order of the tasks how far the merge is,
        // but before the first of them it has not begun.
        assert!(gone || step > 0, "nothing to discard");
        if gone {
            assert_eq!(file.read(), theirs, "step {step}");
        } else {
            assert!(titles(&file.saved()).contains("Theirs"), "step {step}");
        }
    }
}

/// The changes are given up in the middle of a merge, and the vault is
/// unlocked again at once. What is left of the merge has no business in the
/// save of the new session, in whatever order the two end.
#[gpui::test(iterations = 10)]
fn a_discarded_merge_leaves_the_next_save_alone(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let (file, _) = app.lock_over_a_merge(&format!("{step}.kdbx"), cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        if !app
            .state
            .update(cx, |state, _| state.discard_deferred_saves_and_lock_now())
        {
            // Too late for it: the merge is on its way into the file.
            assert!(step > 0, "nothing to discard");
            cx.run_until_parked();
            continue;
        }
        let document =
            KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
        app.state.update(cx, |state, _| {
            state.open_for_test(file.path.clone(), document);
        });
        app.edit(file.mail, "again", cx);
        app.is_saved(&file, cx);
        assert_eq!(username(&file.saved(), file.mail).as_deref(), Some("again"));
    }
}

/// A vault in iCloud Drive: the copy here is changed by KeePassXC, the one in
/// the cloud by another Mac, and we change something as well. The save merges
/// with the file here, and the sync after it with the cloud, at whatever
/// point the file here changes.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_synced_vault_gets_both_sides(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_synced_vault_gets_both_sides") {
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

        app.start_edit(file.bank, "ours", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        file.change(|theirs| {
            add_entry(theirs, "KeePassXC");
        });
        cx.run_until_parked();
        // A sync that found the file changed leaves it to the timer.
        cx.executor().advance_clock(FIRST_PAUSE);
        cx.run_until_parked();
        assert!(titles(&file.saved()).contains("KeePassXC"), "step {step}");
        // The file can also have changed after all that. Then the next save
        // finds it.
        app.edit(file.mail, "ours", cx);
        app.is_saved(&file, cx);
        for copy in [&file, &cloud] {
            let saved = copy.saved();
            for title in ["KeePassXC", "Another Mac"] {
                assert!(titles(&saved).contains(title), "{title}, step {step}");
            }
            assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
            assert_eq!(username(&saved, file.mail).as_deref(), Some("ours"));
        }
    }
}

/// The cloud has something new, and what the sync has made of it can't be
/// written here. The vault does not take that while an edit waits for the file.
/// So the next sync has to bring it again, whatever becomes of the edit: it goes
/// on from the revision of the cloud it has seen last, and not from this one.
#[cfg(target_os = "macos")]
#[gpui::test]
fn what_a_sync_could_not_save_over_an_edit_comes_again(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    if !run_in_own_home(
        module_path!(),
        "what_a_sync_could_not_save_over_an_edit_comes_again",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let folder = |mode| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    };
    for is_given_up in [false, true] {
        let file = app.open(&format!("{is_given_up}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        cloud.change(|theirs| rename_user(theirs, file.mail, "another Mac", an_hour_ago()));
        folder(0o500);
        let mut editor = app.state.update(cx, |state, cx| {
            let mut editor = state.open_editor(&file.bank.to_string()).expect("Bank");
            editor.set_text(EntryField::Username, "mine");
            let saved = state.save_editor(&mut editor, None, cx);
            assert!(matches!(saved, Ok(EditorSave::Done(_))), "{saved:?}");
            editor
        });
        cx.run_until_parked();
        assert!(app.trouble(cx).is_some(), "the save has worked");

        let revision = |cx: &mut TestAppContext| {
            app.state.read_with(cx, |state, _| {
                let binding = state.sync.as_ref().expect("it is synced");
                binding.config.last_etag.clone()
            })
        };
        let seen = revision(cx);
        app.state.update(cx, |state, cx| state.sync_now(cx));
        cx.run_until_parked();
        assert_eq!(revision(cx), seen, "as if this vault had it");
        let user = |entry: EntryId, cx: &mut TestAppContext| {
            app.state.update(cx, |state, _| {
                username(state.document_for_test().database(), entry).expect("a name")
            })
        };
        assert_eq!(user(file.mail, cx), "before", "the vault has taken it");
        assert_eq!(user(file.bank, cx), "mine");

        folder(0o700);
        if is_given_up {
            let given_up = app
                .state
                .update(cx, |state, cx| state.discard_editor(&mut editor, cx));
            assert!(matches!(given_up, Ok(EditorDiscard::Done)), "{given_up:?}");
            app.state.update(cx, |state, cx| state.sync_now(cx));
        } else {
            app.state.update(cx, |state, cx| state.save_on_request(cx));
        }
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let bank = if is_given_up { "before" } else { "mine" };
        for copy in [&file, &cloud] {
            let saved = copy.saved();
            let is = [file.mail, file.bank].map(|it| username(&saved, it).expect("a name"));
            assert_eq!(is, ["another Mac", bank], "given up: {is_given_up}");
        }
    }
}

/// Both copies have another version of the same thing. The file here is asked
/// about, and no sync puts its own question in the place of that one. The
/// answer is newer than what the cloud has, so nobody is asked twice.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_question_about_the_file_comes_before_the_cloud(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_question_about_the_file_comes_before_the_cloud",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let here = app.change_the_same_thing(&file, cx);
    cloud.change(|theirs| rename_user(theirs, file.bank, "another Mac", here));
    app.save(cx);
    assert!(app.asks(cx));
    let status = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| format!("{:?}", state.sync_status))
    };
    let before = status(cx);
    app.state.update(cx, |state, cx| state.auto_sync_all(cx));
    cx.run_until_parked();
    assert!(app.asks(cx));
    assert_eq!(status(cx), before, "the timer waits for the answer");
    // One that was under way already ends without a question.
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("it is synced");
        let etag = "of the other Mac".to_string();
        state.handle_remote_conflict_for(&file.path, session, cloud.read(), etag, true, cx);
    });
    cx.run_until_parked();
    assert!(app.asks(cx), "the other question took its place");
    assert!(matches!(
        app.state
            .read_with(cx, |state, _| state.sync_status.clone()),
        SyncStatus::Waiting
    ));

    app.state
        .update(cx, |state, cx| state.apply_file_conflict(cx));
    cx.run_until_parked();
    app.is_saved(&file, cx);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.overlay(), &Overlay::None);
        assert!(matches!(state.sync_status, SyncStatus::Synced { .. }));
    });
    for copy in [&file, &cloud] {
        let saved = copy.saved();
        assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
        let entry = saved.entry(file.bank).expect("the entry");
        let history = entry.history.as_ref().expect("a history");
        let mut earlier = history.get_entries().iter();
        assert!(
            earlier.any(|it| it.get_username() == Some("another Mac")),
            "the version of the cloud is gone"
        );
    }
}

/// The sentence about a merge has the name of the vault in it, so it goes
/// with the lock. Whoever has another vault in front hears nothing of one
/// that is locked, whenever the merge ends.
#[gpui::test]
fn another_vault_hears_nothing_of_a_locked_one(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "another_vault_hears_nothing_of_a_locked_one",
    ) {
        return;
    }
    let app = bench(cx);
    let other = app.new_file("private.kdbx");
    let silence = |when: &str, cx: &mut TestAppContext| {
        app.state.update(cx, |state, _| {
            assert!(matches!(&state.vault, VaultStatus::Open { path, .. } if *path == other.path));
            assert!(state.take_merged_files().is_empty(), "{when}");
        });
    };
    for when in ["merged before the lock", "merged behind the lock"] {
        let file = app.open("work.kdbx", cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_edit(file.bank, "ours", cx);
        if when == "merged before the lock" {
            cx.run_until_parked();
        }
        app.lock(cx);
        assert!(titles(&file.saved()).contains("Theirs"), "{when}");
        app.state.update(cx, |state, cx| {
            state.request_password(other.path.clone(), cx);
        });
        assert!(app.unlock(PASSWORD, cx));
        silence(when, cx);
        app.lock(cx);
    }

    // It still waits behind the lock, and the save somebody asks for in the
    // other vault takes it along.
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    app.lock(cx);
    file.change(|theirs| {
        add_entry(theirs, "Theirs");
        let mut bank = theirs.entry_mut(file.bank).expect("the entry");
        bank.times.last_modification = Some(an_hour_ago());
    });
    app.state.update(cx, |state, cx| {
        state.unlock_unsaved_vault(cx);
        state.request_password(other.path.clone(), cx);
    });
    assert!(app.unlock(PASSWORD, cx));
    app.save(cx);
    assert_eq!(app.unsaved(cx), 0);
    assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
    silence("merged while the other one was in front", cx);
}

/// A key file that only lies next to the vault is no part of the key the
/// vault behind the lock was opened with.
#[gpui::test]
fn a_held_vault_is_asked_for_with_its_own_key_file(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_held_vault_is_asked_for_with_its_own_key_file",
    ) {
        return;
    }
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let neighbour = file.path.with_extension("keyx");
    fs::write(&neighbour, b"for something else").expect("the key file");
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    app.lock(cx);
    let suggested = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| match &state.vault {
            VaultStatus::AwaitingPassword { keyfile, .. } => keyfile.clone(),
            other => panic!("no lock screen: {other:?}"),
        })
    };
    app.state
        .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
    assert_eq!(suggested(cx), None);
    assert!(!app.unlock("wrong", cx));
    assert_eq!(suggested(cx), None, "after a typing mistake");
    assert_eq!(
        app.unlock_failure(cx),
        Some(UnlockFailure::WrongPassword { key_file: false })
    );
    assert!(app.unlock(PASSWORD, cx));

    // For a vault that comes from its file it stays a good guess.
    app.lock(cx);
    app.state.update(cx, |state, cx| {
        state.discard_deferred_saves_and_lock(cx);
        state.request_password(file.path.clone(), cx);
    });
    assert_eq!(suggested(cx), Some(neighbour));
}

/// Somebody goes on working, and the merge can't be written. What they did
/// may be what helps, so it gets a try of its own at once, as after any other
/// save.
#[cfg(unix)]
#[gpui::test]
fn a_change_made_while_a_merge_fails_is_saved_at_once(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = bench(cx);
    let folder = |mode| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    };
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        // The file for the lock is there from now on.
        app.edit(file.bank, "earlier", cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        folder(0o500);
        app.start_edit(file.bank, "first", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.start_edit(file.mail, "second", cx);
        folder(0o700);
        cx.run_until_parked();
        assert_eq!(app.trouble(cx), None, "step {step}");
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert!(titles(&saved).contains("Theirs"), "step {step}");
        assert_eq!(username(&saved, file.bank).as_deref(), Some("first"));
        assert_eq!(username(&saved, file.mail).as_deref(), Some("second"));
    }
}

/// The app never opens one file twice. A slot can belong to another session
/// all the same, and then the save of the one must not be lost with a
/// document of the other that is gone.
#[gpui::test]
fn a_merge_without_its_vault_leaves_the_next_save_its_turn(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        let again = KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
        app.start_edit(file.bank, "first", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.state.update(cx, |state, _| {
            state.open_for_test(file.path.clone(), again);
        });
        app.edit(file.mail, "second", cx);
        assert_eq!(app.trouble(cx), None, "step {step}");
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert!(titles(&saved).contains("Theirs"), "step {step}");
        assert_eq!(username(&saved, file.mail).as_deref(), Some("second"));
    }
}

/// Two sessions of one file, one behind the other: no question of the one
/// comes up over the other, and the push the second one asked for is not
/// forgotten over the rounds of the first.
#[gpui::test]
fn a_merge_keeps_two_sessions_of_a_file_apart(cx: &mut TestAppContext) {
    let app = bench(cx);
    let open_again = |file: &File, cx: &mut TestAppContext| {
        let again = KeePassRepository::open_with_password(&file.path, PASSWORD).expect("it opens");
        app.state.update(cx, |state, _| {
            state.park_active();
            state.open_for_test(file.path.clone(), again);
        });
    };
    let file = app.open("question.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.state.update(cx, |state, cx| state.save_async(cx));
    open_again(&file, cx);
    cx.run_until_parked();
    assert!(!app.asks(cx), "about a vault that is not in front");

    let file = app.open("push.kdbx", cx);
    file.change(|theirs| {
        add_entry(theirs, "Theirs");
    });
    app.start_edit(file.bank, "first", cx);
    while username(&file.saved(), file.bank).as_deref() != Some("first") {
        assert!(cx.executor().tick(), "nothing was written");
    }
    app.state.update(cx, |state, _| {
        let mail = file.mail.to_string();
        let document = state.document_for_test();
        document
            .change_entry(&mail, |draft| draft.username = "meanwhile".to_string())
            .expect("the entry is there");
    });
    open_again(&file, cx);
    app.start_edit(file.mail, "second", cx);
    fs::rename(&file.path, file.path.with_extension("away")).expect("the file moves");
    cx.run_until_parked();
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
    app.state.read_with(cx, |state, _| {
        let second = state.active_vault_session_id.expect("a session");
        assert!(state.owes_a_push(second), "the cloud is forgotten");
    });
}

/// Folding a folder saves without a sync, and that save brings in what
/// another program had written. macOS doesn't confirm it at first. The cloud
/// gets it once it does.
#[cfg(target_os = "macos")]
#[gpui::test]
fn what_came_from_the_file_reaches_the_cloud_after_a_confirmation(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    if !run_in_own_home(
        module_path!(),
        "what_came_from_the_file_reaches_the_cloud_after_a_confirmation",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    file.change(|theirs| {
        add_entry(theirs, "Theirs");
    });
    let folder = |mode| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    };
    // Files can be written there, and nobody can open the folder itself.
    folder(0o300);
    app.state.update(cx, |state, cx| {
        state.toggle_group_expanded(&file.old_folder.to_string(), cx);
    });
    cx.run_until_parked();
    folder(0o700);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::Unconfirmed));
    assert!(titles(&file.saved()).contains("Theirs"));
    cx.executor().advance_clock(FIRST_PAUSE);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert!(
        titles(&cloud.saved()).contains("Theirs"),
        "not in the cloud"
    );
}

/// A merge can end while the password of another vault is asked for. The word
/// about it waits until a vault is open, and goes with the vaults at a lock,
/// also at one that has to keep a vault for its unsaved changes.
#[gpui::test]
fn a_word_about_a_merge_waits_for_an_open_vault_and_goes_with_a_lock(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_word_about_a_merge_waits_for_an_open_vault_and_goes_with_a_lock",
    ) {
        return;
    }
    let app = bench(cx);
    let next = app.new_file("next.kdbx");
    let words = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, _| state.take_merged_files().len())
    };
    for (lock, unsaved) in [(false, false), (true, false), (true, true)] {
        let when = format!("lock {lock}, unsaved {unsaved}");
        if unsaved {
            let waits = app.open("waits.kdbx", cx);
            app.change_the_same_thing(&waits, cx);
            app.save(cx);
            app.state.update(cx, |state, cx| state.close_overlay(cx));
        }
        let ask = |path: &Path, cx: &mut TestAppContext| {
            app.state
                .update(cx, |state, cx| state.request_password(path.into(), cx));
            cx.run_until_parked();
        };
        let file = app.new_file(&format!("{when}.kdbx"));
        ask(&file.path, cx);
        assert!(app.unlock(PASSWORD, cx));
        file.change(|theirs| {
            add_entry(theirs, "Theirs");
        });
        app.start_edit(file.bank, "ours", cx);
        ask(&next.path, cx);
        assert!(titles(&file.saved()).contains("Theirs"), "{when}");
        assert_eq!(words(cx), 0, "over the lock screen, {when}");
        if lock {
            app.lock(cx);
            assert_eq!(app.unsaved(cx), usize::from(unsaved));
            if unsaved {
                app.state
                    .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
            }
            ask(&next.path, cx);
        }
        assert!(app.unlock(PASSWORD, cx), "{when}");
        assert_eq!(words(cx), usize::from(!lock), "{when}");
        app.lock(cx);
    }
}

/// FerrisPass reads the older format and doesn't write it. Once the file was
/// converted elsewhere, the next save merges with it, and the vault in memory
/// is a new one from then on.
#[gpui::test]
fn a_vault_of_the_older_format_is_saved_once_its_file_was_converted(cx: &mut TestAppContext) {
    let old = include_bytes!("../../../../tests/fixtures/kdbx3/keepass-rs.kdbx");
    let password = "demopass";
    let app = bench(cx);
    let path = app.folder.path().join("old.kdbx");
    fs::write(&path, old).expect("the vault file");
    let document = KeePassRepository::open_with_password(&path, password).expect("it opens");
    let entry = document.database().iter_all_entries().next().expect("one");
    let entry = entry.id();
    app.state.update(cx, |state, _| {
        state.open_for_test(path.clone(), document);
    });
    app.edit(entry, "ours", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::OldFormat));
    assert_eq!(fs::read(&path).expect("the file"), old);
    app.save(cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::OldFormat));

    let mut theirs = Database::parse(old, key(password)).expect("it opens");
    theirs.config = DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    };
    add_entry(&mut theirs, "Theirs");
    fs::write(&path, bytes_of(&theirs, password)).expect("the other program writes");
    for username_here in ["ours", "again"] {
        app.save(cx);
        assert_eq!(app.trouble(cx), None);
        assert_eq!(app.unsaved(cx), 0);
        let saved = fs::read(&path).expect("the file");
        let saved = Database::parse(&saved, key(password)).expect("it opens");
        assert!(titles(&saved).contains("Theirs"));
        assert_eq!(username(&saved, entry).as_deref(), Some(username_here));
        app.edit(entry, "again", cx);
    }
}

/// The changes behind the lock go into the file while the right password is
/// being checked. The screen doesn't fall silent over it: it says that they
/// are saved, and the next try opens the file.
#[gpui::test]
fn a_vault_that_was_saved_during_its_unlock_says_so(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_vault_that_was_saved_during_its_unlock_says_so",
    ) {
        return;
    }
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    app.lock(cx);
    app.state
        .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
    let held = app
        .state
        .read_with(cx, |state, _| state.held_key(&file.path));
    let password = zeroize::Zeroizing::new(PASSWORD.to_string());
    let checked = held::open(&file.path, password, None, held);
    let checked = checked.map_err(|refusal| refusal.failure);
    assert!(matches!(checked, Ok(Unlocked::Held)));
    // The other program has settled it, and somebody asks for a save.
    file.change(|theirs| {
        let mut bank = theirs.entry_mut(file.bank).expect("the entry");
        bank.times.last_modification = Some(an_hour_ago());
    });
    app.save(cx);
    assert_eq!(app.unsaved(cx), 0);
    app.state.update(cx, |state, cx| {
        state.begin_open(file.path.clone(), cx);
        assert!(!state.finish_open_attempt(file.path.clone(), checked, cx));
    });
    assert_eq!(app.unlock_failure(cx), Some(UnlockFailure::SavedMeanwhile));
    assert!(app.unlock(PASSWORD, cx));
    app.state.update(cx, |state, _| {
        let vault = state.document_for_test().database();
        assert_eq!(username(vault, file.bank).as_deref(), Some("ours"));
    });
}

/// Another program made the file larger than FerrisPass reads, at any point
/// of the save. That is about the file and not about this vault, and once it
/// is smaller again, "Save again" is all it takes.
#[gpui::test]
fn a_file_that_grew_too_large_elsewhere_waits_for_a_smaller_one(cx: &mut TestAppContext) {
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
        let good = file.read();
        // Nothing of it is on the disk.
        let size = crate::keepass::limits::MAX_KDBX_BYTES + 1;
        let writer = fs::File::options().write(true).open(&file.path);
        writer
            .expect("the file")
            .set_len(size)
            .expect("the other program writes");
        cx.run_until_parked();
        let size_now = fs::metadata(&file.path).expect("the file").len();
        assert_eq!(size_now, size, "replaced, step {step}");
        let trouble = app.trouble(cx);
        assert!(trouble.is_some() || step > 0, "it was read all the same");
        if let Some(trouble) = trouble {
            assert_eq!(trouble, SaveTrouble::FileTooLarge, "step {step}");
            assert!(trouble.remedy().saving_again_helps());
            assert_eq!(app.unsaved(cx), 1);
        }
        file.write(&good);
        app.save(cx);
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert!(titles(&saved).contains("Theirs"), "step {step}");
        assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    }
}

/// The other program set more than FerrisPass ever gives for unlocking a
/// file. The file is not damaged, and it is not waited for as if it were.
#[gpui::test]
fn a_file_beyond_the_limits_is_not_called_damaged(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let good = file.change(|theirs| {
        add_entry(theirs, "Theirs");
    });
    file.change(|theirs| {
        theirs.config = DatabaseConfig::default();
        let KdfConfig::Argon2 { iterations, .. } = &mut theirs.config.kdf_config else {
            panic!("another default: {:?}", theirs.config.kdf_config);
        };
        *iterations = 77;
    });
    let mut theirs = file.read();
    let at = theirs
        .windows(8)
        .position(|it| it == 77_u64.to_le_bytes())
        .expect("the iterations stand in the header");
    theirs[at..at + 8].copy_from_slice(&10_000_000_u64.to_le_bytes());
    file.write(&theirs);
    app.edit(file.bank, "ours", cx);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::FileTooCostly));
    assert_eq!(file.read(), theirs);
    assert_eq!(app.unsaved(cx), 1);
    file.write(&good);
    app.save(cx);
    app.is_saved(&file, cx);
    assert!(titles(&file.saved()).contains("Theirs"));
}

/// Another program writes the file again and changes nothing in it. An entry made
/// here before that has empty fields in the open vault, and its file has none.
#[gpui::test]
fn a_file_with_nothing_new_says_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    for with_new_entry in [false, true] {
        let file = app.open(&format!("{with_new_entry}.kdbx"), cx);
        if with_new_entry {
            app.state.update(cx, |state, cx| {
                let top = state.document_for_test().database().root().id().to_string();
                let draft = crate::keepass::EntryDraft {
                    title: "Mine".into(),
                    ..Default::default()
                };
                state.create_entry(&top, draft, cx).expect("an entry");
            });
            cx.run_until_parked();
        }
        file.change(|_| ());
        app.edit(file.bank, "ours", cx);
        assert_eq!(app.trouble(cx), None);
        let said = app.state.update(cx, |state, _| state.take_merged_files());
        assert_eq!(said.len(), 0, "with a new entry: {with_new_entry}");
    }
}
