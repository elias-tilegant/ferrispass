//! Tries again to use the sign-in of a vault for which that did not work after
//! its unlock, with or without a window. Until then the vault does not sync.
//!
//! The rules:
//!
//! 1. A vault waits here only if nobody answered, or if the sign-in server had
//!    trouble of its own: somebody opens the MacBook and unlocks before the
//!    Wi-Fi is there. Never after a sign-in that was refused or is missing, a
//!    keychain that said no or settings nobody can read. Trying alone helps with
//!    none of these, and macOS could ask the same question again and again.
//! 2. The first try comes after [`FIRST_PAUSE`], and each pause is twice the one
//!    before, up to [`LONGEST_PAUSE`]. When somebody asks for a sync, and that
//!    fails too, the pauses start small again. A Mac that wakes up starts
//!    nothing here: it locks every vault that was not unlocked just now.
//! 3. Nobody hears of a try before it works: the vault goes on saying why it does
//!    not sync. Then it looks into the cloud, as after any unlock.
//! 4. That is a part of the automatic check. Whoever has turned that off gets no
//!    try by itself either.
//! 5. A vault leaves with the try that works, a lock and the end of its sync: what
//!    waits is a part of the status it has while it is open. The service has no
//!    timer then.
//!
//! Its tests are in `state::may_only_read::tests`, which have a OneDrive.

use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task};

use super::settings::SettingsStore;
use crate::app::AppState;
use crate::app::state::UnrestoredSync;

pub(crate) const FIRST_PAUSE: Duration = Duration::from_secs(5);
pub(crate) const LONGEST_PAUSE: Duration = Duration::from_secs(5 * 60);

struct SharedRestoreRetry(Entity<RestoreRetry>);

impl Global for SharedRestoreRetry {}

struct RestoreRetry {
    state: Entity<AppState>,
    /// One timer for each vault that waits.
    waiting: Vec<(UnrestoredSync, Task<()>)>,
    _subscriptions: [Subscription; 2],
}

/// Starts the service for `state`, unless it runs already.
pub(crate) fn install(state: &Entity<AppState>, cx: &mut App) {
    if let Some(shared) = cx.try_global::<SharedRestoreRetry>()
        && shared.0.read(cx).state == *state
    {
        return;
    }
    let settings = SettingsStore::handle(cx);
    let service = cx.new(|cx| {
        let mut service = RestoreRetry {
            state: state.clone(),
            waiting: Vec::new(),
            _subscriptions: [
                cx.observe(state, |service: &mut RestoreRetry, _, cx| service.look(cx)),
                cx.subscribe(&settings, |service, _, _, cx| service.look(cx)),
            ],
        };
        service.look(cx);
        service
    });
    cx.set_global(SharedRestoreRetry(service));
}

fn pause_after(tries: u32) -> Duration {
    let doublings = tries.saturating_sub(1).min(16);
    let pause = FIRST_PAUSE.saturating_mul(1 << doublings);
    pause.min(LONGEST_PAUSE)
}

impl RestoreRetry {
    /// Brings the timers in line with the vaults that wait. A vault that was
    /// not tried in between keeps the timer it has.
    fn look(&mut self, cx: &mut Context<Self>) {
        let unrestored = match SettingsStore::looks_by_itself(cx) {
            true => self.state.read(cx).unrestored_syncs(),
            false => Vec::new(),
        };
        self.waiting.retain(|(vault, _)| unrestored.contains(vault));
        for vault in unrestored {
            if self.waiting.iter().all(|(waits, _)| *waits != vault) {
                let later = Self::try_later(vault.clone(), cx);
                self.waiting.push((vault, later));
            }
        }
    }

    fn try_later(vault: UnrestoredSync, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |service, cx| {
            let pause = pause_after(vault.tries);
            cx.background_executor().timer(pause).await;
            let _ = service.update(cx, |service, cx| {
                let state = service.state.clone();
                state.update(cx, |state, cx| state.restore_sync_again(&vault, cx));
                // This timer is over. If no try could begin, it gets another one.
                service.waiting.retain(|(waits, _)| *waits != vault);
                service.look(cx);
            });
        })
    }
}

#[cfg(test)]
pub(crate) fn waiting(cx: &App) -> usize {
    cx.try_global::<SharedRestoreRetry>()
        .map_or(0, |shared| shared.0.read(cx).waiting.len())
}
