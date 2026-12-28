//! Whether somebody else gets to the file in OneDrive that a vault syncs with, and
//! whose marks are in it.
//!
//! Microsoft is asked once for each unlock and each connection, after the first sync
//! or look that works. The answer is kept with the settings of the sync, so that a
//! private vault does not look like a shared one until it comes. What one person
//! decides for everybody is written into the vault only after an answer of this
//! session, see [`AppState::hide_notice`].
//!
//! A mark in a private vault hides the notices of an entry for its owner. One that
//! comes in with a merge can be from somebody who has got to the file meanwhile. So
//! Microsoft is asked once more, and it counts if nobody else gets to the file after
//! all. Which marks count is kept in the notes about the vault, and a new one shows
//! its notices until then.
//!
//! The tests are with those of `may_only_read`, which have the Macs and the file.

use std::collections::BTreeSet;

use gpui::Task;

use super::*;
use crate::sync::config::SyncProvider;

#[derive(Debug)]
pub(super) enum Access {
    /// The question is on its way. `marked` are the entries that were marked before,
    /// and the answer is about nothing that has come since. It never arrives once
    /// this is gone.
    Asked {
        marked: BTreeSet<String>,
        _answer: Task<()>,
    },
    /// The look at the file has said that it is shared.
    SeenShared,
    /// The answer. `marked` are the entries it was about.
    Known { marked: BTreeSet<String> },
}

impl AppState {
    fn access(&self, target: &Path) -> Option<&Access> {
        let session = self.sync_session_for(target)?;
        let (of, access) = self.who_gets_to_it.get(target)?;
        (*of == session).then_some(access)
    }

    /// Whether Microsoft has answered that since the vault was unlocked.
    pub(super) fn knows_who_gets_to_it(&self, target: &Path) -> bool {
        matches!(self.access(target), Some(Access::Known { .. }))
    }

    /// The same, for a vault that others get to: the look at the file or the answer has
    /// said so. An answer that nobody does is kept with the settings of the sync.
    pub(super) fn has_seen_others(&self, target: &Path) -> bool {
        let access = self.access(target);
        matches!(access, Some(Access::SeenShared | Access::Known { .. }))
    }

    /// Asks if nobody has yet, or if a mark has come in since. Nothing waits for the
    /// answer, and without one the next sync or look that works asks again.
    pub(super) fn ask_who_gets_to_it(&mut self, target: &Path, cx: &mut Context<Self>) {
        let Some(session) = self.sync_session_for(target) else {
            return;
        };
        match self.access(target) {
            None => {}
            Some(Access::Known { marked })
                if self.has_a_mark_in_doubt(target, session.vault, marked) => {}
            Some(_) => return,
        }
        let bound = self.snapshot_sync_inputs_for_session(target, session.vault);
        let Some((config, token)) = bound else {
            return;
        };
        if config.provider != SyncProvider::SharePoint {
            return;
        }
        let marked = self.marked_entries(target, session.vault);
        let answer = cx.background_spawn(async move {
            crate::sync::graph::who_else::is_only_mine(&config.drive_id, &config.item_id, &token)
        });
        let path = target.to_path_buf();
        let answer = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let _ = this.update(cx, |state, cx| {
                // `_answer` stays to the end of this, because it is what runs here.
                let asked = state.who_gets_to_it.remove(&path);
                let Some((_, Access::Asked { marked, _answer })) = asked else {
                    return;
                };
                match answer.map_err(ServiceError::Graph) {
                    Ok(only_mine) => {
                        let known = Access::Known { marked };
                        state.note_who_gets_to_it(&path, session, known, only_mine, cx);
                    }
                    Err(error) => state.waits_if_asked_to(&path, session, &error),
                }
            });
        });
        let asked = Access::Asked {
            marked: marked.unwrap_or_default(),
            _answer: answer,
        };
        self.who_gets_to_it
            .insert(target.to_path_buf(), (session, asked));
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
        // No longer. The list says whether that leaves anybody.
        if matches!(self.access(target), Some(Access::SeenShared)) {
            self.who_gets_to_it.remove(target);
        }
    }

    /// A merge is about to come into the vault, or has. A mark that is gone by now is
    /// not the owner's any more: if it comes back, somebody else can have set it.
    pub(super) fn forget_lost_marks(&mut self, target: &Path, vault: VaultSessionId) {
        let Some(marked) = self.marked_entries(target, vault) else {
            return;
        };
        if let Some((_, access)) = self.who_gets_to_it.get_mut(target)
            && let Access::Asked { marked: then, .. } | Access::Known { marked: then } = access
        {
            then.retain(|entry| marked.contains(entry));
        }
        self.keep_only_marks_that_are_there(target, vault);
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
        let shown = self.health_stamp();
        if let Access::Known { marked } = &access
            && only_mine
        {
            self.keep_own_marks(target, session.vault, marked);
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
        if !only_mine {
            self.take_over_marks(target, session.vault);
        }
        if let Some(config) = &changed {
            // Best effort: it is asked again after the next unlock.
            let _ = crate::sync::config::note_who_gets_to_it(config);
        }
        if changed.is_some() || self.health_stamp() != shown {
            cx.notify();
        }
    }
}
