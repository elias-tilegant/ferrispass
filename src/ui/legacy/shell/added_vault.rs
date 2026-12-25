//! One more vault: the window for it, and the way back from there.

use std::path::Path;

use super::*;
use crate::app::About;
use crate::app::start::purpose::Way;
use crate::tr;
use crate::ui::windows::start;

impl AppShell {
    /// The old window keeps its own way to a shared vault, and none to a new
    /// one.
    pub(super) fn has_the_new_window(&self) -> bool {
        self.main_view.is_some()
    }

    /// Opens the window that makes or joins one more vault. Nothing changes in
    /// this one, so an entry that is not saved yet may wait.
    pub(super) fn add_a_vault(&mut self, way: Way, cx: &mut Context<Self>) {
        // Only the vault that waits for its save matters then.
        if self.waiting_lock(cx).is_some() {
            return;
        }
        self.state.update(cx, |state, cx| {
            if *state.overlay() == Overlay::AddVault {
                state.close_overlay(cx);
            }
        });
        start::open_another(self.state.clone(), way, cx);
    }

    /// Opens the same window for `file` if that has to come from iCloud Drive
    /// first. This one goes to the vault once it is unlocked there.
    pub(super) fn fetches(&mut self, file: &Path, cx: &mut Context<Self>) -> bool {
        if !self.has_the_new_window() || self.state.read(cx).opens_through(file).is_some() {
            return false;
        }
        self.state.update(cx, |state, cx| {
            if *state.overlay() == Overlay::VaultSwitcher {
                state.close_overlay(cx);
            }
        });
        // It does not come while a lock waits for a save.
        start::open_file(self.state.clone(), file.to_path_buf(), cx);
        true
    }

    /// The window for one more vault is done with `vault`, and this one goes
    /// to it. What somebody is in the middle of here stays, though: the vault
    /// waits behind it then, and a notice says how to get there.
    pub(crate) fn show_added_vault(
        &mut self,
        vault: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_in_the_middle_of_something(cx) {
            if let Some(notice) = self.how_to_get_to(&vault, cx) {
                self.state.update(cx, |state, cx| {
                    state.leave_notice(notice, About::Waits(vault));
                    cx.notify();
                });
            }
            return;
        }
        // An editor that nothing was typed into goes like any other overlay.
        self.clear_entry_form(window, cx);
        self.state.update(cx, |state, cx| state.close_overlay(cx));
        self.open_recent(vault, window, cx);
    }

    /// What the notice says about `vault`, which waits behind what is on the
    /// screen. One that was joined before may be locked, or in front already.
    pub(crate) fn how_to_get_to(&self, vault: &Path, cx: &App) -> Option<SharedString> {
        let state = self.state.read(cx);
        let is_in_front = state
            .current_vault_path()
            .is_some_and(|front| front == vault);
        // Nothing leads to another vault while a lock waits for a save.
        if is_in_front || self.waiting_lock(cx).is_some() {
            return None;
        }
        let name = self.shown_vault_name(vault, cx);
        Some(if state.is_unlocked_path(vault) {
            tr!("start.another.waits", vault = name)
        } else {
            tr!("start.another.is_here", vault = name)
        })
    }

    fn is_in_the_middle_of_something(&self, cx: &App) -> bool {
        self.waiting_lock(cx).is_some()
            || self.has_an_unsaved_entry(cx)
            || matches!(
                self.state.read(cx).overlay(),
                Overlay::Connect
                    | Overlay::AddGroup { .. }
                    | Overlay::RenameGroup { .. }
                    | Overlay::Conflict
                    | Overlay::FileConflict
                    | Overlay::NotSaved
            )
    }
}
