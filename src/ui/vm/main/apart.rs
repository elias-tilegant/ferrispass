//! The two pages of the window that are no place of the vault: "Security" and
//! "When someone leaves".
//!
//! What stands in their list comes from `ui::vm::security` and
//! `ui::vm::after_leave`. Here it becomes a list like any other, so that the
//! arrow keys, the scrolling and the selection of the window work in it, and
//! an entry of it has the page every entry has. A search leaves the page
//! where it is: it goes through the vault, and clearing it comes back.
//!
//! Both go through all open vaults, while the window shows the entries of
//! one. An entry of another vault cannot be selected before that vault is
//! shown, so [`MainWindowVm::pick`] only notes it: the view opens the vault
//! ([`MainWindowVm::wants_vault`]), and the page is there again with the
//! entry selected. Unlocking a vault from the page comes back to it as well.
//! Whoever switches the vault for another reason has left the page.

use std::collections::HashMap;
use std::rc::Rc;

use chrono::{DateTime, FixedOffset, Local, NaiveDate, Offset as _, Utc};
use gpui::SharedString;

use super::index::Indexed;
use super::rows::{self, ApartRow, EndDoes, ListEnd, ListHead, ListItem, ListVm};
use super::{Choice, EntryKey, Follow, How, MainWindowVm, SapGui, Surroundings};
use crate::app::read::VaultSession;
use crate::app::{AppState, EntryInVault, HealthStamp, OpenVaultId};
use crate::i18n::{Language, current_language};
use crate::ui::vm::after_leave::{self, Abilities, AfterLeaveVm};
use crate::ui::vm::security::{
    Around, Beside, EndRow, Item, Notice, RowState, SecurityPage, SecurityVm,
};

/// Which of the two pages is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Apart {
    Security,
    /// "When someone leaves", for this vault.
    Leaving(OpenVaultId),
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

/// What the window keeps of the two pages. Nothing of it stays once no vault
/// is open.
#[derive(Default)]
pub(super) struct Care {
    pub(super) shown: Option<Apart>,
    pub(super) security: SecurityPage,
    pub(super) leaving: Option<(LeavingKey, Rc<AfterLeaveVm>)>,
    /// What to do about the selected entry of the page "When someone leaves".
    pub(super) advice: Option<(EntryKey, Notice)>,
    /// Where to come back to once another vault is shown.
    pub(super) back_to: Option<(Apart, Option<EntryInVault>)>,
}

/// What the page "When someone leaves" was built from.
#[derive(Clone, PartialEq)]
pub(super) struct LeavingKey {
    vault: OpenVaultId,
    stamp: HealthStamp,
    language: Language,
    /// A date has its year only when that is another one, and the zone says
    /// on which day a password was changed.
    today: NaiveDate,
    zone: FixedOffset,
}

/// A list of one of the pages, as it was built.
#[derive(Clone)]
pub(super) struct Listed {
    /// The rows show icons and names of entries, which the page has not.
    stamp: HealthStamp,
    from: Source,
}

#[derive(Clone)]
enum Source {
    Security(Rc<SecurityVm>),
    Leaving(Rc<AfterLeaveVm>),
}

impl PartialEq for Listed {
    fn eq(&self, other: &Self) -> bool {
        self.stamp == other.stamp
            && match (&self.from, &other.from) {
                // What stands beside the list changes with every selection.
                (Source::Security(one), Source::Security(other)) => {
                    Rc::ptr_eq(&one.items, &other.items)
                        && one.ends == other.ends
                        && one.count == other.count
                        && one.line == other.line
                }
                (Source::Leaving(one), Source::Leaving(other)) => Rc::ptr_eq(one, other),
                _ => false,
            }
    }
}

impl Eq for Listed {}

impl Care {
    /// How many entries need care, in all open vaults.
    pub fn count(&self) -> Option<usize> {
        self.security.vm()?.count
    }

    /// Brings the pages up to date. Returns whether one of them changed.
    pub fn refresh(&mut self, state: &AppState, around: &Surroundings) -> bool {
        let changed = self.security.refresh(state, &what_is_around(around));
        self.refresh_leaving(state, around) || changed
    }

    fn refresh_leaving(&mut self, state: &AppState, around: &Surroundings) -> bool {
        let Some(Apart::Leaving(vault)) = self.shown else {
            self.advice = None;
            return self.leaving.take().is_some();
        };
        let key = LeavingKey {
            vault,
            stamp: state.health_stamp(),
            language: current_language(),
            today: around.now.date_naive(),
            zone: around.now.offset().fix(),
        };
        if self
            .leaving
            .as_ref()
            .is_some_and(|(built, _)| *built == key)
        {
            return false;
        }
        self.advice = None;
        // Neither step can be done from here yet.
        let page = after_leave::after_leave(state, vault, Abilities::default(), around.now);
        if page.is_none() {
            // It was locked, or nobody else reads it any more.
            self.shown = Some(Apart::Security);
        }
        self.leaving = page.map(|page| (key, Rc::new(page)));
        true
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
        let around = what_is_around(around);
        let in_security = chosen.filter(|_| shown == Some(Apart::Security));
        self.security
            .select(in_security.and_then(EntryKey::in_vault));
        let changed = self.security.refresh(state, &around);
        let chosen = chosen.filter(|_| matches!(shown, Some(Apart::Leaving(_))));
        if self.advice.as_ref().map(|(key, _)| key) == chosen {
            return changed;
        }
        let page = self.leaving.as_ref().map(|(_, page)| page);
        let before = self.advice.take();
        self.advice = chosen.zip(page).and_then(|(key, page)| {
            let notice = page.notice(state, &key.in_vault()?, &around)?;
            Some((key.clone(), notice))
        });
        changed || before.is_some() || self.advice.is_some()
    }

    /// The window shows no vault, or another one. Without one that is open
    /// nothing is left of the pages.
    pub fn put_away(&mut self) {
        self.shown = None;
        self.leaving = None;
        self.advice = None;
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
        let from = match apart {
            Apart::Security => Source::Security(Rc::clone(self.security.vm()?)),
            Apart::Leaving(_) => Source::Leaving(Rc::clone(&self.leaving.as_ref()?.1)),
        };
        Some(Listed {
            stamp: state.health_stamp(),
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
    pub fn list(&self, state: &AppState) -> ListVm {
        match &self.from {
            Source::Security(page) => of_security(state, page),
            Source::Leaving(page) => of_leaving(state, page),
        }
    }
}

fn of_security(state: &AppState, page: &SecurityVm) -> ListVm {
    let mut items = Vec::with_capacity(page.items.len() + page.ends.len());
    for item in page.items.iter() {
        match item {
            Item::Group(name) => items.push(ListItem::Head(name.clone())),
            Item::Entry(row) => {
                let apart = ApartRow {
                    vault: row.vault.clone(),
                    names_vault: row.names_vault,
                    says: Some(row.says.clone()),
                    done: row.state == RowState::Saved,
                };
                items.extend(entry(
                    state,
                    &row.key,
                    row.under_the_title(),
                    row.folder.clone(),
                    apart,
                ));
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

fn of_leaving(state: &AppState, page: &AfterLeaveVm) -> ListVm {
    let mut items = Vec::new();
    for group in &page.groups {
        items.push(ListItem::Head(group.title.clone()));
        for row in &group.rows {
            let apart = ApartRow {
                vault: page.name.clone(),
                names_vault: false,
                says: group.says(row),
                done: false,
            };
            items.extend(entry(
                state,
                &row.key,
                row.under_the_title(),
                row.folder.clone(),
                apart,
            ));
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
            count: items.iter().filter_map(ListItem::entry).count(),
            number,
            searching: false,
            scope: Some(line),
            kinds: Vec::new(),
            more: Vec::new(),
        },
        items: items.into(),
    }
}

fn entry(
    state: &AppState,
    key: &EntryInVault,
    second_line: Option<SharedString>,
    folder: Option<SharedString>,
    apart: ApartRow,
) -> Option<ListItem> {
    let whole = state.entry_in(key)?;
    let entry = Indexed::read(key.clone().into(), whole, 0, &HashMap::new());
    let row = rows::apart_row(&entry, second_line, folder, apart);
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
        if self.care.shown.is_none() {
            self.care.security.leave();
        }
        self.go_apart(Apart::Security);
    }

    /// Shows "When someone leaves" for an open vault other people read.
    pub fn go_to_leaving(&mut self, vault: OpenVaultId) {
        self.go_apart(Apart::Leaving(vault));
    }

    fn go_apart(&mut self, apart: Apart) {
        self.query.clear();
        self.filter = None;
        self.before_search = None;
        self.follow = Follow::default();
        self.care.shown = Some(apart);
        self.care.back_to = None;
        self.select(None);
    }

    /// Escape: from an entry to the overview of its page, and from "When
    /// someone leaves" to "Security". Returns whether there was a way back.
    pub fn go_back(&mut self) -> bool {
        match self.apart() {
            Some(apart) if self.choice.is_some() => self.go_apart(apart),
            Some(Apart::Leaving(_)) => self.go_to_security(),
            Some(Apart::Security) | None => return false,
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

    pub fn leaving(&self) -> Option<&Rc<AfterLeaveVm>> {
        self.care.leaving.as_ref().map(|(_, page)| page)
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
                let (key, notice) = self.care.advice.as_ref()?;
                (key == shown).then_some(notice)
            }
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
    pub(super) fn choose_apart(&mut self, state: &AppState, around: &Surroundings) -> bool {
        let shown = self.apart();
        let chosen = self.choice.as_ref().map(|choice| &choice.key);
        self.care
            .choose(state, around, shown, chosen.filter(|_| shown.is_some()))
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
