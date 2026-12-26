//! The commands of the window, on its root: each with what runs it and what
//! it is about.
//!
//! A key or the menu bar brings a command to the root wherever the keyboard
//! is, also while a dialog lies over the vault. What is about the entry that is
//! shown belongs to the view, which hears of it first and takes it. Here those
//! commands only say why nothing happens while something covers the entry, be
//! it the lock screen that still fades over the vault.

use gpui::{Action, Div};

use super::*;
use crate::tr;
use crate::ui::windows::main::LeftOut;

/// What runs a command of type `A`.
type Run<A> = fn(&mut AppShell, &A, &mut Window, &mut Context<AppShell>);

struct Commands<'a, 'b> {
    root: Div,
    /// The view has found nothing these could mean.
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
    /// command in the menu bar where the view leaves it out.
    fn first<A: Action>(mut self, run: Run<A>) -> Self {
        if self.left_out.has::<A>() {
            return self;
        }
        self.root = self.root.capture_action(self.cx.listener(run));
        self
    }

    /// A command that copies a value of the entry that is shown. The view does
    /// that; here is only what is said while nobody sees the entry.
    fn copies_from_the_entry<A: Action>(self) -> Self {
        self.while_seen::<A>(|| tr!("entry.covered.nothing_copied"), |_, _, _, _| {})
    }

    /// The same for a command that changes or opens it.
    fn acts_on_the_entry<A: Action>(self) -> Self {
        self.while_seen::<A>(close_this_first, |_, _, _, _| {})
    }

    fn while_seen<A: Action>(mut self, refusal: fn() -> SharedString, run: Run<A>) -> Self {
        if self.left_out.has::<A>() {
            return self;
        }
        let listener = self.cx.listener(move |shell, action: &A, window, cx| {
            if shell.lock_screen_fades() {
                // It is gone in a moment, and nobody has read an entry yet.
            } else if shell.state.read(cx).open_vault().is_none() {
                // The lock screen is there, and no entry is behind it, whatever
                // lies over it.
                shell.tell(tr!("typing.unlock_first"), cx);
            } else if shell.is_covered(cx) {
                shell.tell(refusal(), cx);
            } else {
                run(shell, action, window, cx);
            }
        });
        self.root = self.root.on_action(listener);
        self
    }
}

fn close_this_first() -> SharedString {
    tr!("news.close_this_first")
}

impl AppShell {
    /// `root` with every command of the window on it.
    pub(super) fn with_commands(root: Div, left_out: LeftOut, cx: &mut Context<Self>) -> Div {
        let commands = Commands { root, left_out, cx };
        commands
            .anywhere(Self::on_action_open_vault)
            .anywhere(Self::on_action_open_vault_switcher)
            .anywhere(Self::on_action_submit_password)
            .anywhere(Self::on_action_submit_biometric_unlock)
            .anywhere(Self::on_action_toggle_biometric_enrollment)
            .anywhere(Self::on_action_forget_biometric)
            .anywhere(Self::on_action_cancel_unlock)
            .anywhere(Self::on_action_lock_vault)
            .anywhere(Self::on_action_open_reconnect)
            .anywhere(Self::on_action_add_sharepoint_vault)
            .anywhere(Self::on_action_open_settings)
            .anywhere(Self::on_action_open_sync_settings)
            .anywhere(Self::on_action_install_update)
            .anywhere(Self::on_action_open_whats_new)
            .anywhere(Self::on_action_open_about)
            .anywhere(Self::on_action_sync_now)
            .anywhere(Self::on_action_new_entry)
            .anywhere(Self::on_action_generate_password)
            .anywhere(Self::on_action_create_vault)
            .anywhere(Self::on_action_toggle_theme)
            .anywhere(Self::on_action_save_vault)
            .anywhere(Self::on_action_perform_auto_type)
            .copies_from_the_entry::<CopyUsername>()
            .copies_from_the_entry::<CopyUsernameFormerKey>()
            .copies_from_the_entry::<CopyUrl>()
            .copies_from_the_entry::<CopyPassword>()
            .copies_from_the_entry::<CopyCode>()
            .acts_on_the_entry::<EditEntry>()
            .acts_on_the_entry::<DeleteEntry>()
            .acts_on_the_entry::<DuplicateEntry>()
            .acts_on_the_entry::<MoveEntryToGroup>()
            .first(Self::before_auto_type_for_selected)
            .while_seen(
                close_this_first,
                Self::on_action_perform_auto_type_for_selected,
            )
            .root
    }
}
