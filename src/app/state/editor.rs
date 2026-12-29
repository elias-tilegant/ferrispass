//! Opening, saving and giving up an edit, for the entry editor.

use std::time::Duration;

use super::*;
use crate::app::editor::{EditKind, EditSession, FolderList, OpenStep, Unready, folder_is_gone};
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::SettingsStore;
use crate::keepass::{FieldQuestion, GivenUp, SaveTrouble};

#[cfg(test)]
mod tests;

/// What came of [`AppState::save_editor`].
#[derive(Debug, PartialEq, Eq)]
pub enum EditorSave {
    /// It is in the open vault. Whether it reaches the file is up to
    /// [`AppState::editor_state`].
    Done(EditDone),
    /// Nothing was written. Each question needs an answer first, through
    /// [`EditSession::answer`].
    Ask(Vec<FieldQuestion>),
    /// Nothing was written: the entry was deleted meanwhile. Handing the same
    /// value back brings it back.
    Deleted(Deleted),
    /// Nothing was done: this has to be put right first.
    Unready(Unready),
    /// Nothing was done: the last save of the entry is on its way into the
    /// file, from this editor or another one, and nobody knows yet whether it
    /// gets there.
    StillSaving,
    /// Nothing was done: another vault is on screen, or none.
    OtherVault,
}

/// What came of [`AppState::discard_editor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorDiscard {
    /// Form and vault are as the file is, but for what another editor has
    /// saved and the file lacks.
    Done,
    /// So they are, but for the folder: the one the entry was in is gone, so
    /// the entry stays in the one the editor put it into. The sentence says
    /// that, and which folder it is.
    ButTheFolder(String),
    /// The last save is on its way and goes on, because nobody knows yet what
    /// the file will have. What was typed since is given up, so the form shows
    /// that save.
    StillSaving,
    /// Nothing was done: another vault is on screen, or none.
    OtherVault,
}

/// What came of [`AppState::copy_previous_password`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviousCopy {
    /// It is on the clipboard for this long, or until something else is.
    Copied {
        clear_after: Option<Duration>,
    },
    NothingToCopy,
    /// Nothing was written, and an earlier copy of ours is gone too.
    Failed,
}

/// Where the last save of an editor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorState {
    /// Nothing that this editor saved is missing in the file.
    InFile,
    OnItsWay,
    /// It is in the open vault only.
    NotSaved(SaveTrouble),
    /// The last save did not get into the file, or not all of it, because the
    /// entry was changed somewhere else since. What was typed is still in the
    /// form and counts as changed until it is saved again or given up. The
    /// next save asks about whatever is not the same there any more.
    Replaced {
        /// The entry was deleted for good. The next save asks about that.
        is_gone: bool,
    },
    /// The vault was locked or closed. Nothing can be saved any more, and the
    /// editor has to go, because it holds the entry.
    Locked,
}

impl AppState {
    /// Opens an entry of the vault on screen for the editor. `None` also for
    /// one with too much in it (`OpenedEntry::is_too_much_to_edit`): the editor
    /// goes over all of it with every key.
    pub fn open_editor(&self, entry_id: &str) -> Option<EditSession> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        let editing = document.edit_entry(entry_id)?;
        let opened = editing.in_vault()?;
        if opened.is_too_much_to_edit() {
            return None;
        }
        let session = self.active_vault_session_id?;
        Some(EditSession::open(session, editing))
    }

    /// An editor for a new entry, which starts in `folder`. The entry is not
    /// there before it is saved.
    pub fn open_new_editor(&self, kind: EditKind, folder: &str) -> Option<EditSession> {
        let VaultStatus::Open { .. } = &self.vault else {
            return None;
        };
        let session = self.active_vault_session_id?;
        Some(EditSession::open_new(session, kind, folder))
    }

    /// An editor for a copy of an entry, filled with all that it shows of that
    /// one. The copy is not in the vault before it is saved, and then it has
    /// what the editor does not show as well. The error says why there can be
    /// none.
    pub fn open_copy(&self, entry_id: &str) -> Result<EditSession, MutationError> {
        let vault = match (&self.vault, self.active_vault_session_id) {
            (VaultStatus::Open { document, .. }, Some(session)) => Some((document, session)),
            _ => None,
        };
        let (document, session) = vault.ok_or(MutationError::EntryNotFound)?;
        // Told apart from the other one in the list.
        let ending = format!(" {}", crate::tr!("main.entry.copy"));
        let copy = document.copy_of(entry_id, &ending)?;
        Ok(EditSession::open_copy(session, copy))
    }

    /// Whether the vault on screen keeps what a save replaces. For
    /// [`EditSession::after_roll`].
    pub fn keeps_earlier_versions(&self) -> bool {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return true;
        };
        document.keeps_earlier_versions()
    }

    /// What is still to be done about a new password: it has to be changed
    /// where somebody signs in with it. `None` until the file has the password
    /// and once this is marked as done. It is only in memory and ends with a
    /// lock.
    pub fn open_step(&self, entry_id: &str) -> Option<OpenStep> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        if !document.has_open_step(entry_id) {
            return None;
        }
        let fields = document.fields_of(entry_id)?;
        let has_previous = document.has_previous_password(entry_id);
        Some(crate::app::editor::open_step(&fields, has_previous))
    }

    /// The password is changed there as well.
    pub fn finish_step(&mut self, entry_id: &str, cx: &mut Context<Self>) {
        if let VaultStatus::Open { document, .. } = &mut self.vault {
            document.finish_step(entry_id);
            cx.notify();
        }
    }

    /// Whether [`Self::copy_previous_password`] has something to copy.
    pub fn has_previous_password(&self, entry_id: &str) -> bool {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return false;
        };
        document.has_previous_password(entry_id)
    }

    /// Copies the password an entry had before the one it has now, and clears
    /// the clipboard after the time in the settings, as for every password.
    pub fn copy_previous_password(&self, entry_id: &str, cx: &mut Context<Self>) -> PreviousCopy {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return PreviousCopy::NothingToCopy;
        };
        let Some(password) = document.previous_password(entry_id) else {
            return PreviousCopy::NothingToCopy;
        };
        let settings = SettingsStore::handle(cx).read(cx).get();
        let clear_after = settings.clipboard_clear_secs.map(Duration::from_secs);
        let clipboard = ClipboardService::handle(cx);
        let written = clipboard.update(cx, |clipboard, cx| {
            clipboard.write_secret(password, clear_after, cx)
        });
        match written {
            Ok(()) => PreviousCopy::Copied { clear_after },
            Err(_) => PreviousCopy::Failed,
        }
    }

    /// The folders this editor can put its entry into, which are those of its
    /// own vault. `None` while another vault is on screen, or none.
    pub fn folders_for_editor(&self, editor: &EditSession, query: &str) -> Option<FolderList> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        let is_open = self.active_vault_session_id == Some(editor.vault());
        is_open.then(|| FolderList::of(document.snapshot(), query))
    }

    /// Makes a folder inside another one, or at the top, and picks it in the
    /// editor. The folder is there from now on, whether the entry is saved or
    /// not. The list in the window stays where it is.
    pub fn create_folder_for_editor(
        &mut self,
        editor: &mut EditSession,
        inside: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), MutationError> {
        if self.active_vault_session_id != Some(editor.vault()) {
            return Err(MutationError::GroupNotFound);
        }
        let folder = self.add_folder(inside, name, cx)?;
        editor.set_folder(&folder);
        Ok(())
    }

    /// Where the last save of this editor is by now. What the editor counts
    /// as changed goes by that, so ask before drawing, whenever the state
    /// says that something is new.
    pub fn editor_state(&self, editor: &mut EditSession) -> EditorState {
        let vault = editor.vault();
        let path = self.path_for_vault_session(vault);
        let document = path.and_then(|path| self.document_for_session(&path, vault));
        // One that is locked is kept until its last save has got through.
        let is_kept = self.deferred_lock_sessions.contains_key(&vault);
        let Some(document) = document.filter(|_| !is_kept) else {
            return EditorState::Locked;
        };
        if editor.is_unsaved() {
            document.settle_editing(&mut editor.editing);
            let in_file = &editor.fields_in_file().password;
            if !editor.is_unsaved() && *in_file == editor.fields().password {
                editor.forget_the_rule();
            }
        }
        if !editor.is_unsaved() && editor.editing.is_replaced() && editor.has_changes() {
            let entry_id = editor.entry_id().unwrap_or_default();
            EditorState::Replaced {
                is_gone: document.fields_of(entry_id).is_none(),
            }
        } else if !editor.is_unsaved() {
            EditorState::InFile
        } else if self.save_queue_contains_session(vault) {
            EditorState::OnItsWay
        } else {
            EditorState::NotSaved(self.trouble_of(vault).unwrap_or_default())
        }
    }

    /// Why an earlier save of this editor's vault failed, as far as that is
    /// still worth a word while the next one runs.
    pub fn trouble_for_editor(&self, editor: &EditSession) -> Option<SaveTrouble> {
        self.trouble_to_say(editor.vault())
    }

    /// Whether the file of this editor's vault is gone and can be made again.
    pub fn the_file_can_be_made_again_for(&self, editor: &EditSession) -> bool {
        let why = self.why_not_saved(editor.vault());
        why.is_some_and(NotWritten::the_file_can_be_made_again)
    }

    /// Whether a save is running while the entry has an edit that the file
    /// lacks, whoever has made it. If something was saved on top of it now, or
    /// took it back, the file could get it all the same.
    fn is_being_saved(&self, editor: &mut EditSession) -> bool {
        if self.editor_state(editor) == EditorState::OnItsWay {
            return true;
        }
        let vault = editor.vault();
        let path = self.path_for_vault_session(vault);
        let document = path.and_then(|path| self.document_for_session(&path, vault));
        let entry = document.zip(editor.entry_id());
        self.save_queue_contains_session(vault)
            && entry.is_some_and(|(document, entry_id)| document.has_unsaved_edit(entry_id))
    }

    /// Whether closing this editor loses nothing: the open vault has everything
    /// that is in the form, in the file or not.
    pub fn vault_has_all_of(&self, editor: &EditSession) -> bool {
        let vault = editor.vault();
        let path = self.path_for_vault_session(vault);
        let document = path.and_then(|path| self.document_for_session(&path, vault));
        let entry = document.zip(editor.entry_id());
        let now = entry.and_then(|(document, entry_id)| document.open_entry(entry_id));
        match now {
            Some(now) => editor.is_all_in(&now),
            // Gone, or never saved.
            None => !editor.has_changes(),
        }
    }

    /// Saves what is in the form: into the open vault now, and from there into
    /// the file. If the last save did not get there, this one takes its place.
    ///
    /// `bring_back` is the answer to [`EditorSave::Deleted`].
    pub fn save_editor(
        &mut self,
        editor: &mut EditSession,
        bring_back: Option<Deleted>,
        cx: &mut Context<Self>,
    ) -> Result<EditorSave, MutationError> {
        if self.active_vault_session_id != Some(editor.vault()) {
            return Ok(EditorSave::OtherVault);
        }
        if self.is_being_saved(editor) {
            return Ok(EditorSave::StillSaving);
        }
        if let Some(unready) = editor.unready() {
            return Ok(EditorSave::Unready(unready));
        }
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Ok(EditorSave::OtherVault);
        };
        let before = document.generation();
        let was_in_file = document.is_in_file();
        let (fields, folder) = (editor.to_save(), editor.folder().to_string());
        // One that somebody typed may be the one that counts there.
        let opens_a_step = editor.replaces_password();
        let editing = &mut editor.editing;
        let outcome = document.save_editing(editing, &fields, &folder, bring_back, opens_a_step)?;
        let done = match outcome {
            EditOutcome::Done(done) => done,
            EditOutcome::Ask(questions) => return Ok(EditorSave::Ask(questions)),
            EditOutcome::Deleted(deleted) => return Ok(EditorSave::Deleted(deleted)),
        };
        editor.show_what_is_in_the_vault();
        self.show_what_was_made(&done, cx);
        if done.wrote() {
            self.save_async(cx);
        } else {
            self.nothing_new_to_save(before, was_in_file, cx);
        }
        Ok(EditorSave::Done(done))
    }

    /// Gives up what is in the form, and what this editor saved but the file
    /// does not have.
    pub fn discard_editor(
        &mut self,
        editor: &mut EditSession,
        cx: &mut Context<Self>,
    ) -> Result<EditorDiscard, MutationError> {
        if self.active_vault_session_id != Some(editor.vault()) {
            return Ok(EditorDiscard::OtherVault);
        }
        // The edit of another editor stays as it is, whatever becomes of its
        // save, and this one shows it from then on.
        if self.editor_state(editor) == EditorState::OnItsWay {
            editor.forget_the_rule();
            editor.show_what_is_in_the_vault();
            return Ok(EditorDiscard::StillSaving);
        }
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Ok(EditorDiscard::OtherVault);
        };
        let was_unsaved = editor.is_unsaved();
        let before = document.generation();
        let was_in_file = document.is_in_file();
        let given_up = document.discard_editing(&mut editor.editing)?;
        editor.forget_the_rule();
        editor.show_what_is_in_the_vault();
        let given_up = match given_up {
            GivenUp::All => EditorDiscard::Done,
            GivenUp::ButTheFolder => {
                let stays_in = folder_is_gone(document.snapshot(), editor.folder());
                EditorDiscard::ButTheFolder(stays_in)
            }
        };
        if was_unsaved || document.generation() != before {
            cx.notify();
            self.nothing_new_to_save(before, was_in_file, cx);
            // What was given up can be what somebody is asked about.
            self.compare_again(editor.vault(), cx);
        }
        Ok(given_up)
    }

    /// After a step that wrote nothing new. If it took back all that the file
    /// lacked, there is nothing left to save or to warn about. Otherwise what
    /// still waits for the file, or for macOS to confirm it, is tried again.
    /// `before` is the state the vault was in.
    fn nothing_new_to_save(&mut self, before: u64, was_in_file: bool, cx: &mut Context<Self>) {
        let VaultStatus::Open { document, path, .. } = &self.vault else {
            return;
        };
        let Some(session) = self.active_vault_session_id else {
            return;
        };
        let path = path.clone();
        let generation = document.generation();
        if !self.unpersisted_vault_sessions.contains(&session)
            || self.save_queue_contains_session(session)
        {
            // Earlier versions were cleared away. A save that is running has
            // them still, whatever the file had before it.
            if generation != before {
                self.save_async(cx);
            }
            return;
        }
        let is_back = document.is_in_file() && !was_in_file;
        if is_back && !self.still_waits_for_confirmation(session, generation) {
            self.mark_vault_session_persisted(session);
            self.apply_save_status_for_session(&path, session, SaveStatus::Idle, cx);
        } else {
            self.save_on_request(cx);
        }
    }
}
