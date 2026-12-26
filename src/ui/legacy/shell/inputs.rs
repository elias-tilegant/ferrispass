//! Input field events, the vault switcher, and picking a vault file.

use std::path::Path;

use super::news::holds_something;
use super::*;
use crate::app::About;
use crate::app::start::Folders;
use crate::app::start::flow::is_keepass;
use crate::tr;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::start::no_vault;
use crate::ui::vm::switcher::Stop;

impl AppShell {
    pub(super) fn on_password_input_event(
        &mut self,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                self.state
                    .update(cx, |state, _| state.held_changed(Held::TypedInMain));
                self.password_changed(cx);
            }
            InputEvent::PressEnter { .. } => self.submit_password(window, cx),
            _ => {}
        }
    }

    pub(super) fn on_keyfile_input_event(
        &mut self,
        keyfile_input: &Entity<InputState>,
        event: &InputEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unlock_form_paused(cx) {
            return;
        }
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

    /// Goes where somebody pointed in the vault switcher. That is a moment
    /// ago: a second press can have come before the first one was heard, and a
    /// lock can have begun to wait for a save.
    pub(crate) fn choose_vault(&mut self, stop: Stop, window: &mut Window, cx: &mut Context<Self>) {
        let is_there = *self.state.read(cx).overlay() == Overlay::VaultSwitcher;
        if !is_there {
            return;
        }
        let goes = stop.clone();
        let then = Self::after_the_answer(window, cx, |shell, window, cx| {
            shell.go_to_the_stop(goes, window, cx);
        });
        if !self.stays_with_this_vault(then, cx) {
            self.go_to_the_stop(stop, window, cx);
        }
    }

    fn go_to_the_stop(&mut self, stop: Stop, window: &mut Window, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.close_overlay(cx));
        match stop {
            Stop::Vault(path) => self.open_recent(path, window, cx),
            Stop::NewVault => window.dispatch_action(Box::new(CreateVault), cx),
            Stop::OpenFile => self.prompt_for_vault_path(window, cx),
            Stop::SharePoint => window.dispatch_action(Box::new(AddSharePointVault), cx),
        }
    }

    pub fn prompt_for_vault_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            // macOS puts this on the button of the dialog.
            prompt: Some(tr!("start.existing.open")),
        });

        let shell = cx.entity();
        cx.spawn_in(window, async move |_, window| {
            let path = paths.await.ok()?.ok()??.first()?.clone();

            window
                .update(|window, cx| {
                    shell.update(cx, |shell, cx| {
                        // Somebody can have gone on in the window behind the
                        // panel.
                        if shell.does_not_open(&path, cx) {
                            return;
                        }
                        let chosen = path.clone();
                        let then = Self::after_the_answer(window, cx, |shell, window, cx| {
                            shell.select_vault_path(chosen, window, cx);
                        });
                        if !shell.draft_keeps_the_vault(then, cx) {
                            shell.select_vault_path(path, window, cx);
                        }
                    })
                })
                .ok()
        })
        .detach();
    }

    /// Open a vault from the vault switcher. Same effect as picking it
    /// through the file dialog - clears the unlock inputs and lands the user
    /// on the password prompt for `path`. The path has already been validated
    /// as a .kdbx by virtue of having been successfully opened before, so we
    /// go straight through `select_vault_path`.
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

    /// A vault file was opened in the Finder or dropped on the window. An
    /// entry that is not saved yet goes first, as with every other way out of
    /// the vault on screen.
    pub(crate) fn open_vault_from_outside(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.does_not_open(&file, cx) {
            return;
        }
        let opens = file.clone();
        let then = Self::after_the_answer(window, cx, |shell, window, cx| {
            shell.open_recent(opens, window, cx);
        });
        if !self.draft_keeps_the_vault(then, cx) {
            self.open_recent(file, window, cx);
        }
    }

    /// Whether `file` does not get to the lock screen of this window, now or at
    /// all. Somebody sees why.
    fn does_not_open(&mut self, file: &Path, cx: &mut Context<Self>) -> bool {
        self.says_it_is_no_vault(file, cx)
            || self.the_save_comes_first(cx)
            || self.fetches(file, cx)
    }

    /// Whether `file` cannot be a vault, and says so then. What is on the
    /// screen stays, so nothing typed has to go for it.
    fn says_it_is_no_vault(&mut self, file: &Path, cx: &mut Context<Self>) -> bool {
        if is_keepass(file) {
            return false;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.answer_about_a_file(no_vault(&name), cx);
        true
    }

    /// Says what became of a file that somebody has just chosen or brought.
    /// What only offers something makes room for the answer. A dialog that
    /// holds something stays, and the answer waits on the slip.
    fn answer_about_a_file(&mut self, words: SharedString, cx: &mut Context<Self>) {
        if self.lies_over(cx).is_some_and(holds_something) {
            self.state.update(cx, |state, cx| {
                state.leave_notice(words, About::Nothing);
                cx.notify();
            });
            return;
        }
        self.uncover(cx);
        self.answer(words, cx);
    }

    /// The window for one more vault is busy with another one, so `file` did
    /// not get there.
    pub(crate) fn file_did_not_come(&mut self, file: &Path, cx: &mut Context<Self>) {
        let name = display_untrusted(&file.file_name().unwrap_or_default().to_string_lossy());
        self.answer_about_a_file(tr!("start.another.is_busy", file = name), cx);
    }

    pub(super) fn select_vault_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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

        self.clear_typed_password(window, cx);
        // The lock screen puts the caret into the password field, if that is
        // the way into this vault.
        window.focus(&self.focus_handle, cx);
        let suggested = KeePassRepository::suggested_keyfile(&path);
        self.keyfile_input.update(cx, |input, cx| {
            let display = suggested
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            input.set_value(&display, window, cx);
        });

        // Choosing the vault that is on the lock screen already begins anew
        // as well.
        self.visit = LockVisit::default();
        let copies = Folders::here().on_this_mac();
        self.state.update(cx, |state, cx| {
            state.open_vault_file(path, &copies, cx);
        });
    }
}
