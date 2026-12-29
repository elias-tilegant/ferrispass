//! The page about a version: "New in version 1.0", and the one about an
//! update that is there to install.
//!
//! It is the same page wherever it shows: in the main window in the place of
//! the list and the entry, and alone in the window while everything is locked.
//! Whoever shows it says how wide it is and where "Back" and "Security" lead
//! ([`Host`]); everything else is done here.
//!
//! 1. Nothing on it is about an entry. It says no name and no path out of a
//!    vault, so it may show while everything is locked. There it offers
//!    nothing that needs an open vault.
//! 2. It is there from the moment somebody asked for it until they leave it.
//!    Whoever shows it drops it then: scrolled to the end or unfolded, it
//!    begins at the top the next time.
//! 3. It says what is true now. The rows follow the open vaults, the page about
//!    an update follows the update, and it closes when that is withdrawn. The
//!    copy of the app that was kept can be gone, and then nothing leads there.
//!    A press means what stood on the button when it was drawn, or nothing.
//! 4. Its texts are inside the app or in the signed list of versions, and both
//!    are plain text. The one address it opens is written down here.
//! 5. The title has the keyboard when the page opens. Tab goes on from there.

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, KeyDownEvent, ParentElement as _, Render, ScrollHandle, SharedString, Styled as _,
    Subscription, Window, actions, div, point, prelude::FluentBuilder as _, px,
};
use gpui_base::TextSelection;

use crate::app::actions::{CopyUsername, RestartToUpdate};
use crate::app::services::hotkeys::Shortcut;
use crate::app::services::{join, shortcuts};
use crate::app::{AppState, OpenVaultId};
use crate::i18n::{Language, current_language};
use crate::news::{About, Act, Offer, Open, Reader, ThingId, VaultFacts};
use crate::platform::finder;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{Announcement, EntryShape, FOLD};
use crate::ui::ds::typography::u;
use crate::ui::vm::news::NewsPage;
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::main::Drawn;
use crate::ui::windows::settings::{self, Place};
use crate::ui::windows::start;
use crate::update::{Trouble, UpdateInfo, UpdateStatus};

mod sheet;
#[cfg(test)]
mod tests;

pub use sheet::{Does, NewsSheet};

/// The key context of the page. It lies inside the one of the window, so the
/// arrow keys are the page's while the keyboard is on it.
const CONTEXT: &str = "News";

actions!(
    news,
    [
        /// To the version before in the list of them, or up a few lines.
        Up,
        Down,
        /// Shows what the version at the keyboard has brought.
        Unfold,
        Fold,
        PageUp,
        PageDown,
        Home,
        End,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let on_the_page = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, on_the_page),
        KeyBinding::new("down", Down, on_the_page),
        KeyBinding::new("right", Unfold, on_the_page),
        KeyBinding::new("left", Fold, on_the_page),
        KeyBinding::new("pageup", PageUp, on_the_page),
        KeyBinding::new("pagedown", PageDown, on_the_page),
        KeyBinding::new("home", Home, on_the_page),
        KeyBinding::new("end", End, on_the_page),
    ]);
}

/// Shows the page in the main window, from wherever somebody asks for it. The
/// window comes to the front, and says if something is in the way there.
pub fn show(about: About, cx: &mut App) {
    // Not from inside a window, which is not free now.
    cx.defer(move |cx| {
        start::with_the_main_window(cx, move |cx| {
            crate::app::with_shared_state(cx, |state, cx| state.ask_for_news(about, cx));
        });
    });
}

/// Every version there has been, with everything about it.
const ALL_VERSIONS: &str = "https://github.com/elias-tilegant/ferrispass/releases";

/// How far an arrow key scrolls, in points.
const LINE: f32 = 40.;

type Shape = Rc<dyn Fn(&Window, &App) -> Option<EntryShape>>;
type Leads = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the page has to know of the window it is in.
pub(crate) struct Host {
    /// There is no sidebar beside it.
    pub alone: bool,
    /// How wide it is now, unless the one who shows it is gone.
    pub shape: Shape,
    /// Whether something of the app lies over it.
    pub covered: Rc<dyn Fn(&App) -> bool>,
    pub back: Leads,
    pub security: Leads,
}

/// What the words of the page were made of.
#[derive(Clone, Debug, PartialEq)]
struct MadeOf {
    language: Language,
    /// The open vaults, which decide about some of the rows.
    vaults: Vec<OpenVaultId>,
    status: Option<UpdateStatus>,
}

pub(crate) struct NewsPane {
    state: Entity<AppState>,
    /// The version it is about by now: GitHub can have a newer one than when
    /// somebody asked for the page.
    about: About,
    host: Host,
    scroll: ScrollHandle,
    /// The page, for a click beside everything on it.
    focus: FocusHandle,
    title: FocusHandle,
    /// The version that is unfolded. There is one at a time.
    unfolded: Option<SharedString>,
    /// The stop for Tab of each version before.
    older: Vec<FocusHandle>,
    page: Rc<NewsPage>,
    made_of: MadeOf,
    /// What the open vaults say about the rows. A large vault takes a moment to
    /// say it, so it is asked for only when other vaults are open.
    facts: Vec<VaultFacts>,
    /// What Return installs, and since when that is on the screen. The key that
    /// opened the page can come twice, so it waits on a new page as well, and
    /// again when another window or something over the page is gone.
    for_return: Drawn<String>,
    /// What VoiceOver reads out since the page is open: that a download is
    /// done, or a quarter of it.
    said: Option<SharedString>,
    _subscriptions: [Subscription; 2],
}

impl NewsPane {
    /// Not about an update that was withdrawn.
    pub fn has_something_to_say(about: &About, state: &AppState) -> bool {
        match about {
            About::Running => true,
            About::Update(shown) => Offer::of(state.update_status(), shown).is_some(),
        }
    }

    /// `None` when there is nothing to say about that update any more.
    pub fn new(
        state: Entity<AppState>,
        about: About,
        host: Host,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let made_of = made_of(&about, state.read(cx));
        let facts = state.read(cx).vault_facts();
        let (page, about) = page(&about, state.read(cx), made_of.language, &facts)?;
        if matches!(about, About::Running) {
            state.update(cx, |state, cx| state.news_opened(cx));
        }
        Some(cx.new(|cx| {
            let follows = cx.observe_in(&state, window, |pane: &mut Self, _, window, cx| {
                pane.follow(window, cx);
            });
            let returns = cx.observe_window_activation(window, |pane: &mut Self, window, cx| {
                if window.is_window_active() {
                    // The key that brought the window back can come twice too.
                    pane.for_return.waits_again(cx.background_executor().now());
                    pane.look_again(cx);
                }
            });
            Self {
                older: page.earlier.iter().map(|_| cx.focus_handle()).collect(),
                state,
                about,
                host,
                scroll: ScrollHandle::new(),
                focus: cx.focus_handle(),
                title: cx.focus_handle(),
                unfolded: None,
                page: Rc::new(page),
                made_of,
                facts,
                for_return: Drawn::default(),
                said: None,
                _subscriptions: [follows, returns],
            }
        }))
    }

    /// The update the page is about, for its line in the sidebar.
    pub fn offered(&self) -> Option<&UpdateInfo> {
        match &self.about {
            About::Running => None,
            About::Update(info) => Some(info),
        }
    }

    /// Whether it is the page somebody asks for with `about`.
    pub fn is_about(&self, about: &About) -> bool {
        match (&self.about, about) {
            (About::Running, About::Running) => true,
            (About::Update(mine), About::Update(asked)) => mine.version == asked.version,
            _ => false,
        }
    }

    /// Whoever shows the page is done with it. The line of the version that
    /// runs goes for good then.
    pub fn left(&self, cx: &mut App) {
        if matches!(self.about, About::Running) {
            let state = self.state.clone();
            state.update(cx, |state, cx| state.news_left(cx));
        }
    }

    /// The title, which has the keyboard when the page opens.
    pub fn title(&self) -> FocusHandle {
        self.title.clone()
    }

    /// Something in the app is another than it was.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let made_of = made_of(&self.about, self.state.read(cx));
        if made_of == self.made_of {
            return;
        }
        if !self.make(made_of, cx) {
            // Withdrawn. It is not free to be dropped while it says so.
            let back = self.host.back.clone();
            window.defer(cx, move |window, cx| back(window, cx));
        }
        cx.notify();
    }

    /// Whoever comes back from Finder may have put the copy of the app in its
    /// place.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.make(self.made_of.clone(), cx);
        cx.notify();
    }

    /// Makes the words anew. Says no when there is nothing to say. The list of
    /// the earlier versions is always the same one, whatever it says.
    fn make(&mut self, made_of: MadeOf, cx: &mut App) -> bool {
        let state = self.state.read(cx);
        if made_of.vaults != self.made_of.vaults {
            self.facts = state.vault_facts();
        }
        let made = page(&self.about, state, made_of.language, &self.facts);
        let Some((page, about)) = made else {
            return false;
        };
        let same_language = made_of.language == self.made_of.language;
        self.made_of = made_of;
        if same_language {
            self.say(&page);
        }
        (self.about, self.page) = (about, Rc::new(page));
        true
    }

    /// What has become of the update, once for each state and for each quarter
    /// of a download. The title has said what there was before that.
    fn say(&mut self, page: &NewsPage) {
        let quarter = |page: &NewsPage| {
            let percent = page.loads.as_ref().and_then(|loads| loads.percent);
            percent.map_or(0, |percent| percent / 25)
        };
        if page.title != self.page.title {
            self.said = Some(page.title.clone());
        } else if quarter(page) > quarter(&self.page) {
            self.said = page.loads.as_ref().map(|loads| loads.words.clone());
        }
    }

    // ---------------------------------------------------- what people do --

    /// A press on one of its buttons, while the page on the screen was about
    /// `drawn`.
    #[cfg(test)]
    pub fn press(
        &mut self,
        does: Does,
        drawn: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.does(does, drawn, window, cx);
    }

    #[cfg(test)]
    pub fn words(&self) -> &NewsPage {
        &self.page
    }

    /// What VoiceOver was told since the page opened, the last of it.
    #[cfg(test)]
    pub fn said(&self) -> Option<SharedString> {
        self.said.clone()
    }

    /// How far it is scrolled, and which version is unfolded.
    #[cfg(test)]
    pub fn at_now(&self) -> (gpui::Pixels, Option<SharedString>) {
        (-self.scroll.offset().y, self.unfolded.clone())
    }

    /// Makes the version `at` one nobody has written details about.
    #[cfg(test)]
    pub fn without_details(&mut self, at: usize) {
        Rc::make_mut(&mut self.page).earlier[at].texts.clear();
    }

    /// The stop for Tab of the first version in the list.
    #[cfg(test)]
    pub fn first_version(&self) -> FocusHandle {
        self.older.first().expect("a version").clone()
    }

    /// `drawn` is the version that is not installed whose words were on the
    /// screen.
    fn does(
        &mut self,
        does: Does,
        drawn: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match does {
            // The one who shows the page drops it, so that runs once this is
            // over.
            Does::Back => {
                let back = self.host.back.clone();
                window.defer(cx, move |window, cx| back(window, cx));
            }
            Does::Try(ThingId::Security) => {
                let security = self.host.security.clone();
                window.defer(cx, move |window, cx| security(window, cx));
            }
            Does::Try(ThingId::QuickAccess) => cx.defer(crate::ui::windows::panel::open),
            Does::Open(Open::TextSize) => {
                settings::open(Some(Place::App(settings::Page::General)), cx);
            }
            Does::Open(Open::EmergencySheet) => {
                if let Some(vault) = self.state.read(cx).vault_for_an_emergency_sheet() {
                    settings::open(Some(Place::Vault(vault)), cx);
                }
            }
            Does::AllVersions => cx.open_url(ALL_VERSIONS),
            Does::Unfold(version) => {
                let is_open = self.unfolded.as_ref() == Some(&version);
                self.unfolded = (!is_open).then_some(version);
                cx.notify();
            }
            Does::Act(act) => self.act(act, drawn, window, cx),
        }
    }

    /// Does what the button says, if that is still what there is to do about
    /// this very version.
    fn act(&mut self, act: Act, drawn: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.offered().filter(|info| Some(&*info.version) == drawn) else {
            return;
        };
        let meant = {
            let status = self.state.read(cx).update_status();
            Offer::of(status, shown)
                .filter(|(info, offer)| info.version == shown.version && offer.act() == Some(act))
                .map(|(_, offer)| offer)
        };
        let Some(offer) = meant else { return };
        match act {
            Act::Install => self.state.update(cx, |state, cx| state.install_update(cx)),
            Act::Again => self
                .state
                .update(cx, |state, cx| state.try_update_again(cx)),
            Act::Restart => window.dispatch_action(Box::new(RestartToUpdate), cx),
            Act::ShowCopy => match offer {
                Offer::Failed(Trouble::Unresolved { kept }) if finder::can_show(&kept) => {
                    finder::show(&kept, cx);
                }
                _ => self.look_again(cx),
            },
        }
    }

    /// The version Return installs, where nothing on the page has the keyboard.
    /// Only the button of an update that waits for a yes says that it is there
    /// for Return.
    fn return_installs(&self) -> Option<String> {
        let installs = matches!(self.page.act, Some((Act::Install, _)));
        let offered = self.offered().filter(|_| installs)?;
        Some(offered.version.clone())
    }

    /// GPUI draws what is new before it hands over a key. So a frame that has
    /// the button is not enough: it has to have been on the screen for a moment.
    fn press_return(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let version = self.return_installs();
        let now = cx.background_executor().now();
        if self.for_return.is_meant(version.as_ref(), now) {
            self.act(Act::Install, version.as_deref(), window, cx);
        }
    }

    // --------------------------------------------------------- the keys --

    fn version_at_the_keys(&self, window: &Window) -> Option<usize> {
        (self.older.iter()).position(|focus| focus.is_focused(window))
    }

    /// The arrow keys go from version to version, and scroll everywhere else. One
    /// without details is a line to read, and the keyboard cannot be on it.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.version_at_the_keys(window) else {
            let line = u(LINE).to_pixels(window.rem_size());
            return self.scroll_by(line * by as f32, cx);
        };
        let unfolds = |at: &usize| !self.page.earlier[*at].texts.is_empty();
        let to = if by > 0 {
            (at + 1..self.older.len()).find(unfolds)
        } else {
            (0..at).rev().find(unfolds)
        };
        if let Some(to) = to {
            window.focus(&self.older[to], cx);
        }
    }

    fn unfold(&mut self, unfold: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.version_at_the_keys(window) else {
            return;
        };
        let version = &self.page.earlier[at];
        let is_open = self.unfolded.as_ref() == Some(&version.version);
        if is_open != unfold && !version.texts.is_empty() {
            self.does(Does::Unfold(version.version.clone()), None, window, cx);
        }
    }

    fn scroll_by(&mut self, by: gpui::Pixels, cx: &mut Context<Self>) {
        // The next frame puts right what goes beyond an end.
        let at = self.scroll.offset();
        self.scroll.set_offset(point(at.x, at.y - by));
        cx.notify();
    }

    /// A page is as much as shows, less what fades at its end.
    fn turn_the_page(&mut self, by: f32, window: &Window, cx: &mut Context<Self>) {
        let fold = u(FOLD).to_pixels(window.rem_size());
        let page = (self.scroll.bounds().size.height - fold * 2.).max(fold);
        self.scroll_by(page * by, cx);
    }

    /// The keys of the shortcut that is set now, for the picture of it.
    fn keys(cx: &App) -> Option<Vec<(Option<SharedString>, SharedString)>> {
        let combo = shortcuts::field(Shortcut::QuickAccess, cx).in_force()?;
        // The signs stand in the order of the names, and the key is last.
        let text = combo.text();
        let mut signs = text.chars();
        let held = combo.held_names().into_iter().map(|name| {
            let sign = signs.next().map(|sign| sign.to_string().into());
            (sign, SharedString::from(name))
        });
        let mut keys: Vec<_> = held.collect();
        keys.push((None, combo.key_name()));
        Some(keys)
    }
}

/// The page about `about`, and about which version that is by now.
fn page(
    about: &About,
    state: &AppState,
    language: Language,
    vaults: &[VaultFacts],
) -> Option<(NewsPage, About)> {
    let reader = Reader { language, vaults };
    match about {
        About::Running => Some((NewsPage::of(state.news(reader)), About::Running)),
        About::Update(shown) => {
            let status = state.update_status();
            let (now, _) = Offer::of(status, shown)?;
            let now = Box::new(now.clone());
            let brings = |info: &UpdateInfo| info.brings(reader);
            let page = NewsPage::about_an_update(status, shown, finder::can_show, brings)?;
            Some((page, About::Update(now)))
        }
    }
}

fn made_of(about: &About, state: &AppState) -> MadeOf {
    MadeOf {
        language: current_language(),
        vaults: state.open_vault_ids(),
        status: match about {
            About::Running => None,
            About::Update(_) => Some(state.update_status().clone()),
        },
    }
}

impl Render for NewsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The settings draw every window anew for another language, and say
        // nothing else about it.
        if self.made_of.language != current_language() {
            let made_of = made_of(&self.about, self.state.read(cx));
            self.make(made_of, cx);
        }
        let text_size = px(cx.ds().text_size);
        let shape = (self.host.shape)(window, cx)
            .unwrap_or_else(|| EntryShape::in_the_middle(window.viewport_size().width, text_size));
        let pane = cx.weak_entity();
        let drawn = self.offered().map(|info| info.version.clone());
        let now = cx.background_executor().now();
        let covered = (self.host.covered)(cx);
        let installs = self.return_installs().filter(|_| !covered);
        self.for_return.shows(installs, QUESTION_RESTS, now);
        let sheet = NewsSheet::new(
            self.page.clone(),
            shape,
            &self.scroll,
            move |does, window, cx| {
                let drawn = drawn.as_deref();
                let _ = pane.update(cx, |pane, cx| pane.does(does, drawn, window, cx));
            },
        )
        .alone(self.host.alone)
        .covered(covered)
        .title_focus(&self.title)
        .older(self.unfolded.clone(), self.older.clone())
        .keys(Self::keys(cx));
        div()
            .debug_selector(|| "fp-news-pane".into())
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus.clone().tab_stop(false))
            .on_action(cx.listener(|pane, _: &Up, window, cx| pane.step(-1, window, cx)))
            .on_action(cx.listener(|pane, _: &Down, window, cx| pane.step(1, window, cx)))
            .on_action(cx.listener(|pane, _: &Unfold, window, cx| {
                pane.unfold(true, window, cx);
            }))
            .on_action(cx.listener(|pane, _: &Fold, window, cx| {
                pane.unfold(false, window, cx);
            }))
            .on_action(cx.listener(|pane, _: &PageUp, window, cx| {
                pane.turn_the_page(-1., window, cx);
            }))
            .on_action(cx.listener(|pane, _: &PageDown, window, cx| {
                pane.turn_the_page(1., window, cx);
            }))
            .on_action(cx.listener(|pane, _: &Home, _, cx| {
                pane.scroll_by(-pane.scroll.max_offset().y, cx);
            }))
            .on_action(cx.listener(|pane, _: &End, _, cx| {
                pane.scroll_by(pane.scroll.max_offset().y, cx);
            }))
            // Text that is selected here, and nothing of an entry that is not
            // on the screen.
            .on_action(|_: &CopyUsername, window, cx| {
                let text = TextSelection::selected_text(window, cx);
                if !text.is_empty() {
                    join::copy(text, cx);
                }
            })
            .on_key_down(cx.listener(|pane, press: &KeyDownEvent, window, cx| {
                let key = &press.keystroke;
                let on_nothing = pane.title.is_focused(window) || pane.focus.is_focused(window);
                // While Return is held down it does not come here: the view and
                // the window stop its repeats.
                if key.key == "enter" && !key.modifiers.modified() && on_nothing {
                    cx.stop_propagation();
                    pane.press_return(window, cx);
                }
            }))
            .child(sheet)
            .when_some(self.said.clone(), |page, said| {
                page.child(Announcement::new("news-said", said))
            })
    }
}
