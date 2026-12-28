//! The page "Security": the list of entries that need care, and what stands
//! beside it.
//!
//! [`SecurityPage`] is what a window keeps. It asks the state for what the
//! open vaults hold ([`AppState::vault_health`]), and [`SecurityVm`] is the
//! answer in words, for the view to place. Nothing here draws, and nothing
//! here ever has a password.
//!
//! What the page says has to be true:
//! - "Nothing to do right now" stands only when every open vault was checked
//!   to the last password and is in its file, nothing is hidden and no vault
//!   is locked. With one of the last two, or after a save that failed, it says
//!   "Nothing else to do".
//! - A line like "No password used twice" stands only when that is so for the
//!   hidden entries as well.
//! - An entry with a new password gets its check mark and "New password saved"
//!   only when the password is in the file and its estimate is there, and only
//!   for as long as it has that password.
//! - "Password expired" stands only while the password can be the one the date
//!   was meant for. One that is known to be younger did not expire, so the
//!   page speaks of the date in the entry then.
//!
//! While the page is open, the list does not jump. An entry with a new
//! password stays where it was, and the others keep their order. Leaving the
//! page ends both.

mod debug;
mod list;
pub(in crate::ui::vm) mod names;
mod notice;

#[cfg(test)]
mod random_tests;
#[cfg(test)]
pub(in crate::ui::vm) mod said;
#[cfg(test)]
mod tests;

pub use list::{Check, Count, First, LockedVault, Overview, UnsavedVault};
pub use notice::{MainAction, MainVerb, Notice, Step, StepAction, StepVerb, Tone};

use std::collections::BTreeSet;
use std::rc::Rc;

use chrono::{DateTime, FixedOffset, Local, Offset as _, Utc};
use gpui::SharedString;

use crate::app::health::Reason;
use crate::app::kinds::SapRole;
use crate::app::{AppState, EntryInVault, HealthStamp, OpenVaultId};
use crate::i18n::{Language, current_language};

/// What the model cannot read from the vaults.
#[derive(Clone, Copy, Debug)]
pub struct Around {
    pub now: DateTime<Local>,
    /// SAP GUI is on this Mac, so a sign-in can be offered.
    pub sap_gui: bool,
    /// FerrisPass can type into the program of an entry.
    pub typing: bool,
}

/// The page of one window.
#[derive(Default)]
pub struct SecurityPage {
    vm: Option<Rc<SecurityVm>>,
    /// What the checks found when the page was built last.
    looked: list::Looked,
    stamp: HealthStamp,
    /// What it was built with besides the vaults: the offset of the time zone,
    /// which says where a day begins, what [`Around`] has, and the language.
    built_with: Option<(FixedOffset, bool, bool, Language)>,
    /// When the page shows something else without any change.
    good_until: Option<DateTime<Utc>>,
    /// Something changed here since the page was built.
    stale: bool,
    /// Something else was selected since then, and nothing more.
    turned: bool,
    visit: Visit,
    /// The vaults whose passwords had all been estimated at some moment. While
    /// one of them has a password to estimate again, the page need not start
    /// from the beginning.
    complete: BTreeSet<OpenVaultId>,
}

/// What lasts until the page is left.
#[derive(Default)]
struct Visit {
    selected: Option<EntryInVault>,
    /// The hidden notices stand at the end of the list.
    shows_hidden: bool,
    saved: Vec<Saved>,
    /// The entries of the list as they stood last, with their group.
    order: Vec<(Place, EntryInVault)>,
}

/// A group of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Under(Reason),
    /// The hidden notices, at the end.
    Hidden,
}

/// An entry that got a new password on this visit.
struct Saved {
    key: EntryInVault,
    /// The group it stood in last.
    place: Place,
    at: DateTime<Local>,
    /// The file has had it. A later save of something else does not change
    /// that, also when it fails.
    in_file: bool,
    /// By what it is told from a password that comes later.
    known_by: KnownBy,
}

/// How to see that an entry still has the password that was saved here. A sync
/// can bring another one, and the page hears nothing of that. Nothing made
/// from the password is kept for it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KnownBy {
    /// Nobody has looked since it was saved.
    Nothing,
    /// The earlier versions show since when it is there. Another title or note
    /// does not change that.
    Since(Option<DateTime<Utc>>),
    /// They do not, above all where the vault keeps none. The entry has to
    /// stay as it is then. `estimated` says that its password was, so when it
    /// waits for that again, the entry was changed. The page always sees it
    /// wait: the window builds it as soon as it hears of a change, and an
    /// estimate comes later.
    TheEntry { estimated: bool },
}

/// The page in words.
#[derive(Clone, PartialEq)]
pub struct SecurityVm {
    pub title: SharedString,
    /// How many entries need care, for the title and for the sidebar. `None`
    /// for none: no number stands there then.
    pub count: Option<usize>,
    /// The second line of the head.
    pub line: SharedString,
    pub items: Rc<[Item]>,
    /// The vaults its entries are in.
    pub vaults: BTreeSet<OpenVaultId>,
    /// What ends the list, in this order.
    pub ends: Vec<EndRow>,
    pub beside: Beside,
}

/// One line of the list.
#[derive(Clone, PartialEq)]
pub enum Item {
    Group(SharedString),
    Entry(Box<Row>),
}

/// An entry in the list.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub key: EntryInVault,
    /// As the app shows names. The view cuts it to the width there is.
    pub title: SharedString,
    /// The reason, or the user for a password that is easy to guess.
    pub second_line: Option<SharedString>,
    /// Why it stands here, which VoiceOver reads after the name. The user
    /// belongs to the name, so it is not that.
    pub says: SharedString,
    pub state: RowState,
    pub role: Option<SapRole>,
    /// The folders it is in, for VoiceOver.
    pub folder: Option<SharedString>,
    /// Another entry has the same title, so the row shows the folder too.
    pub names_folder: bool,
    /// The name of its vault, and whether others get to that as well.
    pub vault: SharedString,
    pub shared: bool,
    /// It is not in the vault most of the list is in, so the row says where.
    /// Which vault is on screen does not matter: showing an entry changes
    /// that, and the names would come and go under the pointer.
    pub names_vault: bool,
    /// Its notice is hidden.
    pub hidden: bool,
    /// Its number in the [`VaultHealth`](crate::app::VaultHealth) the page was
    /// built from, for whoever needs the entry itself. The page is built again
    /// when that changes.
    pub(in crate::ui::vm) at: usize,
}

impl Row {
    /// What stands under the title: the folder where the title alone does not
    /// say which entry it is, and the second line.
    pub fn under_the_title(&self) -> Option<SharedString> {
        let folder = self.folder.as_ref().filter(|_| self.names_folder);
        names::under_the_title(folder, self.second_line.as_ref())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// It counts for the number in the head, unless its notice is hidden.
    NeedsCare,
    /// It has a new password. That is not in the file yet, or not estimated,
    /// or saving it has failed; the second line says which. No check mark.
    NotDone,
    /// With a check mark: the new password is in the file and a good one.
    Saved,
}

/// A quiet row behind the entries.
#[derive(Clone, PartialEq, Eq)]
pub enum EndRow {
    /// "1 hidden", "Show".
    Hidden {
        text: SharedString,
        verb: SharedString,
    },
    /// Leads to the page [`after_leave`](super::after_leave) about this vault.
    SomeoneLeaves {
        vault: OpenVaultId,
        text: SharedString,
    },
}

/// What stands beside the list.
#[derive(Clone, PartialEq)]
pub enum Beside {
    /// Nothing is selected.
    Overview(Overview),
    /// The entry as everywhere in the window, with the notice above its
    /// fields.
    Entry {
        key: EntryInVault,
        notice: Notice,
        /// Whether the notice is hidden, which the menu of the entry shows
        /// with a check mark. `None` when nothing is left to hide, after a new
        /// password.
        hidden: Option<bool>,
    },
}

impl SecurityPage {
    /// The page as it was built last. `None` while no vault is open.
    pub fn vm(&self) -> Option<&Rc<SecurityVm>> {
        self.vm.as_ref()
    }

    /// Builds the page again if anything it shows can have changed, and says
    /// whether it did. For the window to call with every change of the state
    /// and at [`Self::good_until`]. The estimates are started by
    /// [`AppState::check_passwords`].
    pub fn refresh(&mut self, state: &AppState, around: &Around) -> bool {
        let stamp = state.health_stamp();
        let with = (
            around.now.offset().fix(),
            around.sap_gui,
            around.typing,
            current_language(),
        );
        let in_time = |until: DateTime<Utc>| around.now.with_timezone(&Utc) < until;
        if !self.stale
            && self.stamp == stamp
            && self.built_with == Some(with)
            && self.good_until.is_none_or(in_time)
        {
            return std::mem::take(&mut self.turned) && self.turn(state, around);
        }
        self.stamp = stamp;
        self.built_with = Some(with);
        self.stale = false;
        self.turned = false;
        let before = self.vm.take();
        let Some(health) = state.vault_health() else {
            // Locked. Nothing of the vaults stays in the window.
            *self = Self::default();
            return before.is_some();
        };
        self.good_until = Some(health.next_change(&around.now));
        let (vm, looked) = list::build(state, &health, around, &mut self.visit, &mut self.complete);
        let vm = Rc::new(vm);
        self.looked = looked;
        // The same page stays the same, so that a view can tell by the
        // pointer.
        let same = before.filter(|before| *before == vm);
        let changed = same.is_none();
        self.vm = Some(same.unwrap_or(vm));
        changed
    }

    /// Shows what was selected beside the list as it is. No vault has changed
    /// since the checks, so what they found still holds.
    fn turn(&mut self, state: &AppState, around: &Around) -> bool {
        let (Some(vm), Some(health)) = (&self.vm, state.vault_health()) else {
            return false;
        };
        let (items, visit) = (&vm.items, &mut self.visit);
        let beside = list::beside(state, &health, around, &self.looked, items, visit);
        if vm.beside == beside {
            return false;
        }
        self.vm = Some(Rc::new(SecurityVm {
            beside,
            ..(**vm).clone()
        }));
        true
    }

    /// When the page has to be built again although nothing changes: an entry
    /// expires, or a day begins.
    pub fn good_until(&self) -> Option<DateTime<Utc>> {
        self.good_until
    }

    /// Shows an entry of the list, or the overview.
    pub fn select(&mut self, key: Option<EntryInVault>) {
        if self.visit.selected != key {
            self.visit.selected = key;
            self.turned = true;
        }
    }

    /// The entry got a new password and the vault took it
    /// (`EditDone::new_password`). To be called before the next
    /// [`Self::refresh`]: the page still has to know where the entry stood.
    pub fn password_saved(&mut self, key: &EntryInVault, at: DateTime<Local>) {
        let stood = self.visit.order.iter().find(|(_, stood)| stood == key);
        let Some((place, _)) = stood else {
            return;
        };
        let place = *place;
        self.visit.saved.retain(|saved| saved.key != *key);
        self.visit.saved.push(Saved {
            key: key.clone(),
            place,
            at,
            in_file: false,
            known_by: KnownBy::Nothing,
        });
        self.stale = true;
    }

    /// Puts the hidden notices at the end of the list.
    pub fn show_hidden(&mut self) {
        self.visit.shows_hidden = true;
        self.stale = true;
    }

    /// Another place is opened. The next visit starts anew.
    pub fn leave(&mut self) {
        self.visit = Visit::default();
        self.stale = true;
    }
}
