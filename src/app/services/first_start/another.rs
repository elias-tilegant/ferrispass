//! One more vault, in front of the main window.
//!
//! The main window stays as it is until the last page is done. Then
//! [`FirstStartService::to_show`] has the vault it goes to. If something ends
//! the pages before that, there is none: closing the window, going back from
//! the first page, and every lock.

use std::path::{Path, PathBuf};

use gpui::{App, Context};

use super::lock_screen::Beside;
use super::{FirstStartService, begin_flow, first_name};
use crate::app::AppState;
use crate::app::start::flow::{FirstStart, Step};
use crate::app::start::join::Page;
use crate::app::start::places::same_letters;
use crate::app::start::purpose::{Purpose, Way};
use crate::app::start::{Folders, Place};

/// Whether a vault of this name is known, or lies where a new one would go.
pub(super) fn is_used(name: &str, state: &AppState, folders: &Folders) -> bool {
    let wanted = same_letters(name);
    let known = |path: &Path| {
        path.file_stem()
            .is_some_and(|stem| same_letters(&stem.to_string_lossy()) == wanted)
    };
    let file = folders.on_this_mac().join(format!("{name}.kdbx"));
    (state.recents().iter()).any(|recent| known(&recent.path))
        || state.unlocked_paths().iter().any(|open| known(open))
        || state.places().is_free(&file).is_err()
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
            // Nothing came of the file.
            Step::Open => true,
            _ => false,
        };
        if untouched {
            self.round += 1;
            let flow = begin_flow(purpose, self.state.read(cx));
            self.act(cx, |old| *old = flow);
            self.begins(cx);
        }
    }

    /// Somebody has removed the last vault meanwhile, and the main window goes.
    /// These are the pages of the first start then, with what was typed so far.
    pub fn becomes_the_first(&mut self, cx: &mut Context<Self>) {
        if !self.flow.purpose().is_another() {
            return;
        }
        // A file on its way goes to the lock screen of the app, which is free
        // now. What was begun for it ends here.
        let on_its_way = self.beside.take();
        let file = on_its_way.and_then(|_| self.flow.chosen().map(Path::to_path_buf));
        self.act(cx, FirstStart::becomes_the_first);
        if let Some((join, _)) = &self.join {
            join.update(cx, |join, _| join.becomes_the_first());
        }
        if let Some(file) = file {
            self.take_file(file, cx);
        }
    }

    /// The pages of a shared vault come first for somebody who has asked for
    /// them.
    pub(super) fn begins(&mut self, cx: &mut Context<Self>) {
        self.note_held(cx);
        if self.flow.step() == Step::Join {
            self.join(cx);
        }
    }

    /// On from the emergency sheet, with or without one.
    pub fn sheet_done(&mut self, cx: &mut Context<Self>) {
        self.act(cx, FirstStart::sheet_done);
        if self.flow.step() == Step::Over {
            self.shows_the_new_one(cx);
        }
    }

    /// The window closes. A vault that is made by now is what the main window
    /// goes to.
    pub(super) fn closes(&mut self, cx: &App) {
        if self.flow.purpose().is_another() && self.flow.step() == Step::Sheet {
            self.shows_the_new_one(cx);
        }
    }

    /// One that was removed meanwhile stays away: to show it would put it on
    /// the list again.
    fn shows_the_new_one(&mut self, cx: &App) {
        let vault = self.vault_here().filter(|_| !self.was_removed(cx));
        self.to_show = vault.map(Path::to_path_buf);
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
            // Somebody may have taken it off the list.
            self.state
                .update(cx, |state, cx| state.list_behind(copy.clone(), cx));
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
