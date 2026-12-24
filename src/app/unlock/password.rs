//! Unlocking with a typed master password, for every window that has a field
//! for one.
//!
//! The file is opened in the background, and the password is gone before the
//! key is derived from it. An answer counts only if it is about the attempt
//! that is still the current one: somebody may have cancelled, or gone to
//! another vault, while the key was made.

use std::path::PathBuf;

use gpui::{App, AppContext as _, Context, Entity, Task};
use zeroize::Zeroizing;

use super::failure::{Refusal, UnlockFailure};
use super::held::{self, Unlocked};
use crate::app::AppState;
use crate::app::services::settings::SettingsStore;
use crate::keepass::limits::{KdfCost, confirm_kdf_cost};
use crate::keepass::{KeePassRepository, VaultDocument};

/// The key file that goes with the password.
pub enum KeyFile {
    /// This one, or none.
    Chosen(Option<PathBuf>),
    /// Nobody has said anything about one, so the one next to the vault is
    /// used if there is one.
    LookForIt,
}

/// What came of an attempt.
pub struct Opened {
    pub path: PathBuf,
    /// The key file that was used.
    pub keyfile: Option<PathBuf>,
    result: Result<Unlocked, Refusal>,
}

/// What the attempt means for the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// The vault is unlocked now.
    pub did_open: bool,
    pub wrong_password: bool,
}

/// Opens the vault at `path` in the background. One that waits behind the lock
/// with its changes comes back from there, see [`held`]. It opens with the key
/// it had, so nobody looks for a key file next to it.
pub fn open(
    state: &Entity<AppState>,
    path: PathBuf,
    password: Zeroizing<String>,
    keyfile: KeyFile,
    cx: &App,
) -> Task<Opened> {
    let held = state.read(cx).held_key(&path);
    let is_held = state.read(cx).holds_unsaved_changes_of(&path);
    cx.background_spawn(async move {
        let keyfile = match keyfile {
            KeyFile::Chosen(keyfile) => keyfile,
            KeyFile::LookForIt if is_held => None,
            KeyFile::LookForIt => KeePassRepository::suggested_keyfile(&path),
        };
        // Why it failed is worked out here, off the foreground: telling a
        // missing key file from a missing vault takes a look at the disk.
        // `open` drops the password before the key derivation.
        let result = held::open(&path, password, keyfile.as_deref(), held);
        Opened {
            path,
            keyfile,
            result,
        }
    })
}

impl Opened {
    /// The vault, for a lock screen that is not the one of the state. It has
    /// no changes that wait behind a lock.
    pub(crate) fn document(self) -> Result<VaultDocument, Refusal> {
        match self.result? {
            Unlocked::File(document) => Ok(*document),
            Unlocked::Held => Err(Refusal {
                failure: UnlockFailure::SavedMeanwhile,
                cost: None,
            }),
        }
    }

    /// Shows the vault, or why it stays locked. Nothing happens if this is no
    /// longer the current attempt. The number covers going to another vault
    /// and back, which the path alone cannot tell.
    pub fn show_in(self, state: &mut AppState, attempt: u64, cx: &mut Context<AppState>) -> Answer {
        if !state.open_attempt_is_current(&self.path, attempt) {
            return Answer::default();
        }
        let refusal = self.result.as_ref().err().copied();
        if let Some(cost) = refusal.and_then(|refusal| refusal.cost) {
            state.note_kdf_check(self.path.clone(), Some(cost), cx);
        }
        let result = self.result.map_err(|refusal| refusal.failure);
        Answer {
            did_open: state.finish_open_attempt(self.path, result, cx),
            wrong_password: refusal.is_some_and(|refusal| refusal.failure.is_wrong_password()),
        }
    }
}

/// Reads the header of the vault that waits for its password and notes
/// whether its cost needs a confirmation. The file may be in iCloud Drive and
/// come down with the first read, so this is never done in the foreground.
pub fn check_cost(state: &Entity<AppState>, path: PathBuf, cx: &mut App) {
    let generation = state.update(cx, |state, cx| state.begin_kdf_check(cx));
    let state = state.downgrade();
    let file = path.clone();
    let check =
        cx.background_spawn(async move { KeePassRepository::pending_kdf_confirmation(&file) });
    cx.spawn(async move |cx| {
        let cost = check.await;
        let _ = state.update(cx, |state, cx| {
            state.finish_kdf_check(generation, path, cost, cx)
        });
    })
    .detach();
}

/// Starting an unlock while a window asks about the cost is the answer: the
/// question says so, and so does the button. The exact values are kept, so
/// the next unlock asks nothing.
pub fn allow_pending_cost(state: &Entity<AppState>, cx: &mut App) {
    let asked = {
        let state = state.read(cx);
        state
            .pending_unlock_path()
            .zip(state.kdf_confirmation_for_pending())
    };
    let Some((path, cost)) = asked else {
        return;
    };
    remember_cost(cost, cx);
    // Answered: a wrong password after this must not bring the question back,
    // nor hold up Touch ID, for a cost that is allowed already.
    state.update(cx, |state, cx| state.note_kdf_check(path, None, cx));
}

/// Allows `cost` for the rest of this run at once, and in the settings for
/// later ones and for the command line.
pub fn remember_cost(cost: KdfCost, cx: &mut App) {
    confirm_kdf_cost(cost);
    let settings = SettingsStore::handle(cx);
    if !settings.read(cx).get().confirmed_kdf_costs.contains(&cost) {
        settings.update(cx, |settings, cx| {
            settings.update(|settings| settings.confirmed_kdf_costs.push(cost), cx);
        });
    }
}
