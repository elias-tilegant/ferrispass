//! The page about a version, in the place of the list and the entry.
//!
//! It is a page to read, so it changes nothing of what was there: the place,
//! the entry, the search and how far each is scrolled stay, and "Back" shows
//! them again. Meanwhile nobody sees an entry, and no key means one
//! (`on_screen.rs`). Whatever leads to something in the vault closes the page
//! first: a place in the sidebar, a link, a new entry, the search, and a word
//! in the head of the list. The form of an entry and this page are never there
//! together: the page is one of the ways out of the form, and a form that
//! begins takes the page away.
//!
//! The page itself is in `windows/news.rs`. Without an open vault the window
//! has no such view, and the shell shows the page alone.

use std::rc::Rc;

use gpui::{App, ClickEvent, Context, Entity, FocusHandle, Window, px};

use super::MainView;
use super::on_screen::Drawn;
use crate::news::About;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{EntryShape, entry_width, sidebar_width};
use crate::ui::vm::main::Zone;
use crate::ui::windows::news::{Host, NewsPane};
use crate::update::UpdateStatus;

/// The page while it is open.
pub(super) struct Opened {
    pub pane: Entity<NewsPane>,
    /// Where the keyboard was before.
    pub came_from: Option<FocusHandle>,
}

impl MainView {
    /// Shows the page, and nothing while a dialog lies over the window. This is
    /// the one way in. The form of an entry asks first what is to become of
    /// what is not saved.
    pub(crate) fn open_news(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        // Withdrawn since somebody asked. Then nothing here changes.
        let is_there = NewsPane::has_something_to_say(&about, self.state.read(cx));
        if self.session.is_none() || self.is_covered(cx) || !is_there {
            return;
        }
        if !self.is_editing() {
            return self.show_news(about, window, cx);
        }
        let shows = |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            // It can be withdrawn while somebody reads the question.
            main.back_to_reading(window, cx);
            main.show_news(about, window, cx);
        };
        self.leave_then(shows, window, cx);
    }

    fn show_news(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.whats_new.as_ref();
        if open.is_some_and(|open| open.pane.read(cx).is_about(&about)) {
            return self.focus_list(window, cx);
        }
        let host = Host {
            alone: false,
            shape: {
                let main = cx.weak_entity();
                Rc::new(move |window, cx| {
                    let main = main.upgrade()?;
                    Some(main.read(cx).shape_of_news(window, cx))
                })
            },
            covered: {
                let state = self.state.clone();
                Rc::new(move |cx| state.read(cx).overlay().lies_over_the_new_window())
            },
            back: {
                let main = cx.weak_entity();
                Rc::new(move |window, cx| {
                    let _ = main.update(cx, |main, cx| main.close_news(window, cx));
                })
            },
            security: {
                let main = cx.weak_entity();
                Rc::new(move |window, cx| {
                    let _ = main.update(cx, |main, cx| {
                        main.open_security(window, cx);
                        main.focus_list(window, cx);
                    });
                })
            },
        };
        let Some(pane) = NewsPane::new(self.state.clone(), about, host, window, cx) else {
            return;
        };
        self.put_away(window, cx);
        // From one page to the other the keyboard keeps its way back.
        let came_from = match self.leave_news(cx) {
            Some(open) => open.came_from,
            None => self.comes_from(window, cx),
        };
        self.hide_secrets(cx);
        self.end_the_question(None, cx);
        self.vm.answer_no();
        self.whats_new = Some(Opened { pane, came_from });
        self.settle(window, cx);
        self.draw_all(cx);
        self.focus_list(window, cx);
    }

    /// The page about an update that could not be installed: why, and what to
    /// do about it.
    pub(super) fn open_what_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let info = match self.state.read(cx).update_status() {
            UpdateStatus::InstallFailed { info, .. } => info.clone(),
            _ => return,
        };
        self.open_news(About::Update(Box::new(info)), window, cx);
    }

    /// The page has the room of the list as well, and stands in the middle.
    fn shape_of_news(&self, window: &Window, cx: &App) -> EntryShape {
        let width = window.viewport_size().width;
        let text_size = px(cx.ds().text_size);
        let sidebar = self.has_sidebar().then(|| sidebar_width(width, text_size));
        EntryShape::in_the_middle(entry_width(width, px(0.), sidebar), text_size)
    }

    pub(super) fn shows_news(&self) -> bool {
        self.whats_new.is_some()
    }

    /// "Back", and Escape: what was there before is there again.
    pub(super) fn close_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.leave_news(cx) {
            self.give_back(open.came_from.as_ref(), window, cx);
        }
    }

    /// Takes the page away, for whatever shows in its place now. This is the one
    /// way out, and there is nothing left to do after it: the model knows that
    /// the line in the sidebar is one to press again, and that what was behind
    /// the page is there because of something somebody did.
    pub(super) fn leave_news(&mut self, cx: &mut Context<Self>) -> Option<Opened> {
        let open = self.whats_new.take()?;
        open.pane.update(cx, |pane, cx| pane.left(cx));
        // The next press means what the next frame shows.
        self.page_pane.update(cx, |page, _| {
            page.shown_entry = Drawn::default();
            page.shown_buttons = Drawn::default();
            page.shown_advice = Drawn::default();
            page.shown_versions = Drawn::default();
            page.shown_no_entry = Drawn::default();
        });
        self.list_pane
            .update(cx, |list, _| list.shown_undo = Drawn::default());
        self.vm.offers(None);
        self.vm.refresh(self.state.read(cx), &Self::surroundings());
        self.notice(true, cx);
        self.draw_all(cx);
        Some(open)
    }

    /// The × of the line "New in version 1.0". The row below it has the
    /// keyboard then, if that was on the ×.
    pub(super) fn hide_the_line(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .update(cx, |state, cx| state.hide_the_greeting(cx));
        if !self.leaves_the_line(click, window, cx) {
            self.back_to_the_list(click, window, cx);
        }
    }

    /// A press on the line or on its ×. With the keyboard it goes on from the
    /// row below, also when somebody comes back from the page: the line is gone
    /// then, or it is another one. Says whether it was the keyboard.
    pub(super) fn leaves_the_line(
        &self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let by_key = matches!(click, ClickEvent::Keyboard(_));
        if by_key {
            window.focus(&self.zone_focus[Zone::Foot as usize], cx);
        }
        by_key
    }
}
