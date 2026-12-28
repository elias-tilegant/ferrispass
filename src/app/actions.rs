use gpui::{
    Action as _, AnyWindowHandle, App, Entity, Global, KeyBinding, Menu, MenuItem, OsAction,
    SharedString, Unbind, Window, actions,
};
use gpui_component::input;

use super::services::lock::{self, LockReason};
use super::services::settings::SettingsStore;
use super::services::{menubar, terminal_command};
use super::state::{AppState, QuitWaits};
use crate::app::registry::CommandId;
use crate::i18n::{Language, current_language};
use crate::platform::{activation, minimized, named_menus};
use crate::ui::windows::{connect, start};
use crate::{tp, tr};

pub const APP_CONTEXT: &str = "FerrisPass";

/// No window has this context, so a key that is bound in it means nothing to a
/// window. It is the key of an item in the menus: macOS shows it there, and runs
/// the item when the window in front does not take the key.
const MENU_ONLY_CONTEXT: &str = "OnlyInTheMenus";

/// The key context of the quick access panel's root.
pub const PANEL_CONTEXT: &str = "Panel";

/// The panel's search field. The GPUI Kit input binds Cmd+C in its own
/// context and does not pass it on, so the panel binds it one level further
/// in; a binding on the panel's root never sees it while the field has
/// focus, and the field always has it while a vault is open. The locked
/// panel has no such field, so Cmd+C is bound to nothing there. ↑ and ↓, which
/// a single-line Kit input has no handler for, are bound here too and would
/// reach the panel either way. Cmd+W goes here too, see `bind_panel_keys`.
const PANEL_FIELD_CONTEXT: &str = "Panel > Input";

/// The key context of the vault switcher, which lies over the window. Its
/// arrows are bound on its field as well, where the Kit has some of its own.
pub const SWITCHER_CONTEXT: &str = "VaultSwitcher";
const SWITCHER_FIELD_CONTEXT: &str = "VaultSwitcher > Input";

/// The key context of the settings while they are a window of their own.
pub const SETTINGS_CONTEXT: &str = "Settings";

/// The key context of the window of the first start. It has two of the keys
/// that the other windows have, and Return and Escape of its own.
pub const START_CONTEXT: &str = "FirstStart";

/// The key context of the main window while a vault shows in it and nothing
/// covers it. The window's root has it beside [`APP_CONTEXT`], so its keys work
/// wherever the focus is.
pub const MAIN_CONTEXT: &str = "MainWindow";

/// Its search field. A single-line Kit input binds Home, End and Cmd+C
/// itself, so the window binds them one level further in, as the panel does.
const MAIN_FIELD_CONTEXT: &str = "MainWindow > Input";

/// The form of an entry while it asks whether to save first. Only then
/// Cmd+Backspace means "Discard", and in a field it goes on deleting to the
/// start of the line.
pub const MAIN_QUESTION_CONTEXT: &str = "MainQuestion";

/// The keys that open the panel's action list. The bar shows them on the
/// button that does the same.
pub const PANEL_ACTIONS_KEYS: &str = "cmd-k";

actions!(
    ferrispass,
    [
        OpenVault,
        OpenVaultSwitcher,
        AddSharePointVault,
        SubmitPassword,
        /// Triggered by the "Unlock with Touch ID" button on the Unlock
        /// screen. Runs the OS biometric prompt off-thread and feeds the
        /// retrieved password directly into the existing open flow.
        SubmitBiometricUnlock,
        /// Toggle bound to the "Enable Touch ID for this vault"
        /// checkbox on the Unlock screen. Pure state flip; the actual
        /// enrolment happens after the password unlock succeeds.
        ToggleBiometricEnrollment,
        /// Drop the Touch ID enrolment for the currently-pending vault
        /// (both the keychain item and the registry entry). Wired
        /// from the Unlock screen when the OS reports the ACL was
        /// invalidated, and from the Settings page in a future phase.
        ForgetBiometric,
        CancelUnlock,
        LockVault,
        /// "Lock Everything" in the menu of the app while a vault is
        /// unlocked. macOS grays out what nobody listens for, and GPUI does
        /// not find a panel such as Quick Access when it looks for the window
        /// in front. So the app listens for this one, whatever is in front.
        LockFromTheMenu,
        /// The same item while every vault is locked. Nobody listens for it,
        /// so it is gray. It is an action of its own because a listener of
        /// the app cannot be taken back.
        NothingToLock,
        /// Minimize the window. Bound to the macOS-standard Cmd+M, which the
        /// app did not answer at all before.
        MinimizeWindow,
        /// Bring the window back after Cmd+W closed it. Also what the Dock
        /// icon does.
        ShowWindow,
        FocusSearch,
        /// Copy the user name of the selected entry: Cmd+C while no text
        /// field has focus.
        CopyUsername,
        /// The same copy on Cmd+Shift+U, its key before Cmd+C had this
        /// meaning. An action of its own, so that menus, which ask for the
        /// key of [`CopyUsername`], show Cmd+C and nothing else.
        CopyUsernameFormerKey,
        CopyUrl,
        /// Copy the password of the selected entry.
        CopyPassword,
        /// Copy the one-time code of the selected entry, or the next one
        /// when this one is about to end.
        CopyCode,
        /// Sign in again for the synced vault on the screen, whose sign-in has
        /// expired. It keeps its file and its settings.
        OpenReconnect,
        OpenSettings,
        OpenSyncSettings,
        InstallUpdate,
        RestartToUpdate,
        OpenWhatsNew,
        OpenAbout,
        /// Put the command `ferrispass-cli` where Terminal finds it. In the
        /// app menu for as long as it is not there.
        InstallTerminalCommand,
        SyncNow,
        NewEntry,
        /// Start a new entry with a password from the generator in it. From
        /// the quick access panel, which has no generator of its own.
        GeneratePassword,
        CreateVault,
        ToggleTheme,
        CloseWindow,
        Quit,
        SaveVault,
        EditEntry,
        DeleteEntry,
        /// Open a copy of the entry that is shown in the editor (its title
        /// gains " - Copy"). It is in the vault once it is saved.
        DuplicateEntry,
        /// Open the selected entry's editor with the group picker expanded
        /// and its search field focused, so the entry can be filed into a
        /// group by typing part of the group's name.
        MoveEntryToGroup,
        /// Auto-type credentials into the foreground window. Dispatched
        /// by the global hotkey listener when the user presses the
        /// configured combo from any app. The handler matches the
        /// foreground window to a vault entry by URL hostname and
        /// types `{USERNAME}{TAB}{PASSWORD}{ENTER}` (or the user's
        /// custom sequence).
        PerformAutoType,
        /// Auto-type credentials for the *currently-selected* entry,
        /// after a short countdown that lets the user switch to the
        /// target window. Bound to ⌘⇧T inside FerrisPass - distinct
        /// from `PerformAutoType` (which runs from a global hotkey
        /// and infers the entry from the foreground).
        PerformAutoTypeForSelected,
        /// Open the quick access panel, from the Window menu. The global
        /// shortcut opens it without an action (`services::hotkeys`).
        OpenQuickAccess,
        /// ↑, ↓ and Return in the vault switcher.
        SwitcherUp,
        SwitcherDown,
        SwitcherChoose,
        /// Up in the quick access panel's list. Stops at the first row.
        PanelMoveUp,
        /// Down in the quick access panel's list. Stops at the last row.
        PanelMoveDown,
        /// Return in the quick access panel: the main action of the
        /// selected entry. Before some of them the bar asks, and Return
        /// again is the answer.
        PanelPrimary,
        /// Open the list of what can be done with the entry selected in the
        /// panel, or close it.
        PanelActions,
        /// Copy the password of the entry selected in the panel.
        PanelCopyPassword,
        /// Copy the user name of the entry selected in the panel.
        PanelCopyUsername,
        /// Copy the one-time code of the entry selected in the panel, or the
        /// next one when this one is about to end.
        PanelCopyCode,
        /// Copy the address of the entry selected in the panel.
        PanelCopyAddress,
        /// Open the address of the entry selected in the panel, when it is
        /// http or https.
        PanelOpenAddress,
        /// Close the panel and show the entry selected in it in the main
        /// window.
        PanelShowInApp,
        /// Lock every vault from the panel, as the menu bar item does.
        PanelLockAll,
        /// Close the panel and show the settings in the main window.
        PanelSettings,
        /// Close the panel and start a new entry in the main window.
        PanelNewEntry,
        /// Up and down in the main window's list, or in its open menu.
        MainMoveUp,
        MainMoveDown,
        /// The first and the last entry of the list.
        MainFirst,
        MainLast,
        /// Return: the main action of the entry that is shown, unless it
        /// waits for the entry to be picked.
        MainPrimary,
        /// Escape: takes back one thing, the one opened last first.
        MainEscape,
        /// Show the password for a moment.
        MainShowPassword,
        /// Take an entry back out of the trash, right after it went there.
        MainUndo,
        /// "Discard", while the editor asks whether to save first.
        MainDiscard,
        MainToggleStar,
        /// Begins a new folder in the sidebar, where it gets its name.
        MainNewFolder,
        /// The menu of the row the keyboard is on.
        MainRowMenu,
        MainToggleSidebar,
        /// Cmd+C in the search field: the text selected in it, or else the
        /// user of the entry.
        MainCopyInField,
        /// Close the panel and generate a password for a new entry in the
        /// main window.
        PanelGeneratePassword,
    ]
);

/// Close the quick access panel. Cmd+W closes it at once; Escape takes away
/// one layer with each press, the text of the search among them, and closes
/// the panel last.
#[derive(Clone, PartialEq, Default, Debug, gpui::Action)]
#[action(namespace = ferrispass, no_json)]
pub struct ClosePanel {
    pub clear_search_first: bool,
}

/// Select the row with this number, 1 to 9, in the quick access panel.
#[derive(Clone, PartialEq, Default, Debug, gpui::Action)]
#[action(namespace = ferrispass, no_json)]
pub struct PanelSelect {
    pub number: u8,
}

/// Show the page with this number, 1 to 9, in the settings.
#[derive(Clone, PartialEq, Default, Debug, gpui::Action)]
#[action(namespace = ferrispass, no_json)]
pub struct SettingsSelect {
    pub number: u8,
}

/// The main window, for the app-level handlers that act on a window.
///
/// They act on this one and never on whichever window is key: with the quick
/// access panel in front, that is the panel, and Cmd+Q from there must not
/// store the panel's size as the window's, a notice must not land in the
/// panel, and Cmd+M must not minimize it. Set when the main window opens.
pub(crate) struct MainWindow(pub(crate) AnyWindowHandle);

impl gpui::Global for MainWindow {}

/// The main window, if it was opened.
pub(crate) fn main_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<MainWindow>().map(|main| main.0)
}

/// The same without the window of the first start, which stands in for the main
/// one until that opens. It shows nothing of what the main window says and asks,
/// and always has the same place.
pub(crate) fn real_main_window(cx: &App) -> Option<AnyWindowHandle> {
    main_window(cx).filter(|main| start::handle(cx) != Some(*main))
}

/// Runs a command of the main window there. It may have waited for a save, and
/// another window or another app can be in front by now.
pub(crate) fn run_in_the_main_window(action: &impl gpui::Action, cx: &mut App) {
    match main_window(cx) {
        Some(main) => {
            let _ = main.update(cx, |_root, window, cx| {
                window.dispatch_action(action.boxed_clone(), cx);
            });
        }
        None => cx.dispatch_action(action),
    }
}

/// Shows `message` in `window`, the main window when one is in hand, or else
/// in the main window. Without a main window the message is dropped.
pub(crate) fn notify_main_window(
    window: Option<&mut Window>,
    message: impl Into<SharedString>,
    cx: &mut App,
) {
    let message = message.into();
    if let Some(window) = window {
        tell(window, message, cx);
    } else if let Some(main) = main_window(cx) {
        let _ = main.update(cx, |_root, window, cx| tell(window, message, cx));
    }
}

/// Once whoever is at work with the main window's shell is done: it is the one
/// that knows where its window says something.
fn tell(window: &mut Window, message: SharedString, cx: &mut App) {
    window.defer(cx, move |_, cx| {
        super::with_shared_shell(cx, |shell, cx| shell.tell(message, cx));
    });
}

/// Says why nobody can quit or close `window` yet, in the main window. That one
/// comes to the front for it: the settings can lie over it, or another app
/// while somebody presses the red button. Whoever tries again without having
/// read that loses something. The window of the first start has no place for
/// such words, so the main one opens beside it. Without a `message` the main
/// window has its own words for it.
fn say_what_holds_it_back(
    window: Option<&mut Window>,
    message: Option<SharedString>,
    cx: &mut App,
) {
    let start = start::handle(cx);
    if let Some(window) = window.filter(|window| Some(window.window_handle()) != start) {
        window.activate_window();
        activation::come_forward(cx);
        if let Some(message) = message {
            tell(window, message, cx);
        }
        return;
    }
    cx.defer(move |cx| {
        start::with_the_main_window(cx, |cx| {
            activation::come_forward(cx);
            if let Some(message) = message {
                notify_main_window(None, message, cx);
            }
        });
    });
}

/// What holds quitting back, in words.
fn why_it_waits(waits: &QuitWaits) -> SharedString {
    match waits {
        QuitWaits::ForASave => tr!("save.still_saving"),
        QuitWaits::WithAWarning(vaults) => match vaults.as_slice() {
            [vault] => tr!("save.quit_loses", vault = vault),
            vaults => tr!("save.quit_loses_several", vaults = vaults.join(", ")),
        },
    }
}

/// Changes that are not in their file hold quitting back. FerrisPass tries a
/// failed save again, but it may never work, so refusing forever left the user
/// with no way to quit short of killing the process. The second attempt goes
/// through and loses those changes, which is the user's call to make once they
/// have been told.
fn block_lifecycle_action_while_saving(window: Option<&mut Window>, cx: &mut App) -> bool {
    let Some(waits) = super::state::quit_waits_for() else {
        return false;
    };
    say_what_holds_it_back(window, Some(why_it_waits(&waits)), cx);
    true
}

#[cfg(test)]
pub(crate) fn quit_waits_for_a_save(cx: &mut App) -> bool {
    block_lifecycle_action_while_saving(None, cx)
}

/// The save veto only covers changes that already reached the vault. A
/// half-written entry lives in the editor's inputs, so the Quit command asks the
/// editor too. A lock and closing the window do not: the entry waits for the
/// unlock then, see [`block_quitting_over_a_waiting_draft`]. Quit in the Dock,
/// logging out and shutting down ask nobody: GPUI only tells the app once it
/// ends. The entry is lost then, and so are changes whose save had not replaced
/// the vault's file yet.
///
/// Returns `true` when the caller must stand down. The editor asks in its own
/// bar and does `then` once it has an answer, so nobody has to repeat anything.
fn block_lifecycle_action_over_dirty_editor(
    then: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) -> bool {
    let asks = super::with_shared_shell(cx, |shell, cx| shell.draft_keeps_the_vault(then, cx));
    if asks != Some(true) {
        return false;
    }
    say_what_holds_it_back(None, None, cx);
    true
}

/// An entry that waits behind the lock is only in memory. There is no editor
/// that could ask, so it is as with a failed save: said once, and the next
/// attempt goes through.
fn block_quitting_over_a_waiting_draft(cx: &mut App) -> bool {
    let waiting = super::with_shared_state(cx, |state, _| state.warns_of_drafts()).flatten();
    let Some(waiting) = waiting else {
        return false;
    };
    say_what_holds_it_back(None, Some(tp!("save.quit_loses_a_draft", waiting)), cx);
    true
}

/// Whether the main window has a reason to stay open. It comes to the front and
/// says it. `again` is what was asked for, once nothing is in its way.
fn main_window_holds_back(again: impl FnOnce(&mut App) + 'static, cx: &mut App) -> bool {
    block_lifecycle_action_while_saving(None, cx)
        || block_lifecycle_action_over_dirty_editor(again, cx)
        || block_quitting_over_a_waiting_draft(cx)
}

fn request_quit(cx: &mut App) -> bool {
    if main_window_holds_back(quit_again, cx) {
        return false;
    }
    quit(cx);
    true
}

/// Quit, asked for a second time once the editor has its answer.
fn quit_again(cx: &mut App) {
    request_quit(cx);
}

/// Quit once nothing holds it back.
///
/// Wipe cleartext launch payloads and our own clipboard copy before the
/// platform starts tearing down windows. GPUI schedules the macOS terminate
/// call asynchronously; the clipboard's quit hook runs at its end and is the
/// second chance, not the only one.
pub(super) fn quit(cx: &mut App) {
    // Secure event input as well; its quit hook is the second chance too.
    crate::platform::secure_input::release_all(cx);
    lock::wipe(cx);
    cx.quit();
}

/// Restart into an installed update once nothing holds it back. GPUI quits
/// this process before the new one starts, so the cleanup is the same as
/// [`quit`]'s. The new one reads the settings, so they are on disk first.
pub(super) fn restart(cx: &mut App) {
    crate::platform::secure_input::release_all(cx);
    lock::wipe(cx);
    SettingsStore::flush(cx);
    cx.restart();
}

/// Store where the user left the window, so the next launch opens there
/// instead of centring a fixed default on whatever display is primary.
fn remember_window_geometry(window: &Window, cx: &mut App) {
    #[cfg(test)]
    stored_geometry::note(window.window_handle());
    let bounds = window.bounds();
    let bounds = super::settings::WindowBoundsSetting {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
    };
    SettingsStore::handle(cx).update(cx, |store, cx| store.remember_window(bounds, cx));
}

/// Closing the window locks the vault and leaves the app running, the way
/// every other Mac password manager behaves: the Dock icon stays and clicking
/// it brings the window back at the unlock screen. Quitting is Cmd+Q.
///
/// Whoever has switched the lock off in the settings gets the window out of
/// sight and nothing else. The vaults stay open for quick access and the menu
/// bar, the auto-lock goes on, a save that runs goes on, and an entry that is
/// not saved is there when the window is back. So nothing holds it back.
///
/// The window is hidden, not destroyed. The auto-sync timer lives on the
/// window's view; tearing it down would silently switch off a feature the
/// user configured. The global shortcuts run at app level
/// (`services::hotkeys`), so they keep working behind the hidden window.
///
/// Native window-close callbacks run while that window is already on GPUI's
/// update stack, so notify it directly instead of resolving `active_window`.
pub(crate) fn request_window_close(window: &mut Window, cx: &mut App) -> bool {
    // Nothing is locked with this one, so no save has to wait for it.
    if start::is_in_front_of_the_main_one(window, cx) {
        start::closed(window, cx);
        return false;
    }
    // The first start always locks: its pages hold a new master password.
    let is_the_main_one = start::handle(cx) != Some(window.window_handle());
    if is_the_main_one && !SettingsStore::handle(cx).read(cx).get().lock_on_close {
        remember_window_geometry(window, cx);
        super::with_shared_shell(cx, |shell, cx| shell.goes_out_of_sight(window, cx));
        activation::hide(cx);
        return false;
    }
    if block_lifecycle_action_while_saving(Some(window), cx) {
        return false;
    }
    if start::closed(window, cx) {
        return false;
    }
    remember_window_geometry(window, cx);
    // Locking is the point: a window that is not on screen must not leave a
    // decrypted vault and a live clipboard behind it.
    lock::lock_all(LockReason::WindowClosed, cx);
    activation::hide(cx);
    // Always veto the platform close. The window stays alive behind the hide.
    false
}

/// The windows whose geometry was stored, on this thread, for the tests:
/// storing it writes the settings file, which tests running side by side
/// share.
#[cfg(test)]
pub(crate) mod stored_geometry {
    use std::cell::RefCell;

    use gpui::AnyWindowHandle;

    thread_local! {
        static STORED: RefCell<Vec<AnyWindowHandle>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note(window: AnyWindowHandle) {
        STORED.with(|stored| stored.borrow_mut().push(window));
    }

    /// The windows noted since the last call, oldest first.
    pub(crate) fn take() -> Vec<AnyWindowHandle> {
        STORED.with(|stored| std::mem::take(&mut *stored.borrow_mut()))
    }
}

/// Cmd+Q and the Quit menu item: remember where the main window is, then
/// quit unless a save or an unsaved entry holds it back. The geometry is the
/// main window's, whichever window is in front.
/// Returns false when the main window has a reason to stay open.
pub(crate) fn quit_from_anywhere(cx: &mut App) -> bool {
    if let Some(main) = real_main_window(cx) {
        let _ = main.update(cx, |_root, window, cx| {
            remember_window_geometry(window, cx);
        });
    }
    request_quit(cx)
}

/// The Close Window menu item and Cmd+W outside the panel's search field:
/// lock and hide the main window while it is the key window. Otherwise, with
/// the quick access panel open, close the panel and nothing else; it is the
/// window in front. The panel may be the window this runs in, so it closes
/// right after.
pub(crate) fn close_main_window(cx: &mut App) {
    if connect::close_in_front(cx)
        || crate::ui::windows::settings::close_in_front(cx)
        || crate::ui::windows::about::close_in_front(cx)
    {
        return;
    }
    let closes = |window: &mut Window, cx: &mut App| {
        request_window_close(window, cx);
    };
    if !in_the_key_window(cx, closes) && crate::ui::windows::panel::is_open(cx) {
        cx.defer(crate::ui::windows::panel::close);
    }
}

/// Runs `f` in the main window or in the one of the first start, if one of
/// them is the key window, and returns whether it was. They are two while the
/// main window is open beside the first start.
fn in_the_key_window(cx: &mut App, f: impl Fn(&mut Window, &mut App)) -> bool {
    let windows = [start::handle(cx), main_window(cx)];
    windows.into_iter().flatten().any(|window| {
        let ran = window.update(cx, |_root, window, cx| {
            let key = window.is_window_active();
            if key {
                f(window, cx);
            }
            key
        });
        ran.unwrap_or(false)
    })
}

/// Cmd+M: minimize the main window or the first start while it is the key
/// window. With the quick access panel in front it does nothing; the panel is
/// not minimized either. "About" stays where it is too: its yellow button is
/// gray, because it is a small window that is read and closed. No password and
/// no word of one is on the picture that the Dock shows.
pub(crate) fn minimize_main_window(cx: &mut App) {
    if connect::minimize_in_front(cx) || crate::ui::windows::settings::minimize_in_front(cx) {
        return;
    }
    in_the_key_window(cx, |window, cx| {
        if !start::cover(window, cx) {
            super::with_shared_shell(cx, |shell, cx| shell.cover_secrets(window, cx));
        }
        minimized::minimize_after_the_next_picture(window);
    });
}

pub fn init(cx: &mut App) {
    // App-global Quit handler. Wired here (not on AppShell) so the action fires
    // independently of whatever view currently holds focus.
    //
    // These three act on the main window, and their keys and menu items
    // usually come from inside it. GPUI runs an app-level handler while the
    // window the action came from is busy dispatching it, and updating that
    // window from the handler finds no window. Deferred, they run once the
    // dispatch is over.
    cx.on_action(|_: &Quit, cx: &mut App| {
        cx.defer(|cx| {
            quit_from_anywhere(cx);
        })
    });
    cx.on_action(|_: &CloseWindow, cx: &mut App| cx.defer(close_main_window));
    cx.on_action(|_: &MinimizeWindow, cx: &mut App| cx.defer(minimize_main_window));

    cx.on_action(|_: &ShowWindow, cx: &mut App| {
        super::show_main_window(cx);
    });

    cx.on_action(|_: &OpenQuickAccess, cx: &mut App| {
        crate::ui::windows::panel::open(cx);
    });

    cx.on_action(|_: &InstallTerminalCommand, cx: &mut App| terminal_command::install(cx));

    // Cmd+L gets here as well if the window in front does not take it, such as
    // "What's New" or a dialog of macOS, and is to lock there too.
    cx.on_action(|_: &LockFromTheMenu, cx: &mut App| {
        cx.defer(|cx| menubar::run_from_a_menu(CommandId::APP_LOCK_ALL, cx))
    });

    cx.on_action(|_: &RestartToUpdate, cx: &mut App| {
        let again = |cx: &mut App| cx.dispatch_action(&RestartToUpdate);
        if main_window_holds_back(again, cx) {
            return;
        }
        restart(cx);
    });

    cx.bind_keys([
        // ⌘O opens the vault switcher. `OpenVault` goes straight to the file
        // dialog, for the menus.
        KeyBinding::new("cmd-o", OpenVaultSwitcher, Some(APP_CONTEXT)),
        KeyBinding::new("enter", SubmitPassword, Some(APP_CONTEXT)),
        KeyBinding::new("escape", CancelUnlock, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-l", LockVault, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-l", LockFromTheMenu, Some(MENU_ONLY_CONTEXT)),
        KeyBinding::new("cmd-l", NothingToLock, Some(MENU_ONLY_CONTEXT)),
        KeyBinding::new("cmd-f", FocusSearch, Some(APP_CONTEXT)),
        // The copy keys, the same as in the quick access panel. The standard
        // copy gesture takes the harmless value of the selected entry, its
        // user name; the password needs Shift and the one-time code Option.
        // Text inputs keep their own, more specific native copy handling for
        // Cmd+C when they have focus. One binding for each action: with two,
        // the menu bar shows the first and a context menu the last.
        KeyBinding::new("cmd-c", CopyUsername, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-shift-c", CopyPassword, Some(APP_CONTEXT)),
        KeyBinding::new("alt-cmd-c", CopyCode, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-shift-u", CopyUsernameFormerKey, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-shift-l", CopyUrl, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-,", OpenSettings, Some(APP_CONTEXT)),
        // Power-shortcut: jump straight to the Sync tab. Same overlay,
        // pre-selected tab.
        KeyBinding::new("cmd-shift-,", OpenSyncSettings, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-n", NewEntry, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-shift-d", ToggleTheme, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-s", SaveVault, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-e", EditEntry, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-d", DuplicateEntry, Some(APP_CONTEXT)),
        KeyBinding::new("cmd-backspace", DeleteEntry, Some(APP_CONTEXT)),
        // ⌘⇧T triggers an in-app auto-type for the currently-selected
        // entry with a 3-second countdown so the user has time to
        // switch to the target window. The global hotkey (configured
        // in Settings, default ⌃⌥⌘V) is the more common entry point
        // and works from any app - `PerformAutoType` is dispatched by
        // `AutoTypeService` directly, no KeyBinding here.
        KeyBinding::new("cmd-shift-t", PerformAutoTypeForSelected, Some(APP_CONTEXT)),
        // No context filter - cmd-q should always quit, even if focus is in
        // some weird state (e.g. inside a modal or before the shell is wired).
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    bind_panel_keys(cx);
    bind_switcher_keys(cx);
    bind_main_window_keys(cx);
    bind_settings_keys(cx);
    // The main window does it itself. This is for when another one is in
    // front, or none.
    cx.on_action(|_: &OpenWhatsNew, cx: &mut App| {
        crate::ui::windows::news::show(crate::news::About::Running, cx);
    });
    cx.on_action(|_: &OpenAbout, cx: &mut App| crate::ui::windows::about::open(cx));

    install_app_menus(cx);
    let command = terminal_command::CommandService::handle(cx);
    cx.observe(&command, |_, cx| install_app_menus(cx)).detach();
}

/// The vault switcher's keys. The field passes Return on to the card around
/// it, and Escape to the window, which closes whatever lies over it.
fn bind_switcher_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SwitcherUp, Some(SWITCHER_CONTEXT)),
        KeyBinding::new("down", SwitcherDown, Some(SWITCHER_CONTEXT)),
        KeyBinding::new("up", SwitcherUp, Some(SWITCHER_FIELD_CONTEXT)),
        KeyBinding::new("down", SwitcherDown, Some(SWITCHER_FIELD_CONTEXT)),
        KeyBinding::new("enter", SwitcherChoose, Some(SWITCHER_CONTEXT)),
    ]);
}

/// Cmd+1 to Cmd+9. GPUI takes the keys of a binding made in the code as a
/// fixed text.
const NUMBER_KEYS: [&str; 9] = [
    "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
];

/// The quick access panel's keys. They come after the GPUI Kit's, which
/// `gpui_component::init` registers first, and after the app-wide ones, so
/// that where two bindings rank the same the panel's wins.
///
/// GPUI ranks a binding without a context as deep as the focused element,
/// above any binding on an element around it. The app-wide `cmd-w` would
/// therefore beat a binding on the panel's root, so the panel binds Cmd+W
/// on the search field: there the two rank the same and the later one, the
/// panel's, wins. While Tab has taken the focus to a card or a button, the
/// app-wide one closes the panel (`close_main_window`). The arrows, Cmd+C and Cmd+1
/// to Cmd+9 are bound twice for the same reason, on the field, where the Kit
/// has bindings of its own, and on the panel around it. Cmd+W and Escape
/// close the panel and nothing else. Return and Escape go to the field first, which
/// passes them on to the panel's root.
fn bind_panel_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(
            "escape",
            ClosePanel {
                clear_search_first: true,
            },
            Some(PANEL_CONTEXT),
        ),
        KeyBinding::new(
            "cmd-w",
            ClosePanel {
                clear_search_first: false,
            },
            Some(PANEL_FIELD_CONTEXT),
        ),
        KeyBinding::new("enter", PanelPrimary, Some(PANEL_CONTEXT)),
        KeyBinding::new(PANEL_ACTIONS_KEYS, PanelActions, Some(PANEL_CONTEXT)),
        KeyBinding::new("cmd-shift-c", PanelCopyPassword, Some(PANEL_CONTEXT)),
        KeyBinding::new("alt-cmd-c", PanelCopyCode, Some(PANEL_CONTEXT)),
        KeyBinding::new("cmd-shift-l", PanelCopyAddress, Some(PANEL_CONTEXT)),
        KeyBinding::new("alt-enter", PanelOpenAddress, Some(PANEL_CONTEXT)),
        KeyBinding::new("cmd-o", PanelShowInApp, Some(PANEL_CONTEXT)),
        KeyBinding::new("cmd-l", PanelLockAll, Some(PANEL_CONTEXT)),
        KeyBinding::new("cmd-,", PanelSettings, Some(PANEL_CONTEXT)),
        KeyBinding::new("up", PanelMoveUp, Some(PANEL_FIELD_CONTEXT)),
        KeyBinding::new("down", PanelMoveDown, Some(PANEL_FIELD_CONTEXT)),
        // Cmd+C copies the user name, unless text is selected in the field:
        // then the panel hands the key back and the field copies that text.
        KeyBinding::new("cmd-c", PanelCopyUsername, Some(PANEL_FIELD_CONTEXT)),
    ]);
    cx.bind_keys((1..=9u8).zip(NUMBER_KEYS).map(|(number, keys)| {
        KeyBinding::new(keys, PanelSelect { number }, Some(PANEL_FIELD_CONTEXT))
    }));
    cx.bind_keys([
        KeyBinding::new("cmd-n", PanelNewEntry, Some(PANEL_CONTEXT)),
        KeyBinding::new("alt-cmd-g", PanelGeneratePassword, Some(PANEL_CONTEXT)),
        KeyBinding::new("up", PanelMoveUp, Some(PANEL_CONTEXT)),
        KeyBinding::new("down", PanelMoveDown, Some(PANEL_CONTEXT)),
        KeyBinding::new("cmd-c", PanelCopyUsername, Some(PANEL_CONTEXT)),
    ]);
    cx.bind_keys(
        (1..=9u8).zip(NUMBER_KEYS).map(|(number, keys)| {
            KeyBinding::new(keys, PanelSelect { number }, Some(PANEL_CONTEXT))
        }),
    );
}

/// The keys of the main window while a vault shows in it.
fn bind_main_window_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", MainMoveUp, Some(MAIN_CONTEXT)),
        KeyBinding::new("down", MainMoveDown, Some(MAIN_CONTEXT)),
        KeyBinding::new("home", MainFirst, Some(MAIN_CONTEXT)),
        KeyBinding::new("end", MainLast, Some(MAIN_CONTEXT)),
        KeyBinding::new("home", MainFirst, Some(MAIN_FIELD_CONTEXT)),
        KeyBinding::new("end", MainLast, Some(MAIN_FIELD_CONTEXT)),
        KeyBinding::new("up", MainMoveUp, Some(MAIN_FIELD_CONTEXT)),
        KeyBinding::new("down", MainMoveDown, Some(MAIN_FIELD_CONTEXT)),
        KeyBinding::new("enter", MainPrimary, Some(MAIN_CONTEXT)),
        KeyBinding::new("escape", MainEscape, Some(MAIN_CONTEXT)),
        KeyBinding::new("cmd-y", MainShowPassword, Some(MAIN_CONTEXT)),
        KeyBinding::new("cmd-z", MainUndo, Some(MAIN_CONTEXT)),
        KeyBinding::new("cmd-backspace", MainDiscard, Some(MAIN_QUESTION_CONTEXT)),
        // Duplicating an entry keeps its place in the menus, without a key:
        // they would show one that does something else.
        KeyBinding::new("cmd-d", MainToggleStar, Some(MAIN_CONTEXT)),
        KeyBinding::new(
            "cmd-d",
            Unbind(DuplicateEntry.name().into()),
            Some(APP_CONTEXT),
        ),
        KeyBinding::new("cmd-shift-n", MainNewFolder, Some(MAIN_CONTEXT)),
        // macOS's own key for the menu of the right mouse button.
        KeyBinding::new("ctrl-enter", MainRowMenu, Some(MAIN_CONTEXT)),
        KeyBinding::new("cmd-r", SyncNow, Some(MAIN_CONTEXT)),
        KeyBinding::new("ctrl-cmd-s", MainToggleSidebar, Some(MAIN_CONTEXT)),
        KeyBinding::new("cmd-c", MainCopyInField, Some(MAIN_FIELD_CONTEXT)),
    ]);
    crate::ui::ds::components::security::bind_keys(cx);
    crate::ui::windows::news::bind_keys(cx);
    crate::ui::windows::about::bind_keys(cx);
}

/// The keys of the settings window, and what opens it from the one of the
/// first start, which locks as well, or brings it back to the front from
/// the menu while it is not the main window that has the keyboard.
fn bind_settings_keys(cx: &mut App) {
    cx.on_action(|_: &OpenSettings, cx: &mut App| crate::ui::windows::settings::open(None, cx));
    cx.bind_keys([
        KeyBinding::new("cmd-,", OpenSettings, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("cmd-l", LockVault, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("cmd-,", OpenSettings, Some(START_CONTEXT)),
        KeyBinding::new("cmd-l", LockVault, Some(START_CONTEXT)),
    ]);
    cx.bind_keys((1..=9).zip(NUMBER_KEYS).map(|(number, keys)| {
        KeyBinding::new(keys, SettingsSelect { number }, Some(SETTINGS_CONTEXT))
    }));
}

/// What the menus at the top of the screen were put up for.
#[derive(Clone, Copy, PartialEq)]
struct MenusFor {
    language: Language,
    /// A vault is unlocked, in the main window or behind it.
    can_lock: bool,
}

impl Global for MenusFor {}

/// Puts the menus up again once the app shows another language. Whatever
/// changes the language draws every window anew and says nothing else about
/// it, so this belongs to each frame.
pub fn menus_follow_the_language(cx: &mut App) {
    let language = current_language();
    put_up_for(|shown| MenusFor { language, ..shown }, cx);
}

/// From now on "Lock Everything" is gray while there is nothing to lock.
pub fn menus_follow_the_lock(state: &Entity<AppState>, cx: &mut App) {
    let follow = |state: Entity<AppState>, cx: &mut App| {
        let can_lock = state.read(cx).has_any_unlocked();
        put_up_for(|shown| MenusFor { can_lock, ..shown }, cx);
    };
    cx.observe(state, follow).detach();
    follow(state.clone(), cx);
}

/// Puts the menus up again if that changes them. Before the app has any there
/// is nothing to change.
fn put_up_for(change: impl FnOnce(MenusFor) -> MenusFor, cx: &mut App) {
    let Some(shown) = cx.try_global::<MenusFor>().copied() else {
        return;
    };
    let now = change(shown);
    if now != shown {
        // Noted before they are up: every open window asks in the same frame.
        cx.set_global(now);
        cx.defer(install_app_menus);
    }
}

/// Register the application-level menu bar. On macOS this populates the
/// standard `FerrisPass` menu shown next to the Apple logo (About,
/// Preferences, Quit, …). On Linux and Windows the GPUI platform layer
/// treats `set_menus` as a no-op, so calling it unconditionally is safe
/// and the same action dispatches still work - the items are simply not
/// rendered in a system menu bar.
fn install_app_menus(cx: &mut App) {
    let can_lock = can_lock(cx);
    cx.set_global(MenusFor {
        language: current_language(),
        can_lock,
    });
    let app_menu = app_menu(cx);
    let windows = tr!("menu.window.title");
    let help = tr!("menu.help.title");
    cx.set_menus([
        app_menu,
        file_menu(),
        // The standard editing commands work in every text field through
        // gpui-component's own bindings, but without menu items macOS shows
        // no shortcuts for them and VoiceOver cannot reach them at all.
        Menu::new(tr!("menu.edit.title")).items([
            MenuItem::os_action(tr!("menu.edit.undo"), input::Undo, OsAction::Undo),
            MenuItem::os_action(tr!("menu.edit.redo"), input::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(tr!("menu.edit.cut"), input::Cut, OsAction::Cut),
            MenuItem::os_action(tr!("menu.edit.copy"), input::Copy, OsAction::Copy),
            MenuItem::os_action(tr!("menu.edit.paste"), input::Paste, OsAction::Paste),
            MenuItem::os_action(
                tr!("menu.edit.select_all"),
                input::SelectAll,
                OsAction::SelectAll,
            ),
            MenuItem::separator(),
            MenuItem::action(tr!("menu.edit.new_entry"), NewEntry),
            MenuItem::action(tr!("menu.edit.new_folder"), MainNewFolder),
            MenuItem::action(tr!("menu.edit.edit_entry"), EditEntry),
            MenuItem::action(tr!("menu.edit.duplicate_entry"), DuplicateEntry),
            MenuItem::action(tr!("menu.edit.move_entry"), MoveEntryToGroup),
            MenuItem::action(tr!("menu.edit.entry_to_trash"), DeleteEntry),
            MenuItem::separator(),
            MenuItem::action(tr!("menu.edit.copy_user"), CopyUsername),
            MenuItem::action(tr!("menu.edit.copy_password"), CopyPassword),
            MenuItem::action(tr!("menu.edit.copy_code"), CopyCode),
            MenuItem::action(tr!("menu.edit.copy_address"), CopyUrl),
            MenuItem::separator(),
            MenuItem::action(tr!("menu.edit.type_elsewhere"), PerformAutoTypeForSelected),
        ]),
        Menu::new(tr!("menu.view.title")).items([
            MenuItem::action(tr!("menu.view.find"), FocusSearch),
            MenuItem::action(tr!("menu.view.light_or_dark"), ToggleTheme),
            MenuItem::separator(),
            MenuItem::action(tr!("menu.view.sync_settings"), OpenSyncSettings),
        ]),
        Menu::new(windows.clone()).items([
            MenuItem::action(tr!("menu.window.minimize"), MinimizeWindow),
            MenuItem::separator(),
            MenuItem::action(tr!("menu.window.open_app"), ShowWindow),
            MenuItem::action(tr!("menu.window.quick_access"), OpenQuickAccess),
        ]),
        Menu::new(help.clone()).items([MenuItem::action(tr!("menu.help.whats_new"), OpenWhatsNew)]),
    ]);
    named_menus::are_called(&windows, &help);
    super::services::dock::put_up(cx);
}

fn file_menu() -> Menu {
    Menu::new(tr!("menu.file.title")).items([
        MenuItem::action(tr!("menu.file.new_vault"), CreateVault),
        MenuItem::action(tr!("menu.file.switch_vault"), OpenVaultSwitcher),
        MenuItem::separator(),
        MenuItem::action(tr!("menu.file.save_vault"), SaveVault),
        MenuItem::separator(),
        MenuItem::action(tr!("menu.file.close_window"), CloseWindow),
    ])
}

fn can_lock(cx: &App) -> bool {
    cx.try_global::<MenusFor>()
        .is_some_and(|menus| menus.can_lock)
}

/// The menu with the name of the app. The command for Terminal is on it until
/// it is installed; from then on the settings have a row to remove it.
fn app_menu(cx: &mut App) -> Menu {
    let lock = tr!("menu.app.lock_all");
    let lock = if can_lock(cx) {
        MenuItem::action(lock, LockFromTheMenu)
    } else {
        MenuItem::action(lock, NothingToLock)
    };
    let command = terminal_command::CommandService::handle(cx);
    let offer = command
        .read(cx)
        .is_on_offer()
        .then(|| MenuItem::action(tr!("app_settings.terminal.menu"), InstallTerminalCommand));
    Menu::new("FerrisPass").items(
        [
            MenuItem::action(tr!("menu.app.about"), OpenAbout),
            MenuItem::separator(),
            MenuItem::action(tr!("menu.app.settings"), OpenSettings),
        ]
        .into_iter()
        .chain(offer)
        .chain([
            MenuItem::separator(),
            lock,
            MenuItem::separator(),
            MenuItem::action(tr!("menu.app.quit"), Quit),
        ]),
    )
}

/// What the menus at the top of the screen are called.
#[cfg(test)]
pub(crate) fn menu_titles(cx: &mut gpui::TestAppContext) -> Vec<SharedString> {
    let menus = cx.update(|cx| cx.get_menus()).unwrap_or_default();
    menus.into_iter().map(|menu| menu.name).collect()
}

/// What the item called `name` in the menu of the app does at the moment.
#[cfg(test)]
pub(crate) fn in_the_app_menu(cx: &mut gpui::TestAppContext, name: &str) -> Box<dyn gpui::Action> {
    let menus = cx.update(|cx| cx.get_menus()).expect("the menus");
    let items = menus.into_iter().next().expect("the menu of the app").items;
    let mut actions = items.into_iter().filter_map(|item| match item {
        gpui::OwnedMenuItem::Action {
            name: its, action, ..
        } => (its == name).then_some(action),
        _ => None,
    });
    actions.next().expect("the item")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::services::clipboard::ClipboardService;
    use crate::app::services::terminal_command::fake::{self as terminal, Disk};
    use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
    use crate::i18n::shown_in;
    use crate::platform::secure_input::{self, fake::FakeApi};
    use gpui::{AppContext as _, OwnedMenuItem, TestAppContext};

    fn offers_the_command(cx: &mut TestAppContext) -> bool {
        cx.update(app_menu)
            .items
            .iter()
            .any(|item| matches!(item, MenuItem::Action { action, .. } if action.partial_eq(&InstallTerminalCommand)))
    }

    /// The names of the menus and of what is on them, from left to right.
    fn menus(cx: &mut TestAppContext) -> Vec<(String, Vec<String>)> {
        let menus = cx.update(|cx| cx.get_menus()).expect("the menus");
        let menus = menus.into_iter().map(|menu| {
            let items = menu.items.into_iter().filter_map(|item| match item {
                OwnedMenuItem::Action { name, .. } => Some(name),
                _ => None,
            });
            (menu.name.to_string(), items.collect())
        });
        menus.collect()
    }

    /// What every app on a Mac calls the same, and what is FerrisPass's own.
    #[gpui::test]
    fn the_menus_follow_the_language_while_the_app_runs(cx: &mut TestAppContext) {
        terminal::reset(Disk::Free);
        cx.update(init);
        let english = menus(cx);
        assert_eq!(
            menu_titles(cx),
            ["FerrisPass", "File", "Edit", "View", "Window", "Help"]
        );
        assert_eq!(named_menus::fake::names(), ["Window", "Help"]);

        shown_in::with(Language::German, || {
            cx.update(menus_follow_the_language);
            let german = menus(cx);
            assert_eq!(
                menu_titles(cx),
                [
                    "FerrisPass",
                    "Ablage",
                    "Bearbeiten",
                    "Darstellung",
                    "Fenster",
                    "Hilfe"
                ]
            );
            assert_eq!(named_menus::fake::names(), ["Fenster", "Hilfe"]);
            assert_eq!(
                german[0].1,
                [
                    "Über FerrisPass",
                    "Einstellungen …",
                    "Befehl ferrispass-cli installieren …",
                    "Alles sperren",
                    "FerrisPass beenden"
                ]
            );
            assert_eq!(
                german[2].1[..6],
                [
                    "Widerrufen",
                    "Wiederholen",
                    "Ausschneiden",
                    "Kopieren",
                    "Einsetzen",
                    "Alles auswählen"
                ]
            );
            assert_eq!(german[4].1[0], "Im Dock ablegen");
            for (menu, there) in english.iter().zip(&german) {
                assert_eq!(menu.1.len(), there.1.len());
                for (word, there) in menu.1.iter().zip(&there.1) {
                    assert_ne!(word, there, "the same in both languages");
                }
            }
        });
        cx.update(menus_follow_the_language);
        assert!(menus(cx) == english, "and back again");
    }

    #[gpui::test]
    fn a_new_vault_is_the_first_item_of_the_file_menu(_cx: &mut TestAppContext) {
        let first = || match file_menu().items.remove(0) {
            MenuItem::Action { name, action, .. } => {
                (name.to_string(), action.partial_eq(&CreateVault))
            }
            _ => panic!("an item with a command"),
        };
        assert_eq!(first(), ("New Vault…".to_owned(), true));
        shown_in::with(Language::German, || {
            assert_eq!(first().0, "Neuer Tresor …");
        });
    }

    /// The menus are put up once for a language and not in every frame, however
    /// many windows ask in the one where the language changes.
    #[gpui::test]
    fn a_frame_in_the_same_language_leaves_the_menus_alone(cx: &mut TestAppContext) {
        terminal::reset(Disk::Free);
        cx.update(menus_follow_the_language);
        assert!(menus(cx).is_empty(), "none before the app has any");
        cx.update(init);
        let before = named_menus::fake::times();
        cx.update(menus_follow_the_language);
        assert_eq!(named_menus::fake::times(), before);
        shown_in::with(Language::German, || {
            cx.update(|cx| {
                for _window in 0..3 {
                    menus_follow_the_language(cx);
                }
            });
            assert_eq!(named_menus::fake::times(), before + 1);
        });
    }

    /// The item has another action once there is something to lock. It shows
    /// its key with both, and that key belongs to no window. The menus are put
    /// up for that change and for no other of the vaults.
    #[gpui::test]
    fn the_lock_in_the_app_menu_follows_the_vaults(cx: &mut TestAppContext) {
        terminal::reset(Disk::Free);
        cx.update(init);
        let state = cx.new(|_| AppState::default());
        cx.update(|cx| menus_follow_the_lock(&state, cx));
        cx.run_until_parked();
        let put_up = named_menus::fake::times();
        let is_on = |cx: &mut TestAppContext| {
            let action = in_the_app_menu(cx, &tr!("menu.app.lock_all"));
            cx.update(|cx| {
                let keymap = cx.key_bindings();
                let keymap = keymap.borrow();
                let mut keys = keymap.bindings_for_action(action.as_ref());
                let key = keys.next().expect("its key");
                assert_eq!(
                    key.keystrokes()[0].unparse(gpui::OperatingSystem::Mac),
                    "cmd-l"
                );
                let context = key.predicate().expect("a context").to_string();
                assert_eq!(context, MENU_ONLY_CONTEXT);
                assert!(keys.next().is_none(), "one key");
            });
            action.partial_eq(&LockFromTheMenu)
        };
        assert!(!is_on(cx), "no vault");
        let change = |cx: &mut TestAppContext, change: fn(&mut AppState)| {
            state.update(cx, |state, cx| {
                change(state);
                cx.notify();
            });
            cx.run_until_parked();
        };
        let open = |state: &mut AppState| {
            let home = std::path::Path::new("/nonexistent/Home.kdbx");
            state.open_in_front_for_test(home, keepass::Database::new());
        };
        change(cx, open);
        assert!(is_on(cx));
        change(cx, |_| ());
        assert_eq!(named_menus::fake::times(), put_up + 1);
        shown_in::with(Language::German, || {
            cx.update(menus_follow_the_language);
            assert!(is_on(cx), "also in the other language");
        });
        cx.update(menus_follow_the_language);
        state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        cx.run_until_parked();
        assert!(!is_on(cx));
        assert_eq!(named_menus::fake::times(), put_up + 4);
    }

    #[gpui::test]
    fn the_app_menu_offers_the_command_until_it_is_installed(cx: &mut TestAppContext) {
        terminal::reset(Disk::Free);
        cx.update(init);
        assert!(offers_the_command(cx));
        cx.update(|cx| cx.dispatch_action(&InstallTerminalCommand));
        cx.run_until_parked();
        assert_eq!(terminal::asked(), 1);
        assert!(!offers_the_command(cx));

        terminal::put(Disk::SomethingElse);
        cx.update(terminal_command::look_again);
        assert!(offers_the_command(cx), "the way to learn what is there");
        terminal::put(Disk::Unavailable);
        cx.update(terminal_command::look_again);
        assert!(!offers_the_command(cx));
    }

    /// Whoever quits reads in their own language why nothing happens yet.
    #[test]
    fn what_holds_quitting_back_is_said_in_both_languages() {
        let vaults = ["Privat.kdbx", "Team.kdbx"].map(String::from);
        for (waits, english, german) in [
            (
                QuitWaits::ForASave,
                "FerrisPass is still saving",
                "FerrisPass sichert deine Änderungen noch",
            ),
            (
                QuitWaits::WithAWarning(vaults[..1].to_vec()),
                "The last changes to “Privat.kdbx” are not",
                "Die letzten Änderungen an „Privat.kdbx“ stehen",
            ),
            (
                QuitWaits::WithAWarning(vaults.to_vec()),
                "files yet: Privat.kdbx, Team.kdbx. If",
                "Dateien stehen: Privat.kdbx, Team.kdbx. Beendest",
            ),
        ] {
            assert!(why_it_waits(&waits).contains(english), "{english}");
            shown_in::with(Language::German, || {
                assert!(why_it_waits(&waits).contains(german), "{german}");
            });
        }
    }

    /// Cmd+Q, the Quit menu item and "Restart to update" let go of secure
    /// event input before macOS is asked to quit, the way they clear the
    /// clipboard. The test platform's quit does nothing, so only that direct
    /// release can have run here.
    #[gpui::test]
    fn quitting_releases_secure_input(cx: &mut TestAppContext) {
        let fake = cx.update(|cx| {
            ClipboardService::install_for_test(
                cx,
                Box::new(FakePasteboard::new(AccessBehavior::Default)),
            );
            secure_input::fake::install(cx, FakeApi::new())
        });

        let guard = cx.update(|cx| secure_input::hold(cx)).expect("hold");
        cx.update(quit);
        assert!(!fake.held(), "quitting left secure event input on");
        drop(guard);

        let guard = cx.update(|cx| secure_input::hold(cx)).expect("hold");
        cx.update(restart);
        assert!(
            !fake.held(),
            "restarting to update left secure event input on"
        );
        drop(guard);

        assert_eq!(fake.api.enables(), 2);
        assert_eq!(fake.api.disables(), 2);
    }
}
