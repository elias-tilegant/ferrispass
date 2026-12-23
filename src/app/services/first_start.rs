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
//! - The shortcut and the login item belong to the settings. [`LastPage`] is
//!   what the first start needs of them.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{App, AppContext as _, Context, Entity, Global, Subscription};

use super::emergency_sheet;
use super::join::{JoinService, Joined};
use super::lock::{self, Locked};
use crate::app::AppState;
use crate::app::start::flow::{Contents, Create, FirstStart, Step, Vault};
use crate::app::start::make::{Made, make};
use crate::app::start::sheet::EmergencySheet;
use crate::app::start::{Folders, Place};
use crate::app::state::Held;
use crate::keepass::create::is_taken;
use crate::keepass::password_rule::WordLanguage;
use crate::platform::person;

/// The shortcut for Quick Access, on the page that lets somebody try it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// macOS did not set it up, or it is switched off.
    NotSetUp,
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
    /// The vault behind the chosen file. For one in iCloud Drive this is the
    /// copy on this Mac.
    opened: Option<PathBuf>,
    /// The pages of a shared vault, while they are needed.
    join: Option<(Entity<JoinService>, Subscription)>,
    _subscriptions: [Subscription; 3],
}

/// Whether somebody opens FerrisPass for the first time: it knows no vault.
pub fn is_due(state: &AppState) -> bool {
    state.recents().is_empty() && state.current_vault_path().is_none()
}

/// The first start that is under way.
pub fn running(cx: &App) -> Option<Entity<FirstStartService>> {
    cx.try_global::<Running>().map(|running| running.0.clone())
}

/// Begins a first start, or goes on with the one that is under way. For the
/// window that shows it.
pub fn begin(
    state: &Entity<AppState>,
    last_page: Rc<dyn LastPage>,
    cx: &mut App,
) -> Entity<FirstStartService> {
    if let Some(running) = running(cx) {
        return running;
    }
    let service =
        cx.new(|cx| FirstStartService::new(state.clone(), last_page, Folders::here(), cx));
    cx.set_global(Running(service.clone()));
    service
}

/// The window is closed, or the main window has taken over. The secrets are
/// wiped. A vault that was made or opened stays.
pub fn end(cx: &mut App) {
    if let Some(running) = running(cx) {
        running.update(cx, |service, cx| {
            service.leave_page(cx);
            service.act(cx, FirstStart::lock);
        });
        cx.remove_global::<Running>();
    }
}

fn word_language() -> WordLanguage {
    match crate::i18n::current_language() {
        crate::i18n::Language::German => WordLanguage::German,
        crate::i18n::Language::English => WordLanguage::English,
    }
}

impl FirstStartService {
    fn new(
        state: Entity<AppState>,
        last_page: Rc<dyn LastPage>,
        folders: Folders,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = crate::tr!("start.place.first_name").to_string();
        let locks = lock::install(&state, cx);
        Self {
            flow: FirstStart::new(folders, word_language(), name, person::names()),
            last_page,
            opened: None,
            join: None,
            _subscriptions: [
                cx.subscribe(&locks, |service, _, _: &Locked, cx| service.locked(cx)),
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

    /// Everything that only moves between the pages.
    pub fn act<R>(&mut self, cx: &mut Context<Self>, what: impl FnOnce(&mut FirstStart) -> R) -> R {
        let before = self.flow.step();
        let answer = what(&mut self.flow);
        let now = self.flow.step();
        if (before == Step::Reach) != (now == Step::Reach) {
            self.last_page.on_page(now == Step::Reach, cx);
        }
        if !self.flow.is_joining() {
            self.join = None;
        }
        let has_secret = self.flow.holds_a_secret();
        self.state.update(cx, |state, cx| {
            state.set_held(Held::NewPassword, has_secret, cx);
        });
        cx.notify();
        answer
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
        let went = self.act(cx, FirstStart::back);
        if went && leaves_lock_screen {
            self.opened = None;
            self.state
                .update(cx, |state, cx| state.leave_lock_screen(cx));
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
        let create = self.act(cx, |flow| flow.place_done(is_taken));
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
        let copies = self.flow.folders().on_this_mac();
        let made = cx.background_spawn(async move { make(create, &copies) });
        let state = self.state.clone();
        // Not kept with the window: a vault that is there has to be known,
        // whoever still looks.
        cx.spawn(async move |service, cx| {
            let made = made.await;
            let answer = made.as_ref().map(|_| ()).map_err(|why| *why);
            let stays_unlocked = service
                .update(cx, |service, cx| {
                    service.act(cx, |flow| flow.made(&chosen, answer))
                })
                .unwrap_or(false);
            let Ok(Made { file, vault }) = made else {
                return;
            };
            state.update(cx, |state, cx| {
                if stays_unlocked {
                    state.show_new_vault(file, vault, cx);
                } else {
                    state.remember_new_vault(file, cx);
                }
            });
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

    /// Opens the print dialog. The page stays, because now somebody has to
    /// write.
    pub fn print_sheet(&mut self, cx: &mut Context<Self>) {
        let Some(sheet) = self.sheet() else {
            return;
        };
        let printed = emergency_sheet::print(&sheet, cx);
        cx.spawn(async move |service, cx| {
            if printed.await {
                let _ = service.update(cx, |service, cx| service.act(cx, FirstStart::sheet_is_out));
            }
        })
        .detach();
    }

    /// Writes the PDF to where the dialog said.
    pub fn save_sheet(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        let Some(sheet) = self.sheet() else {
            return;
        };
        let saved = emergency_sheet::save_pdf(&sheet, file, cx);
        cx.spawn(async move |service, cx| {
            let saved = saved.await.is_ok();
            let _ = service.update(cx, |service, cx| {
                service.act(cx, |flow| flow.pdf_saved(saved));
            });
        })
        .detach();
    }

    // A file that is there already.

    /// A file was chosen, dropped on the window or opened in the Finder.
    /// False if this first start does not take it.
    pub fn take_file(&mut self, file: PathBuf, cx: &mut Context<Self>) -> bool {
        if !self.act(cx, |flow| flow.take_file(&file)) {
            return false;
        }
        let copies = self.flow.folders().on_this_mac();
        let opened = self
            .state
            .update(cx, |state, cx| state.open_vault_file(file, &copies, cx));
        self.opened = Some(opened);
        true
    }

    // A shared vault.

    /// "Join a shared vault". The window shows the pages of what this
    /// returns.
    pub fn join(&mut self, cx: &mut Context<Self>) -> Option<Entity<JoinService>> {
        self.act(cx, FirstStart::join);
        if self.flow.step() == Step::Join && self.join.is_none() {
            let state = self.state.clone();
            let join = cx.new(|cx| JoinService::new(state, cx));
            let joined = cx.subscribe(&join, |service, _, Joined(copy), cx| {
                service.opened = Some(copy.clone());
                service.act(cx, |flow| flow.joined(copy));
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
        if self.flow.step() != Step::Unlock {
            return;
        }
        let Some(file) = &self.opened else {
            return;
        };
        let state = state.read(cx);
        let contents: Option<Contents> = state.contents_of(file);
        if let Some(contents) = contents {
            self.act(cx, |flow| flow.unlocked(contents));
        } else if state.fetching_failed() {
            self.not_fetched(cx);
        }
    }

    fn not_fetched(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        self.act(cx, FirstStart::not_fetched);
        self.state
            .update(cx, |state, cx| state.leave_lock_screen(cx));
    }

    /// Everything is locked. The lock screen of a chosen file goes on with
    /// that file.
    fn locked(&mut self, cx: &mut Context<Self>) {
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

    // The end.

    pub fn shortcut(&self, cx: &App) -> Shortcut {
        self.last_page.shortcut(cx)
    }

    /// Whether the last page shows the switch for the login item.
    pub fn can_open_at_login(&self) -> bool {
        self.last_page.can_open_at_login()
    }

    /// To the vault, from either of the last two pages. The window closes
    /// after this, and [`end`] is the end.
    pub fn finish(&mut self, cx: &mut Context<Self>) {
        let finished = self.act(cx, FirstStart::finish);
        if let Some(on) = finished.and_then(|finished| finished.open_at_login)
            && self.last_page.can_open_at_login()
        {
            self.last_page.open_at_login(on, cx);
        }
    }

    /// Whether the vault at the end was made here.
    pub fn made_a_vault(&self) -> bool {
        matches!(self.flow.vault(), Some(Vault::New { .. }))
    }
}

#[cfg(test)]
mod tests;
