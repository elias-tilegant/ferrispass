//! The root view of the main window. The type, its fields and its
//! constructor are here; the methods are split by concern into the
//! submodules.

use crate::news::About;
use crate::ui::windows::held_file::HeldFile;
use crate::ui::windows::news::NewsPane;
use crate::{
    app::{
        AppSettings, AppState, CopyValueKind, Held, Overlay,
        actions::{
            APP_CONTEXT, AddSharePointVault, CancelUnlock, CopyCode, CopyPassword, CopyUrl,
            CopyUsername, CopyUsernameFormerKey, CreateVault, DeleteEntry, DeleteGroup,
            DownloadFavicons, DuplicateEntry, EditEntry, FocusSearch, GeneratePassword,
            InstallUpdate, LockVault, MoveEntryToGroup, NewEntry, NewGroup, NewSubgroup, OpenAbout,
            OpenAddVault, OpenConnect, OpenReconnect, OpenSettings, OpenSyncSettings, OpenVault,
            OpenVaultSwitcher, OpenWhatsNew, PerformAutoType, PerformAutoTypeForSelected,
            RenameGroupOp, SaveVault, SubmitPassword, SyncNow, ToggleTheme,
        },
        match_groups,
        services::{
            clipboard::ClipboardService,
            launches,
            lock::{self as lock_service, LockReason, LockService, Locked},
            one_time_code::{self, Copying, Waiting},
            settings::{SettingsEvent, SettingsStore},
        },
    },
    autotype,
    keepass::{KeePassRepository, MutationError},
    launch::{self, LaunchContext, LaunchError},
    platform::secure_input::{self, HoldError, SecureInputGuard},
    ui::{
        ds::{components::after_the_caret, motion::Moment},
        errors,
        widgets::secret_input::SecretInput,
        windows::main::MainView,
    },
};
pub use lock_screen::LockScreen;
use lock_screen::{Leaving, LockParts, LockVisit};
pub use lock_waits::WaitingLock;

/// Which section of the unified Settings overlay is currently active.
/// Lives in AppShell because it's UI-local state - not worth persisting,
/// reset to General whenever the overlay closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Sync,
    AutoType,
}
use gpui::{
    AnyWindowHandle, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement as _, ParentElement as _, PathPromptOptions, Render,
    ScrollStrategy, SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, VirtualListScrollHandle, WindowExt as _,
    input::{InputEvent, InputState},
    slider::{SliderState, SliderValue},
};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

mod added_vault;
mod auto_type;
mod commands;
pub mod entry_edit;
mod forms;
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

/// One row in the AddEntry / EditEntry modal's "Additional fields"
/// section. Each row owns its own pair of `InputState` entities so
/// the gpui input stack can track focus / cursor position
/// independently - sharing them across rows would have selection
/// jumping when the user reorders or deletes a row.
pub struct CustomFieldDraftInputs {
    /// Stable id used as the gpui element key. Monotonic counter via
    /// `AppShell::next_custom_field_id` - never reused, so deleting
    /// row 3 and adding a new one doesn't accidentally restore
    /// stale gpui state for the old row.
    pub id: usize,
    pub key_input: Entity<InputState>,
    pub value_input: Entity<InputState>,
    pub protected: bool,
    /// Enter-to-save and dirty tracking for this row's two inputs. Held here
    /// rather than in the shell's subscription list so it dies with the row:
    /// rows come and go for every entry the user opens.
    _subscriptions: [Subscription; 2],
}

#[cfg(test)]
thread_local! {
    /// Set by the tests that are still about the old window. The app does not
    /// open it any more.
    pub(crate) static OLD_SHAPE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct AppShell {
    state: Entity<AppState>,
    /// What shows an open vault. Only a test about the old window has none.
    main_view: Option<Entity<MainView>>,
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
    search_input: Entity<InputState>,
    new_entry_title_input: Entity<InputState>,
    new_entry_username_input: Entity<InputState>,
    new_entry_password_input: Entity<InputState>,
    new_entry_url_input: Entity<InputState>,
    new_entry_notes_input: Entity<InputState>,
    new_entry_otp_input: Entity<InputState>,
    /// Single text input shared by the Add-group and Rename-group
    /// overlays. Prefilled with the current name for Rename; cleared on
    /// open for Add. Only one of those overlays is active at a time, so
    /// reusing one input keeps `AppShell` from accumulating identical
    /// fields.
    new_group_name_input: Entity<InputState>,
    /// Live filter for the Connect overlay's "Pick a file" step. We
    /// subscribe to `Change` events and forward the value to AppState
    /// (which keeps the filtered list in `connect_flow.Picking.query`).
    picker_query_input: Entity<InputState>,
    /// Search field at the top of the entry editor's group picker. Cleared
    /// and focused whenever the picker opens; Enter files the entry into
    /// the first matching group.
    new_entry_group_filter_input: Entity<InputState>,
    /// Isolated overlay view for the vault switcher. Its input changes only
    /// re-render this child view, not the whole vault browser behind it.
    vault_switcher: Entity<crate::ui::screens::vault_switcher::VaultSwitcher>,
    /// Free-form text input for the Auto-Type sequence template. Lives
    /// here (rather than being recreated per render) so the focus,
    /// cursor position, and undo history persist across Settings
    /// re-renders.
    auto_type_sequence_input: Entity<InputState>,
    /// Length slider state for the AddEntry generator card. Range 4..64,
    /// default 18 (matches the prior hardcoded value the card used to display).
    /// We hold the entity so both the Slider widget and `generate_password`
    /// can read the same source of truth.
    gen_length_state: Entity<SliderState>,
    /// Toggle state for the four character classes shown next to the slider.
    /// Mutated by `toggle_gen_class` with a min-one-active guard so the user
    /// can't disable every class (which would silently fall back to lowercase
    /// inside the generator and surprise them).
    gen_classes: crate::keepass::password_gen::CharClasses,
    /// Persistent scroll position for the entry virtual list. Must outlive a single
    /// render - without it the list resets to the top on every re-render and
    /// mouse-wheel events appear to do nothing.
    entry_list_scroll: VirtualListScrollHandle,
    /// The shell's own focus handle. We `track_focus` it on the root div so the
    /// app always has a focused element in the dispatch path - without this,
    /// GPUI has nothing to walk and `cmd-f`-style key bindings never fire when
    /// the user hasn't clicked into a specific input yet.
    focus_handle: FocusHandle,
    /// The focus of whatever lies over the new view as a dialog, and which
    /// dialog that was when the state last changed.
    dialog_focus: FocusHandle,
    dialog_seen: Option<std::mem::Discriminant<Overlay>>,
    /// The slip with what came by itself, for the new view and for its lock
    /// screen.
    notices: Entity<crate::ui::windows::main::Notices>,
    /// The focus while the sheet about a failed save is open.
    save_advice_focus: FocusHandle,
    /// Held debounce task for the search input. Replacing it cancels the prior task
    /// (GPUI cancels tasks on drop unless `.detach()`-ed), so only the latest
    /// keystroke gets to fire the actual filter rebuild.
    search_debounce: Option<Task<()>>,
    /// Inline confirmation state for "Delete forever". When set to an entry id,
    /// the detail-panel button group renders a red "Confirm delete forever"
    /// chip instead of the plain delete button. Click outside / different
    /// entry / Escape clears it.
    pending_perma_delete: Option<String>,
    /// Group the user asked to delete, waiting for confirmation. Deleting a
    /// group takes its whole subtree with it, which used to happen on one
    /// unconfirmed click from a context menu.
    pending_group_delete: Option<String>,
    /// Set by the first click on "Disconnect", cleared by the second.
    disconnect_armed: bool,
    /// 1 Hz tick task that drives the live TOTP countdown in the detail panel.
    /// Started after a vault opens and dropped (= cancelled) on lock. We only
    /// need this for the seconds-resolution countdown; the actual TOTP code
    /// changes every 30 s so a coarser tick would also work, but 1 Hz keeps
    /// the "valid for Xs" text moving smoothly.
    totp_tick: Option<Task<()>>,
    /// The entry whose next one-time code is copied when it starts, because
    /// the current one was about to end when the user asked for it. Escape,
    /// another entry, a dialog over the entry, a lock and any other copy,
    /// also in another app, end the wait.
    waiting_code: Option<String>,
    /// The timer of that wait. It copies nothing unless `waiting_code` still
    /// names its entry.
    waiting_code_task: Option<Task<()>>,
    /// Id of the entry whose password is currently revealed in the
    /// detail panel. `None` = masked. Compared against the live selection
    /// in the state observer so switching entries (or locking) auto-masks.
    revealed_entry_id: Option<String>,
    /// The vault on screen and whether it was open, as last seen by the
    /// state observer. A change empties the editor and the unlock form before
    /// the other vault is rendered.
    vault_seen: (Option<PathBuf>, bool),
    /// Tracks leaving Add/Edit through any route, including global Escape or
    /// another overlay replacing the editor without calling its Cancel button.
    entry_editor_was_open: bool,
    /// Fingerprint of the entry editor's contents when it opened. Compared on
    /// close to tell an untouched form from one the user typed into, so
    /// Escape, a lock, or switching overlays cannot discard a half-written
    /// entry (and its freshly generated password) without asking.
    ///
    /// A hash, not a copy of the draft: the draft carries a cleartext
    /// password and this outlives every keystroke that produced it.
    entry_form_baseline: Option<[u8; 32]>,
    /// Set by the first Escape on a dirty editor. The second one discards.
    entry_discard_armed: bool,
    /// Validation or save failure for the entry editor, shown next to the
    /// form rather than as a toast that floats away from the field it means.
    entry_form_error: Option<String>,
    /// Periodic background auto-sync + token keep-alive. Runs only while a
    /// synced vault is in memory AND `settings.auto_sync_secs` is set
    /// (managed alongside `totp_tick` via the state observer and
    /// `on_settings_event`). Each tick pulls remote changes and refreshes
    /// the OAuth token, keeping the refresh token's inactivity window
    /// alive. Drop = cancel.
    auto_sync_task: Option<Task<()>>,
    /// The app's settings, changed by the Settings overlay through
    /// `update_settings`.
    settings: Entity<SettingsStore>,
    /// Selected tab inside the unified Settings overlay. Reset to
    /// General when the overlay opens via ⌘,, jumped to Sync when
    /// opened via ⌘⇧, or any "Sync settings"-style button.
    settings_tab: SettingsTab,
    /// Optional user-chosen target group for the AddEntry overlay. When
    /// `Some`, overrides the auto-derived "currently-selected group"
    /// fallback in `add_entry::render`. Cleared on overlay close so a
    /// fresh ⌘N starts from the user's current sidebar selection again.
    new_entry_target_group_id: Option<String>,
    /// Whether the inline group picker inside the AddEntry modal is
    /// currently expanded. Independent of `new_entry_target_group_id`
    /// so the user can flip it open without committing a change.
    new_entry_picker_open: bool,
    /// Dynamic "Additional fields" rows in the AddEntry / EditEntry
    /// modal. Reset by `clear_entry_form`, populated by
    /// `prefill_edit_form`. Saved into `EntryDraft.custom_fields`.
    new_entry_custom_fields: Vec<CustomFieldDraftInputs>,
    /// The entry the editor was opened on, and the questions about it.
    entry_edit: entry_edit::EntryEdit,
    /// The name a folder had when its rename dialog opened.
    renaming: Option<entry_edit::Renaming>,
    /// Monotonic source for `CustomFieldDraftInputs.id`. Wraps to 0
    /// on overflow, but at one increment per editor row that's never
    /// going to happen in practice.
    next_custom_field_id: usize,
    /// Most recent parse-error from the user's auto-type sequence, or
    /// `None` when the template is valid. Cached so the Settings UI
    /// can surface it without re-parsing on every render. Cleared
    /// when the settings take a new template.
    auto_type_sequence_error: Option<autotype::ParseError>,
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
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search vault…  ⌘F"));
        let new_entry_title_input = cx.new(|cx| InputState::new(window, cx).placeholder("Title"));
        let new_entry_username_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Username"));
        let new_entry_password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Password")
        });
        let new_entry_url_input = cx.new(|cx| InputState::new(window, cx).placeholder("URL"));
        let new_entry_notes_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Notes (optional)"));
        let new_entry_otp_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("otpauth://… or base32 secret")
        });
        let new_group_name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Group name"));
        let picker_query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Filter by name or folder…"));
        let new_entry_group_filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search groups…"));
        let settings = SettingsStore::handle(cx);
        let seq_seed = settings.read(cx).get().auto_type_sequence.clone();
        let auto_type_sequence_input = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder("{USERNAME}{TAB}{PASSWORD}{ENTER}");
            state.set_value(&seq_seed, window, cx);
            state
        });

        let gen_length_state = cx.new(|_| {
            SliderState::new()
                .min(4.0)
                .max(64.0)
                .step(1.0)
                .default_value(SliderValue::Single(18.0))
        });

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

        let (vault_seen, entry_editor_was_open) = {
            let state = state.read(cx);
            (
                state.vault_on_screen(),
                matches!(
                    state.overlay(),
                    Overlay::AddEntry | Overlay::EditEntry { .. }
                ),
            )
        };

        // The clipboard countdown lives in the app-wide clipboard service,
        // which notifies once a second while a clear is pending.
        let clipboard = ClipboardService::handle(cx);
        let lock_service = crate::app::services::lock::install(&state, cx);
        let password_focus = password_input.read(cx).focus_handle(cx);
        let keyfile_focus = keyfile_input.read(cx).focus_handle(cx);

        let _subscriptions = vec![
            cx.observe_in(&state, window, |shell: &mut AppShell, state, window, cx| {
                shell.leave_an_old_dialog(window, cx);
                // Re-render whenever AppState notifies AND keep the
                // TOTP tick in sync with whether a vault is currently open.
                shell.sync_totp_tick(cx);
                // Start/stop the background auto-sync + keep-alive timer in
                // step with whether a synced vault is currently in memory.
                shell.sync_auto_sync_task(cx);
                // Auto-mask: if the user moves to a different entry (or
                // locks the vault), drop any reveal we held. Compared by
                // id so re-renders against the same entry don't trigger.
                let covered = shell.is_covered(cx);
                let (current_id, vault, editor_is_open) = {
                    let state = state.read(cx);
                    (
                        state.vault_browser().and_then(|b| b.selected_entry_id),
                        state.vault_on_screen(),
                        matches!(
                            state.overlay(),
                            Overlay::AddEntry | Overlay::EditEntry { .. }
                        ),
                    )
                };
                // Reacting to a state change, not to a paint: this writes
                // `automatic_biometric_attempted_for`, and doing that from
                // `render` mutated shell state during layout.
                shell.sync_unlock_form(window, cx);
                shell.sync_kdf_check(cx);
                shell.sync_lock_visit(window, cx);
                shell.schedule_automatic_biometric_unlock(window, cx);
                shell.show_what_is_to_be_said(window, cx);
                let other_vault = shell.vault_seen != vault;
                let editor_closed = shell.entry_editor_was_open && !editor_is_open;
                shell.vault_seen = vault;
                shell.entry_editor_was_open = editor_is_open;

                if other_vault {
                    shell.hide_secrets(cx);
                    shell.clear_unlock_form(window, cx);
                    shell.clear_entry_form(window, cx);
                } else if editor_closed {
                    shell.clear_entry_form(window, cx);
                }
                let naming_a_folder = matches!(
                    state.read(cx).overlay(),
                    Overlay::AddGroup { .. } | Overlay::RenameGroup { .. }
                );
                if !naming_a_folder {
                    shell.forget_folder_dialog(window, cx);
                }
                if shell.revealed_entry_id.is_some() && shell.revealed_entry_id != current_id {
                    shell.revealed_entry_id = None;
                }
                // A dialog over the entry hides the countdown, and behind a
                // dialog nothing is copied, so the wait ends there too. The
                // next Escape is then the dialog's.
                if shell.waiting_code.is_some() && (covered || shell.waiting_code != current_id) {
                    shell.cancel_waiting_code(cx);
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
            cx.on_focus_in(&password_focus, window, |shell, window, cx| {
                shell.hold_secure_input(window, cx);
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
            cx.subscribe_in(&search_input, window, Self::on_search_input_event),
            cx.subscribe_in(&picker_query_input, window, Self::on_picker_query_event),
            cx.subscribe_in(
                &new_entry_group_filter_input,
                window,
                Self::on_group_filter_event,
            ),
            cx.subscribe_in(
                &auto_type_sequence_input,
                window,
                Self::on_auto_type_sequence_input_event,
            ),
            cx.subscribe_in(&new_group_name_input, window, Self::on_new_group_name_event),
            // Enter submits the entry editor, the way it already did in the
            // identically-shaped Add Group modal. Notes stays out: there
            // Enter is a line break, and Cmd+Enter is not worth a second
            // binding for a field people rarely finish on.
            cx.subscribe_in(
                &new_entry_title_input,
                window,
                Self::on_entry_form_input_event,
            ),
            cx.subscribe_in(
                &new_entry_username_input,
                window,
                Self::on_entry_form_input_event,
            ),
            cx.subscribe_in(
                &new_entry_password_input,
                window,
                Self::on_entry_form_input_event,
            ),
            cx.subscribe_in(
                &new_entry_url_input,
                window,
                Self::on_entry_form_input_event,
            ),
            cx.subscribe_in(
                &new_entry_otp_input,
                window,
                Self::on_entry_form_input_event,
            ),
            // Re-render on slider drag so the "Length: N" label and the
            // strength preview update live alongside the thumb.
            cx.observe(&gen_length_state, |_shell: &mut AppShell, _, cx| {
                cx.notify();
            }),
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
                    shell.hold_secure_input(window, cx);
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
            // For the pill that counts down to the end of a copy. The new view
            // says that itself, and is not drawn again for every second here.
            cx.observe_in(&clipboard, window, |shell: &mut AppShell, _, window, cx| {
                if shell.drawn_main_view(window, cx).is_none() {
                    cx.notify();
                }
            }),
            cx.subscribe(&settings, Self::on_settings_event),
            cx.subscribe_in(&lock_service, window, Self::on_locked),
            crate::ui::windows::input::follow(window, cx),
        ];

        // Sweep launch payloads orphaned by a previous crash. We only
        // touch files older than 60 s - short enough that a near-miss
        // (us starting the moment a previous instance dropped a
        // payload) doesn't kill it, long enough that anything from a
        // previous session that didn't shut down cleanly is gone.
        crate::launch::sweeper::sweep_stale(std::time::Duration::from_secs(60));
        // …and once more after the grace window has fully elapsed. A
        // crash followed by an immediate relaunch (the typical user
        // reaction) leaves the orphaned payload younger than 60 s, so
        // the startup sweep above spares it - and without this second
        // pass nothing would ever delete the cleartext file for the
        // rest of the session. At +120 s (2× the maximum launch TTL)
        // every survivor from a previous run is unambiguously stale,
        // while this session's own pending launches are still protected
        // by the 60 s age check. Unlocks re-sweep too (see
        // `AppState::finish_open_attempt`); this timer covers sessions
        // that resume without an unlock.
        let resweep_delay = cx
            .background_executor()
            .timer(std::time::Duration::from_secs(120));
        cx.background_spawn(async move {
            resweep_delay.await;
            crate::launch::sweeper::sweep_stale(std::time::Duration::from_secs(60));
        })
        .detach();

        let mut shell = Self {
            state,
            main_view: None,
            held_file: None,
            news_alone: None,
            password_input,
            password_to_enroll: None,
            secure_input: None,
            keyfile_input,
            search_input,
            new_entry_title_input,
            new_entry_username_input,
            new_entry_password_input,
            new_entry_url_input,
            new_entry_notes_input,
            new_entry_otp_input,
            new_group_name_input,
            picker_query_input,
            new_entry_group_filter_input,
            vault_switcher,
            auto_type_sequence_input,
            gen_length_state,
            gen_classes: crate::keepass::password_gen::CharClasses::default(),
            entry_list_scroll: VirtualListScrollHandle::new(),
            focus_handle,
            dialog_focus: cx.focus_handle(),
            dialog_seen: None,
            notices,
            save_advice_focus: cx.focus_handle(),
            search_debounce: None,
            pending_perma_delete: None,
            pending_group_delete: None,
            disconnect_armed: false,
            totp_tick: None,
            waiting_code: None,
            waiting_code_task: None,
            revealed_entry_id: None,
            vault_seen,
            entry_editor_was_open,
            entry_form_baseline: None,
            entry_discard_armed: false,
            entry_form_error: None,
            auto_sync_task: None,
            settings,
            settings_tab: SettingsTab::General,
            new_entry_target_group_id: None,
            new_entry_picker_open: false,
            new_entry_custom_fields: Vec::new(),
            entry_edit: Default::default(),
            renaming: None,
            next_custom_field_id: 0,
            auto_type_sequence_error: None,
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
        #[cfg(test)]
        let shows_vaults = !OLD_SHAPE.get();
        #[cfg(not(test))]
        let shows_vaults = true;
        if shows_vaults {
            shell.use_new_main_view(window, cx);
        }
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

    pub fn settings_tab(&self) -> SettingsTab {
        self.settings_tab
    }

    pub fn set_settings_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        if self.settings_tab != tab {
            self.settings_tab = tab;
            cx.notify();
        }
    }

    pub fn pending_perma_delete(&self) -> Option<&str> {
        self.pending_perma_delete.as_deref()
    }

    pub fn pending_group_delete(&self) -> Option<&str> {
        self.pending_group_delete.as_deref()
    }

    /// Armed state for "Disconnect". Deleting the OAuth grant and the on-disk
    /// binding used to take one click, less friction than deleting a single
    /// password, and it also cleared the sync activity log.
    pub fn disconnect_armed(&self) -> bool {
        self.disconnect_armed
    }

    pub(crate) fn arm_disconnect(&mut self, cx: &mut Context<Self>) {
        self.disconnect_armed = true;
        cx.notify();
    }

    pub(crate) fn cancel_disconnect(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.disconnect_armed) {
            cx.notify();
        }
    }

    pub(crate) fn confirm_disconnect(&mut self, cx: &mut Context<Self>) {
        self.disconnect_armed = false;
        // The removal itself runs in the background. How it ended arrives
        // through the pending-notice channel the observer drains.
        self.state.clone().update(cx, |state, cx| {
            let _ = state.disconnect_sync(cx);
            let _ = state.close_overlay(cx);
        });
    }
}

fn is_kdbx_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("kdbx"))
}

fn copy_value_label(kind: CopyValueKind) -> &'static str {
    match kind {
        CopyValueKind::Username => "Username",
        CopyValueKind::Url => "URL",
        CopyValueKind::Password => "Password",
    }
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
mod characterization_tests;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod command_tests;
#[cfg(test)]
mod copy_key_tests;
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
