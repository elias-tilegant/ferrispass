//! The first start, wired to the app. [`FirstStart`] decides which page
//! comes next. This does what the pages ask for: it makes the vault, opens a
//! file, prints the sheet, and wipes the secrets when something else ends
//! them.
//!
//! - There is one first start at a time. A window shows it and calls
//!   [`FirstStartService::act`] for everything that only moves between pages,
//!   and the functions next to it for everything that reaches outside.
//! - A lock, closing the window and quitting wipe the words. The lock hears
//!   of them through `AppState::has_anything_to_lock`, so that a Mac that
//!   goes to sleep on the page with the words does not keep them.
//! - The key of a new vault takes about a second, and it is made in the
//!   background. If the window or a lock comes in between, the vault is made
//!   all the same and stays locked: nobody may find it unlocked, and nobody
//!   is to lose it.
//! - One more vault takes the same way beside the main window, see
//!   [`another`], and there the lock screen of a shared one is not that of the
//!   app, see [`lock_screen`].
//! - The shortcut and the login item belong to the settings. [`LastPage`] is
//!   what the first start needs of them.

mod another;
mod fetched;
mod lock_screen;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, Subscription, WeakEntity,
};

use super::emergency_sheet;
use super::join::{JoinService, Joined};
use super::lock::{self, LockReason, LockWaits, Locked};
use crate::app::start::flow::{Contents, Create, FirstStart, Step, Vault, is_keepass};
use crate::app::start::make::{Made, make};
use crate::app::start::purpose::Purpose;
use crate::app::start::sheet::EmergencySheet;
use crate::app::start::{Folders, Place};
use crate::app::state::Held;
use crate::app::time::wall_clock;
use crate::app::{AppState, PasswordChange, with_shared_shell};
use crate::keepass::password_rule::WordLanguage;
use crate::platform::person;
use crate::sync::shared_vault::Stop;
use crate::ui::windows::start::open_the_main_window;
use lock_screen::Beside;

/// The shortcut for Quick Access, on the page that lets somebody try it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// macOS did not set it up.
    NotSetUp,
    /// Somebody has switched it off in the settings.
    Off,
    Ready {
        /// The names of the keys to hold, for a sentence.
        held: Vec<String>,
        /// The last key.
        key: String,
        /// The signs of all of them, such as ⌃⌥⌘P.
        signs: String,
        /// It came through once since the page is shown.
        worked: bool,
    },
}

/// What the last page needs from the settings.
pub trait LastPage {
    fn shortcut(&self, cx: &App) -> Shortcut;
    /// Whether the chest is in the menu bar.
    fn has_menu_bar_icon(&self, cx: &App) -> bool;
    /// The page with the shortcut came up or was left.
    fn on_page(&self, shown: bool, cx: &mut App);
    /// Whether there is a switch for the login item. Without one the page
    /// does not promise anything.
    fn can_open_at_login(&self) -> bool;
    fn open_at_login(&self, on: bool, cx: &mut App);
}

struct Running(Entity<FirstStartService>);

impl Global for Running {}

pub struct FirstStartService {
    flow: FirstStart,
    state: Entity<AppState>,
    last_page: Rc<dyn LastPage>,
    /// The vault behind the chosen file, or behind the one that was made. For
    /// one in iCloud Drive this is the copy on this Mac.
    opened: Option<PathBuf>,
    /// The vault of the page, once it was on the list. A new one gets there a
    /// moment after its page is up.
    listed: Option<PathBuf>,
    /// The lock screen of a shared vault, if it is not that of the app.
    beside: Option<Beside>,
    /// The vault the main window goes to after one more was made or joined.
    to_show: Option<PathBuf>,
    /// A file that was opened in the Finder while the new vault is made.
    waiting: Option<PathBuf>,
    /// Goes up with every lock and with every vault that comes to the lock
    /// screen, also when that is the same one again.
    round: u64,
    /// The print dialog is open.
    is_printing: bool,
    /// The main window was closed, and these pages went with it.
    hides: bool,
    /// The pages of a shared vault, while they are needed.
    join: Option<(Entity<JoinService>, Subscription)>,
    _subscriptions: [Subscription; 4],
}

/// Whether somebody opens FerrisPass for the first time: it knows no vault.
pub fn is_due(state: &AppState) -> bool {
    state.recents().is_empty() && state.current_vault_path().is_none()
}

/// The first start that is under way.
pub fn running(cx: &App) -> Option<Entity<FirstStartService>> {
    cx.try_global::<Running>().map(|running| running.0.clone())
}

/// Begins the pages for `purpose`, or goes on with those that are under way.
/// For the window that shows them.
pub fn begin(
    state: &Entity<AppState>,
    purpose: Purpose,
    last_page: Rc<dyn LastPage>,
    cx: &mut App,
) -> Entity<FirstStartService> {
    if let Some(running) = running(cx) {
        return running;
    }
    let service = cx.new(|cx| FirstStartService::new(state.clone(), purpose, last_page, cx));
    service.update(cx, FirstStartService::begins);
    cx.set_global(Running(service.clone()));
    service
}

/// The window is closed, or the main window has taken over. The secrets are
/// wiped. A vault that was made or opened stays. One that is still on its way
/// here, or waits for its password, is not waited for any more. The answer is
/// the vault the main window goes to, after one more was made or joined.
pub fn end(cx: &mut App) -> Option<PathBuf> {
    let running = running(cx);
    if let Some(running) = &running {
        running.update(cx, |service, cx| {
            service.closes(cx);
            service.leave_page(cx);
            if service.flow.step() == Step::Unlock {
                service.back(cx);
            }
            service.join = None;
            service.act(cx, FirstStart::lock);
            service.state.update(cx, |state, cx| {
                state.set_held(Held::Typed, false, cx);
            });
        });
        cx.remove_global::<Running>();
    }
    running.and_then(|running| running.read(cx).to_show.clone())
}

/// Whether the main window has an entry that is not saved, which another vault
/// would take away. It comes to the front and asks what to do with it, as with
/// every other way to another vault, and does `then` after the answer. The
/// editor of the old window says it once, and the second time goes through.
pub(crate) fn holds_an_entry(then: impl FnOnce(&mut App) + 'static, cx: &mut App) -> bool {
    let holds = with_shared_shell(cx, |shell, cx| shell.draft_keeps_the_vault(then, cx));
    if holds == Some(true) {
        cx.defer(open_the_main_window);
    }
    holds == Some(true)
}

fn word_language() -> WordLanguage {
    match crate::i18n::current_language() {
        crate::i18n::Language::German => WordLanguage::German,
        crate::i18n::Language::English => WordLanguage::English,
    }
}

/// What the name begins with. Whoever makes one more vault gets the name of
/// the first one only if they do not use it yet.
fn first_name(purpose: Purpose, state: &AppState, folders: &Folders) -> String {
    let name = crate::tr!("start.place.first_name").to_string();
    if purpose.is_another() && another::is_used(&name, state, folders) {
        return String::new();
    }
    name
}

fn begin_flow(purpose: Purpose, state: &AppState) -> FirstStart {
    let folders = Folders::here();
    let name = first_name(purpose, state, &folders);
    let (language, about) = (word_language(), person::names());
    match purpose {
        Purpose::First => FirstStart::new(folders, language, name, about),
        Purpose::Another(way) => FirstStart::another(way, folders, language, name, about),
    }
}

impl FirstStartService {
    fn new(
        state: Entity<AppState>,
        purpose: Purpose,
        last_page: Rc<dyn LastPage>,
        cx: &mut Context<Self>,
    ) -> Self {
        let flow = begin_flow(purpose, state.read(cx));
        let locks = lock::install(&state, cx);
        Self {
            flow,
            last_page,
            opened: None,
            listed: None,
            beside: None,
            to_show: None,
            waiting: None,
            round: 0,
            is_printing: false,
            hides: false,
            join: None,
            _subscriptions: [
                cx.subscribe(&locks, |service, _, locked: &Locked, cx| {
                    service.hides = locked.reason == LockReason::WindowClosed;
                    service.locked(cx);
                }),
                cx.subscribe(&locks, |service, _, _: &LockWaits, cx| service.locked(cx)),
                cx.observe(&state, Self::state_changed),
                cx.on_app_quit(|service, cx| {
                    service.act(cx, FirstStart::lock);
                    async {}
                }),
            ],
            state,
        }
    }

    pub fn flow(&self) -> &FirstStart {
        &self.flow
    }

    /// What was typed, counted and asked in an earlier round is over, and an
    /// answer to it comes too late. The page alone does not tell: it can stay
    /// the same through a lock.
    pub fn round(&self) -> u64 {
        self.round
    }

    /// Everything that only moves between the pages.
    pub fn act<R>(&mut self, cx: &mut Context<Self>, what: impl FnOnce(&mut FirstStart) -> R) -> R {
        let before = self.flow.step();
        let answer = what(&mut self.flow);
        if self.was_removed(cx) {
            self.flow.vault_removed();
        }
        let now = self.flow.step();
        if (before == Step::Reach) != (now == Step::Reach) {
            self.last_page.on_page(now == Step::Reach, cx);
        }
        if !self.flow.is_joining() {
            self.join = None;
        }
        if now != Step::Unlock {
            self.beside = None;
        }
        self.note_held(cx);
        cx.notify();
        answer
    }

    /// Tells the state what a lock would wipe here, and that a Mac that wakes
    /// up finds an unlock under way. A lock closes the pages of one more vault,
    /// so there is something to lock for as long as they are there.
    fn note_held(&self, cx: &mut Context<Self>) {
        let is_another = self.flow.purpose().is_another() && self.flow.step() != Step::Over;
        let has_secret = self.flow.holds_a_secret();
        let opens = self.beside.as_ref().is_some_and(Beside::is_opening);
        self.state.update(cx, |state, cx| {
            state.set_held(Held::Pages, is_another, cx);
            state.set_held(Held::NewPassword, has_secret, cx);
            state.set_held(Held::Unlock, opens, cx);
        });
    }

    fn leave_page(&mut self, cx: &mut Context<Self>) {
        if self.flow.step() == Step::Reach {
            self.last_page.on_page(false, cx);
        }
    }

    /// One page back.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.flow.step() == Step::Join
            && let Some((join, _)) = &self.join
            && join.update(cx, |join, cx| join.back(cx))
        {
            return true;
        }
        let leaves_lock_screen = self.flow.step() == Step::Unlock;
        let is_beside = self.beside.is_some();
        let went = self.act(cx, FirstStart::back);
        if went && leaves_lock_screen {
            self.opened = None;
            if !is_beside {
                self.state
                    .update(cx, |state, cx| state.leave_lock_screen(cx));
            }
        }
        went
    }

    // A new vault.

    /// A folder came out of the dialog.
    pub fn folder_chosen(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.act(cx, |flow| flow.choose_place(Place::Folder(folder)));
    }

    /// On from the page of the place.
    pub fn place_done(&mut self, cx: &mut Context<Self>) {
        let places = self.state.read(cx).places();
        let create = self.act(cx, |flow| flow.place_done(|file| places.is_free(file)));
        self.make(create, cx);
    }

    /// Return, the button or the space after the fifth word.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        let create = self.act(cx, FirstStart::check);
        self.make(create, cx);
    }

    fn make(&mut self, create: Option<Create>, cx: &mut Context<Self>) {
        let Some(create) = create else {
            return;
        };
        let chosen = create.path.clone();
        // The words take their time, and the main window is there meanwhile.
        // The disk is asked once more when the file is written.
        let places = self.state.read(cx).places();
        if let Err(why) = places.is_free(&chosen) {
            self.act(cx, |flow| flow.made(&chosen, Err(why)));
            return;
        }
        let is_another = self.flow.purpose().is_another();
        let copies = self.flow.folders().on_this_mac();
        let made = cx.background_spawn(async move { make(create, &copies, &places) });
        let state = self.state.clone();
        // Not kept with the window: a vault that is there has to be known,
        // whoever still looks.
        cx.spawn(async move |service, cx| {
            let made = made.await;
            let answer = made.as_ref().map(|_| ()).map_err(|why| *why);
            let (stays_unlocked, waiting) = service
                .update(cx, |service, cx| {
                    let file = made.as_ref().ok().map(|made| made.file.clone());
                    service.is_about(file, cx);
                    let unlocked = service.act(cx, |flow| flow.made(&chosen, answer));
                    (unlocked, service.waiting.take())
                })
                .unwrap_or_default();
            // The page says what went wrong. That comes first.
            let Ok(Made { file, vault }) = made else {
                return;
            };
            let is_locked_out = state.update(cx, |state, cx| {
                let mut is_in = true;
                if stays_unlocked && is_another {
                    is_in = state.unlock_behind(file.clone(), vault, wall_clock(), cx);
                    state.remember_new_vault(file, cx);
                } else if stays_unlocked {
                    state.show_new_vault(file, vault, cx);
                } else {
                    state.remember_new_vault(file, cx);
                }
                !is_in
            });
            if is_locked_out {
                let _ = service.update(cx, |service, cx| service.locked(cx));
            }
            if let Some(file) = waiting {
                cx.update(|cx| super::incoming::open(file, cx));
            }
        })
        .detach();
    }

    // The emergency sheet.

    /// The sheet for the vault at the end of the way.
    pub fn sheet(&self) -> Option<EmergencySheet> {
        self.flow
            .vault()
            .map(|vault| emergency_sheet::for_vault(vault.file()))
    }

    /// Opens the print dialog on `window`, one at a time. The page stays,
    /// because now somebody has to write.
    pub fn print_sheet(&mut self, window: AnyWindowHandle, cx: &mut Context<Self>) {
        let Some(sheet) = self.sheet().filter(|_| !self.is_printing) else {
            return;
        };
        self.is_printing = true;
        let this = cx.weak_entity();
        let round = self.round;
        let is_wanted = move |cx: &App| {
            this.upgrade().is_some_and(|this| {
                let this = this.read(cx);
                this.flow.step() == Step::Sheet && this.round == round
            })
        };
        let printed = emergency_sheet::print(&sheet, window, is_wanted, cx);
        cx.spawn(async move |service, cx| {
            let is_out = printed.await;
            let _ = service.update(cx, |service, cx| {
                service.is_printing = false;
                if is_out {
                    service.act(cx, FirstStart::sheet_is_out);
                }
            });
        })
        .detach();
    }

    /// Writes `sheet` as a PDF to where the dialog said. Somebody chose that
    /// place and pressed Save, so the file is written also if the window is
    /// gone by now. The sheet holds no secret.
    pub fn save_sheet(this: WeakEntity<Self>, sheet: &EmergencySheet, file: PathBuf, cx: &mut App) {
        let saved = emergency_sheet::save_pdf(sheet, file, cx);
        cx.spawn(async move |cx| {
            let saved = saved.await.is_ok();
            let _ = this.update(cx, |service, cx| {
                service.act(cx, |flow| flow.pdf_saved(saved));
            });
        })
        .detach();
    }

    // A file that is there already.

    /// A file was chosen, dropped on the window or opened in the Finder. False
    /// if it is for the main window, because there is a vault by now. Before
    /// that every file is for this window, also one that it does not open: it
    /// says so, or goes on with what somebody was doing.
    pub fn take_file(&mut self, file: PathBuf, cx: &mut Context<Self>) -> bool {
        if !self.flow.files_are_for_it() {
            return self.takes_another(&file, cx);
        }
        if self.flow.is_making() {
            // Something else must not take the place of a vault that waits.
            if is_keepass(&file) {
                self.waiting = Some(file);
            }
            return true;
        }
        let again = file.clone();
        let opens = move |cx: &mut App| super::incoming::open(again, cx);
        if is_keepass(&file) && holds_an_entry(opens, cx) {
            return true;
        }
        if !self.act(cx, |flow| flow.take_file(&file)) {
            return true;
        }
        let copies = self.flow.folders().on_this_mac();
        let opened = self
            .state
            .update(cx, |state, cx| state.open_vault_file(file, &copies, cx));
        self.is_about(Some(opened), cx);
        self.round += 1;
        // The state says nothing where it has nothing to do.
        self.look_at_the_file(cx);
        true
    }

    /// `file` was chosen because the one on the lock screen cannot be opened.
    /// If this is no vault either, the page for choosing one says so.
    pub fn take_instead(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.act(cx, FirstStart::cannot_be_opened);
        self.opened = None;
        self.state
            .update(cx, |state, cx| state.leave_lock_screen(cx));
        self.take_file(file, cx);
    }

    // A shared vault.

    /// "Join a shared vault". The window shows the pages of what this
    /// returns.
    pub fn join(&mut self, cx: &mut Context<Self>) -> Option<Entity<JoinService>> {
        self.act(cx, FirstStart::join);
        if self.flow.step() == Step::Join && self.join.is_none() {
            let (state, purpose) = (self.state.clone(), self.flow.purpose());
            let join = cx.new(|cx| JoinService::new(state, purpose, cx));
            let joined = cx.subscribe(&join, |service, _, joined: &Joined, cx| {
                let copy = joined.copy.clone();
                service.is_about(Some(copy.clone()), cx);
                service.round += 1;
                if service.flow.purpose().is_another() {
                    service.joined_beside(copy, joined.was_here, cx);
                } else {
                    service.act(cx, |flow| flow.joined(&copy));
                }
            });
            self.join = Some((join, joined));
        }
        self.joining()
    }

    pub fn joining(&self) -> Option<Entity<JoinService>> {
        self.join.as_ref().map(|(join, _)| join.clone())
    }

    /// Where the vault on the lock screen is.
    pub fn opened(&self) -> Option<&Path> {
        self.opened.as_deref()
    }

    fn state_changed(&mut self, state: Entity<AppState>, cx: &mut Context<Self>) {
        let change = self
            .vault_here()
            .and_then(|vault| state.read(cx).password_change(vault));
        if self.flow.has_secret_to_copy() && matches!(change, Some(PasswordChange::Done { .. })) {
            self.act(cx, FirstStart::password_changed);
        }
        if self.is_listed(cx) {
            self.listed = self.vault_of_the_page().map(Path::to_path_buf);
        }
        if self.was_removed(cx) {
            if self.flow.step() == Step::Unlock {
                // Its password would put it on the list again.
                self.back(cx);
                return;
            }
            self.act(cx, FirstStart::vault_removed);
        }
        if self.flow.step() != Step::Unlock {
            // A page says whether the vault is locked.
            cx.notify();
            return;
        }
        if let Some(beside) = &self.beside {
            // Somebody has typed its password in the main window.
            let vault = beside.vault().to_path_buf();
            if state.read(cx).is_unlocked_path(&vault) {
                self.goes_on_with(vault, cx);
            }
            return;
        }
        self.look_at_the_file(cx);
    }

    /// Goes on from the lock screen of a chosen file once that is open, and
    /// back if nobody asks for it.
    fn look_at_the_file(&mut self, cx: &mut Context<Self>) {
        let Some(file) = &self.opened else {
            return;
        };
        let state = self.state.read(cx);
        let contents: Option<Contents> = state.contents_of(file);
        if let Some(contents) = contents {
            self.act(cx, |flow| flow.unlocked(contents));
        } else if self.is_here(cx) || state.is_fetching() {
            // It waits for its password, or is on its way. Another download or
            // sign-in that fails in the main window is nothing to this page.
        } else if state.fetching_failed() {
            self.not_fetched(cx);
        } else {
            // Somebody has gone on in the main window: to another vault, or to
            // an entry, which ends the download. Or a lock waits for its save.
            self.act(cx, FirstStart::back);
            self.opened = None;
        }
    }

    fn not_fetched(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        let is_shared = self.act(cx, FirstStart::not_fetched);
        if let Some((join, _)) = self.join.as_ref().filter(|_| is_shared) {
            let join = join.clone();
            // After a lock, which the pages of the shared vault hear of as
            // well: they forget everything first.
            cx.defer(move |cx| {
                join.update(cx, |join, cx| {
                    join.act(cx, |join| {
                        join.failed(Stop::Other);
                        None
                    });
                });
            });
        }
        self.state
            .update(cx, |state, cx| state.leave_lock_screen(cx));
    }

    /// Everything is locked. The lock screen of a chosen file goes on with
    /// that file.
    fn locked(&mut self, cx: &mut Context<Self>) {
        self.round += 1;
        // The main window asks for the one that was in it.
        self.to_show = None;
        self.act(cx, FirstStart::lock);
        if self.flow.step() != Step::Unlock {
            return;
        }
        match &self.opened {
            Some(file) if file.exists() => {
                let file = file.clone();
                self.state
                    .update(cx, |state, cx| state.request_password(file, cx));
            }
            _ => self.not_fetched(cx),
        }
    }

    /// Whether FerrisPass goes out of sight with these pages.
    pub fn hides(&self) -> bool {
        self.hides
    }

    // The end.

    pub fn shortcut(&self, cx: &App) -> Shortcut {
        self.last_page.shortcut(cx)
    }

    pub fn has_menu_bar_icon(&self, cx: &App) -> bool {
        self.last_page.has_menu_bar_icon(cx)
    }

    /// Whether the page at the end speaks of Touch ID. Nobody offers it later
    /// for a vault that has it already.
    pub fn offers_touch_id_later(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        let has_it = self.vault_here().is_some_and(|it| state.uses_touch_id(it));
        state.biometric_store().is_supported() && !has_it
    }

    /// Whether the last page shows the switch for the login item.
    pub fn can_open_at_login(&self) -> bool {
        self.last_page.can_open_at_login()
    }

    /// To the vault, from either of the last two pages. The window closes
    /// after this, and [`end`] is the end.
    pub fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(finished) = self.act(cx, FirstStart::finish) else {
            return;
        };
        if let Some(vault) = self.vault_here().map(Path::to_path_buf) {
            // Nothing changes if it is on screen. After a lock this is its
            // lock screen.
            self.state
                .update(cx, |state, cx| state.request_password(vault, cx));
        }
        if let Some(on) = finished.open_at_login
            && self.last_page.can_open_at_login()
        {
            self.last_page.open_at_login(on, cx);
        }
    }

    /// Whether the main window shows another vault than the one at the end.
    pub fn leaves_another_vault(&self, cx: &App) -> bool {
        let (shown, _) = self.state.read(cx).vault_on_screen();
        shown.is_some() && shown.as_deref() != self.vault_here()
    }

    /// The file behind the vault at the end. For one in iCloud Drive this is
    /// the copy on this Mac.
    fn vault_here(&self) -> Option<&Path> {
        let vault = self.flow.vault()?;
        Some(self.opened.as_deref().unwrap_or(vault.file()))
    }

    /// The same, and before that the vault that waits for its password.
    fn vault_of_the_page(&self) -> Option<&Path> {
        if self.flow.step() == Step::Unlock {
            self.opened.as_deref()
        } else {
            self.vault_here()
        }
    }

    /// The page is about `vault` from here on. Whatever happened to one before
    /// it, also to the same one, is no news about this one.
    fn is_about(&mut self, vault: Option<PathBuf>, cx: &App) {
        self.listed = vault.clone().filter(|vault| self.knows(vault, cx));
        self.opened = vault;
    }

    /// Whether `vault` is on the list. It is there after a lock as well, and
    /// only removing it takes it off.
    fn knows(&self, vault: &Path, cx: &App) -> bool {
        let known = self.state.read(cx).known_vaults();
        known.iter().any(|known| known.path == vault)
    }

    fn is_listed(&self, cx: &App) -> bool {
        self.vault_of_the_page()
            .is_some_and(|vault| self.knows(vault, cx))
    }

    /// Whether somebody has removed the vault of the page in the settings.
    fn was_removed(&self, cx: &App) -> bool {
        self.listed.is_some()
            && self.listed.as_deref() == self.vault_of_the_page()
            && !self.is_listed(cx)
    }

    /// Whether the vault at the end is locked. A lock can come at any time,
    /// also while the vault is made.
    pub fn is_locked(&self, cx: &App) -> bool {
        let vault = self.vault_here();
        vault.is_some_and(|vault| !self.state.read(cx).is_unlocked_path(vault))
    }

    /// Whether the vault at the end was made here.
    pub fn made_a_vault(&self) -> bool {
        matches!(self.flow.vault(), Some(Vault::New { .. }))
    }
}

#[cfg(test)]
mod tests;
