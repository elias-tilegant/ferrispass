//! Background tasks that follow the state: auto-sync and the global shortcuts.

use super::*;

impl AppShell {
    /// Background auto-sync + token keep-alive. Runs only while a synced vault
    /// is in memory AND `auto_sync_secs` is set; cancelled (= dropped)
    /// otherwise. The task sleeps for the configured interval, then runs a
    /// pull/keep-alive pass over every synced vault. The first look for a vault
    /// does not wait for that: `AppState` takes it as soon as the vault can sync
    /// after its unlock. The interval is re-read each loop so a settings change
    /// takes effect on the next cycle, and a `None` (= "Never") read exits the
    /// loop so toggling the feature off stops the timer promptly.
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
        let settings = self.settings(cx).clone();
        crate::app::services::hotkeys::reconcile(&settings, cx);
    }
}
