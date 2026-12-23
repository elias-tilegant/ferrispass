//! The main window's model: the places at the side, the list, the page of an
//! entry, and the rules between them.
//!
//! It draws nothing. It reads the open vault through `app::read`, which
//! cannot change anything, and keeps a place, a search and a selection of
//! its own, so the old window and quick access keep theirs. A view sets what
//! somebody did ([`MainWindowVm::set_query`], [`MainWindowVm::pick`]), calls
//! [`MainWindowVm::refresh`], and draws [`MainWindowVm::sidebar`],
//! [`MainWindowVm::list`] and [`MainWindowVm::page`].
//!
//! # Built once per change
//!
//! What the vault holds is worked out once for each state of the vault
//! (`index.rs`), and the sidebar, the list and the page once for each change
//! of what they show. A refresh that finds nothing new compares and returns;
//! it says which of the three are new, so that a view can leave the others
//! alone. Values that tick, a one-time code or the time a copy has left, are
//! not here: they would build the list anew each second.
//!
//! # No secret
//!
//! No type below can hold a password, a one-time code or the value of a
//! protected field somebody added. The page says that there is one, and the
//! view reads it by the entry's key while it draws. Title, user, address and
//! notes are what the window is for: they are shown as everywhere in the app,
//! also when a vault stores them as protected. `Debug` prints ids, kinds and
//! numbers, never a title, a user or an address.
//!
//! # Whose selection it is
//!
//! An entry is selected because somebody picked it, because a search put it
//! first, or because the one that was selected is gone. [`Hold`] keeps the
//! keys away from the last one until somebody picks it.

mod clock;
mod detail;
mod index;
pub mod landscape;
mod names;
mod pages;
mod rows;
mod rules;
mod sidebar;
mod words;

#[cfg(test)]
mod tests;

pub use clock::{Reveal, RevealBy, SHOWN_BY_BUTTON, SHOWN_BY_KEY, UNDO, Undo};
pub use detail::{
    DetailVm, Does, Fact, FieldId, FieldValue, FieldVm, FirstStep, Lacks, LineStop, LineSystem,
    LineVm, MainAction, Notice, SapGui, SecondAction,
};
pub use index::{ListKind, SignInField};
pub use landscape::SystemRole;
pub use pages::{NamedVault, NoMatch, NothingSelected, Page, RecentDay, evening};
pub use rows::{
    Density, EXPIRES_SOON_DAYS, EntryRow, Expiry, KindCount, ListHead, ListItem, ListVm, RowState,
    expiry,
};
pub use rules::{CopyShown, EscState, EscStep, Hold, esc};
pub use sidebar::{EndSign, SidebarItem, SidebarRow, SidebarVm, SyncState, Zone};

/// A place of the window: everything, the favorites, a folder. The same type
/// the old window has.
pub use crate::app::LibrarySelection as Place;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate, Utc};
use gpui::SharedString;

use crate::app::AppState;
use crate::app::read::{KnownVault, OpenVault, SnapshotId, VaultSession};
use crate::i18n::{Language, current_language};
use crate::ui::ds::components::{ListSelection, move_selection};
use index::{Index, Indexed};

/// Which entry something is about: its id, and the vault it is in for as long
/// as that is unlocked. A copy of a vault has the same ids, so a key that is
/// left over from another vault, or from before a lock, equals none of this
/// one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryKey {
    vault: VaultSession,
    id: SharedString,
}

impl EntryKey {
    /// `vault` is [`SnapshotId::session`] of the open vault.
    pub fn new(vault: VaultSession, id: &str) -> Self {
        Self {
            vault,
            id: id.to_string().into(),
        }
    }

    /// The id the functions of `AppState` take. They act on the open vault,
    /// whichever that is, so it belongs to a key the model gives now
    /// ([`MainWindowVm::selected`], [`Press::Run`]) and not to one that was
    /// kept.
    pub fn as_str(&self) -> &str {
        &self.id
    }
}

/// What the model cannot read from the vault.
#[derive(Clone, Copy, Debug)]
pub struct Surroundings {
    pub now: DateTime<Local>,
    pub sap_gui: SapGui,
    /// FerrisPass can type into the program of an entry. It cannot yet, so
    /// no button says it does.
    pub typing: bool,
}

/// Which parts a refresh made anew.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refreshed {
    pub sidebar: bool,
    pub list: bool,
    pub page: bool,
}

impl Refreshed {
    pub fn any(self) -> bool {
        self.sidebar || self.list || self.page
    }
}

/// How often each part was built, for the test that nothing is built twice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Builds {
    pub index: usize,
    pub sidebar: usize,
    pub list: usize,
    pub page: usize,
}

/// How the selected entry came to be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// By a click, an arrow key or a link.
    Picked,
    /// It is the first match of a search.
    Suggested,
    /// It is next to the entry that was selected and is gone, or the first
    /// match when a search has none next to it.
    Neighbor,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    key: EntryKey,
    how: How,
    in_trash: bool,
}

/// What the next list means for the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Follow {
    /// The same list in another state of the vault: the selection stays, and
    /// goes to its neighbor only when its entry is gone.
    #[default]
    Settle,
    /// Another place or kind: the selection stays if the list has it.
    IfListed,
    /// A new search: its first match.
    FirstMatch,
    /// The search was cleared: back to what was selected before it, unless
    /// somebody picked an entry meanwhile.
    BeforeSearch,
}

#[derive(Clone, PartialEq, Eq)]
struct SidebarKey {
    snapshot: SnapshotId,
    language: Language,
    place: Place,
    vaults: Vec<KnownVault>,
    sync: SyncState,
}

#[derive(Clone, PartialEq, Eq)]
struct ListKey {
    snapshot: SnapshotId,
    language: Language,
    /// The name of the vault, which another vault of that name changes.
    vault: SharedString,
    place: Place,
    query: String,
    filter: Option<ListKind>,
    /// Which entries were used and when, for the list of those. It stays as
    /// it is while an entry is selected: the row somebody copies from does
    /// not jump to the top under the pointer.
    used: Option<u64>,
    /// The state words go by the day and by what has expired.
    day: NaiveDate,
    expired: usize,
}

#[derive(Clone, PartialEq, Eq)]
struct PageKey {
    /// Everything a new list means for the page: which entry it finds, and
    /// that it finds none.
    list: ListKey,
    choice: Option<Choice>,
    sap_gui: SapGui,
    typing: bool,
    not_saved: bool,
    question: bool,
    several_vaults: bool,
    /// Only while no entry is shown.
    used: Option<u64>,
    vaults: Vec<KnownVault>,
    evening: Option<NaiveDate>,
    says_evening: bool,
}

/// What a press on the main button comes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// Do it.
    Run(EntryKey, Does),
    /// The page now asks whether to sign in to a production system.
    Asked,
    /// Not now. The line under the button says why.
    Nothing,
}

/// What pressed the main button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PressedBy {
    Return,
    Click,
}

/// How long the question before a production system has to stand on the
/// screen before it takes an answer. A second Return that was on its way
/// already does not sign in. The model cannot tell a second press from a key
/// that is held down, so the view keeps the repeats of one away.
const QUESTION_RESTS: Duration = Duration::from_millis(300);

/// By when a view has drawn a question for certain. A press that comes later
/// and finds it not drawn means that the view does not say so.
#[cfg(debug_assertions)]
const DRAWN_BY_NOW: Duration = Duration::from_secs(1);

/// The question before a production system. It is about the entry as it was
/// when somebody pressed the button.
#[derive(Clone, Debug)]
struct Question {
    key: EntryKey,
    about: SnapshotId,
    #[cfg(debug_assertions)]
    asked_at: Instant,
    /// `None` until the view has drawn it.
    drawn_at: Option<Instant>,
}

impl Question {
    /// Stops a debug build whose view never calls
    /// [`MainWindowVm::question_drawn`]. Nobody could sign in to a production
    /// system with it, and the button would only seem dead.
    #[cfg(debug_assertions)]
    fn expect_drawn(&self, now: Instant) {
        assert!(
            self.drawn_at.is_some() || now.saturating_duration_since(self.asked_at) < DRAWN_BY_NOW,
            "the view has to call MainWindowVm::question_drawn when it draws a page \
             with a question, or no press signs in to a production system"
        );
    }
}

/// The main window's model. See the module's documentation.
pub struct MainWindowVm {
    place: Place,
    query: String,
    filter: Option<ListKind>,
    choice: Option<Choice>,
    follow: Follow,
    /// What was selected when the search began.
    before_search: Option<Choice>,

    /// The vault that is shown, and the last place in every vault that was,
    /// for as long as the app runs. In memory only: a place names a folder.
    vault: Option<PathBuf>,
    places: HashMap<PathBuf, Place>,

    index: Option<Rc<Index>>,
    sidebar: Option<(SidebarKey, SidebarVm)>,
    list: Option<(ListKey, ListVm)>,
    page: Option<(PageKey, Page)>,
    builds: Builds,

    reveal: Option<Reveal>,
    undo: Option<Undo>,
    question: Option<Question>,
    /// The production systems somebody said yes to since the vault was
    /// unlocked.
    confirmed: HashSet<EntryKey>,
    /// The last evening the page has said that it is late.
    said_evening: Option<NaiveDate>,
}

impl Default for MainWindowVm {
    fn default() -> Self {
        Self {
            place: Place::AllItems,
            query: String::new(),
            filter: None,
            choice: None,
            follow: Follow::default(),
            before_search: None,
            vault: None,
            places: HashMap::new(),
            index: None,
            sidebar: None,
            list: None,
            page: None,
            builds: Builds::default(),
            reveal: None,
            undo: None,
            question: None,
            confirmed: HashSet::new(),
            said_evening: None,
        }
    }
}

impl MainWindowVm {
    // ---------------------------------------------------------- to draw --

    /// The places, or `None` while no vault is open.
    pub fn sidebar(&self) -> Option<&SidebarVm> {
        self.sidebar.as_ref().map(|(_, sidebar)| sidebar)
    }

    pub fn list(&self) -> Option<&ListVm> {
        self.list.as_ref().map(|(_, list)| list)
    }

    pub fn page(&self) -> Option<&Page> {
        self.page.as_ref().map(|(_, page)| page)
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn is_searching(&self) -> bool {
        !self.query.trim().is_empty()
    }

    /// The kind somebody chose. The list shows all kinds while it has none of
    /// this one, and says so in its head, so a choice never makes a place or a
    /// search look empty.
    pub fn filter(&self) -> Option<ListKind> {
        self.filter
    }

    /// The entry the page shows and the keys act on.
    pub fn selected(&self) -> Option<&EntryKey> {
        self.choice.as_ref().map(|choice| &choice.key)
    }

    /// Whether somebody picked the selected entry.
    pub fn is_picked(&self) -> bool {
        self.choice
            .as_ref()
            .is_some_and(|choice| choice.how == How::Picked)
    }

    pub fn builds(&self) -> Builds {
        self.builds
    }

    // ------------------------------------------------- what people do --

    /// Shows a place. It ends a search and the choice of a kind. The
    /// selected entry stays selected when the place lists it. The place that
    /// is shown already stays as it is, but the entries used last are put in
    /// order again.
    pub fn go_to(&mut self, place: Place) {
        if place == Place::RecentlyUsed
            && let Some((shown, _)) = &mut self.list
        {
            shown.used = None;
        } else if self.place == place && !self.is_searching() && self.filter.is_none() {
            return;
        }
        self.place = place;
        self.query.clear();
        self.filter = None;
        self.before_search = None;
        self.follow = Follow::IfListed;
    }

    /// Searches for `query`. Every new search starts on its first match.
    pub fn set_query(&mut self, query: impl Into<String>) {
        let query = query.into();
        if query == self.query {
            return;
        }
        // Somebody who types on has not answered. A Return that comes next
        // asks again, also about the same system.
        self.question = None;
        let was_searching = self.is_searching();
        let same_words = query.trim() == self.query.trim();
        self.query = query;
        if same_words {
            return;
        }
        match (was_searching, self.is_searching()) {
            (false, true) => {
                self.before_search = self.choice.clone();
                // What was selected ends here, also when the first match is
                // the same entry again.
                self.select(None);
                self.filter = None;
                self.follow = Follow::FirstMatch;
            }
            (true, false) => {
                self.filter = None;
                self.follow = Follow::BeforeSearch;
            }
            _ => self.follow = Follow::FirstMatch,
        }
    }

    pub fn clear_search(&mut self) {
        self.set_query("");
    }

    /// Narrows the list to one kind, or shows all kinds again.
    pub fn show_kind(&mut self, kind: Option<ListKind>) {
        if self.filter == kind {
            return;
        }
        self.question = None;
        self.filter = kind;
        self.follow = if self.is_searching() {
            Follow::FirstMatch
        } else {
            Follow::IfListed
        };
    }

    /// A click on a row, on a system of the line or on the first step. An
    /// entry the vault does not have changes nothing.
    pub fn pick(&mut self, key: &EntryKey) {
        let Some(in_trash) = self.indexed(key).map(|entry| entry.in_trash) else {
            return;
        };
        self.select(Some(Choice {
            key: key.clone(),
            how: How::Picked,
            in_trash,
        }));
    }

    /// ↑ (`-1`) or ↓ (`1`) through the rows, past the heads. It stops at both
    /// ends, and the row it lands on counts as picked. While the keys wait
    /// for the selected entry to be picked, ↓ picks that one and stays, as
    /// the line under the button says; the next ↓ moves on.
    pub fn step(&mut self, delta: isize) {
        if delta > 0
            && self.hold().is_some()
            && let Some(key) = self.selected().cloned()
        {
            self.pick(&key);
            return;
        }
        let Some(list) = self.list() else {
            return;
        };
        let at = self
            .selected()
            .and_then(|key| list.rows().position(|row| row.key == *key));
        let moved = move_selection(ListSelection::new(at, list.head.count), delta);
        self.pick_row(moved.index());
    }

    /// Home.
    pub fn pick_first(&mut self) {
        self.pick_row(Some(0));
    }

    /// End.
    pub fn pick_last(&mut self) {
        let last = self.list().and_then(|list| list.head.count.checked_sub(1));
        self.pick_row(last);
    }

    fn pick_row(&mut self, at: Option<usize>) {
        let key = at.and_then(|at| Some(self.list()?.rows().nth(at)?.key.clone()));
        if let Some(key) = key {
            self.pick(&key);
        }
    }

    /// Shows an entry somebody asked for elsewhere, "Show in FerrisPass" in
    /// quick access or an entry that was just made: in the list that is shown
    /// when it is in there, otherwise among all entries or in the trash. It
    /// reads the vault itself, since a new entry is in no list yet.
    pub fn show_entry(&mut self, state: &AppState, around: &Surroundings, id: &str) {
        self.refresh(state, around);
        let Some(key) = self.index.as_ref().map(|index| index.key(id)) else {
            return;
        };
        let Some(in_trash) = self.indexed(&key).map(|entry| entry.in_trash) else {
            return;
        };
        let listed = self.list().is_some_and(|list| list.row(&key).is_some());
        if !listed {
            self.go_to(if in_trash {
                Place::Trash
            } else {
                Place::AllItems
            });
        }
        self.pick(&key);
        self.refresh(state, around);
    }

    // ------------------------------------------------------- the keys --

    /// Why the keys do not act on the selected entry yet, or `None` when
    /// they do. It holds for Return, for the keys that copy or show a secret
    /// and for the one that removes the entry: when the selected entry goes
    /// away, the one next to it is shown, and a copy that was on its way must
    /// not take the neighbor's password.
    ///
    /// The first match of a search does not wait. When it is a production
    /// system, the question before the sign-in is what stands between "nhp"
    /// and the wrong customer's production ([`Self::press`]).
    pub fn hold(&self) -> Option<Hold> {
        let choice = self.choice.as_ref()?;
        (choice.how == How::Neighbor).then_some(Hold::Neighbor)
    }

    /// The main button was pressed, at `now`. The view refreshes first, so
    /// that a change of the vault counts, runs what comes back and refreshes
    /// again. A click that does something also picks the entry, as a click on
    /// its row does.
    ///
    /// Before the first sign-in to a production system since the vault was
    /// unlocked the page asks, and the answer is a second press. It counts
    /// only once the question has been on the screen for a moment, which
    /// [`Self::question_drawn`] says: without that call no press signs in to
    /// a production system, and a debug build stops and says so.
    pub fn press(&mut self, by: PressedBy, now: Instant) -> Press {
        let Some(page) = self.page().and_then(Page::entry) else {
            return Press::Nothing;
        };
        let Some(action) = &page.action else {
            return Press::Nothing;
        };
        // What the page shows is what the press meant. After a change that
        // is not drawn yet it means nothing.
        if self.selected() != Some(&page.key) || action.lacks.is_some() {
            return Press::Nothing;
        }
        let (key, does, production) = (page.key.clone(), action.does, page.production);
        if by == PressedBy::Return && self.hold().is_some() {
            return Press::Nothing;
        }
        if by == PressedBy::Click {
            self.pick(&key);
        }
        if does == Does::SignIn && production && !self.confirmed.contains(&key) {
            match &self.question {
                Some(question) if question.key == key => {
                    let rested = question.drawn_at.is_some_and(|drawn_at| {
                        now.saturating_duration_since(drawn_at) >= QUESTION_RESTS
                    });
                    if !rested {
                        #[cfg(debug_assertions)]
                        question.expect_drawn(now);
                        return Press::Nothing;
                    }
                }
                _ => {
                    let Some(about) = self.index.as_ref().map(|index| index.id) else {
                        return Press::Nothing;
                    };
                    self.question = Some(Question {
                        key,
                        about,
                        #[cfg(debug_assertions)]
                        asked_at: now,
                        drawn_at: None,
                    });
                    return Press::Asked;
                }
            }
        }
        self.question = None;
        if does == Does::SignIn && production {
            self.confirmed.insert(key.clone());
        }
        Press::Run(key, does)
    }

    /// The view has put a page on the screen at `now`. It says so each time it
    /// draws a page with [`DetailVm::question`]; only the first time counts,
    /// and only for the question that is asked now.
    pub fn question_drawn(&mut self, now: Instant) {
        let on_the_page = self
            .page()
            .and_then(Page::entry)
            .filter(|page| page.question.is_some())
            .map(|page| page.key.clone());
        if let Some(question) = &mut self.question
            && on_the_page.as_ref() == Some(&question.key)
        {
            question.drawn_at.get_or_insert(now);
        }
    }

    /// Whether the page asks about a production system.
    pub fn asks(&self) -> bool {
        self.question.is_some()
    }

    /// "Cancel", or Esc: does not sign in.
    pub fn answer_no(&mut self) {
        self.question = None;
    }

    /// Where the window says that a value of `copied` was copied.
    pub fn copy_shown(&self, copied: &EntryKey) -> CopyShown {
        let at_the_field = self
            .page()
            .and_then(Page::entry)
            .is_some_and(|page| page.key == *copied);
        if at_the_field {
            CopyShown::AtTheField
        } else {
            CopyShown::InTheListHead
        }
    }

    // -------------------------------------------------- what ends itself --

    /// Shows a secret of the selected entry, for 60 seconds by the button
    /// and for 6 by the key. The key is held like a copy is; it never cuts
    /// short what the button started. Returns whether the secret is shown.
    pub fn reveal(&mut self, field: FieldId, by: RevealBy, now: Instant) -> bool {
        if by == RevealBy::Key && self.hold().is_some() {
            return false;
        }
        let Some(page) = self.page().and_then(Page::entry) else {
            return false;
        };
        let secret = page
            .fields
            .iter()
            .any(|shown| shown.id == field && shown.is_secret());
        if !secret || self.selected() != Some(&page.key) {
            return false;
        }
        let key = page.key.clone();
        let mut until = now + by.time();
        if let Some(running) = &self.reveal
            && running.key == key
            && running.field == field
        {
            until = until.max(running.until);
        }
        self.reveal = Some(Reveal { key, field, until });
        true
    }

    /// The secret on the screen at `now`. The view asks before every frame
    /// it draws one in, so a late timer shows nothing for longer.
    pub fn revealed(&self, now: Instant) -> Option<&Reveal> {
        self.reveal
            .as_ref()
            .filter(|reveal| now < reveal.until && self.selected() == Some(&reveal.key))
    }

    /// Hides what is shown: the button again, another app in front, a dialog
    /// over the window. Another selection and a lock hide it by themselves.
    pub fn hide_secret(&mut self) {
        self.reveal = None;
    }

    /// An entry was put into the trash at `now`.
    pub fn was_deleted(&mut self, key: &EntryKey, now: Instant) {
        self.undo = Some(Undo {
            key: key.clone(),
            until: now + UNDO,
        });
    }

    /// The entry that can still be taken back at `now`.
    pub fn undoable(&self, now: Instant) -> Option<&Undo> {
        self.undo.as_ref().filter(|undo| {
            now < undo.until
                // Somebody can have put it back already, here or by a sync,
                // and a vault without a trash has nothing to take it from.
                && self.indexed(&undo.key).is_some_and(|entry| entry.in_trash)
        })
    }

    /// ⌘Z at `now`: the entry to restore, once.
    pub fn undo(&mut self, now: Instant) -> Option<EntryKey> {
        let key = self.undoable(now)?.key.clone();
        self.undo = None;
        Some(key)
    }

    /// When the next of the two ends, for the view's timer.
    pub fn next_end(&self) -> Option<Instant> {
        let reveal = self.reveal.as_ref().map(|reveal| reveal.until);
        let undo = self.undo.as_ref().map(|undo| undo.until);
        reveal.into_iter().chain(undo).min()
    }

    /// Lets go of what has ended by `now`. Returns whether something did.
    pub fn end(&mut self, now: Instant) -> bool {
        let before = (self.reveal.is_some(), self.undo.is_some());
        self.reveal.take_if(|reveal| now >= reveal.until);
        self.undo.take_if(|undo| now >= undo.until);
        before != (self.reveal.is_some(), self.undo.is_some())
    }

    // --------------------------------------------------------- building --

    /// Brings the model up to the state of the app, and says which parts are
    /// new. Without a change it compares and builds nothing.
    pub fn refresh(&mut self, state: &AppState, around: &Surroundings) -> Refreshed {
        let Some(vault) = state.open_vault() else {
            return self.close();
        };
        let index = self.index(&vault);
        self.keep_place(&index);
        let vaults = state.known_vaults();
        let sync = SyncState::of(state.save_status(), state.sync_status());
        let language = current_language();
        let sidebar = self.refresh_sidebar(&index, language, &vaults, sync);
        let name = self.sidebar().map(|sidebar| sidebar.vault.clone());
        let name = name.unwrap_or_default();
        Refreshed {
            sidebar,
            list: self.refresh_list(&index, &vault, name, language, around),
            page: self.refresh_page(&index, &vault, vaults, sync, around),
        }
    }

    /// No vault is open: nothing of the last one stays, neither what it
    /// showed nor what was typed. Only the place in it and that the evening
    /// was mentioned are kept.
    fn close(&mut self) -> Refreshed {
        let had = Refreshed {
            sidebar: self.sidebar.is_some(),
            list: self.list.is_some(),
            page: self.page.is_some(),
        };
        self.remember_place();
        *self = Self {
            places: std::mem::take(&mut self.places),
            builds: self.builds,
            said_evening: self.said_evening,
            ..Self::default()
        };
        had
    }

    fn remember_place(&mut self) {
        if let Some(path) = self.vault.take() {
            self.places.insert(path, self.place.clone());
        }
    }

    /// The index of the vault as it is now.
    fn index(&mut self, vault: &OpenVault<'_>) -> Rc<Index> {
        if let Some(index) = &self.index {
            if index.id == vault.id() {
                return Rc::clone(index);
            }
            if !index.id.same_session(vault.id()) {
                self.close();
            }
        }
        if self.vault.is_none() {
            let path = vault.path().to_path_buf();
            self.place = self.places.get(&path).cloned().unwrap_or(Place::AllItems);
            self.vault = Some(path);
        }
        let index = Rc::new(Index::build(vault));
        self.builds.index += 1;
        self.index = Some(Rc::clone(&index));
        index
    }

    /// A folder that is gone, or is in the trash by now, is no place.
    fn keep_place(&mut self, index: &Index) {
        if let Place::Group(id) = &self.place
            && index.folder(id).is_none()
        {
            self.place = Place::AllItems;
        }
    }

    fn refresh_sidebar(
        &mut self,
        index: &Index,
        language: Language,
        vaults: &[KnownVault],
        sync: SyncState,
    ) -> bool {
        if let Some((key, _)) = &self.sidebar
            && key.snapshot == index.id
            && key.language == language
            && key.place == self.place
            && key.vaults == vaults
            && key.sync == sync
        {
            return false;
        }
        let sidebar = sidebar::build(index, &self.place, vaults, sync);
        self.builds.sidebar += 1;
        let key = SidebarKey {
            snapshot: index.id,
            language,
            place: self.place.clone(),
            vaults: vaults.to_vec(),
            sync,
        };
        self.sidebar = Some((key, sidebar));
        true
    }

    fn refresh_list(
        &mut self,
        index: &Index,
        vault: &OpenVault<'_>,
        name: SharedString,
        language: Language,
        around: &Surroundings,
    ) -> bool {
        let day = around.now.date_naive();
        let expired = index.expired_by(around.now.with_timezone(&Utc));
        let shown = self.list.as_ref().map(|(key, _)| key);
        let used = match &self.place {
            Place::RecentlyUsed if self.is_searching() => None,
            Place::RecentlyUsed => shown
                .filter(|key| key.place == self.place && key.query.is_empty())
                .filter(|_| self.choice.is_some())
                .and_then(|key| key.used)
                .or_else(|| Some(vault.use_mark())),
            _ => None,
        };
        if let Some(key) = shown
            && key.snapshot == index.id
            && key.language == language
            && key.vault == name
            && key.place == self.place
            && key.query == self.query.trim()
            && key.filter == self.filter
            && key.used == used
            && key.day == day
            && key.expired == expired
        {
            // A search that was changed and changed back.
            self.settle(index, None);
            return false;
        }
        let list = rows::build(
            index,
            vault,
            &rows::Asked {
                place: &self.place,
                vault: &name,
                query: &self.query,
                filter: self.filter,
                now: around.now,
            },
        );
        self.builds.list += 1;
        let key = ListKey {
            snapshot: index.id,
            language,
            vault: name,
            place: self.place.clone(),
            query: self.query.trim().to_string(),
            filter: self.filter,
            used,
            day,
            expired,
        };
        let before = self.list.replace((key, list));
        self.settle(index, before.as_ref().map(|(_, list)| list));
        true
    }

    /// Finds the selection its place in the list that is shown now. `before`
    /// is the list it was in, when that was another one.
    fn settle(&mut self, index: &Index, before: Option<&ListVm>) {
        let follow = std::mem::take(&mut self.follow);
        let Some(list) = self.list.as_ref().map(|(_, list)| list) else {
            return;
        };
        let lives = |choice: &Choice| {
            index
                .get(&choice.key)
                .is_some_and(|entry| entry.in_trash == choice.in_trash)
        };
        let choice = self.choice.clone();
        let next = match follow {
            Follow::Settle => match choice {
                Some(choice) if !lives(&choice) => before
                    .and_then(|before| neighbor(before, list, &choice.key))
                    // The last match of the chosen kind can go with it, and
                    // the list then shows matches of other kinds.
                    .or_else(|| {
                        let first = list.rows().next().filter(|_| self.is_searching())?;
                        Some(first.key.clone())
                    })
                    .and_then(|key| {
                        let in_trash = index.get(&key)?.in_trash;
                        Some(Choice {
                            key,
                            how: How::Neighbor,
                            in_trash,
                        })
                    }),
                choice => choice,
            },
            Follow::IfListed => choice.filter(|choice| list.row(&choice.key).is_some()),
            Follow::FirstMatch => list.rows().next().map(|row| Choice {
                key: row.key.clone(),
                how: How::Suggested,
                in_trash: false,
            }),
            Follow::BeforeSearch => {
                let before = self.before_search.take().filter(lives);
                choice
                    .filter(|choice| choice.how == How::Picked && lives(choice))
                    .or(before)
            }
        };
        if !self.is_searching() {
            self.before_search = None;
        }
        self.select(next);
    }

    /// The one place that changes the selection. What belongs to the entry
    /// that was selected ends with it, and the question also when the same
    /// entry is selected in another way.
    fn select(&mut self, choice: Option<Choice>) {
        let same = match (&self.choice, &choice) {
            (Some(now), Some(next)) => now.key == next.key,
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.reveal = None;
        }
        if self.choice != choice {
            self.question = None;
        }
        self.choice = choice;
    }

    fn refresh_page(
        &mut self,
        index: &Index,
        vault: &OpenVault<'_>,
        vaults: Vec<KnownVault>,
        sync: SyncState,
        around: &Surroundings,
    ) -> bool {
        let Some((list_key, count)) = self
            .list
            .as_ref()
            .map(|(key, list)| (key.clone(), list.head.count))
        else {
            return false;
        };
        // The question goes with any change of the vault, which may be one of
        // the entry, and when signing in cannot work any more. A change of the
        // selection has taken it already.
        self.question
            .take_if(|question| question.about != index.id || around.sap_gui == SapGui::Missing);
        let entry = self
            .choice
            .as_ref()
            .and_then(|choice| index.get(&choice.key));
        let idle = entry.is_none();
        let evening = evening(&around.now).filter(|_| idle);
        // The line about the evening stays for as long as the page that says
        // it does, and does not come back in the same evening.
        let shown = self.page.as_ref().map(|(key, _)| key);
        let still_says = shown.is_some_and(|key| {
            key.says_evening && key.evening == evening && key.list.place == self.place
        });
        let says_evening = evening.is_some() && (still_says || self.said_evening != evening);
        let key = PageKey {
            list: list_key,
            choice: self.choice.clone(),
            sap_gui: around.sap_gui,
            typing: around.typing,
            not_saved: sync == SyncState::NotSaved,
            question: self.question.is_some(),
            several_vaults: vaults.len() > 1,
            used: idle.then(|| vault.use_mark()),
            vaults: if idle { vaults } else { Vec::new() },
            evening,
            says_evening,
        };
        if self.page.as_ref().is_some_and(|(shown, _)| *shown == key) {
            return false;
        }
        let page = match entry {
            Some(entry) => self.entry_page(index, vault, entry, sync, around, &key),
            None => None,
        };
        let page = page.unwrap_or_else(|| {
            if self.is_searching() && count == 0 {
                return Page::NoMatch(pages::no_match(self.query.trim(), &key.vaults));
            }
            pages::empty_place(index, &self.place, count).unwrap_or_else(|| {
                Page::NothingSelected(pages::nothing_selected(
                    index,
                    vault,
                    &around.now,
                    says_evening,
                ))
            })
        });
        if matches!(page, Page::NothingSelected(_)) && says_evening {
            self.said_evening = evening;
        }
        self.builds.page += 1;
        self.page = Some((key, page));
        true
    }

    fn entry_page(
        &self,
        index: &Index,
        vault: &OpenVault<'_>,
        entry: &Indexed,
        sync: SyncState,
        around: &Surroundings,
        key: &PageKey,
    ) -> Option<Page> {
        let whole = vault.snapshot().find_entry(entry.key.as_str())?;
        let mut page = detail::build(
            index,
            entry,
            whole,
            &detail::Around {
                now: around.now,
                sap_gui: around.sap_gui,
                typing: around.typing,
                hold: self.hold(),
                sync,
                vault: key.list.vault.clone(),
            },
        );
        if self
            .question
            .as_ref()
            .is_some_and(|question| question.key == entry.key)
        {
            detail::ask(&mut page, entry, whole, key.several_vaults);
        }
        Some(Page::Entry(Box::new(page)))
    }

    fn indexed(&self, key: &EntryKey) -> Option<&Indexed> {
        self.index.as_ref()?.get(key)
    }
}

/// The entry next to `gone` in the list it was in, among those the new list
/// still has: the one that moved up into its row, else the one above it.
fn neighbor(before: &ListVm, now: &ListVm, gone: &EntryKey) -> Option<EntryKey> {
    let rows: Vec<&EntryRow> = before.rows().collect();
    let at = rows.iter().position(|row| row.key == *gone)?;
    let listed: HashSet<&EntryKey> = now.rows().map(|row| &row.key).collect();
    rows[at + 1..]
        .iter()
        .chain(rows[..at].iter().rev())
        .map(|row| &row.key)
        .find(|key| listed.contains(key))
        .cloned()
}

impl std::fmt::Debug for MainWindowVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MainWindowVm")
            .field("query_chars", &self.query.chars().count())
            .field("filter", &self.filter)
            .field("choice", &self.choice)
            .field("hold", &self.hold())
            .field("sidebar", &self.sidebar())
            .field("list", &self.list())
            .field("page", &self.page())
            .field("reveal", &self.reveal)
            .field("undo", &self.undo)
            .field("asks", &self.asks())
            .field("builds", &self.builds)
            .finish()
    }
}
