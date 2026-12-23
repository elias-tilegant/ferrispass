//! The menu bar item follows the vault even when the main window is hidden.
//! AppKit sends plain events. Only this listener calls back into the app.

#![forbid(unsafe_code)]

use gpui::{App, Entity, Focusable, Global, Subscription, Task};

use crate::app::AppState;
use crate::app::registry::{self, CommandCtx, CommandId, Enablement, Surface};
use crate::app::services::activity::{self, ActivitySource};
use crate::app::{actions, show_main_window};
use crate::platform::status_item::{self, Event, MenuRow};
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
        _state: watch,
        _events: listen,
    });
}

/// Called only when the global shortcut opens Quick Access. Most opens
/// never need to ask AppKit about the display.
pub fn notch_hint_due(cx: &App) -> bool {
    let Some(shell) = cx.try_global::<crate::app::SharedAppShell>() else {
        return false;
    };
    let settings = shell.0.read(cx).settings();
    !settings.notch_hint_shown
        && settings.quick_access_hotkey_enabled
        && super::hotkeys::registered(cx).quick_access.is_some()
        && status_item::item_screen_has_a_notch()
}

/// Keep the flag on the same settings object that the main window saves.
/// A failed write still leaves the in-memory flag set until the app quits.
pub fn note_notch_hint_shown(cx: &mut App) {
    crate::app::with_shared_shell(cx, |shell, cx| {
        shell.mark_notch_hint_shown(cx);
    });
}

fn is_locked(state: &AppState) -> bool {
    // A different vault may still be open behind an unlock prompt.
    !state.has_any_unlocked()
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
    status_item::set_menu(rows(locked).into_iter().map(|(_, row)| row).collect());
}

fn handle(event: Event, choice: &mut Option<CommandId>, cx: &mut App) {
    if let Event::Click(at) | Event::MenuOpened(at) = event {
        activity::touch_at(ActivitySource::StatusItem, at);
    }
    // Menu tracking can delay the timer. Check before any command can
    // show vault contents or accept fresh input, including after Escape.
    if matches!(event, Event::Click(_) | Event::MenuClosed) {
        let was_open = panel::is_open(cx);
        match enforce_auto_lock(cx) {
            LockCheck::Unchanged => {}
            LockCheck::Locked => {
                panel::locked_during_menu(cx);
                if matches!(event, Event::Click(_)) && was_open {
                    return;
                }
            }
            LockCheck::Unavailable => {
                // Never raise an open vault without checking its deadline.
                *choice = None;
                panel::close(cx);
                return;
            }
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
        Event::MenuChoice(id) => *choice = command_for(id),
        Event::MenuClosed => {
            if let Some(command) = choice.take() {
                run(command, cx);
            }
        }
    }
}

enum LockCheck {
    Unchanged,
    Locked,
    Unavailable,
}

fn enforce_auto_lock(cx: &mut App) -> LockCheck {
    if crate::app::with_shared_state(cx, |state, _| is_locked(state)) == Some(true) {
        return LockCheck::Unchanged;
    }
    let Some(main) = actions::main_window(cx) else {
        return LockCheck::Unavailable;
    };
    main.update(cx, |_, window, cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            if shell.auto_lock_due(cx) != Some(true) {
                return LockCheck::Unchanged;
            }
            shell.lock_vault_automatically(window, cx);
            LockCheck::Locked
        })
    })
    .ok()
    .flatten()
    .unwrap_or(LockCheck::Unavailable)
}

// AppKit keeps a tag on each row while its menu is open. The next menu can
// already have different rows by the time the listener receives the tag.
const COMMANDS: [(u32, CommandId); 5] = [
    (1, CommandId::APP_QUICK_ACCESS),
    (2, CommandId::APP_OPEN),
    (3, CommandId::APP_LOCK_ALL),
    (4, CommandId::APP_SETTINGS),
    (5, CommandId::APP_QUIT),
];

fn row_id(command: CommandId) -> u32 {
    COMMANDS
        .iter()
        .find(|(_, cmd)| *cmd == command)
        .map_or(0, |&(id, _)| id)
}

fn command_for(id: u32) -> Option<CommandId> {
    COMMANDS
        .iter()
        .find(|(tag, _)| *tag == id)
        .map(|&(_, command)| command)
}

fn rows(locked: bool) -> Vec<(CommandId, MenuRow)> {
    let context = CommandCtx {
        locked,
        selection: None,
        query_empty: true,
    };
    registry::for_surface(Surface::StatusMenu, &context)
        .filter_map(|(spec, enabled)| {
            let id = row_id(spec.id);
            if id == 0 || enabled != Enablement::Enabled {
                return None;
            }
            let key = spec
                .keys
                .first()
                .and_then(|key| key.strip_prefix("cmd-"))
                .and_then(|key| key.parse::<char>().ok());
            Some((
                spec.id,
                MenuRow {
                    id,
                    label: (spec.label)().to_string(),
                    key,
                },
            ))
        })
        .collect()
}

/// Locks everything and closes the quick access panel, whose Cmd+L and menu
/// come here too. A lock that an unsaved entry or a running save holds back
/// brings the main window forward, so nobody walks away from an open vault.
/// Not from inside a window's update: the panel's window has to be free.
pub(crate) fn lock_all(cx: &mut App) {
    run(CommandId::APP_LOCK_ALL, cx);
}

fn run(command: CommandId, cx: &mut App) {
    if command == CommandId::APP_QUICK_ACCESS {
        panel::open(cx);
        return;
    }
    // A veto must be visible even when the editor was hidden behind
    // Quick Access. Successful locks need not bring the app forward.
    panel::close(cx);
    let needs_main = match command {
        CommandId::APP_OPEN | CommandId::APP_SETTINGS => true,
        CommandId::APP_LOCK_ALL => {
            dispatch(actions::LockVault, cx);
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
        if command == CommandId::APP_SETTINGS {
            dispatch(actions::OpenSettings, cx);
        }
    }
}

fn dispatch(action: impl gpui::Action, cx: &mut App) {
    // The last focused input may have disappeared. Dispatch to the
    // shell itself, synchronously, so we can also see a refused lock.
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
mod tests;
