//! The window that connects a vault with its copy in a cloud: it makes the
//! first one or ties the vault to a file that is there, signs in again for a
//! copy, and says how another Mac gets to the vault.
//!
//! What comes next is decided under `app::connect`, what the pages say in
//! `ui::vm::connect`, and what reaches outside is done by [`CopyService`],
//! [`FileThereService`] and [`SignInAgain`]. This draws the page and carries out
//! what somebody presses.
//!
//! - There is one such window. Asked for again it comes to the front, and is
//!   about something else only if nothing on it would be lost.
//! - Closing it is "Cancel" where that stands on the page. A copy that is on its
//!   way to OneDrive gets there without the window.
//! - A lock closes it, except while somebody signs in again: that needs nothing
//!   of the vault.
//! - Return presses what has the keycap, and only if the key went down a moment
//!   after the page had come. Escape goes one page back, or cancels.
//! - The browser opens once for each press that says so.
//!
//! `docs/redesign/connecting.md` has the pages and what is left to check.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Local};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div,
};

use crate::app::AppState;
use crate::app::actions::{LockVault, START_CONTEXT};
use crate::app::connect::again::{Again, Page as AgainPage};
use crate::app::connect::copy::{Cloud, FirstCopy, Page as CopyPage};
use crate::app::connect::there::{Check, Page as TherePage, There};
use crate::app::services::file_there::FileThereService;
use crate::app::services::first_copy::CopyService;
use crate::app::services::join::{self, JoinService};
use crate::app::services::lock::{self, LockWaits, Locked};
use crate::app::services::menubar;
use crate::app::services::settings::SettingsStore;
use crate::app::services::sign_in_again::SignInAgain;
use crate::app::start::Folders;
use crate::app::start::join::{Code, Join, Page as JoinPage};
use crate::platform::{finder, minimized};
use crate::sync::config::SyncConfig;
use crate::ui::ds::{ActiveTokens as _, DsTokens};
use crate::ui::vm::connect::{self as vm, Act, Block, Facts, Page, Tie, WayOut};
use crate::ui::vm::panel::web_url;
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::settings::{self, with_the_vault_shown};
use crate::ui::windows::{input, main};

mod fields;
mod page;
#[cfg(test)]
mod tests;
mod there;
mod window;

use fields::Fields;
use there::Pointed;

#[cfg(test)]
pub(crate) use window::shown_for_test;
pub(crate) use window::{close_in_front, is_about, minimize_in_front, open};

/// How long a button says "Copied".
const COPIED: Duration = Duration::from_millis(1500);

/// Most answers come sooner, and the page that says that FerrisPass looks would
/// only flash up.
const SOON: Duration = Duration::from_millis(300);

/// How often the page looks at how long the code is still good for.
const CLOCK: Duration = Duration::from_secs(5);

/// Where the switch for iCloud Drive is. Somebody without an Apple Account
/// signs in there first.
const ICLOUD_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.systempreferences.AppleIDSettings";

/// What the window is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum About {
    /// The first copy of a vault, or a file that is there already.
    Copy,
    SignInAgain,
    /// How another Mac gets to a vault that has a copy.
    Elsewhere,
}

/// Where the steps are, for each thing the window is for.
enum Steps {
    Copy(Entity<CopyService>),
    /// A file that is there already, on the way to the copy. Somebody has pointed
    /// to it, or it has the name the copy was going to have.
    There {
        there: Entity<FileThereService>,
        copy: Entity<CopyService>,
        pointed: Option<Pointed>,
    },
    /// Somebody chooses that file.
    Which(Entity<JoinService>, Entity<CopyService>),
    Again(Entity<SignInAgain>),
    Elsewhere,
}

/// Which page is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    Copy(CopyPage),
    There(TherePage),
    Which(JoinPage),
    Again(AgainPage),
    Elsewhere,
}

pub struct ConnectView {
    state: Entity<AppState>,
    vault: PathBuf,
    /// What the window is called now.
    name: SharedString,
    steps: Steps,
    _follows: Vec<Subscription>,
    fields: Fields,
    at: At,
    /// Goes up each time the window begins something else.
    begun: u64,
    /// It is about to close, a moment later. No page comes any more that would keep it.
    closes: bool,
    /// Goes up with each page, so that an answer of a dialog finds its own.
    visit: u64,
    /// When the page came, on GPUI's clock, or when its main button began to do
    /// something else.
    came: Instant,
    /// Nobody pressed anything here for that.
    came_by_itself: bool,
    /// What the main button does.
    does: Option<Act>,
    /// The key that led to this page may still be down.
    is_new: bool,
    /// Read from files, so not for every frame. `None` when something changed.
    facts: Option<Facts>,
    /// How the vault syncs, the last time somebody could read that.
    known: Option<SyncConfig>,
    /// The vault was on the list when the window began with it.
    was_listed: bool,
    /// What takes the vault to other Macs, as the page has it.
    tie: Tie,
    /// When the first sync has worked, for the page that says so.
    synced_at: Option<DateTime<Local>>,
    icloud_is_on: bool,
    /// Something had not reached the copy when somebody began to sign in.
    was_ahead: bool,
    asks_the_it: bool,
    /// The page that says that FerrisPass looks. Until this has run it is the one
    /// before.
    quiet: Option<Task<()>>,
    /// What was on the screen the last time.
    drawn: Option<Page>,
    /// Somebody asked for the browser, and the code for it is on its way.
    opens_browser: bool,
    /// It was opened for the code on the page. The steps of a copy know that
    /// themselves.
    is_in_browser: bool,
    /// What says "Copied" while this runs.
    copied: Option<(Act, Task<()>)>,
    /// The dialog for a folder is open.
    chooses: bool,
    /// Somebody has pressed the main button before what it needs was there.
    pressed_too_soon: bool,
    clock: Option<Task<()>>,
    /// Looks whether the window has got to the Dock.
    to_the_dock: Option<Task<()>>,
    /// The window's own focus, where nothing on the page has it.
    focus: FocusHandle,
    /// The stops for Tab of what somebody chooses from.
    ways: [FocusHandle; 2],
    /// The one the pointer is on.
    points_at: Option<Act>,
    /// The text size that the window has room for.
    fits: f32,
    _subscriptions: Vec<Subscription>,
}

/// Whether FerrisPass syncs now and then without being asked. The pages about a sync
/// that did not work say so.
fn syncs_by_itself(cx: &mut gpui::App) -> bool {
    let settings = SettingsStore::handle(cx);
    settings.read(cx).get().auto_sync_secs_clamped().is_some()
}

impl ConnectView {
    fn new(
        state: Entity<AppState>,
        about: About,
        vault: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locks = lock::install(&state, cx);
        let settings = SettingsStore::handle(cx);
        let ways = [cx.focus_handle(), cx.focus_handle()];
        let mut subscriptions = vec![
            cx.observe_in(&state, window, |view, _, window, cx| {
                view.look_again(window, cx);
            }),
            cx.subscribe_in(&locks, window, |view, _, _: &Locked, window, cx| {
                view.locked(window, cx);
            }),
            cx.subscribe_in(&locks, window, |view, _, _: &LockWaits, window, cx| {
                view.locked(window, cx);
            }),
            // Whether FerrisPass syncs by itself, see `syncs_by_itself`.
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |view, window, cx| {
                if window.is_window_active() {
                    view.is_back(cx);
                } else {
                    view.covers_the_password(window, cx);
                }
                view.guard_the_keys(window, cx);
            }),
            // The yellow button. ⌘M comes through `minimize_in_front`.
            minimized::watch(
                window,
                cx,
                |view| &mut view.to_the_dock,
                Self::is_in_the_dock,
            ),
            // What had it is no longer on the page.
            cx.on_focus_lost(window, |view, window, cx| window.focus(&view.focus, cx)),
            cx.observe_global_in::<DsTokens>(window, |view, window, cx| {
                let text_size = cx.ds().text_size;
                if std::mem::replace(&mut view.fits, text_size) != text_size {
                    window::fit(window, view.name.clone(), cx);
                }
            }),
            input::follow(window, cx),
        ];
        let (fields, follow) = Fields::new(window, cx);
        subscriptions.extend(follow);
        for way in &ways {
            subscriptions.push(cx.on_focus(way, window, |_, _, cx| cx.notify()));
            subscriptions.push(cx.on_blur(way, window, |_, _, cx| cx.notify()));
        }
        let mut view = Self {
            name: window::title(about, &vault, state.read(cx)),
            state,
            vault,
            steps: Steps::Elsewhere,
            _follows: Vec::new(),
            fields,
            at: At::Elsewhere,
            begun: 0,
            closes: false,
            visit: 0,
            came: cx.background_executor().now(),
            came_by_itself: true,
            does: None,
            is_new: true,
            facts: None,
            known: None,
            was_listed: false,
            tie: Tie::Nothing,
            synced_at: None,
            icloud_is_on: Folders::here().icloud_is_on(),
            was_ahead: false,
            asks_the_it: false,
            quiet: None,
            drawn: None,
            opens_browser: false,
            is_in_browser: false,
            copied: None,
            chooses: false,
            pressed_too_soon: false,
            clock: None,
            to_the_dock: None,
            focus: cx.focus_handle(),
            ways,
            points_at: None,
            fits: cx.ds().text_size,
            _subscriptions: subscriptions,
        };
        view.begin(about, false, window, cx);
        view
    }

    /// The first page of what the window is for, for the vault it is about.
    /// `by_press`: a button of this window led to it.
    fn begin(&mut self, about: About, by_press: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.leaves(window, cx);
        let (state, vault) = (self.state.clone(), self.vault.clone());
        self.begun += 1;
        self.closes = false;
        self.known = None;
        let (steps, follows) = match about {
            About::Copy => {
                let copy = cx.new(|cx| CopyService::new(state, vault, cx));
                let follows = cx.observe_in(&copy, window, |view, _, window, cx| {
                    view.follow(window, cx);
                });
                (Steps::Copy(copy), Some(follows))
            }
            About::SignInAgain => {
                let sync = self.state.read(cx).unlocked_vault(&vault);
                self.was_ahead = sync
                    .and_then(|open| open.sync)
                    .is_some_and(|sync| sync.ahead);
                let again = cx.new(|cx| SignInAgain::new(state, vault, cx));
                let follows = cx.observe_in(&again, window, |view, _, window, cx| {
                    view.follow(window, cx);
                });
                (Steps::Again(again), Some(follows))
            }
            About::Elsewhere => (Steps::Elsewhere, None),
        };
        self.steps = steps;
        self._follows = follows.into_iter().collect();
        self.at = self.at_now(cx);
        self.page_changed(by_press, window, cx);
        self.was_listed = self.facts.as_ref().is_some_and(|facts| facts.is_listed);
        // The settings say for which vault this window is there.
        self.state.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn about(&self) -> About {
        match self.steps {
            Steps::Copy(_) | Steps::There { .. } | Steps::Which(..) => About::Copy,
            Steps::Again(_) => About::SignInAgain,
            Steps::Elsewhere => About::Elsewhere,
        }
    }

    /// Somebody wants the window for `vault`, while it is there. It stays what
    /// it is as long as something on it would be lost.
    fn is_asked_for(
        &mut self,
        about: About,
        vault: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_the_same = (self.about(), self.vault.as_path()) == (about, vault);
        if is_the_same || self.is_busy() {
            return;
        }
        self.vault = vault.to_path_buf();
        self.begin(about, false, window, cx);
    }

    fn is_busy(&self) -> bool {
        match self.at {
            At::Copy(page) => !matches!(
                page,
                CopyPage::Where
                    | CopyPage::ICloudOff
                    | CopyPage::Done
                    | CopyPage::Late
                    | CopyPage::NotSignedIn
            ),
            At::There(page) => page == TherePage::Joining || !page.is_tied(),
            At::Which(_) => true,
            At::Again(page) => !matches!(page, AgainPage::Done | AgainPage::NotSynced),
            At::Elsewhere => false,
        }
    }

    /// Whether something goes on here that ends first, or somebody has to read what was
    /// left behind, also for a vault that is not on the list any more.
    fn ends_first(&self) -> bool {
        match self.at {
            At::Copy(page) => matches!(
                page,
                CopyPage::Making | CopyPage::Syncing | CopyPage::MayBeThere
            ),
            At::There(page) => page == TherePage::Joining,
            At::Which(_) => false,
            At::Again(_) | At::Elsewhere => self.is_busy(),
        }
    }

    /// Whether the page offers a sync to a vault that has one by now. Another FerrisPass
    /// can have written the settings meanwhile.
    fn has_a_sync_by_now(&self, cx: &gpui::App) -> bool {
        let offers_one = match self.at {
            At::Copy(page) => !matches!(
                page,
                CopyPage::Making
                    | CopyPage::Syncing
                    | CopyPage::Done
                    | CopyPage::Late
                    | CopyPage::NotSignedIn
                    | CopyPage::MayBeThere
            ),
            At::There(page) => !page.is_tied(),
            At::Which(_) => true,
            At::Again(_) | At::Elsewhere => false,
        };
        let facts = self.facts.as_ref();
        offers_one
            && facts.is_some_and(|facts| facts.settings.is_some())
            && self.state.read(cx).has_another_copy(&self.vault)
    }

    /// Gives the window the name of what it is about, in the language of the
    /// moment. VoiceOver and the menu "Window" have it from there.
    fn name_the_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let name = window::title(self.about(), &self.vault, self.state.read(cx));
        if self.name != name {
            self.name = name.clone();
            window.defer(cx, move |window, _| window.set_window_title(&name));
        }
    }

    // From page to page.

    fn at_now(&self, cx: &gpui::App) -> At {
        match &self.steps {
            Steps::Copy(copy) => At::Copy(copy.read(cx).copy().page()),
            Steps::There { there, .. } => At::There(there.read(cx).there().page()),
            Steps::Which(join, _) => At::Which(join.read(cx).join().page()),
            Steps::Again(again) => At::Again(again.read(cx).again().page()),
            Steps::Elsewhere => At::Elsewhere,
        }
    }

    /// The steps have changed by themselves.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turn(false, window, cx);
    }

    /// Turns to the page the steps are at. One whose main button does something
    /// else by now is another page to somebody who is about to press it.
    fn turn(&mut self, by_press: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.turns_to_the_file(window, cx);
        let at = self.at_now(cx);
        if at != self.at {
            self.at = at;
            self.page_changed(by_press, window, cx);
        } else if self.main_act(cx) != self.does {
            self.page_came(by_press, cx);
        }
        // For a vault that has left the list there is nothing more to do here.
        let is_listed = self.facts.as_ref().is_some_and(|facts| facts.is_listed);
        if self.was_listed && !is_listed && !self.ends_first() {
            self.close(window, cx);
            return;
        }
        if !self.closes && self.has_a_sync_by_now(cx) {
            // After a press as well, nobody expects this page.
            self.begin(About::Elsewhere, false, window, cx);
            return;
        }
        self.browser_follows(cx);
        cx.notify();
    }

    fn page_changed(&mut self, by_press: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.visit += 1;
        self.asks_the_it = false;
        self.copied = None;
        self.pressed_too_soon = false;
        self.points_at = None;
        self.facts = None;
        let facts = self.facts(cx);
        self.tie = facts.tie();
        self.synced_at = facts.sync.as_ref().and_then(|sync| sync.last);
        self.facts = Some(facts);
        let only_looks = match self.at {
            At::Copy(page) => page == CopyPage::Known,
            At::There(page) => page == TherePage::Looking,
            At::Which(page) => page == JoinPage::Looking && self.is_waiting(cx),
            At::Again(_) | At::Elsewhere => false,
        };
        self.quiet = only_looks.then(|| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(SOON).await;
                let _ = view.update(cx, |view, cx| {
                    view.quiet = None;
                    cx.notify();
                });
            })
        });
        self.fields_follow(window, cx);
        self.page_came(by_press, cx);
    }

    fn page_came(&mut self, by_press: bool, cx: &mut Context<Self>) {
        self.does = self.main_act(cx);
        self.came = cx.background_executor().now();
        self.came_by_itself = !by_press;
        self.is_new = true;
    }

    fn main_act(&mut self, cx: &mut Context<Self>) -> Option<Act> {
        self.page(None, cx).main.and_then(|main| main.act)
    }

    /// Whatever is pressed now was meant for the page before.
    fn has_just_come(&self, cx: &Context<Self>) -> bool {
        let now = cx.background_executor().now();
        now.saturating_duration_since(self.came) < QUESTION_RESTS
    }

    /// After a press somebody waits for the next page. One that came by itself is
    /// a surprise.
    fn rests(&self, cx: &Context<Self>) -> bool {
        self.came_by_itself && self.has_just_come(cx)
    }

    /// Something in the app has changed. Once the vault is no longer tied to what
    /// the last pages talk about, they are not true any more.
    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.facts = None;
        let facts = self.facts(cx);
        let tie = facts.tie();
        self.facts = Some(facts);
        let is_last = matches!(
            self.at,
            At::Elsewhere
                | At::Copy(CopyPage::Done | CopyPage::NotSignedIn)
                | At::There(TherePage::Done | TherePage::NotSignedIn)
                | At::Again(AgainPage::Done)
        );
        if is_last && tie != self.tie {
            self.close(window, cx);
            return;
        }
        self.turn(false, window, cx);
    }

    fn close(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.closes = true;
        window::close(self.begun, window, cx);
    }

    /// The window is in front again. Somebody can have been in the System
    /// Settings meanwhile.
    fn is_back(&mut self, cx: &mut Context<Self>) {
        self.icloud_is_on = Folders::here().icloud_is_on();
        if self.at == At::Copy(CopyPage::ICloudOff)
            && let Steps::Copy(copy) = &self.steps
        {
            copy.update(cx, CopyService::icloud);
        }
    }

    /// The pages are about a vault that is open. Signing in again is not.
    fn locked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.steps {
            Steps::Again(_) => self.look_again(window, cx),
            // A moment later, and the password goes at once.
            _ => {
                self.forgets_the_password(window, cx);
                self.close(window, cx);
            }
        }
    }

    /// Closing it means "Cancel". After a lock there is nothing to cancel.
    fn leaves(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaves_the_file(cx);
        self.forgets_the_password(window, cx);
        if let Some(copy) = self.copy() {
            copy.clone().update(cx, CopyService::cancel);
        }
    }

    /// What is known of the vault. Whoever takes it puts it back.
    fn facts(&mut self, cx: &Context<Self>) -> Facts {
        if let Some(facts) = self.facts.take() {
            return facts;
        }
        let others = match &self.steps {
            Steps::Again(again) => again.read(cx).again().others().to_vec(),
            _ => Vec::new(),
        };
        let known = self.known.as_ref();
        let facts = Facts::read(&self.vault, &others, known, self.state.read(cx));
        self.known.clone_from(&facts.settings);
        facts
    }

    /// What the window says now. `points_at` is the way somebody points at.
    fn page(&mut self, points_at: Option<Act>, cx: &mut Context<Self>) -> Page {
        let facts = self.facts(cx);
        let now = SystemTime::now();
        let page = match &self.steps {
            Steps::Copy(copy) => {
                let shown = vm::copy::Shown {
                    icloud_is_on: self.icloud_is_on,
                    points_at,
                    asks_the_it: self.asks_the_it,
                    has_just_asked: self.quiet.is_some(),
                    synced_at: self.synced_at,
                    by_itself: syncs_by_itself(cx),
                };
                vm::copy::page(copy.read(cx).copy(), &facts, shown, now)
            }
            Steps::There { there, .. } => {
                let by_itself = syncs_by_itself(cx);
                let shown = self.about_the_file(by_itself, cx);
                vm::there::page(there.read(cx).there(), &facts, &shown, self.synced_at)
            }
            Steps::Which(join, _) => {
                let shown = vm::which::Shown {
                    asks_the_it: self.asks_the_it,
                    is_in_browser: self.is_in_browser,
                };
                vm::which::page(join.read(cx).join(), &facts, shown, now)
            }
            Steps::Again(again) => {
                let shown = vm::again::Shown {
                    was_ahead: self.was_ahead,
                    asks_the_it: self.asks_the_it,
                    by_itself: syncs_by_itself(cx),
                };
                vm::again::page(again.read(cx).again(), &facts, shown, now)
            }
            Steps::Elsewhere => vm::elsewhere::page(&facts),
        };
        self.facts = Some(facts);
        match self.pressed_too_soon {
            true => page.pressed_too_soon(),
            false => page,
        }
    }

    // What somebody does.

    /// Also while the page is about the file that has the name of the copy.
    fn copy_act(
        &self,
        cx: &mut Context<Self>,
        what: impl FnOnce(&mut CopyService, &mut Context<CopyService>),
    ) {
        if let Steps::Copy(copy)
        | Steps::There {
            copy,
            pointed: None,
            ..
        } = &self.steps
        {
            copy.update(cx, what);
        }
    }

    fn again_act(&self, cx: &mut Context<Self>, what: impl FnOnce(&mut Again) -> bool) {
        if let Steps::Again(again) = &self.steps {
            again.update(cx, |again, cx| again.act(cx, what));
        }
    }

    /// Carries out `act`, if it still stands on the page.
    fn run(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.page(None, cx);
        if !page.acts().contains(&act) || self.quiet.is_some() || self.rests(cx) {
            return;
        }
        match act {
            Act::ICloudDrive => self.copy_act(cx, CopyService::icloud),
            Act::OneDrive => self.copy_act(cx, |copy, cx| copy.act(cx, FirstCopy::one_drive)),
            Act::SystemSettings => cx.open_url(ICLOUD_SETTINGS),
            Act::OtherPlace => self.back(window, cx),
            Act::SignIn => {
                self.opens_browser = true;
                self.copy_act(cx, |copy, cx| copy.act(cx, FirstCopy::sign_in));
                self.which_act(cx, Join::sign_in);
            }
            Act::NewCode => {
                self.is_in_browser = false;
                self.copy_act(cx, |copy, cx| copy.act(cx, FirstCopy::sign_in));
                self.again_act(cx, Again::once_more);
                self.which_act(cx, |join| {
                    join.sign_in_anew();
                    join.sign_in()
                });
            }
            Act::ToTheBrowser | Act::CopyCode => {
                if let Some(code) = self.code(cx) {
                    self.copies(act, code.code, cx);
                }
                if act == Act::ToTheBrowser {
                    self.goes_to_the_browser(cx);
                }
            }
            Act::OpenThePage => self.goes_to_the_browser(cx),
            Act::SaysNo => {
                self.copy_act(cx, |copy, cx| {
                    copy.act(cx, |copy| {
                        copy.browser_says_no();
                        None
                    });
                });
                self.again_act(cx, |again| {
                    again.browser_says_no();
                    false
                });
                self.which_act(cx, |join| {
                    join.browser_says_no();
                    None
                });
            }
            Act::AskTheIt => self.asks_the_it = true,
            Act::CopyLetter => {
                let letter = page.blocks.iter().find_map(|block| match block {
                    Block::Letter(letter) => Some(letter.to_copy()),
                    _ => None,
                });
                self.copies(act, letter.unwrap_or_default(), cx);
            }
            Act::OtherAccount => {
                self.copy_act(cx, |copy, cx| {
                    copy.act(cx, |copy| {
                        copy.another_account();
                        None
                    });
                });
                self.which_act(cx, |join| {
                    join.sign_in_anew();
                    None
                });
            }
            Act::Create => self.copy_act(cx, |copy, cx| copy.act(cx, FirstCopy::create)),
            Act::OtherFolder => self.choose_a_folder(cx),
            Act::SecondCopy => self.copy_act(cx, |copy, cx| {
                copy.act(cx, |copy| {
                    copy.take_second();
                    None
                });
            }),
            Act::TryAgain => self.try_again(cx),
            Act::ItIsThere => self.choose_a_file(window, cx),
            Act::Check => self.check(cx),
            Act::SyncWithIt => self.there_act(cx, There::tie),
            Act::AnotherFile => self.back(window, cx),
            Act::TakeIt => self.which_act(cx, Join::take),
            Act::WithTheLink => self.which_act(cx, Join::link_done),
            Act::WithoutLink => self.which_act(cx, Join::no_link),
            Act::PasteLink => self.which_act(cx, |join| {
                join.other_link();
                None
            }),
            Act::SignInForIt => self.begin(About::SignInAgain, true, window, cx),
            Act::OtherMac => self.begin(About::Elsewhere, true, window, cx),
            Act::ShowTheCopy => {
                if let Some(file) = self.file_there(cx) {
                    finder::show(&file, cx);
                }
            }
            Act::CopyLink => {
                let link = self.facts.as_ref().and_then(Facts::link);
                self.copies(act, link.unwrap_or_default(), cx);
            }
            Act::Unlock => {
                with_the_vault_shown(&self.vault, cx, |_| {});
                self.close(window, cx);
            }
            Act::MainWindow => {
                let (state, vault) = (self.state.clone(), self.vault.clone());
                with_the_vault_shown(&self.vault, cx, move |cx| {
                    state.update(cx, |state, cx| {
                        let _ = state.show_differences(&vault, cx);
                    });
                });
                self.close(window, cx);
            }
            Act::Settings => {
                settings::open(Some(settings::Place::Vault(self.vault.clone())), cx);
                self.close(window, cx);
            }
            Act::Done => self.close(window, cx),
        }
        let is_main = |main: &vm::Main| main.act == Some(act) && main.why_not.is_some();
        // What was missing at the press before has nothing to do with this one.
        self.pressed_too_soon = page.main.as_ref().is_some_and(is_main);
        if self.pressed_too_soon {
            self.types_next(window, cx);
        }
        self.turn(true, window, cx);
    }

    fn try_again(&mut self, cx: &mut Context<Self>) {
        match self.at {
            // The sign-in is stored. What has not worked is the sync.
            At::Again(AgainPage::Done) => {
                let vault = self.vault.clone();
                self.state
                    .update(cx, |state, cx| state.sync_now_for_path(&vault, cx));
                self.facts = None;
            }
            At::Again(_) => self.again_act(cx, Again::once_more),
            At::There(TherePage::Late) => self.there_act(cx, There::sync_again),
            At::There(_) => self.there_act(cx, There::look),
            At::Which(_) => self.which_act(cx, Join::try_again),
            _ => self.copy_act(cx, |copy, cx| copy.act(cx, FirstCopy::once_more)),
        }
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.opens_browser = false;
        if self.back_from_the_file(window, cx) {
            return;
        }
        self.copy_act(cx, |copy, cx| {
            copy.act(cx, |copy| {
                copy.back();
                None
            });
        });
    }

    /// Escape, and the button in the first line.
    fn goes_out(&mut self, way: WayOut, window: &mut Window, cx: &mut Context<Self>) {
        if self.page(None, cx).way_out != Some(way) || self.rests(cx) {
            return;
        }
        match way {
            // A text for somebody else is part of the page before it.
            WayOut::Back if self.asks_the_it => self.asks_the_it = false,
            WayOut::Back => self.back(window, cx),
            // The try ends, and the page stays with what was typed.
            WayOut::Cancel if self.is_checking(cx) => self.no_check(cx),
            WayOut::Cancel => self.close(window, cx),
        }
        self.turn(true, window, cx);
    }

    // The code and the browser.

    fn code(&self, cx: &gpui::App) -> Option<Code> {
        match &self.steps {
            Steps::Copy(copy) => copy.read(cx).copy().code().cloned(),
            Steps::Again(again) => again.read(cx).again().code().cloned(),
            Steps::Which(join, _) => {
                let code = join.read(cx).join().code();
                code.filter(|code| code.is_there()).cloned()
            }
            Steps::There { .. } | Steps::Elsewhere => None,
        }
    }

    /// The page Microsoft names, in the browser.
    fn goes_to_the_browser(&mut self, cx: &mut Context<Self>) {
        let address = self.code(cx).and_then(|code| web_url(&code.address));
        if let Some(address) = address.filter(|address| address.starts_with("https://")) {
            cx.open_url(&address);
        }
        self.is_in_browser = true;
        self.copy_act(cx, |copy, cx| {
            copy.act(cx, |copy| {
                copy.to_the_browser();
                None
            });
        });
        self.again_act(cx, |again| {
            again.to_the_browser();
            false
        });
    }

    /// Opens the browser once the code is there that somebody asked for on the
    /// page before, and keeps the clock of the code going.
    fn browser_follows(&mut self, cx: &mut Context<Self>) {
        match self.at {
            At::Copy(CopyPage::SignIn | CopyPage::Wait) => {}
            At::Which(JoinPage::SignIn) => self.is_in_browser = false,
            At::Copy(CopyPage::Code) | At::Which(JoinPage::Code)
                if std::mem::take(&mut self.opens_browser) =>
            {
                self.goes_to_the_browser(cx);
            }
            _ => self.opens_browser = false,
        }
        let has_a_code = matches!(
            self.at,
            At::Copy(CopyPage::Code | CopyPage::Browser)
                | At::Which(JoinPage::Code)
                | At::Again(AgainPage::Code | AgainPage::Browser)
        );
        if has_a_code == self.clock.is_some() {
            return;
        }
        self.clock = has_a_code.then(|| {
            cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor().timer(CLOCK).await;
                    if view.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
    }

    /// Nothing that is copied here is a secret: a code is for Microsoft's page
    /// and good for minutes, a letter and a link are meant to be sent.
    fn copies(&mut self, act: Act, text: String, cx: &mut Context<Self>) {
        join::copy(text, cx);
        let over = cx.spawn(async move |view, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = view.update(cx, |view, cx| {
                view.copied = None;
                cx.notify();
            });
        });
        self.copied = Some((act, over));
        cx.notify();
    }

    fn has_copied(&self, act: Act) -> bool {
        self.copied.as_ref().is_some_and(|(what, _)| *what == act)
    }

    // Files.

    /// The save dialog of macOS, at the folder the page names. There is one at a
    /// time, since nobody can say which of two answers counts.
    fn choose_a_folder(&mut self, cx: &mut Context<Self>) {
        if self.copy().is_none() || std::mem::replace(&mut self.chooses, true) {
            return;
        }
        let Some(copy) = self.copy().map(|copy| copy.read(cx).copy()) else {
            return;
        };
        let folder = copy.folder().filter(|folder| folder.is_dir());
        let folder = match folder {
            Some(folder) => folder.to_path_buf(),
            None => Folders::here().icloud_drive().to_path_buf(),
        };
        let file = cx.prompt_for_new_path(&folder, Some(copy.first_name()));
        let visit = self.visit;
        cx.spawn(async move |view, cx| {
            let file = file.await;
            let _ = view.update(cx, |view, cx| {
                view.chooses = false;
                if view.visit == visit
                    && let Ok(Ok(Some(file))) = file
                {
                    view.copy_act(cx, |copy, cx| copy.elsewhere(&file, cx));
                }
            });
        })
        .detach();
    }

    /// The copy in iCloud Drive, or the vault that is there itself.
    fn file_there(&self, cx: &gpui::App) -> Option<PathBuf> {
        if let Steps::Copy(copy) = &self.steps {
            let copy = copy.read(cx).copy();
            let is_there = copy.cloud() == Cloud::ICloudDrive;
            return Some(copy.folder().filter(|_| is_there)?.join(copy.name()));
        }
        let settings = self.facts.as_ref()?.settings.as_ref();
        Some(settings.map_or(self.vault.clone(), |settings| {
            PathBuf::from(&settings.remote_url)
        }))
    }

    // The keys.

    /// A key that is still down from the page before does nothing on this one.
    fn any_key_down(&mut self, key: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_new &= key.is_held;
        if self.is_new {
            cx.stop_propagation();
        }
    }

    /// A key that no button and no field took.
    fn key_down(&mut self, key: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = &key.keystroke;
        let page = self.page(None, cx);
        let held = pressed.modifiers;
        if held.modified() {
            let copies = held == gpui::Modifiers::command() && pressed.key == "c";
            if copies && let Some(code) = self.code(cx) {
                cx.stop_propagation();
                // The button that says "Copied" is the one of the page.
                let act = page.main.and_then(|main| main.act);
                self.copies(act.unwrap_or(Act::CopyCode), code.code, cx);
            }
            return;
        }
        let ways = page.ways();
        let taken = match pressed.key.as_str() {
            // One press is one step, however long it is held.
            "enter" | "escape" if key.is_held => true,
            // The field has told of it. Left to the input, it would count as typing.
            "enter" if self.fields.any_has_the_caret(window, cx) => true,
            // A button with the focus has its own Return.
            "enter" if self.focus.is_focused(window) || window.focused(cx).is_none() => {
                self.goes_on(window, cx);
                true
            }
            "escape" => {
                if let Some(way) = page.way_out {
                    self.goes_out(way, window, cx);
                }
                true
            }
            "1" | "2" if !key.is_held => {
                let at = usize::from(pressed.key == "2");
                ways.get(at).is_some_and(|act| {
                    self.run(*act, window, cx);
                    true
                })
            }
            "up" | "down" => {
                let down = pressed.key == "down";
                self.moves_in_the_list(down, cx) || self.moves(down, ways.len(), window, cx)
            }
            _ => false,
        };
        if taken {
            cx.stop_propagation();
        }
    }

    /// Return, also in a field. It stands on every page, so also a second one after
    /// a press would be for a page that nobody has read. If something is missing, the
    /// page says what.
    fn goes_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.page(None, cx).main;
        let main = main.filter(|main| main.has_return || main.why_not.is_some());
        if !self.has_just_come(cx)
            && let Some(act) = main.and_then(|main| main.act)
        {
            self.run(act, window, cx);
        }
    }

    /// The arrows go through what somebody chooses from.
    fn moves(&self, down: bool, ways: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(last) = ways.checked_sub(1) else {
            return false;
        };
        let now = self.ways.iter().position(|way| way.is_focused(window));
        let next = match (now, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(now), true) => (now + 1).min(last),
            (Some(now), false) => now.saturating_sub(1),
        };
        window.focus(&self.ways[next], cx);
        true
    }

    /// Cmd+L, as in the main window.
    fn on_lock(&mut self, _: &LockVault, _: &mut Window, cx: &mut Context<Self>) {
        cx.defer(|cx| {
            menubar::lock_all(cx);
        });
    }
}

impl Focusable for ConnectView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ConnectView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.name_the_window(window, cx);
        let frame =
            self.frame(window, cx)
                .behind(main::moves_the_window("connect-strip", window, cx));
        div()
            .id("connect-window")
            .debug_selector(|| "fp-connect-window".into())
            .role(Role::Dialog)
            .aria_label(self.name.clone())
            .key_context(START_CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .on_action(cx.listener(Self::on_lock))
            .capture_key_down(cx.listener(Self::any_key_down))
            .on_key_down(cx.listener(Self::key_down))
            .child(input::pointer_activity())
            .child(frame)
    }
}
