//! A vault and a file that is there, in a folder that is iCloud Drive for the test
//! or in a OneDrive with one file.

use std::cell::Cell;
use std::rc::Rc;
use std::time::SystemTime;

use super::*;
use crate::sync::http::fake::{self, Serving};
use crate::sync::icloud::fake_drive;
use crate::sync::tokens::fake::{Keychain, Odd, empty};
use crate::ui::windows::panel::tests::run_in_own_home;

struct Bench {
    folder: tempfile::TempDir,
    keychain: Rc<Keychain>,
    /// The version of the file in OneDrive.
    version: Rc<Cell<u8>>,
    was_asked: Rc<Cell<bool>>,
    /// Happens once, while Microsoft is asked something.
    meanwhile: Rc<Meanwhile>,
    _server: Serving,
}

type Meanwhile = Cell<Option<Box<dyn FnOnce()>>>;

const ACCOUNT: &str = "ties-a-vault";

fn bench() -> Bench {
    let folder = tempfile::tempdir().unwrap();
    let drive = folder.path().join("drive");
    fs::create_dir(&drive).unwrap();
    fake_drive::add(&drive);
    fs::write(folder.path().join("Haus.kdbx"), "ours").unwrap();
    fs::write(drive.join("Haus.kdbx"), "theirs").unwrap();
    let version = Rc::new(Cell::new(1));
    let there = version.clone();
    let was_asked = Rc::new(Cell::new(false));
    let meanwhile = Rc::new(Meanwhile::default());
    let (notes, then) = (was_asked.clone(), meanwhile.clone());
    let server = fake::serve(move |asked| {
        assert_eq!(asked.method, "GET", "nothing is written there");
        notes.set(true);
        if let Some(meanwhile) = then.take() {
            meanwhile();
        }
        let version = there.get();
        let address = asked.url.split('?').next().unwrap();
        if address.ends_with("/me") {
            return (200, format!(r#"{{"id": "{ACCOUNT}", "mail": "me@web"}}"#));
        }
        if address.ends_with("/content") {
            fake::send_file(b"theirs".to_vec(), &format!("v{version}"));
        }
        (200, format!(r#"{{"id": "file", "eTag": "v{version}"}}"#))
    });
    Bench {
        folder,
        keychain: empty(),
        version,
        was_asked,
        meanwhile,
        _server: server,
    }
}

impl Bench {
    fn vault(&self) -> PathBuf {
        self.folder.path().join("Haus.kdbx")
    }

    fn there(&self) -> PathBuf {
        self.folder.path().join("drive/Haus.kdbx")
    }

    fn look(&self, provider: SyncProvider) -> ConnectResult {
        let vault = self.vault();
        let found = match provider {
            SyncProvider::ICloudDrive => prepare_icloud_connect(&self.there(), &vault),
            SyncProvider::SharePoint => {
                let token = AccessToken {
                    access_token: "access".into(),
                    refresh_token: "refresh".into(),
                    expires_at: SystemTime::now() + Duration::from_secs(3600),
                };
                let hit = DriveItemHit {
                    item_id: "file".into(),
                    site_id: String::new(),
                    drive_id: "drive".into(),
                    name: "Haus.kdbx".into(),
                    web_url: "https://web/Haus.kdbx".into(),
                    path: String::new(),
                    last_modified: String::new(),
                };
                prepare_connect_picked(&hit, token, Some("home".into()), &vault)
            }
        };
        found.expect("it is there")
    }

    fn settings(&self) -> Option<SyncConfig> {
        config::load(&self.vault()).unwrap()
    }

    fn files_are_as_they_were(&self) -> bool {
        fs::read(self.vault()).unwrap() == b"ours" && fs::read(self.there()).unwrap() == b"theirs"
    }
}

const BOTH: [SyncProvider; 2] = [SyncProvider::ICloudDrive, SyncProvider::SharePoint];

fn tie(found: &ConnectResult) -> Result<SyncConfig, NotCopied> {
    tie_to_a_file_there(&found.config, &found.access_token)
}

#[test]
fn the_tie_knows_no_version_and_writes_no_file() {
    for provider in BOTH {
        let app = bench();
        let found = app.look(provider);
        assert_eq!(app.settings(), None, "a look is only a look");
        assert!(app.keychain.entries().is_empty());

        let tied = tie(&found).unwrap();
        assert_eq!(app.settings().as_ref(), Some(&tied), "{provider:?}");
        assert_eq!(tied.last_etag, "");
        // Whatever the vault has on this Mac, it has not been sent.
        assert_eq!(tied.uploaded_local_revision.as_deref(), Some(""));
        assert_eq!(tied.tenant, found.config.tenant);
        assert!(config::same_relationship(&tied, &found.config));
        assert!(app.files_are_as_they_were(), "{provider:?}");
        let has_a_sign_in = provider == SyncProvider::SharePoint;
        assert_eq!(!app.keychain.entries().is_empty(), has_a_sign_in);
        config::delete(&app.vault()).unwrap();
    }
}

/// What somebody has looked at is not what is there now.
#[test]
fn a_file_that_has_changed_since_the_look_is_not_tied() {
    for provider in BOTH {
        let app = bench();
        let found = app.look(provider);
        app.version.set(2);
        fs::write(app.there(), "another vault").unwrap();
        let why = tie(&found).unwrap_err();
        assert!(matches!(why, NotCopied::IsAnotherNow), "{provider:?}");
        assert!(!why.leaves_something());
        assert_eq!(app.settings(), None, "{provider:?}");
        assert!(app.keychain.entries().is_empty(), "{provider:?}");
    }
}

/// Another FerrisPass connects the vault, before this one asks or while it does.
#[test]
fn whoever_was_first_keeps_the_vault() {
    for is_early in [true, false] {
        let app = bench();
        let theirs = SyncConfig::new_icloud(app.vault(), "/v".into(), "b".into(), "r".into());
        let found = app.look(SyncProvider::SharePoint);
        if is_early {
            config::save(&theirs).unwrap();
        }
        let (was_asked, connects) = (app.was_asked.clone(), theirs.clone());
        app.was_asked.set(false);
        app.meanwhile.set(Some(Box::new(move || {
            config::save(&connects).unwrap();
        })));
        assert!(matches!(tie(&found), Err(NotCopied::Before(_))));
        assert_eq!(was_asked.get(), !is_early);
        assert_eq!(app.settings(), Some(theirs), "{is_early}");
        assert!(app.keychain.entries().is_empty(), "{is_early}");
        config::delete(&app.vault()).unwrap();
    }
}

/// The keychain takes no sign-in. Then the vault is as it was, or if not even the
/// settings go again, the error has them.
#[test]
fn without_a_sign_in_nothing_is_tied() {
    if !run_in_own_home(module_path!(), "without_a_sign_in_nothing_is_tied") {
        return;
    }
    let app = bench();
    let found = app.look(SyncProvider::SharePoint);
    app.keychain.set_odd(ACCOUNT, Some(Odd::Refuses));
    assert!(matches!(tie(&found), Err(NotCopied::Before(_))));
    assert_eq!(app.settings(), None);

    let folder_is = |is_read_only: bool| {
        let mode = if is_read_only { 0o500 } else { 0o700 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(config::ensure_dir().unwrap(), mode).unwrap();
    };
    app.keychain.before_it_answers(move || folder_is(true));
    let why = tie(&found).unwrap_err();
    folder_is(false);
    let NotCopied::WithoutSignIn { made, .. } = why else {
        panic!("the settings are there");
    };
    assert_eq!(app.settings(), Some(*made));
    assert!(app.files_are_as_they_were());
}
