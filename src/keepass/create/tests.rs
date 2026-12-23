use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::keepass::limits;

const PASSWORD: &str = "regen tuba blechdach sieben";

fn cheap() -> KdfConfig {
    kdf(1024 * 1024, 1, 1)
}

fn password() -> Zeroizing<String> {
    Zeroizing::new(PASSWORD.to_owned())
}

fn make(path: &Path) -> Result<VaultDocument, CreateError> {
    create_with(path, "Persönlich", password(), cheap(), read_back)
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_vault_is_open_empty_and_can_be_saved() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("FerrisPass/Persönlich.kdbx");
    let mut vault = make(&path).unwrap();

    assert_eq!(vault.snapshot().root.entries.len(), 0);
    let root = vault.snapshot().root.id.clone();
    vault.create_group(&root, "Zuhause").unwrap();
    vault.save_payload().save_to(&path).unwrap();
    let again = KeePassRepository::open_with_password(&path, PASSWORD).unwrap();
    let folders: Vec<&str> = (again.snapshot().root.groups.iter())
        .map(|group| group.name.as_str())
        .collect();
    assert_eq!(folders, [super::super::document::RECYCLE_BIN, "Zuhause"]);
}

#[test]
fn the_file_says_what_every_keepass_program_goes_by() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("Persönlich.kdbx");
    make(&path).unwrap();
    let vault = KeePassRepository::open_with_password(&path, PASSWORD).unwrap();
    let database = vault.database();

    assert!(matches!(
        database.config.version,
        keepass::config::DatabaseVersion::KDB4(_)
    ));
    assert_eq!(database.config.kdf_config, cheap());
    let meta = &database.meta;
    assert_eq!(meta.database_name.as_deref(), Some("Persönlich"));
    assert_eq!(database.root().name, "Persönlich");
    assert_eq!(meta.recyclebin_enabled, Some(true));
    let bin = database.recycle_bin().expect("the bin is there");
    assert_eq!(meta.recyclebin_uuid, Some(bin.id().uuid()));
    assert_eq!(meta.history_max_items, Some(10));
    assert_eq!(meta.history_max_size, Some(6 * 1024 * 1024));
    assert!(meta.master_key_changed.is_some());
    // For this person only, like every other vault FerrisPass writes.
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// The real settings, without waiting for them: strong enough, and opened by
/// FerrisPass without a question.
#[test]
fn guessing_is_expensive_and_unlocking_asks_nothing() {
    let home = tempfile::tempdir().unwrap();
    let KdfConfig::Argon2id {
        iterations,
        memory,
        parallelism,
        ..
    } = kdf(MEMORY, PASSES, LANES)
    else {
        panic!("not Argon2id");
    };
    assert_eq!(memory, 64 * 1024 * 1024);
    let work = memory * iterations;
    let gib = 1024 * 1024 * 1024;
    assert!((5 * gib..8 * gib).contains(&work), "{work}");
    let cost = limits::KdfCost {
        variant: limits::Argon2Variant::Argon2id,
        memory,
        iterations,
        parallelism,
    };
    assert!(cost.estimated_seconds() <= 2);

    // The same header as a real one, with a key derived the cheap way.
    let path = home.path().join("a.kdbx");
    make(&path).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let replace = |bytes: &mut Vec<u8>, name: &[u8], value: &[u8]| {
        let at = bytes.windows(name.len()).position(|it| it == name).unwrap();
        let at = at + name.len() + 4;
        bytes[at..at + value.len()].copy_from_slice(value);
    };
    // A name in the header stands behind its length.
    replace(&mut bytes, b"\x01\0\0\0M", &memory.to_le_bytes());
    replace(&mut bytes, b"\x01\0\0\0I", &iterations.to_le_bytes());
    replace(&mut bytes, b"\x01\0\0\0P", &parallelism.to_le_bytes());
    limits::validate_kdbx_resources(&bytes).unwrap();
}

#[test]
fn an_existing_file_is_never_replaced() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("Persönlich.kdbx");
    fs::write(&path, "somebody's").unwrap();
    assert_eq!(make(&path).err(), Some(CreateError::NameTaken));
    assert_eq!(fs::read(&path).unwrap(), b"somebody's");
    assert_eq!(names_in(home.path()), ["Persönlich.kdbx"]);

    // Neither is what a link leads to, nor the link.
    let link = home.path().join("Link.kdbx");
    symlink(home.path().join("nowhere"), &link).unwrap();
    assert_eq!(make(&link).err(), Some(CreateError::NameTaken));
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());

    // iCloud Drive has it, only not on this Mac.
    fs::write(home.path().join(".Fern.kdbx.icloud"), "").unwrap();
    let away = home.path().join("Fern.kdbx");
    assert_eq!(make(&away).err(), Some(CreateError::NameTaken));
}

#[test]
fn a_folder_that_may_not_be_written_or_is_gone_says_so_and_stays_as_it_was() {
    let home = tempfile::tempdir().unwrap();
    let locked = home.path().join("locked");
    fs::create_dir(&locked).unwrap();
    let writable = |on: bool| {
        let mode = if on { 0o700 } else { 0o500 };
        fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
    };
    writable(false);
    assert_eq!(
        make(&locked.join("a.kdbx")).err(),
        Some(CreateError::NotAllowed)
    );
    assert_eq!(
        make(&locked.join("FerrisPass/a.kdbx")).err(),
        Some(CreateError::NotAllowed)
    );
    writable(true);
    assert!(names_in(&locked).is_empty());

    let gone = home.path().join("stick/FerrisPass/a.kdbx");
    assert_eq!(make(&gone).err(), Some(CreateError::FolderMissing));
    assert_eq!(names_in(home.path()), ["locked"]);
}

/// The name is too long for the disk, which only shows when the file is
/// written: the folder is there by then.
#[test]
fn a_write_that_fails_takes_its_folder_back() {
    let home = tempfile::tempdir().unwrap();
    let long = format!("FerrisPass/{}.kdbx", "a".repeat(240));
    assert_eq!(
        make(&home.path().join(long)).err(),
        Some(CreateError::Other)
    );
    assert!(names_in(home.path()).is_empty());

    // A folder that was there stays, and so does what is in it.
    let folder = home.path().join("FerrisPass");
    fs::create_dir(&folder).unwrap();
    let long = folder.join(format!("{}.kdbx", "a".repeat(240)));
    assert_eq!(make(&long).err(), Some(CreateError::Other));
    assert_eq!(names_in(home.path()), ["FerrisPass"]);
}

#[test]
fn a_file_that_cannot_be_read_back_is_deleted_again() {
    let fails = |_: &Path, _| Err(io::Error::other("a bad disk").into());
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("FerrisPass/a.kdbx");
    let made = create_with(&path, "a", password(), cheap(), fails);
    assert_eq!(made.err(), Some(CreateError::NotReadable));
    assert!(names_in(home.path()).is_empty());

    // By then somebody else has put another file there.
    let replaced = |path: &Path, _| {
        fs::write(path, "somebody's").unwrap();
        Err(io::Error::other("a bad disk").into())
    };
    let made = create_with(&path, "a", password(), cheap(), replaced);
    assert_eq!(made.err(), Some(CreateError::NotReadable));
    assert_eq!(fs::read(&path).unwrap(), b"somebody's");
}

#[test]
fn every_failed_save_has_a_name_here() {
    let named = [
        (SaveTrouble::NoRoom, CreateError::NoRoom),
        (SaveTrouble::NotAllowed, CreateError::NotAllowed),
        (SaveTrouble::Missing, CreateError::FolderMissing),
        (SaveTrouble::ChangedElsewhere, CreateError::NameTaken),
        (SaveTrouble::Other, CreateError::Other),
        (SaveTrouble::InUse, CreateError::Other),
    ];
    for (trouble, error) in named {
        assert_eq!(CreateError::from(trouble), error);
    }
}

/// With the real settings, for `keepassxc-cli` to open. Slow without
/// optimization, so it runs by hand:
///
/// ```sh
/// FERRISPASS_NEW_VAULT=/tmp/new.kdbx cargo test --release --lib \
///     a_vault_for_keepassxc -- --ignored --nocapture
/// ```
#[test]
#[ignore = "writes a vault to the path in FERRISPASS_NEW_VAULT"]
fn a_vault_for_keepassxc() {
    let path = std::env::var_os("FERRISPASS_NEW_VAULT").expect("a path");
    let begun = std::time::Instant::now();
    create_vault(Path::new(&path), "Persönlich", password()).unwrap();
    println!("written and read back in {:?}", begun.elapsed());
}
