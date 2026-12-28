//! The pages of the window that are no place of the vault: "Security", "When
//! someone leaves" and "Differences".
//!
//! What stands in their list comes from `ui::vm::security`,
//! `ui::vm::after_leave` and `differences`. Here it becomes a list like any
//! other, so that the arrow keys, the scrolling and the selection of the window
//! work in it, and an entry of it has the page every entry has. A search leaves
//! the page where it is: it goes through the vault, and clearing it comes back.
//!
//! "Back" shows what was there before as it was: the place or the other page,
//! the search in it and the entry ([`Before`]).
//!
//! "Differences" is about the vault that is shown. Its rows are no entries, and
//! one of them is always selected: there is nothing to say without one.
//!
//! The other two go through all open vaults, while the window shows the entries of
//! one. An entry of another vault cannot be selected before that vault is
//! shown, so [`MainWindowVm::pick`] only notes it: the view opens the vault
//! ([`MainWindowVm::wants_vault`]), and the page is there again with the
//! entry selected. Unlocking a vault from the page comes back to it as well.
//! Whoever switches the vault for another reason has left the page.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::rc::Rc;

use chrono::{DateTime, FixedOffset, Local, NaiveDate, Offset as _, Utc};
use gpui::SharedString;

use super::differences::{AskedAtOnce, Decided, DifferencesVm, Mark, OnThePage, asked_in};
use super::index::{Index, Indexed};
use super::rows::{self, ApartRow, EndDoes, EntryRow, ListEnd, ListHead, ListItem, ListVm};
use super::{Choice, EntryKey, Follow, How, ListKey, MainWindowVm, Narrow, SapGui, Surroundings};
use crate::app::read::{SnapshotId, VaultSession};
use crate::app::{
    AppState, EntryInVault, FileState, HealthStamp, OpenVaultId, VaultHealth, VaultPasswords,
};
use crate::domain::VaultEntry;
use crate::i18n::{Language, current_language};
use crate::keepass::merge::question::Thing;
use crate::tr;
use crate::ui::vm::after_leave::{self, Abilities, AfterLeaveVm};
use crate::ui::vm::security::names::VaultNames;
use crate::ui::vm::security::{
    Around, Beside, EndRow, Item, Notice, RowState, SecurityPage, SecurityVm,
};

/// What the window can do about the steps when somebody leaves. It does not
/// know where the file is in the browser. A new password for the vault is on
/// its page in the settings.
const ABILITIES: Abilities = Abilities {
    open_in_browser: false,
    change_team_password: true,
};

/// Which of these pages is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apart {
    Security,
    /// "When someone leaves", for this vault.
    Leaving(OpenVaultId),
    /// What two copies of this vault do not agree about.
    Differences(OpenVaultId),
}

impl Apart {
    /// Whether it is about entries that need care: "Security" and what is
    /// behind it.
    pub(super) fn is_care(self) -> bool {
        matches!(self, Self::Security | Self::Leaving(_))
    }
}

/// What a page that is no place took the place of.
#[derive(Default)]
pub(super) struct Before {
    /// Another one of these pages.
    pub(super) shown: Option<Apart>,
    pub(super) query: String,
    pub(super) filter: Option<Narrow>,
    pub(super) before_search: Option<Choice>,
    pub(super) choice: Option<Choice>,
    /// The entry can be gone when somebody comes back, and the one next to it
    /// in this list is selected then.
    pub(super) list: Option<(ListKey, ListVm)>,
}

impl From<EntryInVault> for EntryKey {
    fn from(key: EntryInVault) -> Self {
        Self {
            vault: key.vault.session(),
            id: key.id,
        }
    }
}

impl EntryKey {
    /// The same entry, as the pages that go through all open vaults name it.
    pub fn in_vault(&self) -> Option<EntryInVault> {
        Some(EntryInVault {
            vault: OpenVaultId::of(self.vault)?,
            id: self.id.clone(),
        })
    }
}

/// What the window keeps of these pages. Nothing of it stays once no vault
/// is open.
#[derive(Default)]
pub(super) struct Care {
    pub(super) shown: Option<Apart>,
    pub(super) security: SecurityPage,
    pub(super) leaving: Option<Leaving>,
    pub(super) advised: Advised,
    pub(super) differences: Option<Differing>,
    /// The question on the page.
    pub(super) asked: Option<OnThePage>,
    /// Somebody is asked about all entries at once, in the place of one.
    pub(super) at_once: Option<AskedAtOnce>,
    /// All of it is decided and saved, and nobody has gone on yet.
    pub(super) decided: Option<Decided>,
    /// The way back, from the place on. It is as long as there are pages at
    /// most: one that is on it already is where it goes back to.
    pub(super) before: Vec<Before>,
    /// The window has gone back to this step of it since the last refresh.
    pub(super) came_back: Option<usize>,
    /// Where to come back to once another vault is shown.
    pub(super) back_to: Option<(Apart, Option<EntryInVault>)>,
}

/// The page "Differences", and what it was built from.
pub(super) struct Differing {
    pub(super) vault: OpenVaultId,
    pub(super) language: Language,
    pub(super) mark: Mark,
    pub(super) page: Rc<DifferencesVm>,
}

/// The page "When someone leaves", and what it was built from.
pub(super) struct Leaving {
    pub(super) key: LeavingKey,
    /// Not a part of `key`: most of what changes it does not change the page.
    pub(super) stamp: HealthStamp,
    pub(super) seen: Option<Seen>,
    pub(super) page: Rc<AfterLeaveVm>,
}

#[derive(PartialEq)]
pub(super) struct LeavingKey {
    vault: OpenVaultId,
    language: Language,
    /// A date has its year only when that is another one, and the zone says
    /// on which day a password was changed.
    today: NaiveDate,
    zone: FixedOffset,
}

/// What the page reads of its vault, as long as that is the one on screen: of
/// the others nobody can say here whether their entries have changed.
#[derive(PartialEq)]
pub(super) struct Seen {
    pub(super) entries: SnapshotId,
    pub(super) file: Option<FileState>,
    pub(super) shared: bool,
    pub(super) last_day: Option<NaiveDate>,
    pub(super) master_key_changed_at: Option<DateTime<Utc>>,
    /// Another vault of its name gives it a longer one.
    pub(super) name: SharedString,
}

impl Seen {
    fn of(state: &AppState, vault: OpenVaultId) -> Option<Self> {
        let shown = state.open_vault()?.id();
        if OpenVaultId::of(shown.session()) != Some(vault) {
            return None;
        }
        let passwords = state.vault_passwords(vault)?;
        Some(Self {
            entries: shown,
            file: state.file_state(vault),
            shared: state.others_get_to_it(passwords.path),
            last_day: passwords.last_day,
            master_key_changed_at: passwords.master_key_changed_at,
            name: VaultNames::of(state).name(passwords.path),
        })
    }
}

/// What to do about the selected entry of the page "When someone leaves". An
/// entry with a new password has nothing, and that is kept as well: nobody
/// has to look again before something changes.
#[derive(Default)]
pub(super) struct Advised {
    pub(super) about: Option<(EntryKey, SapGui, bool)>,
    pub(super) notice: Option<Notice>,
    /// The page was built again since.
    pub(super) stale: bool,
}

/// A list of one of the pages, as it was built.
#[derive(Clone)]
pub(super) struct Listed {
    /// The rows show icons and names of entries, which the page has not. Those
    /// of the vault on screen are in its index, and with another index the
    /// window builds the list again by itself. This is there while the list
    /// has rows of other vaults.
    others: Option<HealthStamp>,
    from: Source,
}

#[derive(Clone)]
enum Source {
    Security(Rc<SecurityVm>),
    Leaving(Rc<AfterLeaveVm>),
    Differences(Rc<DifferencesVm>),
}

impl PartialEq for Listed {
    fn eq(&self, other: &Self) -> bool {
        self.others == other.others
            && match (&self.from, &other.from) {
                // What stands beside the list changes with every selection.
                (Source::Security(one), Source::Security(other)) => {
                    Rc::ptr_eq(&one.items, &other.items)
                        && one.ends == other.ends
                        && one.count == other.count
                        && one.line == other.line
                }
                (Source::Leaving(one), Source::Leaving(other)) => Rc::ptr_eq(one, other),
                (Source::Differences(one), Source::Differences(other)) => Rc::ptr_eq(one, other),
                _ => false,
            }
    }
}

impl Eq for Listed {}

impl Care {
    /// Whether somebody is at "Security", also behind it or on a page that
    /// leads back there.
    fn is_a_visit(&self) -> bool {
        let on_the_way = self.before.iter().map(|before| before.shown);
        let mut all = on_the_way.chain([self.shown]).flatten();
        all.any(Apart::is_care)
    }

    /// How many entries need care, in all open vaults.
    pub fn count(&self) -> Option<usize> {
        self.security.vm()?.count
    }

    /// Brings the pages up to date. Returns whether one of them changed.
    pub fn refresh(&mut self, state: &AppState, around: &Surroundings) -> bool {
        let mut changed = self.security.refresh(state, &what_is_around(around));
        changed |= self.refresh_leaving(state, around);
        changed | self.refresh_differences(state)
    }

    /// There is nothing to say on the page any more. Call it after a refresh.
    pub(super) fn is_over(&self) -> bool {
        match self.shown {
            Some(Apart::Leaving(_)) => self.leaving.is_none(),
            Some(Apart::Differences(_)) => self.differences.is_none(),
            Some(Apart::Security) | None => false,
        }
    }

    /// The vault somebody is asked about, also while a search is over the page.
    pub(super) fn vault_in_question(&self) -> Option<OpenVaultId> {
        match self.shown {
            Some(Apart::Differences(vault)) => Some(vault),
            _ => None,
        }
    }

    /// Whether "Differences" has a page before its first question.
    pub(super) fn has_an_overview(&self) -> bool {
        let built = self.differences.as_ref();
        built.is_some_and(|built| built.page.overview.is_some())
    }

    fn refresh_differences(&mut self, state: &AppState) -> bool {
        let Some(vault) = self.vault_in_question() else {
            self.at_once = None;
            self.decided = None;
            return self.differences.take().is_some();
        };
        let language = current_language();
        let Some(all) = asked_in(state, vault) else {
            // All of it is decided, here or by what came from the other side.
            let says_so = |built: &Differing| {
                self.decided.is_some() && (built.vault, built.language) == (vault, language)
            };
            if self.differences.as_ref().is_some_and(says_so) {
                return false;
            }
            self.decided = None;
            self.differences = None;
            return true;
        };
        self.decided = None;
        let mark = Mark::of(state, all);
        let same = |built: &Differing| {
            (built.vault, built.language, built.mark) == (vault, language, mark)
        };
        if self.differences.as_ref().is_some_and(same) {
            return false;
        }
        let page = DifferencesVm::of(all);
        if !page.offers_all_at_once() {
            self.at_once = None;
        }
        self.differences = Some(Differing {
            vault,
            language,
            mark,
            page: Rc::new(page),
        });
        true
    }

    fn refresh_leaving(&mut self, state: &AppState, around: &Surroundings) -> bool {
        let Some(Apart::Leaving(vault)) = self.shown else {
            self.advised = Advised::default();
            return self.leaving.take().is_some();
        };
        let key = LeavingKey {
            vault,
            language: current_language(),
            today: around.now.date_naive(),
            zone: around.now.offset().fix(),
        };
        let stamp = state.health_stamp();
        let before = self.leaving.take().filter(|built| built.key == key);
        if before.as_ref().is_some_and(|built| built.stamp == stamp) {
            self.leaving = before;
            return false;
        }
        // The stamp is for both pages. It is another one after every check of
        // the passwords, and this page says nothing about those.
        let seen = Seen::of(state, vault);
        let same = |built: &Leaving| seen.is_some() && built.seen == seen;
        if before.as_ref().is_some_and(same) {
            self.leaving = before.map(|built| Leaving { stamp, ..built });
            return false;
        }
        self.advised.stale = true;
        let page = after_leave::after_leave(state, vault, ABILITIES, around.now);
        let Some(page) = page else {
            // It was locked, or nobody else reads it any more.
            self.advised = Advised::default();
            return true;
        };
        // The same page stays the same, so that its list does too.
        let same = before.map(|built| built.page);
        let same = same.filter(|before| **before == page);
        let changed = same.is_none();
        self.leaving = Some(Leaving {
            key,
            stamp,
            seen,
            page: same.unwrap_or_else(|| Rc::new(page)),
        });
        changed
    }

    /// Shows what there is to do about the selected entry, or the overview.
    /// Returns whether that is something else than before.
    fn choose(
        &mut self,
        state: &AppState,
        around: &Surroundings,
        shown: Option<Apart>,
        chosen: Option<&EntryKey>,
    ) -> bool {
        let in_security = chosen.filter(|_| shown == Some(Apart::Security));
        self.security
            .select(in_security.and_then(EntryKey::in_vault));
        let what = what_is_around(around);
        let changed = self.security.refresh(state, &what);
        let chosen = chosen.filter(|_| matches!(shown, Some(Apart::Leaving(_))));
        let about = chosen.map(|key| (key.clone(), around.sap_gui, around.typing));
        if !self.advised.stale && self.advised.about == about {
            return changed;
        }
        let page = self.leaving.as_ref().map(|leaving| &leaving.page);
        let notice = chosen
            .zip(page)
            .and_then(|(key, page)| page.notice(state, &key.in_vault()?, &what));
        let same = self.advised.notice == notice;
        self.advised = Advised {
            about,
            notice,
            stale: false,
        };
        changed || !same
    }

    /// The window shows no vault, or another one. Without one that is open
    /// nothing is left of the pages.
    pub fn put_away(&mut self) {
        self.shown = None;
        self.leaving = None;
        self.differences = None;
        self.asked = None;
        self.at_once = None;
        self.decided = None;
        self.advised = Advised::default();
        self.before.clear();
        self.came_back = None;
        if self.back_to.is_none() {
            self.security.leave();
        }
    }

    /// While the window shows no vault. Others can be open behind the screen
    /// that asks for a password.
    pub fn without_a_vault(&mut self, state: &AppState, around: &Surroundings) {
        self.security.refresh(state, &what_is_around(around));
        if self.security.vm().is_none() {
            *self = Self::default();
        }
    }

    pub fn listed(&self, state: &AppState, apart: Apart) -> Option<Listed> {
        let on_screen = state.open_vault().map(|vault| vault.id().session());
        let on_screen = on_screen.and_then(OpenVaultId::of);
        let is_elsewhere = |vault: &OpenVaultId| Some(*vault) != on_screen;
        let (from, others) = match apart {
            Apart::Security => {
                let page = self.security.vm()?;
                let others = page.vaults.iter().any(is_elsewhere);
                (Source::Security(Rc::clone(page)), others)
            }
            Apart::Leaving(vault) => {
                let page = &self.leaving.as_ref()?.page;
                (Source::Leaving(Rc::clone(page)), is_elsewhere(&vault))
            }
            Apart::Differences(_) => {
                let page = &self.differences.as_ref()?.page;
                (Source::Differences(Rc::clone(page)), false)
            }
        };
        Some(Listed {
            others: others.then(|| state.health_stamp()),
            from,
        })
    }
}

fn what_is_around(around: &Surroundings) -> Around {
    Around {
        now: around.now,
        sap_gui: around.sap_gui != SapGui::Missing,
        typing: around.typing,
    }
}

impl Listed {
    /// `index` is the one of the vault on screen.
    pub fn list(&self, state: &AppState, index: &Index) -> ListVm {
        match &self.from {
            Source::Security(page) => of_security(state, index, page),
            Source::Leaving(page) => of_leaving(state, index, page),
            Source::Differences(page) => list(
                tr!("differences.name"),
                page.number(),
                page.line.clone(),
                page.items(index),
            ),
        }
    }
}

fn of_security(state: &AppState, index: &Index, page: &SecurityVm) -> ListVm {
    // Looked at once for the whole list, and only when a row needs it.
    let health: OnceCell<Option<VaultHealth<'_>>> = OnceCell::new();
    let mut items = Vec::with_capacity(page.items.len() + page.ends.len());
    for item in page.items.iter() {
        match item {
            Item::Group(name) => items.push(ListItem::Head(name.clone())),
            Item::Entry(row) => {
                let apart = ApartRow {
                    vault: row.vault.clone(),
                    shared: row.shared,
                    names_vault: row.names_vault,
                    says: Some(row.says.clone()),
                    done: row.state == RowState::Saved,
                };
                let health = || health.get_or_init(|| state.vault_health()).as_ref();
                let whole = || health().map(|health| health.entry(row.at));
                let (line, folder) = (row.under_the_title(), row.folder.clone());
                items.extend(entry(index, &row.key, whole, |entry| {
                    rows::apart_row(entry, line, folder, apart)
                }));
            }
        }
    }
    for (at, end) in page.ends.iter().enumerate() {
        let (does, words, verb) = match end {
            EndRow::Hidden { text, verb } => (EndDoes::ShowHidden, text, Some(verb.clone())),
            EndRow::SomeoneLeaves { vault, text } => (EndDoes::SomeoneLeaves(*vault), text, None),
        };
        items.push(ListItem::End(ListEnd {
            does,
            words: words.clone(),
            verb,
            first: at == 0 && !page.items.is_empty(),
        }));
    }
    list(page.title.clone(), page.count, page.line.clone(), items)
}

fn of_leaving(state: &AppState, index: &Index, page: &AfterLeaveVm) -> ListVm {
    let passwords: OnceCell<Option<VaultPasswords<'_>>> = OnceCell::new();
    let entries: OnceCell<HashMap<&str, &VaultEntry>> = OnceCell::new();
    let mut items = Vec::new();
    for group in &page.groups {
        items.push(ListItem::Head(group.title.clone()));
        for row in &group.rows {
            let apart = ApartRow {
                vault: page.name.clone(),
                // This page is about one vault, and its rows name none.
                shared: false,
                names_vault: false,
                says: group.says(row),
                done: false,
            };
            let entries = || {
                entries.get_or_init(|| {
                    let passwords = passwords.get_or_init(|| state.vault_passwords(page.vault));
                    let all = passwords.iter().flat_map(|all| all.standings(None, &Utc));
                    all.map(|(entry, _)| (&*entry.id, entry)).collect()
                })
            };
            let whole = || entries().get(&*row.key.id).copied();
            let (line, folder) = (row.under_the_title(), row.folder.clone());
            items.extend(entry(index, &row.key, whole, |entry| {
                rows::apart_row(entry, line, folder, apart)
            }));
        }
    }
    let number = Some(page.entries).filter(|entries| *entries > 0);
    list(page.name.clone(), number, page.line.clone(), items)
}

fn list(
    name: SharedString,
    number: Option<usize>,
    line: SharedString,
    items: Vec<ListItem>,
) -> ListVm {
    ListVm {
        head: ListHead {
            name,
            count: items.iter().filter_map(ListItem::key).count(),
            number,
            searching: false,
            scope: Some(line),
            kinds: Vec::new(),
            more: Vec::new(),
            more_left_out: 0,
        },
        items: items.into(),
    }
}

/// The entries of the vault on screen are read already. `whole` lends one of
/// another vault. To look for each of them in its vault would take as many
/// steps as there are rows times entries.
fn entry<'a>(
    index: &Index,
    key: &EntryInVault,
    whole: impl FnOnce() -> Option<&'a VaultEntry>,
    row: impl FnOnce(&Indexed) -> EntryRow,
) -> Option<ListItem> {
    let key = EntryKey::from(key.clone());
    let row = match index.get(&key) {
        Some(entry) => row(entry),
        None => {
            let whole = whole()?;
            debug_assert_eq!(whole.id, *key.id, "a row of another entry");
            row(&Indexed::read(key, whole, 0, &HashMap::new()))
        }
    };
    Some(ListItem::Entry(Box::new(row)))
}

impl MainWindowVm {
    /// The page that is shown in the place of a place. `None` while a search
    /// is on, also one that began there.
    pub fn apart(&self) -> Option<Apart> {
        self.care.shown.filter(|_| !self.is_searching())
    }

    /// Shows "Security" with its overview, also when an entry of it is
    /// selected. From another place a visit begins: what was done to a
    /// password before belongs to none. The way back from "When someone
    /// leaves" stays in the same one.
    pub fn go_to_security(&mut self) {
        if !self.care.is_a_visit() {
            self.care.security.leave();
        }
        self.go_apart(Apart::Security);
    }

    /// Shows "When someone leaves" for an open vault other people read.
    pub fn go_to_leaving(&mut self, vault: OpenVaultId) {
        self.go_apart(Apart::Leaving(vault));
    }

    /// Shows "Differences" of the vault that is shown, with the row of `at`, or
    /// else the first one nobody has answered. With many of them a page about
    /// all comes before that.
    pub fn go_to_differences(&mut self, vault: OpenVaultId, at: Option<&Thing>) {
        self.go_apart(Apart::Differences(vault));
        self.choice = at.map(|thing| Choice {
            key: EntryKey::of_a_thing(vault.session(), thing),
            how: How::Picked,
            in_trash: false,
        });
    }

    fn go_apart(&mut self, apart: Apart) {
        self.keep_the_way(apart);
        self.query.clear();
        self.filter = None;
        self.before_search = None;
        self.follow = Follow::default();
        self.care.shown = Some(apart);
        self.care.back_to = None;
        self.care.at_once = None;
        self.care.decided = None;
        self.select(None);
    }

    /// Keeps what `apart` takes the place of.
    fn keep_the_way(&mut self, apart: Apart) {
        let way = &mut self.care.before;
        if let Some(at) = way.iter().position(|before| before.shown == Some(apart)) {
            way.truncate(at);
        } else if self.care.shown != Some(apart) {
            way.push(Before {
                shown: self.care.shown,
                query: std::mem::take(&mut self.query),
                filter: self.filter.take(),
                before_search: self.before_search.take(),
                choice: self.choice.clone(),
                list: self.list.take(),
            });
        }
    }

    /// How many steps the way back has.
    pub fn steps_back(&self) -> usize {
        self.care.before.len()
    }

    /// Shows what was there before this page, as it was. The next refresh finds
    /// the neighbor of an entry that is gone by now.
    pub(super) fn step_back(&mut self) {
        let before = self.care.before.pop().unwrap_or_else(|| Before {
            // The window shows another vault than at the first step.
            shown: match self.care.shown {
                Some(Apart::Leaving(_)) => Some(Apart::Security),
                _ => None,
            },
            ..Before::default()
        });
        if before.shown.is_some() {
            self.care.shown = before.shown;
            self.care.back_to = None;
        } else {
            self.leave_apart();
        }
        if self.is_searching() {
            // The page has ended by itself behind the search, which stays. The
            // rest is there when that is over. There is one search, and the
            // newer one counts: that of the place before goes with the page.
            self.before_search = before.before_search.or(before.choice);
            return;
        }
        self.query = before.query;
        self.filter = before.filter;
        self.before_search = before.before_search;
        self.follow = Follow::default();
        self.select(before.choice);
        self.list = before.list;
        self.care.came_back = Some(self.care.before.len());
    }

    /// Escape: from an entry of "Security" or "When someone leaves" to the
    /// overview, from one answer for all differences to one of them, and from a
    /// page to what was there before it. Returns whether there was a way back.
    pub fn go_back(&mut self) -> bool {
        match self.apart() {
            Some(Apart::Differences(_)) if self.leave_all_at_once() => {}
            Some(apart) if apart.is_care() && self.choice.is_some() => self.go_apart(apart),
            Some(_) => self.step_back(),
            None => return false,
        }
        true
    }

    /// Another place is shown, and with it the visit is over.
    pub(super) fn leave_apart(&mut self) {
        self.care.back_to = None;
        self.care.put_away();
    }

    pub fn security(&self) -> Option<&Rc<SecurityVm>> {
        self.care.security.vm()
    }

    /// Whether the overview is there with a row about the vault that is shown.
    pub(super) fn overview_says_unsaved(&self) -> bool {
        self.apart() == Some(Apart::Security)
            && self.security().is_some_and(|page| match &page.beside {
                Beside::Overview(overview) => overview.unsaved.iter().any(|it| it.verb.is_some()),
                Beside::Entry { .. } => false,
            })
    }

    /// "Differences" as a list, while the window shows it.
    pub fn differences(&self) -> Option<&Rc<DifferencesVm>> {
        let built = self.care.differences.as_ref()?;
        matches!(self.apart(), Some(Apart::Differences(_))).then_some(&built.page)
    }

    pub fn leaving(&self) -> Option<&Rc<AfterLeaveVm>> {
        self.care.leaving.as_ref().map(|leaving| &leaving.page)
    }

    /// What stands above the fields of the entry on the page.
    pub fn advice(&self) -> Option<&Notice> {
        let shown = &self.page()?.entry()?.key;
        match self.apart()? {
            Apart::Security => match &self.security()?.beside {
                Beside::Entry { key, notice, .. } if EntryKey::from(key.clone()) == *shown => {
                    Some(notice)
                }
                _ => None,
            },
            Apart::Leaving(_) => {
                let (key, ..) = self.care.advised.about.as_ref()?;
                self.care.advised.notice.as_ref().filter(|_| key == shown)
            }
            Apart::Differences(_) => None,
        }
    }

    /// Whether the notice of the entry on the page is hidden. `None` without
    /// one that can be.
    pub fn notice_is_hidden(&self) -> Option<bool> {
        self.advice()?;
        match &self.security()?.beside {
            Beside::Entry { hidden, .. } if self.apart() == Some(Apart::Security) => *hidden,
            _ => None,
        }
    }

    /// Puts the hidden notices at the end of the list.
    pub fn show_hidden(&mut self) {
        self.care.security.show_hidden();
    }

    /// The entry got a new password and the vault took it. To be called before
    /// the next refresh, whatever is shown.
    pub fn password_saved(&mut self, key: &EntryKey, at: DateTime<Local>) {
        if let Some(key) = key.in_vault() {
            self.care.security.password_saved(&key, at);
        }
    }

    /// When a page or the number in the sidebar has to be worked out again
    /// although nothing changes.
    pub fn good_until(&self) -> Option<DateTime<Utc>> {
        self.care.security.good_until()
    }

    /// The vault of the entry somebody picked in the list, while the window
    /// shows another one.
    pub fn wants_vault(&self) -> Option<OpenVaultId> {
        let (_, entry) = self.care.back_to.as_ref()?;
        entry.as_ref().map(|entry| entry.vault)
    }

    /// A vault is about to be unlocked from the page that is shown.
    pub fn unlocks_a_vault(&mut self) {
        self.care.back_to = self.apart().map(|apart| (apart, None));
    }

    /// The first row of "Differences" that has no answer.
    pub(super) fn first_to_decide(&self) -> Option<EntryKey> {
        let built = self.care.differences.as_ref()?;
        built.page.first(built.vault.session())
    }

    /// The vault whose differences somebody is deciding, also while a search is
    /// over the page.
    pub fn decides_on(&self) -> Option<OpenVaultId> {
        self.care.vault_in_question()
    }

    /// Another vault is about to be shown for its own sake.
    pub fn switches_the_vault(&mut self) {
        self.care.back_to = None;
    }

    /// Notes an entry of the list that is in another vault. Returns whether it
    /// is one.
    pub(super) fn pick_elsewhere(&mut self, key: &EntryKey) -> bool {
        let Some(apart) = self.apart() else {
            return false;
        };
        let listed = self.list().is_some_and(|list| list.row(key).is_some());
        let Some(key) = key.in_vault().filter(|_| listed) else {
            return false;
        };
        self.care.back_to = Some((apart, Some(key)));
        true
    }

    /// A vault is shown that was not: the page it was opened from is there
    /// again.
    pub(super) fn come_back(&mut self, vault: VaultSession) {
        let Some((apart, entry)) = self.care.back_to.take() else {
            return;
        };
        self.care.shown = Some(apart);
        let key = entry.map(EntryKey::from).filter(|key| key.vault == vault);
        self.choice = key.map(|key| Choice {
            key,
            how: How::Picked,
            in_trash: false,
        });
    }

    /// Brings what stands beside the list up to the selection.
    pub(super) fn choose_apart(
        &mut self,
        state: &AppState,
        index: &Index,
        around: &Surroundings,
    ) -> bool {
        let shown = self.apart();
        let chosen = self.choice.as_ref().map(|choice| &choice.key);
        let changed = self
            .care
            .choose(state, around, shown, chosen.filter(|_| shown.is_some()));
        let asks = self.choose_question(state, around);
        let about_all = self.build_all_at_once(state) || self.refresh_decided(index);
        about_all || asks || changed
    }
}

impl std::fmt::Debug for Care {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Care")
            .field("shown", &self.shown)
            .field("count", &self.count())
            .field("back_to", &self.back_to.is_some())
            .finish()
    }
}
