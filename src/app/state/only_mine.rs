//! Whether somebody else gets to the file in OneDrive that a vault syncs with.
//!
//! Microsoft is asked once for each unlock and each connection, after the first sync
//! or look that works. The answer is kept with the settings of the sync, so that a
//! private vault does not look like a shared one until it comes. What one person
//! decides for everybody is written into the vault only after an answer of this
//! session, see [`AppState::hide_notice`].
//!
//! The tests are with those of `may_only_read`, which have the Macs and the file.

use super::*;
use crate::sync::config::SyncProvider;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// The question is on its way.
    Asked,
    /// The look at the file has said that it is shared.
    SeenShared,
    Known,
}

impl AppState {
    fn access(&self, target: &Path) -> Option<Access> {
        let session = self.sync_session_for(target)?;
        let (of, access) = self.who_gets_to_it.get(target)?;
        (*of == session).then_some(*access)
    }

    /// Whether Microsoft has answered that since the vault was unlocked.
    pub(super) fn knows_who_gets_to_it(&self, target: &Path) -> bool {
        self.access(target) == Some(Access::Known)
    }

    /// Asks if nobody has yet. Nothing waits for the answer, and without one the
    /// next sync or look that works asks again.
    pub(super) fn ask_who_gets_to_it(&mut self, target: &Path, cx: &mut Context<Self>) {
        if self.access(target).is_some() {
            return;
        }
        let Some(session) = self.sync_session_for(target) else {
            return;
        };
        let bound = self.snapshot_sync_inputs_for_session(target, session.vault);
        let Some((config, token)) = bound else {
            return;
        };
        if config.provider != SyncProvider::SharePoint {
            return;
        }
        let target = target.to_path_buf();
        self.who_gets_to_it
            .insert(target.clone(), (session, Access::Asked));
        let answer = cx.background_spawn(async move {
            crate::sync::graph::who_else::is_only_mine(&config.drive_id, &config.item_id, &token)
        });
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |state, cx| {
                // Meanwhile a look can have said it, or it is another session.
                if state.who_gets_to_it.get(&target) != Some(&(session, Access::Asked)) {
                    return;
                }
                match answer {
                    Ok(only_mine) => {
                        state.note_who_gets_to_it(&target, session, Access::Known, only_mine, cx);
                    }
                    Err(_) => {
                        state.who_gets_to_it.remove(&target);
                    }
                }
            });
        })
        .detach();
    }

    /// What the look at the file says about it.
    pub(super) fn sees_who_gets_to_it(
        &mut self,
        target: &Path,
        session: SyncSession,
        is_shared: bool,
        cx: &mut Context<Self>,
    ) {
        if is_shared {
            self.note_who_gets_to_it(target, session, Access::SeenShared, false, cx);
            return;
        }
        match self.access(target) {
            // No longer. The list says whether that leaves anybody.
            Some(Access::SeenShared) => {
                self.who_gets_to_it.remove(target);
            }
            // Still the owner alone, and what has come since is from another Mac.
            Some(Access::Known) if !self.is_shared(target) => {
                self.hold_own_marks(target, session.vault);
            }
            _ => {}
        }
    }

    /// Notes what is marked in a private vault. If it turns out to be shared, these
    /// are the marks of its owner. One that somebody else has set comes with a merge
    /// before Microsoft is asked, and is not among them.
    pub(super) fn hold_own_marks(&mut self, target: &Path, vault: VaultSessionId) {
        if let Some(marked) = self.marked_entries(OpenVaultId(vault)) {
            self.own_marks.insert(target.to_path_buf(), (vault, marked));
        }
    }

    fn note_who_gets_to_it(
        &mut self,
        target: &Path,
        session: SyncSession,
        access: Access,
        only_mine: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.sync_session_is_current(target, session) {
            return;
        }
        self.who_gets_to_it
            .insert(target.to_path_buf(), (session, access));
        let mut changed = None;
        self.with_sync_binding_mut_for_session(target, session, |binding| {
            if binding.config.only_mine != only_mine {
                binding.config.only_mine = only_mine;
                changed = Some(binding.config.clone());
            }
        });
        if only_mine {
            self.hold_own_marks(target, session.vault);
        } else {
            self.take_over_marks(target, session.vault);
        }
        if let Some(config) = changed {
            // Best effort: it is asked again after the next unlock.
            let _ = crate::sync::config::save(&config);
            cx.notify();
        }
    }
}
