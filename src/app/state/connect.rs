//! Sync actions: disconnecting, connecting to SharePoint or iCloud, the
//! file picker, publishing to iCloud, and reconnecting.

use gpui::Task;

use super::*;
use crate::sync::config::SyncProvider;
use crate::sync::service::{self, NotCopied, ServiceError, StillConnected};
use crate::sync::shared_vault::Stop;

/// How [`AppState::fetch_shared_vault`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// The vault is on this Mac, and its lock screen is there.
    Here,
    /// The vault is on this Mac, but somebody edits something in another one.
    /// No lock screen is there for it yet.
    Beside,
    /// A lock came, or somebody went on to something else. No lock screen is
    /// there for it.
    Dropped,
    Failed(Stop),
}

/// Brings the file here and connects it, in the background. `None` if nobody
/// waits for it any more by the time it is here: then nothing is written.
pub(super) fn fetch(
    gate: &ConnectOperationGate,
    generation: u64,
    hit: &DriveItemHit,
    token: AccessToken,
    tenant: Option<String>,
    path: &Path,
) -> Result<Option<crate::sync::service::ConnectResult>, crate::sync::service::ServiceError> {
    let result = crate::sync::service::prepare_connect_picked(hit, token, tenant, path)?;
    let persisted = gate.commit_if_current(generation, || {
        crate::sync::service::persist_connect_picked(&result)
    });
    match persisted {
        Some(persisted) => persisted.map(|()| Some(result)),
        None => Ok(None),
    }
}

/// The notice about a vault that was to be disconnected and is not.
fn says(why: &StillConnected, vault: &str) -> gpui::SharedString {
    match why {
        StillConnected::AsBefore(_) => match why.unreadable() {
            Some(file) => crate::tr!(
                "vault_settings.disconnect.unreadable",
                vault = vault,
                file = file.display()
            ),
            None => crate::tr!("vault_settings.as_before", vault = vault),
        },
        StillConnected::SignInStays(_) => {
            crate::tr!("vault_settings.disconnect.sign_in_stays", vault = vault)
        }
        StillConnected::SettingsStay(_) => {
            crate::tr!("vault_settings.disconnect.data_stays", vault = vault)
        }
    }
}

/// What became of the first copy of a vault.
#[derive(Debug)]
pub(crate) enum Copied {
    /// The vault syncs with it. These are its settings.
    Tied(SyncConfig),
    /// Nobody wants it any more. It is taken away again.
    TooLate(SyncConfig),
    Not(NotCopied),
    /// It was given up, and nothing is there. Or the vault was locked: then it
    /// finds a copy that was made when it is unlocked.
    Nothing,
}

/// How far the first sync of a new copy is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirstSync {
    Runs,
    Worked,
    /// The vault is tied to its copy, and the next sync tries it again.
    HasNotWorked,
    /// The vault has no sync any more, or is locked.
    Ended,
}

impl AppState {
    /// Tear down the current sync binding: drop the in-memory token, mark
    /// status as Disconnected, then in the background remove the keychain
    /// entry + sync-config file. UI updates immediately; the reserved cleanup
    /// runs before any newer Connect publication. A notice says how it ended.
    ///
    /// Refused while another vault is being connected, with a notice.
    pub fn disconnect_sync(&mut self, cx: &mut Context<Self>) -> Result<(), AnotherConnects> {
        // The button is there only for an open vault with a sync.
        let VaultStatus::Open { path, .. } = &self.vault else {
            return Ok(());
        };
        let path = path.clone();
        if self.connects_another(&path) {
            self.leave_pending_notice(crate::tr!("vault_settings.another_connects"));
            cx.notify();
            return Err(AnotherConnects);
        }
        self.end_sync_and_say(&path, Some("Cloud sync disconnected."), cx);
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
        self.end_sync_and_say(target, None, cx);
        Ok(())
    }

    /// Whether a vault is being connected that is not the one at `target`, as
    /// far as anybody knows. Ending the sync of `target` ends every connection
    /// on its way, so whoever started this one finishes or cancels it first.
    pub fn connects_another(&self, target: &Path) -> bool {
        match self.connects_for() {
            Some(vault) => vault != target,
            // One that brings a new vault, or an offer.
            None => {
                matches!(self.overlay, Overlay::Connect)
                    || matches!(
                        self.connect_flow,
                        Some(ConnectFlow::Downloading | ConnectFlow::ICloudTransferring { .. })
                    )
            }
        }
    }

    /// The vault that gets a new sign-in or its first copy in iCloud Drive
    /// right now, in front or not. Any other connection brings a new vault.
    pub fn connects_for(&self) -> Option<&Path> {
        let signs_in = self.reconnect_target.as_ref();
        signs_in
            .map(|config| config.local_path.as_path())
            .or_else(|| self.written_for())
    }

    /// The one whose new sign-in or first copy is being written.
    fn written_for(&self) -> Option<&Path> {
        let (vault, operation) = self.connecting.as_ref()?;
        self.connect_operations
            .is_current(*operation)
            .then_some(vault)
    }

    /// Whether the vault at `target` is getting a new sign-in or its first copy
    /// in iCloud Drive right now.
    pub(super) fn is_being_connected(&self, target: &Path) -> bool {
        self.written_for() == Some(target)
    }

    /// The connection `operation` is over, whatever came of it. Its vault may
    /// have been locked meanwhile, and then nothing else says so.
    ///
    /// False if somebody gave it up before. A lock does not.
    pub(super) fn connection_ended(&mut self, operation: u64) -> bool {
        let its_own = self.connecting.take_if(|(_, its)| *its == operation);
        if its_own.is_some() {
            self.reconnect_target = None;
        }
        its_own.is_some()
    }

    /// Nothing is connected any more. A vault that got a new sign-in or its
    /// first copy says so itself, in front or not, and no other one does.
    pub(super) fn give_up_connection(&mut self) {
        let vault = self.connects_for().map(Path::to_path_buf);
        let signs_in = self.reconnect_target.take().is_some();
        self.connecting = None;
        self.connect_operations.advance();
        self.connect_flow = None;
        let Some(vault) = vault else {
            return;
        };
        if matches!(self.sync_status_for(&vault), Some(SyncStatus::Connecting)) {
            let before = if signs_in {
                SyncStatus::Reconnect { detail: None }
            } else {
                SyncStatus::Disconnected
            };
            self.route_sync_status(&vault, before);
        }
    }

    /// Another connection takes the place of the one before. If that was being
    /// written for a vault, nobody has cancelled it, so somebody hears of it.
    pub(super) fn begin_another_connection(&mut self) -> u64 {
        if let Some(vault) = self.written_for() {
            let vault = self.name_in_the_list(vault);
            self.leave_pending_notice(crate::tr!("vault_settings.connect.given_up", vault = vault));
        }
        self.give_up_connection();
        self.connect_operations.advance()
    }

    /// Nothing came of a connection. The dialog says why, or a notice if it is
    /// not there any more.
    fn connecting_failed(&mut self, why: String) {
        if matches!(self.overlay, Overlay::Connect) {
            self.connect_flow = Some(ConnectFlow::Failed(why));
        } else {
            self.connect_flow = None;
            self.leave_pending_notice(why);
        }
    }

    /// The same for what is known before anything has begun. The dialog for a
    /// file stays open for as long as somebody likes. If something else is being
    /// connected by then, that goes on.
    fn cannot_connect(&mut self, why: String) {
        if matches!(self.connect_flow, None | Some(ConnectFlow::ICloudActions)) {
            self.connecting_failed(why);
        } else {
            self.leave_pending_notice(why);
        }
    }

    fn end_sync_and_say(
        &mut self,
        target: &Path,
        when_done: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        let ended = self.end_sync_of(target, cx);
        let vault = self.name_in_the_list(target);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let stays = ended.await;
            let notice = match stays {
                Some(why) => Some(says(&why, &vault).into()),
                None => when_done.map(str::to_owned),
            };
            if let Some(notice) = notice {
                let _ = this.update(cx, |state, cx| {
                    state.leave_pending_notice(notice);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Ends the sync of the vault at `target` in memory at once and on disk in
    /// the background. A connection that is being written at this moment ends
    /// first, and what it wrote goes too. The answer is what could not be
    /// deleted, if anything. An unlocked vault syncs again by then.
    ///
    /// It ends every connection on its way, so [`Self::connects_another`] comes
    /// before it.
    pub(super) fn end_sync_of(
        &mut self,
        target: &Path,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Option<StillConnected>> {
        self.unbind(target);
        self.reconnect_target = None;
        self.give_up_connection();
        // The screen of its own new sign-in has nothing to wait for any more.
        if matches!(self.overlay, Overlay::Connect) {
            self.overlay = Overlay::None;
        }
        let deleted = self.delete_sync_data(target.to_path_buf(), cx);
        let target = target.to_path_buf();
        cx.spawn(async move |this, cx| {
            let stays = deleted.await?;
            let _ = this.update(cx, |state, cx| state.sync_goes_on(&target, cx));
            Some(stays)
        })
    }

    /// The vault at `target` was to be disconnected and is not. If it is
    /// unlocked, it finds its sync again as after an unlock, and sends what was
    /// saved meanwhile.
    fn sync_goes_on(&mut self, target: &Path, cx: &mut Context<Self>) {
        if self.connects_for() == Some(target) {
            return;
        }
        if let Some(session) = self.sync_session_for(target) {
            self.sync_now_for_path_inner(target, session, false, None, cx);
        }
    }

    /// The vault has no sync any more, as far as memory goes. Returns whether it
    /// had one.
    pub(super) fn unbind(&mut self, target: &Path) -> bool {
        self.forget_sync_relationship(target);
        // The history is tied to the sync. Without it the events are about
        // something that no longer exists.
        let binding = if self.is_active_vault(target) {
            self.sync_status = SyncStatus::Disconnected;
            self.sync_history.clear();
            self.sync.take()
        } else if let Some(parked) = self.parked.get_mut(target) {
            parked.sync_status = SyncStatus::Disconnected;
            parked.sync_history.clear();
            parked.sync.take()
        } else {
            None
        };
        binding.is_some()
    }

    fn delete_sync_data(
        &mut self,
        target: PathBuf,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Option<StillConnected>> {
        use crate::sync::{lock, service};
        let cleanup = self.connect_operations.reserve_cleanup();
        cx.background_spawn(async move {
            let ended = cleanup
                .run(|| lock::retrying(|| service::disconnect(&target), StillConnected::is_busy));
            ended.err()
        })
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

        self.begin_another_connection();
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

    /// The way on after a failure: another try for the vault that was to be
    /// signed in again, or the choice of a provider for a new one.
    pub fn connect_again(&mut self, cx: &mut Context<Self>) {
        if !self.signs_in_again() {
            self.begin_connect_flow(cx);
        } else if !matches!(self.vault, VaultStatus::LockedPendingSave) {
            self.connect_flow = Some(ConnectFlow::Authorizing);
            cx.notify();
            self.start_sharepoint_connect(cx);
        }
    }

    /// Whether the sign-in on its way is for a vault that is here already.
    pub fn signs_in_again(&self) -> bool {
        self.reconnect_target.is_some()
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
        // Somebody who was invited to an organization signs in again there.
        let tenant = self.reconnect_target.as_ref();
        let tenant = tenant.and_then(crate::sync::sign_in::where_to_sign_in);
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
        cx.notify();
    }

    pub fn can_publish_active_to_icloud(&self) -> bool {
        matches!(self.vault, VaultStatus::Open { .. }) && self.sync.is_none()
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
                            // the file picker.
                            if let Some(config) = s.reconnect_target.clone() {
                                let config = SyncConfig {
                                    tenant: challenge.tenant.clone(),
                                    ..config
                                };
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
        let generation = self.begin_another_connection();
        self.connect_flow = Some(ConnectFlow::Downloading);
        cx.notify();

        let operation_gate = self.connect_operations.clone();
        let path_for_task = local_path.clone();
        let task = cx.background_spawn(async move {
            fetch(
                &operation_gate,
                generation,
                &hit,
                token,
                tenant,
                &path_for_task,
            )
        });
        let final_path = local_path;
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let fetched = this.update(cx, |state, cx| {
                let is_current = state.connect_operations.is_current(generation)
                    && matches!(state.connect_flow, Some(ConnectFlow::Downloading));
                match result {
                    Ok(Some(connect_result)) if is_current => {
                        let binding = SyncBinding {
                            config: connect_result.config,
                            access_token: connect_result.access_token,
                        };
                        if state.show_fetched_vault(final_path, binding, cx) {
                            Fetched::Here
                        } else {
                            Fetched::Beside
                        }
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

    /// A vault has come to this Mac. Its lock screen takes the place of what is
    /// there, but not of an editor: somebody can have begun with an entry while
    /// it was on its way. It is in the list then. Returns whether the lock
    /// screen is there.
    fn show_fetched_vault(
        &mut self,
        path: PathBuf,
        binding: SyncBinding,
        cx: &mut Context<Self>,
    ) -> bool {
        self.connect_operations.advance();
        self.connect_flow = None;
        cx.notify();
        if self.has_open_editor() {
            self.push_recent(path, cx);
            return false;
        }
        self.overlay = Overlay::None;
        self.pending_sync = Some(PendingSync {
            local_path: path.clone(),
            binding,
        });
        self.request_password(path, cx);
        true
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
            self.cannot_connect("That local vault is already open.".into());
            cx.notify();
            return;
        }
        if local_path
            .parent()
            .is_some_and(crate::sync::icloud::is_icloud_item)
        {
            self.cannot_connect(
                "Choose a local destination outside iCloud Drive; FerrisPass keeps a separate working copy."
                    .into(),
            );
            cx.notify();
            return;
        }

        let generation = self.begin_another_connection();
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
                        let binding = SyncBinding {
                            config: result.config,
                            access_token: result.access_token,
                        };
                        if !state.show_fetched_vault(local_path.clone(), binding, cx) {
                            let vault = state.name_in_the_list(&local_path);
                            let is_here =
                                crate::tr!("vault_settings.connect.is_here", vault = vault);
                            state.leave_pending_notice(is_here);
                        }
                    }
                    Ok(Some(_)) => state.push_recent(local_path.clone(), cx),
                    Ok(None) => {}
                    Err(error) if current => state.connecting_failed(error.to_string()),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Copy the unlocked local vault at `local_path` to a new iCloud Drive
    /// location while retaining the local file as the canonical working copy.
    ///
    /// It need not be in front any more: while somebody chooses the place,
    /// another window can bring another vault there.
    pub fn publish_to_icloud(
        &mut self,
        local_path: PathBuf,
        remote_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sync_session_for(&local_path) else {
            return;
        };
        // It can have got a new sign-in while somebody chose the place.
        if self.has_sync_binding_for(&local_path) || self.connects_for() == Some(&*local_path) {
            return;
        }
        // The page that offered it is about the vault in front. When another
        // one came there, it went, and by now the dialog can be about that.
        let is_offered = matches!(self.connect_flow, Some(ConnectFlow::ICloudActions))
            && self.is_active_vault(&local_path);
        if !is_offered && self.connects_another(&local_path) {
            self.leave_pending_notice(crate::tr!("vault_settings.another_connects"));
            cx.notify();
            return;
        }
        if crate::sync::icloud::is_icloud_item(&local_path) {
            let vault = self.name_in_the_list(&local_path);
            self.cannot_connect(
                crate::tr!("vault_settings.connect.already_there", vault = vault).into(),
            );
            cx.notify();
            return;
        }
        let make = move |vault: &Path, bytes: &Arc<Vec<u8>>| {
            let settings = service::publish_icloud_binding(vault, &remote_path, bytes)?;
            Ok((settings, AccessToken::provider_placeholder()))
        };
        let Some(copied) = self.make_a_copy(&local_path, session, make, cx) else {
            return;
        };
        if is_offered {
            self.connect_flow = Some(ConnectFlow::ICloudTransferring {
                message: "Publishing the encrypted vault to iCloud Drive…".into(),
                publishes: true,
            });
        }
        cx.spawn(async move |this, cx| {
            let copied = copied.await;
            let _ = this.update(cx, |state, cx| {
                state.say_what_became_of_the_copy(&local_path, copied);
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the first copy of the vault at `vault`, for its sync. `make` gets
    /// the file as it is on disk and runs in the background. It returns the
    /// settings that are stored by then, and the token for them.
    ///
    /// `None` if nothing was begun: the vault is not open, has a sync already, or
    /// another one is being connected.
    pub(crate) fn copy_to_a_cloud(
        &mut self,
        vault: &Path,
        make: impl FnOnce(&Path, &Arc<Vec<u8>>) -> Result<(SyncConfig, AccessToken), NotCopied>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Task<Copied>> {
        let session = self.sync_session_for(vault)?;
        let is_taken = self.has_sync_binding_for(vault)
            || self.connects_for() == Some(vault)
            || self.connects_another(vault);
        if is_taken {
            return None;
        }
        self.make_a_copy(vault, session, make, cx)
    }

    fn make_a_copy(
        &mut self,
        vault: &Path,
        session: SyncSession,
        make: impl FnOnce(&Path, &Arc<Vec<u8>>) -> Result<(SyncConfig, AccessToken), NotCopied>
        + Send
        + 'static,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Task<Copied>> {
        let reader = self.current_bytes_reader_for_session(vault, session.vault)?;
        let generation = self.begin_another_connection();
        self.connecting = Some((vault.to_path_buf(), generation));
        self.route_sync_status_for_session(vault, session, SyncStatus::Connecting);
        cx.notify();
        let gate = self.connect_operations.clone();
        let vault = vault.to_path_buf();
        let task_vault = vault.clone();
        let task = cx.background_spawn(async move {
            let PublishedBytes { bytes, key } =
                reader().map_err(|error| ServiceError::LocalVault(error.to_string()))?;
            let made = gate.commit_if_current(generation, || make(&task_vault, &bytes));
            let made = made.transpose()?;
            Ok(made.map(|(config, access_token)| {
                let binding = SyncBinding {
                    config,
                    access_token,
                };
                (binding, key)
            }))
        });
        Some(cx.spawn(async move |this, cx| {
            let made = task.await;
            let is_made = matches!(made, Ok(Some(_)));
            let copied = this.update(cx, |state, cx| {
                let copied = state.copy_came(&vault, session, generation, made);
                match &copied {
                    Copied::TooLate(made) => state.take_copy_back(made.clone(), cx),
                    // It was locked, and can have been unlocked again before
                    // there was anything to find.
                    Copied::Nothing if is_made => state.sync_goes_on(&vault, cx),
                    _ => {}
                }
                cx.notify();
                copied
            });
            copied.unwrap_or(Copied::Nothing)
        }))
    }

    /// Completion half of `make_a_copy`, kept out of the spawn closure so a test
    /// can run the real callback body against a state where the user switched
    /// vaults meanwhile.
    ///
    /// Everything routes by session, never into the active slot:
    /// `vault_session_is_current` is also true for a vault the user parked
    /// while the copy ran, and writing `state.sync` here handed this vault's
    /// binding to whichever vault happened to be on screen. That vault's next
    /// save then uploaded its own bytes over this vault's remote file.
    ///
    /// The result has the key of the bytes that went out. The master password
    /// can have changed since they were read, or just before.
    pub(super) fn copy_came(
        &mut self,
        vault: &Path,
        session: SyncSession,
        generation: u64,
        made: Result<Option<(SyncBinding, KeyNumber)>, NotCopied>,
    ) -> Copied {
        let is_wanted = self.connection_ended(generation);
        let is_open = self.sync_session_is_current(vault, session);
        match made {
            Ok(Some((binding, _)))
                if !is_wanted && binding.config.provider == SyncProvider::ICloudDrive =>
            {
                Copied::TooLate(binding.config)
            }
            Ok(Some((binding, key))) if is_open => {
                let settings = binding.config.clone();
                self.rebind_sync_for_session(vault, session, binding);
                self.the_cloud_has(vault, session.vault, key);
                // Idle, not Synced: this wrote the file, but no revision check
                // has run for this session yet.
                self.route_sync_status_for_session(vault, session, SyncStatus::Idle);
                Copied::Tied(settings)
            }
            Ok(_) => {
                self.no_copy_came_about(vault, session.vault);
                Copied::Nothing
            }
            Err(error) => {
                let status = match &error {
                    // The settings are there.
                    NotCopied::WithoutSignIn(_) => Some(SyncStatus::Reconnect { detail: None }),
                    // It has no sync, as before.
                    _ => is_wanted.then_some(SyncStatus::Disconnected),
                };
                if let Some(status) = status {
                    self.route_sync_status_for_session(vault, session, status);
                }
                self.no_copy_came_about(vault, session.vault);
                // Whoever gave it up only has to hear of what is there now.
                match is_wanted || error.leaves_something() {
                    true => Copied::Not(error),
                    false => Copied::Nothing,
                }
            }
        }
    }

    pub(crate) fn first_sync_of(&self, vault: &Path) -> FirstSync {
        match self.sync_status_for(vault) {
            None | Some(SyncStatus::Disconnected) => FirstSync::Ended,
            Some(
                SyncStatus::Idle
                | SyncStatus::Connecting
                | SyncStatus::Restoring
                | SyncStatus::Syncing,
            ) => FirstSync::Runs,
            Some(SyncStatus::Synced { .. }) => FirstSync::Worked,
            Some(_) => FirstSync::HasNotWorked,
        }
    }

    /// Somebody cancels the first copy of the vault at `vault` in iCloud Drive.
    /// `made` are its settings if it is there already. Otherwise it goes as soon
    /// as it is.
    pub(crate) fn cancel_the_copy(
        &mut self,
        vault: &Path,
        made: Option<SyncConfig>,
        cx: &mut Context<Self>,
    ) {
        match made {
            Some(made) => self.take_copy_back(made, cx),
            None if self.is_being_connected(vault) => self.give_up_connection(),
            None => {}
        }
        cx.notify();
    }

    /// The new copy in iCloud Drive goes again, and the vault has no sync, as
    /// before. If somebody has used the copy already, or it cannot go, the vault
    /// goes on syncing with it, and a notice says so.
    fn take_copy_back(&mut self, made: SyncConfig, cx: &mut Context<Self>) {
        let vault = made.local_path.clone();
        self.unbind(&vault);
        // Another vault can be on its way to a cloud by now. That goes on.
        let cleanup = self.connect_operations.reserve_cleanup();
        let gone = cx.background_spawn(async move {
            let take_back = || service::take_back_from_icloud(&made);
            cleanup.run(|| crate::sync::lock::retrying(take_back, NotCopied::is_busy))
        });
        cx.spawn(async move |this, cx| {
            let Err(why) = gone.await else {
                return;
            };
            let _ = this.update(cx, |state, cx| {
                let name = state.name_in_the_list(&vault);
                let says = match why {
                    // Somebody has ended the sync, and the copy stays.
                    NotCopied::Before(ServiceError::SettingsChanged) => None,
                    NotCopied::CopyStays { place, .. } => Some(crate::tr!(
                        "vault_settings.connect.left",
                        vault = name,
                        place = place
                    )),
                    _ => Some(crate::tr!("vault_settings.connect.stays", vault = name)),
                };
                if let Some(says) = says {
                    state.leave_pending_notice(says);
                }
                state.sync_goes_on(&vault, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The dialog is its own only while it says that a vault is published. It
    /// can be closed by now, or never have been there.
    pub(super) fn say_what_became_of_the_copy(&mut self, vault: &Path, copied: Copied) {
        // It is over, also if another vault is in front by now. The screen
        // goes with it, and nothing else that is open there.
        let is_shown = matches!(
            self.connect_flow,
            Some(ConnectFlow::ICloudTransferring {
                publishes: true,
                ..
            })
        );
        if let Copied::Not(error) = copied {
            let vault = self.name_in_the_list(vault);
            let why = error.to_string();
            let says = crate::tr!(
                "vault_settings.connect.not_copied",
                vault = vault,
                why = why
            );
            match is_shown {
                true => self.connecting_failed(says.into()),
                false => self.leave_pending_notice(says),
            }
            return;
        }
        if is_shown {
            self.connect_flow = None;
            if matches!(self.overlay, Overlay::Connect) {
                self.overlay = Overlay::None;
            }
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
            self.give_up_connection();
            if matches!(self.overlay, Overlay::Connect) {
                self.overlay = Overlay::None;
            }
            cx.notify();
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
            let again = crate::sync::service::prepare_reconnect_rebind(config, token)?;
            let Some(persisted) = operation_gate.commit_if_current(generation, || {
                crate::sync::service::persist_reconnect_rebind(&again)
            }) else {
                return Ok(None);
            };
            let config = persisted?;
            Ok::<_, crate::sync::service::ServiceError>(Some((config, again.into_access_token())))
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
                        // It said "connecting" for this sign-in, so it waits for it.
                        let waits = SyncStatus::Reconnect { detail: None };
                        state.route_sync_status_for_session(&path, session, waits);
                        state.signed_in_again(config, access_token, cx);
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

#[cfg(test)]
mod tests;
