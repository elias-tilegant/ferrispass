//! Joining against a server and a keychain of the test.

use std::cell::{Cell, RefCell};
use std::fs;
use std::ops::Deref;
use std::rc::Rc;
use std::time::Duration;

use gpui::TestAppContext;

mod chooses;

use super::*;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::share_state_for_test;
use crate::app::start::home;
use crate::app::start::join::Page;
use crate::sync::http::fake;
use crate::sync::{config, tokens};

pub(crate) const LINK: &str = "https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD?e=1";

/// Nobody looks into the file before its master password is typed.
const VAULT: &str = "what is in the vault";

/// What Microsoft knows and says.
pub(crate) struct Microsoft {
    /// How often the person was not done in the browser yet.
    still_typing: Cell<u32>,
    /// It wants to be asked less often, as long as they are not.
    slow_down: Cell<bool>,
    /// It has no time to look for a file.
    pub(crate) is_busy: Cell<bool>,
    /// It knows the organization by the name in the link.
    knows_the_name: Cell<bool>,
    /// The id of the file behind the link, and its name. The tests share one
    /// home folder, so each one has its own.
    item: &'static str,
    /// What the download answers.
    download: u16,
    asked: RefCell<Vec<String>>,
}

/// It answers as long as the test keeps this.
#[must_use = "the server goes with it"]
pub(crate) struct Answering {
    microsoft: Rc<Microsoft>,
    _server: fake::Serving,
}

impl Deref for Answering {
    type Target = Microsoft;

    fn deref(&self) -> &Microsoft {
        &self.microsoft
    }
}

pub(crate) fn microsoft(item: &'static str, download: u16) -> Answering {
    let microsoft = Rc::new(Microsoft {
        still_typing: Cell::new(2),
        slow_down: Cell::new(false),
        is_busy: Cell::new(false),
        knows_the_name: Cell::new(true),
        item,
        download,
        asked: RefCell::default(),
    });
    let here = microsoft.clone();
    let server = fake::serve(move |request| {
        let address = request.url.split('?').next().unwrap().to_owned();
        let last = address.rsplit('/').next().unwrap().to_owned();
        here.asked.borrow_mut().push(address.clone());
        let is_named = address.contains("/nordhafen.onmicrosoft.com/");
        match last.as_str() {
            "devicecode" | "token" if is_named && !here.knows_the_name.get() => {
                let unknown = r#"{"error": "invalid_request",
                    "error_description": "AADSTS90002: Tenant not found."}"#;
                (400, unknown.into())
            }
            "devicecode" => {
                assert_eq!(is_named, here.knows_the_name.get());
                let code = r#"{"user_code": "KTRW4HPQ", "device_code": "d", "interval": 5,
                    "expires_in": 900, "verification_uri": "https://microsoft.com/devicelogin"}"#;
                (200, code.into())
            }
            "token" if here.still_typing.get() > 0 => {
                here.still_typing.set(here.still_typing.get() - 1);
                let error = match here.slow_down.get() {
                    true => "slow_down",
                    false => "authorization_pending",
                };
                (400, format!(r#"{{"error": "{error}"}}"#))
            }
            "token" => {
                assert_eq!(is_named, here.knows_the_name.get());
                let token = r#"{"access_token": "a", "refresh_token": "r", "expires_in": 3600}"#;
                (200, token.into())
            }
            "me" => {
                let me = r#"{"id": "n-weiss", "mail": "n.weiss@nordhafen.example"}"#;
                (200, me.into())
            }
            "drive" => {
                let own = "https://nordhafen-my.sharepoint.com/personal/n_weiss_nordhafen_example";
                (200, format!(r#"{{"webUrl": "{own}/Documents"}}"#))
            }
            // Nothing in particular: a test that needs a list brings one.
            "query" => (200, r#"{"value": []}"#.into()),
            "driveItem" if here.is_busy.get() => (504, String::new()),
            "driveItem" => {
                let file = format!(
                    r#"{{"id": "{item}", "name": "{item}.kdbx", "file": {{}},
                    "webUrl": "https://nordhafen.sharepoint.com/sites/Beratung/{item}.kdbx",
                    "parentReference": {{"driveId": "drive"}}}}"#,
                    item = here.item
                );
                (200, file)
            }
            "content" if here.download == 403 => {
                (403, r#"{"error": {"code": "accessDenied"}}"#.into())
            }
            "content" => (here.download, VAULT.into()),
            other => panic!("nobody asks for {other}"),
        }
    });
    Answering {
        microsoft,
        _server: server,
    }
}

impl Microsoft {
    /// How often it was asked for something since the last time.
    pub(crate) fn asked_for(&self, what: &str) -> usize {
        let asked = self.asked.take();
        let ends = |address: &&String| address.rsplit('/').next() == Some(what);
        asked.iter().filter(ends).count()
    }
}

struct Bench {
    state: Entity<AppState>,
    service: Entity<JoinService>,
    joined: Rc<RefCell<Vec<PathBuf>>>,
}

fn bench(cx: &mut TestAppContext) -> Bench {
    bench_for(Purpose::First, cx)
}

fn bench_for(purpose: Purpose, cx: &mut TestAppContext) -> Bench {
    fs::create_dir_all(home()).unwrap();
    let state = cx.new(|_| AppState::default());
    let service = cx.update(|cx| {
        share_state_for_test(cx, state.clone());
        cx.new(|cx| JoinService::new(state.clone(), purpose, cx))
    });
    let joined = Rc::new(RefCell::new(Vec::new()));
    let log = joined.clone();
    cx.update(|cx| {
        cx.subscribe(&service, move |_, joined: &Joined, _| {
            log.borrow_mut().push(joined.copy.clone());
        })
        .detach();
    });
    Bench {
        state,
        service,
        joined,
    }
}

impl Bench {
    fn act(&self, cx: &mut TestAppContext, what: impl FnOnce(&mut Join) -> Option<Ask>) {
        self.service.update(cx, |service, cx| {
            service.act(cx, what);
        });
    }

    fn page(&self, cx: &mut TestAppContext) -> Page {
        self.service.read_with(cx, |service, _| service.join.page())
    }

    fn trouble(&self, cx: &mut TestAppContext) -> Option<Stop> {
        self.service
            .read_with(cx, |service, _| service.join.trouble())
    }

    fn is_waiting(&self, cx: &mut TestAppContext) -> bool {
        self.service
            .read_with(cx, |service, _| service.join.is_waiting())
    }

    fn wait(&self, seconds: u64, cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_secs(seconds));
        cx.run_until_parked();
    }

    fn has_token(&self, cx: &mut TestAppContext) -> bool {
        self.service
            .read_with(cx, |service, _| service.token.is_some())
    }

    fn paste_and_ask_for_a_code(&self, cx: &mut TestAppContext) {
        self.act(cx, |join| {
            join.type_link(LINK);
            join.link_done()
        });
        self.act(cx, Join::sign_in);
    }

    fn up_to_the_facts(&self, cx: &mut TestAppContext) {
        self.paste_and_ask_for_a_code(cx);
        cx.run_until_parked();
        assert_eq!(self.page(cx), Page::Code);
        for _ in 0..3 {
            assert!(!self.has_token(cx));
            cx.executor().advance_clock(Duration::from_secs(5));
            cx.run_until_parked();
        }
        assert_eq!(self.page(cx), Page::Found);
        assert!(self.has_token(cx));
    }
}

/// Where the file with this name goes.
fn copy_of(name: &str) -> PathBuf {
    home().join(format!("FerrisPass/{name}.kdbx"))
}

/// Remembers a vault as a copy of the file `item`.
pub(crate) fn joined_before(item: &str) -> PathBuf {
    let copy = home().join(format!("{item}.kdbx"));
    fs::create_dir_all(home()).unwrap();
    fs::write(&copy, "").unwrap();
    let config = serde_json::json!({
        "provider": "SharePoint", "account_email": "", "site_id": "",
        "drive_id": "drive", "item_id": item, "last_etag": "",
        "local_path": copy, "remote_url": "",
    });
    crate::sync::config::save(&serde_json::from_value(config).unwrap()).unwrap();
    copy
}

#[gpui::test]
fn from_a_link_to_the_facts_and_to_a_vault_that_was_joined_before(cx: &mut TestAppContext) {
    let copy = joined_before("known");
    let microsoft = microsoft("known", 500);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    app.state.read_with(cx, |state, _| {
        assert!(state.pending_unlock_path().is_none(), "first the facts");
    });
    app.act(cx, Join::take);
    cx.run_until_parked();
    assert_eq!(*app.joined.borrow(), std::slice::from_ref(&copy));
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(copy));
    });
    let asked = microsoft.asked.borrow();
    assert!(!asked.iter().any(|address| address.ends_with("/content")));
}

#[gpui::test]
fn the_vault_comes_to_this_mac_and_stays_connected(cx: &mut TestAppContext) {
    let keychain = tokens::fake::empty();
    let _microsoft = microsoft("fetched", 200);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    let copy = copy_of("fetched");
    assert!(!copy.exists(), "nothing before the facts were looked at");
    app.act(cx, Join::take);
    cx.run_until_parked();

    assert_eq!(*app.joined.borrow(), std::slice::from_ref(&copy));
    assert_eq!(fs::read_to_string(&copy).unwrap(), VAULT);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(copy.clone()));
    });
    // The next sync finds the file, and the sign-in at the organization of
    // the link.
    let kept = config::load(&copy).unwrap().expect("a binding");
    assert_eq!((&*kept.drive_id, &*kept.item_id), ("drive", "fetched"));
    assert_eq!(kept.tenant.as_deref(), Some("nordhafen.onmicrosoft.com"));
    let token = keychain.read("n-weiss").unwrap();
    assert_eq!(token.as_deref(), Some("r"));

    // Another time the same link leads to the same copy.
    app.act(cx, Join::take);
    cx.run_until_parked();
    assert_eq!(*app.joined.borrow(), [copy.clone(), copy]);
    assert!(!copy_of("fetched 2").exists());
}

/// The name of an organization is a guess from the address of its SharePoint. If
/// Microsoft does not know it, every later sync has to do without it as well.
#[gpui::test]
fn a_name_that_microsoft_does_not_know_is_not_kept(cx: &mut TestAppContext) {
    tokens::fake::empty();
    let microsoft = microsoft("unknown-name", 200);
    microsoft.knows_the_name.set(false);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    app.act(cx, Join::take);
    cx.run_until_parked();
    let kept = config::load(&copy_of("unknown-name")).unwrap();
    assert_eq!(kept.expect("a binding").tenant, None);
}

#[gpui::test]
fn a_keychain_that_says_no_leaves_nothing_behind(cx: &mut TestAppContext) {
    tokens::fake::denied();
    let _microsoft = microsoft("denied", 200);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    app.act(cx, Join::take);
    cx.run_until_parked();
    assert!(app.joined.borrow().is_empty());
    assert_eq!(app.page(cx), Page::Found);
    let copy = copy_of("denied");
    assert!(!copy.exists() && config::load(&copy).unwrap().is_none());
    app.service.read_with(cx, |service, _| {
        assert_eq!(service.join.trouble(), Some(Stop::Other));
    });
}

#[gpui::test]
fn a_download_that_fails_leaves_nothing_and_says_why(cx: &mut TestAppContext) {
    for (status, page) in [(403, Page::NoAccess), (500, Page::Found)] {
        let _microsoft = microsoft("fails", status);
        let app = bench(cx);
        app.up_to_the_facts(cx);
        app.act(cx, Join::take);
        cx.run_until_parked();
        assert_eq!(app.page(cx), page);
        assert!(app.joined.borrow().is_empty());
        app.state.read_with(cx, |state, _| {
            assert!(state.pending_unlock_path().is_none());
            assert!(state.recents().is_empty());
        });
        assert!(!copy_of("fails").exists());
    }
}

#[gpui::test]
fn whoever_goes_back_is_not_followed(cx: &mut TestAppContext) {
    let microsoft = microsoft("back", 500);
    let app = bench(cx);
    // Before the code came, and while Microsoft waits for the person.
    app.paste_and_ask_for_a_code(cx);
    assert!(app.service.update(cx, |service, cx| service.back(cx)));
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::Link);
    app.paste_and_ask_for_a_code(cx);
    cx.run_until_parked();
    app.service.update(cx, |service, cx| service.back(cx));
    let before = microsoft.asked.borrow().len();
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(microsoft.asked.borrow().len(), before, "nobody asks on");
    assert_eq!(app.page(cx), Page::SignIn);

    // And while the file is on its way.
    app.act(cx, Join::sign_in);
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    microsoft.still_typing.set(0);
    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::Found);
    app.act(cx, Join::take);
    app.service.update(cx, |service, cx| service.back(cx));
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::Link);
    app.state.read_with(cx, |state, _| {
        assert!(state.connect_flow().is_none());
    });
}

#[gpui::test]
fn a_code_that_nobody_used_is_not_replaced_by_itself(cx: &mut TestAppContext) {
    let microsoft = microsoft("late", 500);
    microsoft.still_typing.set(u32::MAX);
    let app = bench(cx);
    app.paste_and_ask_for_a_code(cx);
    cx.run_until_parked();
    app.act(cx, |join| {
        join.failed(Stop::CodeExpired);
        None
    });
    let codes = || {
        let asked = microsoft.asked.borrow();
        (asked.iter())
            .filter(|address| address.ends_with("/devicecode"))
            .count()
    };
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!((app.page(cx), codes()), (Page::Code, 1));
    app.act(cx, Join::sign_in);
    cx.run_until_parked();
    assert_eq!((app.page(cx), codes()), (Page::Code, 2));
}

#[gpui::test]
fn a_lock_ends_the_sign_in(cx: &mut TestAppContext) {
    let _microsoft = microsoft("locked", 500);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    assert!(
        app.state
            .read_with(cx, |state, _| state.has_anything_to_lock())
    );
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert!(!app.has_token(cx));
    assert_eq!(app.page(cx), Page::Link);
}

#[gpui::test]
fn another_account_drops_the_token(cx: &mut TestAppContext) {
    let _microsoft = microsoft("other", 500);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    app.act(cx, |join| {
        join.sign_in_anew();
        None
    });
    assert_eq!(app.page(cx), Page::SignIn);
    assert!(!app.has_token(cx));
}

#[gpui::test]
fn a_lock_ends_a_sign_in_that_is_under_way(cx: &mut TestAppContext) {
    let microsoft = microsoft("under way", 500);
    let app = bench(cx);
    let is_held = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.has_anything_to_lock())
    };
    // While the code is on its way, and while somebody types it.
    for has_code in [false, true] {
        assert!(!is_held(cx));
        app.paste_and_ask_for_a_code(cx);
        assert!(is_held(cx));
        if has_code {
            cx.run_until_parked();
            assert_eq!(app.page(cx), Page::Code);
            assert!(is_held(cx));
        }
        cx.update(|cx| lock_all(LockReason::Session, cx));
        cx.run_until_parked();
        assert_eq!(app.page(cx), Page::Link);
        microsoft.still_typing.set(0);
        app.wait(60, cx);
        assert_eq!(microsoft.asked_for("token"), 0, "nobody asks on");
        assert!(!app.has_token(cx));
    }
}

/// Going the same way again after a lock leads to the same number of
/// questions. The ones from before are late all the same.
#[gpui::test]
fn what_was_asked_before_a_lock_has_no_answer_after_it(cx: &mut TestAppContext) {
    let microsoft = microsoft("again", 500);
    microsoft.still_typing.set(u32::MAX);
    let app = bench(cx);
    app.paste_and_ask_for_a_code(cx);
    cx.run_until_parked();
    cx.update(|cx| lock_all(LockReason::Session, cx));
    app.paste_and_ask_for_a_code(cx);
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::Code);
    assert_eq!(microsoft.asked_for("devicecode"), 2);
    app.wait(5, cx);
    assert_eq!(microsoft.asked_for("token"), 1, "only the new sign-in asks");

    // The answer to the first request for a code comes after the lock.
    cx.update(|cx| lock_all(LockReason::Session, cx));
    app.paste_and_ask_for_a_code(cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    app.act(cx, |join| {
        join.type_link(LINK);
        join.link_done()
    });
    app.act(cx, |join| {
        join.browser_says_no();
        None
    });
    cx.run_until_parked();
    assert_eq!(app.page(cx), Page::SignIn, "nobody asked for a code");
}

#[gpui::test]
fn a_download_that_something_else_ended_is_no_vault(cx: &mut TestAppContext) {
    let _keychain = tokens::fake::empty();
    let _microsoft = microsoft("ended", 200);
    let app = bench(cx);
    app.up_to_the_facts(cx);
    app.act(cx, Join::take);
    // Such as another way to a vault, in the main window.
    app.state.update(cx, |state, cx| state.stop_fetching(cx));
    cx.run_until_parked();
    assert!(app.joined.borrow().is_empty());
    assert!(!copy_of("ended").exists());
    assert_eq!((app.page(cx), app.trouble(cx)), (Page::Found, None));
    assert!(!app.is_waiting(cx), "it can be pressed again");

    app.act(cx, Join::take);
    cx.run_until_parked();
    assert_eq!(*app.joined.borrow(), [copy_of("ended")]);
}

#[gpui::test]
fn a_code_ends_on_time_however_slowly_microsoft_wants_to_be_asked(cx: &mut TestAppContext) {
    let microsoft = microsoft("slow", 500);
    microsoft.still_typing.set(u32::MAX);
    microsoft.slow_down.set(true);
    let app = bench(cx);
    app.paste_and_ask_for_a_code(cx);
    cx.run_until_parked();
    // The real clock goes on a little meanwhile, so it ends a bit earlier.
    for _ in 0..179 {
        assert_eq!(app.trouble(cx), None);
        app.wait(5, cx);
    }
    app.wait(5, cx);
    assert_eq!(app.page(cx), Page::Code);
    assert_eq!(app.trouble(cx), Some(Stop::CodeExpired));
    // After 5, 15, 30, 50 seconds and so on, and once more at the end.
    assert_eq!(microsoft.asked_for("token"), 19);
}

#[gpui::test]
fn a_new_code_does_not_wait_for_the_old_one(cx: &mut TestAppContext) {
    let microsoft = microsoft("anew", 500);
    microsoft.still_typing.set(u32::MAX);
    let app = bench(cx);
    app.paste_and_ask_for_a_code(cx);
    cx.run_until_parked();
    app.act(cx, Join::sign_in);
    cx.run_until_parked();
    assert_eq!((app.page(cx), app.trouble(cx)), (Page::Code, None));
    assert_eq!(microsoft.asked_for("devicecode"), 2);
    app.wait(5, cx);
    assert_eq!(microsoft.asked_for("token"), 1, "only about the new one");
}
