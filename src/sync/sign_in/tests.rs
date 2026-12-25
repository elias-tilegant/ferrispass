//! Both directions with 0.9.6 on the same Mac, and what is left when macOS or
//! Microsoft says no. All settings of a test process lie in one folder, so each
//! test has addresses and accounts of its own.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use super::super::http::fake::{self, Asked, Serving};
use super::super::service::{self, ConnectResult, StillConnected};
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
    /// The last part of an address that has a trouble, and which: a status, or 0
    /// for no answer.
    is_down: Cell<Option<(&'static str, u16)>>,
    /// Happens once, before `/me` is answered.
    meanwhile: RefCell<Option<Box<dyn FnOnce()>>>,
    /// Happens each time before it says that a sign-in has run out.
    before_it_refuses: RefCell<Box<dyn FnMut()>>,
}

const FILE: &str = "https://nordhafen.sharepoint.com/sites/Team/Shared%20Documents/v.kdbx";
const ORGANIZATION: &str = "nordhafen.onmicrosoft.com";

impl Microsoft {
    fn answer(&self, asked: &Asked) -> (u16, String) {
        let address = asked.url.split('?').next().unwrap();
        let last = address.rsplit('/').next().unwrap();
        if let Some((_, status)) = self.is_down.get().filter(|(down, _)| *down == last) {
            return (status, "{}".into());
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
        if has_run_out {
            self.before_it_refuses.borrow_mut()();
        }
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
        before_it_refuses: RefCell::new(Box::new(|| {})),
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
        config::write_unlocked(&settings).unwrap();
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
        let result = ConnectResult {
            config: self.settings(vault, Some(who)),
            access_token: self.new_token(who, number),
            remote_bytes: b"a vault".to_vec(),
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

    pub fn connect(app: &Bench, vault: &str, who: &str, number: usize) {
        app.put(&app.me(), who, number);
        writes(&app.settings(vault, None));
    }

    pub fn disconnect(app: &Bench, vault: &str) {
        config::delete(&app.path(vault)).unwrap();
        let others = config::others_than(&app.path(vault)).unwrap();
        if !others.iter().any(|it| it.account_email == app.me()) {
            app.keychain.forget(&app.me());
        }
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
    let of = |number| app.sign_in("work", number);
    let entries = |of_old, own| app.entries([(me.clone(), of(of_old)), (work.clone(), of(own))]);
    entries(1, 1);

    // From now on Microsoft gives out a new one each time. What 0.9.6 has left
    // stays as it is.
    app.microsoft.gives_new.set(true);
    assert_eq!(app.unlock("vault").unwrap(), work);
    entries(1, 2);

    assert_eq!(old::unlock(&app, "vault").unwrap(), work);
    entries(2, 2);
    assert_eq!(app.noted("vault"), None, "0.9.6 does not know it");
    assert_eq!(app.unlock("vault").unwrap(), work);
    assert_eq!(app.noted("vault").unwrap().as_str(), work);
    // Without an id in the settings it was the entry of the vault once more.
    entries(3, 3);
    assert_eq!(app.unlock("vault").unwrap(), work);
    entries(3, 4);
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
        app.microsoft.is_down.set(Some((down, 503)));
        nothing_new(down);
    }
    app.microsoft.is_down.set(None);
    app.keychain.set_odd(&work, Some(Odd::Refuses));
    nothing_new("macOS takes no new entry");
    app.keychain.set_odd(&work, None);
    app.put(&work, "work", 0);
    let in_the_way = app.blocks_settings("vault");
    let mut config = before.clone();
    service::restore_provider_in_app(&mut config).unwrap();
    assert_eq!(config, before);
    let older = (work.clone(), app.sign_in("work", 0));
    app.entries([(me.clone(), app.sign_in("work", 1)), older]);
    app.keychain.forget(&work);
    std::fs::remove_dir(in_the_way).unwrap();

    // Another account signed in with 0.9.6 while Microsoft was asked.
    let (keychain, address) = (app.keychain.clone(), me.clone());
    let private = app.sign_in("private", 1);
    let theirs = private.clone();
    *app.microsoft.meanwhile.borrow_mut() = Some(Box::new(move || {
        keychain.put(&address, &theirs);
    }));
    app.unlock("vault").unwrap();
    assert_eq!(app.on_disk("vault"), Some(before.clone()));
    app.entries([(me.clone(), private)]);
    app.put(&me, "work", 1);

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

    // What is wrong with that entry is not what is wrong with the vault. Only
    // without a network nobody knows yet.
    app.microsoft.is_down.set(Some(("me", 503)));
    has_run_out(app.unlock("vault"));
    app.microsoft.is_down.set(Some(("me", 0)));
    let error = app.unlock("vault").unwrap_err();
    assert!(error.is_network(), "{error}");
    app.microsoft.is_down.set(None);

    old::sign_in_again(&app, "vault", "work", 5);
    app.has("vault", Some("work"));
    app.microsoft.gives_new.set(true);
    assert_eq!(app.unlock("vault").unwrap(), work);
    app.entries([(me.clone(), of("work", 5)), (work.clone(), of("work", 6))]);

    // Without an entry of its own the vault syncs, and none is made: the
    // command line comes here too.
    app.keychain.forget(&work);
    assert_eq!(app.unlock("vault").unwrap(), work);
    app.entries([(me, of("work", 5))]);
}

/// A new refresh token takes the place of the one it was given out for, and of
/// nothing else.
#[test]
fn a_new_token_replaces_only_the_one_it_came_for() {
    let app = bench("replaces");
    let (me, work) = (app.me(), app.id("work"));
    let config = app.has("vault", Some("work"));
    let of = |number| app.sign_in("work", number);
    let keep = |was: usize, new: usize| keep(&work, &Zeroizing::new(of(was)), &of(new)).unwrap();
    app.put(&work, "work", 1);
    app.put(&me, "work", 1);
    keep(1, 2);
    let entries = || app.entries([(me.clone(), of(1)), (work.clone(), of(2))]);
    entries();
    // Somebody has signed in again meanwhile.
    keep(1, 3);
    entries();
    // Disconnected meanwhile.
    service::disconnect(&config.local_path).unwrap();
    keep(2, 3);
    app.entries([]);
}

/// Whoever syncs writes down how that ended, in the settings it began with.
/// The app can have noted the account since then.
#[test]
fn a_copy_from_before_does_not_forget_the_account() {
    let app = bench("a-copy");
    app.lets_in("at-nordhafen");
    let copy = app.has("vault", None);
    app.put(&app.me(), "guest", 1);
    app.unlock("vault").unwrap();
    let synced = SyncConfig {
        last_etag: "newer".into(),
        ..copy
    };
    config::save(&synced).unwrap();
    let now = app.on_disk("vault").unwrap();
    assert_eq!(now.account_id, AccountId::new("at-nordhafen"));
    assert_eq!(now.tenant.as_deref(), Some(ORGANIZATION));
    assert_eq!(now.last_etag, "newer");

    // What is not of this sync says nothing about its account.
    let another = SyncConfig {
        item_id: "another".into(),
        ..synced
    };
    config::save(&another).unwrap();
    assert_eq!(app.on_disk("vault"), Some(another));
    app.has("vault", None);
    service::disconnect(&app.path("vault")).unwrap();
}

#[test]
fn a_private_and_a_work_account_can_have_the_same_address() {
    let app = bench("same-address");
    let (work, private) = (app.id("work"), app.id("private"));
    app.connect("at-work", "work", 1).unwrap();
    app.connect("at-home", "private", 1).unwrap();
    app.connect("also-at-work", "work", 2).unwrap();
    let of = |who, number| app.sign_in(who, number);
    let at_home = || (private.clone(), of("private", 1));
    app.entries([(work.clone(), of("work", 2)), at_home()]);
    for (vault, id) in [
        ("at-work", &work),
        ("at-home", &private),
        ("also-at-work", &work),
    ] {
        assert_eq!(app.unlock(vault).unwrap(), *id);
    }

    let gone = |vault| service::disconnect(&app.path(vault)).unwrap();
    gone("also-at-work");
    app.entries([(work.clone(), of("work", 2)), at_home()]);
    gone("at-work");
    app.entries([at_home()]);
    assert_eq!(app.unlock("at-home").unwrap(), private);
    gone("at-home");
    app.entries([]);
}

/// What 0.9.6 has under the address stays until the vault it was for goes. A
/// vault with an id only reads it, and a new sign-in is no exception.
#[test]
fn a_new_sign_in_leaves_the_one_of_the_old_version_alone() {
    let app = bench("alone");
    let me = app.me();
    app.lets_in(&app.id("work"));
    app.has("old", None);
    app.put(&me, "work", 1);
    app.runs_out("work", 1);
    app.connect("new", "private", 1).unwrap();
    let of = |who, number| (app.id(who), app.sign_in(who, number));
    let of_old = (me.clone(), app.sign_in("work", 1));
    app.entries([of_old.clone(), of("private", 1)]);
    let again = |vault, who, number| {
        let config = app.on_disk(vault).unwrap();
        app.sign_in_again(&config, app.new_token(who, number))
            .unwrap();
    };
    // It is not even read: macOS could ask about it, and "Deny" would keep
    // somebody from signing in.
    let before = app.keychain.reads();
    again("new", "private", 2);
    assert_eq!(app.keychain.reads() - before, 1);
    app.entries([of_old, of("private", 2)]);

    // Its own vault signs in again, and from then on it has an id.
    again("old", "work", 2);
    app.entries([of("work", 2), of("private", 2)]);
    for vault in ["old", "new"] {
        service::disconnect(&app.path(vault)).unwrap();
    }
}

/// What the page says about the sign-in is what happens to it.
#[test]
fn the_page_and_the_deletion_agree_on_who_needs_the_sign_in() {
    let app = bench("agree");
    let (me, work) = (app.me(), app.id("work"));
    // The vault that goes, the one that stays, and which entries of the first
    // one stay with it.
    let all: [(_, _, &[&str]); 8] = [
        (Some("work"), None, &[&me]),
        (Some("work"), Some("work"), &[&me, &work]),
        (Some("work"), Some("private"), &[]),
        (None, None, &[&me]),
        (None, Some("work"), &[]),
        // Its address is written in another way, or it has another one by now.
        (None, Some("ME"), &[]),
        (Some("work"), Some("ME"), &[]),
        (Some("work"), Some("moved"), &[&work]),
    ];
    for (gone, other, stays) in all {
        app.has("gone", gone);
        let mut stays_here = app.settings("other", other.filter(|other| *other != "ME"));
        match other {
            Some("ME") => stays_here.account_email = me.to_uppercase(),
            Some("moved") => {
                stays_here.account_email = app.other();
                stays_here.account_id = AccountId::new(&work);
            }
            _ => {}
        }
        config::write_unlocked(&stays_here).unwrap();
        app.put(&me, "work", 1);
        if gone.is_some() {
            app.put(&work, "work", 1);
        }
        let says = still_needed_by(&app.path("gone")).unwrap();
        let needed_by = (!stays.is_empty()).then(|| app.path("other"));
        assert_eq!(says, Some(needed_by.into_iter().collect()), "{other:?}");
        service::disconnect(&app.path("gone")).unwrap();
        let entries = app.keychain.entries();
        let names: Vec<_> = entries.iter().map(|(name, _)| name.as_str()).collect();
        let mut stays = stays.to_vec();
        stays.sort_unstable();
        assert_eq!(names, stays, "{gone:?} {other:?}");
        app.keychain.forget(&me);
        app.keychain.forget(&work);
    }
    assert_eq!(still_needed_by(&app.path("gone")).unwrap(), None);
    service::disconnect(&app.path("other")).unwrap();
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
    app.entries([(work.clone(), of("work", 2))]);

    // With one, only that counts.
    app.lets_in(&app.id("private"));
    assert!(refused(&now, "boss").contains(&format!("connected to {me}")));
    assert!(refused(&now, "private").contains("has the same address"));

    // Its address is another one by now.
    app.microsoft.elsewhere.borrow_mut().insert(work.clone());
    let moved = app.sign_in_again(&now, app.new_token("work", 3)).unwrap();
    assert_eq!(moved.account_email, app.other());
    app.entries([(work, of("work", 3))]);
}

/// Two vaults of one account ask at the same time, and somebody signs in again
/// before the second one hears that the old sign-in has run out.
#[test]
fn a_sync_that_began_with_the_old_sign_in_takes_the_new_one() {
    let app = bench("began-before");
    let work = app.id("work");
    app.lets_in(&work);
    app.has("vault", Some("work"));
    app.put(&work, "work", 1);
    app.runs_out("work", 1);
    let (keychain, new) = (app.keychain.clone(), app.sign_in("work", 2));
    let name = work.clone();
    *app.microsoft.before_it_refuses.borrow_mut() = Box::new(move || keychain.put(&name, &new));
    assert_eq!(app.unlock("vault").unwrap(), work);
    app.entries([(work.clone(), app.sign_in("work", 2))]);

    // Disconnected meanwhile: there is nothing to go on with.
    app.runs_out("work", 2);
    let (keychain, name) = (app.keychain.clone(), work);
    *app.microsoft.before_it_refuses.borrow_mut() = Box::new(move || keychain.forget(&name));
    let before = app.keychain.reads();
    let error = app.unlock("vault").unwrap_err();
    let ServiceError::Auth(AuthError::InvalidGrant(Some(why))) = error else {
        panic!("{error}");
    };
    assert!(why.contains("no stored refresh token"), "{why}");
    // Its own entry before and after, and the one under the address.
    assert_eq!(app.keychain.reads() - before, 3);
    app.entries([]);
    service::disconnect(&app.path("vault")).unwrap();
}

/// Something writes one sign-in after the other, and each one is refused.
#[test]
fn nobody_asks_microsoft_for_ever() {
    let app = bench("for-ever");
    let work = app.id("work");
    app.lets_in(&work);
    app.has("vault", Some("work"));
    app.put(&work, "work", 1);
    let refused = Rc::new(Cell::new(0));
    for number in 1..10 {
        app.runs_out("work", number);
    }
    let (keychain, count, name) = (app.keychain.clone(), refused.clone(), work.clone());
    *app.microsoft.before_it_refuses.borrow_mut() = Box::new(move || {
        count.set(count.get() + 1);
        keychain.put(&name, &format!("{name}-{}", count.get() + 1));
    });
    let error = app.unlock("vault").unwrap_err();
    assert!(
        matches!(error, ServiceError::Auth(AuthError::InvalidGrant(_))),
        "{error}"
    );
    assert_eq!(refused.get(), 3);

    // What 0.9.6 has left helps out, and does not take the place of a sign-in
    // that nobody has tried yet.
    refused.set(0);
    app.put(&work, "work", 1);
    app.put(&app.me(), "work", 20);
    assert_eq!(app.unlock("vault").unwrap(), work);
    assert_eq!(refused.get(), 3);
    let of = |number| app.sign_in("work", number);
    app.entries([(app.me(), of(20)), (work, of(4))]);
    service::disconnect(&app.path("vault")).unwrap();
}

/// A sync can write the settings while somebody signs in, and somebody can
/// disconnect the vault.
#[test]
fn a_new_sign_in_goes_into_the_settings_as_they_are_then() {
    let app = bench("as-they-are");
    let work = app.id("work");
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
    app.entries([(work.clone(), of(1))]);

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

    let has_changed = |again| {
        let before = (app.keychain.entries(), app.on_disk("vault"));
        let error = service::persist_reconnect_rebind(again).unwrap_err();
        assert!(matches!(error, ServiceError::SettingsChanged), "{error}");
        assert_eq!((app.keychain.entries(), app.on_disk("vault")), before);
    };
    service::disconnect(&config.local_path).unwrap();
    has_changed(&again);

    // They did not say whose vault it is, and now they name somebody else.
    app.lets_in(&work);
    let nobody = app.has("vault", None);
    let again =
        service::prepare_reconnect_rebind(nobody.clone(), app.new_token("work", 3)).unwrap();
    app.keychain.set_odd(&work, Some(Odd::Refuses));
    assert!(service::persist_reconnect_rebind(&again).is_err());
    assert_eq!(
        app.on_disk("vault"),
        Some(nobody),
        "without the id, as before"
    );
    app.keychain.set_odd(&work, None);
    app.has("vault", Some("private"));
    has_changed(&again);
    service::disconnect(&config.local_path).unwrap();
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
    // The way there counts, whether or not somebody says who it is.
    app.microsoft.is_down.set(Some(("me", 503)));
    assert_eq!(app.unlock("vault").unwrap(), "at-nordhafen");
    assert_eq!(app.noted("vault"), None);
    app.microsoft.is_down.set(None);
    app.has("vault", None);
    app.microsoft.gives_new.set(true);
    assert_eq!(app.unlock("vault").unwrap(), "at-nordhafen");
    // The first is what 0.9.6 goes on with, the second is of the organization.
    let of = |number| app.sign_in("guest", number);
    app.entries([(me, of(2)), ("at-nordhafen".into(), of(3))]);
    app.microsoft.gives_new.set(false);
    let now = app.on_disk("vault").unwrap();
    assert_eq!(now.tenant.as_deref(), Some(ORGANIZATION));
    assert_eq!(now.account_id, AccountId::new("at-nordhafen"));
    assert_eq!(app.unlock("vault").unwrap(), "at-nordhafen");
    assert_eq!(where_to_sign_in(&now).as_deref(), Some(ORGANIZATION));

    // Settings with an id say what is so. Nobody guesses then: the account has
    // got to the file from home, and has another id at the organization.
    let at_home = SyncConfig {
        tenant: None,
        ..now
    };
    assert_eq!(where_to_sign_in(&at_home), None);

    // Signing in again asks at no organization either, if the settings name
    // none.
    old::sign_in_again(&app, "vault", "guest", 2);
    let config = app.on_disk("vault").unwrap();
    assert_eq!(config.tenant, None);
    assert_eq!(where_to_sign_in(&config).as_deref(), Some(ORGANIZATION));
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
    app.entries([(work.clone(), of("work", 1))]);
    assert_eq!(app.noted("vault"), AccountId::new(&work));

    // The same from settings that 0.9.6 has written.
    std::fs::remove_file(&place).unwrap();
    app.has("vault", None);
    app.keychain.forget(&work);
    app.put(&me, "work", 1);
    app.connect("vault", "private", 2).unwrap();
    app.entries([(private, of("private", 2))]);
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
            let sign_in_stays = matches!(error, StillConnected::SignInStays(_));
            assert!(sign_in_stays, "{error}");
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

/// They name no account and go alone.
#[test]
fn damaged_settings_delete_no_sign_in() {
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

/// If the settings of another vault cannot be read, nobody knows who needs the
/// sign-in. If those of the vault itself cannot be, nobody knows which it is.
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
    let as_before = || {
        let error = service::disconnect(&app.path("vault")).unwrap_err();
        assert!(matches!(error, StillConnected::AsBefore(_)), "{error}");
        assert_eq!(app.keychain.entries().len(), 1);
    };
    as_before();
    // The place of the vault goes to another account, and the old sign-in with
    // it. That is the same question.
    assert!(app.connect("vault", "private", 1).is_err());
    assert!(!app.path("vault").exists());
    let settings_now = || app.on_disk("vault").unwrap();
    assert_eq!(settings_now(), settings);
    assert_eq!(app.keychain.entries().len(), 1);
    // Settings that lead nowhere are those of a vault that was disconnected
    // while somebody looked through all of them.
    let gone = config::ensure_dir().unwrap().join("gone.json");
    std::os::unix::fs::symlink(app.folder.path().join("nowhere"), &gone).unwrap();
    // Where nothing is left behind, nobody has to ask.
    let again = app.sign_in_again(&settings_now(), app.new_token("work", 1));
    again.unwrap();
    app.connect("new", "private", 1).unwrap();
    std::fs::remove_dir(&unread).unwrap();
    service::disconnect(&app.path("new")).unwrap();

    let own = config::config_path_for(&app.path("vault")).unwrap();
    let aside = own.with_extension("aside");
    std::fs::rename(&own, &aside).unwrap();
    std::fs::create_dir(&own).unwrap();
    as_before();
    std::fs::remove_dir(&own).unwrap();
    std::fs::rename(&aside, &own).unwrap();

    // Somebody has changed the path inside. It is still the vault that goes,
    // and not another one that needs the sign-in.
    let text = std::fs::read_to_string(&own).unwrap();
    std::fs::write(&own, text.replace("vault.kdbx", "moved.kdbx")).unwrap();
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
    put(&icloud, None, &[], "").unwrap();
    let_go(&icloud, &[]).unwrap();
    let_go(&config, &[]).unwrap();
    assert_eq!(app.keychain.entries().len(), 1);
}

/// Both programs take turns in any order, with two vaults and two accounts that
/// have one address.
#[test]
fn whatever_the_two_programs_do() {
    let app = bench("any-order");
    let me = app.me();
    let accounts = ["work", "private"];
    let vaults = ["one", "two"];
    for who in accounts {
        app.lets_in(&app.id(who));
    }
    let mut seed = 7_u32;
    let mut any = move |below: usize| {
        // The generator of Park and Miller.
        seed = (u64::from(seed) * 48_271 % 2_147_483_647) as u32;
        seed as usize % below
    };
    // The entries that 0.9.6 has left without settings that lead to them.
    let mut left_behind = HashSet::new();
    let mut noted_ones = 0;
    for step in 1..=2000 {
        let (vault, other) = [("one", "two"), ("two", "one")][any(2)];
        let who = accounts[any(2)];
        let number = step * 1000;
        app.microsoft.gives_new.set(any(2) == 0);
        let is_good = |name: &str| {
            let run_out = app.microsoft.run_out.borrow();
            let entry = app.keychain.read(name).unwrap();
            entry.is_some_and(|sign_in| !run_out.contains(&sign_in))
        };
        let own_entry = |vault| Some(its_entry(&app.on_disk(vault)?)?.to_owned());
        let before = app.on_disk(vault);
        let id = before.as_ref().and_then(|it| it.account_id.clone());
        let under_the_address = app.keychain.read(&me).unwrap();
        let others = own_entry(other).filter(|name| is_good(name));

        let is_old = any(2) == 0;
        let action = any(5);
        match (is_old, action, &before) {
            (_, 0, _) => {
                for (_, sign_in) in app.keychain.entries() {
                    if any(2) == 0 {
                        app.microsoft.run_out.borrow_mut().insert(sign_in);
                    }
                }
                continue;
            }
            (true, 1, _) => old::connect(&app, vault, who, number),
            (true, 2, Some(_)) => old::sign_in_again(&app, vault, who, number),
            (true, 3, Some(_)) => old::disconnect(&app, vault),
            (true, _, Some(_)) => drop(old::unlock(&app, vault)),
            (false, 1, _) => {
                let _ = std::fs::remove_file(app.path(vault));
                app.connect(vault, who, number).unwrap();
            }
            (false, 2, Some(config)) => {
                let again = app.sign_in_again(config, app.new_token(who, number));
                let is_the_same = id.is_none() || id == AccountId::new(&app.id(who));
                assert_eq!(again.is_ok(), is_the_same, "{step}");
            }
            (false, 3, Some(_)) => service::disconnect(&app.path(vault)).unwrap(),
            (false, _, Some(_)) => {
                if let Ok(account) = app.unlock(vault) {
                    let noted = app.noted(vault).expect("it was asked");
                    assert_eq!(noted.as_str(), account, "{step}");
                    assert!(id.is_none_or(|id| id == noted), "{step}");
                    noted_ones += 1;
                }
            }
            (_, _, None) => continue,
        }

        let had_an_id = before.is_none_or(|it| it.account_id.is_some());
        if !is_old && had_an_id {
            // It goes with the last vault that needs it, and is never written.
            let now = app.keychain.read(&me).unwrap();
            let may_go = now.is_none() && [1, 3].contains(&action);
            assert!(may_go || now == under_the_address, "{step}");
        }
        if let Some(name) = others.filter(|_| !is_old) {
            assert!(is_good(&name), "{step}: the other vault had that one");
        }
        let settings: Vec<_> = vaults.iter().filter_map(|it| app.on_disk(it)).collect();
        let leads_to = |it: &SyncConfig, name: &str| {
            it.account_email == name || by_id(it).is_some_and(|id| id == name)
        };
        let names = app.keychain.entries().into_iter().map(|(name, _)| name);
        let leads_nowhere = names.filter(|name| !settings.iter().any(|it| leads_to(it, name)));
        let now: HashSet<_> = leads_nowhere.collect();
        // 0.9.6 forgets the id, and nobody searches for the entry.
        assert!(is_old || now.is_subset(&left_behind), "{step}: {now:?}");
        left_behind = now;
    }
    assert!(noted_ones > 40, "{noted_ones}");
    for vault in vaults {
        service::disconnect(&app.path(vault)).unwrap();
    }
}
