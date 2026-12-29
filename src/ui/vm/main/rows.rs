//! The list in the middle: its head, the heads of its groups and its rows.
//!
//! A row is what the view draws of an entry, without the entry. It names the
//! folders from the customer down wherever nothing above it does: two
//! customers can both have an NHP 100, and a list that shows both has to tell
//! them apart, also when each has it in a folder "SAP".
//!
//! # Groups
//!
//! - A place with folders in it, "All entries" above all, has one group for
//!   each folder of the next level, in the order of the sidebar. Entries of
//!   the place itself come first, under its name. Entries that are in no
//!   folder at all come last.
//! - A place without folders in it has a group for each kind: the way into
//!   the network, each system line by its name, the systems without a line,
//!   websites, servers, passwords, notes and the rest. One kind alone needs
//!   no head.
//! - The folders in a folder called "Customers" are the customers, and each
//!   is a group of its own.
//! - A search, the recently used entries and the trash have no groups. Their
//!   order is their own: how well an entry matches, when it was used, and
//!   where it lay.
//! - Folders that were deleted are lines of the trash too, before the entries.
//!   Only then does it have two groups. What was in such a folder is among the
//!   entries, with the name of the folder: one of them can come back alone.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use chrono::{DateTime, Local, TimeZone};
use gpui::SharedString;

use super::differences::DifferenceRow;
use super::folders::FolderRow;
use super::index::{Index, Indexed, ListKind, Narrow};
use super::landscape::SystemRole;
use super::{EntryKey, Place, words};
use crate::app::OpenVaultId;
use crate::app::kinds::Sid;
use crate::app::read::OpenVault;
use crate::app::settings::ListDensity;
use crate::domain::{ByName, FaviconImage};
use crate::keepass::EntryTimes;
use crate::tr;
use crate::ui::ds::components::RowParts;
use crate::ui::ds::components::main_window::TileLetter;
use crate::ui::shown::MOST_ROWS;

/// How many days before its date an entry says that it expires. Two weeks
/// leave time to ask somebody for a new password.
pub const EXPIRES_SOON_DAYS: i64 = 14;

/// Where an entry stands with its date of expiry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    /// It expires in so many days, 0 being later today.
    In(usize),
    /// It expired so many days ago, 0 being earlier today.
    Since(usize),
}

/// How an entry stands with its date at `now`, counted in days of the
/// calendar `now` is in. `None` without a date and while it is further away
/// than [`EXPIRES_SOON_DAYS`].
pub fn expiry<Tz: TimeZone>(times: &EntryTimes, now: &DateTime<Tz>) -> Option<Expiry> {
    let at = times.expires_at?;
    let day = at.with_timezone(&now.timezone()).date_naive();
    let days = (day - now.date_naive()).num_days();
    let count = usize::try_from(days.unsigned_abs()).unwrap_or(usize::MAX);
    if at <= *now {
        Some(Expiry::Since(count))
    } else {
        (days <= EXPIRES_SOON_DAYS).then_some(Expiry::In(count))
    }
}

/// The one word on the state of an entry its row has room for.
///
/// "New" and "changed" belong here as well, once something says which
/// entries a sync brought: the app keeps their titles and no ids today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Expires,
    Expired,
}

/// One entry in the list.
#[derive(Clone, PartialEq)]
pub struct EntryRow {
    pub key: EntryKey,
    pub kind: ListKind,
    /// The whole title. The view cuts it to the width there is.
    pub title: SharedString,
    /// What stands under the title: the folders where nothing else says
    /// them, the line or the program, the client where the title does not say
    /// it, and the user. An entry with none of them says its address. `None`
    /// without one; the title stands alone then.
    pub second_line: Option<SharedString>,
    pub role: Option<SystemRole>,
    pub production: bool,
    pub state: Option<RowState>,
    /// The letters on the tile of an SAP system.
    pub sid: Option<Sid>,
    /// The picture on the tile of a web login, when the vault has one.
    pub icon: Option<FaviconImage>,
    /// What stands on that tile when it has none.
    pub letter: Option<TileLetter>,
    pub starred: bool,
    /// Only in the list of a page that is no place (`apart.rs`).
    pub apart: Option<ApartRow>,
    // For the name VoiceOver reads.
    pub(super) folder: Option<SharedString>,
    pub(super) client: Option<SharedString>,
    pub(super) user: Option<SharedString>,
}

/// What a row says in a list that goes through all open vaults.
#[derive(Clone, PartialEq, Eq)]
pub struct ApartRow {
    /// The vault the entry is in, which need not be the one that is shown.
    pub vault: SharedString,
    /// Others get to that vault as well.
    pub shared: bool,
    /// The row shows it. Most entries of the list are in another one.
    pub names_vault: bool,
    /// Why the entry is in the list, for VoiceOver.
    pub says: Option<SharedString>,
    /// What there was to do is done.
    pub done: bool,
}

impl EntryRow {
    /// The system's role as a word, for the first line of the right slot.
    pub fn role_word(&self) -> Option<SharedString> {
        self.role.map(words::role)
    }

    /// The state as a word, for the second line of the right slot.
    pub fn state_word(&self) -> Option<SharedString> {
        self.state.map(|state| match state {
            RowState::Expires => tr!("main.state.expires"),
            RowState::Expired => tr!("main.state.expired"),
        })
    }

    /// What VoiceOver reads: the kind, where it is known, and the title, then
    /// the role, the folders, the client, the user and the vault, each where
    /// there is one. Names the row cuts are read in full. Worked out when a
    /// row is drawn, which is for a few at a time.
    pub fn parts(&self, vault: &SharedString) -> RowParts {
        let kind = words::kind(self.kind).unwrap_or_default();
        let mut parts = RowParts::new(kind, self.title.clone());
        if let Some(role) = self.role {
            parts = parts.role_word(words::system(role));
        }
        if let Some(folder) = &self.folder {
            parts = parts.customer(folder.clone());
        }
        if let Some(client) = &self.client {
            parts = parts.client(client_words(client));
        }
        if let Some(user) = &self.user {
            parts = parts.user(user.clone());
        }
        parts.vault(match &self.apart {
            // The row draws it as a shared one, to the eye alone.
            Some(apart) if apart.names_vault && apart.shared => {
                tr!("main.place.in_shared_vault", vault = apart.vault)
            }
            Some(apart) => apart.vault.clone(),
            None => vault.clone(),
        })
    }

    /// What VoiceOver reads after the name: the state, or why the entry is in
    /// the list.
    pub fn says(&self) -> Option<SharedString> {
        match &self.apart {
            Some(apart) => apart.says.clone(),
            None => self.state_word(),
        }
    }

    /// The same as one sentence, with [`Self::says`] at its end.
    pub fn accessible_name(&self, vault: &SharedString) -> SharedString {
        let name = self.parts(vault).accessible_name();
        match self.says() {
            Some(state) => format!("{name}, {state}").into(),
            None => name,
        }
    }
}

/// A line of the list.
#[derive(Clone, PartialEq)]
pub enum ListItem {
    /// The head of a group. No key and no click selects it.
    Head(SharedString),
    Entry(Box<EntryRow>),
    /// A deleted folder, in the trash.
    Folder(Box<FolderRow>),
    /// What two copies of the vault do not agree about, on the page
    /// "Differences". It is no entry, also where it is about one.
    Difference(Box<DifferenceRow>),
    /// Stands behind the entries. No key selects it; it is a button.
    End(ListEnd),
}

/// A row that ends the list of a page that is no place.
#[derive(Clone, PartialEq, Eq)]
pub struct ListEnd {
    pub does: EndDoes,
    pub words: SharedString,
    /// What a press does, where the row does not lead to a page.
    pub verb: Option<SharedString>,
    /// A line sets it apart from the entries above.
    pub first: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndDoes {
    /// Puts the hidden notices into the list.
    ShowHidden,
    /// Leads to "When someone leaves" for this vault.
    SomeoneLeaves(OpenVaultId),
}

impl ListItem {
    /// The height of the line in points at text size 13, the gap under a row
    /// included. The view keeps the heights of a list for as long as the
    /// list is the same `Rc`.
    pub fn height(&self, density: ListDensity) -> f32 {
        match (self, density) {
            (Self::End(end), _) => 36. + if end.first { 17. } else { 0. },
            (Self::Head(_), ListDensity::TwoLines) => 34.,
            (Self::Entry(_) | Self::Folder(_) | Self::Difference(_), ListDensity::TwoLines) => 46.,
            (_, ListDensity::Compact) => 28.,
        }
    }

    pub fn entry(&self) -> Option<&EntryRow> {
        match self {
            Self::Entry(row) => Some(row),
            Self::Head(_) | Self::Folder(_) | Self::Difference(_) | Self::End(_) => None,
        }
    }

    /// What a click on the line selects. `None` for a head, and for a row
    /// behind the entries.
    pub fn key(&self) -> Option<&EntryKey> {
        match self {
            Self::Entry(row) => Some(&row.key),
            Self::Folder(row) => Some(&row.key),
            Self::Difference(row) => Some(&row.key),
            Self::Head(_) | Self::End(_) => None,
        }
    }
}

/// Something the list can be narrowed to, with how many entries it would
/// show. Only what occurs is among them.
#[derive(Clone, PartialEq, Eq)]
pub struct KindCount {
    /// `None` for everything.
    pub to: Option<Narrow>,
    pub word: SharedString,
    pub count: usize,
    pub chosen: bool,
}

/// What stands above the rows.
#[derive(Clone, PartialEq, Eq)]
pub struct ListHead {
    /// The place. A folder is named with the ones above it, as an entry in it
    /// is: every customer can have a folder "SAP". While a search is shown the
    /// kinds stand in its stead.
    pub name: SharedString,
    /// How many entries the list shows, in the trash with the folders.
    pub count: usize,
    /// The number beside the name. On "Security" it is how many need care,
    /// and there is none when none does.
    pub number: Option<usize>,
    pub searching: bool,
    /// Where a search went, for the line under the kinds. The vaults this
    /// window can search are one: the one it shows. On a page that is no
    /// place, what there is to say about its list.
    pub scope: Option<SharedString>,
    /// The kinds to choose from, all of them first. Empty outside a search
    /// when nothing tells the entries of the place apart.
    pub kinds: Vec<KindCount>,
    /// What else there is to choose: the entries with a one-time code, then
    /// the tags. Each only while some of the entries have it and others not,
    /// or while it is chosen.
    pub more: Vec<KindCount>,
    /// How many tags are not among them. None with those of a few people.
    pub more_left_out: usize,
}

impl ListHead {
    /// Whether the list leaves something out. One of the choices says what.
    pub fn is_narrowed(&self) -> bool {
        let mut choices = self.kinds.iter().chain(&self.more);
        choices.any(|choice| choice.chosen && choice.to.is_some())
    }
}

#[derive(Clone, PartialEq)]
pub struct ListVm {
    pub head: ListHead,
    pub items: Rc<[ListItem]>,
}

impl ListVm {
    /// Whether the first row stands under the head of its group.
    pub fn is_grouped(&self) -> bool {
        matches!(self.items.first(), Some(ListItem::Head(_)))
    }

    /// Whether a search found nothing at all.
    pub fn found_nothing(&self) -> bool {
        self.head.searching && self.head.count == 0
    }

    /// The entries in the order they are shown.
    pub fn rows(&self) -> impl DoubleEndedIterator<Item = &EntryRow> {
        self.items.iter().filter_map(ListItem::entry)
    }

    /// What can be selected, in the order it is shown.
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &EntryKey> {
        self.items.iter().filter_map(ListItem::key)
    }

    pub fn row(&self, key: &EntryKey) -> Option<&EntryRow> {
        self.rows().find(|row| row.key == *key)
    }

    /// The row of a thing two copies of the vault do not agree about.
    pub fn difference(&self, key: &EntryKey) -> Option<&DifferenceRow> {
        self.items.iter().find_map(|item| match item {
            ListItem::Difference(row) if row.key == *key => Some(&**row),
            _ => None,
        })
    }

    /// Where the row of `key` stands among all lines, to scroll to it.
    pub fn position(&self, key: &EntryKey) -> Option<usize> {
        self.items.iter().position(|item| item.key() == Some(key))
    }
}

/// What decides on the list besides the vault.
pub(super) struct Asked<'a> {
    pub place: &'a Place,
    /// The name of the vault, see `sidebar::named`.
    pub vault: &'a SharedString,
    pub query: &'a str,
    pub filter: Option<&'a Narrow>,
    pub now: DateTime<Local>,
}

pub(super) fn build(index: &Index, vault: &OpenVault<'_>, asked: &Asked<'_>) -> ListVm {
    let searching = !asked.query.trim().is_empty();
    let listed = listed(index, vault, asked, searching);
    // A search that goes on can leave the chosen kind behind. All kinds are
    // shown then: "nothing found" would be wrong. The choice is kept, for
    // when the kind is back.
    let filter = asked
        .filter
        .filter(|to| listed.iter().any(|entry| to.takes(entry)));

    let mut kinds: Vec<KindCount> = ListKind::ALL
        .into_iter()
        .map(|kind| KindCount {
            to: Some(Narrow::Kind(kind)),
            word: words::kind_choice(kind),
            count: listed.iter().filter(|entry| entry.kind == kind).count(),
            chosen: filter == Some(&Narrow::Kind(kind)),
        })
        .filter(|choice| choice.count > 0)
        .collect();
    // One that is chosen stays, or nobody could take it back.
    if kinds.len() == 1 && !searching && !kinds[0].chosen {
        kinds.clear();
    }
    let (more, more_left_out) = more_choices(&listed, filter);
    let deleted: &[_] = match asked.place {
        Place::Trash if !searching => &index.deleted,
        _ => &[],
    };
    if searching || !kinds.is_empty() || !more.is_empty() {
        kinds.insert(
            0,
            KindCount {
                to: None,
                // Where the entries are of one kind there is no other to
                // speak of.
                word: if searching || kinds.is_empty() {
                    tr!("main.kind.all")
                } else {
                    tr!("main.kind.any")
                },
                count: deleted.len() + listed.len(),
                chosen: filter.is_none(),
            },
        );
    }

    let shown: Vec<&Indexed> = listed
        .into_iter()
        .filter(|entry| filter.is_none_or(|to| to.takes(entry)))
        .collect();
    let folders = if filter.is_none() { deleted } else { &[] };
    let mut paths = Paths::of(index);
    let items = if searching || matches!(asked.place, Place::RecentlyUsed | Place::Trash) {
        let entries = shown
            .iter()
            .map(|entry| row(&mut paths, entry, Said::Nothing, &asked.now))
            .map(|row| ListItem::Entry(Box::new(row)));
        let rows = folders
            .iter()
            .map(|folder| ListItem::Folder(Box::new(FolderRow::of(folder))));
        if folders.is_empty() {
            entries.collect()
        } else if shown.is_empty() {
            rows.collect()
        } else {
            let head = |name| std::iter::once(ListItem::Head(name));
            head(tr!("main.place.folders"))
                .chain(rows)
                .chain(head(tr!("main.region.entries")))
                .chain(entries)
                .collect()
        }
    } else {
        grouped(&mut paths, &shown, asked)
    };
    ListVm {
        head: ListHead {
            name: place_name(index, asked.place, asked.vault),
            count: folders.len() + shown.len(),
            number: Some(folders.len() + shown.len()),
            searching,
            scope: searching.then(|| tr!("main.search.scope", vault = asked.vault)),
            kinds,
            more,
            more_left_out,
        },
        items,
    }
}

/// The choices beside the kinds. What all entries have, or none, would leave
/// the list as it is, so it is no choice, unless it was chosen before. Of more
/// than [`MOST_ROWS`] tags it is the first ones and how many are left: a
/// search finds the others.
fn more_choices(listed: &[&Indexed], filter: Option<&Narrow>) -> (Vec<KindCount>, usize) {
    let choice = |to: Narrow, word: SharedString, count: usize| KindCount {
        chosen: filter == Some(&to),
        to: Some(to),
        word,
        count,
    };
    let codes = listed.iter().filter(|entry| entry.has_code).count();
    let mut tags = BTreeMap::<&SharedString, usize>::new();
    for tag in listed.iter().flat_map(|entry| &entry.tags) {
        *tags.entry(tag).or_default() += 1;
    }
    let is_chosen = |tag| matches!(filter, Some(Narrow::Tag(chosen)) if chosen == tag);
    let mut tags: Vec<_> = tags
        .into_iter()
        .filter(|(tag, count)| *count < listed.len() || is_chosen(*tag))
        .collect();
    tags.sort_by_cached_key(|(tag, _)| ByName::of(tag));
    let count = tags.len();
    let first = tags.into_iter().enumerate();
    // The one that is chosen is there, or nobody could take it back.
    let tags: Vec<_> = first
        .filter(|(at, (tag, _))| *at < MOST_ROWS || is_chosen(tag))
        .map(|(_, (tag, count))| {
            let word = format!("#{tag}");
            choice(Narrow::Tag(tag.clone()), word.into(), count)
        })
        .collect();
    let left_out = count - tags.len();
    let code = choice(Narrow::WithCode, tr!("main.kind.code"), codes);
    let is_a_choice = code.chosen || (1..listed.len()).contains(&codes);
    let choices = is_a_choice.then_some(code).into_iter().chain(tags);
    (choices.collect(), left_out)
}

/// The entries of the place or of the search, in the order of the list. A
/// search keeps the order the ranking gives it.
fn listed<'i>(
    index: &'i Index,
    vault: &OpenVault<'_>,
    asked: &Asked<'_>,
    searching: bool,
) -> Vec<&'i Indexed> {
    let live = &index.entries[..index.live];
    match asked.place {
        _ if searching => {}
        Place::AllItems => return live.iter().collect(),
        Place::Group(id) => {
            return match index.folder(id) {
                Some(folder) => index.entries[folder.all.clone()].iter().collect(),
                None => Vec::new(),
            };
        }
        Place::Trash => return index.entries[index.live..].iter().collect(),
        Place::Favorites | Place::RecentlyUsed | Place::Tag(_) | Place::TotpEnabled => {}
    }
    let found = vault
        .entries_in(asked.place, asked.query)
        .into_iter()
        .map(|entry| index.key(&entry.id));
    if searching || matches!(asked.place, Place::RecentlyUsed) {
        return found.filter_map(|key| index.get(&key)).collect();
    }
    let found: std::collections::HashSet<EntryKey> = found.collect();
    live.iter()
        .filter(|entry| found.contains(&entry.key))
        .collect()
}

/// What the head above a row says already.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Said {
    Nothing,
    /// The folder at this depth and all above it.
    Folder(usize),
    /// The place says the folder, and the head the line or the kind.
    Line,
}

/// Where the entries of a list are. All rows of a folder share one text, which
/// is put together once: a list has thousands of rows in a few folders. They
/// are not kept for the next list, as they are in the language of the window.
struct Paths<'i> {
    index: &'i Index,
    /// By folder, below a depth.
    known: HashMap<(usize, usize), Option<SharedString>>,
}

impl<'i> Paths<'i> {
    fn of(index: &'i Index) -> Self {
        let known = HashMap::new();
        Self { index, known }
    }

    /// What [`Index::folder_below`] says.
    fn below(&mut self, entry: &Indexed, depth: usize) -> Option<SharedString> {
        let words = || self.index.folder_below(entry, depth);
        if entry.in_trash {
            return words();
        }
        let place = (entry.folder, depth);
        self.known.entry(place).or_insert_with(words).clone()
    }
}

/// The rows with the heads of their groups.
fn grouped(paths: &mut Paths<'_>, shown: &[&Indexed], asked: &Asked<'_>) -> Rc<[ListItem]> {
    let index = paths.index;
    let top = match asked.place {
        Place::Group(id) => index.place_of_folder(id),
        _ => None,
    }
    .unwrap_or(0);
    let has_folders = shown.iter().any(|entry| entry.folder != top);
    let mut items = Vec::with_capacity(shown.len() + 8);
    if has_folders {
        // The sidebar has no row for what is in no folder, so it follows.
        let (loose, in_folders): (Vec<&Indexed>, Vec<&Indexed>) =
            shown.iter().partition(|entry| entry.folder == 0);
        let mut last = None;
        for entry in in_folders.into_iter().chain(loose) {
            let group = group_of(index, top, entry.folder);
            if last != Some(group) {
                last = Some(group);
                items.push(ListItem::Head(if group == 0 {
                    tr!("main.group.loose")
                } else {
                    index.folders[group].name()
                }));
            }
            let said = Said::Folder(index.folders[group].depth);
            let row = row(paths, entry, said, &asked.now);
            items.push(ListItem::Entry(Box::new(row)));
        }
        return items.into();
    }
    let mut last = None;
    let mut heads = 0;
    for entry in shown {
        // Not by the words of the head: a line can be called like a kind.
        let group = (entry.kind, &entry.line);
        if last != Some(group) {
            items.push(ListItem::Head(kind_head(entry)));
            last = Some(group);
            heads += 1;
        }
        let row = row(paths, entry, Said::Line, &asked.now);
        items.push(ListItem::Entry(Box::new(row)));
    }
    // One kind alone, named by nothing but the kind, is what the place says.
    let named = shown.first().is_some_and(|entry| entry.line.is_some());
    if heads == 1 && !named {
        items.remove(0);
    }
    items.into()
}

/// The folder whose head an entry in `folder` stands under in the list of
/// `top`: the one directly below `top`, the customer when that one holds
/// customers, or `top` itself for its own entries.
fn group_of(index: &Index, top: usize, folder: usize) -> usize {
    let mut at = folder;
    let mut below = None;
    while at != top {
        match index.folders[at].parent {
            Some(parent) if parent != top => {
                below = Some(at);
                at = parent;
            }
            _ => break,
        }
    }
    below
        .filter(|_| at != top && index.folders[at].holds_customers)
        .unwrap_or(at)
}

fn kind_head(entry: &Indexed) -> SharedString {
    match entry.kind {
        ListKind::Remote => tr!("main.group.network"),
        ListKind::Sap => entry
            .line
            .clone()
            .unwrap_or_else(|| tr!("main.group.systems")),
        ListKind::Web => tr!("main.kind.web"),
        ListKind::Server => tr!("main.group.servers"),
        ListKind::Wifi => tr!("glossary.type.wifi"),
        ListKind::Card => tr!("main.group.cards"),
        ListKind::Password => tr!("main.group.passwords"),
        ListKind::Note => tr!("main.group.notes"),
        ListKind::Other => tr!("main.group.rest"),
    }
}

fn row(paths: &mut Paths<'_>, entry: &Indexed, said: Said, now: &DateTime<Local>) -> EntryRow {
    let folder = paths.below(entry, 0);
    let folder_unsaid = match said {
        Said::Nothing => folder.clone(),
        Said::Folder(depth) => paths.below(entry, depth),
        Said::Line => None,
    };
    let what = match entry.kind {
        ListKind::Sap if said == Said::Line => None,
        ListKind::Sap => entry.line.clone(),
        ListKind::Remote => entry.program.clone(),
        ListKind::Web
        | ListKind::Server
        | ListKind::Wifi
        | ListKind::Card
        | ListKind::Password
        | ListKind::Note
        | ListKind::Other => None,
    };
    // A search has room for the folder, the client and the user; what the
    // line is can be read in the entry.
    let what = what.filter(|_| said != Said::Nothing || folder.is_none());
    // A folder is often called what the systems in it are. The row has that
    // word already then, or the head above it. A client and a user are never
    // left out: without them the entry would look like one that has none.
    let what = what.filter(|what| !paths.index.is_in_a_folder_called(entry, what));
    let parts: Vec<SharedString> = [
        folder_unsaid,
        what,
        unsaid_client(entry),
        entry.user.clone(),
    ]
    .into_iter()
    .flatten()
    .collect();
    EntryRow {
        key: entry.key.clone(),
        kind: entry.kind,
        title: entry.title(),
        second_line: if parts.is_empty() {
            instead(entry)
        } else {
            Some(parts.join(" · ").into())
        },
        role: entry.role,
        production: entry.production,
        state: expiry(&entry.times, now).map(|expiry| match expiry {
            Expiry::In(_) => RowState::Expires,
            Expiry::Since(_) => RowState::Expired,
        }),
        sid: entry.sid.clone(),
        icon: entry.icon.clone(),
        letter: entry.letter(),
        starred: entry.starred,
        apart: None,
        folder,
        client: entry.client.clone(),
        user: entry.user.clone(),
    }
}

/// A row of a list that goes through all open vaults. What stands under the
/// title is why the entry is there, and the page beside it says the rest.
/// VoiceOver always hears the `folder`, as in every list.
pub(super) fn apart_row(
    entry: &Indexed,
    second_line: Option<SharedString>,
    folder: Option<SharedString>,
    apart: ApartRow,
) -> EntryRow {
    EntryRow {
        key: entry.key.clone(),
        kind: entry.kind,
        title: entry.title(),
        second_line,
        role: entry.role,
        production: entry.production,
        state: None,
        sid: entry.sid.clone(),
        icon: entry.icon.clone(),
        letter: entry.letter(),
        starred: entry.starred,
        apart: Some(apart),
        folder,
        client: entry.client.clone(),
        user: entry.user.clone(),
    }
}

/// A row outside the list, for the entries used last. Nothing above it says
/// where it is, as under a search.
pub(super) fn lone_row(index: &Index, entry: &Indexed, now: &DateTime<Local>) -> EntryRow {
    row(&mut Paths::of(index), entry, Said::Nothing, now)
}

/// The client of an SAP system in words, unless its title has the number.
fn unsaid_client(entry: &Indexed) -> Option<SharedString> {
    let client = entry.client.as_ref()?;
    let said = entry.own_title.as_ref().is_some_and(|title| {
        title
            .split(|sign: char| !sign.is_alphanumeric())
            .any(|word| word == &client[..])
    });
    (!said).then(|| client_words(client))
}

/// "Client 100".
fn client_words(client: &str) -> SharedString {
    format!("{} {client}", tr!("glossary.sap_client")).into()
}

/// What stands under a title when there is no folder and no user to name: the
/// address, or that it is a one-time code and nothing else. Never the kind,
/// which the head of the group or the tile says: "Password" under the name of
/// a Wi-Fi reads like a value.
fn instead(entry: &Indexed) -> Option<SharedString> {
    let only_a_code = entry.has_code && entry.kind == ListKind::Other;
    entry
        .address
        .clone()
        .or_else(|| only_a_code.then(|| tr!("glossary.one_time_code")))
}

fn place_name(index: &Index, place: &Place, vault: &SharedString) -> SharedString {
    match place {
        Place::AllItems => tr!("main.place.all"),
        Place::Favorites => tr!("main.place.favorites"),
        Place::RecentlyUsed => tr!("main.place.recent"),
        Place::Trash => tr!("glossary.trash"),
        Place::TotpEnabled => tr!("main.place.codes"),
        Place::Tag(tag) => super::names::name(tag),
        Place::Group(id) => index
            .folder(id)
            .and_then(|folder| index.path_below(folder, 0))
            .unwrap_or_else(|| vault.clone()),
    }
}

impl std::fmt::Debug for EntryRow {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EntryRow")
            .field("key", &self.key)
            .field("kind", &self.kind)
            .field("role", &self.role)
            .field("production", &self.production)
            .field("state", &self.state)
            .field("has_icon", &self.icon.is_some())
            .field("has_user", &self.user.is_some())
            .finish()
    }
}

impl std::fmt::Debug for ListItem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Head(_) => formatter.write_str("Head"),
            Self::Entry(row) => row.fmt(formatter),
            Self::Folder(row) => row.fmt(formatter),
            Self::Difference(row) => write!(formatter, "Difference({:?})", row.key),
            Self::End(end) => write!(formatter, "End({:?})", end.does),
        }
    }
}

/// The word of a tag is one somebody wrote, so it is not printed.
impl std::fmt::Debug for KindCount {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("KindCount")
            .field("to", &self.to)
            .field("count", &self.count)
            .field("chosen", &self.chosen)
            .finish()
    }
}

impl std::fmt::Debug for ListVm {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ListVm")
            .field("count", &self.head.count)
            .field("searching", &self.head.searching)
            .field("kinds", &self.head.kinds)
            .field("more", &self.head.more)
            .field("items", &self.items)
            .finish()
    }
}
