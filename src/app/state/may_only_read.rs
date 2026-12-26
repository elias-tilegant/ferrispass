//! A vault somebody else has shared for reading only.
//!
//! What others change still comes in. What is changed here stays on this Mac, and
//! a merge does not send it. After an upload that was refused, the next one goes
//! out only when somebody causes it: with a save, "Sync now", a new sign-in, or the
//! next unlock. Whether there is something to send is not kept here.
//! [`AppState::local_is_ahead_of_the_cloud`] knows that from the file.

use super::*;
use crate::sync::graph::GraphError;

/// What the merge has to hand of the file in the cloud.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Look {
    IfItChanged,
    /// After an upload that was refused. The file here can hold something of its
    /// own, or be another file with the same in it.
    AtAllOfIt {
        may_ask: bool,
    },
}

impl AppState {
    /// Whether an upload has been refused since somebody caused one, because the
    /// account may not change the file.
    pub(super) fn may_only_read(&self, target: &Path, session: SyncSession) -> bool {
        self.may_only_read.get(target) == Some(&session)
    }

    /// Whether what somebody saves in this vault gets to nobody else, as far as the
    /// last upload has said.
    pub fn stays_on_this_mac(&self, path: &Path) -> bool {
        let session = self.sync_session_for(path);
        session.is_some_and(|session| self.may_only_read(path, session))
    }

    /// The upload was refused for the permission. Changes of others can be there
    /// all the same.
    pub(super) fn is_refused(
        &mut self,
        target: &Path,
        session: SyncSession,
        why: GraphError,
        may_ask: bool,
        cx: &mut Context<Self>,
    ) {
        self.may_only_read.insert(target.to_path_buf(), session);
        // Whoever says no does not ask to wait any more, and the look counts.
        self.clear_sync_backoff(target);
        let status = self.note_sync_failure(target, ServiceError::MayNotChange(why));
        self.apply_sync_status_for_session(target, session, status, cx);
        self.is_answered(target, cx);
        self.look_there(target, session, Look::AtAllOfIt { may_ask }, cx);
    }

    /// Whether the interval only looks at the copy of this vault, and does not send
    /// the file again after a sync that failed. Nobody gets anything out of a whole
    /// file sent to a place that does not take it.
    pub(super) fn only_looks(&self, target: &Path, session: SyncSession) -> bool {
        let is_shut = matches!(
            self.sync_failures.get(target),
            Some(SyncFailure::NoAccess | SyncFailure::FileGone)
        );
        is_shut || self.may_only_read(target, session)
    }

    /// Whether what a look in the background has found still counts. Not after
    /// somebody has started a sync, nor if that has ended with Microsoft asking to
    /// wait.
    pub(super) fn takes_a_look(&self, target: &Path, session: SyncSession) -> bool {
        if self.sync_is_backing_off(target) {
            return false;
        }
        match self.sync_activity_for(target) {
            Some(SyncActivity::Resting) => true,
            Some(SyncActivity::Failed | SyncActivity::Waiting) => {
                self.only_looks(target, session) || self.waits_for_somebody(target)
            }
            _ => false,
        }
    }

    /// Whether the copy there raises a question that nobody has answered yet.
    pub(super) fn waits_for_somebody(&self, target: &Path) -> bool {
        self.deferred_conflicts.contains_key(target) || self.questioned_revision(target).is_some()
    }

    /// The account gets to the file. If it did not before, somebody has given it a
    /// permission, and that can be the one to change it as well. Returns whether
    /// what was found still counts.
    pub(super) fn a_look_worked(&mut self, target: &Path, session: SyncSession) -> bool {
        let counts = self.takes_a_look(target, session);
        self.gone_once.remove(target);
        let was = self.sync_failures.get(target).copied();
        if was == Some(SyncFailure::NoAccess) {
            self.may_only_read.remove(target);
        }
        if matches!(was, Some(SyncFailure::NoAccess | SyncFailure::FileGone)) {
            self.sync_failures.remove(target);
        }
        counts
    }

    /// A look in the background did not work. Most of the time nobody hears of it,
    /// and the next one works. But a permission that was taken away stays away, and
    /// so does a file that is not there twice. OneDrive also says that for a moment
    /// while somebody replaces the file.
    pub(super) fn a_look_failed(
        &mut self,
        target: &Path,
        session: SyncSession,
        error: ServiceError,
        cx: &mut Context<Self>,
    ) {
        let stays = match SyncFailure::of(&error) {
            SyncFailure::NoAccess => true,
            SyncFailure::FileGone => {
                self.gone_once.insert(target.to_path_buf(), session) == Some(session)
            }
            _ => false,
        };
        self.waits_if_asked_to(target, session, &error);
        if stays && self.takes_a_look(target, session) {
            // A question that waits comes back with the file.
            self.deferred_conflicts.remove(target);
            let status = self.note_sync_failure(target, error);
            self.apply_sync_status_for_session(target, session, status, cx);
        }
    }

    /// Something in the background did not work. If that was because Microsoft wants
    /// us to wait, the interval does.
    pub(super) fn waits_if_asked_to(
        &mut self,
        target: &Path,
        session: SyncSession,
        error: &ServiceError,
    ) {
        if let Some(wait) = error.throttle_retry_after()
            && self.sync_session_is_current(target, session)
        {
            self.record_sync_throttle(target, wait);
        }
    }

    /// The file there is the one this vault has merged last.
    pub(super) fn nothing_new_there(
        &mut self,
        target: &Path,
        session: SyncSession,
        cx: &mut Context<Self>,
    ) {
        let bound = self.snapshot_sync_inputs_for_session(target, session.vault);
        match bound.map_or(Some(false), |(config, _)| self.is_ahead(target, &config)) {
            Some(false) => self.is_synced(target, session, 0, cx),
            Some(true) if self.may_only_read(target, session) => {
                self.keeps_its_changes(target, session, cx);
            }
            Some(true) => self.sync_now_for_path_inner(target, session, false, None, cx),
            None => self.next_look_says_it(target, session, cx),
        }
    }

    /// Whether something in the file here was not sent. `None` if nobody can say right
    /// now: it cannot be read, or a save runs. That one can have written the file
    /// already, and whether it has to be sent is noted at the end.
    pub(super) fn is_ahead(&self, target: &Path, config: &SyncConfig) -> Option<bool> {
        let sent = config.uploaded_local_revision.as_deref();
        if sent.is_some_and(|name| !name.is_empty()) && self.saves_in_flight.contains_key(target) {
            return None;
        }
        Self::file_is_ahead(target, config)
    }

    /// What the vault says about its sync stays as it is. But a sync that was started
    /// ends, and so does a reason that no longer holds.
    fn next_look_says_it(&mut self, target: &Path, session: SyncSession, cx: &mut Context<Self>) {
        let still_holds = match self.sync_activity_for(target) {
            Some(SyncActivity::Failed) => {
                self.sync_failures.get(target) == Some(&SyncFailure::MayNotChange)
            }
            activity => activity != Some(SyncActivity::Busy),
        };
        if !still_holds {
            self.apply_sync_status_for_session(target, session, SyncStatus::Idle, cx);
        }
    }

    /// The file on this Mac holds everything the one there has at `there`, and that
    /// one takes nothing. `same` is the file here if it holds no more than that.
    pub(super) fn has_all_that_is_there(
        &mut self,
        target: &Path,
        session: SyncSession,
        there: String,
        same: Option<String>,
        cx: &mut Context<Self>,
    ) {
        // With something of its own here the two are not the same now, and a change
        // from before this look would count as one that the others have.
        let document = self.document_for_session(target, session.vault);
        let both = document.zip(same.as_deref());
        let at = both.and_then(|(document, file)| document.time_of_copy(&there, file));
        let mut updated = None;
        self.with_sync_binding_mut_for_session(target, session, |binding| {
            binding.config.last_etag = there;
            // An empty name fits no file. What was sent before may not stay: an
            // older one can lie there now.
            binding.config.uploaded_local_revision = Some(same.unwrap_or_default());
            binding.config.last_exchange = LastExchange::at(at);
            updated = Some(binding.config.clone());
        });
        if let Some(config) = updated {
            // Best effort: otherwise the next look finds the same once more.
            let _ = crate::sync::config::save(&config);
            // This can be the very copy from before. Then the settings keep what was
            // open about it.
            self.note_what_is_open(target, session);
        }
        self.nothing_new_there(target, session, cx);
    }

    /// The file this Mac has written last, if the vault is in it as it is open. While
    /// a save runs nobody can say: the file can have the next state by then, or a new
    /// password, and the vault hears of it at the end.
    pub(super) fn revision_of_the_vault(
        &self,
        target: &Path,
        vault: VaultSessionId,
    ) -> Option<String> {
        let document = self.document_for_session(target, vault)?;
        let is_known = document.is_in_file() && !self.saves_in_flight.contains_key(target);
        is_known.then(|| document.own_revision()).flatten()
    }

    /// The same, if no other program has written the file since.
    pub(super) fn revision_of_the_file(
        &self,
        target: &Path,
        vault: VaultSessionId,
    ) -> Option<String> {
        let own = self.revision_of_the_vault(target, vault)?;
        let now = crate::sync::config::local_revision(&std::fs::read(target).ok()?);
        (now == own).then_some(own)
    }

    /// The sync has failed, and only `message` knows why. That takes the place of
    /// the reason from before.
    pub(super) fn fails_with(
        &mut self,
        target: &Path,
        session: SyncSession,
        message: String,
        cx: &mut Context<Self>,
    ) {
        if self.sync_session_is_current(target, session) {
            self.sync_failures.remove(target);
        }
        self.apply_sync_status_for_session(target, session, SyncStatus::Failed(message), cx);
    }

    fn keeps_its_changes(&mut self, target: &Path, session: SyncSession, cx: &mut Context<Self>) {
        self.is_answered(target, cx);
        if self.sync_failures.get(target) == Some(&SyncFailure::MayNotChange) {
            return;
        }
        let status = crate::tr!("vault_settings.sync.only_here").to_string();
        self.sync_failures
            .insert(target.to_path_buf(), SyncFailure::MayNotChange);
        self.apply_sync_status_for_session(target, session, SyncStatus::Failed(status), cx);
    }
}

#[cfg(test)]
mod tests;
