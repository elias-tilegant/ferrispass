//! Restoring a vault's sync binding after it is opened, the backoff after
//! a throttled push, upload baselines, and pushes that wait for the
//! restore.

use super::*;

/// An open vault whose sign-in could not be used, for a reason that passes by
/// itself. Two of them are equal while nothing was tried in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnrestoredSync {
    path: PathBuf,
    session: SyncSession,
    /// So many tries in a row have failed since somebody asked for one.
    pub(crate) tries: u32,
}

/// Who wants the sync of a vault back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restore {
    /// An unlock, a save or somebody. The vault says that it connects.
    Asked,
    /// `services::restore_retry`. The vault goes on saying why it does not sync.
    ByItself,
}

impl AppState {
    /// Try to rebuild a `SyncBinding` for the unlocked vault at `path` from
    /// the on-disk sync config + the keychain refresh token. Runs in the
    /// background and is a no-op for local-only vaults. On
    /// `InvalidGrant` (refresh token revoked), surfaces
    /// `SyncStatus::Reconnect` so the user is asked to sign in again - we
    /// don't auto-disconnect, since that would silently delete their config.
    pub(super) fn try_restore_sync_binding(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.restore_sync_binding(path, Restore::Asked, cx);
    }

    fn restore_sync_binding(&mut self, path: PathBuf, who: Restore, cx: &mut Context<Self>) {
        let Some(session) = self.sync_session_for(&path) else {
            return;
        };
        // Defensive: if Connect just established a binding (during the
        // pick_kdbx_file → request_password → unlock flow), don't trash it.
        if self.has_sync_binding_for(&path) {
            return;
        }
        // It can have been locked while its first copy was being made, or while
        // it was being disconnected. What is on disk by now says nothing before
        // that is over.
        if self.settings_are_in_doubt(&path) {
            if self.is_being_copied(&path) {
                self.apply_sync_status_for_session(&path, session, SyncStatus::Connecting, cx);
            }
            return;
        }
        // Bail on the common case, a local-only vault, without waiting for
        // anything.
        if known_to_have_no_sync_config(crate::sync::config::config_path_for(&path)) {
            // No push can happen, so none is held. And what a try finds that is
            // still under way says nothing any more.
            self.pushes_awaiting_restore.remove(&path);
            self.restores_under_way.remove(&path);
            // What failed was a first connection, or the config has gone
            // since, also while it was being read.
            let has_failed = self.sync_activity_for(&path) == Some(SyncActivity::Failed);
            let was_read = matches!(self.sync_status_for(&path), Some(SyncStatus::Restoring));
            if has_failed || was_read {
                self.apply_sync_status_for_session(&path, session, SyncStatus::Disconnected, cx);
            }
            return;
        }

        if who == Restore::Asked {
            self.apply_sync_status_for_session(&path, session, SyncStatus::Restoring, cx);
        }

        self.restores += 1;
        let number = self.restores;
        self.restores_under_way.insert(path.clone(), number);
        let read_path = path.clone();
        let sign_ins = self.sign_ins;
        let task = cx.background_spawn(async move {
            // Waiting out a busy lock belongs here and not on the UI thread:
            // the wait is a second of sleeping, and the caller is a vault
            // that has just been unlocked.
            //
            // An unreadable config is not a local-only vault. Swallowing the
            // error turned one into the other for the rest of the session,
            // silently, and the restore path has a Failed state with a Retry
            // for exactly this.
            let config = crate::sync::lock::retrying(
                || crate::sync::config::load(&read_path),
                crate::sync::config::ConfigError::is_busy,
            )?;
            let Some(mut config) = config else {
                return Ok(None);
            };
            let token = crate::sync::service::restore_provider_in_app(&mut config)?;
            Ok::<_, crate::sync::service::ServiceError>(Some((config, token)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                let is_latest = state.restores_under_way.get(&path) == Some(&number);
                if is_latest {
                    state.restores_under_way.remove(&path);
                }
                // Another FerrisPass, or somebody by hand, can have deleted the
                // settings meanwhile. They are to stay deleted.
                let is_gone =
                    known_to_have_no_sync_config(crate::sync::config::config_path_for(&path));
                match result {
                    // Another try was faster.
                    _ if state.has_sync_binding_for(&path) => {}
                    // Somebody has signed in again meanwhile. The settings that
                    // were read can be the ones from before.
                    _ if sign_ins != state.sign_ins
                        && state.sync_session_is_current(&path, session) =>
                    {
                        if is_latest {
                            state.try_restore_sync_binding(path, cx);
                        }
                    }
                    Ok(Some(restored)) if !is_gone => {
                        state.finish_sync_binding_restore(&path, session, Ok(restored), cx);
                    }
                    // One that began later is still under way and says how it
                    // ends.
                    _ if !is_latest => {}
                    Err(error) if !is_gone => {
                        state.finish_sync_binding_restore(&path, session, Err(error), cx);
                    }
                    // The config was there when we looked and is gone by now:
                    // nothing to restore, and nothing to report either.
                    _ => {
                        state.apply_sync_status_for_session(
                            &path,
                            session,
                            SyncStatus::Disconnected,
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    /// Completion half of `try_restore_sync_binding`. Splits into a context-
    /// free core plus the two effects that need one, so a test can run the
    /// real callback body with the vault parked.
    fn finish_sync_binding_restore(
        &mut self,
        path: &Path,
        session: SyncSession,
        result: Result<(SyncConfig, AccessToken), crate::sync::service::ServiceError>,
        cx: &mut Context<Self>,
    ) {
        let restored = result.as_ref().ok().map(|(config, _)| config.clone());
        let outcome = self.apply_sync_binding_restore(path, session, result);
        if let Some(config) = restored.filter(|_| outcome.bound) {
            // iCloud Drive may have said where the copy is by now. Written
            // here and not where the answer came in: somebody may have ended
            // the sync since then, and its settings are to stay deleted.
            let _ = crate::sync::config::save(&config);
            // A folder can have been opened, and saved, before it was there.
            self.note_moved_folders(path, session.vault);
        }
        // Also for a parked vault, with which the window has nothing new to
        // show: the menu bar says whether it can be synced and what is wrong.
        cx.notify();
        if outcome.bound {
            // One that began later has nothing to say any more.
            self.restores_under_way.remove(path);
            self.replay_push_awaiting_restore(path, cx);
            // What the others have saved while the vault was locked. The interval
            // begins with a pause, and most of the time the vault is locked again
            // before that is over. A push from above counts as this look.
            if SettingsStore::looks_by_itself(cx) {
                self.auto_sync_for_path(path, cx);
            }
        }
    }

    /// The decisions `finish_sync_binding_restore` makes, without a gpui
    /// context.
    ///
    /// Everything routes by session: the keychain refresh can take seconds,
    /// and the user may have parked this vault and unlocked another one
    /// meanwhile. Writing into the *active* slot here would hand this vault's
    /// SharePoint binding to a different vault, whose next save would then
    /// upload its bytes over this vault's remote copy.
    pub(super) fn apply_sync_binding_restore(
        &mut self,
        path: &Path,
        session: SyncSession,
        result: Result<(SyncConfig, AccessToken), crate::sync::service::ServiceError>,
    ) -> RestoreOutcome {
        match result {
            Ok((config, access_token)) => {
                let binding = SyncBinding {
                    config,
                    access_token,
                };
                if !self.rebind_sync_for_session(path, session, binding) {
                    // The vault was locked while the refresh ran. Keychain +
                    // on-disk config are untouched, so the next open restores
                    // cleanly; drop the result.
                    return RestoreOutcome::default();
                }
                // Idle, not Synced: restoring refreshes the token and
                // re-reads the local binding. It never contacts the server,
                // so claiming a fresh sync timestamp here hid pending local
                // edits behind a green pill. And if that server wants to be
                // left alone for a while, this does not end it.
                let backoff = self.sync_backoff.get(path).copied();
                let repaint = self.route_sync_status_for_session(path, session, SyncStatus::Idle);
                if let Some(backoff) = backoff {
                    self.sync_backoff.insert(path.to_path_buf(), backoff);
                }
                RestoreOutcome {
                    bound: true,
                    repaint,
                }
            }
            Err(ServiceError::Auth(AuthError::InvalidGrant(_))) => RestoreOutcome {
                bound: false,
                repaint: self.route_sync_status_for_session(path, session, SyncStatus::Reconnect),
            },
            Err(error) => {
                // Without a network it goes on by itself, see
                // `services::restore_retry`. Anything else, such as a keychain
                // that says no, waits for the next save or "Sync now": it could
                // ask somebody again and again.
                let mut failed = NotSynced::from(&error);
                failed.restores =
                    (error.passes_by_itself()).then(|| self.failed_restores(path).unwrap_or(0) + 1);
                RestoreOutcome {
                    bound: false,
                    repaint: self.route_sync_status_for_session(
                        path,
                        session,
                        SyncStatus::Failed(failed),
                    ),
                }
            }
        }
    }

    fn failed_restores(&self, target: &Path) -> Option<u32> {
        match self.sync_status_for(target)? {
            SyncStatus::Failed(failed) => failed.restores,
            _ => None,
        }
    }

    /// Every open vault whose sync waits for one more try, also one behind
    /// another vault. Not while a try is under way.
    pub(crate) fn unrestored_syncs(&self) -> Vec<UnrestoredSync> {
        let in_front = match &self.vault {
            VaultStatus::Open { path, .. } => Some(path),
            _ => None,
        };
        (in_front.into_iter().chain(self.parked.keys()))
            .filter_map(|path| {
                if self.restores_under_way.contains_key(path) {
                    return None;
                }
                Some(UnrestoredSync {
                    path: path.clone(),
                    session: self.sync_session_for(path)?,
                    tries: self.failed_restores(path)?,
                })
            })
            .collect()
    }

    /// One more try for `vault`, unless something happened to it since it was
    /// looked at.
    pub(crate) fn restore_sync_again(&mut self, vault: &UnrestoredSync, cx: &mut Context<Self>) {
        if self.unrestored_syncs().contains(vault) {
            self.restore_sync_binding(vault.path.clone(), Restore::ByItself, cx);
        }
    }

    /// Somebody has signed in again for the vault of `signed_in`, which are the
    /// settings it has now, and the sign-in is in the keychain. If the vault is
    /// open and waits for this it syncs at once, and so does every other one of
    /// the same account. A locked one finds it when it is unlocked.
    ///
    /// Somebody can have disconnected the vault since then, or connected it with
    /// another file or account.
    pub(crate) fn signed_in_again(
        &mut self,
        signed_in: SyncConfig,
        access_token: AccessToken,
        cx: &mut Context<Self>,
    ) {
        use crate::sync::config;
        self.sign_ins += 1;
        let vault = signed_in.local_path.clone();
        let mut is_of_another = false;
        // Whatever it does at this moment: the next upload writes the settings
        // that are in memory, and the sign-in under the address can be gone.
        self.with_sync_binding_mut_for(&vault, |binding| {
            let known = &mut binding.config;
            let mut expected = signed_in.clone();
            if known.account_id.is_some() && signed_in.account_id.is_some() {
                // The ids say whose it is, and the account can have got another
                // address.
                expected.account_email.clone_from(&known.account_email);
            }
            is_of_another = !config::same_relationship(known, &expected);
            if !is_of_another {
                // What a sync has noted since then stays.
                known.account_id.clone_from(&signed_in.account_id);
                known.account_email.clone_from(&signed_in.account_email);
                known.tenant.clone_from(&signed_in.tenant);
                known.authenticated_at = signed_in.authenticated_at;
                binding.access_token = access_token;
            }
        });
        let waits = self.waits_for_a_sign_in(&vault);
        if let Some(session) = waits.filter(|_| !is_of_another) {
            self.sync_now_for_path_inner(&vault, session, None, cx);
        }
        let others = cx.background_spawn(async move { config::others_of_the_account(&signed_in) });
        cx.spawn(async move |this, cx| {
            let others = others.await;
            let _ = this.update(cx, |state, cx| {
                for vault in others {
                    // Its settings name the account, so it finds the sign-in
                    // where they lead.
                    if let Some(session) = state.waits_for_a_sign_in(&vault) {
                        state.sync_now_for_path_inner(&vault, session, None, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Also if its last sync has failed: that says nothing about the sign-in. Not
    /// one that somebody connects or disconnects at this moment.
    fn waits_for_a_sign_in(&self, vault: &Path) -> Option<SyncSession> {
        let is_waiting = match self.sync_status_for(vault)? {
            SyncStatus::Reconnect => true,
            // Not one that waits for the provider.
            SyncStatus::Failed(_) => !self.sync_is_backing_off(vault),
            _ => false,
        };
        self.sync_session_for(vault).filter(|_| is_waiting)
    }

    /// Whether `error` is about a sign-in that has another one in its place by
    /// now. `sign_ins` is what the number was when the work began that it comes
    /// from. That begins once more then, and nobody has to sign in.
    pub(super) fn was_refused_before(&self, error: &ServiceError, sign_ins: u64) -> bool {
        matches!(error, ServiceError::Auth(AuthError::InvalidGrant(_))) && sign_ins != self.sign_ins
    }

    /// Classify a sync failure and record a throttle if that is what it was.
    /// Both the plain push and the merge-commit path funnel through here, so
    /// the backoff cannot be armed on one and missed on the other.
    pub(super) fn note_sync_failure(&mut self, target: &Path, error: ServiceError) -> SyncStatus {
        if let Some(retry_after) = error.throttle_retry_after() {
            self.record_sync_throttle(target, retry_after);
        }
        match error {
            ServiceError::Auth(AuthError::InvalidGrant(_)) => SyncStatus::Reconnect,
            error => SyncStatus::Failed((&error).into()),
        }
    }

    /// Note that the provider throttled this vault and compute when it may be
    /// pushed again. Doubles on repeat throttles so a persistent limit is not
    /// met with a fixed-rate retry.
    pub(super) fn record_sync_throttle(&mut self, target: &Path, retry_after: Option<Duration>) {
        let attempts = self
            .sync_backoff
            .get(target)
            .map_or(0, |backoff| backoff.attempts)
            .saturating_add(1);
        let wait = retry_after.unwrap_or_else(|| {
            let doubled =
                SYNC_BACKOFF_MIN.saturating_mul(1u32 << attempts.min(4).saturating_sub(1));
            doubled.min(SYNC_BACKOFF_MAX)
        });
        self.sync_backoff.insert(
            target.to_path_buf(),
            SyncBackoff {
                until: SystemTime::now() + wait,
                attempts,
            },
        );
    }

    /// True while a throttled vault is still inside its backoff window.
    /// Uses wall-clock time on purpose: the provider's limit is wall-clock,
    /// and a sleeping laptop should come back past it, not owing the wait.
    pub(super) fn sync_is_backing_off(&self, target: &Path) -> bool {
        self.sync_backoff
            .get(target)
            .is_some_and(|backoff| SystemTime::now() < backoff.until)
    }

    pub(super) fn clear_sync_backoff(&mut self, target: &Path) {
        self.sync_backoff.remove(target);
    }

    /// True when this vault's file differs from what was last uploaded.
    ///
    /// `last_etag` records what the server held; `uploaded_local_revision`
    /// records what we sent. Only the pair can tell "the remote has not
    /// changed because nobody else wrote" from "the remote has not changed
    /// because our own write never happened".
    ///
    /// Unknown answers `true`. A configuration written before this field
    /// existed cannot say whether the file was ever sent, and answering "in
    /// sync" to a question nothing can answer is how an edit gets stranded
    /// while the pill says Synced. The cost is one upload per vault, once,
    /// after which the recorded revision answers properly.
    pub(super) fn local_is_ahead_of_the_cloud(target: &Path, config: &SyncConfig) -> bool {
        // Unreadable means the next push will fail and say so. Guessing
        // "ahead" here would upload nothing and report a failure twice.
        Self::file_is_ahead(target, config).unwrap_or(false)
    }

    /// The same, and `None` if the file cannot be read.
    pub(super) fn file_is_ahead(target: &Path, config: &SyncConfig) -> Option<bool> {
        let uploaded = config.uploaded_local_revision.as_deref();
        // An empty name says that what is here was not sent.
        let Some(uploaded) = uploaded.filter(|name| !name.is_empty()) else {
            return Some(true);
        };
        // The file on disk, not the in-memory document: re-encrypting to
        // compare would cost an Argon2 pass per tick, and the saved file is
        // what an upload would send. Unsaved edits are not this function's
        // problem, their save chains a sync of its own.
        let bytes = std::fs::read(target).ok()?;
        Some(crate::sync::config::local_revision(&bytes) != uploaded)
    }

    /// True when a finished save has somewhere to go.
    ///
    /// Not "has a live binding": a vault whose restore has not landed yet is
    /// still a synced vault, and gating on the binding meant such a save never
    /// reached `sync_now_for_path_inner` and so was never even queued. It was
    /// written locally and nothing ever sent it.
    ///
    /// A vault with no configuration at all, and one whose sign-in expired,
    /// are both excluded: there is nothing to push to, and holding the vault
    /// bytes for a push that cannot happen only keeps ciphertext alive.
    pub(super) fn save_should_reach_the_cloud(&self, target: &Path) -> bool {
        match self.sync_activity_for(target) {
            // It would meet the same question again.
            Some(SyncActivity::Waiting) => false,
            Some(SyncActivity::Busy | SyncActivity::Failed) => true,
            _ => self.has_sync_binding_for(target),
        }
    }

    /// Adopt the merged file as this vault's new baseline after a pure
    /// fast-forward. Returns the configuration the caller should persist, or
    /// `None` when the vault was locked meanwhile.
    ///
    /// The file just changed without an upload, and every save re-encrypts
    /// with a fresh seed, so its digest will never match the last one we sent
    /// again. Recording the merged file is what says "local holds nothing the
    /// cloud lacks"; without it the next tick reads the difference as an
    /// unsent edit and uploads after every single pull.
    ///
    /// `key` is that of the merged file, and the cloud copy has it as well.
    ///
    /// The disk write is the caller's, so a test can drive the decision
    /// without writing into the user's configuration directory.
    pub(super) fn adopt_fast_forward_baseline(
        &mut self,
        target: &Path,
        session: SyncSession,
        remote_etag: String,
        merged_bytes: &[u8],
        key: KeyNumber,
    ) -> Option<SyncConfig> {
        let revision = crate::sync::config::local_revision(merged_bytes);
        let document = self.document_for_session(target, session.vault);
        let at = document.and_then(|it| it.time_of_copy(&remote_etag, &revision));
        let mut updated = None;
        self.with_sync_binding_mut_for_session(target, session, |binding| {
            binding.config.last_etag = remote_etag;
            binding.config.uploaded_local_revision = Some(revision);
            binding.config.last_exchange = LastExchange::at(at);
            updated = Some(binding.config.clone());
        });
        // Not after the relationship has ended: that was another copy.
        if updated.is_some() {
            self.the_cloud_has(target, session.vault, key);
        }
        updated
    }

    /// Record what the server now holds and what we sent it.
    ///
    /// The second half is the point: without it the next session cannot tell
    /// "already uploaded" from "saved here and never sent", and a config
    /// written before the field existed reads as ahead, which costs one
    /// upload rather than stranding an edit.
    ///
    /// `key` is the one that opens what was sent.
    ///
    /// The disk write is the caller's, so a test can drive the decision
    /// without writing into the user's configuration directory. Both call
    /// sites sit inside spawn closures no test can reach.
    pub(super) fn record_upload_baseline(
        &mut self,
        target: &Path,
        session: SyncSession,
        new_etag: String,
        uploaded_revision: String,
        key: KeyNumber,
    ) -> Option<SyncConfig> {
        let document = self.document_for_session(target, session.vault);
        let at = document.and_then(|it| it.time_of_file(&uploaded_revision));
        let mut updated = None;
        self.with_sync_binding_mut_for_session(target, session, |binding| {
            binding.config.last_etag = new_etag;
            binding.config.uploaded_local_revision = Some(uploaded_revision);
            binding.config.last_exchange = LastExchange::at(at);
            updated = Some(binding.config.clone());
        });
        // Not after the relationship has ended: that was another copy.
        if updated.is_some() {
            self.the_cloud_has(target, session.vault, key);
        }
        updated
    }

    /// Hold a push until this vault's binding restore lands.
    pub(super) fn queue_push_awaiting_restore(
        &mut self,
        target: &Path,
        request: QueuedSyncRequest,
    ) {
        // Replacing this vault's own entry is the intended coalesce: the
        // newest request carries the newest full snapshot. Other vaults'
        // entries stay, which is the whole point of keying by path.
        self.pushes_awaiting_restore
            .insert(target.to_path_buf(), request);
    }

    /// Claim the push that a missing binding parked for `restored`. Only that
    /// vault's entry is consumed: another vault's queued push is not this
    /// restore's to drop, it waits for its own. A request whose session has
    /// since been locked is discarded rather than returned, so its ciphertext
    /// does not outlive the session that produced it.
    pub(super) fn take_push_awaiting_restore(
        &mut self,
        restored: &Path,
    ) -> Option<QueuedSyncRequest> {
        let request = self.pushes_awaiting_restore.remove(restored)?;
        self.sync_session_is_current(restored, request.session)
            .then_some(request)
    }

    /// Dispatch the push that a missing binding parked for `restored`, now
    /// that one exists.
    fn replay_push_awaiting_restore(&mut self, restored: &Path, cx: &mut Context<Self>) {
        let Some(request) = self.take_push_awaiting_restore(restored) else {
            return;
        };
        self.sync_now_for_path_inner(restored, request.session, request.bytes, cx);
    }

    /// Looks for the sync of the vault in front, as an unlock does.
    #[cfg(test)]
    pub(crate) fn retry_sync_restore(&mut self, cx: &mut Context<Self>) {
        let VaultStatus::Open { path, .. } = &self.vault else {
            return;
        };
        let path = path.clone();
        self.try_restore_sync_binding(path, cx);
    }
}
