//! Input field events, the vault switcher, and picking a vault file.

use std::path::Path;

use super::news::holds_something;
use super::*;
use crate::app::About;
use crate::app::start::Folders;
use crate::app::start::flow::is_keepass;
use crate::platform::key_repeat;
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

    /// Typing re-filters the group picker; Enter files the entry into the
    /// best match, so "type part of the name, press Enter" is the whole
    /// gesture.
    pub(super) fn on_group_filter_event(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } if !key_repeat::is_a_repeat() => {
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

    pub(super) fn on_picker_query_event(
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

    pub(super) fn on_auto_type_sequence_input_event(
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
        // sync_auto_type_listener call in `on_settings_event` re-parses and
        // re-registers the hotkey, which also refreshes the
        // `auto_type_sequence_error` cache for the inline error label.
        let new_value = self.auto_type_sequence_input.read(cx).value().to_string();
        self.update_settings(|settings| settings.auto_type_sequence = new_value, cx);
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
        let template = template.to_string();
        self.update_settings(|settings| settings.auto_type_sequence = template, cx);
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
        if !self.stays_with_this_vault(then, window, cx) {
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

    pub(super) fn on_search_input_event(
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
        // macOS puts this on the button of the dialog.
        let open = match self.has_the_new_window() {
            true => tr!("start.existing.open"),
            false => "Select a KeePass database".into(),
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(open),
        });

        let shell = cx.entity();
        cx.spawn_in(window, async move |_, window| {
            let path = paths.await.ok()?.ok()??.first()?.clone();

            window
                .update(|window, cx| {
                    shell.update(cx, |shell, cx| {
                        // Somebody can have gone on in the window behind the
                        // panel.
                        if shell.does_not_open(&path, window, cx) {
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

    /// A vault file was opened in the Finder or dropped on the window. An
    /// entry that is not saved yet goes first, as with every other way out of
    /// the vault on screen.
    pub(crate) fn open_vault_from_outside(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.does_not_open(&file, window, cx) {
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
    fn does_not_open(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.says_it_is_no_vault(file, window, cx)
            || self.the_save_comes_first(window, cx)
            || self.fetches(file, cx)
    }

    /// Whether `file` cannot be a vault, and says so then. What is on the
    /// screen stays, so nothing typed has to go for it.
    fn says_it_is_no_vault(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.has_the_new_window() || is_keepass(file) {
            return false;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.answer_about_a_file(no_vault(&name), window, cx);
        true
    }

    /// Says what became of a file that somebody has just chosen or brought.
    /// What only offers something makes room for the answer. A dialog that
    /// holds something stays, and the answer waits on the slip.
    fn answer_about_a_file(
        &mut self,
        words: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if holds_something(self.state.read(cx).overlay()) {
            self.state.update(cx, |state, cx| {
                state.leave_notice(words, About::Nothing);
                cx.notify();
            });
            return;
        }
        self.state.update(cx, |state, cx| state.close_overlay(cx));
        self.answer(words, window, cx);
    }

    /// The window for one more vault is busy with another one, so `file` did
    /// not get there.
    pub(crate) fn file_did_not_come(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = display_untrusted(&file.file_name().unwrap_or_default().to_string_lossy());
        self.answer_about_a_file(tr!("start.another.is_busy", file = name), window, cx);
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
        self.clear_search(window, cx);

        // Choosing the vault that is on the lock screen already begins anew
        // as well.
        self.visit = LockVisit::default();
        let copies = Folders::here().on_this_mac();
        self.state.update(cx, |state, cx| {
            state.open_vault_file(path, &copies, cx);
        });
    }
}
