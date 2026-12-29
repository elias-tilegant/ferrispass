//! The page "Security" for the vaults that are open: what it reads, the
//! estimates that run for it in the background, and what a click on it
//! changes.
//!
//! All open vaults are checked, also those behind the one on screen. A vault
//! that waits behind the lock for its last save is not open.
//!
//! The estimate of a password takes some milliseconds, so it runs in the
//! background: [`AppState::check_passwords`] starts it, and the result is
//! remembered for each entry until the entry changes. The state hands the
//! passwords out a few at a time, as copies that are wiped after the
//! estimate. The results are a part of the vault's document. When a vault is
//! closed, alone or with all others, they are gone with it, the copies of its
//! passwords are wiped without an estimate, and results that are still on
//! their way are dropped.

use super::read::VaultSession;
use super::*;
use crate::app::health::leaving::{self, Past, Standing};
use crate::app::health::notes::{self, NotesError, VaultNotes};
use crate::app::health::{self as rules, Checked, Estimate, Findings};
use crate::domain::Strength;
use crate::keepass::{
    EntryPast, HeldEntry, KnownStrength, PasswordStamp, PasswordToEstimate, SaveTrouble,
};
use crate::sync::config::{self as sync_config, CloudPlace, SyncConfig, SyncProvider};
use chrono::{NaiveDate, TimeZone, Utc};
use gpui::{SharedString, Task};
use keepass::db::EntryId;
use std::cell::RefCell;
use std::collections::BTreeSet;
use thiserror::Error;

/// How many passwords are out for their estimate at a time.
const AT_A_TIME: usize = 16;

/// One vault for as long as it is unlocked. The same file after a lock is
/// another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpenVaultId(pub(super) VaultSessionId);

impl OpenVaultId {
    /// The open vault that `session` is about, or `None` for no vault.
    pub fn of(session: VaultSession) -> Option<Self> {
        session.0.map(Self)
    }

    /// The same vault, as what the window reads from calls it.
    pub fn session(self) -> VaultSession {
        VaultSession(Some(self.0))
    }
}

/// An entry in one of the open vaults. Two files can hold the same entry under
/// the same id, a copy above all, so the id alone does not say which is meant.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryInVault {
    pub vault: OpenVaultId,
    pub id: SharedString,
}

/// What the page remembers while vaults are open. A lock replaces it, which
/// ends the run.
#[derive(Default)]
pub(super) struct Health {
    run: Option<Run>,
    /// The vaults as they were when every password had its estimate.
    done_with: Vec<(OpenVaultId, u64)>,
    /// Goes up when something changed that the vaults do not show.
    changes: u64,
    /// What was read from the disk about the open vaults. The window asks with
    /// every change of the state, and that must not read a file each time.
    read: RefCell<Read>,
}

#[derive(Default)]
struct Read {
    /// By the path of the vault, what its sync settings say and how often
    /// settings had been written by then ([`sync_config::writes`]).
    readers: HashMap<PathBuf, (u64, Readers)>,
    /// Nobody else writes these, so they hold until this app writes new ones.
    notes: HashMap<PathBuf, VaultNotes>,
}

/// Who reads a vault.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Readers {
    /// Its owner. It does not come from OneDrive or SharePoint.
    Owner,
    /// It does, and when Microsoft was asked last, only the owner got to it.
    OnlyOwnerThen,
    /// Whoever gets to the file there.
    Others(CloudPlace),
    /// The settings of its sync cannot be read. It counts as shared.
    Unknown,
}

impl Readers {
    fn of(config: &SyncConfig) -> Self {
        match (config.provider, config.only_mine) {
            (SyncProvider::ICloudDrive, _) => Self::Owner,
            (SyncProvider::SharePoint, true) => Self::OnlyOwnerThen,
            (SyncProvider::SharePoint, false) => Self::Others(config.place()),
        }
    }

    /// Whether a mark in the vault hides the notices of this entry. Whoever set one in
    /// a shared vault did not decide for the others, or it was not shared yet.
    fn count_the_mark_of(self, entry: &str, notes: &VaultNotes) -> bool {
        match self {
            Self::Owner => true,
            Self::OnlyOwnerThen => notes.own_marks.contains(entry),
            Self::Others(_) | Self::Unknown => false,
        }
    }
}

impl std::fmt::Debug for Health {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Health")
            .field("running", &self.run.is_some())
            .finish()
    }
}

/// The estimates that are being made. They end when this is dropped.
struct Run {
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Everything the page depends on. Two equal ones mean that it would show the
/// same, apart from the date.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HealthStamp {
    vaults: Vec<VaultStamp>,
    shown: Option<OpenVaultId>,
    locked: Vec<PathBuf>,
    changes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VaultStamp {
    id: OpenVaultId,
    generation: u64,
    shared: Option<CloudPlace>,
    file: Option<FileState>,
}

/// One open vault, as the page sees it.
pub struct VaultToCheck<'a> {
    pub id: OpenVaultId,
    pub path: &'a Path,
    /// The one the window shows.
    pub shown: bool,
    /// Other people read it as well ([`AppState::is_shared`]).
    pub shared: bool,
    /// The same for certain ([`AppState::others_get_to_it`]).
    pub others_get_to_it: bool,
    document: &'a VaultDocument,
    notes: VaultNotes,
}

impl VaultToCheck<'_> {
    pub fn keeps_versions(&self) -> bool {
        self.document.keeps_versions()
    }
}

/// All open vaults with their entries, lent out for one look at them.
pub struct VaultHealth<'a> {
    /// The one on screen first.
    pub vaults: Vec<VaultToCheck<'a>>,
    /// Vaults FerrisPass knows and that are not open. Nothing in them is
    /// checked.
    pub locked: Vec<PathBuf>,
    entries: Vec<EntryToCheck<'a>>,
}

struct EntryToCheck<'a> {
    vault: usize,
    held: HeldEntry<'a>,
    hidden: bool,
}

fn estimate(held: &HeldEntry<'_>) -> Estimate {
    let Some(password) = held.password() else {
        return Estimate::None;
    };
    if !rules::has_a_password_to_estimate(held.entry, password) {
        return Estimate::None;
    }
    match held.strength() {
        Some(KnownStrength::Known(strength)) => Estimate::Done(strength),
        Some(KnownStrength::BeforeAChange(strength)) => Estimate::Pending(Some(strength)),
        None => Estimate::Pending(None),
    }
}

impl VaultHealth<'_> {
    /// What needs care at `now`. A finding names an entry by its number here.
    pub fn findings<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> Findings {
        let entries: Vec<Checked<'_>> = self
            .entries
            .iter()
            .map(|entry| Checked {
                vault: entry.vault,
                entry: entry.held.entry,
                password: entry.held.password(),
                expires_at: entry.held.expires_at(),
                estimate: estimate(&entry.held),
                hidden: entry.hidden,
            })
            .collect();
        rules::check(&entries, now)
    }

    pub fn entry(&self, at: usize) -> &VaultEntry {
        self.entries[at].held.entry
    }

    pub fn vault_of(&self, at: usize) -> &VaultToCheck<'_> {
        &self.vaults[self.entries[at].vault]
    }

    /// Whether the password of an entry is easy to guess, or may be: it still
    /// waits for its estimate.
    pub fn is_easy_or_waiting(&self, at: usize) -> bool {
        matches!(
            estimate(&self.entries[at].held),
            Estimate::Pending(_) | Estimate::Done(Strength::Weak | Strength::Fair)
        )
    }

    /// When an entry expires or did, if it is set to.
    pub fn expires_at(&self, at: usize) -> Option<DateTime<Utc>> {
        self.entries[at].held.expires_at()
    }

    /// Whether somebody has hidden the notice of an entry.
    pub fn is_hidden(&self, at: usize) -> bool {
        self.entries[at].hidden
    }

    pub fn key(&self, at: usize) -> EntryInVault {
        EntryInVault {
            vault: self.vault_of(at).id,
            id: self.entry(at).id.clone().into(),
        }
    }

    /// The number of an entry, while it is there and not in the Trash.
    pub fn find(&self, key: &EntryInVault) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| self.vaults[entry.vault].id == key.vault && entry.is(&key.id))
    }

    /// The next time the page shows something else without any change: an
    /// entry expires, or a day begins.
    pub fn next_change<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> DateTime<Utc> {
        let now_utc = now.with_timezone(&Utc);
        let dates = self
            .entries
            .iter()
            .filter_map(|entry| entry.held.expires_at());
        let tomorrow = leaving::end_of(now.date_naive(), &now.timezone());
        dates
            .filter(|at| *at > now_utc)
            .fold(tomorrow, DateTime::min)
    }
}

impl EntryToCheck<'_> {
    fn is(&self, id: &str) -> bool {
        self.held.entry.id == id
    }
}

/// The passwords of one vault and since when they are what they are.
pub struct VaultPasswords<'a> {
    pub id: OpenVaultId,
    pub path: &'a Path,
    /// When the password of the vault itself was last changed.
    pub master_key_changed_at: Option<DateTime<Utc>>,
    /// Without earlier versions the file cannot show that a password is new.
    pub keeps_versions: bool,
    /// The last day of somebody who leaves, as it is kept on this Mac.
    pub last_day: Option<NaiveDate>,
    entries: Vec<EntryPast<'a>>,
}

impl VaultPasswords<'_> {
    /// Every entry with a password of its own, in the order of the folders,
    /// and how it stands after `last_day`. Without a day there is nothing to
    /// say about one.
    pub fn standings<Tz: TimeZone>(
        &self,
        last_day: Option<NaiveDate>,
        zone: &Tz,
    ) -> Vec<(&VaultEntry, Option<Standing>)> {
        self.standings_from(last_day.map(|day| leaving::end_of(day, zone)))
    }

    /// The same for a moment. What was changed from then on is new.
    pub fn standings_from(
        &self,
        moment: Option<DateTime<Utc>>,
    ) -> Vec<(&VaultEntry, Option<Standing>)> {
        let pasts: Vec<Past<'_>> = self
            .entries
            .iter()
            .map(|past| Past {
                counts: past.entry.is_some() && past.password().is_some(),
                created_at: past.created_at(),
                now: past.now(),
                earlier: past.earlier().collect(),
            })
            .collect();
        let judged = match moment {
            Some(moment) => leaving::judge(&pasts, moment, self.keeps_versions),
            None => vec![None; pasts.len()],
        };
        self.entries
            .iter()
            .zip(&pasts)
            .zip(judged)
            .filter(|((_, past), _)| past.counts)
            .filter_map(|((entry, _), standing)| Some((entry.entry?, standing)))
            .collect()
    }

    /// The password of the vault was changed after `last_day`.
    pub fn master_key_is_new<Tz: TimeZone>(&self, last_day: NaiveDate, zone: &Tz) -> bool {
        self.master_key_changed_at
            .is_some_and(|at| at >= leaving::end_of(last_day, zone))
    }
}

/// Whether the changes of a vault are in its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    Writing,
    Written,
    Failed(SaveTrouble),
}

/// A notice could not be hidden or shown again. Nothing was changed.
#[derive(Debug, Error)]
pub enum HideError {
    #[error("the entry or its vault is gone")]
    Gone,
    #[error(transparent)]
    Notes(#[from] NotesError),
}

impl AppState {
    /// The open vaults, the one on screen first and the others by their path.
    /// Never one that waits behind the lock.
    pub(super) fn open_documents(&self) -> Vec<(OpenVaultId, &Path, &VaultDocument)> {
        let mut open = Vec::new();
        if let VaultStatus::Open { path, document, .. } = &self.vault
            && let Some(session) = self.active_vault_session_id
        {
            open.push((OpenVaultId(session), path.as_path(), &**document));
        }
        let shown = open.len();
        for (path, parked) in &self.parked {
            let id = OpenVaultId(parked.session_id);
            open.push((id, path.as_path(), &*parked.document));
        }
        open[shown..].sort_by_key(|(_, path, _)| *path);
        open
    }

    /// The file of an open vault.
    pub fn open_vault_path(&self, vault: OpenVaultId) -> Option<&Path> {
        self.open_document(vault).map(|(path, _)| path)
    }

    pub(super) fn open_document(&self, vault: OpenVaultId) -> Option<(&Path, &VaultDocument)> {
        self.open_documents()
            .into_iter()
            .find(|(id, ..)| *id == vault)
            .map(|(_, path, document)| (path, document))
    }

    /// Whether other people read the vault at `path`: it comes from OneDrive or
    /// SharePoint, and Microsoft has not said that nobody else gets to it (see
    /// `only_mine.rs`). A folder in iCloud Drive or a disk in the network can be
    /// shared as well, and FerrisPass does not hear of it.
    pub fn is_shared(&self, path: &Path) -> bool {
        self.shared_in(path).is_some()
    }

    /// The same, and where the others get to the file. If the settings of the sync
    /// cannot be read, that is SharePoint, as for an address nobody knows.
    pub fn shared_in(&self, path: &Path) -> Option<CloudPlace> {
        match self.readers(path) {
            Readers::Others(place) => Some(place),
            Readers::Unknown => Some(CloudPlace::SharePoint),
            Readers::Owner | Readers::OnlyOwnerThen => None,
        }
    }

    /// Whether others get to the vault at `path` for certain, for a sign or a
    /// sentence that says so. [`Self::is_shared`] takes one in OneDrive for shared
    /// until Microsoft has answered, which is the careful side for what is written
    /// into it and not for what is said about it. A SharePoint site is there to be
    /// shared.
    pub fn others_get_to_it(&self, path: &Path) -> bool {
        match self.readers(path) {
            Readers::Others(CloudPlace::SharePoint) => true,
            Readers::Others(_) => self.has_seen_others(path),
            Readers::Owner | Readers::OnlyOwnerThen | Readers::Unknown => false,
        }
    }

    /// Whether what one person decides may go into the vault. Not by an answer
    /// from before it was unlocked: it can have been shared since.
    fn decides_alone(&self, path: &Path) -> bool {
        match self.readers(path) {
            Readers::Owner => true,
            Readers::OnlyOwnerThen => self.knows_who_gets_to_it(path),
            Readers::Others(_) | Readers::Unknown => false,
        }
    }

    /// While the connection is not there yet, the settings on disk answer. If
    /// they cannot be read, the vault counts as shared: then nothing is
    /// written into it that only one person decided.
    fn readers(&self, path: &Path) -> Readers {
        let binding = if self.is_active_vault(path) {
            self.sync.as_ref()
        } else {
            let parked = self.parked.get(path);
            parked.and_then(|session| session.sync.as_ref())
        };
        if let Some(binding) = binding {
            return Readers::of(&binding.config);
        }
        let writes = sync_config::writes();
        let mut read = self.health.read.borrow_mut();
        if let Some((then, readers)) = read.readers.get(path)
            && *then == writes
        {
            return *readers;
        }
        let readers = if known_to_have_no_sync_config(sync_config::config_path_for(path)) {
            Readers::Owner
        } else {
            match sync_config::load_unlocked(path) {
                Ok(Some(config)) => Readers::of(&config),
                Ok(None) => Readers::Owner,
                Err(_) => Readers::Unknown,
            }
        };
        read.readers.insert(path.to_path_buf(), (writes, readers));
        readers
    }

    fn notes_about(&self, path: &Path) -> Result<VaultNotes, NotesError> {
        let mut read = self.health.read.borrow_mut();
        if let Some(notes) = read.notes.get(path) {
            return Ok(notes.clone());
        }
        let notes = notes::load(path)?;
        read.notes.insert(path.to_path_buf(), notes.clone());
        Ok(notes)
    }

    fn keep_notes_about(&self, path: &Path, kept: VaultNotes) -> Result<(), NotesError> {
        notes::save(path, &kept)?;
        let mut read = self.health.read.borrow_mut();
        read.notes.insert(path.to_path_buf(), kept);
        Ok(())
    }

    /// The ids of the entries that are marked in the vault itself, also while it waits
    /// behind the lock for its last save.
    pub(super) fn marked_entries(
        &self,
        path: &Path,
        vault: VaultSessionId,
    ) -> Option<BTreeSet<String>> {
        let document = self.document_for_session(path, vault)?;
        let held = document.held_entries();
        let marked = held.iter().filter(|held| held.left_out());
        Some(marked.map(|held| held.entry.id.to_string()).collect())
    }

    /// Whether a private vault has a mark that can be from somebody else, and that
    /// Microsoft was not `asked` about since it was unlocked. Notes that nobody can
    /// read or write are no reason to ask again and again.
    pub(super) fn has_a_mark_in_doubt(
        &self,
        path: &Path,
        vault: VaultSessionId,
        asked: &BTreeSet<String>,
    ) -> bool {
        if self.is_shared(path) {
            return false;
        }
        let marked = self.marked_entries(path, vault).unwrap_or_default();
        let own = self.notes_about(path).unwrap_or_default().own_marks;
        marked
            .iter()
            .any(|entry| !asked.contains(entry) && !own.contains(entry))
    }

    /// The marks of these entries are the owner's, as far as they are still there.
    pub(super) fn keep_own_marks(
        &mut self,
        path: &Path,
        vault: VaultSessionId,
        own: &BTreeSet<String>,
    ) {
        let marked = self.marked_entries(path, vault);
        let Some((marked, mut notes)) = marked.zip(self.notes_about(path).ok()) else {
            return;
        };
        let own = own.intersection(&marked).cloned().collect();
        if notes.own_marks != own {
            notes.own_marks = own;
            // Best effort: a mark that does not count hides nothing.
            let _ = self.keep_notes_about(path, notes);
            self.health.changes += 1;
        }
    }

    pub(super) fn keep_only_marks_that_are_there(&mut self, path: &Path, vault: VaultSessionId) {
        if let Ok(notes) = self.notes_about(path) {
            self.keep_own_marks(path, vault, &notes.own_marks);
        }
    }

    /// A vault of one's own turns out to be shared. What its owner hid is marked in
    /// it, which no longer hides anything, so this Mac takes it over.
    pub(super) fn take_over_marks(&mut self, path: &Path, vault: VaultSessionId) {
        self.keep_only_marks_that_are_there(path, vault);
        // Best effort: otherwise the notices are there again, which hides nothing.
        let Ok(mut notes) = self.notes_about(path) else {
            return;
        };
        let own = std::mem::take(&mut notes.own_marks);
        if own.is_empty() {
            return;
        }
        for id in own {
            notes.hidden.entry(id).or_insert(true);
        }
        let _ = self.keep_notes_about(path, notes);
        self.health.changes += 1;
    }

    /// Whether a notice about the vault is hidden on this Mac and not in the
    /// vault. No, if nobody can read it.
    pub(super) fn hides_notices_of(&self, path: &Path) -> bool {
        self.notes_about(path)
            .is_ok_and(|notes| notes.hidden.values().any(|hidden| *hidden))
    }

    /// For a vault that is taken off the list.
    pub(super) fn forget_notes_about(&self, path: &Path) -> Result<(), NotesError> {
        self.keep_notes_about(path, VaultNotes::default())
    }

    /// The vaults FerrisPass knows and that are not open.
    fn locked_vaults(&self) -> Vec<PathBuf> {
        let recents = self.recents.iter().map(|recent| &recent.path);
        recents
            .filter(|path| !self.is_unlocked_path(path))
            .cloned()
            .collect()
    }

    /// Changes whenever the page would show something else. Cheap: the window
    /// asks with every change of the state.
    pub fn health_stamp(&self) -> HealthStamp {
        let open = self.open_documents();
        HealthStamp {
            vaults: open
                .iter()
                .map(|(id, path, document)| VaultStamp {
                    id: *id,
                    generation: document.generation(),
                    shared: self.shared_in(path),
                    file: self.file_state(*id),
                })
                .collect(),
            shown: self.active_vault_session_id.map(OpenVaultId),
            locked: self.locked_vaults(),
            changes: self.health.changes,
        }
    }

    /// All open vaults, to look at once. `None` while none is open.
    pub fn vault_health(&self) -> Option<VaultHealth<'_>> {
        let shown = self.active_vault_session_id.map(OpenVaultId);
        let vaults: Vec<VaultToCheck<'_>> = self
            .open_documents()
            .into_iter()
            .map(|(id, path, document)| VaultToCheck {
                id,
                path,
                shown: shown == Some(id),
                shared: self.is_shared(path),
                others_get_to_it: self.others_get_to_it(path),
                document,
                // Without the notes nothing is hidden, which is the side to
                // err on.
                notes: self.notes_about(path).unwrap_or_default(),
            })
            .collect();
        if vaults.is_empty() {
            return None;
        }
        let mut entries = Vec::new();
        for (at, vault) in vaults.iter().enumerate() {
            let readers = self.readers(vault.path);
            for held in vault.document.held_entries() {
                let id = &held.entry.id;
                let here = vault.notes.hidden.get(id).copied();
                let is_marked = || held.left_out() && readers.count_the_mark_of(id, &vault.notes);
                entries.push(EntryToCheck {
                    vault: at,
                    hidden: here.unwrap_or_else(is_marked),
                    held,
                });
            }
        }
        Some(VaultHealth {
            vaults,
            locked: self.locked_vaults(),
            entries,
        })
    }

    /// Estimates every password that has no estimate yet, in the background.
    /// For the window to call when the page is there and after every change;
    /// while a run is under way it goes on with what is new, and when no vault
    /// has changed since the last one it costs nothing.
    pub fn check_passwords(&mut self, cx: &mut Context<Self>) {
        let vaults = self.generations();
        if self.health.run.is_some() || self.health.done_with == vaults {
            return;
        }
        if let VaultStatus::Open { document, .. } = &mut self.vault {
            document.tidy_strengths();
        }
        for parked in self.parked.values_mut() {
            parked.document.tidy_strengths();
        }
        if self.passwords_without_estimate().is_empty() {
            self.health.done_with = vaults;
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let task = cx.spawn(async move |this, cx| {
            let mut waiting = Vec::new();
            loop {
                let batch = this.update(cx, |state, cx| {
                    let batch = state.next_to_estimate(&mut waiting);
                    if batch.is_empty() {
                        state.finish_the_estimates(cx);
                    }
                    batch
                });
                let batch = batch.unwrap_or_default();
                if batch.is_empty() {
                    return;
                }
                let stopped = Arc::clone(&stopped);
                let done = cx.background_spawn(async move { estimate_all(batch, &stopped) });
                let done = done.await;
                if this
                    .update(cx, |state, _| state.keep_estimates(done))
                    .is_err()
                {
                    return;
                }
            }
        });
        self.health.run = Some(Run { stop, _task: task });
    }

    /// Whether passwords are being estimated right now.
    pub fn is_checking_passwords(&self) -> bool {
        self.health.run.is_some()
    }

    fn generations(&self) -> Vec<(OpenVaultId, u64)> {
        let open = self.open_documents().into_iter();
        open.map(|(id, _, document)| (id, document.generation()))
            .collect()
    }

    fn passwords_without_estimate(&self) -> Vec<(OpenVaultId, EntryId)> {
        let mut waiting = Vec::new();
        for (id, _, document) in self.open_documents() {
            for held in document.held_entries() {
                if matches!(estimate(&held), Estimate::Pending(_)) {
                    waiting.push((id, held.id()));
                }
            }
        }
        waiting
    }

    /// The next few passwords, none when all have their estimate. `waiting`
    /// is filled again when it is empty, so that a run ends only when nothing
    /// new has come up meanwhile.
    fn next_to_estimate(&self, waiting: &mut Vec<(OpenVaultId, EntryId)>) -> Vec<Assignment> {
        let mut batch = Vec::new();
        let mut filled = false;
        while batch.is_empty() {
            if waiting.is_empty() {
                if filled {
                    break;
                }
                filled = true;
                *waiting = self.passwords_without_estimate();
            }
            let rest = waiting.len().saturating_sub(AT_A_TIME);
            batch.extend(
                waiting
                    .split_off(rest)
                    .into_iter()
                    .filter_map(|(vault, entry)| {
                        let (_, document) = self.open_document(vault)?;
                        let (stamp, password) = document.password_to_estimate(entry)?;
                        Some(Assignment {
                            vault,
                            entry,
                            stamp,
                            password,
                        })
                    }),
            );
        }
        batch
    }

    fn keep_estimates(&mut self, done: Vec<Estimated>) {
        for Estimated {
            vault,
            entry,
            stamp,
            strength,
        } in done
        {
            let path = self.open_vault_path(vault).map(Path::to_path_buf);
            if let Some(path) = path
                && let Some(document) = self.document_mut_for_session(&path, vault.0)
            {
                document.keep_strength(entry, stamp, strength);
            }
        }
    }

    fn finish_the_estimates(&mut self, cx: &mut Context<Self>) {
        self.health.done_with = self.generations();
        self.health.changes += 1;
        cx.notify();
        // Last, because this is what runs the caller.
        self.health.run = None;
    }

    /// Hides the notice of an entry, or shows it again.
    ///
    /// In a vault of one's own the entry says so, in the field KeePass and
    /// KeePassXC have for it, and the vault is saved. For a vault other people
    /// read it stays on this Mac: they decide for themselves. So it does as long
    /// as nobody knows whether they do.
    pub fn hide_notice(
        &mut self,
        key: &EntryInVault,
        hidden: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), HideError> {
        let (path, document) = self.open_document(key.vault).ok_or(HideError::Gone)?;
        let path = path.to_path_buf();
        let held = document.held_entries();
        let held = held.iter().find(|held| *held.entry.id == *key.id);
        let left_out = held.ok_or(HideError::Gone)?.left_out();
        // This decides whether others get to see it, so the settings are read
        // now. Another program, the command line, may have written them.
        self.health.read.borrow_mut().readers.remove(&path);
        let decides_alone = self.decides_alone(&path);
        let is_private = self.readers(&path) == Readers::OnlyOwnerThen;
        let mut notes = self.notes_about(&path)?;
        let is_marked = left_out && self.readers(&path).count_the_mark_of(&key.id, &notes);
        // What the entry says itself needs no note. A mark that does not count can do
        // so later, and what is decided here has to hold then too.
        if !decides_alone && (is_marked != hidden || left_out != hidden) {
            notes.hidden.insert(key.id.to_string(), hidden);
        } else {
            notes.hidden.remove(&*key.id);
        }
        if decides_alone && is_private && hidden {
            notes.own_marks.insert(key.id.to_string());
        } else if decides_alone {
            notes.own_marks.remove(&*key.id);
        }
        // The notes come first: they can fail, and then nothing has changed.
        self.keep_notes_about(&path, notes)?;
        if decides_alone {
            let document = self
                .document_mut_for_session(&path, key.vault.0)
                .ok_or(HideError::Gone)?;
            let changed = document.set_left_out(&key.id, hidden);
            if changed.map_err(|_| HideError::Gone)? {
                self.request_save_for_session(path, key.vault.0, true, cx);
            }
        }
        self.health.changes += 1;
        cx.notify();
        Ok(())
    }

    /// Whether the changes of an open vault are in its file. `None` for a
    /// vault that is not open. What failed has failed until a save works, also
    /// while FerrisPass tries again: that is every few seconds at first.
    pub fn file_state(&self, vault: OpenVaultId) -> Option<FileState> {
        self.open_document(vault)?;
        if !self.unpersisted_vault_sessions.contains(&vault.0) {
            return Some(FileState::Written);
        }
        let trouble = self.trouble_to_say(vault.0);
        if trouble.is_none() && self.save_queue_contains_session(vault.0) {
            return Some(FileState::Writing);
        }
        Some(FileState::Failed(trouble.unwrap_or_default()))
    }

    // ------------------------------------------------- when someone leaves --

    /// The open vaults other people read, the one on screen first.
    pub fn shared_vaults(&self) -> Vec<(OpenVaultId, &Path)> {
        self.open_documents()
            .into_iter()
            .filter(|(_, path, _)| self.is_shared(path))
            .map(|(id, path, _)| (id, path))
            .collect()
    }

    /// The passwords of an open vault with their past. `None` for one that is
    /// not open.
    pub fn vault_passwords(&self, vault: OpenVaultId) -> Option<VaultPasswords<'_>> {
        let (path, document) = self.open_document(vault)?;
        Some(VaultPasswords {
            id: vault,
            path,
            master_key_changed_at: document.master_key_changed_at(),
            keeps_versions: document.keeps_versions(),
            last_day: self.notes_about(path).unwrap_or_default().last_day,
            entries: document.entry_pasts(),
        })
    }

    /// Keeps the last day of somebody who leaves, or forgets it. It stays on
    /// this Mac: in the vault it would tell everybody that somebody leaves.
    pub fn set_last_day(
        &mut self,
        vault: OpenVaultId,
        day: Option<NaiveDate>,
        cx: &mut Context<Self>,
    ) -> Result<(), HideError> {
        self.keep_last_day(vault, day)?;
        cx.notify();
        Ok(())
    }

    pub(crate) fn keep_last_day(
        &mut self,
        vault: OpenVaultId,
        day: Option<NaiveDate>,
    ) -> Result<(), HideError> {
        let (path, _) = self.open_document(vault).ok_or(HideError::Gone)?;
        let mut notes = self.notes_about(path)?;
        notes.last_day = day;
        self.keep_notes_about(path, notes)?;
        self.health.changes += 1;
        Ok(())
    }
}

/// A password on its way to the estimate.
struct Assignment {
    vault: OpenVaultId,
    entry: EntryId,
    stamp: PasswordStamp,
    password: PasswordToEstimate,
}

struct Estimated {
    vault: OpenVaultId,
    entry: EntryId,
    stamp: PasswordStamp,
    strength: Strength,
}

/// Every password is wiped as soon as it is estimated, all that are left when
/// `stop` says so, and those of a vault that was closed meanwhile.
fn estimate_all(mut batch: Vec<Assignment>, stop: &AtomicBool) -> Vec<Estimated> {
    let mut done = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        batch.retain(|assignment| assignment.password.vault_is_open());
        let Some(assignment) = batch.pop() else {
            break;
        };
        done.push(Estimated {
            vault: assignment.vault,
            entry: assignment.entry,
            stamp: assignment.stamp,
            strength: assignment.password.strength(),
        });
    }
    done
}

#[cfg(test)]
mod tests;
