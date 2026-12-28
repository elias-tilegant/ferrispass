//! What seals an entry that somebody still edits while the vault is locked.
//!
//! The text of the entry is a *draft*. At a lock it stays in memory, sealed, and
//! comes back after the vault was unlocked. This file has the seal, and
//! `app::state::drafts` when it is used.
//!
//! How it works:
//!
//! 1. Soon after an editor opens, FerrisPass rolls a key of its own for drafts,
//!    256 bits of the system's random source. That one is locked away in a tiny
//!    KeePass file that is only in memory: it has nothing in it but this key,
//!    and the key and the key derivation settings of the vault. Writing it takes
//!    as long as saving the vault does, so it is done in the background. The
//!    file is always KDBX 4, whatever the vault is. FerrisPass cannot write the
//!    older formats, but an entry of such a vault can be edited like any other.
//!    What a guess costs is in the settings of the key derivation, which KDBX 4
//!    knows all of, and not in the format.
//! 2. At the lock the draft is sealed with the random key. That takes no key
//!    derivation, so no lock ever waits. Then the random key is wiped. What is
//!    left is the tiny file and the sealed draft.
//! 3. After the vault was unlocked its key opens the tiny file, in the
//!    background, and the random key in it opens the draft.
//!
//! What it protects, and against whom: whoever gets a copy of the memory while
//! the vault is locked has neither the draft nor a key to it, but for the first
//! two cases below. They can try master passwords on the tiny file, and each try
//! costs exactly what it costs on the vault's file, which they would have as
//! well. That is why the draft is never sealed with something that comes from
//! the master password by a fast way: a guess on the draft would be the cheap
//! one then, and what it finds is the master password of the whole vault.
//!
//! What it does not protect from:
//!
//! - Somebody who reads the memory while a vault waits behind the lock with
//!   changes that are not in its file yet. That one stays decrypted there with
//!   its key, and this key opens the tiny file and so the draft.
//! - Somebody who reads it while the background still writes or reads the tiny
//!   file. A lock cannot stop a key derivation in the middle. So both keys are
//!   there, that of the vault and the random one, for up to as long as one
//!   takes. An unlock leaves the key of the vault there in the same way.
//! - Somebody who can read the memory while the vault is unlocked. The entry is
//!   on the screen then, and the random key and the key of the vault are in
//!   memory.
//! - Traces of the random key. The KeePass library does not wipe every buffer it
//!   writes and reads a file with, so parts of the tiny file can stay in memory
//!   that is free until something else is written there. The same is true of the
//!   vault's own contents whenever it is opened or saved.
//! - Traces of the draft in the text fields of the window. They are emptied at a
//!   lock, and what they held is freed and not wiped. Nor was it before.
//! - Losing the draft. It is nowhere but in memory, so it ends with FerrisPass.
//!   And a vault that has another key by the time it is unlocked cannot open it.
//!
//! What nobody can know:
//!
//! - Whether a file is a copy of the vault. A backup that was put back has the
//!   same root group, so it counts as the same vault and gets the draft.
//! - Whether the vault got another master password elsewhere, before the tiny
//!   file was tried. If FerrisPass locks again until then, the draft stays as it
//!   was, for the former one, up to the next unlock.
//!
//! No text of an entry and no key is in a log, an error or a `Debug` from here.

use std::fmt;
use std::sync::Arc;

use chacha20poly1305::aead::inout::InOutBuf;
use chacha20poly1305::aead::{AeadInOut, KeyInit};
use chacha20poly1305::{Tag, XChaCha20Poly1305, XNonce};
use keepass::config::{CompressionConfig, DatabaseConfig, KdfConfig};
use keepass::db::fields;
use keepass::{Database, DatabaseKey};
use rand::TryRngCore as _;
use rand::rngs::OsRng;
use zeroize::Zeroizing;

use super::document::is_wrong_key;

#[cfg(test)]
pub(crate) mod tests;

const KEY_BYTES: usize = 32;

/// The random key. It has one place in memory and is wiped there.
type Random = Box<Zeroizing<[u8; KEY_BYTES]>>;

/// The key for the drafts of a vault that is unlocked.
pub(crate) struct DraftKey {
    random: Random,
    wrapped: Arc<Wrapped>,
    #[cfg(test)]
    _there: tests::There,
}

/// The tiny file with the random key in it. Only the key of the vault opens it.
struct Wrapped {
    /// Wiped as well once it is not wanted any more: one that opens with the
    /// former master password is no smaller a find than the vault's old file.
    file: Zeroizing<Vec<u8>>,
    /// What a guess on it costs.
    cost: KdfConfig,
}

/// A draft while the vault is locked.
pub(crate) struct SealedDraft {
    wrapped: Arc<Wrapped>,
    nonce: XNonce,
    tag: Tag,
    sealed: Vec<u8>,
}

impl fmt::Debug for DraftKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("DraftKey").finish_non_exhaustive()
    }
}

impl fmt::Debug for SealedDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SealedDraft")
            .finish_non_exhaustive()
    }
}

/// The tiny file of a sealed draft, for whoever opens it in the background.
#[derive(Clone)]
pub(crate) struct Locked(Arc<Wrapped>);

/// Why a tiny file did not give its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotOpened {
    /// It was locked with another key than the vault has.
    AnotherKey,
    /// The key fits, or nobody can tell, and the file is not whole.
    Damaged,
}

impl DraftKey {
    /// Rolls a key and locks it away with that of the vault, on which a guess
    /// costs `cost`. It takes as long as saving the vault, so this belongs on a
    /// background thread. `None` if the system has no random numbers, or not
    /// the memory that the key derivation asks for.
    pub(crate) fn make(cost: KdfConfig, vault: DatabaseKey) -> Option<Self> {
        let mut random = Random::default();
        roll(random.as_mut_slice())?;
        let mut database = Database::with_config(DatabaseConfig {
            kdf_config: cost.clone(),
            // Packed it would go through more buffers that nobody wipes.
            compression_config: CompressionConfig::None,
            ..DatabaseConfig::default()
        });
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        // The library takes this copy over as it is and wipes it.
        entry.set_protected(fields::PASSWORD, String::clone(&as_text(&random)));
        let mut file = Zeroizing::default();
        database.save(&mut *file, vault).ok()?;
        let wrapped = Arc::new(Wrapped { file, cost });
        Some(Self {
            random,
            wrapped,
            #[cfg(test)]
            _there: tests::There::new(),
        })
    }

    /// Seals `draft` where it lies, so that no readable copy is left. `None` if
    /// the system has no random numbers.
    pub(crate) fn seal(&self, mut draft: Zeroizing<Vec<u8>>) -> Option<SealedDraft> {
        let mut nonce = XNonce::default();
        roll(&mut nonce)?;
        let text = InOutBuf::from(draft.as_mut_slice());
        let tag = self.cipher().encrypt_inout_detached(&nonce, &[], text);
        Some(SealedDraft {
            wrapped: Arc::clone(&self.wrapped),
            nonce,
            tag: tag.ok()?,
            sealed: std::mem::take(&mut *draft),
        })
    }

    /// The draft, if this is its key and not a byte of it has changed.
    pub(crate) fn open(&self, draft: &SealedDraft) -> Option<Zeroizing<Vec<u8>>> {
        let mut text = Zeroizing::new(draft.sealed.clone());
        let bytes = InOutBuf::from(text.as_mut_slice());
        let opened = self
            .cipher()
            .decrypt_inout_detached(&draft.nonce, &[], bytes, &draft.tag);
        opened.ok().map(|()| text)
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new((&**self.random).into())
    }
}

impl SealedDraft {
    /// The part that takes the key of the vault, see [`Locked::open`].
    pub(crate) fn locked(&self) -> Locked {
        Locked(Arc::clone(&self.wrapped))
    }

    /// What a guess on it costs.
    pub(crate) fn cost(&self) -> &KdfConfig {
        &self.wrapped.cost
    }
}

/// Drafts that were sealed with one key have the same file.
impl PartialEq for Locked {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Locked {
    /// The key of the draft, with that of the vault. It takes as long as
    /// opening the vault, so this belongs on a background thread.
    pub(crate) fn open(self, vault: DatabaseKey) -> Result<DraftKey, NotOpened> {
        let database = Database::parse(&self.0.file, vault).map_err(|error| {
            if is_wrong_key(&error) {
                NotOpened::AnotherKey
            } else {
                NotOpened::Damaged
            }
        })?;
        let mut entries = database.iter_all_entries();
        let written = entries
            .next()
            .and_then(|entry| of_text(entry.get(fields::PASSWORD)?));
        let random = written.ok_or(NotOpened::Damaged)?;
        Ok(DraftKey {
            random,
            wrapped: self.0,
            #[cfg(test)]
            _there: tests::There::new(),
        })
    }
}

/// Fills `bytes` from the system's random source, if that has any.
fn roll(bytes: &mut [u8]) -> Option<()> {
    #[cfg(test)]
    if tests::is_refused() {
        return None;
    }
    OsRng.try_fill_bytes(bytes).ok()
}

/// Two letters for each byte, for the file.
fn as_text(random: &Random) -> Zeroizing<String> {
    let mut text = Zeroizing::new(String::with_capacity(2 * KEY_BYTES));
    for byte in random.iter() {
        for half in [byte >> 4, byte & 15] {
            text.push(char::from(b"0123456789abcdef"[usize::from(half)]));
        }
    }
    text
}

fn of_text(text: &str) -> Option<Random> {
    let mut random = Random::default();
    if text.len() != 2 * random.len() || !text.is_ascii() {
        return None;
    }
    for (byte, at) in random.iter_mut().zip((0..).step_by(2)) {
        *byte = u8::from_str_radix(text.get(at..at + 2)?, 16).ok()?;
    }
    Some(random)
}
