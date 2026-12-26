//! The first copy of a vault in a cloud, from the press until its first sync has
//! worked.
//!
//! - [`CopyOnItsWay`] is the one place that says how far it is and whether
//!   somebody still wants it. "Cancel", a disconnect, a lock and the end of every
//!   step ask it, and so does the window for it.
//! - It belongs to the vault, whoever has that open by the time it is made. A
//!   locked one finds its copy when it is unlocked.
//! - It ends no other connection, and none ends it.
//! - What was made for somebody who does not want it any more is cleaned up, and
//!   whatever is connected after that waits for it.
//!
//! A file that was there before is one of these too, see [`super::there`].

use std::sync::OnceLock;

use super::there::WasThere;
use super::*;
use crate::sync::service::{self, NotCopied, ServiceError};

/// Tells a copy from the one before, also of the same vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CopyNumber(u64);

impl CopyNumber {
    pub(in crate::app::state) fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// One copy. It is in [`AppState::copies`] until its first sync has worked, the
/// vault is disconnected, or nothing is left of it that has to be cleaned up.
#[derive(Debug)]
pub(in crate::app::state) struct CopyOnItsWay {
    pub(super) number: CopyNumber,
    pub(super) vault: PathBuf,
    /// False after a lock, and once nobody wants it. One that has not begun by
    /// then is never made.
    may_begin: Arc<AtomicBool>,
    /// See [`Made::new_folder`].
    new_folder: Arc<OnceLock<PathBuf>>,
    /// None for a new one.
    pub(super) was_there: Option<WasThere>,
    pub(super) step: Step,
}

/// A copy that is there, and the vault has the settings for it.
pub(crate) struct Made {
    pub settings: SyncConfig,
    pub token: AccessToken,
    /// The folder in iCloud Drive that FerrisPass has made for it. It goes with
    /// the copy if somebody cancels.
    pub new_folder: Option<PathBuf>,
}

#[derive(Debug)]
pub(super) enum Step {
    /// It is being made, or waits for something else that is being written.
    Making,
    /// The vault syncs with it and these are its settings, but no sync has worked
    /// yet.
    Tied(Box<SyncConfig>),
    /// The same, and another Mac has changed it by now, or it was there before and
    /// what is in it comes into the vault. It stays.
    InUse,
    /// Nobody wants it any more. The place goes to its cleanup, which comes as
    /// soon as it is made.
    GivenUp(Why, Option<ReservedCleanup>),
}

impl CopyOnItsWay {
    pub(super) fn is_tied(&self) -> bool {
        matches!(self.step, Step::Tied(_) | Step::InUse)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// "Cancel". A copy in iCloud Drive goes again.
    Cancelled,
    /// The vault is not to sync any more. The copy stays, as after every
    /// disconnect, and a notice says where it is.
    Disconnected,
}

/// What became of making the copy.
#[derive(Debug)]
pub(crate) enum Copied {
    /// The vault syncs with it, and the first sync has begun.
    Tied,
    /// FerrisPass was locked before it had begun. There is none.
    LockedBefore,
    Not(NotCopied),
    /// Nobody waits for an answer. Somebody has given it up, or the vault is
    /// locked and finds it later.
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
        if !self.can_get_a_copy(&local_path) {
            return;
        }
        // The page that offered it is about the vault in front. When another
        // one came there, it went, and by now the dialog can be about that.
        let is_offered = matches!(self.connect_flow, Some(ConnectFlow::ICloudActions))
            && self.is_active_vault(&local_path);
        if crate::sync::icloud::is_icloud_item(&local_path) {
            let vault = self.name_in_the_list(&local_path);
            self.cannot_connect(crate::tr!(
                "vault_settings.connect.already_there",
                vault = vault
            ));
            cx.notify();
            return;
        }
        let make = move |vault: &Path, bytes: &Arc<Vec<u8>>| {
            let (settings, new_folder) =
                service::publish_icloud_binding(vault, &remote_path, bytes)?;
            Ok(Made {
                settings,
                token: AccessToken::provider_placeholder(),
                new_folder,
            })
        };
        let Some((number, copied)) = self.copy_to_a_cloud(&local_path, make, cx) else {
            return;
        };
        if is_offered {
            self.connect_flow = Some(ConnectFlow::ICloudTransferring {
                message: "Publishing the encrypted vault to iCloud Drive…".into(),
                publishes: Some(number),
            });
        }
        cx.spawn(async move |this, cx| {
            let copied = copied.await;
            let _ = this.update(cx, |state, cx| {
                state.say_what_became_of_the_copy(&local_path, number, copied);
                cx.notify();
            });
        })
        .detach();
    }

    /// It is open, has no sync, and nobody is giving it one right now.
    fn can_get_a_copy(&self, vault: &Path) -> bool {
        self.is_unlocked_path(vault)
            && !self.has_sync_binding_for(vault)
            && self.connects_for() != Some(vault)
            && !self.is_being_connected(vault)
    }

    /// Makes the first copy of the vault at `vault`, for its sync. `make` gets
    /// the file as it is on disk and runs in the background, once everything
    /// before it is written or cleaned up. The settings it returns are stored by
    /// then.
    ///
    /// It takes no turn in `syncs_in_flight`. The vault has no sync yet, so
    /// nothing can go out beside this, and it never writes to the place of the
    /// sync before.
    ///
    /// `None` if nothing was begun: the vault is not open, or has a sync already.
    /// The task has to run to its end.
    pub(crate) fn copy_to_a_cloud(
        &mut self,
        vault: &Path,
        make: impl FnOnce(&Path, &Arc<Vec<u8>>) -> Result<Made, NotCopied> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Option<(CopyNumber, gpui::Task<Copied>)> {
        if !self.can_get_a_copy(vault) {
            return None;
        }
        let session = self.vault_session_id_for(vault)?;
        let reader = self.current_bytes_reader_for_session(vault, session)?;
        let (number, may_begin) = self.a_copy_begins(vault);
        let new_folder = Arc::new(OnceLock::new());
        if let Some(copy) = self.copies.last_mut() {
            copy.new_folder = new_folder.clone();
        }
        cx.notify();
        let gate = self.connect_operations.clone();
        let vault = vault.to_path_buf();
        let task = cx.background_spawn(async move {
            let make = || {
                let PublishedBytes { bytes, key } =
                    reader().map_err(|error| ServiceError::LocalVault(error.to_string()))?;
                let made = make(&vault, &bytes)?;
                if let Some(folder) = made.new_folder {
                    let _ = new_folder.set(folder);
                }
                let binding = SyncBinding {
                    config: made.settings,
                    access_token: made.token,
                };
                Ok((binding, key))
            };
            let is_wanted = || may_begin.load(Ordering::Acquire);
            gate.commit_if(is_wanted, make).await.transpose()
        });
        let copied = cx.spawn(async move |this, cx| {
            let made = task.await;
            let copied = this.update(cx, |state, cx| state.copy_came(number, session, made, cx));
            copied.unwrap_or(Copied::Nothing)
        });
        Some((number, copied))
    }

    pub(in crate::app::state) fn a_copy_begins(
        &mut self,
        vault: &Path,
    ) -> (CopyNumber, Arc<AtomicBool>) {
        let (number, may_begin) = (CopyNumber::next(), Arc::new(AtomicBool::new(true)));
        self.copies.push(CopyOnItsWay {
            number,
            vault: vault.to_path_buf(),
            may_begin: may_begin.clone(),
            new_folder: Arc::default(),
            was_there: None,
            step: Step::Making,
        });
        self.route_sync_status(vault, SyncStatus::Connecting);
        (number, may_begin)
    }

    /// Making the copy `number` is over. `made` has the key of the bytes that
    /// went out, for whoever had the vault open as `session` then: the master
    /// password can have changed since they were read, or just before.
    ///
    /// Everything goes to the vault it is of, wherever that is by now, and never
    /// to the one in front: that one would upload its own bytes over this copy
    /// with its next save.
    pub(in crate::app::state) fn copy_came(
        &mut self,
        number: CopyNumber,
        session: VaultSessionId,
        made: Result<Option<(SyncBinding, KeyNumber)>, NotCopied>,
        cx: &mut Context<Self>,
    ) -> Copied {
        let mut copies = self.copies.iter_mut();
        let Some(copy) = copies.find(|copy| copy.number == number) else {
            return Copied::Nothing;
        };
        let vault = copy.vault.clone();
        let is_wanted = matches!(copy.step, Step::Making);
        let was_there = copy.was_there.as_mut().map(WasThere::take_key);
        cx.notify();
        match made {
            Ok(Some((mut binding, key))) if is_wanted => {
                let is_new = was_there.is_none();
                match was_there {
                    // Nobody has compared the two yet, so there was no exchange.
                    Some(opens_it) => self.is_ready_for(&vault, opens_it),
                    None => self.note_the_first_exchange(&vault, session, &mut binding),
                }
                self.tie_to_the_copy(number, &vault, binding, cx);
                if is_new {
                    self.the_cloud_has(&vault, session, key);
                }
                match self.is_tied_to_the_new(number) {
                    true => Copied::Tied,
                    false => Copied::Nothing,
                }
            }
            Ok(Some((binding, _))) => {
                self.clean_up_the_copy(number, binding.config, cx);
                Copied::Nothing
            }
            Ok(None) => {
                self.no_copy_is_left(number, cx);
                match is_wanted && !self.has_another_copy(&vault) {
                    true => Copied::LockedBefore,
                    false => Copied::Nothing,
                }
            }
            Err(NotCopied::WithoutSignIn { made, .. }) if !is_wanted => {
                self.clean_up_the_copy(number, *made, cx);
                Copied::Nothing
            }
            Err(why @ NotCopied::WithoutSignIn { .. }) => {
                // The settings are there. A locked vault finds them later and
                // says the same. An open one is as after any other tie, and syncs
                // with the next sign-in.
                if let Some(opens_it) = was_there {
                    self.is_ready_for(&vault, opens_it);
                }
                self.copies.retain(|copy| copy.number != number);
                self.route_sync_status(&vault, SyncStatus::Reconnect { detail: None });
                Copied::Not(why)
            }
            Err(why) => {
                self.no_copy_is_left(number, cx);
                // Whoever gave it up only has to hear of what is there now.
                match is_wanted || why.leaves_something() {
                    true => Copied::Not(why),
                    false => Copied::Nothing,
                }
            }
        }
    }

    /// The copy was made of a file of this vault, and only the vault knows what
    /// it was like then.
    fn note_the_first_exchange(
        &self,
        vault: &Path,
        session: VaultSessionId,
        binding: &mut SyncBinding,
    ) {
        let document = self.document_for_session(vault, session);
        let file = binding.config.uploaded_local_revision.as_deref();
        let at = document
            .zip(file)
            .and_then(|(document, file)| document.time_of_file(file));
        if at.is_some() {
            binding.config.last_exchange = LastExchange::at(at);
            // Best effort: without it more is asked.
            let _ = crate::sync::config::save(&binding.config);
        }
    }

    /// The first sync begins at once and for everybody, also for whoever has
    /// closed the window: somebody can have saved while the copy was being made.
    fn tie_to_the_copy(
        &mut self,
        number: CopyNumber,
        vault: &Path,
        binding: SyncBinding,
        cx: &mut Context<Self>,
    ) {
        let settings = Box::new(binding.config.clone());
        if !self.rebind_sync(vault, binding) {
            // It is locked.
            self.copies.retain(|copy| copy.number != number);
            return;
        }
        for copy in &mut self.copies {
            if copy.number == number {
                copy.step = Step::Tied(settings);
                break;
            }
        }
        // Idle, not Synced: this wrote the file, but no revision check has run
        // for this session yet.
        self.route_sync_status(vault, SyncStatus::Idle);
        self.sync_now_for_path(vault, cx);
    }

    pub(in crate::app::state) fn is_being_copied(&self, vault: &Path) -> bool {
        let mut copies = self.copies.iter();
        copies.any(|copy| copy.vault == vault && matches!(copy.step, Step::Making))
    }

    /// Whether the vault is tied to the copy `number`, and its first sync has not
    /// worked yet.
    pub(crate) fn is_tied_to_the_new(&self, number: CopyNumber) -> bool {
        let mut copies = self.copies.iter();
        copies.any(|copy| copy.number == number && copy.is_tied())
    }

    /// Whether another Mac has changed the copy `number`. Then "Cancel" does not
    /// take it away any more.
    pub(crate) fn is_in_use(&self, number: CopyNumber) -> bool {
        let mut copies = self.copies.iter();
        copies.any(|copy| copy.number == number && matches!(copy.step, Step::InUse))
    }

    /// The copy of `vault` has a change of another Mac, which comes into the vault
    /// next. This has to be said before that: afterwards nobody can tell their
    /// change from what the vault has sent itself.
    pub(in crate::app::state) fn their_change_comes(
        &mut self,
        vault: &Path,
        cx: &mut Context<Self>,
    ) {
        for copy in &mut self.copies {
            if copy.vault == vault && copy.is_tied() && copy.was_there.is_none() {
                copy.step = Step::InUse;
                cx.notify();
            }
        }
    }

    /// Whether the settings on disk, if there are any, can go again: the copy is
    /// still being made or is being taken back, or the vault is being
    /// disconnected. The end of that says what the vault has.
    pub(in crate::app::state) fn settings_are_in_doubt(&self, vault: &Path) -> bool {
        let mut copies = self.copies.iter();
        copies.any(|copy| copy.vault == vault && !copy.is_tied())
            || self.being_disconnected.iter().any(|path| path == vault)
    }

    /// The next copy is on its way, or one from before is still there because it
    /// could not go.
    pub(crate) fn has_another_copy(&self, vault: &Path) -> bool {
        self.is_being_copied(vault)
            || !self.settings_are_in_doubt(vault) && !self.has_no_settings(vault)
    }

    /// No settings are on disk, or they are about to go.
    fn has_no_settings(&self, vault: &Path) -> bool {
        self.being_disconnected.iter().any(|path| path == vault)
            || known_to_have_no_sync_config(crate::sync::config::config_path_for(vault))
    }

    /// The vault whose first copy is being made for the dialog. Once that is
    /// there, the dialog only has to close.
    pub(super) fn copied_in_the_dialog(&self) -> Option<&Path> {
        let copy = self.copy_in_the_dialog()?;
        matches!(copy.step, Step::Making).then_some(&*copy.vault)
    }

    fn copy_in_the_dialog(&self) -> Option<&CopyOnItsWay> {
        let Some(ConnectFlow::ICloudTransferring { publishes, .. }) = &self.connect_flow else {
            return None;
        };
        let number = (*publishes)?;
        self.copies.iter().find(|copy| copy.number == number)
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

    /// Nobody can cancel the copy of `vault` any more: a sync has worked.
    pub(in crate::app::state) fn the_first_sync_has_worked(&mut self, vault: &Path) {
        let mut copies = self.copies.iter();
        let tied = copies.find(|copy| copy.vault == vault && copy.is_tied());
        if let Some((number, there)) = tied.and_then(|it| Some((it.number, it.was_there.as_ref()?)))
        {
            self.brought = Some((number, there.came()));
        }
        self.copies
            .retain(|copy| copy.vault != vault || !copy.is_tied());
    }

    /// Everything is locked. What is being made goes on, and nothing else begins.
    /// The window of a copy that is there closes, so nobody can cancel that any
    /// more, and it is one like any other.
    pub(in crate::app::state) fn no_copy_begins_any_more(&mut self) {
        self.copies.retain(|copy| !copy.is_tied());
        for copy in &mut self.copies {
            copy.may_begin.store(false, Ordering::Release);
            copy.was_there.as_mut().map(WasThere::take_key);
        }
    }

    // Nobody wants it any more.

    /// Somebody cancels the first copy `number`. It goes again as soon as it is
    /// made, or at once if it is there. The vault has no sync then, as before.
    /// After the first sync, and once another Mac has changed it, this changes
    /// nothing.
    pub(crate) fn cancel_the_copy(&mut self, number: CopyNumber, cx: &mut Context<Self>) {
        self.give_up_the_copy(number, Why::Cancelled, cx);
    }

    /// Whoever closes the dialog of a copy cancels it.
    pub(in crate::app::state) fn cancel_the_copy_in_the_dialog(&mut self, cx: &mut Context<Self>) {
        if let Some(copy) = self.copy_in_the_dialog() {
            self.cancel_the_copy(copy.number, cx);
        }
    }

    /// The vault at `vault` is being disconnected. That deletes the settings.
    pub(super) fn disconnect_the_copy(&mut self, vault: &Path, cx: &mut Context<Self>) {
        // One that is there is a copy like any other.
        self.copies
            .retain(|copy| copy.vault != vault || !copy.is_tied());
        let copies = self.copies.iter().filter(|copy| copy.vault == vault);
        let on_their_way: Vec<CopyNumber> = copies.map(|copy| copy.number).collect();
        for number in on_their_way {
            self.give_up_the_copy(number, Why::Disconnected, cx);
        }
    }

    fn give_up_the_copy(&mut self, number: CopyNumber, why: Why, cx: &mut Context<Self>) {
        let mut copies = self.copies.iter_mut();
        let Some(copy) = copies.find(|copy| copy.number == number) else {
            return;
        };
        if matches!(copy.step, Step::GivenUp(..) | Step::InUse) {
            return;
        }
        copy.may_begin.store(false, Ordering::Release);
        let vault = copy.vault.clone();
        let place = self.connect_operations.reserve_cleanup();
        let before = std::mem::replace(&mut copy.step, Step::GivenUp(why, Some(place)));
        if let Step::Tied(made) = before {
            self.unbind(&vault);
            self.clean_up_the_copy(number, *made, cx);
        } else if matches!(self.sync_status_for(&vault), Some(SyncStatus::Connecting)) {
            self.route_sync_status(&vault, SyncStatus::Disconnected);
        }
        cx.notify();
    }

    /// Undoes `made`, the copy `number` that nobody wants any more. If that does
    /// not work, or somebody has used the copy already, the vault goes on syncing
    /// with it. A notice says so, or where a copy is that was left.
    fn clean_up_the_copy(&mut self, number: CopyNumber, made: SyncConfig, cx: &mut Context<Self>) {
        let mut copies = self.copies.iter_mut();
        let Some(copy) = copies.find(|copy| copy.number == number) else {
            return;
        };
        let new_folder = copy.new_folder.clone();
        let Step::GivenUp(why, place) = &mut copy.step else {
            return;
        };
        let Some(place) = place.take() else {
            return;
        };
        let was_there = copy.was_there.is_some();
        let is_in_icloud = made.provider == SyncProvider::ICloudDrive;
        let goes = *why == Why::Cancelled && is_in_icloud && !was_there;
        let vault = made.local_path.clone();
        let left = cx.background_spawn(async move {
            place.run(|| match goes {
                true => take_back(&made, new_folder.get()),
                false => leave(&made),
            })
        });
        cx.spawn(async move |this, cx| {
            let left = left.await;
            let _ = this.update(cx, |state, cx| {
                // Nobody has made that one, so nobody asks where it is.
                let as_before = |left: &Left| was_there && matches!(left, Left::AsPlanned(_));
                if let Some(left) = left.filter(|left| !as_before(left)) {
                    let left = match left {
                        // Somebody has disconnected it by now.
                        Left::Tied(place) if state.has_no_settings(&vault) => Left::Copy(place),
                        left => left,
                    };
                    let name = state.name_in_the_list(&vault);
                    let (says, about) = left.says(vault, &name);
                    state.leave_notice(says, about);
                }
                state.no_copy_is_left(number, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Nothing more comes of the copy `number`.
    fn no_copy_is_left(&mut self, number: CopyNumber, cx: &mut Context<Self>) {
        let Some(at) = self.copies.iter().position(|copy| copy.number == number) else {
            return;
        };
        let vault = self.copies.remove(at).vault;
        self.a_doubt_is_over(&vault, cx);
        if let Some(session) = self.vault_session_id_for(&vault) {
            self.no_copy_came_about(&vault, session);
        }
    }

    // The old dialog.

    /// The dialog is its own only while it is about the copy `number`. It can be
    /// closed by now, be about something else, or never have been there.
    pub(in crate::app::state) fn say_what_became_of_the_copy(
        &mut self,
        vault: &Path,
        number: CopyNumber,
        copied: Copied,
    ) {
        // It is over, also if another vault is in front by now. The screen
        // goes with it, and nothing else that is open there.
        let is_shown = matches!(
            self.connect_flow,
            Some(ConnectFlow::ICloudTransferring { publishes, .. }) if publishes == Some(number)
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
                true => self.connecting_failed(says),
                false => self.leave_pending_notice(says),
            }
            return;
        }
        if matches!(copied, Copied::LockedBefore) {
            self.say_that_a_lock_came_first(vault, "iCloud Drive");
        }
        if is_shown {
            self.connect_flow = None;
            if matches!(self.overlay, Overlay::Connect) {
                self.overlay = Overlay::None;
            }
        }
    }

    /// For [`Copied::LockedBefore`].
    pub(crate) fn say_that_a_lock_came_first(&mut self, vault: &Path, cloud: &str) {
        let vault = self.name_in_the_list(vault);
        self.leave_pending_notice(crate::tr!(
            "vault_settings.connect.locked_before",
            vault = vault,
            cloud = cloud
        ));
    }
}

/// What is left of a copy that nobody wants any more, if somebody has to know.
enum Left {
    /// It was to go, and it and its settings are still there.
    Tied(String),
    /// It was to go. The vault does not lead to it.
    Copy(String),
    /// It was to stay, at this address or path.
    AsPlanned(String),
    Sync(StillConnected),
}

/// Deletes the copy, the settings that lead to it, and the folder if that was new.
fn take_back(made: &SyncConfig, new_folder: Option<&PathBuf>) -> Option<Left> {
    let take_back = || service::take_back_from_icloud(made);
    match crate::sync::lock::retrying(take_back, NotCopied::is_busy) {
        Ok(()) => {
            if let Some(folder) = new_folder {
                crate::sync::icloud::remove_if_empty(folder);
            }
            None
        }
        Err(NotCopied::CopyStays { place, .. }) => Some(Left::Copy(place)),
        Err(_) => Some(Left::Tied(made.remote_url.clone())),
    }
}

/// Deletes only the settings and the sign-in.
fn leave(made: &SyncConfig) -> Option<Left> {
    let leave = || service::leave_the_copy(made);
    match crate::sync::lock::retrying(leave, StillConnected::is_busy) {
        Ok(()) => Some(Left::AsPlanned(made.remote_url.clone())),
        Err(why) => Some(Left::Sync(why)),
    }
}

impl Left {
    fn says(&self, target: PathBuf, vault: &str) -> (gpui::SharedString, About) {
        match self {
            Self::Tied(_) => {
                let says = crate::tr!("vault_settings.connect.stays", vault = vault);
                (says, About::Nothing)
            }
            Self::Copy(place) => {
                let lies = where_it_is(place);
                let says = crate::tr!("vault_settings.connect.left", vault = vault, place = lies);
                (says, about_the_copy(place))
            }
            Self::AsPlanned(place) => {
                let lies = where_it_is(place);
                let says = crate::tr!(
                    "vault_settings.connect.arrived",
                    vault = vault,
                    place = lies
                );
                (says, about_the_copy(place))
            }
            Self::Sync(why) => says(why, target, vault),
        }
    }
}
