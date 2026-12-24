//! The main window in its new shape, behind a switch (`switch.rs`).
//!
//! ```text
//! AppShell                 the window's root: overlays, dialogs, old screens
//!   MainView               the model, the commands, the focus
//!     SidebarPane          the places and the vaults
//!     ListPane             search, copy thread, head of the list
//!     RowsPane             the rows under it, a virtual list
//!     PagePane             the entry, its editor, or what stands there
//!                          without one
//! ```
//!
//! What is shown is worked out in `ui::vm::main`, what it looks like in
//! `ui::ds::components::main_window`. This module puts the two together and
//! runs what people do.
//!
//! The rules it keeps, which its tests hold:
//!
//! 1. There is one selection people see, the model's. The old one in
//!    `AppState` follows it: a command that still runs in the old window's
//!    code takes the entry over first (`commands.rs`), or it would act on
//!    another one.
//! 2. A secret is read while a frame is drawn or a copy is made, and dropped.
//!    None is in this view, in the model, in an id or in a name. Only while a
//!    secret shows and VoiceOver runs does the tree have its value.
//! 3. Every copy goes through `ClipboardService::write_secret`, with the time
//!    from the settings.
//! 4. What was shown is hidden again when its time is up, on another entry,
//!    when a dialog opens over the window, when another app comes to the
//!    front, and when the vault locks. A lock also forgets the search.
//! 5. A tick of the copy thread, of a one-time code or of Ferris draws the
//!    pane it is in. The rows and the sidebar are drawn when they change.
//!    The panes are cached for that, unless assistive technology runs: a
//!    pane that is taken from the cache writes no node into its tree. They
//!    stand side by side and never in one another, since GPUI draws every
//!    cached view inside one that is drawn.
//! 6. The view never asks the shell for anything while it draws. The shell
//!    draws it, so it is not free then. What the view needs of it comes in as
//!    functions ([`Host`]), which run on a press.
//! 7. A question is about the entry that is shown. When another one takes
//!    its place, by whatever way, the question goes, and an answer that was
//!    on its way does nothing ([`MainView::settle`]).
//! 8. While an entry is edited, whatever leads away from it goes through
//!    [`MainView::leave_then`], which asks before anything typed is lost
//!    (`edit/`).
//! 9. A press means what was on the screen when it began. Whatever uses or
//!    changes an entry goes through one way in, which compares the two
//!    (`on_screen.rs`).

mod commands;
mod copy;
mod edit;
mod empty;
mod entry;
mod list;
mod menu;
mod on_screen;
mod sidebar;
mod sign_in;
mod switch;
#[cfg(test)]
pub(crate) mod tests;
mod title;

pub use commands::commands;
pub use switch::new_main_window;
pub use title::{LEAST_SIZE, STRIP, moves_the_window, titlebar};

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, ClickEvent, Context, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point,
    Render, SharedString, StyleRefinement, Styled as _, Subscription, Task, WeakEntity, Window,
    div, px,
};
use gpui_component::input::{InputEvent, InputState};

use crate::app::AppState;
use crate::app::read::SnapshotId;
use crate::app::services::clipboard::{ClipboardEvent, ClipboardService};
use crate::app::services::copy_clock::CopyClock;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    ListHead, ListZone, WindowGround, list_width, sidebar_width,
};
use crate::ui::ds::components::{FirstStar, after_the_caret};
use crate::ui::ds::typography::u;
use crate::ui::vm::main::{
    DetailVm, EntryKey, ListKind, ListVm, MainWindowVm, Page, Place, Refreshed, SapGui,
    Surroundings,
};
use crate::ui::vm::question::Question;

use super::press::{Began, Presses};
use copy::{Copied, Face, WaitingCode};
use edit::Editor;
use list::{ListPane, RowsPane};
use menu::OpenMenu;
use on_screen::Noticed;
use sidebar::SidebarPane;

/// How long somebody has to pause while typing before the result of the
/// search is a result: VoiceOver says how many there are, and Ferris turns
/// up on the page without a match.
const TYPING_RESTS: Duration = Duration::from_millis(400);

/// A function of the shell that takes a click.
type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A function of the shell that shows the vault at a path.
type OpenVault = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

/// Asks for files, and has the paths of those that were chosen.
type ChooseFiles = Rc<dyn Fn(&mut Window, &mut App) -> Task<Vec<PathBuf>>>;

/// What the window around the view does for it.
#[derive(Clone)]
pub struct Host {
    /// Locks everything. It gets the click, so that Ferris can ride down on
    /// the lid of the chest that was pressed.
    pub lock: OnClick,
    /// Shows another vault: the one that is unlocked already, or the lock
    /// screen of one that is not.
    pub open_vault: OpenVault,
    /// Asks which files to add to an entry. A test has its own, since the
    /// real one is a panel of macOS.
    pub choose_files: ChooseFiles,
    /// The focus of the window itself, which it has when nothing in it does.
    pub focus: FocusHandle,
    /// Whether the lock screen still fades over the vault. Nobody can read an
    /// entry through it, so none is used or changed.
    pub veiled: Rc<dyn Fn(&App) -> bool>,
}

/// The vault as the main window shows it.
pub struct MainView {
    state: Entity<AppState>,
    host: Host,
    vm: MainWindowVm,
    search: Entity<InputState>,
    window: AnyWindowHandle,

    /// The form, while an entry is edited or a new one is made. How many
    /// there have been tells one from the next.
    editor: Option<Editor>,
    editors: usize,

    /// The list, which has the keyboard unless something else took it.
    list_focus: FocusHandle,
    /// The three zones of the sidebar, each one stop for Tab.
    zone_focus: [FocusHandle; 3],
    /// The one button of the page of a new vault, which has no list.
    start_focus: FocusHandle,
    menu_focus: FocusHandle,
    /// The buttons of the page that get the keyboard once an entry is saved:
    /// "Edit", what is still to do elsewhere, and the main action.
    edit_focus: FocusHandle,
    step_focus: FocusHandle,
    action_focus: FocusHandle,

    /// Which row of each zone the keys are on, once they have moved.
    cursors: [Option<usize>; 3],
    sidebar_shown: bool,
    /// Where the three buttons of macOS were put last.
    buttons: Option<Point<Pixels>>,
    menu: Option<OpenMenu>,
    /// How the last press of a key and the last one of the mouse began, and
    /// which menu was open then.
    presses: Presses<menu::MenuKind>,

    clock: Entity<CopyClock>,
    copied: Option<Copied>,
    /// What the copy looked like when it was last drawn, to draw the page
    /// once a second and not with every tick of the thread.
    face: Face,
    /// Copies of this view the clipboard service has not told about yet.
    own_copies: usize,
    waiting: Option<WaitingCode>,

    /// What became of the main action, under its button.
    told: Option<(EntryKey, Told)>,
    /// The very first favorite of all, while a starfish wobbles in the place
    /// of its star.
    first_star: Option<(EntryKey, FirstStar)>,
    /// The entry somebody is asked about before it is deleted for good.
    deleting: Option<Question<EntryKey>>,
    /// What could not be done, in the head of the list.
    news: Option<SharedString>,
    /// Something was typed into the search since an entry went to the trash,
    /// so ⌘Z there is about the typing.
    typed_since_deleting: bool,

    /// The entry that was shown and the one that was selected when the view
    /// was last brought up to date. The model moves on its own in between.
    settled: Settled,
    /// What a press would act on then, and how long it has to stand there.
    noticed: Noticed,
    /// The vault that is shown, from its unlocking on. `None` while none is
    /// open.
    session: Option<SnapshotId>,
    /// A dialog or an old screen lies over the window.
    covered: bool,
    /// The search has rested for [`TYPING_RESTS`].
    rested: bool,
    assistive: bool,

    sidebar_pane: Entity<SidebarPane>,
    list_pane: Entity<ListPane>,
    rows_pane: Entity<RowsPane>,
    page_pane: Entity<entry::PagePane>,

    _flash: Option<Task<()>>,
    _ends: Option<Task<()>>,
    _told_ends: Option<Task<()>>,
    _rest: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// What was shown when the view was last brought up to date.
#[derive(Default)]
struct Settled {
    page: Option<EntryKey>,
    selected: Option<EntryKey>,
    /// Which list it was in: the place, the kind and the search.
    list: Option<(Place, Option<ListKind>, String)>,
}

/// What the line under the main button says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    /// The entry was handed to SAP GUI.
    HandedOver(SharedString),
    /// It did not work.
    Failed(SharedString),
}

/// Whether VoiceOver runs, as macOS says.
fn voiceover_running() -> bool {
    crate::ui::ds::a11y_prefs::read().voiceover
}

impl MainView {
    pub fn new(
        state: Entity<AppState>,
        host: Host,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = after_the_caret(tr!("main.search.short"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let clock = cx.new(CopyClock::new);
        let clipboard = ClipboardService::handle(cx);
        let this = cx.weak_entity();
        let rows_pane = cx.new(|_| RowsPane::new(this.clone()));
        let list_pane = cx.new(|cx| ListPane::new(this.clone(), &clock, &search, cx));
        let sidebar_pane = cx.new(|_| SidebarPane::new(this.clone()));
        let page_pane = cx.new(|_| entry::PagePane::new(this));
        let list_focus = cx.focus_handle();
        let menu_focus = cx.focus_handle();
        let searching = search.read(cx).focus_handle(cx);
        let (pressed, this_window) = (cx.weak_entity(), window.window_handle());
        let subscriptions = vec![
            cx.observe_in(&state, window, |view, _, window, cx| {
                view.state_changed(window, cx);
            }),
            cx.subscribe_in(&search, window, Self::on_search_event),
            cx.observe(&clock, |view, _, cx| view.clock_ticked(cx)),
            cx.subscribe(&clipboard, |view, _, event, cx| {
                if matches!(event, ClipboardEvent::Written { .. }) {
                    view.something_was_copied(cx);
                }
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                view.window_came_or_went(window, cx);
            }),
            // Every key as it goes down, before its command runs.
            cx.intercept_keystrokes(move |_, window, cx| {
                if window.window_handle() == this_window {
                    let now = cx.background_executor().now();
                    let _ = pressed.update(cx, |view, _| view.presses.key_down(now));
                }
            }),
            // The selected row says whether the list has the keyboard.
            cx.on_focus_in(&searching, window, |view, _, cx| view.draw_rows(cx)),
            cx.on_focus_out(&searching, window, |view, _, _, cx| view.draw_rows(cx)),
            cx.on_focus_in(&list_focus, window, |view, _, cx| view.draw_rows(cx)),
            cx.on_focus_out(&list_focus, window, |view, _, _, cx| view.draw_rows(cx)),
            // Tab goes on to something else, and the keys mean that then.
            // GPUI says so while it still draws, when nothing can ask to be
            // drawn, so the menu closes a moment later.
            cx.on_focus_out(&menu_focus, window, |_, _, window, cx| {
                cx.defer_in(window, |view, window, cx| view.close_menu(window, cx));
            }),
        ];
        let mut view = Self {
            state,
            host,
            vm: MainWindowVm::default(),
            search,
            window: this_window,
            editor: None,
            editors: 0,
            list_focus,
            zone_focus: std::array::from_fn(|_| cx.focus_handle()),
            start_focus: cx.focus_handle(),
            menu_focus,
            edit_focus: cx.focus_handle(),
            step_focus: cx.focus_handle(),
            action_focus: cx.focus_handle(),
            cursors: [None; 3],
            sidebar_shown: true,
            buttons: None,
            menu: None,
            presses: Presses::default(),
            clock,
            copied: None,
            face: Face::Nothing,
            own_copies: 0,
            waiting: None,
            told: None,
            first_star: None,
            deleting: None,
            news: None,
            typed_since_deleting: false,
            settled: Settled::default(),
            noticed: Noticed::default(),
            session: None,
            covered: false,
            rested: true,
            assistive: voiceover_running(),
            sidebar_pane,
            list_pane,
            rows_pane,
            page_pane,
            _flash: None,
            _ends: None,
            _told_ends: None,
            _rest: None,
            _subscriptions: subscriptions,
        };
        view.state_changed(window, cx);
        view
    }

    // ----------------------------------------------- what others change --

    /// Something in the app changed: the vault, a dialog, the sync.
    fn state_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (session, covered, asked) = self.state.update(cx, |state, _| {
            (
                state.open_vault().map(|vault| vault.id()),
                state.overlay().is_active(),
                state.take_show_request(),
            )
        });
        let was_covered = std::mem::replace(&mut self.covered, covered);
        let was = std::mem::replace(&mut self.session, session);
        let same = matches!((was, session), (Some(was), Some(is)) if was.same_session(is));
        if was.is_some() && !same {
            // Locked, or another unlocked vault took its place at once.
            self.forget(window, cx);
        }
        if session.is_none() {
            return;
        }
        if covered && !was_covered {
            // A dialog shows its own things, and what is under it is not
            // looked after: no secret, no menu, no copy that waits.
            self.hide_secrets(cx);
            self.close_menu(window, cx);
            self.cover_the_editor(window, cx);
        }
        self.editor_hears(window, cx);
        // An entry the editor has just made is asked for as well.
        let edited = self.edited();
        let own = edited.is_some_and(|key| asked.as_deref() == Some(key.as_str()));
        if let Some(id) = &asked {
            if self.is_editing() && !own {
                self.leave_for(id.clone(), window, cx);
            } else {
                self.vm
                    .show_entry(self.state.read(cx), &Self::surroundings(), id);
            }
        }
        // What somebody asked to see is no surprise.
        self.bring_up_to_date(asked.is_some(), window, cx);
        self.search_follows(window, cx);
        if asked.is_some() {
            self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        }
        // The model says what it built anew only to the one who asked, and a
        // request asks it in between. So everything is drawn after one.
        if asked.is_some() || covered != was_covered {
            self.draw_all(cx);
        }
        if !covered && (!same || was_covered) {
            self.take_focus(window, cx);
        }
    }

    /// The vault is locked, or another one is shown. Nothing of it stays
    /// here, neither what was typed nor what was shown.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.refresh(self.state.read(cx), &Self::surroundings());
        self.close_menu(window, cx);
        // Every field has its name here, so that a new one does not compile
        // until somebody says whether it is about the vault.
        let Self {
            state: _,
            host: _,
            vm: _,
            search,
            window: _,
            editor,
            editors: _,
            list_focus: _,
            zone_focus: _,
            start_focus: _,
            menu_focus: _,
            edit_focus: _,
            step_focus: _,
            action_focus: _,
            cursors,
            sidebar_shown: _,
            buttons: _,
            menu,
            presses,
            clock: _,
            copied,
            face,
            own_copies,
            waiting,
            told,
            first_star,
            deleting,
            news,
            typed_since_deleting,
            settled,
            noticed,
            session: _,
            covered: _,
            rested,
            assistive: _,
            sidebar_pane,
            list_pane,
            rows_pane,
            page_pane,
            _flash: flash,
            _ends: ends,
            _told_ends: told_ends,
            _rest: rest,
            _subscriptions: _,
        } = self;
        *editor = None;
        (*cursors, *menu, *presses) = Default::default();
        (*copied, *face, *own_copies, *waiting) = Default::default();
        (*told, *first_star, *deleting, *news) = Default::default();
        *typed_since_deleting = false;
        (*settled, *noticed, *rested) = (Settled::default(), Noticed::default(), true);
        (*flash, *ends, *told_ends, *rest) = Default::default();
        search.update(cx, |search, cx| search.set_value("", window, cx));
        sidebar_pane.update(cx, |sidebar, _| sidebar.forget());
        list_pane.update(cx, |list, _| list.forget());
        rows_pane.update(cx, |rows, _| rows.forget());
        page_pane.update(cx, |page, _| page.forget());
        self.draw_all(cx);
    }

    /// Another app came to the front, or this window did.
    fn window_came_or_went(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            self.assistive = voiceover_running();
            // The day may be another one by now, and the evening.
            self.catch_up(window, cx);
        } else {
            self.vm.hide_secret();
            self.cover_the_editor(window, cx);
        }
        self.page_pane.update(cx, |page, _| page.stop_ticking());
        self.draw_rows(cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// Hides what is shown and copies nothing any more.
    pub fn hide_secrets(&mut self, cx: &mut Context<Self>) {
        self.vm.hide_secret();
        self.stop_waiting(cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    fn surroundings() -> Surroundings {
        Surroundings {
            now: chrono::Local::now(),
            sap_gui: SapGui::Unknown,
            typing: false,
        }
    }

    // ------------------------------------------------------- bringing up --

    /// Brings the view up to date after somebody did something in it.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_up_to_date(true, window, cx);
    }

    /// The same after something changed by itself, or may have.
    fn catch_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_up_to_date(false, window, cx);
    }

    /// Brings the model up to date and draws the panes that changed. Every
    /// way something changes ends here. `by_hand`: what somebody did in the
    /// view led to it.
    ///
    /// What was shown before is what this function saw the last time, not
    /// what the model says at its start: the model has often moved by then.
    /// A question that was about another entry goes here.
    fn bring_up_to_date(&mut self, by_hand: bool, window: &mut Window, cx: &mut Context<Self>) {
        let refreshed = self.vm.refresh(self.state.read(cx), &Self::surroundings());
        let now = Settled {
            page: self.shown().cloned(),
            selected: self.vm.selected().cloned(),
            list: Some((
                self.vm.place().clone(),
                self.vm.filter(),
                self.vm.query().trim().to_string(),
            )),
        };
        let before = std::mem::replace(&mut self.settled, now);
        let moved = before.selected != self.settled.selected;
        if before.page != self.settled.page {
            self.deleting = None;
            // The menu was about it as well.
            if self.menu_is_open(menu::MenuKind::Entry) {
                self.close_menu(window, cx);
            }
            self.stop_waiting(cx);
            self.page_pane.update(cx, |pane, _| pane.begin_again());
        }
        // A question belongs to what was on the screen, and that is another
        // list by now.
        if before.list != self.settled.list {
            self.deleting = None;
        }
        // The question whether to delete a live entry for good is there only
        // because the trash is switched off. A sync can switch it on.
        let live = |page: &DetailVm| !page.in_trash;
        if !self.vm.trash_is_off() && self.vm.page().and_then(Page::entry).is_some_and(live) {
            self.deleting = None;
        }
        let is_open = self.lies_over_the_page();
        if let Some(waiting) = &mut self.waiting
            && !is_open
        {
            waiting.over_another = false;
        }
        self.notice(by_hand, cx);
        let Refreshed {
            sidebar,
            list,
            page,
        } = refreshed;
        if sidebar {
            self.sidebar_pane.update(cx, |_, cx| cx.notify());
        }
        if list || moved {
            self.draw_rows(cx);
        }
        if page || moved {
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
        if list || page || moved {
            // The voice of the list says what was copied from another entry.
            self.list_pane.update(cx, |_, cx| cx.notify());
        }
        self.ends_later(cx);
    }

    /// Whether a menu or a question is open over the page. The editor takes
    /// the place of the page and ends a wait for a code.
    fn lies_over_the_page(&self) -> bool {
        self.menu.is_some() || self.deleting.is_some() || self.vm.asks()
    }

    /// A menu or a question opens now, so it came after the wait for a code
    /// even if another one was open when that began.
    fn opens_over_the_page(&mut self) {
        if let Some(waiting) = &mut self.waiting {
            waiting.over_another = false;
        }
    }

    /// The same, after somebody did something. What an earlier press led to
    /// is no longer the news.
    fn acted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.news.take().is_some() {
            self.list_pane.update(cx, |_, cx| cx.notify());
        }
        self.settle(window, cx);
    }

    fn draw_all(&self, cx: &mut Context<Self>) {
        self.sidebar_pane.update(cx, |_, cx| cx.notify());
        self.list_pane.update(cx, |_, cx| cx.notify());
        self.draw_rows(cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn draw_rows(&self, cx: &mut Context<Self>) {
        self.rows_pane.update(cx, |_, cx| cx.notify());
    }

    /// Says in the head of the list what could not be done. The text names
    /// no value.
    fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.news = Some(words.into());
        self.list_pane.update(cx, |_, cx| cx.notify());
    }

    /// Waits for the end of the secret on the screen and of the time to undo,
    /// whichever is sooner.
    fn ends_later(&mut self, cx: &mut Context<Self>) {
        let Some(end) = self.vm.next_end() else {
            self._ends = None;
            return;
        };
        let wait = end.saturating_duration_since(cx.background_executor().now());
        self._ends = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(wait).await;
            let _ = view.update(cx, |view, cx| {
                let now = cx.background_executor().now();
                if view.vm.end(now) {
                    view.page_pane.update(cx, |_, cx| cx.notify());
                    view.list_pane.update(cx, |_, cx| cx.notify());
                }
                view.ends_later(cx);
            });
        }));
    }

    // ----------------------------------------------------- what is shown --

    /// Whether a vault shows in the window and nothing lies over it.
    pub fn is_shown(&self) -> bool {
        self.session.is_some() && !self.covered
    }

    /// What the vault that is open is called, with its folder where another
    /// one has the same name.
    fn vault_name(&self) -> SharedString {
        self.vm
            .sidebar()
            .map(|sidebar| sidebar.vault.clone())
            .unwrap_or_default()
    }

    /// The entry the page shows, which is what a command means.
    fn shown(&self) -> Option<&EntryKey> {
        self.vm.page().and_then(Page::entry).map(|page| &page.key)
    }

    /// What it is called.
    #[cfg(test)]
    pub(crate) fn shown_title(&self) -> Option<SharedString> {
        let page = self.vm.page().and_then(Page::entry)?;
        Some(page.title.clone())
    }

    /// The page of a vault without an entry, which has no list beside it.
    fn starts(&self) -> bool {
        matches!(self.vm.page(), Some(Page::NewVault))
    }

    // ----------------------------------------------------- what people do --

    fn go_to(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        let goes = |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.vm.go_to(place);
            main.acted(window, cx);
            main.search_follows(window, cx);
            main.rows_pane.update(cx, |rows, _| rows.begin_again());
        };
        self.leave_then(goes, window, cx);
    }

    /// Picks an entry of the list: a click on its row, or a link to it.
    fn pick(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.edited().as_ref() == Some(key) {
            return;
        }
        let key = key.clone();
        let picks = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.vm.pick(&key);
            main.acted(window, cx);
        };
        self.leave_then(picks, window, cx);
    }

    /// Shows an entry of a link: in the list when it is in there, or else
    /// among all of them.
    fn show_entry(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_for(key.as_str().to_string(), window, cx);
    }

    fn leave_for(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let shows = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.vm
                .show_entry(main.state.read(cx), &Self::surroundings(), &id);
            main.acted(window, cx);
            main.draw_all(cx);
            main.search_follows(window, cx);
            main.rows_pane.update(cx, |rows, _| rows.bring_into_view());
            if !main.covered {
                main.focus_list(window, cx);
            }
        };
        self.leave_then(shows, window, cx);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.clear_search();
        self.acted(window, cx);
        self.search_follows(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
    }

    /// The field shows what is searched for, also when that was changed
    /// elsewhere: a click on a place ends the search.
    fn search_follows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).value() == self.vm.query() {
            return;
        }
        let query = self.vm.query().to_string();
        self.search
            .update(cx, |search, cx| search.set_value(query, window, cx));
    }

    fn on_search_event(
        &mut self,
        search: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let query = search.read(cx).value().to_string();
        self.vm.set_query(query);
        self.typed_since_deleting = true;
        self.close_menu(window, cx);
        self.rested = false;
        self._rest = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(TYPING_RESTS).await;
            let _ = view.update(cx, |view, cx| {
                view.rested = true;
                view.list_pane.update(cx, |_, cx| cx.notify());
                if matches!(view.vm.page(), Some(Page::NoMatch(_))) {
                    view.page_pane.update(cx, |_, cx| cx.notify());
                }
            });
        }));
        self.acted(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
    }

    /// Hides the sidebar or shows it. The page of a new vault always has it,
    /// so the key does nothing there, now or later.
    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.starts() {
            return;
        }
        let had_focus = self.in_the_sidebar(window);
        self.sidebar_shown = !self.sidebar_shown;
        if had_focus {
            self.focus_list(window, cx);
        }
        self.draw_all(cx);
    }

    fn has_sidebar(&self) -> bool {
        self.sidebar_shown || self.starts()
    }

    /// Puts the three buttons of macOS into the middle of the line they are
    /// in. Which line that is follows from the sidebar, the page and the text
    /// size, so it is worked out whenever the window is drawn.
    fn place_buttons(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = title::buttons_at(self.has_sidebar(), cx.ds().text_size);
        if self.buttons.replace(at) != Some(at) {
            window.defer(cx, move |window, _| {
                window.set_traffic_light_position(at);
            });
        }
    }

    // ---------------------------------------------------------- the focus --

    /// Gives the keyboard to the list, or to the one button of a new vault.
    fn focus_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = if self.starts() {
            &self.start_focus
        } else {
            &self.list_focus
        };
        window.focus(focus, cx);
    }

    /// How `click` began: when its key or button went down, and over what.
    fn began(&self, click: &ClickEvent, cx: &App) -> Began<menu::MenuKind> {
        self.presses.began(click, cx.background_executor().now())
    }

    /// The window has nothing that takes the keyboard: the vault was just
    /// unlocked, or a dialog closed. The list takes it, or the form if there
    /// is one.
    pub fn take_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_shown() && !self.focus_the_editor(window, cx) {
            self.focus_list(window, cx);
        }
    }

    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_shown() && !self.starts() {
            self.close_menu(window, cx);
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
        }
    }

    fn search_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Whether the selected row is in the color of the list. It is neutral
    /// while the keyboard is somewhere else: in the search, in the entry or
    /// in another window. A button that was clicked has the focus as well,
    /// but nobody is on the way with the keyboard there.
    fn list_has_focus(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !self.search_has_focus(window, cx)
            && (self.list_focus.is_focused(window) || !window.last_input_was_keyboard())
    }

    /// Whether the keyboard is in one of the zones of the sidebar.
    fn in_the_sidebar(&self, window: &Window) -> bool {
        self.zone_focus.iter().any(|zone| zone.is_focused(window))
    }
}

/// A handler of an element in one of the panes. It runs in the view, if that
/// is still there.
fn on<E: ?Sized + 'static>(
    this: &WeakEntity<MainView>,
    run: impl Fn(&mut MainView, &E, &mut Window, &mut Context<MainView>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let this = this.clone();
    move |event, window, cx| {
        let _ = this.update(cx, |main, cx| run(main, event, window, cx));
    }
}

thread_local! {
    /// Stands for assistive technology in tests, whose windows have none.
    static EVERY_PANE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn draw_every_pane(on: bool) {
    EVERY_PANE.set(on);
}

/// `pane` as an element of this `place`: taken from the last frame unless it
/// changed, or drawn each time while assistive technology runs (rule 5).
fn pane<V: Render>(pane: &Entity<V>, place: StyleRefinement, window: &Window) -> AnyElement {
    if window.is_a11y_active() || EVERY_PANE.get() {
        let mut around = div();
        *around.style() = place;
        around.child(pane.clone()).into_any_element()
    } else {
        pane.clone().cached(place).into_any_element()
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.place_buttons(window, cx);
        let full = StyleRefinement::default().size_full();
        let mut ground = WindowGround::new(pane(&self.page_pane, full.clone(), window));
        if !self.starts() {
            // The head has a second line only while it has something to say.
            let grouped = self.vm.list().is_none_or(ListVm::is_grouped);
            let head = ListZone::HEIGHT + ListHead::height(self.says(cx).is_some(), grouped);
            let height = u(head).to_pixels(window.rem_size());
            self.rows_pane.update(cx, |rows, _| rows.head_is(height));
            let above = StyleRefinement::default().flex_none().w_full().h(u(head));
            let below = StyleRefinement::default().flex_1().min_h(px(0.)).w_full();
            let list = div()
                .size_full()
                .flex()
                .flex_col()
                .child(pane(&self.list_pane, above, window))
                .child(pane(&self.rows_pane, below, window));
            ground = ground.list(list_width(window.viewport_size().width), list);
        }
        if self.has_sidebar() {
            // Tab comes to the sidebar last, after the list and the entry.
            ground = ground.sidebar(
                sidebar_width(window.viewport_size().width, px(cx.ds().text_size)),
                div()
                    .size_full()
                    .tab_group()
                    .tab_index(1)
                    .tab_stop(false)
                    .child(pane(&self.sidebar_pane, full, window)),
            );
        }
        div()
            .id("main-window")
            .debug_selector(|| "fp-main-window".into())
            .relative()
            .size_full()
            // Before the menu hears of the same press and closes.
            .capture_any_mouse_down(cx.listener(|main, press, _, cx| {
                let open = main.menu.map(|menu| menu.kind);
                main.presses
                    .mouse_down(press, cx.background_executor().now(), open);
            }))
            .child(
                title::moves_the_window("main-strip", window, cx)
                    .absolute()
                    .top_0()
                    .left_0(),
            )
            .child(ground)
    }
}
