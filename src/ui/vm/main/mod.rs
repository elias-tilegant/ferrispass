//! The main window's model: the places at the side, the list, the page of an
//! entry, and the rules between them.
//!
//! It draws nothing. It reads the open vault through `app::read`, which
//! cannot change anything, and keeps a place, a search and a selection of
//! its own, so quick access keeps its own. A view sets what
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
//! first, or because the one that was selected is gone. Who takes an entry
//! away here goes on with the one next to it, as in a list of mail. When it
//! went by itself, by a sync, the view waits a moment before a press means the
//! one that stands in its place.

mod accounts;
mod apart;
mod clock;
mod detail;
pub mod differences;
mod files;
mod folders;
mod index;
pub mod landscape;
mod menu;
mod named;
mod names;
mod pages;
mod rows;
mod rules;
mod sidebar;
mod the_match;
mod update_hint;
mod versions;
mod words;

#[cfg(test)]
pub(crate) mod tests;

pub use accounts::{SignedOut, asks_for_an_account, name_of_the_list, signed_out};
pub use apart::Apart;
pub use clock::{Reveal, RevealBy, SHOWN_BY_BUTTON, SHOWN_BY_KEY, Step, UNDO, Undo};
pub use detail::{
    DetailVm, Does, Fact, FieldId, FieldValue, FieldVm, FirstStep, Lacks, LineStop, LineSystem,
    LineVm, MainAction, Notice, ProductionQuestion, SapGui, SecondAction, Unsaved, field_name,
};
use differences::{DifferencePage, Outcome, ShownSide};
pub use files::{FileId, FileLine, FileLines, file_name};
pub use folders::{FolderPage, FolderRow, Goal, Holds, Naming, ToDelete, folder_name};
pub use index::{ListKind, Narrow, SignInField};
pub use landscape::SystemRole;
pub use menu::{MenuCommand, Subject};
pub use pages::{Looked, NamedVault, NoMatch, NothingSelected, Offered, Page, evening};
pub use rows::{
    ApartRow, EXPIRES_SOON_DAYS, EndDoes, EntryRow, Expiry, KindCount, ListEnd, ListHead, ListItem,
    ListVm, RowState, expiry,
};
pub use rules::{CopyShown, EscState, EscStep, esc};
pub use sidebar::{
    Adds, EndSign, SidebarGroup, SidebarItem, SidebarRow, SidebarVm, SyncState, Zone, sort_by_name,
    vaults_by_name,
};
pub use the_match::{Marked, RowMark};
pub use update_hint::UpdateHint;
pub use versions::{
    BringsBack, NowLine, OneVersion, Shows, TheVersions, VersionLine, VersionList, VersionsPage,
    WayBack,
};
pub use words::role_word;

/// A place of the window: everything, the favorites, a folder.
pub use crate::app::LibrarySelection as Place;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use chrono::{DateTime, Local, NaiveDate, Utc};
use gpui::SharedString;

use crate::app::confirmed::{Confirmed, SignInTarget};
use crate::app::read::{KnownVault, OpenVault, SnapshotId, VaultSession};
use crate::app::{AppState, NotWritten, SaveStatus};
use crate::i18n::{Language, current_language};
use crate::keepass::SaveTrouble;
use crate::tr;
use crate::ui::ds::components::{ListSelection, move_selection};
use crate::ui::vm::news::NewsLine;
use crate::ui::vm::question::Question;
use crate::update::UpdateInfo;
use apart::{Care, Listed};
use index::{Index, Indexed};
use sidebar::CareRows;

/// Which entry something is about: its id, and the vault it is in for as long
/// as that is unlocked. A copy of a vault has the same ids, so a key that is
/// left over from another vault, or from before a lock, equals none of this
/// one. A folder in the trash is a line of the list like an entry, and has a
/// key as well (`folders.rs`).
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
    /// The window is back at this step of the way ([`MainWindowVm::steps_back`]),
    /// for whoever keeps more about it. Nobody has to have pressed "Back": the
    /// page can have ended by itself.
    pub came_back: Option<usize>,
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
    /// By a click, an arrow key or a link, or by taking away the one next to
    /// it.
    Picked,
    /// It is the first match of a search.
    Suggested,
    /// The entry that was selected went away by itself, and this one is next
    /// to it, or the first match when a search has none next to it.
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
    /// goes to its neighbor only when its entry is gone, or when somebody has
    /// just put it somewhere else.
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
    naming: Option<Naming>,
    /// Folders that are unfolded only while something is carried over them.
    unfolded_for_a_drag: Vec<SharedString>,
    news: Option<NewsLine>,
    care: CareRows,
}

#[derive(Clone, PartialEq, Eq)]
struct ListKey {
    snapshot: SnapshotId,
    language: Language,
    /// The name of the vault, which another vault of that name changes.
    vault: SharedString,
    place: Place,
    query: String,
    filter: Option<Narrow>,
    /// Which entries were used and when, for the list of those. It stays as
    /// it is while an entry is selected: the row somebody copies from does
    /// not jump to the top under the pointer.
    used: Option<u64>,
    /// The state words go by the day and by what has expired.
    day: NaiveDate,
    expired: usize,
    /// The list of a page that is no place, instead of all of this.
    apart: Option<Listed>,
}

#[derive(Clone, PartialEq, Eq)]
struct PageKey {
    /// Everything a new list means for the page: which entry it finds, and
    /// that it finds none.
    list: ListKey,
    choice: Option<Choice>,
    sap_gui: SapGui,
    typing: bool,
    unsaved: Option<Unsaved>,
    /// Which state of the questions about the vault an entry is shown with.
    asked: Option<differences::Mark>,
    question: bool,
    versions: Option<versions::Shown>,
    unfolded: Option<files::Unfolded>,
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
    /// Return, in the list or on the button itself.
    Return,
    /// The mouse, or VoiceOver.
    Click,
}

/// What the question before a production system is about: the entry, as it
/// was when somebody pressed the button.
#[derive(Clone, PartialEq)]
struct Asked {
    key: EntryKey,
    vault: SnapshotId,
}

/// The main window's model. See the module's documentation.
pub struct MainWindowVm {
    place: Place,
    query: String,
    filter: Option<Narrow>,
    choice: Option<Choice>,
    follow: Follow,
    /// The entry somebody has just taken out of the list here.
    leaving: Option<EntryKey>,
    /// The folder that gets a name now.
    naming: Option<Naming>,
    /// Folders that are unfolded only while something is carried over them.
    unfolded_for_a_drag: Vec<SharedString>,
    /// What was selected when the search began.
    before_search: Option<Choice>,

    /// The vault that is shown, and the last place in every vault that was,
    /// for as long as the app runs. In memory only, and nothing somebody wrote
    /// into the vault: a folder is there with its id, and a tag, which is its
    /// own name, is not kept.
    vault: Option<PathBuf>,
    places: HashMap<PathBuf, Place>,

    index: Option<Rc<Index>>,
    sidebar: Option<(SidebarKey, SidebarVm)>,
    /// Which of its rows is marked.
    marked: Marked,
    list: Option<(ListKey, ListVm)>,
    page: Option<(PageKey, Page)>,
    builds: Builds,

    reveal: Option<Reveal>,
    /// The secrets of the question on the page that show. Both sides can.
    sides: Vec<ShownSide>,
    undo: Option<Undo>,
    question: Option<Question<Asked>>,
    /// The earlier versions of the entry, while they are open.
    versions: Option<versions::Versions>,
    /// The page that shows all of its files.
    unfolded: Option<files::Unfolded>,
    /// The production systems somebody said yes to, here or in quick access,
    /// until the vault locks.
    confirmed: Confirmed,
    /// The last evening the page has said that it is late.
    said_evening: Option<NaiveDate>,
    /// "Security" and "When someone leaves".
    care: Care,
    /// The update whose page is open in the place of the list and the entry.
    offered: Option<UpdateInfo>,
}

impl Default for MainWindowVm {
    fn default() -> Self {
        Self {
            place: Place::AllItems,
            query: String::new(),
            filter: None,
            choice: None,
            follow: Follow::default(),
            leaving: None,
            naming: None,
            unfolded_for_a_drag: Vec::new(),
            before_search: None,
            vault: None,
            places: HashMap::new(),
            index: None,
            sidebar: None,
            marked: Marked::default(),
            list: None,
            page: None,
            builds: Builds::default(),
            reveal: None,
            sides: Vec::new(),
            undo: None,
            question: None,
            versions: None,
            unfolded: None,
            confirmed: Confirmed::default(),
            said_evening: None,
            care: Care::default(),
            offered: None,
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

    /// What somebody narrowed the list to. The list shows everything while it
    /// has nothing of that, and says so in its head, so a choice never makes a
    /// place or a search look empty.
    pub fn filter(&self) -> Option<&Narrow> {
        self.filter.as_ref()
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
        let was_apart = self.care.shown.is_some();
        if was_apart {
            self.leave_apart();
        }
        if place == Place::RecentlyUsed
            && let Some((shown, _)) = &mut self.list
        {
            shown.used = None;
        } else if self.place == place && !self.is_searching() && self.filter.is_none() && !was_apart
        {
            return;
        }
        // It was about what the screen showed, which is another list now.
        self.question = None;
        self.close_versions();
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
                // The page of a folder that is not in the trash was there for
                // a question, which is over.
                self.before_search = self
                    .choice
                    .clone()
                    .filter(|choice| choice.in_trash || !self.is_folder(&choice.key));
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

    /// Narrows the list to one kind, one tag or the entries with a code, or
    /// shows everything again.
    pub fn narrow(&mut self, to: Option<Narrow>) {
        if self.filter == to {
            return;
        }
        self.question = None;
        self.filter = to;
        self.follow = if self.is_searching() {
            Follow::FirstMatch
        } else {
            Follow::IfListed
        };
    }

    /// A click on a row, on a system of the line or on the first step. An
    /// entry the vault does not have changes nothing, and one of another vault
    /// waits until that is shown ([`Self::wants_vault`]). The key of a folder
    /// shows its page.
    pub fn pick(&mut self, key: &EntryKey) {
        let is_asked_about = self
            .list()
            .is_some_and(|list| list.difference(key).is_some());
        let index = self.index.as_ref();
        let in_trash = index.and_then(|index| index.is_in_trash(key));
        let Some(in_trash) = in_trash.or(is_asked_about.then_some(false)) else {
            self.pick_elsewhere(key);
            return;
        };
        self.switches_the_vault();
        self.select(Some(Choice {
            key: key.clone(),
            how: How::Picked,
            in_trash,
        }));
        // Its row leads to the entry, also from one of its versions.
        self.close_versions();
    }

    /// ↑ (`-1`) or ↓ (`1`) through the rows, past the heads. It stops at both
    /// ends, and the row it lands on counts as picked.
    pub fn step(&mut self, delta: isize) {
        let Some(list) = self.list() else {
            return;
        };
        let at = self
            .selected()
            .and_then(|key| list.keys().position(|listed| listed == key));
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
        let key = at.and_then(|at| self.list()?.keys().nth(at).cloned());
        if let Some(key) = key {
            self.pick(&key);
        }
    }

    /// Selects nothing: the page of a folder that was to be deleted goes.
    pub fn pick_nothing(&mut self) {
        self.select(None);
    }

    // ----------------------------------------------------- the folders --

    /// Begins to give a folder its name, or ends it. The view has the field
    /// and what is written in it. A folder that is not there is not named.
    pub fn name_folder(&mut self, naming: Option<Naming>) {
        self.naming = naming.filter(|naming| {
            let id = match naming {
                Naming::New { inside: None } => return self.index.is_some(),
                Naming::New { inside: Some(id) } | Naming::Folder(id) => id,
            };
            self.index
                .as_ref()
                .is_some_and(|index| index.folder(id).is_some())
        });
    }

    /// The folder that gets a name now.
    pub fn naming(&self) -> Option<&Naming> {
        self.naming.as_ref()
    }

    /// The key of the live folder `id`, for its page and for the trash.
    pub fn folder_key(&self, id: &str) -> Option<EntryKey> {
        let index = self.index.as_ref()?;
        index
            .folder(id)
            .filter(|folder| folder.depth > 0)
            .map(|folder| index.key(&folder.id))
    }

    /// The name of the live folder `id` as the vault has it, to change it.
    pub fn folder_name(&self, id: &str) -> Option<SharedString> {
        let folder = self.index.as_ref()?.folder(id)?;
        Some(folder.own_name.clone())
    }

    /// The top of the vault, for a folder that comes into no other.
    pub fn top_folder(&self) -> Option<SharedString> {
        let top = self.index.as_ref()?.folders.first()?;
        Some(top.id.clone())
    }

    /// Whether `key` is that of a folder, live or in the trash.
    pub fn is_folder(&self, key: &EntryKey) -> bool {
        self.index
            .as_ref()
            .is_some_and(|index| index.get(key).is_none() && index.is_in_trash(key).is_some())
    }

    /// The folders that have to be unfolded for a new one in the folder `id`
    /// to be seen, from the outside in.
    pub fn folded_on_the_way(&self, id: &str) -> Vec<SharedString> {
        let index = self.index.as_ref();
        index.map_or_else(Vec::new, |index| index.folded_on_the_way(id))
    }

    /// Whether the window shows the folder `id` or one in it.
    pub fn shows_folder(&self, id: &str) -> bool {
        let (Place::Group(shown), None) = (&self.place, self.apart()) else {
            return false;
        };
        self.index.as_ref().is_some_and(|index| {
            index
                .way_to(shown)
                .into_iter()
                .any(|at| index.folders[at].id == id)
        })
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

    /// The main button was pressed, at `now`: when the key or the button of
    /// the mouse went down, which is what the question goes by. The view
    /// refreshes first, so that a change of the vault counts, runs what comes
    /// back and refreshes again. A click that does something also picks the
    /// entry, as a click on its row does.
    ///
    /// Before the first sign-in to a production system since the vault was
    /// unlocked the page asks, and the answer is a second press. It counts
    /// only once the question has been on the screen for a moment, which
    /// [`Self::question_drawn`] says: without that call no press signs in to
    /// a production system. The model cannot tell a second press from a key
    /// that is held down, so the view keeps the repeats of one away.
    ///
    /// On "Security" and "When someone leaves" Return changes passwords, so
    /// it signs in to nothing there, whatever the entry is.
    pub fn press(&mut self, by: PressedBy, now: Instant) -> Press {
        if by == PressedBy::Return && self.apart().is_some() {
            return Press::Nothing;
        }
        if let Some(folder) = self.page().and_then(Page::folder) {
            // Of a folder that is still there the page asks, and the answer
            // is no press of the main action.
            return if folder.in_trash && self.selected() == Some(&folder.key) {
                Press::Run(folder.key.clone(), Does::Restore)
            } else {
                Press::Nothing
            };
        }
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
        if does == Does::SignIn && production && !self.is_confirmed(&key) {
            let Some(vault) = self.index.as_ref().map(|index| index.id) else {
                return Press::Nothing;
            };
            let asked = Asked {
                key: key.clone(),
                vault,
            };
            match &self.question {
                Some(question) if *question.about() == asked => {
                    if !question.is_answered_by(&asked, now) {
                        return Press::Nothing;
                    }
                }
                _ => {
                    // First, since picking an entry ends a question.
                    self.pick_by(by, &key);
                    self.question = Some(Question::new(asked));
                    return Press::Asked;
                }
            }
            if let Some(target) = self.target(&key) {
                self.confirmed.add(key.vault, target);
            }
        }
        self.question = None;
        self.pick_by(by, &key);
        Press::Run(key, does)
    }

    /// A click on the large button also picks its entry.
    fn pick_by(&mut self, by: PressedBy, key: &EntryKey) {
        if by == PressedBy::Click {
            self.pick(key);
        }
    }

    /// What a sign-in with this entry goes to, for a production system.
    fn target(&self, key: &EntryKey) -> Option<SignInTarget> {
        self.indexed(key)?.target
    }

    /// Whether somebody said yes to the system this entry signs in to.
    fn is_confirmed(&self, key: &EntryKey) -> bool {
        self.target(key)
            .is_some_and(|target| self.confirmed.contains(key.vault, target))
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
            && on_the_page.as_ref() == Some(&question.about().key)
        {
            question.question_drawn(now);
        }
        if let Some(question) = self.version_question() {
            question.question_drawn(now);
        }
    }

    /// The page is scrolled past the question. No press answers it until it
    /// is on the screen again.
    pub fn question_out_of_sight(&mut self) {
        if let Some(question) = &mut self.question {
            question.out_of_sight();
        }
        if let Some(question) = self.version_question() {
            question.out_of_sight();
        }
    }

    /// Whether the page asks about a production system, or about a version
    /// that cannot come back without a loss.
    pub fn asks(&self) -> bool {
        self.question.is_some() || self.asks_about_a_version()
    }

    /// "Cancel", or Esc: does not sign in, and brings nothing back.
    pub fn answer_no(&mut self) {
        self.question = None;
        self.ask_about_no_version();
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
    /// and for 6 by the key. The key never cuts short what the button
    /// started. Returns whether the secret is shown.
    pub fn reveal(&mut self, field: FieldId, by: RevealBy, now: Instant) -> bool {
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
        self.reveal = Some(Reveal {
            key,
            field,
            version: None,
            until,
        });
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
        self.sides.clear();
    }

    /// Somebody has just taken the entry `key` out of the list here: to the
    /// trash, out of it, to another folder, or for good. The view says so
    /// before it refreshes.
    /// The entry next to it is the one they go on with.
    pub fn takes_away(&mut self, key: &EntryKey) {
        self.leaving = Some(key.clone());
    }

    /// An entry or a folder was put into the trash at `now`. Those that went
    /// there right before it can still be taken back after it.
    pub fn was_deleted(&mut self, key: &EntryKey, now: Instant) {
        self.takes_away(key);
        let place = self.shows_folder(key.as_str()).then(|| self.place.clone());
        let key = key.clone();
        self.did(Step::Trashed { key, place }, now);
    }

    /// An entry was put into the folder `to` at `now`, from the folder `from`,
    /// both by their ids.
    pub fn was_moved(
        &mut self,
        key: &EntryKey,
        from: SharedString,
        to: SharedString,
        now: Instant,
    ) {
        self.takes_away(key);
        let key = key.clone();
        self.did(Step::Moved { key, from, to }, now);
    }

    fn did(&mut self, step: Step, now: Instant) {
        let mut steps = match self.undo.take() {
            Some(undo) if now < undo.until => undo.steps,
            _ => Vec::new(),
        };
        // The way back of an entry that was moved twice in a row is two steps.
        // One that is in the trash again has only the last way out of it.
        if matches!(step, Step::Trashed { .. }) {
            steps.retain(|other| !matches!(other, Step::Trashed { key, .. } if key == step.key()));
        }
        steps.push(step);
        self.undo = Some(Undo {
            steps,
            until: now + UNDO,
        });
    }

    /// The entry or the folder `key` came out of the trash at `now`, by ⌘Z or
    /// by its page.
    pub fn was_restored(&mut self, key: &EntryKey, now: Instant) {
        let is = |step: &Step| matches!(step, Step::Trashed { key: gone, .. } if gone == key);
        self.is_over(key, now, is);
    }

    /// This step was taken back at `now`.
    pub fn was_taken_back(&mut self, done: &Step, now: Instant) {
        self.is_over(done.key(), now, |step| step == done);
    }

    /// Lets go of a step. When it is one of those that can still be taken
    /// back, there is as much time again for the one before.
    fn is_over(&mut self, key: &EntryKey, now: Instant, is: impl Fn(&Step) -> bool) {
        self.takes_away(key);
        self.undo.take_if(|undo| now >= undo.until);
        if let Some(undo) = &mut self.undo
            && let Some(at) = undo.steps.iter().rposition(is)
        {
            undo.steps.remove(at);
            undo.until = undo.until.max(now + UNDO);
        }
        self.undo.take_if(|undo| undo.steps.is_empty());
    }

    /// What ⌘Z takes back at `now`: of what was done in a row, the last one
    /// that still stands. The offer is over when the time is.
    pub fn undo_step(&self, now: Instant) -> Option<&Step> {
        let undo = self.undo.as_ref().filter(|undo| now < undo.until)?;
        let index = self.index.as_ref()?;
        // Somebody can have put one back already, here or by a sync.
        undo.steps.iter().rev().find(|step| match step {
            Step::Trashed { key, .. } => index.is_in_trash(key) == Some(true),
            Step::Moved { key, from, to } => {
                let there = index.get(key).filter(|entry| !entry.in_trash);
                there.is_some_and(|entry| index.folders[entry.folder].id == *to)
                    && index.folder(from).is_some()
            }
        })
    }

    /// The entry or the folder ⌘Z takes back.
    pub fn undoable(&self, now: Instant) -> Option<&EntryKey> {
        self.undo_step(now).map(Step::key)
    }

    /// What the head of the list says as long as ⌘Z takes something back.
    pub fn undo_words(&self, now: Instant) -> Option<SharedString> {
        let index = self.index.as_ref()?;
        Some(match self.undo_step(now)? {
            Step::Trashed { key, .. } => {
                let name = match index.get(key) {
                    Some(entry) => entry.title(),
                    None => index.folder_page(key, SharedString::default())?.name,
                };
                tr!("main.undo.in_trash", entry = name)
            }
            Step::Moved { key, to, .. } => {
                let folder = index.folder(to)?;
                let entry = index.get(key)?.title();
                if folder.depth == 0 {
                    tr!("main.undo.loose", entry = entry)
                } else {
                    tr!("main.undo.moved", folder = folder.name(), entry = entry)
                }
            }
        })
    }

    /// Where the entry or the folder is that somebody has just taken out of the
    /// trash. The list shows the trash, so nothing else says it. Each name goes
    /// through `cut`, which can make it shorter.
    pub fn restored_words(
        &self,
        key: &EntryKey,
        cut: impl Fn(SharedString) -> SharedString,
    ) -> Option<SharedString> {
        let index = self.index.as_ref()?;
        let (name, inside) = match index.folder(key.as_str()) {
            Some(folder) => (folder.name(), folder.parent?),
            None => {
                let entry = index.get(key).filter(|entry| !entry.in_trash)?;
                (entry.title(), entry.folder)
            }
        };
        let is_folder = index.folder(key.as_str()).is_some();
        let (name, inside) = (cut(name), &index.folders[inside]);
        Some(if inside.depth > 0 {
            let folder = cut(inside.name());
            tr!("main.restored.in_folder", folder = folder, entry = name)
        } else if is_folder {
            tr!("main.restored.folder", folder = name)
        } else {
            tr!("main.restored.loose", entry = name)
        })
    }

    /// The folder a live entry is in, by its id.
    pub fn folder_of(&self, key: &EntryKey) -> Option<SharedString> {
        let index = self.index.as_ref()?;
        let entry = index.get(key).filter(|entry| !entry.in_trash)?;
        Some(index.folders[entry.folder].id.clone())
    }

    /// Why the last save failed. The changes are in memory only.
    pub fn unsaved(&self) -> Option<Unsaved> {
        self.page.as_ref().and_then(|(key, _)| key.unsaved)
    }

    /// Whether "Differences" shows, and what is asked there is why the last
    /// save failed. The sentence under its list says that.
    pub fn question_is_why(&self) -> bool {
        let trouble = self.unsaved().map(|unsaved| unsaved.trouble);
        self.differences().is_some() && trouble == Some(SaveTrouble::BothChanged)
    }

    /// The same while the page does not say it: that of an entry does, and that
    /// of a question whose answer is not in the file. The overview of
    /// "Security" has a row for it, and see [`Self::question_is_why`].
    pub fn unsaved_beside_the_page(&self) -> Option<Unsaved> {
        let on_the_page = match self.page() {
            Some(Page::Entry(_)) => true,
            Some(Page::Apart) => {
                let is_not_saved = |page: &Rc<DifferencePage>| {
                    matches!(page.outcome, Some(Outcome::NotSaved { .. }))
                };
                self.overview_says_unsaved()
                    || self.question_is_why()
                    || self.difference().is_some_and(is_not_saved)
            }
            _ => false,
        };
        self.unsaved().filter(|_| !on_the_page)
    }

    /// Whether an entry that is not in the trash is a favorite.
    pub fn has_favorites(&self) -> bool {
        self.index.as_ref().is_some_and(|index| {
            index.entries[..index.live]
                .iter()
                .any(|entry| entry.starred)
        })
    }

    /// Whether the vault says that nothing goes to the trash: an entry is
    /// deleted for good then, and somebody has to be asked before.
    pub fn trash_is_off(&self) -> bool {
        self.index.as_ref().is_some_and(|index| index.trash_is_off)
    }

    /// When the next of the two ends, for the view's timer.
    pub fn next_end(&self) -> Option<Instant> {
        let reveal = self.reveal.as_ref().map(|reveal| reveal.until);
        let undo = self.undo.as_ref().map(|undo| undo.until);
        let sides = self.sides.iter().map(|shown| shown.until);
        reveal.into_iter().chain(undo).chain(sides).min()
    }

    /// Lets go of what has ended by `now`. Returns whether something did.
    pub fn end(&mut self, now: Instant) -> bool {
        let left = |vm: &Self| (vm.reveal.is_some(), vm.undo.is_some(), vm.sides.len());
        let before = left(self);
        self.reveal.take_if(|reveal| now >= reveal.until);
        self.undo.take_if(|undo| now >= undo.until);
        self.sides.retain(|shown| now < shown.until);
        before != left(self)
    }

    // --------------------------------------------------------- building --

    /// The page about this update is open, or none is.
    pub fn offers(&mut self, update: Option<UpdateInfo>) {
        self.offered = update;
    }

    /// Brings the model up to the state of the app, and says which parts are
    /// new. Without a change it compares and builds nothing.
    pub fn refresh(&mut self, state: &AppState, around: &Surroundings) -> Refreshed {
        let Some(vault) = state.open_vault() else {
            let had = self.close();
            self.care.without_a_vault(state, around);
            return had;
        };
        let index = self.index(&vault);
        self.confirmed = state.confirmed();
        self.keep_place(&index, &vault);
        self.name_folder(self.naming.clone());
        let vaults = state.known_vaults();
        let answers_are_saved = differences::are_being_saved(state, index.id);
        let unsaved = state.save_trouble_to_say().map(|trouble| Unsaved {
            trouble,
            trying: matches!(state.save_status(), SaveStatus::Saving),
            can_make_the_file_again: state
                .save_advice()
                .is_some_and(NotWritten::the_file_can_be_made_again),
            copied: state.saved_copy().is_some_and(|copy| copy.is_current),
            something_is_typed: false,
            an_entry_waits: state.a_draft_waits_in_front(),
            a_discard_takes_the_entry: state
                .save_advice()
                .is_some_and(NotWritten::a_discard_takes_the_entry),
        });
        let open = differences::open_differences(state, index.id);
        let sync = if answers_are_saved {
            SyncState::Saving
        } else {
            match SyncState::of(unsaved.is_some(), state.sync_status()) {
                SyncState::Waiting if open.is_some() => SyncState::Undecided,
                sync => sync,
            }
        };
        let language = current_language();
        let news = NewsLine::of(
            state.update_status(),
            state.greeting(),
            state.is_greeted(),
            self.offered.as_ref(),
        );
        let mut care_changed = self.care.refresh(state, around);
        while self.care.is_over() {
            self.step_back();
            self.care.refresh(state, around);
            care_changed = true;
        }
        let came_back = self.care.came_back.take();
        let news = news.as_ref();
        let mut sidebar = self.refresh_sidebar(&index, language, &vaults, sync, open, news);
        if self.go_to_the_picked(&index, &vault) {
            sidebar |= self.refresh_sidebar(&index, language, &vaults, sync, open, news);
        }
        let name = self.sidebar().map(|sidebar| sidebar.vault.clone());
        let name = name.unwrap_or_default();
        let list = self.refresh_list(state, &index, &vault, name, language, around);
        // Only now it is sure which entry is selected.
        self.mark_a_place(&index);
        let beside_changed = self.choose_apart(state, &index, around) || care_changed;
        let page = self.refresh_page(state, &index, &vault, vaults, unsaved, around);
        Refreshed {
            sidebar,
            list: list || came_back.is_some(),
            page: page || (beside_changed && self.apart().is_some()),
            came_back,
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
            came_back: None,
        };
        self.remember_place();
        self.care.put_away();
        *self = Self {
            places: std::mem::take(&mut self.places),
            builds: self.builds,
            said_evening: self.said_evening,
            care: std::mem::take(&mut self.care),
            ..Self::default()
        };
        had
    }

    fn remember_place(&mut self) {
        let Some(path) = self.vault.take() else {
            return;
        };
        if self.place.tag().is_some() {
            self.places.remove(&path);
        } else {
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
            self.come_back(vault.id().session());
        }
        let index = Rc::new(Index::build(vault));
        self.builds.index += 1;
        self.index = Some(Rc::clone(&index));
        index
    }

    /// A folder that is gone, or is in the trash by now, is no place, and
    /// neither is a tag that no entry has any more.
    fn keep_place(&mut self, index: &Index, vault: &OpenVault<'_>) {
        // It was there when the list was made that shows this state of it.
        let shown = self.list.as_ref().map(|(key, _)| key);
        if shown.is_some_and(|key| key.snapshot == index.id && key.place == self.place) {
            return;
        }
        let is_there = match &self.place {
            Place::Group(id) => index.folder(id).is_some(),
            Place::Tag(tag) => !vault.snapshot().entries_with_tag(tag).is_empty(),
            _ => true,
        };
        if !is_there {
            self.place = Place::AllItems;
        }
    }

    fn refresh_sidebar(
        &mut self,
        index: &Index,
        language: Language,
        vaults: &[KnownVault],
        sync: SyncState,
        open: Option<usize>,
        news: Option<&NewsLine>,
    ) -> bool {
        let care = CareRows {
            open,
            decided: self.care.decided.is_some(),
            count: self.care.count(),
            shown: self.care.shown,
        };
        if let Some((key, _)) = &self.sidebar
            && key.snapshot == index.id
            && key.language == language
            && key.place == self.place
            && key.vaults == vaults
            && key.sync == sync
            && key.care == care
            && key.news.as_ref() == news
            && key.naming == self.naming
            && key.unfolded_for_a_drag == self.unfolded_for_a_drag
        {
            return false;
        }
        let mut sidebar = sidebar::build(
            index,
            &self.place,
            care,
            vaults,
            sync,
            self.naming.as_ref(),
            &self.unfolded_for_a_drag,
        );
        sidebar.news = news.cloned();
        self.builds.sidebar += 1;
        let key = SidebarKey {
            snapshot: index.id,
            language,
            place: self.place.clone(),
            vaults: vaults.to_vec(),
            sync,
            care,
            naming: self.naming.clone(),
            unfolded_for_a_drag: self.unfolded_for_a_drag.clone(),
            news: news.cloned(),
        };
        self.sidebar = Some((key, sidebar));
        true
    }

    fn refresh_list(
        &mut self,
        state: &AppState,
        index: &Index,
        vault: &OpenVault<'_>,
        name: SharedString,
        language: Language,
        around: &Surroundings,
    ) -> bool {
        let day = around.now.date_naive();
        let expired = index.expired_by(around.now.with_timezone(&Utc));
        let apart = self.apart();
        let apart = apart.and_then(|apart| self.care.listed(state, apart));
        let shown = self.list.as_ref().map(|(key, _)| key);
        let used = match &self.place {
            Place::RecentlyUsed if self.is_searching() || apart.is_some() => None,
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
            && key.apart == apart
        {
            // A search that was changed and changed back.
            self.settle(index, None);
            return false;
        }
        let asked = rows::Asked {
            place: &self.place,
            vault: &name,
            query: &self.query,
            filter: self.filter.as_ref(),
            now: around.now,
        };
        let list = match &apart {
            Some(apart) => apart.list(state, index),
            None => rows::build(index, vault, &asked),
        };
        // Those lists are built again with every change of a vault, and most
        // changes are not about them.
        let same = self.list.as_ref().map(|(_, shown)| shown);
        let same = same.filter(|shown| apart.is_some() && **shown == list);
        let (list, is_new) = match same {
            Some(shown) => (shown.clone(), false),
            None => (list, true),
        };
        self.builds.list += usize::from(is_new);
        // What nothing here has any more is over. In a search it can be back
        // with the next letter.
        if !self.is_searching() && !list.head.is_narrowed() {
            self.filter = None;
        }
        let key = ListKey {
            snapshot: index.id,
            language,
            vault: name,
            place: self.place.clone(),
            query: self.query.trim().to_string(),
            filter: self.filter.clone(),
            used,
            day,
            expired,
            apart,
        };
        let before = self.list.replace((key, list));
        self.settle(index, before.as_ref().map(|(_, list)| list));
        is_new
    }

    /// Finds the selection its place in the list that is shown now. `before`
    /// is the list it was in, when that was another one.
    fn settle(&mut self, index: &Index, before: Option<&ListVm>) {
        let follow = std::mem::take(&mut self.follow);
        let leaving = self.leaving.take();
        let Some(list) = self.list.as_ref().map(|(_, list)| list) else {
            return;
        };
        let lives = |choice: &Choice| index.is_in_trash(&choice.key) == Some(choice.in_trash);
        // An entry that a sync puts into another folder stays on the page:
        // somebody is reading it.
        let is_put_away = |choice: &Choice| {
            leaving.as_ref() == Some(&choice.key)
                && list.position(&choice.key).is_none()
                && before.is_some_and(|before| before.position(&choice.key).is_some())
        };
        let choice = self.choice.clone();
        let next = match follow {
            // There is a question on the page, so one goes on with the next
            // when its own is gone.
            _ if matches!(self.apart(), Some(Apart::Differences(_))) => {
                let listed = |choice: &Choice| list.difference(&choice.key).is_some();
                let next = |how| {
                    move |key| Choice {
                        key,
                        how,
                        in_trash: false,
                    }
                };
                let beside = |gone: &Choice| neighbor(before?, list, &gone.key);
                let before_search = self.before_search.take();
                let had = before_search.filter(|_| !choice.as_ref().is_some_and(listed));
                let had = had.or(choice);
                let is_picked = had.as_ref().is_some_and(listed);
                if is_picked {
                    self.care.at_once = None;
                }
                let beside = had.as_ref().and_then(beside).map(next(How::Neighbor));
                let first = || self.first_to_decide().map(next(How::Suggested));
                // Many of them have a page before the first question.
                match had.filter(listed).or(beside) {
                    _ if self.care.at_once.is_some() || self.care.decided.is_some() => None,
                    None if self.care.has_an_overview() => None,
                    had => had.or_else(first),
                }
            }
            // On the others an entry that left the list has no neighbor to go
            // on with. The overview says what comes next.
            _ if self.apart().is_some() => {
                let listed = |choice: &Choice| lives(choice) && list.row(&choice.key).is_some();
                let before = self.before_search.take().filter(listed);
                choice
                    .filter(|choice| choice.how == How::Picked && listed(choice))
                    .or(before)
            }
            Follow::Settle => match choice {
                Some(choice) if !lives(&choice) || is_put_away(&choice) => before
                    .and_then(|before| neighbor(before, list, &choice.key))
                    // The last match of the chosen kind can go with it, and
                    // the list then shows matches of other kinds.
                    .or_else(|| {
                        let first = list.rows().next().filter(|_| self.is_searching())?;
                        Some(first.key.clone())
                    })
                    .and_then(|key| {
                        let in_trash = index.is_in_trash(&key)?;
                        let by_hand = leaving.as_ref() == Some(&choice.key);
                        Some(Choice {
                            key,
                            how: if by_hand { How::Picked } else { How::Neighbor },
                            in_trash,
                        })
                    }),
                choice => choice,
            },
            Follow::IfListed => choice.filter(|choice| list.position(&choice.key).is_some()),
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
            self.versions = None;
            self.unfolded = None;
        }
        if self.choice != choice {
            self.question = None;
        }
        self.choice = choice;
    }

    fn refresh_page(
        &mut self,
        state: &AppState,
        index: &Index,
        vault: &OpenVault<'_>,
        vaults: Vec<KnownVault>,
        unsaved: Option<Unsaved>,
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
        // the entry, when signing in cannot work any more, and when quick
        // access has got the answer. A change of the selection has taken it
        // already.
        let over = self.question.as_ref().is_some_and(|question| {
            let asked = question.about();
            asked.vault != index.id
                || around.sap_gui == SapGui::Missing
                || self.is_confirmed(&asked.key)
        });
        if over {
            self.question = None;
        }
        self.follow_versions(index, vault);
        let chosen = self.choice.as_ref().map(|choice| &choice.key);
        let entry = chosen.and_then(|key| index.get(key));
        let folder = chosen
            .filter(|_| entry.is_none())
            .and_then(|key| index.folder_page(key, list_key.vault.clone()));
        let apart = self.apart().is_some();
        let idle = entry.is_none() && folder.is_none() && !apart;
        // Nobody makes a joke beside a save that failed.
        let evening = evening(&around.now).filter(|_| idle && unsaved.is_none());
        // The line about the evening stays for as long as the page that says
        // it does, and does not come back in the same evening.
        let shown = self.page.as_ref().map(|(key, _)| key);
        let still_says = shown.is_some_and(|key| {
            key.says_evening && key.evening == evening && key.list.place == self.place
        });
        let says_evening = evening.is_some() && (still_says || self.said_evening != evening);
        let mut key = PageKey {
            list: list_key,
            choice: self.choice.clone(),
            sap_gui: around.sap_gui,
            typing: around.typing,
            unsaved,
            asked: entry.and_then(|_| differences::mark_of_the_questions(state, index.id)),
            question: self.question.is_some(),
            versions: self.versions.as_ref().map(versions::Versions::shown),
            unfolded: self.unfolded.clone(),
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
            Some(entry) => self.entry_page(state, index, vault, entry, around, &key),
            None => folder.map(|folder| Page::Folder(Box::new(folder))),
        };
        let page = page.unwrap_or_else(|| {
            if apart {
                return Page::Apart;
            }
            if self.is_searching() && count == 0 {
                let quiet = unsaved.is_some();
                return Page::NoMatch(pages::no_match(self.query.trim(), &key.vaults, quiet));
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
        if self.asks_about_a_version() && !page.asks_about_a_version() {
            self.ask_about_no_version();
            key.versions = self.versions.as_ref().map(versions::Versions::shown);
        }
        self.builds.page += 1;
        self.page = Some((key, page));
        true
    }

    fn entry_page(
        &self,
        state: &AppState,
        index: &Index,
        vault: &OpenVault<'_>,
        entry: &Indexed,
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
                unsaved: key.unsaved,
                undecided: differences::undecided(state, index.id, entry.key.as_str()),
                vault: key.list.vault.clone(),
                code_period: vault
                    .code_period(entry.key.as_str())
                    .filter(|_| whole.has_otp),
            },
        );
        let (as_of, unfolded) = (entry.times.changed_at, self.unfolded.as_ref());
        page.files = files::read(vault, &entry.key, None, as_of, unfolded);
        if self
            .question
            .as_ref()
            .is_some_and(|question| question.about().key == entry.key)
        {
            let by_return = self.apart().is_none();
            detail::ask(&mut page, entry, whole, key.several_vaults, by_return);
        }
        let versions = self.versions.as_ref();
        if versions.is_some_and(|versions| versions.key == entry.key) {
            return self.versions_page(index, vault, entry, page, around);
        }
        if let Some(guess) = vault.guess(whole).filter(|_| !entry.in_trash) {
            page.facts.insert(0, detail::Fact::strength(guess));
        }
        Some(Page::Entry(Box::new(page)))
    }

    /// Whether the vault has this entry and it is not in the trash.
    pub fn is_live(&self, key: &EntryKey) -> bool {
        self.indexed(key).is_some_and(|entry| !entry.in_trash)
    }

    fn indexed(&self, key: &EntryKey) -> Option<&Indexed> {
        self.index.as_ref()?.get(key)
    }
}

/// The entry next to `gone` in the list it was in, among those the new list
/// still has: the one that moved up into its row, else the one above it.
fn neighbor(before: &ListVm, now: &ListVm, gone: &EntryKey) -> Option<EntryKey> {
    let rows: Vec<&EntryKey> = before.keys().collect();
    let at = rows.iter().position(|key| *key == gone)?;
    let listed: HashSet<&EntryKey> = now.keys().collect();
    rows[at + 1..]
        .iter()
        .chain(rows[..at].iter().rev())
        .copied()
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
            .field("sidebar", &self.sidebar())
            .field("list", &self.list())
            .field("page", &self.page())
            .field("reveal", &self.reveal)
            .field("undo", &self.undo)
            .field("naming", &self.naming)
            .field("asks", &self.asks())
            .field("care", &self.care)
            .field("builds", &self.builds)
            .finish()
    }
}
