//! One more vault, in front of the main window.
//!
//! The main window stays as it is until the last page is done. Then
//! [`FirstStartService::to_show`] has the vault it goes to. If something ends
//! the pages before that, there is none: closing the window, going back from
//! the first page, and every lock.

use std::path::{Path, PathBuf};

use gpui::Context;

use super::lock_screen::Beside;
use super::{FirstStartService, begin_flow, first_name};
use crate::app::AppState;
use crate::app::start::flow::{FirstStart, Step};
use crate::app::start::join::Page;
use crate::app::start::purpose::{Purpose, Way};
use crate::app::start::{Folders, Place};
use crate::keepass::create::{CreateError, is_taken};

/// Whether a vault can be made at `file` next to the ones that are `open`, or
/// why not. One that is open keeps its place also when somebody has deleted
/// its file: its next save brings that back.
pub(super) fn is_free(file: &Path, open: &[PathBuf]) -> Result<(), CreateError> {
    if is_taken(file) {
        return Err(CreateError::NameTaken);
    }
    // macOS takes capital and small letters for the same.
    let same = |path: &Path| path.to_string_lossy().to_lowercase();
    if open.iter().any(|open| same(open) == same(file)) {
        return Err(CreateError::IsOpen);
    }
    Ok(())
}

/// Whether a vault of this name is known, or lies where a new one would go.
pub(super) fn is_used(name: &str, state: &AppState, folders: &Folders) -> bool {
    let known = |path: &Path| {
        path.file_stem()
            .is_some_and(|stem| stem.to_string_lossy().to_lowercase() == name.to_lowercase())
    };
    let file = folders.on_this_mac().join(format!("{name}.kdbx"));
    let open = state.unlocked_paths();
    (state.recents().iter()).any(|recent| known(&recent.path))
        || open.iter().any(|open| known(open))
        || is_taken(&file)
}

impl FirstStartService {
    /// Somebody asks for one more vault while the window for one is there. It
    /// goes to the first page of `way` only if nothing would be lost by that.
    pub fn ask_for(&mut self, way: Way, cx: &mut Context<Self>) {
        let purpose = Purpose::Another(way);
        if !self.flow.purpose().is_another() || self.flow.purpose() == purpose {
            return;
        }
        let untouched = match self.flow.step() {
            Step::Place => {
                let state = self.state.read(cx);
                !self.flow.is_making()
                    && !self.flow.holds_a_secret()
                    && self.flow.place() == &Place::ThisMac
                    && self.flow.typed_name()
                        == first_name(self.flow.purpose(), state, self.flow.folders())
            }
            Step::Join => self.join.as_ref().is_some_and(|(join, _)| {
                let join = join.read(cx).join();
                join.page() == Page::Link && join.typed().is_empty()
            }),
            _ => false,
        };
        if untouched {
            self.round += 1;
            let flow = begin_flow(purpose, self.state.read(cx));
            self.act(cx, |old| *old = flow);
            self.begins(cx);
        }
    }

    /// The pages of a shared vault come first for somebody who has asked for
    /// them.
    pub(super) fn begins(&mut self, cx: &mut Context<Self>) {
        if self.flow.step() == Step::Join {
            self.join(cx);
        }
    }

    /// On from the emergency sheet, with or without one.
    pub fn sheet_done(&mut self, cx: &mut Context<Self>) {
        self.act(cx, FirstStart::sheet_done);
        if self.flow.step() == Step::Over {
            self.shows_the_new_one();
        }
    }

    /// The window closes. A vault that is made by now is what the main window
    /// goes to.
    pub(super) fn closes(&mut self) {
        if self.flow.purpose().is_another() && self.flow.step() == Step::Sheet {
            self.shows_the_new_one();
        }
    }

    fn shows_the_new_one(&mut self) {
        self.to_show = self.vault_here().map(Path::to_path_buf);
    }

    /// The vault the main window goes to once the pages are over.
    pub fn to_show(&self) -> Option<&Path> {
        self.to_show.as_deref()
    }

    /// A shared vault was joined beside the main window. One that is on this
    /// Mac already is for the main window at once: it shows it, or asks for
    /// its password as for any other on its list.
    pub(super) fn joined_beside(&mut self, copy: PathBuf, was_here: bool, cx: &mut Context<Self>) {
        if was_here || self.state.read(cx).is_unlocked_path(&copy) {
            self.goes_on_with(copy, cx);
            return;
        }
        self.beside = Some(Beside::new(&copy));
        self.act(cx, |flow| flow.joined(&copy));
    }

    /// The main window goes on with `vault`.
    pub(super) fn goes_on_with(&mut self, vault: PathBuf, cx: &mut Context<Self>) {
        self.to_show = Some(vault);
        self.act(cx, FirstStart::goes_on_in_the_main_window);
    }
}
