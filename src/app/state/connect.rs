//! Sync actions: disconnecting, connecting to SharePoint or iCloud, the
//! file picker, publishing to iCloud, and reconnecting.

use gpui::Task;

use super::*;
use crate::sync::shared_vault::Stop;

/// How [`AppState::fetch_shared_vault`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// The vault is on this Mac, and its lock screen is there.
    Here,
    /// A lock came, or somebody went on to something else. No lock screen is
    /// there for it.
    Dropped,
    Failed(Stop),
}

impl AppState {
    /// Tear down the current sync binding: drop the in-memory token, mark
    /// status as Disconnected, then in the background remove the keychain
    /// entry + sync-config file. UI updates immediately; the reserved cleanup
    /// runs before any newer Connect publication.
    ///
    /// Refused while another vault is being connected, with a notice.
    pub fn disconnect_sync(&mut self, cx: &mut Context<Self>) -> Result<(), AnotherConnects> {
        let current_path = match &self.vault {
            VaultStatus::Open { path, .. } => Some(path.clone()),
            _ => None,
        };
        if let Some(path) = &current_path
            && self.connects_another(path)
        {
            self.leave_pending_notice(crate::tr!("vault_settings.another_connects"));
            cx.notify();
            return Err(AnotherConnects);
        }
        let deleted = match current_path {
            Some(path) => self.end_sync_of(&path, cx),
            None => {
                let config = self.sync.take().map(|binding| binding.config);
                let config = config.or_else(|| self.reconnect_target.take());
                self.end_sync_relationship(None);
                self.sync_history.clear();
                self.delete_sync_data(None, config, cx)
            }
        };
        self.say_what_stayed(
            deleted,
            |failure| format!("Disconnected, but some data could not be removed: {failure}"),
            cx,
        );
        Ok(())
    }

    /// The same for the vault at `target`, in front, behind another one or
    /// locked. Refused while another vault is being connected.
    pub fn disconnect_sync_for(
        &mut self,
        target: &Path,
        cx: &mut Context<Self>,
    ) -> Result<(), AnotherConnects> {
        if self.connects_another(target) {
            return Err(AnotherConnects);
        }
        let deleted = self.end_sync_of(target, cx);
        let vault = self.name_in_the_list(target);
        self.say_what_stayed(
            deleted,
            move |_| crate::tr!("vault_settings.disconnect.data_stays", vault = vault).into(),
            cx,
        );
        Ok(())
    }

    /// Whether a vault is being connected that is not the one at `target`, as
    /// far as anybody knows. Ending the sync of `target` ends every connection
    /// on its way, so whoever started this one finishes or cancels it first.
    pub(super) fn connects_another(&self, target: &Path) -> bool {
        let is_written = matches!(
            self.connect_flow,
            Some(ConnectFlow::Downloading | ConnectFlow::ICloudTransferring { .. })
        );
        if is_written || matches!(self.overlay, Overlay::Connect) {
            // Only a new sign-in knows from the start which vault it is for.
            let signs_in = self.reconnect_target.as_ref();
            return signs_in.is_none_or(|config| config.local_path != target);
        }
        self.connecting.as_ref().is_some_and(|(vault, operation)| {
            vault != target && self.connect_operations.is_current(*operation)
        })
    }

    /// Whether the vault at `target` is getting a new sign-in or its first copy
    /// in iCloud Drive right now.
    pub(super) fn is_being_connected(&self, target: &Path) -> bool {
        self.connecting.as_ref().is_some_and(|(vault, operation)| {
            vault == target && self.connect_operations.is_current(*operation)
        })
    }

    /// The connection `operation` is over, whatever came of it. Its vault may
    /// have been locked meanwhile, and then nothing else says so.
    pub(super) fn connection_ended(&mut self, operation: u64) {
        self.connecting.take_if(|(_, its)| *its == operation);
    }

    fn say_what_stayed(
        &mut self,
        deleted: gpui::Task<Option<String>>,
        notice: impl FnOnce(String) -> String + 'static,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        cx.spawn(async move |this, cx| {
            // The local binding is gone either way. A refresh token or config
            // file that would not go is worth saying out loud: it was
            // swallowed, and the user had no way to know their token was
            // still in the keychain.
            if let Some(failure) = deleted.await {
                let _ = this.update(cx, |state, cx| {
                    state.leave_pending_notice(notice(failure));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Ends the sync of the vault at `target` in memory at once and on disk in
    /// the background. A connection that is being written at this moment ends
    /// first, and what it wrote goes too. The answer is what could not be
    /// deleted, if anything.
    ///
    /// It ends every connection on its way, so [`Self::connects_another`] comes
    /// before it.
    pub(super) fn end_sync_of(
        &mut self,
        target: &Path,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Option<String>> {
        let bound = self.unbind(target);
        let bound = if self.is_active_vault(target) {
            self.connect_flow = None;
            let reconnecting = self.reconnect_target.take();
            bound.or(reconnecting)
        } else {
            if self.connect_flow.is_some() {
                self.unwind_connect_flow();
            }
            bound
        };
        // The screen of its own new sign-in has nothing to wait for any more.
        if matches!(self.overlay, Overlay::Connect) {
            self.overlay = Overlay::None;
        }
        self.delete_sync_data(Some(target.to_path_buf()), bound, cx)
    }

    /// The vault has no sync any more, as far as memory goes. Returns the
    /// config it had.
    pub(super) fn unbind(&mut self, target: &Path) -> Option<SyncConfig> {
        self.forget_sync_relationship(target);
        // The history is tied to the sync. Without it the events are about
        // something that no longer exists.
        let binding = if self.is_active_vault(target) {
            self.sync_status = SyncStatus::Disconnected;
            self.sync_history.clear();
            self.sync.take()
        } else {
            let parked = self.parked.get_mut(target)?;
            parked.sync_status = SyncStatus::Disconnected;
            parked.sync_history.clear();
            parked.sync.take()
        };
        binding.map(|binding| binding.config)
    }

    /// `bound` is the config of a live binding. Without one, it is read here.
    fn delete_sync_data(
        &mut self,
        target: Option<PathBuf>,
        bound: Option<SyncConfig>,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Option<String>> {
        use crate::sync::{config, lock, service};
        let cleanup = self.connect_operations.reserve_cleanup();
        let delete = move || -> Result<(), service::ServiceError> {
            let config = match (bound, &target) {
                (Some(config), _) => config,
                (None, None) => return Ok(()),
                (None, Some(target)) => {
                    match lock::retrying(|| config::load(target), config::ConfigError::is_busy) {
                        Ok(Some(config)) => config,
                        Ok(None) => return Ok(()),
                        Err(error) if error.is_busy() => return Err(error.into()),
                        // Settings that cannot be read name no account. They
                        // go all the same.
                        Err(_) => return Ok(config::delete(target)?),
                    }
                }
            };
            lock::retrying(
                || service::disconnect(&config),
                service::ServiceError::is_busy,
            )
        };
        cx.background_spawn(
            async move { cleanup.run(|| delete().err().map(|error| error.to_string())) },
        )
    }

    /// User-driven *reconnect* for the active vault whose refresh token
    /// expired. Unlike `start_sharepoint_connect`, this does NOT run the
    /// provider-pick / file-picker flow - it reuses the active vault's
    /// existing on-disk `SyncConfig` and only swaps in a fresh token. We
    /// arm `reconnect_target` with the vault's path, open the Connect
    /// overlay straight onto the device-code step, and let the shared poll
    /// loop route the resulting token into `finish_reconnect` (rebind)
    /// instead of `Picking` (new download). No new local file is created.
    pub fn start_sharepoint_reconnect(&mut self, cx: &mut Context<Self>) {
        // Reconnect always targets the active vault - the Settings → Sync
        // card (where the Reconnect button lives) reflects `self.sync` /
        // `self.sync_status`, i.e. the active vault.
        let path = match &self.vault {
            VaultStatus::Open { path, .. } => path.clone(),
            _ => return,
        };
        // Load the existing config up front: it carries the drive/item ids we
        // rebind against, and reading it here lets us fail fast (before making
        // the user sign in) when there's nothing to reconnect. A miss
        // shouldn't happen - the Reconnect button only shows for a vault that
        // had a binding.
        let Ok(Some(config)) = crate::sync::config::load(&path) else {
            self.sync_status =
                SyncStatus::Failed("No cloud sync is configured for this vault.".into());
            cx.notify();
            return;
        };

        self.reconnect_target = Some(config);
        self.open_overlay(Overlay::Connect, cx);
        // Show a spinner (not the provider picker) while the device code is
        // requested - `start_sharepoint_connect` flips this to `SigningIn`
        // once the challenge arrives, then the poll loop's token branch sees
        // `reconnect_target` and rebinds (no file picker, no new download).
        self.connect_flow = Some(ConnectFlow::Authorizing);
        self.sync_status = SyncStatus::Connecting;
        cx.notify();
        self.start_sharepoint_connect(cx);
    }

    /// Step 1 of Connect: request a device code and kick off the polling
    /// loop. UI should observe `connect_flow` transitioning to
    /// `Some(SigningIn { .. })` and switch to the device-code screen.
    /// No URL/path is needed up front - the user picks a file *after*
    /// signing in (see `Picking`).
    pub fn start_sharepoint_connect(&mut self, cx: &mut Context<Self>) {
        if matches!(self.vault, VaultStatus::LockedPendingSave) || self.connect_flow.is_none() {
            return;
        }
        let generation = self.connect_operations.advance();
        // A vault that was joined through a link signs in again where it did
        // then.
        let tenant = (self.reconnect_target.as_ref()).and_then(|config| config.tenant.clone());
        let task = cx.background_spawn(async move {
            crate::sync::service::request_device_code(tenant.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                if !state.connect_operations.is_current(generation)
                    || !matches!(
                        state.connect_flow,
                        Some(ConnectFlow::PickProvider | ConnectFlow::Authorizing)
                    )
                {
                    return;
                }
                match result {
                    Ok(challenge) => {
                        state.connect_flow = Some(ConnectFlow::SigningIn {
                            challenge: challenge.clone(),
                        });
                        cx.notify();
                        state.start_token_polling(challenge, generation, cx);
                    }
                    Err(e) => {
                        state.connect_flow = Some(ConnectFlow::Failed(e.to_string()));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn start_icloud_connect(&mut self, cx: &mut Context<Self>) {
        if matches!(self.vault, VaultStatus::LockedPendingSave) || self.connect_flow.is_none() {
            return;
        }
        self.connect_operations.advance();
        self.connect_flow = Some(ConnectFlow::ICloudActions);
        self.sync_status = SyncStatus::Connecting;
        cx.notify();
    }

    pub fn can_publish_active_to_icloud(&self) -> bool {
        matches!(self.vault, VaultStatus::Open { .. }) && self.sync.is_none()
    }

    pub fn active_vault_file_name(&self) -> Option<String> {
        match &self.vault {
            VaultStatus::Open { path, .. } => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            _ => None,
        }
    }

    /// Background polling loop. Runs until token received, code expired,
    /// auth declined, or the user cancels (we observe `connect_flow`
    /// transitioning out of `SigningIn` between iterations).
    fn start_token_polling(
        &mut self,
        challenge: DeviceCodeChallenge,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let mut interval = challenge.interval;
            loop {
                // Cooperative cancel: if the user closed Connect (or moved
                // past SigningIn for any other reason), stop polling.
                let still_signing_in = this
                    .update(cx, |s, _| {
                        s.connect_operations.is_current(generation)
                            && matches!(s.connect_flow, Some(ConnectFlow::SigningIn { .. }))
                    })
                    .unwrap_or(false);
                if !still_signing_in {
                    return;
                }

                // Hard timeout: if the device-code expiry passed, give up.
                if std::time::SystemTime::now() > challenge.expires_at {
                    let _ = this.update(cx, |s, cx| {
                        if !s.connect_operations.is_current(generation) {
                            return;
                        }
                        let msg = "Device code expired before sign-in.".to_string();
                        s.connect_flow = Some(ConnectFlow::Failed(msg.clone()));
                        cx.notify();
                    });
                    return;
                }

                cx.background_executor().timer(interval).await;

                let challenge_clone = challenge.clone();
                let outcome = cx
                    .background_spawn(
                        async move { crate::sync::auth::poll_token(&challenge_clone) },
                    )
                    .await;

                use crate::sync::auth::PollOutcome;
                match outcome {
                    PollOutcome::Pending => continue,
                    PollOutcome::SlowDown => {
                        // Server asked us to back off; double the interval as
                        // suggested by the OAuth device-code spec.
                        interval = interval.saturating_mul(2);
                        continue;
                    }
                    PollOutcome::Token(token) => {
                        let _ = this.update(cx, |s, cx| {
                            if !s.connect_operations.is_current(generation)
                                || !matches!(s.connect_flow, Some(ConnectFlow::SigningIn { .. }))
                            {
                                return;
                            }
                            // Reconnect path: rebind the existing vault's
                            // config with this fresh token instead of opening
                            // the file picker. `take()` disarms the target so
                            // a later plain Connect can't accidentally rebind.
                            if let Some(config) = s.reconnect_target.take() {
                                s.finish_reconnect(config, token, cx);
                                return;
                            }
                            // First-time connect: transition to picker
                            // (loading state); spawn the file-list fetch.
                            s.connect_flow = Some(ConnectFlow::Picking {
                                token: token.clone(),
                                results: Vec::new(),
                                query: String::new(),
                                loading: true,
                                error: None,
                            });
                            cx.notify();
                            s.start_kdbx_search(token, generation, cx);
                        });
                        return;
                    }
                    PollOutcome::Failed(e) => {
                        let msg = e.to_string();
                        let _ = this.update(cx, |s, cx| {
                            if !s.connect_operations.is_current(generation)
                                || !matches!(s.connect_flow, Some(ConnectFlow::SigningIn { .. }))
                            {
                                return;
                            }
                            s.connect_flow = Some(ConnectFlow::Failed(msg.clone()));
                            cx.notify();
                        });
                        return;
                    }
                }
            }
        })
        .detach();
    }

    /// Step 2 of Connect: fetch the user's `.kdbx` files. Cheap (one
    /// search call); results are filtered client-side as the user types.
    fn start_kdbx_search(&mut self, token: AccessToken, generation: u64, cx: &mut Context<Self>) {
        let token_for_task = token.clone();
        let task =
            cx.background_spawn(
                async move { crate::sync::service::list_kdbx_files(&token_for_task) },
            );
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                if !state.connect_operations.is_current(generation) {
                    return;
                }
                if let Some(ConnectFlow::Picking {
                    results,
                    loading,
                    error,
                    ..
                }) = &mut state.connect_flow
                {
                    *loading = false;
                    match result {
                        Ok(hits) => {
                            *results = hits;
                            *error = None;
                        }
                        Err(e) => {
                            *error = Some(e.to_string());
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Live-filter the picker as the user types. Cheap - runs against the
    /// already-fetched list, no API calls.
    pub fn set_picker_query(&mut self, query: String, cx: &mut Context<Self>) {
        if let Some(ConnectFlow::Picking { query: q, .. }) = &mut self.connect_flow {
            *q = query;
            cx.notify();
        }
    }

    /// Step 3 of Connect: user picked one of the search results. Download
    /// the file, write it locally, persist SyncConfig + keychain token,
    /// then transition the vault into AwaitingPassword so the unlock flow
    /// takes over.
    pub fn pick_kdbx_file(
        &mut self,
        hit: DriveItemHit,
        local_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.is_unlocked_path(&local_path) {
            self.connect_flow = Some(ConnectFlow::Failed(
                "That local vault is already open. Use the Vaults switcher to switch to it."
                    .to_string(),
            ));
            cx.notify();
            return;
        }
        if self.has_open_sync_remote(&hit.drive_id, &hit.item_id) {
            self.connect_flow = Some(ConnectFlow::Failed(
                "That SharePoint vault is already open. Use the Vaults switcher to switch to it."
                    .to_string(),
            ));
            cx.notify();
            return;
        }
        // The picker holds the access token; capture it before transitioning
        // out of Picking (which drops the token).
        let token = match &self.connect_flow {
            Some(ConnectFlow::Picking { token, .. }) => token.clone(),
            _ => return,
        };
        self.fetch_shared_vault(hit, token, None, local_path, cx)
            .detach();
    }

    /// Puts the vault `hit` on this Mac as `local_path`, connected to where it
    /// comes from, and goes to its lock screen. `tenant` is the organization
    /// the token is for.
    pub(crate) fn fetch_shared_vault(
        &mut self,
        hit: DriveItemHit,
        token: AccessToken,
        tenant: Option<String>,
        local_path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Fetched> {
        let generation = self.connect_operations.advance();
        self.connect_flow = Some(ConnectFlow::Downloading);
        cx.notify();

        let operation_gate = self.connect_operations.clone();
        let path_for_task = local_path.clone();
        let task = cx.background_spawn(async move {
            let result =
                crate::sync::service::prepare_connect_picked(&hit, token, tenant, &path_for_task)?;
            let Some(persisted) = operation_gate.commit_if_current(generation, || {
                crate::sync::service::persist_connect_picked(&result)
            }) else {
                return Ok(None);
            };
            persisted?;
            Ok::<_, crate::sync::service::ServiceError>(Some(result))
        });
        let final_path = local_path;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let fetched = this.update(cx, |state, cx| {
                let is_current = state.connect_operations.is_current(generation)
                    && matches!(state.connect_flow, Some(ConnectFlow::Downloading));
                match result {
                    Ok(Some(connect_result)) if is_current => {
                        state.connect_operations.advance();
                        state.connect_flow = None;
                        state.overlay = Overlay::None;
                        state.pending_sync = Some(PendingSync {
                            local_path: final_path.clone(),
                            binding: SyncBinding {
                                config: connect_result.config,
                                access_token: connect_result.access_token,
                            },
                        });
                        state.request_password(final_path, cx);
                        cx.notify();
                        Fetched::Here
                    }
                    // Publication crossed its commit point just before the
                    // user cancelled or locked. Keep the completed encrypted
                    // vault discoverable, but never restore the stale flow or
                    // retain its access token in AppState.
                    Ok(Some(_)) => {
                        state.push_recent(final_path, cx);
                        Fetched::Dropped
                    }
                    Ok(None) => Fetched::Dropped,
                    Err(error) => {
                        // A publication that kept the vault kept it as the
                        // only route to Disconnect. Leaving it out of
                        // Recents hides the one file that leads there, and a
                        // flow the user has already cancelled has no screen
                        // left to say so on.
                        if error.left_a_local_vault() {
                            state.push_recent(final_path, cx);
                        }
                        if !is_current {
                            return Fetched::Dropped;
                        }
                        state.connect_flow = Some(ConnectFlow::Failed(error.to_string()));
                        cx.notify();
                        Fetched::Failed(Stop::from(&error))
                    }
                }
            });
            fetched.unwrap_or(Fetched::Dropped)
        })
    }

    /// Nobody waits for the vault any more that [`Self::fetch_shared_vault`]
    /// is fetching.
    pub(crate) fn stop_fetching(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.connect_flow,
            Some(ConnectFlow::Downloading | ConnectFlow::Failed(_))
        ) {
            self.unwind_connect_flow();
            cx.notify();
        }
    }

    /// Bind an existing user-selected iCloud Drive file to a new local copy.
    pub fn connect_icloud_existing(
        &mut self,
        remote_path: PathBuf,
        local_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.is_unlocked_path(&local_path) {
            self.connect_flow = Some(ConnectFlow::Failed(
                "That local vault is already open.".into(),
            ));
            cx.notify();
            return;
        }
        if local_path
            .parent()
            .is_some_and(crate::sync::icloud::is_icloud_item)
        {
            self.connect_flow = Some(ConnectFlow::Failed(
                "Choose a local destination outside iCloud Drive; FerrisPass keeps a separate working copy."
                    .into(),
            ));
            cx.notify();
            return;
        }

        let generation = self.connect_operations.advance();
        self.connect_flow = Some(ConnectFlow::ICloudTransferring {
            message: "Downloading the encrypted vault from iCloud Drive…".into(),
            publishes: false,
        });
        cx.notify();
        let operation_gate = self.connect_operations.clone();
        let task_local_path = local_path.clone();
        let task = cx.background_spawn(async move {
            let result =
                crate::sync::service::prepare_icloud_connect(&remote_path, &task_local_path)?;
            let Some(persisted) = operation_gate.commit_if_current(generation, || {
                crate::sync::service::persist_connect_picked(&result)
            }) else {
                return Ok(None);
            };
            persisted?;
            Ok::<_, crate::sync::service::ServiceError>(Some(result))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                let current = state.connect_operations.is_current(generation)
                    && matches!(
                        state.connect_flow,
                        Some(ConnectFlow::ICloudTransferring { .. })
                    );
                match result {
                    Ok(Some(result)) if current => {
                        state.connect_operations.advance();
                        state.connect_flow = None;
                        state.overlay = Overlay::None;
                        state.pending_sync = Some(PendingSync {
                            local_path: local_path.clone(),
                            binding: SyncBinding {
                                config: result.config,
                                access_token: result.access_token,
                            },
                        });
                        state.request_password(local_path.clone(), cx);
                    }
                    Ok(Some(_)) => state.push_recent(local_path.clone(), cx),
                    Ok(None) => {}
                    Err(error) if current => {
                        state.connect_flow = Some(ConnectFlow::Failed(error.to_string()));
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Copy the currently-open local vault to a new iCloud Drive location
    /// while retaining the local file as the canonical working copy.
    pub fn publish_active_to_icloud(&mut self, remote_path: PathBuf, cx: &mut Context<Self>) {
        let (local_path, session) = match (&self.vault, self.active_vault_session_id) {
            (VaultStatus::Open { path, .. }, Some(vault)) if self.sync.is_none() => (
                path.clone(),
                SyncSession {
                    vault,
                    binding: self.sync_binding_generation_for(path),
                },
            ),
            _ => return,
        };
        if crate::sync::icloud::is_icloud_item(&local_path) {
            self.connect_flow = Some(ConnectFlow::Failed(
                "The open vault already lives in iCloud Drive. Open it through the iCloud provider and choose a separate local working copy."
                    .into(),
            ));
            cx.notify();
            return;
        }
        let Some(reader) = self.current_bytes_reader_for_session(&local_path, session.vault) else {
            return;
        };
        let generation = self.connect_operations.advance();
        self.connecting = Some((local_path.clone(), generation));
        self.connect_flow = Some(ConnectFlow::ICloudTransferring {
            message: "Publishing the encrypted vault to iCloud Drive…".into(),
            publishes: true,
        });
        cx.notify();
        let operation_gate = self.connect_operations.clone();
        let task_local_path = local_path.clone();
        let task = cx.background_spawn(async move {
            let PublishedBytes { bytes, key } = reader().map_err(|error| {
                crate::sync::service::ServiceError::LocalVault(error.to_string())
            })?;
            let Some(result) = operation_gate.commit_if_current(generation, || {
                crate::sync::service::publish_icloud_binding(&task_local_path, &remote_path, &bytes)
            }) else {
                return Ok(None);
            };
            Ok::<_, crate::sync::service::ServiceError>(Some((result?, key)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                state.apply_icloud_publish_result(&local_path, session, generation, result);
                cx.notify();
            });
        })
        .detach();
    }

    /// Completion half of `publish_active_to_icloud`, kept out of the spawn
    /// closure so a test can run the real callback body against a state where
    /// the user switched vaults meanwhile.
    ///
    /// Everything routes by session, never into the active slot:
    /// `vault_session_is_current` is also true for a vault the user parked
    /// while the copy ran, and writing `state.sync` here handed this vault's
    /// iCloud binding to whichever vault happened to be on screen. That
    /// vault's next save then uploaded its own bytes over this vault's
    /// remote file.
    ///
    /// The result has the key of the bytes that went out. The master password
    /// can have changed since they were read, or just before.
    pub(super) fn apply_icloud_publish_result(
        &mut self,
        local_path: &Path,
        session: SyncSession,
        generation: u64,
        result: Result<Option<(SyncConfig, KeyNumber)>, crate::sync::service::ServiceError>,
    ) {
        self.connection_ended(generation);
        if !self.connect_operations.is_current(generation) {
            self.no_copy_came_about(local_path, session.vault);
            return;
        }
        let current = self.sync_session_is_current(local_path, session);
        match result {
            Ok(Some((config, key))) if current => {
                self.connect_operations.advance();
                let binding = SyncBinding {
                    config,
                    access_token: AccessToken::provider_placeholder(),
                };
                if self.rebind_sync_for_session(local_path, session, binding) {
                    self.the_cloud_has(local_path, session.vault, key);
                    // Idle, not Synced: publishing wrote the file, but no
                    // revision check has run for this session yet.
                    self.route_sync_status_for_session(local_path, session, SyncStatus::Idle);
                }
            }
            Err(error) if current => {
                self.no_copy_came_about(local_path, session.vault);
                self.connect_flow = Some(ConnectFlow::Failed(error.to_string()));
                self.route_sync_status_for_session(
                    local_path,
                    session,
                    SyncStatus::Failed(error.to_string()),
                );
                return;
            }
            Ok(_) | Err(_) => {}
        }
        // It is over, also if another vault is in front by now. The screen
        // goes with it, and nothing else that is open there.
        self.connect_flow = None;
        if matches!(self.overlay, Overlay::Connect) {
            self.overlay = Overlay::None;
        }
    }

    /// Finish a user-driven reconnect: rebind `config`'s vault with the
    /// freshly-acquired `token` - no new local file, no duplicate binding.
    /// `reconnect_rebind` (account match + keychain store + `authenticated_at`
    /// re-stamp) runs on a background task; the result is installed against
    /// whichever slot still holds the vault, followed by an immediate sync so
    /// the user lands back in a known-good state. Account mismatch / failure
    /// drops back to `Reconnect` so the card stays actionable.
    fn finish_reconnect(&mut self, config: SyncConfig, token: AccessToken, cx: &mut Context<Self>) {
        let path = config.local_path.clone();
        let Some(session) = self.sync_session_for(&path) else {
            return;
        };
        let generation = self.connect_operations.advance();
        self.connecting = Some((path.clone(), generation));
        // Close the device-code overlay right away - the rebind is quick and
        // headless. The status pill carries the progress from here.
        self.connect_flow = None;
        self.overlay = Overlay::None;
        self.apply_sync_status(&path, SyncStatus::Connecting, cx);

        let operation_gate = self.connect_operations.clone();
        let task = cx.background_spawn(async move {
            let config = crate::sync::service::prepare_reconnect_rebind(config, &token)?;
            let Some(persisted) = operation_gate.commit_if_current(generation, || {
                crate::sync::service::persist_reconnect_rebind(&config, &token)
            }) else {
                return Ok(None);
            };
            persisted?;
            Ok::<_, crate::sync::service::ServiceError>(Some((config, token)))
        });

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                state.connection_ended(generation);
                if !state.connect_operations.is_current(generation)
                    || !state.sync_session_is_current(&path, session)
                {
                    return;
                }
                state.connect_operations.advance();
                match result {
                    Ok(Some((config, access_token))) => {
                        let binding = SyncBinding {
                            config,
                            access_token,
                        };
                        if state.rebind_sync_for_session(&path, session, binding) {
                            // Idle, not Synced: the rebind refreshed a token
                            // and touched no server, so a fresh sync timestamp
                            // here would be a green pill over a pending
                            // upload. The push below is what earns Synced, and
                            // it may queue behind an in-flight one or fail.
                            state.apply_sync_status_for_session(
                                &path,
                                session,
                                SyncStatus::Idle,
                                cx,
                            );
                            // Verify the new grant works and pull anything that
                            // landed remotely while the sign-in was dead.
                            state.sync_now_for_path_inner(&path, session, true, None, cx);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        // Stay on the Reconnect card (AccountMismatch or transient
                        // failure) so the user can retry or read the reason.
                        state.apply_sync_status_for_session(
                            &path,
                            session,
                            SyncStatus::Reconnect {
                                detail: Some(e.to_string()),
                            },
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }
}
