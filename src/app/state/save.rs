//! Background saves: the payload per vault session and one writer per file.

use super::*;
use crate::keepass::{ChangedFile, SaveError, SaveReceipt, SaveTrouble};

/// What a writer does.
enum Writing {
    All(Box<SavePayload>),
    OnlyConfirm(Box<dyn FnOnce() -> Result<SaveReceipt, SaveError> + Send>),
}

/// What a save may write to.
#[derive(Clone, Copy)]
pub(super) enum Onto<'a> {
    /// The file as the vault knows it, and nothing else.
    ItsFile,
    /// What another program has written there, and exactly that.
    Changed(&'a ChangedFile),
    /// The place where the file was, if it is gone. Only for somebody who has
    /// asked for it.
    ItsOldPlace,
}

impl AppState {
    /// Spawn an atomic save of the open vault on a background thread.
    ///
    /// Concurrency model: snapshots the live `Database` once on the foreground
    /// (cheap memcpy) and ships the clone + key material to a worker. The UI
    /// thread is free during the ~500 ms Argon2 KDF. Saves are serialized per
    /// path via `saves_in_flight`: while one runs, further requests only set
    /// a flag, and the completion callback snapshots the then-latest document
    /// state for one trailing save - the latest state always wins, but we
    /// never have two writers racing on the same file.
    pub fn save_async(&mut self, cx: &mut Context<Self>) {
        self.save_async_internal(true, cx);
    }

    /// Save locally but skip the cloud-sync push afterwards. Used for
    /// purely cosmetic mutations (today: sidebar group collapse/expand)
    /// where firing a SharePoint upload on every click would burn
    /// bandwidth and - worse - race against any already-in-flight sync
    /// to produce a 412 ETag mismatch and an unnecessary Conflict
    /// overlay. The change still rides out to the cloud the next time
    /// any "real" mutation triggers `save_async`, so other devices
    /// eventually see the updated flags.
    pub fn save_async_local_only(&mut self, cx: &mut Context<Self>) {
        self.save_async_internal(false, cx);
    }

    fn save_async_internal(&mut self, sync_after: bool, cx: &mut Context<Self>) {
        if matches!(self.vault, VaultStatus::LockedPendingSave) {
            self.retry_unpersisted_vault_saves(cx);
            return;
        }
        let VaultStatus::Open { path, .. } = &self.vault else {
            return;
        };
        let target = path.clone();
        let Some(session_id) = self.active_vault_session_id else {
            return;
        };
        self.request_save_for_session(target, session_id, sync_after, cx);
    }

    /// Snapshot a `SavePayload` only from the session that issued the request.
    /// Matching only by path would let a reopened copy of the same file donate
    /// its payload to an old session's trailing save.
    pub(super) fn save_payload_for_session(
        &self,
        target: &Path,
        session_id: VaultSessionId,
    ) -> Option<SavePayload> {
        self.document_for_session(target, session_id)
            .map(VaultDocument::save_payload)
    }

    /// The document of exactly this session, in front, behind another vault or
    /// behind the lock. A merged save is built from it, which keeps the shared
    /// guard over the file on disk: a payload made without it would write over
    /// a newer file from another program.
    pub(super) fn document_for_session(
        &self,
        target: &Path,
        session_id: VaultSessionId,
    ) -> Option<&VaultDocument> {
        if let VaultStatus::Open { document, path, .. } = &self.vault
            && path == target
            && self.active_vault_session_id == Some(session_id)
        {
            return Some(document);
        }
        self.parked
            .get(target)
            .filter(|session| session.session_id == session_id)
            .map(|session| &*session.document)
            .or_else(|| {
                self.deferred_lock_sessions
                    .get(&session_id)
                    .filter(|session| session.path == target)
                    .map(|session| &*session.document)
            })
    }

    /// The file has the vault as it was at `generation`, whether or not macOS
    /// has confirmed that. A mark that went with a change is gone there as well,
    /// and what the file says after a lock or a quit can be somebody else's.
    pub(super) fn note_in_file(
        &mut self,
        target: &Path,
        session_id: VaultSessionId,
        generation: Option<u64>,
    ) {
        let is_open = self.active_vault_session_id == Some(session_id);
        let document = match &mut self.vault {
            VaultStatus::Open { document, .. } if is_open => Some(document),
            _ => match self.parked.get_mut(target) {
                Some(parked) if parked.session_id == session_id => Some(&mut parked.document),
                _ => {
                    let behind_the_lock = self.deferred_lock_sessions.get_mut(&session_id);
                    behind_the_lock.map(|session| &mut session.document)
                }
            },
        };
        if let (Some(document), Some(generation)) = (document, generation) {
            document.note_in_file(generation);
            // What was changed while this was written can still be discarded, and
            // then the file has the mark.
            if document.is_in_file() {
                self.forget_lost_marks(target, session_id);
            }
        }
    }

    /// The next save of the vault: its whole content, or only the question
    /// that is still open when the file has it already. A new master password
    /// goes along with whatever is written.
    fn what_to_write(
        &self,
        target: &Path,
        session_id: VaultSessionId,
        onto: Onto,
    ) -> Option<Writing> {
        let document = self.document_for_session(target, session_id)?;
        let new_key = self.new_key_for(session_id);
        if matches!(onto, Onto::ItsFile)
            && new_key.is_none()
            && self.only_confirmation_is_missing(target, session_id)
        {
            return Some(Writing::OnlyConfirm(Box::new(
                document.confirm_last_save(target),
            )));
        }
        let payload = match onto {
            Onto::ItsFile => self.save_payload_for_session(target, session_id)?,
            Onto::Changed(file) => document.save_payload_over(document.database().clone(), file),
            Onto::ItsOldPlace => {
                (self.save_payload_for_session(target, session_id)?).and_make_the_file_again()
            }
        };
        Some(Writing::All(Box::new(match new_key {
            Some(new) => payload.with_key(new),
            None => payload,
        })))
    }

    /// Saves something new. Whoever was warned before was not told about it.
    pub(super) fn request_save_for_session(
        &mut self,
        target: PathBuf,
        session_id: VaultSessionId,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) {
        forget_the_warning_before_quitting();
        self.start_save(target, session_id, sync_after, cx);
    }

    /// Saves a vault that has taken in what another program wrote to its
    /// file, and replaces exactly that. The copy in the cloud has never heard of
    /// it.
    pub(super) fn request_save_over(
        &mut self,
        target: PathBuf,
        session_id: VaultSessionId,
        file: &ChangedFile,
        cx: &mut Context<Self>,
    ) {
        forget_the_warning_before_quitting();
        if let Some(document) = self.document_for_session(&target, session_id) {
            document.has_something_from_elsewhere();
        }
        self.start_writing(target, session_id, true, Onto::Changed(file), cx);
    }

    /// Run or queue a save for an exact vault session. The per-path slot still
    /// serializes writers, while `session_id` prevents cross-session results.
    pub(super) fn start_save(
        &mut self,
        target: PathBuf,
        session_id: VaultSessionId,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) {
        self.start_writing(target, session_id, sync_after, Onto::ItsFile, cx);
    }

    /// Starts the save that waited for the one that had the slot. The file is
    /// only made again if that one has failed because there is none.
    pub(super) fn start_what_waited(
        &mut self,
        target: PathBuf,
        queued: &QueuedSave,
        sync_after: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = queued.pending_session else {
            return;
        };
        let makes_it = queued.makes_the_file_again == Some(session_id)
            && self.trouble_of(session_id) == Some(SaveTrouble::Missing);
        let onto = match makes_it {
            true => Onto::ItsOldPlace,
            false => Onto::ItsFile,
        };
        self.start_writing(target, session_id, sync_after, onto, cx);
    }

    pub(super) fn start_writing(
        &mut self,
        target: PathBuf,
        session_id: VaultSessionId,
        sync_after: bool,
        onto: Onto,
        cx: &mut Context<Self>,
    ) {
        if !self.save_session_is_retained(&target, session_id) {
            self.end_a_change_nobody_writes(session_id, SaveTrouble::Other, cx);
            return;
        }
        // A push that a failed save left undone. Nobody waits for it, so
        // it must not bring up a question as a push after an edit may.
        let owed_push = self.owes_a_push(session_id);
        self.mark_vault_session_unpersisted(session_id);

        if let Some(queued) = self.saves_in_flight.get_mut(&target) {
            queued.pending_session = Some(session_id);
            queued.sync_after |= sync_after;
            if matches!(onto, Onto::ItsOldPlace) {
                queued.makes_the_file_again = Some(session_id);
            }
            self.apply_save_status_for_session(&target, session_id, SaveStatus::Saving, cx);
            return;
        }
        // Resolve the payload before announcing `Saving`. Announcing first and
        // then bailing left the session counted as unpersisted with no writer
        // running: quit stayed vetoed, the status never left `Saving`, and the
        // discard escape waits for `Failed`, which would never arrive.
        let Some(payload) = self.what_to_write(&target, session_id, onto) else {
            self.end_a_change_nobody_writes(session_id, SaveTrouble::Other, cx);
            self.save_failed(&target, session_id, SaveTrouble::Other, sync_after, cx);
            return;
        };
        let queued_save = QueuedSave::new(session_id);
        let abort = queued_save.abort.clone();
        // Before the status, which publishes whether quitting has to wait.
        self.saves_in_flight.insert(target.clone(), queued_save);
        self.apply_save_status_for_session(&target, session_id, SaveStatus::Saving, cx);

        let generation = self.document_generation_for_session(&target, session_id);
        let has_new_key = self.new_key_for(session_id).is_some();
        let save_target = target.clone();
        let task = cx.background_spawn(async move {
            match payload {
                Writing::All(payload) => payload.save_to_with_abort(&save_target, &abort),
                Writing::OnlyConfirm(ask_again) => ask_again(),
            }
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                let writer = state.saves_in_flight.get(&target);
                let is_the_writer = writer.is_some_and(|queued| queued.owner == session_id);
                if is_the_writer && matches!(result, Err(SaveError::ExternalModification(_))) {
                    // Another program wrote the file. This save goes on with
                    // what is there now, and keeps its slot until then. No
                    // merge makes a file again.
                    state.merge_with_the_file(target, session_id, sync_after, cx);
                    return;
                }
                let queued = is_the_writer.then(|| state.saves_in_flight.remove(&target));
                let Some(queued) = queued.flatten() else {
                    // Nobody waits for this save any more, or a different
                    // writer owns the slot. Never let an unexpected callback
                    // consume or update another session's bookkeeping. What
                    // key the file has is still for the vault to know.
                    state.settle_the_new_key(session_id, has_new_key, generation, &result, cx);
                    return;
                };
                let mut generation = generation;
                // A new master password that did not get into the file, in
                // which everything else is.
                let mut only_the_key = false;
                let receipt = match result {
                    Ok(receipt) => {
                        if has_new_key {
                            generation = state.the_file_has_the_new_key(session_id, generation, cx);
                        }
                        Some(receipt)
                    }
                    Err(error) => {
                        let trouble = error.trouble();
                        only_the_key =
                            has_new_key && state.the_new_key_was_not_saved(session_id, trouble, cx);
                        if !only_the_key {
                            state.save_failed(&target, session_id, &error, sync_after, cx);
                        }
                        None
                    }
                };
                if receipt.is_some() {
                    state.note_in_file(&target, session_id, generation);
                }
                let durable = receipt.as_ref().is_some_and(|receipt| receipt.is_durable());
                if receipt.is_some() && !durable {
                    state.save_unconfirmed(&target, session_id, generation, sync_after, cx);
                } else if durable {
                    state.note_saved_state(session_id, generation);
                    state.note_moved_folders(&target, session_id);
                    if state.save_worked(session_id) {
                        // Also for a vault nobody looks at.
                        cx.notify();
                    }
                    state.apply_save_status_for_session(&target, session_id, SaveStatus::Saved, cx);
                } else if only_the_key {
                    state.apply_save_status_for_session(&target, session_id, SaveStatus::Idle, cx);
                }
                let settled = durable || only_the_key;

                // A successful payload makes its owner durable unless that
                // same session requested a newer trailing snapshot.
                if settled
                    && queued.pending_session != Some(session_id)
                    && state.new_key_for(session_id).is_none()
                {
                    state.mark_vault_session_persisted(session_id);
                }

                // More mutations landed while this save ran. Run one trailing
                // save of the *latest* document state; any cloud push (ours or
                // the queued requests') rides on that save instead, so the
                // newest bytes are what reach the server - pushing now would
                // upload state the trailing save is about to supersede.
                let push = queued.sync_after || sync_after;
                state.start_what_waited(target.clone(), &queued, push, cx);
                if state.go_on_with_the_new_key(&target, push || owed_push, cx) {
                    return;
                }

                // Lock requests wait for local durability, not cloud sync.
                // Once the final writer succeeds, clear secrets immediately.
                if settled && state.finish_deferred_lock_if_ready() {
                    cx.notify();
                    return;
                }
                if only_the_key {
                    // The save before it left its push to this one.
                    state.push_what_the_cloud_lacks(&target, cx);
                    return;
                }
                if durable && (sync_after || owed_push) {
                    let receipt = receipt.expect("durable save has a receipt");
                    let published = receipt.published();
                    state.push_after_save(&target, session_id, published, cx);
                }
            });
        })
        .detach();
    }

    /// Chain into sync against the same vault that just saved - even if the
    /// user has switched away. `sync_now_for_path` routes its results back to
    /// whichever slot still owns `target`, so a parked vault's edit still
    /// makes it to SharePoint.
    pub(super) fn push_after_save(
        &mut self,
        target: &Path,
        session_id: VaultSessionId,
        published: PublishedBytes,
        cx: &mut Context<Self>,
    ) {
        if self.vault_session_is_current(target, session_id)
            && self.save_should_reach_the_cloud(target)
            // The sync that follows belongs to whatever relationship this
            // vault has *now*: the save carried none of its own.
            && let Some(session) = self.sync_session_for(target)
        {
            self.sync_now_for_path_inner(target, session, Some(published), cx);
        }
    }
}
