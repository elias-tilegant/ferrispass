//! Signing in again against a server and a keychain of the test.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;

use super::*;
use crate::app::connect::again::Page;
use crate::app::services::lock::{self, LockReason, lock_all};
use crate::app::{SyncStage, VaultStatus, share_state_for_test};
use crate::sync::config::{AccountId, SyncProvider};
use crate::sync::http::fake::{self, Asked, Serving};
use crate::sync::tokens::fake::{self as keychain, Keychain};

/// Microsoft, and who is in the browser.
struct Microsoft {
    /// Who signs in there, if somebody is done.
    person: RefCell<Option<String>>,
    /// What it says instead: the end of an address, a status and an answer.
    odd: Cell<Option<(&'static str, u16, &'static str)>>,
    asked: RefCell<Vec<String>>,
    /// The organizations it was asked for a code at.
    at: RefCell<Vec<String>>,
}

const FILE: &str = "https://nordhafen.sharepoint.com/sites/Team/Shared%20Documents/v.kdbx";
const ORGANIZATION: &str = "nordhafen.onmicrosoft.com";

impl Microsoft {
    fn answer(&self, asked: &Asked) -> (u16, String) {
        let address = asked.url.split('?').next().unwrap();
        let last = address.rsplit('/').next().unwrap();
        self.asked.borrow_mut().push(last.to_owned());
        if matches!(last, "devicecode" | "token") {
            let at = address.split('/').nth(3).unwrap();
            if last == "devicecode" {
                self.at.borrow_mut().push(at.to_owned());
            }
            if !matches!(at, "common" | ORGANIZATION) {
                let unknown = r#"{"error": "invalid_request",
                    "error_description": "AADSTS90002: Tenant not found."}"#;
                return (400, unknown.into());
            }
        }
        if let Some((_, status, answer)) = self.odd.get().filter(|(odd, ..)| *odd == last) {
            return (status, answer.into());
        }
        let token = |who: &str| {
            format!(
                r#"{{"access_token": "{who}", "refresh_token": "{who}-new", "expires_in": 3600}}"#
            )
        };
        match (last, &*self.person.borrow()) {
            ("devicecode", _) => {
                let code = r#"{"user_code": "KTRW4HPQ", "device_code": "d", "interval": 5,
                    "expires_in": 900, "verification_uri": "https://microsoft.com/devicelogin"}"#;
                (200, code.into())
            }
            ("token", _) if asked.body.contains("refresh_token=") => {
                let old = |name| asked.body.contains(&format!("refresh_token={name}"));
                match old("old") {
                    true => (400, r#"{"error": "invalid_grant"}"#.into()),
                    false => (200, token("whoever")),
                }
            }
            ("token", None) => (400, r#"{"error": "authorization_pending"}"#.into()),
            ("token", Some(who)) => (200, token(who)),
            ("me", _) => {
                let who = asked.headers["authorization"].to_str().unwrap();
                let who = who.strip_prefix("Bearer ").unwrap();
                (
                    200,
                    format!(r#"{{"id": "{who}", "mail": "{who}@again.invalid"}}"#),
                )
            }
            ("drive", _) => (404, "{}".into()),
            _ => (
                200,
                r#"{"id": "file", "eTag": "same", "name": "v.kdbx"}"#.into(),
            ),
        }
    }

    /// How often it was asked for a code.
    fn codes(&self) -> usize {
        let asked = self.asked.borrow();
        asked.iter().filter(|last| *last == "devicecode").count()
    }
}

pub(crate) struct Bench {
    microsoft: Rc<Microsoft>,
    keychain: Rc<Keychain>,
    folder: tempfile::TempDir,
    pub(crate) state: Entity<AppState>,
    /// The id of the account. All settings of a test process lie in one folder.
    pub(crate) me: String,
    /// All vaults have the same file.
    revision: Option<String>,
    _server: Serving,
}

/// Two vaults of one account whose sign-in has run out, and a third one in front
/// of them that syncs with nothing.
pub(crate) fn bench(test: &str, cx: &mut TestAppContext) -> Bench {
    let microsoft = Rc::new(Microsoft {
        person: RefCell::default(),
        odd: Cell::default(),
        asked: RefCell::default(),
        at: RefCell::default(),
    });
    let here = microsoft.clone();
    let mut app = Bench {
        microsoft,
        keychain: keychain::empty(),
        folder: tempfile::tempdir().unwrap(),
        state: cx.new(|_| AppState::default()),
        me: format!("{test}-me"),
        revision: None,
        _server: fake::serve(move |asked| here.answer(asked)),
    };
    app.keychain.put(&app.me, "old");
    cx.update(|cx| {
        share_state_for_test(cx, app.state.clone());
        lock::install(&app.state, cx);
    });
    let file = app.vault("front");
    app.revision = Some(AppState::make_file_for_test(&file));
    for name in ["mine", "also"] {
        std::fs::copy(&file, app.vault(name)).unwrap();
        config::save(&app.settings(name)).unwrap();
    }
    for name in ["mine", "also", "front"] {
        app.unlock(name, cx);
    }
    app
}

impl Bench {
    pub(crate) fn vault(&self, name: &str) -> PathBuf {
        self.folder.path().join(format!("{name}.kdbx"))
    }

    fn settings(&self, name: &str) -> SyncConfig {
        SyncConfig {
            provider: SyncProvider::SharePoint,
            account_id: AccountId::new(&self.me),
            account_email: format!("{}@again.invalid", self.me),
            drive_id: "drive".into(),
            item_id: "file".into(),
            // Nothing is new, here or there.
            last_etag: "same".into(),
            uploaded_local_revision: self.revision.clone(),
            remote_bookmark: None,
            ..SyncConfig::new_icloud(self.vault(name), "/".into(), String::new(), String::new())
        }
    }

    /// Opens it in front of the others. It looks for its sync by itself.
    fn unlock(&self, name: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.open_file_for_test(&self.vault(name));
            state.retry_sync_restore(cx);
        });
        cx.run_until_parked();
    }

    fn start(&self, name: &str, cx: &mut TestAppContext) -> Entity<SignInAgain> {
        let (state, vault) = (self.state.clone(), self.vault(name));
        let service = cx.new(|cx| SignInAgain::new(state, vault, cx));
        cx.run_until_parked();
        service
    }

    /// How often Microsoft was asked for anything.
    pub(crate) fn asked(&self) -> usize {
        self.microsoft.asked.borrow().len()
    }

    pub(crate) fn signs_in(&self, who: &str) {
        self.microsoft.person.replace(Some(who.into()));
    }

    /// How far the sync of the two is. They are open.
    fn stages(&self, cx: &mut TestAppContext) -> [SyncStage; 2] {
        self.state.read_with(cx, |state, _| {
            ["mine", "also"].map(|name| {
                let vault = state.unlocked_vault(&self.vault(name)).expect("open");
                vault.sync.expect("it syncs").stage
            })
        })
    }
}

const WAITING: [SyncStage; 2] = [SyncStage::SignInNeeded; 2];
const SYNCED: [SyncStage; 2] = [SyncStage::UpToDate; 2];

fn page(service: &Entity<SignInAgain>, cx: &mut TestAppContext) -> Page {
    service.read_with(cx, |service, _| service.again().page())
}

fn wait(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
}

fn to_the_browser(service: &Entity<SignInAgain>, cx: &mut TestAppContext) {
    service.update(cx, |service, cx| {
        service.act(cx, |again| {
            assert!(again.to_the_browser().is_some());
            false
        });
    });
}

fn once_more(service: &Entity<SignInAgain>, cx: &mut TestAppContext) {
    service.update(cx, |service, cx| service.act(cx, Again::once_more));
    cx.run_until_parked();
}

#[gpui::test]
fn a_vault_behind_another_one_signs_in_for_all_of_its_account(cx: &mut TestAppContext) {
    let app = bench("behind", cx);
    assert_eq!(app.stages(cx), WAITING);
    let service = app.start("mine", cx);
    assert_eq!(page(&service, cx), Page::Code);
    service.read_with(cx, |service, _| {
        assert_eq!(service.again().others(), [app.vault("also")]);
    });
    to_the_browser(&service, cx);
    wait(cx);
    assert_eq!(page(&service, cx), Page::Browser);
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(page(&service, cx), Page::Done);
    assert_eq!(app.stages(cx), SYNCED);
    // The other one has asked with the new sign-in and got the next one for it.
    let entry = (app.me.clone(), "whoever-new".to_owned());
    assert_eq!(app.keychain.entries().first(), Some(&entry));
    app.state.read_with(cx, |state, _| {
        let VaultStatus::Open { path, .. } = state.vault_status() else {
            panic!("no vault is in front");
        };
        assert_eq!(*path, app.vault("front"), "nobody has moved");
    });
}

/// Somebody who was invited to an organization has to sign in there. 0.9.6 does
/// not write down which one it is, nor the id of the account, but the address of
/// the file names it. With an id the settings say what is so. A try after one
/// that failed goes to the same place.
#[gpui::test]
fn it_signs_in_where_the_file_is(cx: &mut TestAppContext) {
    let app = bench("where", cx);
    let own = "https://nordhafen-my.sharepoint.com/personal/n_weiss/Documents/v.kdbx";
    let renamed = "https://renamed.sharepoint.com/sites/Team/v.kdbx";
    let private = "https://onedrive.live.com/?id=v.kdbx";
    let unknown = Some("renamed.onmicrosoft.com");
    let ways = [
        (false, None, FILE, Some(ORGANIZATION)),
        (false, None, own, Some(ORGANIZATION)),
        (true, None, FILE, None),
        (true, Some(ORGANIZATION), renamed, Some(ORGANIZATION)),
        (false, None, private, None),
        // Microsoft does not know the name, and every sync would fail with it.
        (false, None, renamed, None),
        (true, unknown, FILE, None),
    ];
    let ways = ways.into_iter().enumerate();
    for ((way, (has_id, tenant, address, expected)), fails_first) in
        ways.flat_map(|way| [(way, false), (way, true)])
    {
        let settings = app.settings("mine");
        let settings = SyncConfig {
            tenant: tenant.map(str::to_owned),
            remote_url: address.into(),
            account_id: settings.account_id.clone().filter(|_| has_id),
            ..settings
        };
        config::save(&settings).unwrap();
        app.microsoft.at.take();
        app.microsoft.person.take();
        app.microsoft
            .odd
            .set(fails_first.then_some(("devicecode", 0, "")));
        let service = app.start("mine", cx);
        if fails_first {
            assert_eq!(page(&service, cx), Page::Offline, "{way}");
            app.microsoft.odd.set(None);
            app.microsoft.at.take();
            once_more(&service, cx);
        }
        app.signs_in(&app.me);
        wait(cx);
        assert_eq!(page(&service, cx), Page::Done, "{way}");
        let now = config::load(&settings.local_path).unwrap().unwrap();
        assert_eq!(now.tenant.as_deref(), expected, "{way}");
        let last = app.microsoft.at.borrow().last().cloned();
        assert_eq!(last.as_deref(), Some(expected.unwrap_or("common")));
        config::delete(&settings.local_path).unwrap();
    }
}

/// The same in the window from before.
#[gpui::test]
fn the_old_window_signs_in_there_too(cx: &mut TestAppContext) {
    let app = bench("legacy-window", cx);
    for (has_id, tenant, expected) in [
        (false, None, Some(ORGANIZATION)),
        (true, Some("renamed.onmicrosoft.com"), None),
    ] {
        let settings = app.settings("mine");
        let settings = SyncConfig {
            tenant: tenant.map(str::to_owned),
            remote_url: FILE.into(),
            account_id: settings.account_id.clone().filter(|_| has_id),
            ..settings
        };
        config::save(&settings).unwrap();
        app.signs_in(&app.me);
        app.state.update(cx, |state, cx| {
            state.switch_to_unlocked(&settings.local_path, cx);
            state.start_sharepoint_reconnect(cx);
        });
        cx.run_until_parked();
        wait(cx);
        let now = config::load(&settings.local_path).unwrap().unwrap();
        assert_eq!(now.tenant.as_deref(), expected, "{has_id}");
        assert_eq!(app.stages(cx)[0], SyncStage::UpToDate);
        config::delete(&settings.local_path).unwrap();
    }
}

/// Nobody comes back from the browser, and the Mac has locked itself.
#[gpui::test]
fn it_ends_with_its_code_also_behind_a_lock(cx: &mut TestAppContext) {
    let app = bench("over", cx);
    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    for _ in 0..181 {
        wait(cx);
    }
    assert_eq!(page(&service, cx), Page::Expired);
    let before = app.microsoft.asked.borrow().len();
    wait(cx);
    assert_eq!(app.microsoft.asked.borrow().len(), before, "nobody asks on");
}

/// The Mac locks itself while somebody is in the browser.
#[gpui::test]
fn a_lock_ends_nothing(cx: &mut TestAppContext) {
    let app = bench("lock", cx);
    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    wait(cx);
    assert_eq!(page(&service, cx), Page::Browser);
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(page(&service, cx), Page::Done);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.unlocked_count(), 0);
        assert!(!state.has_any_sync_binding() && !state.has_anything_to_lock());
    });
    app.unlock("also", cx);
    app.unlock("mine", cx);
    assert_eq!(app.stages(cx), [SyncStage::Ready; 2], "as after any unlock");
}

#[gpui::test]
fn another_account_changes_nothing(cx: &mut TestAppContext) {
    let app = bench("another", cx);
    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    app.signs_in("a-stranger");
    let before = app.keychain.entries();
    wait(cx);
    assert_eq!(page(&service, cx), Page::Other);
    service.read_with(cx, |service, _| {
        assert_eq!(service.again().other(), Some("a-stranger@again.invalid"));
    });
    assert_eq!(app.keychain.entries(), before);
    assert_eq!(app.stages(cx), WAITING);

    app.signs_in(&app.me);
    once_more(&service, cx);
    assert_eq!((page(&service, cx), app.microsoft.codes()), (Page::Code, 2));
    wait(cx);
    // Nobody pressed the button, and the code was typed all the same.
    assert_eq!(page(&service, cx), Page::Done);
    assert_eq!(app.stages(cx), SYNCED);
}

#[gpui::test]
fn what_microsoft_says_leads_to_a_page(cx: &mut TestAppContext) {
    let app = bench("says", cx);
    let blocked = r#"{"error": "x", "error_description": "AADSTS65001: no consent"}"#;
    for (odd, expected) in [
        (("devicecode", 0, ""), Page::Offline),
        (("devicecode", 400, blocked), Page::Blocked),
        (
            ("token", 400, r#"{"error": "expired_token"}"#),
            Page::Expired,
        ),
        (("token", 400, blocked), Page::Blocked),
        (("me", 0, ""), Page::Offline),
        (("me", 500, ""), Page::Failed),
    ] {
        app.microsoft.odd.set(None);
        app.signs_in(&app.me);
        app.microsoft.odd.set(Some(odd));
        let service = app.start("mine", cx);
        wait(cx);
        assert_eq!(page(&service, cx), expected, "{odd:?}");
        assert_eq!(app.stages(cx), WAITING);
        app.microsoft.person.take();
        app.microsoft.odd.set(None);
        once_more(&service, cx);
        assert_eq!(page(&service, cx), Page::Code, "{odd:?}");
    }
    // "Cancel" in the browser.
    let declined = ("token", 400, r#"{"error": "authorization_declined"}"#);
    app.microsoft.odd.set(Some(declined));
    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    let before = app.microsoft.codes();
    wait(cx);
    assert_eq!(page(&service, cx), Page::Code);
    assert_eq!(app.microsoft.codes(), before + 1);
}

/// Somebody disconnects the vault while somebody is in the browser, or it never
/// had a sync.
#[gpui::test]
fn a_vault_that_does_not_sync_needs_no_sign_in(cx: &mut TestAppContext) {
    let app = bench("gone", cx);
    let service = app.start("front", cx);
    assert_eq!(page(&service, cx), Page::NotSynced);
    assert_eq!(app.microsoft.codes(), 0);

    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    crate::sync::service::disconnect(&app.vault("mine")).unwrap();
    let before = app.keychain.entries();
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(page(&service, cx), Page::NotSynced);
    assert_eq!(app.keychain.entries(), before);
    assert!(config::load(&app.vault("mine")).unwrap().is_none());
    once_more(&service, cx);
    assert_eq!(page(&service, cx), Page::NotSynced);
}

/// Before somebody has signed in, that ends it. Afterwards it is stored, and the
/// vaults sync.
#[gpui::test]
fn closing_the_window_drops_no_sign_in(cx: &mut TestAppContext) {
    let app = bench("closed", cx);
    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    drop(service);
    cx.update(|_| {});
    let before = app.microsoft.asked.borrow().len();
    app.signs_in(&app.me);
    wait(cx);
    assert_eq!(app.microsoft.asked.borrow().len(), before, "nobody asks on");
    assert_eq!(app.stages(cx), WAITING);

    let service = app.start("mine", cx);
    let token = AccessToken {
        access_token: app.me.clone(),
        refresh_token: format!("{}-new", app.me),
        ..AccessToken::provider_placeholder()
    };
    service.update(cx, |service, cx| {
        service.store(app.settings("mine"), token, cx)
    });
    drop(service);
    cx.run_until_parked();
    assert_eq!(app.stages(cx), SYNCED);
}

/// A page that somebody has left meanwhile does not come back, but a sign-in
/// that is stored counts.
#[gpui::test]
fn whoever_goes_on_is_not_called_back(cx: &mut TestAppContext) {
    let app = bench("goes-on", cx);
    let service = app.start("mine", cx);
    to_the_browser(&service, cx);
    let says_no = |cx: &mut TestAppContext| {
        service.update(cx, |service, cx| {
            service.act(cx, |again| {
                again.browser_says_no();
                false
            });
        });
    };
    says_no(cx);
    let before = app.microsoft.asked.borrow().len();
    wait(cx);
    assert_eq!(app.microsoft.asked.borrow().len(), before, "nobody asks on");
    assert_eq!(page(&service, cx), Page::Blocked);

    for (who, expected) in [("a-stranger", Page::Blocked), (&*app.me, Page::Done)] {
        app.microsoft.person.take();
        once_more(&service, cx);
        to_the_browser(&service, cx);
        let token = AccessToken {
            access_token: who.into(),
            refresh_token: format!("{who}-new"),
            ..AccessToken::provider_placeholder()
        };
        service.update(cx, |service, cx| {
            service.store(app.settings("mine"), token, cx)
        });
        says_no(cx);
        cx.run_until_parked();
        assert_eq!(page(&service, cx), expected);
    }
}
