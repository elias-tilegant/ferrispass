use keepass::config::{DatabaseConfig, KdfConfig};
use tempfile::TempDir;

use super::*;
use crate::keepass::KeePassRepository;

const KEY: &str = "correct horse";

struct Bench {
    folder: TempDir,
    path: PathBuf,
    key_file: Option<PathBuf>,
    entry: String,
}

/// A vault file with the entry "Bank".
fn bench(key: &str, with_key_file: bool) -> Bench {
    let folder = tempfile::tempdir().expect("a folder");
    let key_file = with_key_file.then(|| {
        let path = folder.path().join("vault.keyx");
        fs::write(&path, b"what the key file says").expect("the key file");
        path
    });
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let entry = {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Bank");
        entry.id().to_string()
    };
    let opens_with = key_from_sources(key, key_file.as_deref()).expect("the key");
    let mut bytes = Vec::new();
    database.save(&mut bytes, opens_with).expect("the bytes");
    let path = folder.path().join("Haushalt.kdbx");
    fs::write(&path, bytes).expect("the vault file");
    Bench {
        folder,
        path,
        key_file,
        entry,
    }
}

impl Bench {
    fn open(&self, path: &Path, key: &str) -> Option<VaultDocument> {
        KeePassRepository::open(path, key, self.key_file.as_deref()).ok()
    }

    fn user(&self, vault: &VaultDocument) -> String {
        let entry = vault.snapshot().find_entry(&self.entry);
        entry.expect("the entry").username.clone()
    }
}

fn all_of(copy: VaultCopy) -> Vec<u8> {
    let bytes = copy.encrypted(|| false).expect("it can be written");
    bytes.expect("nobody stops it")
}

/// With a password, with a key file beside it, and with a key file alone.
#[test]
fn the_copy_has_everything_and_opens_as_the_vault_does() {
    for (key, with_key_file) in [(KEY, false), (KEY, true), ("", true)] {
        let app = bench(key, with_key_file);
        let mut vault = app.open(&app.path, key).expect("it opens");
        vault
            .change_entry(&app.entry, |draft| draft.username = "nora".to_string())
            .expect("the entry is there");
        let bytes = all_of(vault.copy());
        let place = app.folder.path().join("Kopie.kdbx");
        fs::write(&place, bytes).expect("the copy");
        let copy = app.open(&place, key).expect("the copy opens");
        assert_eq!(app.user(&copy), "nora");
        assert_eq!(copy.has_password(), vault.has_password());
        assert!(app.open(&place, "another").is_none());
    }
}

/// The vault does not take the copy for a save: what was not in its file
/// before still is not, and the next save goes where it always went.
#[test]
fn a_copy_is_no_save() {
    let app = bench(KEY, false);
    let mut vault = app.open(&app.path, KEY).expect("it opens");
    vault
        .change_entry(&app.entry, |draft| draft.username = "nora".to_string())
        .expect("the entry is there");
    let before = (vault.generation(), vault.own_revision(), vault.is_in_file());
    let file = fs::read(&app.path).expect("the file");
    all_of(vault.copy());
    let after = (vault.generation(), vault.own_revision(), vault.is_in_file());
    assert_eq!(after, before);
    assert_eq!(fs::read(&app.path).expect("the file"), file);
    vault
        .save_payload()
        .save_to(&app.path)
        .expect("the vault can still be saved");
    let saved = app.open(&app.path, KEY).expect("it opens");
    assert_eq!(app.user(&saved), "nora");
}

/// A save that hangs on a disk that is gone holds this lock for as long as it
/// hangs. Nobody could ask for a copy if that waited for it.
#[test]
fn a_copy_does_not_wait_for_a_save() {
    let app = bench(KEY, false);
    let vault = app.open(&app.path, KEY).expect("it opens");
    let storage = Arc::clone(&vault.storage);
    let _runs = storage.lock().expect("nobody has it");
    all_of(vault.copy());
}

/// A lock that comes while it is encrypted ends it there. Whoever asks has let
/// go of the vault by then, and it is not decrypted again.
#[test]
fn a_stop_ends_a_copy_before_it_is_opened() {
    let app = bench(KEY, false);
    let vault = app.open(&app.path, KEY).expect("it opens");
    let opened = |_: &[u8], _| panic!("it was opened after the stop");
    let copy = vault.copy().encrypted_and(opened, || true);
    assert!(copy.expect("no error").is_none());
}

/// The vault's own place is known by any of its names, also once its file is
/// gone, and nothing else is.
#[test]
fn the_place_of_the_vault_is_known_by_any_name() {
    let app = bench(KEY, false);
    let folder = app.folder.path();
    let link = folder.join("ein Weg");
    std::os::unix::fs::symlink(folder, &link).expect("a link");
    fs::create_dir(folder.join("Alt")).expect("a folder");
    let names = [
        app.path.clone(),
        link.join("Haushalt.kdbx"),
        folder.join("Alt/../Haushalt.kdbx"),
        folder.join("haushalt.KDBX"),
    ];
    let others = [
        folder.join("Haushalt 2026-12-28.kdbx"),
        folder.join("Haushalt.kdbx.kdbx"),
        folder.join("Alt/Haushalt.kdbx"),
        folder.to_path_buf(),
    ];
    for is_there in [true, false] {
        if !is_there {
            fs::remove_file(&app.path).expect("the file goes");
        }
        for name in &names {
            assert!(is_the_same_place(name, &app.path), "{is_there} {name:?}");
        }
        for other in &others {
            assert!(!is_the_same_place(other, &app.path), "{other:?}");
        }
    }
}

/// A name that was typed and the same one from another disk can differ in how
/// they write an umlaut, and with the file gone no disk says that they are one.
#[test]
fn an_umlaut_is_the_same_however_it_is_written() {
    let app = bench(KEY, false);
    let folder = app.folder.path();
    let own = folder.join("M\u{fc}ller.kdbx");
    for name in [
        "Mu\u{308}ller.kdbx",
        "MU\u{308}LLER.kdbx",
        "M\u{dc}LLER.kdbx",
    ] {
        assert!(is_the_same_place(&folder.join(name), &own), "{name}");
        assert!(is_the_same_place(&own, &folder.join(name)), "{name}");
    }
    assert!(!is_the_same_place(&folder.join("Muller.kdbx"), &own));
}
