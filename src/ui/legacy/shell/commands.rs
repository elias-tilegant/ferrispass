//! The commands of the window, on its root: each with what runs it and what
//! it is about.
//!
//! A key or the menu bar brings a command to the root wherever the keyboard
//! is, also while a dialog lies over the vault. A command that is about an
//! entry takes the one that is selected underneath, which nobody sees then.
//! So such a command is added with [`Commands::copies_from_the_entry`] or
//! [`Commands::acts_on_the_entry`], and those let nothing through while
//! something covers the entry, be it the lock screen that still fades over the
//! vault. No handler asks for itself.

use gpui::{Action, Div};

use super::*;
use crate::tr;
use crate::ui::windows::main::LeftOut;

/// What runs a command of type `A`.
type Run<A> = fn(&mut AppShell, &A, &mut Window, &mut Context<AppShell>);

struct Commands<'a, 'b> {
    root: Div,
    /// The new window has found nothing these could mean.
    left_out: LeftOut,
    cx: &'a mut Context<'b, AppShell>,
}

impl Commands<'_, '_> {
    /// A command that is about no entry, or carries what it is about.
    fn anywhere<A: Action>(mut self, run: Run<A>) -> Self {
        self.root = self.root.on_action(self.cx.listener(run));
        self
    }

    /// What a command does before anything that covers the entry, or the entry
    /// itself, may turn it away. That listens too, so macOS would offer the
    /// command in the menu bar where the new window leaves it out.
    fn first<A: Action>(mut self, run: Run<A>) -> Self {
        if self.left_out.has::<A>() {
            return self;
        }
        self.root = self.root.capture_action(self.cx.listener(run));
        self
    }

    /// A command that copies a value of the entry that is selected.
    fn copies_from_the_entry<A: Action>(self, run: Run<A>) -> Self {
        self.while_seen(|| tr!("entry.covered.nothing_copied"), run)
    }

    /// A command that changes, opens or types the entry that is selected.
    fn acts_on_the_entry<A: Action>(self, run: Run<A>) -> Self {
        self.while_seen(|| tr!("news.close_this_first"), run)
    }

    fn while_seen<A: Action>(mut self, refusal: fn() -> SharedString, run: Run<A>) -> Self {
        if self.left_out.has::<A>() {
            return self;
        }
        let listener = self.cx.listener(move |shell, action: &A, window, cx| {
            if shell.lock_screen_fades() {
                // It is gone in a moment, and nobody has read an entry yet.
            } else if shell.is_covered(cx) {
                shell.tell(refusal(), window, cx);
            } else if shell.has_the_new_window() && shell.state.read(cx).open_vault().is_none() {
                // The lock screen is there, and no entry is behind it.
                shell.tell(tr!("typing.unlock_first"), window, cx);
            } else {
                run(shell, action, window, cx);
            }
        });
        self.root = self.root.on_action(listener);
        self
    }
}

impl AppShell {
    /// `root` with every command of the window on it.
    pub(super) fn with_commands(root: Div, left_out: LeftOut, cx: &mut Context<Self>) -> Div {
        let commands = Commands { root, left_out, cx };
        commands
            .anywhere(Self::on_action_open_vault)
            .anywhere(Self::on_action_open_vault_switcher)
            .anywhere(Self::on_action_open_add_vault)
            .anywhere(Self::on_action_submit_password)
            .anywhere(Self::on_action_submit_biometric_unlock)
            .anywhere(Self::on_action_toggle_biometric_enrollment)
            .anywhere(Self::on_action_forget_biometric)
            .anywhere(Self::on_action_cancel_unlock)
            .anywhere(Self::on_action_lock_vault)
            .anywhere(Self::on_action_focus_search)
            .anywhere(Self::on_action_open_connect)
            .anywhere(Self::on_action_open_reconnect)
            .anywhere(Self::on_action_add_sharepoint_vault)
            .anywhere(Self::on_action_open_settings)
            .anywhere(Self::on_action_open_sync_settings)
            .anywhere(Self::on_action_install_update)
            .anywhere(Self::on_action_open_whats_new)
            .anywhere(Self::on_action_open_about)
            .anywhere(Self::on_action_sync_now)
            .anywhere(Self::on_action_download_favicons)
            .anywhere(Self::on_action_new_entry)
            .anywhere(Self::on_action_generate_password)
            .anywhere(Self::on_action_create_vault)
            .anywhere(Self::on_action_toggle_theme)
            .anywhere(Self::on_action_save_vault)
            .anywhere(Self::on_action_new_group)
            .anywhere(Self::on_action_new_subgroup)
            .anywhere(Self::on_action_rename_group_op)
            .anywhere(Self::on_action_delete_group)
            .anywhere(Self::on_action_perform_auto_type)
            .copies_from_the_entry(Self::on_action_copy_username)
            .copies_from_the_entry(Self::on_action_copy_username_former_key)
            .copies_from_the_entry(Self::on_action_copy_url)
            .copies_from_the_entry(Self::on_action_copy_password)
            .copies_from_the_entry(Self::on_action_copy_code)
            .acts_on_the_entry(Self::on_action_edit_entry)
            .acts_on_the_entry(Self::on_action_delete_entry)
            .acts_on_the_entry(Self::on_action_duplicate_entry)
            .acts_on_the_entry(Self::on_action_move_entry_to_group)
            .first(Self::before_auto_type_for_selected)
            .acts_on_the_entry(Self::on_action_perform_auto_type_for_selected)
            .root
    }
}
