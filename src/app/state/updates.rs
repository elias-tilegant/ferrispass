//! The update check and install, and the What's New and About overlays.

use super::*;

impl AppState {
    /// Shows a state of the update without asking anybody for one.
    #[cfg(test)]
    pub(crate) fn pretend_the_update_is(&mut self, status: UpdateStatus, cx: &mut Context<Self>) {
        if status.has_visible_update() {
            self.a_newer_version_is_there();
        }
        self.update_status = status;
        cx.notify();
    }

    /// Read-only access to the auto-update flow state. Drives the welcome
    /// banner + Settings → Updates row.
    pub fn update_status(&self) -> &UpdateStatus {
        &self.update_status
    }

    /// The last look for updates that got an answer, also one of an earlier
    /// run. `None` if there never was one.
    pub fn last_update_look(&self) -> Option<&LastLook> {
        self.last_update_look.as_ref()
    }

    pub fn whats_new_info(&self) -> Option<&UpdateInfo> {
        self.whats_new_info.as_ref()
    }

    pub fn open_whats_new(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self.whats_new_info.clone() else {
            return;
        };
        self.open_overlay(Overlay::WhatsNew { info }, cx);
    }

    pub fn open_about(&mut self, cx: &mut Context<Self>) {
        self.open_overlay(Overlay::About, cx);
    }

    /// Kick off a background update check. No-op when one is already in
    /// flight, a download is running, or a replacement ended without an
    /// outcome (`UpdateStatus::is_unresolved`). Transitions:
    ///
    /// - `Idle` (or a failure) → `Checking` → `Available(_) | Idle | LookFailed`
    ///
    /// Mirrors the `try_restore_sync_binding` pattern: blocking I/O on a
    /// background thread, UI mutations bounced back to the main loop via
    /// `cx.spawn` + `entity.update`.
    pub fn start_update_check(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.update_status,
            UpdateStatus::Checking
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::ReadyToRestart(_)
        ) || self.update_status.is_unresolved()
        {
            return;
        }
        self.update_status = UpdateStatus::Checking;
        cx.notify();

        let task = cx.background_spawn(async move { crate::update::look() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                state.update_status = match result {
                    Ok((found, look)) => {
                        state.last_update_look = Some(look);
                        if found.is_some() {
                            state.a_newer_version_is_there();
                        }
                        found.map_or(UpdateStatus::Idle, UpdateStatus::Available)
                    }
                    Err(error) => UpdateStatus::LookFailed {
                        trouble: error.trouble(),
                        reason: error.to_string(),
                    },
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// "Try again" after a failure: the look or the install that failed. A
    /// release that changed in between is looked up and shown again, and not
    /// installed: nobody has said yes to it.
    pub fn try_update_again(&mut self, cx: &mut Context<Self>) {
        match self.update_status {
            UpdateStatus::InstallFailed {
                release_changed: false,
                ..
            } => self.install_update(cx),
            UpdateStatus::InstallFailed { .. } | UpdateStatus::LookFailed { .. } => {
                self.start_update_check(cx);
            }
            _ => {}
        }
    }

    /// Download + install the update that is on offer, or the one that could
    /// not be installed. Does nothing in every other state. The manifest is
    /// fetched again, and only the release the user said yes to is installed.
    ///
    /// Progress is reported via shared atomics: the blocking download
    /// callback writes byte counters from the background thread, and a
    /// foreground poll loop translates them into `UpdateStatus::Downloading
    /// { progress }` updates roughly every 150ms. When the server omits
    /// `Content-Length` we keep `progress` at 0 - the UI then shows an
    /// indeterminate "Downloading…" rather than a fake percentage.
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        use std::time::Duration;

        let info = match &self.update_status {
            UpdateStatus::Available(info)
            | UpdateStatus::InstallFailed {
                info,
                release_changed: false,
                ..
            } if !self.update_status.is_unresolved() => info.clone(),
            _ => return,
        };
        let expected = info.clone();
        let confirmed = info.clone();
        self.update_status = UpdateStatus::Downloading {
            info,
            progress: 0.0,
        };
        cx.notify();

        let downloaded = Arc::new(AtomicU64::new(0));
        let total = Arc::new(AtomicU64::new(0));
        let done = Arc::new(AtomicBool::new(false));

        let downloaded_bg = downloaded.clone();
        let total_bg = total.clone();
        let done_bg = done.clone();
        let task = cx.background_spawn(async move {
            let result = crate::update::install(&expected, move |bytes, content_length| {
                downloaded_bg.store(bytes as u64, Ordering::Relaxed);
                if let Some(len) = content_length {
                    total_bg.store(len, Ordering::Relaxed);
                }
            });
            done_bg.store(true, Ordering::Relaxed);
            result
        });

        let downloaded_poll = downloaded.clone();
        let total_poll = total.clone();
        let done_poll = done.clone();
        cx.spawn(async move |this, cx| {
            loop {
                if done_poll.load(Ordering::Relaxed) {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let bytes = downloaded_poll.load(Ordering::Relaxed);
                let len = total_poll.load(Ordering::Relaxed);
                if let Some(progress) =
                    (len > 0).then(|| (bytes as f32 / len as f32).clamp(0.0, 1.0))
                {
                    let _ = this.update(cx, |state, cx| {
                        if let UpdateStatus::Downloading { info, .. } = &state.update_status {
                            let info = info.clone();
                            state.update_status = UpdateStatus::Downloading { info, progress };
                            cx.notify();
                        }
                    });
                }
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |state, cx| {
                state.update_status = match result {
                    Ok(info) => {
                        let _ = crate::update::save_pending_whats_new(&info);
                        state.whats_new_info = Some(info.clone());
                        UpdateStatus::ReadyToRestart(info)
                    }
                    Err(error) => UpdateStatus::InstallFailed {
                        info: confirmed,
                        trouble: error.trouble(),
                        reason: error.to_string(),
                        release_changed: error.release_changed(),
                    },
                };
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, TestAppContext};

    use super::*;
    use crate::update::{Trouble, UpdateError, fake};

    fn status(state: &Entity<AppState>, cx: &TestAppContext) -> UpdateStatus {
        state.read_with(cx, |state, _| state.update_status().clone())
    }

    fn newer(state: &Entity<AppState>, cx: &TestAppContext) -> Option<Option<String>> {
        state.read_with(cx, |state, _| {
            let look = state.last_update_look()?;
            Some(look.newer_than(crate::app::APP_VERSION).map(str::to_owned))
        })
    }

    fn look(state: &Entity<AppState>, cx: &mut TestAppContext) {
        state.update(cx, |state, cx| state.start_update_check(cx));
        assert_eq!(status(state, cx), UpdateStatus::Checking);
        cx.run_until_parked();
    }

    fn again(state: &Entity<AppState>, cx: &mut TestAppContext) {
        state.update(cx, |state, cx| state.try_update_again(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_look_that_fails_keeps_the_one_before(cx: &mut TestAppContext) {
        fake::reset();
        let state = cx.new(|_| AppState::default());
        assert_eq!(status(&state, cx), UpdateStatus::Idle);
        assert_eq!(newer(&state, cx), None, "never looked");

        fake::next_look(Err(UpdateError::SignatureInvalid));
        look(&state, cx);
        assert!(matches!(
            status(&state, cx),
            UpdateStatus::LookFailed {
                trouble: Trouble::NotVerified,
                ..
            }
        ));
        assert_eq!(newer(&state, cx), None, "a failed look is none");

        fake::next_look(Ok(None));
        again(&state, cx);
        assert_eq!(status(&state, cx), UpdateStatus::Idle);
        assert_eq!(newer(&state, cx), Some(None));

        fake::next_look(Err(UpdateError::Network("offline".into())));
        look(&state, cx);
        assert!(matches!(
            status(&state, cx),
            UpdateStatus::LookFailed {
                trouble: Trouble::NotReached,
                ..
            }
        ));
        assert_eq!(newer(&state, cx), Some(None));
        assert!(fake::installed().is_empty());
    }

    #[gpui::test]
    fn an_install_that_fails_is_tried_again_with_the_same_release(cx: &mut TestAppContext) {
        fake::reset();
        let state = cx.new(|_| AppState::default());
        let release = fake::info("99.1.0");
        fake::next_look(Ok(Some(release.clone())));
        look(&state, cx);
        assert_eq!(status(&state, cx), UpdateStatus::Available(release.clone()));
        assert_eq!(newer(&state, cx), Some(Some("99.1.0".into())));

        fake::next_install(Err(UpdateError::Install("disk full".into())));
        state.update(cx, |state, cx| state.install_update(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(
            status(&state, cx),
            UpdateStatus::InstallFailed {
                info: release.clone(),
                trouble: Trouble::NotReplaced,
                reason: "could not install update: disk full".into(),
                release_changed: false,
            }
        );

        fake::next_install(Ok(()));
        again(&state, cx);
        assert_eq!(
            status(&state, cx),
            UpdateStatus::ReadyToRestart(release.clone())
        );
        assert_eq!(fake::installed(), [release.clone(), release]);
    }

    /// The only thing left to say is where the copy of the app is, so
    /// nothing may take its place.
    #[gpui::test]
    fn an_app_nobody_knows_the_version_of_is_left_alone(cx: &mut TestAppContext) {
        fake::reset();
        let state = cx.new(|_| AppState::default());
        let release = fake::info("99.1.0");
        fake::next_look(Ok(Some(release.clone())));
        look(&state, cx);
        let kept = std::path::PathBuf::from("/Applications/.FerrisPass-old");
        let error = UpdateError::Unresolved {
            kept,
            detail: "os error 1".into(),
        };
        fake::next_install(Err(error));
        state.update(cx, |state, cx| state.install_update(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        let failed = status(&state, cx);
        assert!(failed.is_unresolved());

        again(&state, cx);
        state.update(cx, |state, cx| state.install_update(cx));
        state.update(cx, |state, cx| state.start_update_check(cx));
        cx.run_until_parked();
        assert_eq!(status(&state, cx), failed);
        assert_eq!(fake::installed(), [release]);
    }

    /// Nobody said yes to the new one, so "Try again" shows it first.
    #[gpui::test]
    fn a_release_that_changed_is_not_installed_by_trying_again(cx: &mut TestAppContext) {
        fake::reset();
        let state = cx.new(|_| AppState::default());
        let (first, second) = (fake::info("99.1.0"), fake::info("99.2.0"));
        fake::next_look(Ok(Some(first.clone())));
        look(&state, cx);
        fake::next_install(Err(UpdateError::VersionMismatch {
            expected: "99.1.0".into(),
            actual: "99.2.0".into(),
        }));
        state.update(cx, |state, cx| state.install_update(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        // The install command itself does not get around it either.
        state.update(cx, |state, cx| state.install_update(cx));
        cx.run_until_parked();

        fake::next_look(Ok(Some(second.clone())));
        again(&state, cx);
        assert_eq!(status(&state, cx), UpdateStatus::Available(second));
        assert_eq!(fake::installed(), [first]);
    }
}
