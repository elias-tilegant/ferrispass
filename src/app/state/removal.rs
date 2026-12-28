//! Taking a vault off the list, with everything FerrisPass has stored for it.
//!
//! The file stays. What goes is the master password in the login keychain,
//! the settings of its sync, the Microsoft sign-in if no other vault needs it,
//! and what the page Security keeps about the vault on this Mac. The keychain
//! comes first: as long as a password is in it, the vault stays in the list,
//! because that is where Touch ID can be turned off. The notes come last, once
//! nothing else can keep the vault here.

use gpui::{App, SharedString};

use super::read::VaultSession;
use super::*;
use crate::domain::ByName;
use crate::sync::service::StillConnected;

/// What FerrisPass has stored for a vault besides its place in the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoredForVault {
    /// Its master password, in the login keychain.
    pub touch_id: bool,
    /// The settings of its sync.
    pub sync: bool,
    /// Which notices of the page Security are hidden on this Mac.
    pub hidden_notices: bool,
}

/// What a removal has ended of a vault that is still in the list.
fn what_is_off(sync: bool, touch_id: bool) -> Option<SharedString> {
    match (sync, touch_id) {
        (true, true) => Some(crate::tr!("vault_settings.remove.both_are_off")),
        (true, false) => Some(crate::tr!("vault_settings.remove.sync_is_off")),
        (false, true) => Some(crate::tr!("vault_settings.remove.touch_id_is_off")),
        (false, false) => None,
    }
}

fn in_a_row(sentences: [Option<SharedString>; 2]) -> String {
    let there: Vec<SharedString> = sentences.into_iter().flatten().collect();
    there.join(" ")
}

type AsksTheForm = dyn Fn(&App) -> Option<VaultSession>;

/// Which vault the form is of that has something in it nobody has saved.
pub(super) struct UnsavedForm(Rc<AsksTheForm>);

impl std::fmt::Debug for UnsavedForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UnsavedForm")
    }
}

/// Why a vault was not removed. Nothing has changed then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalRefused {
    /// Something in it is not in its file: a form is open on it, or a save has
    /// failed.
    Unsaved,
    /// A save of it runs or waits for its turn.
    StillSaving,
    /// It is locked, and its last changes did not get into its file. The lock
    /// screen has the ways out.
    UnsavedBehindTheLock,
    /// It is locked, and an entry waits for the unlock with what somebody typed.
    DraftWaits,
    /// Another vault is being connected.
    AnotherConnects,
    /// macOS did not delete the master password from the login keychain.
    TouchIdStays,
}

/// Another vault is being connected, and ending a sync would end that too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnotherConnects;

/// What becomes of the Microsoft sign-in when a vault is no longer synced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInAfterwards {
    /// There is none: the vault does not sync, or with iCloud Drive.
    NotUsed,
    /// It is deleted on this Mac.
    Deleted,
    /// These vaults sync with the same account, so it stays.
    NeededBy(Vec<PathBuf>),
    /// The sync settings of the other vaults could not be read.
    Unknown,
}

impl AppState {
    /// What [`Self::remove_vault`] would delete for the vault at `target`. It
    /// looks for a file, so not for every frame.
    pub fn stored_for(&self, target: &Path) -> StoredForVault {
        StoredForVault {
            touch_id: self.uses_touch_id(target),
            sync: self.has_sync_binding_for(target) || crate::sync::config::is_on_record(target),
            hidden_notices: self.hides_notices_of(target),
        }
    }

    /// What [`Self::disconnect_sync_for`] would do with the Microsoft sign-in
    /// of the vault at `target`. It reads files, so not for every frame.
    pub fn sign_in_after_disconnect(&self, target: &Path) -> SignInAfterwards {
        match crate::sync::sign_in::still_needed_by(target) {
            Ok(None) => SignInAfterwards::NotUsed,
            Ok(Some(vaults)) if vaults.is_empty() => SignInAfterwards::Deleted,
            Ok(Some(mut vaults)) => {
                // As the question names them.
                vaults.sort_by_cached_key(|path| {
                    (ByName::of(&self.name_in_the_list(path)), path.clone())
                });
                SignInAfterwards::NeededBy(vaults)
            }
            Err(_) => SignInAfterwards::Unknown,
        }
    }

    /// Takes the vault at `target` off the list, with its Touch ID and its
    /// sync. An unlocked one is locked with it, and only that one.
    ///
    /// The settings of a sync go in the background, and the vault leaves the
    /// list with them. If they or the notes about it stay, so does the vault,
    /// and a notice says so.
    pub fn remove_vault(
        &mut self,
        target: &Path,
        cx: &mut Context<Self>,
    ) -> Result<(), RemovalRefused> {
        if let Some(why) = self.what_holds_up_removal(target, cx) {
            return Err(why);
        }
        let used_touch_id = self.uses_touch_id(target);
        if !self.forget_enrollment(target) {
            return Err(RemovalRefused::TouchIdStays);
        }
        let was_synced = self.stored_for(target).sync;
        // Also for one without a sync that anybody knows of: it can have been
        // locked while its connection was being written.
        let sync_data_is_gone = self.end_sync_of(target, cx);
        self.being_removed.push(target.to_path_buf());
        self.vault_is_settled(target);
        self.close_vault(target);
        self.password_changes.remove(target);
        cx.notify();
        let target = target.to_path_buf();
        cx.spawn(async move |this, cx| {
            let failure = sync_data_is_gone.await;
            let _ = this.update(cx, |state, cx| {
                state.being_removed.retain(|path| *path != target);
                let is_opening = matches!(
                    &state.vault,
                    VaultStatus::Opening { path } if *path == target
                );
                let is_wanted = is_opening || state.vault_session_id_for(&target).is_some();
                let touch_id_is_off = used_touch_id && !state.uses_touch_id(&target);
                if let Some(why) = failure {
                    let vault = state.name_in_the_list(&target);
                    let not_now = crate::tr!("vault_settings.remove.not_now", vault = vault);
                    let off = what_is_off(false, touch_id_is_off);
                    // Whoever has unlocked it again wants it, and nothing here
                    // leads to the file or to another removal.
                    let file = why.unreadable().filter(|_| !is_wanted);
                    let file = file.map(|file| InTheWay {
                        file,
                        without: in_a_row([Some(not_now.clone()), off.clone()]).into(),
                    });
                    let stays = match why {
                        StillConnected::AsBefore(_) if file.is_some() => {
                            crate::tr!("vault_settings.remove.unreadable", vault = vault)
                        }
                        StillConnected::AsBefore(_) => not_now,
                        StillConnected::SignInStays(_) => {
                            crate::tr!("vault_settings.remove.sign_in_stays", vault = vault)
                        }
                        StillConnected::SettingsStay(_) => {
                            crate::tr!("vault_settings.remove.sync_stays", vault = vault)
                        }
                    };
                    let vault = target.clone();
                    let about = match is_wanted {
                        true => About::Nothing,
                        false => About::StillListed { vault, file },
                    };
                    state.leave_notice(in_a_row([Some(stays), off]), about);
                } else if !is_wanted {
                    if state.forget_notes_about(&target).is_ok() {
                        state.remove_recent(&target, cx);
                        state.forget_made_here(&target, cx);
                    } else {
                        let vault = state.name_in_the_list(&target);
                        let stays = crate::tr!("vault_settings.remove.notes_stay", vault = vault);
                        let off = what_is_off(was_synced, used_touch_id);
                        let vault = target.clone();
                        let says = in_a_row([Some(stays), off]);
                        state.leave_notice(says, About::StillListed { vault, file: None });
                    }
                } else {
                    // Unlocked again meanwhile, or about to be, it stays:
                    // somebody wants it.
                    // The unlock can have read the settings of the sync just
                    // before they went. If there are some again, or are about
                    // to be, somebody has connected it anew.
                    let is_connected = state.is_being_copied(&target)
                        || !known_to_have_no_sync_config(crate::sync::config::config_path_for(
                            &target,
                        ));
                    let was_bound = !is_connected && state.unbind(&target);
                    let sync_is_off = !is_connected && (was_synced || was_bound);
                    if sync_is_off || touch_id_is_off {
                        let vault = state.name_in_the_list(&target);
                        let stays = if is_opening {
                            crate::tr!("vault_settings.remove.being_unlocked", vault = vault)
                        } else {
                            crate::tr!("vault_settings.remove.unlocked_again", vault = vault)
                        };
                        let off = what_is_off(sync_is_off, touch_id_is_off);
                        state.leave_pending_notice(in_a_row([Some(stays), off]));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    /// Whether somebody has just removed the vault at `path`. It is on the list
    /// for a moment longer, and nothing leads back to it.
    pub(crate) fn is_being_removed(&self, path: &Path) -> bool {
        self.being_removed.iter().any(|removed| removed == path)
    }

    /// The vault to ask for when nothing says which: the last one that was
    /// opened.
    pub(crate) fn next_vault(&self) -> Option<PathBuf> {
        (self.recents.iter().map(|recent| &recent.path))
            .find(|path| !self.is_being_removed(path))
            .cloned()
    }

    /// Why [`Self::remove_vault`] would not even begin right now.
    pub fn what_holds_up_removal(&self, target: &Path, cx: &App) -> Option<RemovalRefused> {
        self.unsaved_in(target, cx).or_else(|| {
            self.connects_another()
                .then_some(RemovalRefused::AnotherConnects)
        })
    }

    /// The name of the vault at `target`, with its folder if another one in the
    /// list has the same name.
    pub fn name_in_the_list(&self, target: &Path) -> gpui::SharedString {
        let listed = self.recents.iter().map(|recent| recent.path.as_path());
        crate::ui::vm::lock::shown_name(target, listed)
    }

    /// Sets who knows whether the editor of the main window has something
    /// to lose, and of which vault. It is asked while this state is being
    /// changed, so it must not read it.
    pub fn ask_for_an_unsaved_form(
        &mut self,
        asks: impl Fn(&App) -> Option<VaultSession> + 'static,
    ) {
        self.unsaved_form = Some(UnsavedForm(Rc::new(asks)));
    }

    /// Whether that editor has something of `vault` in it that is not saved
    /// yet. What somebody types into another vault does not hold up this one.
    pub(super) fn has_an_unsaved_form_of(&self, vault: VaultSessionId, cx: &App) -> bool {
        let form = self.unsaved_form.as_ref().and_then(|asks| (asks.0)(cx));
        form == Some(VaultSession(Some(vault)))
    }

    /// What closing the vault would lose, if anything: a form that is open on
    /// it, or a save that waits, runs or has failed.
    fn unsaved_in(&self, target: &Path, cx: &App) -> Option<RemovalRefused> {
        let is_written = self.saves_in_flight.contains_key(target);
        let mut behind_the_lock = self.deferred_lock_sessions.values();
        if behind_the_lock.any(|session| session.path == target) {
            return Some(if is_written {
                RemovalRefused::StillSaving
            } else {
                RemovalRefused::UnsavedBehindTheLock
            });
        }
        if self.is_active_vault(target) && self.has_open_editor(cx) {
            return Some(RemovalRefused::Unsaved);
        }
        // It can be unlocked as well, while another entry is edited there.
        let waits = || {
            self.has_a_draft_of(target)
                .then_some(RemovalRefused::DraftWaits)
        };
        let Some(session) = self.vault_session_id_for(target) else {
            return waits();
        };
        if self.has_an_unsaved_form_of(session, cx) {
            Some(RemovalRefused::Unsaved)
        } else if self.save_queue_contains_session(session) {
            Some(RemovalRefused::StillSaving)
        } else {
            let is_unsaved = self.unpersisted_vault_sessions.contains(&session);
            is_unsaved.then_some(RemovalRefused::Unsaved).or_else(waits)
        }
    }

    /// Whether somebody edits something in the vault in front. What is typed
    /// there goes when another vault takes its place.
    pub(crate) fn has_open_editor(&self, cx: &App) -> bool {
        let in_front = self.active_vault_session_id;
        in_front.is_some_and(|vault| self.has_an_unsaved_form_of(vault, cx))
    }

    /// Takes one vault out of memory. Another unlocked one comes to the front
    /// if this one was there, and without any it is a lock.
    pub(super) fn close_vault(&mut self, target: &Path) {
        let was_in_front = self.is_active_vault(target);
        if let Some(session) = self.vault_session_id_for(target) {
            self.decisions.forget_vault(session);
            self.drafts.forget_the_key_of(session);
            self.only_folders_moved.remove(&session);
            let session = read::VaultSession(Some(session));
            self.confirmed.forget_vault(session);
        }
        if was_in_front {
            self.park_active();
        }
        self.parked_order.retain(|path| path != target);
        self.merged_files.retain(|path| path != target);
        self.may_only_read.remove(target);
        self.who_gets_to_it.remove(target);
        self.gone_once.remove(target);
        if self.parked.remove(target).is_some() {
            self.rotate_auto_type_context();
        }
        let asked_for = match &self.vault {
            VaultStatus::AwaitingPassword { path, .. } | VaultStatus::Opening { path, .. } => {
                Some(path)
            }
            _ => None,
        };
        let was_asked_for = asked_for.is_some_and(|path| path == target);
        if !was_in_front && !was_asked_for {
            return;
        }
        self.vault = VaultStatus::Empty;
        self.clear_biometric_attempt();
        match self.parked_order.last().cloned() {
            Some(next) => {
                self.unpark(&next);
            }
            None if !self.has_unpersisted_save_work() => self.lock_vault_now(),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests;
