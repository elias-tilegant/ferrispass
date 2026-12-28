//! Entries that wait behind the lock until their vault is unlocked again.
//!
//! A lock takes the editor of an entry away, and what was typed there comes
//! back with the vault. In between it is sealed. How, and against whom that
//! helps, is in [`crate::keepass::draft_key`]. Here is when it happens:
//!
//! - An editor asks for the key of the drafts when it opens, and again whenever
//!   the state has changed ([`AppState::readies_a_draft_key`]). There is one for
//!   each vault that is unlocked. It is made in the background, and anew once the
//!   vault has another key or other settings: a draft is never sealed with
//!   something that opens more easily than the vault, or not at all.
//! - Right before a lock the main window hands over what is in its editor
//!   ([`AppState::keep_draft`]). If the key is not there yet, in the first moment
//!   of an editor, the draft is lost and somebody is told. No lock waits for it.
//! - The lock takes every key for drafts away, before the vaults go.
//! - Whenever no entry is edited, the main window asks for a draft of the vault
//!   that is on the screen ([`AppState::bring_back_a_draft`]). The first time
//!   that only opens the key, in the background, and the state says so once it is
//!   there.
//!
//! A draft belongs to the file of its vault, as the list of vaults does. So it
//! waits there also while other vaults are unlocked, and for as long as FerrisPass
//! runs. There can be more than one for a vault, if the first one was not back yet
//! when somebody began another entry. The newest one comes back first.

use gpui::Task;
use keepass::config::DatabaseConfig;

use super::*;
use crate::app::editor::{Draft, EditSession};
use crate::keepass::draft_key::{DraftKey, SealedDraft};
use crate::keepass::packed::{Packed, Packer, Unpacker};

#[cfg(test)]
mod tests;

#[derive(Debug, Default)]
pub(super) struct Drafts {
    /// For the vaults that are unlocked and had an editor open.
    keys: HashMap<VaultSessionId, KeyOfAVault>,
    /// The newest one last.
    waiting: Vec<Waiting>,
    /// How many have waited here so far.
    count: u64,
    /// The lock that is under way takes a draft with it.
    is_lost: bool,
    /// Somebody wanted to quit and was told that this loses a draft.
    warned_before_quitting: bool,
}

#[derive(Debug)]
struct KeyOfAVault {
    /// The key and the settings of the vault that it was made with.
    vault: KeyNumber,
    settings: DatabaseConfig,
    key: Making,
}

#[derive(Debug)]
enum Making {
    /// Dropped, it does not begin any more.
    UnderWay(#[expect(dead_code, reason = "held for as long as it is wanted")] Task<()>),
    Done(DraftKey),
    /// There is none for this vault.
    Failed,
}

#[derive(Debug)]
struct Waiting {
    number: u64,
    /// The file of its vault.
    path: PathBuf,
    draft: SealedDraft,
    key: Opening,
}

/// How far the key of a draft is. The lock puts it back to the first.
#[derive(Debug)]
enum Opening {
    Not,
    UnderWay(#[expect(dead_code, reason = "held for as long as it is wanted")] Task<()>),
    Done(DraftKey),
}

impl Packed for VaultSessionId {
    fn pack(&self, to: &mut Packer) {
        self.0.pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        u64::unpack(from).map(Self)
    }
}

impl KeyOfAVault {
    fn is_for(&self, document: &VaultDocument) -> bool {
        let settings = &document.database().config;
        self.vault == document.key_number() && self.settings == *settings
    }
}

impl Drafts {
    /// Every lock begins with this. What waits stays, and nothing here opens it.
    pub(super) fn forget_the_keys(&mut self) {
        self.keys.clear();
        for waiting in &mut self.waiting {
            waiting.key = Opening::Not;
        }
    }

    /// The vault is not unlocked any more, and others are.
    pub(super) fn forget_the_key_of(&mut self, vault: VaultSessionId) {
        self.keys.remove(&vault);
    }
}

impl AppState {
    fn vault_in_front(&self) -> Option<(VaultSessionId, &Path, &VaultDocument)> {
        match &self.vault {
            VaultStatus::Open { path, document, .. } => {
                Some((self.active_vault_session_id?, path, document))
            }
            _ => None,
        }
    }

    /// Makes the key that seals what is typed into an entry of the vault in
    /// front, unless it is there. It is ready about as long after this as the
    /// vault takes to unlock.
    pub(crate) fn readies_a_draft_key(&mut self, cx: &mut Context<Self>) {
        let Some((vault, _, document)) = self.vault_in_front() else {
            return;
        };
        let known = self.drafts.keys.get(&vault);
        if known.is_some_and(|known| known.is_for(document)) {
            return;
        }
        let (number, settings) = (document.key_number(), document.database().config.clone());
        let (key, cost) = (document.database_key(), settings.kdf_config.clone());
        let made = cx.background_spawn(async move { DraftKey::make(cost, key) });
        let task = cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |state, _| {
                // A lock or a newer one has dropped this task, so it is about the
                // one that is there.
                if let Some(known) = state.drafts.keys.get_mut(&vault) {
                    known.key = made.map_or(Making::Failed, Making::Done);
                }
            });
        });
        let known = KeyOfAVault {
            vault: number,
            settings,
            key: Making::UnderWay(task),
        };
        self.drafts.keys.insert(vault, known);
    }

    /// Seals what is in an editor, right before a lock. The editor goes with the
    /// lock. Whether that worked is what [`Self::has_lost_a_draft`] says.
    pub(crate) fn keep_draft(
        &mut self,
        session: &EditSession,
        odd_date: &Option<Zeroizing<String>>,
    ) {
        let sealed = self.sealed(session, odd_date);
        self.drafts.is_lost = sealed.is_none();
        let Some((path, draft)) = sealed else {
            return;
        };
        self.drafts.count += 1;
        self.drafts.warned_before_quitting = false;
        self.drafts.waiting.push(Waiting {
            number: self.drafts.count,
            path,
            draft,
            key: Opening::Not,
        });
    }

    fn sealed(
        &self,
        session: &EditSession,
        odd_date: &Option<Zeroizing<String>>,
    ) -> Option<(PathBuf, SealedDraft)> {
        let (vault, path, document) = self.vault_in_front()?;
        if session.vault() != vault {
            return None;
        }
        let known = self.drafts.keys.get(&vault)?;
        let Making::Done(key) = &known.key else {
            return None;
        };
        // One for the settings before a change would open too easily, and one for
        // the key before it not at all.
        if !known.is_for(document) {
            return None;
        }
        let draft = key.seal(Draft::bytes_of(session, odd_date))?;
        Some((path.to_path_buf(), draft))
    }

    /// Whether the lock that is under way takes a draft with it. Said once.
    pub(crate) fn has_lost_a_draft(&mut self) -> bool {
        std::mem::take(&mut self.drafts.is_lost)
    }

    /// Whether an entry of the vault at `path` waits here.
    pub(crate) fn has_a_draft_of(&self, path: &Path) -> bool {
        self.drafts.waiting.iter().any(|draft| draft.path == path)
    }

    /// The same for any vault.
    pub(crate) fn a_draft_waits(&self) -> bool {
        !self.drafts.waiting.is_empty()
    }

    /// Whether to say that quitting loses an entry that waits here. Said once:
    /// whoever asks again has read it.
    pub(crate) fn warns_of_a_draft(&mut self) -> bool {
        let warned = &mut self.drafts.warned_before_quitting;
        *warned = !self.drafts.waiting.is_empty() && !*warned;
        *warned
    }

    /// The entry that waits for the vault in front, for a window that edits
    /// none. If its key is still locked away, this begins to open it, and the
    /// state tells its observers once it is there.
    pub(crate) fn bring_back_a_draft(&mut self, cx: &mut Context<Self>) -> Option<Draft> {
        let (vault, path, document) = self.vault_in_front()?;
        let mut waiting = self.drafts.waiting.iter();
        let at = waiting.rposition(|draft| draft.path == path)?;
        let waiting = &self.drafts.waiting[at];
        match &waiting.key {
            Opening::UnderWay(_) => return None,
            Opening::Done(_) => {}
            Opening::Not => {
                let (number, locked) = (waiting.number, waiting.draft.locked());
                let key = document.database_key();
                let opened = cx.background_spawn(async move { locked.open(key) });
                let task = cx.spawn(async move |this, cx| {
                    let opened = opened.await;
                    let _ = this.update(cx, |state, cx| {
                        state.draft_key_is_here(number, opened);
                        cx.notify();
                    });
                });
                self.drafts.waiting[at].key = Opening::UnderWay(task);
                return None;
            }
        }
        let known = KeyOfAVault {
            vault: document.key_number(),
            settings: document.database().config.clone(),
            key: Making::Failed,
        };
        let waiting = self.drafts.waiting.remove(at);
        self.drafts.warned_before_quitting = false;
        let Opening::Done(key) = waiting.key else {
            return None;
        };
        let bytes = key.open(&waiting.draft);
        let draft = bytes.and_then(|bytes| Draft::of_bytes(&bytes, vault));
        // The next lock can come right away. The vault can have got harder to
        // open meanwhile, and then this one is not good enough any more.
        if key.costs(&known.settings) {
            let key = Making::Done(key);
            self.drafts.keys.insert(vault, KeyOfAVault { key, ..known });
        }
        if draft.is_none() {
            self.says_that_a_draft_is_lost();
        }
        draft
    }

    /// `key` is `None` if that of the vault did not open it: it is another one
    /// than at the lock, and nobody can bring the draft back any more.
    fn draft_key_is_here(&mut self, number: u64, key: Option<DraftKey>) {
        let mut waiting = self.drafts.waiting.iter();
        let Some(at) = waiting.position(|draft| draft.number == number) else {
            return;
        };
        if let Some(key) = key {
            self.drafts.waiting[at].key = Opening::Done(key);
            return;
        }
        self.drafts.waiting.remove(at);
        self.says_that_a_draft_is_lost();
    }

    fn says_that_a_draft_is_lost(&mut self) {
        self.leave_pending_notice(crate::tr!("notice.draft_not_opened"));
    }
}
