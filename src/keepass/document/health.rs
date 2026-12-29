//! What the page "Security" reads of a vault, and the one thing it writes.
//!
//! Everything here is lent out of the vault. A password is handed on as a
//! reference, so comparing two thousand of them makes no copy that somebody
//! has to wipe. The one copy there is, for the estimate in the background, is
//! wiped when it is dropped. Nothing with a password in it has a `Debug`.

use std::collections::HashMap;
use std::sync::{Arc, Weak};

use chrono::{DateTime, NaiveDateTime, Utc};
use keepass::db::{Entry, EntryId, EntryRef};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{MutationError, VaultDocument, history_cap, next_change_time, parse_otp_value};
use crate::domain::{Strength, VaultEntry};
use crate::keepass::history::archive;

/// How much of a password the estimate looks at. zxcvbn stops there by
/// itself, so no more than that is copied for it.
const ESTIMATED_CHARS: usize = 100;

/// One entry outside the Trash, as the vault holds it.
pub struct HeldEntry<'a> {
    pub entry: &'a VaultEntry,
    held: EntryRef<'a>,
    generation: u64,
    strengths: &'a Strengths,
}

/// What the estimates said about the passwords of a vault. It is a part of the
/// document, so it is gone with it, and with it goes [`Self::vault`].
#[derive(Default)]
pub(super) struct Strengths {
    by_entry: HashMap<EntryId, (PasswordStamp, Strength)>,
    /// Nobody else holds one. A copy of a password on its way to the estimate
    /// can tell by it whether its vault is still there.
    vault: Arc<()>,
}

impl Strengths {
    /// For an entry with a new password, or without one from now on. Nothing is
    /// known about that.
    pub(super) fn forget(&mut self, entry: EntryId) {
        self.by_entry.remove(&entry);
    }
}

/// What is known about how strong a password is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KnownStrength {
    Known(Strength),
    /// The entry changed after the estimate, and the password may be another
    /// one now.
    BeforeAChange(Strength),
}

/// By which a password is taken for the one that was estimated before: the
/// entry was not changed since, and the password is as long. An entry that
/// says nothing about its last change counts as changed whenever the vault is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PasswordStamp {
    changed_at: Option<NaiveDateTime>,
    vault: Option<u64>,
    length: usize,
}

impl PasswordStamp {
    fn of(entry: &Entry, password: &str, generation: u64) -> Self {
        let changed_at = entry.times.last_modification;
        Self {
            changed_at,
            vault: changed_at.is_none().then_some(generation),
            length: password.len(),
        }
    }
}

impl HeldEntry<'_> {
    pub fn id(&self) -> EntryId {
        self.held.id()
    }

    /// The password this entry holds itself. `None` for an empty one and for
    /// a reference to the password of another entry, which is counted there.
    pub fn password(&self) -> Option<&str> {
        own_password(&self.held)
    }

    /// Whether the entry makes the same one-time codes as `key`. The name in a
    /// link and the way it is written make no difference.
    pub fn makes_the_codes_of(&self, key: &str) -> bool {
        let without_name = |key: &str| {
            let mut key = parse_otp_value(key)?;
            key.label.clear();
            key.issuer = None;
            Some(key)
        };
        let own = self.held.get_raw_otp_value().and_then(without_name);
        own.is_some() && own == without_name(key)
    }

    /// `None` while its password was never estimated.
    pub fn strength(&self) -> Option<KnownStrength> {
        let now = PasswordStamp::of(&self.held, self.password()?, self.generation);
        let (stamp, strength) = self.strengths.by_entry.get(&self.id())?;
        Some(if *stamp == now {
            KnownStrength::Known(*strength)
        } else {
            KnownStrength::BeforeAChange(*strength)
        })
    }

    /// Only for an entry that is set to expire. KeePass programs write some
    /// date into every entry and say in a second field whether it counts.
    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        let times = &self.held.times;
        let counts = times.expires == Some(true);
        times.expiry.filter(|_| counts).map(|at| at.and_utc())
    }

    /// The entry says that it is to be left out of checks like this one:
    /// `QualityCheck` of KDBX 4.1, which KeePass calls the quality estimation
    /// and KeePassXC "Exclude from database reports".
    pub fn left_out(&self) -> bool {
        self.held.quality_check == Some(false)
    }
}

/// What the estimate gets to see of a password: a copy that is wiped when it
/// is dropped.
pub struct PasswordToEstimate {
    part: Zeroizing<String>,
    vault: Weak<()>,
}

impl PasswordToEstimate {
    fn new(password: &str, vault: &Arc<()>) -> Self {
        let end = password
            .char_indices()
            .nth(ESTIMATED_CHARS)
            .map_or(password.len(), |(at, _)| at);
        // The buffer has its size from the start. One that grows leaves
        // pieces of the password behind.
        let mut part = Zeroizing::new(String::with_capacity(end));
        part.push_str(&password[..end]);
        Self {
            part,
            vault: Arc::downgrade(vault),
        }
    }

    /// Whether its vault is still in memory. After that nobody may have a
    /// copy either.
    pub fn vault_is_open(&self) -> bool {
        self.vault.strong_count() > 0
    }

    /// How hard it is to guess, by the estimate the details of an entry show.
    pub fn strength(&self) -> Strength {
        strength_of_score(score(&self.part))
    }
}

/// How hard a password is to guess, in the three steps that the page of an
/// entry and the form say. "Security" names the ones that are
/// [`Guess::Easy`], by the same estimate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Guess {
    Easy,
    /// It holds for now, and a longer one would hold for good.
    CouldBeHarder,
    Hard,
}

impl Guess {
    /// Only the password itself counts, and not what else is in the entry. A
    /// form that knew more than "Security" would say something else about the
    /// same password.
    pub fn of(password: &str) -> Self {
        let end = password.char_indices().nth(ESTIMATED_CHARS);
        let part = end.map_or(password, |(at, _)| &password[..at]);
        match score(part) {
            0..=2 => Self::Easy,
            3 => Self::CouldBeHarder,
            _ => Self::Hard,
        }
    }
}

fn score(password: &str) -> u8 {
    zxcvbn::zxcvbn(password, &[]).score() as u8
}

/// zxcvbn's score, 0 to 4, in the words of the app.
pub(super) fn strength_of_score(score: u8) -> Strength {
    match score {
        0 | 1 => Strength::Weak,
        2 => Strength::Fair,
        _ => Strength::Strong,
    }
}

/// A password an entry has or had, and since when. A time that is missing in
/// the file is missing here.
#[derive(Clone, Copy)]
pub struct PasswordState<'a> {
    pub since: Option<DateTime<Utc>>,
    /// Empty while the entry had none.
    pub password: &'a str,
}

/// An entry with the versions of it the file keeps, one in the Trash as well.
pub struct EntryPast<'a> {
    /// `None` for an entry in the Trash.
    pub entry: Option<&'a VaultEntry>,
    held: EntryRef<'a>,
}

impl EntryPast<'_> {
    pub fn created_at(&self) -> Option<DateTime<Utc>> {
        self.held.times.creation.map(|at| at.and_utc())
    }

    /// `None` as in [`HeldEntry::password`].
    pub fn password(&self) -> Option<&str> {
        own_password(&self.held)
    }

    pub fn now(&self) -> PasswordState<'_> {
        state(&self.held)
    }

    /// In the order of the file, which says nothing: programs put a new
    /// version at different ends.
    pub fn earlier(&self) -> impl Iterator<Item = PasswordState<'_>> {
        self.held
            .history
            .iter()
            .flat_map(|history| history.get_entries())
            .map(state)
    }
}

fn state(entry: &Entry) -> PasswordState<'_> {
    PasswordState {
        since: entry.times.last_modification.map(|at| at.and_utc()),
        password: entry.get_password().unwrap_or_default(),
    }
}

/// Whether a password is a reference to one that stands elsewhere,
/// `{REF:P@I:...}`.
pub fn is_reference(password: &str) -> bool {
    let mut parts = password.as_bytes().windows(5);
    parts.any(|part| part.eq_ignore_ascii_case(b"{REF:"))
}

fn own_password(entry: &Entry) -> Option<&str> {
    entry
        .get_password()
        .filter(|password| !password.is_empty() && !is_reference(password))
}

fn entry_id(id: &str) -> Option<EntryId> {
    Uuid::parse_str(id).ok().map(EntryId::from_uuid)
}

impl VaultDocument {
    /// Every entry outside the Trash, in the order of the folders.
    pub fn held_entries(&self) -> Vec<HeldEntry<'_>> {
        let entries = self.snapshot.live_entries().into_iter();
        entries
            .filter_map(|entry| {
                let held = self.database.entry(entry_id(&entry.id)?)?;
                Some(HeldEntry {
                    entry,
                    held,
                    generation: self.generation,
                    strengths: &self.strengths,
                })
            })
            .collect()
    }

    /// The password of an entry for the estimate, with its stamp.
    pub fn password_to_estimate(&self, id: EntryId) -> Option<(PasswordStamp, PasswordToEstimate)> {
        let held = self.database.entry(id)?;
        let password = own_password(&held)?;
        Some((
            PasswordStamp::of(&held, password, self.generation),
            PasswordToEstimate::new(password, &self.strengths.vault),
        ))
    }

    /// How hard the password of an entry is to guess. `None` for an entry that
    /// holds none itself or is left out of checks like this one, and for a
    /// password that `counts` says no to.
    pub fn guess(&self, entry: &str, counts: impl FnOnce(&str) -> bool) -> Option<Guess> {
        let held = self.database.entry(entry_id(entry)?)?;
        let password = own_password(&held).filter(|password| counts(password))?;
        (held.quality_check != Some(false)).then(|| Guess::of(password))
    }

    /// Remembers what an estimate said, until the entry changes. One that
    /// comes too late, for a password from before a change, is dropped.
    pub fn keep_strength(&mut self, id: EntryId, stamp: PasswordStamp, strength: Strength) {
        if self.password_stamp(id) == Some(stamp) {
            self.strengths.by_entry.insert(id, (stamp, strength));
        }
    }

    /// Forgets the estimates of entries without a password by now.
    pub fn tidy_strengths(&mut self) {
        let database = &self.database;
        let has_one = |id: &EntryId| {
            let held = database.entry(*id);
            held.is_some_and(|held| own_password(&held).is_some())
        };
        self.strengths.by_entry.retain(|id, _| has_one(id));
    }

    /// Forgets all of them, for a lock that has to keep the document until it
    /// is saved.
    pub fn forget_strengths(&mut self) {
        self.strengths = Strengths::default();
    }

    /// How many estimates are remembered.
    #[cfg(test)]
    pub(crate) fn strengths_kept(&self) -> usize {
        self.strengths.by_entry.len()
    }

    /// Every entry with its earlier versions, those in the Trash included.
    pub fn entry_pasts(&self) -> Vec<EntryPast<'_>> {
        let entries = self.snapshot.entries_recursive().into_iter();
        entries
            .filter_map(|entry| {
                let held = self.database.entry(entry_id(&entry.id)?)?;
                let entry = (!entry.in_recycle_bin).then_some(entry);
                Some(EntryPast { entry, held })
            })
            .collect()
    }

    /// When the password or key file of the vault was last changed, as far as
    /// the file says.
    pub fn master_key_changed_at(&self) -> Option<DateTime<Utc>> {
        self.database.meta.master_key_changed.map(|at| at.and_utc())
    }

    /// Whether the vault keeps an earlier version when an entry changes, by
    /// both of its limits: how many, and how large all of them may be.
    pub fn keeps_versions(&self) -> bool {
        history_cap(&self.database) != Some(0) && self.database.meta.history_max_size != Some(0)
    }

    /// Leaves an entry out of checks like this one, in KeePass and KeePassXC
    /// too, or takes it in again. Says whether that changed anything.
    pub fn set_left_out(&mut self, entry: &str, left_out: bool) -> Result<bool, MutationError> {
        let id = entry_id(entry).ok_or(MutationError::EntryNotFound)?;
        let held = self.database.entry(id);
        let held = held.ok_or(MutationError::EntryNotFound)?;
        if (held.quality_check == Some(false)) == left_out {
            return Ok(false);
        }
        let known = self.password_stamp(id);
        let mut entry = self
            .database
            .entry_mut(id)
            .ok_or(MutationError::EntryNotFound)?;
        let changed_at = next_change_time([entry.times.last_modification]);
        archive(&mut entry);
        // Taking the entry in again is the default, and the default is not
        // written.
        entry.quality_check = left_out.then_some(false);
        entry.times.last_modification = Some(changed_at);
        self.refresh_snapshot();
        // The password is the same, so its estimate still holds.
        if let (Some(before), Some(now)) = (known, self.password_stamp(id))
            && let Some((stamp, _)) = self.strengths.by_entry.get_mut(&id)
            && *stamp == before
        {
            *stamp = now;
        }
        Ok(true)
    }

    fn password_stamp(&self, id: EntryId) -> Option<PasswordStamp> {
        let held = self.database.entry(id)?;
        let password = own_password(&held)?;
        Some(PasswordStamp::of(&held, password, self.generation))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::{EditOutcome, EntryDraft, KeePassRepository};
    use keepass::Database;
    use keepass::db::fields;

    fn document(database: Database) -> VaultDocument {
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        VaultDocument::new(database, snapshot, "pw".into(), None)
    }

    fn with_password(password: &str) -> (VaultDocument, String) {
        let mut database = Database::new();
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "One");
        entry.set_protected(fields::PASSWORD, password);
        let id = entry.id().to_string();
        (document(database), id)
    }

    #[test]
    fn a_reference_is_not_a_password_of_the_entry() {
        for (what, password, own) in [
            ("a word", "a word", true),
            ("nothing", "", false),
            (
                "a reference",
                "{REF:P@I:46C9B1FFBD4ABC4BBB260C6190BAD20C}",
                false,
            ),
            (
                "one in small letters",
                "{ref:p@i:46C9B1FFBD4ABC4BBB260C6190BAD20C}",
                false,
            ),
            ("the beginning of one", "{REF", true),
        ] {
            let (document, _) = with_password(password);
            let held = &document.held_entries()[0];
            assert_eq!(held.password().is_some(), own, "{what}");
            let to_estimate = document.password_to_estimate(held.id());
            assert_eq!(to_estimate.is_some(), own, "{what}");
        }
    }

    /// The copy for the estimate is as long as what the estimate reads, and
    /// the answer is the same as for the whole password.
    #[test]
    fn the_estimate_gets_no_more_of_a_password_than_it_reads() {
        let long = "ü7".repeat(200_000);
        let part = PasswordToEstimate::new(&long, &Arc::new(())).part;
        assert_eq!(part.chars().count(), ESTIMATED_CHARS);
        assert_eq!(part.capacity(), part.len(), "nothing was reallocated");
        for (what, password) in [
            ("digits", "12345"),
            ("a word", "sommer2024"),
            ("random signs", "kGx7#pQ!v2Lm9"),
            ("a long one", &long),
        ] {
            let (document, _) = with_password(password);
            let held = document.held_entries()[0].id();
            let (_, part) = document.password_to_estimate(held).expect("one");
            let whole = zxcvbn::zxcvbn(password, &[]).score() as u8;
            assert_eq!(part.strength(), strength_of_score(whole), "{what}");
        }
    }

    #[test]
    fn a_date_counts_only_for_an_entry_that_is_set_to_expire() {
        let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).expect("a day");
        let at = day.and_hms_opt(9, 0, 0).expect("a time");
        for (expires, counts) in [(None, false), (Some(false), false), (Some(true), true)] {
            let (mut document, _) = with_password("a word");
            document.database.foreach_entry_mut(|mut entry| {
                entry.times.expiry = Some(at);
                entry.times.expires = expires;
            });
            let expires_at = document.held_entries()[0].expires_at();
            assert_eq!(expires_at, counts.then(|| at.and_utc()));
        }
    }

    /// Written and read again, so that it is the file that keeps it.
    #[test]
    fn leaving_an_entry_out_is_in_the_file_and_can_be_taken_back() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("one.kdbx");
        let (mut document, id) = with_password("a word");
        let changed_at = |document: &VaultDocument| document.entry_pasts()[0].now().since;
        let before = changed_at(&document);
        assert!(!document.held_entries()[0].left_out());
        assert!(document.set_left_out(&id, true).expect("left out"));
        let marked = document.generation();
        assert!(!document.set_left_out(&id, true).expect("the same again"));
        assert_eq!(document.generation(), marked);
        assert!(document.held_entries()[0].left_out());
        assert!(changed_at(&document) > before);
        let past = &document.entry_pasts()[0];
        assert_eq!(past.earlier().count(), 1, "one step, one earlier version");

        let mut key = keepass::DatabaseKey::new();
        key = key.with_password("pw");
        let mut file = std::fs::File::create(&path).expect("a file");
        document.database.save(&mut file, key).expect("saved");
        let mut read = KeePassRepository::open_with_password(&path, "pw").expect("read again");
        assert!(read.held_entries()[0].left_out());
        assert!(read.set_left_out(&id, false).expect("taken in"));
        assert!(!read.held_entries()[0].left_out());
        assert!(read.set_left_out("no such entry", true).is_err());
    }

    #[test]
    fn a_stamp_is_another_one_after_a_change() {
        let (mut document, id) = with_password("a word");
        let stamp = |document: &VaultDocument| {
            let id = document.held_entries()[0].id();
            document.password_stamp(id)
        };
        let first = stamp(&document);
        document.toggle_starred(&id).expect("changed");
        let second = stamp(&document);
        assert!(first != second);
        document.refresh_snapshot();
        assert!(stamp(&document) == second, "the entry was not changed");
        // Without a time any change of the vault may have been one of it.
        let forget = |document: &mut VaultDocument| {
            document.database.foreach_entry_mut(|mut entry| {
                entry.times.last_modification = None;
            });
        };
        forget(&mut document);
        let third = stamp(&document);
        assert!(stamp(&document) == third);
        document.refresh_snapshot();
        forget(&mut document);
        assert!(stamp(&document) != third);
    }

    /// Nothing is kept about a password the entry does not have any more, also
    /// when it has no other one now.
    #[test]
    fn a_change_of_the_password_forgets_its_estimate() {
        let kept_after = |change: fn(&mut EntryDraft)| {
            let (mut document, id) = with_password("a word");
            let held = document.held_entries()[0].id();
            let (stamp, password) = document.password_to_estimate(held).expect("one");
            document.keep_strength(held, stamp, password.strength());
            assert_eq!(document.strengths_kept(), 1);
            document.change_entry(&id, change).expect("changed");
            document.strengths_kept()
        };
        assert_eq!(kept_after(|mine| mine.notes = "a note".into()), 1);
        let another = |mine: &mut EntryDraft| mine.password = "another".to_string().into();
        assert_eq!(kept_after(another), 0);
        assert_eq!(kept_after(|mine| mine.password = String::new().into()), 0);
    }

    #[test]
    fn a_save_says_whether_it_brought_another_password() {
        let save = |change: fn(&mut EntryDraft)| {
            let (mut document, id) = with_password("a word");
            let opened = document.open_entry(&id).expect("the entry");
            let mut mine = opened.fields().clone();
            change(&mut mine);
            match document.save_edit(&opened, &mine, None, None) {
                Ok(EditOutcome::Done(done)) => done.new_password,
                other => panic!("saved: {other:?}"),
            }
        };
        assert!(save(|mine| mine.password = "another".to_string().into()));
        assert!(!save(|mine| mine.notes = "a note".into()));
        assert!(!save(|mine| mine.password = String::new().into()));
        assert!(!save(|_| {}));
    }
}
