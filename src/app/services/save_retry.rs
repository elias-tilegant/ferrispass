//! Tries a failed save again, with or without a window.
//!
//! The rules:
//!
//! 1. A vault waits here while its changes are not in its file and nobody is
//!    writing them, also one behind another vault or behind the lock. What
//!    waits is a number and a timer: nothing of the vault, so it stays in
//!    memory no longer for it.
//! 2. The first try comes after [`FIRST_PAUSE`], and each pause is twice the
//!    one before, up to [`LONGEST_PAUSE`]. Where trying alone cannot help, as
//!    with a folder nobody may write to, every pause is the longest one, and
//!    the screen says what to do instead of promising something. Where the
//!    same save can never work, or the person has to decide between two
//!    versions first, there is no timer at all: only a change or somebody who
//!    asks starts one more try.
//! 3. When the Mac wakes up, at a lock, and when somebody asks for a save,
//!    the next try comes at once and the pauses start small again.
//! 4. A try is an ordinary save: one writer for each file, the check whether
//!    somebody else changed the file and the merge with it, and a discard that
//!    stops it.
//! 5. A vault leaves with the save that works, with a discard, and with the
//!    lock that throws it away. The service has no timer then.
//!
//! The app cannot tell when the network comes back, so a file on a server
//! waits for its next try.

use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task};

use crate::app::AppState;
use crate::app::state::UnsavedVault;
use crate::keepass::{Remedy, SaveTrouble};

pub(crate) const FIRST_PAUSE: Duration = Duration::from_secs(5);
pub(crate) const LONGEST_PAUSE: Duration = Duration::from_secs(5 * 60);

struct SharedSaveRetry(Entity<SaveRetry>);

impl Global for SharedSaveRetry {}

struct SaveRetry {
    state: Entity<AppState>,
    /// One timer for each vault that waits. A try that failed makes it
    /// another [`UnsavedVault`], with a timer of its own.
    waiting: Vec<(UnsavedVault, Task<()>)>,
    _subscription: Subscription,
}

/// Starts the service for `state`, unless it runs already.
pub(crate) fn install(state: &Entity<AppState>, cx: &mut App) {
    if let Some(shared) = cx.try_global::<SharedSaveRetry>()
        && shared.0.read(cx).state == *state
    {
        return;
    }
    let service = cx.new(|cx| {
        let mut service = SaveRetry {
            state: state.clone(),
            waiting: Vec::new(),
            _subscription: cx.observe(state, |service: &mut SaveRetry, _, cx| service.look(cx)),
        };
        service.look(cx);
        service
    });
    cx.set_global(SharedSaveRetry(service));
}

/// Tries every vault that waits, now. Not from inside an update of the state.
pub(crate) fn try_now(cx: &mut App) {
    let Some(service) = cx.try_global::<SharedSaveRetry>().map(|it| it.0.clone()) else {
        return;
    };
    let state = service.read(cx).state.clone();
    state.update(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
}

/// How long a vault waits after `tries` failed saves in a row, and `None` if
/// there is no use in another one.
fn pause_after(tries: u32, trouble: SaveTrouble) -> Option<Duration> {
    match trouble.remedy() {
        Remedy::NoSave | Remedy::AChoice => None,
        Remedy::AHand => Some(LONGEST_PAUSE),
        Remedy::Time => {
            let doublings = tries.saturating_sub(1).min(16);
            let pause = FIRST_PAUSE.saturating_mul(1 << doublings);
            Some(pause.min(LONGEST_PAUSE))
        }
    }
}

impl SaveRetry {
    /// Brings the timers in line with the vaults that wait. A vault that was
    /// not tried in between keeps the timer it has.
    fn look(&mut self, cx: &mut Context<Self>) {
        let unsaved = self.state.read(cx).unsaved_vaults();
        self.waiting.retain(|(vault, _)| unsaved.contains(vault));
        for vault in unsaved {
            if self.waiting.iter().all(|(waits, _)| *waits != vault)
                && let Some(pause) = pause_after(vault.tries, vault.trouble)
            {
                self.waiting
                    .push((vault, Self::try_later(vault, pause, cx)));
            }
        }
    }

    fn try_later(vault: UnsavedVault, pause: Duration, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |service, cx| {
            cx.background_executor().timer(pause).await;
            let _ = service.update(cx, |service, cx| {
                service
                    .state
                    .update(cx, |state, cx| state.save_unsaved_vault(vault, cx));
            });
        })
    }
}

#[cfg(test)]
pub(crate) fn waiting(cx: &App) -> usize {
    cx.try_global::<SharedSaveRetry>()
        .map_or(0, |shared| shared.0.read(cx).waiting.len())
}

#[cfg(test)]
mod tests;
