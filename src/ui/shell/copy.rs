//! "Save an encrypted copy…" in the sheet about a vault that is not saved.
//!
//! The panel of macOS asks where, and `services::save_file` writes the copy.
//! What came of it stands in the sheet. If that is closed by then, the window
//! says it as the answer to what somebody has just done.

use super::*;
use crate::app::CopyOf;
use crate::app::VaultStatus;
use crate::app::services::save_file::{self, Ended, Step};
use crate::ui::vm::save::{AboutTheCopy, over_the_name_of_a_copy, the_copy_is};

/// The copy somebody has asked for last.
#[derive(Default)]
pub(super) enum Copying {
    /// None is asked for, or the last one is there. Where, the state knows.
    #[default]
    Nothing,
    /// The panel asks, or it is being written.
    Runs,
    /// It is not there, and the sheet says why until it is opened again.
    Failed(CopyOf, SharedString),
}

impl AppShell {
    /// Asks where the copy of the open vault goes, and writes it there. One at
    /// a time.
    pub(crate) fn save_a_copy(&mut self, cx: &mut Context<Self>) {
        if self.a_copy_is_on_its_way() || save_file::asks(cx) {
            return;
        }
        let state = self.state.read(cx);
        let trouble = state.save_advice().map(|why| why.trouble);
        let (Some(copy), Some(trouble)) = (state.copy_of_the_open_vault(), trouble) else {
            return;
        };
        let message = over_the_name_of_a_copy(trouble);
        let of = copy.of;
        self.copying = Copying::Runs;
        let shell = cx.weak_entity();
        let hears = move |step, cx: &mut App| {
            let _ = shell.update(cx, |shell, cx| shell.hears_of_the_copy(of, step, cx));
        };
        let today = chrono::Local::now().date_naive();
        let window = self.window_handle;
        save_file::save_a_copy(copy.copy, &copy.own, message, today, window, hears, cx);
        cx.notify();
    }

    pub(crate) fn a_copy_is_on_its_way(&self) -> bool {
        matches!(self.copying, Copying::Runs)
    }

    fn hears_of_the_copy(&mut self, of: CopyOf, step: Step, cx: &mut Context<Self>) {
        let Step::Ended(ended) = step else {
            return;
        };
        self.copying = Copying::Nothing;
        let sheet_is_open = {
            let state = self.state.read(cx);
            matches!(state.overlay(), Overlay::NotSaved) && state.is_the_open_vault(of)
        };
        let words = match ended {
            Ended::Stopped => None,
            Ended::Saved(place, looks) => {
                let copy = self
                    .state
                    .update(cx, |state, cx| state.copy_is_saved(of, place, looks, cx));
                Some(the_copy_is(&copy))
            }
            Ended::Failed(trouble) => {
                let words = crate::tr!("save.copy.not_saved", why = trouble.says());
                if sheet_is_open {
                    self.copying = Copying::Failed(of, words.clone());
                }
                Some(words)
            }
        };
        if let Some(words) = words.filter(|_| !sheet_is_open) {
            self.tell(words, cx);
        }
        cx.notify();
    }

    /// The sheet opens anew, and what went wrong before is no longer news.
    pub(super) fn forget_the_failed_copy(&mut self) {
        if matches!(self.copying, Copying::Failed(..)) {
            self.copying = Copying::Nothing;
        }
    }

    /// What the sheet has to know about a copy.
    pub(crate) fn about_the_copy(&self, cx: &App) -> AboutTheCopy {
        let state = self.state.read(cx);
        let failed = match &self.copying {
            Copying::Failed(of, why) if state.is_the_open_vault(*of) => Some(why.clone()),
            _ => None,
        };
        let is_open = matches!(state.vault_status(), VaultStatus::Open { .. });
        AboutTheCopy {
            saved: state.saved_copy(),
            failed,
            something_is_typed: is_open && self.main_view.read(cx).loses_at_a_lock(cx),
            an_entry_waits: state.a_draft_waits_in_front(),
        }
    }
}
