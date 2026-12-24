#[cfg(target_os = "macos")]
use crate::clipboard::{ClipboardChangeCount, clear_if_unchanged, write_secret_text};
use crate::ui::widgets::line;
use crate::{
    app::{
        AppSettings, AppState, CopyValueKind, Overlay,
        actions::{
            APP_CONTEXT, AddSharePointVault, CancelUnlock, CopyPassword, CopyUrl, CopyUsername,
            CreateVault, DeleteEntry, DeleteGroup, DownloadFavicons, DuplicateEntry, EditEntry,
            FocusSearch, InstallUpdate, LockVault, MoveEntryToGroup, NewEntry, NewGroup,
            NewSubgroup, OpenAbout, OpenAddVault, OpenConnect, OpenReconnect, OpenSettings,
            OpenSyncSettings, OpenVault, OpenVaultSwitcher, OpenWhatsNew, PerformAutoType,
            PerformAutoTypeForSelected, RenameGroupOp, SaveVault, SubmitPassword, SyncNow,
            ToggleTheme,
        },
        match_groups,
    },
    autotype,
    keepass::{KeePassRepository, MutationError, limits::KdfCost},
    launch::{self, LaunchContext, LaunchError, LaunchHandle},
    ui::errors,
};

/// Which section of the unified Settings overlay is currently active.
/// Lives in AppShell because it's UI-local state - not worth persisting,
/// reset to General whenever the overlay closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Sync,
    AutoType,
}
#[cfg(not(target_os = "macos"))]
use gpui::ClipboardItem;
use gpui::{
    AnyWindowHandle, AppContext as _, ClickEvent, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement as _, ParentElement as _, PathPromptOptions, Render,
    ScrollStrategy, SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use gpui_component::{
    ActiveTheme as _, VirtualListScrollHandle, WindowExt as _,
    input::{InputEvent, InputState},
    slider::{SliderState, SliderValue},
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use zeroize::Zeroizing;

/// The platform's user home directory. Windows uses `USERPROFILE`; Unix
/// uses `HOME`.
fn home_dir() -> Option<std::ffi::OsString> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("HOME")
    }
}

struct EditPrefill {
    id: String,
    title: String,
    username: String,
    url: String,
    notes: String,
    password: Zeroizing<String>,
    otp: Zeroizing<String>,
    custom_fields: Vec<crate::domain::CustomField>,
}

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

/// Opaque identity of the clipboard write owned by the current clear timer.
/// It deliberately contains neither the copied value nor a digest of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingClipboardWrite {
    #[cfg(target_os = "macos")]
    Native(ClipboardChangeCount),
    #[cfg(not(target_os = "macos"))]
    Portable(u64),
}

pub struct AppShell {
    state: Entity<AppState>,
    password_input: Entity<InputState>,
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
    /// Filter input for the vault-switcher overlay (`Overlay::VaultSwitcher`).
    /// Cleared on every overlay-open so the picker always starts empty;
    /// Enter on the input opens whichever recent currently floats to the top.
    vault_switcher_input: Entity<InputState>,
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
    /// Background timer that wipes the clipboard `CLIPBOARD_CLEAR_SECS` after
    /// a copy. Holding the `Task` here means a new copy replaces (= cancels)
    /// the previous timer - only the latest copy's clear fires.
    clipboard_clear_task: Option<Task<()>>,
    /// Opaque identity of our latest clipboard write. On macOS this is the
    /// NSPasteboard change count, which lets the timer compare-and-clear
    /// without retaining the copied secret in application state.
    pending_clipboard_write: Option<PendingClipboardWrite>,
    /// Monotonic identity for portable clipboard writes. Only compiled on
    /// platforms where GPUI cannot expose an OS clipboard generation.
    #[cfg(not(target_os = "macos"))]
    next_portable_clipboard_write: u64,
    /// Wall-clock deadline at which the pending clipboard-clear fires.
    /// Drives the countdown pill in the bottom-right corner. `None`
    /// when no clear is scheduled (no active copy, or settings have
    /// `clipboard_clear_secs = None`).
    clipboard_clear_deadline: Option<Instant>,
    /// 1 Hz tick that re-renders the countdown pill while a clear is
    /// pending. Dropped when the deadline lapses or the user copies
    /// something else.
    clipboard_pill_tick: Option<Task<()>>,
    /// Id of the entry whose password is currently revealed in the
    /// detail panel. `None` = masked. Compared against the live selection
    /// in the state observer so switching entries (or locking) auto-masks.
    revealed_entry_id: Option<String>,
    /// Last vault context observed by the window-bound state observer. A
    /// path/status transition wipes editor and clipboard secrets before the
    /// newly-selected vault is rendered.
    secret_context_path: Option<PathBuf>,
    secret_context_was_open: bool,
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
    /// Wall-clock timestamp of the last user input event (mouse-move,
    /// click, key-down). Updated cheaply on every event without
    /// triggering a re-render - only the auto-lock checker reads it.
    /// `SystemTime`, not `Instant`: `Instant` does not advance while macOS
    /// sleeps, so a machine asleep for hours accrued no idle time and the
    /// auto-lock threshold was measured in awake-seconds only. `AppState`
    /// documents the same hazard for `last_unlock_at`.
    last_activity: SystemTime,
    /// Periodic checker that locks the vault after the configured
    /// auto-lock timeout. Only running while a vault is open AND a
    /// non-`None` timeout is configured (managed alongside `totp_tick`
    /// via the state observer). Drop = cancel.
    auto_lock_task: Option<Task<()>>,
    /// Retains the native macOS notification registrations for the lifetime
    /// of this window and the GPUI task that consumes their coalesced events.
    #[cfg(target_os = "macos")]
    _session_lock_monitor: crate::session_lock::SessionLockMonitor,
    #[cfg(target_os = "macos")]
    _session_lock_task: Option<Task<()>>,
    /// Periodic background auto-sync + token keep-alive. Runs only while a
    /// synced vault is in memory AND `settings.auto_sync_secs` is set
    /// (managed alongside `auto_lock_task` via the state observer +
    /// `update_settings`). Each tick pulls remote changes and refreshes
    /// the OAuth token, keeping the refresh token's inactivity window
    /// alive. Drop = cancel.
    auto_sync_task: Option<Task<()>>,
    /// User-tunable timeouts (auto-lock, clipboard-clear). Loaded from
    /// `~/Library/Application Support/ferrispass/settings.json` at
    /// construction; mutated by the Settings overlay; persisted async
    /// on every change.
    settings: AppSettings,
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
    /// Monotonic source for `CustomFieldDraftInputs.id`. Wraps to 0
    /// on overflow, but at one increment per editor row that's never
    /// going to happen in practice.
    next_custom_field_id: usize,
    /// Live launches whose temp file is still on disk. Each handle owns
    /// its file (drop = unlink). Capped by paired entries in
    /// `launch_cleanup_tasks`, which drop the head of this Vec after
    /// the user-configured TTL fires.
    pending_launches: HashMap<u64, LaunchHandle>,
    /// Ids handed out to `pending_launches`, so a timer collects the payload
    /// it was scheduled for.
    next_launch_id: u64,
    /// One-shot timers, one per pending launch. Holding the `Task`
    /// keeps the timer alive; dropping it cancels (used when lock/quit
    /// purges everything early).
    launch_cleanup_tasks: HashMap<u64, Task<()>>,
    /// Active global-hotkey registration for auto-type. `Some` only
    /// when `settings.auto_type_enabled && settings.auto_type_hotkey`
    /// parses & registers cleanly; dropped (= unregistered) when the
    /// user toggles the feature off or changes the combo. The
    /// matching poll loop in `auto_type_poll_task` reads the registered
    /// id to filter events.
    auto_type_listener: Option<autotype::HotkeyListener>,
    /// Background task that polls the global-hotkey event channel at
    /// ~30 Hz and dispatches `PerformAutoType` when our combo fires.
    /// Dropped together with the listener - leaving it running with no
    /// listener would still be safe (the poll would find no matching
    /// events) but would burn cycles for no reason.
    auto_type_poll_task: Option<Task<()>>,
    /// Most recent parse-error from the user's auto-type sequence, or
    /// `None` when the template is valid. Cached so the Settings UI
    /// can surface it without re-parsing on every render. Cleared
    /// when `update_settings` accepts a new template.
    auto_type_sequence_error: Option<autotype::ParseError>,
    /// Most recent registration / parse error from the user's auto-
    /// type hotkey combo. Same caching rationale as
    /// `auto_type_sequence_error`. The Settings UI uses this to
    /// surface a clear "this combo is in use by another app" hint
    /// rather than letting the feature silently appear broken.
    auto_type_hotkey_error: Option<String>,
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
    /// Handle to the window that hosts this shell. Captured at
    /// construction so the global-hotkey poll task can dispatch
    /// `perform_auto_type` directly into this window's context - bypassing
    /// `App::dispatch_action`, which routes through `active_window()` and
    /// no-ops when FerrisPass isn't the OS-focused app (exactly the
    /// case a global hotkey is for).
    window_handle: AnyWindowHandle,
    _subscriptions: Vec<Subscription>,
}

/// How often the auto-lock checker wakes to compare `last_activity`
/// against the configured timeout. Coarser than the typical timeout
/// so the lock always fires within this window of crossing the
/// threshold.
const AUTO_LOCK_TICK_SECS: u64 = 5;

/// Polling interval for the global-hotkey event channel. ~30 Hz -
/// fast enough that the user can't perceive any lag between the
/// hotkey press and the auto-type firing, slow enough that the
/// idle-app cost is negligible (the loop is two channel `try_recv`
/// calls plus a sleep).
const AUTO_TYPE_POLL_INTERVAL: Duration = Duration::from_millis(33);

/// Countdown for the in-app ⌘⇧T (PerformAutoTypeForSelected) route.
/// Mirrors KeePass's classic "type-in-3-seconds" pattern: the user
/// presses the shortcut from inside FerrisPass, switches to the
/// target window before the countdown ends, and we type into
/// whatever has focus then. 3 s is the KeePass default and feels
/// right in practice.
const AUTO_TYPE_COUNTDOWN_SECS: u64 = 3;

/// Shown when the app in front has no window to type into.
const AUTO_TYPE_NO_WINDOW: &str =
    "No window is in front. Switch to the window you want to fill and try again.";

/// Shown when the entry was deleted after the user selected it.
const AUTO_TYPE_ENTRY_GONE: &str =
    "The selected entry was deleted or is in the Trash, so Auto-Type does not type it.";

/// The longest window title a notification shows.
const AUTO_TYPE_TITLE_CHARS: usize = 80;

/// Placeholder for the vault search field, naming the shortcut on this
/// platform.
fn search_placeholder() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Search vault…  ⌘F"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Search vault…  Ctrl+F"
    }
}

impl AppShell {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let password_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Master password")
        });
        let keyfile_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Optional key file path"));
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(search_placeholder()));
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
        let vault_switcher_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Switch vault - type to filter…"));
        // Seed the sequence input with whatever's currently persisted -
        // settings::load runs above in the field initializer below.
        // We re-read here so the input's display value matches the
        // canonical settings value from disk.
        let seq_seed = crate::app::settings::load().auto_type_sequence;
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
                    vault_switcher_input.clone(),
                    window,
                    cx,
                )
            },
        );

        let (secret_context_path, secret_context_was_open, entry_editor_was_open) = {
            let state = state.read(cx);
            (
                state.current_vault_path(),
                matches!(state.vault_status(), crate::app::VaultStatus::Open { .. }),
                matches!(
                    state.overlay(),
                    Overlay::AddEntry | Overlay::EditEntry { .. }
                ),
            )
        };

        // "System" has to mean "follow the system", not "read it once at
        // startup": macOS switches appearance at sunset for a lot of people.
        window
            .observe_window_appearance(|window, cx| {
                let choice = crate::app::settings::load().theme;
                if choice == crate::app::settings::ThemeChoice::System {
                    crate::ui::theme::apply_choice(choice, Some(window), cx);
                }
            })
            .detach();

        let _subscriptions = vec![
            cx.observe_in(&state, window, |shell: &mut AppShell, state, window, cx| {
                // Re-render whenever AppState notifies AND keep the
                // background tasks (TOTP tick + auto-lock checker) in
                // sync with whether a vault is currently open.
                shell.sync_totp_tick(cx);
                shell.sync_auto_lock_task(cx);
                // Start/stop the background auto-sync + keep-alive timer in
                // step with whether a synced vault is currently in memory.
                shell.sync_auto_sync_task(cx);
                // Auto-mask: if the user moves to a different entry (or
                // locks the vault), drop any reveal we held. Compared by
                // id so re-renders against the same entry don't trigger.
                let (current_id, current_path, current_is_open, editor_is_open) = {
                    let state = state.read(cx);
                    (
                        state.vault_browser().and_then(|b| b.selected_entry_id),
                        state.current_vault_path(),
                        matches!(state.vault_status(), crate::app::VaultStatus::Open { .. }),
                        matches!(
                            state.overlay(),
                            Overlay::AddEntry | Overlay::EditEntry { .. }
                        ),
                    )
                };
                // Reacting to a state change, not to a paint: this writes
                // `automatic_biometric_attempted_for`, and doing that from
                // `render` mutated shell state during layout.
                shell.sync_kdf_check(cx);
                shell.schedule_automatic_biometric_unlock(window, cx);
                // Failures raised where no window was in hand park a message
                // on the state; show it once, here.
                if let Some(message) = state.update(cx, |state, _| state.take_pending_notice()) {
                    Self::notify_error(window, message, cx);
                }
                let secret_context_changed = shell.secret_context_path != current_path
                    || shell.secret_context_was_open != current_is_open;
                let editor_closed = shell.entry_editor_was_open && !editor_is_open;
                shell.secret_context_path = current_path;
                shell.secret_context_was_open = current_is_open;
                shell.entry_editor_was_open = editor_is_open;

                if secret_context_changed {
                    shell.wipe_session_secrets(cx);
                    shell.clear_unlock_form(window, cx);
                    shell.clear_entry_form(window, cx);
                } else if editor_closed {
                    shell.clear_entry_form(window, cx);
                }
                if shell.revealed_entry_id.is_some() && shell.revealed_entry_id != current_id {
                    shell.revealed_entry_id = None;
                }
                cx.notify();
            }),
            cx.subscribe_in(&password_input, window, Self::on_password_input_event),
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
            cx.observe_window_activation(window, |shell: &mut AppShell, window, cx| {
                if !window.is_window_active() {
                    return;
                }
                shell.automatic_biometric_rearmed = false;
                if std::mem::take(&mut shell.automatic_biometric_interrupted) {
                    shell.automatic_biometric_attempted_for = None;
                }
                shell.schedule_automatic_biometric_unlock(window, cx);
            }),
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
            password_input,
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
            vault_switcher_input,
            vault_switcher,
            auto_type_sequence_input,
            gen_length_state,
            gen_classes: crate::keepass::password_gen::CharClasses::default(),
            entry_list_scroll: VirtualListScrollHandle::new(),
            focus_handle,
            search_debounce: None,
            pending_perma_delete: None,
            pending_group_delete: None,
            disconnect_armed: false,
            totp_tick: None,
            clipboard_clear_task: None,
            pending_clipboard_write: None,
            #[cfg(not(target_os = "macos"))]
            next_portable_clipboard_write: 0,
            clipboard_clear_deadline: None,
            clipboard_pill_tick: None,
            revealed_entry_id: None,
            secret_context_path,
            secret_context_was_open,
            entry_editor_was_open,
            entry_form_baseline: None,
            entry_discard_armed: false,
            entry_form_error: None,
            last_activity: SystemTime::now(),
            auto_lock_task: None,
            #[cfg(target_os = "macos")]
            _session_lock_monitor: crate::session_lock::SessionLockMonitor::new(),
            #[cfg(target_os = "macos")]
            _session_lock_task: None,
            auto_sync_task: None,
            settings: crate::app::settings::load(),
            settings_tab: SettingsTab::General,
            new_entry_target_group_id: None,
            new_entry_picker_open: false,
            new_entry_custom_fields: Vec::new(),
            next_custom_field_id: 0,
            pending_launches: HashMap::new(),
            next_launch_id: 0,
            launch_cleanup_tasks: HashMap::new(),
            auto_type_listener: None,
            auto_type_poll_task: None,
            auto_type_sequence_error: None,
            auto_type_hotkey_error: None,
            automatic_biometric_attempted_for: None,
            automatic_biometric_interrupted: false,
            automatic_biometric_rearmed: false,
            kdf_check_started_for: None,
            window_handle: window.window_handle(),
            _subscriptions,
        };
        // Bring up the global-hotkey registration immediately if the
        // user has Auto-Type enabled. Done after Self is built (rather
        // than starting the task during the struct literal) so the
        // weak handle that `cx.spawn` captures resolves to the
        // already-constructed entity. Idempotent if Auto-Type is off
        // - `sync_auto_type_listener` is the only entry point and it
        // no-ops cleanly when both desired-state and current-state are
        // "no listener".
        shell.sync_auto_type_listener(cx);
        #[cfg(target_os = "macos")]
        shell.start_session_lock_task(cx);
        // A launch that resumes the last vault is already on the unlock
        // screen before this shell exists, and the state observer only runs
        // on the next change, which may never come. Without this pass the
        // automatic Touch ID prompt fired at launch only by luck.
        cx.defer_in(window, |shell, window, cx| {
            shell.sync_kdf_check(cx);
            shell.schedule_automatic_biometric_unlock(window, cx);
        });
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

    pub(crate) fn confirm_disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.disconnect_armed = false;
        self.state.clone().update(cx, |state, cx| {
            state.disconnect_sync(cx);
            let _ = state.close_overlay(cx);
        });
        // The removal itself runs in the background; a failure there arrives
        // through the pending-notice channel the observer drains.
        window.push_notification("Cloud sync disconnected.", cx);
    }

    /// Start the per-second TOTP refresh loop only when the currently-selected
    /// entry has an OTP field; cancel it otherwise. Called from the state
    /// observer so it follows both open/lock transitions and selection
    /// changes: moving away from a TOTP entry stops the tick, moving onto one
    /// starts it. Saves the wasted 1 Hz re-renders for the (common) case where the
    /// user isn't looking at a TOTP entry.
    fn sync_totp_tick(&mut self, cx: &mut Context<Self>) {
        let needs_tick = self
            .state
            .read(cx)
            .vault_browser()
            .and_then(|b| b.selected_entry)
            .map(|e| e.has_otp)
            .unwrap_or(false);

        match (needs_tick, self.totp_tick.is_some()) {
            (true, false) => {
                let state = self.state.downgrade();
                self.totp_tick = Some(cx.spawn(async move |_, cx| {
                    loop {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(1))
                            .await;
                        // Notify the AppState entity so anything observing it
                        // (notably the detail panel via the AppShell observer
                        // above) re-renders and recomputes the live TOTP code.
                        // If the entity is gone we exit cleanly.
                        if state.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                }));
            }
            (false, true) => {
                // Drop the task - GPUI cancels it.
                self.totp_tick = None;
            }
            _ => {}
        }
    }

    /// Mirror of `sync_totp_tick` for the idle-timeout auto-lock
    /// checker. Runs only while a vault is open AND `auto_lock_secs`
    /// is configured; cancelled (= dropped) otherwise. The task wakes
    /// every `AUTO_LOCK_TICK_SECS` and triggers a lock once
    /// `last_activity` has been silent for the configured threshold.
    /// Reads the threshold inside the loop so settings changes apply
    /// at the next tick without restarting the task.
    fn sync_auto_lock_task(&mut self, cx: &mut Context<Self>) {
        // "Any vault in memory" - keeps the timer ticking when the active
        // slot is on the unlock screen but parked sessions are still
        // decrypted. Global auto-lock semantics: a single idle timeout
        // sweeps active + parked together via `AppState::lock_vault`.
        let any_unlocked = self.state.read(cx).has_any_unlocked();
        let auto_lock_enabled = self.settings.auto_lock_secs.is_some();
        let should_run = any_unlocked && auto_lock_enabled;

        match (should_run, self.auto_lock_task.is_some()) {
            (true, false) => {
                // Reset the activity baseline at vault-open so a stale
                // timestamp from earlier in the session doesn't trip an
                // immediate lock.
                self.last_activity = SystemTime::now();
                let window_handle = self.window_handle;
                self.auto_lock_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_secs(AUTO_LOCK_TICK_SECS))
                            .await;
                        let decision = this.update(cx, |shell, _| {
                            // Re-read on each tick so toggling the
                            // setting takes effect within ~5 s.
                            let Some(threshold) = shell.settings.auto_lock_secs else {
                                return None; // settings disabled - exit.
                            };
                            // A backwards clock jump must not postpone a
                            // lock, so an unreadable elapsed time counts as
                            // "long enough".
                            let idle = SystemTime::now()
                                .duration_since(shell.last_activity)
                                .unwrap_or(Duration::MAX);
                            if idle >= Duration::from_secs(threshold) {
                                Some(true)
                            } else {
                                Some(false)
                            }
                        });
                        match decision {
                            Ok(Some(false)) => continue,
                            Ok(Some(true)) => {
                                let _ = window_handle.update(cx, |_root, window, app| {
                                    this.update(app, |shell, cx| {
                                        shell.lock_vault_automatically(window, cx)
                                    })
                                    .ok();
                                });
                                break;
                            }
                            Ok(None) | Err(_) => break,
                        }
                    }
                }));
            }
            (false, true) => {
                self.auto_lock_task = None;
            }
            _ => {}
        }
    }

    #[cfg(target_os = "macos")]
    fn start_session_lock_task(&mut self, cx: &mut Context<Self>) {
        let events = self._session_lock_monitor.events();
        let lock_latch = self._session_lock_monitor.lock_latch();
        let window_handle = self.window_handle;
        self._session_lock_task = Some(cx.spawn(async move |this, cx| {
            while events.recv().await.is_ok() {
                // Sleep/lock transitions commonly emit several events in a
                // burst. Drain the queue, then consult the latch - it is
                // the authoritative Lock record and survives even events
                // dropped by a full channel.
                while events.try_recv().is_ok() {}
                let strongest = if lock_latch.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    crate::session_lock::SessionLockEvent::Lock
                } else {
                    crate::session_lock::SessionLockEvent::PostWake
                };

                let updated = window_handle.update(cx, |_root, window, app| {
                    this.update(app, |shell, cx| {
                        // Post-wake notifications (DidWake, ScreensDidWake,
                        // SessionDidBecomeActive, …) are trailing fail-safes
                        // delivered seconds after the user is back. If they
                        // already unlocked the vault again, such an event
                        // must not wipe that unlock mid-typing. Genuine Lock
                        // events never get this grace.
                        const POST_UNLOCK_GRACE: std::time::Duration =
                            std::time::Duration::from_secs(5);
                        if strongest == crate::session_lock::SessionLockEvent::PostWake
                            && shell.state.read(cx).unlocked_within(POST_UNLOCK_GRACE)
                        {
                            return;
                        }
                        shell.lock_vault_automatically(window, cx);
                    })
                    .is_ok()
                });
                if !matches!(updated, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Sibling of `sync_auto_lock_task` for background auto-sync + token
    /// keep-alive. Runs only while a synced vault is in memory AND
    /// `auto_sync_secs` is set; cancelled (= dropped) otherwise. The task
    /// sleeps for the configured interval, then runs a pull/keep-alive
    /// pass over every synced vault. The interval is re-read each loop so
    /// a settings change takes effect on the next cycle, and a `None`
    /// (= "Never") read exits the loop so toggling the feature off stops
    /// the timer promptly.
    fn sync_auto_sync_task(&mut self, cx: &mut Context<Self>) {
        let has_binding = self.state.read(cx).has_any_sync_binding();
        let enabled = self.settings.auto_sync_secs_clamped().is_some();
        let should_run = has_binding && enabled;

        match (should_run, self.auto_sync_task.is_some()) {
            (true, false) => {
                self.auto_sync_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        // Read the interval before sleeping so a freshly
                        // saved setting governs the very next wait.
                        let interval = match this
                            .update(cx, |shell, _| shell.settings.auto_sync_secs_clamped())
                        {
                            Ok(Some(secs)) => Duration::from_secs(secs),
                            // Setting turned off, or the entity went away -
                            // stop ticking.
                            _ => break,
                        };
                        cx.background_executor().timer(interval).await;
                        let kept_going = this.update(cx, |shell, cx| {
                            // Bail if the feature was switched off while we
                            // slept; the next observer pass will also clear
                            // the task handle, but exiting here is prompt.
                            if shell.settings.auto_sync_secs_clamped().is_none() {
                                return false;
                            }
                            shell.state.update(cx, |state, cx| state.auto_sync_all(cx));
                            true
                        });
                        match kept_going {
                            Ok(true) => continue,
                            Ok(false) | Err(_) => break,
                        }
                    }
                }));
            }
            (false, true) => {
                self.auto_sync_task = None;
            }
            _ => {}
        }
    }

    /// Reconcile the global-hotkey listener with the current settings.
    /// Called from `new` (initial wire-up) and `update_settings`
    /// (toggle / combo change). Idempotent on the no-change path.
    ///
    /// Failure modes are user-actionable, so we cache the error in
    /// `auto_type_hotkey_error` for the Settings UI to display instead
    /// of silently leaving the feature off - that's exactly the
    /// "looks broken" state we want to avoid.
    pub fn sync_auto_type_listener(&mut self, cx: &mut Context<Self>) {
        // Validate the sequence regardless of `enabled` so the Settings
        // UI can show a parse error even when the user is editing a
        // disabled-but-being-set-up feature. Cheap: pure string work.
        self.auto_type_sequence_error =
            autotype::sequence::parse(&self.settings.auto_type_sequence).err();

        let want_listener = self.settings.auto_type_enabled;
        let current_combo = self
            .auto_type_listener
            .as_ref()
            .map(|l| l.id())
            .unwrap_or(0);
        let parsed = autotype::hotkey::parse_combo(&self.settings.auto_type_hotkey);
        let target_id = parsed.as_ref().map(|h| h.id()).unwrap_or(0);

        // No-op shortcut: feature on, combo unchanged, listener already
        // registered. Saves the OS round-trip on every settings save.
        if want_listener && self.auto_type_listener.is_some() && current_combo == target_id {
            self.auto_type_hotkey_error = None;
            return;
        }

        // Tear down any existing listener+poll task. Drop order matters
        // only insofar as the poll task should stop reading the channel
        // before the registration is removed; in practice both are safe
        // to drop concurrently because the channel is process-global.
        self.auto_type_listener = None;
        self.auto_type_poll_task = None;

        if !want_listener {
            self.auto_type_hotkey_error = None;
            return;
        }

        match autotype::HotkeyListener::register(&self.settings.auto_type_hotkey) {
            Ok(listener) => {
                let expected_id = listener.id();
                let window_handle = self.window_handle;
                self.auto_type_listener = Some(listener);
                self.auto_type_hotkey_error = None;
                self.auto_type_poll_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(AUTO_TYPE_POLL_INTERVAL)
                            .await;
                        // Liveness check + non-blocking drain on the
                        // entity context (cheap; no window borrow needed).
                        let fired = this.update(cx, |_shell, _cx| {
                            autotype::hotkey::poll_pressed(expected_id)
                        });
                        let fired = match fired {
                            Ok(f) => f,
                            Err(_) => break, // shell dropped
                        };
                        if !fired {
                            continue;
                        }
                        // Hotkey fired. We dispatch into the window
                        // directly - `App::dispatch_action` would route
                        // through `active_window()`, which is `None`
                        // while another app holds OS focus, and would
                        // then fall back to `dispatch_global_action`
                        // (skipping our element-tree handler entirely).
                        // Going through the window handle gives us a
                        // real `&mut Window` regardless of focus.
                        let entered = window_handle.update(cx, |_root, window, app| {
                            this.update(app, |shell, cx| {
                                let cancellation = shell.state.read(cx).auto_type_cancellation();
                                shell.perform_auto_type(None, cancellation, window, cx);
                            })
                            .ok();
                        });
                        if entered.is_err() {
                            break; // window closed
                        }
                    }
                }));
            }
            Err(e) => {
                self.auto_type_hotkey_error = Some(e.to_string());
            }
        }
    }

    /// Read-only accessors for the Settings UI. Cached errors are
    /// recomputed on every `update_settings` so the UI can render the
    /// up-to-date status without re-parsing on every frame.
    pub fn auto_type_hotkey_error(&self) -> Option<&str> {
        self.auto_type_hotkey_error.as_deref()
    }

    pub fn auto_type_sequence_error(&self) -> Option<&autotype::ParseError> {
        self.auto_type_sequence_error.as_ref()
    }

    /// `true` if the OS currently trusts FerrisPass to use the
    /// Accessibility APIs. Probed live (not cached) because the user
    /// can grant or revoke it at any time via System Settings.
    pub fn auto_type_is_trusted(&self) -> bool {
        autotype::permissions::is_trusted()
    }

    /// Trigger the system prompt that opens the Privacy → Accessibility pane.
    ///
    /// macOS only re-reads the trust bit for new processes, so the Settings
    /// label keeps saying "Not granted" however the user answers. Without the
    /// note that follows, the button looks broken.
    pub fn auto_type_request_trust(&self, window: &mut Window, cx: &mut gpui::App) {
        let _ = autotype::permissions::request_trust();
        window.push_notification(
            "Approve FerrisPass in System Settings, then restart the app for Auto-Type to see it.",
            cx,
        );
    }

    /// Drop reveal state, cancel timers, and clear the clipboard write owned
    /// by this shell without retaining or comparing the copied secret.
    fn wipe_session_secrets(&mut self, cx: &mut Context<Self>) {
        self.revealed_entry_id = None;
        self.clear_owned_clipboard(cx);
        self.clipboard_clear_task = None;
        self.clipboard_clear_deadline = None;
        self.clipboard_pill_tick = None;
        // Drop any pending launch payloads - each handle's Drop unlinks
        // its file. Cancel the cleanup timers since we just did the
        // cleanup ourselves. Then purge the launch tempdir for good
        // measure: covers anything raced in between by another instance
        // or anything our own Drop missed.
        self.pending_launches.clear();
        self.launch_cleanup_tasks.clear();
        crate::launch::sweeper::purge_all();
    }

    fn clear_owned_clipboard(&mut self, _cx: &mut Context<Self>) {
        let Some(write) = self.pending_clipboard_write.take() else {
            return;
        };
        match write {
            #[cfg(target_os = "macos")]
            PendingClipboardWrite::Native(change_count) => {
                let _ = clear_if_unchanged(change_count);
            }
            #[cfg(not(target_os = "macos"))]
            PendingClipboardWrite::Portable(_) => {
                // GPUI has no portable clipboard generation. Clearing is
                // unconditional here, but only while our opaque write token
                // is still current; no secret is retained for comparison.
                _cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
            }
        }
    }

    fn clear_unlock_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.password_input.update(cx, |input, cx| {
            input.set_masked(true, window, cx);
            input.set_value("", window, cx);
        });
        self.keyfile_input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub fn arm_perma_delete(&mut self, entry_id: String, cx: &mut Context<Self>) {
        self.pending_perma_delete = Some(entry_id);
        cx.notify();
    }

    pub fn clear_perma_delete(&mut self, cx: &mut Context<Self>) {
        if self.pending_perma_delete.take().is_some() {
            cx.notify();
        }
    }

    pub fn state(&self) -> &Entity<AppState> {
        &self.state
    }

    pub fn entry_list_scroll(&self) -> &VirtualListScrollHandle {
        &self.entry_list_scroll
    }

    pub fn password_input(&self) -> &Entity<InputState> {
        &self.password_input
    }

    pub fn keyfile_input(&self) -> &Entity<InputState> {
        &self.keyfile_input
    }

    pub fn search_input(&self) -> &Entity<InputState> {
        &self.search_input
    }

    pub fn new_entry_title_input(&self) -> &Entity<InputState> {
        &self.new_entry_title_input
    }

    pub fn new_entry_username_input(&self) -> &Entity<InputState> {
        &self.new_entry_username_input
    }

    pub fn new_entry_password_input(&self) -> &Entity<InputState> {
        &self.new_entry_password_input
    }

    pub fn new_entry_url_input(&self) -> &Entity<InputState> {
        &self.new_entry_url_input
    }

    pub fn new_entry_notes_input(&self) -> &Entity<InputState> {
        &self.new_entry_notes_input
    }

    pub fn new_entry_otp_input(&self) -> &Entity<InputState> {
        &self.new_entry_otp_input
    }

    pub fn new_group_name_input(&self) -> &Entity<InputState> {
        &self.new_group_name_input
    }

    pub fn picker_query_input(&self) -> &Entity<InputState> {
        &self.picker_query_input
    }

    pub fn new_entry_group_filter_input(&self) -> &Entity<InputState> {
        &self.new_entry_group_filter_input
    }

    pub fn vault_switcher_input(&self) -> &Entity<InputState> {
        &self.vault_switcher_input
    }

    pub fn auto_type_sequence_input(&self) -> &Entity<InputState> {
        &self.auto_type_sequence_input
    }

    /// Open a save-file picker prefilled with the picked file's name, then
    /// trigger the download once the user confirms. If they cancel, leave
    /// the connect flow in the Picking step so they can pick something else.
    pub fn start_pick_kdbx_file(
        &mut self,
        hit: crate::sync::graph::DriveItemHit,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suggested_name = hit.name.clone();
        let initial_dir = home_dir()
            .map(|h| PathBuf::from(h).join("Documents"))
            .unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&initial_dir, Some(&suggested_name));

        let state = self.state.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(path))) = picker.await else {
                return;
            };
            state.update(cx, |state, cx| {
                state.pick_kdbx_file(hit, path, cx);
            });
        })
        .detach();
    }

    /// First half of the iCloud "open existing" flow. The provider validates
    /// that the selected path is actually ubiquitous before publishing any
    /// local state.
    pub fn prompt_for_icloud_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a KeePass vault in iCloud Drive".into()),
        });
        let shell = cx.entity();
        cx.spawn_in(window, async move |_, window| {
            let remote = paths.await.ok()?.ok()??.first()?.clone();
            window
                .update(|window, cx| {
                    shell.update(cx, |shell, cx| {
                        shell.prompt_for_icloud_local_copy(remote, window, cx)
                    })
                })
                .ok()
        })
        .detach();
    }

    fn prompt_for_icloud_local_copy(
        &mut self,
        remote: PathBuf,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suggested_name = remote.file_name().map_or_else(
            || "vault.kdbx".to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let initial_dir = home_dir()
            .map(|home| PathBuf::from(home).join("Documents"))
            .unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&initial_dir, Some(&suggested_name));
        let state = self.state.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(local))) = picker.await else {
                return;
            };
            state.update(cx, |state, cx| {
                state.connect_icloud_existing(remote, local, cx);
            });
        })
        .detach();
    }

    pub fn prompt_for_icloud_publish(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let suggested_name = self
            .state
            .read(cx)
            .active_vault_file_name()
            .unwrap_or_else(|| "vault.kdbx".into());
        let initial_dir = home_dir()
            .map(|home| {
                let cloud =
                    PathBuf::from(&home).join("Library/Mobile Documents/com~apple~CloudDocs");
                if cloud.is_dir() {
                    cloud
                } else {
                    PathBuf::from(home).join("Documents")
                }
            })
            .unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&initial_dir, Some(&suggested_name));
        let state = self.state.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(remote))) = picker.await else {
                return;
            };
            state.update(cx, |state, cx| {
                state.publish_active_to_icloud(remote, cx);
            });
        })
        .detach();
    }

    /// Open a URL in the user's default browser. Used by the device-code
    /// step's "Open in browser" button - opens https://microsoft.com/devicelogin
    /// (or whatever the server gave us) so the user doesn't have to copy/paste.
    pub fn open_browser(url: &str, cx: &mut gpui::App) {
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("open").arg(url).spawn();
        }
        #[cfg(not(target_os = "macos"))]
        cx.open_url(url);
    }

    /// Snapshot the AddEntry form into an `EntryDraft`. Tags aren't editable
    /// in the modal yet; we leave them empty so create_entry doesn't accidentally
    /// add ghost tags.
    pub fn collect_entry_draft(&self, cx: &gpui::App) -> crate::keepass::EntryDraft {
        let custom_fields = self
            .new_entry_custom_fields
            .iter()
            .map(|row| crate::domain::CustomField {
                key: row.key_input.read(cx).value().to_string(),
                value: row.value_input.read(cx).value().to_string(),
                protected: row.protected,
            })
            // Empty-key rows are treated as "row the user added but
            // never filled" - silently dropped on save rather than
            // polluting the database with `""`-keyed attributes.
            .filter(|f| !f.key.trim().is_empty())
            .collect();
        crate::keepass::EntryDraft {
            title: self.new_entry_title_input.read(cx).value().to_string(),
            username: self.new_entry_username_input.read(cx).value().to_string(),
            password: Zeroizing::new(self.new_entry_password_input.read(cx).value().to_string()),
            url: self.new_entry_url_input.read(cx).value().to_string(),
            notes: self.new_entry_notes_input.read(cx).value().to_string(),
            tags: Vec::new(),
            otp: Zeroizing::new(self.new_entry_otp_input.read(cx).value().to_string()),
            custom_fields,
        }
    }

    /// Save the entry editor, from the Save button or from Enter.
    ///
    /// It used to live inline in the render closure, which is why Enter did
    /// nothing here while the identical Add Group modal submitted on Enter,
    /// and why a missing title arrived as a toast rather than as a message
    /// next to the field it is about.
    pub(crate) fn submit_entry_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editing_id = match self.state.read(cx).overlay() {
            Overlay::EditEntry { entry_id } => Some(entry_id.clone()),
            _ => None,
        };
        let draft = self.collect_entry_draft(cx);
        if draft.title.trim().is_empty() {
            self.entry_form_error = Some("A title is required.".into());
            cx.notify();
            return;
        }
        let target_group_id = self.new_entry_target_group_id.clone().or_else(|| {
            self.state
                .read(cx)
                .vault_browser()
                .map(|browser| match browser.selection {
                    crate::app::LibrarySelection::Group(id) => id,
                    _ => browser.snapshot.root.id.clone(),
                })
        });

        let state = self.state.clone();
        // A pick in Edit mode that differs from the entry's group moves the
        // entry, in one mutation with the field changes if there are any. A
        // pure move hands over no draft: saving one would rewrite fields the
        // user never touched (`apply_draft_to_entry` sets the protection of
        // the standard fields and adds the ones an entry lacks). For the same
        // reason an edit that changed nothing writes nothing.
        let pending_move = self.pending_group_move(cx);
        // Without a baseline the editor cannot tell what changed, so it
        // saves the draft rather than risk dropping an edit.
        let fields_changed = self.entry_form_baseline.is_none() || self.entry_fields_changed(cx);
        let result = match (editing_id.as_ref(), pending_move.as_ref()) {
            (Some(entry_id), Some(target)) => state.update(cx, |state, cx| {
                state.update_and_move_entry(entry_id, fields_changed.then_some(draft), target, cx)
            }),
            (Some(_), None) if !fields_changed => Ok(()),
            (Some(entry_id), None) => {
                state.update(cx, |state, cx| state.update_entry(entry_id, draft, cx))
            }
            (None, _) => {
                let Some(group_id) = target_group_id else {
                    self.entry_form_error = Some("Pick a group to save this entry in.".into());
                    cx.notify();
                    return;
                };
                state
                    .update(cx, |state, cx| state.create_entry(&group_id, draft, cx))
                    .map(|_id| ())
            }
        };
        match result {
            Ok(()) => {
                // The entry leaves the list it was in, so say where it went.
                let moved_to = pending_move.as_ref().and_then(|group_id| {
                    self.state.read(cx).vault_browser().and_then(|browser| {
                        browser
                            .snapshot
                            .find_group(group_id)
                            .map(|group| line(&group.name))
                    })
                });
                let message: Option<SharedString> = match (editing_id.is_some(), moved_to) {
                    (true, Some(group)) if fields_changed => {
                        Some(format!("Changes saved, entry moved to {group}.").into())
                    }
                    (true, Some(group)) => Some(format!("Moved to {group}.").into()),
                    (true, None) if fields_changed => Some("Changes saved.".into()),
                    // Nothing was written, so there is nothing to report.
                    (true, None) => None,
                    (false, _) => Some("Entry saved.".into()),
                };
                self.clear_entry_form(window, cx);
                self.state.clone().update(cx, |state, cx| {
                    let _ = state.close_overlay(cx);
                });
                if let Some(message) = message {
                    window.push_notification(message, cx);
                }
            }
            Err(error) => {
                self.entry_form_error = Some(errors::mutation_message(&error));
                cx.notify();
            }
        }
    }

    pub fn entry_form_error(&self) -> Option<&str> {
        self.entry_form_error.as_deref()
    }

    fn on_entry_form_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            // A validation message is about what was in the field a moment
            // ago, and so is an armed discard: the user was warned about the
            // draft as it stood, kept typing, and the next closing action
            // would otherwise have thrown away edits nobody warned them
            // about. Typing re-arms the question.
            let stale = self.entry_form_error.take().is_some() || self.entry_discard_armed;
            self.entry_discard_armed = false;
            if stale {
                cx.notify();
            }
        }
        if matches!(event, InputEvent::PressEnter { .. }) {
            self.submit_entry_form(window, cx);
        }
    }

    /// Fingerprint the editor's current contents. Hashing the same draft the
    /// save path builds means a field the save ignores cannot count as an
    /// unsaved change.
    fn entry_form_fingerprint(&self, cx: &gpui::App) -> [u8; 32] {
        use sha2::{Digest as _, Sha256};
        let draft = self.collect_entry_draft(cx);
        let mut hasher = Sha256::new();
        for part in [
            &draft.title,
            &draft.username,
            &draft.password,
            &draft.url,
            &draft.notes,
            &draft.otp,
        ] {
            hasher.update(part.as_bytes());
            hasher.update([0]);
        }
        for field in &draft.custom_fields {
            hasher.update(field.key.as_bytes());
            hasher.update([0]);
            hasher.update(field.value.as_bytes());
            hasher.update([u8::from(field.protected)]);
        }
        hasher.finalize().into()
    }

    /// Remember what the editor looked like when it opened. Call after any
    /// prefill, or the prefill itself reads as the user's typing.
    pub(crate) fn mark_entry_form_pristine(&mut self, cx: &gpui::App) {
        self.entry_form_baseline = Some(self.entry_form_fingerprint(cx));
        self.entry_discard_armed = false;
    }

    /// Whether any field differs from what the editor opened with.
    fn entry_fields_changed(&self, cx: &gpui::App) -> bool {
        self.entry_form_baseline
            .is_some_and(|baseline| baseline != self.entry_form_fingerprint(cx))
    }

    /// The group the edited entry moves to on save: a pick in Edit mode that
    /// differs from the group the entry is in. A pick in Add mode only says
    /// where a new entry lands, and picking the entry's own group changes
    /// nothing, so neither counts.
    fn pending_group_move(&self, cx: &gpui::App) -> Option<String> {
        let target = self.new_entry_target_group_id.as_ref()?;
        let state = self.state.read(cx);
        let Overlay::EditEntry { entry_id } = state.overlay() else {
            return None;
        };
        let current = state
            .vault_browser()?
            .snapshot
            .find_entry_group_id(entry_id);
        (current.as_deref() != Some(target.as_str())).then(|| target.clone())
    }

    /// A pending move is lost on close as silently as a typed change, so it
    /// counts as one.
    pub fn entry_form_is_dirty(&self, cx: &gpui::App) -> bool {
        self.entry_fields_changed(cx) || self.pending_group_move(cx).is_some()
    }

    pub fn entry_discard_armed(&self) -> bool {
        self.entry_discard_armed
    }

    /// The one gate in front of everything that would throw away a
    /// half-written entry: Cancel, Escape, Cmd+O, Cmd+L, Cmd+comma, Cmd+W and
    /// Cmd+Q all clear the editor, and none of them is covered by the
    /// unpersisted-save veto because the draft never reached the vault.
    ///
    /// Returns `true` when the caller must stand down. The first attempt arms
    /// the discard banner and consumes the gesture; repeating it goes through,
    /// which is the same two-step the Escape key has always used.
    pub(crate) fn entry_draft_blocks_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.entry_form_is_dirty(cx) && !self.entry_discard_armed {
            self.entry_discard_armed = true;
            cx.notify();
            return true;
        }
        false
    }

    /// Close the entry editor, asking first if there is anything to lose.
    /// Shared by the Cancel button and the Escape key so both behave the same.
    pub(crate) fn request_close_entry_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.clear_entry_form(window, cx);
        self.state.clone().update(cx, |state, cx| {
            let _ = state.close_overlay(cx);
        });
    }

    /// Read-only access to the live editor rows, used by the modal's
    /// render code to lay out the inputs.
    pub fn new_entry_custom_fields(&self) -> &[CustomFieldDraftInputs] {
        &self.new_entry_custom_fields
    }

    /// Build one custom-field row and wire its two inputs to the same
    /// handler the fixed fields use, so Enter saves and typing counts as a
    /// change here too. Every construction site goes through this: rows built
    /// by hand were invisible to both.
    fn custom_field_row(
        &mut self,
        key_input: Entity<InputState>,
        value_input: Entity<InputState>,
        protected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> CustomFieldDraftInputs {
        let id = self.next_custom_field_id;
        self.next_custom_field_id = self.next_custom_field_id.wrapping_add(1);
        let subscriptions = [
            cx.subscribe_in(&key_input, window, Self::on_entry_form_input_event),
            cx.subscribe_in(&value_input, window, Self::on_entry_form_input_event),
        ];
        CustomFieldDraftInputs {
            id,
            key_input,
            value_input,
            protected,
            _subscriptions: subscriptions,
        }
    }

    /// Append a fresh empty row at the bottom of the editor. Returns
    /// the new row's id so the click handler can focus it (future).
    pub fn add_custom_field_row(&mut self, window: &mut Window, cx: &mut Context<Self>) -> usize {
        let key_input = cx.new(|cx| InputState::new(window, cx).placeholder("Key"));
        let value_input = cx.new(|cx| InputState::new(window, cx).placeholder("Value"));
        let row = self.custom_field_row(key_input, value_input, false, window, cx);
        let id = row.id;
        self.new_entry_custom_fields.push(row);
        cx.notify();
        id
    }

    /// Quick-add: drop in the canonical SAP-connection rows in one
    /// click. Keys are pre-filled (`SAP_HOST`, `SAP_INSTANCE`, …) and
    /// each value input gets a placeholder hint so the user knows
    /// what to type. Skips any row whose key already exists in the
    /// editor - clicking the button twice is idempotent rather than
    /// producing duplicate rows.
    pub fn add_sap_connection_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (key, value_placeholder) in crate::launch::sap::QUICK_ADD_KEYS {
            // Idempotency: don't stack multiple SAP_HOST rows on
            // repeat clicks. Match against any existing row regardless
            // of whether the user has typed into it yet.
            let already_present = self
                .new_entry_custom_fields
                .iter()
                .any(|row| row.key_input.read(cx).value().as_ref() == *key);
            if already_present {
                continue;
            }
            let placeholder: SharedString = (*value_placeholder).into();
            let key_input = cx.new(|cx| InputState::new(window, cx).placeholder("Key"));
            let value_input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
            // Pre-fill the key so the row is functional immediately;
            // the value stays empty for the user to fill.
            key_input.update(cx, |s, cx| s.set_value(*key, window, cx));
            let row = self.custom_field_row(key_input, value_input, false, window, cx);
            self.new_entry_custom_fields.push(row);
        }
        cx.notify();
    }

    /// Remove a row by its stable id (the trash button on each row).
    pub fn remove_custom_field_row(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.new_entry_custom_fields.iter().find(|row| row.id == id) {
            row.key_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            row.value_input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.new_entry_custom_fields.retain(|row| row.id != id);
        cx.notify();
    }

    /// Flip the `protected` flag on a row. Used by the lock/unlock
    /// toggle button in each editor row.
    pub fn toggle_custom_field_protected(&mut self, id: usize, cx: &mut Context<Self>) {
        for row in &mut self.new_entry_custom_fields {
            if row.id == id {
                row.protected = !row.protected;
                cx.notify();
                break;
            }
        }
    }

    /// Clear every AddEntry input. Called after a successful save and on
    /// Cancel so the next "New entry" opens with a blank form.
    pub fn clear_entry_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.entry_form_baseline = None;
        self.entry_discard_armed = false;
        self.entry_form_error = None;
        for input in [
            &self.new_entry_title_input,
            &self.new_entry_username_input,
            &self.new_entry_url_input,
            &self.new_entry_notes_input,
        ] {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        for input in [&self.new_entry_password_input, &self.new_entry_otp_input] {
            input.update(cx, |state, cx| {
                state.set_masked(true, window, cx);
                state.set_value("", window, cx);
            });
        }
        // Clear row entities before dropping our handles. GPUI may retain an
        // entity until the end of the frame, so dropping the Vec alone is not
        // an immediate in-memory wipe of protected custom values.
        for row in &self.new_entry_custom_fields {
            row.key_input
                .update(cx, |state, cx| state.set_value("", window, cx));
            row.value_input.update(cx, |state, cx| {
                if row.protected {
                    state.set_masked(true, window, cx);
                }
                state.set_value("", window, cx);
            });
        }
        // Drop any explicit target-group pick so the next open re-derives
        // from the current sidebar selection, and snap the picker shut.
        self.new_entry_target_group_id = None;
        self.new_entry_picker_open = false;
        self.new_entry_group_filter_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        // Drop all custom-field rows. Their `Entity<InputState>`s are
        // released on Vec drop; gpui will GC them once no view still
        // references them. Don't reset `next_custom_field_id` - keeping
        // it monotonic across opens guarantees stable element keys
        // even when the user rapidly opens/closes the modal.
        self.new_entry_custom_fields.clear();
    }

    /// User's explicit target-group pick for the AddEntry modal, if any.
    /// `None` means "follow the sidebar selection" (the fallback handled
    /// in `add_entry::render`).
    pub fn new_entry_target_group_id(&self) -> Option<&str> {
        self.new_entry_target_group_id.as_deref()
    }

    /// File the entry being edited (or created) into `group_id`. Closes the
    /// picker and hands focus back to the form, so Enter saves right away.
    pub fn set_new_entry_target_group(
        &mut self,
        group_id: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_entry_target_group_id = Some(group_id.into());
        self.new_entry_picker_open = false;
        // Like typing: a warning about the draft as it stood no longer
        // covers it.
        self.entry_discard_armed = false;
        self.new_entry_title_input
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub fn new_entry_picker_open(&self) -> bool {
        self.new_entry_picker_open
    }

    pub fn toggle_new_entry_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_entry_picker_open {
            self.close_new_entry_picker(window, cx);
        } else {
            self.open_new_entry_picker(window, cx);
        }
    }

    /// Expand the group picker with an empty, focused search field.
    pub fn open_new_entry_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_entry_picker_open = true;
        self.new_entry_group_filter_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn close_new_entry_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_entry_picker_open = false;
        self.new_entry_title_input
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    /// Read the current generator length from the slider state. Centralised so
    /// `generate_password` and the AddEntry card render code stay in sync on
    /// rounding rules.
    pub fn gen_length(&self, cx: &gpui::App) -> usize {
        self.gen_length_state.read(cx).value().start().round() as usize
    }

    pub fn gen_length_state(&self) -> &Entity<SliderState> {
        &self.gen_length_state
    }

    pub fn gen_classes(&self) -> crate::keepass::password_gen::CharClasses {
        self.gen_classes
    }

    /// Toggle one of the four character classes by index (0=upper, 1=lower,
    /// 2=digits, 3=symbols). Refuses the toggle if it would leave zero classes
    /// enabled - without this the generator silently falls back to lowercase
    /// and the user's "all unchecked" state would produce passwords that
    /// disagree with the disabled chips.
    pub fn toggle_gen_class(&mut self, idx: usize, cx: &mut Context<Self>) {
        let mut next = self.gen_classes;
        let slot = match idx {
            0 => &mut next.upper,
            1 => &mut next.lower,
            2 => &mut next.digits,
            3 => &mut next.symbols,
            _ => return,
        };
        *slot = !*slot;
        let any_enabled = next.upper || next.lower || next.digits || next.symbols;
        if !any_enabled {
            return;
        }
        self.gen_classes = next;
        cx.notify();
    }

    /// Generate a fresh password using the current slider length and class
    /// toggles, then drop the result into the AddEntry password field.
    pub fn generate_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let length = self.gen_length(cx);
        let pw = crate::keepass::password_gen::generate(length, self.gen_classes);
        self.new_entry_password_input.update(cx, |state, cx| {
            state.set_masked(true, window, cx);
            state.set_value(pw, window, cx);
        });
    }

    fn on_action_open_vault(&mut self, _: &OpenVault, window: &mut Window, cx: &mut Context<Self>) {
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.prompt_for_vault_path(window, cx);
    }

    fn on_action_open_vault_switcher(
        &mut self,
        _: &OpenVaultSwitcher,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Opening the switcher replaces the entry editor, so the draft has
        // to be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // Toggle: ⌘O while the switcher is already open closes it. Same
        // ergonomics as ⌘, on Settings.
        if matches!(self.state.read(cx).overlay(), Overlay::VaultSwitcher) {
            self.state.update(cx, |state, cx| state.close_overlay(cx));
            return;
        }
        // Always start with an empty filter so previous queries don't carry
        // over between invocations.
        self.vault_switcher_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
    }

    fn on_action_open_add_vault(
        &mut self,
        _: &OpenAddVault,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.state
            .update(cx, |state, cx| state.open_overlay(Overlay::AddVault, cx));
    }

    fn on_action_submit_password(
        &mut self,
        _: &SubmitPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The Enter keybinding is global, but pressing Enter inside an
        // overlay (vault switcher, conflict picker, …) shouldn't also
        // submit the underlying unlock prompt. The overlay's own Input
        // handles its `PressEnter` event; let it own the keystroke.
        if self.state.read(cx).overlay().is_active() {
            return;
        }
        self.submit_password(window, cx);
    }

    fn on_action_submit_biometric_unlock(
        &mut self,
        _: &crate::app::actions::SubmitBiometricUnlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Same overlay gate as `submit_password`: don't fire while
        // an overlay's own Input owns the keystroke.
        if self.state.read(cx).overlay().is_active() {
            return;
        }
        self.submit_biometric_unlock(window, cx);
    }

    fn on_action_toggle_biometric_enrollment(
        &mut self,
        _: &crate::app::actions::ToggleBiometricEnrollment,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = !self.state.read(cx).pending_biometric_enrollment();
        self.state.update(cx, |state, cx| {
            state.set_pending_biometric_enrollment(next, cx)
        });
    }

    fn on_action_forget_biometric(
        &mut self,
        _: &crate::app::actions::ForgetBiometric,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.state.read(cx).pending_unlock_path() else {
            return;
        };
        let removed = self
            .state
            .update(cx, |state, cx| state.forget_biometric(&path, cx));
        if !removed {
            // Keychain delete couldn't be confirmed - the registry
            // pointer is kept on purpose so the password isn't
            // orphaned. Tell the user rather than silently pretending
            // it worked.
            window.push_notification(
                "Couldn't remove the Touch ID entry from the keychain. \
                 The vault still has Touch ID enabled - try again.",
                cx,
            );
        }
    }

    fn on_action_cancel_unlock(
        &mut self,
        _: &CancelUnlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Escape unwinds in priority order: armed perma-delete → armed group
        // delete → open overlay → unlock prompt. Each layer eats the keystroke
        // so a single Escape never collapses two layers at once.
        if self.pending_perma_delete.is_some() {
            self.clear_perma_delete(cx);
            return;
        }
        if self.pending_group_delete.is_some() {
            self.cancel_group_delete(cx);
            return;
        }
        if self.disconnect_armed {
            self.cancel_disconnect(cx);
            return;
        }
        if self.new_entry_picker_open
            && matches!(
                self.state.read(cx).overlay(),
                Overlay::AddEntry | Overlay::EditEntry { .. }
            )
        {
            self.close_new_entry_picker(window, cx);
            return;
        }
        // A half-written entry, and its freshly generated password, used to
        // vanish on one Escape with no warning. The first Escape arms the
        // discard, the second one performs it.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        let closed = self.state.update(cx, |state, cx| state.close_overlay(cx));
        if closed {
            return;
        }
        self.cancel_unlock(window, cx);
    }

    fn on_action_lock_vault(&mut self, _: &LockVault, window: &mut Window, cx: &mut Context<Self>) {
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.lock_vault(window, cx);
    }

    fn on_action_focus_search(
        &mut self,
        _: &FocusSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search(window, cx);
    }

    fn on_action_copy_username(
        &mut self,
        _: &CopyUsername,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_value(CopyValueKind::Username, window, cx);
    }

    fn on_action_copy_url(&mut self, _: &CopyUrl, window: &mut Window, cx: &mut Context<Self>) {
        self.copy_selected_value(CopyValueKind::Url, window, cx);
    }

    fn on_action_copy_password(
        &mut self,
        _: &CopyPassword,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.copy_selected_value(CopyValueKind::Password, window, cx);
    }

    /// Global-hotkey route. Reads the window in front, finds the one entry
    /// that matches it (`autotype::matcher`), and types the configured
    /// sequence into it. All preconditions surface as
    /// a toast notification - silent failure here would have the
    /// feature looking broken (the user pressed the hotkey, nothing
    /// happened, no clue why).
    fn on_action_perform_auto_type(
        &mut self,
        _: &PerformAutoType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cancellation = self.state.read(cx).auto_type_cancellation();
        self.perform_auto_type(None, cancellation, window, cx);
    }

    /// In-app ⌘⇧T route: types the *currently-selected* entry after a
    /// short countdown. The countdown is what lets the user press the
    /// shortcut from inside FerrisPass and still aim the keystrokes
    /// at a different window - the global hotkey is the better
    /// ergonomic, but this is the discoverable in-app entry point.
    fn on_action_perform_auto_type_for_selected(
        &mut self,
        _: &PerformAutoTypeForSelected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry_id) = self.selected_entry_id(cx) else {
            window.push_notification("Select an entry first.", cx);
            return;
        };
        // Quick preconditions check before we surface a countdown the
        // user would be waiting for in vain. Permission + vault-open
        // are the load-bearing ones; foreground is deferred to the
        // moment the typing happens (it'll have changed by then).
        if !autotype::permissions::is_trusted() {
            window.push_notification(
                "Auto-Type needs Accessibility access. Open Settings → Auto-Type to grant.",
                cx,
            );
            return;
        }
        if !matches!(
            self.state.read(cx).vault_status(),
            crate::app::VaultStatus::Open { .. }
        ) {
            window.push_notification("Unlock the vault first.", cx);
            return;
        }
        window.push_notification(
            format!(
                "Auto-Type starting in {AUTO_TYPE_COUNTDOWN_SECS} s - switch to the target window."
            ),
            cx,
        );
        let cancellation = self.state.read(cx).auto_type_cancellation();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(AUTO_TYPE_COUNTDOWN_SECS))
                .await;
            if cancellation.is_cancelled() {
                return;
            }
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.perform_auto_type(Some(entry_id.clone()), cancellation.clone(), window, cx);
            });
        })
        .detach();
    }

    /// Shared implementation between the global-hotkey and in-app
    /// routes. `force_entry_id` = `Some(id)` skips the URL-matching
    /// step and types the given entry's credentials regardless of
    /// the foreground app.
    ///
    /// Two-phase flow against `autotype`'s orchestrator: `prepare`
    /// validates everything and produces an owned `TypePlan` on the
    /// foreground (cheap, must hold the AppState borrow to read the
    /// cleartext password); `execute` runs the blocking typer on a
    /// background task. The completion result is mapped back through
    /// the same `Outcome` enum the orchestrator uses everywhere else, so
    /// `TypingFailed` actually reaches the user instead of being silently
    /// swallowed by a fire-and-forget spawn.
    fn perform_auto_type(
        &mut self,
        force_entry_id: Option<String>,
        cancellation: autotype::CancellationToken,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Stale countdowns and queued hotkey work are deliberately silent.
        if cancellation.is_cancelled() {
            return;
        }
        let Some(foreground) = autotype::window::foreground() else {
            window.push_notification(AUTO_TYPE_NO_WINDOW, cx);
            return;
        };

        // Build the orchestrator input under a single AppState read.
        // The closure captures `&VaultDocument` for the password
        // resolver - that borrow is alive only while `prepare` runs,
        // which is synchronous.
        let template = self.settings.auto_type_sequence.clone();
        let prepared: Result<autotype::TypePlan, autotype::Outcome> = {
            let state = self.state.read(cx);
            match state.vault_status() {
                crate::app::VaultStatus::Open { document, .. } => {
                    let snapshot = document.snapshot_rc();
                    autotype::prepare(autotype::PerformInput {
                        cancellation,
                        foreground: foreground.clone(),
                        snapshot: &snapshot,
                        resolve_password: &|id: &str| document.password_for_entry(id),
                        sequence_template: &template,
                        force_entry_id,
                    })
                }
                _ => Err(autotype::Outcome::VaultLocked),
            }
        };

        let plan = match prepared {
            Ok(plan) => plan,
            Err(outcome) => {
                self.notify_auto_type_outcome(outcome, &foreground, window, cx);
                return;
            }
        };

        // Mark recently-used now - the typing succeeds asynchronously,
        // but from the user's perspective they've authenticated with
        // this entry the moment they pressed the hotkey. (Background
        // task failure still surfaces via the notification.)
        self.state
            .update(cx, |state, _| state.mark_entry_used(&plan.entry_id));

        // Spawn the (blocking) typer on a background task. The plan
        // - and the cleartext password it carries inside its TypeOps
        // - is moved into the task and dropped when the task ends.
        let completion_cancellation = plan.cancellation.clone();
        let task = cx.background_spawn(async move { autotype::execute(plan) });
        let foreground_for_callback = foreground;
        cx.spawn_in(window, async move |this, cx| {
            let outcome = task.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if completion_cancellation.is_cancelled() {
                    return;
                }
                shell.notify_auto_type_outcome(outcome, &foreground_for_callback, window, cx);
            });
        })
        .detach();
    }

    /// Translate an `autotype::Outcome` into a single user-facing
    /// toast. Centralised so the success and every failure path land
    /// through the same wording table, which makes copy-edits a
    /// one-place change and stops the UI from claiming success on a
    /// typer error.
    fn notify_auto_type_outcome(
        &mut self,
        outcome: autotype::Outcome,
        foreground: &autotype::ForegroundInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use autotype::Outcome;
        match outcome {
            Outcome::Cancelled => {}
            Outcome::Typed { entry_title } => {
                window.push_notification(format!("Auto-typed {}.", line(&entry_title)), cx);
            }
            Outcome::NotTrusted => {
                window.push_notification(
                    "Auto-Type needs Accessibility access. Open Settings → Auto-Type to grant.",
                    cx,
                );
            }
            Outcome::NoForeground => {
                window.push_notification(AUTO_TYPE_NO_WINDOW, cx);
            }
            Outcome::SelfForeground => {
                window.push_notification(
                    "Switch to your target window before triggering Auto-Type.",
                    cx,
                );
            }
            Outcome::VaultLocked => {
                window.push_notification("Unlock the vault first.", cx);
            }
            Outcome::NoMatch => {
                window.push_notification(no_match_message(foreground, false), cx);
            }
            Outcome::HeldBackInBrowser => {
                window.push_notification(no_match_message(foreground, true), cx);
            }
            Outcome::SeveralMatches => {
                window.push_notification(several_matches_message(foreground), cx);
            }
            Outcome::EntryGone => {
                window.push_notification(AUTO_TYPE_ENTRY_GONE, cx);
            }
            Outcome::NoPassword => {
                window.push_notification("The matched entry has no password set.", cx);
            }
            Outcome::AutoTypeDisabled { entry_title } => {
                window.push_notification(
                    format!(
                        "Auto-Type is disabled for \"{}\" (KeePass entry setting).",
                        line(&entry_title)
                    ),
                    cx,
                );
            }
            Outcome::BadSequence(error) => {
                // Cache for the Settings tab and surface inline so the
                // user knows which knob to turn.
                window.push_notification(format!("Auto-Type sequence invalid: {error}"), cx);
                self.auto_type_sequence_error = Some(error);
            }
            Outcome::TypingFailed(message) => {
                window.push_notification(format!("Auto-Type failed: {message}"), cx);
            }
            Outcome::FocusChanged { app_name } => {
                let message = if app_name.is_empty() {
                    "Auto-Type cancelled - the target window lost focus.".to_string()
                } else {
                    format!("Auto-Type cancelled - {app_name} has the keyboard focus.")
                };
                window.push_notification(message, cx);
            }
        }
    }

    fn on_action_open_connect(
        &mut self,
        _: &OpenConnect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // The input entity outlives an individual Connect overlay. Clear its
        // displayed value as well as resetting ConnectFlow::Picking::query,
        // otherwise reopening the flow shows the previous session's filter.
        self.picker_query_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::Connect, cx);
            state.begin_connect_flow(cx);
        });
    }

    fn on_action_open_reconnect(
        &mut self,
        _: &OpenReconnect,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // Token-only re-auth of the active synced vault - NOT the full
        // picker-driven connect flow (which would download a duplicate
        // local copy). `start_sharepoint_reconnect` reuses the existing
        // on-disk SyncConfig and opens straight onto the device-code step.
        self.state
            .update(cx, |state, cx| state.start_sharepoint_reconnect(cx));
    }

    fn on_action_add_sharepoint_vault(
        &mut self,
        _: &AddSharePointVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.picker_query_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::Connect, cx);
            state.begin_connect_flow(cx);
            state.start_sharepoint_connect(cx);
        });
    }

    fn on_action_open_settings(
        &mut self,
        _: &OpenSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // Universally available - no vault-open gate.
        self.settings_tab = SettingsTab::General;
        self.state
            .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
    }

    fn on_action_open_sync_settings(
        &mut self,
        _: &OpenSyncSettings,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        // Same Settings overlay as ⌘, but jumps directly to the Sync
        // tab. Reachable from the vault-header sync chip and ⌘⇧, so
        // users can land where they were going without a tab click.
        //
        // Gate: Sync makes no sense without a decrypted vault - fall
        // back to General so the keybinding still opens *something*
        // useful from the locked perspective rather than dropping the
        // user onto a tab they can't act on.
        let vault_open = matches!(
            self.state.read(cx).vault_status(),
            crate::app::VaultStatus::Open { .. }
        );
        self.settings_tab = if vault_open {
            SettingsTab::Sync
        } else {
            SettingsTab::General
        };
        self.state
            .update(cx, |state, cx| state.open_overlay(Overlay::Settings, cx));
    }

    fn on_action_install_update(
        &mut self,
        _: &InstallUpdate,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| state.install_update(cx));
    }

    fn on_action_open_whats_new(
        &mut self,
        _: &OpenWhatsNew,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.state.update(cx, |state, cx| state.open_whats_new(cx));
    }

    fn on_action_open_about(
        &mut self,
        _: &OpenAbout,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.state.update(cx, |state, cx| state.open_about(cx));
    }

    fn on_action_sync_now(&mut self, _: &SyncNow, window: &mut Window, cx: &mut Context<Self>) {
        use crate::app::SyncActivity;

        // The `Copy` summary, not a clone of the status: the branch below
        // needs four cases, while cloning `SyncStatus` deep-copies two
        // decrypted databases whenever a conflict is open.
        match self.state.read(cx).sync_activity() {
            // Nothing to sync against - fall back to the Sync settings tab
            // so the user can connect or re-authenticate.
            SyncActivity::Inactive => {
                window.dispatch_action(Box::new(OpenSyncSettings), cx);
            }
            // Already in flight or awaiting user input - do nothing.
            SyncActivity::Busy => {}
            SyncActivity::Resting | SyncActivity::Failed => {
                self.state.update(cx, |state, cx| state.sync_now(cx));
            }
        }
    }

    fn on_action_download_favicons(
        &mut self,
        _: &DownloadFavicons,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .update(cx, |state, cx| state.start_favicon_download(cx));
    }

    fn on_action_new_entry(&mut self, _: &NewEntry, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = matches!(
            self.state.read(cx).vault_status(),
            crate::app::VaultStatus::Open { .. }
        );
        if is_open {
            // Cmd+N over an open editor resets it, so a draft in there has to
            // be settled first.
            if self.entry_draft_blocks_close(cx) {
                return;
            }
            // Reset the form before showing it - otherwise reopening the modal
            // after a previous Save/Cancel would carry the prior values.
            self.clear_entry_form(window, cx);
            self.mark_entry_form_pristine(cx);
            self.state
                .update(cx, |state, cx| state.open_overlay(Overlay::AddEntry, cx));
            // Otherwise the caret stays where it was, and after Cmd+F that is
            // the search box behind the dimmed modal: the user types into an
            // apparently empty form and re-filters the list underneath.
            self.new_entry_title_input
                .update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn on_action_create_vault(
        &mut self,
        _: &CreateVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.push_notification("Create-vault flow is coming soon.", cx);
    }

    fn on_action_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Rotates System, Light, Dark and remembers the choice. It used to
        // flip the live theme and forget it on quit.
        let next = self.settings.theme.next();
        crate::ui::theme::apply_choice(next, Some(window), cx);
        let mut settings = self.settings.clone();
        settings.theme = next;
        self.update_settings(settings, cx);
        window.push_notification(format!("Theme: {}", next.label()), cx);
    }

    fn on_action_save_vault(
        &mut self,
        _: &SaveVault,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.update(cx, |state, cx| state.save_async(cx));
    }

    fn on_action_edit_entry(&mut self, _: &EditEntry, window: &mut Window, cx: &mut Context<Self>) {
        // Opening a different entry overwrites whatever is in the editor.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.begin_edit_selected_entry(window, cx);
    }

    fn on_action_delete_entry(
        &mut self,
        _: &DeleteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.delete_selected_entry(window, cx);
    }

    fn on_action_duplicate_entry(
        &mut self,
        _: &DuplicateEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // ⌘D reaches here from anywhere in the window; with a modal open the
        // entry underneath is not what the user is looking at.
        if self.state.read(cx).overlay().is_active() {
            return;
        }
        self.duplicate_selected_entry(window, cx);
    }

    fn on_action_move_entry_to_group(
        &mut self,
        _: &MoveEntryToGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        if self.selected_entry_in_trash(cx) {
            window.push_notification("Restore the entry before moving it.", cx);
            return;
        }
        self.begin_edit_selected_entry(window, cx);
        if matches!(self.state.read(cx).overlay(), Overlay::EditEntry { .. }) {
            self.open_new_entry_picker(window, cx);
        }
    }

    fn on_action_new_group(&mut self, _: &NewGroup, window: &mut Window, cx: &mut Context<Self>) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        let root_id = self
            .state
            .read(cx)
            .vault_browser()
            .map(|b| b.snapshot.root.id.clone());
        let Some(root_id) = root_id else {
            return;
        };
        self.begin_add_group(root_id, window, cx);
    }

    fn on_action_new_subgroup(
        &mut self,
        action: &NewSubgroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.begin_add_group(action.parent_group_id.clone(), window, cx);
    }

    fn on_action_rename_group_op(
        &mut self,
        action: &RenameGroupOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Every overlay replaces the entry editor, so a draft in it has to
        // be settled first.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        let current_name = self
            .state
            .read(cx)
            .vault_browser()
            .and_then(|b| {
                b.snapshot
                    .find_group(&action.group_id)
                    .map(|g| g.name.clone())
            })
            .unwrap_or_default();
        self.new_group_name_input
            .update(cx, |s, cx| s.set_value(&current_name, window, cx));
        let group_id = action.group_id.clone();
        self.state.clone().update(cx, |state, cx| {
            state.open_overlay(Overlay::RenameGroup { group_id }, cx)
        });
        self.new_group_name_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    fn on_action_delete_group(
        &mut self,
        action: &DeleteGroup,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_group_delete = Some(action.group_id.clone());
        cx.notify();
    }

    /// Second half of the armed group delete. The id comes from the banner so
    /// a stale arm can never delete a group the user is no longer looking at.
    pub(crate) fn confirm_group_delete(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_group_delete = None;
        self.run_mutation("Group moved to Trash.", window, cx, |state, cx| {
            state.delete_group(group_id, cx)
        });
    }

    pub(crate) fn cancel_group_delete(&mut self, cx: &mut Context<Self>) {
        if self.pending_group_delete.take().is_some() {
            cx.notify();
        }
    }

    fn begin_add_group(
        &mut self,
        parent_group_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_group_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.state.clone().update(cx, |state, cx| {
            state.open_overlay(Overlay::AddGroup { parent_group_id }, cx)
        });
        self.new_group_name_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    /// Snapshot the group-form input and dispatch to the right
    /// `AppState` mutation based on the active overlay variant. Toasts
    /// on success/failure and closes the overlay on success.
    pub fn submit_group_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_group_name_input.read(cx).value().to_string();
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            window.push_notification("Group name is required.", cx);
            return;
        }
        let overlay = self.state.read(cx).overlay().clone();
        let state = self.state.clone();
        match overlay {
            Overlay::AddGroup { parent_group_id } => {
                let result = state.update(cx, |state, cx| {
                    state.create_group(&parent_group_id, &trimmed, cx)
                });
                match result {
                    Ok(_) => {
                        self.state
                            .clone()
                            .update(cx, |state, cx| state.close_overlay(cx));
                        window.push_notification("Group created.", cx);
                    }
                    Err(e) => {
                        window.push_notification(format!("Could not create group: {e}"), cx);
                    }
                }
            }
            Overlay::RenameGroup { group_id } => {
                let result =
                    state.update(cx, |state, cx| state.rename_group(&group_id, &trimmed, cx));
                match result {
                    Ok(()) => {
                        self.state
                            .clone()
                            .update(cx, |state, cx| state.close_overlay(cx));
                        window.push_notification("Group renamed.", cx);
                    }
                    Err(e) => {
                        window.push_notification(format!("Could not rename group: {e}"), cx);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_new_group_name_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. }) {
            self.submit_group_form(window, cx);
        }
    }

    /// Move the currently-selected entry to the Recycle Bin. No confirmation
    /// (it's recoverable from Trash). Toasts on success/failure.
    /// An error the user has to read. Every `push_notification` in the app
    /// used the default builder, which auto-hides after a few seconds, so
    /// "Could not save entry" could disappear before the user looked up.
    /// Successes still auto-hide; a failure waits to be dismissed.
    pub(crate) fn notify_error(
        window: &mut Window,
        message: impl Into<SharedString>,
        cx: &mut gpui::App,
    ) {
        window.push_notification(
            gpui_component::notification::Notification::error(message).autohide(false),
            cx,
        );
    }

    /// Run a vault mutation and tell the user what happened, win or lose.
    /// Every mutation goes through here: the drag-and-drop and star paths
    /// used to discard their `Result`, so a failed drop looked exactly like
    /// a successful one.
    pub(crate) fn run_mutation<F>(
        &mut self,
        success: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        mutate: F,
    ) where
        F: FnOnce(&mut AppState, &mut Context<AppState>) -> Result<(), MutationError>,
    {
        match self.state.clone().update(cx, mutate) {
            Ok(()) => window.push_notification(success.into(), cx),
            Err(error) => Self::notify_error(window, errors::mutation_message(&error), cx),
        }
    }

    pub fn delete_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry_id(cx) else {
            window.push_notification("Select an entry to delete first.", cx);
            return;
        };
        self.run_mutation("Moved to Trash.", window, cx, |state, cx| {
            state.delete_entry(&id, cx)
        });
    }

    pub fn duplicate_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry_id(cx) else {
            window.push_notification("Select an entry to duplicate first.", cx);
            return;
        };
        if self.selected_entry_in_trash(cx) {
            window.push_notification("Restore the entry before duplicating it.", cx);
            return;
        }
        self.run_mutation("Entry duplicated.", window, cx, |state, cx| {
            state.duplicate_entry(&id, cx).map(|_| ())
        });
    }

    pub fn restore_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_entry_id(cx) else {
            return;
        };
        self.run_mutation("Entry restored.", window, cx, |state, cx| {
            state.restore_entry(&id, cx)
        });
    }

    /// Flip the favourite marker. The star icon is its own success feedback,
    /// so this reports only failures.
    pub(crate) fn toggle_starred(
        &mut self,
        entry_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self
            .state
            .clone()
            .update(cx, |state, cx| state.toggle_starred(entry_id, cx))
        {
            Self::notify_error(window, errors::mutation_message(&error), cx);
        }
    }

    /// Lift a deleted group back out of the Trash. Dispatched from the
    /// "Deleted groups" rows, which are the only place a trashed group shows.
    pub(crate) fn restore_group(
        &mut self,
        group_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_mutation("Group restored.", window, cx, |state, cx| {
            state.restore_group(group_id, cx)
        });
    }

    /// Permanently delete an entry (id passed in so the call site can match
    /// against the pending-confirm state precisely). Clears the pending flag
    /// on completion regardless of outcome.
    pub fn confirm_perma_delete(
        &mut self,
        entry_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_perma_delete = None;
        self.run_mutation("Entry permanently deleted.", window, cx, |state, cx| {
            state.delete_entry_permanent(&entry_id, cx)
        });
        cx.notify();
    }

    /// Whether the entry the commands act on is in the Trash. Duplicating
    /// and moving refuse it; it has to be restored first.
    fn selected_entry_in_trash(&self, cx: &gpui::App) -> bool {
        self.state
            .read(cx)
            .vault_browser()
            .and_then(|browser| browser.selected_entry)
            .is_some_and(|entry| entry.in_recycle_bin)
    }

    fn selected_entry_id(&self, cx: &gpui::App) -> Option<String> {
        self.state
            .read(cx)
            .vault_browser()
            .and_then(|b| b.selected_entry_id)
    }

    /// Resolve the currently-selected entry, prefill the form with its values
    /// (incl. the live decrypted password from `VaultDocument`), and switch
    /// the overlay into Edit mode. Called from both the `cmd-e` action and
    /// the Edit button on the detail panel.
    pub fn begin_edit_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Pull the snapshot view of the selected entry + its actual password
        // out of state in one borrow, then drop the borrow before mutating
        // the inputs / overlay.
        let prefill = {
            let state = self.state.read(cx);
            let browser = state.vault_browser();
            let entry = browser.as_ref().and_then(|b| b.selected_entry.clone());
            let (password, otp) = match (&entry, state.vault_status()) {
                (Some(e), crate::app::VaultStatus::Open { document, .. }) => (
                    document.password_for_entry(&e.id),
                    document.otp_url_for_entry(&e.id),
                ),
                _ => (None, None),
            };
            entry.map(|e| EditPrefill {
                id: e.id.clone(),
                title: e.title.clone(),
                username: e.username.clone(),
                url: e.url.clone(),
                notes: e.notes.clone(),
                password: password.unwrap_or_default(),
                otp: otp.unwrap_or_default(),
                custom_fields: e.custom_fields.clone(),
            })
        };

        let Some(p) = prefill else {
            window.push_notification("Select an entry to edit first.", cx);
            return;
        };

        // Wipe any Add/Edit state from the previous overlay before installing
        // this entry's values. This also restores the secret inputs to masked.
        self.clear_entry_form(window, cx);
        self.new_entry_title_input
            .update(cx, |s, cx| s.set_value(&p.title, window, cx));
        self.new_entry_username_input
            .update(cx, |s, cx| s.set_value(&p.username, window, cx));
        self.new_entry_password_input.update(cx, |s, cx| {
            s.set_masked(true, window, cx);
            s.set_value(p.password.as_str(), window, cx);
        });
        self.new_entry_url_input
            .update(cx, |s, cx| s.set_value(&p.url, window, cx));
        self.new_entry_notes_input
            .update(cx, |s, cx| s.set_value(&p.notes, window, cx));
        self.new_entry_otp_input.update(cx, |s, cx| {
            s.set_masked(true, window, cx);
            s.set_value(p.otp.as_str(), window, cx);
        });

        // Rebuild the custom-fields editor rows from the entry. Each
        // row gets a fresh Entity<InputState> with the current value
        // pre-filled - necessary because `add_custom_field_row` only
        // creates blank rows.
        self.new_entry_custom_fields.clear();
        for cf in p.custom_fields {
            let key_input = cx.new(|cx| InputState::new(window, cx).placeholder("Key"));
            let value_input = cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(cf.protected)
                    .placeholder("Value")
            });
            key_input.update(cx, |s, cx| s.set_value(&cf.key, window, cx));
            value_input.update(cx, |s, cx| s.set_value(&cf.value, window, cx));
            let row = self.custom_field_row(key_input, value_input, cf.protected, window, cx);
            self.new_entry_custom_fields.push(row);
        }

        // After the prefill, not before: the values just written are the
        // starting point, not the user's edits.
        self.mark_entry_form_pristine(cx);
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::EditEntry { entry_id: p.id }, cx);
        });
        self.new_entry_title_input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    fn on_password_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::PressEnter { .. }) {
            self.submit_password(window, cx);
        }
    }

    fn on_keyfile_input_event(
        &mut self,
        keyfile_input: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            let raw = keyfile_input.read(cx).value().to_string();
            let trimmed = raw.trim();
            let keyfile = if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            };
            self.state
                .update(cx, |state, cx| state.set_unlock_keyfile(keyfile, cx));
        }
    }

    /// Typing re-filters the group picker; Enter files the entry into the
    /// best match, so "type part of the name, press Enter" is the whole
    /// gesture.
    fn on_group_filter_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                let query = input.read(cx).value().to_string();
                // Without a query the first row is the vault root, and the
                // picker marks no Enter target. "Move to Group…" opens with an
                // empty field, so an early Enter would file the entry into the
                // root unseen.
                if query.trim().is_empty() {
                    return;
                }
                let first = {
                    let state = self.state.read(cx);
                    state.vault_browser().and_then(|browser| {
                        match_groups(
                            &browser.snapshot.root,
                            browser.snapshot.recycle_bin_id.as_deref(),
                            &query,
                        )
                        .into_iter()
                        .next()
                        .map(|row| row.group.id.clone())
                    })
                };
                if let Some(group_id) = first {
                    self.set_new_entry_target_group(group_id, window, cx);
                }
            }
            _ => {}
        }
    }

    fn on_picker_query_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            // Filter is purely client-side over the already-fetched list, so
            // no debounce - every keystroke updates instantly without an
            // API call.
            let q = input.read(cx).value().to_string();
            self.state
                .update(cx, |state, cx| state.set_picker_query(q, cx));
        }
    }

    fn on_auto_type_sequence_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        // Mirror the typed value back into the persisted settings. The
        // sync_auto_type_listener call inside `update_settings`
        // re-parses + re-registers the hotkey, which also refreshes the
        // `auto_type_sequence_error` cache for the inline error label.
        let new_value = self.auto_type_sequence_input.read(cx).value().to_string();
        if new_value == self.settings.auto_type_sequence {
            return;
        }
        let new_settings = AppSettings {
            auto_type_sequence: new_value,
            ..self.settings.clone()
        };
        self.update_settings(new_settings, cx);
    }

    /// Programmatic setter for the Auto-Type sequence - used by the
    /// preset chips in Settings. Updates both the input widget and the
    /// persisted settings so the chip click feels instantaneous.
    pub fn set_auto_type_sequence(
        &mut self,
        template: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.auto_type_sequence_input.read(cx).value().as_ref() == template {
            return;
        }
        self.auto_type_sequence_input.update(cx, |state, cx| {
            state.set_value(template, window, cx);
        });
        let new_settings = AppSettings {
            auto_type_sequence: template.to_string(),
            ..self.settings.clone()
        };
        self.update_settings(new_settings, cx);
    }

    /// Snapshot the current filter, intersect it with the recents list, and
    /// open the top match. Used by Enter on the filter input *and* the
    /// "Switch" button on each row (the row click takes a path directly so
    /// it bypasses this).
    pub(crate) fn activate_vault_switcher_top(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = self.vault_switcher_input.read(cx).value().to_string();
        let needle = query.trim().to_lowercase();
        let state = self.state.read(cx);
        let recents = state.recents().to_vec();
        let unlocked = state.unlocked_paths();
        let active = state.current_vault_path();

        // Prefer a parked-but-already-unlocked vault if the filter
        // matches one - Enter then performs an instant switch instead
        // of a cold password prompt.
        let unlocked_top = unlocked
            .iter()
            .filter(|p| active.as_deref() != Some(p.as_path()))
            .find(|p| matches_path_needle(p, &needle))
            .cloned();
        let recent_top = recents
            .iter()
            .filter(|entry| !unlocked.iter().any(|p| p == &entry.path))
            .find(|entry| matches_path_needle(&entry.path, &needle))
            .map(|entry| entry.path.clone());

        if let Some(path) = unlocked_top.or(recent_top) {
            self.state.update(cx, |state, cx| state.close_overlay(cx));
            self.open_recent(path, window, cx);
            return;
        }

        // No switchable target. If the only thing the filter found was
        // the currently-active vault (e.g. the user typed its name),
        // pressing Enter is a no-op - just close the switcher. The file
        // dialog only opens when nothing in the visible list matched at
        // all.
        let active_matches = active
            .as_deref()
            .is_some_and(|p| matches_path_needle(p, &needle));
        self.state.update(cx, |state, cx| state.close_overlay(cx));
        if !active_matches {
            self.prompt_for_vault_path(window, cx);
        }
    }

    fn on_search_input_event(
        &mut self,
        search_input: &Entity<InputState>,
        event: &InputEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let query = search_input.read(cx).value().to_string();
        // Empty query - apply immediately so closing search feels instant.
        if query.is_empty() {
            self.search_debounce = None;
            self.state
                .update(cx, |state, cx| state.set_search_query(String::new(), cx));
            self.entry_list_scroll
                .scroll_to_item(0, ScrollStrategy::Top);
            return;
        }
        // 150ms is short enough to feel live as you type, long enough to skip the
        // intermediate filter rebuilds while you're still typing a word.
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell
                    .state
                    .update(cx, |state, cx| state.set_search_query(query, cx));
                shell
                    .entry_list_scroll
                    .scroll_to_item(0, ScrollStrategy::Top);
            });
        });
        self.search_debounce = Some(task);
    }

    pub fn prompt_for_vault_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select a KeePass database".into()),
        });

        let shell = cx.entity();
        cx.spawn_in(window, async move |_, window| {
            let path = paths.await.ok()?.ok()??.first()?.clone();

            window
                .update(|window, cx| {
                    shell.update(cx, |shell, cx| {
                        shell.select_vault_path(path, window, cx);
                    })
                })
                .ok()
        })
        .detach();
    }

    /// Open a vault from the Welcome screen's Recents list. Same effect
    /// as picking it through the file dialog - clears the unlock inputs
    /// and lands the user on the password prompt for `path`. The path
    /// has already been validated as a .kdbx by virtue of having been
    /// successfully opened before, so we go straight through
    /// `select_vault_path`.
    ///
    /// Fast path: if `path` is already unlocked (active or parked from a
    /// previous switch in this session), swap the active vault without
    /// re-prompting for the master password.
    pub fn open_recent(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let switched = self
            .state
            .update(cx, |state, cx| state.switch_to_unlocked(&path, cx));
        if switched {
            // Same-vault no-op or successful instant switch: clear any
            // residual unlock inputs so a later cold-open starts clean.
            self.clear_unlock_form(window, cx);
            return;
        }
        self.select_vault_path(path, window, cx);
    }

    fn select_vault_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !is_kdbx_path(&path) {
            self.state.update(cx, |state, cx| {
                state.fail_vault_selection(
                    Some(path),
                    "Selected file is not a .kdbx database.",
                    cx,
                );
            });
            return;
        }

        self.password_input.update(cx, |input, cx| {
            input.set_masked(true, window, cx);
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        let suggested = KeePassRepository::suggested_keyfile(&path);
        self.keyfile_input.update(cx, |input, cx| {
            let display = suggested
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            input.set_value(&display, window, cx);
        });
        self.clear_search(window, cx);

        self.state
            .update(cx, |state, cx| state.request_password(path, cx));
    }

    pub fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.state.read(cx).pending_unlock_path() else {
            return;
        };
        let keyfile = self.state.read(cx).pending_unlock_keyfile();

        // `Zeroizing` wipes this copy on drop. `VaultDocument` keeps only
        // the derived key, so once the unlock consumes this buffer the
        // password is gone unless Touch ID enrolment stored it.
        let password = Zeroizing::new(self.password_input.read(cx).value().to_string());
        if password.is_empty() && keyfile.is_none() {
            self.state.update(cx, |state, cx| {
                state.set_unlock_error("Enter the master password or pick a key file.", cx)
            });
            self.password_input
                .update(cx, |input, cx| input.focus(window, cx));
            return;
        }

        // Snapshot the "Enable Touch ID" checkbox state *before* we
        // clear the password input - by the time the open task
        // completes the input has been wiped, and the password we
        // need to enrol with is gone. Move it into the spawn closure
        // alongside the path.
        let enroll_after_unlock = self.state.read(cx).pending_biometric_enrollment();

        self.confirm_pending_kdf_cost(cx);
        self.clear_unlock_form(window, cx);
        let attempt = self.state.update(cx, |state, cx| {
            state.begin_open(path.clone(), cx);
            state.open_attempt()
        });

        let state = self.state.downgrade();
        let path_for_task = path.clone();
        let keyfile_for_task = keyfile.clone();
        let password_for_task = password.clone();
        let keyfile_for_enroll = keyfile.clone();
        let open_task = cx.background_spawn(async move {
            let result = KeePassRepository::open(
                &path_for_task,
                &password_for_task,
                keyfile_for_task.as_deref(),
            );

            (path_for_task, result)
        });

        cx.spawn(async move |this, cx| {
            let (path, result) = open_task.await;
            // Mapped here, not rendered raw: the unlock screen used to show
            // the upstream crate's own wording, so a mistyped password read
            // like a corrupt file.
            let kdf_cost = result
                .as_ref()
                .err()
                .and_then(crate::keepass::limits::confirmation_required);
            let result = result.map_err(|error| errors::open_message(&error));
            // Gate enrolment on whether the vault *actually* opened for
            // this path - not merely on a successful KDF. The user may
            // have cancelled or switched vaults between the KDF
            // finishing and this update landing, in which case
            // `finish_open_attempt` no-ops and we must not write this
            // vault's master password to the keychain. The attempt number
            // covers A -> B -> A, which the path alone cannot tell apart.
            let did_open = state
                .update(cx, |state, cx| {
                    if !state.open_attempt_is_current(&path, attempt) {
                        return false;
                    }
                    if let Some(cost) = kdf_cost {
                        state.note_kdf_check(path.clone(), Some(cost), cx);
                    }
                    state.finish_open_attempt(path.clone(), result, cx)
                })
                .unwrap_or(false);
            if did_open && enroll_after_unlock {
                // Vault is `Open` now, so `set_unlock_error` would be a
                // silent no-op; surface enrolment failure as an in-app
                // notification instead.
                let enroll_result = state.update(cx, |state, cx| {
                    state.complete_biometric_enrollment(path, keyfile_for_enroll, &password, cx)
                });
                if let Ok(Err(err)) = enroll_result {
                    let _ = this.update_in(cx, |_shell, window, cx| {
                        window.push_notification(
                            format!(
                                "Touch ID enrolment failed: {err}. Vault is open; \
                                 try enabling Touch ID again on the next unlock."
                            ),
                            cx,
                        );
                    });
                }
            }
            // `password` (Zeroizing) is wiped here as the closure drops.
        })
        .detach();
    }

    /// Off-thread Touch ID unlock. Mirrors `submit_password` but:
    /// (1) gets the password from the OS Keychain rather than the
    /// text input, and (2) maps a `BiometricError` back to a state
    /// transition the Unlock screen can render
    /// (`BiometricAttempt::Error`).
    ///
    /// Note on the cleartext password: it is held in a `Zeroizing` buffer
    /// inside the background task and fed straight into
    /// `KeePassRepository::open`. It does not round-trip through `AppState`
    /// as a bare value, and the opened `VaultDocument` keeps only the derived
    /// key, so nothing retains the password for the life of the session.
    pub fn submit_biometric_unlock(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // A click (or the shortcut) is the user's answer to a cost notice,
        // like "Allow and unlock" is.
        self.confirm_pending_kdf_cost(cx);
        self.start_biometric_unlock(false, cx);
    }

    /// The Touch ID prompt the unlock screen raises on its own. Never an
    /// answer to a cost notice: if one is up, or the header check has not
    /// come back yet, it stays quiet and leaves the decision to the user.
    fn start_automatic_biometric_unlock(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if !state.kdf_check_settled_for_pending() || state.kdf_confirmation_for_pending().is_some()
        {
            return;
        }
        self.start_biometric_unlock(true, cx);
    }

    /// `automatic`: raised by the unlock screen itself rather than by a
    /// click. Only such an attempt is re-run when macOS withdraws it; a
    /// withdrawn click is left for the user to click again.
    fn start_biometric_unlock(&mut self, automatic: bool, cx: &mut Context<Self>) {
        let Some(launch) = self
            .state
            .update(cx, |state, cx| state.begin_biometric_unlock(cx))
        else {
            return;
        };

        // begin_open clears VaultStatus to Opening{} only on the
        // *successful* path; for a Touch ID retrieve we don't want
        // to flip away from AwaitingPassword until the OS prompt
        // actually resolves. So we postpone begin_open until after
        // the retrieve returns.
        let state = self.state.downgrade();
        let id = launch.id.clone();
        let path = launch.path.clone();
        let keyfile = launch.keyfile.clone();
        let store = launch.store;
        let generation = launch.generation;
        let prompt = format!("Unlock {}", file_name_for_prompt(&path));
        // Read the per-app preference once, here on the foreground.
        // The background task gets a plain bool - no AppSettings
        // reference travels into the spawn closure.
        let options = crate::biometric::RetrieveOptions {
            allow_device_passcode: self.settings.biometric_allow_passcode_fallback,
        };

        let retrieve_task = cx.background_spawn(async move {
            let outcome = store.retrieve(&id, &prompt, options);
            match outcome {
                Ok(password) => {
                    let result = KeePassRepository::open(&path, &password, keyfile.as_deref());
                    // `password` (Zeroizing) drops here, wiping the
                    // transient buffer.
                    BiometricUnlockOutcome::Open {
                        path,
                        result,
                        generation,
                    }
                }
                Err(err) => BiometricUnlockOutcome::Failed {
                    path,
                    err,
                    generation,
                },
            }
        });

        cx.spawn(async move |this, cx| {
            let outcome = retrieve_task.await;
            // Decided before the state update below, which clears the
            // attempt and with it the generation this compares against.
            let interrupted = automatic
                && match &outcome {
                    BiometricUnlockOutcome::Failed {
                        err: crate::biometric::BiometricError::Interrupted,
                        generation,
                        ..
                    } => state
                        .read_with(cx, |state, _| {
                            state.biometric_unlock_is_current(*generation)
                        })
                        .unwrap_or(false),
                    _ => false,
                };
            let _ = state.update(cx, |state, cx| match outcome {
                BiometricUnlockOutcome::Open {
                    path,
                    result,
                    generation,
                } => {
                    // A Touch ID prompt the user satisfied *after*
                    // cancelling / re-arming (even for the same vault
                    // path) carries a stale generation; ignore it so
                    // it can't drive the current screen.
                    if !state.biometric_unlock_is_current(generation) {
                        state.clear_biometric_attempt_public();
                        return;
                    }
                    let result = result.map_err(|error| {
                        Self::note_kdf_confirmation(state, &path, &error, cx);
                        errors::open_message(&error)
                    });
                    state.begin_open(path.clone(), cx);
                    let _ = state.finish_open_attempt(path, result, cx);
                }
                BiometricUnlockOutcome::Failed {
                    path,
                    err,
                    generation,
                } => {
                    state.fail_biometric_unlock(path, generation, err, cx);
                }
            });
            if interrupted {
                let _ = this.update_in(cx, |shell, window, cx| {
                    shell.note_automatic_biometric_interruption(window, cx);
                });
            }
        })
        .detach();
    }

    /// macOS withdrew the automatic prompt. With the window in the
    /// background, the next activation re-runs it. With the window already
    /// back in front, that activation has come and gone before this report,
    /// so re-run it now, once.
    fn note_automatic_biometric_interruption(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !window.is_window_active() {
            self.automatic_biometric_interrupted = true;
            return;
        }
        if std::mem::replace(&mut self.automatic_biometric_rearmed, true) {
            return;
        }
        self.automatic_biometric_attempted_for = None;
        self.schedule_automatic_biometric_unlock(window, cx);
    }

    fn schedule_automatic_biometric_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (path, overlay_active, awaiting_password) = {
            let state = self.state.read(cx);
            // Hold the automatic Touch ID prompt until the header check is
            // in, and skip it while a cost is waiting for confirmation: the
            // user has to read that first, and a fingerprint prompt on top
            // of it would both hide it and decide it for them.
            let kdf_ready = state.kdf_check_settled_for_pending()
                && state.kdf_confirmation_for_pending().is_none();
            (
                state
                    .automatic_biometric_unlock_path(
                        self.settings.biometric_allow_passcode_fallback,
                    )
                    .filter(|_| kdf_ready),
                state.overlay().is_active(),
                state.pending_unlock_path().is_some(),
            )
        };

        match path {
            // Only with the window in front. From the background macOS
            // either refuses the prompt or shows it over whatever the user
            // is doing; both used to spend the one automatic attempt, so
            // after an auto-lock Touch ID never came up on its own.
            Some(path)
                if !overlay_active
                    && window.is_window_active()
                    && self.automatic_biometric_attempted_for.as_ref() != Some(&path) =>
            {
                self.automatic_biometric_attempted_for = Some(path);
                // Never mutate AppState while rendering. Defer the launch to
                // the next foreground turn, where begin_biometric_unlock
                // revalidates every eligibility condition before prompting.
                // Not the SubmitBiometricUnlock action: that one is the
                // user's click and counts as allowing a cost notice.
                let shell = cx.entity();
                window.defer(cx, move |_window, cx| {
                    shell.update(cx, |shell, cx| shell.start_automatic_biometric_unlock(cx));
                });
            }
            None if !awaiting_password => {
                self.automatic_biometric_attempted_for = None;
                self.automatic_biometric_interrupted = false;
                self.automatic_biometric_rearmed = false;
            }
            _ => {}
        }
    }

    /// Read the pending vault's header off the foreground thread and record
    /// whether its Argon2 cost needs the user's confirmation, once per visit
    /// to the unlock screen. The file may be an iCloud placeholder that
    /// downloads on first read, so this never runs on the UI thread.
    fn sync_kdf_check(&mut self, cx: &mut Context<Self>) {
        let pending = self.state.read(cx).pending_unlock_path();
        let Some(path) = pending else {
            self.kdf_check_started_for = None;
            return;
        };
        if self.kdf_check_started_for.as_ref() == Some(&path) {
            return;
        }
        self.kdf_check_started_for = Some(path.clone());
        let generation = self.state.update(cx, |state, cx| state.begin_kdf_check(cx));
        let state = self.state.downgrade();
        let check_path = path.clone();
        let check =
            cx.background_spawn(
                async move { KeePassRepository::pending_kdf_confirmation(&check_path) },
            );
        cx.spawn(async move |_, cx| {
            let cost = check.await;
            let _ = state.update(cx, |state, cx| {
                state.finish_kdf_check(generation, path, cost, cx)
            });
        })
        .detach();
    }

    /// Starting an unlock while the screen shows a cost notice is the
    /// confirmation: the notice says so, and the primary button reads
    /// "Allow and unlock". Remembered as the exact values, so the next
    /// unlock of this vault asks nothing.
    fn confirm_pending_kdf_cost(&mut self, cx: &mut Context<Self>) {
        let (path, cost) = {
            let state = self.state.read(cx);
            match (
                state.pending_unlock_path(),
                state.kdf_confirmation_for_pending(),
            ) {
                (Some(path), Some(cost)) => (path, cost),
                _ => return,
            }
        };
        self.remember_kdf_cost(cost, cx);
        // Answered: a wrong password after this must not bring the notice
        // (and the blocked automatic Touch ID) back for a cost already allowed.
        self.state
            .update(cx, |state, cx| state.note_kdf_check(path, None, cx));
    }

    /// Allow `cost` for the rest of this process at once, and in
    /// settings.json for later launches and the CLI.
    fn remember_kdf_cost(&mut self, cost: KdfCost, cx: &mut Context<Self>) {
        crate::keepass::limits::confirm_kdf_cost(cost);
        if !self.settings.confirmed_kdf_costs.contains(&cost) {
            let mut settings = self.settings.clone();
            settings.confirmed_kdf_costs.push(cost);
            self.update_settings(settings, cx);
        }
    }

    /// "Allow and sync" on the Settings → Sync notice: remember the remote's
    /// cost and run the sync again, interactively, so a real conflict behind
    /// it can open the Conflict screen.
    pub(crate) fn confirm_remote_kdf_cost(&mut self, cx: &mut Context<Self>) {
        let Some((target, cost)) = self
            .state
            .update(cx, |state, cx| state.take_remote_kdf_confirmation(cx))
        else {
            return;
        };
        self.remember_kdf_cost(cost, cx);
        self.state
            .update(cx, |state, cx| state.sync_now_for_path(&target, cx));
    }

    /// "Not now": drop the notice. The sync stays failed, and the next
    /// attempt asks again.
    pub(crate) fn dismiss_remote_kdf_cost(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.take_remote_kdf_confirmation(cx);
        });
    }

    /// A failed open that turns out to be a cost question (the file changed
    /// after the pre-check, or the pre-check had not landed yet) puts the
    /// notice on the unlock screen instead of an error the user cannot act on.
    fn note_kdf_confirmation(
        state: &mut AppState,
        path: &Path,
        error: &keepass::db::DatabaseOpenError,
        cx: &mut Context<AppState>,
    ) {
        if let Some(cost) = crate::keepass::limits::confirmation_required(error) {
            state.note_kdf_check(path.to_path_buf(), Some(cost), cx);
        }
    }

    pub fn cancel_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.read(cx).pending_unlock_path().is_none() {
            self.clear_search(window, cx);
            return;
        }

        self.clear_unlock_form(window, cx);
        // Esc on the unlock screen: if the user had a vault open before
        // and was just about to unlock another, snap back to the original
        // instead of hard-locking everything.
        let rehydrated = self
            .state
            .update(cx, |state, cx| state.rehydrate_most_recent_park(cx));
        if !rehydrated {
            self.lock_vault(window, cx);
        }
    }

    pub fn lock_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // AppState rotates the Auto-Type context before it revokes decrypted
        // ownership. Do this first so form and clipboard cleanup cannot leave
        // an old background typer authorized in parallel.
        self.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        self.clear_unlock_form(window, cx);
        self.clear_entry_form(window, cx);
        self.pending_perma_delete = None;
        self.pending_group_delete = None;
        self.disconnect_armed = false;
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        // If Settings was sitting on the Sync tab when the user locked,
        // bounce them back to General - the sidebar will mark Sync
        // disabled while locked, but the active-tab state should
        // already match what's allowed.
        if matches!(self.settings_tab, SettingsTab::Sync) {
            self.settings_tab = SettingsTab::General;
        }
        // Same secret-wipe as auto-lock: drop reveal, cancel pending
        // clipboard timer, flush clipboard if it still holds our copy.
        self.wipe_session_secrets(cx);
    }

    /// Lock because the idle timer or the screen lock said so, not the user.
    ///
    /// An unsaved draft cannot veto this one: refusing to lock would turn the
    /// security feature off for anyone who left the editor open. The draft is
    /// discarded either way, so the difference this makes is that the user is
    /// told, rather than finding an empty editor and guessing.
    pub fn lock_vault_automatically(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_unsaved_draft = self.entry_form_is_dirty(cx);
        self.lock_vault(window, cx);
        if had_unsaved_draft {
            Self::notify_error(
                window,
                "The vault locked while an entry was open. Its unsaved changes were discarded.",
                cx,
            );
        }
    }

    /// Moves the focus into the vault search. Since GPUI Kit 0.7 a text field
    /// passes Cmd+F on to the shell, so this also runs from inside a field; that
    /// is intended, Cmd+F always searches. While an overlay is open the search
    /// field is hidden or behind a modal, so the focus stays where it is.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        if state.vault_browser().is_some() && !state.overlay().is_active() {
            self.search_input
                .update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.state.update(cx, |state, cx| state.clear_search(cx));
    }

    pub fn copy_selected_value(
        &mut self,
        kind: CopyValueKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(value) = self.state.read(cx).copy_selected_value(kind) {
            // Password and username copies count as "actually used"
            // for the Recently-Used filter. URL copies don't - the
            // user might just be sharing a link, not authenticating.
            if matches!(kind, CopyValueKind::Password | CopyValueKind::Username) {
                self.state.update(cx, |state, _| state.mark_selected_used());
            }
            self.copy_with_auto_clear(value, copy_value_label(kind), window, cx);
        } else {
            window.push_notification(format!("No {} to copy.", copy_value_label(kind)), cx);
        }
    }

    /// Click handler for the "Additional fields" rows in the detail
    /// panel. Reads the cleartext value off the open vault, writes it
    /// to the clipboard, and schedules the standard auto-clear timer.
    /// `key` is matched against the entry's `custom_fields[].key`
    /// verbatim (case-sensitive).
    pub fn copy_custom_field(
        &mut self,
        entry_id: &str,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.state.read(cx).custom_field_value(entry_id, key);
        let Some(value) = value.filter(|v| !v.is_empty()) else {
            window.push_notification(format!("No value for {key}."), cx);
            return;
        };
        // Mark the entry as recently-used too - copying a custom
        // field counts as authenticating with the entry, same rule
        // as for password / username copies.
        self.state.update(cx, |state, _| state.mark_selected_used());
        self.copy_with_auto_clear(value, key, window, cx);
    }

    /// Launch the currently-selected entry in its native external app
    /// (SAP GUI today, more later). Pulls the entry snapshot + cleartext
    /// password out of state, hands them to the matching `Launcher`,
    /// parks the returned handle in `pending_launches`, and schedules a
    /// cleanup task that drops the head of the queue after the
    /// user-configured TTL - that drop unlinks the temp payload file.
    ///
    /// All failure paths surface a toast and leave no temp file on
    /// disk. The launcher itself is responsible for never leaving
    /// half-written payloads on a partial failure.
    pub fn launch_selected_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self
            .state
            .read(cx)
            .vault_browser()
            .and_then(|b| b.selected_entry)
        else {
            window.push_notification("Select an entry first.", cx);
            return;
        };
        let Some(launcher) = launch::primary_launcher_for(&entry) else {
            window.push_notification("No launcher available for this entry.", cx);
            return;
        };
        // Read the password - copy_selected_value returns the cleartext
        // *without* writing to the clipboard when called via &self. The
        // launcher needs it to compose the .sapc body; we don't want it
        // accidentally landing on the clipboard for this flow.
        let password = self
            .state
            .read(cx)
            .copy_selected_value(CopyValueKind::Password);

        let ctx = LaunchContext {
            entry: &entry,
            password: password.as_deref().map(String::as_str),
            custom_fields: &entry.custom_fields,
        };
        match launch::launch(launcher, ctx) {
            Ok(handle) => {
                window.push_notification(format!("Starting {}…", launcher.label()), cx);
                let launch_id = self.next_launch_id;
                self.next_launch_id = self.next_launch_id.wrapping_add(1);
                self.pending_launches.insert(launch_id, handle);
                self.schedule_launch_cleanup(launch_id, cx);
                // Treat a launch the same as a copy for the recently-
                // used filter - the user just authenticated with this
                // entry, even if no clipboard touch happened.
                self.state.update(cx, |state, _| state.mark_selected_used());
            }
            Err(LaunchError::NoPassword) => {
                window.push_notification("No password set on this entry.", cx);
            }
            Err(LaunchError::MissingField(key)) => {
                window.push_notification(format!("Missing field: {key}"), cx);
            }
            Err(LaunchError::UnsupportedTarget(target)) => {
                window.push_notification(format!("{target} launch is not supported here."), cx);
            }
            Err(LaunchError::UnsupportedCharacter { field }) => {
                // Naming the field is safe; showing the value is not.
                window.push_notification(
                    format!(
                        "The {field} value contains & = or a line break, which this connection \
                         file cannot carry. Change it in the entry and try again."
                    ),
                    cx,
                );
            }
            Err(LaunchError::Io(e)) => {
                // Show only the kind, never the file body. The path is
                // ours, but even leaking it is unnecessary for the user.
                window.push_notification(format!("Launch failed: {}", e.kind()), cx);
            }
        }
    }

    /// Park a one-shot timer that drops the oldest pending launch
    /// after the configured TTL. Drop = `TempLaunchFile::drop` runs =
    /// payload unlinked. Each launch gets its own timer so multiple
    /// rapid launches don't share a deadline.
    /// Unlink one launch payload after its time-to-live.
    ///
    /// Each timer carries the id of the payload it belongs to. The previous
    /// version assumed the timers would fire in the order they were created
    /// and always collected `pending_launches[0]`, which is wrong the moment
    /// the user lowers the cleanup TTL between two launches: the second,
    /// shorter timer fires first and unlinks the *first* launch's file while
    /// SAP GUI is still reading it. It also dropped a `Task` from inside that
    /// task's own closure.
    fn schedule_launch_cleanup(&mut self, launch_id: u64, cx: &mut Context<Self>) {
        let ttl =
            std::time::Duration::from_secs(self.settings.launch_cleanup_secs_clamped() as u64);
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(ttl).await;
            let _ = this.update(cx, |this, _| {
                // Dropping the handle unlinks the file.
                this.pending_launches.remove(&launch_id);
                // Not the task itself: it is the one running. Its slot is
                // reclaimed by the next launch that reuses the map.
                this.launch_cleanup_tasks.remove(&launch_id);
            });
        });
        self.launch_cleanup_tasks.insert(launch_id, task);
    }

    /// Single source of truth for "put this on the clipboard, tell the
    /// user, schedule a clear". Used by the saved-fields copy path
    /// (`copy_selected_value`) and the live-TOTP copy in the detail
    /// panel. Replaces any in-flight clear so the latest copy always
    /// wins - older timers would otherwise wipe the new value early.
    /// When `clipboard_clear_secs` is `None` (user picked "Never"), no
    /// timer is scheduled; the clipboard still gets wiped at lock time.
    pub fn copy_with_auto_clear(
        &mut self,
        value: Zeroizing<String>,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "macos")]
        let write = match write_secret_text(&value) {
            Ok(change_count) => PendingClipboardWrite::Native(change_count),
            Err(_) => {
                // Fail closed: a native write error must never downgrade to a
                // normal pasteboard item that clipboard history or Universal
                // Clipboard can retain. Clear any previous write we owned.
                self.clear_owned_clipboard(cx);
                self.clipboard_clear_task = None;
                self.clipboard_clear_deadline = None;
                self.clipboard_pill_tick = None;
                window.push_notification(format!("Could not copy {label}."), cx);
                return;
            }
        };
        #[cfg(not(target_os = "macos"))]
        let write = {
            cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
            self.next_portable_clipboard_write = self.next_portable_clipboard_write.wrapping_add(1);
            PendingClipboardWrite::Portable(self.next_portable_clipboard_write)
        };

        let toast = match self.settings.clipboard_clear_secs {
            Some(secs) => format!("{label} copied. Clipboard clears in {secs} s."),
            None => format!("{label} copied."),
        };
        window.push_notification(toast, cx);
        self.schedule_clipboard_clear(write, cx);
    }

    fn schedule_clipboard_clear(&mut self, write: PendingClipboardWrite, cx: &mut Context<Self>) {
        self.pending_clipboard_write = Some(write);
        // Drop any prior timer by replacing the slot. GPUI tasks cancel
        // on drop (same pattern as `totp_tick`).
        let Some(secs) = self.settings.clipboard_clear_secs else {
            // "Never": don't spawn a timer or pill. The opaque write token
            // remains so lock-time cleanup can still clear our clipboard.
            self.clipboard_clear_task = None;
            self.clipboard_clear_deadline = None;
            self.clipboard_pill_tick = None;
            return;
        };
        // Track the deadline so the countdown pill can render
        // `clears in N s…`. Re-rendering at 1 Hz comes from
        // `clipboard_pill_tick` below.
        self.clipboard_clear_deadline = Some(Instant::now() + Duration::from_secs(secs));
        self.clipboard_pill_tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_ticking = this
                    .update(cx, |shell, cx| {
                        if shell.clipboard_clear_deadline.is_none() {
                            // Wipe fired (or settings flipped to Never).
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_ticking {
                    break;
                }
            }
        }));
        self.clipboard_clear_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(secs))
                .await;
            let _ = this.update(cx, |shell, cx| {
                // A cancelled timer can race a replacement copy. Its token
                // must match before it may touch either clipboard or state.
                if shell.pending_clipboard_write != Some(write) {
                    return;
                }
                shell.clear_owned_clipboard(cx);
                shell.clipboard_clear_task = None;
                shell.clipboard_clear_deadline = None;
                shell.clipboard_pill_tick = None;
                cx.notify();
            });
        }));
    }

    /// True iff `entry_id`'s password is currently revealed in the
    /// detail panel. Driven by `revealed_entry_id` - see the state
    /// observer for the auto-mask-on-switch logic.
    pub fn is_password_revealed(&self, entry_id: &str) -> bool {
        self.revealed_entry_id.as_deref() == Some(entry_id)
    }

    /// Toggle the masked password into / out of view for `entry_id`.
    /// Idempotent - clicking twice ends up where you started.
    pub fn toggle_password_reveal(&mut self, entry_id: String, cx: &mut Context<Self>) {
        if self.revealed_entry_id.as_deref() == Some(&entry_id) {
            self.revealed_entry_id = None;
        } else {
            self.revealed_entry_id = Some(entry_id);
        }
        cx.notify();
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    /// Persist a new `AppSettings`. Background-saves to disk
    /// (fire-and-forget - failures are non-fatal, the in-memory
    /// settings still apply for this session) and re-runs
    /// `sync_auto_lock_task` so a freshly-disabled timer is cancelled
    /// or a freshly-enabled one starts immediately.
    pub fn update_settings(&mut self, new_settings: AppSettings, cx: &mut Context<Self>) {
        if self.settings == new_settings {
            return;
        }
        self.settings = new_settings.clone();
        crate::keepass::limits::set_confirmed_kdf_costs(&self.settings.confirmed_kdf_costs);
        // If the user just toggled auto-lock on/off, we need to start
        // or cancel the checker task immediately rather than waiting
        // for the next state notification.
        self.sync_auto_lock_task(cx);
        // Same for auto-sync: toggling the interval (including to/from
        // "Never") must start or cancel the timer now, not on the next
        // state notification.
        self.sync_auto_sync_task(cx);
        // Same rule for auto-type: toggling the feature on, changing
        // the combo, or editing the sequence template all need to
        // re-evaluate the hotkey registration and parse-error cache
        // synchronously so the Settings UI shows the right state on
        // the very next render.
        self.sync_auto_type_listener(cx);
        // A failed write used to be invisible, so a preference the UI said
        // was saved silently reverted on the next launch.
        let write = cx.background_spawn(async move { crate::app::settings::save(&new_settings) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = write.await {
                let _ = this.update(cx, |_shell, cx| {
                    if let Some(handle) = cx.active_window() {
                        let _ = handle.update(cx, |_root, window, cx| {
                            Self::notify_error(
                                window,
                                format!("Could not save your settings: {error}"),
                                cx,
                            );
                        });
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    pub fn click_open_vault(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_for_vault_path(window, cx);
    }

    pub fn click_lock_vault(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Same gate as Cmd+L: locking clears the editor, and the button and
        // the shortcut are the same action.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.lock_vault(window, cx);
    }

    fn render_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let vault_status = self.state.read(cx).vault_status();
        let overlay = self.state.read(cx).overlay();

        // Settings is a global overlay - accessible regardless of
        // whether a vault is open (matches the Mac ⌘, convention of
        // Preferences always being reachable).
        if matches!(overlay, Overlay::Settings) {
            return crate::ui::screens::settings::render(self, cx);
        }
        if matches!(overlay, Overlay::Connect) {
            return crate::ui::screens::connect::render(self, cx);
        }
        match vault_status {
            crate::app::VaultStatus::Empty => crate::ui::screens::welcome::render(self, cx),
            crate::app::VaultStatus::AwaitingPassword { .. } => {
                crate::ui::screens::unlock::render(self, cx)
            }
            crate::app::VaultStatus::Opening { .. } => crate::ui::screens::vault::render(self, cx),
            crate::app::VaultStatus::Open { .. } => match overlay {
                Overlay::Conflict => crate::ui::screens::conflict::render(self, cx),
                Overlay::AddEntry | Overlay::EditEntry { .. } => {
                    // The same modal renders both Add and Edit; the variant
                    // tells the inner save handler which AppState method to call.
                    crate::ui::screens::add_entry::render(self, cx)
                }
                Overlay::AddGroup { .. } | Overlay::RenameGroup { .. } => {
                    crate::ui::screens::add_group::render(self, cx)
                }
                _ => crate::ui::screens::vault::render(self, cx),
            },
            crate::app::VaultStatus::LockedPendingSave => {
                crate::ui::screens::vault::render(self, cx)
            }
            crate::app::VaultStatus::Error { .. } => crate::ui::screens::vault::render(self, cx),
        }
    }
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    fn render_modal_overlay(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let overlay = self.state.read(cx).overlay();
        if matches!(overlay, Overlay::VaultSwitcher) {
            return Some(self.vault_switcher.clone().into_any_element());
        }
        if matches!(overlay, Overlay::AddVault) {
            return Some(crate::ui::screens::add_vault::render(cx));
        }
        if matches!(overlay, Overlay::WhatsNew { .. }) {
            return Some(crate::ui::screens::whats_new::render(self, cx));
        }
        if matches!(overlay, Overlay::About) {
            return Some(crate::ui::screens::about::render(self, cx));
        }
        None
    }

    /// Tiny pill in the bottom-right corner that counts down the
    /// remaining seconds until the clipboard auto-clear fires. `None`
    /// when no clear is pending or the deadline has lapsed (the wipe
    /// task drops the deadline as part of its cleanup).
    fn render_clipboard_pill(&self) -> Option<impl gpui::IntoElement> {
        let deadline = self.clipboard_clear_deadline?;
        let remaining = deadline.checked_duration_since(Instant::now())?;
        let secs = remaining.as_secs();
        if secs == 0 {
            return None;
        }
        Some(
            div().absolute().bottom_4().right_4().child(
                gpui::div()
                    .h(px(28.))
                    .px(px(12.))
                    .rounded(px(14.))
                    .bg(crate::ui::palette::panel())
                    .border_1()
                    .border_color(crate::ui::palette::border_strong())
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(crate::ui::palette::text_muted())
                    .flex()
                    .items_center()
                    .child(format!("Clipboard clears in {secs} s")),
            ),
        )
    }
}

impl Render for AppShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let body = AppShell::render_body(self, cx);
        let clipboard_pill = self.render_clipboard_pill();
        let modal_overlay = self.render_modal_overlay(cx);

        let root = div()
            .key_context(APP_CONTEXT)
            .track_focus(&self.focus_handle)
            // Reset the idle clock on any user input. Setting an
            // `Instant` is cheap and we deliberately don't `cx.notify`
            // here - only the auto-lock checker reads the field, and
            // it does so on its own schedule.
            .on_mouse_move(cx.listener(|shell: &mut AppShell, _, _, _| {
                shell.last_activity = SystemTime::now();
            }))
            .on_key_down(cx.listener(|shell: &mut AppShell, _, _, _| {
                shell.last_activity = SystemTime::now();
            }))
            .on_action(cx.listener(Self::on_action_open_vault))
            .on_action(cx.listener(Self::on_action_open_vault_switcher))
            .on_action(cx.listener(Self::on_action_open_add_vault))
            .on_action(cx.listener(Self::on_action_submit_password))
            .on_action(cx.listener(Self::on_action_submit_biometric_unlock))
            .on_action(cx.listener(Self::on_action_toggle_biometric_enrollment))
            .on_action(cx.listener(Self::on_action_forget_biometric))
            .on_action(cx.listener(Self::on_action_cancel_unlock))
            .on_action(cx.listener(Self::on_action_lock_vault))
            .on_action(cx.listener(Self::on_action_focus_search))
            .on_action(cx.listener(Self::on_action_copy_username))
            .on_action(cx.listener(Self::on_action_copy_url))
            .on_action(cx.listener(Self::on_action_copy_password))
            .on_action(cx.listener(Self::on_action_open_connect))
            .on_action(cx.listener(Self::on_action_open_reconnect))
            .on_action(cx.listener(Self::on_action_add_sharepoint_vault))
            .on_action(cx.listener(Self::on_action_open_settings))
            .on_action(cx.listener(Self::on_action_open_sync_settings))
            .on_action(cx.listener(Self::on_action_install_update))
            .on_action(cx.listener(Self::on_action_open_whats_new))
            .on_action(cx.listener(Self::on_action_open_about))
            .on_action(cx.listener(Self::on_action_sync_now))
            .on_action(cx.listener(Self::on_action_download_favicons))
            .on_action(cx.listener(Self::on_action_new_entry))
            .on_action(cx.listener(Self::on_action_create_vault))
            .on_action(cx.listener(Self::on_action_toggle_theme))
            .on_action(cx.listener(Self::on_action_save_vault))
            .on_action(cx.listener(Self::on_action_edit_entry))
            .on_action(cx.listener(Self::on_action_delete_entry))
            .on_action(cx.listener(Self::on_action_duplicate_entry))
            .on_action(cx.listener(Self::on_action_move_entry_to_group))
            .on_action(cx.listener(Self::on_action_new_group))
            .on_action(cx.listener(Self::on_action_new_subgroup))
            .on_action(cx.listener(Self::on_action_rename_group_op))
            .on_action(cx.listener(Self::on_action_delete_group))
            .on_action(cx.listener(Self::on_action_perform_auto_type))
            .on_action(cx.listener(Self::on_action_perform_auto_type_for_selected))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(body)
            .children(modal_overlay)
            .children(clipboard_pill);

        #[cfg(target_os = "windows")]
        {
            // GPUI's Windows backend draws no native title bar, so the
            // window carries its own with the drag region and the
            // minimise, maximise and close controls Windows users expect.
            use gpui::{ParentElement as _, Styled as _, px};
            gpui::div()
                .size_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    gpui_component::TitleBar::new().child(
                        gpui::div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("FerrisPass"),
                    ),
                )
                .child(gpui::div().size_full().flex_1().min_h(px(0.)).child(root))
                .into_any_element()
        }
        #[cfg(not(target_os = "windows"))]
        {
            root.into_any_element()
        }
    }
}

/// Either-shaped result the biometric-unlock background task hands
/// back to the foreground update. `Open` carries the KDF outcome so
/// the success path runs the same `finish_open_attempt` codepath as a
/// password-typed unlock; `Failed` carries the OS-side
/// `BiometricError` so the Unlock screen can render the right error
/// message and (when applicable) clear an invalidated enrolment.
///
/// The `Open` variant is large (it owns a `VaultDocument`) while
/// `Failed` is small; we don't box it because the value is moved
/// exactly once per unlock and the surrounding unlock path already
/// passes `VaultDocument` by value.
#[allow(clippy::large_enum_variant)]
enum BiometricUnlockOutcome {
    Open {
        path: PathBuf,
        result: Result<crate::keepass::VaultDocument, keepass::db::DatabaseOpenError>,
        /// Generation of the launch that produced this outcome, so a
        /// stale resolution can be discarded.
        generation: u64,
    },
    Failed {
        path: PathBuf,
        err: crate::biometric::BiometricError,
        generation: u64,
    },
}

/// UI-friendly file name for the Touch ID prompt header. Strips the
/// `.kdbx` suffix so the prompt reads "Unlock my-vault" rather than
/// "Unlock my-vault.kdbx". Used only for human-facing strings - never
/// as a keychain account or any other security-relevant identifier.
fn file_name_for_prompt(path: &std::path::Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "vault".to_string())
}

fn matches_path_needle(path: &std::path::Path, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let parent = path
        .parent()
        .map(|p| p.display().to_string().to_lowercase())
        .unwrap_or_default();
    file_name.contains(needle) || parent.contains(needle)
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

/// The app in front, and its window with the title if there is one.
fn in_words(foreground: &autotype::ForegroundInfo) -> (&str, String) {
    let app = match foreground.app_name.trim() {
        "" => "the app in front",
        name => name,
    };
    // The title is another app's text: one line, and not a page of it.
    let mut title = foreground
        .window_title
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if let Some((end, _)) = title.char_indices().nth(AUTO_TYPE_TITLE_CHARS) {
        title.truncate(end);
        title.push('…');
    }
    if title.is_empty() {
        (app, app.to_string())
    } else {
        (app, format!("\"{title}\" in {app}"))
    }
}

/// How the in-app Auto-Type shortcut is spelled on this platform.
fn auto_type_shortcut() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘⇧T"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+Shift+T"
    }
}

fn several_matches_message(foreground: &autotype::ForegroundInfo) -> String {
    let (_, window) = in_words(foreground);
    format!(
        "More than one entry matches {window}. Select the right one in FerrisPass and press {shortcut}.",
        shortcut = auto_type_shortcut()
    )
}

/// Says what the hotkey saw and what to do about it.
///
/// Matching is strict on purpose, and the KeePass way to widen it is a window
/// association. FerrisPass has no editor for those, so the text names the app
/// that does. In a browser no association is used; `held_back` says that one
/// would have matched, and then the text gives that as the reason. Without a
/// title none can match, and the text does not send anyone to add one.
fn no_match_message(foreground: &autotype::ForegroundInfo, held_back: bool) -> String {
    let (app, window) = in_words(foreground);

    if foreground.browser {
        let what = if held_back {
            format!("A window association matches {window}, but is not used there.")
        } else {
            format!("No entry is picked for {window}.")
        };
        format!(
            "{what} {app} opens web pages, and a page chooses its own title. Check the address, \
             select the entry in FerrisPass and press {shortcut}.",
            shortcut = auto_type_shortcut()
        )
    } else if window == app {
        format!(
            "No matching entry for {app}: its window has no title FerrisPass can read. Select \
             the entry in FerrisPass and press {shortcut}.",
            shortcut = auto_type_shortcut()
        )
    } else {
        format!(
            "No matching entry for {window}. To match this window, add an Auto-Type window \
             association to the entry in KeePassXC."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn in_front(app_name: &str, window_title: &str) -> autotype::ForegroundInfo {
        autotype::ForegroundInfo {
            pid: 42,
            app_name: app_name.into(),
            window_title: window_title.into(),
            browser: app_name == "Safari",
        }
    }

    #[test]
    fn no_match_names_the_window_title_it_saw() {
        let message = no_match_message(&in_front("TextEdit", "ferrispass-autotype.txt"), false);
        assert!(message.contains("\"ferrispass-autotype.txt\" in TextEdit"));
        assert!(message.contains("add an Auto-Type window association"));
    }

    #[test]
    fn no_match_without_a_title_does_not_advise_an_association() {
        let message = no_match_message(&in_front("Citrix Viewer", ""), false);
        assert!(message.contains("Citrix Viewer"));
        assert!(!message.contains("association"));
        assert!(message.contains(auto_type_shortcut()));
    }

    #[test]
    fn in_a_browser_the_message_says_what_to_do_instead() {
        let message = no_match_message(&in_front("Safari", "Sign in to GitHub"), false);
        assert!(message.contains("\"Sign in to GitHub\" in Safari"));
        assert!(message.contains("Check the address"));
        assert!(message.contains(auto_type_shortcut()));
        // Nothing to add, and no association that was passed over.
        assert!(!message.contains("association"));
    }

    #[test]
    fn an_association_that_was_held_back_is_named_as_the_reason() {
        let message = no_match_message(&in_front("Safari", "Sign in to GitHub"), true);
        assert!(message.starts_with(
            "A window association matches \"Sign in to GitHub\" in Safari, but is not used there."
        ));
        assert!(message.contains("a page chooses its own title"));
        assert!(message.contains(auto_type_shortcut()));
    }

    #[test]
    fn several_matches_ask_for_a_choice_and_not_for_an_association() {
        let message = several_matches_message(&in_front("TextEdit", "GitHub login"));
        assert!(message.starts_with("More than one entry matches \"GitHub login\" in TextEdit."));
        assert!(message.contains(auto_type_shortcut()));
        assert!(!message.contains("association"));
    }

    #[test]
    fn no_match_keeps_a_long_title_to_one_short_line() {
        let title = format!("Save\n\u{0} as {}", "ä".repeat(500));
        let message = no_match_message(&in_front("TextEdit", &title), false);
        assert!(message.contains("\"Save as ä"));
        assert!(!message.contains('\n') && !message.contains('\u{0}'));
        assert!(message.contains("…\""));
        assert!(!message.contains(&"ä".repeat(AUTO_TYPE_TITLE_CHARS)));
    }
}
