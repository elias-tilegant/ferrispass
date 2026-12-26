//! The root view of the main window. The type, its fields and its
//! constructor are here; the methods are split by concern into the
//! submodules.

use crate::news::About;
use crate::ui::windows::held_file::HeldFile;
use crate::ui::windows::news::NewsPane;
use crate::{
    app::{
        AppSettings, AppState, Held, Overlay,
        actions::{
            APP_CONTEXT, AddSharePointVault, CancelUnlock, CopyCode, CopyPassword, CopyUrl,
            CopyUsername, CopyUsernameFormerKey, CreateVault, DeleteEntry, DuplicateEntry,
            EditEntry, GeneratePassword, InstallUpdate, LockVault, MoveEntryToGroup, NewEntry,
            OpenAbout, OpenReconnect, OpenSettings, OpenSyncSettings, OpenVault, OpenVaultSwitcher,
            OpenWhatsNew, PerformAutoType, PerformAutoTypeForSelected, SaveVault, SubmitPassword,
            SyncNow, ToggleTheme,
        },
        services::{
            lock::{self as lock_service, LockReason, LockService, Locked},
            settings::{SettingsEvent, SettingsStore},
        },
    },
    autotype,
    keepass::KeePassRepository,
    platform::secure_input::{self, HoldError, SecureInputGuard},
    ui::{
        ds::{components::after_the_caret, motion::Moment},
        widgets::secret_input::SecretInput,
        windows::main::MainView,
    },
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement as _, ParentElement as _, PathPromptOptions, Render,
    SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _,
    input::{InputEvent, InputState},
};
pub use lock_screen::LockScreen;
use lock_screen::{Leaving, LockParts, LockVisit};
pub use lock_waits::WaitingLock;
use std::path::PathBuf;
use std::time::Duration;
use zeroize::Zeroizing;

mod added_vault;
mod auto_type;
mod commands;
mod handlers;
mod held_file;
mod inputs;
mod lock;
mod lock_screen;
mod lock_waits;
mod new_window;
mod news;
mod notices;
mod render;
mod secrets;
mod tasks;
mod unlock;

pub struct AppShell {
    state: Entity<AppState>,
    /// What shows an open vault.
    main_view: Entity<MainView>,
    /// A file from the Finder is over the window.
    held_file: Option<HeldFile>,
    /// The page about a version, while no vault shows that it could be in.
    news_alone: Option<(About, Entity<NewsPane>)>,
    password_input: Entity<InputState>,
    /// The password that was sent, while its vault opens and "Enable Touch ID"
    /// was ticked, with the number of the attempt. A lock drops it.
    password_to_enroll: Option<(u64, Zeroizing<String>)>,
    /// Keeps secure event input on while the master password field has
    /// focus, so other programs on this Mac don't see what is typed there.
    /// Dropped when the field loses focus, when the window stops being the
    /// active one, and at lock.
    secure_input: Option<SecureInputGuard>,
    keyfile_input: Entity<InputState>,
    /// Isolated overlay view for the vault switcher. Its input changes only
    /// re-render this child view, not the whole vault browser behind it.
    vault_switcher: Entity<crate::ui::screens::vault_switcher::VaultSwitcher>,
    /// The shell's own focus handle. We `track_focus` it on the root div so the
    /// app always has a focused element in the dispatch path - without this,
    /// GPUI has nothing to walk and `cmd-f`-style key bindings never fire when
    /// the user hasn't clicked into a specific input yet.
    focus_handle: FocusHandle,
    /// The focus of whatever lies over the view as a dialog, and which
    /// dialog that was when the state last changed.
    dialog_focus: FocusHandle,
    dialog_seen: Option<std::mem::Discriminant<Overlay>>,
    /// The slip with what came by itself, for the view and for the lock screen.
    notices: Entity<crate::ui::windows::main::Notices>,
    /// The focus while the sheet about a failed save is open.
    save_advice_focus: FocusHandle,
    /// The vault on screen and whether it was open, as last seen by the
    /// state observer. A change empties the editor and the unlock form before
    /// the other vault is rendered.
    vault_seen: (Option<PathBuf>, bool),
    /// Periodic background auto-sync + token keep-alive. Runs only while a
    /// synced vault is in memory AND `settings.auto_sync_secs` is set
    /// (managed by the state observer and
    /// `on_settings_event`). Each tick pulls remote changes and refreshes
    /// the OAuth token, keeping the refresh token's inactivity window
    /// alive. Drop = cancel.
    auto_sync_task: Option<Task<()>>,
    /// The app's settings, changed by the Settings overlay through
    /// `update_settings`.
    settings: Entity<SettingsStore>,
    /// Vault for which this visit to the unlock screen already launched an
    /// automatic Touch ID prompt. Cleared after leaving AwaitingPassword so
    /// a later lock can auto-prompt again without looping after cancellation.
    automatic_biometric_attempted_for: Option<PathBuf>,
    /// macOS withdrew the last Touch ID prompt because the window lost
    /// focus. The next activation clears `automatic_biometric_attempted_for`
    /// so the automatic prompt runs again, once, when the user is back.
    automatic_biometric_interrupted: bool,
    /// An interruption that arrived with the window already back in front
    /// re-runs the automatic prompt at once, but only once per return to
    /// the window, so a prompt macOS keeps withdrawing cannot loop.
    automatic_biometric_rearmed: bool,
    /// Vault whose header pre-check (`pending_kdf_confirmation`) has been
    /// started for the current stay on the unlock screen. Cleared when the
    /// unlock screen goes away, so coming back to it checks again.
    kdf_check_started_for: Option<PathBuf>,
    /// What the lock screen remembers about the vault on it.
    visit: LockVisit,
    lock_parts: LockParts,
    /// The lock screen as it fades over the vault that has just opened.
    leaving: Option<Leaving>,
    /// Lets Ferris wake up once per unlock.
    moment: Moment,
    /// Caps Lock, as the lock screen last showed it.
    caps_lock: bool,
    /// Handle to the window that hosts this shell. Captured at
    /// construction so the global-hotkey poll task can dispatch
    /// `perform_auto_type` directly into this window's context - bypassing
    /// `App::dispatch_action`, which routes through `active_window()` and
    /// no-ops when FerrisPass isn't the OS-focused app (exactly the
    /// case a global hotkey is for).
    window_handle: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

/// Countdown for the in-app ⌘⇧T (PerformAutoTypeForSelected) route.
/// Mirrors KeePass's classic "type-in-3-seconds" pattern: the user
/// presses the shortcut from inside FerrisPass, switches to the
/// target window before the countdown ends, and we type into
/// whatever has focus then. 3 s is the KeePass default and feels
/// right in practice.
const AUTO_TYPE_COUNTDOWN_SECS: u64 = 3;

impl AppShell {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(after_the_caret(crate::tr!("glossary.password.master")))
        });
        SecretInput::made_masked(&password_input, cx);
        let keyfile_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::tr!("lock.key_file.placeholder"))
        });
        let settings = SettingsStore::handle(cx);

        let focus_handle = cx.focus_handle();
        let notices =
            cx.new(|cx| crate::ui::windows::main::Notices::new(state.clone(), window, cx));
        // Grab focus immediately so cmd-f / cmd-l / cmd-, fire on the very first
        // keystroke. Without this the window has no focused element until the
        // user clicks something, and key dispatch has no path to walk.
        window.focus(&focus_handle, cx);

        let shell = cx.weak_entity();
        let vault_switcher = cx.new(
            |cx: &mut Context<crate::ui::screens::vault_switcher::VaultSwitcher>| {
                crate::ui::screens::vault_switcher::VaultSwitcher::new(
                    shell,
                    state.clone(),
                    window,
                    cx,
                )
            },
        );

        let vault_seen = state.read(cx).vault_on_screen();
        let lock_service = crate::app::services::lock::install(&state, cx);
        let password_focus = password_input.read(cx).focus_handle(cx);
        let keyfile_focus = keyfile_input.read(cx).focus_handle(cx);

        let _subscriptions = vec![
            cx.observe_in(&state, window, |shell: &mut AppShell, state, window, cx| {
                // Start/stop the background auto-sync + keep-alive timer in
                // step with whether a synced vault is currently in memory.
                shell.sync_auto_sync_task(cx);
                // Reacting to a state change, not to a paint: this writes
                // `automatic_biometric_attempted_for`, and doing that from
                // `render` mutated shell state during layout.
                shell.sync_unlock_form(window, cx);
                shell.sync_kdf_check(cx);
                shell.sync_lock_visit(window, cx);
                shell.schedule_automatic_biometric_unlock(window, cx);
                shell.show_what_is_to_be_said(window, cx);
                let vault = state.read(cx).vault_on_screen();
                if shell.vault_seen != vault {
                    shell.vault_seen = vault;
                    shell.clear_unlock_form(window, cx);
                }
                shell.news_follow(window, cx);
                shell.dialog_takes_the_focus(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&password_input, window, Self::on_password_input_event),
            // Whatever fills or empties it: the idle lock takes it away.
            cx.observe(&password_input, |shell, password, cx| {
                let is_typed = !password.read(cx).value().is_empty();
                shell.state.update(cx, |state, cx| {
                    state.set_held(Held::TypedInMain, is_typed, cx);
                });
            }),
            // The field goes with the window.
            cx.on_release(|shell, cx| {
                shell.state.update(cx, |state, cx| {
                    state.set_held(Held::TypedInMain, false, cx);
                });
            }),
            cx.on_focus_in(&password_focus, window, |shell, _, cx| {
                shell.hold_secure_input(cx);
            }),
            cx.on_focus_out(&password_focus, window, |shell, _, _, _| {
                shell.secure_input = None;
            }),
            cx.on_focus_in(&keyfile_focus, window, |shell, _, cx| {
                shell.show_end_of_lock_screen(cx);
            }),
            // A field that goes away with the focus still in it, such as the
            // password field after an unlock, leaves the window without any.
            // The shortcuts are bound to the shell, so Cmd+L would do nothing
            // until the next click. The focus goes to whatever held the field:
            // the shell, or a dialog that is still open.
            cx.on_focus_lost(window, |shell, window, cx| {
                if let Some(target) = window.focus_lost_restore_target(cx) {
                    window.focus(&target, cx);
                    if target != shell.focus_handle {
                        return;
                    }
                    if let Some(view) = shell.shown_main_view(window, cx) {
                        view.update(cx, |view, cx| view.take_focus(window, cx));
                    }
                    // GPUI says so at the end of a frame and draws no other
                    // one by itself. What has the focus now would not show it.
                    cx.defer_in(window, |_, window, _| window.refresh());
                }
            }),
            cx.subscribe_in(&keyfile_input, window, Self::on_keyfile_input_event),
            // The automatic Touch ID prompt only runs with the window in
            // front (see `schedule_automatic_biometric_unlock`), so coming
            // back to it is when a held-back or interrupted prompt runs.
            //
            // Secure event input is on for the whole login session while we
            // hold it, so it goes as soon as another app is in front. GPUI
            // reports the focus leaving the field too, but only with the next
            // frame, and a window that is hidden may not draw one.
            cx.observe_window_activation(window, move |shell: &mut AppShell, window, cx| {
                if !window.is_window_active() {
                    shell.secure_input = None;
                    // Nothing moves in a window that is not in front.
                    shell.leaving = None;
                    return;
                }
                // The app menu offers the command for Terminal until it is
                // installed, which can happen outside of FerrisPass.
                crate::app::services::terminal_command::look_again(cx);
                shell.automatic_biometric_rearmed = false;
                if std::mem::take(&mut shell.automatic_biometric_interrupted) {
                    shell.automatic_biometric_attempted_for = None;
                }
                shell.schedule_automatic_biometric_unlock(window, cx);
                shell.lock_screen_is_back(window, cx);
                // Somebody may come from Finder, where a copy went into the
                // trash.
                (shell.state).update(cx, |state, cx| state.look_after_notices(cx));
                // Last, since the caret may have come into the field just now.
                if password_focus.is_focused(window) {
                    shell.hold_secure_input(cx);
                }
            }),
            // "System" has to mean "follow the system", not "read it once at
            // startup": macOS switches appearance at sunset for a lot of
            // people.
            cx.observe_window_appearance(window, |shell: &mut AppShell, window, cx| {
                let settings = shell.settings(cx);
                let (choice, text_size) = (settings.theme, settings.text_size);
                if choice == crate::app::settings::ThemeChoice::System {
                    crate::ui::ds::apply_choice(choice, text_size, Some(window), cx);
                }
            }),
            cx.subscribe(&settings, Self::on_settings_event),
            cx.subscribe_in(&lock_service, window, Self::on_locked),
            crate::ui::windows::input::follow(window, cx),
        ];
        // After the shell listens to the state. An unlock reaches the two in
        // this order: the shell takes the keyboard out of the password field,
        // and the view brings it to its list.
        let main_view = Self::view_of_the_vaults(&state, &focus_handle, &notices, window, cx);

        let mut shell = Self {
            state,
            main_view,
            held_file: None,
            news_alone: None,
            password_input,
            password_to_enroll: None,
            secure_input: None,
            keyfile_input,
            vault_switcher,
            focus_handle,
            dialog_focus: cx.focus_handle(),
            dialog_seen: None,
            notices,
            save_advice_focus: cx.focus_handle(),
            vault_seen,
            auto_sync_task: None,
            settings,
            automatic_biometric_attempted_for: None,
            automatic_biometric_interrupted: false,
            automatic_biometric_rearmed: false,
            kdf_check_started_for: None,
            visit: LockVisit::default(),
            lock_parts: LockParts::new(cx),
            leaving: None,
            moment: Moment::new(),
            caps_lock: false,
            window_handle: window.window_handle(),
            _subscriptions,
        };
        // Bring up the global shortcuts the settings ask for: the quick
        // access one unless it is switched off, the Auto-Type one if the
        // user enabled it. `sync_auto_type_listener` is the only entry
        // point, and with both off it registers nothing.
        shell.sync_auto_type_listener(cx);
        shell.sync_unlock_form(window, cx);
        // A launch that resumes the last vault is already on the unlock
        // screen before this shell exists, and the state observer only runs
        // on the next change, which may never come. Without this pass the
        // automatic Touch ID prompt fired at launch only by luck.
        // The same goes for a notice left while there was no window.
        cx.defer_in(window, |shell, window, cx| {
            shell.sync_kdf_check(cx);
            shell.sync_lock_visit(window, cx);
            shell.schedule_automatic_biometric_unlock(window, cx);
            shell.show_what_is_to_be_said(window, cx);
        });
        // Reachable from the app-level Cmd+W and Cmd+Q handlers and the lock,
        // which have to ask the editor whether it holds an unsaved draft.
        crate::app::share_shell(cx.weak_entity(), cx);
        shell
    }

    pub fn state(&self) -> &Entity<AppState> {
        &self.state
    }
}

fn is_kdbx_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("kdbx"))
}

#[cfg(test)]
mod activity_tests;
#[cfg(test)]
mod appearance_tests;
#[cfg(test)]
mod biometric_tests;
#[cfg(test)]
mod changed_file_tests;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod lock_screen_tests;
#[cfg(test)]
mod lock_tests;
#[cfg(test)]
mod new_window_tests;
#[cfg(test)]
mod news_tests;
#[cfg(test)]
mod not_saved_tests;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod secure_input_tests;
