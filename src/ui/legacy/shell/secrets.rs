//! Copying with a timed clipboard clear, launching an entry, revealing a
//! password, and the settings.

use super::*;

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
            .and_then(|browser| browser.selected_entry)
            .map(|entry| entry.id);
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
                let setting = self.settings.clipboard_clear_secs.map(Duration::from_secs);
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
        let clear_after = self.settings.clipboard_clear_secs.map(Duration::from_secs);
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

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    /// The reminder is incidental. Keep it dismissed for this session
    /// even if the write fails. User edits still go through update_settings.
    pub(crate) fn mark_notch_hint_shown(&mut self, cx: &mut Context<Self>) {
        if self.settings.notch_hint_shown {
            return;
        }
        self.settings.notch_hint_shown = true;
        cx.background_spawn(async {
            let _ = crate::app::settings::remember_notch_hint();
        })
        .detach();
        // Refresh the snapshots held by any open settings controls.
        cx.notify();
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
                    // The main window, also when the quick access panel is in
                    // front: a notice never lands in the panel.
                    if let Some(handle) = crate::app::actions::main_window(cx) {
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
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Same gate as Cmd+L: locking clears the editor, and the button and
        // the shortcut are the same action.
        if self.entry_draft_blocks_close(cx) {
            return;
        }
        self.lock_vault(window, cx);
        self.ride_the_lid_down(click, cx);
    }
}
