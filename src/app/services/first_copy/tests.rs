//! A first copy against folders, a server and a keychain of the test.

use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;

use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::share_state_for_test;
use crate::app::state::Overlay;
use crate::sync::config::{self, AccountId, SyncProvider};
use crate::sync::http::fake::{self, Asked, Serving};
use crate::sync::icloud::fake_drive;
use crate::sync::tokens::fake as keychain;
use crate::ui::windows::panel::tests::run_in_own_home;

/// A OneDrive with an empty folder FerrisPass.
struct Microsoft {
    /// The one account it knows. All settings of a test process lie in one
    /// folder, so each test has its own.
    me: String,
    /// Somebody was in the browser.
    has_signed_in: Cell<bool>,
    /// The names that are taken there.
    files: RefCell<Vec<String>>,
    /// The account was invited to the organization.
    is_guest: Cell<bool>,
    /// It refuses the sign-in from the keychain.
    has_run_out: Cell<bool>,
    /// The answer to the vault itself.
    receives: Cell<u16>,
    has_received: Cell<bool>,
    codes: Cell<usize>,
}

const SESSION: &str = "https://upload.example/session";

impl Microsoft {
    fn answer(&self, asked: &Asked) -> (u16, String) {
        let file = r#"{"id": "file", "eTag": "v1", "name": "Haus.kdbx", "webUrl": "https://web/"}"#;
        match (asked.url == SESSION, asked.method.as_str()) {
            (true, "PUT") => {
                self.has_received.set(true);
                return (self.receives.get(), file.into());
            }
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
                let token = r#"{"access_token": "a", "refresh_token": "new", "expires_in": 3600}"#;
                (200, token.into())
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
            _ => (200, file.into()),
        }
    }
}

struct Bench {
    microsoft: Rc<Microsoft>,
    keychain: Rc<keychain::Keychain>,
    folder: tempfile::TempDir,
    state: Entity<AppState>,
    service: Option<Entity<CopyService>>,
    _server: Serving,
}

/// "Haus" is open and syncs with nothing. The folder "drive" is iCloud Drive.
fn bench(test: &str, cx: &mut TestAppContext) -> Bench {
    let microsoft = Rc::new(Microsoft {
        me: format!("first-copy-{test}"),
        has_signed_in: Cell::new(false),
        files: RefCell::default(),
        is_guest: Cell::new(false),
        has_run_out: Cell::new(false),
        receives: Cell::new(201),
        has_received: Cell::new(false),
        codes: Cell::new(0),
    });
    let here = microsoft.clone();
    let mut app = Bench {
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
    app.open(cx);
    app
}

impl Bench {
    fn vault(&self) -> PathBuf {
        self.folder.path().join("Haus.kdbx")
    }

    fn in_drive(&self, name: &str) -> PathBuf {
        self.folder.path().join("drive/FerrisPass").join(name)
    }

    fn unlock(&self, cx: &mut TestAppContext) {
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

    fn settings(&self) -> Option<SyncConfig> {
        config::load(&self.vault()).unwrap()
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

    fn lock(&self, cx: &mut TestAppContext) {
        cx.update(|cx| lock_all(LockReason::Session, cx));
    }

    /// The settings of all tests lie in one folder.
    fn end(self) {
        let _ = config::delete(&self.vault());
    }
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
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Taken);
    app.service().read_with(cx, |service, _| {
        assert_eq!(service.copy().second(), Some("Haus 3.kdbx"));
    });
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

/// Whenever somebody cancels, there is no copy and no sync afterwards. A folder
/// that was made for it can stay, without anything in it.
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
        let left = fs::read_dir(app.in_drive(""));
        assert_eq!(left.map_or(0, Iterator::count), 0, "{at}");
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
        service.token.as_mut().unwrap().expires_at = std::time::SystemTime::now();
    });
    app.microsoft.has_run_out.set(true);
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::SignIn);
    assert!(
        app.service()
            .read_with(cx, |service, _| service.token.is_none())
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
    for _ in 0..2 {
        app.act(FirstCopy::create, cx);
        assert_eq!(app.page(cx), Page::Taken);
        assert_eq!(app.settings(), None);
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
        assert_eq!(app.notice(cx).contains("has no copy in OneDrive"), !is_made);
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
            .read_with(cx, |service, _| service.token.is_some())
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

/// Another vault is being connected right now. That goes on.
#[gpui::test]
fn it_does_not_take_the_place_of_another_connection(cx: &mut TestAppContext) {
    let app = bench("busy", cx);
    app.to_icloud(cx);
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::Connect, cx));
    app.act(FirstCopy::create, cx);
    assert_eq!(app.page(cx), Page::Failed);
    assert_eq!((app.settings(), app.in_drive("").exists()), (None, false));
    app.state.update(cx, |state, cx| state.close_overlay(cx));
    app.act(FirstCopy::once_more, cx);
    assert_eq!(app.page(cx), Page::Done);
    app.end();
}
