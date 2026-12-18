//! The menu bar item follows the vault even when the main window is hidden.
//! AppKit sends plain events. Only this listener calls back into the app.

#![forbid(unsafe_code)]

use gpui::{App, Entity, Global, Subscription, Task};

use crate::app::services::activity::{self, ActivitySource};
use crate::app::{AppState, VaultStatus};
use crate::platform::status_item::{self, Event};
use crate::tr;
use crate::ui::windows::panel;

pub mod compose;

use compose::{MenubarState, compose};

struct Listener {
    _state: Subscription,
    _events: Task<()>,
}

impl Global for Listener {}

/// Only the desktop app installs the item. On another platform or after
/// the first call there is no receiver and no background task.
pub fn install(state: Entity<AppState>, cx: &mut App) {
    let Some(events) = status_item::install() else {
        return;
    };
    let mut locked = is_locked(state.read(cx));
    refresh(locked);
    let watch = cx.observe(&state, move |state, cx| {
        let next = is_locked(state.read(cx));
        if next != locked {
            locked = next;
            refresh(locked);
        }
    });
    let listen = cx.spawn(async move |cx| {
        while let Ok(event) = events.recv().await {
            cx.update(|cx| handle(event, cx));
        }
    });
    cx.set_global(Listener {
        _state: watch,
        _events: listen,
    });
}

fn is_locked(state: &AppState) -> bool {
    !matches!(state.vault_status(), VaultStatus::Open { .. })
}

fn refresh(locked: bool) {
    let label = if locked {
        tr!("menubar.state.locked")
    } else {
        tr!("menubar.state.unlocked")
    };
    status_item::set_image(
        compose(MenubarState {
            locked,
            ..Default::default()
        }),
        &label,
    );
}

fn handle(event: Event, cx: &mut App) {
    if matches!(event, Event::Click | Event::MenuOpened) {
        activity::touch(ActivitySource::StatusItem);
    }
    match event {
        Event::Click => {
            // AppKit may have sent the loss of focus before the click.
            if panel::is_open(cx) || !panel::closed_itself_just_now(cx) {
                panel::toggle(cx);
            }
        }
        Event::MenuOpened | Event::MenuChoice(_) => {}
    }
}

#[cfg(test)]
mod tests;
