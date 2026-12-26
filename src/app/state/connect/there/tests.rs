//! A vault that syncs with nothing, and a file in a folder that is iCloud Drive for
//! the test, or in a OneDrive with one file.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::{Error, ErrorKind};
use std::rc::Rc;
use std::time::Duration;

use chrono::{NaiveDateTime, TimeDelta};
use gpui::{Entity, TestAppContext};
use keepass::db::{EntryId, fields};

use super::*;
use crate::keepass::limits::{Argon2Variant, KdfConfirmationRequired, KdfCost};
use crate::sync::config::{self, SyncProvider};
use crate::sync::http::fake::{self, Asked, Serving};
use crate::sync::icloud::fake_drive;
use crate::sync::service::NotCopied;
use crate::sync::tokens::fake as keychain;
use crate::ui::windows::panel::tests::run_in_own_home;

macro_rules! at_home {
    ($test:literal) => {
        if !run_in_own_home(module_path!(), $test) {
            return;
        }
    };
}

mod brought;
mod marks;
mod waits;

thread_local! {
    pub(super) static TRIES: Cell<usize> = const { Cell::new(0) };
}

/// How often a key was tried on a file that is there.
pub(crate) fn tries() -> usize {
    TRIES.get()
}

pub(crate) const HERE: &str = "pw";
pub(crate) const THERE: &str = "an older one";
const ACCOUNT: &str = "puts-together";
pub(crate) const BOTH: [SyncProvider; 2] = [SyncProvider::ICloudDrive, SyncProvider::SharePoint];

/// The one file.
pub(crate) struct There {
    provider: SyncProvider,
    path: PathBuf,
    bytes: RefCell<Vec<u8>>,
    version: Cell<usize>,
    uploads: Cell<usize>,
    pub(crate) is_offline: Cell<bool>,
    /// What Microsoft says to an upload.
    pub(crate) receives: Cell<u16>,
    /// Who gets to it besides the owner.
    others: Cell<bool>,
}

impl There {
    pub(crate) fn put(&self, bytes: Vec<u8>) {
        match self.provider {
            SyncProvider::ICloudDrive => fs::write(&self.path, bytes).unwrap(),
            SyncProvider::SharePoint => {
                self.bytes.replace(bytes);
                self.version.set(self.version.get() + 1);
            }
        }
    }

    pub(crate) fn get(&self) -> Vec<u8> {
        match self.provider {
            SyncProvider::ICloudDrive => fs::read(&self.path).unwrap(),
            SyncProvider::SharePoint => self.bytes.borrow().clone(),
        }
    }

    fn answer(&self, asked: &Asked) -> (u16, String) {
        if self.is_offline.get() {
            return (0, String::new());
        }
        let etag = format!("v{}", self.version.get());
        let address = asked.url.split('?').next().unwrap();
        let who = |name: &str| format!(r#"{{"user": {{"id": "{name}"}}}}"#);
        if asked.method == "PUT" {
            if self.receives.get() >= 300 {
                return (self.receives.get(), "{}".into());
            }
            if asked.headers["if-match"].to_str().unwrap() != etag {
                return (412, "{}".into());
            }
            self.uploads.set(self.uploads.get() + 1);
            self.put(asked.bytes.clone());
        }
        let etag = format!("v{}", self.version.get());
        match address.rsplit('/').next().unwrap() {
            "token" => {
                let token = r#"{"access_token": "a", "refresh_token": "new", "expires_in": 3600}"#;
                (200, token.into())
            }
            "me" => (200, format!(r#"{{"id": "{ACCOUNT}", "mail": "me@web"}}"#)),
            "drive" => (
                200,
                format!(r#"{{"id": "drive", "owner": {}}}"#, who(ACCOUNT)),
            ),
            "permissions" => {
                let mut all = vec![ACCOUNT];
                all.extend(self.others.get().then_some("other"));
                let all: Vec<_> = all
                    .iter()
                    .map(|name| format!(r#"{{"grantedToV2": {}, "roles": ["write"]}}"#, who(name)))
                    .collect();
                (200, format!(r#"{{"value": [{}]}}"#, all.join(",")))
            }
            last => {
                if last == "content" && asked.method == "GET" {
                    fake::send_file(self.bytes.borrow().clone(), &etag);
                }
                let saved = "2026-11-02T09:41:00Z";
                (
                    200,
                    format!(
                        r#"{{"id": "file", "eTag": "{etag}", "name": "Haus.kdbx",
                        "lastModifiedDateTime": "{saved}"}}"#
                    ),
                )
            }
        }
    }
}

pub(crate) struct Bench {
    pub(crate) folder: tempfile::TempDir,
    pub(crate) there: Rc<There>,
    keychain: Rc<keychain::Keychain>,
    pub(crate) state: Entity<AppState>,
    wanted: Arc<AtomicBool>,
    _server: Serving,
}

fn yesterday() -> NaiveDateTime {
    keepass::db::Times::now() - TimeDelta::days(1)
}

/// So many entries, all from yesterday.
pub(crate) fn vault_with(count: usize) -> Database {
    let mut db = Database::with_config(keepass::config::DatabaseConfig {
        kdf_config: keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    for number in 0..count {
        add(&mut db, &format!("Entry {number:02}"));
    }
    db
}

pub(crate) fn add(db: &mut Database, title: &str) {
    let mut top = db.root_mut();
    let mut entry = top.add_entry();
    entry.set_unprotected(fields::TITLE, title);
    entry.times.last_modification = Some(yesterday());
    entry.times.location_changed = Some(yesterday());
}

fn entry_called(db: &Database, title: &str) -> EntryId {
    let mut all = db.iter_all_entries();
    let entry = all.find(|entry| entry.get(fields::TITLE) == Some(title));
    entry.expect("it is there").id()
}

/// Another password in the entry, `ago` minutes ago. The one before is one of its
/// earlier versions.
pub(crate) fn change(db: &mut Database, title: &str, password: &str, ago: i64) {
    let id = entry_called(db, title);
    let mut entry = db.entry_mut(id).unwrap();
    let before = vec![(*entry).clone()];
    entry.history = Some(before.into());
    entry.set_protected(fields::PASSWORD, password);
    entry.times.last_modification = Some(keepass::db::Times::now() - TimeDelta::minutes(ago));
}

fn password_of(db: &Database, title: &str) -> Option<String> {
    let entry = db.entry(entry_called(db, title)).unwrap();
    entry.get(fields::PASSWORD).map(str::to_owned)
}

pub(crate) fn titles(db: &Database) -> Vec<String> {
    let all = db.iter_all_entries();
    let mut all: Vec<_> = all
        .filter_map(|entry| entry.get(fields::TITLE).map(str::to_owned))
        .collect();
    all.sort();
    all
}

pub(crate) fn key(password: &str) -> DatabaseKey {
    DatabaseKey::new().with_password(password)
}

pub(crate) fn bytes_with(db: &Database, key: DatabaseKey) -> Vec<u8> {
    let mut bytes = Vec::new();
    db.save(&mut bytes, key).expect("its bytes");
    bytes
}

/// `here` is open on this Mac, and `there` is in the cloud with that password.
pub(crate) fn bench(
    provider: SyncProvider,
    here: &Database,
    there: &Database,
    password: &str,
    cx: &mut TestAppContext,
) -> Bench {
    let folder = tempfile::tempdir().unwrap();
    // As macOS spells it when it looks for a file that was moved.
    let drive = folder.path().canonicalize().unwrap().join("drive");
    fs::create_dir(&drive).unwrap();
    fake_drive::add(&drive);
    let file = Rc::new(There {
        provider,
        path: drive.join("Haus.kdbx"),
        bytes: RefCell::default(),
        version: Cell::new(0),
        uploads: Cell::new(0),
        is_offline: Cell::new(false),
        receives: Cell::new(200),
        others: Cell::new(false),
    });
    file.put(bytes_with(there, key(password)));
    let server = file.clone();
    let app = Bench {
        folder,
        there: file,
        keychain: keychain::empty(),
        state: cx.new(|_| AppState::default()),
        wanted: Arc::new(AtomicBool::new(true)),
        _server: fake::serve(move |asked| server.answer(asked)),
    };
    fs::write(app.vault(), bytes_with(here, key(HERE))).unwrap();
    app.unlock(cx);
    app
}

impl Bench {
    pub(crate) fn vault(&self) -> PathBuf {
        self.folder.path().join("Haus.kdbx")
    }

    pub(crate) fn unlock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.open_file_for_test(&self.vault());
            state.retry_sync_restore(cx);
        });
        cx.run_until_parked();
    }

    fn lock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        cx.run_until_parked();
    }

    pub(crate) fn at(&self) -> FileAt {
        match self.there.provider {
            SyncProvider::ICloudDrive => FileAt::ICloudDrive(self.there.path.clone()),
            SyncProvider::SharePoint => FileAt::Microsoft {
                file: Box::new(DriveItemHit {
                    item_id: "file".into(),
                    site_id: String::new(),
                    drive_id: "drive".into(),
                    name: "Haus.kdbx".into(),
                    web_url: "https://web/Haus.kdbx".into(),
                    path: String::new(),
                    last_modified: String::new(),
                }),
                token: AccessToken {
                    access_token: "a".into(),
                    refresh_token: "refresh".into(),
                    expires_at: SystemTime::now() + Duration::from_secs(3600),
                },
                tenant: None,
            },
        }
    }

    fn look(&self, typed: Option<DatabaseKey>, cx: &mut TestAppContext) -> Look {
        let brings = (self.state).update(cx, |state, cx| {
            state.bring_a_file(&self.vault(), self.at(), cx)
        });
        let file = match self.came(brings.expect("it is open and has no sync"), cx) {
            Ok(file) => file,
            Err(look) => return look,
        };
        let look = self.state.update(cx, |state, cx| {
            state.look_at_a_file(&self.vault(), file, typed, &self.wanted, cx)
        });
        self.came(look.expect("it is open and has no sync"), cx)
    }

    /// The vault here has another master password by now.
    pub(crate) fn opens_with(&self, password: &str, cx: &mut TestAppContext) {
        let vault = self.here(Clone::clone);
        fs::write(self.vault(), bytes_with(&vault, key(password))).unwrap();
        let document = crate::keepass::KeePassRepository::open(self.vault(), password, None);
        self.state.update(cx, |state, _| {
            state.open_for_test(self.vault(), document.expect("it opens"));
        });
    }

    fn try_it(&self, file: FileThere, password: &str, cx: &mut TestAppContext) -> Look {
        let look = self.state.update(cx, |state, cx| {
            state.try_a_password(&self.vault(), file, password, &self.wanted, cx)
        });
        self.came(look.expect("it is open"), cx)
    }

    fn came<T: 'static>(&self, task: Task<T>, cx: &mut TestAppContext) -> T {
        let came = Rc::new(RefCell::new(None));
        let then = came.clone();
        let wait = cx.spawn(async move |_| {
            then.replace(Some(task.await));
        });
        cx.run_until_parked();
        drop(wait);
        came.take().expect("it is over")
    }

    fn finds_the_same(&self, cx: &mut TestAppContext) -> SameVault {
        match self.look(None, cx) {
            Look::IsTheSame(same) => *same,
            Look::DoesNotOpen(file) => match self.try_it(*file, THERE, cx) {
                Look::IsTheSame(same) => *same,
                look => panic!("{}", says(&look)),
            },
            look => panic!("{}", says(&look)),
        }
    }

    /// Ties them, and stops as soon as the vault knows of it.
    fn tie(&self, same: SameVault, cx: &mut TestAppContext) -> CopyNumber {
        let begun = self
            .state
            .update(cx, |state, cx| state.sync_with_a_file(same, cx));
        let (number, copied) = begun.expect("it can be tied");
        copied.detach();
        while !self.is_tied(number, cx) {
            assert!(cx.executor().tick(), "it is never tied");
        }
        number
    }

    fn is_tied(&self, number: CopyNumber, cx: &TestAppContext) -> bool {
        (self.state).read_with(cx, |state, _| state.is_tied_to_the_new(number))
    }

    fn first_sync(&self, cx: &TestAppContext) -> FirstSync {
        (self.state).read_with(cx, |state, _| state.first_sync_of(&self.vault()))
    }

    fn does(&self, number: CopyNumber, cx: &TestAppContext) -> PutTogether {
        (self.state).read_with(cx, |state, _| state.puts_together(number))
    }

    fn brought(&self, number: CopyNumber, cx: &TestAppContext) -> usize {
        (self.state).read_with(cx, |state, _| state.brought_by(number))
    }

    pub(crate) fn open_questions(&self, cx: &TestAppContext) -> usize {
        (self.state).read_with(cx, |state, _| state.open_questions(&self.vault()))
    }

    /// Somebody takes what is here, for the next question without an answer.
    pub(crate) fn answer_the_next(&self, cx: &mut TestAppContext) {
        self.answers(Side::Local, cx);
    }

    fn answers(&self, side: Side, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let vault = OpenVaultId(state.vault_session_id_for(&self.vault()).unwrap());
            let asked = state.differences(vault).expect("somebody has to decide");
            let mut open = asked.questions().iter().map(|question| &question.thing);
            let next = open.find(|thing| asked.answer(thing).is_none());
            let (next, stamp) = (next.unwrap().clone(), asked.stamp());
            state.answer_difference(vault, &next, side, stamp, cx);
        });
    }

    pub(crate) fn settings(&self) -> Option<SyncConfig> {
        config::load(&self.vault()).unwrap()
    }

    pub(crate) fn here<T>(&self, read: impl FnOnce(&Database) -> T) -> T {
        let bytes = fs::read(self.vault()).unwrap();
        read(&Database::parse(&bytes, key(HERE)).expect("it opens"))
    }

    pub(crate) fn there<T>(&self, password: &str, read: impl FnOnce(&Database) -> T) -> T {
        read(&Database::parse(&self.there.get(), key(password)).expect("it opens"))
    }

    pub(crate) fn notice(&self, cx: &mut TestAppContext) -> Option<String> {
        self.state
            .update(cx, |state, _| state.take_pending_notice())
    }

    /// Runs `what`, and neither file nor any setting is another one after it.
    pub(crate) fn changes_nothing<T>(&self, what: impl FnOnce() -> T) -> T {
        let files = || (fs::read(self.vault()).unwrap(), self.there.get());
        let before = files();
        let came = what();
        assert!(files() == before, "a file was written");
        assert_eq!(self.settings(), None);
        assert!(self.keychain.entries().is_empty());
        came
    }
}

fn says(look: &Look) -> &'static str {
    match look {
        Look::IsTheSame(_) => "the same",
        Look::DoesNotOpen(_) => "does not open",
        Look::KeyFileDoesNotFit(_) => "the key file",
        Look::IsAnother(_) => "another",
        Look::BelongsTo(_) => "of another vault",
        Look::No(NoLook::NotReadable) => "not readable",
        Look::No(NoLook::TakesTooLong) => "takes too long",
        Look::No(_) => "no look",
        Look::Nothing => "nothing",
    }
}

// The look.

#[gpui::test]
fn a_look_says_what_is_there_and_changes_nothing(cx: &mut TestAppContext) {
    at_home!("a_look_says_what_is_there_and_changes_nothing");
    let mine = vault_with(2);
    let mut newer = mine.clone();
    add(&mut newer, "Theirs");
    let another = vault_with(1);
    let is_there = [
        (&newer, HERE, "the same"),
        (&newer, THERE, "does not open"),
        (&another, HERE, "another"),
        (&another, THERE, "does not open"),
    ];
    for provider in BOTH {
        for (there, password, expected) in is_there {
            let app = bench(provider, &mine, there, password, cx);
            let look = app.changes_nothing(|| app.look(None, cx));
            assert_eq!(says(&look), expected);
            if let Look::IsTheSame(same) = look {
                assert_eq!((same.here.entries, same.there.entries), (2, 3));
                assert!(same.here.saved.is_some() && same.there.saved.is_some());
            }
        }
        // One of the entries here can be in memory only.
        let app = bench(provider, &mine, &newer, HERE, cx);
        app.state.update(cx, |state, _| {
            state.fail_save_for_test(crate::keepass::SaveTrouble::NoRoom);
        });
        let Look::IsTheSame(same) = app.look(None, cx) else {
            panic!("it is the same vault");
        };
        assert!(same.here.saved.is_none() && same.there.saved.is_some());
        let app = bench(provider, &mine, &newer, HERE, cx);
        app.there.put(b"no vault at all".to_vec());
        let look = app.changes_nothing(|| app.look(None, cx));
        assert_eq!(says(&look), "not readable");
    }
}

/// What somebody types is tried with the file that is here already, as often as they
/// like.
#[gpui::test]
fn a_password_can_be_tried_again(cx: &mut TestAppContext) {
    at_home!("a_password_can_be_tried_again");
    let mine = vault_with(2);
    for (there, expected) in [(&mine, "the same"), (&vault_with(1), "another")] {
        for provider in BOTH {
            let app = bench(provider, &mine, there, THERE, cx);
            let Look::DoesNotOpen(file) = app.look(None, cx) else {
                panic!("it opens");
            };
            app.there.is_offline.set(true);
            app.changes_nothing(|| {
                let Look::DoesNotOpen(file) = app.try_it(*file, "a guess", cx) else {
                    panic!("it opens");
                };
                assert_eq!(says(&app.try_it(*file, THERE, cx)), expected);
            });
        }
    }
}

/// A vault with a key file. The file there can have been made without it.
#[gpui::test]
fn it_says_that_the_key_file_does_not_fit(cx: &mut TestAppContext) {
    at_home!("it_says_that_the_key_file_does_not_fit");
    let mine = vault_with(1);
    let app = bench(SyncProvider::ICloudDrive, &mine, &mine, THERE, cx);
    let with_file = key(HERE).with_keyfile(&mut &b"a key file"[..]).unwrap();
    fs::write(app.vault(), bytes_with(&mine, with_file)).unwrap();
    let key_file = app.folder.path().join("haus.key");
    fs::write(&key_file, "a key file").unwrap();
    let document = crate::keepass::KeePassRepository::open(app.vault(), HERE, Some(&key_file));
    app.state.update(cx, |state, _| {
        state.open_for_test(app.vault(), document.expect("it opens"));
    });
    let Look::DoesNotOpen(file) = app.look(None, cx) else {
        panic!("it opens");
    };
    let Look::DoesNotOpen(file) = app.try_it(*file, "a guess", cx) else {
        panic!("it opens");
    };
    let look = app.try_it(*file, THERE, cx);
    assert_eq!(says(&look), "the key file");
    // The password of the vault, but without the key file. Only a password that somebody
    // has typed is tried like that, so the first look says nothing of the key file.
    app.there.put(bytes_with(&mine, key(HERE)));
    let Look::DoesNotOpen(file) = app.look(None, cx) else {
        panic!("it opens");
    };
    assert_eq!(says(&app.try_it(*file, HERE, cx)), "the key file");
    // With the older password and the same key file it does.
    let with_file = key(THERE).with_keyfile(&mut &b"a key file"[..]).unwrap();
    app.there.put(bytes_with(&mine, with_file));
    assert_eq!(says(&app.look(None, cx)), "does not open");
    app.finds_the_same(cx);
}

#[gpui::test]
fn a_file_of_another_vault_on_this_mac_is_not_opened(cx: &mut TestAppContext) {
    at_home!("a_file_of_another_vault_on_this_mac_is_not_opened");
    let mine = vault_with(1);
    for provider in BOTH {
        let app = bench(provider, &mine, &mine, HERE, cx);
        let same = app.finds_the_same(cx);
        let other = app.folder.path().join("Other.kdbx");
        let of_another = SyncConfig {
            local_path: other.clone(),
            ..same.settings.clone()
        };
        config::save(&of_another).unwrap();
        // Its copy is gone, so nothing on this Mac has the file.
        app.finds_the_same(cx);
        fs::write(&other, "a vault").unwrap();
        let Look::BelongsTo(whose) = app.look(None, cx) else {
            panic!("nobody has it");
        };
        assert_eq!(whose, other);
        config::delete(&other).unwrap();
    }
}

/// Each try is as long as an unlock, and nothing can stop one that has begun.
#[gpui::test]
fn no_try_begins_that_nobody_waits_for(cx: &mut TestAppContext) {
    at_home!("no_try_begins_that_nobody_waits_for");
    let mine = vault_with(1);
    let app = bench(SyncProvider::ICloudDrive, &mine, &mine, THERE, cx);
    let Look::DoesNotOpen(file) = app.look(None, cx) else {
        panic!("it opens");
    };
    app.wanted.store(false, Ordering::Release);
    assert_eq!(says(&app.try_it(*file, THERE, cx)), "nothing");
    assert_eq!(says(&app.look(None, cx)), "nothing");
}

/// The vault can be locked while the file is on its way, and while it is opened.
#[gpui::test]
fn a_look_ends_with_a_lock(cx: &mut TestAppContext) {
    at_home!("a_look_ends_with_a_lock");
    let mine = vault_with(1);
    let app = bench(SyncProvider::ICloudDrive, &mine, &mine, HERE, cx);
    let file = the_file_at(app.at()).expect("it is there");
    let file = bring(file, &app.vault()).expect("it is there");
    let look = app.state.update(cx, |state, cx| {
        let look = state.look_at_a_file(&app.vault(), file.clone(), None, &app.wanted, cx);
        let _ = state.lock_vault(cx);
        look
    });
    assert_eq!(says(&app.came(look.expect("it was open"), cx)), "nothing");
    app.state.update(cx, |state, cx| {
        let look = state.look_at_a_file(&app.vault(), file, None, &app.wanted, cx);
        assert!(look.is_none(), "it is locked");
        let brings = state.bring_a_file(&app.vault(), app.at(), cx);
        assert!(brings.is_none(), "it is locked");
    });
}

#[gpui::test]
fn it_says_why_nobody_can_look(cx: &mut TestAppContext) {
    at_home!("it_says_why_nobody_can_look");
    let mine = vault_with(1);
    let app = bench(SyncProvider::ICloudDrive, &mine, &mine, HERE, cx);
    // The lock screen asks whether that is fine. Here nobody does.
    let costs = KdfConfirmationRequired(KdfCost {
        variant: Argon2Variant::Argon2id,
        memory: 2 << 30,
        iterations: 9,
        parallelism: 4,
    });
    let session = |state: &AppState| state.vault_session_id_for(&app.vault()).unwrap();
    let file = the_file_at(app.at()).expect("it is there");
    let file = bring(file, &app.vault()).expect("it is there");
    let look = app.state.read_with(cx, |state, _| {
        let costs = DatabaseOpenError::Io(Error::new(ErrorKind::InvalidData, costs));
        state.what_it_is(&app.vault(), session(state), file, Opened::Not(costs))
    });
    assert_eq!(says(&look), "takes too long");

    fs::remove_file(&app.there.path).unwrap();
    let Look::No(why) = app.look(None, cx) else {
        panic!("it is there");
    };
    assert_eq!(why, NoLook::Stopped(Stop::NoVault));
    let large = || Error::new(ErrorKind::InvalidData, LimitExceeded::FileSize);
    let too_large = ServiceError::ICloud(ICloudError::Io {
        path: app.vault(),
        source: large(),
    });
    assert_eq!(no_look(&too_large), NoLook::TooLarge);
    let too_large = ServiceError::Graph(GraphError::VaultTooLarge);
    assert_eq!(no_look(&too_large), NoLook::TooLarge);
    let ran_out = ServiceError::Auth(AuthError::InvalidGrant(None));
    assert_eq!(no_look(&ran_out), NoLook::SignedOut);
}

// The tie, and the first sync.

#[gpui::test]
fn both_have_everything_afterwards(cx: &mut TestAppContext) {
    at_home!("both_have_everything_afterwards");
    for provider in BOTH {
        for password in [HERE, THERE] {
            let old = vault_with(3);
            let (mut mine, mut theirs) = (old.clone(), old);
            add(&mut mine, "Mine");
            change(&mut mine, "Entry 00", "from here", 5);
            add(&mut theirs, "Theirs");
            change(&mut theirs, "Entry 01", "from there", 5);
            let app = bench(provider, &mine, &theirs, password, cx);
            let same = app.changes_nothing(|| app.finds_the_same(cx));
            let number = app.tie(same, cx);
            assert_eq!(app.does(number, cx), PutTogether::Compares);
            // A crash now finds the tie, and that nothing was compared yet.
            let tied = app.settings().expect("they are on disk");
            assert_eq!(tied.last_etag, "");
            assert_eq!(tied.uploaded_local_revision.as_deref(), Some(""));
            assert_eq!(tied.last_exchange, LastExchange::default());

            cx.run_until_parked();
            assert_eq!(app.first_sync(cx), FirstSync::Worked);
            // The new one and the changed one.
            assert_eq!(app.brought(number, cx), 2);
            assert!(!app.is_tied(number, cx), "it is a sync like any other");
            let what = |db: &Database| {
                let titles = titles(db);
                assert_eq!(titles.len(), 5);
                let of = |title| password_of(db, title);
                (titles, of("Entry 00"), of("Entry 01"))
            };
            let both = app.here(what);
            assert_eq!(both.1.as_deref(), Some("from here"));
            assert_eq!(both.2.as_deref(), Some("from there"));
            // It opens with the password of this vault now.
            assert_eq!(app.there(HERE, what), both);
            let settings = app.settings().expect("it syncs");
            assert_ne!(settings.last_etag, "");
            assert!(settings.last_exchange.time().is_some(), "both are the same");
            assert_eq!(app.notice(cx), None);
            app.state.update(cx, |state, _| {
                let keys = state.document_for_test().keys_of_the_cloud_copy();
                assert_eq!(keys.len(), 1, "the other one is gone");
            });
            config::delete(&app.vault()).unwrap();
        }
    }
}

/// Nothing says when both were the same, so the later time cannot decide alone. The
/// one there is older, and somebody is asked all the same.
#[gpui::test]
fn a_change_on_both_sides_is_asked_about(cx: &mut TestAppContext) {
    at_home!("a_change_on_both_sides_is_asked_about");
    for provider in BOTH {
        for (mine_ago, theirs_ago) in [(5, 60), (60, 5)] {
            let old = vault_with(2);
            let (mut mine, mut theirs) = (old.clone(), old);
            change(&mut mine, "Entry 00", "from here", mine_ago);
            change(&mut theirs, "Entry 00", "from there", theirs_ago);
            add(&mut theirs, "Theirs");
            let app = bench(provider, &mine, &theirs, HERE, cx);
            let there = app.there.get();
            let same = app.finds_the_same(cx);
            let number = app.tie(same, cx);
            cx.run_until_parked();
            assert_eq!(app.open_questions(cx), 1);
            assert_eq!(app.does(number, cx), PutTogether::Compares);
            assert!(app.there.get() == there, "nothing goes there unseen");
            assert_eq!(app.here(titles).len(), 2);
            // Also not after the next start of FerrisPass.
            app.lock(cx);
            app.unlock(cx);
            app.state.update(cx, AppState::auto_sync_all);
            cx.run_until_parked();
            assert_eq!(app.open_questions(cx), 1);
            assert!(app.there.get() == there);
            let settings = app.settings().expect("it is tied");
            assert_eq!(settings.last_exchange.time(), None);
            config::delete(&app.vault()).unwrap();
        }
    }
}

/// "Cancel" while both are compared, or while somebody would have to decide.
#[gpui::test]
fn whoever_cancels_in_time_changes_nothing(cx: &mut TestAppContext) {
    at_home!("whoever_cancels_in_time_changes_nothing");
    for provider in BOTH {
        for is_asked in [false, true] {
            let old = vault_with(2);
            let (mut mine, mut theirs) = (old.clone(), old);
            change(&mut theirs, "Entry 00", "from there", 5);
            if is_asked {
                change(&mut mine, "Entry 00", "from here", 5);
            }
            let app = bench(provider, &mine, &theirs, THERE, cx);
            app.changes_nothing(|| {
                let same = app.finds_the_same(cx);
                let number = app.tie(same, cx);
                if is_asked {
                    cx.run_until_parked();
                    assert_eq!(app.open_questions(cx), 1);
                }
                app.state
                    .update(cx, |state, cx| state.cancel_the_copy(number, cx));
                cx.run_until_parked();
                assert_eq!(app.first_sync(cx), FirstSync::Ended);
                assert_eq!(app.open_questions(cx), 0);
                assert_eq!(app.notice(cx), None);
            });
        }
    }
}

/// From the first of the two writes on, half of it is done.
#[gpui::test]
fn nobody_cancels_what_is_being_written(cx: &mut TestAppContext) {
    at_home!("nobody_cancels_what_is_being_written");
    for provider in BOTH {
        let mine = vault_with(1);
        let mut theirs = mine.clone();
        add(&mut theirs, "Theirs");
        let app = bench(provider, &mine, &theirs, HERE, cx);
        let same = app.finds_the_same(cx);
        let number = app.tie(same, cx);
        while app.does(number, cx) == PutTogether::Compares {
            assert!(cx.executor().tick(), "nothing is written");
        }
        assert_eq!(app.does(number, cx), PutTogether::SavesHere);
        app.state
            .update(cx, |state, cx| state.cancel_the_copy(number, cx));
        cx.run_until_parked();
        assert_eq!(app.first_sync(cx), FirstSync::Worked);
        assert_eq!(app.here(titles), ["Entry 00", "Theirs"]);
        config::delete(&app.vault()).unwrap();
    }
}

/// Somebody saves the file there between the look and the press. It can be another
/// vault by now, or have another password.
#[gpui::test]
fn a_file_that_is_another_by_now_is_not_tied(cx: &mut TestAppContext) {
    at_home!("a_file_that_is_another_by_now_is_not_tied");
    for provider in BOTH {
        let mine = vault_with(1);
        let app = bench(provider, &mine, &mine, HERE, cx);
        let same = app.finds_the_same(cx);
        app.there.put(bytes_with(&vault_with(3), key(HERE)));
        app.changes_nothing(|| {
            let begun = app.state.update(cx, |state, cx| {
                state.sync_with_a_file(same, cx).expect("it begins")
            });
            let copied = app.came(begun.1, cx);
            assert!(matches!(copied, Copied::Not(NotCopied::IsAnotherNow)));
            assert_eq!(app.first_sync(cx), FirstSync::Ended);
            assert_eq!(app.notice(cx), None);
        });
    }
}

/// The write here has worked, and the one there has not.
#[gpui::test]
fn what_came_from_there_stays_without_the_upload(cx: &mut TestAppContext) {
    at_home!("what_came_from_there_stays_without_the_upload");
    let old = vault_with(1);
    let (mut mine, mut theirs) = (old.clone(), old);
    add(&mut mine, "Mine");
    add(&mut theirs, "Theirs");
    let app = bench(SyncProvider::SharePoint, &mine, &theirs, THERE, cx);
    let same = app.finds_the_same(cx);
    let number = app.tie(same, cx);
    app.there.receives.set(500);
    cx.run_until_parked();
    assert_eq!(app.first_sync(cx), FirstSync::HasNotWorked);
    assert_eq!(app.does(number, cx), PutTogether::SavesThere);
    assert_eq!(app.here(titles), ["Entry 00", "Mine", "Theirs"]);
    assert_eq!(app.there(THERE, titles), ["Entry 00", "Theirs"]);
    // The next sync catches up, also with the other password there.
    app.there.receives.set(200);
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    assert_eq!(app.first_sync(cx), FirstSync::Worked);
    assert_eq!(app.there(HERE, titles).len(), 3);
    assert_eq!(app.brought(number, cx), 1);
}

/// FerrisPass is locked, or ends, before both were compared. The settings are there,
/// and the next unlock goes on with them.
#[gpui::test]
fn a_lock_right_after_the_tie_loses_nothing(cx: &mut TestAppContext) {
    at_home!("a_lock_right_after_the_tie_loses_nothing");
    for provider in BOTH {
        for password in [HERE, THERE] {
            let old = vault_with(1);
            let (mut mine, mut theirs) = (old.clone(), old);
            add(&mut mine, "Mine");
            add(&mut theirs, "Theirs");
            let app = bench(provider, &mine, &theirs, password, cx);
            let same = app.finds_the_same(cx);
            app.tie(same, cx);
            app.lock(cx);
            assert!(app.settings().is_some());
            assert_eq!(app.there(password, titles), ["Entry 00", "Theirs"]);
            app.unlock(cx);
            app.state.update(cx, |state, cx| state.sync_now(cx));
            cx.run_until_parked();
            if password == HERE {
                assert_eq!(app.first_sync(cx), FirstSync::Worked);
                assert_eq!(app.there(HERE, titles).len(), 3);
                assert_eq!(app.here(titles).len(), 3);
            } else {
                // Nobody knows the other password any more, and the file stays.
                assert_eq!(app.first_sync(cx), FirstSync::HasNotWorked);
                assert_eq!(app.there(THERE, titles), ["Entry 00", "Theirs"]);
            }
            config::delete(&app.vault()).unwrap();
        }
    }
}

/// A lock before anything was tied. Nothing is, and nobody is told about a copy.
#[gpui::test]
fn a_lock_before_the_tie_ties_nothing(cx: &mut TestAppContext) {
    at_home!("a_lock_before_the_tie_ties_nothing");
    let mine = vault_with(1);
    for provider in BOTH {
        let app = bench(provider, &mine, &mine, HERE, cx);
        let same = app.finds_the_same(cx);
        app.changes_nothing(|| {
            let begun = app.state.update(cx, |state, cx| {
                let begun = state.sync_with_a_file(same, cx).expect("it begins");
                let _ = state.lock_vault(cx);
                begun
            });
            assert!(matches!(app.came(begun.1, cx), Copied::LockedBefore));
            assert_eq!(app.notice(cx), None);
        });
    }
}
