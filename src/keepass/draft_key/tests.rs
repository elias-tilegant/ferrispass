use std::cell::Cell;

use keepass::config::DatabaseVersion;

use super::*;
use crate::keepass::packed::tests::Dice;

thread_local! {
    static KEYS: Cell<usize> = const { Cell::new(0) };
    static ROLLS: Cell<usize> = const { Cell::new(usize::MAX) };
    static REFUSED: Cell<usize> = const { Cell::new(0) };
}

/// How many keys for drafts there are on this thread, which is where a test of
/// the app does what it does in the background. For whoever wants to know that
/// a lock leaves none.
pub(crate) fn keys_there() -> usize {
    KEYS.get()
}

/// From here on the system has random numbers only so many times. A key takes
/// one of them, and so does each seal.
pub(crate) fn rolls_left(count: usize) {
    ROLLS.set(count);
    REFUSED.set(0);
}

/// How often it had none since then.
pub(crate) fn refused() -> usize {
    REFUSED.get()
}

pub(super) fn is_refused() -> bool {
    let left = ROLLS.get();
    ROLLS.set(left.saturating_sub(1));
    REFUSED.set(REFUSED.get() + usize::from(left == 0));
    left == 0
}

/// Goes with its key, whoever has that.
pub(super) struct There;

impl There {
    pub(super) fn new() -> Self {
        KEYS.set(KEYS.get() + 1);
        Self
    }
}

impl Drop for There {
    fn drop(&mut self) {
        KEYS.set(KEYS.get() - 1);
    }
}

impl DraftKey {
    pub(crate) fn file_for_test(&self) -> &[u8] {
        &self.wrapped.file
    }
}

impl SealedDraft {
    /// All that is there of it, in one piece.
    pub(crate) fn bytes_for_test(&self) -> Vec<u8> {
        let numbers: [&[u8]; 2] = [&self.nonce, &self.tag];
        [&numbers.concat(), &*self.wrapped.file, &self.sealed]
            .map(Vec::as_slice)
            .concat()
    }

    /// It is not what was sealed any more.
    pub(crate) fn damage_for_test(&mut self) {
        self.sealed[0] ^= 1;
    }

    /// Nor is the file with its key: half of that is gone.
    pub(crate) fn damage_the_file_for_test(&mut self) {
        let Wrapped { file, cost } = &*self.wrapped;
        let file = Zeroizing::new(file[..file.len() / 2].to_vec());
        let cost = cost.clone();
        self.wrapped = Arc::new(Wrapped { file, cost });
    }
}

const SETTINGS: KdfConfig = KdfConfig::Aes { rounds: 1_000 };

fn vault_key(password: &str) -> DatabaseKey {
    DatabaseKey::new().with_password(password)
}

fn made() -> DraftKey {
    DraftKey::make(SETTINGS, vault_key("pw")).expect("a key")
}

const TEXT: &[u8] = b"a draft with a \xc3\xa9 in it";

fn seal(key: &DraftKey, text: &[u8]) -> SealedDraft {
    key.seal(Zeroizing::new(text.to_vec())).expect("sealed")
}

/// Whether `part` is somewhere in `bytes`.
fn has(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

#[test]
fn the_key_of_the_vault_brings_the_draft_back() {
    let key = made();
    let sealed = seal(&key, TEXT);
    let locked = sealed.locked();
    drop(key);

    let key = locked.open(vault_key("pw")).expect("the same key");
    assert_eq!(key.open(&sealed).expect("the draft").as_slice(), TEXT);
    // What came back seals the next draft as well.
    let next = seal(&key, b"another one");
    let again = next.locked().open(vault_key("pw")).expect("the same key");
    assert_eq!(again.open(&next).expect("it").as_slice(), b"another one");
}

#[test]
fn another_key_opens_nothing() {
    let sealed = seal(&made(), TEXT);

    let why = sealed.locked().open(vault_key("other")).err();
    assert_eq!(why, Some(NotOpened::AnotherKey));
    assert!(made().open(&sealed).is_none(), "another key for drafts");
}

/// All that stays in memory at a lock: neither the draft, nor its key, in either
/// of the ways it is written.
#[test]
fn what_stays_has_neither_the_draft_nor_its_key() {
    let key = made();
    let random = Zeroizing::new(key.random.to_vec());
    let written = as_text(&key.random);
    let sealed = seal(&key, TEXT);
    drop(key);

    let SealedDraft {
        wrapped,
        nonce,
        tag,
        sealed,
    } = sealed;
    for bytes in [&*wrapped.file, &sealed, &nonce.to_vec(), &tag.to_vec()] {
        for part in TEXT.windows(8) {
            assert!(!has(bytes, part), "a piece of the draft");
        }
        assert!(!has(bytes, &random) && !has(bytes, written.as_bytes()));
    }
}

/// The text is overwritten where it was, and that memory is what stays.
#[test]
fn a_draft_is_sealed_where_it_lies() {
    let text = Zeroizing::new(TEXT.to_vec());
    let place = text.as_ptr();
    let sealed = made().seal(text).expect("sealed");

    assert_eq!(sealed.sealed.as_ptr(), place);
    assert_eq!(sealed.sealed.len(), TEXT.len());
}

/// A guess on the tiny file has to cost what one on the vault costs. The file
/// says itself what it costs, so it is read from there.
#[test]
fn a_guess_costs_what_it_costs_on_the_vault() {
    // The settings of a new vault are of another kind.
    let of_a_new_one = DatabaseConfig::default().kdf_config;
    assert!(!matches!(of_a_new_one, KdfConfig::Aes { .. }));
    for cost in [SETTINGS, KdfConfig::Aes { rounds: 7_000 }, of_a_new_one] {
        let key = DraftKey::make(cost.clone(), vault_key("pw")).expect("a key");
        let opened = Database::parse(&key.wrapped.file, vault_key("pw")).expect("the file");
        assert_eq!(opened.config.kdf_config, cost);
        assert_eq!(*seal(&key, TEXT).cost(), cost);
    }
}

/// Nobody can write such a vault, and its entries can be edited all the same.
/// The file for the key is a new one that costs as much.
#[test]
fn a_vault_in_an_old_format_has_a_key_too() {
    let vault = include_bytes!("../../../tests/fixtures/kdbx3/keepass-rs.kdbx");
    let vault = Database::parse(vault, vault_key("demopass")).expect("the vault");
    assert!(matches!(vault.config.version, DatabaseVersion::KDB3(_)));
    let cost = vault.config.kdf_config;
    let key = DraftKey::make(cost.clone(), vault_key("demopass")).expect("a key");
    let opened = Database::parse(&key.wrapped.file, vault_key("demopass")).expect("the file");
    assert!(matches!(opened.config.version, DatabaseVersion::KDB4(_)));
    assert_eq!(opened.config.kdf_config, cost);
}

#[test]
fn a_byte_that_changed_opens_nothing() {
    let key = made();
    let mut dice = Dice(7);
    for run in 0..200 {
        let mut sealed = seal(&key, TEXT);
        let bit = 1 << dice.below(8);
        match run % 4 {
            0 => sealed.nonce[dice.below(24)] ^= bit,
            1 => sealed.tag[dice.below(16)] ^= bit,
            2 => sealed.sealed[dice.below(TEXT.len())] ^= bit,
            _ => sealed.sealed.truncate(dice.below(TEXT.len())),
        }
        assert!(key.open(&sealed).is_none(), "run {run}");
    }
}

/// The tiny file is a KeePass file, and that says itself when it is damaged.
#[test]
fn a_damaged_file_gives_no_key() {
    let sealed = seal(&made(), TEXT);
    let mut dice = Dice(11);
    for run in 0..60 {
        let mut file = sealed.wrapped.file.clone();
        // Not among the settings of the key derivation, which could ask for a
        // gigabyte then.
        let at = file.len() - 1 - dice.below(200);
        if run % 3 == 0 {
            file.truncate(at);
        } else {
            file[at] ^= 1 << dice.below(8);
        }
        let cost = sealed.wrapped.cost.clone();
        let locked = Locked(Arc::new(Wrapped { file, cost }));
        match locked.open(vault_key("pw")) {
            Ok(key) => assert!(key.open(&sealed).is_some(), "{run}"),
            // It is not the key that is wrong, so nobody may say so.
            Err(why) => assert_eq!(why, NotOpened::Damaged, "{run}"),
        }
    }
}

#[test]
fn no_two_drafts_are_sealed_with_the_same_numbers() {
    let key = made();
    let [one, two] = [seal(&key, TEXT), seal(&key, TEXT)];

    assert_ne!(one.nonce, two.nonce);
    assert_ne!(one.sealed, two.sealed);
    assert_ne!(*made().random, *made().random);
}

#[test]
fn the_key_survives_being_written_down() {
    let random = made().random;

    assert_eq!(of_text(&as_text(&random)), Some(random));
    assert_eq!(of_text(""), None);
    assert_eq!(of_text(&"g".repeat(64)), None);
    assert_eq!(of_text(&"0".repeat(63)), None);
    assert_eq!(of_text(&"é".repeat(32)), None);
}

#[test]
fn nothing_of_it_is_printed() {
    let key = made();
    let sealed = seal(&key, TEXT);

    assert_eq!(
        format!("{key:?} {sealed:?}"),
        "DraftKey { .. } SealedDraft { .. }"
    );
}

/// The key has to stay in memory that is wiped. Checked at compile time, as for
/// `EntryDraft`: reading the freed memory to prove it is undefined behavior.
const _: fn(&DraftKey, XChaCha20Poly1305) = |key, cipher| {
    fn wipes_on_drop(_: &Zeroizing<[u8; KEY_BYTES]>) {}
    wipes_on_drop(&key.random);
    fn wipes_itself(_: impl zeroize::ZeroizeOnDrop) {}
    wipes_itself(cipher);
};
