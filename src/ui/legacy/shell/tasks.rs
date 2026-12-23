//! Background tasks that follow the state: the TOTP tick, auto-sync and the
//! Auto-Type hotkey.

use super::*;

impl AppShell {
    /// Start the per-second TOTP refresh loop only when the currently-selected
    /// entry has an OTP field; cancel it otherwise. Called from the state
    /// observer so it follows both open/lock transitions and selection
    /// changes: moving away from a TOTP entry stops the tick, moving onto one
    /// starts it. Saves the wasted 1 Hz re-renders for the (common) case where the
    /// user isn't looking at a TOTP entry.
    ///
    /// The new view counts by itself, for the one line that shows it.
    pub(super) fn sync_totp_tick(&mut self, cx: &mut Context<Self>) {
        let needs_tick = self.main_view.is_none()
            && self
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

    /// Background auto-sync + token keep-alive. Runs only while a synced vault is in memory AND
    /// `auto_sync_secs` is set; cancelled (= dropped) otherwise. The task
    /// sleeps for the configured interval, then runs a pull/keep-alive
    /// pass over every synced vault. The interval is re-read each loop so
    /// a settings change takes effect on the next cycle, and a `None`
    /// (= "Never") read exits the loop so toggling the feature off stops
    /// the timer promptly.
    pub(super) fn sync_auto_sync_task(&mut self, cx: &mut Context<Self>) {
        let has_binding = self.state.read(cx).has_any_sync_binding();
        let enabled = self.settings(cx).auto_sync_secs_clamped().is_some();
        let should_run = has_binding && enabled;

        match (should_run, self.auto_sync_task.is_some()) {
            (true, false) => {
                self.auto_sync_task = Some(cx.spawn(async move |this, cx| {
                    loop {
                        // Read the interval before sleeping so a freshly
                        // saved setting governs the very next wait.
                        let interval = match this
                            .update(cx, |shell, cx| shell.settings(cx).auto_sync_secs_clamped())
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
                            if shell.settings(cx).auto_sync_secs_clamped().is_none() {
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

    /// Reconcile the global shortcuts with the current settings. Called from
    /// `new` (initial wire-up) and `on_settings_event` (toggle / combo change).
    /// Idempotent on the no-change path.
    ///
    /// The registrations and the one loop that reads them live in
    /// `services::hotkeys`, at app level, so the quick access shortcut works
    /// without this window and Auto-Type keeps working after Cmd+W hides it.
    /// Their errors are cached there for the Settings UI to display instead
    /// of silently leaving the feature off - that's exactly the "looks
    /// broken" state we want to avoid.
    pub fn sync_auto_type_listener(&mut self, cx: &mut Context<Self>) {
        // Validate the sequence regardless of `enabled` so the Settings
        // UI can show a parse error even when the user is editing a
        // disabled-but-being-set-up feature. Cheap: pure string work.
        self.auto_type_sequence_error =
            autotype::sequence::parse(&self.settings(cx).auto_type_sequence).err();
        let settings = self.settings(cx).clone();
        crate::app::services::hotkeys::reconcile(&settings, cx);
    }

    /// Read-only accessors for the Settings UI. Cached errors are
    /// recomputed on every `update_settings` so the UI can render the
    /// up-to-date status without re-parsing on every frame.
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
}
