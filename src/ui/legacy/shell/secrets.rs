//! Copying with a timed clipboard clear, launching an entry, revealing a
//! password, and the settings.

use super::*;
use crate::app::About;
use crate::tr;

impl AppShell {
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

    /// Copies the one-time code of the entry in the detail panel, for its
    /// key, the menus and a click on the masked code. The code is read here,
    /// at the moment of the copy, and never travels through the view.
    ///
    /// A code in its last five seconds is let go: the next one is copied when
    /// it starts, and until then the detail panel counts down to it. Anything
    /// copied meanwhile ends that, also in quick access or in another app.
    pub fn copy_one_time_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entry_id = self
            .state
            .read(cx)
            .vault_browser()
            .and_then(|browser| browser.selected_entry_id);
        let Some(entry_id) = entry_id else {
            window.push_notification("No one-time code to copy.", cx);
            return;
        };
        let Some(starts_in) = self.copy_code_now(&entry_id, window, cx) else {
            return;
        };
        let waiting = Waiting::new(&entry_id, cx);
        self.waiting_code = Some(entry_id);
        self.waiting_code_task = Some(cx.spawn_in(window, async move |shell, cx| {
            let mut wait = starts_in;
            loop {
                cx.background_executor()
                    .timer(Waiting::next_look(wait))
                    .await;
                let again = shell.update_in(cx, |shell, window, cx| {
                    if !shell.waits_for_code(&waiting.entry_id) {
                        return None;
                    }
                    if waiting.overtaken(cx) {
                        shell.cancel_waiting_code(cx);
                        return None;
                    }
                    // While the old code is still there, this says how long
                    // it has left.
                    shell.copy_code_now(&waiting.entry_id, window, cx)
                });
                match again {
                    Ok(Some(rest)) => wait = rest,
                    _ => break,
                }
            }
        }));
        // No notification: it would go on saying so after Escape.
        cx.notify();
    }

    /// Copies the current code of `entry_id`, or says how long it is until
    /// the next one starts when this one is about to end. The copy is cleared
    /// when the code ends, if the settings do not clear it earlier.
    fn copy_code_now(
        &mut self,
        entry_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        let now = one_time_code::now(cx);
        let Some(otp) = self.state.read(cx).totp_for_entry(entry_id, now) else {
            self.cancel_waiting_code(cx);
            window.push_notification("No one-time code to copy.", cx);
            return None;
        };
        match one_time_code::copying(&otp) {
            Copying::WhenNextStarts { starts_in } => Some(starts_in),
            Copying::Now { code, ends_in } => {
                let setting = self
                    .settings(cx)
                    .clipboard_clear_secs
                    .map(Duration::from_secs);
                let clear_after = one_time_code::clear_after(setting, ends_in);
                self.copy_and_clear_after(code, "One-time code", Some(clear_after), window, cx);
                None
            }
        }
    }

    /// Whether the next one-time code of `entry_id` is waited for.
    pub fn waits_for_code(&self, entry_id: &str) -> bool {
        self.waiting_code.as_deref() == Some(entry_id)
    }

    /// Ends a wait for the next one-time code: nothing is copied then.
    pub(super) fn cancel_waiting_code(&mut self, cx: &mut Context<Self>) {
        if self.waiting_code.take().is_some() {
            cx.notify();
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
    /// and leaves the returned handle to `services::launches`, which
    /// deletes the temp payload file after the user-configured TTL.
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
        };
        match launch::launch(launcher, ctx) {
            Ok(handle) => {
                window.push_notification(format!("Starting {}…", launcher.label()), cx);
                launches::keep(handle, cx);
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
            Err(LaunchError::TooLong { field }) => {
                window.push_notification(
                    format!(
                        "The {field} value is too long to sign in with. Change it in the entry \
                         and try again."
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

    /// Put a secret on the clipboard through the clipboard service and tell
    /// the user. Used by the saved-fields copy path (`copy_selected_value`)
    /// and custom fields. When `clipboard_clear_secs` is `None` (user picked
    /// "Never"), no timer runs; the clipboard still gets wiped at lock and at
    /// quit.
    pub fn copy_with_auto_clear(
        &mut self,
        value: Zeroizing<String>,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let clear_after = self
            .settings(cx)
            .clipboard_clear_secs
            .map(Duration::from_secs);
        self.copy_and_clear_after(value, label, clear_after, window, cx);
    }

    /// The same with a time of its own until the copy is cleared, for a
    /// one-time code, which never stays longer than it holds. The service
    /// replaces any earlier copy and its timer, so the latest copy always
    /// wins, also over a one-time code that was still waited for.
    fn copy_and_clear_after(
        &mut self,
        value: Zeroizing<String>,
        label: &str,
        clear_after: Option<Duration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_waiting_code(cx);
        let written = ClipboardService::handle(cx).update(cx, |service, cx| {
            service.write_secret(value, clear_after, cx)
        });
        if written.is_err() {
            // The service failed closed: nothing was written, and an earlier
            // copy of ours is gone too.
            window.push_notification(format!("Could not copy {label}."), cx);
            return;
        }
        let toast = match clear_after.map(one_time_code::countdown_seconds) {
            Some(secs) => format!("{label} copied. Clipboard clears in {secs} s."),
            None => format!("{label} copied."),
        };
        window.push_notification(toast, cx);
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

    pub fn settings<'a>(&self, cx: &'a App) -> &'a AppSettings {
        self.settings.read(cx).get()
    }

    /// Makes `change` to the app's settings, which writes them in the
    /// background. The shell follows through `on_settings_event`.
    pub fn update_settings(
        &mut self,
        change: impl FnOnce(&mut AppSettings),
        cx: &mut Context<Self>,
    ) {
        self.settings
            .update(cx, |settings, cx| settings.update(change, cx));
    }

    pub(super) fn on_settings_event(
        &mut self,
        _: Entity<SettingsStore>,
        event: &SettingsEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            // Before the next render, so the Settings screen shows the right
            // state: toggling auto-sync or changing its interval starts or
            // cancels the timer, and switching auto-type on, changing its
            // shortcut or editing the sequence registers the shortcut and
            // refreshes the parse error.
            SettingsEvent::Changed { .. } => {
                self.sync_auto_sync_task(cx);
                self.sync_auto_type_listener(cx);
                // They are written once more, and this may work.
                self.state
                    .update(cx, |state, cx| state.settings_are_written_again(cx));
                cx.notify();
            }
            // A failed write used to be invisible, so a preference the UI
            // said was saved silently reverted on the next launch. The notice
            // goes to the main window, also when the quick access panel is in
            // front: it never lands in the panel.
            SettingsEvent::NotSaved { .. } if self.has_the_new_window() => {
                self.state.update(cx, |state, cx| {
                    state.leave_notice(tr!("notice.settings_not_saved"), About::Settings);
                    cx.notify();
                });
            }
            SettingsEvent::NotSaved { error } => {
                let _ = self.window_handle.update(cx, |_root, window, cx| {
                    Self::notify_error(
                        window,
                        format!("Could not save your settings: {error}"),
                        cx,
                    );
                });
            }
        }
    }

    pub fn click_open_vault(
        &mut self,
        _: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_for_vault_path(window, cx);
    }

    pub fn click_lock_vault(&mut self, click: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Same gate as Cmd+L: locking clears the editor, and the button and
        // the shortcut are the same action.
        let lock = |cx: &mut App| lock_service::lock_all(LockReason::Click, cx);
        if self.draft_holds_up_a_lock(lock, cx) {
            return;
        }
        self.note_vault_on_screen(cx);
        self.note_lock_click(click);
        lock(cx);
    }
}
