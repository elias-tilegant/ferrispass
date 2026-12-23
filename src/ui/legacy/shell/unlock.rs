//! Unlocking with a password or Touch ID, confirming the KDF cost, and
//! secure event input for the master password field.

use super::*;
use crate::app::unlock::failure::UnlockFailure;
use crate::app::unlock::held;
use crate::app::unlock::touch_id::{self, Answer};
use gpui::App;

impl AppShell {
    pub(crate) fn unlock_form_paused(&self, cx: &App) -> bool {
        // Switching to an already open vault can leave a request in flight.
        // Escape must still clear that vault's search.
        let state = self.state.read(cx);
        matches!(
            state.vault_status(),
            crate::app::VaultStatus::AwaitingPassword { .. }
        ) && matches!(
            state.biometric_attempt(),
            crate::app::BiometricAttempt::InFlight { .. }
        )
    }

    /// The main window can keep keyboard focus behind the macOS password
    /// dialog. Disable both input states before the next paint, including
    /// when Quick Access started the request. Leave the values in place
    /// for a retry, but never put the cursor back without a user action.
    pub(super) fn sync_unlock_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paused = self.unlock_form_paused(cx);
        for field in [&self.password_input, &self.keyfile_input] {
            if paused && field.read(cx).focus_handle(cx).is_focused(window) {
                window.focus(&self.focus_handle, cx);
            }
            let editable = !paused;
            if field.read(cx).is_editable() != editable {
                field.update(cx, |input, cx| {
                    input.set_disabled(paused, cx);
                    if paused && field == &self.password_input {
                        input.set_masked(true, window, cx);
                    }
                });
            }
        }
        if paused {
            self.secure_input = None;
        }
    }

    /// Turns secure event input on for the master password field, which has
    /// focus. A refusal is shown, not swallowed: the field still works, but
    /// one that only looks protected is worse than one that says it isn't.
    pub(super) fn hold_secure_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlock_form_paused(cx) {
            return;
        }
        match secure_input::hold(cx) {
            Ok(guard) => self.secure_input = Some(guard),
            // There is nothing to turn on on this platform. The log said so
            // once at launch; a notice at every focus would only be noise.
            Err(HoldError::Unsupported) => self.secure_input = None,
            // `hold` has already logged the OSStatus.
            Err(_) => {
                self.secure_input = None;
                Self::notify_error(window, crate::tr!("lock.secure_input_refused"), cx);
            }
        }
    }

    pub fn submit_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlock_form_paused(cx) {
            return;
        }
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
                state.set_unlock_error(UnlockFailure::NothingEntered, cx)
            });
            self.password_input
                .update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        // The password stays in the field, and the question on the screen.
        if !self.answers_cost_question(window, cx) {
            return;
        }

        // Snapshot the "Enable Touch ID" checkbox state *before* we
        // clear the password input - by the time the open task
        // completes the input has been wiped, and the password we
        // need to enrol with is gone. The shell keeps it until then, so
        // that a lock can take it away.
        //
        // Without the checkbox there is no second copy of it.
        let password_for_enroll = self
            .state
            .read(cx)
            .pending_biometric_enrollment()
            .then(|| password.clone());

        // The vault that waits with its changes opens with the key it had.
        let is_held = self.state.read(cx).holds_unsaved_changes_of(&path);
        let look_for_key_file = keyfile.is_none() && !is_held && self.key_file_is_unknown();
        self.confirm_pending_kdf_cost(cx);
        self.clear_unlock_form(window, cx);
        self.note_password_sent(cx);
        let attempt = self.state.update(cx, |state, cx| {
            state.begin_open(path.clone(), cx);
            state.open_attempt()
        });
        self.password_to_enroll = password_for_enroll.map(|password| (attempt, password));

        let held = self.state.read(cx).held_key(&path);
        let state = self.state.downgrade();
        let path_for_task = path.clone();
        let open_task = cx.background_spawn(async move {
            let keyfile = if look_for_key_file {
                KeePassRepository::suggested_keyfile(&path_for_task)
            } else {
                keyfile
            };
            // Why it failed is worked out here, off the foreground: telling
            // a missing key file from a missing vault takes a look at the
            // disk.
            // `open` drops the password before the key derivation.
            let result = held::open(&path_for_task, password, keyfile.as_deref(), held);

            (path_for_task, keyfile, result)
        });

        cx.spawn(async move |this, cx| {
            let (path, keyfile, result) = open_task.await;
            // Before the state changes: the form is cleared once it has.
            let password_for_enroll = this
                .update(cx, |shell, _| {
                    let kept = &mut shell.password_to_enroll;
                    kept.take_if(|(of, _)| *of == attempt)
                })
                .ok()
                .flatten();
            let refusal = result.as_ref().err().copied();
            let result = result.map_err(|refusal| refusal.failure);
            // Gate enrolment on whether the vault *actually* opened for
            // this path - not merely on a successful KDF. The user may
            // have cancelled or switched vaults between the KDF
            // finishing and this update landing, in which case
            // `finish_open_attempt` no-ops and we must not write this
            // vault's master password to the keychain. The attempt number
            // covers A -> B -> A, which the path alone cannot tell apart.
            let (current, did_open) = state
                .update(cx, |state, cx| {
                    if !state.open_attempt_is_current(&path, attempt) {
                        return (false, false);
                    }
                    if let Some(cost) = refusal.and_then(|refusal| refusal.cost) {
                        state.note_kdf_check(path.clone(), Some(cost), cx);
                    }
                    (true, state.finish_open_attempt(path.clone(), result, cx))
                })
                .unwrap_or_default();
            if current && refusal.is_some_and(|refusal| refusal.failure.is_wrong_password()) {
                let _ = this.update(cx, |shell, cx| shell.note_wrong_password(cx));
            }
            if did_open && let Some((_, password)) = password_for_enroll {
                // Vault is `Open` now, so `set_unlock_error` would be a
                // silent no-op; surface enrolment failure as an in-app
                // notification instead.
                let enroll_result = state.update(cx, |state, cx| {
                    state.complete_biometric_enrollment(path, keyfile, &password, cx)
                });
                if let Ok(Err(error)) = enroll_result {
                    crate::biometric::note_failure(
                        "the password was not stored for Touch ID",
                        &error,
                    );
                    let _ = this.update_in(cx, |_shell, window, cx| {
                        window.push_notification(crate::tr!("lock.touch_id.enable_failed"), cx);
                    });
                }
            }
            // `password_for_enroll` (Zeroizing) is wiped here at the latest.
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
    /// from the keychain read on and fed straight into
    /// `KeePassRepository::open`. It does not round-trip through `AppState`
    /// as a bare value, and the opened `VaultDocument` keeps only the derived
    /// key, so nothing retains the password for the life of the session.
    pub fn submit_biometric_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlock_form_paused(cx) || !self.answers_cost_question(window, cx) {
            return;
        }
        // The button is the user's answer to a cost notice, like "Allow and
        // unlock" is, and so is Return, which presses it.
        self.confirm_pending_kdf_cost(cx);
        self.start_biometric_unlock(false, cx);
    }

    /// The Touch ID prompt the unlock screen raises on its own. Never an
    /// answer to a cost notice: if one is up, or the header check has not
    /// come back yet, it stays quiet and leaves the decision to the user.
    /// Nor does it start while an unlock is under way, such as one the quick
    /// access panel started after this prompt was scheduled: a second
    /// attempt would make that one stale. It is not scheduled again.
    fn start_automatic_biometric_unlock(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        // A menu choice or panel opening can intervene between scheduling
        // and this deferred turn. Check the current visit again.
        if state.overlay().is_active()
            || state
                .automatic_biometric_unlock_path(
                    self.settings(cx).biometric_allow_passcode_fallback,
                )
                .as_deref()
                != Some(path)
            || !state.kdf_check_settled_for_pending()
            || state.kdf_confirmation_for_pending().is_some()
            || touch_id::unlock_under_way(state)
        {
            return;
        }
        self.start_biometric_unlock(true, cx);
    }

    /// `automatic`: raised by the unlock screen itself rather than by a
    /// click. Only such an attempt is re-run when macOS withdraws it; a
    /// withdrawn click is left for the user to click again.
    ///
    /// The prompt, the keychain read and the open are the shared flow in
    /// `app::unlock::touch_id`, the same one the quick access panel uses.
    fn start_biometric_unlock(&mut self, automatic: bool, cx: &mut Context<Self>) {
        let shell = cx.entity().downgrade();
        let on_done = Box::new(move |answer: Answer, cx: &mut App| {
            if automatic && answer == Answer::Interrupted {
                let _ = shell.update_in(cx, |shell, window, cx| {
                    shell.note_automatic_biometric_interruption(window, cx);
                });
            }
        });
        touch_id::unlock_from_lock_screen(
            self.state.clone(),
            self.settings(cx).biometric_allow_passcode_fallback,
            on_done,
            cx,
        );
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

    pub(super) fn schedule_automatic_biometric_unlock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                        self.settings(cx).biometric_allow_passcode_fallback,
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
                self.automatic_biometric_attempted_for = Some(path.clone());
                // Never mutate AppState while rendering. Defer the launch to
                // the next foreground turn, where begin_biometric_unlock
                // revalidates every eligibility condition before prompting.
                // Not the SubmitBiometricUnlock action: that one is the
                // user's click and counts as allowing a cost notice.
                let shell = cx.entity();
                window.defer(cx, move |_window, cx| {
                    shell.update(cx, |shell, cx| {
                        shell.start_automatic_biometric_unlock(&path, cx)
                    });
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
    pub(super) fn sync_kdf_check(&mut self, cx: &mut Context<Self>) {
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
        if !self.settings(cx).confirmed_kdf_costs.contains(&cost) {
            self.update_settings(|settings| settings.confirmed_kdf_costs.push(cost), cx);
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
}
