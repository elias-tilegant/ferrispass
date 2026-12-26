use keepass::config::{DatabaseConfig, KdfConfig};
use tempfile::TempDir;

use super::*;
use crate::keepass::KeePassRepository;

const OLD: &str = "old password";
const NEW: &str = "new password";

struct Bench {
    folder: TempDir,
    path: PathBuf,
    key_file: Option<PathBuf>,
}

/// A vault file with one entry, that opens with `password` and, if asked for,
/// a key file.
fn bench(password: &str, with_key_file: bool) -> Bench {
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
    let mut root = database.root_mut();
    root.add_entry().set_unprotected(fields::TITLE, "Bank");
    let key = key_from_sources(password, key_file.as_deref()).expect("the key");
    let mut bytes = Vec::new();
    database.save(&mut bytes, key).expect("the vault's bytes");
    let path = folder.path().join("vault.kdbx");
    fs::write(&path, bytes).expect("the vault file");
    Bench {
        folder,
        path,
        key_file,
    }
}

impl Bench {
    fn open(&self, password: &str) -> Option<VaultDocument> {
        KeePassRepository::open(&self.path, password, self.key_file.as_deref()).ok()
    }

    fn opens(&self, password: &str) -> bool {
        self.open(password).is_some()
    }

    fn files(&self) -> usize {
        fs::read_dir(self.folder.path())
            .expect("the folder")
            .count()
    }
}

#[test]
fn the_file_gets_the_new_password_and_keeps_the_rest() {
    for with_key_file in [false, true] {
        let bench = bench(OLD, with_key_file);
        let mut document = bench.open(OLD).expect("it opens");
        assert_eq!(document.database().meta.master_key_changed, None);

        let new = document.new_key(NEW);
        let payload = document.save_payload().with_key(&new);
        payload.save_to(&bench.path).expect("it is saved");
        // Until it is told, the document keeps the key it had.
        assert!(document.is_opened_by(OLD));
        document.take_key(new, false);
        assert!(document.is_opened_by(NEW) && !document.is_opened_by(OLD));

        assert!(!bench.opens(OLD));
        let read = bench.open(NEW).expect("the new one opens it");
        assert_eq!(read.snapshot().entry_count, 1);
        assert_eq!(read.database().config, document.database().config);
        let changed = read.database().meta.master_key_changed;
        assert!(changed.is_some(), "the file says when");
        assert_eq!(changed, document.database().meta.master_key_changed);
        if with_key_file {
            let alone = KeePassRepository::open(&bench.path, NEW, None);
            assert!(alone.is_err(), "the key file is still needed");
        }

        // The next save goes on with the new one.
        document.save_payload().save_to(&bench.path).expect("saved");
        assert!(bench.opens(NEW));
    }
}

#[test]
fn a_write_that_fails_leaves_the_old_password() {
    let bench = bench(OLD, false);
    let document = bench.open(OLD).expect("it opens");
    let new = document.new_key(NEW);
    let payload = document.save_payload().with_key(&new);
    let theirs = b"another program wrote this";
    fs::write(&bench.path, theirs).expect("the other program");
    let error = payload
        .save_to(&bench.path)
        .expect_err("not over their file");
    assert!(matches!(error, SaveError::ExternalModification(_)));
    assert_eq!(fs::read(&bench.path).expect("the file"), theirs);
    assert!(document.is_opened_by(OLD));
    assert_eq!(document.database().meta.master_key_changed, None);
}

/// The written file is opened once before it replaces the one before it.
#[test]
fn a_file_that_does_not_open_never_takes_the_place() {
    let bench = bench(OLD, false);
    let document = bench.open(OLD).expect("it opens");
    let bytes = fs::read(&bench.path).expect("the file");
    assert!(check_it_opens(&bytes, document.key_with(OLD)).is_ok());
    for (bytes, password) in [(&bytes[..], NEW), (&bytes[..bytes.len() / 2], OLD)] {
        let error = check_it_opens(bytes, document.key_with(password));
        assert!(matches!(error, Err(SaveError::DoesNotOpen)));
    }

    // Settings the library writes and FerrisPass does not open.
    let mut payload = document.save_payload().with_key(&document.new_key(NEW));
    payload.database.config.kdf_config = DatabaseConfig::default().kdf_config;
    let KdfConfig::Argon2 { parallelism, .. } = &mut payload.database.config.kdf_config else {
        panic!("another default");
    };
    *parallelism = 65;
    let files = bench.files();
    let error = payload.save_to(&bench.path).expect_err("it would not open");
    assert!(matches!(error, SaveError::DoesNotOpen), "{error}");
    assert_eq!(fs::read(&bench.path).expect("the file"), bytes);
    // The lock beside the file stays, the file that was refused does not.
    assert_eq!(bench.files(), files + 1);
}

#[test]
fn the_current_password_is_told_from_any_other() {
    let bench = bench(OLD, true);
    let document = bench.open(OLD).expect("it opens");
    assert!(document.has_password());
    assert!(document.is_opened_by(OLD));
    for wrong in ["", " ", "old passwor", "Old password", NEW] {
        assert!(!document.is_opened_by(wrong), "{wrong:?}");
    }
}

/// Such a vault has no current password to ask for, and it can get one.
#[test]
fn a_vault_with_a_key_file_alone_can_get_a_password() {
    let bench = bench("", true);
    let mut document = bench.open("").expect("the key file opens it");
    assert!(!document.has_password());
    assert!(document.is_opened_by(""));
    assert!(!document.is_opened_by(OLD));

    let new = document.new_key(NEW);
    let payload = document.save_payload().with_key(&new);
    payload.save_to(&bench.path).expect("it is saved");
    document.take_key(new, false);
    assert!(document.has_password() && document.is_opened_by(NEW));
    assert!(!document.is_opened_by(""));
    assert!(bench.opens(NEW) && !bench.opens(""));
}

#[test]
fn a_cloud_copy_opens_with_a_former_key_until_it_has_the_new_one() {
    let bench = bench(OLD, false);
    let mut document = bench.open(OLD).expect("it opens");
    let old_copy = fs::read(&bench.path).expect("the file");
    let mut numbers = vec![document.key_number()];
    for password in ["second", "third"] {
        let new = document.new_key(password);
        let payload = document.save_payload().with_key(&new);
        payload.save_to(&bench.path).expect("it is saved");
        document.take_key(new, true);
        numbers.push(document.key_number());
    }
    let (_, key) = open_with_one_of(&old_copy, document.keys_of_the_cloud_copy())
        .expect("the first key still fits");
    assert_eq!(key, 2);
    let current = fs::read(&bench.path).expect("the file");
    let (_, key) = open_with_one_of(&current, document.keys_of_the_cloud_copy()).expect("opens");
    assert_eq!(key, 0);

    // A push from before the changes says nothing about the new keys, and one
    // from between them ends the first.
    let left = [2, 1, 0].into_iter();
    for (number, left) in numbers.into_iter().zip(left) {
        document.the_cloud_has(number);
        assert_eq!(document.former_key_count(), left);
        let current = open_with_one_of(&current, document.keys_of_the_cloud_copy());
        assert_eq!(current.expect("it still opens").1, 0);
    }
    let error = open_with_one_of(&old_copy, document.keys_of_the_cloud_copy())
        .expect_err("whoever knows the old password is out");
    assert!(is_wrong_key(&error));

    // A vault that is on this Mac alone needs none of it.
    let new = document.new_key("fourth");
    document.take_key(new, false);
    assert_eq!(document.former_key_count(), 0);
}

/// The number comes with the bytes, from whoever wrote them: the vault itself
/// hears of its new key later.
/// Somebody has typed the password of the file there. It is no key of this vault,
/// and nobody needs it once the file has that one.
#[test]
fn the_key_of_the_file_there_goes_once_that_has_the_one_of_the_vault() {
    let here = bench(NEW, false);
    let there = fs::read(&bench(OLD, false).path).expect("the file there");
    let opens_with = |document: &VaultDocument| {
        let opened = open_with_one_of(&there, document.keys_of_the_cloud_copy());
        opened.ok().map(|(_, at)| at)
    };
    let ends: [fn(&mut VaultDocument); 2] = [
        |document| document.the_cloud_has(document.key_number()),
        VaultDocument::forget_former_keys,
    ];
    for end in ends {
        let mut document = here.open(NEW).expect("it opens");
        assert_eq!(opens_with(&document), None);
        assert!(!document.the_cloud_may_have_an_old_key());
        // Its own is no other one. Nobody has to try it twice.
        document.the_file_there_has(document.key_with(NEW));
        assert_eq!(document.keys_of_the_cloud_copy().len(), 1);
        assert!(!document.the_cloud_may_have_an_old_key());
        document.the_file_there_has(document.key_with(OLD));
        assert_eq!(opens_with(&document), Some(1), "after its own");
        assert!(document.the_cloud_may_have_an_old_key());
        assert!(document.is_opened_by(NEW) && !document.is_opened_by(OLD));
        end(&mut document);
        assert_eq!(opens_with(&document), None);
        assert!(!document.the_cloud_may_have_an_old_key());
    }
}

#[test]
fn the_bytes_of_the_file_say_which_key_opens_them() {
    let bench = bench(OLD, false);
    let mut document = bench.open(OLD).expect("it opens");
    let first = document.key_number();
    let read = document.read_current_bytes().expect("the file");
    assert_eq!(read.key, first);

    let new = document.new_key(NEW);
    let payload = document.save_payload().with_key(&new);
    let receipt = payload.save_to(&bench.path).expect("it is saved");
    let read = document.read_current_bytes().expect("the file");
    assert_eq!(document.key_number(), first, "nobody has told the vault");
    assert!(read.key > first);
    assert_eq!(receipt.published().key, read.key);
    let again = document.confirm_last_save(&bench.path)().expect("it is there");
    assert_eq!(again.published().key, read.key);
    let opens = open_with_one_of(&read.bytes, vec![document.key_with(NEW)]);
    assert!(opens.is_ok());

    // The cloud got it before the vault heard of it. Then no old key is kept.
    document.the_cloud_has(read.key);
    document.take_key(new, true);
    assert_eq!(document.key_number(), read.key);
    assert_eq!(document.former_key_count(), 0);
    assert!(!document.the_cloud_may_have_an_old_key());
    // The next one counts from there, and a new copy knows of none.
    let next = document.new_key("third");
    document.take_key(next, true);
    assert!(document.the_cloud_may_have_an_old_key());
    document.the_cloud_has(document.key_number());
    document.forget_former_keys();
    let next = document.new_key("fourth");
    document.take_key(next, true);
    assert_eq!(document.former_key_count(), 1);
}

/// What is wrong with the file itself is not tried again with every key.
#[test]
fn only_a_wrong_key_makes_the_next_one_worth_a_try() {
    let document = bench(OLD, false).open(OLD).expect("it opens");
    let keys = || vec![document.key_with(NEW), document.key_with(OLD)];
    let error = open_with_one_of(b"no vault at all", keys()).expect_err("no vault");
    assert!(!is_wrong_key(&error));
    assert!(open_with_one_of(b"", Vec::new()).is_err());
}

#[test]
fn a_new_key_says_nothing_about_itself() {
    let document = bench(OLD, false).open(OLD).expect("it opens");
    let said = format!("{:?}", document.new_key("SENTINEL-NEW"));
    assert_eq!(said, "NewKey { .. }");
}
