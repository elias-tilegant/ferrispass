//! What a window reads of the open vault without moving anything in it.
//!
//! The main window's model (`ui::vm::main`) keeps a place, a search and a
//! selection of its own, as the quick access panel does. It asks here for
//! what it shows: the entries of any place and any search, the times of the
//! entries, their earlier versions, and which vaults FerrisPass knows. No
//! function here changes the state.
//!
//! [`AppState::open_vault`] lends the open vault out rather than copying it.
//! A copy of an entry holds the values of its protected fields in plain
//! text; with references there is no second copy to wipe.

use super::*;
use crate::app::editor::EditSession;
use crate::app::health::has_a_password_to_estimate;
use crate::keepass::{
    EntryFile, EntryTimes, EntryVersions, Guess, HistorySeen, VersionPart, WholeVersion,
};

/// Which vault something was read from, and in which state. Two equal ids
/// mean that nothing in the vault changed in between. It says nothing about
/// which entries were used, which is not part of the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotId {
    /// The time the vault was unlocked. Another vault, and the same one
    /// after a lock, is another session, whatever its generation says.
    session: Option<VaultSessionId>,
    generation: u64,
}

impl SnapshotId {
    /// Whether both were read from the same vault since it was unlocked.
    pub fn same_session(self, other: SnapshotId) -> bool {
        self.session == other.session
    }

    /// The vault it was read from, whatever its state.
    pub fn session(self) -> VaultSession {
        VaultSession(self.session)
    }
}

/// One vault for as long as it is unlocked. Two files can hold the same
/// entries under the same ids, a copy above all, so an id says which entry
/// is meant only together with this. The default is no vault at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VaultSession(pub(super) Option<VaultSessionId>);

impl VaultSession {
    /// The one that `editor` was opened on.
    pub fn of(editor: &EditSession) -> Self {
        Self(Some(editor.vault()))
    }
}

/// The vault that is open, to read from.
#[derive(Clone, Copy)]
pub struct OpenVault<'a> {
    id: SnapshotId,
    path: &'a Path,
    document: &'a VaultDocument,
    last_used: &'a HashMap<String, DateTime<Local>>,
}

impl<'a> OpenVault<'a> {
    pub fn id(&self) -> SnapshotId {
        self.id
    }

    pub fn path(&self) -> &'a Path {
        self.path
    }

    pub fn snapshot(&self) -> &'a VaultSnapshot {
        self.document.snapshot()
    }

    /// Whether the settings of the vault say that nothing goes to the trash.
    pub fn trash_is_off(&self) -> bool {
        self.document.trash_is_off()
    }

    /// How long a one-time code of this entry holds, and `None` for one
    /// without a code that can be made.
    pub fn code_period(&self, entry_id: &str) -> Option<Duration> {
        self.document.code_period(entry_id)
    }

    /// How hard the password of `entry` is to guess, unless it has none to
    /// estimate. "Security" goes by the same rules.
    pub fn guess(&self, entry: &VaultEntry) -> Option<Guess> {
        self.document.guess(&entry.id, |password| {
            has_a_password_to_estimate(entry, password)
        })
    }

    /// The entries of `place`, or what `query` finds when it has words, in
    /// the order of the ranking. A search looks through the whole
    /// vault whatever the place is.
    pub fn entries_in<'b>(&self, place: &LibrarySelection, query: &'b str) -> Vec<&'b VaultEntry>
    where
        'a: 'b,
    {
        entries_of(self.document, place, query, self.last_used)
    }

    /// The times of every entry, deleted ones included, by id.
    pub fn entry_times(&self) -> HashMap<String, EntryTimes> {
        self.document.entry_times()
    }

    /// The names of the first `most` files of an entry or of one of its
    /// earlier versions, by the alphabet, and how many files there are. See
    /// [`VaultDocument::name_files`].
    pub fn name_files(
        &self,
        entry_id: &str,
        version: Option<usize>,
        most: usize,
        each: impl FnMut(&str, bool),
    ) -> usize {
        self.document.name_files(entry_id, version, most, each)
    }

    /// The first `most` earlier versions of an entry, newest first and
    /// without any of their values.
    pub fn versions(&self, entry_id: &str, most: usize) -> Option<EntryVersions> {
        self.document.versions(entry_id, most)
    }

    /// One of them, by the number the list gave it.
    pub fn version(&self, entry_id: &str, number: usize) -> Option<WholeVersion> {
        self.document.version(entry_id, number)
    }

    /// Whether the entry has an edit that is not in the file yet.
    pub fn has_unsaved_edit(&self, entry_id: &str) -> bool {
        self.document.has_unsaved_edit(entry_id)
    }

    /// When a value of this entry was last copied or used since the vault
    /// was unlocked.
    pub fn last_used(&self, entry_id: &str) -> Option<DateTime<Local>> {
        self.last_used.get(entry_id).copied()
    }

    /// A number that is another one once any entry was used since. The latest
    /// time does not say that: two uses can have the same one, and a clock
    /// that was set back gives an earlier one.
    pub fn use_mark(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        // Added up, because a map has no order.
        self.last_used.iter().fold(0, |mark, used| {
            let mut hasher = DefaultHasher::new();
            used.hash(&mut hasher);
            mark.wrapping_add(hasher.finish())
        })
    }
}

/// How far a vault is from being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultStanding {
    /// The one the window shows and searches.
    Shown,
    /// Unlocked and set aside. Its entries are neither shown nor searched.
    Unlocked,
    Locked,
}

/// A vault FerrisPass knows: an unlocked one, or one it opened before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownVault {
    pub path: PathBuf,
    pub standing: VaultStanding,
    /// It is open, and its sync waits for somebody to sign in again.
    pub signed_out: bool,
    /// It is open, and somebody has to decide which of two versions stays.
    pub decides: bool,
    /// Others get to it as well, see [`AppState::others_get_to_it`].
    pub shared: bool,
}

impl AppState {
    /// The open vault, or `None` while none is.
    pub fn open_vault(&self) -> Option<OpenVault<'_>> {
        let VaultStatus::Open {
            path,
            document,
            last_used,
            ..
        } = &self.vault
        else {
            return None;
        };
        Some(OpenVault {
            id: SnapshotId {
                session: self.active_vault_session_id,
                generation: document.generation(),
            },
            path,
            document,
            last_used,
        })
    }

    /// The production systems somebody has said yes to. The models of both
    /// windows keep it, and what one of them adds counts in the other.
    pub fn confirmed(&self) -> Confirmed {
        self.confirmed.clone()
    }

    /// Every vault FerrisPass knows, the unlocked ones first. A vault that
    /// was opened before and is not unlocked now counts as locked.
    pub fn known_vaults(&self) -> Vec<KnownVault> {
        let shown = self.open_vault().map(|vault| vault.path().to_path_buf());
        let unlocked = self.unlocked_paths();
        let locked: Vec<PathBuf> = self
            .recents
            .iter()
            .map(|recent| &recent.path)
            .filter(|path| !unlocked.contains(path))
            .cloned()
            .collect();
        let standing = |path: &PathBuf| match &shown {
            Some(shown) if shown == path => VaultStanding::Shown,
            _ => VaultStanding::Unlocked,
        };
        unlocked
            .into_iter()
            .map(|path| KnownVault {
                standing: standing(&path),
                signed_out: matches!(self.sync_status_for(&path), Some(SyncStatus::Reconnect)),
                decides: self.has_to_decide(&path),
                shared: self.others_get_to_it(&path),
                path,
            })
            .chain(locked.into_iter().map(|path| KnownVault {
                standing: VaultStanding::Locked,
                signed_out: false,
                decides: false,
                shared: self.others_get_to_it(&path),
                path,
            }))
            .collect()
    }

    /// The value an earlier version has in one of its fields, for a button
    /// somebody pressed. `seen` is the state of the vault the number is from.
    /// Once the vault has changed since then the answer is `None`: an edit or
    /// a sync puts a new version on top, and the same number would hand out
    /// another value than the one that was pointed at.
    pub fn version_secret(
        &self,
        entry_id: &str,
        number: usize,
        part: VersionPart<&str>,
        seen: SnapshotId,
    ) -> Option<Zeroizing<String>> {
        let vault = self.open_vault()?;
        if vault.id != seen {
            return None;
        }
        vault.document.version_secret(entry_id, number, part)
    }

    /// One file, for the button that saves it, by what the button was drawn
    /// with. `None` once that is another file, which `is_it` says by the name.
    /// See [`VaultDocument::file`].
    pub fn file(
        &self,
        entry_id: &str,
        version: Option<(usize, HistorySeen)>,
        at: usize,
        is_it: impl FnOnce(&str) -> bool,
    ) -> Option<EntryFile> {
        let vault = self.open_vault()?;
        vault.document.file(entry_id, version, at, is_it)
    }
}

/// The entries of `place`, or what `query` finds, lent out of the snapshot.
///
/// A folder has everything below it: the number beside it in the sidebar
/// counts all of that too. The trash has the whole of its subtree, since a
/// folder that was deleted takes its entries one level deeper. No other place
/// and no search shows what is in the trash.
fn entries_of<'a>(
    document: &'a VaultDocument,
    place: &LibrarySelection,
    query: &'a str,
    last_used: &'a HashMap<String, DateTime<Local>>,
) -> Vec<&'a VaultEntry> {
    let query = query.trim();
    let snapshot = document.snapshot();
    if !query.is_empty() {
        use crate::app::search::rank::{RankInput, rank};
        let input = RankInput {
            texts: Some(document.search_texts()),
            ..RankInput::new(snapshot, query, last_used)
        };
        return rank(input).into_iter().map(|ranked| ranked.entry).collect();
    }
    match place {
        LibrarySelection::Group(id) => snapshot
            .find_group(id)
            .unwrap_or(&snapshot.root)
            .live_entries_recursive(),
        LibrarySelection::AllItems => snapshot.live_entries(),
        LibrarySelection::Favorites => snapshot.entries_starred(),
        LibrarySelection::RecentlyUsed => {
            let mut entries: Vec<&VaultEntry> = snapshot
                .live_entries()
                .into_iter()
                .filter(|entry| last_used.contains_key(&entry.id))
                .collect();
            entries.sort_by_key(|entry| std::cmp::Reverse(last_used.get(&entry.id)));
            entries
        }
        LibrarySelection::Trash => snapshot.trashed_entries(),
        LibrarySelection::Tag(name) => snapshot.entries_with_tag(name),
        LibrarySelection::TotpEnabled => snapshot.entries_with_otp(),
    }
}
