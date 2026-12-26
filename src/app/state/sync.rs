//! Syncing: manual and automatic runs, remote conflicts, and committing a
//! merge.

use super::changed_file::all_picks;
use super::may_only_read::Look;
use super::merge_save::{MergeSave, MergeSaved, save_merge};
use super::*;
use crate::keepass::merge::ApplyError;
use crate::sync::service::RefreshCheck;

/// Whether a push that has come back may ask something: if it was allowed to,
/// or if the request that waited for it is.
fn asks(interactive: bool, pending: Option<&QueuedSyncRequest>, session: SyncSession) -> bool {
    interactive || pending.is_some_and(|it| it.session == session && it.interactive)
}

/// What the log and the old window say about two copies that cannot be put
/// together.
pub(super) fn merge_blocked(error: &ApplyError) -> String {
    format!("Merge blocked: {error}")
}

impl AppState {
    /// Push the active vault's local file to SharePoint. Used as the
    /// manual SyncSettings → Sync now button. No-op when no vault is
    /// active or the active vault is local-only.
    pub fn sync_now(&mut self, cx: &mut Context<Self>) {
        let target = match &self.vault {
            VaultStatus::Open { path, .. } => path.clone(),
            _ => return,
        };
        self.sync_now_for_path(&target, cx);
    }

    /// Path-aware sync trigger. Works for both the active vault and a
    /// vault the user has parked (e.g., after edit-then-switch). All
    /// background-task results are routed back to whichever slot
    /// (`vault` or `parked[target]`) holds the binding at completion
    /// time, so a sync that finishes after the user has switched away
    /// updates the saving vault, not whoever is now in focus.
    ///
    /// This is the *interactive* entry point (manual "Sync now" button,
    /// on-save push, post-resolution re-sync) - a resulting conflict is
    /// allowed to open the Conflict overlay. Background auto-sync uses
    /// `sync_now_for_path_inner(.., false, ..)` so it can never do that.
    pub fn sync_now_for_path(&mut self, target: &Path, cx: &mut Context<Self>) {
        let Some(session) = self.sync_session_for(target) else {
            return;
        };
        self.sync_now_for_path_inner(target, session, true, None, cx);
    }

    pub(super) fn sync_now_for_path_inner(
        &mut self,
        target: &Path,
        session: SyncSession,
        interactive: bool,
        published: Option<PublishedBytes>,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_session_is_current(target, session) {
            return;
        }

        // Whoever ends this doubt sends what is saved by then. What waited here
        // would go out later than that, and be older.
        if self.settings_are_in_doubt(target) {
            return;
        }

        // One push per vault at a time - see `syncs_in_flight`. Queue a
        // follow-up instead of racing; it runs once the in-flight push
        // completes and uses the newest request's exact session + bytes. A
        // vault that was disconnected meanwhile has nothing to wait for.
        let may_sync = self.has_sync_binding_for(target)
            || !known_to_have_no_sync_config(crate::sync::config::config_path_for(target));
        if let Some(queued) = self.syncs_in_flight.get_mut(target)
            && may_sync
        {
            queued.queue(QueuedSyncRequest {
                session,
                interactive,
                bytes: published,
            });
            // The push on its way can be one from before a lock, and this
            // session has not said yet that it syncs. A look into the cloud
            // would then bring what is there into the vault, while bytes
            // without it wait to go out.
            self.apply_sync_status_for_session(target, session, SyncStatus::Syncing, cx);
            return;
        }
        let Some((config, token)) = self.snapshot_sync_inputs_for_session(target, session.vault)
        else {
            // No live binding. This usually means the unlock-time binding
            // restore failed (network blip), so retry it and hold this push
            // until it lands: `try_restore_sync_binding` is idempotent, and
            // auto-sync is pull-only unless the status is `Failed`, so a
            // dropped push here was never retried by anything. A parked vault
            // gets the same: the restore finds its slot by session.
            self.queue_push_awaiting_restore(
                target,
                QueuedSyncRequest {
                    session,
                    interactive,
                    bytes: published,
                },
            );
            self.try_restore_sync_binding(target.to_path_buf(), cx);
            return;
        };
        // The file has another version of something, or it lacks the answers.
        // The save after that sends the vault.
        if self.decides_before_the_cloud(session.vault) {
            self.apply_sync_status_for_session(target, session, SyncStatus::Waiting, cx);
            return;
        }
        let bytes_source = match published {
            Some(published) => BytesSource::Published(published),
            None => match self.current_bytes_reader_for_session(target, session.vault) {
                Some(reader) => BytesSource::Read(Box::new(reader)),
                None => return,
            },
        };
        let local_path = target.to_path_buf();
        self.looks_at_the_copy(target, session.vault);
        self.syncs_in_flight
            .insert(local_path.clone(), QueuedSync::new(session));
        self.may_only_read.remove(target);

        self.apply_sync_status_for_session(target, session, SyncStatus::Syncing, cx);

        let task_config = config.clone();
        let sign_ins = self.sign_ins;
        let task = cx.background_spawn(async move {
            let PublishedBytes { bytes, key } = match bytes_source {
                BytesSource::Published(published) => published,
                BytesSource::Read(reader) => reader().map_err(|error| {
                    crate::sync::service::ServiceError::LocalVault(error.to_string())
                })?,
            };
            let token = crate::sync::service::ensure_provider_ready(&task_config, token)?;
            let uploaded = crate::sync::config::local_revision(&bytes);
            let outcome = match task_config.uploaded_local_revision.as_deref() {
                // The file there has all of it.
                Some(sent) if sent == uploaded => {
                    crate::sync::service::only_fetch(&task_config, &token)?
                }
                _ => crate::sync::service::upload_after_save(&task_config, &token, &bytes)?,
            };
            Ok::<_, crate::sync::service::ServiceError>((outcome, token, uploaded, key))
        });

        let callback_path = local_path;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                let Some(pending) = state.push_came_back(&callback_path, session, cx) else {
                    return;
                };
                let conflict_interactive = asks(interactive, pending.as_ref(), session);
                match result {
                    Ok((outcome, fresh_token, uploaded_revision, key)) => {
                        state.with_sync_binding_mut_for_session(
                            &callback_path,
                            session,
                            |binding| binding.access_token = fresh_token,
                        );
                        use crate::sync::service::UploadAfterSave;
                        match outcome {
                            UploadAfterSave::Synced { new_etag, item: _ } => {
                                // Persist best effort; if the disk write fails
                                // we'll just re-detect a conflict next push
                                // (and re-resolve).
                                if let Some(config) = state.record_upload_baseline(
                                    &callback_path,
                                    session,
                                    new_etag,
                                    uploaded_revision,
                                    key,
                                ) {
                                    let _ = crate::sync::config::save(&config);
                                }
                                state.is_synced(&callback_path, session, 0, cx);
                                // Saves that completed while this push ran
                                // queued behind it - run the one follow-up
                                // push that carries their bytes.
                                if let Some(pending) = pending {
                                    state.start_queued_sync(&callback_path, pending, cx);
                                }
                            }
                            UploadAfterSave::Conflict {
                                remote_bytes,
                                remote_etag,
                            } => {
                                // Any queued follow-up is deliberately
                                // dropped here: the merge diff runs against
                                // the *current* in-memory document, so edits
                                // that queued behind this push are already
                                // part of what gets merged and re-uploaded.
                                state.handle_remote_conflict_for(
                                    &callback_path,
                                    session,
                                    remote_bytes,
                                    remote_etag,
                                    conflict_interactive,
                                    cx,
                                );
                            }
                        }
                    }
                    Err(e) if state.was_refused_before(&e, sign_ins) => {
                        state.sync_now_for_path_inner(
                            &callback_path,
                            session,
                            conflict_interactive,
                            None,
                            cx,
                        );
                    }
                    Err(ServiceError::MayNotChange(why)) => {
                        state.is_refused(&callback_path, session, why, conflict_interactive, cx);
                    }
                    Err(e) => {
                        // Queued follow-up dropped on purpose: it would hit
                        // the same broken network/grant immediately. The
                        // auto-sync tick's Failed-recovery branch owns the
                        // retry, and the queued edits are already on disk
                        // for it to push.
                        let status = state.note_sync_failure(&callback_path, e);
                        state.apply_sync_status_for_session(&callback_path, session, status, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The vault and the cloud have the same. If the question about them is
    /// still on the screen, it has been answered: the answer can also get
    /// there with a push that was not its own.
    pub(super) fn is_synced(
        &mut self,
        target: &Path,
        session: SyncSession,
        auto_merged: usize,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_session_is_current(target, session) {
            return;
        }
        let at = chrono::Local::now();
        self.nobody_asks(session.vault, true, cx);
        // Also if the cloud has got back the very copy from before: then the
        // settings do not say that this was another exchange.
        self.note_what_is_open(target, session);
        self.apply_sync_status(target, SyncStatus::Synced { at, auto_merged }, cx);
        self.is_answered(target, cx);
        self.ask_who_gets_to_it(target, cx);
    }

    /// Takes the question about the two from the screen.
    pub(super) fn is_answered(&mut self, target: &Path, cx: &mut Context<Self>) {
        // Only the vault in front has one.
        if self.is_active_vault(target) && self.overlay == Overlay::Conflict {
            self.overlay = Overlay::None;
            cx.notify();
        }
    }

    /// Ends the push that `session` had on its way for `target`, and gives
    /// back the request that waited for it. `None` when what comes back is
    /// nobody's business any more.
    pub(super) fn push_came_back(
        &mut self,
        target: &Path,
        session: SyncSession,
        cx: &mut Context<Self>,
    ) -> Option<Option<QueuedSyncRequest>> {
        let queued = self.syncs_in_flight.remove(target)?;
        if queued.owner != session {
            self.syncs_in_flight.insert(target.to_path_buf(), queued);
            return None;
        }

        // Lock + reopen creates a new owner even for the same path.
        // Never apply the old token/etag/conflict to that session;
        // only hand off an explicitly queued request owned by it.
        if !self.sync_session_is_current(target, session) {
            if let Some(pending) = queued.pending {
                self.start_queued_sync(target, pending, cx);
            }
            return None;
        }
        Some(queued.pending)
    }

    pub(super) fn start_queued_sync(
        &mut self,
        target: &Path,
        request: QueuedSyncRequest,
        cx: &mut Context<Self>,
    ) {
        if self.sync_session_is_current(target, request.session) {
            self.sync_now_for_path_inner(
                target,
                request.session,
                request.interactive,
                request.bytes,
                cx,
            );
        }
    }

    /// Run a background auto-sync pull for every synced vault in memory -
    /// the active one plus any the user parked. Driven by the AppShell's
    /// auto-sync timer. Cheap when nothing changed remotely (one metadata
    /// round-trip per vault); only downloads + merges the vaults whose
    /// remote actually advanced.
    pub fn auto_sync_all(&mut self, cx: &mut Context<Self>) {
        let mut targets: Vec<PathBuf> = Vec::new();
        if let VaultStatus::Open { path, .. } = &self.vault
            && self.sync.is_some()
        {
            targets.push(path.clone());
        }
        for (path, session) in &self.parked {
            if session.sync.is_some() {
                targets.push(path.clone());
            }
        }
        for target in targets {
            self.auto_sync_for_path(&target, cx);
        }
    }

    /// Background auto-sync *pull* for a single vault. Unlike
    /// `sync_now_for_path` (which always re-uploads the local bytes), this
    /// only ever writes to the server when there's genuinely something to
    /// pull: it does a cheap metadata check (`refresh_check`) and only
    /// downloads + merges when the remote moved ahead. That stops a
    /// 15-minute timer from minting a fresh SharePoint version every tick
    /// with byte-identical content.
    ///
    /// It doubles as the OAuth keep-alive: `ensure_fresh` refreshes the
    /// access token when it's near expiry, and we write the fresh token
    /// back into the binding - that refresh resets the refresh token's
    /// sliding-inactivity window, which is the whole point of running on a
    /// timer in the first place.
    ///
    /// Quiet by design. Transient failures (offline, a brief Graph blip)
    /// leave the current status untouched rather than flapping the UI to
    /// `Failed` on every tick. A terminal `InvalidGrant` does flip to
    /// `Reconnect` (with the Azure reason) so the user discovers an expired
    /// sign-in while the app is open - early enough to fix it before it
    /// blocks a real save.
    pub(super) fn auto_sync_for_path(&mut self, target: &Path, cx: &mut Context<Self>) {
        let Some(session) = self.sync_session_for(target) else {
            return;
        };
        // Skip vaults mid-operation, and don't fire while the user answers a
        // question about two versions - auto-merging underneath it would be
        // jarring. Connecting is no reason: it is about another vault, or this
        // one is busy or signed out meanwhile, and it can take minutes in a
        // window of its own.
        let activity = self.sync_activity_for(target);
        let busy = activity == Some(SyncActivity::Busy);
        // Nor before the provider wants to hear of it again. Sending a whole file at
        // every tick is what provokes the limit, and also a look counts.
        // While somebody is asked about the file, what the cloud has would be
        // fetched and decrypted only to wait for the answer.
        if busy
            || self.sync_is_backing_off(target)
            || self.decides_before_the_cloud(session.vault)
            || matches!(self.overlay, Overlay::Conflict | Overlay::FileConflict)
        {
            return;
        }
        // One auto-sync request per vault at a time. A stalled Graph call
        // must not let the next tick start a competing one.
        // Nor while a remote from an earlier sync is still being decrypted:
        // two long KDF runs for one vault would only compete for the CPU.
        if self.auto_sync_in_flight.contains(target)
            || self.remote_merges_in_flight.contains_key(target)
        {
            return;
        }
        // Recover from a prior failed sync (e.g. a push that lost the
        // network) with a full push retry - `sync_now_for_path` re-uploads
        // local bytes and falls into the merge path on a 412, so it heals
        // both stranded local edits and a half-finished merge. The cheap
        // pull-check below would miss those because the remote ETag hasn't
        // moved. `interactive: false` so a background retry of a *conflict*
        // never pops the overlay unattended.
        // A conflict waiting for the user is not a failure to retry. It
        // reports itself as failed so the pill says something, but pushing
        // again only earns the same 412 and defers again, so the cheap checks
        // below decide instead: they push when this copy has moved, look when
        // the remote may have, and otherwise leave it alone until the user
        // answers. Neither is a question: until then nothing is sent, and only
        // another copy than the one it is about is worth a look. Nor does it help
        // to send the file again to somebody who does not take it.
        let is_questioned = self.questioned_revision(target).is_some();
        let only_looks = self.only_looks(target, session);
        if activity == Some(SyncActivity::Failed)
            && !is_questioned
            && !self.deferred_conflicts.contains_key(target)
            && !only_looks
        {
            self.sync_now_for_path_inner(target, session, false, None, cx);
            return;
        }
        let Some((config, _)) = self.snapshot_sync_inputs_for_session(target, session.vault) else {
            return;
        };

        // A save that never reached the cloud leaves the local file ahead of
        // what was last uploaded, and the remote etag has not moved either, so
        // the pull check below would call that Synced. It happens whenever a
        // push was dropped: a lock during a save, a quit, a crash, a binding
        // that had not been restored yet. Push instead of checking.
        if !is_questioned && !only_looks && self.is_ahead(target, &config) == Some(true) {
            self.sync_now_for_path_inner(target, session, false, None, cx);
            return;
        }
        self.look_there(target, session, Look::IfItChanged, cx);
    }

    /// Looks whether the copy has changed, and merges it then. Sends nothing
    /// for it.
    pub(super) fn look_there(
        &mut self,
        target: &Path,
        session: SyncSession,
        look: Look,
        cx: &mut Context<Self>,
    ) {
        let Some((config, token)) = self.snapshot_sync_inputs_for_session(target, session.vault)
        else {
            return;
        };
        if self.auto_sync_in_flight.contains(target) {
            return;
        }
        let questioned = self.questioned_revision(target).map(ToOwned::to_owned);
        self.looks_at_the_copy(target, session.vault);
        self.auto_sync_in_flight.insert(target.to_path_buf());
        let task_config = config;
        let sign_ins = self.sign_ins;
        // The revision a conflict on this vault is waiting to be answered
        // about. The check below already names the remote's, so recognising
        // the same one costs nothing and saves fetching the whole file again
        // on every interval for as long as the user puts off answering.
        let deferred = questioned.or_else(|| self.deferred_conflicts.get(target).cloned());
        let task = cx.background_spawn(async move {
            let token = crate::sync::service::ensure_provider_ready(&task_config, token)?;
            if let Look::AtAllOfIt { .. } = look {
                let there = crate::sync::service::download_remote(&task_config, &token)?;
                return Ok((token, None, Some(there)));
            }
            let check = crate::sync::service::refresh_check(&task_config, &token)?;
            let (RefreshCheck::Same { is_shared } | RefreshCheck::RemoteAhead { is_shared, .. }) =
                check;
            let pulled = match check {
                RefreshCheck::Same { .. } => None,
                RefreshCheck::RemoteAhead { remote_etag, .. }
                    if deferred.as_deref() == Some(remote_etag.as_str()) =>
                {
                    None
                }
                RefreshCheck::RemoteAhead { .. } => {
                    Some(crate::sync::service::download_remote(&task_config, &token)?)
                }
            };
            Ok::<_, crate::sync::service::ServiceError>((token, Some(is_shared), pulled))
        });

        let callback_path = target.to_path_buf();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                state.auto_sync_in_flight.remove(&callback_path);

                // Revalidate: while this pull was in flight the user may have
                // started a manual sync, hit a conflict, disconnected, or
                // locked and reopened the same path. Results belong only to
                // the exact session that dispatched the request.
                if !state.sync_session_is_current(&callback_path, session)
                    || !state.has_sync_binding_for(&callback_path)
                {
                    return;
                }

                match result {
                    Ok((fresh_token, is_shared, pulled)) => {
                        // Keep-alive: persist the (possibly refreshed) token
                        // so the next tick rides on it and the inactivity
                        // window stays reset.
                        state.with_sync_binding_mut_for_session(&callback_path, session, |b| {
                            b.access_token = fresh_token
                        });
                        if let Some(is_shared) = is_shared {
                            state.sees_who_gets_to_it(&callback_path, session, is_shared, cx);
                        }
                        let counts = state.a_look_worked(&callback_path, session);
                        // Only act on the pull result from a healthy resting
                        // state. If a manual sync moved us to Syncing, or a
                        // reconnect arrived, this background result is stale -
                        // drop it; the next tick re-checks. (The token write
                        // above is always safe and worth keeping.)
                        //
                        // A vault waiting for the user is the exception, and
                        // the one that matters: it reports itself as failed,
                        // so dropping the result here meant a remote that had
                        // moved was fetched and thrown away on every tick,
                        // and the user was never told there was more to it.
                        if !counts {
                            return;
                        }
                        let waiting_for_the_user = state.waits_for_somebody(&callback_path);
                        match pulled {
                            // Nothing new, and a conflict is still waiting: it
                            // is not synced, whatever the keep-alive says.
                            None if waiting_for_the_user => {
                                state.waits_for_answers(&callback_path, session, cx);
                            }
                            None => state.nothing_new_there(&callback_path, session, cx),
                            Some((remote_bytes, remote_etag)) => {
                                // `interactive: false` - a background pull
                                // silently auto-merges conflict-free changes
                                // but must never replace whatever overlay the
                                // user has open with the Conflict overlay; a
                                // real conflict is deferred to a Failed hint
                                // instead. Unless somebody waits for it.
                                state.handle_remote_conflict_for(
                                    &callback_path,
                                    session,
                                    remote_bytes,
                                    remote_etag,
                                    look == Look::AtAllOfIt { may_ask: true },
                                    cx,
                                );
                            }
                        }
                    }
                    Err(error) if state.was_refused_before(&error, sign_ins) => {
                        state.auto_sync_for_path(&callback_path, cx);
                    }
                    Err(ServiceError::Auth(AuthError::InvalidGrant(detail))) => {
                        state.apply_sync_status_for_session(
                            &callback_path,
                            session,
                            SyncStatus::Reconnect { detail },
                            cx,
                        );
                    }
                    Err(error) => state.a_look_failed(&callback_path, session, error, cx),
                }
            });
        })
        .detach();
    }

    /// Decrypt remote bytes with the master password, build a `ConflictReport`
    /// against the in-memory local DB, and either open the Conflict overlay
    /// (when `target` is the active vault) or mark the parked vault Failed
    /// so the user can resolve it after switching back. Auto-merge is run
    /// for both active and parked targets - silent merges don't need the UI.
    ///
    /// `interactive` gates the Conflict overlay: the user-driven paths pass
    /// `true` and a real conflict opens the overlay; background auto-sync
    /// passes `false` and a real conflict is deferred to a Failed hint
    /// instead, so an unattended pull never hijacks whatever the user is
    /// doing. Conflict-free silent merges run regardless of `interactive`.
    pub(super) fn handle_remote_conflict_for(
        &mut self,
        target: &Path,
        session: SyncSession,
        remote_bytes: Vec<u8>,
        remote_etag: String,
        interactive: bool,
        cx: &mut Context<Self>,
    ) {
        // The binding can vanish between issuing the request and this
        // callback (disconnect mid-flight). With no binding there's nothing
        // to sync against, so don't decrypt/diff or surface a conflict.
        if !self.sync_session_is_current(target, session) || !self.has_sync_binding_for(target) {
            return;
        }
        // Stamp the mutation generation from before the decrypt. The live
        // document stays editable meanwhile, and `commit_merged_for` refuses
        // to install a result whose base generation no longer matches it.
        let Some(base_generation) = self.document_generation_for_session(target, session.vault)
        else {
            return;
        };
        self.their_change_comes(target, cx);
        if let Some(document) = self.document_mut_for_session(target, session.vault) {
            document.has_the_copy(&remote_etag);
        }

        let Some(keys) = self.keys_of_the_cloud_copy(target, session.vault) else {
            // Vault was locked between issuing the upload and the 412
            // response landing - nothing to merge against. Drop silently.
            return;
        };

        // Decrypting runs the full Argon2 KDF: half a second normally, up to
        // a minute and more for a cost the user allowed. On this thread that
        // froze the whole window, so it runs in the background and the rest
        // picks up on the foreground with every guard checked again.
        self.remote_merge_token += 1;
        let token = self.remote_merge_token;
        self.remote_merges_in_flight
            .insert(target.to_path_buf(), token);
        let parse = cx
            .background_spawn(async move { crate::keepass::open_with_one_of(&remote_bytes, keys) });
        let target = target.to_path_buf();
        cx.spawn(async move |this, cx| {
            let parsed = parse.await;
            let _ = this.update(cx, |state, cx| {
                if state.remote_merges_in_flight.get(&target) != Some(&token) {
                    return;
                }
                state.remote_merges_in_flight.remove(&target);
                if !state.sync_session_is_current(&target, session)
                    || !state.has_sync_binding_for(&target)
                {
                    return;
                }
                // Copied only now: a copy made before the decrypt would
                // outlive a lock that comes in between.
                let Some(local_db) = state.database_clone_for_session(&target, session.vault)
                else {
                    return;
                };
                state.continue_remote_conflict_for(
                    &target,
                    session,
                    parsed,
                    local_db,
                    base_generation,
                    remote_etag,
                    interactive,
                    cx,
                );
            });
        })
        .detach();
    }

    /// Second half of [`Self::handle_remote_conflict_for`], on the foreground
    /// once the remote is decrypted. The merge runs against `local_db`, a copy
    /// made just now. `base_generation` is from before the decrypt, so
    /// `commit_merged_for` refuses the result if the live document was edited
    /// since.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn continue_remote_conflict_for(
        &mut self,
        target: &Path,
        session: SyncSession,
        parsed: Result<(Database, usize), keepass::db::DatabaseOpenError>,
        local_db: Database,
        base_generation: u64,
        remote_etag: String,
        interactive: bool,
        cx: &mut Context<Self>,
    ) {
        let target_is_active = matches!(
            &self.vault,
            VaultStatus::Open { path, .. } if path.as_path() == target
        );

        if parsed.is_err() {
            self.nobody_asks(session.vault, true, cx);
        }
        match parsed {
            Ok((remote_db, key)) => {
                self.note_copy_opened(target, session.vault, true);
                if self.asks_about(session.vault) || self.decides_before_the_cloud(session.vault) {
                    // The picks belong to the vault as it is, so the cloud
                    // waits. The save after the answer pushes, and meets what
                    // was read here once more.
                    self.apply_sync_status_for_session(target, session, SyncStatus::Waiting, cx);
                    return;
                }
                // It opened with a key this vault has given up. It has to get
                // the new one, also if nothing else in it is missing.
                let has_an_old_key = key > 0;
                let known = self.known_about_the_cloud(target, session.vault);
                let report = crate::keepass::merge::compare(&local_db, &remote_db, &known);
                if self.asks_in_the_window() && report.needs_the_window() {
                    let theirs = (remote_db, remote_etag);
                    self.ask_about_the_cloud(target, session, theirs, report, known, cx);
                    return;
                }

                let editing = matches!(
                    self.overlay,
                    Overlay::AddEntry | Overlay::EditEntry { .. } | Overlay::AddGroup { .. }
                ) || self.has_an_unsaved_form_of(session.vault, cx);
                let plan = RemoteMergePlan::of(&report, target_is_active, interactive, editing);
                if plan == RemoteMergePlan::AutoMerge {
                    let auto_merged_count = report.remote_only.len() + report.auto_resolved.len();
                    // Whether the merge actually changes the *remote*. A pure
                    // fast-forward - we only pulled remote-only additions
                    // and/or remote-wins resolutions - leaves the merged DB
                    // logically equal to what's already on the server, so
                    // there's nothing to push. Uploading anyway would mint a
                    // redundant SharePoint version for someone else's change.
                    // We must push only when the local side contributes:
                    // entries only we have, or a divergence our side won.
                    // Whether it does is certain only once both are merged.
                    let may_need_upload = report.has_local_contribution();
                    // Snapshot the change list now (silent path → empty
                    // picks), but defer the actual append until the
                    // local save phase inside commit_merged_for has
                    // succeeded. That way a save/reload failure doesn't
                    // leave phantom rows in the activity log.
                    let history_entries = sync_history::entries_from_report(
                        &report,
                        &crate::keepass::merge::Resolutions::default(),
                        chrono::Local::now(),
                    );
                    let merged = match crate::keepass::merge::apply_picks(
                        &local_db,
                        &remote_db,
                        &crate::keepass::merge::Resolutions::default(),
                        &report,
                    ) {
                        Ok(merged) => merged,
                        Err(error) => {
                            self.nobody_asks(session.vault, true, cx);
                            let message = merge_blocked(&error);
                            self.fails_with(target, session, message, cx);
                            return;
                        }
                    };
                    self.a_merge_settles_it(session.vault, true, cx);
                    // The report knows nothing of a change here that lost. It is an
                    // earlier version now, and nobody else has that. But if nothing
                    // was changed here, it is one that the others have dropped.
                    let has_changed = self.sent_but_for_folders(target).is_none();
                    let is_ahead = (may_need_upload || has_changed)
                        && crate::keepass::merge::has_something_new_for(&merged, &remote_db);
                    let needs_upload = is_ahead || has_an_old_key;
                    // What the file does not have yet is not here after a lock.
                    if self.may_only_read(target, session)
                        && merged == local_db
                        && let Some(file) = self.revision_of_the_file(target, session.vault)
                    {
                        // Nothing has to be saved for this merge.
                        self.the_merge_is_in_the_vault(session.vault, true);
                        let same = (!needs_upload).then_some(file);
                        self.has_all_that_is_there(target, session, remote_etag, same, cx);
                        return;
                    }
                    self.commit_merged_for(
                        target,
                        session,
                        merged,
                        remote_etag,
                        auto_merged_count,
                        needs_upload,
                        history_entries,
                        base_generation,
                        interactive,
                        cx,
                    );
                    return;
                }

                if plan == RemoteMergePlan::Defer {
                    // Two reasons, two sentences: a parked vault needs
                    // bringing back, everything else needs an explicit
                    // "Sync now" once the user is free.
                    let hint = if target_is_active {
                        "Remote conflict - choose Sync now to resolve."
                    } else {
                        "Remote conflict - switch back to this vault to resolve."
                    };
                    self.deferred_conflicts
                        .insert(target.to_path_buf(), remote_etag.clone());
                    self.fails_with(target, session, hint.into(), cx);
                    return;
                }
                self.deferred_conflicts.remove(target);

                let mut picks = crate::keepass::merge::Resolutions::default();
                for conflict in &report.conflicts {
                    picks.entries.insert(conflict.id.clone(), Side::Local);
                }
                for conflict in &report.group_conflicts {
                    picks.groups.insert(conflict.id.clone(), Side::Local);
                }
                if report.metadata_conflict.is_some() {
                    picks.metadata = Some(Side::Local);
                }
                let conflict = SyncStatus::Conflict(Box::new(ConflictState {
                    local_db,
                    remote_db,
                    remote_etag,
                    report: Arc::new(report),
                    picks,
                    base_generation,
                    session,
                }));
                // Route like every other async result even though the guard
                // above already established the active vault: the overlay
                // seizes the window, so it may only open when routing
                // confirms this session still owns the screen.
                if self.route_sync_status_for_session(target, session, conflict) {
                    self.overlay = Overlay::Conflict;
                }
                cx.notify();
            }
            Err(error) if let Some(about) = SyncQuestion::raised_by(&error, &local_db) => {
                if about == SyncQuestion::OtherPassword {
                    self.note_copy_opened(target, session.vault, false);
                }
                let question = SyncStatus::Question {
                    about,
                    revision: remote_etag,
                };
                self.apply_sync_status_for_session(target, session, question, cx);
            }
            Err(error) => {
                // The question above is asked for a key that does not fit and
                // for nothing else. A file that is damaged or has too much in
                // it is just that: blaming the master password would send
                // people looking for a password that does not exist.
                let error = crate::keepass::repository::open_error_text(&error);
                let message = format!("Cannot read the remote vault: {error}");
                self.fails_with(target, session, message, cx);
            }
        }
    }

    /// Mutate one user pick. Called by the Conflict overlay when the user
    /// clicks "Keep this" on either side. Idempotent.
    pub fn set_conflict_pick(
        &mut self,
        kind: ConflictKind,
        id: &str,
        side: Side,
        cx: &mut Context<Self>,
    ) {
        let picks = if let Some(conflict) = self.file_conflict_mut() {
            &mut conflict.picks
        } else if let SyncStatus::Conflict(state) = &mut self.sync_status {
            &mut state.picks
        } else {
            return;
        };
        match kind {
            ConflictKind::Entry => {
                picks.entries.insert(id.to_string(), side);
            }
            ConflictKind::Group => {
                picks.groups.insert(id.to_string(), side);
            }
            // One per merge, so the id is ignored.
            ConflictKind::Metadata => picks.metadata = Some(side),
        }
        cx.notify();
    }

    /// Set every pick to the same side. Called by the Conflict overlay's
    /// "All local" / "All remote" bulk buttons. Idempotent.
    pub fn set_all_conflict_picks(&mut self, side: Side, cx: &mut Context<Self>) {
        if let Some(conflict) = self.file_conflict_mut() {
            conflict.picks = all_picks(&conflict.report, side);
        } else if let SyncStatus::Conflict(state) = &mut self.sync_status {
            state.picks = all_picks(&state.report, side);
        } else {
            return;
        }
        cx.notify();
    }

    /// Finalise the conflict: build the merged DB from picks, save it
    /// locally, force-upload to SharePoint, dismiss the overlay.
    ///
    /// The vault has the answer before it is written, as with
    /// [`Self::apply_file_conflict`]: an edit in the meantime comes on top of
    /// it, and the sync after that edit finds nothing left to ask.
    ///
    /// Concurrency note: we send `If-Match: conflict.remote_etag` so a
    /// third device that wrote during the user's resolution surfaces as a
    /// fresh 412 → re-decrypt → re-diff → re-prompt. That's safer than
    /// blind force-overwrite, at the cost of one extra round trip in the
    /// rare race case.
    pub fn apply_conflict_resolution(&mut self, cx: &mut Context<Self>) {
        let target = match &self.vault {
            VaultStatus::Open { path, .. } => path.clone(),
            _ => return,
        };
        let (merge_result, remote_etag, mut base_generation, mut history_entries, session) =
            match &self.sync_status {
                SyncStatus::Conflict(state) => (
                    crate::keepass::merge::apply_picks(
                        &state.local_db,
                        &state.remote_db,
                        &state.picks,
                        &state.report,
                    ),
                    state.remote_etag.clone(),
                    state.base_generation,
                    sync_history::entries_from_report(
                        &state.report,
                        &state.picks,
                        chrono::Local::now(),
                    ),
                    state.session,
                ),
                _ => return,
            };
        if !self.sync_session_is_current(&target, session) || !self.has_sync_binding_for(&target) {
            return;
        }
        let merged = match merge_result {
            Ok(merged) => merged,
            Err(error) => {
                self.route_sync_status_for_session(
                    &target,
                    session,
                    SyncStatus::Failed(merge_blocked(&error)),
                );
                self.overlay = Overlay::None;
                cx.notify();
                return;
            }
        };

        // An answer counts only for the vault it was given for. If that has
        // changed since, `commit_merged_for` saves it and asks again.
        if let SyncStatus::Conflict(state) = &self.sync_status
            && let Some(document) = self.document_for_session(&target, session.vault)
            && document.generation() == base_generation
        {
            // New icons show as none for as long as the save takes, which
            // decodes them in the background and puts them in place.
            let icons = document.known_icons();
            let answers = state.picks.answers(&state.report);
            let known = self.known_about_the_cloud(&target, session.vault);
            let theirs = &state.remote_db;
            let answered = document.answered(merged.clone(), theirs, &answers, &known, icons);
            self.replace_database_for_session(&target, session.vault, answered, cx);
            if let Some(answered) = self.document_generation_for_session(&target, session.vault) {
                base_generation = answered;
            }
            let entries = std::mem::take(&mut history_entries);
            self.append_sync_history_for(&target, entries);
        }

        // User-driven resolution - the "Synced · N merged" badge is reserved
        // for git-style silent merges where the user got no overlay at all.
        // Manual resolution always reports auto_merged = 0. It also always
        // uploads: the user just chose sides, so the merged result is a
        // deliberate new state that must reach the server.
        self.commit_merged_for(
            &target,
            session,
            merged,
            remote_etag,
            0,
            true,
            history_entries,
            base_generation,
            true,
            cx,
        );
    }

    /// Save a merged Database locally, reload the in-memory document from
    /// the freshly-encrypted bytes, and force-upload to SharePoint with the
    /// supplied `If-Match` ETag. Used by both:
    ///
    /// - **Manual conflict resolution** (`apply_conflict_resolution`) where
    ///   the user picked sides in the overlay, and
    /// - **Silent auto-merge** (in `handle_remote_conflict` when the diff
    ///   is conflict-free) where there was nothing for the user to decide.
    ///
    /// `auto_merged` is the count surfaced in the "Synced · N merged" badge -
    /// non-zero only on the silent-merge path.
    ///
    /// `history_entries` are the pre-computed activity-log rows for this
    /// merge. They're appended to the target vault's history only after
    /// the local save + reload succeeds (phase 1) - so a save failure
    /// can't leave phantom rows referencing changes that never
    /// actually committed. A merge the user settled has none left here: the
    /// vault took it, and its rows, when they did.
    ///
    /// `base_generation` is the document's mutation generation at the time
    /// `merged` was computed. The UI stays fully interactive while the
    /// ~500 ms merge save runs, so the user can edit the live document in
    /// that window; installing the merged copy would silently discard
    /// those edits, and uploading it would publish a remote state that
    /// lacks them. Whenever the live generation no longer matches, the
    /// commit aborts and instead schedules a save + sync of the *latest*
    /// state - the resulting 412 re-runs the whole download → diff →
    /// merge cycle against that state, so neither side's changes are lost.
    ///
    /// `interactive` is whether a question that comes up while the merge goes
    /// out may open, as in [`Self::handle_remote_conflict_for`]. After a merge
    /// in the background it waits.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_merged_for(
        &mut self,
        target: &Path,
        session: SyncSession,
        merged: keepass::Database,
        remote_etag: String,
        auto_merged: usize,
        needs_upload: bool,
        history_entries: Vec<SyncHistoryEntry>,
        base_generation: u64,
        interactive: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_session_is_current(target, session) {
            return;
        }
        if !self.has_sync_binding_for(target) {
            return;
        }

        let local_path = target.to_path_buf();

        // Abort before the expensive save when the merge base is already
        // stale (the user edited while the Conflict overlay was open) or
        // an ordinary save is mid-flight for this path (its bytes will
        // land on disk at an arbitrary point relative to ours). Either
        // way: write + push the latest state instead and let the 412
        // cycle recompute the merge against it.
        if self.document_generation_for_session(target, session.vault) != Some(base_generation)
            || self.saves_in_flight.contains_key(&local_path)
        {
            self.apply_sync_status_for_session(target, session, SyncStatus::Syncing, cx);
            self.request_save_for_session(local_path, session.vault, true, cx);
            return;
        }
        let merge = MergeSave {
            target: local_path.clone(),
            vault: session.vault,
            with_the_cloud: true,
            base_generation,
            sync_after: true,
            // Nothing else brings the other side back before the next sync.
            // One that was settled by hand is in the vault already, and gets
            // its icons here.
            keep_if_unsaved: true,
        };
        let merged_for_document = merged.clone();
        let Some(document) = self.document_for_session(target, session.vault) else {
            return;
        };
        let payload = document.save_payload_for_database(merged);
        let known_icons = document.known_icons();

        self.both_are_put_together(target);

        // Hold the per-path save slot for the whole of phase 1 so ordinary
        // saves queue behind the merge write instead of racing it on disk.
        self.mark_vault_session_unpersisted(session.vault);
        let queued_save = QueuedSave::new(session.vault);
        let abort = queued_save.abort.clone();
        self.saves_in_flight.insert(local_path.clone(), queued_save);
        self.apply_save_status_for_session(target, session.vault, SaveStatus::Saving, cx);
        // The merge is something new, also after a warning before quitting.
        forget_the_warning_before_quitting();

        let if_match = remote_etag;

        self.apply_sync_status_for_session(target, session, SyncStatus::Syncing, cx);

        // Phase 1: local merge save. Splitting this off from the network
        // step lets us commit the merge into the in-memory document
        // *before* we go anywhere near the network. Without that, an
        // upload failure (or a token-refresh failure) parked the user back
        // on the pre-merge in-memory state while the already-merged bytes
        // sat on disk - the next ordinary save would clobber the merge
        // with stale data.
        let save_path = local_path.clone();
        let local_save_task = cx.background_spawn(async move {
            save_merge(
                payload,
                &save_path,
                merged_for_document,
                known_icons,
                &abort,
            )
        });

        let callback_path = local_path;

        cx.spawn(async move |this, cx| {
            let (result, merged) = local_save_task.await;
            let published = this
                .update(cx, |state, cx| {
                    // Release the per-path save slot taken above; pick up
                    // any ordinary-save request that queued behind the
                    // merge write meanwhile.
                    let queued = state.saves_in_flight.remove(&callback_path)?;
                    if queued.owner != session.vault {
                        state.saves_in_flight.insert(callback_path.clone(), queued);
                        return None;
                    }
                    let ended = state.finish_merge_save(merge, merged, result, cx);
                    let (installed, receipt) = match ended {
                        MergeSaved::NotSaved { message, installed } => {
                            if installed {
                                state.append_sync_history_for(&callback_path, history_entries);
                            }
                            state.apply_sync_status_for_session(
                                &callback_path,
                                session,
                                SyncStatus::Failed(message),
                                cx,
                            );
                            if let Some(pending_session) = queued.pending_session {
                                state.request_save_for_session(
                                    callback_path.clone(),
                                    pending_session,
                                    true,
                                    cx,
                                );
                            }
                            state.go_on_with_the_new_key(&callback_path, true, cx);
                            return None;
                        }
                        // The user edited this vault while the merged bytes
                        // were being encrypted + written (the UI stays
                        // interactive during the ~500 ms background save), or
                        // locked it outright. Installing the merged document
                        // would silently discard those edits - and phase 2
                        // would publish a remote state that lacks them. Abort:
                        // the save scheduled here writes the *latest* in-memory
                        // state back over the merged file on disk, and its
                        // chained sync re-runs the 412 → diff → merge cycle
                        // against that state, so neither side loses changes.
                        MergeSaved::Overtaken => {
                            state.request_save_for_session(
                                callback_path.clone(),
                                session.vault,
                                true,
                                cx,
                            );
                            if let Some(pending_session) = queued.pending_session
                                && pending_session != session.vault
                            {
                                state.request_save_for_session(
                                    callback_path.clone(),
                                    pending_session,
                                    true,
                                    cx,
                                );
                            }
                            return None;
                        }
                        MergeSaved::Unconfirmed { message, installed } => {
                            if installed {
                                state.append_sync_history_for(&callback_path, history_entries);
                            }
                            state.apply_sync_status_for_session(
                                &callback_path,
                                session,
                                SyncStatus::Failed(message),
                                cx,
                            );
                            (installed, None)
                        }
                        MergeSaved::InTheFile { receipt, installed } => {
                            if installed {
                                // Not only once the cloud has it, which can
                                // take until FerrisPass runs again.
                                state.note_what_is_open(&callback_path, session);
                                state.append_sync_history_for(&callback_path, history_entries);
                            }
                            (installed, Some(receipt))
                        }
                    };

                    let durable = receipt.is_some();
                    if installed
                        && durable
                        && queued.pending_session != Some(session.vault)
                        && state.new_key_for(session.vault).is_none()
                    {
                        state.mark_vault_session_persisted(session.vault);
                    }
                    if let Some(pending_session) = queued.pending_session {
                        state.request_save_for_session(
                            callback_path.clone(),
                            pending_session,
                            true,
                            cx,
                        );
                    }
                    if state.go_on_with_the_new_key(&callback_path, true, cx) {
                        return None;
                    }

                    if durable && state.finish_deferred_lock_if_ready() {
                        cx.notify();
                        return None;
                    }

                    receipt
                        .filter(|_| installed)
                        .map(|receipt| receipt.published())
                })
                .ok()
                .flatten();

            let Some(PublishedBytes {
                bytes: published_bytes,
                key,
            }) = published
            else {
                return;
            };

            // Pure fast-forward: the merge only pulled remote-side changes,
            // so the merged DB already matches the server. Skip the upload
            // entirely (no redundant remote version) and just adopt the
            // remote ETag we merged against as our new baseline. Keep-alive
            // isn't lost: the pull that produced these bytes already
            // refreshed the token.
            if !needs_upload {
                let _ = this.update(cx, |state, cx| {
                    if !state.sync_session_is_current(&callback_path, session) {
                        return;
                    }
                    if let Some(config) = state.adopt_fast_forward_baseline(
                        &callback_path,
                        session,
                        if_match.clone(),
                        &published_bytes,
                        key,
                    ) {
                        // Best effort: a failed write means the next start
                        // re-detects the difference and uploads once.
                        let _ = crate::sync::config::save(&config);
                    }
                    state.is_synced(&callback_path, session, auto_merged, cx);
                });
                return;
            }

            // Asked before the write, not after it. The merge itself had to
            // land: those bytes are already on disk, and refusing to install
            // them in memory would leave the two disagreeing. Sending them is
            // a different matter, and the relationship they belong to may
            // have ended while the save was running.
            //
            // Settings and token as they are now: somebody can have signed in
            // again while the merged vault was being written.
            //
            // One push per vault at a time, this one as well. An edit that is
            // saved meanwhile would go out beside it, compare itself with the
            // cloud from before the merge, and be forgotten when this one
            // came back and called the vault synced.
            let inputs = this.update(cx, |state, cx| {
                if !state.sync_session_is_current(&callback_path, session) {
                    return None;
                }
                if state.may_only_read(&callback_path, session) {
                    let there = if_match.clone();
                    state.has_all_that_is_there(&callback_path, session, there, None, cx);
                    return None;
                }
                if state.syncs_in_flight.contains_key(&callback_path) {
                    let merged = PublishedBytes {
                        bytes: published_bytes,
                        key,
                    };
                    let merged = Some(merged);
                    state.sync_now_for_path_inner(&callback_path, session, interactive, merged, cx);
                    return None;
                }
                let inputs = state.snapshot_sync_inputs(&callback_path)?;
                state.looks_at_the_copy(&callback_path, session.vault);
                state
                    .syncs_in_flight
                    .insert(callback_path.clone(), QueuedSync::new(session));
                Some((inputs, state.sign_ins, published_bytes))
            });
            let Ok(Some(((mut task_config, token), sign_ins, published_bytes))) = inputs else {
                return;
            };

            // Phase 2: token refresh + upload. If anything in here fails,
            // the in-memory state is already aligned with disk (from phase
            // 1), so the user can dismiss the Failed status and keep
            // working without losing the merge.
            task_config.last_etag = if_match;
            let network_task = cx.background_spawn(async move {
                let token = crate::sync::service::ensure_provider_ready(&task_config, token)?;
                let outcome = crate::sync::service::upload_after_save(
                    &task_config,
                    &token,
                    &published_bytes,
                )?;
                let uploaded = crate::sync::config::local_revision(&published_bytes);
                Ok::<_, crate::sync::service::ServiceError>((outcome, token, uploaded))
            });

            let result = network_task.await;
            let _ = this.update(cx, |state, cx| {
                let Some(pending) = state.push_came_back(&callback_path, session, cx) else {
                    return;
                };
                let interactive = asks(interactive, pending.as_ref(), session);
                match result {
                    Ok((outcome, fresh_token, uploaded_revision)) => {
                        state.with_sync_binding_mut_for_session(&callback_path, session, |b| {
                            b.access_token = fresh_token
                        });
                        use crate::sync::service::UploadAfterSave;
                        match outcome {
                            UploadAfterSave::Synced { new_etag, .. } => {
                                if let Some(config) = state.record_upload_baseline(
                                    &callback_path,
                                    session,
                                    new_etag,
                                    uploaded_revision,
                                    key,
                                ) {
                                    let _ = crate::sync::config::save(&config);
                                }
                                state.is_synced(&callback_path, session, auto_merged, cx);
                                if let Some(pending) = pending {
                                    state.start_queued_sync(&callback_path, pending, cx);
                                }
                            }
                            UploadAfterSave::Conflict {
                                remote_bytes,
                                remote_etag,
                            } => {
                                // Third device wrote during resolution. Re-trigger
                                // the conflict flow against the freshly merged
                                // local + the new remote - for the same vault.
                                state.apply_sync_status_for_session(
                                    &callback_path,
                                    session,
                                    SyncStatus::Syncing,
                                    cx,
                                );
                                state.handle_remote_conflict_for(
                                    &callback_path,
                                    session,
                                    remote_bytes,
                                    remote_etag,
                                    interactive,
                                    cx,
                                );
                            }
                        }
                    }
                    Err(e) if state.was_refused_before(&e, sign_ins) => {
                        state.sync_now_for_path_inner(
                            &callback_path,
                            session,
                            interactive,
                            None,
                            cx,
                        );
                    }
                    Err(ServiceError::MayNotChange(why)) => {
                        state.is_refused(&callback_path, session, why, interactive, cx);
                    }
                    Err(e) => {
                        // A refresh token that died mid-merge must surface as
                        // Reconnect (with the Azure reason), same as the plain
                        // sync paths - otherwise the user loses the one-click
                        // reconnect affordance and just sees a generic failure.
                        let status = state.note_sync_failure(&callback_path, e);
                        state.apply_sync_status_for_session(&callback_path, session, status, cx);
                    }
                }
            });
        })
        .detach();
    }
}
