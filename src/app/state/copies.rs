//! Encrypted copies of a vault whose changes do not get into its file.
//!
//! A copy is no save: the changes are still not in the file, FerrisPass still
//! tries where that can help, and the lock still waits. What a copy changes is
//! what somebody can lose, so this remembers for each vault where the last one
//! went and what was in the vault then. The question before changes are given
//! up may name it only as long as nothing was changed since.

use gpui::SharedString;

use super::*;
use crate::keepass::{SaveTrouble, VaultCopy};

/// The last copy of a vault that is not saved.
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

    /// The copy is at `place`, whole and on the disk. It is remembered as long
    /// as the vault is not saved.
    pub(crate) fn copy_is_saved(
        &mut self,
        of: CopyOf,
        place: PathBuf,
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
                place,
                folder,
                generation: of.generation,
            };
            self.saved_copies.insert(of.session, noted);
            cx.notify();
        }
        copy
    }

    fn generation_of(&self, session: VaultSessionId) -> Option<u64> {
        let path = self.path_for_vault_session(session)?;
        self.document_generation_for_session(&path, session)
    }

    /// Whether `of` is still the open vault, whatever has changed in it since.
    pub(crate) fn is_the_open_vault(&self, of: CopyOf) -> bool {
        self.active_vault_session_id == Some(of.session)
    }

    /// The last copy of the open vault, as long as the vault is not saved.
    pub fn saved_copy(&self) -> Option<SavedCopy> {
        self.copy_of(self.active_vault_session_id?)
    }

    fn copy_of(&self, session: VaultSessionId) -> Option<SavedCopy> {
        let noted = self.saved_copies.get(&session)?;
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
        self.copy_is_saved(of, PathBuf::from(place), cx);
    }

    /// Whether one of the vaults behind the lock has another password or key
    /// file in its file by now. Whoever discards the changes there needs it.
    pub fn a_vault_behind_the_lock_has_another_key(&self) -> bool {
        let mut held = self.deferred_lock_sessions.keys();
        held.any(|session| self.trouble_of(*session) == Some(SaveTrouble::OtherKey))
    }

    /// Where the changes are besides, if every vault that waits behind the lock
    /// has a copy with all of them. One that has none makes this empty: giving
    /// the changes up gives up those of every vault.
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
mod tests {
    use super::*;
    use crate::keepass::SaveTrouble;

    /// A vault that is not saved, and changes with `change`.
    fn unsaved(state: &mut AppState, name: &str, cx: &mut Context<AppState>) -> VaultSessionId {
        let path = PathBuf::from(format!("/nonexistent/ferrispass-copies/{name}.kdbx"));
        let document = VaultDocument::new(
            Database::new(),
            VaultSnapshot::new(crate::domain::VaultGroup::default()),
            "pw".to_string(),
            None,
        );
        state.open_for_test(path.clone(), document);
        let session = state.active_vault_session_id.expect("the vault is open");
        state.mark_vault_session_unpersisted(session);
        state.save_failed(&path, session, SaveTrouble::ChangedElsewhere, false, cx);
        session
    }

    fn change(state: &mut AppState) {
        let vault = state.document_for_test();
        let root = vault.database().root().id().to_string();
        vault.create_group(&root, "Neu").expect("a folder");
    }

    fn copy(state: &mut AppState, file: &str, cx: &mut Context<AppState>) -> PathBuf {
        let place = PathBuf::from(format!("/nonexistent/ferrispass-copies/{file}"));
        let of = state.copy_of_the_open_vault().expect("a copy").of;
        state.copy_is_saved(of, place.clone(), cx);
        place
    }

    /// It counts for what was in the vault at the press and no longer than the
    /// next change. The vault is as little saved as before.
    #[gpui::test]
    fn a_copy_has_what_was_there_and_saves_nothing(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            let session = unsaved(state, "Haushalt", cx);
            assert_eq!(state.saved_copy(), None);
            let place = copy(state, "Kopie.kdbx", cx);
            let saved = state.saved_copy().expect("it is known");
            assert!(saved.is_current && saved.place == place);
            assert_eq!(state.save_trouble(), Some(SaveTrouble::ChangedElsewhere));
            assert_eq!(state.unsaved_vaults().len(), 1);
            // One more try that fails changes nothing about it.
            let path = state.path_for_vault_session(session).expect("a path");
            state.save_failed(&path, session, SaveTrouble::ChangedElsewhere, false, cx);
            assert!(state.saved_copy().is_some_and(|copy| copy.is_current));
            change(state);
            assert!(state.saved_copy().is_some_and(|copy| !copy.is_current));
            copy(state, "Kopie 2.kdbx", cx);
            assert!(state.saved_copy().is_some_and(|copy| copy.is_current));
            // Saved, and nobody needs a copy or hears of one.
            state.mark_vault_session_persisted(session);
            state.save_worked(session);
            assert_eq!(state.saved_copy(), None);
        });
    }

    /// A vault that is saved gets no copy: that would be one more file with all
    /// of the passwords.
    #[gpui::test]
    fn there_is_no_copy_of_a_saved_vault(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            assert!(state.copy_of_the_open_vault().is_none(), "no vault");
            let session = unsaved(state, "Haushalt", cx);
            let of = state.copy_of_the_open_vault().expect("a copy").of;
            state.mark_vault_session_persisted(session);
            state.save_status = SaveStatus::Saved;
            assert!(state.copy_of_the_open_vault().is_none());
            // A save got through while the copy was written.
            state.copy_is_saved(of, PathBuf::from("/nonexistent/Kopie.kdbx"), cx);
            assert_eq!(state.saved_copy(), None);
        });
    }

    /// The question before the changes are given up may only name copies if no
    /// vault that waits loses anything.
    #[gpui::test]
    fn behind_the_lock_only_copies_of_everything_count(cx: &mut gpui::TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            unsaved(state, "Haushalt", cx);
            let first = copy(state, "Haushalt Kopie.kdbx", cx);
            state.park_for_test();
            let session = unsaved(state, "Verein", cx);
            assert!(state.copies_behind_the_lock().is_empty(), "no lock waits");
            state.quarantine_sessions_for_deferred_lock();
            assert_eq!(state.vaults_behind_the_lock().len(), 2);
            assert!(state.copies_behind_the_lock().is_empty(), "one has none");
            let generation = state.generation_of(session).expect("it waits");
            let of = CopyOf {
                session,
                generation,
            };
            let place = PathBuf::from("/nonexistent/ferrispass-copies/Verein Kopie.kdbx");
            state.copy_is_saved(of, place.clone(), cx);
            assert_eq!(state.copies_behind_the_lock(), [first, place]);
        });
    }
}
