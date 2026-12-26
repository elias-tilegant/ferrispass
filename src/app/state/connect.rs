//! Bringing a vault from SharePoint or iCloud Drive to this Mac, and ending a
//! sync. The first copy of a vault that is here already is in [`copy`].

use gpui::{SharedString, Task};

use super::*;
use crate::sync::config::SyncProvider;
use crate::sync::service::StillConnected;
use crate::sync::shared_vault::Stop;

mod copy;
pub(super) mod there;

pub use copy::CopyNumber;
pub(super) use copy::CopyOnItsWay;
pub(crate) use copy::{Copied, FirstSync, Made};
pub(crate) use there::{FileAt, FileThere, Look, SameVault};
pub use there::{NoLook, PutTogether, Version};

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
pub(super) async fn fetch(
    gate: &ConnectOperationGate,
    generation: u64,
    hit: &DriveItemHit,
    token: AccessToken,
    tenant: Option<String>,
    path: &Path,
) -> Result<Option<crate::sync::service::ConnectResult>, crate::sync::service::ServiceError> {
    let result = crate::sync::service::prepare_connect_picked(hit, token, tenant, path)?;
    let persist = || crate::sync::service::persist_connect_picked(&result);
    match gate.commit_if_current(generation, persist).await {
        Some(persisted) => persisted.map(|()| Some(result)),
        None => Ok(None),
    }
}

/// The notice about the vault at `target` that was to be disconnected and is
/// not.
fn says(why: &StillConnected, target: PathBuf, vault: &str) -> (SharedString, About) {
    let file = why.unreadable().map(|file| InTheWay {
        file,
        without: crate::tr!("vault_settings.disconnect.not_yet", vault = vault),
    });
    let says = match why {
        StillConnected::AsBefore(_) => match why.unreadable() {
            Some(_) => crate::tr!("vault_settings.disconnect.unreadable", vault = vault),
            None => crate::tr!("vault_settings.as_before", vault = vault),
        },
        StillConnected::SignInStays(_) => {
            crate::tr!("vault_settings.disconnect.sign_in_stays", vault = vault)
        }
        StillConnected::SettingsStay(_) => {
            crate::tr!("vault_settings.disconnect.data_stays", vault = vault)
        }
    };
    let vault = target;
    (says, About::StillConnected { vault, file })
}

impl AppState {
    /// Ends the sync of the vault at `target`, in front, behind another one or
    /// locked. It ends in memory at once, and the settings and the sign-in are
    /// deleted in the background. A notice says what could not be.
    ///
    /// Refused while a vault is on its way to this Mac.
    pub fn disconnect_sync_for(
        &mut self,
        target: &Path,
        cx: &mut Context<Self>,
    ) -> Result<(), AnotherConnects> {
        if self.connects_another() {
            return Err(AnotherConnects);
        }
        let ended = self.end_sync_of(target, cx);
        let vault = self.name_in_the_list(target);
        let target = target.to_path_buf();
        cx.notify();
        cx.spawn(async move |this, cx| {
            if let Some(why) = ended.await {
                let (says, about) = says(&why, target, &vault);
                let _ = this.update(cx, |state, cx| {
                    state.leave_notice(says, about);
                    cx.notify();
                });
            }
        })
        .detach();
        Ok(())
    }

    /// Whether a vault is on its way to this Mac, or could not come and somebody
    /// still reads that. Ending a sync ends this as well, so whoever waits for
    /// the vault finishes or cancels it first. The first copy of a vault ends
    /// nothing and is ended by nothing, so it does not count.
    pub fn connects_another(&self) -> bool {
        matches!(self.overlay, Overlay::Connect) || self.is_fetching()
    }

    /// Nobody waits any more for the vault that is on its way here, and no page
    /// does. A first copy goes on.
    pub(super) fn give_up_connection(&mut self) {
        self.connect_operations.advance();
        self.connect_flow = None;
        if self.overlay == Overlay::Connect {
            self.overlay = Overlay::None;
        }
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
        self.sync_ends_again(target);
        self.unbind(target);
        self.give_up_connection();
        self.disconnect_the_copy(target, cx);
        let target = target.to_path_buf();
        self.being_disconnected.push(target.clone());
        let deleted = self.delete_sync_data(target.clone(), cx);
        cx.spawn(async move |this, cx| {
            let stays = deleted.await;
            let _ = this.update(cx, |state, cx| {
                let mut paths = state.being_disconnected.iter();
                if let Some(at) = paths.position(|path| *path == target) {
                    state.being_disconnected.remove(at);
                }
                state.a_doubt_is_over(&target, cx);
                // Whoever shows where the copy is has read the settings while
                // they were still there.
                cx.notify();
            });
            stays
        })
    }

    /// Something that made the settings of the vault at `target` doubtful has
    /// ended: a disconnect, or a first copy that came to nothing. If it was the
    /// last thing, they say what the vault has. If there are some, it finds them
    /// as after an unlock, and sends what was saved meanwhile.
    fn a_doubt_is_over(&mut self, target: &Path, cx: &mut Context<Self>) {
        if self.settings_are_in_doubt(target) {
            return;
        }
        if matches!(self.sync_status_for(target), Some(SyncStatus::Connecting)) {
            self.route_sync_status(target, SyncStatus::Disconnected);
        }
        if let Some(session) = self.sync_session_for(target) {
            self.sync_now_for_path_inner(target, session, None, cx);
        }
    }

    /// The vault has no sync any more, as far as memory goes. Returns whether it
    /// had one.
    pub(super) fn unbind(&mut self, target: &Path) -> bool {
        self.forget_sync_relationship(target);
        let binding = if self.is_active_vault(target) {
            self.sync_status = SyncStatus::Disconnected;
            self.sync.take()
        } else if let Some(parked) = self.parked.get_mut(target) {
            parked.sync_status = SyncStatus::Disconnected;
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
        self.give_up_connection();
        let generation = self.connect_operations.advance();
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
            .await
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
                        state.connect_flow = Some(ConnectFlow::Failed);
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
        self.give_up_connection();
        cx.notify();
        if self.has_open_editor(cx) {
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
            Some(ConnectFlow::Downloading | ConnectFlow::Failed)
        ) {
            self.give_up_connection();
            cx.notify();
        }
    }

    /// The file could not come from iCloud Drive. The page that waits for it
    /// says so, or a notice if it is not there any more.
    fn could_not_fetch(&mut self, why: SharedString) {
        if self.overlay == Overlay::Connect {
            self.connect_flow = Some(ConnectFlow::Failed);
        } else {
            self.connect_flow = None;
            self.leave_pending_notice(why);
        }
    }

    /// Brings the vault at `remote_path` in iCloud Drive to this Mac as
    /// `local_path`, connected to where it comes from, and goes to its lock
    /// screen. Whoever asks has looked for a free place outside iCloud Drive.
    pub(crate) fn connect_icloud_existing(
        &mut self,
        remote_path: PathBuf,
        local_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let file = remote_path.file_name().unwrap_or_default();
        let not_fetched = crate::tr!(
            "start.another.not_fetched",
            file = crate::ui::vm::panel::display_untrusted(&file.to_string_lossy())
        );
        let generation = self.connect_operations.advance();
        cx.notify();
        let folder = local_path.parent();
        if self.is_unlocked_path(&local_path)
            || folder.is_some_and(crate::sync::icloud::is_icloud_item)
        {
            self.could_not_fetch(not_fetched);
            return;
        }
        self.connect_flow = Some(ConnectFlow::FromICloudDrive);
        let operation_gate = self.connect_operations.clone();
        let task_local_path = local_path.clone();
        let task = cx.background_spawn(async move {
            let result =
                crate::sync::service::prepare_icloud_connect(&remote_path, &task_local_path)?;
            let persist = || crate::sync::service::persist_connect_picked(&result);
            let Some(persisted) = operation_gate.commit_if_current(generation, persist).await
            else {
                return Ok(None);
            };
            persisted?;
            Ok::<_, crate::sync::service::ServiceError>(Some(result))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                let current = state.connect_operations.is_current(generation)
                    && matches!(state.connect_flow, Some(ConnectFlow::FromICloudDrive));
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
                    Err(_) if current => state.could_not_fetch(not_fetched),
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
