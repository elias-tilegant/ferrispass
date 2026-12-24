//! Opening, saving and giving up an edit, for the entry editor.

use std::time::Duration;

use super::*;
use crate::app::editor::{EditKind, EditSession, FolderList, OpenStep, Unready};
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::SettingsStore;
use crate::keepass::{EntryField, FieldQuestion, SaveTrouble};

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
    /// Nothing was done: the last save of this editor is on its way into the
    /// file, and nobody knows yet whether it gets there.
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
            document.mark_step(entry_id, false);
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
        if let Some(document) = document
            && editor.is_unsaved()
        {
            document.settle_editing(&mut editor.editing);
            if !editor.is_unsaved() {
                editor.forget_the_rule();
                editor.step_before = None;
            }
        }
        if !editor.is_unsaved() {
            EditorState::InFile
        } else if self.save_queue_contains_session(vault) {
            EditorState::OnItsWay
        } else {
            EditorState::NotSaved(self.trouble_of(vault).unwrap_or_default())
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
        if self.editor_state(editor) == EditorState::OnItsWay {
            return Ok(EditorSave::StillSaving);
        }
        if let Some(unready) = editor.unready() {
            return Ok(EditorSave::Unready(unready));
        }
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Ok(EditorSave::OtherVault);
        };
        let was_in_file = document.is_in_file();
        let (fields, folder) = (editor.to_save(), editor.folder().to_string());
        let is_new_password = editor.is_changed(&EntryField::Password.into());
        // One that somebody typed may be the one that counts there.
        let has_to_change_there = editor.replaces_password();
        let outcome = document.save_editing(&mut editor.editing, &fields, &folder, bring_back)?;
        let done = match outcome {
            EditOutcome::Done(done) => done,
            EditOutcome::Ask(questions) => return Ok(EditorSave::Ask(questions)),
            EditOutcome::Deleted(deleted) => return Ok(EditorSave::Deleted(deleted)),
        };
        editor.show_what_is_in_the_vault();
        // The try this one takes the place of never counted.
        put_step_back(document, editor);
        if is_new_password && let Some(entry_id) = editor.entry_id() {
            let before = document.mark_step(entry_id, has_to_change_there);
            editor.step_before = editor.is_unsaved().then_some(before);
        }
        if let Some(entry_id) = editor.entry_id() {
            self.show_edited_entry(entry_id, &done, cx);
        }
        if done.wrote() {
            self.save_async(cx);
        } else {
            self.nothing_new_to_save(was_in_file, cx);
        }
        Ok(EditorSave::Done(done))
    }

    /// Gives up what is in the form, and what this editor saved but the file
    /// does not have. Afterwards form and vault are as the file is. Says
    /// `false`, and does nothing, while a save is on its way: nobody knows yet
    /// what the file will have.
    pub fn discard_editor(
        &mut self,
        editor: &mut EditSession,
        cx: &mut Context<Self>,
    ) -> Result<bool, MutationError> {
        let is_open = self.active_vault_session_id == Some(editor.vault());
        if !is_open || self.editor_state(editor) == EditorState::OnItsWay {
            return Ok(false);
        }
        let VaultStatus::Open { document, .. } = &mut self.vault else {
            return Ok(false);
        };
        let was_unsaved = editor.is_unsaved();
        let was_in_file = document.is_in_file();
        document.discard_editing(&mut editor.editing)?;
        put_step_back(document, editor);
        editor.forget_the_rule();
        editor.show_what_is_in_the_vault();
        if was_unsaved {
            let entry_id = editor.entry_id().unwrap_or_default().to_string();
            self.show_edited_entry(&entry_id, &EditDone::default(), cx);
            self.nothing_new_to_save(was_in_file, cx);
        }
        Ok(true)
    }

    /// After a step that wrote nothing new. If it took back all that the file
    /// lacked, there is nothing left to save or to warn about. Otherwise what
    /// still waits for the file, or for macOS to confirm it, is tried again.
    fn nothing_new_to_save(&mut self, was_in_file: bool, cx: &mut Context<Self>) {
        let VaultStatus::Open { document, path, .. } = &self.vault else {
            return;
        };
        let Some(session) = self.active_vault_session_id else {
            return;
        };
        if !self.unpersisted_vault_sessions.contains(&session)
            || self.save_queue_contains_session(session)
        {
            return;
        }
        if document.is_in_file() && !was_in_file {
            let path = path.clone();
            self.mark_vault_session_persisted(session);
            self.apply_save_status_for_session(&path, session, SaveStatus::Idle, cx);
        } else {
            self.save_on_request(cx);
        }
    }
}

/// Undoes what the last save of this editor did to the open step of its entry,
/// if that save is not in the file.
fn put_step_back(document: &mut VaultDocument, editor: &mut EditSession) {
    let before = editor.step_before.take();
    if let Some((entry_id, before)) = editor.entry_id().zip(before) {
        document.put_step_back(entry_id, before);
    }
}
