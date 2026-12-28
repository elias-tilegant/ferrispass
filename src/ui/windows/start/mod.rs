//! The window that comes up while FerrisPass knows no vault: making one,
//! opening one that is there, joining one that is shared. Later it comes up in
//! front of the main window for one more, made or joined.
//!
//! What comes next is decided by [`FirstStart`] and [`Join`], and what
//! reaches outside is done by [`FirstStartService`]. This draws the page they
//! are on, out of the parts in `ui::ds::components::start`, and hands on what
//! somebody does.
//!
//! - Return is the main action of the page and nothing where that is neutral.
//!   Escape goes one page back. Neither closes the window of a first start.
//!   From the first page of one more vault, back is the main window.
//! - A secret is in a field only while its page is on the screen. The fields
//!   are emptied when the page changes, at every lock, and for every file that
//!   comes to the lock screen. The five words never get into a field of the
//!   Kit, see [`slots`].
//! - The tree of VoiceOver has a password only while it shows and VoiceOver
//!   runs.
//! - Whatever starts a motion says what it was started by. After a key nothing
//!   moves, and nothing ever moves next to something that went wrong.
//!
//! `docs/redesign/start-pages.md` has the pages and what is left to check.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, DispatchPhase, Entity, ExternalPaths,
    FileDropEvent, FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, ScrollHandle, SharedString, Styled as _, Subscription, Task,
    Window, canvas, div,
};
use gpui_component::input::{InputEvent, InputState};

use crate::app::actions::{LockVault, START_CONTEXT, menus_follow_the_language};
use crate::app::services::first_start::{self, FirstStartService, LastPage};
use crate::app::services::incoming;
use crate::app::services::join::JoinService;
use crate::app::services::menubar;
use crate::app::services::settings::SettingsStore;
use crate::app::services::shortcuts::ShortcutFields;
use crate::app::start::flow::{FirstStart, Step};
use crate::app::start::join::{Join, Page as JoinPage};
use crate::app::start::purpose::Purpose;
use crate::app::{AppState, Held};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::ds::a11y_prefs;
use crate::ui::ds::components::main_window::{EntryShape, MainAction, QuietVerb};
use crate::ui::ds::components::start::{DropArea, StartFrame};
use crate::ui::ds::components::{after_the_caret, forget_refused_paste};
use crate::ui::ds::{ActiveTokens as _, DsTokens};
use crate::ui::vm::panel::vault_name;
use crate::ui::widgets::secret_input::SecretInput;
use crate::ui::windows::held_file::{HeldFile, key_file_among};
use crate::ui::windows::{input, main};

mod done;
mod existing;
mod join;
mod last_page;
mod make;
mod secret_keys;
mod slots;
#[cfg(test)]
mod tests;
mod window;

use existing::Lock;
use secret_keys::SecretKeys;
use slots::Slots;
#[cfg(test)]
pub(crate) use window::ComesWithTheApp;
pub(crate) use window::{
    closed, cover, fit_with_title, handle, is_in_front_of_the_main_one, is_wanted, open,
    open_another, open_file, open_the_main_window, options_over_the_window_in_front,
    takes_the_place_of, titlebar, with_the_main_window,
};

/// How long the button says "Copied".
const COPIED: Duration = Duration::from_millis(1500);

/// The page on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Step(Step),
    Join(JoinPage),
}

pub struct StartView {
    service: Entity<FirstStartService>,
    state: Entity<AppState>,
    /// The pages of a shared vault, once somebody has gone there.
    joining: Option<(Entity<JoinService>, Subscription)>,
    page: Page,
    /// The one of the service that the page is about.
    round: u64,
    /// Goes up with each page that comes, also with one that was there before.
    /// A dialog is for the visit it was opened on: an answer that comes once
    /// this is another one is about something that is over.
    visit: u64,
    /// The key that led to this page may still be down.
    is_new: bool,
    /// The window's own focus, where nothing on the page has it.
    focus: FocusHandle,
    places: FocusHandle,
    slots: Slots,
    name: Entity<InputState>,
    /// The own password, and the same once more.
    own: Entity<InputState>,
    again: Entity<InputState>,
    link: Entity<InputState>,
    search: Entity<InputState>,
    vaults: ScrollHandle,
    lock: Lock,
    /// Other programs don't see what is typed while this is held.
    keys: SecretKeys,
    /// The button says "Copied" while this runs.
    copied: Option<Task<()>>,
    /// Somebody asked for the browser, and the code for it is on its way.
    opens_browser: bool,
    /// Runs while the page of the code is shown, which says how long the code
    /// is still good for.
    clock: Option<Task<()>>,
    /// The file that is held over the window.
    held: Option<HeldFile>,
    /// The words are not on the page, because a picture of it goes to the
    /// Dock. They come back with the window or on another page.
    covered: bool,
    /// Whether assistive technology runs.
    assistive: bool,
    /// The text size that the window has room for.
    fits: f32,
    /// What the window is called now.
    title: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl StartView {
    pub fn new(
        state: Entity<AppState>,
        purpose: Purpose,
        last_page: Rc<dyn LastPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let service = first_start::begin(&state, purpose, last_page, cx);
        let plain =
            |window: &mut Window, cx: &mut Context<Self>| cx.new(|cx| InputState::new(window, cx));
        let secret = |window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).masked(true));
            SecretInput::made_masked(&input, cx);
            input
        };
        let (name, link, search) = (plain(window, cx), plain(window, cx), plain(window, cx));
        let (own, again) = (secret(window, cx), secret(window, cx));
        let lock = Lock::new(secret(window, cx));
        lock.password.update(cx, |password, cx| {
            let words = after_the_caret(tr!("glossary.password.master"));
            password.set_placeholder(words, window, cx);
        });
        search.update(cx, |search, cx| {
            search.set_placeholder(tr!("join.which.search"), window, cx);
        });
        let slots = Slots::new(cx);
        let shortcuts = ShortcutFields::handle(cx);
        let settings = SettingsStore::handle(cx);
        let mut subscriptions = vec![
            cx.observe_in(&service, window, |view, _, window, cx| {
                view.follow(window, cx)
            }),
            cx.observe_in(&state, window, |view, _, window, cx| {
                view.lock_follows(window, cx);
                cx.notify();
            }),
            // Whatever fills or empties it: the idle lock takes it away.
            cx.observe(&lock.password, |view, password, cx| {
                let is_typed = !password.read(cx).value().is_empty();
                if is_typed && view.lock.stops_saying_no() {
                    cx.notify();
                }
                view.state.update(cx, |state, cx| {
                    state.set_held(Held::Typed, is_typed, cx);
                });
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                if window.is_window_active() {
                    view.lock.back_in_front(cx);
                    view.covered = false;
                }
                // Not with the next picture, as the focus says it: a window
                // that is covered gets none.
                view.secure_input_follows(window, cx);
                cx.notify();
            }),
            // What had it is no longer on the page. A file that is held over
            // the window covers it only for a moment.
            cx.on_focus_lost(window, |view, window, cx| {
                if view.held.is_none() {
                    window.focus(&view.focus, cx);
                }
            }),
            // The shortcut came through, from whatever app.
            cx.observe(&shortcuts, |_, _, cx| cx.notify()),
            // The settings can be open beside this window.
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe_global_in::<DsTokens>(window, |view, window, cx| {
                let text_size = cx.ds().text_size;
                if std::mem::replace(&mut view.fits, text_size) != text_size {
                    window::fit(&view.title, window, cx);
                }
            }),
            input::follow(window, cx),
        ];
        for input in [&name, &own, &again, &link, &search, &lock.password] {
            subscriptions.push(cx.subscribe_in(input, window, Self::field_changed));
        }
        for (n, focus) in slots.focus.iter().enumerate() {
            subscriptions.push(cx.on_focus(focus, window, move |view, window, cx| {
                view.recall(window, cx, |recall| recall.go_to(n));
                view.secure_input_follows(window, cx);
            }));
            subscriptions.push(cx.on_blur(focus, window, |view, window, cx| {
                view.secure_input_follows(window, cx);
            }));
        }
        let mut view = Self {
            service,
            state,
            joining: None,
            page: Page::Step(Step::Over),
            round: 0,
            visit: 0,
            is_new: true,
            focus: cx.focus_handle(),
            places: cx.focus_handle(),
            slots,
            name,
            own,
            again,
            link,
            search,
            vaults: ScrollHandle::new(),
            lock,
            keys: SecretKeys::default(),
            copied: None,
            opens_browser: false,
            clock: None,
            held: None,
            covered: false,
            assistive: false,
            fits: cx.ds().text_size,
            title: window::title(purpose),
            _subscriptions: subscriptions,
        };
        view.follow(window, cx);
        view
    }

    fn flow<'a>(&self, cx: &'a App) -> &'a FirstStart {
        self.service.read(cx).flow()
    }

    /// Everything that only moves between the pages.
    fn act<R>(&self, cx: &mut Context<Self>, what: impl FnOnce(&mut FirstStart) -> R) -> R {
        self.service.update(cx, |service, cx| service.act(cx, what))
    }

    fn joins<'a>(&self, cx: &'a App) -> Option<&'a Join> {
        self.joining.as_ref().map(|(join, _)| join.read(cx).join())
    }

    // ---------------------------------------------- from page to page --

    fn page_now(&self, cx: &App) -> Page {
        match (self.flow(cx).step(), self.joins(cx)) {
            (Step::Join, Some(join)) => Page::Join(join.page()),
            (step, _) => Page::Step(step),
        }
    }

    /// Something in the first start changed.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_joining(window, cx);
        let page = self.page_now(cx);
        if page == Page::Step(Step::Over) {
            if self.page != page {
                // The window stands for a moment longer, and keeps nothing.
                let before = std::mem::replace(&mut self.page, page);
                self.page_changed(before, window, cx);
            }
            window::hand_over(window, cx);
            return;
        }
        let round = self.service.read(cx).round();
        if (page, round) != (self.page, self.round) {
            let before = std::mem::replace(&mut self.page, page);
            self.round = round;
            self.page_changed(before, window, cx);
        }
        self.code_follows(cx);
        self.lock_follows(window, cx);
        cx.notify();
    }

    fn follow_joining(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let joining = self.service.read(cx).joining();
        if self.joining.as_ref().map(|(join, _)| join) == joining.as_ref() {
            return;
        }
        self.joining = joining.map(|join| {
            let follows = cx.observe_in(&join, window, |view, _, window, cx| {
                view.follow(window, cx);
            });
            (join, follows)
        });
    }

    /// Empties what belongs to the page before, fills in what the new one
    /// begins with, and puts the caret where it is needed. A page that stays
    /// through a lock begins anew as well.
    fn page_changed(&mut self, before: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.visit += 1;
        self.is_new = true;
        self.copied = None;
        self.held = None;
        self.covered = false;
        self.slots.forget();
        self.lock.leave();
        self.keys = SecretKeys::default();
        let fields = [&self.own, &self.again, &self.lock.password];
        for field in fields.map(Clone::clone) {
            SecretInput::empty(&field, window, cx);
        }
        match self.page {
            Page::Step(Step::Place) => {
                let name = self.flow(cx).typed_name().to_owned();
                self.fill(&self.name.clone(), &name, window, cx);
                if name.is_empty() {
                    self.focus_field(&self.name.clone(), window, cx);
                } else {
                    window.focus(&self.places, cx);
                }
            }
            Page::Step(Step::Own) => {
                // Whoever comes back to look finds it there, and shown.
                let own = zeroize::Zeroizing::new(self.flow(cx).own().to_owned());
                self.fill(&self.own.clone(), &own, window, cx);
                self.own
                    .update(cx, |own, cx| own.set_masked(false, window, cx));
                self.focus_field(&self.own.clone(), window, cx);
            }
            Page::Step(Step::Confirm) if self.flow(cx).takes_own() => {
                self.focus_field(&self.again.clone(), window, cx);
            }
            Page::Step(Step::Confirm) => {
                let at = self.flow(cx).recall().at();
                window.focus(&self.slots.focus[at], cx);
            }
            Page::Join(JoinPage::Link) => {
                let link = self.joins(cx).map(|join| join.typed().to_owned());
                self.fill(&self.link.clone(), &link.unwrap_or_default(), window, cx);
                self.focus_field(&self.link.clone(), window, cx);
            }
            Page::Join(JoinPage::Which) => {
                if before != self.page {
                    self.fill(&self.search.clone(), "", window, cx);
                }
                self.vaults.scroll_to_item(0);
                self.focus_field(&self.search.clone(), window, cx);
            }
            // The lock screen as well: its field gets the caret once it is
            // there.
            _ => window.focus(&self.focus, cx),
        }
    }

    fn fill(
        &mut self,
        field: &Entity<InputState>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if &*field.read(cx).value() != text {
            field.update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
        }
        forget_refused_paste(field, cx);
    }

    fn focus_field(&self, field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        field.update(cx, |field, cx| field.focus(window, cx));
    }

    /// Takes every secret off the page. They are all still there: an eye shows
    /// a password again, and the words, which have none, come back with the
    /// window or on another page.
    fn cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.covered = true;
        for field in [&self.own, &self.again, &self.lock.password] {
            field.update(cx, |field, cx| field.set_masked(true, window, cx));
        }
        self.act(cx, |flow| flow.show_secret(false));
    }

    fn is_focused(field: &Entity<InputState>, window: &Window, cx: &App) -> bool {
        field.read(cx).focus_handle(cx).is_focused(window)
    }

    // -------------------------------------------------------- the keys --

    fn field_changed(
        &mut self,
        field: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let text = zeroize::Zeroizing::new(field.read(cx).value().to_string());
                self.text_changed(field, &text, window, cx);
            }
            // One press is one step here as well.
            InputEvent::PressEnter { .. } if key_repeat::is_a_repeat() => {}
            InputEvent::PressEnter { .. } => self.go_on(window, cx),
            InputEvent::Focus | InputEvent::Blur => {
                self.secure_input_follows(window, cx);
                cx.notify();
            }
        }
    }

    fn text_changed(
        &mut self,
        field: &Entity<InputState>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.somebody_types(cx);
        match self.page {
            Page::Step(Step::Place) if field == &self.name => {
                if text != self.flow(cx).typed_name() {
                    self.act(cx, |flow| flow.type_name(text));
                }
            }
            Page::Step(Step::Own) if field == &self.own => {
                if text != self.flow(cx).own() {
                    self.act(cx, |flow| flow.type_own(text));
                }
            }
            Page::Step(Step::Confirm) if field == &self.again => {
                self.recall(window, cx, |recall| recall.type_own(text));
            }
            Page::Step(Step::Unlock) if field == &self.lock.password => {
                // The question about a slow vault waits while somebody types.
                cx.notify();
            }
            Page::Join(JoinPage::Link) if field == &self.link => {
                self.join_act(cx, |join| {
                    if join.typed() != text {
                        join.type_link(text);
                    }
                    None
                });
            }
            Page::Join(JoinPage::Which) if field == &self.search => {
                self.join_act(cx, |join| {
                    join.type_search(text);
                    None
                });
                self.vaults.scroll_to_item(0);
            }
            _ => {}
        }
    }

    /// What is typed on this page was not left behind before the Mac slept.
    fn somebody_types(&self, cx: &mut Context<Self>) {
        let typed = match self.page {
            Page::Step(Step::Unlock) => Held::Typed,
            _ => Held::NewPassword,
        };
        self.state.update(cx, |state, _| state.held_changed(typed));
    }

    /// A key that is still down from the page before does nothing on this one.
    /// It would type into a field somebody has not even seen yet.
    fn any_key_down(&mut self, key: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_new &= key.is_held;
        if self.is_new {
            cx.stop_propagation();
        }
    }

    /// ⌘L, as in the main window.
    fn on_lock(&mut self, _: &LockVault, _: &mut Window, cx: &mut Context<Self>) {
        cx.defer(|cx| {
            menubar::lock_all(cx);
        });
    }

    /// A key that no field and no button took.
    fn key_down(&mut self, key: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = &key.keystroke;
        let held = pressed.modifiers;
        if self.slot_key(key, window, cx) {
            cx.stop_propagation();
            return;
        }
        if held.modified() {
            return;
        }
        let taken = match (pressed.key.as_str(), self.page) {
            // One press is one step, however long it is held.
            ("enter" | "escape", _) if key.is_held => true,
            // A button with the focus has its own Return.
            ("enter", _) if self.focus_is_on_the_page(window, cx) => {
                self.go_on(window, cx);
                true
            }
            // What is open closes first.
            ("escape", Page::Step(Step::Sheet)) if self.flow(cx).secret_to_copy().is_some() => {
                self.act(cx, |flow| flow.show_secret(false));
                true
            }
            ("escape", _) => {
                self.back(cx);
                true
            }
            ("1", Page::Step(Step::Welcome)) => {
                self.act(cx, FirstStart::new_vault);
                true
            }
            ("2", Page::Step(Step::Welcome)) => {
                self.act(cx, FirstStart::existing_file);
                true
            }
            ("3", Page::Step(Step::Welcome)) => {
                self.join_one(cx);
                true
            }
            ("up" | "left", Page::Step(Step::Place)) => self.move_place(-1, window, cx),
            ("down" | "right", Page::Step(Step::Place)) => self.move_place(1, window, cx),
            ("up", Page::Join(JoinPage::Which)) => self.move_vault(-1, cx),
            ("down", Page::Join(JoinPage::Which)) => self.move_vault(1, cx),
            _ => false,
        };
        if taken {
            cx.stop_propagation();
        }
    }

    /// Whether Return is about the page, and not about a button that has the
    /// focus.
    fn focus_is_on_the_page(&self, window: &Window, cx: &App) -> bool {
        self.focus.is_focused(window)
            || self.places.is_focused(window)
            || self.slots.focused(window).is_some()
            || window.focused(cx).is_none()
    }

    /// The main action.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.page {
            Page::Step(step) => match step {
                Step::Place => {
                    self.service
                        .update(cx, |service, cx| service.place_done(cx));
                }
                Step::Words => self.act(cx, FirstStart::words_done),
                Step::Own => self.act(cx, FirstStart::own_done),
                Step::Confirm => self.check(window, cx),
                Step::Sheet => self.sheet_action(window, cx),
                Step::Open | Step::Elsewhere => self.choose_a_file(window, cx),
                Step::Unlock => self.unlock(window, cx),
                Step::Ready => self.act(cx, FirstStart::ready_done),
                Step::Reach => self.finish(cx),
                Step::Welcome | Step::Join | Step::Over => {}
            },
            Page::Join(page) => self.join_goes_on(page, cx),
        }
    }

    /// Return, the button, or the space after the fifth word.
    fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.service.update(cx, |service, cx| service.check(cx));
        if self.page != Page::Step(Step::Confirm) {
            return;
        }
        let flow = self.flow(cx);
        let (own, was_wrong) = (flow.takes_own(), flow.recall().own_was_wrong());
        if flow.is_making() {
            // It was right, and nobody needs it any more.
            SecretInput::empty(&self.again, window, cx);
        } else if own && was_wrong {
            // Gone, as on the lock screen.
            self.fill(&self.again.clone(), "", window, cx);
            self.focus_field(&self.again.clone(), window, cx);
        } else if !own && !flow.recall().wrong().is_empty() {
            let at = flow.recall().at();
            window.focus(&self.slots.focus[at], cx);
        }
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.service.update(cx, |service, cx| service.back(cx));
    }

    /// To the vault. The main window can be open already, with an entry of
    /// another one that is not saved. Then it asks about that, and this window
    /// stays until there is an answer.
    fn finish(&mut self, cx: &mut Context<Self>) {
        let (view, visit) = (cx.weak_entity(), self.visit);
        let again = move |cx: &mut App| {
            let _ = view.update(cx, |view, cx| {
                // Somebody who left the page and came back has not pressed
                // anything there yet.
                if view.visit == visit {
                    view.finish(cx);
                }
            });
        };
        if self.service.read(cx).leaves_another_vault(cx) && first_start::holds_an_entry(again, cx)
        {
            return;
        }
        self.service.update(cx, |service, cx| service.finish(cx));
    }

    // --------------------------------------------- what pages share --

    /// The button at the foot of a page.
    fn main_action(
        &self,
        label: impl Into<SharedString>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> MainAction {
        MainAction::new("start-main", EntryShape::default(), label.into())
            .calm(!window.is_window_active())
            .on_click(cx.listener(|view, _, window, cx| view.go_on(window, cx)))
    }

    fn verb(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        does: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> QuietVerb {
        QuietVerb::new(id, label.into())
            .on_click(cx.listener(move |view, _, window, cx| does(view, window, cx)))
    }

    /// Says "Copied" on the button for a moment.
    fn note_copied(&mut self, cx: &mut Context<Self>) {
        self.copied = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = view.update(cx, |view, cx| {
                view.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    // --------------------------------------------- a file from outside --

    fn drop_files(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go(window, cx);
        if let Some(file) = key_file_among(files)
            && self.wants_a_password(window, cx)
        {
            self.use_key_file(Some(file.clone()), window, cx);
        } else if let Some(file) = incoming::one_of(files.paths()) {
            self.take_file(file.clone(), cx);
        }
    }

    fn take_file(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        incoming::open(file, cx);
    }

    /// The page is back, and with it the caret where it was.
    fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.held.take().is_some() {
            self.lock_follows(window, cx);
            cx.notify();
        }
    }

    fn hold_files(&mut self, files: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flow(cx).takes_a_file() {
            return;
        }
        let held = Some(HeldFile::of(files, self.wants_a_password(window, cx)));
        if self.held != held {
            self.held = held;
            self.lock_follows(window, cx);
            cx.notify();
        }
    }

    /// The file is over the window no longer. It may be over another one of
    /// FerrisPass at once, so whether there is one in the air does not tell.
    fn note_files_leaving(view: Entity<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &FileDropEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && matches!(event, FileDropEvent::Exited) {
                        view.update(cx, |view, cx| view.let_go(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn held_file(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<DropArea> {
        if self.held.is_some() && !(cx.has_active_drag() && self.flow(cx).takes_a_file()) {
            cx.defer_in(window, Self::let_go);
            return None;
        }
        self.held.as_ref().map(HeldFile::area)
    }

    // -------------------------------------------------------- drawing --

    /// Whether the page says that something went wrong. Nothing slides beside
    /// that.
    fn went_wrong(&self, cx: &App) -> bool {
        let flow = self.flow(cx);
        match self.page {
            Page::Step(Step::Place) => flow.failure().is_some(),
            Page::Step(Step::Open) => flow.file_trouble().is_some(),
            Page::Step(Step::Unlock) => {
                let prompt = self.service.read(cx).prompt(cx);
                prompt.is_some_and(|prompt| prompt.error.is_some())
            }
            Page::Step(_) => false,
            Page::Join(JoinPage::Blocked | JoinPage::NoAccess) => true,
            Page::Join(_) => self.joins(cx).is_some_and(|join| join.trouble().is_some()),
        }
    }

    fn frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> StartFrame {
        match self.page {
            Page::Step(step) => match step {
                Step::Welcome => self.welcome(cx),
                Step::Place => self.place(window, cx),
                Step::Words => self.words(window, cx),
                Step::Own => self.own(window, cx),
                Step::Confirm => self.repeat(window, cx),
                Step::Sheet => self.sheet(window, cx),
                Step::Open => self.open(window, cx),
                Step::Elsewhere => self.elsewhere(window, cx),
                Step::Unlock => self.locked(window, cx),
                Step::Ready => self.ready(window, cx),
                Step::Reach => self.reach(window, cx),
                Step::Join | Step::Over => self.welcome(cx),
            },
            Page::Join(page) => self.joining(page, window, cx),
        }
    }
}

fn file_name(file: &std::path::Path) -> &str {
    file.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
}

fn two_lines(first: SharedString, second: SharedString) -> SharedString {
    format!("{first}\n{second}").into()
}

/// Whether VoiceOver runs, as macOS says.
fn voiceover_running() -> bool {
    a11y_prefs::read().voiceover
}

impl Focusable for StartView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for StartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        menus_follow_the_language(cx);
        self.name_the_window(window, cx);
        // VoiceOver can come and go while the window is in front. GPUI draws
        // anew for that.
        self.assistive = voiceover_running();
        let held = self.held_file(window, cx);
        let frame = self
            .frame(window, cx)
            .behind(main::moves_the_window("start-strip", window, cx))
            .instead(held)
            .still(self.went_wrong(cx));
        let back = cx.listener(|view: &mut Self, _: &ClickEvent, _, cx| view.back(cx));
        let frame: AnyElement = match (self.goes_back(cx), self.leads_out(cx)) {
            (true, true) => frame.cancel(tr!("common.cancel"), back).into_any_element(),
            (true, false) => frame.back(tr!("common.back"), back).into_any_element(),
            (false, _) => frame.into_any_element(),
        };
        div()
            .id("start-window")
            .debug_selector(|| "fp-start-window".into())
            .key_context(START_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .on_action(cx.listener(Self::on_lock))
            .capture_key_down(cx.listener(Self::any_key_down))
            .on_key_down(cx.listener(Self::key_down))
            .on_drag_move(cx.listener(
                |view, held: &gpui::DragMoveEvent<ExternalPaths>, window, cx| {
                    let files = held.drag(cx).clone();
                    view.hold_files(&files, window, cx);
                },
            ))
            .on_drop(cx.listener(|view, files: &ExternalPaths, window, cx| {
                view.drop_files(files, window, cx);
            }))
            .child(input::pointer_activity())
            .child(Self::note_files_leaving(cx.entity()))
            .child(frame)
    }
}

impl StartView {
    /// The vault in the main window, for the first page of one more.
    fn neighbour(&self, cx: &App) -> Option<SharedString> {
        if !self.flow(cx).purpose().is_another() {
            return None;
        }
        let vault = self.state.read(cx).current_vault_path()?;
        Some(vault_name(&vault))
    }

    /// The window for one more vault is the first start once there is no other
    /// vault left, and another language has another name for it.
    fn name_the_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let title = window::title(self.flow(cx).purpose());
        if self.title != title {
            self.title = title.clone();
            window.defer(cx, move |window, _| window.set_window_title(&title));
        }
    }

    /// Whether the way back from this page is the main window.
    fn leads_out(&self, cx: &App) -> bool {
        self.flow(cx).purpose().is_another()
            && matches!(
                self.page,
                Page::Step(Step::Place) | Page::Join(JoinPage::Link)
            )
    }

    /// Whether the page has a way back. The welcome is the first one, and on
    /// the pages of a vault that exists there is nothing to go back to.
    fn goes_back(&self, cx: &App) -> bool {
        let is_making = self.flow(cx).is_making();
        !is_making
            && !matches!(
                self.page,
                Page::Step(Step::Welcome | Step::Sheet | Step::Ready | Step::Over)
            )
    }
}
