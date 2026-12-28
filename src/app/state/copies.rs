//! Encrypted copies of a vault whose changes do not get into its file.
//!
//! A copy is no save: the changes are still not in the file, FerrisPass still
//! tries where that can help, and the lock still waits. What a copy changes is
//! what somebody can lose, so this remembers for each vault where the last one
//! went and what was in the vault then. The question before changes are given
//! up may name it only as long as nothing was changed since.
//!
//! Nor may anything name a copy that is gone: somebody can delete it, move it or
//! take its disk away, and would give up the only changes there are because
//! FerrisPass said they are in it. So its place is looked at again and again as
//! long as the copy is remembered, off the foreground. A look that takes too
//! long finds nothing. For the question that counts only from its own look on.

use gpui::{SharedString, Task};

use super::*;
use crate::app::services::save_file::Written;
use crate::keepass::{SaveTrouble, VaultCopy};

/// Between two looks at the place of a copy.
const AGAIN: Duration = Duration::from_secs(2);

/// A disk that has not answered by then may be gone.
const PATIENCE: Duration = Duration::from_secs(1);

/// The last copy of a vault that is not saved. It is at its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedCopy {
    pub place: PathBuf,
    /// The folder it is in, in words for the middle of a sentence.
    pub folder: SharedString,
    /// Everything that is in the vault now is in the copy too.
    pub is_current: bool,
}

/// Which state of which vault a copy has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CopyOf {
    session: VaultSessionId,
    generation: u64,
}

/// What a copy needs, taken out of the open vault at once.
pub(crate) struct CopyToSave {
    pub(crate) of: CopyOf,
    pub(crate) copy: VaultCopy,
    /// The place of the vault's own file.
    pub(crate) own: PathBuf,
}

/// Where a copy went.
#[derive(Debug)]
pub(super) struct NotedCopy {
    place: PathBuf,
    folder: SharedString,
    generation: u64,
    /// What it looked like there. One that could not be seen even then is
    /// never named.
    written: Option<Written>,
    /// Whether the last look has found it.
    is_there: bool,
    /// The looks at its place. They end with this.
    looks: Task<()>,
}

impl AppState {
    /// A copy of the open vault, if there is something about its last save to
    /// say. `None` for any other vault: a copy that nobody needs is one more
    /// file with every password in it.
    pub(crate) fn copy_of_the_open_vault(&self) -> Option<CopyToSave> {
        self.save_advice()?;
        let VaultStatus::Open { path, document, .. } = &self.vault else {
            return None;
        };
        Some(CopyToSave {
            of: CopyOf {
                session: self.active_vault_session_id?,
                generation: document.generation(),
            },
            copy: document.copy(),
            own: path.clone(),
        })
    }

    /// The copy is at `place`, whole and on the disk, and looked like `written`
    /// right after that. It is remembered as long as the vault is not saved.
    pub(crate) fn copy_is_saved(
        &mut self,
        of: CopyOf,
        place: PathBuf,
        written: Option<Written>,
        cx: &mut Context<Self>,
    ) -> SavedCopy {
        let folder = where_it_is(&place.to_string_lossy());
        let copy = SavedCopy {
            place: place.clone(),
            folder: folder.clone(),
            is_current: self.generation_of(of.session) == Some(of.generation),
        };
        if self.why_not_saved(of.session).is_some() {
            let noted = NotedCopy {
                looks: Self::look_after_the_copy(of.session, &place, written, cx),
                place,
                folder,
                generation: of.generation,
                written,
                is_there: written.is_some(),
            };
            self.saved_copies.insert(of.session, noted);
            cx.notify();
        }
        copy
    }

    /// Looks at `place` now and then, for as long as the task is kept.
    fn look_after_the_copy(
        session: VaultSessionId,
        place: &Path,
        written: Option<Written>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let Some(written) = written else {
            return Task::ready(());
        };
        let place = place.to_path_buf();
        cx.spawn(async move |state, cx| {
            loop {
                let nobody_answers = cx.spawn({
                    let state = state.clone();
                    async move |cx| {
                        cx.background_executor().timer(PATIENCE).await;
                        let _ =
                            state.update(cx, |state, cx| state.copy_is_there(session, false, cx));
                    }
                });
                let place = place.clone();
                let look = cx.background_spawn(async move {
                    #[cfg(test)]
                    tests::the_disk_answers().await;
                    written.is_at(&place)
                });
                let is_there = look.await;
                drop(nobody_answers);
                let told = state.update(cx, |state, cx| state.copy_is_there(session, is_there, cx));
                if told.is_err() {
                    return;
                }
                cx.background_executor().timer(AGAIN).await;
            }
        })
    }

    fn copy_is_there(&mut self, session: VaultSessionId, is_there: bool, cx: &mut Context<Self>) {
        if let Some(noted) = self.saved_copies.get_mut(&session)
            && noted.is_there != is_there
        {
            noted.is_there = is_there;
            cx.notify();
        }
    }

    /// Somebody is asked whether the changes may go. What was seen before does
    /// not count for that: until a new look has found a copy there is none.
    pub(super) fn look_for_the_copies_anew(&mut self, cx: &mut Context<Self>) {
        for (session, noted) in &mut self.saved_copies {
            if noted.written.is_some() {
                noted.is_there = false;
                noted.looks = Self::look_after_the_copy(*session, &noted.place, noted.written, cx);
            }
        }
    }

    fn generation_of(&self, session: VaultSessionId) -> Option<u64> {
        let path = self.path_for_vault_session(session)?;
        self.document_generation_for_session(&path, session)
    }

    /// Whether `of` is still the open vault, whatever has changed in it since.
    pub(crate) fn is_the_open_vault(&self, of: CopyOf) -> bool {
        self.active_vault_session_id == Some(of.session)
    }

    /// The last copy of the open vault, as long as the vault is not saved and
    /// the copy is where it went.
    pub fn saved_copy(&self) -> Option<SavedCopy> {
        self.copy_of(self.active_vault_session_id?)
    }

    fn copy_of(&self, session: VaultSessionId) -> Option<SavedCopy> {
        let noted = self.saved_copies.get(&session)?;
        if !noted.is_there {
            return None;
        }
        let now = self.generation_of(session);
        Some(SavedCopy {
            place: noted.place.clone(),
            folder: noted.folder.clone(),
            is_current: now == Some(noted.generation),
        })
    }

    /// A copy of what is there now at `place`, for a picture or a test of what
    /// a window says about it.
    #[cfg(test)]
    pub(crate) fn pretend_a_copy_is_there(&mut self, place: &str, cx: &mut Context<Self>) {
        let held = self.deferred_lock_sessions.keys().min_by_key(|it| it.0);
        let session = self.active_vault_session_id.or(held.copied());
        let session = session.expect("a vault");
        let of = CopyOf {
            session,
            generation: self.generation_of(session).expect("a vault"),
        };
        self.copy_is_saved(of, PathBuf::from(place), None, cx);
        // Nobody looks for it, since there was nothing to see.
        self.copy_is_there(session, true, cx);
    }

    /// Whether one of the vaults behind the lock has another password or key
    /// file in its file by now. Whoever discards the changes there needs it.
    pub fn a_vault_behind_the_lock_has_another_key(&self) -> bool {
        let mut held = self.deferred_lock_sessions.keys();
        held.any(|session| self.trouble_of(*session) == Some(SaveTrouble::OtherKey))
    }

    /// How many entries wait behind the lock that do not come back once the
    /// changes there are discarded, see [`NotWritten::a_discard_takes_the_entry`].
    pub fn drafts_a_discard_takes(&self) -> usize {
        let held = self.deferred_lock_sessions.iter();
        held.filter(|(session, _)| {
            self.why_not_saved(**session)
                .is_some_and(NotWritten::a_discard_takes_the_entry)
        })
        .map(|(_, held)| self.drafts_of(&held.path))
        .sum()
    }

    /// Where the changes are besides, if every vault that waits behind the lock
    /// has a copy with all of them, and the copy is there. One that has none
    /// makes this empty: giving the changes up gives up those of every vault.
    pub fn copies_behind_the_lock(&self) -> Vec<PathBuf> {
        let mut held: Vec<_> = self.deferred_lock_sessions.keys().copied().collect();
        held.sort_by_key(|session| self.place_behind_the_lock(*session));
        let current = |session| self.copy_of(session).filter(|copy| copy.is_current);
        let copies: Option<Vec<_>> = held.into_iter().map(current).collect();
        let places = copies.into_iter().flatten().map(|copy| copy.place);
        places.collect()
    }
}

#[cfg(test)]
mod tests;
