//! A vault from iCloud Drive beside the main window: a copy comes to this Mac,
//! the page asks for its password, and the main window goes to it. That window
//! stays as it is until then.

use std::path::{Path, PathBuf};

use gpui::Context;

use super::FirstStartService;
use super::lock_screen::Beside;
use crate::app::start::flow::{FirstStart, Step, is_keepass};
use crate::app::start::purpose::{Purpose, Way};
use crate::app::state::Fetched;

impl FirstStartService {
    /// Goes for `file`, also in the place of one that is on its way or waits
    /// for its password. Pages for something else stay, and then this is false.
    pub fn fetch(&mut self, file: PathBuf, cx: &mut Context<Self>) -> bool {
        let is_for_a_file = self.flow.purpose() == Purpose::Another(Way::File);
        if !is_for_a_file || self.flow.step() == Step::Over {
            return false;
        }
        self.round += 1;
        let round = self.round;
        self.is_about(None, cx);
        self.beside = None;
        self.act(cx, |flow| flow.fetches(&file));
        let copies = self.flow.folders().on_this_mac();
        let (copy, fetching, fetched) = self.state.update(cx, |state, cx| {
            state.fetch_from_icloud_beside(file, &copies, cx)
        });
        self.is_about(Some(copy.clone()), cx);
        self.beside = Some(Beside::on_its_way(&copy, fetching));
        cx.spawn(async move |service, cx| {
            let fetched = fetched.await;
            let _ = service.update(cx, |service, cx| {
                if service.round == round && service.flow.step() == Step::Unlock {
                    service.came(fetched, cx);
                }
            });
        })
        .detach();
        true
    }

    fn came(&mut self, fetched: Fetched, cx: &mut Context<Self>) {
        match (fetched, &mut self.beside) {
            (Fetched::Here, Some(beside)) => {
                beside.arrived();
                cx.notify();
            }
            _ => {
                self.is_about(None, cx);
                self.act(cx, FirstStart::not_fetched);
            }
        }
    }

    /// Another file on the page that says that one did not come. False if
    /// `file` is for the main window, as it is on every other page.
    pub(super) fn takes_another(&mut self, file: &Path, cx: &mut Context<Self>) -> bool {
        let is_for_a_file = self.flow.purpose() == Purpose::Another(Way::File);
        if !is_for_a_file || self.flow.step() != Step::Open {
            return false;
        }
        if !is_keepass(file) {
            self.act(cx, |flow| flow.is_no_vault(file));
        } else if let Some(vault) = self.state.read(cx).opens_through(file) {
            self.state
                .update(cx, |state, cx| state.list_behind(vault.clone(), cx));
            self.goes_on_with(vault, cx);
        } else {
            self.fetch(file.to_path_buf(), cx);
        }
        true
    }
}
