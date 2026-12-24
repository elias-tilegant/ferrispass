//! A press means what was on the screen when it began.
//!
//! The vault changes by itself: a sync takes an entry away, another Mac puts
//! one into the trash or switches the trash off. The window draws that with
//! the next frame, and a key or a click that was on its way was meant for the
//! frame before. So there is one way in for whatever uses or changes an entry
//! ([`MainView::means_the_entry`]), one for the two buttons of its page
//! ([`MainView::means_the_buttons`]), and one for ⌘Z
//! ([`MainView::means_the_undo`]). Each brings the view up to date and then
//! compares what a press would act on with what the last frame showed. When
//! that is not the same, or the frame is too fresh to have been read, the
//! press does nothing.
//!
//! How long a frame has to stand there depends on who changed it. What came
//! by itself waits for [`QUESTION_RESTS`]. What somebody chose, the next row
//! or the first match of a search, takes a press at once: they are waiting for
//! it. Only the buttons that come up under the mouse after a click on one of
//! them wait as well ([`MainView::pressed_with`]): the second half of a double
//! click does not mean them.

use std::time::{Duration, Instant};

use gpui::{App, Context, SharedString, Window};

use super::MainView;
use crate::ui::vm::main::{Does, EntryKey, Page};
use crate::ui::vm::question::QUESTION_RESTS;

/// What the last frame showed, and from when on a press means it.
pub(super) struct Drawn<T> {
    what: Option<T>,
    counts_from: Option<Instant>,
}

impl<T> Default for Drawn<T> {
    fn default() -> Self {
        Self {
            what: None,
            counts_from: None,
        }
    }
}

impl<T: PartialEq> Drawn<T> {
    /// A frame with `what` is drawn at `now`. When it is not what the frame
    /// before showed, a press means it only once `rests` is over.
    pub fn shows(&mut self, what: Option<T>, rests: Duration, now: Instant) {
        if self.what != what {
            *self = Self {
                what,
                counts_from: Some(now + rests),
            };
        }
    }

    /// Whether a press that began at `at` means `now`, what is there by now.
    pub fn is_meant(&self, now: Option<&T>, at: Instant) -> bool {
        now.is_some()
            && self.what.as_ref() == now
            && self.counts_from.is_some_and(|from| at >= from)
    }
}

/// What the keys and the menu say they do with an entry goes by these.
/// `PartialEq` and no `Debug`, like the two below: their words name systems.
#[derive(Clone, PartialEq)]
pub(super) struct TheEntry {
    key: EntryKey,
    in_trash: bool,
    starred: bool,
    trash_is_off: bool,
}

/// What the two buttons at the top of a page do, and what they say.
#[derive(Clone, PartialEq)]
pub(super) struct TheButtons {
    entry: TheEntry,
    main: Option<(Does, SharedString)>,
    second: Option<(Does, SharedString)>,
    /// They are the answers to the question about a production system.
    asks: bool,
    /// They are the answers to the question whether to delete the entry.
    delete: bool,
}

/// How long the next frame has to stand on the screen before a press means
/// what is new in it.
#[derive(Clone, Copy, Default)]
pub(super) struct Rests {
    pub entry: Duration,
    pub buttons: Duration,
    pub undo: Duration,
}

/// What there was when the view was last brought up to date.
#[derive(Default)]
pub(super) struct Noticed {
    entry: Option<TheEntry>,
    buttons: Option<TheButtons>,
    undo: Option<EntryKey>,
    pub rests: Rests,
}

impl MainView {
    /// The entry on the page. While one is edited there is none: what is in the
    /// form is not what is saved.
    pub(super) fn the_entry(&self) -> Option<TheEntry> {
        if self.is_editing() {
            return None;
        }
        let page = self.vm.page().and_then(Page::entry)?;
        Some(TheEntry {
            key: page.key.clone(),
            in_trash: page.in_trash,
            starred: page.starred,
            trash_is_off: self.vm.trash_is_off(),
        })
    }

    pub(super) fn the_buttons(&self) -> Option<TheButtons> {
        let page = self.vm.page().and_then(Page::entry)?;
        let main = page.action.as_ref();
        let second = page.second.as_ref();
        Some(TheButtons {
            entry: self.the_entry()?,
            main: main.map(|action| (action.does, action.label.clone())),
            second: second.map(|action| (action.does, action.label.clone())),
            asks: self.vm.asks(),
            delete: self.asks_to_delete(&page.key),
        })
    }

    /// The entry ⌘Z takes back.
    pub(super) fn the_undo(&self, cx: &App) -> Option<EntryKey> {
        let now = cx.background_executor().now();
        self.vm.undoable(now).cloned()
    }

    /// The view is up to date. Finds what is new since the last time and how
    /// long that has to stand on the screen. `by_hand`: somebody has just done
    /// something here that led to it.
    pub(super) fn notice(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        let (entry, buttons, undo) = (self.the_entry(), self.the_buttons(), self.the_undo(cx));
        let before = &mut self.noticed;
        let rests = |at_once| {
            if at_once {
                Duration::ZERO
            } else {
                QUESTION_RESTS
            }
        };
        let mut page = false;
        if before.entry != entry {
            before.rests.entry = rests(by_hand);
            page = true;
        }
        if before.buttons != buttons {
            before.rests.buttons = rests(by_hand);
            page = true;
        }
        if before.undo != undo {
            before.rests.undo = rests(by_hand);
            self.list_pane.update(cx, |_, cx| cx.notify());
        }
        (before.entry, before.buttons, before.undo) = (entry, buttons, undo);
        if page {
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
    }

    /// Whether an entry can be seen: a dialog can lie over the window, also
    /// one that this view has not heard of yet, and the lock screen fades over
    /// the vault that has just opened.
    fn sees_the_vault(&self, cx: &App) -> bool {
        let covered = self.covered || self.state.read(cx).overlay().is_active();
        self.session.is_some() && !covered && !(self.host.veiled)(cx)
    }

    /// The way in for whatever uses or changes the entry that is shown, by a
    /// press that began at `at`.
    pub(super) fn means_the_entry(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.catch_up(window, cx);
        let drawn = &self.page_pane.read(cx).shown_entry;
        self.sees_the_vault(cx) && drawn.is_meant(self.the_entry().as_ref(), at)
    }

    /// The way in for the two buttons at the top of a page, and for Return in
    /// the list, which presses the large one.
    pub(super) fn means_the_buttons(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.catch_up(window, cx);
        let drawn = &self.page_pane.read(cx).shown_buttons;
        self.sees_the_vault(cx) && drawn.is_meant(self.the_buttons().as_ref(), at)
    }

    /// The way in for ⌘Z, and for the verb in the head of the list.
    pub(super) fn means_the_undo(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<EntryKey> {
        self.catch_up(window, cx);
        let undo = self.the_undo(cx)?;
        let drawn = &self.list_pane.read(cx).shown_undo;
        (self.sees_the_vault(cx) && drawn.is_meant(Some(&undo), at)).then_some(undo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_means_what_has_stood_on_the_screen() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let rests = Duration::from_millis(300);
        let mut drawn = Drawn::default();
        assert!(!drawn.is_meant(Some(&"one"), at(0)), "nothing is drawn");
        drawn.shows(Some("one"), Duration::ZERO, at(100));
        assert!(!drawn.is_meant(Some(&"one"), at(99)), "began before it");
        assert!(drawn.is_meant(Some(&"one"), at(100)));
        assert!(
            !drawn.is_meant(Some(&"two"), at(100)),
            "it is another by now"
        );
        drawn.shows(Some("two"), rests, at(200));
        assert!(!drawn.is_meant(Some(&"one"), at(900)));
        drawn.shows(Some("two"), rests, at(400));
        assert!(!drawn.is_meant(Some(&"two"), at(499)));
        assert!(
            drawn.is_meant(Some(&"two"), at(500)),
            "the first frame counts"
        );
        drawn.shows(None, rests, at(600));
        assert!(!drawn.is_meant(None, at(2000)), "nothing is never meant");
    }
}
