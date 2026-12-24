//! Both directions with 0.9.6 on the same Mac, and what is left when macOS or
//! Microsoft says no. All settings of a test process lie in one folder, so each
//! test has addresses and accounts of its own.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use super::super::http::fake::{self, Asked, Serving};
use super::super::service::{self, ConnectResult};
use super::super::tokens::fake::{Keychain, Odd};
use super::*;
use crate::ui::windows::panel::tests::run_in_own_home;

/// Microsoft, for the accounts of one test. The refresh tokens of the account
/// `work` are `work-1`, `work-2` and so on, and an access token is the id it
/// was given out for.
struct Microsoft {
    test: &'static str,
    /// Accounts whose address is `other@...` and not `me@...`.
    elsewhere: RefCell<HashSet<String>>,
    /// Refresh tokens that are of no use any more.
    run_out: RefCell<HashSet<String>>,
    /// The ids that the file answers.
    lets_in: RefCell<HashSet<String>>,
    /// Whether every answer brings a new refresh token.
    gives_new: Cell<bool>,
    /// The last part of an address that gets no answer.
    is_down: Cell<Option<&'static str>>,
    /// Happens once, before `/me` is answered.
    meanwhile: RefCell<Option<Box<dyn FnOnce()>>>,
    asked: Cell<usize>,
}

const FILE: &str = "https://nordhafen.sharepoint.com/sites/Team/Shared%20Documents/v.kdbx";
const ORGANIZATION: &str = "nordhafen.onmicrosoft.com";

impl Microsoft {
    fn answer(&self, asked: &Asked) -> (u16, String) {
        self.asked.set(self.asked.get() + 1);
        let address = asked.url.split('?').next().unwrap();
        let last = address.rsplit('/').next().unwrap();
        if self.is_down.get() == Some(last) {
            return (503, "{}".into());
        }
        if last == "token" {
            let form = url::form_urlencoded::parse(asked.body.as_bytes());
            let mut sign_in = form.filter(|(name, _)| name == "refresh_token");
            let sign_in = sign_in.next().expect("a refresh token").1.into_owned();
            let at = address.split('/').nth(3).unwrap();
            return self.token(&sign_in, at);
        }
        let id = asked.headers["authorization"].to_str().unwrap();
        let id = id.strip_prefix("Bearer ").unwrap();
        if last == "me" {
            if let Some(meanwhile) = self.meanwhile.take() {
                meanwhile();
            }
            let name = if self.elsewhere.borrow().contains(id) {
                "other"
            } else {
                "me"
            };
            let test = self.test;
            return (
                200,
                format!(r#"{{"id": "{id}", "mail": "{name}@{test}.invalid"}}"#),
            );
        }
        assert!(address.ends_with("/drives/drive/items/file"), "{address}");
        if self.lets_in.borrow().contains(id) {
            (
                200,
                r#"{"id": "file", "eTag": "e", "name": "v.kdbx"}"#.into(),
            )
        } else {
            (404, "{}".into())
        }
    }

    /// A guest has a place at the organization and an id of its own there.
    fn token(&self, sign_in: &str, at: &str) -> (u16, String) {
        let (who, number) = sign_in.rsplit_once('-').unwrap();
        let is_guest = who.ends_with("guest");
        let has_run_out = self.run_out.borrow().contains(sign_in);
        if has_run_out || (at != "common" && !is_guest) {
            return (400, r#"{"error": "invalid_grant"}"#.into());
        }
        let id = if at == "common" { who } else { "at-nordhafen" };
        let number: usize = number.parse().unwrap();
        let next = number + usize::from(self.gives_new.get());
        let token = format!(
            r#"{{"access_token": "{id}", "refresh_token": "{who}-{next}", "expires_in": 3600}}"#
        );
        (200, token)
    }
}

struct Bench {
    microsoft: Rc<Microsoft>,
    keychain: Rc<Keychain>,
    folder: tempfile::TempDir,
    _server: Serving,
}

/// `test` is the name of the test, for addresses that no other one has.
fn bench(test: &'static str) -> Bench {
    let microsoft = Rc::new(Microsoft {
        test,
        elsewhere: RefCell::default(),
        run_out: RefCell::default(),
        lets_in: RefCell::default(),
        gives_new: Cell::default(),
        is_down: Cell::default(),
        meanwhile: RefCell::default(),
        asked: Cell::default(),
    });
    let here = microsoft.clone();
    Bench {
        microsoft,
        keychain: tokens::fake::empty(),
        folder: tempfile::tempdir().unwrap(),
        _server: fake::serve(move |asked| here.answer(asked)),
    }
}

impl Bench {
    fn me(&self) -> String {
        format!("me@{}.invalid", self.microsoft.test)
    }

    fn other(&self) -> String {
        format!("other@{}.invalid", self.microsoft.test)
    }

    /// An id that only this test has.
    fn id(&self, who: &str) -> String {
        format!("{}-{who}", self.microsoft.test)
    }

    fn sign_in(&self, who: &str, number: usize) -> String {
        format!("{}-{number}", self.id(who))
    }

    fn path(&self, vault: &str) -> PathBuf {
        self.folder.path().join(format!("{vault}.kdbx"))
    }

    /// Settings with the account `who`, or without any id.
    fn settings(&self, vault: &str, who: Option<&str>) -> SyncConfig {
        SyncConfig {
            provider: SyncProvider::SharePoint,
            account_id: who.map(|who| AccountId::new(&self.id(who)).unwrap()),
            account_email: self.me(),
            drive_id: "drive".into(),
            item_id: "file".into(),
            remote_url: FILE.into(),
            remote_bookmark: None,
            ..SyncConfig::new_icloud(self.path(vault), "/".into(), String::new(), "e".into())
        }
    }

    fn has(&self, vault: &str, who: Option<&str>) -> SyncConfig {
        let settings = self.settings(vault, who);
        config::save(&settings).unwrap();
        settings
    }

    fn on_disk(&self, vault: &str) -> Option<SyncConfig> {
        config::load(&self.path(vault)).unwrap()
    }

    fn noted(&self, vault: &str) -> Option<AccountId> {
        self.on_disk(vault).expect("settings").account_id
    }

    fn put(&self, name: &str, who: &str, number: usize) {
        self.keychain.put(name, &self.sign_in(who, number));
    }

    fn runs_out(&self, who: &str, number: usize) {
        let sign_in = self.sign_in(who, number);
        self.microsoft.run_out.borrow_mut().insert(sign_in);
    }

    fn lets_in(&self, id: &str) {
        self.microsoft.lets_in.borrow_mut().insert(id.to_owned());
    }

    /// What lies in the keychain: `(name, sign-in)`.
    fn entries<const N: usize>(&self, expected: [(String, String); N]) {
        let mut expected = expected.to_vec();
        expected.sort();
        assert_eq!(self.keychain.entries(), expected);
    }

    /// Something is in the way of the settings of this vault, so that they
    /// cannot be written. Gives back what it is.
    fn blocks_settings(&self, vault: &str) -> PathBuf {
        let settings = config::config_path_for(&self.path(vault)).unwrap();
        let ending = format!("json.{}.tmp", std::process::id());
        let in_the_way = settings.with_extension(ending);
        std::fs::create_dir(&in_the_way).unwrap();
        in_the_way
    }

    /// Whose access token an unlocked vault gets, as the app does it.
    fn unlock(&self, vault: &str) -> Result<String, ServiceError> {
        let mut config = self.on_disk(vault).expect("settings");
        let token = service::restore_provider_in_app(&mut config)?;
        config::save(&config).unwrap();
        Ok(token.access_token)
    }

    /// Somebody signs in as `who` and picks the file.
    fn connect(&self, vault: &str, who: &str, number: usize) -> Result<(), ServiceError> {
        let config = self.settings(vault, Some(who));
        let result = ConnectResult {
            spare: Spare::ask(&config),
            access_token: self.new_token(who, number),
            remote_bytes: b"a vault".to_vec(),
            config,
        };
        service::persist_connect_picked(&result)
    }

    fn new_token(&self, who: &str, number: usize) -> AccessToken {
        AccessToken {
            access_token: self.id(who),
            refresh_token: self.sign_in(who, number),
            ..AccessToken::provider_placeholder()
        }
    }

    fn sign_in_again(
        &self,
        config: &SyncConfig,
        token: AccessToken,
    ) -> Result<SyncConfig, ServiceError> {
        let again = service::prepare_reconnect_rebind(config.clone(), token)?;
        service::persist_reconnect_rebind(&again)
    }
}

/// 0.9.6, as far as it touches what is kept on this Mac. It knows only the
/// address, asks Microsoft without an organization, and drops what it does not
/// know from the settings whenever it writes them.
mod old {
    use super::*;

    fn writes(config: &SyncConfig) {
        let mut json = serde_json::to_value(config).unwrap();
        let known = json.as_object_mut().unwrap();
        known.remove("account_id");
        known.remove("tenant");
        let text = serde_json::to_vec(&json).unwrap();
        std::fs::write(config::config_path_for(&config.local_path).unwrap(), text).unwrap();
    }

    pub fn unlock(app: &Bench, vault: &str) -> Option<String> {
        let config = app.on_disk(vault)?;
        let before = app.keychain.read(&config.account_email).unwrap()?;
        let token = auth::refresh(&before, None).ok()?;
        app.keychain
            .put(&config.account_email, &token.refresh_token);
        writes(&config);
        Some(token.access_token)
    }

    pub fn sign_in_again(app: &Bench, vault: &str, who: &str, number: usize) {
        let config = app.on_disk(vault).expect("settings");
        app.put(&config.account_email, who, number);
        writes(&config);
    }
}

#[test]
fn nobody_signs_in_again_because_of_the_update_or_the_way_back() {
    let app = bench("both-ways");
    let (me, work) = (app.me(), app.id("work"));
    app.lets_in(&work);
    app.has("vault", None);
    app.put(&me, "work", 1);

    assert_eq!(app.unlock("vault").unwrap(), work);
    assert_eq!(app.noted("vault").unwrap().as_str(), work);
    let sign_in = || app.sign_in("work", 1);
    app.entries([(me.clone(), sign_in()), (work.clone(), sign_in())]);

    // From now on Microsoft gives out a new one each time.
    app.microsoft.gives_new.set(true);
    assert_eq!(app.unlock("vault").unwrap(), work);
    let sign_in = || app.sign_in("work", 2);
    app.entries([(me.clone(), sign_in()), (work.clone(), sign_in())]);

    assert_eq!(old::unlock(&app, "vault").unwrap(), work);
    assert_eq!(app.noted("vault"), None, "0.9.6 does not know it");
    assert_eq!(app.unlock("vault").unwrap(), work);
    assert_eq!(app.noted("vault").unwrap().as_str(), work);
    assert_eq!(app.unlock("vault").unwrap(), work);
    assert_eq!(old::unlock(&app, "vault").unwrap(), work);
}

/// macOS asks whenever a program reads an entry that another one has made. So
/// the command line makes none, and notes nothing.
#[test]
fn the_command_line_leaves_that_to_the_app() {
    let app = bench("command-line");
    app.lets_in(&app.id("work"));
    let before = app.has("vault", None);
    app.put(&app.me(), "work", 1);
    app.microsoft.gives_new.set(true);
    let mut config = before.clone();
    let token = service::restore_provider(&mut config).unwrap();
    assert_eq!(token.access_token, app.id("work"));
    assert_eq!(
        (app.on_disk("vault"), config),
        (Some(before.clone()), before)
    );
    app.entries([(app.me(), app.sign_in("work", 2))]);
}

/// The id is noted only for an account that the file answers, and only with an
/// answer. Until then the vault syncs as before.
#[test]
fn without_an_answer_everything_goes_on_as_before() {
    let app = bench("no-answer");
    let (me, work) = (app.me(), app.id("work"));
    let before = app.has("vault", None);
    app.put(&me, "work", 1);
    let nothing_new = |why: &str| {
        assert_eq!(app.unlock("vault").unwrap(), work, "{why}");
        assert_eq!(app.on_disk("vault"), Some(before.clone()), "{why}");
        app.entries([(me.clone(), app.sign_in("work", 1))]);
    };
    nothing_new("the file does not know the account");
    app.lets_in(&work);
    for down in ["file", "me"] {
        app.microsoft.is_down.set(Some(down));
        nothing_new(down);
    }
    app.microsoft.is_down.set(None);
    app.keychain.set_odd(&work, Some(Odd::Refuses));
    nothing_new("macOS takes no new entry");
    app.keychain.set_odd(&work, None);
    let in_the_way = app.blocks_settings("vault");
    let mut config = before.clone();
    service::restore_provider_in_app(&mut config).unwrap();
    assert_eq!(config, before);
    app.entries([(me.clone(), app.sign_in("work", 1))]);
    std::fs::remove_dir(in_the_way).unwrap();

    // Disconnected while Microsoft was asked.
    let path = app.path("vault");
    *app.microsoft.meanwhile.borrow_mut() = Some(Box::new(move || {
        service::disconnect(&path).unwrap();
    }));
    let mut config = before.clone();
    service::restore_provider_in_app(&mut config).unwrap();
    assert_eq!((config.account_id, app.on_disk("vault")), (None, None));
    app.entries([]);
}

/// Somebody signed in again with 0.9.6, or the entry is gone. What lies under
/// the address counts, but only for the same account.
#[test]
fn a_newer_sign_in_under_the_address_counts_for_its_own_account() {
    let app = bench("newer");
    let (me, work) = (app.me(), app.id("work"));
    app.lets_in(&work);
    app.has("vault", Some("work"));
    app.put(&work, "work", 1);
    app.put(&me, "work", 1);
    app.runs_out("work", 1);
    let has_run_out = |answer: Result<String, ServiceError>| {
        let error = answer.expect_err("somebody has to sign in");
        assert!(
            matches!(error, ServiceError::Auth(AuthError::InvalidGrant(_))),
            "{error}"
        );
    };
    has_run_out(app.unlock("vault"));

    app.put(&me, "private", 1);
    has_run_out(app.unlock("vault"));
    let of = |who, number| app.sign_in(who, number);
    app.entries([
        (me.clone(), of("private", 1)),
        (work.clone(), of("work", 1)),
    ]);

    // Nobody knows whose it is, and that is no reason to sign in again.
    app.microsoft.is_down.set(Some("me"));
    let error = app.unlock("vault").unwrap_err();
    assert!(matches!(error, ServiceError::Graph(_)), "{error}");
    app.microsoft.is_down.set(None);

    old::sign_in_again(&app, "vault", "work", 5);
    config::save(&app.settings("vault", Some("work"))).unwrap();
    app.microsoft.gives_new.set(true);
    assert_eq!(app.unlock("vault").unwrap(), work);
    app.entries([(me.clone(), of("work", 6)), (work.clone(), of("work", 6))]);

    app.microsoft.gives_new.set(false);
    app.keychain.forget(&work);
    assert_eq!(app.unlock("vault").unwrap(), work);
    app.entries([(me, of("work", 6)), (work, of("work", 6))]);
}

/// A new refresh token takes the place of the one it was given out for, and of
/// nothing else.
#[test]
fn a_new_token_replaces_only_the_one_it_came_for() {
    let app = bench("replaces");
    let (me, work) = (app.me(), app.id("work"));
    let config = app.has("vault", Some("work"));
    let secret = |number| Zeroizing::new(app.sign_in("work", number));
    let of = |who, number| app.sign_in(who, number);
    let keep = |was: Option<usize>, used: usize, new: usize| {
        let was = was.map(&secret);
        keep(
            &config,
            was.as_ref(),
            &secret(used),
            &app.sign_in("work", new),
        )
        .unwrap();
    };
    app.put(&work, "work", 1);
    app.put(&me, "work", 1);
    keep(Some(1), 1, 2);
    app.entries([(me.clone(), of("work", 2)), (work.clone(), of("work", 2))]);

    app.put(&me, "private", 7);
    keep(Some(2), 2, 3);
    let left_alone = || (me.clone(), of("private", 7));
    app.entries([left_alone(), (work.clone(), of("work", 3))]);

    // Somebody has signed in again meanwhile.
    keep(Some(2), 2, 4);
    app.entries([left_alone(), (work.clone(), of("work", 3))]);

    // 0.9.6 does without the new one if macOS says so.
    app.put(&me, "work", 3);
    app.keychain.set_odd(&me, Some(Odd::Refuses));
    keep(Some(3), 3, 4);
    app.entries([(me.clone(), of("work", 3)), (work.clone(), of("work", 4))]);
    app.keychain.set_odd(&me, None);

    // Disconnected meanwhile. An empty place looks as it did before then.
    service::disconnect(&config.local_path).unwrap();
    keep(Some(4), 4, 5);
    keep(None, 3, 5);
    app.entries([]);
}

#[test]
fn a_private_and_a_work_account_can_have_the_same_address() {
    let app = bench("same-address");
    let (me, work, private) = (app.me(), app.id("work"), app.id("private"));
    app.connect("at-work", "work", 1).unwrap();
    app.connect("at-home", "private", 1).unwrap();
    app.connect("also-at-work", "work", 2).unwrap();
    let of = |who, number| app.sign_in(who, number);
    app.entries([
        // The first one has it, and the last one is the same account.
        (me.clone(), of("work", 2)),
        (work.clone(), of("work", 2)),
        (private.clone(), of("private", 1)),
    ]);
    for (vault, id) in [
        ("at-work", &work),
        ("at-home", &private),
        ("also-at-work", &work),
    ] {
        assert_eq!(app.unlock(vault).unwrap(), *id);
    }

    let gone = |vault| service::disconnect(&app.path(vault)).unwrap();
    gone("also-at-work");
    assert_eq!(app.keychain.entries().len(), 3, "a vault still needs each");
    // The entry under the address had the sign-in that goes now.
    gone("at-work");
    app.entries([(me, of("private", 1)), (private.clone(), of("private", 1))]);
    assert_eq!(app.unlock("at-home").unwrap(), private);
    gone("at-home");
    app.entries([]);
}

/// What lies under the address when a new sign-in comes: it goes if nobody
/// loses anything, and only if it is still what Microsoft was asked about.
#[test]
fn a_new_sign_in_leaves_somebody_elses_alone() {
    let app = bench("alone");
    let (me, work) = (app.me(), app.id("work"));
    let new = app.settings("new", Some("work"));
    let of = |who, number| app.sign_in(who, number);
    let after = |spare: &Spare| {
        put(&new, None, &[], &of("work", 9), spare).unwrap();
        assert_eq!(app.keychain.read(&work).unwrap(), Some(of("work", 9)));
        app.keychain.forget(&work);
        app.keychain.read(&me).unwrap().unwrap()
    };

    // Nobody needs it, so nobody has to be asked.
    app.put(&me, "private", 1);
    let spare = Spare::ask(&new);
    assert_eq!(app.microsoft.asked.get(), 0);
    assert_eq!(after(&spare), of("work", 9));

    // Now a vault with the same address does.
    app.has("old", None);
    app.put(&me, "private", 1);
    assert_eq!(after(&Spare::ask(&new)), of("private", 1));
    app.microsoft.is_down.set(Some("token"));
    assert_eq!(after(&Spare::ask(&new)), of("private", 1));
    app.microsoft.is_down.set(None);
    app.runs_out("private", 1);
    let spare = Spare::ask(&new);
    app.put(&me, "private", 2);
    assert_eq!(after(&spare), of("private", 2), "a newer one");
    app.put(&me, "private", 1);
    assert_eq!(after(&spare), of("work", 9));
    app.put(&me, "work", 3);
    assert_eq!(after(&Spare::ask(&new)), of("work", 9), "the same account");

    // Of the same person, but a guest is an account of its own there.
    let guest = SyncConfig {
        tenant: Some(ORGANIZATION.into()),
        ..new.clone()
    };
    app.put(&me, "work", 3);
    assert!(Spare::ask(&guest).0.is_none());
    app.put(&me, "guest", 3);
    assert!(Spare::ask(&guest).0.is_none());
    let mut guest = guest;
    guest.account_id = AccountId::new("at-nordhafen");
    assert!(Spare::ask(&guest).0.is_some());
}

#[test]
fn signing_in_again_takes_only_the_account_it_was() {
    let app = bench("again");
    let (me, work) = (app.me(), app.id("work"));
    let of = |who, number| app.sign_in(who, number);
    app.microsoft.elsewhere.borrow_mut().insert(app.id("boss"));
    app.put(&me, "work", 1);
    app.runs_out("work", 1);
    let refused = |config: &SyncConfig, who: &str| {
        let before = (app.keychain.entries(), app.on_disk("vault"));
        let again = app.sign_in_again(config, app.new_token(who, 2));
        assert_eq!((app.keychain.entries(), app.on_disk("vault")), before);
        again.expect_err("another account").to_string()
    };

    // Without an id the address has to be the same, and the file has to answer.
    let config = app.has("vault", None);
    app.lets_in(&app.id("boss"));
    assert!(refused(&config, "boss").contains(&format!("connected to {me}")));
    assert!(refused(&config, "private").contains("cannot open the file"));
    app.lets_in(&work);
    let now = app
        .sign_in_again(&config, app.new_token("work", 2))
        .unwrap();
    assert_eq!(app.on_disk("vault"), Some(now.clone()));
    assert_eq!(now.account_id, AccountId::new(&work));
    app.entries([(me.clone(), of("work", 2)), (work.clone(), of("work", 2))]);

    // With one, only that counts.
    app.lets_in(&app.id("private"));
    assert!(refused(&now, "boss").contains(&format!("connected to {me}")));
    assert!(refused(&now, "private").contains("has the same address"));

    // Its address is another one by now. The old entry leads nowhere.
    app.microsoft.elsewhere.borrow_mut().insert(work.clone());
    let moved = app.sign_in_again(&now, app.new_token("work", 3)).unwrap();
    assert_eq!(moved.account_email, app.other());
    app.entries([(app.other(), of("work", 3)), (work, of("work", 3))]);
}

/// A sync can write the settings while somebody signs in, and somebody can
/// disconnect the vault.
#[test]
fn a_new_sign_in_goes_into_the_settings_as_they_are_then() {
    let app = bench("as-they-are");
    let (me, work) = (app.me(), app.id("work"));
    let config = app.has("vault", Some("work"));
    let sign_in = |number| {
        service::prepare_reconnect_rebind(config.clone(), app.new_token("work", number)).unwrap()
    };
    let again = sign_in(1);
    let synced = SyncConfig {
        last_etag: "newer".into(),
        ..config.clone()
    };
    config::save(&synced).unwrap();
    let before = lock::holds();
    let now = service::persist_reconnect_rebind(&again).unwrap();
    assert_eq!(lock::holds() - before, 1, "the sign-in and the settings");
    assert_eq!(now.last_etag, "newer");
    assert_eq!(app.on_disk("vault"), Some(now));
    let of = |number| app.sign_in("work", number);
    app.entries([(me, of(1)), (work.clone(), of(1))]);

    // macOS takes no sign-in: the settings are as before.
    let again = sign_in(2);
    app.keychain.set_odd(&work, Some(Odd::Refuses));
    let before = (app.keychain.entries(), app.on_disk("vault"));
    assert!(service::persist_reconnect_rebind(&again).is_err());
    assert_eq!((app.keychain.entries(), app.on_disk("vault")), before);
    app.keychain.set_odd(&work, None);
    let in_the_way = app.blocks_settings("vault");
    assert!(service::persist_reconnect_rebind(&again).is_err());
    assert_eq!((app.keychain.entries(), app.on_disk("vault")), before);
    std::fs::remove_dir(in_the_way).unwrap();

    service::disconnect(&config.local_path).unwrap();
    let error = service::persist_reconnect_rebind(&again).unwrap_err();
    assert!(matches!(error, ServiceError::SettingsChanged), "{error}");
    app.entries([]);
    assert_eq!(app.on_disk("vault"), None);
}

/// 0.9.6 drops the organization, and then cannot sync the vault itself. The
/// address of the file says which one it was.
#[test]
fn a_guest_finds_back_to_the_organization() {
    let app = bench("guest");
    let me = app.me();
    app.lets_in("at-nordhafen");
    app.has("vault", None);
    app.put(&me, "guest", 1);
    assert_eq!(app.unlock("vault").unwrap(), "at-nordhafen");
    let now = app.on_disk("vault").unwrap();
    assert_eq!(now.tenant.as_deref(), Some(ORGANIZATION));
    assert_eq!(now.account_id, AccountId::new("at-nordhafen"));
    assert_eq!(app.unlock("vault").unwrap(), "at-nordhafen");

    // Signing in again asks at no organization either, if the settings name
    // none.
    old::sign_in_again(&app, "vault", "guest", 2);
    let config = app.on_disk("vault").unwrap();
    assert_eq!(config.tenant, None);
    let now = app
        .sign_in_again(&config, app.new_token("guest", 3))
        .unwrap();
    assert_eq!(now.tenant.as_deref(), Some(ORGANIZATION));
    assert_eq!(app.unlock("vault").unwrap(), "at-nordhafen");
    service::disconnect(&app.path("vault")).unwrap();
}

/// Somebody deleted the copy and joins the vault again with another account.
/// The sign-in of the first one leads nowhere then.
#[test]
fn the_same_place_with_another_account_takes_the_old_sign_in_along() {
    let app = bench("same-place");
    let (me, work, private) = (app.me(), app.id("work"), app.id("private"));
    let of = |who, number| app.sign_in(who, number);
    app.connect("vault", "private", 1).unwrap();
    let place = app.path("vault");
    std::fs::remove_file(&place).unwrap();
    for odd in [Odd::Refuses, Odd::Keeps] {
        let before = (app.keychain.entries(), app.on_disk("vault"));
        app.keychain.set_odd(&private, Some(odd));
        assert!(app.connect("vault", "work", 1).is_err());
        assert_eq!((app.keychain.entries(), app.on_disk("vault")), before);
        assert!(!place.exists());
        app.keychain.set_odd(&private, None);
    }
    app.connect("vault", "work", 1).unwrap();
    app.entries([(me.clone(), of("work", 1)), (work.clone(), of("work", 1))]);
    assert_eq!(app.noted("vault"), AccountId::new(&work));

    // The same from settings that 0.9.6 has written.
    std::fs::remove_file(&place).unwrap();
    app.has("vault", None);
    app.keychain.forget(&work);
    app.connect("vault", "private", 2).unwrap();
    app.entries([(me, of("private", 2)), (private, of("private", 2))]);
}

/// The sign-in goes first. As long as macOS keeps it, the settings lead to it,
/// and the same can be asked for once more.
#[test]
fn disconnecting_can_be_repeated() {
    let app = bench("repeated");
    let (me, work) = (app.me(), app.id("work"));
    let of = |number| app.sign_in("work", number);
    let vault = app.path("vault");
    for refuses in [&me, &work] {
        for odd in [Odd::Refuses, Odd::Keeps] {
            let settings = app.has("vault", Some("work"));
            app.put(&me, "work", 1);
            app.put(&work, "work", 1);
            app.keychain.set_odd(refuses, Some(odd));
            let error = service::disconnect(&vault).unwrap_err();
            assert!(matches!(error, ServiceError::Tokens(_)), "{error}");
            assert_eq!(app.on_disk("vault"), Some(settings));
            assert_eq!(app.keychain.read(&work).unwrap(), Some(of(1)));
            assert_eq!(app.unlock("vault").unwrap(), work, "it goes on syncing");

            app.keychain.set_odd(refuses, None);
            let (holds, reads) = (lock::holds(), app.keychain.reads());
            service::disconnect(&vault).unwrap();
            assert_eq!(lock::holds() - holds, 1);
            assert_eq!(app.keychain.reads(), reads, "macOS could ask for each");
            assert_eq!(app.on_disk("vault"), None);
            app.entries([]);
        }
    }
    service::disconnect(&vault).unwrap();
}

/// Damaged settings name no account and go alone. If those of another vault
/// cannot be read, nobody knows who needs the sign-in.
#[test]
fn settings_that_cannot_be_read_delete_no_sign_in() {
    let app = bench("unread");
    let (me, work) = (app.me(), app.id("work"));
    app.put(&me, "work", 1);
    app.put(&work, "work", 1);
    app.has("damaged", Some("work"));
    let damaged = config::config_path_for(&app.path("damaged")).unwrap();
    for text in [&b"{ no"[..], &[0xff, 0xfe]] {
        std::fs::write(&damaged, text).unwrap();
        service::disconnect(&app.path("damaged")).unwrap();
        assert!(!damaged.exists());
    }
    assert_eq!(app.keychain.entries().len(), 2);
}

#[test]
fn nothing_is_deleted_as_long_as_nobody_knows_who_needs_it() {
    let test = "nothing_is_deleted_as_long_as_nobody_knows_who_needs_it";
    if !run_in_own_home(module_path!(), test) {
        return;
    }
    let app = bench("unknown");
    let settings = app.has("vault", Some("work"));
    app.put(&app.id("work"), "work", 1);
    let unread = config::ensure_dir().unwrap().join("another.json");
    std::fs::create_dir(&unread).unwrap();
    let error = service::disconnect(&app.path("vault")).unwrap_err();
    assert!(matches!(error, ServiceError::Config(_)), "{error}");
    assert!(app.connect("new", "private", 1).is_err());
    assert!(!app.path("new").exists());
    assert_eq!(app.on_disk("vault"), Some(settings));
    assert_eq!(app.keychain.entries().len(), 1);
    std::fs::remove_dir(&unread).unwrap();
    service::disconnect(&app.path("vault")).unwrap();
    app.entries([]);
}

/// iCloud Drive has no sign-in, and an empty name would find any entry.
#[test]
fn settings_without_an_account_lead_to_no_entry() {
    let app = bench("nobody");
    app.put("", "somebody", 1);
    let mut config = app.settings("vault", Some("work"));
    assert!(its_entry(&config).is_some());
    config.account_id = None;
    config.account_email.clear();
    assert_eq!((its_entry(&config), by_address(&config)), (None, None));
    let answer = ensure_fresh(
        &config,
        AccessToken {
            expires_at: std::time::SystemTime::UNIX_EPOCH,
            ..AccessToken::provider_placeholder()
        },
    );
    assert!(answer.is_err());
    let icloud = SyncConfig {
        provider: SyncProvider::ICloudDrive,
        ..app.settings("vault", Some("work"))
    };
    assert_eq!((its_entry(&icloud), by_address(&icloud)), (None, None));
    put(&icloud, None, &[], "", &Spare::default()).unwrap();
    let_go(&icloud, &[]).unwrap();
    let_go(&config, &[]).unwrap();
    assert_eq!(app.keychain.entries().len(), 1);
}
