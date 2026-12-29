//! A first copy against folders, a server and a keychain of the test.

use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;

use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::share_state_for_test;
use crate::app::state::{About, Overlay, VaultStatus};
use crate::sync::config::{self, AccountId, SyncConfig, SyncProvider};
use crate::sync::http::fake::{self, Asked, Serving};
use crate::sync::icloud::fake_drive;
use crate::sync::tokens::fake as keychain;
use crate::ui::windows::panel::tests::run_in_own_home;

/// A OneDrive with an empty folder FerrisPass.
pub(crate) struct Microsoft {
    /// The one account it knows. All settings of a test process lie in one
    /// folder, so each test has its own.
    me: String,
    /// Somebody was in the browser.
    pub(crate) has_signed_in: Cell<bool>,
    /// The names that are taken there.
    files: RefCell<Vec<String>>,
    /// The account was invited to the organization.
    is_guest: Cell<bool>,
    /// It refuses the sign-in from the keychain.
    pub(crate) has_run_out: Cell<bool>,
    /// It will do so as soon as it has the vault, and no token lasts until then.
    pub(crate) runs_out_with_the_file: Cell<bool>,
    /// The answer to the vault itself.
    receives: Cell<u16>,
    has_received: Cell<bool>,
    /// The vault it has, as far as text says that.
    holds: RefCell<String>,
    pub(crate) codes: Cell<usize>,
}

const SESSION: &str = "https://upload.example/session";

impl Microsoft {
    fn answer(&self, asked: &Asked) -> (u16, String) {
        let file = r#"{"id": "file", "eTag": "v1", "name": "Haus.kdbx", "webUrl": "https://web/"}"#;
        if asked.method == "PUT" {
            self.has_received.set(true);
            let runs_out = self.runs_out_with_the_file.take();
            self.has_run_out.set(runs_out || self.has_run_out.get());
            if self.receives.get() < 300 {
                self.holds.replace(asked.body.clone());
            }
        }
        match (asked.url == SESSION, asked.method.as_str()) {
            (_, "PUT") => return (self.receives.get(), file.into()),
            (true, _) => return (204, String::new()),
            _ => {}
        }
        let address = asked.url.split('?').next().unwrap();
        let name = address.rsplit(":/").next().unwrap().trim_end_matches(':');
        let is_taken = self.files.borrow().contains(&name.replace("%20", " "));
        match (address.rsplit('/').next().unwrap(), address) {
            ("devicecode", _) => {
                self.codes.set(self.codes.get() + 1);
                let code = r#"{"user_code": "KTRW4HPQ", "device_code": "d", "interval": 5,
                    "expires_in": 900, "verification_uri": "https://microsoft.com/devicelogin"}"#;
                (200, code.into())
            }
            ("token", _) => {
                let is_refresh = asked.body.contains("grant_type=refresh_token");
                if is_refresh && self.has_run_out.get() {
                    return (400, r#"{"error": "invalid_grant"}"#.into());
                }
                if !is_refresh && !self.has_signed_in.get() {
                    return (400, r#"{"error": "authorization_pending"}"#.into());
                }
                let lasts = if self.runs_out_with_the_file.get() {
                    0
                } else {
                    3600
                };
                let token = format!(
                    r#"{{"access_token": "a", "refresh_token": "new", "expires_in": {lasts}}}"#
                );
                (200, token)
            }
            ("me", _) => {
                let me = &self.me;
                let guest = if self.is_guest.get() { "#EXT#" } else { "" };
                let me = format!(
                    r#"{{"id": "{me}", "mail": "{me}@nordhafen.example",
                    "userPrincipalName": "{me}{guest}@nordhafen.example"}}"#
                );
                (200, me)
            }
            ("drive", _) => (200, r#"{"id": "drive"}"#.into()),
            ("FerrisPass", _) => (200, r#"{"id": "folder", "folder": {}}"#.into()),
            ("createUploadSession", _) => (200, format!(r#"{{"uploadUrl": "{SESSION}"}}"#)),
            (_, address) if address.contains("/items/folder:/") && !is_taken => (404, "{}".into()),
            // Behind a link.
            ("driveItem", _) => {
                let file = r#"{"id": "file", "name": "Haus.kdbx", "file": {}, "webUrl": "https://web/",
                    "parentReference": {"driveId": "drive"}}"#;
                (200, file.into())
            }
            _ => (200, file.into()),
        }
    }
}

pub(crate) struct Bench {
    pub(crate) microsoft: Rc<Microsoft>,
    keychain: Rc<keychain::Keychain>,
    folder: tempfile::TempDir,
    pub(crate) state: Entity<AppState>,
    service: Option<Entity<CopyService>>,
    _server: Serving,
}

/// "Haus" is open and syncs with nothing. The folder "drive" is iCloud Drive.
fn bench(test: &str, cx: &mut TestAppContext) -> Bench {
    let mut app = without_a_window(test, cx);
    app.open(cx);
    app
}

/// The same before anybody asks for a copy.
pub(crate) fn without_a_window(test: &str, cx: &mut TestAppContext) -> Bench {
    let microsoft = Rc::new(Microsoft {
        me: format!("first-copy-{test}"),
        has_signed_in: Cell::new(false),
        files: RefCell::default(),
        is_guest: Cell::new(false),
        has_run_out: Cell::new(false),
        runs_out_with_the_file: Cell::new(false),
        receives: Cell::new(201),
        has_received: Cell::new(false),
        holds: RefCell::default(),
        codes: Cell::new(0),
    });
    let here = microsoft.clone();
    let app = Bench {
        microsoft,
        keychain: keychain::empty(),
        folder: tempfile::tempdir().unwrap(),
        state: cx.new(|_| AppState::default()),
        service: None,
        _server: fake::serve(move |asked| here.answer(asked)),
    };
    fs::create_dir(app.folder.path().join("drive")).unwrap();
    fake_drive::add(&app.folder.path().join("drive"));
    cx.update(|cx| {
        share_state_for_test(cx, app.state.clone());
        lock::install(&app.state, cx);
    });
    AppState::make_file_for_test(&app.vault());
    app.unlock(cx);
    app
}

impl Bench {
    pub(crate) fn vault(&self) -> PathBuf {
        self.folder.path().join("Haus.kdbx")
    }

    fn in_drive(&self, name: &str) -> PathBuf {
        self.folder.path().join("drive/FerrisPass").join(name)
    }

    pub(crate) fn unlock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.open_file_for_test(&self.vault());
            state.retry_sync_restore(cx);
        });
        cx.run_until_parked();
    }

    /// The window for it opens.
    fn open(&mut self, cx: &mut TestAppContext) {
        let (state, vault) = (self.state.clone(), self.vault());
        self.service = Some(cx.new(|cx| CopyService::new(state, vault, cx)));
    }

    fn service(&self) -> &Entity<CopyService> {
        self.service.as_ref().expect("the window is open")
    }

    fn act(&self, what: fn(&mut FirstCopy) -> Option<Ask>, cx: &mut TestAppContext) {
        self.begin(what, cx);
        cx.run_until_parked();
    }

    fn begin(&self, what: fn(&mut FirstCopy) -> Option<Ask>, cx: &mut TestAppContext) {
        self.service()
            .update(cx, |service, cx| service.act(cx, what));
    }

    fn to_icloud(&self, cx: &mut TestAppContext) {
        let folder = self.folder.path().join("drive/FerrisPass");
        self.service().update(cx, |service, cx| {
            service.act(cx, |copy| {
                copy.icloud(Some(folder));
                None
            });
        });
    }

    /// Presses "Create the copy" and stops as soon as the file is there. Nobody
    /// has heard of it yet.
    fn create_until_it_is_there(&self, cx: &mut TestAppContext) {
        self.begin(FirstCopy::create, cx);
        let is_there = || self.settings().is_some();
        while !is_there() {
            assert!(cx.executor().tick(), "it is never made");
        }
        assert_eq!(self.page(cx), Page::Making);
        assert!(self.in_drive("Haus.kdbx").exists());
    }

    /// Signs in at Microsoft with a code.
    fn to_onedrive(&self, cx: &mut TestAppContext) {
        self.act(FirstCopy::one_drive, cx);
        assert_eq!(self.page(cx), Page::SignIn);
        self.sign_in(cx);
    }

    fn sign_in(&self, cx: &mut TestAppContext) {
        self.act(FirstCopy::sign_in, cx);
        assert_eq!(self.page(cx), Page::Code);
        self.microsoft.has_signed_in.set(true);
        self.act(
            |copy| {
                assert!(copy.to_the_browser().is_some());
                None
            },
            cx,
        );
        wait(cx);
        assert_eq!(self.page(cx), Page::Plan);
    }

    fn page(&self, cx: &mut TestAppContext) -> Page {
        self.service()
            .read_with(cx, |service, _| service.copy().page())
    }

    pub(crate) fn settings(&self) -> Option<SyncConfig> {
        config::load(&self.vault()).unwrap()
    }

    fn file_there(&self, cx: &mut TestAppContext) -> Option<FileAt> {
        self.service()
            .read_with(cx, |service, _| service.file_there())
    }

    fn syncs(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            state.first_sync_of(&self.vault()) == FirstSync::Worked
        })
    }

    fn is_tied(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            state.first_sync_of(&self.vault()) != FirstSync::Ended
        })
    }

    fn notice(&self, cx: &mut TestAppContext) -> String {
        self.state
            .update(cx, |state, _| state.take_pending_notice())
            .unwrap_or_default()
    }

    /// A copy at `name` that nobody asked for in this window.
    fn copies_for_somebody_else(
        &self,
        state: &mut AppState,
        name: &str,
        cx: &mut Context<AppState>,
    ) {
        assert!(state.copy_to_icloud_for_test(&self.vault(), self.in_drive(name), cx));
    }

    /// Somebody changes the vault, and it is saved at some time after this.
    fn edit(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let VaultStatus::Open { document, .. } = state.vault_status() else {
                panic!("it is not open");
            };
            let root = document.database().root().id().to_string();
            state.add_folder(&root, "New", cx).expect("a folder");
        });
    }

    fn cancel(&self, cx: &mut TestAppContext) {
        self.service().update(cx, |service, cx| service.cancel(cx));
    }

    fn disconnect(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            (state.disconnect_sync_for(&self.vault(), cx)).expect("nothing else goes on");
        });
    }

    /// Whether the cloud has the vault as it is on this Mac.
    fn is_in_step(&self) -> bool {
        let here = fs::read(self.vault()).unwrap();
        match self.settings().expect("it is tied").provider {
            SyncProvider::ICloudDrive => fs::read(self.in_drive("Haus.kdbx")).unwrap() == here,
            SyncProvider::SharePoint => {
                *self.microsoft.holds.borrow() == String::from_utf8_lossy(&here)
            }
        }
    }

    /// Either the page of the first sync has no "Cancel", or there is a copy to
    /// take back.
    fn can_cancel_what_it_offers(&self, cx: &mut TestAppContext) -> bool {
        let is_offered = self.page(cx) == Page::Syncing
            && (self.service()).read_with(cx, |service, _| service.copy().can_cancel());
        !is_offered || (self.state).read_with(cx, |state, _| state.has_a_copy_for_test())
    }

    /// Another Mac adds the folder `name` to the copy at `file`.
    fn another_mac_adds(&self, name: &str, file: &Path) {
        let key = || ::keepass::DatabaseKey::new().with_password("pw");
        let mut copy = fs::File::open(file).unwrap();
        let mut copy = ::keepass::Database::open(&mut copy, key()).unwrap();
        copy.root_mut().add_group().name = name.into();
        let mut bytes = Vec::new();
        copy.save(&mut bytes, key()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    fn lock(&self, cx: &mut TestAppContext) {
        cx.update(|cx| lock_all(LockReason::Session, cx));
    }

    /// The settings of all tests lie in one folder.
    pub(crate) fn end(self) {
        let _ = config::delete(&self.vault());
    }
}

/// The folders at the top of the vault at `file`.
fn folders_in(file: &Path) -> Vec<String> {
    let vault = crate::keepass::KeePassRepository::open_with_password(file, "pw");
    let vault = vault.expect("it opens");
    let folders = vault.database().root();
    folders.groups().map(|folder| folder.name.clone()).collect()
}

fn wait(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
}

#[gpui::test]
fn a_copy_in_icloud_drive_is_there_and_syncs(cx: &mut TestAppContext) {
    let app = bench("icloud", cx);
    app.to_icloud(cx);
    assert_eq!(app.page(cx), Page::Plan);
    assert!(
        !app.in_drive("").exists(),
        "nothing is made before the press"
    );
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Done);
    let there = fs::read(app.in_drive("Haus.kdbx")).unwrap();
    assert!(there == fs::read(app.vault()).unwrap());
    assert_eq!(app.settings().unwrap().provider, SyncProvider::ICloudDrive);
    assert!(app.syncs(cx));
    // Closing the window is no "Cancel" any more.
    app.service().update(cx, |service, cx| service.cancel(cx));
    cx.run_until_parked();
    assert!(app.in_drive("Haus.kdbx").exists() && app.syncs(cx));
    app.end();
}

/// A name whose file is only gone for now is taken as well: macOS would take the
/// new vault for the other one.
#[gpui::test]
fn a_file_with_the_name_stays_and_a_second_copy_gets_the_next_one(cx: &mut TestAppContext) {
    let app = bench("taken", cx);
    fs::create_dir(app.in_drive("")).unwrap();
    fs::write(app.in_drive("Haus 2.kdbx"), "of somebody").unwrap();
    let gone = SyncConfig::new_icloud(
        app.folder.path().join("another.kdbx"),
        app.in_drive("Haus.kdbx"),
        "a bookmark".into(),
        "a revision".into(),
    );
    config::save(&gone).unwrap();
    app.to_icloud(cx);
    assert!(app.file_there(cx).is_none());
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Taken);
    app.service().read_with(cx, |service, _| {
        assert_eq!(service.copy().second(), Some("Haus 3.kdbx"));
    });
    let there = app.file_there(cx);
    assert!(matches!(there, Some(FileAt::ICloudDrive(file)) if file == app.in_drive("Haus.kdbx")));
    assert_eq!(app.settings(), None);
    app.act(
        |copy| {
            copy.take_second();
            copy.create()
        },
        cx,
    );
    assert_eq!(app.page(cx), Page::Done);
    assert!(app.in_drive("Haus 3.kdbx").exists());
    assert!(!app.in_drive("Haus.kdbx").exists());
    let theirs = fs::read(app.in_drive("Haus 2.kdbx")).unwrap();
    assert_eq!(theirs, b"of somebody");
    config::delete(&gone.local_path).unwrap();
    app.end();
}

/// Whenever somebody cancels, there is no copy and no sync afterwards, and no
/// folder that was made for it.
#[gpui::test]
fn whoever_cancels_has_everything_as_it_was(cx: &mut TestAppContext) {
    for at in ["before it is made", "once it is there", "at the first sync"] {
        let app = bench("cancelled", cx);
        let before = fs::read(app.vault()).unwrap();
        app.to_icloud(cx);
        match at {
            "before it is made" => app.begin(FirstCopy::create, cx),
            _ => app.create_until_it_is_there(cx),
        }
        while at == "at the first sync" && app.page(cx) != Page::Syncing {
            assert!(cx.executor().tick(), "it is never tied");
        }
        app.service().update(cx, |service, cx| service.cancel(cx));
        cx.run_until_parked();
        assert_eq!(app.settings(), None, "{at}");
        assert!(!app.in_drive("").exists(), "{at}");
        assert!(fs::read(app.vault()).unwrap() == before, "{at}");
        assert!(!app.syncs(cx), "{at}");
        assert_eq!(app.notice(cx), "", "{at}");
        // It can begin again.
        app.to_icloud(cx);
        app.act(FirstCopy::create, cx);
        assert_eq!(app.page(cx), Page::Done, "{at}");
        app.end();
    }
}

/// Only the folder that was made for this very copy goes, and only while nothing
/// else is in it.
#[gpui::test]
fn a_folder_that_somebody_has_stays(cx: &mut TestAppContext) {
    for (was_there, then) in [(true, None), (false, Some("Notes.txt"))] {
        let app = bench("folder", cx);
        if was_there {
            fs::create_dir(app.in_drive("")).unwrap();
        }
        app.to_icloud(cx);
        app.create_until_it_is_there(cx);
        if let Some(theirs) = then {
            fs::write(app.in_drive(theirs), "theirs").unwrap();
        }
        app.cancel(cx);
        cx.run_until_parked();
        assert_eq!(app.settings(), None, "{then:?}");
        let left = fs::read_dir(app.in_drive("")).expect("the folder");
        assert_eq!(left.count(), usize::from(then.is_some()), "{then:?}");
        app.end();
    }
    // A second copy did not make the folder of the first one, which was kept.
    let mut app = bench("folder", cx);
    app.to_icloud(cx);
    app.create_until_it_is_there(cx);
    cx.run_until_parked();
    app.disconnect(cx);
    cx.run_until_parked();
    fs::remove_file(app.in_drive("Haus.kdbx")).unwrap();
    app.open(cx);
    app.to_icloud(cx);
    app.create_until_it_is_there(cx);
    app.cancel(cx);
    cx.run_until_parked();
    assert!(!app.in_drive("Haus.kdbx").exists());
    assert!(app.in_drive("").exists());
    app.end();
}

/// Somebody else has it by then. So it stays, and so does the sync.
#[gpui::test]
fn a_copy_that_is_in_use_stays_and_a_notice_says_so(cx: &mut TestAppContext) {
    let app = bench("in-use", cx);
    app.to_icloud(cx);
    app.create_until_it_is_there(cx);
    let there = app.in_drive("Haus.kdbx");
    AppState::make_file_for_test(&there);
    let theirs = fs::read(&there).unwrap();
    app.service().update(cx, |service, cx| service.cancel(cx));
    cx.run_until_parked();
    assert!(there.exists());
    assert!(!theirs.is_empty());
    assert!(app.settings().is_some());
    assert!(app.notice(cx).contains("stays connected"));
    assert!(app.is_tied(cx));
    app.end();
}

/// Another Mac has changed the copy before the first sync. By then it is their
/// file too, so it stays at every moment in which somebody can cancel, also when
/// their change is in this vault already.
#[gpui::test(iterations = 4)]
fn a_copy_with_a_change_of_another_mac_stays(cx: &mut TestAppContext) {
    for steps in 0.. {
        let app = bench("another-mac", cx);
        app.to_icloud(cx);
        app.create_until_it_is_there(cx);
        let there = app.in_drive("Haus.kdbx");
        app.another_mac_adds("Theirs", &there);
        let runs = (0..steps).all(|_| cx.executor().tick());
        let page = app.page(cx);
        let (number, offers) = app.service().read_with(cx, |service, _| {
            (service.number, service.copy().can_cancel())
        });
        let is_in_use = app.state.read_with(cx, |state, _| {
            number.is_some_and(|number| state.is_in_use(number))
        });
        assert!(!is_in_use || !offers, "{steps}: {page:?}");
        app.cancel(cx);
        cx.run_until_parked();
        assert!(there.exists(), "{steps}: {page:?}");
        assert!(app.settings().is_some(), "{steps}: {page:?}");
        for file in [&there, &app.vault()] {
            assert_eq!(folders_in(file), ["Theirs"], "{steps}: {page:?}");
        }
        app.end();
        if page == Page::Done {
            assert!(steps > 3, "it has several steps");
            return;
        }
        assert!(runs, "it is never done");
    }
}

/// The first copy was never synced, and the vault is locked and unlocked. While
/// it looks for its sync, somebody asks for a second one and then disconnects it.
#[gpui::test]
fn a_disconnect_also_ends_a_copy_behind_an_older_one(cx: &mut TestAppContext) {
    let app = bench("behind-an-older-one", cx);
    app.to_icloud(cx);
    app.create_until_it_is_there(cx);
    while app.page(cx) == Page::Making {
        assert!(cx.executor().tick(), "nobody hears of it");
    }
    app.lock(cx);
    app.state.update(cx, |state, cx| {
        let vault = app.vault();
        state.open_file_for_test(&vault);
        state.retry_sync_restore(cx);
        app.copies_for_somebody_else(state, "Another.kdbx", cx);
    });
    app.disconnect(cx);
    cx.run_until_parked();
    assert!(app.settings().is_none());
    assert!(!app.is_tied(cx));
    app.end();
}

/// Another Mac has the new file before FerrisPass has looked at it, so it stays.
/// The window is closed by then, and the notice says where it is.
#[gpui::test]
fn a_notice_says_where_a_copy_is_that_stays(cx: &mut TestAppContext) {
    let app = bench("says-where", cx);
    app.to_icloud(cx);
    fake_drive::once_it_is_written(|path| fs::write(path, "from another Mac").unwrap());
    app.begin(FirstCopy::create, cx);
    let there = app.in_drive("Haus.kdbx");
    while !there.exists() {
        assert!(cx.executor().tick(), "it is never made");
    }
    app.cancel(cx);
    cx.run_until_parked();
    let about = app.state.read_with(cx, |state, _| {
        state.notice().map(|(notice, _)| notice.about.clone())
    });
    assert_eq!(about, Some(About::File(there)), "the button shows it");
    let says = app.notice(cx);
    assert!(says.contains("in the folder “FerrisPass”"), "{says}");
    assert!(app.settings().is_none());
    app.end();
}

/// Nothing came of a copy, and in the same moment somebody closes the window and
/// asks for the next one. Nobody says then that the vault has none.
#[gpui::test]
fn a_late_end_says_nothing_about_the_next_copy(cx: &mut TestAppContext) {
    let app = bench("late-end", cx);
    let folder = app.in_drive("");
    fs::create_dir(&folder).unwrap();
    let can_be_used = |can: bool| {
        let mode = if can { 0o700 } else { 0 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(&folder, mode).unwrap();
    };
    app.to_icloud(cx);
    can_be_used(false);
    app.begin(FirstCopy::create, cx);
    let is_over = |cx: &TestAppContext| {
        app.state
            .read_with(cx, |state, _| !state.has_a_copy_for_test())
    };
    while !is_over(cx) {
        assert!(cx.executor().tick(), "it never ends");
    }
    assert_eq!(app.page(cx), Page::Making);
    app.cancel(cx);
    can_be_used(true);
    app.state.update(cx, |state, cx| {
        app.copies_for_somebody_else(state, "Haus.kdbx", cx);
    });
    cx.run_until_parked();
    assert!(app.notice(cx).is_empty());
    assert!(app.syncs(cx));
    app.end();
}

/// A lock is no "Cancel".
#[gpui::test]
fn a_locked_vault_finds_its_copy_when_it_is_unlocked(cx: &mut TestAppContext) {
    for at in [
        "before it is made",
        "once it is there",
        "and unlocked at once",
    ] {
        let app = bench("locked", cx);
        app.to_icloud(cx);
        let is_made = at != "before it is made";
        match is_made {
            true => app.create_until_it_is_there(cx),
            false => app.begin(FirstCopy::create, cx),
        }
        app.lock(cx);
        if at == "and unlocked at once" {
            // It has looked for a sync before anybody has heard of the copy.
            app.state
                .update(cx, |state, _| state.open_file_for_test(&app.vault()));
        }
        // The window closes with a lock.
        app.service().update(cx, |service, cx| service.cancel(cx));
        cx.run_until_parked();
        assert_eq!(app.page(cx), Page::Where);
        assert_eq!(app.settings().is_some(), is_made, "{at}");
        assert_eq!(app.in_drive("Haus.kdbx").exists(), is_made, "{at}");
        if at != "and unlocked at once" {
            app.unlock(cx);
        }
        assert_eq!(app.is_tied(cx), is_made, "{at}");
        app.end();
    }
}

#[gpui::test]
fn a_copy_in_onedrive_is_there_and_syncs(cx: &mut TestAppContext) {
    let app = bench("onedrive", cx);
    app.to_onedrive(cx);
    app.service().read_with(cx, |service, _| {
        let account = service.copy().account().map(str::to_owned);
        assert_eq!(account.unwrap(), "first-copy-onedrive@nordhafen.example");
    });
    assert_eq!(app.settings(), None);
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Done);
    let settings = app.settings().unwrap();
    assert_eq!(settings.account_id, AccountId::new(&app.microsoft.me));
    assert!(app.syncs(cx));
    assert_eq!(app.keychain.entries().len(), 1);
    app.end();
}

/// The next vault of the same person needs no code, as long as the sign-in in
/// the keychain works and there is only one.
#[gpui::test]
fn a_known_account_needs_no_code(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_known_account_needs_no_code") {
        return;
    }
    let app = bench("known", cx);
    let synced = |name: &str, account: &str| SyncConfig {
        provider: SyncProvider::SharePoint,
        account_id: AccountId::new(account),
        account_email: format!("{account}@nordhafen.example"),
        remote_bookmark: None,
        ..SyncConfig::new_icloud(name.into(), "/".into(), String::new(), String::new())
    };
    config::save(&synced("/v/one.kdbx", &app.microsoft.me)).unwrap();
    app.keychain.put(&app.microsoft.me, "old");
    app.act(FirstCopy::one_drive, cx);
    assert_eq!(app.page(cx), Page::Plan);
    assert_eq!(app.microsoft.codes.get(), 0);
    // Its sign-in runs out while the page is open.
    app.service().update(cx, |service, _| {
        service.signed_in.as_mut().unwrap().0.expires_at = std::time::SystemTime::now();
    });
    app.microsoft.has_run_out.set(true);
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::SignIn);
    assert!(
        app.service()
            .read_with(cx, |service, _| service.signed_in.is_none())
    );
    assert_eq!(app.settings(), None);
    // From now on nobody is known.
    let again = |cx: &mut TestAppContext| {
        app.act(
            |copy| {
                copy.back();
                copy.one_drive()
            },
            cx,
        );
        app.page(cx)
    };
    assert_eq!(again(cx), Page::SignIn);
    app.microsoft.has_run_out.set(false);
    app.keychain.put(&app.microsoft.me, "newer");
    // Somebody who was invited has no OneDrive there.
    app.microsoft.is_guest.set(true);
    assert_eq!(again(cx), Page::SignIn);
    app.microsoft.is_guest.set(false);
    assert_eq!(again(cx), Page::Plan);
    app.act(
        |copy| {
            copy.another_account();
            None
        },
        cx,
    );
    // With two accounts nobody knows which one is meant.
    config::save(&synced("/v/two.kdbx", "somebody-else")).unwrap();
    assert_eq!(again(cx), Page::SignIn);
}

#[gpui::test]
fn onedrive_says_name_by_name_what_is_taken(cx: &mut TestAppContext) {
    let app = bench("onedrive-taken", cx);
    let taken = ["Haus.kdbx", "Haus 2.kdbx"].map(str::to_owned);
    app.microsoft.files.replace(taken.into());
    app.to_onedrive(cx);
    for taken in ["Haus.kdbx", "Haus 2.kdbx"] {
        app.act(FirstCopy::create, cx);
        assert_eq!(app.page(cx), Page::Taken);
        assert_eq!(app.settings(), None);
        let there = app.file_there(cx);
        assert!(
            matches!(there, Some(FileAt::OwnOneDrive { name, .. }) if name == taken),
            "{taken}"
        );
        app.act(
            |copy| {
                copy.take_second();
                None
            },
            cx,
        );
    }
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Done);
    app.end();
}

/// Whoever looks at that file needs another sign-in then, and the pages for it are
/// those of the copy.
#[gpui::test]
fn a_sign_in_that_runs_out_at_a_taken_name_is_asked_for_again(cx: &mut TestAppContext) {
    let app = bench("onedrive-taken-out", cx);
    let taken = ["Haus.kdbx".to_owned()];
    app.microsoft.files.replace(taken.into());
    app.to_onedrive(cx);
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Taken);
    let is_signed_in = |cx: &mut TestAppContext| {
        app.service()
            .read_with(cx, |service, _| service.signed_in_as().is_some())
    };
    assert!(is_signed_in(cx));
    app.service().update(cx, CopyService::sign_in_has_run_out);
    assert_eq!(app.page(cx), Page::SignIn);
    assert!(!is_signed_in(cx) && app.file_there(cx).is_none());
    app.sign_in(cx);
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Taken);
    app.end();
}

/// Closing the window does not stop what is on its way to OneDrive, and neither
/// does a lock. Whoever is not there any more hears of it if it goes wrong.
#[gpui::test]
fn a_copy_on_its_way_to_onedrive_goes_on_without_the_window(cx: &mut TestAppContext) {
    for (receives, is_locked) in [(201, false), (201, true), (507, false), (507, true)] {
        let mut app = bench("on-its-way", cx);
        app.to_onedrive(cx);
        app.microsoft.receives.set(receives);
        app.begin(FirstCopy::create, cx);
        // Nobody has heard what became of it.
        while !app.microsoft.has_received.get() {
            assert!(cx.executor().tick(), "it is never sent");
        }
        if is_locked {
            app.lock(cx);
        }
        app.service().update(cx, |service, cx| service.cancel(cx));
        app.service = None;
        cx.run_until_parked();
        let is_made = receives == 201;
        assert_eq!(app.settings().is_some(), is_made);
        assert_eq!(
            app.notice(cx).contains("was not copied to OneDrive"),
            !is_made
        );
        if is_locked {
            app.unlock(cx);
        }
        assert_eq!(app.is_tied(cx), is_made);
        app.end();
    }
}

/// The token is of no use to anybody after a lock.
#[gpui::test]
fn a_lock_ends_the_sign_in(cx: &mut TestAppContext) {
    let app = bench("lock-ends", cx);
    app.to_onedrive(cx);
    let has_token = |cx: &mut TestAppContext| {
        app.service()
            .read_with(cx, |service, _| service.signed_in.is_some())
    };
    assert!(has_token(cx));
    app.lock(cx);
    cx.run_until_parked();
    assert!(!has_token(cx));
    assert_eq!(app.page(cx), Page::Where);
    // One that comes after the lock is late.
    app.unlock(cx);
    app.microsoft.has_signed_in.set(false);
    app.act(FirstCopy::one_drive, cx);
    app.act(FirstCopy::sign_in, cx);
    app.lock(cx);
    app.microsoft.has_signed_in.set(true);
    wait(cx);
    assert!(!has_token(cx));
    app.end();
}

/// Another vault is being connected right now. Both go on.
#[gpui::test]
fn it_does_not_take_the_place_of_another_connection(cx: &mut TestAppContext) {
    let app = bench("busy", cx);
    app.to_icloud(cx);
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::Connect, cx));
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Done);
    let is_open = |state: &AppState| matches!(state.overlay(), Overlay::Connect);
    assert!(app.state.read_with(cx, |state, _| is_open(state)));
    app.end();
}

/// "Cancel" stands on the page until the check is there. So it has to work at
/// every moment of that, also between two steps nobody sees.
#[gpui::test(iterations = 4)]
fn whoever_sees_cancel_can_cancel(cx: &mut TestAppContext) {
    for steps in 0.. {
        let app = bench("any-moment", cx);
        app.to_icloud(cx);
        app.begin(FirstCopy::create, cx);
        let runs = (0..steps).all(|_| cx.executor().tick());
        let page = app.page(cx);
        if page == Page::Done {
            app.end();
            assert!(steps > 3, "it has several steps");
            return;
        }
        assert!(runs, "it is never done");
        app.cancel(cx);
        cx.run_until_parked();
        assert!(app.settings().is_none(), "{steps}: {page:?}");
        assert!(!app.in_drive("Haus.kdbx").exists(), "{steps}: {page:?}");
        assert!(!app.is_tied(cx), "{steps}: {page:?}");
        assert!(app.notice(cx).is_empty(), "{steps}: {page:?}");
        app.end();
    }
}

/// The first sync has failed, and somebody tries it again. "Cancel" is there
/// again, and nobody has used the copy yet.
#[gpui::test]
fn a_copy_goes_also_while_its_first_sync_is_tried_again(cx: &mut TestAppContext) {
    let app = bench("tried-again", cx);
    app.to_icloud(cx);
    app.create_until_it_is_there(cx);
    let there = app.in_drive("Haus.kdbx");
    let can_be_read = |can: bool| {
        let mode = if can { 0o600 } else { 0 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(&there, mode).unwrap();
    };
    can_be_read(false);
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::Late);
    can_be_read(true);
    app.begin(FirstCopy::once_more, cx);
    assert_eq!(app.page(cx), Page::Syncing);
    app.cancel(cx);
    cx.run_until_parked();
    assert_eq!((app.settings(), there.exists()), (None, false));
    assert!(!app.is_tied(cx));
    app.end();
}

/// The page that offers to try the first sync again goes when that makes no
/// sense any more: the vault is disconnected, or the timer was quicker.
#[gpui::test]
fn the_page_after_a_failed_sync_follows_the_vault(cx: &mut TestAppContext) {
    for (is_disconnected, page) in [(true, Page::Plan), (false, Page::Done)] {
        let app = bench("follows", cx);
        app.to_icloud(cx);
        app.create_until_it_is_there(cx);
        let can_be_read = |can: bool| {
            let mode = if can { 0o600 } else { 0 };
            let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
            fs::set_permissions(app.in_drive("Haus.kdbx"), mode).unwrap();
        };
        can_be_read(false);
        cx.run_until_parked();
        assert_eq!(app.page(cx), Page::Late);
        app.state.update(cx, AppState::auto_sync_all);
        cx.run_until_parked();
        assert_eq!(app.page(cx), Page::Late, "it still fails");
        can_be_read(true);
        match is_disconnected {
            true => app.disconnect(cx),
            false => app.state.update(cx, AppState::auto_sync_all),
        }
        cx.run_until_parked();
        assert_eq!(app.page(cx), page);
        app.end();
    }
}

/// Nobody has to wait with "Create the copy" until the one from before is gone.
#[gpui::test(iterations = 8)]
fn a_second_copy_waits_until_the_first_one_is_gone(cx: &mut TestAppContext) {
    for steps in 0.. {
        let app = bench("second", cx);
        app.to_icloud(cx);
        app.begin(FirstCopy::create, cx);
        let runs = (0..steps).all(|_| cx.executor().tick());
        if app.page(cx) == Page::Done {
            app.end();
            return;
        }
        assert!(runs, "it is never done");
        app.cancel(cx);
        app.to_icloud(cx);
        app.act(FirstCopy::create, cx);
        assert_eq!(app.page(cx), Page::Done, "{steps}");
        assert!(app.syncs(cx) && app.is_in_step(), "{steps}");
        assert!(app.notice(cx).is_empty(), "{steps}");
        app.end();
    }
}

/// Neither the disconnect of the first copy nor the end of the second one, which
/// comes to nothing, leaves the vault connecting, in whatever order they end.
#[gpui::test(iterations = 16)]
fn a_vault_without_a_copy_is_not_connecting(cx: &mut TestAppContext) {
    for steps in 0..4 {
        let mut app = bench("not-connecting", cx);
        fs::create_dir(app.in_drive("")).unwrap();
        fs::write(app.in_drive("Haus.kdbx"), "of somebody").unwrap();
        app.to_icloud(cx);
        app.begin(FirstCopy::create, cx);
        app.disconnect(cx);
        app.open(cx);
        app.to_icloud(cx);
        app.begin(FirstCopy::create, cx);
        for _ in 0..steps {
            cx.executor().tick();
        }
        cx.run_until_parked();
        assert_eq!(app.page(cx), Page::Taken, "{steps}");
        assert!(!app.is_tied(cx), "{steps}");
        app.end();
    }
}

/// Somebody disconnects the vault while its copy is on its way to OneDrive. It
/// is not tied to it afterwards, and a notice says where the copy is.
#[gpui::test(iterations = 4)]
fn a_vault_that_was_disconnected_is_not_tied_to_a_late_copy(cx: &mut TestAppContext) {
    let app = bench("disconnected", cx);
    app.to_onedrive(cx);
    app.begin(FirstCopy::create, cx);
    while !app.microsoft.has_received.get() {
        assert!(cx.executor().tick(), "it is never sent");
    }
    app.disconnect(cx);
    cx.run_until_parked();
    assert_eq!(app.settings(), None);
    assert!(!app.is_tied(cx));
    let says = app.notice(cx);
    assert!(says.contains("It is in OneDrive.") && !says.contains("https"));
    assert!(app.keychain.entries().is_empty());
    app.end();
}

/// A save while the copy is on its way has nowhere to go yet. It arrives all the
/// same, whoever looks at the window by then.
#[gpui::test(iterations = 8)]
fn a_save_meanwhile_arrives(cx: &mut TestAppContext) {
    let ways = [(true, false), (true, true), (false, false)];
    for (steps, (one_drive, is_closed)) in (0..8).flat_map(|n| ways.map(|way| (n, way))) {
        let mut app = bench("save-meanwhile", cx);
        match one_drive {
            true => app.to_onedrive(cx),
            false => app.to_icloud(cx),
        }
        app.begin(FirstCopy::create, cx);
        for _ in 0..steps {
            cx.executor().tick();
        }
        let before = fs::read(app.vault()).unwrap();
        app.edit(cx);
        if is_closed {
            app.cancel(cx);
            app.service = None;
        }
        cx.run_until_parked();
        assert!(fs::read(app.vault()).unwrap() != before, "it is saved");
        let is_there = app.syncs(cx) && app.is_in_step();
        assert!(is_there, "{steps} {one_drive} {is_closed}");
        app.end();
    }
}

/// A save during the first sync begins the next one in the moment in which the
/// first one has worked. The page hears of that too: whoever sees "Cancel" can.
#[gpui::test(iterations = 32)]
fn no_page_offers_to_cancel_what_has_worked(cx: &mut TestAppContext) {
    for steps in 0..8 {
        let app = bench("has-worked", cx);
        app.to_icloud(cx);
        app.begin(FirstCopy::create, cx);
        for _ in 0..steps {
            cx.executor().tick();
        }
        app.edit(cx);
        while cx.executor().tick() {
            assert!(app.can_cancel_what_it_offers(cx), "{steps}");
        }
        assert_eq!(app.page(cx), Page::Done, "{steps}");
        app.end();
    }
}

/// macOS stores neither the sign-in, nor can the settings be deleted then. The
/// vault asks for a new sign-in, also if it was locked meanwhile, and nobody
/// says anything if it was disconnected but where the copy is.
#[gpui::test]
fn a_copy_without_a_sign_in_is_not_forgotten(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_copy_without_a_sign_in_is_not_forgotten") {
        return;
    }
    let folder_is = |is_read_only: bool| {
        let mode = if is_read_only { 0o500 } else { 0o700 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(config::ensure_dir().unwrap(), mode).unwrap();
    };
    for meanwhile in ["", "locked", "locked and unlocked", "disconnected"] {
        let app = bench("without-a-sign-in", cx);
        app.to_onedrive(cx);
        app.keychain
            .set_odd(&app.microsoft.me, Some(keychain::Odd::Refuses));
        app.keychain.before_it_answers(move || folder_is(true));
        app.begin(FirstCopy::create, cx);
        while app.settings().is_none() {
            assert!(cx.executor().tick(), "it is never made");
        }
        folder_is(false);
        app.keychain.set_odd(&app.microsoft.me, None);
        match meanwhile {
            "" => {}
            "disconnected" => app.disconnect(cx),
            _ => app.lock(cx),
        }
        if meanwhile == "locked and unlocked" {
            app.state
                .update(cx, |state, _| state.open_file_for_test(&app.vault()));
        }
        cx.run_until_parked();
        if meanwhile == "locked" {
            app.unlock(cx);
        }
        let status = app.state.read_with(cx, |state, _| {
            format!("{:?}", state.sync_status_for_test(&app.vault()))
        });
        let is_disconnected = meanwhile == "disconnected";
        assert_eq!(
            status.starts_with("Reconnect"),
            !is_disconnected,
            "{meanwhile}"
        );
        assert_eq!(app.settings().is_none(), is_disconnected, "{meanwhile}");
        let says_where = app.notice(cx).contains("It is in OneDrive");
        assert_eq!(says_where, is_disconnected, "{meanwhile}");
        app.end();
    }
}

mod any_order;
