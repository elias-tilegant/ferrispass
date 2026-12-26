//! A press means what was on the screen when it began.
//!
//! The vault changes by itself: a sync takes an entry away, another Mac puts
//! one into the trash or switches the trash off. The window draws that with
//! the next frame, and a key or a click that was on its way was meant for the
//! frame before. So there is one way in for whatever uses or changes an entry
//! ([`MainView::means_the_entry`]), one for the two buttons of its page
//! ([`MainView::means_the_buttons`]), one for the large button of the page
//! "Security" ([`MainView::means_the_advice`]), one for the earlier versions
//! ([`MainView::means_the_versions`]), one for the page about a difference
//! ([`MainView::means_the_question`]) with one more for its two answers
//! ([`MainView::means_the_answers`]), and one for ⌘Z
//! ([`MainView::means_the_undo`]). The sidebar and the menus have theirs: for
//! the row something is let go over ([`MainView::means_the_places`]) and for
//! the row of a menu ([`MainView::means_the_menu`]). Each brings the view up
//! to date and then compares what a press would act on with what the last
//! frame showed. When that is not the same, or the frame is too fresh to have
//! been read, the press does nothing.
//!
//! Some keys mean a folder or the entry, by where the keyboard is
//! ([`MainView::the_keys_mean`]). In the sidebar they never mean the entry,
//! whatever stands under the keyboard there.
//!
//! Something else can stand in the place of the list or of the entry. Then
//! nothing means what is behind it, and all of this asks the same two
//! questions first: is the list on the screen
//! ([`MainView::list_is_on_screen`]), and is the page of the model
//! ([`MainView::page_is_on_screen`]).
//!
//! How long a frame has to stand there depends on who changed it. What came
//! by itself waits for [`QUESTION_RESTS`]. What somebody chose, the next row
//! or the first match of a search, takes a press at once: they are waiting for
//! it. Only the buttons that come up under the mouse after a click on one of
//! them wait as well ([`MainView::pressed_with`]): the second half of a double
//! click does not mean them.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, Context, SharedString, Window};

use super::MainView;
use super::decide::Decides;
use super::menu::{MenuKind, Runs};
use crate::ui::vm::main::differences::{TheQuestion, Undecided};
use crate::ui::vm::main::{
    Apart, Does, EntryKey, Notice, Page, SidebarRow, Step, Subject, TheVersions,
};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::vm::security::MainAction;

/// What the last frame showed, and from when on a press means it.
pub(crate) struct Drawn<T> {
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
    pub fn what(&self) -> Option<&T> {
        self.what.as_ref()
    }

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

    /// What is shown stays, and a press means it only a moment after `now`: the
    /// one that is on its way was for something else, which is gone.
    pub fn waits_again(&mut self, now: Instant) {
        self.counts_from = Some(now + QUESTION_RESTS);
    }

    /// Whether a press that began at `at` means `now`, what is there by now.
    pub fn is_meant(&self, now: Option<&T>, at: Instant) -> bool {
        now.is_some()
            && self.what.as_ref() == now
            && self.counts_from.is_some_and(|from| at >= from)
    }
}

/// What the keys and the menu say they do with an entry goes by these. A
/// folder that is on the page counts as one.
/// `PartialEq` and no `Debug`, like the two below: their words name systems.
#[derive(Clone, PartialEq)]
pub(super) struct TheEntry {
    key: EntryKey,
    in_trash: bool,
    starred: bool,
    trash_is_off: bool,
}

/// What the two buttons at the top of a page do, and what they say. With the
/// line above them, whose verb is one more: when it comes or goes, they move.
#[derive(Clone, PartialEq)]
pub(super) struct TheButtons {
    entry: TheEntry,
    undecided: Option<Undecided>,
    /// What the notice in that place says. Its verb goes with it.
    notice: Option<SharedString>,
    main: Option<(Does, SharedString)>,
    second: Option<(Does, SharedString)>,
    /// They are the answers to the question about a production system.
    asks: bool,
    /// They are the answers to the question whether to delete the entry.
    delete: bool,
    /// How much goes with a folder, which the question says.
    holds: Option<SharedString>,
}

/// The two answers to a question, and whether they led to the rest of its page
/// in that frame. They have to stand there for a moment as answers.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct TheAnswers {
    question: TheQuestion,
    lead_on: bool,
}

/// The open menu: what it is about and what its rows do.
#[derive(Clone, PartialEq)]
pub(super) struct TheMenu {
    kind: MenuKind,
    about: Option<Subject>,
    /// The entry on the page, when it is about that.
    entry: Option<EntryKey>,
    /// With what they say, and the check mark: the first command of an entry,
    /// the one for its notice and the last one of a folder mean something else
    /// when the vault changes.
    rows: Vec<(Runs, SharedString, Option<bool>)>,
}

/// What a key means that is there for a folder and for an entry.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum TheKeys {
    /// The entry on the page.
    Entry,
    /// This folder: the keyboard is on it in the sidebar, or its menu is open.
    Folder(SharedString),
    /// Something else in the sidebar, which such a key does nothing to.
    Place,
    /// A row that nobody can have read yet, or a menu that a sync has just
    /// closed.
    Nothing,
}

/// What the large button of "Security" and "When someone leaves" does, and
/// Return in their list.
#[derive(Clone, PartialEq)]
pub(super) struct TheAdvice {
    /// The entry that is shown. The overview has none.
    entry: Option<TheEntry>,
    does: MainAction,
}

/// The rows of the sidebar, in their order. They are the same when they stand
/// for the same, whatever else is new about them. As long as the model has not
/// built them again nobody has to look at each.
#[derive(Clone)]
pub(super) struct ThePlaces(Rc<[SidebarRow]>);

impl PartialEq for ThePlaces {
    fn eq(&self, other: &Self) -> bool {
        let (mine, theirs) = (self.0.iter(), other.0.iter());
        Rc::ptr_eq(&self.0, &other.0) || mine.map(|row| &row.item).eq(theirs.map(|row| &row.item))
    }
}

/// How long the next frame has to stand on the screen before a press means
/// what is new in it.
#[derive(Clone, Copy, Default)]
pub(super) struct Rests {
    pub entry: Duration,
    pub buttons: Duration,
    pub advice: Duration,
    pub versions: Duration,
    pub question: Duration,
    pub undo: Duration,
    pub places: Duration,
}

impl Rests {
    /// A button was clicked, and others can be under the mouse now.
    pub fn for_the_mouse(&mut self) {
        (self.buttons, self.advice) = (QUESTION_RESTS, QUESTION_RESTS);
    }

    /// The same when a whole page has come up under it.
    pub fn for_another_page(&mut self) {
        self.for_the_mouse();
        (self.entry, self.versions) = (QUESTION_RESTS, QUESTION_RESTS);
        self.question = QUESTION_RESTS;
    }
}

/// What there was when the view was last brought up to date.
#[derive(Default)]
pub(super) struct Noticed {
    entry: Option<TheEntry>,
    buttons: Option<TheButtons>,
    advice: Option<TheAdvice>,
    versions: Option<TheVersions>,
    question: Option<TheQuestion>,
    undo: Option<Step>,
    places: Option<ThePlaces>,
    pub rests: Rests,
    /// A click on a button picked an entry of another vault, which is about to
    /// be shown.
    pub clicked: bool,
}

impl MainView {
    /// Whether the list is where it belongs. The page about a version has its
    /// place, and that of the entry.
    pub(super) fn list_is_on_screen(&self) -> bool {
        !self.shows_news()
    }

    /// Whether the page of the model is ([`MainWindowVm::page`]): the entry, or
    /// what stands there without one. Whatever else takes that place says so
    /// here. The form is one of them, and its verbs have a way of their own
    /// (`edit/answer.rs`): what is in it is not what is saved.
    ///
    /// [`MainWindowVm::page`]: crate::ui::vm::main::MainWindowVm::page
    pub(super) fn page_is_on_screen(&self) -> bool {
        self.list_is_on_screen() && !self.is_editing()
    }

    /// The entry on the screen, or the folder. The keys, the menus and the menu
    /// bar all go by this.
    pub(super) fn the_entry(&self) -> Option<TheEntry> {
        if !self.page_is_on_screen() {
            return None;
        }
        let (key, in_trash, starred) = match self.vm.page()? {
            Page::Entry(page) => (&page.key, page.in_trash, page.starred),
            Page::Folder(page) => (&page.key, page.in_trash, false),
            _ => return None,
        };
        Some(TheEntry {
            key: key.clone(),
            in_trash,
            starred,
            trash_is_off: self.vm.trash_is_off(),
        })
    }

    /// The page of the versions, unless a new entry or the page about a version
    /// has its place.
    pub(super) fn the_versions(&self) -> Option<TheVersions> {
        self.vm.the_versions().filter(|_| self.page_is_on_screen())
    }

    pub(super) fn the_buttons(&self) -> Option<TheButtons> {
        let entry = self.the_entry()?;
        let page = self.vm.page()?;
        let (main, second) = match page.entry() {
            Some(page) => (page.action.as_ref(), page.second.as_ref()),
            None => (None, None),
        };
        let undecided = page.entry().and_then(|page| page.undecided.clone());
        let notice = page.entry().and_then(|page| page.notice);
        Some(TheButtons {
            undecided,
            notice: notice.map(Notice::text),
            main: main.map(|action| (action.does, action.label.clone())),
            second: second.map(|action| (action.does, action.label.clone())),
            asks: self.vm.asks(),
            delete: self.asks_to_delete(&entry.key),
            holds: page.folder().map(|folder| folder.holds.words()),
            entry,
        })
    }

    /// A question has its answers where that button is.
    pub(super) fn the_advice(&self) -> Option<TheAdvice> {
        if self.vm.asks() || self.deleting.is_some() || !self.page_is_on_screen() {
            return None;
        }
        Some(TheAdvice {
            entry: self.the_entry(),
            does: self.advised()?,
        })
    }

    /// The difference the page asks about.
    pub(super) fn the_question(&self) -> Option<TheQuestion> {
        self.vm.the_question().filter(|_| self.page_is_on_screen())
    }

    /// The answers to it, as `decides` has seen the page so far.
    pub(super) fn the_answers(&self, decides: &Decides) -> Option<TheAnswers> {
        let page = self.vm.difference();
        Some(TheAnswers {
            question: self.the_question()?,
            lead_on: page.is_some_and(|page| decides.lead_on(page)),
        })
    }

    /// What ⌘Z takes back. The head of the list says it.
    pub(super) fn the_undo(&self, cx: &App) -> Option<Step> {
        if !self.list_is_on_screen() {
            return None;
        }
        let now = cx.background_executor().now();
        self.vm.undo_step(now).cloned()
    }

    pub(super) fn the_places(&self) -> Option<ThePlaces> {
        Some(ThePlaces(Rc::clone(&self.vm.sidebar()?.rows)))
    }

    fn the_menu(&self) -> Option<TheMenu> {
        let kind = self.menu?.kind;
        let about = self.row_menu.as_ref().map(|menu| menu.about.clone());
        let of_the_page = kind == MenuKind::Entry || about == Some(Subject::Shown);
        Some(TheMenu {
            kind,
            about,
            entry: self.shown().filter(|_| of_the_page).cloned(),
            rows: self
                .menu_rows(kind)
                .into_iter()
                .map(|row| (row.runs, row.label, row.chosen))
                .collect(),
        })
    }

    /// The window is drawn, with its menu if one is open. Nobody does anything
    /// else meanwhile, so one that has other rows than in the last frame got
    /// them by itself.
    pub(super) fn menu_is_drawn(&mut self, cx: &App) {
        let menu = self.the_menu();
        let is_the_same = match (&self.shown_menu.what, &menu) {
            (Some(was), Some(is)) => {
                (was.kind, &was.about, &was.entry) == (is.kind, &is.about, &is.entry)
            }
            _ => false,
        };
        let rests = if is_the_same {
            QUESTION_RESTS
        } else {
            Duration::ZERO
        };
        self.shown_menu
            .shows(menu, rests, cx.background_executor().now());
    }

    /// The page of a vault without an entry has no list that offers to take
    /// something back. ⌘Z does it there too: somebody may just have deleted
    /// the last one.
    pub(super) fn undo_is_there_without_a_list(&mut self, cx: &mut Context<Self>) {
        if self.starts() && !self.covered {
            let (undo, rests) = (self.the_undo(cx), self.noticed.rests.undo);
            let now = cx.background_executor().now();
            self.list_pane
                .update(cx, |list, _| list.shown_undo.shows(undo, rests, now));
        }
    }

    /// The view is up to date. Finds what is new since the last time and how
    /// long that has to stand on the screen. `by_hand`: somebody has just done
    /// something here that led to it.
    pub(super) fn notice(&mut self, by_hand: bool, cx: &mut Context<Self>) {
        let (entry, buttons, undo) = (self.the_entry(), self.the_buttons(), self.the_undo(cx));
        let places = self.the_places();
        let (advice, versions) = (self.the_advice(), self.the_versions());
        let question = self.the_question();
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
        if before.advice != advice {
            before.rests.advice = rests(by_hand);
            page = true;
        }
        if before.versions != versions {
            before.rests.versions = rests(by_hand);
            page = true;
        }
        if before.question != question {
            before.rests.question = rests(by_hand);
            page = true;
        }
        if before.undo != undo {
            before.rests.undo = rests(by_hand);
            self.list_pane.update(cx, |_, cx| cx.notify());
        }
        if before.places != places {
            before.rests.places = rests(by_hand);
        }
        (before.entry, before.buttons) = (entry, buttons);
        (before.undo, before.places) = (undo, places);
        (before.advice, before.versions) = (advice, versions);
        before.question = question;
        if page {
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
    }

    /// Whether an entry can be seen: a dialog can lie over the window, also
    /// one that this view has not heard of yet, and the lock screen fades over
    /// the vault that has just opened.
    pub(super) fn sees_the_vault(&self, cx: &App) -> bool {
        self.session.is_some() && !self.is_covered(cx) && !(self.host.veiled)(cx)
    }

    /// Whether a dialog lies over the window, also one that opened after the
    /// last frame.
    pub(super) fn is_covered(&self, cx: &App) -> bool {
        self.covered || self.state.read(cx).overlay().lies_over_the_new_window()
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

    /// Whether a key about an entry has none here and says so. The form, the
    /// earlier versions, a folder, a difference and the page about a version are
    /// about something else. In a vault without an entry there is none to select, and
    /// when someone leaves, the first thing to choose is a day. Once there is
    /// one, that page has entries to select like any other.
    pub(super) fn wants_an_entry(&self) -> bool {
        let hidden = self.is_editing() || self.shows_news();
        !hidden
            && match self.vm.page() {
                Some(
                    Page::NothingSelected(_)
                    | Page::NoFavorites
                    | Page::EmptyPlace(_)
                    | Page::NoMatch(_),
                ) => true,
                Some(Page::Apart) => match self.vm.apart() {
                    Some(Apart::Security) => true,
                    Some(Apart::Leaving(_)) => self
                        .vm
                        .leaving()
                        .is_some_and(|page| page.day.chosen.is_some() && !page.groups.is_empty()),
                    Some(Apart::Differences(_)) | None => false,
                },
                Some(Page::Entry(_) | Page::Versions(_) | Page::Folder(_) | Page::NewVault)
                | None => false,
            }
    }

    /// The way in for that sentence, by a press that began at `at`: somebody
    /// could see that there is no entry. The view is up to date.
    pub(super) fn means_no_entry(&self, at: Instant, cx: &App) -> bool {
        let drawn = &self.page_pane.read(cx).shown_no_entry;
        let is_there = self.wants_an_entry().then_some(&());
        self.sees_the_vault(cx) && drawn.is_meant(is_there, at)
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

    /// The way in for the large button of "Security" and "When someone leaves",
    /// and for Return in their list. Says what the button does.
    pub(super) fn means_the_advice(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<MainAction> {
        self.catch_up(window, cx);
        let advice = self.the_advice()?;
        let drawn = &self.page_pane.read(cx).shown_advice;
        (self.sees_the_vault(cx) && drawn.is_meant(Some(&advice), at)).then_some(advice.does)
    }

    /// The way in for the buttons on the pages with the earlier versions.
    pub(super) fn means_the_versions(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.catch_up(window, cx);
        let drawn = &self.page_pane.read(cx).shown_versions;
        self.sees_the_vault(cx) && drawn.is_meant(self.the_versions().as_ref(), at)
    }

    /// The way in for the page about a difference and for its keys, apart from
    /// the answers.
    pub(super) fn means_the_question(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.catch_up(window, cx);
        let drawn = &self.page_pane.read(cx).shown_question;
        self.sees_the_vault(cx) && drawn.is_meant(self.the_question().as_ref(), at)
    }

    /// The way in for the two answers. Nobody has read a question that has just
    /// come up, whoever brought it up.
    pub(super) fn means_the_answers(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.catch_up(window, cx);
        let pane = self.page_pane.read(cx);
        let answers = self.the_answers(&pane.decides);
        self.sees_the_vault(cx) && pane.shown_answers.is_meant(answers.as_ref(), at)
    }

    /// The way in for ⌘Z, and for the verb in the head of the list.
    pub(super) fn means_the_undo(
        &mut self,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Step> {
        self.catch_up(window, cx);
        let undo = self.the_undo(cx)?;
        let drawn = &self.list_pane.read(cx).shown_undo;
        (self.sees_the_vault(cx) && drawn.is_meant(Some(&undo), at)).then_some(undo)
    }

    /// The way in for the keys that mean a folder or the entry: delete, edit,
    /// new. A sync moves the rows of the sidebar, and not the keyboard, so a
    /// row has to be the one that somebody could read there. It is asked
    /// before an open menu is closed, since that shows such keys as well.
    pub(super) fn the_keys_mean(&mut self, window: &mut Window, cx: &mut Context<Self>) -> TheKeys {
        self.catch_up(window, cx);
        let now = cx.background_executor().now();
        let at = self.keys_are_at(window, cx);
        let was_read = if self.row_menu.is_some() {
            at == TheKeys::Entry || self.means_the_menu(MenuKind::Row, now, window, cx)
        } else if self.keys_wait.is_some_and(|until| now < until) {
            false
        } else if at == TheKeys::Entry {
            true
        } else {
            let pane = self.sidebar_pane.read(cx);
            let item = self.item_at_the_keys(pane, window);
            let is_meant = |item| pane.shown_item.is_meant(Some(item), now);
            item.is_none_or(|item| self.sees_the_vault(cx) && is_meant(item))
        };
        if was_read { at } else { TheKeys::Nothing }
    }

    /// The same without asking whether anybody can have read it: what a key is
    /// about where the keyboard is in this frame. Never [`TheKeys::Nothing`].
    pub(super) fn keys_are_at(&self, window: &Window, cx: &App) -> TheKeys {
        let folder = match &self.row_menu {
            Some(menu) => match &menu.about {
                Subject::Shown => return TheKeys::Entry,
                Subject::Folder(folder) => Some(folder.clone()),
                Subject::Vault(_) | Subject::NewVault | Subject::Accounts => None,
            },
            None => {
                // The last frame does not have a head yet that only now gets the
                // keyboard, and what is around it is asked of that frame.
                let on_a_row = self.keys_at(self.sidebar_pane.read(cx), window).is_some();
                if !on_a_row && !self.in_the_sidebar(window) {
                    return TheKeys::Entry;
                }
                self.folder_at_the_keys(window, cx)
            }
        };
        folder.map_or(TheKeys::Place, TheKeys::Folder)
    }

    /// The way in for what is let go over a row of the sidebar now: whether
    /// the rows have not moved under the pointer.
    pub(super) fn means_the_places(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.catch_up(window, cx);
        let now = cx.background_executor().now();
        let drawn = &self.sidebar_pane.read(cx).shown_places;
        self.sees_the_vault(cx) && drawn.is_meant(self.the_places().as_ref(), now)
    }

    /// The way in for the rows of the menu `kind`. When it is about the entry
    /// on the page, that has to be the one that was there.
    pub(super) fn means_the_menu(
        &mut self,
        kind: MenuKind,
        at: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.catch_up(window, cx);
        let Some(menu) = self.the_menu().filter(|menu| menu.kind == kind) else {
            return false;
        };
        self.shown_menu.is_meant(Some(&menu), at)
            && match menu.entry {
                Some(_) => self.means_the_entry(at, window, cx),
                None => self.sees_the_vault(cx),
            }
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
