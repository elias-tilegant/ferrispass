//! The menu bar item follows the vaults and the copy on the clipboard, also
//! when the main window is hidden. AppKit sends plain events. Only this
//! listener calls back into the app.
//!
//! The settings can take the item off the menu bar. It is still there then,
//! and its menu and image follow as before, so it is right the moment it
//! comes back. The ways into the app without it are the Dock and the shortcut.

#![forbid(unsafe_code)]

use gpui::{App, AppContext as _, Entity, Focusable, Global, Subscription, Task};

use crate::app::registry::CommandId;
use crate::app::services::activity::{self, ActivitySource};
use crate::app::services::clipboard;
use crate::app::services::lock::{self, LockReason};
use crate::app::services::settings::SettingsStore;
use crate::app::{AppState, SyncNeeds, actions, show_main_window};
use crate::platform::status_item::{self, Event};
use crate::ui::windows::{panel, settings};

pub mod compose;
mod copy;
mod follow;
mod menu;

struct Listener {
    /// Only the tests ask it anything. The item follows it by itself.
    _follower: Entity<follow::Follower>,
    _events: Task<()>,
    _visible: Subscription,
}

impl Global for Listener {}

/// Only the desktop app installs the item. On another platform or after
/// the first call there is no receiver and no background task.
pub fn install(state: Entity<AppState>, cx: &mut App) {
    let Some(events) = status_item::install() else {
        return;
    };
    let settings = SettingsStore::handle(cx);
    status_item::set_visible(settings.read(cx).get().menu_bar_item);
    let visible = cx.observe(&settings, |settings, cx| {
        status_item::set_visible(settings.read(cx).get().menu_bar_item);
    });
    let follower = cx.new(|cx| follow::Follower::new(state.clone(), cx));
    let listen = cx.spawn(async move |cx| {
        let mut choice = None;
        while let Ok(event) = events.recv().await {
            cx.update(|cx| {
                // App activation can reach the unlock screen before a menu
                // command finishes dispatching, including Open Settings.
                state.update(cx, |state, _| state.require_biometric_confirmation());
                handle(event, &mut choice, cx);
            });
        }
    });
    cx.set_global(Listener {
        _follower: follower,
        _events: listen,
        _visible: visible,
    });
}

/// Called only when the global shortcut opens Quick Access. Most opens
/// never need to ask AppKit about the display.
pub fn notch_hint_due(cx: &mut App) -> bool {
    let settings = SettingsStore::handle(cx).read(cx).get();
    !settings.notch_hint_shown
        && settings.menu_bar_item
        && settings.quick_access_hotkey_enabled
        && super::hotkeys::registered(cx).quick_access.is_some()
        && status_item::item_screen_has_a_notch()
}

pub fn note_notch_hint_shown(cx: &mut App) {
    SettingsStore::handle(cx).update(cx, |store, cx| store.note_notch_hint_shown(cx));
}

fn handle(event: Event, choice: &mut Option<CommandId>, cx: &mut App) {
    if let Event::Click(at) | Event::MenuOpened(at) = event {
        activity::touch_at(ActivitySource::StatusItem, at);
    }
    // Clearing our copy shows nothing and takes no input, so it waits for no
    // check, and it leaves Quick Access open.
    if event == Event::MenuClosed && *choice == Some(CommandId::APP_CLEAR_COPY) {
        *choice = None;
        clipboard::clear_owned(cx);
    }
    // Menu tracking can delay the timer. Check before any command can
    // show vault contents or accept fresh input, including after Escape.
    let mut just_locked = false;
    if matches!(event, Event::Click(_) | Event::MenuClosed) {
        let was_open = panel::is_open(cx);
        just_locked = lock::lock_if_overdue(cx);
        if just_locked && matches!(event, Event::Click(_)) && was_open {
            return;
        }
    }
    match event {
        Event::Click(_) => {
            // AppKit may have sent the loss of focus before the click.
            if panel::is_open(cx) || !panel::closed_itself_just_now(cx) {
                panel::toggle(cx);
            }
        }
        Event::MenuOpened(_) => *choice = None,
        Event::MenuChoice(id) => *choice = menu::command_for(id),
        Event::MenuClosed => {
            if let Some(command) = choice.take() {
                run(command, just_locked, cx);
            }
        }
    }
}

/// Locks everything and closes the quick access panel, whose Cmd+L and menu
/// come here too. A lock that an unsaved entry or a running save holds back
/// brings the main window forward, so nobody walks away from an open vault.
/// Not from inside a window's update: the panel's window has to be free.
pub(crate) fn lock_all(cx: &mut App) {
    run(CommandId::APP_LOCK_ALL, false, cx);
}

/// Opens the settings as the menu does. Not from inside a window's update.
pub(crate) fn open_settings(cx: &mut App) {
    run(CommandId::APP_SETTINGS, false, cx);
}

/// The menu of the Dock stays open for as long as somebody likes, and the timer
/// of the lock waits for it, as it does for the menu of the item.
pub(crate) fn run_from_the_dock(command: CommandId, cx: &mut App) {
    let just_locked = lock::lock_if_overdue(cx);
    run(command, just_locked, cx);
}

/// `just_locked`: the overdue lock came first, so Lock everything has nothing
/// left to lock. If that lock waits for a save, the main window still says so.
fn run(command: CommandId, just_locked: bool, cx: &mut App) {
    match command {
        CommandId::APP_QUICK_ACCESS => return panel::open(cx),
        CommandId::APP_SYNC_NOW => return sync_now(cx),
        _ => {}
    }
    // A veto must be visible even when the editor was hidden behind
    // Quick Access. Successful locks need not bring the app forward.
    panel::close(cx);
    if command == CommandId::APP_SETTINGS && settings::open_beside_the_new_window(None, cx) {
        return;
    }
    let needs_main = match command {
        CommandId::APP_OPEN | CommandId::APP_SETTINGS | CommandId::APP_NEW_ENTRY => true,
        CommandId::APP_LOCK_ALL => {
            if !just_locked {
                if an_unsaved_entry_blocks_it(cx) {
                    lock::lock_waits(cx);
                } else {
                    lock::lock_all(LockReason::Menu, cx);
                }
            }
            crate::app::with_shared_state(cx, |state, _| {
                state.has_any_unlocked()
                    || matches!(
                        state.vault_status(),
                        crate::app::VaultStatus::LockedPendingSave
                    )
            })
            .unwrap_or(true)
        }
        CommandId::APP_QUIT => !actions::quit_from_anywhere(cx),
        _ => false,
    };
    if needs_main {
        show_main(cx);
        match command {
            CommandId::APP_SETTINGS => dispatch(actions::OpenSettings, cx),
            CommandId::APP_NEW_ENTRY => dispatch(actions::NewEntry, cx),
            _ => {}
        }
    }
}

/// Asks the editor in the main window, which refuses once and says why. The
/// one of the new view locks by itself once it has its answer.
/// Without that window there is no editor, and nothing to ask.
fn an_unsaved_entry_blocks_it(cx: &mut App) -> bool {
    let Some(main) = actions::main_window(cx) else {
        return false;
    };
    let blocks = main.update(cx, |_, _, cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            let lock = |cx: &mut App| lock::lock_all(LockReason::Menu, cx);
            shell.entry_draft_blocks_close(cx) || shell.unsaved_entry_holds_back(lock, cx)
        })
    });
    blocks.ok().flatten() == Some(true)
}

/// Syncs every unlocked vault in the background. Only what already waits for
/// the user, a sign-in or an answer, brings the main window forward. What a
/// sync finds out later does not take the screen from the app in front.
fn sync_now(cx: &mut App) {
    let needs = crate::app::with_shared_state(cx, |state, cx| state.sync_every_vault_now(cx));
    let Some(needs @ (SyncNeeds::Window | SyncNeeds::Settings)) = needs else {
        return;
    };
    panel::close(cx);
    if needs == SyncNeeds::Settings && settings::open_for_the_vault_in_front(cx) {
        return;
    }
    show_main(cx);
    if needs == SyncNeeds::Settings {
        dispatch(actions::OpenSyncSettings, cx);
    }
}

pub(crate) fn dispatch(action: impl gpui::Action, cx: &mut App) {
    // The last focused input may have disappeared. Dispatch to the
    // shell itself.
    if let Some(main) = actions::main_window(cx)
        && let Some(target) = crate::app::with_shared_shell(cx, |shell, cx| shell.focus_handle(cx))
    {
        let _ = main.update(cx, |_, window, cx| {
            target.dispatch_action(&action, window, cx);
        });
    }
}

fn show_main(cx: &mut App) {
    #[cfg(test)]
    tests::SHOWS.set(tests::SHOWS.get() + 1);
    show_main_window(cx);
}

#[cfg(test)]
mod status_tests;
#[cfg(test)]
mod tests;
