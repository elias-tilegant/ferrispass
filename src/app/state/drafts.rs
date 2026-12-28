//! Entries that wait behind the lock until their vault is unlocked again.
//!
//! A lock takes the editor of an entry away, and what was typed there comes
//! back with the vault. In between it is sealed. How, and against whom that
//! helps, is in [`crate::keepass::draft_key`]. Here is when it happens:
//!
//! - An editor asks for the key of the drafts when it opens
//!   ([`AppState::readies_a_draft_key`]), and again whenever the state has
//!   changed. There is one for each vault that is unlocked. It is made in the
//!   background, and anew once the vault has another key or costs something else
//!   to open. The one before goes then, whether or not a new one is needed. If
//!   none could be made, the next try comes by itself after a while, for as long
//!   as an editor or a draft needs one.
//! - Right before a lock the main window hands over what is in its editor
//!   ([`AppState::keep_draft`]). If the key is not there yet, in the first moment
//!   of an editor, the draft is lost and somebody is told. No lock waits for it.
//! - The lock takes every key for drafts away, before the vaults go.
//! - Once a vault is unlocked, all that waits for it is opened in the background
//!   ([`AppState::looks_after_the_drafts`]). From then on a draft only waits for
//!   the main window, which asks for the newest one whenever nobody edits an
//!   entry ([`AppState::bring_back_a_draft`]).
//!
//! **A draft is never easier to open than its vault, and never for another key.**
//! Both are what [`Door`] stands for, and every key for drafts is kept with the
//! one it was made for or opened by. A vault can get another master password or
//! other settings while a draft still waits for a free editor. Then the draft is
//! sealed anew, as soon as there is a key for the vault as it is now. If a lock
//! comes before that, the draft goes and somebody is told: better that than one
//! that the former master password still opens.
//!
//! A draft belongs to the file of its vault, as the list of vaults does. So it
//! waits there also while other vaults are unlocked, and for as long as FerrisPass
//! runs. If another vault is in that place by then, it does not get the draft.
//! There can be more than one for a vault, if the first one was not back yet when
//! somebody began another entry. The newest one comes back first.

use std::rc::Weak;

use gpui::Task;
use keepass::config::KdfConfig;

use super::*;
use crate::app::editor::{Draft, EditSession, NoDraft};
use crate::keepass::draft_key::{DraftKey, Locked, NotOpened, SealedDraft};
use crate::keepass::packed::{Packed, Packer, Unpacker};

#[cfg(test)]
mod tests;

/// How long after a failure the next try for a key comes. Whoever opens an
/// editor gets one at once.
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Drafts {
    /// For the vaults that are unlocked and had an editor open, or a draft.
    keys: HashMap<VaultSessionId, KeyOfAVault>,
    /// The vaults whose drafts are being opened, and the key that does it.
    openings: HashMap<VaultSessionId, Opening>,
    /// The vault of the editor that is open, for as long as that is there.
    editor: Weak<VaultSessionId>,
    /// The newest one last.
    waiting: Vec<Waiting>,
    /// Somebody wanted to quit and was told that this loses what waits here.
    warned_before_quitting: bool,
}

/// An editor has it for as long as it is open. That is how a key which is not
/// ready yet knows whether anybody still needs it.
#[derive(Debug)]
pub(crate) struct NeedsAKey(
    #[expect(dead_code, reason = "held for as long as the editor is open")] Rc<VaultSessionId>,
);

/// What it takes to get at a draft: the key of its vault, by the number it has
/// for as long as the vault is unlocked, and what each guess at it costs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Door {
    vault: VaultSessionId,
    key: KeyNumber,
    cost: KdfConfig,
}

#[derive(Debug)]
struct KeyOfAVault {
    door: Door,
    key: Making,
}

#[derive(Debug)]
enum Making {
    /// Dropped, it does not begin any more.
    UnderWay(#[expect(dead_code, reason = "held for as long as it is wanted")] Task<()>),
    Done(Rc<DraftKey>),
    /// The next try, which begins once it is time for that.
    Failed(#[expect(dead_code, reason = "dropped, it does not come")] Task<()>),
}

#[derive(Debug)]
struct Opening {
    key: KeyNumber,
    _task: Task<()>,
}

#[derive(Debug)]
struct Waiting {
    /// The file of its vault.
    path: PathBuf,
    draft: SealedDraft,
    /// The key of the draft and what it was locked away with. Not while the
    /// vault is locked.
    opened: Option<(Door, Rc<DraftKey>)>,
}

/// Why what somebody has typed does not come back.
#[derive(Clone, Copy, Debug)]
enum Lost {
    /// It was in an editor at a lock, and there was nothing to seal it with.
    NotSealed,
    /// It waited, and a lock came before it was sealed for the vault as it is.
    LockedTooSoon,
    /// What is in its place opens with another master password or key file than
    /// before the lock. It is the vault itself or another one, and nobody can
    /// tell which.
    AnotherKey,
    /// Another vault is where its own was, and opens with the same key.
    AnotherVault,
    /// Nobody knows more than that it did not work.
    Damaged,
}

impl Packed for VaultSessionId {
    fn pack(&self, to: &mut Packer) {
        self.0.pack(to);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        u64::unpack(from).map(Self)
    }
}

impl Door {
    fn of(vault: VaultSessionId, document: &VaultDocument) -> Self {
        Self {
            vault,
            key: document.key_number(),
            cost: document.database().config.kdf_config.clone(),
        }
    }
}

impl Lost {
    fn words(self) -> gpui::SharedString {
        match self {
            Self::NotSealed => crate::tr!("notice.lost_draft"),
            Self::LockedTooSoon => crate::tr!("notice.draft_locked_too_soon"),
            Self::AnotherKey => crate::tr!("notice.draft_not_opened"),
            Self::AnotherVault => crate::tr!("notice.draft_of_another_vault"),
            Self::Damaged => crate::tr!("notice.draft_damaged"),
        }
    }
}

impl Drafts {
    /// The key that seals for the vault behind `door`, if it is there.
    fn key_for(&self, door: &Door) -> Option<&Rc<DraftKey>> {
        match self.keys.get(&door.vault) {
            Some(KeyOfAVault {
                door: of,
                key: Making::Done(key),
            }) if of == door => Some(key),
            _ => None,
        }
    }

    /// Everything about what waits here changes with these two, and so does
    /// what somebody who quits has to know.
    fn put(&mut self, waiting: Waiting) {
        self.warned_before_quitting = false;
        self.waiting.push(waiting);
    }

    fn take(&mut self, at: usize) -> Waiting {
        self.warned_before_quitting = false;
        self.waiting.remove(at)
    }

    /// Lets those go that `goes` names, and says whether there were any.
    fn let_go_where(&mut self, goes: impl Fn(&Self, &Waiting) -> bool) -> bool {
        let gone: Vec<_> = (0..self.waiting.len())
            .filter(|at| goes(self, &self.waiting[*at]))
            .collect();
        for at in gone.iter().rev() {
            self.take(*at);
        }
        !gone.is_empty()
    }

    /// Whether the vault behind `door` is as hard to get at as this draft, and
    /// for the same key. One that nobody has opened yet is for whatever key the
    /// vault was unlocked with, as far as anybody knows.
    fn fits(&self, waiting: &Waiting, door: &Door) -> bool {
        match &waiting.opened {
            Some((of, _)) => of == door,
            None => {
                let opening = self.openings.get(&door.vault);
                *waiting.draft.cost() == door.cost
                    && opening.is_none_or(|opening| opening.key == door.key)
            }
        }
    }
}

impl AppState {
    /// An editor opens: the key that seals what is typed there is made, unless
    /// it is there. It is ready about as long after this as the vault takes to
    /// unlock.
    #[must_use = "the editor has to keep it"]
    pub(crate) fn readies_a_draft_key(&mut self, cx: &mut Context<Self>) -> Option<NeedsAKey> {
        let vault = self.vault_in_front()?;
        let editor = Rc::new(vault);
        self.drafts.editor = Rc::downgrade(&editor);
        self.makes_a_draft_key(vault, true, cx);
        Some(NeedsAKey(editor))
    }

    /// The same whenever the state has changed while an editor is open. The
    /// vault can have got another key.
    pub(crate) fn keeps_a_draft_key_ready(&mut self, cx: &mut Context<Self>) {
        if let Some(vault) = self.vault_in_front() {
            self.makes_a_draft_key(vault, false, cx);
        }
    }

    fn vault_in_front(&self) -> Option<VaultSessionId> {
        self.active_vault_session_id
            .filter(|_| matches!(self.vault, VaultStatus::Open { .. }))
    }

    /// Whether an editor of `vault` is open, or a draft waits for it.
    fn needs_a_draft_key(&self, vault: VaultSessionId) -> bool {
        let editor = self.drafts.editor.upgrade();
        editor.is_some_and(|of| *of == vault)
            || (self.open_document(OpenVaultId(vault)))
                .is_some_and(|(path, _)| self.has_a_draft_of(path))
    }

    /// `at_once`: also right after it did not work.
    fn makes_a_draft_key(&mut self, vault: VaultSessionId, at_once: bool, cx: &mut Context<Self>) {
        let Some((_, document)) = self.open_document(OpenVaultId(vault)) else {
            return;
        };
        let door = Door::of(vault, document);
        let known = self.drafts.keys.get(&vault);
        if let Some(known) = known.filter(|known| known.door == door)
            && !(at_once && matches!(known.key, Making::Failed(_)))
        {
            return;
        }
        let (cost, key) = (door.cost.clone(), document.database_key());
        let made = cx.background_spawn(async move { DraftKey::make(cost, key) });
        let task = cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |state, cx| state.a_draft_key_is_made(vault, made, cx));
        });
        let key = Making::UnderWay(task);
        self.drafts.keys.insert(vault, KeyOfAVault { door, key });
    }

    /// The background is done with the key of `vault`. A lock or a newer one has
    /// dropped the task, so it is about the one that is there.
    fn a_draft_key_is_made(
        &mut self,
        vault: VaultSessionId,
        made: Option<DraftKey>,
        cx: &mut Context<Self>,
    ) {
        if self.needs_a_draft_key(vault) {
            let key = match made {
                Some(key) => Making::Done(Rc::new(key)),
                None => Making::Failed(Self::tries_again(vault, cx)),
            };
            if let Some(known) = self.drafts.keys.get_mut(&vault) {
                known.key = key;
            }
            // Only if the vault has got another key meanwhile.
            self.makes_a_draft_key(vault, false, cx);
        } else {
            self.drafts.keys.remove(&vault);
        }
        self.looks_after_the_drafts(cx);
    }

    /// The only clock there is for it. It begins once for a failure.
    fn tries_again(vault: VaultSessionId, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRY_AGAIN_AFTER).await;
            let _ = this.update(cx, |state, cx| {
                state.drafts.keys.remove(&vault);
                if state.needs_a_draft_key(vault) {
                    state.makes_a_draft_key(vault, false, cx);
                }
            });
        })
    }

    /// Seals what is in an editor, right before a lock. The editor goes with the
    /// lock. If it cannot be sealed it is lost, and a notice says so.
    pub(crate) fn keep_draft(
        &mut self,
        session: &EditSession,
        odd_date: &Option<Zeroizing<String>>,
    ) {
        match self.sealed(session, odd_date) {
            Some(waiting) => self.drafts.put(waiting),
            None => self.says_that_a_draft_is(Lost::NotSealed),
        }
    }

    fn sealed(
        &self,
        session: &EditSession,
        odd_date: &Option<Zeroizing<String>>,
    ) -> Option<Waiting> {
        let vault = self.vault_in_front()?;
        if session.vault() != vault {
            return None;
        }
        let (path, document) = self.open_document(OpenVaultId(vault))?;
        let door = Door::of(vault, document);
        let key = self.drafts.key_for(&door)?;
        let root = document.database().root().id();
        Some(Waiting {
            path: path.to_path_buf(),
            draft: key.seal(Draft::bytes_of(session, odd_date, root))?,
            opened: Some((door, Rc::clone(key))),
        })
    }

    /// Whether an entry of the vault at `path` waits here.
    pub(crate) fn has_a_draft_of(&self, path: &Path) -> bool {
        self.drafts_of(path) > 0
    }

    /// How many wait for the vault at `path`.
    pub(crate) fn drafts_of(&self, path: &Path) -> usize {
        let waiting = self.drafts.waiting.iter();
        waiting.filter(|draft| draft.path == path).count()
    }

    /// Whether one waits for the vault in front: it is being opened, or a dialog
    /// or another entry is in its way.
    pub(crate) fn a_draft_waits_in_front(&self) -> bool {
        matches!(&self.vault, VaultStatus::Open { path, .. } if self.has_a_draft_of(path))
    }

    /// How many entries quitting loses, for somebody who has not been told yet.
    /// They are told once, until another number waits here or another entry.
    pub(crate) fn warns_of_drafts(&mut self) -> Option<usize> {
        if self.drafts.waiting.is_empty() || self.drafts.warned_before_quitting {
            return None;
        }
        self.drafts.warned_before_quitting = true;
        Some(self.drafts.waiting.len())
    }

    /// Whether somebody has been told that what they typed is lost, or that
    /// quitting loses it. No picture that is at its ease belongs beside that.
    pub(crate) fn speaks_of_a_lost_draft(&self) -> bool {
        self.drafts.warned_before_quitting || self.has_a_notice_about(&About::LostDraft)
    }

    /// Opens what waits for the vaults that are unlocked, and seals it anew
    /// where a vault is not as it was. For whenever the state has changed. It
    /// only begins what is not under way.
    pub(crate) fn looks_after_the_drafts(&mut self, cx: &mut Context<Self>) {
        self.drops_the_former_keys();
        if self.drafts.waiting.is_empty() {
            return;
        }
        let mut vaults = Vec::new();
        for (id, path, document) in self.open_documents() {
            if self.has_a_draft_of(path) {
                vaults.push((path.to_path_buf(), Door::of(id.0, document)));
            }
        }
        for (path, door) in vaults {
            self.opens_the_drafts_of(&path, &door, cx);
            self.seals_anew(&path, &door, cx);
        }
    }

    /// Lets every key go that is not for its vault as it is now. Nothing is
    /// sealed with it any more, and the former master password still opens the
    /// file it is in.
    fn drops_the_former_keys(&mut self) {
        if self.drafts.keys.is_empty() {
            return;
        }
        let doors: Vec<_> = (self.open_documents().iter())
            .map(|(id, _, document)| Door::of(id.0, document))
            .collect();
        (self.drafts.keys).retain(|_, known| doors.contains(&known.door));
    }

    /// One after the other, the newest one first: a key derivation can take a
    /// gigabyte of memory. The key is the one the vault has now. If it gets
    /// another one meanwhile, what comes of this is noted for the one before.
    fn opens_the_drafts_of(&mut self, path: &Path, door: &Door, cx: &mut Context<Self>) {
        if self.drafts.openings.contains_key(&door.vault) {
            return;
        }
        let mut files: Vec<Locked> = Vec::new();
        for waiting in self.drafts.waiting.iter().rev() {
            let file = waiting.draft.locked();
            if waiting.path == path && waiting.opened.is_none() && !files.contains(&file) {
                files.push(file);
            }
        }
        let Some((_, document)) = self.open_document(OpenVaultId(door.vault)) else {
            return;
        };
        if files.is_empty() {
            return;
        }
        let (vault, number, key) = (door.vault, door.key, document.database_key());
        let task = cx.spawn(async move |this, cx| {
            for file in files {
                let (locked, key) = (file.clone(), key.clone());
                let opened = cx.background_spawn(async move { locked.open(key) }).await;
                let _ = this.update(cx, |state, cx| {
                    state.a_draft_key_is_here(vault, number, &file, opened);
                    cx.notify();
                });
            }
            let _ = this.update(cx, |state, cx| {
                state.drafts.openings.remove(&vault);
                state.looks_after_the_drafts(cx);
            });
        });
        let opening = Opening {
            key: number,
            _task: task,
        };
        self.drafts.openings.insert(vault, opening);
    }

    /// The key `number` of `vault` has opened `file` or not. If not, nobody can
    /// bring back what was sealed with it.
    fn a_draft_key_is_here(
        &mut self,
        vault: VaultSessionId,
        number: KeyNumber,
        file: &Locked,
        opened: Result<DraftKey, NotOpened>,
    ) {
        let key = match opened {
            Ok(key) => Rc::new(key),
            Err(why) => {
                (self.drafts).let_go_where(|_, waiting| waiting.draft.locked() == *file);
                self.says_that_a_draft_is(match why {
                    NotOpened::AnotherKey => Lost::AnotherKey,
                    NotOpened::Damaged => Lost::Damaged,
                });
                return;
            }
        };
        let mut opened = None;
        for waiting in &mut self.drafts.waiting {
            if waiting.draft.locked() == *file {
                let door = Door {
                    vault,
                    key: number,
                    cost: waiting.draft.cost().clone(),
                };
                waiting.opened = Some((door.clone(), Rc::clone(&key)));
                opened = Some(door);
            }
        }
        // The next lock can come right away, and this key seals for it, if the
        // vault is still the one it opens with.
        let document = self.open_document(OpenVaultId(vault));
        let now = document.map(|(_, document)| Door::of(vault, document));
        if let Some(door) = opened.filter(|door| Some(door) == now.as_ref())
            && self.drafts.key_for(&door).is_none()
        {
            let key = Making::Done(key);
            self.drafts.keys.insert(vault, KeyOfAVault { door, key });
        }
    }

    /// Those of the vault behind `door` that were sealed for another key of it,
    /// or for other settings. If there is no key for it as it is now, that one is
    /// made first, and this comes again.
    fn seals_anew(&mut self, path: &Path, door: &Door, cx: &mut Context<Self>) {
        let is_old = |waiting: &Waiting| {
            let of = waiting.opened.as_ref().map(|(of, _)| of);
            waiting.path == path && of.is_some_and(|of| of != door)
        };
        if !self.drafts.waiting.iter().any(is_old) {
            return;
        }
        let Some(key) = self.drafts.key_for(door).cloned() else {
            self.makes_a_draft_key(door.vault, false, cx);
            return;
        };
        for at in (0..self.drafts.waiting.len()).rev() {
            let waiting = &mut self.drafts.waiting[at];
            let Some((_, former)) = waiting.opened.as_ref().filter(|_| is_old(waiting)) else {
                continue;
            };
            let text = former.open(&waiting.draft);
            let Some(draft) = text.and_then(|text| key.seal(text)) else {
                // It does not stay as it was, for the former master password.
                self.drafts.take(at);
                self.says_that_a_draft_is(Lost::Damaged);
                cx.notify();
                continue;
            };
            waiting.draft = draft;
            waiting.opened = Some((door.clone(), Rc::clone(&key)));
        }
    }

    /// The entry that waits for the vault in front, for a window that edits
    /// none. If its key is still locked away, the state tells its observers once
    /// it is there.
    pub(crate) fn bring_back_a_draft(&mut self, cx: &mut Context<Self>) -> Option<Draft> {
        self.looks_after_the_drafts(cx);
        let vault = self.vault_in_front()?;
        let (path, document) = self.open_document(OpenVaultId(vault))?;
        let (path, root) = (path.to_path_buf(), document.database().root().id());
        loop {
            let mut waiting = self.drafts.waiting.iter();
            let at = waiting.rposition(|draft| draft.path == path)?;
            let (_, key) = self.drafts.waiting[at].opened.clone()?;
            let bytes = key.open(&self.drafts.take(at).draft);
            let draft = bytes
                .ok_or(NoDraft::Damaged)
                .and_then(|bytes| Draft::of_bytes(&bytes, vault, root));
            let why = match draft {
                Ok(draft) => return Some(draft),
                Err(NoDraft::OfAnotherVault) => Lost::AnotherVault,
                Err(NoDraft::Damaged) => {
                    // Nobody knows what is wrong, so the next one gets a new key.
                    self.drafts.keys.retain(
                        |_, known| !matches!(&known.key, Making::Done(it) if Rc::ptr_eq(it, &key)),
                    );
                    Lost::Damaged
                }
            };
            self.says_that_a_draft_is(why);
            cx.notify();
        }
    }

    /// Every lock begins with this, while the vaults are still there. What waits
    /// stays, and nothing here opens it any more.
    pub(super) fn locks_the_drafts_away(&mut self) {
        let open: Vec<_> = (self.open_documents().iter())
            .map(|(id, ..)| id.0)
            .collect();
        for vault in open {
            self.locks_the_drafts_of(vault);
        }
        self.drafts.keys.clear();
        self.drafts.openings.clear();
        for waiting in &mut self.drafts.waiting {
            waiting.opened = None;
        }
    }

    /// The same for one vault, while others stay unlocked. A draft that would be
    /// the easier way to the vault, or is for a key it does not have any more,
    /// does not stay.
    pub(super) fn locks_the_drafts_of(&mut self, vault: VaultSessionId) {
        let Some((path, document)) = self.open_document(OpenVaultId(vault)) else {
            return;
        };
        let (path, door) = (path.to_path_buf(), Door::of(vault, document));
        let is_lost = (self.drafts)
            .let_go_where(|drafts, waiting| waiting.path == path && !drafts.fits(waiting, &door));
        for waiting in &mut self.drafts.waiting {
            if waiting.path == path {
                waiting.opened = None;
            }
        }
        self.drafts.keys.remove(&vault);
        self.drafts.openings.remove(&vault);
        if is_lost {
            self.says_that_a_draft_is(Lost::LockedTooSoon);
        }
    }

    /// The vault at `path` has got another key behind the lock, with a save that
    /// had begun before. What waits for it was sealed for the one before.
    pub(super) fn the_key_changed_behind_the_lock(&mut self, path: &Path) {
        if self.drops_the_drafts_of(path) {
            self.says_that_a_draft_is(Lost::AnotherKey);
        }
    }

    /// Lets everything go that waits for the vault at `path`, and says whether
    /// there was anything.
    pub(super) fn drops_the_drafts_of(&mut self, path: &Path) -> bool {
        self.drafts.let_go_where(|_, waiting| waiting.path == path)
    }

    fn says_that_a_draft_is(&mut self, lost: Lost) {
        self.leave_notice(lost.words(), About::LostDraft);
    }
}
