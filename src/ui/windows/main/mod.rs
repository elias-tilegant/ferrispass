//! What the main window shows of an open vault.
//!
//! ```text
//! AppShell                 the window's root: the lock screen, the dialogs
//!   MainView               the model, the commands, the focus
//!     SidebarPane          the places and the vaults
//!     ListPane             search, copy thread, head of the list
//!     RowsPane             the rows under it, a virtual list
//!     PagePane             the entry, its editor, or what stands there
//!                          without one, "Security" for example
//!                          (`security.rs`)
//! ```
//!
//! What is shown is worked out in `ui::vm::main`, what it looks like in
//! `ui::ds::components::main_window`. This module puts the two together and
//! runs what people do.
//!
//! The rules it keeps, which its tests hold:
//!
//! 1. There is one selection, the model's. Whoever acts on an entry from
//!    outside, as the shell does to type it, asks this view which one is
//!    shown ([`MainView::entry_to_type`]).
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

mod at_once;
mod commands;
mod copy;
mod decide;
mod decided;
mod differences;
mod drag;
mod edit;
mod empty;
mod entry;
mod files;
mod folders;
mod list;
mod many;
mod menu;
mod notices;
mod on_screen;
mod security;
mod sidebar;
mod sign_in;
#[cfg(test)]
pub(crate) mod tests;
mod title;
mod versions;
mod whats_new;

pub use commands::{LeftOut, commands};
pub(crate) use notices::{Laid, Notices};
pub(crate) use on_screen::Drawn;
pub use title::{LEAST_SIZE, STRIP, buttons_at, moves_the_window, titlebar};

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, ClickEvent, Context, DispatchPhase, Entity,
    FocusHandle, Focusable as _, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle, SharedString,
    StyleRefinement, Styled as _, Subscription, Task, WeakEntity, Window, canvas, div, px,
};
use gpui_component::input::{InputEvent, InputState};

use crate::app::actions::menus_follow_the_language;
use crate::app::differences::Then;
use crate::app::read::SnapshotId;
use crate::app::services::clipboard::{ClipboardEvent, ClipboardService};
use crate::app::services::copy_clock::CopyClock;
use crate::app::{AppState, OpenVaultId};
use crate::keepass::HistorySeen;
use crate::platform::last_picture;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    ListFoot, ListHead, ListZone, VaultMark, WindowGround, list_width, sidebar_width,
};
use crate::ui::ds::components::{FirstStar, after_the_caret};
use crate::ui::ds::typography::u;
use crate::ui::vm::main::differences::DecidesAbout;
use crate::ui::vm::main::{
    Apart, EntryKey, ListVm, MainWindowVm, Marked, Narrow, Page, Place, Refreshed, SapGui, Subject,
    Surroundings, ToDelete,
};
use crate::ui::vm::question::Question;

use super::held_file::HeldFile;
use super::press::{Began, Presses};
use copy::{Copied, Face, WaitingCode};
use edit::Editor;
use list::{ListPane, RowsPane};
use menu::OpenMenu;
use on_screen::{Noticed, TheMenu};
use sidebar::SidebarPane;

/// How long somebody has to pause while typing before the result of the
/// search is a result: VoiceOver says how many there are, Ferris turns up on
/// the page without a match, and the folder of a match comes into view.
const TYPING_RESTS: Duration = Duration::from_millis(400);

/// A function of the shell that takes a click.
type OnClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// A function of the shell that shows the vault at a path.
type OpenVault = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

/// Asks for files, and has the paths of those that were chosen.
type ChooseFiles = Rc<dyn Fn(&mut Window, &mut App) -> Task<Vec<PathBuf>>>;

/// A function of the shell that needs no more than the window.
type Shows = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the window around the view does for it.
#[derive(Clone)]
pub struct Host {
    /// Locks everything. It gets the click, so that Ferris can ride down on
    /// the lid of the chest that was pressed.
    pub lock: OnClick,
    /// Shows another vault: the one that is unlocked already, or the lock
    /// screen of one that is not.
    pub open_vault: OpenVault,
    /// Opens the sheet that says what to do about a failed save.
    pub save_advice: Shows,
    /// Asks which files to add to an entry. A test has its own, since the
    /// real one is a panel of macOS.
    pub choose_files: ChooseFiles,
    /// The focus of the window itself, which it has when nothing in it does.
    pub focus: FocusHandle,
    /// What came by itself. The lock screen shows it as well.
    pub(crate) notices: Entity<Notices>,
    /// Whether the lock screen still fades over the vault. Nobody can read an
    /// entry through it, so none is used or changed.
    pub veiled: Rc<dyn Fn(&App) -> bool>,
}

/// The vault as the main window shows it.
pub struct MainView {
    state: Entity<AppState>,
    host: Host,
    vm: MainWindowVm,
    /// What the shell says is held over the window.
    held_file: Option<HeldFile>,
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
    menu_scroll: ScrollHandle,
    /// The buttons of the page that get the keyboard once an entry is saved:
    /// "Edit", what is still to do elsewhere, and the main action.
    edit_focus: FocusHandle,
    step_focus: FocusHandle,
    action_focus: FocusHandle,
    /// The verb beside the button. When it asks whether to delete something for
    /// good, the way out of that question has it.
    second_focus: FocusHandle,
    /// The row that led to the other vaults, for somebody who came there by key
    /// and leaves the list of them again.
    came_from: Option<FocusHandle>,

    /// Which row of each zone the keys are on, once they have moved.
    cursors: [Option<usize>; 3],
    sidebar_shown: bool,
    /// Where the three buttons of macOS were put last.
    buttons: Option<Point<Pixels>>,
    menu: Option<OpenMenu>,
    /// What its rows did when it was opened.
    offers: Vec<menu::Runs>,
    /// What the open menu is about, while it is that of a row.
    row_menu: Option<menu::RowMenu>,
    shown_menu: Drawn<TheMenu>,
    /// A sync has closed a menu. Until then a key can have been meant for it.
    keys_wait: Option<Instant>,
    /// How the last press of a key and the last one of the mouse began, and
    /// which menu was open then.
    presses: Presses<menu::MenuKind>,
    /// Tab or Escape was the last key.
    led_by_a_key: bool,
    /// One of them led to the list, and nothing was selected in it. Its first
    /// row has the ring then, until the keyboard goes on or something is
    /// selected.
    keys_came_to_the_list: bool,

    clock: Entity<CopyClock>,
    copied: Option<Copied>,
    /// What the copy looked like when it was last drawn, to draw the page
    /// once a second and not with every tick of the thread.
    face: Face,
    /// Copies of this view the clipboard service has not told about yet.
    own_copies: usize,
    waiting: Option<WaitingCode>,

    /// What became of the last press on the page: of the main action, under its
    /// button, or that there was nothing to press any more.
    told: Option<(EntryKey, Told)>,
    /// What becomes of the files somebody saves.
    files: Vec<files::OnItsWay>,
    /// The very first favorite of all, while a starfish wobbles in the place
    /// of its star.
    first_star: Option<(EntryKey, FirstStar)>,
    /// The entry or the folder somebody is asked about before it is deleted
    /// for good.
    deleting: Option<Question<ToDelete>>,
    /// The field with the name of a folder, while somebody writes it.
    naming: Option<folders::NameField>,
    /// While somebody drags an entry to another place.
    carrying: Option<drag::Carrying>,
    /// Whether this view was in a frame of the window yet.
    was_painted: Rc<Cell<bool>>,
    mouse_is_down: bool,
    /// Where its left button went down last.
    pressed_at: Option<Point<Pixels>>,
    /// What could not be done, in the head of the list.
    news: Option<SharedString>,
    /// The same with less of a long name, where the head has other words for it
    /// than VoiceOver.
    news_in_short: Option<SharedString>,
    /// Something was typed into the search since an entry went to the trash,
    /// so ⌘Z there is about the typing.
    typed_since_deleting: bool,

    /// The entry that was shown and the one that was selected when the view
    /// was last brought up to date. The model moves on its own in between.
    settled: Settled,
    /// What somebody wanted to do with an entry before they had to decide about
    /// it. It is possible now and happens with this change of the app.
    wish: Option<(EntryKey, Then)>,
    /// What a press would act on then, and how long it has to stand there.
    noticed: Noticed,
    /// The vault that is shown, from its unlocking on. `None` while none is
    /// open.
    session: Option<SnapshotId>,
    /// A dialog lies over the window.
    covered: bool,
    /// The search has rested for [`TYPING_RESTS`].
    rested: bool,
    assistive: bool,

    sidebar_pane: Entity<SidebarPane>,
    list_pane: Entity<ListPane>,
    rows_pane: Entity<RowsPane>,
    page_pane: Entity<entry::PagePane>,
    security: security::Kept,
    /// The page about a version, while it is open.
    whats_new: Option<whats_new::Opened>,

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
    /// The earlier versions: which was open, and what the list was read from.
    versions: Option<(Option<usize>, HistorySeen)>,
    /// Which difference is asked about, or that it is all of them.
    question: Option<DecidesAbout>,
    selected: Option<EntryKey>,
    /// What the sidebar marked.
    marked: Marked,
    /// The vault whose differences somebody was deciding.
    decides_on: Option<OpenVaultId>,
    /// Which list it was in: the page or the place, what it is narrowed to and
    /// the search.
    list: Option<(Option<Apart>, Place, Option<Narrow>, String)>,
}

/// What the line under the main button says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    /// The entry was handed to SAP GUI.
    HandedOver(SharedString),
    /// SAP GUI asks for the password, which was copied for it. Over as soon as
    /// that copy is.
    AsksThere,
    /// It has the values of an earlier version again.
    BroughtBack(SharedString),
    /// It did not work.
    Failed(SharedString),
    /// The entry was another one than on the page by then, so nothing was done.
    /// This stands in the notice at the top, as in the list of the versions.
    HasChanged,
}

/// What is around the focus in the sidebar, also when that is on one of the
/// buttons there.
const SIDEBAR: &str = "MainSidebar";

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
        let rows_pane = cx.new(|cx| RowsPane::new(this.clone(), cx));
        let list_pane = cx.new(|cx| ListPane::new(this.clone(), &clock, &search, cx));
        let sidebar_pane = cx.new(|cx| SidebarPane::new(this.clone(), cx));
        let page_pane = cx.new(|cx| entry::PagePane::new(this, cx));
        let security = security::Kept::new(window, cx);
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
            cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() == this_window {
                    let now = cx.background_executor().now();
                    let _ = pressed.update(cx, |view, _| {
                        view.presses.key_down(now);
                        let key = event.keystroke.key.as_str();
                        view.led_by_a_key = matches!(key, "tab" | "escape");
                    });
                }
            }),
            // The selected row says whether the list has the keyboard.
            cx.on_focus_in(&searching, window, |view, _, cx| view.draw_rows(cx)),
            cx.on_focus_out(&searching, window, |view, _, _, cx| view.draw_rows(cx)),
            cx.on_focus_in(&list_focus, window, |view, window, cx| {
                view.draw_rows(cx);
                if view.led_by_a_key && window.last_input_was_keyboard() {
                    cx.defer_in(window, |view, _, cx| view.keys_came_to_the_list(cx));
                }
            }),
            cx.on_focus_out(&list_focus, window, |view, _, _, cx| {
                view.keys_came_to_the_list = false;
                view.draw_rows(cx);
            }),
            // Tab goes on to something else, and the keys mean that then.
            // GPUI says so while it still draws, when nothing can ask to be
            // drawn, so the menu closes a moment later.
            cx.on_focus_out(&menu_focus, window, |_, _, window, cx| {
                cx.defer_in(window, |view, window, cx| {
                    // Another one may have opened in its place meanwhile.
                    if !view.menu_focus.is_focused(window) {
                        view.close_menu(window, cx);
                    }
                });
            }),
        ];
        let mut view = Self {
            state,
            host,
            vm: MainWindowVm::default(),
            held_file: None,
            search,
            window: this_window,
            editor: None,
            editors: 0,
            list_focus,
            zone_focus: std::array::from_fn(|_| cx.focus_handle()),
            start_focus: cx.focus_handle(),
            menu_focus,
            menu_scroll: ScrollHandle::new(),
            edit_focus: cx.focus_handle(),
            step_focus: cx.focus_handle(),
            action_focus: cx.focus_handle(),
            second_focus: cx.focus_handle(),
            came_from: None,
            cursors: [None; 3],
            sidebar_shown: true,
            buttons: None,
            menu: None,
            offers: Vec::new(),
            row_menu: None,
            shown_menu: Drawn::default(),
            keys_wait: None,
            presses: Presses::default(),
            led_by_a_key: false,
            keys_came_to_the_list: false,
            clock,
            copied: None,
            face: Face::Nothing,
            own_copies: 0,
            waiting: None,
            told: None,
            files: Vec::new(),
            first_star: None,
            deleting: None,
            naming: None,
            carrying: None,
            was_painted: Rc::default(),
            mouse_is_down: false,
            pressed_at: None,
            news: None,
            news_in_short: None,
            typed_since_deleting: false,
            settled: Settled::default(),
            wish: None,
            noticed: Noticed::default(),
            session: None,
            covered: false,
            rested: true,
            assistive: voiceover_running(),
            sidebar_pane,
            list_pane,
            rows_pane,
            page_pane,
            security,
            whats_new: None,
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
        let (session, covered, asked, decides) = self.state.update(cx, |state, _| {
            let covered = state.overlay().lies_over_the_window();
            (
                state.open_vault().map(|vault| vault.id()),
                covered,
                state.take_show_request(),
                !covered && state.take_wanted_differences(),
            )
        });
        let was_covered = std::mem::replace(&mut self.covered, covered);
        let was = std::mem::replace(&mut self.session, session);
        let same = matches!((was, session), (Some(was), Some(is)) if was.same_session(is));
        let picked = !same && self.vm.wants_vault().is_some();
        let clicked = picked && self.noticed.clicked;
        if was.is_some() && !same {
            // Locked, or another unlocked vault took its place at once.
            self.forget(window, cx);
        }
        if session.is_none() {
            return;
        }
        // The sidebar says how many entries need care, wherever the window is.
        self.state.update(cx, |state, cx| state.check_passwords(cx));
        if covered && !was_covered {
            // A dialog shows its own things, and what is under it is not
            // looked after: no secret, no menu, no copy that waits.
            self.hide_secrets(cx);
            self.close_menu(window, cx);
            self.cover_the_editor(window, cx);
            self.security.close(window, cx);
        }
        if asked.is_some() || picked {
            self.leave_news(cx);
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
        self.bring_up_to_date(asked.is_some() || picked, window, cx);
        if clicked {
            self.noticed.rests.for_the_mouse();
        }
        self.search_follows(window, cx);
        if asked.is_some() {
            self.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        }
        // The model says what it built anew only to the one who asked, and a
        // request asks it in between. So everything is drawn after one.
        if asked.is_some() || covered != was_covered {
            self.draw_all(cx);
        }
        self.go_on_with_the_wish(window, cx);
        if !covered && (!same || was_covered) {
            match &self.naming {
                // It waited for the dialog to close.
                Some(field) => field.input.update(cx, |input, cx| input.focus(window, cx)),
                None => {
                    // Whoever came by key from the row of the vault and went to no
                    // other one is at the row again.
                    let row = self.came_from.take();
                    self.give_back(row.as_ref(), window, cx);
                }
            }
        }
        if decides {
            self.open_differences(None, window, cx);
        }
        self.bring_back_the_draft(window, cx);
    }

    /// The vault is locked, or another one is shown. Nothing of it stays
    /// here, neither what was typed nor what was shown.
    fn forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.refresh(self.state.read(cx), &Self::surroundings());
        self.close_menu(window, cx);
        self.leave_news(cx);
        self.slip_answers(None, cx);
        // The card has the name of an entry on it.
        cx.stop_active_drag(window);
        if self.carrying.take().is_some() {
            self.vm.fold_back();
        }
        self.security.forget_the_day(window, cx);
        if let Some(field) = &self.naming {
            field
                .input
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if let Some(editor) = &mut self.editor {
            editor.empty(window, cx);
        }
        // Every field has its name here, so that a new one does not compile
        // until somebody says whether it is about the vault.
        let Self {
            state: _,
            host: _,
            vm,
            held_file: _,
            search,
            window: _,
            editor,
            editors: _,
            list_focus: _,
            zone_focus: _,
            start_focus: _,
            menu_focus: _,
            menu_scroll: _,
            edit_focus: _,
            step_focus: _,
            action_focus: _,
            second_focus: _,
            came_from,
            cursors,
            sidebar_shown: _,
            buttons: _,
            menu,
            offers,
            row_menu,
            shown_menu,
            keys_wait,
            presses,
            led_by_a_key,
            keys_came_to_the_list,
            clock: _,
            copied,
            face,
            own_copies,
            waiting,
            told,
            files,
            first_star,
            deleting,
            naming,
            carrying: _,
            was_painted: _,
            mouse_is_down,
            pressed_at,
            news,
            news_in_short,
            typed_since_deleting,
            settled,
            wish,
            noticed,
            session: _,
            covered: _,
            rested,
            assistive: _,
            security,
            sidebar_pane,
            list_pane,
            rows_pane,
            page_pane,
            whats_new: _,
            _flash: flash,
            _ends: ends,
            _told_ends: told_ends,
            _rest: rest,
            _subscriptions: _,
        } = self;
        (*editor, *came_from) = (None, None);
        (*cursors, *presses, *mouse_is_down, *pressed_at) = Default::default();
        (*menu, *row_menu, *shown_menu, *keys_wait) = Default::default();
        offers.clear();
        (*copied, *face, *own_copies, *waiting) = Default::default();
        (*told, *first_star, *deleting) = Default::default();
        (*news, *news_in_short) = Default::default();
        files.clear();
        (*naming, *typed_since_deleting) = Default::default();
        (*led_by_a_key, *keys_came_to_the_list) = Default::default();
        (*settled, *noticed, *rested) = (Settled::default(), Noticed::default(), true);
        *wish = None;
        (*flash, *ends, *told_ends, *rest) = Default::default();
        security.ends = None;
        security.ways.clear();
        search.update(cx, |search, cx| search.set_value("", window, cx));
        sidebar_pane.update(cx, |sidebar, _| sidebar.forget());
        list_pane.update(cx, |list, _| list.forget());
        // An entry of the list was picked that is in the vault that shows now:
        // the list is the same, and so is what is in view of it.
        if vm.apart().is_none() {
            rows_pane.update(cx, |rows, _| rows.forget());
        }
        page_pane.update(cx, |page, _| page.forget());
        self.draw_all(cx);
    }

    /// Another app came to the front, or this window did.
    fn window_came_or_went(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.is_window_active() {
            self.assistive = voiceover_running();
            self.state.update(cx, |state, _| state.greeting_ages());
            // The day may be another one by now, and the evening.
            self.catch_up(window, cx);
            self.bring_back_the_draft(window, cx);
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
        self.cover_secrets(cx);
        self.stop_waiting(cx);
    }

    /// Hides what is shown. A copy that waits for its code goes on.
    pub fn cover_secrets(&mut self, cx: &mut Context<Self>) {
        self.vm.hide_secret();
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
        let open = self.whats_new.as_ref();
        self.vm
            .offers(open.and_then(|open| open.pane.read(cx).offered().cloned()));
        self.hear_what_is_settled(cx);
        let refreshed = self.vm.refresh(self.state.read(cx), &Self::surroundings());
        self.follow_the_way(refreshed.came_back, window, cx);
        let now = Settled {
            page: self.shown().cloned(),
            versions: self.vm.shown_versions(),
            question: self.vm.decides_about(),
            selected: self.vm.selected().cloned(),
            marked: self.vm.marked().clone(),
            decides_on: self.vm.decides_on(),
            list: Some((
                self.vm.apart(),
                self.vm.place().clone(),
                self.vm.filter().cloned(),
                self.vm.query().trim().to_string(),
            )),
        };
        self.heads_follow(window, cx);
        let before = std::mem::replace(&mut self.settled, now);
        if before.marked != self.settled.marked {
            self.the_mark_moved(window, cx);
        }
        let left = before.decides_on;
        if let Some(left) = left.filter(|_| left != self.settled.decides_on) {
            // Whatever they wanted to do first, they are somewhere else now.
            self.state.update(cx, |state, _| state.forget_then(left));
        }
        let moved = before.selected != self.settled.selected;
        self.keys_came_to_the_list &= self.settled.selected.is_none();
        if before.page != self.settled.page {
            // The menu was about it as well.
            if self.menu_is_open(menu::MenuKind::Entry) || self.has_its_menu(&Subject::Shown) {
                self.menu_goes(by_hand, window, cx);
            }
            self.stop_waiting(cx);
            self.page_pane.update(cx, |pane, _| pane.begin_again());
        }
        if (&before.page, &before.versions) != (&self.settled.page, &self.settled.versions) {
            self.files.retain(files::OnItsWay::goes_on);
            // Another page can have a file of the same name.
            self.page_pane.update(cx, |pane, _| pane.new_file.0 = None);
        }
        if before.versions != self.settled.versions && !by_hand {
            self.versions_went(window, cx);
        }
        if before.question != self.settled.question {
            self.another_question(window, cx);
        }
        // The folder or the vault it was about is gone, or there is something else
        // to choose from by now.
        self.accounts_follow(cx);
        if self.has_other_commands() {
            self.menu_goes(by_hand, window, cx);
        }
        // A question belongs to what was on the screen, and that is another
        // list by now.
        if before.list != self.settled.list {
            self.end_the_question(None, cx);
        }
        self.question_goes_by_the_vault(cx);
        // A folder that is not in the trash has a page for that question
        // alone.
        let folder = self.vm.page().and_then(Page::folder);
        if self.deleting.is_none() && folder.is_some_and(|folder| !folder.in_trash) {
            self.vm.pick_nothing();
            // With what was brought up to date above.
            self.draw_all(cx);
            return self.bring_up_to_date(by_hand, window, cx);
        }
        let is_open = self.lies_over_the_page();
        if let Some(waiting) = &mut self.waiting
            && !is_open
        {
            waiting.over_another = false;
        }
        self.notice(by_hand, cx);
        // The folder that was to get a name is gone.
        if self.vm.naming().is_none() && self.naming.is_some() {
            self.end_name(false, window, cx);
        }
        let Refreshed {
            sidebar,
            list,
            page,
            came_back: _,
        } = refreshed;
        if sidebar {
            self.rests_on_nothing();
            self.draw_sidebar(cx);
        }
        if list || moved {
            self.draw_rows(cx);
        }
        if page || moved {
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
        if list || page || moved {
            // The voice of the list says what was copied from another entry.
            self.draw_head(cx);
        }
        self.ends_later(cx);
        self.care_settled(window, cx);
        self.answer_on_the_slip(cx);
    }

    /// The question whether to delete something for good is about that as it
    /// was then. It goes when the page shows something else, when a sync
    /// brought that back from the trash, or when there is a trash by now. When
    /// something else is in it, or it is called something else, or is
    /// somewhere else, it is asked anew, and an answer to the first is none.
    fn question_goes_by_the_vault(&mut self, cx: &mut Context<Self>) {
        let Some(asked) = self.deleting.as_ref().map(Question::about) else {
            return;
        };
        let there = self
            .vm
            .to_delete(self.state.read(cx), asked.key())
            .filter(|now| Some(now.key()) == self.shown() && now.in_trash() == asked.in_trash());
        if there.as_ref() != Some(asked) {
            self.end_the_question(there, cx);
        }
    }

    /// Takes the question whether to delete something for good back, or puts
    /// another one in its place. The page is drawn anew in any case.
    fn end_the_question(&mut self, next: Option<ToDelete>, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            self.deleting = next.map(Question::new);
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
    }

    /// Whether something is open over the page that Escape closes: a menu, a
    /// question or the name of a folder. The editor takes the place of the
    /// page and ends a wait for a code.
    fn lies_over_the_page(&self) -> bool {
        let asks = self.deleting.is_some() || self.vm.asks();
        self.menu.is_some() || self.naming.is_some() || asks
    }

    /// A menu, a question or the field for a name opens now, so it came after
    /// the wait for a code even if another one was open when that began.
    fn opens_over_the_page(&mut self) {
        if let Some(waiting) = &mut self.waiting {
            waiting.over_another = false;
        }
    }

    /// The same, after somebody did something. What an earlier press led to
    /// is no longer the news.
    fn acted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.news.is_some() || self.host.notices.read(cx).has_an_answer() {
            self.set_news(None, None, cx);
        }
        let told = &mut self.told;
        if told.take_if(|it| it.1 == Told::HasChanged).is_some() {
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
        self.settle(window, cx);
    }

    fn draw_all(&self, cx: &mut Context<Self>) {
        self.draw_sidebar(cx);
        self.draw_head(cx);
        self.draw_rows(cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The head of the list. What it says of a failed save the foot of the
    /// sidebar does not say again.
    fn draw_head(&self, cx: &mut Context<Self>) {
        self.list_pane.update(cx, |_, cx| cx.notify());
        if self.vm.unsaved().is_some() {
            self.draw_sidebar(cx);
        }
    }

    fn draw_sidebar(&self, cx: &mut Context<Self>) {
        self.sidebar_pane.update(cx, |_, cx| cx.notify());
    }

    fn draw_rows(&self, cx: &mut Context<Self>) {
        self.rows_pane.update(cx, |_, cx| cx.notify());
    }

    /// A file is held over the window, or none any more. The shell says so in
    /// every frame it draws, with this view in it.
    pub(crate) fn is_under(&mut self, held: Option<HeldFile>) {
        self.held_file = held;
    }

    /// Says in the head of the list what could not be done, or what somebody
    /// did and does not see. The text names no value.
    pub(crate) fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.set_news(Some(words.into()), None, cx);
    }

    /// `words` are no longer true. Something newer in their place stays.
    pub(crate) fn says_no_longer(&mut self, words: &SharedString, cx: &mut Context<Self>) {
        if self.news.as_ref() == Some(words) {
            self.set_news(None, None, cx);
        }
    }

    /// A vault without an entry has no list whose head could say the news, so
    /// the slip does, for as long as the head would.
    fn answer_on_the_slip(&mut self, cx: &mut Context<Self>) {
        if !self.starts() {
            self.slip_answers(None, cx);
        } else if let Some(words) = self.news.take() {
            self.news_in_short = None;
            self.slip_answers(Some(words), cx);
        }
    }

    fn slip_answers(&self, words: Option<SharedString>, cx: &mut Context<Self>) {
        let notices = &self.host.notices;
        notices.update(cx, |notices, cx| notices.answers(words, cx));
    }

    /// The news and what is short for it come and go together. A page in the
    /// place of the list makes room for them.
    fn set_news(
        &mut self,
        news: Option<SharedString>,
        in_short: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if news.is_some() {
            self.leave_news(cx);
        }
        (self.news, self.news_in_short) = (news, in_short);
        match self.news {
            Some(_) => self.answer_on_the_slip(cx),
            None => self.slip_answers(None, cx),
        }
        self.draw_head(cx);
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
                    view.draw_head(cx);
                    last_picture::renew(cx);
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

    /// The mark of that vault.
    fn vault_mark(&self) -> VaultMark {
        VaultMark::of_vault(self.vm.sidebar().is_some_and(|sidebar| sidebar.shared))
    }

    /// Below the name of what is shown: that it is in this `vault`, and that
    /// others get to that one as well.
    fn who_sees_it(&self, vault: &SharedString) -> (VaultMark, SharedString) {
        let is_shared = self.vm.sidebar().is_some_and(|sidebar| sidebar.shared);
        let words = match is_shared {
            true => tr!("main.place.in_shared_vault", vault = vault),
            false => vault.clone(),
        };
        (VaultMark::of_vault(is_shared), words)
    }

    /// The entry the page shows, which is what a command means, or the
    /// folder.
    fn shown(&self) -> Option<&EntryKey> {
        self.vm.page().and_then(Page::key)
    }

    /// What it is called.
    #[cfg(test)]
    pub(crate) fn shown_title(&self) -> Option<SharedString> {
        let page = self.vm.page().and_then(Page::entry)?;
        Some(page.title.clone())
    }

    /// What stands in the search.
    #[cfg(test)]
    pub(crate) fn typed_into_the_search(&self, cx: &App) -> String {
        self.search.read(cx).value().to_string()
    }

    /// How often the page beside the list was drawn.
    #[cfg(test)]
    pub(crate) fn drawings_of_the_page(&self, cx: &App) -> usize {
        self.page_pane.read(cx).drawn
    }

    /// The page of a vault without an entry, which has no list beside it.
    fn starts(&self) -> bool {
        matches!(self.vm.page(), Some(Page::NewVault))
    }

    // ----------------------------------------------------- what people do --

    /// Shows another vault for its own sake, or the lock screen of one that is
    /// locked. Whoever does that is done with "Security".
    fn open_vault(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let opens = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.leave_news(cx);
            main.vm.switches_the_vault();
            main.open_vault_at(path, window, cx);
        };
        self.leave_then(opens, window, cx);
    }

    /// The same without a word on what comes after it: "Security" is there
    /// again when it led to the other vault. It ends in this view again, once
    /// the vault is another one.
    fn open_vault_at(&self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.host.open_vault.clone();
        window.defer(cx, move |window, cx| open(path, window, cx));
    }

    fn go_to(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.open_place(place, false, window, cx);
    }

    /// `pressed`: somebody pressed the row of the place, and it stays where the
    /// pointer or the keys are.
    fn open_place(
        &mut self,
        place: Place,
        pressed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        let goes = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.leave_news(cx);
            if pressed {
                main.sidebar_pane.update(cx, |pane, _| pane.stays_put());
            }
            let searched = main.vm.is_searching();
            main.vm.go_to(place);
            main.acted(window, cx);
            main.search_follows(window, cx);
            main.rows_pane.update(cx, |rows, _| {
                rows.begin_again();
                // The match somebody was at stays selected, if it is in there.
                if searched {
                    rows.bring_into_view();
                }
            });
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
            main.leave_news(cx);
            main.vm.pick(&key);
            main.acted(window, cx);
            main.show_its_vault(window, cx);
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
            main.leave_news(cx);
            main.vm
                .show_entry(main.state.read(cx), &Self::surroundings(), &id);
            // First, so that the sidebar follows without the keys in it.
            if !main.covered {
                main.focus_list(window, cx);
            }
            main.acted(window, cx);
            main.draw_all(cx);
            main.search_follows(window, cx);
            main.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        };
        self.leave_then(shows, window, cx);
    }

    /// The button in the field. VoiceOver presses it too, and leaves the
    /// keyboard where it was.
    fn press_clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_search(window, cx);
        self.clear_search(window, cx);
    }

    /// Whoever calls it takes the keyboard out of the sidebar first. The places
    /// go back to where they were before the search, but not with the keys
    /// among them.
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
                view.draw_head(cx);
                if view.sidebar_pane.read(cx).has_another_mark() {
                    view.draw_sidebar(cx);
                }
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
    /// Without a selected row the first one shows where the keyboard is, and
    /// that is what an arrow key selects.
    fn keys_came_to_the_list(&mut self, cx: &mut Context<Self>) {
        if self.vm.selected().is_none() {
            self.keys_came_to_the_list = true;
            self.rows_pane.update(cx, |rows, _| rows.begin_again());
            self.draw_rows(cx);
        }
    }

    /// Whether `key` is the row that has the ring without being selected.
    fn rings(&self, key: &EntryKey, window: &Window) -> bool {
        self.keys_came_to_the_list
            && self.vm.selected().is_none()
            && self.list_focus.is_focused(window)
            && window.last_input_was_keyboard()
            && self.vm.list().and_then(|list| list.keys().next()) == Some(key)
    }

    /// A page in the place of the list has it in its title.
    fn focus_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = if let Some(open) = &self.whats_new {
            open.pane.read(cx).title()
        } else if self.starts() {
            self.start_focus.clone()
        } else {
            self.list_focus.clone()
        };
        window.focus(&focus, cx);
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
            self.leave_news(cx);
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
        }
    }

    fn search_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.search.read(cx).focus_handle(cx).is_focused(window)
    }

    /// Whether the selected row is in the color of the list. It is neutral
    /// while the keyboard is somewhere else: in the search, in the name of a
    /// folder, in the entry or in another window. A button that was clicked
    /// has the focus as well, but nobody is on the way with the keyboard there.
    fn list_has_focus(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active()
            && !self.search_has_focus(window, cx)
            && !self.name_has_focus(window, cx)
            && (self.list_focus.is_focused(window) || !window.last_input_was_keyboard())
    }

    /// Whether the keyboard is in the sidebar: on a row, in a head or on one
    /// of the buttons.
    fn in_the_sidebar(&self, window: &Window) -> bool {
        self.keys_were_in(SIDEBAR, window)
    }

    /// Whether the last frame has the keyboard in the part of the view with
    /// this key context. A window over a vault that is open already makes this
    /// view and draws it before it has any frame, and gpui panics when it is
    /// asked about one then. So whoever wants to know asks here.
    fn keys_were_in(&self, part: &str, window: &Window) -> bool {
        self.was_painted.get()
            && (window.context_stack().iter()).any(|context| context.contains(part))
    }

    /// Where the keyboard goes back to after a menu or a name: the stop it is
    /// on in the sidebar, or the search. From everywhere else it goes to the
    /// list.
    fn comes_from(&self, window: &Window, cx: &App) -> Option<FocusHandle> {
        let stays = self.in_the_sidebar(window) || self.search_has_focus(window, cx);
        window.focused(cx).filter(|_| stays)
    }

    /// Gives the keyboard back there, if that is still in the window, or to
    /// the list.
    fn give_back(&mut self, to: Option<&FocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        let is_there = |focus: &&FocusHandle| {
            let pane = self.sidebar_pane.read(cx);
            let in_the_sidebar = self.zone_focus.contains(focus) || pane.has_stop(focus);
            let searches = self.search.read(cx).focus_handle(cx) == **focus;
            self.is_shown() && (in_the_sidebar && self.has_sidebar() || searches && !self.starts())
        };
        match to.filter(is_there) {
            Some(focus) => window.focus(focus, cx),
            None => self.take_focus(window, cx),
        }
    }

    /// Whether the vault that is open is the one the view shows. It hears of a
    /// change a moment later.
    fn is_the_open_vault(&self, cx: &App) -> bool {
        let open = self.state.read(cx).open_vault().map(|vault| vault.id());
        matches!((self.session, open), (Some(shown), Some(open)) if shown.same_session(open))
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

/// Hears of every press and release of the mouse, before the menu hears of
/// the same one and closes. The listeners are the window's, as in quick
/// access: an element hears nothing under an open menu, and nothing of a
/// button that is let go outside the window.
///
/// It is painted with every frame that has the view, so it notes that too.
fn hears_the_mouse(view: WeakEntity<MainView>, was_painted: Rc<Cell<bool>>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, _, window, _| {
            was_painted.set(true);
            let pressed = view.clone();
            window.on_mouse_event(move |press: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = pressed.update(cx, |main, cx| {
                        main.mouse_is_down = true;
                        if press.button == MouseButton::Left {
                            main.pressed_at = Some(press.position);
                        }
                        let open = main.menu.map(|menu| menu.kind);
                        main.presses
                            .mouse_down(press, cx.background_executor().now(), open);
                    });
                }
            });
            window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    let _ = view.update(cx, |main, cx| {
                        main.mouse_is_down = false;
                        if main.naming.is_some() {
                            // After the click this one ends in.
                            cx.defer_in(window, MainView::name_is_left);
                        }
                    });
                }
            });
        },
    )
    .absolute()
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        menus_follow_the_language(cx);
        self.place_buttons(window, cx);
        self.menu_is_drawn(cx);
        self.undo_is_there_without_a_list(cx);
        let full = StyleRefinement::default().size_full();
        let mut ground = WindowGround::new(match &self.whats_new {
            Some(open) => pane(&open.pane, full.clone(), window),
            None => pane(&self.page_pane, full.clone(), window),
        });
        if !self.starts() && self.list_is_on_screen() {
            // The head has a second line only while it has something to say.
            let grouped = self.vm.list().is_none_or(ListVm::is_grouped);
            let head = ListZone::HEIGHT + ListHead::height(self.lines_said(window, cx), grouped);
            let height = u(head).to_pixels(window.rem_size());
            let wide = list_width(window.viewport_size().width);
            let foot = self.what_waits();
            let foot = foot.map_or(px(0.), |words| ListFoot::height(&words, wide, window));
            self.rows_pane.update(cx, |rows, _| {
                rows.head_is(height);
                rows.foot_is(foot);
            });
            let above = StyleRefinement::default().flex_none().w_full().h(u(head));
            let below = StyleRefinement::default().flex_1().min_h(px(0.)).w_full();
            let list = div()
                .size_full()
                .flex()
                .flex_col()
                .child(pane(&self.list_pane, above, window))
                .child(pane(&self.rows_pane, below, window));
            ground = ground.list(wide, list);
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
                    .key_context(SIDEBAR)
                    .child(pane(&self.sidebar_pane, full, window)),
            );
        }
        let below = self.slip(window, cx).map(Laid::into_element);
        let held = self.held_file.as_ref().map(HeldFile::area);
        div()
            .id("main-window")
            .debug_selector(|| "fp-main-window".into())
            .relative()
            .size_full()
            .child(hears_the_mouse(cx.weak_entity(), self.was_painted.clone()))
            .child(
                title::moves_the_window("main-strip", window, cx)
                    .absolute()
                    .top_0()
                    .left_0(),
            )
            .child(ground.below(below).over(held))
            .children(self.row_menu(&cx.weak_entity(), window, cx))
    }
}
