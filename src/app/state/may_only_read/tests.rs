//! Some Macs and one file in OneDrive. One of the accounts may only read it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs;
use std::rc::Rc;

use chrono::{NaiveDateTime, TimeDelta};
use gpui::{Entity, TestAppContext};
use keepass::db::{EntryId, GroupId, fields};

use super::*;
use crate::keepass::EntryDraft;
use crate::sync::config::{self, AccountId, SyncProvider, local_revision};
use crate::sync::http::fake::{self, Asked, Serving};
use crate::sync::tokens::fake as keychain;
use crate::ui::windows::panel::tests::run_in_own_home;

/// Runs the test in a home of its own, because it saves the settings of a sync.
macro_rules! at_home {
    ($test:literal) => {
        if !run_in_own_home(module_path!(), $test) {
            return;
        }
    };
}

mod in_the_window;
mod last_exchange;
mod only_mine;
mod story;
mod what_was_sent;

impl AppState {
    /// An upload of the vault at `path` was refused, because the account may only
    /// read the file.
    pub(crate) fn may_only_read_for_test(&mut self, path: &Path) {
        let session = self.sync_session_for(path).expect("an open vault");
        self.may_only_read.insert(path.to_path_buf(), session);
    }
}

/// The accounts. Only the first one may not write.
const READER: &str = "reader";
const WRITER: &str = "writer";
const OTHER: &str = "other";

/// What the reader asked for, and how that ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Done {
    Looked,
    Fetched,
    Uploaded,
    /// The file there was not the one it knew.
    Overtaken,
    /// The upload.
    Refused,
    /// The look.
    ShutOut,
    /// Asked to wait.
    PutOff,
}

struct OneDrive {
    file: RefCell<Vec<u8>>,
    version: Cell<usize>,
    may_read: Cell<bool>,
    may_write: Cell<bool>,
    /// The access ends right after an upload that came too late.
    is_about_to_shut: Cell<bool>,
    is_there: Cell<bool>,
    is_offline: Cell<bool>,
    /// It asks everybody to wait.
    is_busy: Cell<bool>,
    /// Whether it says who may write before it says which file is there.
    asks_who_first: Cell<bool>,
    done: RefCell<Vec<Done>>,
    /// The account whose OneDrive it is.
    whose: Cell<&'static str>,
    /// The answer with everybody who gets to the file.
    list: RefCell<(u16, String)>,
    /// The file says that it was shared.
    is_shared: Cell<bool>,
    /// What the reader asked about that.
    asked_who: RefCell<Vec<&'static str>>,
}

impl OneDrive {
    fn etag(&self) -> String {
        format!("v{}", self.version.get())
    }

    fn go_offline(&self, is_offline: bool) {
        self.is_offline.set(is_offline);
    }

    fn put(&self, bytes: Vec<u8>) {
        self.file.replace(bytes);
        self.version.set(self.version.get() + 1);
    }

    fn answer(&self, asked: &Asked) -> (u16, String) {
        if self.is_offline.get() {
            return (0, String::new());
        }
        let address = asked.url.split('?').next().unwrap();
        if address.ends_with("/token") {
            let mut all = [READER, WRITER, OTHER].into_iter();
            let is_it = |who: &&str| asked.body.contains(&format!("refresh_token={who}"));
            let who = all.find(is_it).expect("one of the accounts");
            let token = format!(
                r#"{{"access_token": "{who}", "refresh_token": "{who}", "expires_in": 36000}}"#
            );
            return (200, token);
        }
        let is_reader = asked.headers["authorization"] == format!("Bearer {READER}");
        let note = |what| {
            if is_reader {
                self.done.borrow_mut().push(what);
            }
        };
        let ask_who = |what| {
            if is_reader {
                self.asked_who.borrow_mut().push(what);
            }
        };
        if address.ends_with("/me/drive") {
            ask_who("the drive");
            let bearer = asked.headers["authorization"].to_str().unwrap();
            let who = bearer.trim_start_matches("Bearer ");
            let drive = match who == self.whose.get() {
                true => "drive",
                false => "another",
            };
            let owner = format!(r#"{{"user": {{"id": "{who}"}}}}"#);
            return (200, format!(r#"{{"id": "{drive}", "owner": {owner}}}"#));
        }
        if address.ends_with("/permissions") {
            ask_who("the list");
            return self.list.borrow().clone();
        }
        let is_upload = asked.method == "PUT";
        if self.is_busy.get() {
            note(Done::PutOff);
            return (429, String::new());
        }
        let denied = r#"{"error": {"code": "accessDenied"}}"#;
        if is_reader && !self.may_read.get() {
            note(if is_upload {
                Done::Refused
            } else {
                Done::ShutOut
            });
            return (403, denied.into());
        }
        if !self.is_there.get() {
            return (404, r#"{"error": {"code": "itemNotFound"}}"#.into());
        }
        let item = || {
            let etag = self.etag();
            let shared = match self.is_shared.get() {
                true => r#", "shared": {"scope": "users"}"#,
                false => "",
            };
            format!(r#"{{"id": "file", "eTag": "{etag}", "name": "Haus.kdbx"{shared}}}"#)
        };
        if !is_upload {
            if address.ends_with("/content") {
                note(Done::Fetched);
                fake::send_file(self.file.borrow().clone(), &self.etag());
            } else {
                note(Done::Looked);
            }
            return (200, item());
        }
        let may_not = is_reader && !self.may_write.get();
        let is_another = asked.headers["if-match"].to_str().unwrap() != self.etag();
        if may_not && (self.asks_who_first.get() || !is_another) {
            note(Done::Refused);
            return (403, denied.into());
        }
        if is_another {
            note(Done::Overtaken);
            if self.is_about_to_shut.take() {
                self.may_read.set(false);
            }
            return (412, "{}".into());
        }
        note(Done::Uploaded);
        self.put(asked.bytes.clone());
        (200, item())
    }

    /// What the reader did since the last time this was asked.
    fn done(&self) -> Vec<Done> {
        self.done.take()
    }
}

struct Mac {
    state: Entity<AppState>,
    vault: PathBuf,
    /// The person does not wait for one thing to end before the next.
    hurries: Cell<bool>,
}

impl Mac {
    fn new(who: &str, folder: &Path, there: &[u8], cx: &mut TestAppContext) -> Self {
        let vault = folder.join(who).join("Haus.kdbx");
        fs::create_dir(vault.parent().unwrap()).unwrap();
        fs::write(&vault, there).unwrap();
        let mut config = SyncConfig::new_icloud(
            vault.clone(),
            "https://web/".into(),
            String::new(),
            local_revision(there),
        );
        config.provider = SyncProvider::SharePoint;
        config.account_id = AccountId::new(who);
        config.account_email = format!("{who}@nordhafen.example");
        (config.drive_id, config.item_id) = ("drive".into(), "file".into());
        config.last_etag = "v0".into();
        config.remote_bookmark = None;
        config::save(&config).unwrap();
        let mac = Self {
            state: cx.new(|_| AppState::default()),
            vault,
            hurries: Cell::new(false),
        };
        mac.unlock(cx);
        mac
    }

    fn unlock(&self, cx: &mut TestAppContext) {
        self.act(cx, |state, cx| {
            state.open_file_for_test(&self.vault);
            state.retry_sync_restore(cx);
        });
    }

    fn lock(&self, cx: &mut TestAppContext) {
        self.act(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        assert!(!self.is_open(cx));
    }

    fn act(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut AppState, &mut Context<AppState>),
    ) {
        self.state.update(cx, act);
        if !self.hurries.get() {
            cx.run_until_parked();
        }
    }

    fn is_open(&self, cx: &TestAppContext) -> bool {
        (self.state).read_with(cx, |state, _| state.is_unlocked_path(&self.vault))
    }

    fn interval(&self, cx: &mut TestAppContext) {
        self.act(cx, AppState::auto_sync_all);
    }

    fn sync_now(&self, cx: &mut TestAppContext) {
        self.act(cx, AppState::sync_now);
    }

    /// What the page of the vault in the settings knows of the sync.
    fn page(&self, cx: &TestAppContext) -> VaultSync {
        let open = |state: &AppState| state.unlocked_vault(&self.vault);
        let open = self.state.read_with(cx, |state, _| open(state));
        open.expect("it is unlocked").sync.expect("it syncs")
    }

    fn is_up_to_date(&self, cx: &TestAppContext) -> bool {
        let page = self.page(cx);
        page.stage == SyncStage::UpToDate && !page.ahead
    }

    /// It says that it may not write, and that something is only here.
    fn keeps_something(&self, cx: &TestAppContext) -> bool {
        self.page(cx).stage == SyncStage::Failed(SyncFailure::MayNotChange)
    }

    fn database<T>(&self, cx: &TestAppContext, read: impl FnOnce(&Database) -> T) -> T {
        self.state.read_with(cx, |state, _| {
            let VaultStatus::Open { document, .. } = state.vault_status() else {
                panic!("it is locked");
            };
            read(document.database())
        })
    }

    /// Puts an entry at the top of the vault, which saves it.
    fn add(&self, title: &str, cx: &mut TestAppContext) {
        let draft = EntryDraft {
            title: title.into(),
            ..EntryDraft::default()
        };
        self.create(draft, cx);
    }

    fn create(&self, draft: EntryDraft, cx: &mut TestAppContext) {
        let top = self.database(cx, |db| db.root().id().to_string());
        self.act(cx, |state, cx| {
            state.create_entry(&top, draft, cx).expect("an entry");
        });
    }

    /// Gives an entry another username, and saves it.
    fn edit(&self, title: &str, name: &str, cx: &mut TestAppContext) {
        self.change(title, |mine| mine.username = name.into(), cx);
    }

    /// Changes an entry as the editor does, and saves it.
    fn change(&self, title: &str, change: impl FnOnce(&mut EntryDraft), cx: &mut TestAppContext) {
        self.act(cx, |state, cx| {
            let VaultStatus::Open { document, .. } = state.vault_status() else {
                panic!("it is locked");
            };
            let entry = entry_called(document.database(), title).to_string();
            let opened = document.open_entry(&entry).expect("it is there");
            let mut mine = opened.fields().clone();
            change(&mut mine);
            let saved = state.save_entry_edit(&opened, &mine, None, None, cx);
            assert!(matches!(saved, Ok(EditOutcome::Done(_))));
        });
    }

    fn username(&self, title: &str, cx: &TestAppContext) -> String {
        self.database(cx, |db| username(db, title))
    }

    /// Opens or closes a folder in the sidebar.
    fn toggle(&self, name: &str, cx: &mut TestAppContext) {
        let folder = self.database(cx, |db| folder_called(db, name).to_string());
        self.act(cx, |state, cx| state.toggle_group_expanded(&folder, cx));
    }

    fn has(&self, title: &str, cx: &TestAppContext) -> bool {
        self.database(cx, |db| titles(db).contains(title))
    }
}

fn entry_called(db: &Database, title: &str) -> EntryId {
    let mut all = db.iter_all_entries();
    let entry = all.find(|entry| entry.get(fields::TITLE) == Some(title));
    entry.expect("it is there").id()
}

/// The folder whose name begins with `name`.
fn folder_called(db: &Database, name: &str) -> GroupId {
    let mut all = db.iter_all_groups();
    let folder = all.find(|folder| folder.name.starts_with(name));
    folder.expect("it is there").id()
}

fn username(db: &Database, title: &str) -> String {
    let entry = db.entry(entry_called(db, title)).unwrap();
    entry.get(fields::USERNAME).unwrap_or_default().to_owned()
}

fn titles(db: &Database) -> BTreeSet<String> {
    let all = db.iter_all_entries();
    all.filter_map(|entry| entry.get(fields::TITLE).map(str::to_owned))
        .collect()
}

/// What is where, and what expires when.
fn outline(db: &Database) -> BTreeSet<String> {
    let folders = db.iter_all_groups().map(|folder| {
        let inside = folder.parent().map(|parent| parent.name.clone());
        format!("{inside:?} > {}", folder.name)
    });
    let entries = db.iter_all_entries().map(|entry| {
        let title = entry.get(fields::TITLE).unwrap_or_default();
        let name = entry.get(fields::USERNAME).unwrap_or_default();
        let (expires, expiry) = (entry.times.expires, entry.times.expiry);
        let inside = entry.parent().name.clone();
        format!("{inside} > {title} {name} {expires:?} {expiry:?}")
    });
    folders.chain(entries).collect()
}

fn key() -> DatabaseKey {
    DatabaseKey::new().with_password("pw")
}

fn bytes_of(db: &Database) -> Vec<u8> {
    let mut bytes = Vec::new();
    db.save(&mut bytes, key()).expect("its bytes");
    bytes
}

/// So many entries in as many folders, all from yesterday.
fn made_yesterday(count: usize) -> Vec<u8> {
    let mut db = Database::with_config(keepass::config::DatabaseConfig {
        kdf_config: keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let at = Some(keepass::db::Times::now() - TimeDelta::days(1));
    let mut top = db.root_mut();
    let mut bin = top.add_group();
    bin.name = "Recycle Bin".into();
    bin.times.last_modification = at;
    bin.times.location_changed = at;
    let bin = bin.id().uuid();
    db.meta.recyclebin_enabled = Some(true);
    db.meta.recyclebin_uuid = Some(bin);
    db.meta.recyclebin_changed = at;
    for number in 0..count {
        let mut top = db.root_mut();
        let mut folder = top.add_group();
        folder.name = format!("Folder {number:02}");
        folder.times.last_modification = at;
        folder.times.location_changed = at;
        let mut entry = folder.add_entry();
        entry.set_unprotected(fields::TITLE, format!("Entry {number:02}"));
        entry.times.last_modification = at;
        entry.times.location_changed = at;
    }
    bytes_of(&db)
}

struct All {
    onedrive: Rc<OneDrive>,
    reader: Mac,
    folder: tempfile::TempDir,
    _keychain: Rc<keychain::Keychain>,
    _server: Serving,
}

impl All {
    /// The reader and the file. Its Mac has it as it is there.
    fn new(count: usize, cx: &mut TestAppContext) -> Self {
        let there = made_yesterday(count);
        let onedrive = Rc::new(OneDrive {
            file: RefCell::new(there.clone()),
            version: Cell::new(0),
            may_read: Cell::new(true),
            may_write: Cell::new(false),
            is_about_to_shut: Cell::new(false),
            is_there: Cell::new(true),
            is_offline: Cell::new(false),
            is_busy: Cell::new(false),
            asks_who_first: Cell::new(true),
            done: RefCell::default(),
            whose: Cell::new(OTHER),
            list: RefCell::new((403, String::new())),
            is_shared: Cell::new(false),
            asked_who: RefCell::default(),
        });
        let server = onedrive.clone();
        let server = fake::serve(move |asked| server.answer(asked));
        let keychain = keychain::empty();
        for who in [READER, WRITER, OTHER] {
            keychain.put(who, who);
        }
        let folder = tempfile::tempdir().unwrap();
        Self {
            reader: Mac::new(READER, folder.path(), &there, cx),
            onedrive,
            folder,
            _keychain: keychain,
            _server: server,
        }
    }

    /// Somebody else with FerrisPass.
    fn another(&self, who: &str, cx: &mut TestAppContext) -> Mac {
        assert_eq!(self.onedrive.version.get(), 0, "the file is as it was");
        Mac::new(who, self.folder.path(), &self.onedrive.file.borrow(), cx)
    }

    /// Another program changes the file there.
    fn others(&self, change: impl FnOnce(&mut Database)) {
        let mut db = Database::parse(&self.onedrive.file.borrow(), key()).expect("it opens");
        change(&mut db);
        self.onedrive.put(bytes_of(&db));
    }

    fn others_add(&self, title: &str) {
        self.others(|db| {
            let mut top = db.root_mut();
            top.add_entry().set_unprotected(fields::TITLE, title);
        });
    }

    fn there<T>(&self, read: impl FnOnce(&Database) -> T) -> T {
        read(&Database::parse(&self.onedrive.file.borrow(), key()).expect("it opens"))
    }
}

/// Everything somebody can do to a vault that says nothing about who did it:
/// folders renamed, moved and made, entries moved, deleted and with another date.
fn rearrange(db: &mut Database, round: usize, at: NaiveDateTime) {
    let at = Some(at);
    let name = |number: usize| format!("Folder {:02}", number % 10);
    let renamed = folder_called(db, &name(round));
    let mut renamed = db.group_mut(renamed).unwrap();
    renamed.name = format!("{}, renamed {round}", name(round));
    renamed.is_expanded = round.is_multiple_of(2);
    renamed.times.last_modification = at;
    let goes_to = folder_called(db, &name(round + 7));
    let moved = folder_called(db, &name(round + 3));
    let mut moved = db.group_mut(moved).unwrap();
    if moved.move_to(goes_to).is_ok() {
        moved.times.location_changed = at;
    }
    let mut top = db.root_mut();
    let mut made = top.add_group();
    made.name = format!("Made {round}");
    made.times.last_modification = at;
    made.times.location_changed = at;

    let dated = entry_called(db, "Entry 00");
    let mut dated = db.entry_mut(dated).unwrap();
    // Every program keeps the version it replaces, and the newest ten of them.
    let mut earlier = match &dated.history {
        Some(history) => history.get_entries().clone(),
        None => Vec::new(),
    };
    earlier.push((*dated).clone());
    earlier.drain(..earlier.len().saturating_sub(10));
    dated.history = Some(earlier.into());
    dated.times.expires = Some(round.is_multiple_of(2));
    dated.times.expiry = at;
    dated.times.last_modification = at;
    let moved = entry_called(db, "Entry 01");
    let mut moved = db.entry_mut(moved).unwrap();
    moved.move_to(goes_to).expect("it moves");
    moved.times.location_changed = at;
    if round % 3 == 2 {
        let deleted = entry_called(db, &format!("Entry {round:02}"));
        db.entry_mut(deleted).unwrap().remove();
        db.deleted_objects.insert(deleted.uuid(), at);
    } else {
        let mut top = db.root_mut();
        let mut entry = top.add_entry();
        entry.set_unprotected(fields::TITLE, format!("New {round}"));
        entry.times.last_modification = at;
    }
}

/// Nothing somebody else does to a vault makes a Mac send it that has changed
/// nothing. Not even once, to find out that it may not.
#[gpui::test]
fn who_changes_nothing_never_sends_anything(cx: &mut TestAppContext) {
    at_home!("who_changes_nothing_never_sends_anything");
    let all = All::new(14, cx);
    let start = keepass::db::Times::now() - TimeDelta::hours(12);
    for round in 0..14 {
        let at = start + TimeDelta::minutes(round as i64);
        all.others(|db| rearrange(db, round, at));
        if round == 4 {
            all.reader.lock(cx);
            all.reader.unlock(cx);
        }
        match round % 4 {
            3 => all.reader.sync_now(cx),
            _ => all.reader.interval(cx),
        }
        let done = all.onedrive.done();
        assert_eq!(done, [Done::Looked, Done::Fetched], "round {round}");
        assert!(all.reader.is_up_to_date(cx), "round {round}");
        let here = all.reader.database(cx, outline);
        assert_eq!(here, all.there(outline), "round {round}");
        // Nor does anybody hear of it in between.
        all.reader.interval(cx);
        assert_eq!(all.onedrive.done(), [Done::Looked], "round {round}");
        assert!(all.reader.is_up_to_date(cx), "round {round}");
    }
}

/// What was changed here stays here, and what others change comes in all the same.
/// The file is not sent again for as long as nobody causes it.
#[gpui::test]
fn own_changes_stay_and_those_of_others_come_in(cx: &mut TestAppContext) {
    at_home!("own_changes_stay_and_those_of_others_come_in");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);

    reader.add("Mine", cx);
    let done = onedrive.done();
    assert_eq!(done, [Done::Refused, Done::Fetched], "one upload, one look");
    assert!(reader.keeps_something(cx) && reader.page(cx).ahead);

    for round in 0..3 {
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "round {round}");
        assert!(reader.keeps_something(cx), "round {round}");
        let title = format!("Theirs {round}");
        all.others_add(&title);
        reader.interval(cx);
        let done = onedrive.done();
        assert_eq!(done, [Done::Looked, Done::Fetched], "round {round}");
        assert!(reader.has(&title, cx) && reader.has("Mine", cx));
        assert!(
            reader.keeps_something(cx) && reader.page(cx).ahead,
            "round {round}"
        );
    }

    // Once more after an unlock, and whenever somebody wants it.
    reader.lock(cx);
    reader.unlock(cx);
    assert_eq!(onedrive.done(), []);
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Refused, Done::Fetched]);
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked]);
    reader.sync_now(cx);
    assert_eq!(onedrive.done(), [Done::Refused, Done::Fetched]);
    reader.add("Mine too", cx);
    assert_eq!(onedrive.done(), [Done::Refused, Done::Fetched]);
    assert!(reader.has("Mine", cx) && reader.has("Theirs 2", cx));
    assert!(!all.there(|db| titles(db).contains("Mine")));
}

/// Once the account may write, the next upload that somebody causes takes along
/// everything that has gathered, and nothing somebody else has written goes.
#[gpui::test]
fn with_the_permission_everything_goes_up(cx: &mut TestAppContext) {
    at_home!("with_the_permission_everything_goes_up");
    for there_is_more in [false, true] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        reader.add("Mine", cx);
        all.others_add("Theirs");
        reader.interval(cx);
        reader.add("Mine too", cx);
        onedrive.done();

        onedrive.may_write.set(true);
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "nobody has asked for it");
        if there_is_more {
            all.others_add("Later");
        }
        reader.sync_now(cx);
        let done = onedrive.done();
        let expected = match there_is_more {
            // With the version that was merged last, it goes in at once.
            false => vec![Done::Uploaded],
            true => vec![Done::Overtaken, Done::Fetched, Done::Uploaded],
        };
        assert_eq!(done, expected);
        assert!(reader.is_up_to_date(cx));
        let there = all.there(titles);
        assert_eq!(there, reader.database(cx, titles));
        assert!(
            ["Mine", "Mine too", "Theirs"]
                .iter()
                .all(|title| there.contains(*title))
        );
        assert_eq!(there.contains("Later"), there_is_more);
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked]);
        end(reader);
    }
}

/// The settings of all Macs of one test lie in one folder.
fn end(mac: &Mac) {
    config::delete(&mac.vault).unwrap();
}

/// Somebody puts an older copy over the file. This Mac may be the last place that
/// has what was newer, so it stays, also for somebody who has changed nothing.
#[gpui::test]
fn an_older_copy_there_deletes_nothing_here(cx: &mut TestAppContext) {
    at_home!("an_older_copy_there_deletes_nothing_here");
    for may_write in [false, true] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        let old = onedrive.file.borrow().clone();
        all.others_add("Newer");
        reader.interval(cx);
        assert!(reader.has("Newer", cx) && reader.is_up_to_date(cx));
        onedrive.may_write.set(may_write);
        onedrive.done();

        onedrive.put(old);
        reader.interval(cx);
        assert!(reader.has("Newer", cx), "{may_write}");
        let done = onedrive.done();
        if may_write {
            assert_eq!(done, [Done::Looked, Done::Fetched, Done::Uploaded]);
        } else {
            let [Done::Looked, Done::Fetched, Done::Refused, Done::Fetched] = done[..] else {
                panic!("{done:?}");
            };
            assert!(reader.keeps_something(cx));
            // Also after somebody starts it again.
            for _ in 0..2 {
                reader.interval(cx);
                assert_eq!(onedrive.done(), [Done::Looked]);
                assert!(reader.keeps_something(cx));
            }
            reader.lock(cx);
            reader.unlock(cx);
            reader.interval(cx);
            assert_eq!(onedrive.done(), [Done::Refused, Done::Fetched]);
            assert!(reader.keeps_something(cx) && reader.has("Newer", cx));
            onedrive.may_write.set(true);
            reader.sync_now(cx);
        }
        assert!(all.there(|db| titles(db).contains("Newer")), "{may_write}");
        assert!(reader.is_up_to_date(cx), "{may_write}");
        end(reader);
    }
}

/// Again and again an older copy. What is here was sent, or has come from there,
/// and still it is not what lies there now.
#[gpui::test]
fn a_second_older_copy_is_not_the_same_either(cx: &mut TestAppContext) {
    at_home!("a_second_older_copy_is_not_the_same_either");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let old = onedrive.file.borrow().clone();
    // The reader is one that may write at first, and has sent it itself.
    onedrive.may_write.set(true);
    reader.add("Mine", cx);
    assert!(reader.is_up_to_date(cx));
    reader.sync_now(cx);
    onedrive.may_write.set(false);
    reader.add("Another", cx);
    assert!(reader.keeps_something(cx));
    all.others(|db| {
        let mut top = db.root_mut();
        top.add_entry().set_unprotected(fields::TITLE, "Theirs");
    });
    reader.interval(cx);
    for round in 0..2 {
        onedrive.put(old.clone());
        reader.interval(cx);
        assert!(reader.keeps_something(cx), "round {round}");
        let here = reader.database(cx, titles);
        for title in ["Mine", "Another", "Theirs"] {
            assert!(here.contains(title), "round {round}");
        }
    }
    // Somebody takes over all of it, and then there is an older one once more.
    onedrive.put(fs::read(&reader.vault).unwrap());
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
    onedrive.put(old);
    reader.interval(cx);
    assert!(reader.keeps_something(cx));
}

/// Opening a folder is no change anybody else has to get.
#[gpui::test]
fn an_open_folder_sends_nothing(cx: &mut TestAppContext) {
    at_home!("an_open_folder_sends_nothing");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    let is_open = |cx: &TestAppContext| {
        reader.database(cx, |db| {
            let folder = db.group(folder_called(db, "Folder 01")).unwrap();
            folder.is_expanded
        })
    };
    let before = is_open(cx);
    for _ in 0..3 {
        reader.toggle("Folder 01", cx);
    }
    assert_eq!(is_open(cx), !before);
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked]);
    assert!(reader.is_up_to_date(cx));
    // It is in the file, and stays when somebody else changes something.
    reader.lock(cx);
    reader.unlock(cx);
    assert_eq!(is_open(cx), !before);
    all.others_add("Theirs");
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
    assert!(reader.is_up_to_date(cx));
    assert_eq!(is_open(cx), !before);

    // Two at once, while the first one is still being saved.
    let folder = reader.database(cx, |db| folder_called(db, "Folder 00").to_string());
    reader.act(cx, |state, cx| {
        state.toggle_group_expanded(&folder, cx);
        state.toggle_group_expanded(&folder, cx);
        state.toggle_group_expanded(&folder, cx);
    });
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked]);

    // A real change goes out, with the folder or without.
    onedrive.go_offline(true);
    reader.add("Mine", cx);
    reader.toggle("Folder 01", cx);
    assert!(reader.page(cx).ahead);
    onedrive.go_offline(false);
    reader.interval(cx);
    assert!(all.there(|db| titles(db).contains("Mine")));
    assert!(reader.is_up_to_date(cx));
}

/// A file from a version that did not note what it had sent, or that sent the open
/// folders. It holds nothing of its own, and after one refusal nobody says so.
#[gpui::test]
fn a_file_with_the_same_in_it_is_up_to_date(cx: &mut TestAppContext) {
    at_home!("a_file_with_the_same_in_it_is_up_to_date");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let mut settings = config::load(&reader.vault).unwrap().unwrap();
    settings.uploaded_local_revision = Some("something else".into());
    config::save(&settings).unwrap();
    reader.lock(cx);
    reader.unlock(cx);
    let before = fs::read(&reader.vault).unwrap();
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Refused, Done::Fetched]);
    assert!(reader.is_up_to_date(cx));
    assert!(
        fs::read(&reader.vault).unwrap() == before,
        "it is not saved again"
    );
    for _ in 0..2 {
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked]);
        assert!(reader.is_up_to_date(cx));
    }
    // It also knows that next time.
    reader.lock(cx);
    reader.unlock(cx);
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked]);
}

/// A look in the background that is refused shows the same as one that somebody
/// asked for, and goes away with the next one that works.
#[gpui::test]
fn a_look_that_is_refused_is_shown_until_one_works(cx: &mut TestAppContext) {
    at_home!("a_look_that_is_refused_is_shown_until_one_works");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let no_access = SyncStage::Failed(SyncFailure::NoAccess);
    onedrive.may_read.set(false);
    for _ in 0..2 {
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::ShutOut]);
        assert_eq!(reader.page(cx).stage, no_access);
    }
    reader.sync_now(cx);
    assert_eq!(onedrive.done(), [Done::ShutOut]);
    assert_eq!(reader.page(cx).stage, no_access);
    onedrive.may_read.set(true);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
    onedrive.done();

    // With something of its own it tries once more when the look works again: the
    // new permission can be the one it needs.
    onedrive.may_read.set(false);
    reader.add("Mine", cx);
    assert_eq!(onedrive.done(), [Done::Refused, Done::ShutOut]);
    assert_eq!(reader.page(cx).stage, no_access);
    reader.interval(cx);
    assert_eq!(
        onedrive.done(),
        [Done::ShutOut],
        "it does not send it for that"
    );
    onedrive.may_read.set(true);
    reader.interval(cx);
    let done = onedrive.done();
    assert_eq!(done, [Done::Looked, Done::Refused, Done::Fetched]);
    assert!(reader.keeps_something(cx));
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked]);

    // The access can end between the upload that came too late and the download.
    // Nor does that send the file at every interval.
    onedrive.may_write.set(true);
    reader.sync_now(cx);
    assert!(reader.is_up_to_date(cx));
    all.others_add("Theirs");
    onedrive.is_about_to_shut.set(true);
    onedrive.done();
    reader.add("Mine too", cx);
    assert_eq!(onedrive.done(), [Done::Overtaken, Done::ShutOut]);
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::ShutOut]);
    assert_eq!(reader.page(cx).stage, no_access);
    onedrive.may_read.set(true);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx) && reader.has("Theirs", cx));
    assert!(all.there(titles).contains("Mine too"));

    // A look that works, and a file nobody can read: that is another reason.
    let whole = onedrive.file.borrow().clone();
    onedrive.may_read.set(false);
    reader.interval(cx);
    assert_eq!(reader.page(cx).stage, no_access);
    onedrive.may_read.set(true);
    onedrive.put(b"no vault".to_vec());
    reader.interval(cx);
    let another = SyncStage::Failed(SyncFailure::Other);
    assert_eq!(reader.page(cx).stage, another);
    onedrive.put(whole);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
}

/// OneDrive says for a moment that a file is not there while somebody replaces it.
/// So nobody hears of that before it says so twice.
#[gpui::test]
fn a_file_that_is_gone_is_missed_at_the_second_look(cx: &mut TestAppContext) {
    at_home!("a_file_that_is_gone_is_missed_at_the_second_look");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let gone = SyncStage::Failed(SyncFailure::FileGone);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
    // Once is not enough, however often it happens.
    for _ in 0..3 {
        onedrive.is_there.set(false);
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx));
        onedrive.is_there.set(true);
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx));
    }
    onedrive.is_there.set(false);
    reader.interval(cx);
    reader.lock(cx);
    reader.unlock(cx);
    reader.interval(cx);
    assert_eq!(
        reader.page(cx).stage,
        SyncStage::Ready,
        "the first look after it"
    );
    for _ in 0..2 {
        reader.interval(cx);
        assert_eq!(reader.page(cx).stage, gone);
    }
    onedrive.is_there.set(true);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
}

/// Two versions of an entry, and somebody has to choose. Until then others are
/// still heard, and the answer stays on this Mac.
#[gpui::test]
fn a_question_waits_and_its_answer_stays_here(cx: &mut TestAppContext) {
    at_home!("a_question_waits_and_its_answer_stays_here");
    for asks_who_first in [true, false] {
        let all = All::new(3, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.asks_who_first.set(asks_who_first);
        reader.edit("Entry 01", "mine", cx);
        let at = reader.database(cx, |db| {
            let entry = db.entry(entry_called(db, "Entry 01")).unwrap();
            entry.times.last_modification
        });
        let theirs = |db: &mut Database| {
            let mut entry = db.entry_mut(entry_called(db, "Entry 01")).unwrap();
            entry.set_unprotected(fields::USERNAME, "theirs");
            entry.times.last_modification = at;
        };
        all.others(theirs);
        onedrive.done();
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
        assert_eq!(reader.page(cx).stage, SyncStage::Conflict);
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(onedrive.done(), [Done::Looked]);
            assert_eq!(reader.page(cx).stage, SyncStage::Conflict);
        }
        // Something else there does not answer it, and is not lost.
        all.others_add("Theirs");
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
        assert_eq!(reader.page(cx).stage, SyncStage::Conflict);

        reader.sync_now(cx);
        let done = onedrive.done();
        let sent = match asks_who_first {
            true => Done::Refused,
            false => Done::Overtaken,
        };
        assert_eq!(done, [sent, Done::Fetched]);
        let overlay =
            |cx: &TestAppContext| (reader.state).read_with(cx, |state, _| state.overlay().clone());
        assert_eq!(overlay(cx), Overlay::Conflict);
        reader.act(cx, AppState::apply_conflict_resolution);
        // The reader who was told first that it may not write is not refused twice.
        let done = onedrive.done();
        match asks_who_first {
            true => assert_eq!(done, []),
            false => assert_eq!(done, [Done::Refused, Done::Fetched]),
        }
        assert_eq!(overlay(cx), Overlay::None);
        assert!(reader.keeps_something(cx));
        assert_eq!(reader.username("Entry 01", cx), "mine");
        assert!(reader.has("Theirs", cx));
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "it is not asked again");
        assert!(reader.keeps_something(cx));
        end(reader);
    }
}

/// The access ends for a while, or the file is not there, and a question waits. It
/// comes back with the file.
#[gpui::test]
fn a_question_is_still_there_after_the_file_was_not(cx: &mut TestAppContext) {
    at_home!("a_question_is_still_there_after_the_file_was_not");
    for is_gone in [false, true] {
        let all = All::new(3, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        reader.edit("Entry 01", "mine", cx);
        let at = reader.database(cx, |db| {
            let entry = db.entry(entry_called(db, "Entry 01")).unwrap();
            entry.times.last_modification
        });
        all.others(|db| {
            let mut entry = db.entry_mut(entry_called(db, "Entry 01")).unwrap();
            entry.set_unprotected(fields::USERNAME, "theirs");
            entry.times.last_modification = at;
        });
        reader.interval(cx);
        assert_eq!(reader.page(cx).stage, SyncStage::Conflict);
        let (is_shut, why) = match is_gone {
            true => (&onedrive.is_there, SyncFailure::FileGone),
            false => (&onedrive.may_read, SyncFailure::NoAccess),
        };
        is_shut.set(false);
        for _ in 0..2 {
            reader.interval(cx);
        }
        assert_eq!(reader.page(cx).stage, SyncStage::Failed(why));
        is_shut.set(true);
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(reader.page(cx).stage, SyncStage::Conflict, "{is_gone}");
        }
        reader.state.read_with(cx, |state, _| {
            let SyncStatus::Failed(says) = state.sync_status() else {
                panic!("a question that waits");
            };
            assert!(says.starts_with("Remote conflict"), "{is_gone}");
        });
        end(reader);
    }
}

/// The file there is damaged. That is another reason than the permission, and it
/// ends with the file.
#[gpui::test]
fn a_damaged_file_is_not_a_missing_permission(cx: &mut TestAppContext) {
    at_home!("a_damaged_file_is_not_a_missing_permission");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    reader.add("Mine", cx);
    assert!(reader.keeps_something(cx));
    let says = |cx: &TestAppContext| {
        reader.state.read_with(cx, |state, _| {
            let SyncStatus::Failed(says) = state.sync_status() else {
                panic!("it cannot send it");
            };
            says.clone()
        })
    };
    let whole = onedrive.file.borrow().clone();
    onedrive.put(b"no vault".to_vec());
    for _ in 0..2 {
        reader.interval(cx);
        let another = SyncStage::Failed(SyncFailure::Other);
        assert_eq!(reader.page(cx).stage, another);
        assert!(says(cx).starts_with("Cannot read the remote vault"));
    }
    onedrive.put(whole);
    reader.interval(cx);
    assert!(reader.keeps_something(cx));
    assert_eq!(says(cx), crate::tr!("vault_settings.sync.only_here"));
}

/// Another vault is being connected, and somebody takes minutes for it. The others
/// go on.
#[gpui::test]
fn a_vault_syncs_while_another_is_being_connected(cx: &mut TestAppContext) {
    at_home!("a_vault_syncs_while_another_is_being_connected");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    reader.act(cx, |state, cx| state.open_overlay(Overlay::Connect, cx));
    all.others_add("Theirs");
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
    assert!(reader.has("Theirs", cx) && reader.is_up_to_date(cx));
    let overlay = (reader.state).read_with(cx, |state, _| state.overlay().clone());
    assert_eq!(overlay, Overlay::Connect, "it stays where it is");
}

/// An entry somebody has just made or changed is on its way to the cloud and back
/// the same. In 0.9.6 a field with nothing in it was a second version of it, and
/// the next change of somebody else asked which one is right.
#[gpui::test]
fn an_own_entry_is_no_question(cx: &mut TestAppContext) {
    at_home!("an_own_entry_is_no_question");
    let whole = |otp: &str| EntryDraft {
        title: "Mine".into(),
        username: "name".into(),
        password: "word".to_owned().into(),
        url: "https://nordhafen.example".into(),
        notes: "a note".into(),
        otp: otp.to_owned().into(),
        ..EntryDraft::default()
    };
    let bare = EntryDraft {
        title: "Mine".into(),
        password: "word".to_owned().into(),
        ..EntryDraft::default()
    };
    let otp = "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP";
    let created = |draft| ("Mine", Some(draft), Some("word"));
    let cases = [
        created(bare),
        created(whole("")),
        created(whole(otp)),
        // Another password for one that has no one-time key.
        ("Entry 01", None, Some("another")),
        // Nothing at all.
        ("Entry 00", None, None),
    ];
    for (case, (title, draft, password)) in cases.into_iter().enumerate() {
        for by_hand in [false, true] {
            let all = All::new(2, cx);
            let (mac, onedrive) = (&all.reader, &all.onedrive);
            onedrive.may_write.set(true);
            match draft.clone() {
                Some(draft) => mac.create(draft, cx),
                None if title == "Entry 01" => {
                    let another = |mine: &mut EntryDraft| {
                        mine.password = "another".to_owned().into();
                    };
                    mac.change(title, another, cx);
                }
                None => mac.interval(cx),
            }
            assert!(mac.is_up_to_date(cx), "{case}");
            // What the app has sent, and one entry more.
            let mine = all.there(|db| fields_of(db, title));
            if let Some(password) = password {
                let mut all = mine.iter();
                assert!(all.any(|(_, text)| text == password), "{case}");
            }
            all.others_add("Theirs");
            onedrive.done();
            match by_hand {
                true => mac.sync_now(cx),
                false => mac.interval(cx),
            }
            let done = onedrive.done();
            assert_eq!(done, [Done::Looked, Done::Fetched], "{case}, {by_hand}");
            assert!(mac.is_up_to_date(cx), "{case}, {by_hand}");
            let overlay = (mac.state).read_with(cx, |state, _| state.overlay().clone());
            assert_eq!(overlay, Overlay::None, "{case}, {by_hand}");
            assert!(mac.has("Theirs", cx), "{case}, {by_hand}");
            let here = mac.database(cx, |db| fields_of(db, title));
            assert!(here == mine, "{case}, {by_hand}: it is not whole");
            end(mac);
        }
    }
}

/// What an entry has in its fields, if there is anything.
/// The same next to another program that writes the file on this Mac.
#[gpui::test]
fn an_own_entry_is_no_question_after_another_program(cx: &mut TestAppContext) {
    at_home!("an_own_entry_is_no_question_after_another_program");
    let all = All::new(2, cx);
    let reader = &all.reader;
    all.onedrive.may_write.set(true);
    reader.add("Mine", cx);
    reader.edit("Entry 00", "mine", cx);
    let merged =
        |cx: &mut TestAppContext| (reader.state).update(cx, |it, _| it.take_merged_files());
    for (round, brings_something) in [true, false].into_iter().enumerate() {
        let mut db = Database::parse(&fs::read(&reader.vault).unwrap(), key()).unwrap();
        if brings_something {
            let mut top = db.root_mut();
            top.add_entry().set_unprotected(fields::TITLE, "Theirs");
        }
        fs::write(&reader.vault, bytes_of(&db)).unwrap();
        reader.add(&format!("Mine {round}"), cx);
        let saved = reader
            .state
            .read_with(cx, |state, _| state.save_status().clone());
        assert_eq!(saved, SaveStatus::Saved, "round {round}");
        assert_eq!(merged(cx).len(), usize::from(brings_something));
        let file = Database::parse(&fs::read(&reader.vault).unwrap(), key()).unwrap();
        let in_the_file = titles(&file);
        for title in ["Mine", "Theirs", &format!("Mine {round}")] {
            assert!(in_the_file.contains(title), "round {round}");
        }
        assert!(reader.is_up_to_date(cx), "round {round}");
    }
}

fn fields_of(db: &Database, title: &str) -> BTreeSet<(String, String)> {
    let entry = db.entry(entry_called(db, title)).unwrap();
    let all = entry.fields.iter();
    all.map(|(name, value)| (name.clone(), value.get().clone()))
        .filter(|(_, text)| !text.is_empty())
        .collect()
}
