use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use super::*;
use crate::sync::config::{self, SyncConfig};
use crate::sync::http::fake::{self, Asked, Serving};
use crate::sync::service::{self, NotCopied};
use crate::sync::tokens::fake::{Odd as Refusal, empty};
use crate::ui::windows::panel::tests::run_in_own_home;

const NAME: &str = "Unser Haus.kdbx";
const SESSION: &str = "https://up.example/who-has-this-can-write";

/// What goes wrong with one request.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Odd {
    /// It never arrives. The answer is this status, 0 for none.
    Refused(u16),
    /// It arrives and does its work, and then no answer comes, or an odd one.
    Unanswered(u16),
}

/// A OneDrive that does what the documentation says.
struct OneDrive {
    /// Whose it is. Only this test has it.
    account: String,
    /// Name and bytes of each file in the folder.
    files: RefCell<BTreeMap<String, String>>,
    has_folder: Cell<bool>,
    /// The name and what has arrived, as long as a session goes on.
    session: RefCell<Option<(String, String)>>,
    /// `GET look`, `PUT 0-9/10` and so on, in the order they came.
    asked: RefCell<Vec<String>>,
    /// Which requests have a trouble, counted from 0.
    odd: RefCell<BTreeMap<usize, Odd>>,
    /// Somebody else makes a file of this name before the request of this number.
    meanwhile: Cell<Option<usize>>,
}

const THEIRS: &str = "their vault";

fn one_drive() -> (Rc<OneDrive>, Serving) {
    let test = std::thread::current().name().unwrap().to_owned();
    let there = Rc::new(OneDrive {
        account: test.rsplit(':').next().unwrap().replace('_', "-"),
        files: RefCell::default(),
        has_folder: Cell::new(true),
        session: RefCell::default(),
        asked: RefCell::default(),
        odd: RefCell::default(),
        meanwhile: Cell::default(),
    });
    let here = there.clone();
    (there, fake::serve(move |asked| here.serve(asked)))
}

fn taken() -> (u16, String) {
    let said = r#"{"error": {"code": "nameAlreadyExists", "message": "Another file exists"}}"#;
    (409, said.into())
}

impl OneDrive {
    fn serve(&self, asked: &Asked) -> (u16, String) {
        let number = self.asked.borrow().len();
        if self.meanwhile.get() == Some(number) {
            self.has(NAME, THEIRS);
        }
        let odd = self.odd.borrow().get(&number).copied();
        if let Some(Odd::Refused(status)) = odd {
            self.asked.borrow_mut().push("refused".into());
            return (status, "{}".into());
        }
        let answer = self.answer(asked);
        match odd {
            Some(Odd::Unanswered(status)) => (status, "{}".into()),
            _ => answer,
        }
    }

    fn answer(&self, asked: &Asked) -> (u16, String) {
        let address = asked.url.split('?').next().unwrap();
        let log = |what: String| {
            let what = format!("{} {what}", asked.method);
            self.asked.borrow_mut().push(what.trim().into());
        };
        if address == SESSION {
            assert!(!asked.headers.contains_key("authorization"));
            let range = asked.headers.get("content-range");
            let range = range.map_or("", |range| range.to_str().unwrap());
            log(range.trim_start_matches("bytes ").into());
            return self.receives(&asked.method, range, &asked.body);
        }
        assert_eq!(asked.headers["authorization"], "Bearer access");
        let path = address
            .strip_prefix("https://graph.microsoft.com/v1.0")
            .unwrap();
        let name = "/drives/drive/items/folder:/Unser%20Haus.kdbx";
        let last = path.rsplit(['/', ':']).next().unwrap();
        let body = || serde_json::from_str::<Value>(&asked.body).unwrap();
        match (asked.method.as_str(), path) {
            ("GET", "/me/drive") => {
                log("drive".into());
                (200, r#"{"id": "drive"}"#.into())
            }
            ("GET", "/me") => {
                log("me".into());
                let id = &self.account;
                (200, format!(r#"{{"id": "{id}", "mail": "me@{id}"}}"#))
            }
            ("DELETE", "/drives/drive/items/Unser%20Haus.kdbx") => {
                log("file".into());
                assert_eq!(asked.headers["if-match"], "v1");
                if self.file().as_deref() != Some("ours") {
                    return (412, "{}".into());
                }
                self.files.borrow_mut().remove(NAME);
                (204, String::new())
            }
            ("GET", "/drives/drive/root:/FerrisPass") => {
                log("folder".into());
                match self.has_folder.get() {
                    true => (200, r#"{"id": "folder", "folder": {}}"#.into()),
                    false => (404, "{}".into()),
                }
            }
            ("POST", "/drives/drive/root/children") => {
                log("folder".into());
                assert_eq!(body()["@microsoft.graph.conflictBehavior"], "fail");
                assert_eq!(body()["name"], "FerrisPass");
                if self.has_folder.replace(true) {
                    return taken();
                }
                (
                    201,
                    r#"{"id": "folder", "folder": {"childCount": 0}}"#.into(),
                )
            }
            ("GET", path) if path == name => {
                log("look".into());
                match self.files.borrow().contains_key(NAME) {
                    true => (
                        200,
                        format!(r#"{{"id": "{NAME}", "webUrl": "https://web"}}"#),
                    ),
                    false => (404, "{}".into()),
                }
            }
            ("POST", path) if path == format!("{name}:/createUploadSession") => {
                log("session".into());
                assert_eq!(body()["item"]["@microsoft.graph.conflictBehavior"], "fail");
                assert_eq!(body()["item"]["name"], NAME);
                if self.files.borrow().contains_key(NAME) {
                    return taken();
                }
                self.session.replace(Some((NAME.into(), String::new())));
                (200, format!(r#"{{"uploadUrl": "{SESSION}"}}"#))
            }
            ("GET", path) if last == "content" => {
                log("content".into());
                let id = path.rsplit('/').nth(1).unwrap().replace("%20", " ");
                (200, self.files.borrow()[&id].clone())
            }
            _ => panic!("nobody asks for {} {path}", asked.method),
        }
    }

    fn receives(&self, method: &str, range: &str, body: &str) -> (u16, String) {
        let Some((name, mut arrived)) = self.session.take() else {
            return (404, "{}".into());
        };
        if method == "DELETE" {
            return (204, String::new());
        }
        let numbers: Vec<usize> = range
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|number| number.parse().ok())
            .collect();
        let [start, end, all] = numbers[..] else {
            panic!("no range: {range}");
        };
        assert_eq!(
            (start, end + 1),
            (arrived.len(), arrived.len() + body.len())
        );
        assert!(body.len() < 60 * 1024 * 1024);
        arrived.push_str(body);
        if arrived.len() < all {
            assert_eq!(body.len() % (320 * 1024), 0);
            self.session.replace(Some((name, arrived)));
            return (202, r#"{"nextExpectedRanges": ["1-"]}"#.into());
        }
        if self.files.borrow().contains_key(&name) {
            // It is there until it has run out.
            self.session.replace(Some((name, arrived)));
            return taken();
        }
        self.has(&name, &arrived);
        let made = format!(r#"{{"id": "{name}", "webUrl": "https://web", "eTag": "v1"}}"#);
        (201, made)
    }

    fn has(&self, name: &str, bytes: &str) {
        self.files.borrow_mut().insert(name.into(), bytes.into());
    }

    fn is_odd(&self, at: usize, odd: Odd) {
        self.odd.borrow_mut().insert(at, odd);
    }

    fn file(&self) -> Option<String> {
        self.files.borrow().get(NAME).cloned()
    }

    fn asked(&self) -> String {
        self.asked.take().join(", ")
    }
}

fn token() -> AccessToken {
    AccessToken {
        access_token: "access".into(),
        refresh_token: "refresh".into(),
        ..AccessToken::provider_placeholder()
    }
}

fn makes(bytes: &str) -> Result<NewFile, NotMade> {
    make(NAME, &Arc::new(bytes.as_bytes().to_vec()), &token())
}

/// A vault on this Mac, before it has a copy.
struct Local {
    folder: tempfile::TempDir,
}

impl Local {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        Self { folder }
    }

    fn path(&self) -> std::path::PathBuf {
        self.folder.path().join("haus.kdbx")
    }

    fn copies(&self) -> Result<SyncConfig, NotCopied> {
        service::copy_to_onedrive(&self.path(), NAME, &Arc::new(b"ours".to_vec()), &token())
    }

    fn settings(&self) -> Option<SyncConfig> {
        config::load(&self.path()).unwrap()
    }
}

#[test]
fn a_new_file_goes_into_the_folder() {
    let (there, _server) = one_drive();
    there.has_folder.set(false);
    let made = makes("our vault").unwrap();
    assert_eq!(
        made,
        NewFile {
            drive_id: "drive".into(),
            item_id: NAME.into(),
            web_url: "https://web".into(),
            etag: "v1".into(),
        }
    );
    assert_eq!(there.file().unwrap(), "our vault");
    let asked = "GET drive, GET folder, POST folder, GET look, POST session, PUT 0-8/9";
    assert_eq!(there.asked(), asked);
}

#[test]
fn a_large_one_goes_in_parts() {
    let (there, _server) = one_drive();
    let vault = "0123456789".repeat(PART / 4);
    makes(&vault).unwrap();
    assert!(there.file().unwrap() == vault);
    let asked = there.asked();
    let parts: Vec<_> = asked.split(", ").skip(4).collect();
    let expected = [
        "PUT 0-10485759/26214400",
        "PUT 10485760-20971519/26214400",
        "PUT 20971520-26214399/26214400",
    ];
    assert_eq!(parts, expected);

    // The network goes with the first part. Without the last one there can't be
    // a file, so nobody has to look.
    let (there, _server) = one_drive();
    for at in [4, 5, 6] {
        there.is_odd(at, Odd::Refused(0));
    }
    assert!(matches!(makes(&vault), Err(NotMade::Nothing(_))));
    assert!(there.asked().ends_with("POST session, refused, refused"));
}

#[test]
fn a_file_of_the_same_name_stays_as_it_is() {
    let (there, _server) = one_drive();
    there.has(NAME, THEIRS);
    assert!(matches!(makes("ours"), Err(NotMade::NameIsTaken)));
    assert_eq!(there.asked(), "GET drive, GET folder, GET look");
    assert_eq!(there.file().unwrap(), THEIRS);

    // Somebody else is faster, before the session or during it.
    for (at, ends) in [(3, "POST session"), (4, "PUT 0-3/4, DELETE")] {
        let (there, _server) = one_drive();
        there.meanwhile.set(Some(at));
        assert!(matches!(makes("ours"), Err(NotMade::NameIsTaken)));
        assert!(there.asked().ends_with(ends));
        assert_eq!(there.file().unwrap(), THEIRS);
        assert!(there.session.borrow().is_none());
    }
}

/// Every request can fail before it arrives or after it has done its work, and
/// then one of the next ones too. No file is ever replaced, and nobody is told
/// something that is not so.
#[test]
fn whatever_goes_wrong_nobody_hears_something_untrue() {
    let statuses = [
        0, 200, 202, 400, 401, 403, 404, 409, 416, 429, 500, 503, 507,
    ];
    let mut cases = Vec::new();
    for (at, status) in (0..6).flat_map(|at| statuses.map(|status| (at, status))) {
        for odd in [Odd::Refused(status), Odd::Unanswered(status)] {
            for then in [None, Some(5), Some(6), Some(7)] {
                for meanwhile in [None, Some(2), Some(3), Some(4), Some(5)] {
                    cases.push((at, odd, then, meanwhile));
                }
            }
        }
    }
    let mut said = BTreeMap::<&str, usize>::new();
    for (at, odd, then, meanwhile) in cases {
        let (there, _server) = one_drive();
        there.has("Anderer.kdbx", "another one");
        there.is_odd(at, odd);
        if let Some(then) = then {
            there.is_odd(then, Odd::Refused(500));
        }
        there.meanwhile.set(meanwhile);
        let result = makes("ours");
        let file = there.file();
        let is_ours = file.as_deref() == Some("ours");
        let case = format!("{at} {odd:?} {then:?} {meanwhile:?} {result:?}");
        assert_eq!(there.files.borrow()["Anderer.kdbx"], "another one");
        assert!(is_ours || file.is_none_or(|file| file == THEIRS), "{case}");
        let what = match result {
            Ok(_) => "made",
            Err(NotMade::NobodyKnows) => "nobody knows",
            Err(NotMade::NameIsTaken) => "taken",
            Err(NotMade::NoRoom) => "no room",
            Err(NotMade::Nothing(_)) => "nothing",
        };
        if what != "nobody knows" {
            assert_eq!(is_ours, what == "made", "{case}");
        }
        if at == 4 && then.is_none() {
            assert!(there.session.borrow().is_none(), "{case}");
        }
        *said.entry(what).or_default() += 1;
    }
    assert_eq!(said.len(), 5, "{said:?}");
}

/// The last part was sent, and the answer to it got lost.
#[test]
fn whoever_gets_no_answer_at_the_end_looks() {
    let makes_with = |odds: &[(usize, Odd)]| {
        let (there, _server) = one_drive();
        for (at, odd) in odds {
            there.is_odd(*at, *odd);
        }
        (makes("ours"), there.asked())
    };
    // It is there, and with the version that has these bytes.
    let (made, asked) = makes_with(&[(4, Odd::Unanswered(0))]);
    assert_eq!(made.unwrap().etag, "1");
    assert!(asked.ends_with("PUT 0-3/4, DELETE, GET look, GET content"));
    // It is not, and it can't come any more.
    let (made, _) = makes_with(&[(4, Odd::Refused(0))]);
    assert!(matches!(made, Err(NotMade::Nothing(_))), "{made:?}");
    // It can, or nobody could look.
    for at in [5, 6] {
        let (made, _) = makes_with(&[(4, Odd::Refused(0)), (at, Odd::Refused(500))]);
        assert!(matches!(made, Err(NotMade::NobodyKnows)), "{made:?}");
    }
    let (made, _) = makes_with(&[(4, Odd::Unanswered(0)), (7, Odd::Refused(0))]);
    assert!(matches!(made, Err(NotMade::NobodyKnows)), "{made:?}");
}

#[test]
fn it_goes_into_no_other_folder() {
    for folder in [
        // A file has the name, or it is a shortcut to somebody else's.
        r#"{"id": "folder", "file": {}}"#,
        r#"{"id": "folder", "folder": {}, "remoteItem": {"id": "theirs"}}"#,
    ] {
        let _server = fake::serve(move |asked| match asked.url.contains("/root:/") {
            true => (200, folder.into()),
            false => (200, r#"{"id": "drive"}"#.into()),
        });
        assert!(matches!(makes("ours"), Err(NotMade::Nothing(_))));
    }
    // Another device has just made it.
    let (there, _server) = one_drive();
    there.has_folder.set(false);
    let there_too = there.clone();
    let _server = fake::serve(move |asked| {
        let answer = there_too.serve(asked);
        if there_too.asked.borrow().len() == 2 {
            there_too.has_folder.set(true);
        }
        answer
    });
    makes("ours").unwrap();
    assert!(
        there
            .asked()
            .contains("GET folder, POST folder, GET folder")
    );
}

/// Whoever has the address of a session can write to it.
#[test]
fn no_error_has_the_address_of_the_session() {
    for (at, status) in [(3, 200), (4, 0), (4, 500), (4, 200)] {
        let (there, _server) = one_drive();
        there.is_odd(at, Odd::Refused(status));
        let error = makes("ours").unwrap_err();
        for text in [format!("{error}"), format!("{error:?}")] {
            assert!(!text.contains("up.example"), "{text}");
        }
    }
    let _server = fake::serve(|asked| match asked.url.contains("createUploadSession") {
        true => (200, format!(r#"{{"url": "{SESSION}"}}"#)),
        false if asked.url.contains("Haus") => (404, "{}".into()),
        false => (200, r#"{"id": "drive", "folder": {}}"#.into()),
    });
    let text = format!("{:?}", makes("ours").unwrap_err());
    assert!(!text.contains("up.example"), "{text}");
}

#[test]
fn the_vault_and_its_copy_are_tied() {
    let (there, _server) = one_drive();
    let (keychain, local) = (empty(), Local::new());
    let config = local.copies().unwrap();
    assert_eq!(local.settings().as_ref(), Some(&config));
    assert_eq!(config.account_id.unwrap().as_str(), there.account);
    assert_eq!(config.account_email, format!("me@{}", there.account));
    assert_eq!((&*config.drive_id, &*config.item_id), ("drive", NAME));
    assert_eq!(
        (&*config.last_etag, &*config.remote_url),
        ("v1", "https://web")
    );
    let sent = config::local_revision(b"ours");
    assert_eq!(config.uploaded_local_revision, Some(sent));
    let entry = (there.account.clone(), "refresh".to_owned());
    assert_eq!(keychain.entries(), [entry]);
    assert_eq!(there.file().unwrap(), "ours");

    // It has one now.
    there.asked();
    let again = local.copies().unwrap_err();
    assert!(matches!(again, NotCopied::Before(_)), "{again}");
    assert_eq!(there.asked(), "");
}

/// The keychain takes nothing. Then there is no copy either, or the error says
/// that it is there.
#[test]
fn a_copy_that_nothing_leads_to_goes_again() {
    let gone = "PUT 0-3/4, DELETE file";
    for (changed, odd, is_gone) in [
        (false, None, true),
        (true, None, false),
        (false, Some(Odd::Refused(500)), false),
        (false, Some(Odd::Refused(0)), false),
    ] {
        let (there, _server) = one_drive();
        let (keychain, local) = (empty(), Local::new());
        keychain.set_odd(&there.account, Some(Refusal::Refuses));
        if changed {
            there.meanwhile.set(Some(6));
        }
        if let Some(odd) = odd {
            there.is_odd(6, odd);
        }
        let error = local.copies().unwrap_err();
        assert_eq!(matches!(error, NotCopied::Before(_)), is_gone, "{error}");
        if let NotCopied::CopyStays { web_url, .. } = &error {
            assert_eq!(web_url, "https://web");
        }
        assert_eq!(there.file().is_none(), is_gone);
        assert_eq!(there.asked().ends_with(gone), odd.is_none());
        assert_eq!(local.settings(), None);
        assert!(keychain.entries().is_empty());
    }
}

/// The settings can be written, and then neither the sign-in stored nor they
/// deleted. They lead to the copy.
#[test]
fn a_copy_that_settings_lead_to_stays() {
    if !run_in_own_home(module_path!(), "a_copy_that_settings_lead_to_stays") {
        return;
    }
    let (there, _server) = one_drive();
    let (keychain, local) = (empty(), Local::new());
    let folder_is = |is_read_only: bool| {
        let mode = if is_read_only { 0o500 } else { 0o700 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(config::ensure_dir().unwrap(), mode).unwrap();
    };
    keychain.set_odd(&there.account, Some(Refusal::Refuses));
    keychain.before_it_answers(move || folder_is(true));
    let error = local.copies().unwrap_err();
    folder_is(false);
    assert!(matches!(error, NotCopied::WithoutSignIn(_)), "{error}");
    assert_eq!(local.settings().unwrap().item_id, NAME);
    assert_eq!(there.file().unwrap(), "ours");
}

/// Another FerrisPass connects the vault while this one sends the copy.
#[test]
fn whoever_connects_it_meanwhile_keeps_it() {
    let (there, server) = one_drive();
    let (keychain, local) = (empty(), Local::new());
    let theirs = SyncConfig::new_icloud(local.path(), "/v".into(), "b".into(), "r".into());
    drop(server);
    let (there_too, connects) = (there.clone(), theirs.clone());
    let _server = fake::serve(move |asked| {
        if asked.method == "PUT" {
            config::save(&connects).unwrap();
        }
        there_too.serve(asked)
    });
    assert!(matches!(local.copies(), Err(NotCopied::Before(_))));
    assert_eq!(local.settings(), Some(theirs));
    assert_eq!(there.file(), None);
    assert!(keychain.entries().is_empty());
    config::delete(&local.path()).unwrap();
}

/// Without a version nobody can tell whether somebody has changed it.
#[test]
fn without_a_version_nothing_is_deleted() {
    let _server = fake::serve(|asked| panic!("{} {}", asked.method, asked.url));
    let copy = NewFile {
        drive_id: "drive".into(),
        item_id: "file".into(),
        web_url: String::new(),
        etag: String::new(),
    };
    assert!(take_back(&copy, &token()).is_err());
}
