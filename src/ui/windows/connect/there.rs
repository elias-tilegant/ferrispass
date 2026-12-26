//! From a new copy to a file that is there already, and back.
//!
//! - A copy whose name is taken turns to the file that has it. Once somebody wants a
//!   second copy or another folder, it goes on with the copy.
//! - "It is there already…" leads to the files the account can open. The one that is
//!   chosen is looked into, and whoever goes back from there is where they chose it.
//! - What signs in is the account of the copy. If that has run out, the pages it came
//!   from ask for another sign-in.

use gpui::{AppContext as _, Context, Entity, Window};

use super::{Check, ConnectView, Steps};
use crate::app::FileAt;
use crate::app::connect::copy::{FirstCopy, Page as CopyPage};
use crate::app::connect::there::{Ask, NotThis, Page as TherePage, There};
use crate::app::services::file_there::FileThereService;
use crate::app::services::first_copy::CopyService;
use crate::app::services::join::{Chosen, JoinService};
use crate::app::start::join::{Ask as JoinAsk, Join};
use crate::sync::config::CloudPlace;
use crate::sync::graph::DriveItemHit;
use crate::ui::vm::connect::{self as vm};
use crate::ui::vm::join::place_of_it;

/// The file somebody has pointed to, and the pages they did that on.
pub(super) struct Pointed {
    join: Entity<JoinService>,
    file: DriveItemHit,
}

impl ConnectView {
    /// The new copy that all of this began with.
    pub(super) fn copy(&self) -> Option<&Entity<CopyService>> {
        match &self.steps {
            Steps::Copy(copy) | Steps::There { copy, .. } | Steps::Which(_, copy) => Some(copy),
            Steps::Again(_) | Steps::Elsewhere => None,
        }
    }

    /// The copy and the file there each say when it is about the other one.
    pub(super) fn turns_to_the_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.steps {
            Steps::Copy(copy) => {
                let copy = copy.clone();
                let service = copy.read(cx);
                let name = service.copy().name().to_owned();
                if let Some(at) = service.file_there() {
                    self.looks_at(name, at, None, copy, window, cx);
                }
            }
            Steps::There {
                there,
                copy,
                pointed,
            } => {
                let is_signed_out = there.read(cx).there().page() == TherePage::SignedOut;
                let is_over = copy.read(cx).copy().page() != CopyPage::Taken;
                let copy = copy.clone();
                match pointed {
                    Some(pointed) if is_signed_out => {
                        let join = pointed.join.clone();
                        join.update(cx, |join, cx| {
                            join.act(cx, |join| {
                                join.signed_out();
                                None
                            });
                        });
                        self.chooses_in(join, copy, window, cx);
                    }
                    None if is_signed_out => {
                        copy.update(cx, CopyService::sign_in_has_run_out);
                        self.goes_on_with(copy, window, cx);
                    }
                    None if is_over => self.goes_on_with(copy, window, cx),
                    _ => {}
                }
            }
            Steps::Which(..) | Steps::Again(_) | Steps::Elsewhere => {}
        }
    }

    pub(super) fn goes_on_with(
        &mut self,
        copy: Entity<CopyService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leaves_the_file(cx);
        self._follows = vec![cx.observe_in(&copy, window, |view, _, window, cx| {
            view.follow(window, cx);
        })];
        self.steps = Steps::Copy(copy);
    }

    fn looks_at(
        &mut self,
        name: String,
        at: FileAt,
        pointed: Option<Pointed>,
        copy: Entity<CopyService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (state, vault) = (self.state.clone(), self.vault.clone());
        let is_chosen = pointed.is_some();
        let there = cx.new(|cx| FileThereService::new(state, vault, name, at, is_chosen, cx));
        self.is_there(there, pointed, copy, window, cx);
    }

    pub(super) fn is_there(
        &mut self,
        there: Entity<FileThereService>,
        pointed: Option<Pointed>,
        copy: Entity<CopyService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._follows = vec![
            cx.observe_in(&there, window, |view, _, window, cx| {
                view.follow(window, cx)
            }),
            cx.observe_in(&copy, window, |view, _, window, cx| view.follow(window, cx)),
        ];
        self.steps = Steps::There {
            there,
            copy,
            pointed,
        };
    }

    /// "It is there already…".
    pub(super) fn choose_a_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Steps::Copy(copy) = &self.steps else {
            return;
        };
        let copy = copy.clone();
        if let Some((token, account)) = copy.read(cx).signed_in_as() {
            let state = self.state.clone();
            let join = cx.new(|cx| JoinService::to_choose(state, token, account, cx));
            self.chooses_in(join, copy, window, cx);
        }
    }

    fn chooses_in(
        &mut self,
        join: Entity<JoinService>,
        copy: Entity<CopyService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leaves_the_file(cx);
        self._follows = vec![
            cx.observe_in(&join, window, |view, _, window, cx| view.follow(window, cx)),
            cx.subscribe_in(&join, window, |view, _, chosen: &Chosen, window, cx| {
                view.chosen(chosen.clone(), window, cx);
            }),
        ];
        self.steps = Steps::Which(join, copy);
    }

    pub(super) fn chosen(&mut self, chosen: Chosen, window: &mut Window, cx: &mut Context<Self>) {
        let Steps::Which(join, copy) = &self.steps else {
            return;
        };
        let (join, copy) = (join.clone(), copy.clone());
        let Chosen {
            file,
            token,
            tenant,
        } = chosen;
        let at = FileAt::Microsoft {
            file: Box::new(file.clone()),
            token,
            tenant,
        };
        let name = file.name.clone();
        self.looks_at(name, at, Some(Pointed { join, file }), copy, window, cx);
        self.turn(false, window, cx);
    }

    /// Whatever goes on with the file there is cancelled, as far as that is possible.
    pub(super) fn leaves_the_file(&mut self, cx: &mut Context<Self>) {
        if let Steps::There { there, .. } = &self.steps {
            there.update(cx, FileThereService::cancel);
        }
    }

    /// "Back" from these pages, and "Choose another file". False if they are about
    /// something else.
    pub(super) fn back_from_the_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match &self.steps {
            Steps::There {
                copy,
                pointed: Some(pointed),
                ..
            } => {
                let (join, copy) = (pointed.join.clone(), copy.clone());
                self.chooses_in(join, copy, window, cx);
                true
            }
            Steps::Which(join, copy) => {
                let copy = copy.clone();
                let mut stays = false;
                join.update(cx, |join, cx| {
                    join.act(cx, |join| {
                        stays = join.back_to_the_list();
                        None
                    });
                });
                if !stays {
                    self.goes_on_with(copy, window, cx);
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn there_act(
        &self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut There) -> Option<Ask>,
    ) {
        if let Steps::There { there, .. } = &self.steps {
            there.update(cx, |there, cx| there.act(cx, what));
        }
    }

    pub(super) fn which_act(
        &self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut Join) -> Option<JoinAsk>,
    ) {
        if let Steps::Which(join, _) = &self.steps {
            join.update(cx, |join, cx| {
                join.act(cx, what);
            });
        }
    }

    pub(super) fn is_waiting(&self, cx: &gpui::App) -> bool {
        self.join(cx).is_some_and(Join::is_waiting)
    }

    pub(super) fn is_checking(&self, cx: &gpui::App) -> bool {
        match &self.steps {
            Steps::There { there, .. } => there.read(cx).there().check() == Check::Runs,
            _ => false,
        }
    }

    pub(super) fn join<'a>(&'a self, cx: &'a gpui::App) -> Option<&'a Join> {
        match &self.steps {
            Steps::Which(join, _) => Some(join.read(cx).join()),
            _ => None,
        }
    }

    /// What the page of the file there has to know beside its steps.
    pub(super) fn about_the_file(&self, by_itself: bool, cx: &gpui::App) -> vm::there::Shown {
        let Steps::There {
            there,
            copy,
            pointed,
        } = &self.steps
        else {
            return vm::there::Shown::default();
        };
        let copy: &FirstCopy = copy.read(cx).copy();
        let place = match pointed {
            Some(pointed) => {
                let account = pointed.join.read(cx).join().account();
                account.and_then(|account| place_of_it(&pointed.file, account))
            }
            None => Some(vm::copy::folder(copy)),
        };
        let is_on_a_site = pointed
            .as_ref()
            .is_some_and(|it| CloudPlace::of_address(&it.file.web_url) == CloudPlace::SharePoint);
        let belongs_to = match there.read(cx).there().why_not() {
            Some(NotThis::BelongsTo(vault)) => Some(self.state.read(cx).name_in_the_list(vault)),
            _ => None,
        };
        vm::there::Shown {
            second: copy.second().unwrap_or_default().to_owned(),
            is_outside: copy.is_outside(),
            is_typed: self.fields.has_a_password(cx),
            place,
            is_on_a_site,
            belongs_to,
            by_itself,
        }
    }
}
