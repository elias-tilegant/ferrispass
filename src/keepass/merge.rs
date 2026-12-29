//! Pure-data diff and merge over two keepass `Database`s, used by the
//! sync conflict resolution flow. No GPUI dependencies - fully unit-testable.
//!
//! Fidelity policy:
//! - Diffing compares every entry field as a `Value<String>`, so field
//!   presence, OTP values, arbitrary custom fields, and protected/unprotected
//!   bits all participate in conflict detection.
//! - Applying choices delegates the structural merge to `Database::merge`.
//!   That preserves UUIDs, group placement and additions, tombstone-driven
//!   deletions, entry history, and the complete field map.
//! - The last version both copies had decides before any time does: who knew
//!   the other version wins, and what only one side has changed stays (see
//!   `common` and `decide`). Two new secrets are asked about, and so is an
//!   entry one side has changed and the other has deleted (see `deleted`).
//! - An answer counts for what was asked and nothing else. Both versions are
//!   retained in the history before the database merge runs.
//! - The keepass fork carries attachments and custom icons over with the
//!   entries that name them and gives them numbers of their own in the merged
//!   vault. Two copies use the same number for different files, so nothing
//!   outside of the merge may hold on to one.
//! - Passwords are compared in cleartext (necessarily - both sides are
//!   already decrypted) but the displayed `FieldDiff.local`/`.remote` for
//!   the Password row is redacted to `"••• (N characters)"` so the conflict
//!   screen is screen-sharing-safe.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt,
    ops::Not,
};

use chrono::NaiveDateTime;
use keepass::db::{
    AttachmentId, AutoType, Color, CustomDataItem, CustomDataValue, CustomIcon, CustomIconId,
    Database, EntryId, EntryRef, GroupId, GroupRef, Icon, MAX_GROUP_DEPTH, MemoryProtection,
    MergeWarning, Meta, Times, Value, fields,
};

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::domain::{ByName, CustomField};
use crate::keepass::document::{depth_of, group_is_within};
use crate::keepass::document::{history_cap, history_size_cap};
use crate::keepass::history;
use crate::keepass::limits::KdfCost;
use crate::keepass::repository::{STANDARD_FIELDS, collect_custom_fields, find_group_id};

pub(super) mod answered;
mod as_saved;
mod ask;
mod carry_out;
mod common;
mod decide;
pub(super) mod deleted;
#[cfg(test)]
mod measure;
mod parts;
pub mod question;
#[cfg(test)]
mod random;
mod rows;
#[cfg(test)]
mod rules;
mod trial;
mod unseen;
mod waiting;
pub(crate) mod words;

pub(crate) use as_saved::as_saved;
use decide::{Judge, Plan};
pub(crate) use parts::is_kept;
pub use question::{
    Answers, Both, Deletion, Difference, Kind, Known, Open, Question, Reason, Shown, Text, Thing,
    What, Which, Why,
};

pub use words::FieldName;
use words::Setting;

/// Value snapshot of an entry at the moment of diffing - owned, no borrows
/// of the source `Database`. Safe to keep around in UI state for as long as
/// the user is reviewing the conflict.
///
/// Carries the full set of entry fields the merge round-trips, not just the
/// five visible-in-UI ones. When the user picks "Remote" for a conflict, all
/// these fields get transplanted onto the local entry - partial transplants
/// were the source of a silent-data-loss bug pre-v0.2.1.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct EntryView {
    /// EntryId stringified to its UUID. Stable across diff/apply, and
    /// re-hydrated via `EntryId::from_uuid` when adding remote-only entries
    /// to the merged DB so cross-client sync keeps the same identity.
    pub id: String,
    pub title: String,
    pub username: String,
    /// Cleartext, and wiped when the view is dropped. A conflict report holds
    /// two of these per diverged entry for as long as the question is open, so
    /// leaving the buffer behind for the allocator to hand out was the one
    /// long-lived copy of the password outside the database itself.
    pub password: Zeroizing<String>,
    pub url: String,
    pub notes: String,
    pub modified: Option<NaiveDateTime>,
    /// User-assigned tags. Surfaced as a `FieldDiff` row in the conflict UI.
    pub tags: Vec<String>,
    /// Plugin / metadata key-value pairs attached to the entry by other
    /// KeePass clients (e.g. KeePassXC stores favorite-marker hashes here).
    /// Silently preserved across merges; not surfaced as a diff row.
    pub custom_data: HashMap<String, CustomDataItem>,
    /// Non-standard string fields ("Additional attributes" in KeePassXC),
    /// e.g. our `SAP_CONN`. Pre-fix `populate_from_view` only replayed
    /// the six standard fields, so picking Remote silently wiped these
    /// off the local entry. Carried through here so the conflict-pick
    /// path round-trips them faithfully.
    pub custom_fields: Vec<CustomField>,
    pub autotype: Option<AutoType>,
    pub foreground_color: Option<Color>,
    pub background_color: Option<Color>,
    pub override_url: Option<String>,
}

/// Same rule as `EntryDraft::password`: a conflict report holds two of these
/// per diverged entry for as long as the question is open.
const _: fn(&EntryView) = |view| {
    fn wipes_on_drop(_: &Zeroizing<String>) {}
    wipes_on_drop(&view.password);
};

impl fmt::Debug for EntryView {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EntryView")
            .field("id", &self.id)
            .field("modified", &self.modified)
            .field("has_username", &!self.username.is_empty())
            .field("has_password", &!self.password.is_empty())
            .field("has_url", &!self.url.is_empty())
            .field("has_notes", &!self.notes.is_empty())
            .field("tag_count", &self.tags.len())
            .field("custom_data_count", &self.custom_data.len())
            .field("custom_field_count", &self.custom_fields.len())
            .field("has_autotype", &self.autotype.is_some())
            .field("has_override_url", &self.override_url.is_some())
            .finish()
    }
}

/// Internal fidelity snapshot. `EntryView` stays a UI-oriented, stable public
/// shape; the raw map is retained privately so diffing does not collapse a
/// missing field into an empty value or discard its protection bit.
struct EntrySnapshot {
    view: EntryView,
    fields: HashMap<String, Value<String>>,
    attachments: Vec<AttachmentFingerprint>,
    icon: IconShown<'static>,
    quality_check: Option<bool>,
    /// Only a date in force. One that is not says nothing, here as everywhere.
    expiry: Option<NaiveDateTime>,
}

#[derive(Clone, PartialEq, Eq)]
struct AttachmentFingerprint {
    name: String,
    protected: bool,
    data: Vec<u8>,
}

/// One field's local-vs-remote comparison. `local` and `remote` are the
/// strings the UI should render directly - for the Password row those are
/// pre-redacted; for the rest they're the cleartext field values.
#[derive(Clone, PartialEq, Eq)]
pub struct FieldDiff {
    /// Set when the two sides differ and their rendered values were equal, so
    /// the row had to name the sides to tell them apart. A renderer that
    /// builds its own text for this row, as one has to for passwords,
    /// has to do the same or it shows one string for two different values.
    pub sides_read_alike: bool,
    pub label: FieldName,
    pub local: String,
    pub remote: String,
    pub differs: bool,
}

impl fmt::Debug for FieldDiff {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FieldDiff")
            .field("label", &self.label.in_english())
            .field("local_present", &!self.local.is_empty())
            .field("remote_present", &!self.remote.is_empty())
            .field("differs", &self.differs)
            .finish()
    }
}

/// One entry's worth of conflict. Carries enough to render the side-by-side
/// columns and to apply the user's pick later without re-running diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryConflict {
    pub id: String,
    pub local: EntryView,
    pub remote: EntryView,
    pub fields: Vec<FieldDiff>,
}

/// A group whose user-authored content diverged in a way no timestamp can
/// settle: both sides carry the same modification time, one carries none, or
/// one carries a time nobody could have written yet.
///
/// Groups have no last-write-wins path of their own. The fork merges them by
/// timestamp, which is exactly what a tie or a forged future date defeats, so
/// these have to reach the user the same way entry conflicts do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupConflict {
    pub id: String,
    /// The local name, which is what the row is labelled with.
    pub name: String,
    /// Ancestor names, root first. Two groups can share a name, and the user
    /// has to know which one they are deciding about.
    pub path: Vec<String>,
    pub fields: Vec<FieldDiff>,
}

/// The database's own settings, when the two copies disagree and no change
/// time can rank them.
///
/// There is one of these per merge, not one per object, so it has no id. Like
/// a group it has no history to fall back on: whichever side is not chosen is
/// gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataConflict {
    pub fields: Vec<FieldDiff>,
}

/// The user's choices, by kind.
///
/// Two maps rather than one: entry and group ids are independent id spaces,
/// and a lookup for one must never be answered by the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resolutions {
    pub entries: HashMap<String, Side>,
    pub groups: HashMap<String, Side>,
    pub metadata: Option<Side>,
}

impl Resolutions {
    pub fn for_entries(entries: HashMap<String, Side>) -> Self {
        Self {
            entries,
            groups: HashMap::new(),
            metadata: None,
        }
    }

    /// The same as answers. The one side for the settings counts for each of
    /// them. What was changed on one side and deleted for good on the other is
    /// kept, because nothing that works with picks can ask about it. A pick
    /// that is missing stays missing.
    pub fn answers(&self, report: &ConflictReport) -> Answers {
        let mut answers = Answers::default();
        for question in report.questions() {
            let picked = || match &question.thing {
                Thing::Entry(id) => self.entries.get(&id.to_string()).copied(),
                Thing::Folder(id) => self.groups.get(&id.to_string()).copied(),
                Thing::Setting(_) => self.metadata,
            };
            if let Some(side) = question.who_has_it() {
                answers.settle(question.thing.clone(), side);
            } else if let Some(side) = picked() {
                answers.give(question.thing.clone(), side);
            }
        }
        answers
    }
}

/// One entry that diverged but was auto-resolved by `last_modification`
/// timestamp - the side with the strictly newer timestamp wins, no UI
/// prompt. `apply_picks` replays these alongside the user's manual picks
/// so the merged DB picks up the winner regardless of whether any other
/// entries raised a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutoResolved {
    pub id: String,
    pub winner: Side,
    /// Carried so `apply_picks` can transplant remote fields when
    /// `winner == Remote` without re-walking the remote DB.
    pub remote: EntryView,
}

/// The full picture of what two copies differ in. `conflicts` is the list
/// the user must resolve; `local_only` / `remote_only` / `auto_resolved`
/// are auto-merged.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ConflictReport {
    pub conflicts: Vec<EntryConflict>,
    pub local_only: Vec<EntryView>,
    pub remote_only: Vec<EntryView>,
    /// Entries that diverged on at least one visible field but where one
    /// side's `last_modification` is strictly newer - last-write-wins,
    /// applied silently.
    pub auto_resolved: Vec<AutoResolved>,
    /// Group topology/metadata, tombstones, or recycle-bin metadata differ,
    /// or an entry moved. Direction attribution is deliberately conservative:
    /// writing the merged result back may create a redundant remote version,
    /// but skipping it could strand a local deletion or empty-group change.
    pub structural_writeback_required: bool,
    /// Entries where one side's `last_modification` sits implausibly far in
    /// the future. Those become a question because nothing can be decided
    /// from a timestamp nobody could have written yet, and the user deserves
    /// to be told that rather than left wondering why a decision is needed.
    pub future_dated: Vec<String>,
    /// This copy holds entry history versions the remote does not, so the
    /// merged result has something to upload even when every current field
    /// already matches. Editing an entry and reverting it produces exactly
    /// that: the intermediate version exists only here.
    pub local_history_ahead: bool,
    /// The remote holds history versions this copy does not, so the merged
    /// result has something to write to disk even when no current field
    /// changed.
    pub remote_history_ahead: bool,
    /// Groups the user must decide, for the same reason entries reach
    /// `conflicts`: their content diverged and no timestamp can rank them.
    pub group_conflicts: Vec<GroupConflict>,
    /// The database's own settings, when they diverged and no change time can
    /// rank them. Set at most once per merge.
    pub metadata_conflict: Option<MetadataConflict>,
    /// Everything a person has to decide: entries by name, folders, settings.
    /// The three kinds of conflicts above are the same without the deletions,
    /// for the window up to 0.9 and the command line.
    pub questions: Vec<Question>,
    /// What was decided without asking, beyond what the times say.
    pub plan: Plan,
}

impl ConflictReport {
    pub fn questions(&self) -> &[Question] {
        &self.questions
    }

    /// Whether somebody has to answer something, or has answered it and the
    /// vault does not have that yet. Then it goes into the vault before
    /// anything is written that can fail.
    pub fn needs_the_window(&self) -> bool {
        !self.questions.is_empty() || self.plan.goes_by_answers
    }

    /// True when the diff produced nothing at all: no decision, no remote
    /// pull, no writeback. Production splits this into the two finer checks
    /// it actually needs (`conflicts.is_empty()` gates the question,
    /// [`Self::has_local_contribution`] gates the upload), so this stays a
    /// test predicate rather than a third, subtly different rule.
    #[cfg(test)]
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty()
            && self.group_conflicts.is_empty()
            && self.metadata_conflict.is_none()
            && self.remote_only.is_empty()
            && self.auto_resolved.is_empty()
            && !self.structural_writeback_required
            && !self.local_history_ahead
            && !self.remote_history_ahead
        // `local_only` doesn't dirty the merge: those entries are already in
        // the local DB we'll start the merge from.
    }

    /// True when this merge has something to ask.
    ///
    /// Both kinds count. An unanswered one of either kind stops the merge. A
    /// deletion is among the `questions` only, see [`Resolutions::answers`].
    pub fn needs_a_decision(&self) -> bool {
        !self.conflicts.is_empty()
            || !self.group_conflicts.is_empty()
            || self.metadata_conflict.is_some()
    }

    /// True when applying this report changes the *remote* - i.e. the local
    /// side contributes something the server doesn't already have. That's
    /// either entries only we hold (`local_only`) or a field divergence our
    /// side won (`auto_resolved` with `winner == Local`).
    ///
    /// When this is false the merge is a pure fast-forward (we only pulled
    /// remote-side changes), so the post-merge DB already matches the server
    /// and the caller can skip the upload - avoiding a redundant remote
    /// version for what is really just someone else's change landing here.
    pub fn has_local_contribution(&self) -> bool {
        self.structural_writeback_required
            || self.local_history_ahead
            || self.plan.sends_something()
            || !self.local_only.is_empty()
            || self
                .auto_resolved
                .iter()
                .any(|r| matches!(r.winner, Side::Local))
    }
}

/// Which side the user wants to keep for a given conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Local,
    Remote,
}

/// A merge was refused because it could not be completed without either data
/// loss or guessing. Callers should keep both original databases untouched and
/// surface the error as a sync conflict/failure.
#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error("custom icon {id} is referenced by the merged vault but its image is missing")]
    CustomIconUnrecoverable { id: String },
    #[error("cannot merge databases with different root group UUIDs")]
    DifferentRoots,
    #[error("{side:?} entry {id} referenced by the conflict report no longer exists")]
    EntryMissing { id: String, side: Side },
    #[error("keepass database merge failed: {0}")]
    DatabaseMerge(String),
    #[error("keepass database merge completed with unresolved warnings: {0}")]
    DatabaseMergeWarnings(String),
    #[error("{side:?} group {id} referenced by the conflict report no longer exists")]
    GroupMissing { id: String, side: Side },
    #[error("{} still to be decided", missing.len())]
    Unanswered { missing: Vec<Thing> },
}

/// [`compare`] with nothing known beyond the two files.
pub fn diff(local: &Database, remote: &Database) -> ConflictReport {
    compare(local, remote, &Known::default())
}

/// Build a `ConflictReport` between two unlocked databases.
pub fn compare(local: &Database, remote: &Database, known: &Known) -> ConflictReport {
    let report = side_by_side(local, remote, known);
    if known.waiting.is_empty() {
        return report;
    }
    waiting::hold_the_answers([local, remote], known, report, trial::copies)
}

fn side_by_side(local: &Database, remote: &Database, known: &Known) -> ConflictReport {
    let mut judge = Judge {
        known,
        contents: Default::default(),
        can_be_live: live_folders([local, remote]),
    };
    let [is_live_here, is_live_there] = [local, remote].map(|db| live_folders([db]));
    let mut plan = Plan::default();
    let mut questions = Vec::new();
    let mut conflicts = Vec::new();
    let mut auto_resolved = Vec::new();
    let mut future_dated = Vec::new();
    let mut local_only = Vec::new();
    for ours in local.iter_all_entries() {
        let live_here = is_live_here.contains(&ours.parent().id());
        let theirs = remote.entry(ours.id());
        let live_there = |theirs: &EntryRef<'_>| is_live_there.contains(&theirs.parent().id());
        if live_here && !theirs.as_ref().is_some_and(live_there) {
            local_only.push(entry_to_snapshot(&ours).view);
        }
        let Some(theirs) = theirs else { continue };
        let live = [live_here, live_there(&theirs)];
        let decided = judge.entry(&ours, &theirs, live);
        let id = ours.id().to_string();
        if live == [true; 2]
            && let Some(winner) = decided.winner()
        {
            auto_resolved.push(AutoResolved {
                id: id.clone(),
                winner,
                remote: entry_to_snapshot(&theirs).view,
            });
        }
        if let Some(question) = ask::about_entry(&ours, &theirs, &decided, &mut judge.contents) {
            // Two clocks, each deciding its own thing, and either can be the
            // one nobody believes.
            if [&question.content, &question.place]
                .into_iter()
                .flatten()
                .any(|why| matches!(why.reason, Reason::Future(_)))
            {
                future_dated.push(id);
            }
            questions.push(question);
            conflicts.extend(rows::conflict(&ours, &theirs, &decided));
        }
        if decided.has_something_to_do() {
            plan.entries.push(decided);
        }
    }

    let history = history_divergence(local, remote);
    let mut remote_only: Vec<EntryView> = remote
        .iter_all_entries()
        .filter(|theirs| {
            let ours = local.entry(theirs.id());
            is_live_there.contains(&theirs.parent().id())
                && !ours.is_some_and(|ours| is_live_here.contains(&ours.parent().id()))
        })
        .map(|theirs| entry_to_snapshot(&theirs).view)
        .collect();
    plan.gone = deleted::gone(local, remote, known);
    let deleted = plan.gone.iter().filter(|gone| gone.is_asked());
    let to_trash = has_a_trash_afterwards(local, remote, known);
    let sides = [local, remote];
    questions.extend(
        deleted.filter_map(|gone| ask::about_deleted(sides, gone, to_trash, &mut judge.contents)),
    );
    let (group_conflicts, folders) = group_conflicts(local, remote, known, &mut plan.folders)
        .into_iter()
        .unzip();
    questions.extend::<Vec<Question>>(folders);
    let (metadata_conflict, settings) = metadata_conflict(local, remote, known);
    questions.extend(settings);
    // Entries by name, then folders, then settings, as a list shows them.
    questions.sort_by_cached_key(|question| {
        let kind = match question.thing {
            Thing::Entry(_) => 0,
            Thing::Folder(_) => 1,
            Thing::Setting(_) => 2,
        };
        (kind, ByName::of(&question.name), question.thing.clone())
    });

    // Stable ordering for deterministic rendering + tests. Title is the
    // user-visible identifier; ties broken by id for full determinism.
    let by_title_then_id = |entry: &EntryView| (ByName::of(&entry.title), entry.id.clone());
    conflicts.sort_by_cached_key(|conflict| by_title_then_id(&conflict.local));
    local_only.sort_by_cached_key(by_title_then_id);
    remote_only.sort_by_cached_key(by_title_then_id);
    auto_resolved.sort_by_cached_key(|one| (ByName::of(&one.remote.title), one.id.clone()));
    future_dated.sort();

    ConflictReport {
        conflicts,
        future_dated,
        local_only,
        remote_only,
        auto_resolved,
        structural_writeback_required: structural_state_differs(local, remote),
        local_history_ahead: history.local_ahead,
        remote_history_ahead: history.remote_ahead,
        group_conflicts,
        metadata_conflict,
        questions,
        plan,
    }
}

/// Whether `merged`, which `remote` is already in, holds anything `remote` does
/// not.
///
/// [`ConflictReport::has_local_contribution`] is about the copy from before the
/// merge. It has to say yes to a folder that was renamed there, because it cannot
/// tell from the name who has the new one. After the merge both have it.
pub fn has_something_new_for(merged: &Database, remote: &Database) -> bool {
    let left = compare(merged, remote, &Known::default());
    left.has_local_contribution() || !left.questions().is_empty()
}

/// How many entries are new in `after`, or not what they were in `before`. What
/// lies in the trash does not count, and another folder is no change.
pub(crate) fn entries_brought(before: &Database, after: &Database) -> usize {
    let [had, has] = [before, after].map(|db| live_folders([db]));
    let is_as_before = |entry: &EntryRef<'_>| {
        let then = before.entry(entry.id());
        then.is_some_and(|then| {
            had.contains(&then.parent().id()) && entry_holds_the_same(&then, entry)
        })
    };
    let live = after.iter_all_entries();
    let live = live.filter(|entry| has.contains(&entry.parent().id()));
    live.filter(|entry| !is_as_before(entry)).count()
}

/// The database's own settings when the two copies disagree and no change
/// time can rank them.
///
/// Every field here is a scalar with no history, so a tie cannot be merged:
/// one of the two values is going to be gone whatever happens. Keeping this
/// copy's silently was the old behaviour, and the next upload then wrote it
/// over theirs. Asking is the only outcome that loses nothing on its own.
fn metadata_conflict(
    local: &Database,
    remote: &Database,
    known: &Known,
) -> (Option<MetadataConflict>, Vec<Question>) {
    // Per field, not per block. A description edited here does not make our
    // history limit newer than theirs, and asking the wrong clock is how a
    // tied name got uploaded over the other side on the strength of an
    // unrelated edit.
    let tied = asked_settings(local, remote, |setting| {
        known.open_about(&Thing::Setting(setting)).content
    });
    let mut questions: Vec<Question> = Vec::new();
    let mut asked: HashSet<&MetaField> = HashSet::new();
    for divergence in &tied {
        // Several rows share `Settings`, and the fields under it move as one.
        if asked.insert(&divergence.field) {
            let thing = Thing::Setting(ask::setting_of(&divergence.field));
            let is_open = known.open_about(&thing).content;
            let question = ask::about_setting([local, remote], &divergence.field, is_open);
            questions.push(question);
        }
    }
    let fields: Vec<FieldDiff> = tied
        .into_iter()
        .map(|divergence| FieldDiff {
            sides_read_alike: false,
            differs: true,
            label: divergence.label,
            local: divergence.local,
            remote: divergence.remote,
        })
        .collect();
    let conflict = fields.is_empty().not();
    (conflict.then_some(MetadataConflict { fields }), questions)
}

/// The settings no time can rank, and those somebody is asked about already.
fn asked_settings(
    local: &Database,
    remote: &Database,
    is_open: impl Fn(question::Setting) -> bool,
) -> Vec<MetaDivergence> {
    let mut divergences = meta_divergences(local, remote);
    divergences.retain(|one| one.winner.is_none() || is_open(ask::setting_of(&one.field)));
    divergences
}

/// The side that has moved a folder last, if it stands in the same place on
/// both. Nothing for a time that nobody believes: then each side keeps its own.
fn moved_last(local: &GroupRef<'_>, remote: &GroupRef<'_>) -> Option<Side> {
    let above = |folder: &GroupRef<'_>| folder.parent().map(|above| above.id());
    let (ours, theirs) = local
        .times
        .location_changed
        .zip(remote.times.location_changed)?;
    if above(local) != above(remote) || is_future_dated(ours.max(theirs)) {
        return None;
    }
    match ours.cmp(&theirs) {
        std::cmp::Ordering::Greater => Some(Side::Local),
        std::cmp::Ordering::Less => Some(Side::Remote),
        std::cmp::Ordering::Equal => None,
    }
}

/// Which folders are open is no difference. It is how somebody looks at the
/// vault, and goes along with the next change.
fn structural_state_differs(local: &Database, remote: &Database) -> bool {
    if local.deleted_objects != remote.deleted_objects || meta_local_contributes(local, remote) {
        return true;
    }

    let local_groups: HashSet<_> = local.iter_all_groups().map(|group| group.id()).collect();
    let remote_groups: HashSet<_> = remote.iter_all_groups().map(|group| group.id()).collect();
    if local_groups != remote_groups {
        return true;
    }
    for id in local_groups.intersection(&remote_groups) {
        let Some(local_group) = local.group(*id) else {
            return true;
        };
        let Some(remote_group) = remote.group(*id) else {
            return true;
        };
        if local_group.parent().map(|parent| parent.id())
            != remote_group.parent().map(|parent| parent.id())
            || local_group.name != remote_group.name
            || local_group.notes != remote_group.notes
            || !group_icons_equivalent(&local_group, &remote_group)
            || !custom_data_equivalent(&local_group.custom_data, &remote_group.custom_data)
            || local_group.default_autotype_sequence != remote_group.default_autotype_sequence
            || local_group.enable_autotype != remote_group.enable_autotype
            || local_group.enable_searching != remote_group.enable_searching
            || !previous_groups_equivalent(
                local_group.previous_parent_group,
                remote_group.previous_parent_group,
            )
            || local_group.tags != remote_group.tags
            || !expiry_equivalent(&local_group.times, &remote_group.times)
            || moved_last(&local_group, &remote_group) == Some(Side::Local)
        {
            return true;
        }
    }

    for local_entry in local.iter_all_entries() {
        let Some(remote_entry) = remote.entry(local_entry.id()) else {
            continue;
        };
        // Relocation, and expiry. Expiry lives in `times` rather than in the
        // field map, so `field_diffs` never saw it and an entry whose only
        // change was its expiry date read as no contribution at all: it was
        // never uploaded, and the next edit from the other side erased it.
        //
        // Histories are compared separately and directionally by
        // `history_divergence`: comparing them as one undirected "differs"
        // bit made `has_local_contribution` unconditionally true, because
        // trimming alone diverges them.
        if local_entry.parent().id() != remote_entry.parent().id()
            || !expiry_equivalent(&local_entry.times, &remote_entry.times)
        {
            return true;
        }
    }

    custom_icon_name_is_ours(local, remote)
}

/// Whether this copy holds the newer display name for an icon both copies
/// have.
///
/// The name and its modification time sit beside the image in KDBX 4.1, and
/// nothing else here looks at them: renaming an icon changed no entry, no
/// group and no setting, so it was never reported as something to send and
/// the other copy's next upload put the old name back.
///
/// Only the name this copy can be shown to have written last counts, the same
/// rule the merge applies to it. An image only one side has travels with the
/// reference to it and needs no separate mention.
fn custom_icon_name_is_ours(local: &Database, remote: &Database) -> bool {
    local.iter_all_custom_icons().any(|ours| {
        let Some(theirs) = remote.custom_icon(ours.id()) else {
            return false;
        };
        if ours.data != theirs.data || ours.name == theirs.name {
            return false;
        }
        match (ours.last_modification_time, theirs.last_modification_time) {
            (Some(ours), Some(theirs)) => ours > theirs,
            (Some(_), None) => true,
            _ => false,
        }
    })
}

/// Whether two objects say the same thing about expiry.
///
/// An object that does not expire has no expiry date, whatever value happens
/// to sit in the field. KeePassXC writes an explicit far-future date on
/// objects it marks as never expiring, and does so without touching their
/// modification time, so comparing the raw pair made every sync after a
/// KeePassXC save look like a local change, forever. Only a date that is in
/// force counts, and an absent `expires` means the same as `false`.
fn expiry_equivalent(local: &Times, remote: &Times) -> bool {
    expiry_in_force(local) == expiry_in_force(remote)
}

fn expiry_in_force(times: &Times) -> Option<NaiveDateTime> {
    let expires = times.expires.unwrap_or(false);
    expires.then_some(times.expiry).flatten()
}

/// One database setting the two copies disagree about, paired with the change
/// time that decides it.
///
/// The pairing is the whole point. KDBX dates some of these fields
/// individually, leaves the rest to `SettingsChanged`, and dates each custom
/// data item on its own, and the merge follows exactly that. Asking any other
/// clock answers a question the merge is not asking: a description edited
/// here does not make our database name newer than theirs.
struct MetaDivergence {
    field: MetaField,
    label: FieldName,
    local: String,
    remote: String,
    /// The side the merge takes this from, or `None` when nothing here can
    /// rank the two and the choice is the user's.
    winner: Option<Side>,
}

/// What the merge decides in one go. Several rows share `Settings`: KDBX
/// gives those fields no change time of their own, so they move together.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum MetaField {
    Name,
    Description,
    DefaultUsername,
    RecycleBin,
    EntryTemplatesGroup,
    Settings,
    CustomData(String),
    /// One custom icon's display name, by icon id. The image itself travels
    /// with the reference to it; only the name can diverge on its own.
    CustomIcon(CustomIconId),
}

/// Every database setting the two copies disagree about, with the side the
/// merge will take it from.
///
/// `generator` is excluded because every client writes its own name into it,
/// and `last_selected_group` and `last_top_visible_group` because they follow
/// the cursor: comparing those would demand an upload after every sync.
/// `master_key_changed` describes the key the file is encrypted with, which
/// both copies share.
fn meta_divergences(local: &Database, remote: &Database) -> Vec<MetaDivergence> {
    // Strictly newer wins, and a side that dates its change against one that
    // does not is the side that recorded making it. Same rule as the fork's
    // settings merge, so the winner named here is the value that merge keeps.
    fn rank(ours: Option<NaiveDateTime>, theirs: Option<NaiveDateTime>) -> Option<Side> {
        // A time nobody could have written yet is a claim, not a record.
        // Anyone who can write the shared file could set one, so it decides
        // nothing here either: the field becomes the user's to settle, and
        // `force_metadata_winner` then stamps a time we do believe. Same rule
        // as `timestamp_winner`, one level up.
        if [ours, theirs].into_iter().flatten().any(is_future_dated) {
            return None;
        }
        match (ours, theirs) {
            (Some(ours), Some(theirs)) if ours > theirs => Some(Side::Local),
            (Some(ours), Some(theirs)) if theirs > ours => Some(Side::Remote),
            (Some(_), None) => Some(Side::Local),
            (None, Some(_)) => Some(Side::Remote),
            _ => None,
        }
    }

    fn folder_name(database: &Database, id: Uuid) -> String {
        database
            .iter_all_groups()
            .find(|group| group.id().uuid() == id)
            .map_or_else(|| id.to_string(), |group| words::folder(&group.name, id))
    }
    /// The folders the two sides name for one purpose. Two of them can share a
    /// name, on one side or across the two: two copies that have each made
    /// their own trash call both the same. The id is there only then.
    fn folders(
        (local, ours): (&Database, Option<Uuid>),
        (remote, theirs): (&Database, Option<Uuid>),
    ) -> [Option<String>; 2] {
        let (ours, theirs) = (normalised_group_uuid(ours), normalised_group_uuid(theirs));
        let here = ours.map(|id| folder_name(local, id));
        let there = theirs.map(|id| folder_name(remote, id));
        let shown = |name: &Option<String>| name.clone().unwrap_or_else(words::no_folder);
        if shown(&here) != shown(&there) || ours == theirs {
            return [here, there];
        }
        let tagged = |name: Option<String>, id: Option<Uuid>| {
            name.zip(id).map(|(name, id)| format!("{name} ({id})"))
        };
        [tagged(here, ours), tagged(there, theirs)]
    }
    // An absent block means the format's defaults, which the reader applies
    // when it parses one, so a file that omits it and a file that writes
    // those same values say the same thing.
    fn protection(meta: &Meta) -> MemoryProtection {
        meta.memory_protection.clone().unwrap_or_default()
    }
    fn protected_fields(protection: &MemoryProtection) -> String {
        let names = [
            (protection.protect_title, FieldName::Title),
            (protection.protect_username, FieldName::Username),
            (protection.protect_password, FieldName::Password),
            (protection.protect_url, FieldName::Url),
            (protection.protect_notes, FieldName::Notes),
        ];
        words::list(
            names
                .into_iter()
                .filter_map(|(on, name)| on.then(|| name.shown())),
        )
    }

    // The rendered value is built only for a field that differs: naming a
    // group walks every group in the file, and a diff runs on every sync tick.
    fn push(
        out: &mut Vec<MetaDivergence>,
        field: MetaField,
        label: FieldName,
        differs: bool,
        values: impl FnOnce() -> (String, String),
    ) {
        if !differs {
            return;
        }
        let (local, remote) = values();
        // The same last resort the entry and group rows use: a settings row
        // that differs must not show the same text twice.
        let (local, remote) = if local == remote {
            (
                Side::Local.told_apart(&local),
                Side::Remote.told_apart(&remote),
            )
        } else {
            (local, remote)
        };
        out.push(MetaDivergence {
            field,
            label,
            local,
            remote,
            winner: None,
        });
    }

    let (a, b) = (&local.meta, &remote.meta);
    let mut out = Vec::new();

    push(
        &mut out,
        MetaField::Name,
        FieldName::DatabaseName,
        a.database_name != b.database_name,
        || {
            (
                unset_or(a.database_name.as_ref()),
                unset_or(b.database_name.as_ref()),
            )
        },
    );
    push(
        &mut out,
        MetaField::Description,
        FieldName::Description,
        a.database_description != b.database_description,
        || {
            (
                unset_or(a.database_description.as_ref()),
                unset_or(b.database_description.as_ref()),
            )
        },
    );
    push(
        &mut out,
        MetaField::DefaultUsername,
        FieldName::DefaultUsername,
        a.default_username != b.default_username,
        || {
            (
                unset_or(a.default_username.as_ref()),
                unset_or(b.default_username.as_ref()),
            )
        },
    );
    // Both values move on one clock. An absent `RecycleBinEnabled` means off,
    // and a nil uuid and an absent element both mean there is no such group:
    // clients disagree about which to write, and comparing the raw pair made
    // a KeePassXC round trip look like a settings change on every sync.
    push(
        &mut out,
        MetaField::RecycleBin,
        FieldName::RecycleBin,
        a.recyclebin_enabled.unwrap_or(false) != b.recyclebin_enabled.unwrap_or(false)
            || !group_uuids_equivalent(a.recyclebin_uuid, b.recyclebin_uuid),
        || {
            let [here, there] = folders((local, a.recyclebin_uuid), (remote, b.recyclebin_uuid));
            (
                words::trash(a.recyclebin_enabled.unwrap_or(false), here),
                words::trash(b.recyclebin_enabled.unwrap_or(false), there),
            )
        },
    );
    push(
        &mut out,
        MetaField::EntryTemplatesGroup,
        FieldName::TemplatesGroup,
        !group_uuids_equivalent(a.entry_templates_group, b.entry_templates_group),
        || {
            let [here, there] = folders(
                (local, a.entry_templates_group),
                (remote, b.entry_templates_group),
            );
            (
                here.unwrap_or_else(words::no_folder),
                there.unwrap_or_else(words::no_folder),
            )
        },
    );
    // Through the same reading the rest of the module uses, so a file that
    // leaves a limit to the format and one that writes the format's own value
    // are not asked about: KeePassXC writes both out, and comparing the raw
    // options made a round trip through it a prompt with nothing at stake.
    let (ours, theirs) = (history_cap(local), history_cap(remote));
    push(
        &mut out,
        MetaField::Settings,
        FieldName::HistoryEntries,
        ours != theirs,
        || {
            (
                words::limit(ours, words::count),
                words::limit(theirs, words::count),
            )
        },
    );
    let (ours, theirs) = (history_size_cap(local), history_size_cap(remote));
    push(
        &mut out,
        MetaField::Settings,
        FieldName::HistorySize,
        ours != theirs,
        || {
            (
                words::limit(ours, words::size),
                words::limit(theirs, words::size),
            )
        },
    );
    push(
        &mut out,
        MetaField::Settings,
        FieldName::Color,
        a.color != b.color,
        || {
            (
                unset_or(a.color.as_ref().map(Color::to_string).as_ref()),
                unset_or(b.color.as_ref().map(Color::to_string).as_ref()),
            )
        },
    );
    push(
        &mut out,
        MetaField::Settings,
        FieldName::HistoryDays,
        a.maintenance_history_days != b.maintenance_history_days,
        || {
            (
                words::days(a.maintenance_history_days),
                words::days(b.maintenance_history_days),
            )
        },
    );
    // An absent block is not "nothing protected": the reader substitutes the
    // format's defaults, which protect the password. Comparing the raw pair
    // asked the user about a difference neither file actually holds.
    push(
        &mut out,
        MetaField::Settings,
        FieldName::ProtectedFields,
        protection(a) != protection(b),
        || {
            (
                protected_fields(&protection(a)),
                protected_fields(&protection(b)),
            )
        },
    );
    push(
        &mut out,
        MetaField::Settings,
        FieldName::KeyChangeReminder,
        a.master_key_change_rec != b.master_key_change_rec,
        || {
            (
                words::days(a.master_key_change_rec),
                words::days(b.master_key_change_rec),
            )
        },
    );
    push(
        &mut out,
        MetaField::Settings,
        FieldName::KeyChangeEnforcement,
        a.master_key_change_force != b.master_key_change_force,
        || {
            (
                words::days(a.master_key_change_force),
                words::days(b.master_key_change_force),
            )
        },
    );

    // A custom icon's display name diverges on its own: the image decides
    // nothing about it, and nothing else in this comparison looks at it.
    for ours in local.iter_all_custom_icons() {
        let Some(theirs) = remote.custom_icon(ours.id()) else {
            continue;
        };
        if ours.data != theirs.data {
            continue;
        }
        push(
            &mut out,
            MetaField::CustomIcon(ours.id()),
            // The id, which the file already carries, rather than anything
            // derived from the image: a digest of vault content on screen is
            // an oracle against that content.
            FieldName::IconName(ours.id().to_string()),
            ours.name != theirs.name,
            || (unset_or(ours.name.as_ref()), unset_or(theirs.name.as_ref())),
        );
    }

    let (ours, theirs) = (user_custom_data(a), user_custom_data(b));
    let mut keys: Vec<&String> = ours.keys().chain(theirs.keys()).copied().collect();
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        let (ours, theirs) = (ours.get(key), theirs.get(key));
        push(
            &mut out,
            MetaField::CustomData(key.clone()),
            FieldName::PluginDataOf(key.clone()),
            ours.map(|item| &item.value) != theirs.map(|item| &item.value),
            || (custom_data_value(ours), custom_data_value(theirs)),
        );
    }

    // The winners in one pass at the end, so every row states the clock it
    // was decided on right next to the values it decides between.
    for divergence in &mut out {
        divergence.winner = match &divergence.field {
            MetaField::Name => rank(a.database_name_changed, b.database_name_changed),
            MetaField::Description => rank(
                a.database_description_changed,
                b.database_description_changed,
            ),
            MetaField::DefaultUsername => {
                rank(a.default_username_changed, b.default_username_changed)
            }
            MetaField::RecycleBin => recycle_bin_winner(
                local,
                remote,
                rank(a.recyclebin_changed, b.recyclebin_changed),
            ),
            MetaField::EntryTemplatesGroup => rank(
                a.entry_templates_group_changed,
                b.entry_templates_group_changed,
            ),
            MetaField::Settings => rank(a.settings_changed, b.settings_changed),
            // A key only one side has is not a disagreement about a value.
            // The merge unions custom data, so that side simply keeps it.
            MetaField::CustomData(key) => match (ours.get(key), theirs.get(key)) {
                (Some(_), None) => Some(Side::Local),
                (None, Some(_)) => Some(Side::Remote),
                (ours, theirs) => rank(
                    ours.and_then(|item| item.last_modification_time),
                    theirs.and_then(|item| item.last_modification_time),
                ),
            },
            MetaField::CustomIcon(id) => rank(
                local
                    .custom_icon(*id)
                    .and_then(|icon| icon.last_modification_time),
                remote
                    .custom_icon(*id)
                    .and_then(|icon| icon.last_modification_time),
            ),
        };
    }
    out
}

/// A custom data value as one line. Binary plugin data is described rather
/// than rendered: it is not text, and the row exists so a person can tell two
/// values apart.
/// Redacted like a password, because that is what it may be.
///
/// Plugin data is opaque to this application: a browser integration keeps key
/// associations there, and anything else a plugin wants to keep. Rendering it
/// verbatim in a question put whatever that is in front of whoever is
/// looking at it, and the question is the one place that already shows two
/// vaults side by side. The size is shown for the same reason it is for a
/// password: it is enough to see that the two sides hold something different.
fn custom_data_value(item: Option<&&CustomDataItem>) -> String {
    match item.and_then(|item| item.value.as_ref()) {
        Some(CustomDataValue::String(value)) => redact(value),
        Some(CustomDataValue::Binary(bytes)) => words::hidden_bytes(bytes.len()),
        None => words::not_set(),
    }
}

/// Whether the merged vault is going to have a trash. If that is asked too, it
/// is as if not: what goes can be deleted for good then.
fn has_a_trash_afterwards(local: &Database, remote: &Database, known: &Known) -> bool {
    let [here, there] = [local, remote].map(|db| db.meta.recyclebin_enabled != Some(false));
    if here == there {
        return here;
    }
    let times = [local, remote].map(|db| db.meta.recyclebin_changed);
    let trash = Thing::Setting(question::Setting::Trash);
    let is_open = known.open_about(&trash).content;
    let winner = recycle_bin_winner(local, remote, timestamp_winner(times[0], times[1]));
    match winner.filter(|_| !is_open) {
        Some(Side::Local) => here,
        Some(Side::Remote) => there,
        None => false,
    }
}

/// The bin decision, unless following it would quietly change what the user
/// sees.
///
/// The clock says which copy decided last, and usually that is the end of it.
/// But when the other copy's bin still holds entries and the deciding copy
/// has that group as well, nothing in either file says which of two things
/// happened: the deciding copy retired that group and has been using it as an
/// ordinary one since, or the two bins met in some earlier merge and it
/// simply never designated the other. Following the clock deletes a live
/// archive in the first case and resurrects deletions in the second, both
/// without a word, so it is asked instead.
fn recycle_bin_winner(local: &Database, remote: &Database, ranked: Option<Side>) -> Option<Side> {
    let (winner, loser) = match ranked? {
        Side::Local => (local, remote),
        Side::Remote => (remote, local),
    };
    let Some(displaced) = normalised_group_uuid(loser.meta.recyclebin_uuid) else {
        return ranked;
    };
    if normalised_group_uuid(winner.meta.recyclebin_uuid) == Some(displaced) {
        return ranked;
    }
    let Some(group) = group_with_uuid(winner, displaced) else {
        // Never seen there, so it was made here on its own and there is
        // nothing to interpret.
        return ranked;
    };
    // Nothing is at stake when that group is empty, and none either when the
    // deciding copy already has it inside its own bin: both copies call its
    // contents deleted, which is the state an earlier reunion leaves behind.
    let settled = !holds_entries(winner, group)
        || normalised_group_uuid(winner.meta.recyclebin_uuid)
            .and_then(|bin| group_with_uuid(winner, bin))
            .is_some_and(|bin| crate::keepass::document::group_is_within(winner, group, bin));
    if settled { ranked } else { None }
}

/// Whether anything sits at or below this group.
fn holds_entries(database: &Database, group: GroupId) -> bool {
    database.iter_all_entries().any(|entry| {
        crate::keepass::document::group_is_within(database, entry.parent().id(), group)
    })
}

/// Whether the merged settings hold anything of ours that the remote copy
/// does not, and so have to be uploaded.
///
/// Only a field this copy can be shown to have changed last counts. A tie is
/// not evidence: reporting one as ours to send wrote our value over theirs
/// and their edit was gone. Ties reach the user through
/// [`metadata_conflict`] instead.
fn meta_local_contributes(local: &Database, remote: &Database) -> bool {
    meta_divergences(local, remote)
        .iter()
        .any(|divergence| divergence.winner == Some(Side::Local))
}

/// Custom data keys KeePassXC writes on its own and treats as generated
/// rather than user data. Duplicating an entry leaves them behind too.
pub(crate) const GENERATED_CUSTOM_DATA: [&str; 2] = ["KPXC_RANDOM_SLUG", "_LAST_MODIFIED"];

/// Whether a plugin data key is a marker: data a newer version of this app
/// keeps on entries, groups and the database, such as what kind of entry
/// something is or which entries a person marked as favourites. They all
/// start with `FerrisPass.`, exactly and case-sensitively.
///
/// This version writes three kinds: what was known of a deletion (see
/// `deleted`), what somebody has answered, and what has stayed in the trash
/// (see `answered`). A difference there is never something its user did.
/// Compared, it became a question about values nobody using this version can
/// judge, and whichever copy won took its markers along and dropped the
/// other's. So markers take part in no comparison (see `compared_key`), and a
/// merge keeps them from both copies (see `carry_markers` and
/// `answered::unite`).
pub(super) fn is_ferrispass_marker(key: &str) -> bool {
    key.starts_with("FerrisPass.")
}

/// Metadata custom data minus what takes part in no comparison: the keys
/// clients regenerate on every save, and markers.
///
/// KeePassXC rewrites `KPXC_RANDOM_SLUG` and `_LAST_MODIFIED` each time it
/// writes the file and treats both as generated rather than user data. Left
/// in the comparison they made every sync after a KeePassXC save look like a
/// local change and ask for an upload, forever.
fn user_custom_data(meta: &Meta) -> HashMap<&String, &CustomDataItem> {
    meta.custom_data
        .iter()
        .filter(|(key, _)| compared_key(key))
        .collect()
}

/// Plugin data on an entry or a group, the way two copies of it are
/// compared: key and value, without the item's own modification time,
/// without the keys a client regenerates and without markers. Sorted, so its
/// rendering is stable and two sides that hold the same keys read the same.
///
/// KeePassXC adds `_LAST_MODIFIED` to every entry and group that carries
/// plugin data and stamps it afresh each time it loads the file, without
/// moving the object's own modification time. It never writes the item times
/// there either, so a value dated here comes back undated. Compared raw,
/// every such entry and group became a conflict after a KeePassXC save, in
/// both directions, although nobody had changed anything.
///
/// Only what is compared is filtered. The data itself, generated keys,
/// markers and item times included, is never touched by this.
fn compared_custom_data(
    items: &HashMap<String, CustomDataItem>,
) -> BTreeMap<&String, &Option<CustomDataValue>> {
    items
        .iter()
        .filter(|(key, _)| compared_key(key))
        .map(|(key, item)| (key, &item.value))
        .collect()
}

/// Whether a plugin data key on an entry, a group or the database takes part
/// in the comparison. Every key does except the generated ones and markers.
/// This is the one place that decides it, so a key that should be merged by
/// a rule of its own is left out here and nowhere else.
fn compared_key(key: &str) -> bool {
    !GENERATED_CUSTOM_DATA.contains(&key) && !is_ferrispass_marker(key)
}

pub(super) fn custom_data_equivalent(
    local: &HashMap<String, CustomDataItem>,
    remote: &HashMap<String, CustomDataItem>,
) -> bool {
    compared_custom_data(local) == compared_custom_data(remote)
}

/// Whether two copies of an entry say the same thing about Auto-Type.
///
/// This library writes no Auto-Type block for an entry it creates, and
/// KeePassXC writes its default block on its next save without moving the
/// entry's modification time. KeePassXC reads a missing block as exactly
/// that default, so the two mean the same. Only that exact block matches a
/// missing one: a sequence, a window, obfuscation or a disabled flag is a
/// setting somebody made, and it still differs.
pub(super) fn autotype_equivalent(local: Option<&AutoType>, remote: Option<&AutoType>) -> bool {
    match (local, remote) {
        (Some(block), None) | (None, Some(block)) => *block == keepassxc_default_autotype(),
        (local, remote) => local == remote,
    }
}

/// The block KeePassXC writes for an entry whose Auto-Type nobody set up, as
/// this library reads it back. A new KeePassXC entry starts out like this,
/// and so does one loaded from a file without the block. The obfuscation flag
/// is always written out, and an empty sequence reads as none.
fn keepassxc_default_autotype() -> AutoType {
    AutoType {
        enabled: true,
        default_sequence: None,
        data_transfer_obfuscation: Some(false),
        associations: Vec::new(),
    }
}

/// What a vault asks its histories to stay inside. Both limits are KeePass's,
/// and either can be the one that trimmed a version away.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HistoryLimits {
    items: Option<usize>,
    bytes: Option<usize>,
}

/// The smallest version the other side lacks, as a size. Their history counts
/// as full when it could not take even that one.
fn smallest_missing(mine: &BTreeSet<HistoryVersion>, theirs: &BTreeSet<HistoryVersion>) -> usize {
    mine.iter()
        .filter(|version| !theirs.contains(version))
        .map(|version| version.bytes)
        .min()
        .unwrap_or(0)
}

/// Which side holds entry history versions the other does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HistoryDivergence {
    local_ahead: bool,
    remote_ahead: bool,
}

/// Compare histories per entry and per direction.
///
/// Two things diverge histories, and only one of them is somebody's edit.
/// `history::enforce_limits` drops the *oldest* versions to this vault's
/// `HistoryMaxItems`, and another client keeps a different number, so a
/// version the other side no longer holds may simply have been trimmed there.
/// A version that falls inside the range the other side still retains is one
/// it never saw.
///
/// Getting this wrong costs data either way. As one undirected bit it was
/// always true, so no pull was ever a fast-forward; dropped entirely, an
/// entry edited and then reverted looked identical to the remote copy and its
/// intermediate version was never uploaded.
fn history_divergence(local: &Database, remote: &Database) -> HistoryDivergence {
    let limits = |db| HistoryLimits {
        items: crate::keepass::document::history_cap(db),
        bytes: crate::keepass::document::history_size_cap(db),
    };
    let (local_cap, remote_cap) = (limits(local), limits(remote));
    let mut divergence = HistoryDivergence::default();
    let (mut our_contents, mut their_contents) = (Contents::default(), Contents::default());
    let mut same = history::SameNumbers::default();
    for local_entry in local.iter_all_entries() {
        let Some(remote_entry) = remote.entry(local_entry.id()) else {
            continue;
        };
        if same.are_equal(&local_entry, &remote_entry) {
            continue;
        }
        let local_versions = history_versions(&local_entry, &mut our_contents);
        let remote_versions = history_versions(&remote_entry, &mut their_contents);
        divergence.local_ahead |=
            holds_a_version_the_other_side_never_saw(&local_versions, &remote_versions, remote_cap);
        divergence.remote_ahead |=
            holds_a_version_the_other_side_never_saw(&remote_versions, &local_versions, local_cap);
        if divergence.local_ahead && divergence.remote_ahead {
            break;
        }
    }
    divergence
}

/// True when `theirs` is missing one of `mine` that they cannot have trimmed
/// away.
///
/// Trimming drops the oldest versions once a history reaches the vault's
/// `HistoryMaxItems`, so a version older than everything they still hold
/// *might* be one they discarded. Might is not enough: a version they simply
/// never received looks identical, and reading that as trimming meant it was
/// never uploaded and the only copy stayed on one machine.
///
/// So trimming has to be established, not assumed. `their_cap` is their own
/// limit, and only a history that has actually reached it can have dropped
/// anything. When it has not, every version they lack is one they never saw.
/// The cost of being wrong the other way is a redundant upload, which is the
/// side to err on.
fn holds_a_version_the_other_side_never_saw(
    mine: &BTreeSet<HistoryVersion>,
    theirs: &BTreeSet<HistoryVersion>,
    their_cap: HistoryLimits,
) -> bool {
    // Either limit can be the one that filled up. KeePass trims by both, and
    // reading only the item count meant a copy that had trimmed by size,
    // while still under its item limit, looked like one that had never seen
    // those versions: we sent them again, it dropped them again, on every
    // sync.
    let held: usize = theirs.iter().map(|version| version.bytes).sum();
    // A client trims when the history goes *over* its budget, so one sitting
    // exactly on it is not full: they are full when the smallest version they
    // lack would not have fitted.
    let they_are_full = their_cap.items.is_some_and(|cap| theirs.len() >= cap)
        || their_cap
            .bytes
            .is_some_and(|cap| held.saturating_add(smallest_missing(mine, theirs)) > cap);
    let trim_horizon = match (they_are_full, theirs.first()) {
        // Full, so anything older than the oldest they kept is something they
        // dropped.
        (true, Some(oldest)) => Some(oldest.at),
        // Full while holding nothing: a `HistoryMaxItems` of zero. They keep
        // no versions at all, so every version is one they would have
        // trimmed, and none of mine is evidence of anything.
        (true, None) => return false,
        // Room to spare, so they trimmed nothing and every version they lack
        // is one they never saw.
        (false, _) => None,
    };
    mine.iter().any(|version| {
        !theirs.contains(version) && trim_horizon.is_none_or(|oldest| version.at > oldest)
    })
}

/// One archived version, identified the way the fork's history merge treats
/// them: by `last_modification`, plus a digest of the content so two
/// different versions written in the same second stay two versions. Keying on
/// the timestamp alone collapsed them into one, and neither side then looked
/// ahead of the other.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct HistoryVersion {
    at: NaiveDateTime,
    content: [u8; 32],
    /// Roughly what this version costs in the file. Not part of its identity
    /// in any meaningful sense: `content` already digests everything the
    /// version holds, so two versions that agree there agree here too. It
    /// rides along because the trimming question needs it.
    bytes: usize,
}

fn history_versions(entry: &EntryRef<'_>, contents: &mut Contents) -> BTreeSet<HistoryVersion> {
    // Through `historical`, not the raw `Entry`s, because an archived version
    // owns attachments and an icon that only a reference can resolve.
    (0..entry.history.iter().map(|h| h.get_entries().len()).sum())
        .filter_map(|index| entry.historical(index))
        .map(|version| HistoryVersion {
            // The fork substitutes the epoch for a version with no timestamp
            // and unions it like any other, so skipping those here made this
            // comparison disagree with the merge that follows it: the merge
            // added a version the report had said was not there, and a caller
            // that trusted the report wrote without it.
            at: version.times.last_modification.unwrap_or_else(Times::epoch),
            content: history_version_digest(&version, contents),
            bytes: history_version_bytes(&version),
        })
        .collect()
}

/// Roughly what an archived version costs in the file: its field values and
/// its attachments. KeePass measures the serialized XML, which nothing here
/// reproduces exactly, so this is an estimate and is only ever used to ask
/// whether the other copy could still be holding a version, never to drop
/// one.
fn history_version_bytes(version: &EntryRef<'_>) -> usize {
    let kept = version.fields.iter().filter(|(_, value)| is_kept(value));
    let fields: usize = kept.map(|(key, value)| key.len() + value.get().len()).sum();
    let attachments: usize = version
        .named_attachments()
        .map(|(name, attachment)| name.len() + attachment.data.get().len())
        .sum();
    // Everything else a version serializes and a client counts. Leaving these
    // out meant a history trimmed because of them still read as one that had
    // never seen those versions. Markers are the exception, as in the digest:
    // their size alone must not decide whether the other copy is ahead, and
    // underestimating errs towards an upload.
    let custom_data: usize = version
        .custom_data
        .iter()
        .filter(|(key, _)| !is_ferrispass_marker(key))
        .map(|(key, item)| {
            key.len()
                + match &item.value {
                    Some(CustomDataValue::String(value)) => value.len(),
                    Some(CustomDataValue::Binary(bytes)) => bytes.len(),
                    None => 0,
                }
        })
        .sum();
    let tags: usize = version.tags.iter().map(String::len).sum();
    let autotype = version.autotype.as_ref().map_or(0, |autotype| {
        autotype.default_sequence.as_ref().map_or(0, String::len)
            + autotype
                .associations
                .iter()
                .map(|association| association.window.len() + association.sequence.len())
                .sum::<usize>()
    });
    let override_url = version.override_url.as_ref().map_or(0, String::len);
    fields + attachments + custom_data + tags + autotype + override_url
}

/// The digests of the attachments and pictures of one database by their
/// number there. Ten versions of an entry share its favicon, and reading it
/// for each of them was most of what a merge took.
#[derive(Default)]
pub(super) struct Contents {
    attachments: HashMap<AttachmentId, [u8; 32]>,
    pictures: HashMap<CustomIconId, [u8; 32]>,
}

#[cfg(test)]
impl Contents {
    /// Nothing has been read yet.
    pub(super) fn is_empty(&self) -> bool {
        self.attachments.is_empty() && self.pictures.is_empty()
    }
}

/// A digest over everything an archived version carries, matching what
/// `entry_content_eq` compares for a current one.
///
/// Cheap, order-stable, and only ever compared against another digest, never
/// stored or shown. It covered the field map alone, so two versions written
/// in the same second that differed only by a tag, an icon, an attachment or
/// an expiry date collapsed into one: the fork merged both, this said neither
/// side was ahead, and the version that existed on one machine was never sent
/// from it.
///
/// Generated plugin data keys and a missing Auto-Type block are hashed as
/// they are, unlike in `entry_content_eq`. The fork's history merge keeps two
/// same-second versions that differ there as two, and this has to agree with
/// it.
///
/// A field the file does not keep is not hashed: the copy that was read from it
/// has the same version without that field.
///
/// Markers are not hashed. Two same-second versions that differ only there
/// are still kept as two by the fork, but neither copy is ahead for it: the
/// merged file holds both and sends them with its next upload, and a marker
/// on its own never asks for one, here or anywhere else.
pub(super) fn history_version_digest(version: &EntryRef<'_>, contents: &mut Contents) -> [u8; 32] {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    let mut note = |bytes: &[u8]| {
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    let kept = version.fields.iter().filter(|(_, value)| is_kept(value));
    let mut fields: Vec<(&String, &Value<String>)> = kept.collect();
    fields.sort_by_key(|(key, _)| *key);
    for (key, value) in fields {
        note(key.as_bytes());
        note(value.get().as_bytes());
        note(&[u8::from(value.is_protected())]);
    }
    let mut tags = version.tags.clone();
    tags.sort_unstable();
    for tag in &tags {
        note(tag.as_bytes());
    }
    let mut custom: Vec<(&String, &CustomDataItem)> = version
        .custom_data
        .iter()
        .filter(|(key, _)| !is_ferrispass_marker(key))
        .collect();
    custom.sort_by_key(|(key, _)| *key);
    for (key, item) in custom {
        note(key.as_bytes());
        note(format!("{:?}", item.value).as_bytes());
    }
    let mut attachments: Vec<_> = version.named_attachments().collect();
    attachments.sort_by_key(|(name, _)| *name);
    for (name, attachment) in attachments {
        note(name.as_bytes());
        note(&[u8::from(attachment.data.is_protected())]);
        let digest = contents.attachments.entry(attachment.id());
        note(digest.or_insert_with(|| Sha256::digest(attachment.data.get()).into()));
    }
    // Through the same comparison a current version gets: the fork omits the
    // element for the default icon while KeePassXC writes it out, and a merge
    // retargets an archived version's custom icon to whichever id the picture
    // already has here. Hashing the raw reference reported both sides ahead
    // after an ordinary round trip.
    let custom = version.custom_icon();
    match (
        IconShown::of(version.icon(), custom.as_deref(), DEFAULT_ENTRY_ICON),
        &custom,
    ) {
        (IconShown::Picture(picture), Some(icon)) => {
            note(b"picture");
            let digest = contents.pictures.entry(icon.id());
            note(digest.or_insert_with(|| Sha256::digest(&picture).into()));
        }
        (other, _) => note(format!("{other:?}").as_bytes()),
    }
    note(format!("{:?}", version.autotype).as_bytes());
    note(format!("{:?}", version.foreground_color).as_bytes());
    note(format!("{:?}", version.background_color).as_bytes());
    note(
        version
            .override_url
            .as_deref()
            .unwrap_or_default()
            .as_bytes(),
    );
    note(format!("{:?}", version.quality_check).as_bytes());
    // An expiry date that is not in force says nothing, the same way it says
    // nothing for a current entry.
    note(
        format!(
            "{:?}",
            version
                .times
                .expires
                .unwrap_or(false)
                .then_some(version.times.expiry)
                .flatten()
        )
        .as_bytes(),
    );
    hasher.finalize().into()
}

/// How far ahead of our clock a `last_modification` may sit and still count
/// as evidence. Covers ordinary drift between two machines; past it the
/// timestamp is a claim about the future, not a record of the past.
pub(super) const MAX_CLOCK_SKEW: chrono::TimeDelta = chrono::TimeDelta::minutes(10);

/// Returns the strictly-newer side, or `None` when the timestamps are tied,
/// one is missing, or one sits implausibly far in the future (all ambiguous -
/// surface to the user). Equal-second timestamps are ambiguous because the
/// KeePass file format is second-precision and a true race on the same second
/// is the case where we *want* to prompt.
///
/// The future check matters because last-write-wins is decided entirely by a
/// number inside the shared file. Anyone who can write that file could set a
/// `LastModificationTime` of 2099 and have their version silently replace
/// everyone else's on the next sync, with nothing shown to the user. A
/// timestamp we cannot believe buys a prompt, not a win.
fn timestamp_winner(local: Option<NaiveDateTime>, remote: Option<NaiveDateTime>) -> Option<Side> {
    match (local, remote) {
        (Some(l), Some(r)) if is_future_dated(l) || is_future_dated(r) => None,
        (Some(l), Some(r)) if l > r => Some(Side::Local),
        (Some(l), Some(r)) if r > l => Some(Side::Remote),
        _ => None,
    }
}

/// What time it is on this Mac. The random test has several, each with a clock
/// of its own.
fn now() -> NaiveDateTime {
    #[cfg(test)]
    if let Some(now) = CLOCK.get() {
        return now;
    }
    Times::now()
}

#[cfg(test)]
std::thread_local! {
    static CLOCK: std::cell::Cell<Option<NaiveDateTime>> = const { std::cell::Cell::new(None) };
}

/// True for a timestamp too far ahead of our clock to be a record of when
/// something was written.
fn is_future_dated(at: NaiveDateTime) -> bool {
    at > now() + MAX_CLOCK_SKEW
}

/// The modification time a resolved divergence gets: later than every
/// timestamp we believe, and never later than that.
///
/// Taking the plain maximum handed the result whatever the other side
/// claimed. Keeping Local against a remote entry dated 2099 stamped the local
/// copy with 2099, so the attacker won every later comparison anyway and the
/// user's next genuine edit looked older than the thing it replaced. A
/// timestamp we already refused as evidence must not become our own.
fn resolution_time(candidates: impl IntoIterator<Item = Option<NaiveDateTime>>) -> NaiveDateTime {
    let now = now();
    let believable_max = candidates
        .into_iter()
        .flatten()
        .filter(|candidate| !is_future_dated(*candidate))
        .chain(std::iter::once(now))
        .max()
        .expect("now is always a candidate");
    // Strictly later, not merely equal. A resolution that ties with the
    // version it replaced settles nothing: a third copy still holding the
    // other side at that same timestamp meets it as a fresh tie and asks
    // again. One second is the smallest step KDBX can represent.
    if believable_max >= now {
        believable_max + chrono::TimeDelta::seconds(1)
    } else {
        now
    }
}

/// Build a merged `Database` from both complete inputs and the user's entry
/// choices. Structural changes and non-conflicting entry updates are delegated
/// to keepass-rs's timestamp/tombstone-aware merge implementation.
///
/// Nothing is merged while an answer is missing. The chosen current version
/// receives a newer timestamp and the losing current version is inserted into
/// its history before the structural merge. The originals are never mutated.
pub fn apply_picks(
    local: &Database,
    remote: &Database,
    picks: &Resolutions,
    report: &ConflictReport,
) -> Result<Database, ApplyError> {
    apply(local, remote, &picks.answers(report), report)
}

/// The same with an answer for each question of the report.
pub fn apply(
    local: &Database,
    remote: &Database,
    answers: &Answers,
    report: &ConflictReport,
) -> Result<Database, ApplyError> {
    let missing = answers.missing(report);
    if !missing.is_empty() {
        return Err(ApplyError::Unanswered { missing });
    }
    can_be_merged(local, remote)?;

    let mut merged = local.clone();
    let mut source = remote.clone();
    // As a file is read. The limit drops from the front, and in a list this
    // app wrote up to 0.9.5 that is where the newest version stands.
    history::put_in_order(&mut merged);
    history::put_in_order(&mut source);
    let mut contents = <[Contents; 2]>::default();

    // The outer configuration is deliberately not merged, and this is the
    // least-bad of three bad options.
    //
    // It travels with the file rather than with any object, and KDBX gives it
    // no change time, so there is no evidence for whose version is newer.
    // Adopting the remote's was tried and is worse: a sync would then
    // silently re-encrypt the vault with whatever parameters the other file
    // carries, which can be weaker than the ones the user chose here.
    // Keeping ours means a cipher, KDF or compression change made elsewhere
    // is reverted by our next upload, which is visible in that client and
    // costs nobody an entry.
    //
    // One change has an answer: key settings that take longer than FerrisPass
    // accepts on its own. This file only opened because somebody has allowed
    // them, and who accepts a stronger protection must not undo it for
    // everybody with the next upload.
    let theirs = KdfCost::of(&remote.config.kdf_config);
    let ours = KdfCost::of(&local.config.kdf_config);
    if theirs.is_some_and(|theirs| theirs.has_to_be_allowed() && theirs.is_above(ours.as_ref())) {
        merged.config.kdf_config = remote.config.kdf_config.clone();
    }

    // What one side has deleted and the other one has changed first: the rest
    // is about what both have.
    let mut given = answered::Given::new();
    let to_trash = carry_out::gone(&mut merged, &mut source, &report.plan, answers, &mut given)?;
    // Then what the versions of an entry decide, and what somebody has
    // answered. Later ones and one-sided additions are handled natively by
    // Database::merge.
    let settled = carry_out::entries(
        &mut merged,
        &mut source,
        &report.plan,
        answers,
        &mut given,
        &mut contents,
    )?;
    // Groups the same way. Without this the fork ranks them by timestamp,
    // which is exactly what a tie or a future date defeats, and the losing
    // side's name, notes, tags or settings are gone on the next upload.
    let folders = merged.iter_all_groups().map(|it| (it.id().uuid(), it.id()));
    let folders: HashMap<Uuid, GroupId> = folders.collect();
    for question in report.questions() {
        if let (Thing::Folder(id), None) = (&question.thing, &question.deleted)
            && let Some(winner) = answers.of(&question.thing)
            && let Some(id) = folders.get(id).copied()
        {
            let asked = [question.content.is_some(), question.place.is_some()];
            let folder = decide::FolderPlan { id, winner };
            carry_out::folder([&mut merged, &mut source], folder, asked, Some(&mut given))?;
        }
    }
    for folder in &report.plan.folders {
        let asked = [false, true];
        carry_out::folder([&mut merged, &mut source], *folder, asked, None)?;
    }
    // The database's own settings, each with its own answer.
    let asked = report.questions().iter().map(|question| &question.thing);
    let asked: HashSet<&Thing> = asked.collect();
    force_metadata_winners(&mut merged, &mut source, |setting| {
        let thing = Thing::Setting(setting);
        answers.of(&thing).filter(|_| asked.contains(&thing))
    });
    reconcile_unsurfaced_metadata(&mut merged, &mut source)?;
    carry_out::moves_of_folders(&mut merged, &mut source);
    // After the line above, which unites what two versions of one time leave
    // out of the report, so that only what really differs is archived.
    archive_what_time_replaces(&mut merged, &mut source, &settled, &mut contents)?;

    // The merge gives equal contents one number. Right before the histories
    // are held on to, which name them and are put back afterwards.
    merged.share_equal_attachments();
    source.share_equal_attachments();
    let histories = history::settle(&merged, &source);
    let log = merged
        .merge(&source)
        .map_err(|error| ApplyError::DatabaseMerge(error.to_string()))?;
    // The fork warns both for outcomes it already resolved by documented
    // policy and for genuinely lossy ones. Only the lossy ones may abort:
    // a policy-resolved warning's trigger lives in the remote file (e.g.
    // another client wrote entries without LocationChanged timestamps), so
    // treating it as fatal re-fails every retry identically and wedges sync
    // permanently with no user remedy.
    let lossy: Vec<String> = log
        .warnings
        .iter()
        .filter(|warning| !warning_is_harmless(warning, local, remote))
        .map(MergeWarning::to_string)
        .collect();
    if !lossy.is_empty() {
        return Err(ApplyError::DatabaseMergeWarnings(lossy.join("; ")));
    }

    carry_markers(&mut merged, local, remote);
    deleted::keep_the_latest(&mut merged);
    reunite_recycle_bins(&mut merged, [local, remote]);

    history::apply(&mut merged, histories);
    let stayed = report
        .plan
        .gone
        .iter()
        .filter_map(deleted::Gone::has_stayed);
    answered::unite(&mut merged, [local, remote], given, stayed);
    carry_out::unite_the_covers(&mut merged, [local, remote], &report.plan);
    for gone in to_trash {
        carry_out::throw_away(&mut merged, gone);
    }
    raise_what_is_too_deep(&mut merged);
    // The merged database is saved directly (no document mutation runs in
    // between), and both sides' histories are now one - trim here or repeated
    // conflicts grow entries past the vault's HistoryMaxItems.
    history::enforce_limits(&mut merged);
    // As the other devices will read it from the file. A list that stood in
    // another order there let two of them drop each other's versions for ever.
    history::put_in_order(&mut merged);

    Ok(merged)
}

/// Warnings the fork emits for situations it already resolved without
/// dropping data: same-second diverged history versions (both are kept),
/// missing history-entry timestamps (deterministic substitutes inside a list
/// that is unioned anyway), missing history at all (an empty default), and
/// the root group, which cannot move anywhere.
///
/// Everything else stays fatal, because each remaining variant silently
/// discards a remote change: a dropped entry, a dropped move, a move whose
/// direction could not be decided and so keeps the local location for the
/// next upload to impose, or a missing timestamp on a *current* object, where
/// the substitute decides a comparison the file did not.
///
/// Matched on the fork's `MergeWarning` enum. This used to read the message
/// text with `starts_with`, `contains` and word positions, which would have
/// flipped a fatal warning to harmless, silently, the first time the fork
/// reworded a sentence.
fn warning_is_policy_resolved(warning: &MergeWarning) -> bool {
    matches!(
        warning,
        MergeWarning::DivergedHistory { .. }
            | MergeWarning::MissingHistoryTimestamp { .. }
            | MergeWarning::NoHistory { .. }
            | MergeWarning::CannotMoveRootGroup { .. }
    )
}

/// Extends `warning_is_policy_resolved` with a divergence check for
/// missing-timestamp warnings on *current* entries/groups: the fork emits
/// those before ever comparing the object, so a legacy entry that is
/// byte-identical on both sides would otherwise make every merge attempt
/// fatal forever - while a genuinely divergent one must stay fatal (the
/// epoch substitute would silently pick a winner). The comparison mirrors
/// the pinned fork's own divergence checks, apart from what `diff` itself
/// leaves out (see `entry_content_eq`): timestamps and history never
/// define current-entry content, while group membership and parent location
/// are merged independently. A parent difference is accepted only when the
/// location timestamps identify one strictly newer side; missing location
/// timestamps also produce a separate fatal move warning.
fn warning_is_harmless(warning: &MergeWarning, local: &Database, remote: &Database) -> bool {
    if warning_is_policy_resolved(warning) {
        return true;
    }
    match warning {
        MergeWarning::MissingEntryTimestamp { entry, .. } => {
            match (local.entry(*entry), remote.entry(*entry)) {
                (Some(local), Some(remote)) => entry_content_eq(&local, &remote),
                _ => false,
            }
        }
        MergeWarning::MissingGroupTimestamp { group, .. } => {
            match (local.group(*group), remote.group(*group)) {
                (Some(local), Some(remote)) => group_content_eq(&local, &remote),
                _ => false,
            }
        }
        _ => false,
    }
}

/// KeePass2/KeePassXC always write an explicit `<IconID>` (0 "Key" for
/// entries, 48 "Folder" for groups), while our pinned keepass fork omits the
/// element when the icon is unset. Both spellings mean "default icon", so
/// comparing them strictly would flag every entry of a foreign-written vault
/// as diverged. Normalise the explicit default to `None` before comparing.
const DEFAULT_ENTRY_ICON: usize = 0;
const DEFAULT_GROUP_ICON: usize = 48;

/// What an icon reference shows, which is what two copies of one object
/// are compared on.
///
/// The id behind a custom icon is bookkeeping. The merge lets a reference
/// share a picture the other copy already holds under its own id, so one
/// round trip leaves both copies showing the same favicon under two ids,
/// with the object's clock untouched. Compared by id, that asked about
/// every entry with a favicon, and either answer changed nothing on
/// screen. Two spellings of the default icon are one icon the same way:
/// KeePass writes the index out, the fork omits it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum IconShown<'a> {
    Default,
    BuiltIn(usize),
    Picture(Cow<'a, [u8]>),
    /// A custom icon whose picture this file does not hold, so the id is
    /// all there is to compare.
    Unresolved(CustomIconId),
}

impl<'a> IconShown<'a> {
    fn of(icon: Option<&Icon>, custom: Option<&'a CustomIcon>, default_index: usize) -> Self {
        match icon {
            None => Self::Default,
            Some(Icon::BuiltIn(index)) if *index == default_index => Self::Default,
            Some(Icon::BuiltIn(index)) => Self::BuiltIn(*index),
            Some(Icon::Custom(id)) => custom.map_or(Self::Unresolved(*id), |icon| {
                Self::Picture(Cow::Borrowed(icon.data.as_slice()))
            }),
        }
    }

    fn into_owned(self) -> IconShown<'static> {
        match self {
            Self::Picture(picture) => IconShown::Picture(Cow::Owned(picture.into_owned())),
            Self::Default => IconShown::Default,
            Self::BuiltIn(index) => IconShown::BuiltIn(index),
            Self::Unresolved(id) => IconShown::Unresolved(id),
        }
    }
}

pub(super) fn entry_icons_equivalent(local: &EntryRef<'_>, remote: &EntryRef<'_>) -> bool {
    let (ours, theirs) = (local.custom_icon(), remote.custom_icon());
    IconShown::of(local.icon(), ours.as_deref(), DEFAULT_ENTRY_ICON)
        == IconShown::of(remote.icon(), theirs.as_deref(), DEFAULT_ENTRY_ICON)
}

fn group_icons_equivalent(local: &GroupRef<'_>, remote: &GroupRef<'_>) -> bool {
    let (ours, theirs) = (local.custom_icon(), remote.custom_icon());
    IconShown::of(local.icon(), ours.as_deref(), DEFAULT_GROUP_ICON)
        == IconShown::of(remote.icon(), theirs.as_deref(), DEFAULT_GROUP_ICON)
}

/// Some KeePass clients serialize an absent `PreviousParentGroup` as the nil
/// UUID while others omit the element. Both mean that the item has no former
/// parent.
///
/// Used only for the *group* structural-writeback check. Entry-level
/// `previous_parent_group` is excluded from conflict detection entirely:
/// it is invisible restore-location metadata that KeePass2's own merge
/// resolves silently, and vaults saved by FerrisPass before the fork
/// round-tripped the field (pre-0.7) have it stripped on every entry -
/// comparing it would re-conflict a whole foreign-written vault forever.
fn previous_groups_equivalent(local: Option<GroupId>, remote: Option<GroupId>) -> bool {
    group_uuids_equivalent(local.map(|id| id.uuid()), remote.map(|id| id.uuid()))
}

fn group_uuids_equivalent(local: Option<Uuid>, remote: Option<Uuid>) -> bool {
    normalised_group_uuid(local) == normalised_group_uuid(remote)
}

/// Some clients serialize "no such group" as the nil UUID, others omit the
/// element. Both mean the same thing, in `PreviousParentGroup` and in the
/// metadata pointers alike.
fn normalised_group_uuid(id: Option<Uuid>) -> Option<Uuid> {
    id.filter(|id| !id.is_nil())
}

/// Plugin data and Auto-Type go through the same comparison `diff` uses. A
/// pair that differs only in what that comparison leaves out was never shown
/// to the user, and a raw comparison here turned it into a merge that failed
/// on every retry. On a tie `reconcile_unsurfaced_metadata` has already given
/// both sides the union, so whichever side the fork keeps loses nothing.
fn entry_content_eq(local: &EntryRef<'_>, remote: &EntryRef<'_>) -> bool {
    entry_location_is_resolved(local, remote) && entry_holds_the_same(local, remote)
}

/// The same without the folder it is in.
fn entry_holds_the_same(local: &EntryRef<'_>, remote: &EntryRef<'_>) -> bool {
    local.fields == remote.fields
        && autotype_equivalent(local.autotype.as_ref(), remote.autotype.as_ref())
        && local.tags == remote.tags
        && custom_data_equivalent(&local.custom_data, &remote.custom_data)
        && entry_icons_equivalent(local, remote)
        && local.foreground_color == remote.foreground_color
        && local.background_color == remote.background_color
        && local.override_url == remote.override_url
        && local.quality_check == remote.quality_check
        && (local.attachments().next().is_none() && remote.attachments().next().is_none()
            || attachment_fingerprint(local) == attachment_fingerprint(remote))
}

fn entry_location_is_resolved(local: &EntryRef<'_>, remote: &EntryRef<'_>) -> bool {
    local.parent().id() == remote.parent().id()
        || matches!(
            (local.times.location_changed, remote.times.location_changed),
            (Some(local_changed), Some(remote_changed)) if local_changed != remote_changed
        )
}

fn attachment_fingerprint(entry: &EntryRef<'_>) -> Vec<AttachmentFingerprint> {
    let mut attachments: Vec<_> = entry
        .named_attachments()
        .map(|(name, attachment)| AttachmentFingerprint {
            name: name.to_string(),
            protected: attachment.data.is_protected(),
            data: attachment.data.get().clone(),
        })
        .collect();
    attachments.sort_by(|left, right| left.name.cmp(&right.name));
    attachments
}

fn group_content_eq(local: &GroupRef<'_>, remote: &GroupRef<'_>) -> bool {
    group_location_is_resolved(local, remote)
        && local.name == remote.name
        && local.notes == remote.notes
        && group_icons_equivalent(local, remote)
        && custom_data_equivalent(&local.custom_data, &remote.custom_data)
        && local.is_expanded == remote.is_expanded
        && local.default_autotype_sequence == remote.default_autotype_sequence
        && local.enable_autotype == remote.enable_autotype
        && local.enable_searching == remote.enable_searching
        && local.tags == remote.tags
}

fn group_location_is_resolved(local: &GroupRef<'_>, remote: &GroupRef<'_>) -> bool {
    local.parent().map(|parent| parent.id()) == remote.parent().map(|parent| parent.id())
        || matches!(
            (local.times.location_changed, remote.times.location_changed),
            (Some(local_changed), Some(remote_changed)) if local_changed != remote_changed
        )
}

/// Archive what an entry holds in the copy with the older time, for every
/// entry that was not settled before. The report leaves some of them out, the
/// ones in the Recycle Bin for example, and the fork archives only what it
/// replaces in ours: a password changed here and an entry deleted there later
/// left no trace of the change when the other device did the merge.
fn archive_what_time_replaces(
    local: &mut Database,
    remote: &mut Database,
    settled: &HashSet<EntryId>,
    contents: &mut [Contents; 2],
) -> Result<(), ApplyError> {
    let now = Times::now();
    let replaced: Vec<(EntryId, Side)> = local
        .iter_all_entries()
        .filter_map(|ours| {
            let theirs = remote.entry(ours.id())?;
            let their_time = theirs.times.last_modification;
            let their_time = their_time.unwrap_or_else(Times::epoch);
            // As the fork reads a time that is missing: the one of now.
            let our_time = ours.times.last_modification;
            let our_time = our_time.or((now > their_time).then_some(now));
            let winner = match our_time.cmp(&Some(their_time)) {
                std::cmp::Ordering::Greater => Side::Local,
                std::cmp::Ordering::Less => Side::Remote,
                std::cmp::Ordering::Equal => return None,
            };
            (!settled.contains(&ours.id())).then_some((ours.id(), winner))
        })
        .collect();
    for (id, winner) in replaced {
        archive_the_losing_version(local, remote, id, winner, contents)?;
        // The other side can have the time of now, or that of a clock that is a
        // second ahead. The fork would take the two for one time, and refuse.
        if winner == Side::Remote
            && let Some(mut entry) = local.entry_mut(id)
        {
            let time = &mut entry.times.last_modification;
            *time = time.or(Some(Times::epoch()));
        }
    }
    Ok(())
}

/// Asked before anybody has to answer anything.
pub(crate) fn can_be_merged(local: &Database, remote: &Database) -> Result<(), ApplyError> {
    if local.root().id() != remote.root().id() {
        return Err(ApplyError::DifferentRoots);
    }

    Ok(())
}

/// Groups whose user-authored content diverged and whose timestamps cannot
/// rank them: tied, missing, or implausibly far in the future.
///
/// The future case matters as much as the tie. Group content has no
/// last-write-wins path in this module at all; the fork merges groups by
/// timestamp, so anyone who can write the shared file could stamp a group
/// rename with the year 2099 and have it replace everyone else's, with
/// nothing shown to anyone. Ranked timestamps are left to the fork.
fn group_conflicts(
    local: &Database,
    remote: &Database,
    known: &Known,
    settled: &mut Vec<decide::FolderPlan>,
) -> Vec<(GroupConflict, Question)> {
    let mut conflicts: Vec<(GroupConflict, Question)> = local
        .iter_all_groups()
        .filter_map(|local_group| {
            let remote_group = remote.group(local_group.id())?;
            // Two independent reasons, each with its own clock. Content is
            // ranked by `last_modification`, where the group sits by
            // `location_changed`, and either can tie on its own.
            let thing = Thing::Folder(local_group.id().uuid());
            let open = known.open_about(&thing);
            let content = group_content_differs(&local_group, &remote_group)
                .then(|| decide::content_of_folder([&local_group, &remote_group], open.content))
                .flatten();
            let moved = local_group.parent().map(|parent| parent.id())
                != remote_group.parent().map(|parent| parent.id());
            let place = || decide::place_of_folder(&local_group, &remote_group, known);
            let place = match moved.then(place).flatten() {
                Some(Ok(plan)) => {
                    settled.push(plan);
                    None
                }
                Some(Err(why)) => Some(why),
                None => None,
            };
            if content.is_none() && place.is_none() {
                return None;
            }
            // Only what the answer decides. The other one goes by its time.
            let mut fields = Vec::new();
            if content.is_some() {
                fields = group_field_diffs(&local_group, &remote_group);
            }
            if place.is_some() {
                let ours = local_group.parent().map(|parent| parent.id());
                let theirs = remote_group.parent().map(|parent| parent.id());
                let (here, there) = match (ours, theirs) {
                    (Some(ours), Some(theirs)) => location_pair(local, remote, ours, theirs),
                    _ => (
                        group_location(local, local_group.id()),
                        group_location(remote, remote_group.id()),
                    ),
                };
                fields.insert(
                    0,
                    FieldDiff {
                        sides_read_alike: false,
                        differs: true,
                        label: FieldName::Location,
                        local: here,
                        remote: there,
                    },
                );
            }
            let conflict = GroupConflict {
                id: local_group.id().to_string(),
                name: local_group.name.clone(),
                path: group_ancestry(local, local_group.id()),
                fields,
            };
            let question = ask::about_folder(&local_group, &remote_group, content, place);
            Some((conflict, question))
        })
        .collect();
    conflicts.sort_by_cached_key(|(one, _)| (ByName::of(&one.name), one.id.clone()));
    conflicts
}

/// The two places a row is asking about, told apart.
///
/// Each side is read from its own database, because a group can exist in only
/// one of them. Two groups can then share a name, on one side or across the
/// two, and the row would show the same text twice and say nothing about the
/// choice it was asking for. The id is added only when it is needed.
fn location_pair(
    local: &Database,
    remote: &Database,
    ours: GroupId,
    theirs: GroupId,
) -> (String, String) {
    let here = group_location_of(local, ours);
    let there = group_location_of(remote, theirs);
    if here != there {
        return (here, there);
    }
    // The whole uuid: a prefix is short enough that two groups could be made
    // to share one, and this row exists to tell two places apart.
    let tagged = |location: String, id: GroupId| format!("{location} ({})", id.uuid());
    (tagged(here, ours), tagged(there, theirs))
}

/// Where an object sits when that object is inside `id`, as a person reads
/// it: the group's own path, then the group itself.
fn group_location_of(db: &Database, id: GroupId) -> String {
    let Some(group) = db.group(id).filter(|group| group.parent().is_some()) else {
        return words::top_level();
    };
    let mut path = group_ancestry(db, id);
    // A group can carry no name, and two of them then read the same. The row
    // exists so a person can tell one place from another, so an id is with it.
    path.push(words::folder(&group.name, id.uuid()));
    words::place(&path)
}

/// Where a group sits, as a person would read it.
fn group_location(db: &Database, id: GroupId) -> String {
    words::place(&group_ancestry(db, id))
}

/// Ancestor names from the root down, excluding the group itself. Two groups
/// can share a name, and a conflict row that only says "Banking" does not
/// tell the user which one they are deciding about.
fn group_ancestry(db: &Database, id: GroupId) -> Vec<String> {
    let mut path = Vec::new();
    let mut next = db
        .group(id)
        .and_then(|group| group.parent().map(|p| p.id()));
    while let Some(parent_id) = next {
        let Some(parent) = db.group(parent_id) else {
            break;
        };
        path.push(parent.name.clone());
        next = parent.parent().map(|p| p.id());
    }
    path.reverse();
    path
}

/// What a question about a group is made of. Same shape as the rows of an
/// entry, so both go one way.
fn group_field_diffs(local: &GroupRef<'_>, remote: &GroupRef<'_>) -> Vec<FieldDiff> {
    // An unset value and an empty one are two different things, and quoting
    // is what keeps them, and a value that contains the separators, apart.
    fn optional(value: &Option<String>) -> String {
        unset_or(value.as_ref())
    }
    /// An Auto-Type sequence is free text and can hold a literal the user
    /// typed in, which on this screen is a credential in front of whoever is
    /// looking at it. The placeholders stay: they are the part that says what
    /// the sequence does, and they hold nothing.
    fn sequence(value: &Option<String>) -> String {
        value.as_deref().map_or_else(
            words::not_set,
            crate::autotype::sequence::redact_sequence_literals,
        )
    }
    fn tri_state(value: &Option<bool>) -> String {
        words::inherited(*value)
    }
    #[allow(clippy::ptr_arg)] // the closure is handed a &Vec by `diff_row`
    fn tags(tags: &Vec<String>) -> String {
        tags.iter()
            .map(|tag| format!("{tag:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
    fn icon_row(group: &GroupRef<'_>) -> String {
        match group.icon() {
            Some(Icon::BuiltIn(index)) => words::built_in_icon(*index),
            // Two pictures can share a name, or have none, and the row then
            // falls back to naming the sides.
            Some(Icon::Custom(_)) => words::own_image(
                group
                    .custom_icon()
                    .and_then(|icon| icon.name.clone())
                    .as_deref(),
            ),
            None => words::default_icon(),
        }
    }

    vec![
        diff_row(FieldName::Name, &local.name, &remote.name, Clone::clone),
        // Compared on the picture, as everywhere: one id can mean two
        // pictures until the merge separates them, and two ids one picture
        // once it has. The name is this row's alone.
        {
            let (ours, theirs) = (local.custom_icon(), remote.custom_icon());
            FieldDiff {
                sides_read_alike: false,
                differs: !group_icons_equivalent(local, remote)
                    || ours.as_ref().map(|icon| &icon.name)
                        != theirs.as_ref().map(|icon| &icon.name),
                label: FieldName::Icon,
                local: String::new(),
                remote: String::new(),
            }
            .with_values(icon_row(local), icon_row(remote))
        },
        diff_row(
            FieldName::Expires,
            &in_force_expiry(&local.times),
            &in_force_expiry(&remote.times),
            |at| expiry_row(*at),
        ),
        diff_row(FieldName::Notes, &local.notes, &remote.notes, optional),
        diff_row(FieldName::Tags, &local.tags, &remote.tags, tags),
        diff_row(
            FieldName::AutoTypeSequence,
            &local.default_autotype_sequence,
            &remote.default_autotype_sequence,
            sequence,
        ),
        diff_row(
            FieldName::AutoTypeEnabled,
            &local.enable_autotype,
            &remote.enable_autotype,
            tri_state,
        ),
        diff_row(
            FieldName::Searchable,
            &local.enable_searching,
            &remote.enable_searching,
            tri_state,
        ),
        // Plugin data counts as content, so a difference here can be the only
        // reason a group is asked about. Without a row the screen showed an
        // empty list and the answer discarded the other side's keys for good:
        // a group keeps no history to recover them from.
        diff_row(
            FieldName::PluginData,
            &compared_custom_data(&local.custom_data),
            &compared_custom_data(&remote.custom_data),
            |items| custom_data_summary(items),
        ),
    ]
    .into_iter()
    .filter(|diff| diff.differs)
    .collect()
}

fn group_with_uuid(database: &Database, id: Uuid) -> Option<GroupId> {
    database
        .iter_all_groups()
        .map(|group| group.id())
        .find(|group_id| group_id.uuid() == id)
}

/// An unset value and an empty one are two different things, and a row that
/// renders both as nothing stops saying which one is being chosen.
fn unset_or(value: Option<&String>) -> String {
    value.cloned().unwrap_or_else(words::not_set)
}

/// An expiry date only counts while it is in force, here as everywhere.
fn in_force_expiry(times: &Times) -> Option<NaiveDateTime> {
    times
        .expires
        .unwrap_or(false)
        .then_some(times.expiry)
        .flatten()
}

/// To the second: that is what KDBX stores and what the comparison uses, and
/// two dates inside one minute read alike without it. A vault has its times in
/// UTC, and a person reads them as those of this Mac.
fn expiry_row(at: Option<NaiveDateTime>) -> String {
    at.map_or_else(words::never, |at| {
        let at = at.and_utc().with_timezone(&chrono::Local);
        at.format("%Y-%m-%d %H:%M:%S").to_string()
    })
}

/// One conflict row, decided on the values and rendered for a person.
///
/// Two rules, and enforcing them in one place is why this exists at all.
/// Whether the row differs is decided on the values, never on the text: a
/// rendering that maps two different values onto one string would otherwise
/// drop the row, and the answer would then discard one of them in silence.
/// And when they do differ, the two cells must not read alike, or the screen
/// asks a question without showing it. Where the rendering cannot tell them
/// apart, [`FieldDiff::with_sides_told_apart`] names the sides.
fn diff_row<T: PartialEq>(
    label: FieldName,
    local: &T,
    remote: &T,
    render: impl Fn(&T) -> String,
) -> FieldDiff {
    FieldDiff {
        sides_read_alike: false,
        differs: local != remote,
        label,
        local: render(local),
        remote: render(remote),
    }
    .with_sides_told_apart()
}

impl FieldDiff {
    /// Keep the decision, replace the rendering. For a row whose two sides
    /// are compared on one value but shown as two different things.
    fn with_values(self, local: String, remote: String) -> Self {
        Self {
            local,
            remote,
            ..self
        }
        .with_sides_told_apart()
    }

    /// The last resort when a rendering cannot show what the difference is.
    ///
    /// Deriving the marker from the value was the obvious idea and the wrong
    /// one: a digest of a password or an attachment, shown on screen, is an
    /// offline oracle against exactly the content the row is refusing to
    /// display. The marker says nothing about the value. The row is already
    /// flagged as differing, so naming the sides is enough to stop it asking
    /// a question it has not shown.
    fn with_sides_told_apart(self) -> Self {
        if !self.differs || self.local != self.remote {
            return self;
        }
        Self {
            local: Side::Local.told_apart(&self.local),
            remote: Side::Remote.told_apart(&self.remote),
            sides_read_alike: true,
            ..self
        }
    }
}

/// Plugin data as one line, sorted so two sides that hold the same keys read
/// the same. Values are described rather than dumped: they are opaque to this
/// application, and the row exists to tell two sets apart.
fn custom_data_summary(items: &BTreeMap<&String, &Option<CustomDataValue>>) -> String {
    // Quoted, because a key or a value may contain the separators. Without
    // that, one key called `a = 1, b` reads exactly like two keys `a` and
    // `b`, and the row stops telling the two sides apart.
    words::list(items.iter().map(|(key, value)| match value {
        None => format!("{key:?} {}", words::not_set()),
        // Redacted, not shown: see `custom_data_value`. Two values of one
        // size then read alike, and the row names its sides instead.
        Some(CustomDataValue::String(value)) => format!("{key:?} = {}", redact(value)),
        Some(CustomDataValue::Binary(bytes)) => {
            format!("{key:?} = {}", words::hidden_bytes(bytes.len()))
        }
    }))
}

/// Content the user authored, as opposed to view state a client may rewrite
/// without bumping the modification time (`IsExpanded`, icon spelling,
/// previous-parent normalisation). The tie-break resolves both, but only a
/// content tie means a real edit is being set aside, so `diff` reports those
/// separately through the same predicate.
fn group_content_differs(a: &GroupRef<'_>, b: &GroupRef<'_>) -> bool {
    a.name != b.name
        || a.notes != b.notes
        || !custom_data_equivalent(&a.custom_data, &b.custom_data)
        || a.tags != b.tags
        || a.default_autotype_sequence != b.default_autotype_sequence
        || a.enable_autotype != b.enable_autotype
        || a.enable_searching != b.enable_searching
        // Both are things a person picked, and both were missing here, so a
        // tie on either was resolved in this copy's favour and uploaded over
        // the other one. Each is compared through the same normalisation the
        // rest of the module uses: two spellings of the default icon are one
        // icon, and a date that is not in force is not a date.
        || !group_icons_equivalent(a, b)
        || !expiry_equivalent(&a.times, &b.times)
}

/// An entry and a group carry an icon the same way. Addressed by id rather
/// than by handle, so one alignment can write to both databases in turn.
trait HasIcon: Copy {
    fn write_icon(self, db: &mut Database, icon: Option<&Icon>) -> Result<(), ApplyError>;
}

impl HasIcon for EntryId {
    fn write_icon(self, db: &mut Database, icon: Option<&Icon>) -> Result<(), ApplyError> {
        let Some(mut entry) = db.entry_mut(self) else {
            return Ok(());
        };
        match icon {
            Some(Icon::BuiltIn(index)) => entry.set_icon_builtin(*index),
            Some(Icon::Custom(id)) => entry.set_icon_custom(*id).map_err(|_| unrecoverable(*id))?,
            None => entry.set_icon_none(),
        }
        Ok(())
    }
}

impl HasIcon for GroupId {
    fn write_icon(self, db: &mut Database, icon: Option<&Icon>) -> Result<(), ApplyError> {
        let Some(mut group) = db.group_mut(self) else {
            return Ok(());
        };
        match icon {
            Some(Icon::BuiltIn(index)) => group.set_icon_builtin(*index),
            Some(Icon::Custom(id)) => group.set_icon_custom(*id).map_err(|_| unrecoverable(*id))?,
            None => group.set_icon_none(),
        }
        Ok(())
    }
}

fn unrecoverable(icon: CustomIconId) -> ApplyError {
    ApplyError::CustomIconUnrecoverable {
        id: icon.to_string(),
    }
}

/// Give both copies of `id` one reference for a picture they already show,
/// so the fork's tie check sees one icon.
///
/// The source copy takes the merged copy's reference. The id comes back
/// changed when the source keeps a different picture under it: the picture
/// then went in under a fresh id, and the merged copy follows, so both hold
/// it under an id neither used before.
fn share_icon(
    merged: &mut Database,
    source: &mut Database,
    id: impl HasIcon,
    shown: Option<&Icon>,
) -> Result<(), ApplyError> {
    let shared = reference_to_share(source, merged, shown)?;
    id.write_icon(source, shared.as_ref())?;
    if shared.as_ref() != shown {
        let followed = reference_to_share(merged, source, shared.as_ref())?;
        id.write_icon(merged, followed.as_ref())?;
    }
    Ok(())
}

/// The reference `target` can write for what `from` shows as `shown`. A
/// custom icon's picture has to be in `target`'s table first: `set_icon_custom`
/// clears the current icon and only then rejects an id it does not hold.
fn reference_to_share(
    target: &mut Database,
    from: &Database,
    shown: Option<&Icon>,
) -> Result<Option<Icon>, ApplyError> {
    match shown {
        Some(Icon::Custom(icon)) => target
            .adopt_custom_icon_from(from, *icon)
            .map(|adopted| Some(Icon::Custom(adopted)))
            .ok_or_else(|| unrecoverable(*icon)),
        other => Ok(other.cloned()),
    }
}

/// The pinned fork's `Database::merge` fails closed when two entries or
/// groups share a last-modification timestamp but differ on *any* field.
/// Divergences FerrisPass deliberately does not surface as conflicts -
/// default-icon spelling, previous-parent restore metadata, and what
/// KeePassXC writes on its own (generated plugin data, undated plugin data,
/// its default Auto-Type block) - would therefore wedge the merge with "have
/// the same modification time but have diverged". Align them on both sides
/// before merging. Direction: a real previous-parent UUID wins over an
/// absent one (healing vaults whose pre-0.7 saves stripped the field),
/// plugin data and Auto-Type take the union so that neither side loses a
/// key, an item time or a block, otherwise the local (merged)
/// representation wins. Pairs whose timestamps differ are left alone - the
/// fork resolves those wholesale by the newer side.
///
/// Plugin data and Auto-Type are no exception, although the older side's
/// generated keys and item times are then gone. When the remote copy of an
/// entry is newer, the fork archives the local one unless it equals the
/// newest archived version, and `archive_what_time_replaces` archives the
/// older one of either copy. Uniting the two here would make a version nobody
/// ever had out of it. Groups keep no history, but follow the same
/// rule, so that one rule covers both. A pair dated on one side only is left
/// alone too: the fork keeps the local copy unless the remote one is dated
/// in the future, and `entry_content_eq` or `group_content_eq` has checked
/// that the two agree on everything that is compared. Markers are the one
/// part of plugin data no side may lose, and `carry_markers` brings them
/// back after the merge, for every pair.
fn reconcile_unsurfaced_metadata(
    merged: &mut Database,
    source: &mut Database,
) -> Result<(), ApplyError> {
    fn canonical_previous_parent(
        merged_value: Option<GroupId>,
        source_value: Option<GroupId>,
    ) -> Option<GroupId> {
        merged_value
            .filter(|id| !id.uuid().is_nil())
            .or(source_value.filter(|id| !id.uuid().is_nil()))
    }

    let entry_ids: Vec<EntryId> = merged.iter_all_entries().map(|entry| entry.id()).collect();
    for id in entry_ids {
        let Some(merged_entry) = merged.entry(id) else {
            continue;
        };
        let Some(source_entry) = source.entry(id) else {
            continue;
        };
        // The epoch says as little as no time. The fork takes our missing time
        // for now and theirs for the epoch, but neither copy is known to be
        // the later one. Left alone, a copy without a time would win on its
        // own device and archive the other one, for differences nobody is
        // shown.
        let time = |entry: &EntryRef<'_>| entry.times.last_modification.unwrap_or(Times::epoch());
        if time(&merged_entry) != time(&source_entry) {
            continue;
        }
        let our_move = merged_entry.times.location_changed;
        let move_order = our_move.cmp(&source_entry.times.location_changed);
        let merged_icon = merged_entry.icon().cloned();
        let references_differ = merged_entry.icon() != source_entry.icon();
        let icons_agree = entry_icons_equivalent(&merged_entry, &source_entry);
        let merged_prev = merged_entry.previous_parent_group;
        let source_prev = source_entry.previous_parent_group;
        let custom_data = united_custom_data(&merged_entry.custom_data, &source_entry.custom_data);
        let autotype = united_autotype(
            merged_entry.autotype.as_ref(),
            source_entry.autotype.as_ref(),
        );

        let canonical_prev = if move_order.is_lt() {
            canonical_previous_parent(source_prev, merged_prev)
        } else {
            canonical_previous_parent(merged_prev, source_prev)
        };
        if merged_prev != canonical_prev
            && let Some(mut entry) = merged.entry_mut(id)
        {
            entry.previous_parent_group = canonical_prev;
        }
        if source_prev != canonical_prev
            && let Some(mut entry) = source.entry_mut(id)
        {
            entry.previous_parent_group = canonical_prev;
        }

        if references_differ && icons_agree {
            share_icon(merged, source, id, merged_icon.as_ref())?;
        }

        for db in [&mut *merged, &mut *source] {
            let Some(mut entry) = db.entry_mut(id) else {
                continue;
            };
            if let Some(custom_data) = &custom_data {
                entry.custom_data = custom_data.clone();
            }
            if let Some(autotype) = &autotype {
                entry.autotype = Some(autotype.clone());
            }
        }
    }

    let group_ids: Vec<GroupId> = merged.iter_all_groups().map(|group| group.id()).collect();
    for id in group_ids {
        let Some(merged_group) = merged.group(id) else {
            continue;
        };
        let Some(source_group) = source.group(id) else {
            continue;
        };
        if merged_group.times.last_modification != source_group.times.last_modification {
            continue;
        }
        let merged_icon = merged_group.icon().cloned();
        let references_differ = merged_group.icon() != source_group.icon();
        let icons_agree = group_icons_equivalent(&merged_group, &source_group);
        let merged_prev = merged_group.previous_parent_group;
        let source_prev = source_group.previous_parent_group;
        let custom_data = united_custom_data(&merged_group.custom_data, &source_group.custom_data);

        let canonical_prev = canonical_previous_parent(merged_prev, source_prev);
        if merged_prev != canonical_prev
            && let Some(mut group) = merged.group_mut(id)
        {
            group.previous_parent_group = canonical_prev;
        }
        if source_prev != canonical_prev
            && let Some(mut group) = source.group_mut(id)
        {
            group.previous_parent_group = canonical_prev;
        }

        if references_differ && icons_agree {
            share_icon(merged, source, id, merged_icon.as_ref())?;
        }

        if let Some(custom_data) = custom_data {
            for db in [&mut *merged, &mut *source] {
                if let Some(mut group) = db.group_mut(id) {
                    group.custom_data = custom_data.clone();
                }
            }
        }

        // Nothing is stamped as modified here any more. A tied group reaching
        // this point can only differ on bookkeeping: its icon reference was
        // just aligned above, its previous parent normalised, and the fork
        // ignores `IsExpanded` and `LastTopVisibleEntry` itself. A tie on the
        // name, notes, tags or settings never gets here, because a group
        // conflict is settled in `apply_picks` and that demotes the losing
        // side's clock.
        //
        // Buying past the fork's check with a fresh modification time cost
        // more than it bought: the stamp outlived the merge, and the next
        // sync read a collapsed twisty as an edit newer than somebody's
        // rename.
    }
    Ok(())
}

/// The plugin data both copies of a tied object get when they differ only in
/// what the comparison leaves out, or `None` when there is nothing to align.
///
/// Every key either side holds is kept, and where both hold one,
/// `later_item` stands. The values agree on every compared key, so only a
/// generated key or a marker can hold two values here. KeePassXC writes the
/// generated ones afresh anyway, and `carry_markers` settles a marker after
/// the merge.
fn united_custom_data(
    ours: &HashMap<String, CustomDataItem>,
    theirs: &HashMap<String, CustomDataItem>,
) -> Option<HashMap<String, CustomDataItem>> {
    if ours == theirs || !custom_data_equivalent(ours, theirs) {
        return None;
    }
    let mut united = theirs.clone();
    for (key, item) in ours {
        let stands = theirs
            .get(key)
            .map_or(item, |theirs| later_item(item, theirs));
        united.insert(key.clone(), stands.clone());
    }
    Some(united)
}

/// The item dated later, ours on a tie. For one value with two item times
/// the later one is when that value was last set, and keeping ours
/// regardless made the result depend on which copy was local. `None` orders
/// before any date, so an undated item never wins.
fn later_item<'a>(ours: &'a CustomDataItem, theirs: &'a CustomDataItem) -> &'a CustomDataItem {
    if theirs.last_modification_time > ours.last_modification_time {
        theirs
    } else {
        ours
    }
}

/// Which of two items under one marker stands, ours being this copy's and
/// theirs the remote copy's.
///
/// One value keeps its later item time, as everywhere. Two values keep ours
/// only when its item time is believable and strictly later (see
/// `timestamp_winner`), and theirs otherwise: on a tie, when either side has
/// no time, and when one is a time nobody could have written yet. KeePassXC
/// drops these item times on every save, so after one the remote copy
/// decides. What that can cost is one of two values of a marker, never
/// anything this version shows.
fn standing_marker<'a>(ours: &'a CustomDataItem, theirs: &'a CustomDataItem) -> &'a CustomDataItem {
    if ours.value == theirs.value {
        return later_item(ours, theirs);
    }
    match timestamp_winner(ours.last_modification_time, theirs.last_modification_time) {
        Some(Side::Local) => ours,
        _ => theirs,
    }
}

/// Give every entry, every group and the database in the merged result the
/// markers either copy held.
///
/// The merge takes an entry or a group from one copy as a whole: the newer
/// one, or the one the user picked. That copy need not hold the markers the
/// other one did, and since nothing compares markers, nothing would ever
/// have brought them back. The database's own plugin data is merged per key
/// already, but where the item times cannot decide, the fork keeps this
/// copy's value and `standing_marker` the remote one. So a key only one copy
/// holds is kept everywhere, and two items under one key go by
/// `standing_marker`.
///
/// Done after the merge rather than before it, so the fork archives exactly
/// the versions `diff` saw. A marker added to the older copy beforehand would
/// make it differ from the version just archived for it, and the fork would
/// archive it a second time. No modification time moves, and archived
/// versions keep what they held.
fn carry_markers(merged: &mut Database, local: &Database, remote: &Database) {
    let entry_ids: Vec<EntryId> = merged.iter_all_entries().map(|entry| entry.id()).collect();
    for id in entry_ids {
        let markers = {
            let (ours, theirs) = (local.entry(id), remote.entry(id));
            united_markers(
                ours.as_ref().map(|entry| &entry.custom_data),
                theirs.as_ref().map(|entry| &entry.custom_data),
            )
        };
        if let Some(mut entry) = merged.entry_mut(id) {
            entry.custom_data.extend(markers);
        }
    }

    let group_ids: Vec<GroupId> = merged.iter_all_groups().map(|group| group.id()).collect();
    for id in group_ids {
        let markers = {
            let (ours, theirs) = (local.group(id), remote.group(id));
            united_markers(
                ours.as_ref().map(|group| &group.custom_data),
                theirs.as_ref().map(|group| &group.custom_data),
            )
        };
        if let Some(mut group) = merged.group_mut(id) {
            group.custom_data.extend(markers);
        }
    }

    let markers = united_markers(
        Some(&local.meta.custom_data),
        Some(&remote.meta.custom_data),
    );
    merged.meta.custom_data.extend(markers);
}

/// Every marker either copy holds, by `standing_marker` where both hold one.
fn united_markers(
    ours: Option<&HashMap<String, CustomDataItem>>,
    theirs: Option<&HashMap<String, CustomDataItem>>,
) -> Vec<(String, CustomDataItem)> {
    fn markers(
        items: Option<&HashMap<String, CustomDataItem>>,
    ) -> impl Iterator<Item = (&String, &CustomDataItem)> {
        items
            .into_iter()
            .flatten()
            .filter(|(key, _)| is_ferrispass_marker(key))
    }
    let mut united: BTreeMap<&String, &CustomDataItem> = markers(theirs).collect();
    for (key, item) in markers(ours) {
        let stands = united
            .get(key)
            .map_or(item, |&theirs| standing_marker(item, theirs));
        united.insert(key, stands);
    }
    united
        .into_iter()
        .map(|(key, item)| (key.clone(), item.clone()))
        .collect()
}

/// KeePassXC's default Auto-Type block for both copies of a tied entry when
/// only one of them carries it, or `None` when there is nothing to align. The
/// side without a block means the same thing, so this adds nothing anybody
/// set, and the side that has it keeps it.
fn united_autotype(ours: Option<&AutoType>, theirs: Option<&AutoType>) -> Option<AutoType> {
    match (ours, theirs) {
        (Some(block), None) | (None, Some(block)) if *block == keepassxc_default_autotype() => {
            Some(block.clone())
        }
        _ => None,
    }
}

/// Settle one group conflict by copying the chosen content onto the merged
/// database and demoting the other side, so the fork's timestamp-ranked merge
/// cannot overrule the user's choice.
///
/// There is no history to preserve the loser in: KDBX archives entry versions,
/// not group versions. The losing content is genuinely discarded, which is
/// exactly why this is asked rather than decided.
fn force_group_winner(
    merged: &mut Database,
    source: &mut Database,
    raw_id: &str,
    winner: Side,
    [content_is_asked, place_is_asked]: [bool; 2],
) -> Result<NaiveDateTime, ApplyError> {
    let group_id = find_group_id(merged, raw_id).ok_or_else(|| ApplyError::GroupMissing {
        id: raw_id.to_string(),
        side: Side::Local,
    })?;
    let source_id = find_group_id(source, raw_id).ok_or_else(|| ApplyError::GroupMissing {
        id: raw_id.to_string(),
        side: Side::Remote,
    })?;

    if content_is_asked && matches!(winner, Side::Remote) {
        let mut content = {
            let Some(chosen) = source.group(source_id) else {
                return Err(ApplyError::GroupMissing {
                    id: raw_id.to_string(),
                    side: Side::Remote,
                });
            };
            GroupContent::of(&chosen)
        };
        // The image has to be here before the reference to it can be written:
        // `set_icon_custom` clears the object's current icon and only then
        // rejects an unknown id, so writing the reference first left the
        // group with no icon at all. The fork's merge adopts images too, but
        // it runs after this. The id can come back changed, because both
        // files can use one id for two different pictures.
        if let Some(Icon::Custom(icon)) = content.icon {
            let Some(here) = merged.adopt_custom_icon_from(source, icon) else {
                return Err(ApplyError::CustomIconUnrecoverable {
                    id: icon.to_string(),
                });
            };
            content.icon = Some(Icon::Custom(here));
        }
        let Some(mut target) = merged.group_mut(group_id) else {
            return Err(ApplyError::GroupMissing {
                id: raw_id.to_string(),
                side: Side::Local,
            });
        };
        content.write_to(&mut target)?;
    }

    // Where the group sits is decided on its own clock, so the choice has to
    // reach that one too. Without this the fork ranked the move by
    // `location_changed`, which is exactly what a tie defeats, and the losing
    // side's placement went back on the next upload.
    //
    // The move itself is left to the fork rather than done here: the parent
    // the user chose can be a group that only the other copy has, and the
    // fork adds those before it looks at moves. Doing it here would have
    // skipped exactly that case, silently, after the user had answered.
    let their_parent = source
        .group(source_id)
        .and_then(|group| group.parent().map(|parent| parent.id()));
    let our_parent = merged
        .group(group_id)
        .and_then(|group| group.parent().map(|parent| parent.id()));
    let moved_time = resolution_time([
        merged
            .group(group_id)
            .and_then(|group| group.times.location_changed),
        source
            .group(source_id)
            .and_then(|group| group.times.location_changed),
    ]);
    let winner_time = resolution_time([
        merged
            .group(group_id)
            .and_then(|group| group.times.last_modification),
        source
            .group(source_id)
            .and_then(|group| group.times.last_modification),
    ]);
    // What only one of the two clocks leaves open is asked about alone, and the
    // other one goes on deciding its half.
    // The two clocks point in opposite directions when the remote placement
    // wins: the content stays ours, because it was written into this copy
    // above, while the move has to be one the fork performs.
    let (our_move, their_move) = match winner {
        Side::Local => (moved_time, Times::epoch()),
        Side::Remote => (Times::epoch(), moved_time),
    };
    if let Some(mut group) = merged.group_mut(group_id) {
        if content_is_asked {
            group.times.last_modification = Some(winner_time);
        }
        if place_is_asked && our_parent != their_parent {
            group.times.location_changed = Some(our_move);
        }
    }
    if let Some(mut group) = source.group_mut(source_id) {
        if content_is_asked {
            group.times.last_modification = Some(Times::epoch());
        }
        if place_is_asked && our_parent != their_parent {
            group.times.location_changed = Some(their_move);
        }
    }
    Ok(moved_time)
}

/// Put a recycle bin that lost the metadata merge inside the one that won.
///
/// Two copies can each have made their own bin. The merge keeps both groups
/// and can only designate one, and everything the user deleted into the other
/// silently became live again: an ordinary group holding entries they had
/// thrown away, listed next to the ones they kept. Nesting the loser inside
/// the winner keeps both sides' deletions deleted, because everything below
/// the bin counts as deleted, and leaves the groups themselves intact so the
/// user can still restore from either.
fn reunite_recycle_bins(merged: &mut Database, sides: [&Database; 2]) {
    let Some(designated) = normalised_group_uuid(merged.meta.recyclebin_uuid) else {
        return;
    };
    let Some(bin) = group_with_uuid(merged, designated) else {
        return;
    };
    let displaced: BTreeSet<Uuid> = sides
        .into_iter()
        .filter_map(|side| normalised_group_uuid(side.meta.recyclebin_uuid))
        .filter(|id| *id != designated && !retired_on_purpose(sides, designated, *id))
        .collect();
    for id in displaced {
        let Some(group_id) = group_with_uuid(merged, id) else {
            continue;
        };
        nest_into_bin(merged, group_id, bin);
    }
}

/// Whether the side that decided the current bin also *has* this group.
///
/// It is the difference between two copies that each made their own bin and
/// one copy that moved on: a group the deciding side knows and deliberately
/// did not designate was retired there, perhaps as an ordinary archive full
/// of entries the user still wants. Nesting that under the bin would delete
/// all of them, which is the same loss in the other direction.
fn retired_on_purpose(sides: [&Database; 2], designated: Uuid, candidate: Uuid) -> bool {
    sides.into_iter().any(|side| {
        normalised_group_uuid(side.meta.recyclebin_uuid) == Some(designated)
            && group_with_uuid(side, candidate).is_some()
    })
}

/// Move `group` under `bin`, dated so the next merge keeps it there.
///
/// When the bin already sits inside the group the plain move is a cycle. That
/// happens once a previous merge nested them and a third copy then designates
/// the outer one: the answer is to lift the bin out first, not to give up.
/// Giving up left the outer group holding entries that stopped counting as
/// deleted the moment it was no longer the bin.
fn nest_into_bin(merged: &mut Database, group: GroupId, bin: GroupId) {
    if group_is_within(merged, bin, group)
        && let Some(above) = parent_of(merged, group)
    {
        move_group(merged, bin, above);
    }
    move_group(merged, group, bin);
}

/// Two devices can each move a group in a way that is allowed, and together
/// they are nested deeper than [`MAX_GROUP_DEPTH`]. Such a vault is not saved,
/// so every sync would fail from then on. The groups that are too deep go to
/// the top with all that is in them. Those in the bin stay in there: at the top
/// what was deleted would be back.
fn raise_what_is_too_deep(merged: &mut Database) {
    let root = merged.root().id();
    let bin = normalised_group_uuid(merged.meta.recyclebin_uuid)
        .and_then(|id| group_with_uuid(merged, id));
    loop {
        // The first level that is too deep. What is below comes along.
        let mut level = vec![root];
        for _ in 0..=MAX_GROUP_DEPTH {
            level = level
                .into_iter()
                .filter_map(|id| merged.group(id))
                .flat_map(|group| group.groups().map(|group| group.id()).collect::<Vec<_>>())
                .collect();
        }
        if level.is_empty() {
            return;
        }
        for group in level {
            // One before it can have taken the bin along.
            if depth_of(merged, group) <= MAX_GROUP_DEPTH {
                continue;
            }
            match bin.filter(|bin| *bin != group && group_is_within(merged, group, *bin)) {
                // Then the bin itself is as deep as a group can be.
                Some(bin) if parent_of(merged, group) == Some(bin) => move_group(merged, bin, root),
                Some(bin) => move_group(merged, group, bin),
                None => move_group(merged, group, root),
            }
        }
    }
}

fn parent_of(merged: &Database, group: GroupId) -> Option<GroupId> {
    merged
        .group(group)
        .and_then(|group| group.parent().map(|parent| parent.id()))
}

/// `track_changes` dates the move, without which the next merge against a
/// third copy undoes it. A failure here is a cycle the caller already ruled
/// out, so nothing is left to repair.
fn move_group(merged: &mut Database, group: GroupId, target: GroupId) {
    let previous_parent = parent_of(merged, group);
    if let Some(mut group) = merged.group_mut(group)
        && group.track_changes().move_to(target).is_ok()
    {
        group.previous_parent_group = previous_parent;
    }
}

/// Apply the user's choices to the database settings no change time could
/// rank, and to those only.
///
/// Copying the whole metadata block instead would revert a field the other
/// side legitimately changed last, which is the very loss this screen exists
/// to prevent. Fields a clock can rank stay the merge's business.
fn force_metadata_winners(
    merged: &mut Database,
    source: &mut Database,
    answer: impl Fn(question::Setting) -> Option<Side>,
) {
    // Several rows share `Settings`, and the fields under it move as one.
    let mut tied: HashMap<MetaField, Side> = HashMap::new();
    for divergence in meta_divergences(merged, source) {
        if let Some(side) = answer(ask::setting_of(&divergence.field)) {
            tied.insert(divergence.field, side);
        }
    }
    for (field, winner) in &tied {
        if matches!(winner, Side::Remote) {
            copy_meta_field(merged, source, field);
        }
        // The choice has to outrank both sides: for the merge that runs next,
        // and for the next merge against a third copy that still holds the
        // other value. Stamping the loser back to the epoch is what
        // `force_group_winner` does with the same problem.
        stamp_meta_field(merged, source, field);
    }
}

fn copy_meta_field(merged_db: &mut Database, source_db: &Database, field: &MetaField) {
    // A tied custom icon name belongs to the icon table, not to the metadata
    // block, and the borrows below are of the meta halves alone.
    if let MetaField::CustomIcon(id) = field {
        let name = source_db
            .custom_icon(*id)
            .and_then(|icon| icon.name.clone());
        if let Some(mut icon) = merged_db.custom_icon_mut(*id) {
            icon.name = name;
        }
        return;
    }
    let (merged, source) = (&mut merged_db.meta, &source_db.meta);
    match field {
        MetaField::Name => merged.database_name = source.database_name.clone(),
        MetaField::Description => {
            merged.database_description = source.database_description.clone();
        }
        MetaField::DefaultUsername => merged.default_username = source.default_username.clone(),
        MetaField::RecycleBin => {
            merged.recyclebin_enabled = source.recyclebin_enabled;
            merged.recyclebin_uuid = source.recyclebin_uuid;
        }
        MetaField::EntryTemplatesGroup => {
            merged.entry_templates_group = source.entry_templates_group;
        }
        MetaField::Settings => {
            merged.color = source.color.clone();
            merged.maintenance_history_days = source.maintenance_history_days;
            merged.memory_protection = source.memory_protection.clone();
            merged.history_max_items = source.history_max_items;
            merged.history_max_size = source.history_max_size;
            merged.master_key_change_rec = source.master_key_change_rec;
            merged.master_key_change_force = source.master_key_change_force;
        }
        // A tied custom data key exists on both sides by definition: one that
        // exists on only one side is ranked to that side, not tied.
        MetaField::CustomData(key) => {
            if let Some(item) = source.custom_data.get(key) {
                merged.custom_data.insert(key.clone(), item.clone());
            }
        }
        MetaField::CustomIcon(_) => unreachable!("handled above, before the meta borrows"),
    }
}

fn stamp_meta_field(merged: &mut Database, source: &mut Database, field: &MetaField) {
    let decided = resolution_time([meta_clock(merged, field), meta_clock(source, field)]);
    set_meta_clock(merged, field, decided);
    set_meta_clock(source, field, Times::epoch());
}

/// The change time KDBX keeps for one decision unit. `None` when the side
/// does not carry that custom data key or that icon.
fn meta_clock(database: &Database, field: &MetaField) -> Option<NaiveDateTime> {
    let meta = &database.meta;
    match field {
        MetaField::Name => meta.database_name_changed,
        MetaField::Description => meta.database_description_changed,
        MetaField::DefaultUsername => meta.default_username_changed,
        MetaField::RecycleBin => meta.recyclebin_changed,
        MetaField::EntryTemplatesGroup => meta.entry_templates_group_changed,
        MetaField::Settings => meta.settings_changed,
        MetaField::CustomData(key) => meta
            .custom_data
            .get(key)
            .and_then(|item| item.last_modification_time),
        MetaField::CustomIcon(id) => database
            .custom_icon(*id)
            .and_then(|icon| icon.last_modification_time),
    }
}

fn set_meta_clock(database: &mut Database, field: &MetaField, at: NaiveDateTime) {
    if let MetaField::CustomIcon(id) = field {
        if let Some(mut icon) = database.custom_icon_mut(*id) {
            icon.last_modification_time = Some(at);
        }
        return;
    }
    let meta = &mut database.meta;
    match field {
        MetaField::Name => meta.database_name_changed = Some(at),
        MetaField::Description => meta.database_description_changed = Some(at),
        MetaField::DefaultUsername => meta.default_username_changed = Some(at),
        MetaField::RecycleBin => meta.recyclebin_changed = Some(at),
        MetaField::EntryTemplatesGroup => meta.entry_templates_group_changed = Some(at),
        MetaField::Settings => meta.settings_changed = Some(at),
        MetaField::CustomData(key) => {
            if let Some(item) = meta.custom_data.get_mut(key) {
                item.last_modification_time = Some(at);
            }
        }
        MetaField::CustomIcon(_) => unreachable!("handled above, before the meta borrow"),
    }
}

/// The user-authored half of a group, the same set `group_content_differs`
/// compares. Kept as an owned snapshot so the read and the write can borrow
/// two different databases in turn.
struct GroupContent {
    name: String,
    notes: Option<String>,
    custom_data: std::collections::HashMap<String, CustomDataItem>,
    tags: Vec<String>,
    default_autotype_sequence: Option<String>,
    enable_autotype: Option<bool>,
    enable_searching: Option<bool>,
    icon: Option<Icon>,
    expiry: Option<NaiveDateTime>,
    expires: Option<bool>,
}

impl GroupContent {
    fn of(group: &GroupRef<'_>) -> Self {
        Self {
            name: group.name.clone(),
            notes: group.notes.clone(),
            custom_data: group.custom_data.clone(),
            tags: group.tags.clone(),
            default_autotype_sequence: group.default_autotype_sequence.clone(),
            enable_autotype: group.enable_autotype,
            enable_searching: group.enable_searching,
            icon: group.icon().cloned(),
            expiry: group.times.expiry,
            expires: group.times.expires,
        }
    }

    /// Fails only on a custom icon whose image is in neither database, which
    /// is a dangling reference in the file rather than a merge outcome.
    /// Dropping that error silently produced a group with no icon at all.
    fn write_to(self, group: &mut keepass::db::GroupMut<'_>) -> Result<(), ApplyError> {
        group.name = self.name;
        group.notes = self.notes;
        group.custom_data = self.custom_data;
        group.tags = self.tags;
        group.default_autotype_sequence = self.default_autotype_sequence;
        group.enable_autotype = self.enable_autotype;
        group.enable_searching = self.enable_searching;
        match self.icon {
            Some(Icon::BuiltIn(index)) => group.set_icon_builtin(index),
            // By id, so the reference stays the one both files agree on. The
            // caller has already brought the image across.
            Some(Icon::Custom(id)) => group
                .set_icon_custom(id)
                .map_err(|_| ApplyError::CustomIconUnrecoverable { id: id.to_string() })?,
            None => group.set_icon_none(),
        }
        group.times.expiry = self.expiry;
        group.times.expires = self.expires;
        Ok(())
    }
}

/// Put the version that loses behind the earlier ones of its own copy. There
/// its attachments and its picture mean what they say, and the merge brings
/// it across with the rest of that history. Nothing to do when the winner
/// holds the same, as it does when only the group was in question.
fn archive_the_losing_version(
    local: &mut Database,
    remote: &mut Database,
    id: EntryId,
    winner: Side,
    contents: &mut [Contents; 2],
) -> Result<(), ApplyError> {
    if let (Some(ours), Some(theirs)) = (local.entry(id), remote.entry(id))
        && history::hold_the_same(&ours, &theirs, contents)
    {
        return Ok(());
    }
    let (losing, side) = match winner {
        Side::Local => (remote, Side::Remote),
        Side::Remote => (local, Side::Local),
    };
    let mut entry = losing
        .entry_mut(id)
        .ok_or_else(|| ApplyError::EntryMissing {
            id: id.to_string(),
            side,
        })?;
    history::append(&mut entry);
    Ok(())
}

// ---------- internals ----------

/// The folders that are nowhere below the recycle bin. Testing the direct
/// parent only was not enough: deleting a group moves its entries one level
/// deeper, and those raised conflicts the user could not find anywhere in the
/// UI. Of two sides: those that are so on one of them, or in a folder that is.
/// A trash the other side has as a folder like any other counts as one.
fn live_folders<const N: usize>(sides: [&Database; N]) -> HashSet<GroupId> {
    let bins = sides.map(|db| db.recycle_bin().map(|bin| bin.id()));
    let mut live = HashSet::new();
    let mut next: Vec<GroupId> = sides.iter().map(|db| db.root().id()).collect();
    while let Some(id) = next.pop() {
        let folders = sides.iter().zip(&bins);
        let folders = folders.filter_map(|(db, bin)| Some((db.group(id)?, *bin == Some(id))));
        let folders: Vec<_> = folders.collect();
        if folders.iter().any(|(_, is_bin)| !is_bin) && live.insert(id) {
            for (folder, _) in &folders {
                next.extend(folder.groups().map(|below| below.id()));
            }
        }
    }
    live
}

fn entry_to_snapshot(e: &EntryRef<'_>) -> EntrySnapshot {
    EntrySnapshot {
        view: EntryView {
            id: e.id().to_string(),
            title: e.get(fields::TITLE).unwrap_or("").to_string(),
            username: e.get(fields::USERNAME).unwrap_or("").to_string(),
            password: Zeroizing::new(e.get(fields::PASSWORD).unwrap_or("").to_string()),
            url: e.get(fields::URL).unwrap_or("").to_string(),
            notes: e.get(fields::NOTES).unwrap_or("").to_string(),
            modified: e.times.last_modification,
            tags: e.tags.clone(),
            custom_data: e.custom_data.clone(),
            custom_fields: collect_custom_fields(&e.fields),
            autotype: e.autotype.clone(),
            foreground_color: e.foreground_color.clone(),
            background_color: e.background_color.clone(),
            override_url: e.override_url.clone(),
        },
        fields: e.fields.clone(),
        attachments: attachment_fingerprint(e),
        icon: IconShown::of(e.icon(), e.custom_icon().as_deref(), DEFAULT_ENTRY_ICON).into_owned(),
        quality_check: e.quality_check,
        expiry: e
            .times
            .expires
            .unwrap_or(false)
            .then_some(e.times.expiry)
            .flatten(),
    }
}

fn field_diffs(local: &EntrySnapshot, remote: &EntrySnapshot) -> Vec<FieldDiff> {
    let mut diffs = vec![
        entry_field_diff(FieldName::Title, fields::TITLE, local, remote, false),
        entry_field_diff(FieldName::Username, fields::USERNAME, local, remote, false),
        entry_field_diff(FieldName::Password, fields::PASSWORD, local, remote, true),
        entry_field_diff(FieldName::Url, fields::URL, local, remote, false),
        entry_field_diff(FieldName::Notes, fields::NOTES, local, remote, false),
        tags_diff(&local.view.tags, &remote.view.tags),
    ];

    if local.fields.contains_key(fields::OTP) || remote.fields.contains_key(fields::OTP) {
        diffs.push(entry_field_diff(
            FieldName::Otp,
            fields::OTP,
            local,
            remote,
            true,
        ));
    }

    let local_additional = additional_fields(&local.fields);
    let remote_additional = additional_fields(&remote.fields);
    if !local_additional.is_empty() || !remote_additional.is_empty() {
        diffs.push(diff_row(
            FieldName::AdditionalFields,
            &local_additional,
            &remote_additional,
            |fields| render_additional_fields(fields),
        ));
    }

    // A count, because attachment names and bytes are not a conflict row's
    // business, but decided on the attachments themselves: two different
    // sets of the same size read alike, and the row then vanished.
    diffs.push(diff_row(
        FieldName::Attachments,
        &local.attachments,
        &remote.attachments,
        |attachments| words::attachments(attachments.len()),
    ));

    let local_protected = protected_field_names(&local.fields);
    let remote_protected = protected_field_names(&remote.fields);
    if !local_protected.is_empty() || !remote_protected.is_empty() {
        diffs.push(diff_row(
            FieldName::ProtectedFields,
            &local_protected,
            &remote_protected,
            |names| words::list(names.iter().map(|key| words::field_in_the_file(key))),
        ));
    }

    if local.expiry != remote.expiry {
        diffs.push(diff_row(
            FieldName::Expires,
            &local.expiry,
            &remote.expiry,
            |at| expiry_row(*at),
        ));
    }

    let metadata = metadata_differences(local, remote);
    if !metadata.is_empty() {
        // Per-side values, not a shared change list. The row is flagged as
        // differing, so rendering the same string in both columns asked the
        // user to choose between two identical cells.
        let render = |side: fn(&MetadataDifference) -> &String| {
            metadata
                .iter()
                .map(|difference| side(difference).as_str())
                .collect::<Vec<_>>()
                .join("\n")
        };
        diffs.push(
            FieldDiff {
                sides_read_alike: false,
                label: FieldName::EntrySettings,
                local: String::new(),
                remote: String::new(),
                differs: true,
            }
            .with_values(
                render(|difference| &difference.local),
                render(|difference| &difference.remote),
            ),
        );
    }

    diffs
}

fn entry_field_diff(
    label: FieldName,
    key: &str,
    local: &EntrySnapshot,
    remote: &EntrySnapshot,
    always_redact: bool,
) -> FieldDiff {
    let local_value = local.fields.get(key);
    let remote_value = remote.fields.get(key);
    FieldDiff {
        sides_read_alike: false,
        label,
        local: render_field(local_value, always_redact),
        remote: render_field(remote_value, always_redact),
        // `Value` equality includes both the cleartext and its protected bit.
        differs: local_value != remote_value,
    }
    // Two passwords of one length redact to the same string, and the row then
    // asked the user to choose between two identical cells.
    .with_sides_told_apart()
}

fn render_field(value: Option<&Value<String>>, always_redact: bool) -> String {
    // Not the empty string: a field nobody set and a field set to nothing are
    // two different things, and a row that renders both the same way stops
    // saying which one the user is choosing.
    let Some(value) = value else {
        return words::not_set();
    };
    if always_redact || value.is_protected() {
        redact(value.get())
    } else {
        value.get().clone()
    }
}

fn additional_fields(fields_map: &HashMap<String, Value<String>>) -> Vec<(&str, &Value<String>)> {
    let mut fields: Vec<_> = fields_map
        .iter()
        .filter(|(key, _)| !STANDARD_FIELDS.contains(&key.as_str()))
        .map(|(key, value)| (key.as_str(), value))
        .collect();
    fields.sort_by_key(|(key, _)| *key);
    fields
}

fn render_additional_fields(fields: &[(&str, &Value<String>)]) -> String {
    fields
        .iter()
        .map(|(key, value)| {
            let rendered = render_field(Some(value), false);
            format!("{key} = {rendered}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn protected_field_names(fields_map: &HashMap<String, Value<String>>) -> Vec<&str> {
    let mut names: Vec<_> = fields_map
        .iter()
        .filter(|(_, value)| value.is_protected())
        .map(|(key, _)| key.as_str())
        .collect();
    names.sort_unstable();
    names
}

/// One entry-setting difference, with what each side actually holds.
struct MetadataDifference {
    local: String,
    remote: String,
}

/// An entry's Auto-Type settings, with every literal taken out of the
/// sequences. See `redact_sequence_literals`.
fn describe_autotype(autotype: Option<&AutoType>) -> Option<String> {
    use crate::autotype::sequence::redact_sequence_literals;

    let autotype = autotype?;
    let default = autotype.default_sequence.as_deref();
    let windows = autotype.associations.iter().map(|association| {
        // Quoted, like every name another program can put a separator into.
        let window = format!("{:?}", association.window);
        match association.sequence.as_str() {
            "" => window,
            sequence => format!("{window}: {}", redact_sequence_literals(sequence)),
        }
    });
    let parts = std::iter::once(words::on_or_off(autotype.enabled))
        .chain(
            default
                .filter(|sequence| !sequence.is_empty())
                .map(redact_sequence_literals),
        )
        .chain(windows);
    Some(words::list(parts))
}

fn metadata_differences(local: &EntrySnapshot, remote: &EntrySnapshot) -> Vec<MetadataDifference> {
    let mut changed = Vec::new();
    // One line for each, and each tells the two sides apart by itself: with
    // two settings changed, the difference in one says nothing of the other.
    let mut note = |setting: Setting, ours: Option<String>, theirs: Option<String>| {
        let ours = ours.unwrap_or_else(words::not_set);
        let theirs = theirs.unwrap_or_else(words::not_set);
        let (ours, theirs) = if ours == theirs {
            (
                Side::Local.told_apart(&ours),
                Side::Remote.told_apart(&theirs),
            )
        } else {
            (ours, theirs)
        };
        changed.push(MetadataDifference {
            local: setting.with(&ours),
            remote: setting.with(&theirs),
        });
    };

    if !autotype_equivalent(local.view.autotype.as_ref(), remote.view.autotype.as_ref()) {
        // Described, not dumped: a sequence is free text and can hold a
        // literal the user typed in, which is a credential on a screen whose
        // whole point is that it does not show them.
        note(
            Setting::AutoType,
            describe_autotype(local.view.autotype.as_ref()),
            describe_autotype(remote.view.autotype.as_ref()),
        );
    }
    let (ours, theirs) = (
        compared_custom_data(&local.view.custom_data),
        compared_custom_data(&remote.view.custom_data),
    );
    if ours != theirs {
        // Named, not counted: two different sets of the same size read alike,
        // and the user was then asked to choose between two identical cells.
        note(
            Setting::PluginData,
            Some(custom_data_summary(&ours)),
            Some(custom_data_summary(&theirs)),
        );
    }
    if local.icon != remote.icon {
        note(
            Setting::Icon,
            Some(icon_label(&local.icon)),
            Some(icon_label(&remote.icon)),
        );
    }
    if local.view.foreground_color != remote.view.foreground_color {
        note(
            Setting::TextColor,
            local.view.foreground_color.as_ref().map(Color::to_string),
            remote.view.foreground_color.as_ref().map(Color::to_string),
        );
    }
    if local.view.background_color != remote.view.background_color {
        note(
            Setting::Background,
            local.view.background_color.as_ref().map(Color::to_string),
            remote.view.background_color.as_ref().map(Color::to_string),
        );
    }
    if local.view.override_url != remote.view.override_url {
        note(
            Setting::AddressOverride,
            local.view.override_url.as_deref().map(words::on_one_line),
            remote.view.override_url.as_deref().map(words::on_one_line),
        );
    }
    if local.quality_check != remote.quality_check {
        note(
            Setting::PasswordCheck,
            local.quality_check.map(words::yes_or_no),
            remote.quality_check.map(words::yes_or_no),
        );
    }
    changed
}

fn icon_label(icon: &IconShown<'_>) -> String {
    match icon {
        IconShown::BuiltIn(index) => words::built_in_icon(*index),
        IconShown::Picture(_) | IconShown::Unresolved(_) => words::own_image(None),
        IconShown::Default => words::default_icon(),
    }
}

fn tags_diff(local: &[String], remote: &[String]) -> FieldDiff {
    // Order-sensitive comparison: tags are technically a set in KeePass'
    // mental model, but in the file they're a Vec<String> and clients
    // (including ours) preserve write order. Treating reorder as a diff
    // is the simpler + safer behaviour.
    // Quoted, because a tag may contain the separator: one tag `a, b` reads
    // exactly like two tags `a` and `b` without it.
    fn rendered(tags: &[String]) -> String {
        tags.iter()
            .map(|tag| format!("{tag:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
    FieldDiff {
        sides_read_alike: false,
        label: FieldName::Tags,
        local: rendered(local),
        remote: rendered(remote),
        differs: local != remote,
    }
}

fn redact(pw: &str) -> String {
    if pw.is_empty() {
        String::new()
    } else {
        words::hidden(pw.chars().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keepass::config::KdfConfig;
    use keepass::db::{Entry, History};
    use std::ops::Deref;

    fn add(db: &mut Database, title: &str, password: &str) -> EntryId {
        let mut root = db.root_mut();
        let mut e = root.add_entry();
        e.set_unprotected(fields::TITLE, title);
        e.set_unprotected(fields::USERNAME, "user");
        e.set_protected(fields::PASSWORD, password);
        e.set_unprotected(fields::URL, "https://example.com");
        e.id()
    }

    /// Helper: copy everything from `src` into a fresh DB so tests can
    /// build "local + remote diverged from same starting state" without
    /// fighting Database's lack of clone-with-explicit-id.
    fn fork(src: &Database) -> Database {
        src.clone()
    }

    /// Append one history version with a chosen timestamp. Version identity
    /// in KDBX is the `last_modification` time, so the tests set it directly
    /// rather than relying on wall-clock ordering.
    fn add_history_at(db: &mut Database, id: EntryId, notes: &str, at: NaiveDateTime) {
        let mut version = db.entry(id).expect("entry exists").deref().clone();
        version.set_unprotected(fields::NOTES, notes);
        version.times.last_modification = Some(at);
        version.history = None;
        let mut entry = db.entry_mut(id).expect("entry exists");
        entry.history.get_or_insert_default().add_entry(version);
    }

    /// Whoever accepts the stronger protection of the other copy must not
    /// undo it with the next upload. Everything else stays what it is here.
    #[test]
    fn a_stronger_protection_comes_in_only_if_it_had_to_be_allowed() {
        const MIB: u64 = 1024 * 1024;
        let with = |iterations: u64, memory: u64| {
            let mut settings = Database::new().config.kdf_config;
            match &mut settings {
                KdfConfig::Argon2 {
                    iterations: at,
                    memory: of,
                    ..
                }
                | KdfConfig::Argon2id {
                    iterations: at,
                    memory: of,
                    ..
                } => (*at, *of) = (iterations, memory),
                KdfConfig::Aes { .. } => unreachable!("the default is Argon2"),
            }
            settings
        };
        let aes = KdfConfig::Aes { rounds: 60_000 };
        let (quick, slower) = (with(10, 64 * MIB), with(100, 64 * MIB));
        let (asked, more) = (with(160, 256 * MIB), with(200, 256 * MIB));
        for (ours, theirs, merged) in [
            (&quick, &asked, &asked),
            (&aes, &asked, &asked),
            (&asked, &more, &more),
            (&more, &asked, &more),
            (&quick, &slower, &quick),
            (&asked, &quick, &asked),
            (&asked, &aes, &asked),
        ] {
            let mut local = Database::new();
            local.config.kdf_config = ours.clone();
            let mut remote = fork(&local);
            remote.config.kdf_config = theirs.clone();
            let report = diff(&local, &remote);
            assert!(report.is_clean(), "nobody is asked about it here");
            let result = apply_picks(&local, &remote, &Resolutions::default(), &report);
            assert_eq!(&result.expect("they merge").config.kdf_config, merged);
        }
    }

    #[test]
    fn identical_databases_have_no_conflicts() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        add(&mut local, "Gmail", "another");
        let remote = fork(&local);

        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty());
        assert!(report.local_only.is_empty());
        assert!(report.remote_only.is_empty());
        assert!(report.is_clean());
    }

    #[test]
    fn explicit_default_icon_vs_absent_icon_is_not_a_conflict() {
        // KeePassXC writes <IconID>0</IconID> on every entry; our fork omits
        // the element when unset. Both mean "default icon" - a vault
        // round-tripped through both clients must not conflict on it.
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        local
            .entry_mut(id)
            .expect("local entry")
            .set_icon_builtin(0);
        let mut remote = fork(&local);
        remote.entry_mut(id).expect("remote entry").set_icon_none();

        let report = diff(&local, &remote);
        assert!(
            report.conflicts.is_empty(),
            "default-icon spelling must not conflict"
        );
        assert!(report.is_clean());
    }

    #[test]
    fn nil_previous_group_vs_absent_previous_group_is_not_a_difference() {
        assert!(group_uuids_equivalent(Some(uuid::Uuid::nil()), None,));

        let actual_group = uuid::Uuid::new_v4();
        assert!(!group_uuids_equivalent(Some(actual_group), None));
        assert!(!group_uuids_equivalent(
            Some(actual_group),
            Some(uuid::Uuid::new_v4()),
        ));
    }

    #[test]
    fn entry_previous_parent_metadata_never_conflicts() {
        // FerrisPass saves before the 0.7 fork bump stripped
        // PreviousParentGroup from every entry, so a foreign-written remote
        // carries a real group UUID where local has None - with tied
        // timestamps. Restore-location metadata must not surface as a
        // per-entry conflict (KeePass2's merge never prompts for it either).
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);
        let remote_root = remote.root().id();
        remote
            .entry_mut(id)
            .expect("remote entry")
            .previous_parent_group = Some(remote_root);

        let report = diff(&local, &remote);
        assert!(
            report.conflicts.is_empty(),
            "previous-parent metadata must not conflict"
        );
        assert!(report.is_clean());
    }

    #[test]
    fn apply_picks_tolerates_stripped_previous_parent_metadata() {
        // Unsurfaced divergence + tied timestamps used to trip the fork's
        // fail-closed "same modification time but have diverged" check and
        // wedge sync with "Merge blocked". The merge must reconcile before
        // Database::merge runs - and heal: the real remote UUID survives
        // into the merged result instead of local's stripped None.
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);
        let remote_root = remote.root().id();
        remote
            .entry_mut(id)
            .expect("remote entry")
            .previous_parent_group = Some(remote_root);

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("previous-parent metadata must not block the merge");
        assert_eq!(
            merged
                .entry(id)
                .expect("merged entry")
                .previous_parent_group,
            Some(remote_root),
            "the side carrying restore metadata must win"
        );
    }

    #[test]
    fn apply_picks_tolerates_default_icon_spelling_divergence() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        local
            .entry_mut(id)
            .expect("local entry")
            .set_icon_builtin(0);
        let mut remote = fork(&local);
        remote.entry_mut(id).expect("remote entry").set_icon_none();

        let report = diff(&local, &remote);
        apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("default-icon spelling must not block the merge");
    }

    #[test]
    fn apply_picks_breaks_tied_group_divergence_in_local_favor() {
        // KeePassXC toggles IsExpanded without bumping the group's
        // modification time, so both sides tie while the fork's fail-closed
        // check sees a divergence ("Groups with UUID … have the same
        // modification time but have diverged"). Groups have no conflict
        // UI - the merge must break the tie itself, keeping local.
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Infrastructure".into();
            group.is_expanded = true;
            group.id()
        };
        let mut remote = fork(&local);
        remote
            .group_mut(group_id)
            .expect("remote group")
            .is_expanded = false;

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("tied group view-state divergence must not block the merge");
        assert!(
            merged.group(group_id).expect("merged group").is_expanded,
            "local side must win the tie"
        );
    }

    #[test]
    fn non_default_icon_difference_still_conflicts() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        local
            .entry_mut(id)
            .expect("local entry")
            .set_icon_builtin(5);
        let mut remote = fork(&local);
        remote.entry_mut(id).expect("remote entry").set_icon_none();

        let report = diff(&local, &remote);
        assert_eq!(
            report.conflicts.len(),
            1,
            "a real icon change must still surface"
        );
        assert!(
            report.conflicts[0]
                .fields
                .iter()
                .any(|f| f.label == "Entry settings" && f.differs),
            "icon divergence must show in the Entry settings diff row"
        );
    }

    #[test]
    fn conflict_report_debug_omits_decrypted_entry_content() {
        let sentinels = [
            "local-title-secret",
            "remote-title-secret",
            "local-username-secret",
            "remote-username-secret",
            "local-password-secret",
            "remote-password-secret",
            "custom-key-secret",
            "custom-value-secret",
        ];
        let mut local = Database::new();
        let id = add(&mut local, sentinels[0], sentinels[4]);
        local
            .entry_mut(id)
            .expect("local entry")
            .set_unprotected(fields::USERNAME, sentinels[2]);
        local
            .entry_mut(id)
            .expect("local entry")
            .set_protected(sentinels[6], sentinels[7]);
        let mut remote = local.clone();
        let mut remote_entry = remote.entry_mut(id).expect("remote entry");
        remote_entry.set_unprotected(fields::TITLE, sentinels[1]);
        remote_entry.set_unprotected(fields::USERNAME, sentinels[3]);
        remote_entry.set_protected(fields::PASSWORD, sentinels[5]);

        let rendered = format!("{:?}", diff(&local, &remote));

        for sentinel in sentinels {
            assert!(!rendered.contains(sentinel), "debug leaked {sentinel}");
        }
        assert!(rendered.contains("conflicts"));
    }

    #[test]
    fn local_only_entry_shows_up_in_local_only() {
        let mut local = Database::new();
        let remote = fork(&local);
        add(&mut local, "OnlyHere", "x");

        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty());
        assert_eq!(report.local_only.len(), 1);
        assert_eq!(report.local_only[0].title, "OnlyHere");
        assert!(report.remote_only.is_empty());
        // Local-only doesn't require user decision - clean.
        assert!(report.is_clean());
    }

    #[test]
    fn remote_only_pull_is_a_pure_fast_forward() {
        // Remote gained an entry, local has nothing the server lacks. The
        // merge should be flagged as needing no upload - otherwise auto-sync
        // mints a redundant remote version just for pulling someone else's
        // change.
        let local = Database::new();
        let mut remote = fork(&local);
        add(&mut remote, "OnlyOnRemote", "x");

        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty());
        assert!(
            !report.has_local_contribution(),
            "pure remote pull must not require an upload"
        );
    }

    #[test]
    fn local_only_entry_requires_upload() {
        // We hold an entry the server doesn't - the merge must be pushed so
        // the other devices get it.
        let mut local = Database::new();
        let remote = fork(&local);
        add(&mut local, "OnlyHere", "x");

        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty());
        assert!(
            report.has_local_contribution(),
            "a local-only entry must be uploaded"
        );
    }

    #[test]
    fn remote_only_entry_shows_up_in_remote_only() {
        let local = Database::new();
        let mut remote = fork(&local);
        add(&mut remote, "OnlyOnRemote", "x");

        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty());
        assert!(report.local_only.is_empty());
        assert_eq!(report.remote_only.len(), 1);
        // Remote-only adds to the merged result, so it's NOT clean - the
        // caller still needs to run apply_picks.
        assert!(!report.is_clean());
    }

    #[test]
    fn divergent_password_creates_conflict_with_only_password_differing() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "old-password");
        let mut remote = fork(&local);

        // Local rotates the password
        local
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "rotated-locally-24chars");
        // Remote rotates differently - id is preserved across `fork` (which
        // is just `Database::clone`), so the same EntryId is valid in both.
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "rotated-remotely-18");

        let report = diff(&local, &remote);
        assert_eq!(report.conflicts.len(), 1);
        let c = &report.conflicts[0];
        assert_eq!(c.local.title, "GitHub");

        let pw_field = c.fields.iter().find(|f| f.label == "Password").unwrap();
        assert!(pw_field.differs);
        // Redaction: local password is 23 chars, remote is 19. Both rendered
        // as the redacted string, never cleartext.
        assert_eq!(pw_field.local, "••• (23 characters)");
        assert_eq!(pw_field.remote, "••• (19 characters)");

        let title_field = c.fields.iter().find(|f| f.label == "Title").unwrap();
        assert!(!title_field.differs);
        assert_eq!(title_field.local, "GitHub");
    }

    #[test]
    fn newer_remote_auto_resolves_without_user_prompt() {
        use chrono::NaiveDate;
        let older = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(12, 22, 0)
            .unwrap();
        let newer = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(13, 0, 0)
            .unwrap();

        let mut local = Database::new();
        let id = add(&mut local, "Elias SH1", "secret-pass-32-chars-padding-ok!");
        local.entry_mut(id).unwrap().times.last_modification = Some(older);
        let mut remote = fork(&local);
        // Remote has the strictly newer save with non-empty Notes.
        remote
            .entry_mut(id)
            .unwrap()
            .set_unprotected(fields::NOTES, "abc");
        remote.entry_mut(id).unwrap().times.last_modification = Some(newer);

        let report = diff(&local, &remote);
        assert!(
            report.conflicts.is_empty(),
            "newer remote should auto-resolve, not prompt - got {} conflicts",
            report.conflicts.len()
        );
        assert_eq!(report.auto_resolved.len(), 1);
        assert_eq!(report.auto_resolved[0].winner, Side::Remote);
        assert!(!report.is_clean(), "auto-resolved still requires writeback");

        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("newer remote should merge");
        let merged_notes = merged
            .iter_all_entries()
            .find(|e| e.id() == id)
            .unwrap()
            .get(fields::NOTES)
            .unwrap_or("")
            .to_string();
        assert_eq!(merged_notes, "abc");
    }

    #[test]
    fn newer_local_auto_resolves_without_user_prompt() {
        use chrono::NaiveDate;
        let older = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let newer = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(13, 0, 0)
            .unwrap();

        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "shared");
        let mut remote = fork(&local);
        local
            .entry_mut(id)
            .unwrap()
            .set_unprotected(fields::URL, "https://new.example.com");
        local.entry_mut(id).unwrap().times.last_modification = Some(newer);
        remote.entry_mut(id).unwrap().times.last_modification = Some(older);

        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty());
        assert_eq!(report.auto_resolved.len(), 1);
        assert_eq!(report.auto_resolved[0].winner, Side::Local);

        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("newer local should merge");
        let merged_url = merged
            .iter_all_entries()
            .find(|e| e.id() == id)
            .unwrap()
            .get(fields::URL)
            .unwrap_or("")
            .to_string();
        assert_eq!(merged_url, "https://new.example.com");
    }

    #[test]
    fn equal_timestamps_still_prompt_user() {
        use chrono::NaiveDate;
        let same = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(13, 0, 0)
            .unwrap();

        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "shared");
        let mut remote = fork(&local);
        local
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "rotated-locally");
        local.entry_mut(id).unwrap().times.last_modification = Some(same);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "rotated-remotely");
        remote.entry_mut(id).unwrap().times.last_modification = Some(same);

        let report = diff(&local, &remote);
        assert_eq!(report.conflicts.len(), 1);
        assert!(report.auto_resolved.is_empty());
    }

    #[test]
    fn entry_in_recycle_bin_is_filtered_out() {
        let mut db = Database::new();
        let id = add(&mut db, "Trashed", "x");

        // Stand up a recycle bin manually (mirrors what document.rs does on
        // first delete) and move the entry into it.
        let bin_id = {
            let mut root = db.root_mut();
            let mut bin = root.add_group();
            bin.name = "Recycle Bin".into();
            let id = bin.id();
            let _ = bin;
            let _ = root;
            db.meta.recyclebin_uuid = Some(id.uuid());
            id
        };
        db.entry_mut(id).unwrap().move_to(bin_id).unwrap();

        // Remote has nothing → diff should not surface "Trashed" anywhere.
        let remote = Database::new();
        let report = diff(&db, &remote);
        assert!(report.conflicts.is_empty());
        assert!(
            report.local_only.is_empty(),
            "recycle-bin entries must be filtered out, got {:?}",
            report.local_only
        );
        assert!(report.remote_only.is_empty());
    }

    /// The same side for everything the report asks about.
    fn all_from(side: Side, report: &ConflictReport) -> Resolutions {
        let entries = report.conflicts.iter().map(|it| (it.id.clone(), side));
        let groups = report
            .group_conflicts
            .iter()
            .map(|it| (it.id.clone(), side));
        Resolutions {
            entries: entries.collect(),
            groups: groups.collect(),
            metadata: report.metadata_conflict.is_some().then_some(side),
        }
    }

    fn live_titles(db: &Database) -> Vec<String> {
        let live = live_folders([db]);
        let entries = db.iter_all_entries();
        let entries = entries.filter(|entry| live.contains(&entry.parent().id()));
        let titles = entries.map(|entry| entry.get(fields::TITLE).unwrap_or_default().to_string());
        titles.collect()
    }

    /// A chain of groups below `top`, from the first to the last. They have been
    /// there for an hour.
    fn chain(db: &mut Database, top: GroupId, length: usize) -> Vec<GroupId> {
        let mut groups = vec![top];
        for _ in 0..length {
            let above = *groups.last().expect("the first");
            let mut above = db.group_mut(above).expect("a group");
            let mut group = above.add_group();
            group.times.location_changed = Some(Times::now() - chrono::TimeDelta::hours(1));
            groups.push(group.id());
        }
        groups.split_off(1)
    }

    /// The vault of a device that has moved a group a minute ago.
    fn moved(base: &Database, group: GroupId, target: GroupId) -> Database {
        let mut db = base.clone();
        let mut group = db.group_mut(group).expect("a group");
        group.move_to(target).expect("moves");
        group.times.location_changed = Some(Times::now() - chrono::TimeDelta::minutes(1));
        db
    }

    fn save_with_a_password(db: &Database) -> Result<(), keepass::error::DatabaseSaveError> {
        let key = keepass::DatabaseKey::new().with_password("test");
        db.save(&mut Vec::new(), key)
    }

    /// Two devices each move a group, and both results are allowed. Together
    /// they are deeper than any vault that can be saved, and then no device
    /// could sync any more.
    #[test]
    fn a_merge_ends_no_deeper_than_can_be_saved() {
        let mut base = Database::new();
        let root = base.root().id();
        let [upper, middle, lower] = [0; 3].map(|_| chain(&mut base, root, 100));
        let moved = |group, target| moved(&base, group, target);
        // Each of them has 120 levels, together there are 140.
        let local = moved(middle[0], upper[19]);
        let remote = moved(lower[0], middle[19]);
        save_with_a_password(&local).expect("allowed");
        save_with_a_password(&remote).expect("allowed");

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("nothing to decide");
        save_with_a_password(&merged).expect("can be saved");
        assert_eq!(merged.num_groups(), base.num_groups(), "none is missing");
        assert_eq!(parent_of(&merged, middle[0]), Some(upper[19]));

        // The other device gets the same groups in the same places.
        let report = diff(&remote, &local);
        let other = apply_picks(&remote, &local, &Resolutions::default(), &report)
            .expect("nothing to decide");
        for id in [&upper, &middle, &lower].into_iter().flatten() {
            assert_eq!(parent_of(&merged, *id), parent_of(&other, *id));
        }
        // And the next sync has nothing left to move.
        let again = apply_picks(
            &merged,
            &remote,
            &Resolutions::default(),
            &diff(&merged, &remote),
        )
        .expect("nothing to decide");
        for id in &lower {
            assert_eq!(parent_of(&again, *id), parent_of(&merged, *id));
        }
    }

    /// What is in the bin and gets too deep stays in there. At the top, what
    /// was deleted would be back.
    #[test]
    fn what_is_too_deep_in_the_bin_stays_deleted() {
        let merge = |local: &Database, remote: &Database| {
            save_with_a_password(local).expect("allowed");
            save_with_a_password(remote).expect("allowed");
            let report = diff(local, remote);
            let merged = apply_picks(local, remote, &Resolutions::default(), &report)
                .expect("nothing to decide");
            save_with_a_password(&merged).expect("can be saved");
            merged
        };
        let with_bin_below = |db: &mut Database, above: GroupId| {
            let bin = chain(db, above, 1)[0];
            db.meta.recyclebin_uuid = Some(bin.uuid());
            db.meta.recyclebin_enabled = Some(true);
            bin
        };

        // One device deletes a group, the other puts more into it.
        for (depth_of_the_bin, deleted, put_in) in
            [(1, 100, 80), (60, 60, 60), (MAX_GROUP_DEPTH - 1, 1, 1)]
        {
            let mut base = Database::new();
            let root = base.root().id();
            let above = chain(&mut base, root, depth_of_the_bin - 1);
            let bin = with_bin_below(&mut base, above.last().copied().unwrap_or(root));
            let deleted = chain(&mut base, root, deleted);
            let put_in = chain(&mut base, root, put_in);

            let local = moved(&base, deleted[0], bin);
            let remote = moved(&base, put_in[0], deleted[deleted.len() * 45 / 100]);
            let merged = merge(&local, &remote);
            for id in deleted.iter().chain(&put_in) {
                assert!(group_is_within(&merged, *id, bin));
            }
        }

        // Both devices move what the bin itself is in.
        let mut base = Database::new();
        let root = base.root().id();
        let top = chain(&mut base, root, 1)[0];
        let upper = chain(&mut base, root, 62);
        let lower = chain(&mut base, root, 62);
        let bin = with_bin_below(&mut base, lower[61]);
        let deleted = chain(&mut base, bin, 1)[0];
        let local = moved(&base, lower[0], upper[61]);
        let remote = moved(&base, upper[0], top);
        let merged = merge(&local, &remote);
        assert_eq!(parent_of(&merged, deleted), Some(bin));
        assert_eq!(parent_of(&merged, bin), Some(root));
    }

    /// A missing pick used to count as "keep local". A caller that forgot one
    /// decided about a password that way.
    #[test]
    fn apply_picks_refuses_when_a_pick_is_missing() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "local-pw");
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-pw");

        let report = diff(&local, &remote);
        let refused = apply_picks(&local, &remote, &Resolutions::default(), &report);
        assert!(matches!(
            refused,
            Err(ApplyError::Unanswered { missing }) if missing == [Thing::Entry(id.uuid())]
        ));
        let picks = Resolutions::for_entries([(id.to_string(), Side::Local)].into());
        let merged = apply_picks(&local, &remote, &picks, &report).expect("local pick");
        let entry = merged.entry(id).unwrap();
        assert_eq!(entry.get_password(), Some("local-pw"));
    }

    #[test]
    fn apply_picks_replaces_with_remote_when_picked() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "local-pw");
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-pw");

        let report = diff(&local, &remote);
        let mut picks = HashMap::new();
        picks.insert(id.to_string(), Side::Remote);

        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("remote pick should merge");
        let entry = merged.entry(id).unwrap();
        assert_eq!(entry.get_password(), Some("remote-pw"));
    }

    #[test]
    fn apply_picks_adds_remote_only_entries_to_root() {
        let local = Database::new();
        let mut remote = fork(&local);
        let remote_id = add(&mut remote, "NewRemote", "remote-secret");

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("remote-only entry should merge");

        // UUID preservation regression test (bug fixed in v0.2.1): the
        // entry must be findable by the *original* remote EntryId in the
        // merged DB, not just by title. Without this, cross-client sync
        // (FerrisPass ↔ KeePass2) accumulates duplicates exponentially
        // because each merge rewrites the UUID and other clients then
        // see "an entry I haven't seen before" on every cycle.
        let added = merged
            .entry(remote_id)
            .expect("remote entry's UUID must be preserved through apply_picks");
        assert_eq!(added.get_title(), Some("NewRemote"));
        assert_eq!(added.get_password(), Some("remote-secret"));
    }

    #[test]
    fn apply_picks_remote_pick_replaces_tags() {
        // Bug-B regression: pre-v0.2.1, picking Remote only copied 5
        // standard fields. Tags + custom_data + colors stayed at the
        // local value, producing a hybrid the user never asked for.
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "pw");
        local.entry_mut(id).unwrap().tags = vec!["personal".to_string()];

        let mut remote = fork(&local);
        // Diverge: local kept "personal", remote rewrites to "work" + "shared"
        local
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "local-pw");
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-pw");
        remote.entry_mut(id).unwrap().tags = vec!["work".to_string(), "shared".to_string()];

        let report = diff(&local, &remote);
        let conflict = report
            .conflicts
            .first()
            .expect("password divergence should produce a conflict");
        let tag_field = conflict
            .fields
            .iter()
            .find(|f| f.label == "Tags")
            .expect("Tags must be one of the field-diff rows");
        assert!(tag_field.differs, "tag-diff should fire when sets differ");
        // Quoted, so one tag containing the separator cannot read as two.
        assert_eq!(tag_field.local, "\"personal\"");
        assert_eq!(tag_field.remote, "\"work\", \"shared\"");

        // User picks Remote → all remote fields land on the merged entry,
        // including the tags.
        let mut picks = HashMap::new();
        picks.insert(id.to_string(), Side::Remote);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("remote tags should merge");

        let entry = merged.entry(id).unwrap();
        assert_eq!(entry.get_password(), Some("remote-pw"));
        assert_eq!(
            entry.tags,
            vec!["work".to_string(), "shared".to_string()],
            "Picking Remote must transplant tags, not just the 5 standard fields"
        );
    }

    /// Regression for the launch-feature precondition: pre-fix,
    /// `populate_from_view` only replayed the six standard fields, so
    /// any non-standard field on the local entry survived "pick remote"
    /// even when the remote side had explicitly removed it - and any
    /// remote-only custom field was silently lost. Either failure mode
    /// would have evaporated SAP_CONN-style configs on the next sync.
    #[test]
    fn apply_picks_remote_pick_replaces_custom_fields() {
        let mut local = Database::new();
        let id = add(&mut local, "SAP DEV", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .set_unprotected("SAP_CONN", "/H/old.host/S/3200");
        local
            .entry_mut(id)
            .unwrap()
            .set_unprotected("LOCAL_ONLY", "should-disappear");

        let mut remote = fork(&local);
        // Diverge passwords so a conflict gets surfaced (apply_picks only
        // touches entries that actually appear in `report.conflicts`).
        local
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "local-pw");
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-pw");
        // Remote keeps SAP_CONN but rewrites it, drops LOCAL_ONLY, and
        // adds a brand-new protected field.
        remote
            .entry_mut(id)
            .unwrap()
            .set_unprotected("SAP_CONN", "/H/new.host/S/3200");
        remote.entry_mut(id).unwrap().fields.remove("LOCAL_ONLY");
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected("API_TOKEN", "sk-remote-only");

        let report = diff(&local, &remote);
        let mut picks = HashMap::new();
        picks.insert(id.to_string(), Side::Remote);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("remote custom fields should merge");
        let entry = merged.entry(id).unwrap();

        // Remote's value wins.
        assert_eq!(entry.get("SAP_CONN"), Some("/H/new.host/S/3200"));
        // Local-only field that remote dropped is gone from the merged result.
        assert!(
            entry.get("LOCAL_ONLY").is_none(),
            "LOCAL_ONLY should not survive a pick-Remote when remote dropped it"
        );
        // Remote-only field made it across.
        assert_eq!(entry.get("API_TOKEN"), Some("sk-remote-only"));
        // And the protection bit on that new field is preserved.
        let api_field = entry.fields.get("API_TOKEN").expect("API_TOKEN present");
        assert!(
            api_field.is_protected(),
            "Protected bit must round-trip through the conflict-pick path"
        );
    }

    #[test]
    fn otp_participates_in_diff_and_remote_pick_preserves_protection() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::OTP, "otpauth://totp/GitHub:alice?secret=LOCAL");
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::OTP, "otpauth://totp/GitHub:alice?secret=REMOTE");

        let report = diff(&local, &remote);
        let conflict = report.conflicts.first().expect("OTP change must conflict");
        let otp = conflict
            .fields
            .iter()
            .find(|field| field.label == "OTP")
            .expect("OTP needs its own redacted diff row");
        assert!(otp.differs);
        assert!(!otp.local.contains("LOCAL"));
        assert!(!otp.remote.contains("REMOTE"));

        let picks = HashMap::from([(id.to_string(), Side::Remote)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("OTP-aware merge should succeed");
        let entry = merged.entry(id).unwrap();
        let field = entry.fields.get(fields::OTP).unwrap();
        assert_eq!(field.get(), "otpauth://totp/GitHub:alice?secret=REMOTE");
        assert!(field.is_protected());
    }

    #[test]
    fn protection_only_change_is_detected_and_applied() {
        let mut local = Database::new();
        let id = add(&mut local, "Service", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .set_unprotected("API_TOKEN", "same-value");
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected("API_TOKEN", "same-value");

        let report = diff(&local, &remote);
        let conflict = report
            .conflicts
            .first()
            .expect("changing only the protection bit must conflict");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| field.label == "Protected fields" && field.differs)
        );

        let picks = HashMap::from([(id.to_string(), Side::Remote)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("protection-aware merge should succeed");
        let entry = merged.entry(id).unwrap();
        let field = entry.fields.get("API_TOKEN").unwrap();
        assert_eq!(field.get(), "same-value");
        assert!(field.is_protected());
    }

    #[test]
    fn remote_group_and_entry_location_are_preserved() {
        let local = Database::new();
        let mut remote = fork(&local);
        let (group_id, entry_id) = {
            let mut root = remote.root_mut();
            let mut group = root.add_group();
            group.name = "Infrastructure".into();
            let group_id = group.id();
            let mut entry = group.add_entry();
            entry.set_unprotected(fields::TITLE, "Router");
            entry.set_protected(fields::PASSWORD, "secret");
            (group_id, entry.id())
        };

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("remote group tree should merge");

        assert_eq!(merged.group(group_id).unwrap().name, "Infrastructure");
        assert_eq!(merged.entry(entry_id).unwrap().parent().id(), group_id);
    }

    #[test]
    fn remote_tombstone_deletes_local_entry() {
        let mut local = Database::new();
        let id = add(&mut local, "Deleted elsewhere", "pw");
        let mut remote = fork(&local);
        history::delete(remote.entry_mut(id).unwrap());

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("tombstone-aware merge should succeed");
        assert!(merged.entry(id).is_none());
        assert!(merged.deleted_objects.contains_key(&id.uuid()));
    }

    /// Two people share a vault. One puts an entry into a folder, new or from
    /// somewhere else, and the other one deletes the folder for good without
    /// having seen that. The entry stays, and the folder with it, whichever
    /// device merges. Then both are at rest.
    #[test]
    fn an_entry_put_into_a_folder_deleted_elsewhere_survives() {
        let ago = |seconds| Some(Times::now() - chrono::TimeDelta::seconds(seconds));
        let mut base = Database::new();
        let folder = base.root_mut().add_group().id();
        base.group_mut(folder)
            .expect("folder")
            .times
            .last_modification = ago(9000);
        let known = add(&mut base, "Known", "secret");
        let old = {
            let mut folder = base.group_mut(folder).expect("folder");
            let mut old = folder.add_entry();
            old.times.last_modification = ago(9000);
            old.id()
        };
        let mut entry = base.entry_mut(known).expect("entry");
        entry.times.last_modification = ago(9000);
        entry.times.location_changed = ago(9000);
        let mut deleted = base.clone();
        let mut group = deleted.group_mut(folder).expect("folder");
        group.track_changes().remove().expect("not the root");

        let mut added = base.clone();
        let new = {
            let mut folder = added.group_mut(folder).expect("folder");
            let mut new = folder.add_entry();
            new.set_unprotected(fields::TITLE, "New");
            new.set_protected(fields::PASSWORD, "typed in a minute ago");
            new.add_attachment("codes.txt", Value::Unprotected(b"1 2 3".to_vec()));
            new.times.last_modification = ago(60);
            new.times.location_changed = ago(60);
            new.id()
        };
        // Some programs leave the modification time alone when they move an entry.
        let [moved, moved_here] = [ago(9000), ago(60)].map(|changed| {
            let mut db = base.clone();
            let mut entry = db.entry_mut(known).expect("entry");
            entry.move_to(folder).expect("moves");
            entry.times.location_changed = ago(60);
            entry.times.last_modification = changed;
            db
        });

        for (ours, id) in [(&added, new), (&moved, known), (&moved_here, known)] {
            let [here, there] = [(ours, &deleted), (&deleted, ours)].map(|(local, remote)| {
                assert!(!diff(local, remote).needs_a_decision());
                merged_with(local, remote, Side::Local)
            });
            for merged in [&here, &there] {
                let entry = merged.entry(id).expect("the entry");
                assert_eq!(entry.parent().id(), folder);
                let before = ours.entry(id).expect("entry");
                assert_eq!(entry.get(fields::PASSWORD), before.get(fields::PASSWORD));
                let files = |entry: &EntryRef<'_>| -> Vec<Vec<u8>> {
                    entry
                        .attachments()
                        .map(|file| file.data.get().clone())
                        .collect()
                };
                assert_eq!(files(&entry), files(&before));
                assert!(merged.entry(old).is_none(), "deleted with the folder");
            }
            assert!(diff(&here, &there).is_clean());
            assert!(diff(&there, &here).is_clean());
            assert!(merged_with(&here, &there, Side::Local) == here);
        }
    }

    /// An entry changed after another device deleted it is there again. Its
    /// deletion is history then, or the two would send each other the file at
    /// every sync, one with the record of it and one without.
    #[test]
    fn an_entry_that_outlived_its_deletion_brings_both_devices_to_rest() {
        let ago = |seconds| Some(Times::now() - chrono::TimeDelta::seconds(seconds));
        let mut deleted = Database::new();
        let id = add(&mut deleted, "GitHub", "secret");
        let mut changed = deleted.clone();
        changed
            .entry_mut(id)
            .expect("entry")
            .times
            .last_modification = ago(60);
        history::delete(deleted.entry_mut(id).expect("entry"));
        deleted.deleted_objects.insert(id.uuid(), ago(100));
        let here = merged_with(&changed, &deleted, Side::Local);
        let there = merged_with(&deleted, &changed, Side::Local);
        for (local, remote) in [(&here, &there), (&there, &here)] {
            assert!(local.entry(id).is_some());
            assert!(!diff(local, remote).has_local_contribution());
        }
    }

    /// A folder moved to another place is not in the old one any more, even
    /// where another device still has it there and hears that the old one is
    /// deleted.
    #[test]
    fn a_folder_moved_out_of_a_deleted_one_keeps_its_entries() {
        let ago = |seconds| Some(Times::now() - chrono::TimeDelta::seconds(seconds));
        let mut base = Database::new();
        let [folder, elsewhere] = [(); 2].map(|()| base.root_mut().add_group().id());
        let inner = base.group_mut(folder).expect("folder").add_group().id();
        let entry = base.group_mut(inner).expect("folder").add_entry().id();
        for id in [folder, elsewhere, inner] {
            let times = &mut base.group_mut(id).expect("folder").times;
            times.last_modification = ago(9000);
            times.location_changed = ago(9000);
        }
        base.entry_mut(entry)
            .expect("entry")
            .times
            .last_modification = ago(9000);
        let mut deleted = base.clone();
        let mut group = deleted.group_mut(inner).expect("folder");
        group.track_changes().move_to(elsewhere).expect("moves");
        let mut group = deleted.group_mut(folder).expect("folder");
        group.track_changes().remove().expect("not the root");
        for (local, remote) in [(&base, &deleted), (&deleted, &base)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(merged.entry(entry).expect("entry").parent().id(), inner);
            let inner = merged.group(inner).expect("the folder");
            assert_eq!(inner.parent().expect("a parent").id(), elsewhere);
            assert!(merged.group(folder).is_none());
        }
    }

    /// A vault with a recycle bin: an entry and a folder in it, which holds
    /// an entry with an earlier version and a file, and below that one more.
    /// The second copy is of a device that has emptied the bin ten minutes ago.
    fn with_a_bin_emptied_elsewhere() -> ([Database; 2], GroupId, [EntryId; 3]) {
        let ago = |seconds| Some(Times::now() - chrono::TimeDelta::seconds(seconds));
        let mut base = Database::new();
        let bin = base.root_mut().add_group().id();
        base.meta.recyclebin_enabled = Some(true);
        base.meta.recyclebin_uuid = Some(bin.uuid());
        let folder = base.group_mut(bin).expect("bin").add_group().id();
        let inner = base.group_mut(folder).expect("folder").add_group().id();
        let entries = [bin, folder, inner].map(|parent| {
            let mut parent = base.group_mut(parent).expect("folder");
            let mut entry = parent.add_entry();
            entry.set_protected(fields::PASSWORD, "the first one");
            entry.times.last_modification = ago(9500);
            history::archive(&mut entry);
            entry.set_protected(fields::PASSWORD, "secret");
            entry.add_attachment("codes.txt", Value::Unprotected(b"1 2 3".to_vec()));
            entry.times.last_modification = ago(9000);
            entry.times.location_changed = ago(9000);
            entry.id()
        });
        for id in [bin, folder, inner] {
            let times = &mut base.group_mut(id).expect("folder").times;
            times.last_modification = ago(9000);
            times.location_changed = ago(9000);
        }
        let mut emptied = base.clone();
        let mut group = emptied.group_mut(folder).expect("folder");
        group.track_changes().remove().expect("not the root");
        history::delete(emptied.entry_mut(entries[0]).expect("entry"));
        for deleted in emptied.deleted_objects.values_mut() {
            *deleted = ago(600);
        }
        ([base, emptied], folder, entries)
    }

    /// Both devices merge, with nothing to decide. Each of `kept` is where it
    /// is in `ours`, with all it holds, the other entries are gone, and then
    /// the two are at rest.
    #[track_caller]
    fn assert_kept(ours: &Database, emptied: &Database, kept: &[EntryId]) {
        let [here, there] = [(ours, emptied), (emptied, ours)].map(|(local, remote)| {
            assert!(!diff(local, remote).needs_a_decision());
            merged_with(local, remote, Side::Local)
        });
        for merged in [&here, &there] {
            assert_eq!(merged.num_entries(), kept.len());
            for id in kept {
                let entry = merged.entry(*id).expect("the entry");
                let before = ours.entry(*id).expect("entry");
                assert_eq!(entry.parent().id(), before.parent().id());
                assert_eq!(entry.get(fields::PASSWORD), before.get(fields::PASSWORD));
                let file = entry.attachments().next().expect("the file");
                assert_eq!(*file.data.get(), b"1 2 3".to_vec());
                assert_eq!(earlier_passwords(merged, *id), earlier_passwords(ours, *id));
            }
        }
        assert!(diff(&here, &there).is_clean());
        assert!(diff(&there, &here).is_clean());
        assert!(merged_with(&here, &there, Side::Local) == here);
    }

    fn earlier_passwords(db: &Database, id: EntryId) -> Vec<String> {
        let entry = db.entry(id).expect("entry");
        let history = entry.history.as_ref().expect("a history");
        let earlier = history.get_entries().iter();
        earlier
            .map(|entry| entry.get(fields::PASSWORD).expect("password").to_owned())
            .collect()
    }

    /// One device restores a folder, and another one that has not seen it had
    /// emptied the recycle bin before. Only the folder says that it was moved,
    /// and what is in it comes along.
    #[test]
    fn a_folder_restored_from_a_bin_emptied_elsewhere_keeps_its_entries() {
        let ([base, emptied], folder, [_, in_folder, below]) = with_a_bin_emptied_elsewhere();
        let snapshot = crate::keepass::repository::snapshot_from_database(&base);
        let mut doc = crate::keepass::VaultDocument::new(base.clone(), snapshot, "pw".into(), None);
        doc.restore_group(&folder.to_string()).expect("restores");
        let ours = doc.database();
        let restored = ours.group(folder).expect("folder");
        assert_eq!(restored.parent().expect("a parent").id(), ours.root().id());
        assert_kept(ours, &emptied, &[in_folder, below]);
        // Nobody has taken it out.
        assert_kept(&base, &emptied, &[]);
    }

    /// The same for an entry on its own, also for one moved by a program that
    /// notes nothing but the time of the move.
    #[test]
    fn an_entry_restored_from_a_bin_emptied_elsewhere_survives() {
        let ([base, emptied], _, [entry, ..]) = with_a_bin_emptied_elsewhere();
        let snapshot = crate::keepass::repository::snapshot_from_database(&base);
        let mut doc = crate::keepass::VaultDocument::new(base.clone(), snapshot, "pw".into(), None);
        doc.restore_entry(&entry.to_string()).expect("restores");
        assert_kept(doc.database(), &emptied, &[entry]);

        let mut moved = base.clone();
        let root = moved.root().id();
        let mut restored = moved.entry_mut(entry).expect("entry");
        restored.move_to(root).expect("moves");
        restored.times.location_changed = Some(Times::now());
        assert_kept(&moved, &emptied, &[entry]);
    }

    /// The device that restores the folder has put an entry into a new folder
    /// in it before, which the other one has never seen.
    #[test]
    fn a_new_folder_in_a_restored_one_keeps_its_entries() {
        let ([mut base, emptied], folder, [_, entry, below]) = with_a_bin_emptied_elsewhere();
        let before = Some(Times::now() - chrono::TimeDelta::seconds(700));
        let new = {
            let mut folder = base.group_mut(folder).expect("folder");
            let mut new = folder.add_group();
            new.times.last_modification = before;
            new.times.location_changed = before;
            new.id()
        };
        let mut moved = base.entry_mut(entry).expect("entry");
        moved.move_to(new).expect("moves");
        moved.times.location_changed = before;
        let snapshot = crate::keepass::repository::snapshot_from_database(&base);
        let mut doc = crate::keepass::VaultDocument::new(base, snapshot, "pw".into(), None);
        doc.restore_group(&folder.to_string()).expect("restores");
        assert_kept(doc.database(), &emptied, &[entry, below]);
    }

    /// One device deletes an entry for good and later the folder it was in.
    /// That another one had moved the folder in between brings neither back.
    #[test]
    fn a_folder_deleted_for_good_after_it_was_moved_stays_deleted() {
        let ago = |seconds| Some(Times::now() - chrono::TimeDelta::seconds(seconds));
        let ([base, mut emptied], folder, [_, entry, _]) = with_a_bin_emptied_elsewhere();
        emptied.deleted_objects.insert(entry.uuid(), ago(800));
        let mut ours = base;
        let root = ours.root().id();
        let mut moved = ours.group_mut(folder).expect("folder");
        moved.move_to(root).expect("moves");
        moved.times.location_changed = ago(700);
        moved.times.last_modification = ago(700);
        assert_kept(&ours, &emptied, &[]);
        assert!(
            merged_with(&ours, &emptied, Side::Local)
                .group(folder)
                .is_none()
        );
    }

    #[test]
    fn local_tombstone_forces_writeback_and_is_not_resurrected() {
        let mut local = Database::new();
        let id = add(&mut local, "Deleted locally", "pw");
        let remote = fork(&local);
        history::delete(local.entry_mut(id).unwrap());

        let report = diff(&local, &remote);
        assert!(
            report.has_local_contribution(),
            "a local tombstone must force upload of the merged result"
        );
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("newer local tombstone should merge");
        assert!(merged.entry(id).is_none());
        assert!(merged.deleted_objects.contains_key(&id.uuid()));
    }

    #[test]
    fn manual_remote_pick_keeps_both_losing_and_existing_history() {
        use chrono::NaiveDate;

        let older = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "local-current");
        let mut remote = fork(&local);

        let mut old_remote = remote.entry(id).unwrap().deref().clone();
        old_remote.history = None;
        old_remote.set_protected(fields::PASSWORD, "remote-history");
        old_remote.times.last_modification = Some(older);
        remote
            .entry_mut(id)
            .unwrap()
            .history
            .get_or_insert_default()
            .add_entry(old_remote);

        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-current");
        let report = diff(&local, &remote);
        let picks = HashMap::from([(id.to_string(), Side::Remote)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("history-aware merge should succeed");

        let entry = merged.entry(id).unwrap();
        assert_eq!(entry.get_password(), Some("remote-current"));
        let history_passwords: Vec<_> = entry
            .history
            .as_ref()
            .unwrap()
            .get_entries()
            .iter()
            .filter_map(|historical| historical.get_password())
            .collect();
        assert!(history_passwords.contains(&"local-current"));
        assert!(history_passwords.contains(&"remote-history"));
    }

    #[test]
    fn attachment_added_only_locally_is_preserved_by_merge() {
        let mut local = Database::new();
        let id = add(&mut local, "With attachment", "pw");
        let remote = fork(&local);
        local
            .entry_mut(id)
            .unwrap()
            .add_attachment("secret.bin", Value::protected(vec![1, 2, 3]));

        let report = diff(&local, &remote);
        let picks = HashMap::from([(id.to_string(), Side::Local)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("the locally selected attachment must survive the merge");

        let entry = merged.entry(id).unwrap();
        let attachment = entry.attachment_by_name("secret.bin").unwrap();
        assert_eq!(attachment.data.get(), &[1, 2, 3]);
        assert!(attachment.data.is_protected());
    }

    #[test]
    fn equal_attachment_counts_with_different_data_can_pick_remote() {
        let mut local = Database::new();
        let id = add(&mut local, "Changed attachment", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .add_attachment("secret.bin", Value::protected(vec![1, 2, 3]));
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .attachment_by_name_mut("secret.bin")
            .unwrap()
            .data = Value::protected(vec![4, 5, 6]);

        let report = diff(&local, &remote);
        assert_eq!(report.conflicts.len(), 1);
        assert!(
            report.conflicts[0]
                .fields
                .iter()
                .any(|field| field.label == "Attachments" && field.differs)
        );

        let picks = HashMap::from([(id.to_string(), Side::Remote)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("remote attachment bytes must be selectable");
        let entry = merged.entry(id).unwrap();
        let attachment = entry.attachment_by_name("secret.bin").unwrap();
        assert_eq!(attachment.data.get(), &[4, 5, 6]);
        assert!(attachment.data.is_protected());
        assert_eq!(
            merged.num_attachments(),
            2,
            "losing bytes remain in history"
        );
    }

    #[test]
    fn attachment_rename_with_unchanged_bytes_is_detected_and_applied() {
        let mut local = Database::new();
        let id = add(&mut local, "Renamed attachment", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .add_attachment("old.bin", Value::unprotected(vec![7, 8, 9]));
        let mut remote = fork(&local);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry.remove_attachment_by_name("old.bin");
            entry.add_attachment("new.bin", Value::unprotected(vec![7, 8, 9]));
        }

        let report = diff(&local, &remote);
        assert_eq!(report.conflicts.len(), 1);
        let picks = HashMap::from([(id.to_string(), Side::Remote)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("attachment rename must be mergeable");
        let entry = merged.entry(id).unwrap();
        assert!(entry.attachment_by_name("old.bin").is_none());
        assert_eq!(
            entry.attachment_by_name("new.bin").unwrap().data.get(),
            &[7, 8, 9]
        );
    }

    #[test]
    fn identical_attachment_stores_merge_instead_of_wedging() {
        let mut local = Database::new();
        let id = add(&mut local, "With attachment", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .add_attachment("secret.bin", Value::protected(vec![1, 2, 3]));
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-newer");

        let report = diff(&local, &remote);
        let picks = HashMap::from([(id.to_string(), Side::Remote)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("identical attachment stores must not block conflict resolution");

        assert_eq!(merged.num_attachments(), 1);
        assert_eq!(
            merged.entry(id).unwrap().get_password(),
            Some("remote-newer")
        );
    }

    #[test]
    fn policy_resolved_merge_warnings_are_not_fatal() {
        let mut db = Database::new();
        let entry = add(&mut db, "Any", "pw");
        let group = db.root().id();

        // Outcomes the fork already resolved without losing anything.
        for benign in [
            MergeWarning::DivergedHistory {
                entry,
                at: Times::epoch(),
            },
            MergeWarning::CannotMoveRootGroup { group },
            MergeWarning::MissingHistoryTimestamp {
                side: keepass::db::MergeSide::Destination,
                entry,
            },
            MergeWarning::MissingHistoryTimestamp {
                side: keepass::db::MergeSide::Source,
                entry,
            },
            MergeWarning::NoHistory {
                side: keepass::db::MergeSide::Source,
                entry,
            },
        ] {
            assert!(
                warning_is_policy_resolved(&benign),
                "misclassified: {benign}"
            );
        }
        // Everything that silently discards a remote change stays fatal:
        // dropped entries, discarded moves, unorderable moves (the fork
        // keeps local and the next upload overwrites the remote move), and
        // missing timestamps on *current* entries/groups (a remote rename
        // would lose against the epoch substitute).
        for lossy in [
            MergeWarning::CannotAddEntry {
                entry,
                parent: group,
            },
            MergeWarning::CannotMoveEntry { entry, into: group },
            MergeWarning::CannotMoveGroup { group, into: group },
            MergeWarning::AmbiguousEntryMove { entry },
            MergeWarning::AmbiguousGroupMove { group },
            MergeWarning::MissingEntryTimestamp {
                side: keepass::db::MergeSide::Source,
                entry,
            },
            MergeWarning::MissingGroupTimestamp {
                side: keepass::db::MergeSide::Destination,
                group,
            },
        ] {
            assert!(
                !warning_is_policy_resolved(&lossy),
                "misclassified: {lossy}"
            );
        }
    }

    /// The fork's `Display` text is what the user sees in "Merge blocked",
    /// and what earlier versions of this module classified by. Pinning it
    /// keeps a reworded message a visible change rather than a silent one.
    #[test]
    fn fork_warning_wording_is_pinned() {
        let mut db = Database::new();
        let entry = add(&mut db, "Any", "pw");
        let group = db.root().id();

        assert_eq!(
            MergeWarning::CannotAddEntry {
                entry,
                parent: group
            }
            .to_string(),
            format!(
                "Cannot add entry {entry} because its parent group {group} does not exist in the \
                 destination database."
            )
        );
        assert_eq!(
            MergeWarning::MissingEntryTimestamp {
                side: keepass::db::MergeSide::Source,
                entry
            }
            .to_string(),
            format!("Source entry {entry} did not have a last modification timestamp")
        );
        assert_eq!(
            MergeWarning::CannotMoveRootGroup { group }.to_string(),
            format!("Cannot move root group {group}")
        );
    }

    #[test]
    fn missing_entry_timestamp_allows_resolved_move_and_history_merge() {
        let earlier = Times::epoch() + chrono::Duration::seconds(1);
        let later = earlier + chrono::Duration::seconds(1);
        let mut local = Database::new();
        let origin_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Origin".into();
            group.id()
        };
        let target_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Target".into();
            group.id()
        };
        let entry_id = {
            let mut origin = local.group_mut(origin_id).unwrap();
            let mut entry = origin.add_entry();
            entry.set_unprotected(fields::TITLE, "Legacy");
            entry.set_protected(fields::PASSWORD, "pw");
            entry.times.last_modification = Some(earlier);
            entry.times.location_changed = Some(earlier);
            entry.id()
        };

        let mut remote = fork(&local);
        remote
            .entry_mut(entry_id)
            .unwrap()
            .move_to(target_id)
            .unwrap();
        remote.entry_mut(entry_id).unwrap().times.location_changed = Some(later);
        remote.entry_mut(entry_id).unwrap().times.last_modification = None;
        let mut historical = remote.entry(entry_id).unwrap().deref().clone();
        historical.history = None;
        historical.times.last_modification = Some(Times::epoch());
        historical.set_unprotected(fields::NOTES, "legacy history");
        remote
            .entry_mut(entry_id)
            .unwrap()
            .history
            .get_or_insert_default()
            .add_entry(historical);

        // Exercise the real fork warning: the current content is unchanged,
        // while location and history are independently and safely merged.
        let mut raw_merged = local.clone();
        let log = raw_merged.merge(&remote).expect("fork merge precondition");
        assert!(log.warnings.contains(&MergeWarning::MissingEntryTimestamp {
            side: keepass::db::MergeSide::Source,
            entry: entry_id,
        }));

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("resolved move and history must not make timestamp warning fatal");
        let entry = merged.entry(entry_id).unwrap();
        assert_eq!(entry.parent().id(), target_id);
        assert_eq!(entry.history.as_ref().unwrap().get_entries().len(), 1);
    }

    /// An unorderable move used to be fail-closed: nothing surfaced it, so
    /// the merge refused and the user had no way to answer. It is a conflict
    /// now, with a row saying where each side put the entry, and the answer
    /// decides the placement.
    #[test]
    fn an_unorderable_entry_move_is_asked_rather_than_refused() {
        let timestamp = Times::epoch() + chrono::Duration::seconds(1);
        let mut local = Database::new();
        let origin_id = {
            let mut root = local.root_mut();
            root.add_group().id()
        };
        let target_id = {
            let mut root = local.root_mut();
            root.add_group().id()
        };
        let entry_id = {
            let mut origin = local.group_mut(origin_id).unwrap();
            let mut entry = origin.add_entry();
            entry.set_unprotected(fields::TITLE, "Ambiguous move");
            entry.times.last_modification = Some(timestamp);
            entry.times.location_changed = Some(timestamp);
            entry.id()
        };
        let mut remote = fork(&local);
        remote
            .entry_mut(entry_id)
            .unwrap()
            .move_to(target_id)
            .unwrap();
        remote.entry_mut(entry_id).unwrap().times.last_modification = None;
        remote.entry_mut(entry_id).unwrap().times.location_changed = Some(timestamp);

        // Equal concrete location timestamps do not emit the fork's missing-
        // location warning, but they also do not identify which move won.
        let mut raw_merged = local.clone();
        let log = raw_merged.merge(&remote).expect("fork merge precondition");
        assert!(log.warnings.contains(&MergeWarning::MissingEntryTimestamp {
            side: keepass::db::MergeSide::Source,
            entry: entry_id,
        }));

        let report = diff(&local, &remote);
        let conflict = report
            .conflicts
            .first()
            .expect("nothing can rank the move, so it has to be asked");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| field.label == "Location" && field.local != field.remote),
            "and the row has to say where each side put it: {:?}",
            conflict.fields
        );

        let picks = Resolutions {
            entries: HashMap::from([(entry_id.to_string(), Side::Remote)]),
            groups: HashMap::new(),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged.entry(entry_id).expect("the entry").parent().id(),
            target_id,
            "choosing theirs has to put it where they put it"
        );
    }

    #[test]
    fn missing_group_timestamp_allows_independent_child_addition() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Legacy".into();
            group.id()
        };
        let mut remote = fork(&local);
        let child_id = {
            let mut group = remote.group_mut(group_id).unwrap();
            let mut child = group.add_entry();
            child.set_unprotected(fields::TITLE, "Added elsewhere");
            child.id()
        };
        remote.group_mut(group_id).unwrap().times.last_modification = None;

        let mut raw_merged = local.clone();
        let log = raw_merged.merge(&remote).expect("fork merge precondition");
        assert!(log.warnings.contains(&MergeWarning::MissingGroupTimestamp {
            side: keepass::db::MergeSide::Source,
            group: group_id,
        }));

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("group membership must not make timestamp warning fatal");
        assert_eq!(merged.entry(child_id).unwrap().parent().id(), group_id);
    }

    #[test]
    fn missing_group_timestamp_with_divergent_content_is_a_question() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Local name".into();
            group.id()
        };
        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().name = "Remote name".into();
        remote.group_mut(group_id).unwrap().times.last_modification = None;

        let mut raw_merged = local.clone();
        let log = raw_merged.merge(&remote).expect("fork merge precondition");
        assert!(log.warnings.contains(&MergeWarning::MissingGroupTimestamp {
            side: keepass::db::MergeSide::Source,
            group: group_id,
        }));

        // A missing timestamp cannot rank the two sides, so this is a
        // question, not a wedge. It used to be fatal, which meant sync
        // stopped for good against a vault some other client wrote without
        // timestamps.
        let report = diff(&local, &remote);
        assert_eq!(report.group_conflicts.len(), 1);
        let picks = all_from(Side::Local, &report);
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged.group(group_id).expect("group").name,
            "Local name",
            "and the default keeps this machine's version"
        );

        // An id neither side carries remains fail-closed as well: the
        // equivalence check cannot confirm anything about an object it
        // cannot find.
        let unknown = MergeWarning::MissingEntryTimestamp {
            side: keepass::db::MergeSide::Source,
            entry: add(&mut Database::new(), "Elsewhere", "pw"),
        };
        assert!(!warning_is_harmless(&unknown, &local, &remote));
    }

    /// A remote-only custom icon used to be fatal: the fork copied the icon
    /// reference but not the image, so the merge was refused outright rather
    /// than write a reference nothing could resolve. Downloading favicons on
    /// one machine therefore made that vault unsyncable. The fork now carries
    /// the image, and the merge has to succeed with the picture intact.
    #[test]
    fn a_remote_only_custom_icon_survives_the_merge() {
        use chrono::NaiveDate;
        let older = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let newer = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(13, 0, 0)
            .unwrap();

        let mut local = Database::new();
        let id = add(&mut local, "With custom icon", "pw");
        local.entry_mut(id).unwrap().times.last_modification = Some(older);
        let mut remote = fork(&local);
        let image = vec![1, 2, 3];
        remote
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(image.clone());
        remote.entry_mut(id).unwrap().times.last_modification = Some(newer);

        let merged = apply_picks(
            &local,
            &remote,
            &Resolutions::default(),
            &diff(&local, &remote),
        )
        .expect("a remote icon is merged, not refused");

        let entry = merged.entry(id).expect("entry survives");
        assert_eq!(
            entry.custom_icon().expect("icon resolves").data,
            image,
            "the image travelled with the reference"
        );
    }

    /// The merge lets a reference share a picture the other copy already
    /// holds under its own id, so one round trip leaves both copies showing
    /// the same favicon under two ids, with the entry's clock untouched.
    /// Compared by id, that asked about every entry with a favicon, and
    /// either answer changed nothing on screen.
    #[test]
    fn the_same_picture_under_two_ids_is_one_entry_icon() {
        let tied = keepass::db::Times::now();
        let picture = vec![0x89, b'P', b'N', b'G', 7];

        let mut local = Database::new();
        let id = add(&mut local, "AdWords", "pw");
        let ours = local
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone())
            .id();
        local.entry_mut(id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        let theirs = remote
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone())
            .id();
        remote.entry_mut(id).unwrap().times.last_modification = Some(tied);
        assert_ne!(ours, theirs, "one picture, two ids");

        let report = diff(&local, &remote);
        assert!(
            report.conflicts.is_empty(),
            "nothing to ask: {:?}",
            report.conflicts
        );
        assert!(
            !report.has_local_contribution(),
            "and nothing to send back either"
        );

        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("the fork's tie check sees one icon");
        let entry = merged.entry(id).expect("entry survives");
        assert_eq!(
            entry.icon(),
            Some(&Icon::Custom(ours)),
            "this copy keeps its own reference"
        );
        assert_eq!(entry.custom_icon().expect("which resolves").data, picture);
    }

    /// The same for a group, which has its own comparison, its own
    /// conflict list and its own alignment before the fork's merge.
    #[test]
    fn the_same_picture_under_two_ids_is_one_group_icon() {
        let tied = keepass::db::Times::now();
        let picture = vec![0x89, b'P', b'N', b'G', 8];

        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let ours = local
            .group_mut(group_id)
            .unwrap()
            .set_icon_custom_new(picture.clone())
            .id();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        let theirs = remote
            .group_mut(group_id)
            .unwrap()
            .set_icon_custom_new(picture.clone())
            .id();
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        assert_ne!(ours, theirs, "one picture, two ids");

        let report = diff(&local, &remote);
        assert!(
            report.group_conflicts.is_empty(),
            "nothing to ask: {:?}",
            report.group_conflicts
        );
        assert!(
            !report.has_local_contribution(),
            "a reference is not a contribution"
        );

        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("the fork's tie check sees one icon");
        let group = merged.group(group_id).expect("group survives");
        assert_eq!(
            group.icon(),
            Some(&Icon::Custom(ours)),
            "this copy keeps its own reference"
        );
        assert_eq!(group.custom_icon().expect("which resolves").data, picture);
    }

    /// The other copy can keep a different picture under this copy's id
    /// while showing this picture under its own. Adopting the picture then
    /// minted a fresh id on that side alone, the two references still
    /// differed, and the fork refused the tie. Both sides now follow the
    /// fresh id.
    #[test]
    fn a_picture_whose_id_is_taken_on_the_other_side_is_shared_under_a_fresh_one() {
        let tied = keepass::db::Times::now();
        let picture = vec![0x89, b'P', b'N', b'G', 10];
        let other = vec![0x89, b'P', b'N', b'G', 11];

        let mut local = Database::new();
        let id = add(&mut local, "AdWords", "pw");
        let ours = local
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone())
            .id();
        local.entry_mut(id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        // Something there keeps our id alive, then repaints it.
        let bystander = add(&mut remote, "Analytics", "pw");
        remote
            .entry_mut(bystander)
            .unwrap()
            .set_icon_custom(ours)
            .expect("the id is here");
        remote
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone());
        remote.entry_mut(id).unwrap().times.last_modification = Some(tied);
        remote.custom_icon_mut(ours).expect("still referenced").data = other.clone();

        let report = diff(&local, &remote);
        assert!(
            report.conflicts.is_empty(),
            "the entry shows one picture on both sides: {:?}",
            report.conflicts
        );

        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("shared under a fresh id");
        assert_eq!(
            merged
                .entry(id)
                .unwrap()
                .custom_icon()
                .expect("resolves")
                .data,
            picture
        );
        assert_eq!(
            merged
                .entry(bystander)
                .unwrap()
                .custom_icon()
                .expect("resolves")
                .data,
            other,
            "and the other picture arrived with its entry"
        );
    }

    /// A merge retargets an archived version's custom icon too, to whichever
    /// id the picture already has on the receiving side, so after one round
    /// trip one version references two ids on the two copies. Digested by
    /// reference, each side looked to hold a version the other had never
    /// seen, and both uploaded on every sync.
    #[test]
    fn an_archived_version_showing_the_same_picture_under_another_id_is_the_same_version() {
        use chrono::NaiveDate;
        let at = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let picture = vec![0x89, b'P', b'N', b'G', 9];

        let mut local = Database::new();
        let id = add(&mut local, "AdWords", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone());
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone());
        // The same version on both sides, each carrying its copy's id.
        add_history_at(&mut local, id, "archived", at);
        add_history_at(&mut remote, id, "archived", at);

        let report = diff(&local, &remote);
        assert!(
            !report.local_history_ahead,
            "the other copy has this version, under its own id"
        );
        assert!(!report.has_local_contribution());
    }

    /// Expanding a group in KeePassXC writes `IsExpanded` without touching
    /// the modification time, so two copies routinely disagree on it while
    /// their clocks tie.
    ///
    /// That used to trip the fork's fail-closed check, and this module bought
    /// its way past it by stamping the group as modified now. The stamp
    /// outlives the merge: the next sync reads it as a real edit and lets it
    /// win last-write-wins against somebody's actual rename. The fork ignores
    /// view state itself now, so there is nothing left to buy off.
    #[test]
    fn a_group_that_differs_only_in_view_state_keeps_its_modification_time() {
        use chrono::NaiveDate;
        let at = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();

        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        local.group_mut(group_id).unwrap().is_expanded = true;
        local.group_mut(group_id).unwrap().times.last_modification = Some(at);

        // Collapsed there, and nothing else about it differs.
        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().is_expanded = false;

        let report = diff(&local, &remote);
        assert!(
            report.group_conflicts.is_empty(),
            "view state is nobody's edit: {:?}",
            report.group_conflicts
        );

        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("view state is not a divergence");

        assert_eq!(
            merged
                .group(group_id)
                .expect("group survives")
                .times
                .last_modification,
            Some(at),
            "a collapsed twisty is not an edit to stamp"
        );
    }

    /// The same version, and the merge has to end with one of it.
    ///
    /// This module can align the reference on a current entry before handing
    /// the two files to the fork, but an archived version is inside the entry
    /// the fork merges, out of reach. The fork ranked those by their raw
    /// reference, kept both and warned, so a vault with favicons grew a
    /// duplicate version per entry per round trip until the history cap
    /// trimmed real versions away to make room.
    #[test]
    fn an_archived_version_seen_on_both_sides_survives_the_merge_once() {
        use chrono::NaiveDate;
        let at = NaiveDate::from_ymd_opt(2026, 5, 7)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let picture = vec![0x89, b'P', b'N', b'G', 12];

        let mut local = Database::new();
        let id = add(&mut local, "AdWords", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone());
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(picture.clone());
        add_history_at(&mut local, id, "archived", at);
        add_history_at(&mut remote, id, "archived", at);

        let merged = apply_picks(
            &local,
            &remote,
            &Resolutions::default(),
            &diff(&local, &remote),
        )
        .expect("one picture on both sides is not a divergence");

        assert_eq!(
            merged
                .entry(id)
                .expect("entry survives")
                .history
                .as_ref()
                .map_or(0, |history| history.get_entries().len()),
            1,
            "one version, not one per copy"
        );
    }

    /// Last-write-wins is decided by a number inside the shared file. Anyone
    /// who can write that file could stamp a far-future
    /// `LastModificationTime` and have their version silently replace
    /// everyone else's on the next sync, with nothing shown to the user.
    #[test]
    fn a_remote_timestamp_from_the_future_asks_instead_of_winning() {
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "local-password");
        local.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() - chrono::TimeDelta::hours(1));
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "attacker-password");
        remote.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(365));

        let report = diff(&local, &remote);

        assert!(
            report.auto_resolved.is_empty(),
            "an unbelievable timestamp must not win silently"
        );
        assert_eq!(
            report.conflicts.len(),
            1,
            "it becomes a decision the user gets to see"
        );
        assert_eq!(
            report.future_dated,
            vec![id.to_string()],
            "and the question can say why it is being asked"
        );
    }

    /// A resolution that ties with the version it replaced settles nothing:
    /// a third copy still holding the other side at that timestamp meets it
    /// as a fresh tie and asks again. Taking the maximum of the believable
    /// candidates did exactly that when both sides were tied inside the skew
    /// window.
    #[test]
    fn a_resolution_is_strictly_newer_than_the_versions_it_replaces() {
        let tied = keepass::db::Times::now() + chrono::TimeDelta::minutes(5);
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "local-password");
        local.entry_mut(id).unwrap().times.last_modification = Some(tied);
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "remote-password");
        remote.entry_mut(id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);
        assert_eq!(report.conflicts.len(), 1, "tied timestamps ask");
        let picks = HashMap::from([(id.to_string(), Side::Local)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("resolvable");

        let resolved = merged
            .entry(id)
            .expect("entry survives")
            .times
            .last_modification
            .expect("resolution stamps a time");
        assert!(
            resolved > tied,
            "the resolution has to outrank both sides, not tie with them: {resolved} vs {tied}"
        );
        assert!(
            resolved <= keepass::db::Times::now() + MAX_CLOCK_SKEW,
            "and still stay inside the horizon: {resolved}"
        );
    }

    /// Keeping Local against a far-future remote used to stamp the local
    /// result with the remote's timestamp, because the winner took the
    /// maximum of both. The attacker then won every later comparison anyway,
    /// and the user's next real edit looked older than the thing it replaced.
    #[test]
    fn keeping_local_does_not_adopt_an_unbelievable_timestamp() {
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "local-password");
        local.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() - chrono::TimeDelta::hours(1));
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "attacker-password");
        remote.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(365));

        let report = diff(&local, &remote);
        let picks = HashMap::from([(id.to_string(), Side::Local)]);
        let merged = apply_picks(&local, &remote, &Resolutions::for_entries(picks), &report)
            .expect("resolvable");

        let resolved = merged
            .entry(id)
            .expect("entry survives")
            .times
            .last_modification
            .expect("resolution stamps a time");
        assert!(
            resolved <= keepass::db::Times::now() + MAX_CLOCK_SKEW,
            "the merged result must stay inside the skew horizon: {resolved}"
        );
        assert!(
            resolved >= keepass::db::Times::now() - chrono::TimeDelta::minutes(1),
            "and still be newer than the version it replaced: {resolved}"
        );
    }

    /// Ordinary clock drift between two machines still resolves on its own.
    /// A prompt on every sync would be worse than the problem.
    #[test]
    fn a_remote_timestamp_within_clock_skew_still_wins() {
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "local-password");
        local.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() - chrono::TimeDelta::hours(1));
        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "colleague-password");
        remote.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::minutes(2));

        let together = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let report = compare(&local, &remote, &Known::new(Some(together), []));

        assert!(report.conflicts.is_empty(), "no prompt for ordinary drift");
        assert_eq!(report.auto_resolved.len(), 1);
        assert!(matches!(report.auto_resolved[0].winner, Side::Remote));
    }

    /// Trimming diverges histories without anyone editing anything: a vault
    /// drops its oldest versions once it reaches its own `HistoryMaxItems`.
    /// Reading that as a local contribution made `has_local_contribution`
    /// always true, so a pure pull still uploaded and minted a redundant
    /// remote version.
    ///
    /// This case is history-only on purpose. The test that used to carry this
    /// name also changed the remote Notes value, so the auto-resolved entry
    /// carried the assertion and the history rule was never exercised.
    #[test]
    fn history_the_remote_trimmed_away_does_not_force_an_upload() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let oldest = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let newer = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        add_history_at(&mut local, id, "v1", oldest);
        add_history_at(&mut local, id, "v2", newer);

        // Both vaults keep one version, so the remote is at its limit and the
        // older one is demonstrably something it dropped rather than
        // something it never had. The cap is set on both sides because a cap
        // that differs is itself a setting the merge has to write back.
        local.meta.history_max_items = Some(1);
        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().history = None;
        add_history_at(&mut remote, id, "v2", newer);

        let report = diff(&local, &remote);

        assert!(report.conflicts.is_empty(), "no current field differs");
        assert!(
            !report.local_history_ahead,
            "a full history that lacks an older version trimmed it"
        );
        assert!(
            !report.has_local_contribution(),
            "a pure pull is a fast-forward and needs no upload"
        );
    }

    /// Renaming a custom icon changes no entry, no group and no setting, so
    /// nothing reported it as something to send and the other copy's next
    /// upload put the old name back.
    #[test]
    fn a_renamed_custom_icon_is_a_local_contribution() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let earlier = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        let icon_id = {
            let mut entry = local.entry_mut(id).unwrap();
            let mut icon = entry.set_icon_custom_new(vec![0x89, b'P', b'N', b'G', 3]);
            icon.name = Some("Old name".into());
            icon.last_modification_time = Some(earlier);
            icon.id()
        };
        let remote = fork(&local);

        assert!(
            !diff(&local, &remote).has_local_contribution(),
            "identical copies need nothing"
        );

        {
            let mut icon = local.custom_icon_mut(icon_id).unwrap();
            icon.name = Some("Bank".into());
            icon.last_modification_time = Some(keepass::db::Times::now());
        }
        assert!(
            diff(&local, &remote).structural_writeback_required,
            "a rename here has to reach the other copy"
        );

        // And a name we cannot show is ours is not ours to send: the merge
        // takes theirs, so this is a pull.
        let mut theirs = fork(&remote);
        {
            let mut icon = theirs.custom_icon_mut(icon_id).unwrap();
            icon.name = Some("Their name".into());
            icon.last_modification_time =
                Some(keepass::db::Times::now() + chrono::TimeDelta::minutes(1));
        }
        assert!(
            !diff(&remote, &theirs).structural_writeback_required,
            "adopting their name is a pull, not something to send back"
        );
    }

    /// Icon timestamps have one-second precision, so two renames can tie. The
    /// merge keeps this copy's name on a tie and the next upload wrote it
    /// over theirs, which is the same silent loss as a tied database name.
    #[test]
    fn a_tied_custom_icon_name_is_asked_about() {
        let tied = keepass::db::Times::now();
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let icon_id = {
            let mut entry = local.entry_mut(id).unwrap();
            let mut icon = entry.set_icon_custom_new(vec![0x89, b'P', b'N', b'G', 4]);
            icon.name = Some("Ours".into());
            icon.last_modification_time = Some(tied);
            icon.id()
        };
        let mut remote = fork(&local);
        {
            let mut icon = remote.custom_icon_mut(icon_id).unwrap();
            icon.name = Some("Theirs".into());
            icon.last_modification_time = Some(tied);
        }

        // An undated pair is the same ambiguity: older clients wrote no time
        // at all, and nothing there says which name came last either.
        let mut undated_local = fork(&local);
        let mut undated_remote = fork(&remote);
        for db in [&mut undated_local, &mut undated_remote] {
            db.custom_icon_mut(icon_id).unwrap().last_modification_time = None;
        }
        assert!(
            diff(&undated_local, &undated_remote)
                .metadata_conflict
                .is_some(),
            "two names, no times: still the user's to settle"
        );

        let report = diff(&local, &remote);
        let conflict = report
            .metadata_conflict
            .as_ref()
            .expect("two names, one second: the user has to choose");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| matches!(field.label, FieldName::IconName(_))
                    && field.local == "Ours"
                    && field.remote == "Theirs"),
            "and the row has to say what each side calls it: {:?}",
            conflict.fields
        );

        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::new(),
            metadata: Some(Side::Remote),
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged
                .custom_icon(icon_id)
                .expect("the icon")
                .name
                .as_deref(),
            Some("Theirs"),
            "choosing theirs has to apply theirs"
        );
    }

    /// The default icon has two spellings, and an archived version has to be
    /// read through the same normalisation as a current one. Hashing the raw
    /// pair reported both sides ahead after an ordinary KeePassXC round trip,
    /// which uploads and downloads the same file forever.
    #[test]
    fn the_two_spellings_of_the_default_icon_are_one_history_version() {
        let same_second = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);

        // Each side archives a version carrying its own spelling of the same
        // default icon, then leaves the current entry identical, so only the
        // archived versions differ.
        for (db, written_out) in [(&mut local, false), (&mut remote, true)] {
            if written_out {
                db.entry_mut(id).expect("entry").set_icon_builtin(0);
            }
            let mut version = db.entry(id).expect("entry").deref().clone();
            version.times.last_modification = Some(same_second);
            version.history = None;
            db.entry_mut(id)
                .expect("entry")
                .history
                .get_or_insert_default()
                .add_entry(version);
            db.entry_mut(id).expect("entry").set_icon_none();
        }

        let report = diff(&local, &remote);

        assert!(
            !report.local_history_ahead,
            "one icon, written two ways, is one version"
        );
        assert!(!report.has_local_contribution());
    }

    /// Two archived versions written in the same second can differ by
    /// anything an entry carries, not just by a field value.
    ///
    /// The digest covered the field map alone, so a version that differed
    /// only by a tag looked identical to one that did not have it: the fork
    /// merged both, this reported neither side as ahead, and the version that
    /// existed on one machine was never sent from it while the status said
    /// everything was in sync.
    #[test]
    fn a_history_version_that_differs_only_by_a_tag_is_still_ours_to_send() {
        let same_second = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);

        // The same archived version on both sides, except for one tag.
        for (db, tags) in [
            (&mut local, vec!["work".to_string()]),
            (&mut remote, Vec::new()),
        ] {
            let mut version = db.entry(id).expect("entry").deref().clone();
            version.times.last_modification = Some(same_second);
            version.tags = tags;
            version.history = None;
            db.entry_mut(id)
                .expect("entry")
                .history
                .get_or_insert_default()
                .add_entry(version);
        }

        let report = diff(&local, &remote);

        assert!(report.conflicts.is_empty(), "no current field differs");
        assert!(
            report.local_history_ahead,
            "a tagged version the other side does not hold is ours to send"
        );
        assert!(report.has_local_contribution());
    }

    /// KeePass trims a history by two limits, and reading only the item count
    /// meant a copy that had trimmed by size, while still well under its item
    /// limit, looked like one that had never seen those versions. We sent
    /// them again, it dropped them again, on every single sync.
    #[test]
    fn a_history_the_remote_trimmed_by_size_does_not_force_an_upload() {
        let oldest = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let newer = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let bulky = "x".repeat(4096);
        add_history_at(&mut local, id, &bulky, oldest);
        add_history_at(&mut local, id, &format!("{bulky}!"), newer);

        // Room for ten versions on both sides, but a byte budget that only
        // one of these fits into.
        local.meta.history_max_items = Some(10);
        local.meta.history_max_size = Some(5000);
        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().history = None;
        add_history_at(&mut remote, id, &format!("{bulky}!"), newer);

        let report = diff(&local, &remote);

        assert!(report.conflicts.is_empty(), "no current field differs");
        assert!(
            !report.local_history_ahead,
            "their budget is full, so the version they lack is one they dropped"
        );
        assert!(
            !report.has_local_contribution(),
            "and sending it again would only have it dropped again"
        );

        // The boundary, taken from the estimate itself rather than guessed:
        // a client trims when the history goes over its budget, so one that
        // fits exactly still had room.
        let versions = |db: &Database| {
            history_versions(&db.entry(id).expect("entry"), &mut Contents::default())
        };
        let held: usize = versions(&remote).iter().map(|version| version.bytes).sum();
        let missing = versions(&local)
            .difference(&versions(&remote))
            .map(|version| version.bytes)
            .min()
            .expect("one version they lack");

        for (budget, expected) in [
            (held + missing, true),
            (held + missing - 1, false),
            (1_000_000, true),
            // A budget of nothing is a budget, not the absence of one.
            (0, false),
        ] {
            let mut ours = fork(&local);
            ours.meta.history_max_size = Some(budget as isize);
            let mut theirs = fork(&remote);
            theirs.meta.history_max_size = Some(budget as isize);
            assert_eq!(
                diff(&ours, &theirs).local_history_ahead,
                expected,
                "budget {budget} against {held} held and {missing} missing"
            );
        }

        // And what a version costs is more than its field map: a history
        // trimmed because of tags or an override url was trimmed all the same.
        let plain = {
            let mut db = Database::new();
            let entry = add(&mut db, "Extra", "secret");
            add_history_at(&mut db, entry, "note", newer);
            history_version_bytes(&db.entry(entry).unwrap().historical(0).expect("a version"))
        };
        let richer = {
            let mut db = Database::new();
            let entry = add(&mut db, "Extra", "secret");
            db.entry_mut(entry).unwrap().tags = vec!["t".repeat(64)];
            db.entry_mut(entry).unwrap().override_url = Some("u".repeat(32));
            add_history_at(&mut db, entry, "note", newer);
            history_version_bytes(&db.entry(entry).unwrap().historical(0).expect("a version"))
        };
        assert!(
            richer >= plain + 96,
            "tags and an override url count too: {richer} against {plain}"
        );
    }

    /// The same shape, but the other side is nowhere near its limit, so it
    /// cannot have trimmed anything: it simply never received this version.
    /// Reading that as trimming meant the only copy stayed on one machine
    /// while the status pill said everything was in sync.
    #[test]
    fn an_old_version_a_roomy_remote_lacks_is_still_uploaded() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let older = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let shared = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        add_history_at(&mut local, id, "local-only", older);
        add_history_at(&mut local, id, "shared", shared);

        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().history = None;
        add_history_at(&mut remote, id, "shared", shared);
        // Default cap of ten, holding one version: nothing was trimmed here.

        let report = diff(&local, &remote);

        assert!(report.conflicts.is_empty(), "no current field differs");
        assert!(
            report.local_history_ahead,
            "the remote had room, so the missing version is one it never saw"
        );
        assert!(report.has_local_contribution());
    }

    /// Database settings are merged by the fork now, so a difference in them
    /// means the merged result differs from at least one side and has to be
    /// written back. Nothing reported that, so renaming the database here
    /// stayed here.
    #[test]
    fn a_database_setting_that_differs_needs_writing_back() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);

        assert!(
            !diff(&local, &remote).structural_writeback_required,
            "identical copies need nothing"
        );

        local.meta.database_name = Some("Team vault".into());
        local.meta.database_name_changed = Some(keepass::db::Times::now());
        assert!(
            diff(&local, &remote).structural_writeback_required,
            "a rename here has to reach the other copy"
        );

        // A difference we cannot show is ours is not ours to upload: the
        // merge keeps our value on a tie, and sending it would write over
        // theirs. The two copies disagree until somebody edits one.
        remote.meta.database_name = Some("Their name".into());
        remote.meta.database_name_changed = local.meta.database_name_changed;
        assert!(
            !diff(&local, &remote).structural_writeback_required,
            "a tie is not evidence that ours is the one to send"
        );

        remote.meta.database_name = Some("Team vault".into());
        assert!(!diff(&local, &remote).structural_writeback_required);

        // View state must not: it follows the cursor, and comparing it would
        // demand an upload after every sync.
        local.meta.last_selected_group = Some(uuid::Uuid::new_v4());
        local.meta.generator = Some("SomeOtherClient".into());
        assert!(
            !diff(&local, &remote).structural_writeback_required,
            "the cursor and the writer's name are not settings"
        );
    }

    /// An entry whose expiry alone diverges in the same second was never a
    /// conflict: expiry is not in the field map, so nothing differed, and the
    /// fork then refused the whole merge with nothing for the user to answer.
    #[test]
    fn a_tied_entry_expiry_is_a_conflict_with_a_row() {
        let tied = keepass::db::Times::now();
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        local.entry_mut(id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry.times.expires = Some(true);
            entry.times.expiry = Some(tied + chrono::TimeDelta::days(30));
            entry.times.last_modification = Some(tied);
        }

        let report = diff(&local, &remote);
        let conflict = report
            .conflicts
            .first()
            .expect("one second, two answers about when it expires");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| field.label == "Expires" && field.local == "Never"),
            "and the row has to say what each side holds: {:?}",
            conflict.fields
        );

        let picks = Resolutions {
            entries: HashMap::from([(id.to_string(), Side::Remote)]),
            groups: HashMap::new(),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged.entry(id).expect("the entry").times.expires,
            Some(true),
            "choosing theirs has to apply theirs"
        );
    }

    /// The digest a conflict row must never carry, in the shortest form one
    /// could plausibly be shown in.
    fn byte_digest(value: &str) -> String {
        byte_digest_bytes(value.as_bytes())
    }

    fn byte_digest_bytes(data: &[u8]) -> String {
        use sha2::{Digest as _, Sha256};
        Sha256::digest(data)
            .iter()
            .take(4)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The rule, rather than the cases: a row that differs never shows the
    /// same text on both sides. Deciding a row on the string it renders, or
    /// rendering two different values the same way, is how a question
    /// asks about what it has not shown, and the answer then discards one
    /// side in silence.
    #[test]
    fn no_conflict_row_that_differs_reads_the_same_on_both_sides() {
        use keepass::db::{CustomDataItem, CustomDataValue};

        let tied = keepass::db::Times::now();
        let text = |value: &str| CustomDataItem {
            value: Some(CustomDataValue::String(value.into())),
            last_modification_time: None,
        };
        let blob = |bytes: Vec<u8>| CustomDataItem {
            value: Some(CustomDataValue::Binary(bytes)),
            last_modification_time: None,
        };

        // Every shape whose rendering used to lose the difference: unset
        // against empty, one tag against two that spell the same line, sets
        // of one size holding different things, dates inside a minute.
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        {
            let mut entry = local.entry_mut(id).unwrap();
            entry.times.last_modification = Some(tied);
            entry.times.expires = Some(true);
            entry.times.expiry = Some(tied + chrono::TimeDelta::days(30));
            entry.tags = vec!["a, b".to_string()];
            entry.custom_data.insert("k".into(), text("one"));
            entry.set_unprotected(fields::NOTES, "");
            // Attachments are shown as a count on purpose, so this is the
            // row that has nothing but the fallback to tell the sides apart.
            entry.add_attachment("file.bin", Value::unprotected(vec![1, 2, 3]));
            // Two secrets of one length redact to one string.
            entry.set_protected(fields::PASSWORD, "aaaaaaaa");
        }
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        local.group_mut(group_id).unwrap().tags = vec!["x, y".to_string()];
        local
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("p".into(), blob(vec![1, 2, 3, 4]));
        local.group_mut(group_id).unwrap().notes = Some(String::new());

        // A name that spells what an unset one is rendered as: the last case
        // where a settings row can still read the same on both sides.
        local.meta.database_name = Some("(not set)".into());
        local.meta.database_name_changed = Some(tied);

        let mut remote = fork(&local);
        remote.meta.database_name = None;
        remote.meta.database_name_changed = Some(tied);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry.times.expiry =
                Some(tied + chrono::TimeDelta::days(30) + chrono::TimeDelta::seconds(20));
            entry.tags = vec!["a".to_string(), "b".to_string()];
            entry.custom_data.insert("k".into(), text("two"));
            entry.add_attachment("file.bin", Value::unprotected(vec![4, 5, 6]));
            entry.set_protected(fields::PASSWORD, "bbbbbbbb");
            entry.fields.remove(fields::NOTES);
            entry.times.last_modification = Some(tied);
        }
        {
            let mut group = remote.group_mut(group_id).unwrap();
            group.tags = vec!["x".to_string(), "y".to_string()];
            group.custom_data.insert("p".into(), blob(vec![5, 6, 7, 8]));
            group.notes = None;
            group.times.last_modification = Some(tied);
        }

        let report = diff(&local, &remote);
        // Named, not counted, wherever the values can be named at all: the
        // fallback below keeps the two sides apart, but it says nothing about
        // what the user is choosing between.
        let settings = report
            .conflicts
            .iter()
            .flat_map(|conflict| &conflict.fields)
            .find(|field| field.label == "Entry settings")
            .expect("the entry's plugin data differs");
        assert!(
            settings.local.contains("\"k\""),
            "the row has to name the key: {}",
            settings.local
        );
        // Nothing on a row may be derived from the content it is refusing to
        // show: a digest of a password or an attachment, on screen, is an
        // offline oracle against exactly that.
        for row in report
            .conflicts
            .iter()
            .flat_map(|conflict| &conflict.fields)
        {
            assert!(
                !row.local.contains(&byte_digest("aaaaaaaa"))
                    && !row.remote.contains(&byte_digest("bbbbbbbb"))
                    && !row.local.contains(&byte_digest_bytes(&[1, 2, 3]))
                    && !row.remote.contains(&byte_digest_bytes(&[4, 5, 6])),
                "row {:?} carries a digest of what it hides",
                row.label
            );
        }
        let rows = report
            .conflicts
            .iter()
            .flat_map(|conflict| &conflict.fields)
            .chain(
                report
                    .group_conflicts
                    .iter()
                    .flat_map(|conflict| &conflict.fields),
            )
            .chain(
                report
                    .metadata_conflict
                    .iter()
                    .flat_map(|conflict| &conflict.fields),
            );
        let mut differing = Vec::new();
        for row in rows {
            if row.differs {
                differing.push(row.label.in_english());
                assert_ne!(
                    row.local, row.remote,
                    "row {:?} differs but reads the same on both sides",
                    row.label
                );
            }
        }
        // Named rather than counted: a row that quietly stopped firing would
        // otherwise satisfy the loop above by not being in it.
        for expected in [
            "Database name",
            "Password",
            "Notes",
            "Tags",
            "Attachments",
            "Expires",
            "Entry settings",
            "Plugin data",
        ] {
            assert!(
                differing.iter().any(|label| label == expected),
                "the fixture has to produce a {expected} row, got {differing:?}"
            );
        }
    }

    /// Every one of these rows once decided whether it existed by comparing
    /// its own rendered text, so two different values that happened to read
    /// alike dropped the row and the answer discarded one of them in silence.
    #[test]
    fn a_row_that_reads_alike_still_says_the_two_sides_differ() {
        use keepass::db::{CustomDataItem, CustomDataValue};

        // Two different blobs of the same length.
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        let blob = |bytes: Vec<u8>| CustomDataItem {
            value: Some(CustomDataValue::Binary(bytes)),
            last_modification_time: None,
        };
        local
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("Plugin".into(), blob(vec![1, 2, 3, 4]));
        let mut remote = fork(&local);
        remote
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("Plugin".into(), blob(vec![5, 6, 7, 8]));
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let conflict = diff(&local, &remote)
            .group_conflicts
            .into_iter()
            .next()
            .expect("two different values are a tie");
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "Plugin data")
            .expect("and the row is there");
        assert_ne!(row.local, row.remote, "four bytes are not four other bytes");

        // Two expiry dates inside one minute.
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        let at = tied + chrono::TimeDelta::days(30);
        {
            let mut entry = local.entry_mut(id).unwrap();
            entry.times.last_modification = Some(tied);
            entry.times.expires = Some(true);
            entry.times.expiry = Some(at);
        }
        let mut remote = fork(&local);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry.times.expiry = Some(at + chrono::TimeDelta::seconds(20));
            entry.times.last_modification = Some(tied);
        }
        let conflict = diff(&local, &remote)
            .conflicts
            .into_iter()
            .next()
            .expect("twenty seconds apart is still apart");
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "Expires")
            .expect("and the row is there");
        assert_ne!(row.local, row.remote, "and the row has to show it");

        // Two sibling groups with one name.
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        let (here, there) = {
            let mut root = local.root_mut();
            (root.add_group().id(), root.add_group().id())
        };
        for group in [here, there] {
            local.group_mut(group).unwrap().name = "Archive".into();
        }
        let mut remote = fork(&local);
        for (db, target) in [(&mut local, here), (&mut remote, there)] {
            let mut entry = db.entry_mut(id).unwrap();
            entry.move_to(target).unwrap();
            entry.times.location_changed = Some(tied);
        }
        let conflict = diff(&local, &remote)
            .conflicts
            .into_iter()
            .next()
            .expect("a tied move");
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "Location")
            .expect("and the row is there");
        assert_ne!(
            row.local, row.remote,
            "two groups called Archive are two places"
        );

        // One key whose name contains the separators, against two keys that
        // spell the same line. Only quoting keeps them apart.
        let mut local = Database::new();
        let group_id = local.root_mut().add_group().id();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        let text = |value: &str| CustomDataItem {
            value: Some(CustomDataValue::String(value.into())),
            last_modification_time: None,
        };
        let mut remote = fork(&local);
        local
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("a = 1, b".into(), text(""));
        {
            let mut group = remote.group_mut(group_id).unwrap();
            group.custom_data.insert("a".into(), text("1"));
            group.custom_data.insert("b".into(), text(""));
            group.times.last_modification = Some(tied);
        }

        let conflict = diff(&local, &remote)
            .group_conflicts
            .into_iter()
            .next()
            .expect("two different maps are a tie");
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "Plugin data")
            .expect("and the row is there");
        assert_ne!(
            row.local, row.remote,
            "one key is not two keys that spell the same line"
        );
    }

    /// A file that leaves a history limit to the format and one that writes
    /// the format's own value for it say the same thing. KeePassXC writes
    /// both out, so comparing the raw options made a round trip through it a
    /// question with nothing at stake.
    #[test]
    fn the_two_spellings_of_a_history_limit_are_not_a_question() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        local.meta.history_max_items = None;
        local.meta.history_max_size = None;
        let mut remote = fork(&local);
        remote.meta.history_max_items = Some(10);
        remote.meta.history_max_size = Some(6 * 1024 * 1024);

        assert!(
            diff(&local, &remote).metadata_conflict.is_none(),
            "the format's default is the format's default"
        );

        // A limit the user actually changed is still asked about.
        remote.meta.history_max_items = Some(25);
        let conflict = diff(&local, &remote)
            .metadata_conflict
            .expect("twenty five is not ten");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| field.label == "History entries kept"),
            "{:?}",
            conflict.fields
        );

        // A file that leaves the limit to the format still has one, and the
        // row says which.
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "History entries kept")
            .expect("the row for the limit");
        assert_eq!((&*row.local, &*row.remote), ("10", "25"));
    }

    /// The address of an entry is text from the file. A line break in it must
    /// not look like one more setting that changed.
    #[test]
    fn an_address_override_stays_on_its_line() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);
        let one = |db: &mut Database, address: &str| {
            db.entry_mut(id).expect("entry").override_url = Some(address.into());
        };
        one(&mut local, "cmd://open\nIcon: Default icon");
        one(&mut remote, "cmd://open");
        let [ours, theirs] =
            [&local, &remote].map(|db| entry_to_snapshot(&db.entry(id).expect("entry")));
        let lines = metadata_differences(&ours, &theirs);
        let lines: Vec<_> = lines
            .iter()
            .map(|line| (&*line.local, &*line.remote))
            .collect();
        assert_eq!(
            lines,
            [(
                "Address to open instead: \"cmd://open\\nIcon: Default icon\"",
                "Address to open instead: cmd://open"
            )]
        );
    }

    /// A folder can have the very words for its name that stand for none.
    #[test]
    fn a_folder_named_like_no_folder_is_told_apart_from_none() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);
        let mut root = local.root_mut();
        let mut group = root.add_group();
        group.name = words::no_folder();
        let id = group.id().uuid();
        local.meta.entry_templates_group = Some(id);
        remote.meta.entry_templates_group = None;
        let conflict = diff(&local, &remote).metadata_conflict.expect("a question");
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "Entry templates group")
            .expect("the row for the templates");
        assert_eq!(row.local, format!("{} ({id})", words::no_folder()));
        assert_eq!(row.remote, words::no_folder());
    }

    /// An Auto-Type sequence is free text, and people put credentials in one:
    /// the token type keeps its literals out of `Debug` for that reason. A
    /// conflict row that printed the sequence put them on screen instead.
    #[test]
    fn an_auto_type_sequence_does_not_show_its_literals() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        local.group_mut(group_id).unwrap().default_autotype_sequence =
            Some("{USERNAME}{TAB}hunter2{ENTER}".into());

        let mut remote = fork(&local);
        remote
            .group_mut(group_id)
            .unwrap()
            .default_autotype_sequence = Some("{USERNAME}{TAB}swordfish{ENTER}".into());
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let conflict = diff(&local, &remote)
            .group_conflicts
            .into_iter()
            .next()
            .expect("two sequences, one second");
        let row = conflict
            .fields
            .iter()
            .find(|field| field.label == "Auto-Type sequence")
            .expect("the row is there");

        assert!(
            !row.local.contains("hunter2") && !row.remote.contains("swordfish"),
            "the literal is not shown: {row:?}"
        );
        assert!(
            row.local.contains("{USERNAME}") && row.local.contains("{TAB}"),
            "while the part that says what it does stays: {}",
            row.local
        );
        assert_ne!(row.local, row.remote, "and the two still read apart");
    }

    /// A move the clock can rank is not a question. Adding the location to the
    /// comparison must not turn every ordinary move into a prompt.
    #[test]
    fn a_ranked_entry_move_is_not_asked_about() {
        let earlier = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        let target = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Archive".into();
            group.id()
        };
        local.entry_mut(id).unwrap().times.location_changed = Some(earlier);

        let mut remote = fork(&local);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry.move_to(target).unwrap();
            entry.times.location_changed = Some(keepass::db::Times::now());
        }

        let report = diff(&local, &remote);

        assert!(
            report.conflicts.is_empty(),
            "the clock ranks this move: {:?}",
            report.conflicts
        );
        let merged =
            apply_picks(&local, &remote, &Resolutions::default(), &report).expect("resolvable");
        assert_eq!(
            merged.entry(id).expect("the entry").parent().id(),
            target,
            "and the merge performs it"
        );
    }

    /// Plugin data counts as group content, so it can be the only reason a
    /// group is asked about. Without a row the screen showed an empty list
    /// and the answer discarded the other side's keys for good.
    #[test]
    fn a_group_plugin_data_conflict_says_what_differs() {
        use keepass::db::{CustomDataItem, CustomDataValue};
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        local.group_mut(group_id).unwrap().custom_data.insert(
            "Plugin".into(),
            CustomDataItem {
                value: Some(CustomDataValue::String("ours".into())),
                last_modification_time: None,
            },
        );

        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().custom_data.insert(
            "Plugin".into(),
            CustomDataItem {
                value: Some(CustomDataValue::String("theirs".into())),
                last_modification_time: None,
            },
        );
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);
        let conflict = report
            .group_conflicts
            .first()
            .expect("a tied plugin value is still a tie");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| field.label == "Plugin data"
                    && field.local == "\"Plugin\" = ••• (4 characters)"
                    && field.remote == "\"Plugin\" = ••• (6 characters)"),
            "the user has to see that they differ, without being shown what \
             a plugin keeps there: {:?}",
            conflict.fields
        );
        assert!(
            !conflict
                .fields
                .iter()
                .any(|field| field.local.contains("ours") || field.remote.contains("theirs")),
            "and never the value itself"
        );
    }

    /// Where a group sits is decided on its own clock, and two moves can tie
    /// on it. The fork then kept this copy's placement and said nothing, so
    /// the move made on the other machine went back on the next upload.
    #[test]
    fn a_tied_group_move_is_asked_and_applied() {
        let mut base = Database::new();
        let (here, there, moved) = {
            let mut root = base.root_mut();
            let here = root.add_group().id();
            let there = root.add_group().id();
            let moved = root.add_group().id();
            (here, there, moved)
        };
        base.group_mut(here).unwrap().name = "Here".into();
        base.group_mut(there).unwrap().name = "There".into();
        base.group_mut(moved).unwrap().name = "Banking".into();

        let tied = keepass::db::Times::now();
        let mut local = fork(&base);
        local
            .group_mut(moved)
            .unwrap()
            .track_changes()
            .move_to(here)
            .unwrap();
        local.group_mut(moved).unwrap().times.location_changed = Some(tied);
        let mut remote = fork(&base);
        remote
            .group_mut(moved)
            .unwrap()
            .track_changes()
            .move_to(there)
            .unwrap();
        remote.group_mut(moved).unwrap().times.location_changed = Some(tied);

        let report = diff(&local, &remote);
        let conflict = report
            .group_conflicts
            .first()
            .expect("two moves, one second: the user has to choose");
        assert!(
            conflict.fields.iter().any(|field| field.label == "Location"
                && field.local == "Here"
                && field.remote == "There"),
            "and the row has to say where each side put it: {:?}",
            conflict.fields
        );

        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(moved.to_string(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged
                .group(moved)
                .expect("the group")
                .parent()
                .expect("it has a parent")
                .id(),
            there,
            "choosing theirs has to put it where they put it"
        );

        // The parent they chose can be a group only they have. The fork adds
        // those before it looks at moves, so the answer still lands.
        let mut local = fork(&base);
        local
            .group_mut(moved)
            .unwrap()
            .track_changes()
            .move_to(here)
            .unwrap();
        local.group_mut(moved).unwrap().times.location_changed = Some(tied);
        let mut remote = fork(&base);
        let theirs_only = remote.root_mut().add_group().id();
        remote.group_mut(theirs_only).unwrap().name = "Only there".into();
        remote
            .group_mut(moved)
            .unwrap()
            .track_changes()
            .move_to(theirs_only)
            .unwrap();
        remote.group_mut(moved).unwrap().times.location_changed = Some(tied);

        let report = diff(&local, &remote);
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(moved.to_string(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged
                .group(moved)
                .expect("the group")
                .parent()
                .expect("it has a parent")
                .id(),
            theirs_only,
            "even into a group this copy had never seen"
        );
    }

    /// Choosing the remote group has to bring its picture with it.
    ///
    /// `set_icon_custom` clears the current icon and only then rejects an id
    /// this file does not hold yet, and the error was dropped: the group came
    /// out with no icon at all, and that result was uploaded. The image has
    /// to be adopted before the reference is written.
    #[test]
    fn choosing_a_remote_group_keeps_its_custom_image() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        let ours = local
            .group_mut(group_id)
            .unwrap()
            .set_icon_custom_new(vec![0x89, b'P', b'N', b'G', 1])
            .id();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        let theirs = remote
            .group_mut(group_id)
            .unwrap()
            .set_icon_custom_new(vec![0x89, b'P', b'N', b'G', 2])
            .id();
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        assert_ne!(ours, theirs, "two different images, two different ids");

        let report = diff(&local, &remote);
        let conflict = report
            .group_conflicts
            .first()
            .expect("two images, one second: the user has to choose");
        assert!(
            conflict.fields.iter().any(|field| field.label == "Icon"),
            "and the row has to tell them apart rather than saying \
             \"Custom image\" twice: {:?}",
            conflict.fields
        );

        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(group_id.to_string(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");

        assert_eq!(
            merged.group(group_id).unwrap().icon(),
            Some(&Icon::Custom(theirs)),
            "the group keeps the reference it was given"
        );
        assert_eq!(
            merged
                .custom_icon(theirs)
                .expect("and the image itself is here")
                .data,
            vec![0x89, b'P', b'N', b'G', 2]
        );
    }

    /// Two files can reach the same custom icon id for two different
    /// pictures. Taking the id at face value handed the group back the
    /// picture it already had, so keeping the remote group looked like it had
    /// been ignored, and the fork then pruned the remote image away.
    #[test]
    fn a_colliding_icon_id_still_yields_the_remote_picture() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        let shared = local
            .group_mut(group_id)
            .unwrap()
            .set_icon_custom_new(vec![0x89, b'P', b'N', b'G', 1])
            .id();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        // The same id, a different picture, and the same name on both, which
        // is what made the row compare equal and vanish.
        let mut remote = fork(&local);
        {
            let mut icon = remote.custom_icon_mut(shared).expect("the id is here");
            icon.data = vec![0x89, b'P', b'N', b'G', 2];
            icon.name = Some("Vault".into());
        }
        local.custom_icon_mut(shared).unwrap().name = Some("Vault".into());
        remote.group_mut(group_id).unwrap().notes = Some("edited there".into());
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);
        let conflict = report.group_conflicts.first().expect("a tie on one second");
        assert!(
            conflict.fields.iter().any(|field| field.label == "Icon"),
            "one name, two pictures: the row still has to appear: {:?}",
            conflict.fields
        );

        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(group_id.to_string(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");

        let Some(Icon::Custom(shown)) = merged.group(group_id).unwrap().icon().cloned() else {
            panic!("the group still has a custom icon");
        };
        assert_eq!(
            merged.custom_icon(shown).expect("its image is here").data,
            vec![0x89, b'P', b'N', b'G', 2],
            "keeping their group has to show their picture"
        );
    }

    /// A bin the other copy knows and no longer designates is not the same
    /// thing as an independently created one, and nothing in either file says
    /// which it is: the other copy may have retired that group and be using
    /// it as an ordinary archive, or the two bins may have met in an earlier
    /// merge. Nesting it deletes a live archive, leaving it resurrects
    /// deletions, so it is asked. Answering for the copy that retired it
    /// leaves the archive alone.
    #[test]
    fn a_bin_the_other_copy_no_longer_designates_is_asked_about() {
        let mut base = Database::new();
        let archived = add(&mut base, "Still needed", "secret");
        let start = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let old_bin = {
            let mut root = base.root_mut();
            let mut group = root.add_group();
            group.name = "Recycle Bin".to_string();
            group.id()
        };
        base.meta.recyclebin_uuid = Some(old_bin.uuid());
        base.meta.recyclebin_enabled = Some(true);
        base.meta.recyclebin_changed = Some(start);
        {
            let mut entry = base.entry_mut(archived).unwrap();
            entry.move_to(old_bin).unwrap();
            entry.times.last_modification = Some(start);
            entry.times.location_changed = Some(start);
        }

        // This copy still calls that group the bin. The other made a new one
        // and kept the old group as an ordinary archive.
        let local = fork(&base);
        let mut remote = fork(&base);
        let new_bin = {
            let mut root = remote.root_mut();
            let mut group = root.add_group();
            group.name = "Recycle Bin".to_string();
            group.id()
        };
        remote.meta.recyclebin_uuid = Some(new_bin.uuid());
        remote.meta.recyclebin_changed = Some(keepass::db::Times::now());
        remote.group_mut(old_bin).unwrap().name = "Archive".into();
        remote.group_mut(old_bin).unwrap().times.last_modification =
            Some(keepass::db::Times::now());

        let report = diff(&local, &remote);
        let conflict = report
            .metadata_conflict
            .as_ref()
            .expect("neither file can say whether that group is still a bin");
        assert!(
            conflict
                .fields
                .iter()
                .any(|field| field.label == "Recycle bin" && field.local != field.remote),
            "and the row has to name both groups: {:?}",
            conflict.fields
        );

        let picks = all_from(Side::Remote, &report);
        let merged = apply_picks(&local, &remote, &picks, &report)
            .expect("a retired bin is not a reason to refuse the merge");

        assert_eq!(
            merged
                .group(old_bin)
                .expect("the archive is still there")
                .parent()
                .expect("it has a parent")
                .id(),
            merged.root().id(),
            "the group they retired stays where they put it"
        );
        let live = live_titles(&merged);
        assert_eq!(
            live,
            vec!["Still needed".to_string()],
            "and what they kept in it is not deleted behind their back"
        );

        // With nothing in that group there is nothing at stake either way, so
        // the clock decides and the user is not stopped for it.
        let mut empty_local = fork(&local);
        let mut empty_remote = fork(&remote);
        for db in [&mut empty_local, &mut empty_remote] {
            let entries: Vec<EntryId> = db.iter_all_entries().map(|entry| entry.id()).collect();
            for id in entries {
                db.entry_mut(id).expect("entry").remove();
            }
        }
        assert!(
            diff(&empty_local, &empty_remote)
                .metadata_conflict
                .is_none(),
            "an empty group is not worth a prompt"
        );
    }

    /// After an earlier reunion the two bins are nested, and a copy that has
    /// not caught up still designates the inner one. Both copies call its
    /// contents deleted, so there is nothing to decide and nothing to stop
    /// the user for.
    #[test]
    fn a_bin_already_inside_the_other_one_is_not_asked_about() {
        let start = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let mut base = Database::new();
        let trashed = add(&mut base, "Deleted", "secret");
        let outer = {
            let mut root = base.root_mut();
            let mut group = root.add_group();
            group.name = "Recycle Bin".to_string();
            group.id()
        };
        let inner = {
            let mut root = base.root_mut();
            let mut group = root.add_group();
            group.name = "Recycle Bin".to_string();
            group.id()
        };
        base.meta.recyclebin_enabled = Some(true);
        {
            let mut entry = base.entry_mut(trashed).unwrap();
            entry.move_to(inner).unwrap();
            entry.times.last_modification = Some(start);
            entry.times.location_changed = Some(start);
        }

        // The copy that has not caught up: the inner group is still its bin,
        // and it sits at the root.
        let mut local = fork(&base);
        local.meta.recyclebin_uuid = Some(inner.uuid());
        local.meta.recyclebin_changed = Some(start);

        // The copy an earlier reunion already touched.
        let mut remote = fork(&base);
        remote.meta.recyclebin_uuid = Some(outer.uuid());
        remote.meta.recyclebin_changed = Some(keepass::db::Times::now());
        {
            let mut group = remote.group_mut(inner).unwrap();
            group.track_changes().move_to(outer).unwrap();
            group.times.location_changed = Some(start + chrono::TimeDelta::minutes(10));
        }

        assert!(
            diff(&local, &remote).metadata_conflict.is_none(),
            "both copies already call those entries deleted"
        );
    }

    /// Once one bin sits inside the other, a third copy can designate the
    /// outer one. The move that would repair that is a cycle, and giving up
    /// on it left the outer group holding entries that stopped counting as
    /// deleted the moment it was no longer the bin.
    #[test]
    fn a_bin_nested_the_other_way_round_is_lifted_out_rather_than_skipped() {
        let start = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        let mut base = Database::new();
        let trashed = add(&mut base, "Deleted", "secret");
        // The other copy's bin, which both sides know.
        let inner = {
            let mut root = base.root_mut();
            let mut group = root.add_group();
            group.name = "Recycle Bin".to_string();
            group.times.location_changed = Some(start);
            group.id()
        };
        base.entry_mut(trashed).unwrap().times.last_modification = Some(start);
        base.entry_mut(trashed).unwrap().times.location_changed = Some(start);
        base.meta.recyclebin_enabled = Some(true);

        // This copy is the state a previous merge left behind: its own bin,
        // with the other copy's nested inside it.
        let mut local = fork(&base);
        let outer = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Recycle Bin".to_string();
            group.id()
        };
        local.meta.recyclebin_uuid = Some(outer.uuid());
        local.meta.recyclebin_changed = Some(start);
        let nested = start + chrono::TimeDelta::minutes(10);
        for (group, entry) in [(Some(inner), None), (None, Some(trashed))] {
            if let Some(group) = group {
                let mut group = local.group_mut(group).unwrap();
                group.track_changes().move_to(outer).unwrap();
                group.times.location_changed = Some(nested);
            }
            if let Some(entry) = entry {
                let mut entry = local.entry_mut(entry).unwrap();
                entry.move_to(outer).unwrap();
                entry.times.location_changed = Some(nested);
                // A real delete dates the entry too, which is what lets the
                // other side rank it rather than calling it a tie.
                entry.times.last_modification = Some(nested);
            }
        }

        // The other copy has never seen the outer group and has just made its
        // own the bin again.
        let mut remote = fork(&base);
        remote.meta.recyclebin_uuid = Some(inner.uuid());
        remote.meta.recyclebin_changed = Some(keepass::db::Times::now());

        let report = diff(&local, &remote);
        let merged =
            apply_picks(&local, &remote, &Resolutions::default(), &report).expect("resolvable");

        assert_eq!(
            merged.meta.recyclebin_uuid,
            Some(inner.uuid()),
            "the newer clock decides which group is the bin"
        );
        assert!(
            crate::keepass::document::group_is_within(
                &merged,
                group_with_uuid(&merged, outer.uuid()).expect("the outer group survives"),
                group_with_uuid(&merged, inner.uuid()).expect("and so does the bin"),
            ),
            "the bin was lifted out and now holds the other group"
        );
        let live = live_titles(&merged);
        assert!(
            live.is_empty(),
            "and what was thrown away stays thrown away: {live:?}"
        );
    }

    /// A settings clock nobody could have written yet decides nothing.
    ///
    /// Last-write-wins on the metadata block is a number inside the shared
    /// file, so anyone who can write it could stamp their database name with
    /// the year 2099 and have it replace everyone else's. It also reversed a
    /// decision already taken: the resolution is stamped with a time we
    /// believe, which the claimed one still outranks.
    #[test]
    fn a_future_dated_settings_clock_decides_nothing() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        local.meta.database_name = Some("Team vault".into());
        local.meta.database_name_changed = Some(keepass::db::Times::now());

        let mut remote = fork(&local);
        remote.meta.database_name = Some("Their vault".into());
        remote.meta.database_name_changed =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(365));

        let report = diff(&local, &remote);
        assert!(
            report.metadata_conflict.is_some(),
            "a claim about the future is not evidence, so it is asked"
        );

        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::new(),
            metadata: Some(Side::Local),
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(merged.meta.database_name.as_deref(), Some("Team vault"));

        // A third copy still holding the claimed date meets the decision as
        // an open question, not as a settled loss.
        assert!(
            diff(&merged, &remote).metadata_conflict.is_some(),
            "the future date must not quietly take the name back"
        );
    }

    /// Two copies can each have made their own recycle bin.
    ///
    /// The merge keeps both groups and can designate only one, and everything
    /// deleted into the other became live again: an ordinary group holding
    /// entries the user had thrown away, listed next to the ones they kept.
    #[test]
    fn two_recycle_bins_keep_both_sides_deletions() {
        // One shared starting point, then each side makes its own bin: the
        // shape two clients produce when each deletes something before they
        // ever meet.
        fn make_bin(db: &mut Database, trashed: EntryId, changed: NaiveDateTime) {
            let bin_id = {
                let mut root = db.root_mut();
                let mut bin = root.add_group();
                bin.name = "Recycle Bin".to_string();
                bin.id()
            };
            db.meta.recyclebin_uuid = Some(bin_id.uuid());
            db.meta.recyclebin_enabled = Some(true);
            db.meta.recyclebin_changed = Some(changed);
            let mut entry = db.entry_mut(trashed).unwrap();
            entry.move_to(bin_id).unwrap();
            // A real delete dates the move and the entry, which is what lets
            // the other side rank it rather than calling it a tie.
            entry.times.location_changed = Some(changed);
            entry.times.last_modification = Some(changed);
        }

        let mut base = Database::new();
        add(&mut base, "Kept", "secret");
        let here = add(&mut base, "Deleted here", "secret");
        let there = add(&mut base, "Deleted there", "secret");
        // Both deletes have to be strictly newer than the shared starting
        // point, or the untouched copy ties with the moved one.
        let ids: Vec<EntryId> = base.iter_all_entries().map(|entry| entry.id()).collect();
        let start = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        for id in ids {
            let mut entry = base.entry_mut(id).unwrap();
            entry.times.last_modification = Some(start);
            entry.times.location_changed = Some(start);
        }

        let mut local = fork(&base);
        make_bin(
            &mut local,
            here,
            keepass::db::Times::now() - chrono::TimeDelta::minutes(5),
        );
        let mut remote = fork(&base);
        make_bin(&mut remote, there, keepass::db::Times::now());
        assert_ne!(
            local.meta.recyclebin_uuid, remote.meta.recyclebin_uuid,
            "two bins, made independently"
        );

        let report = diff(&local, &remote);
        let merged = apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("different bins are not a reason to refuse the merge");

        let live = live_titles(&merged);
        assert!(
            !live.iter().any(|title| title.starts_with("Deleted")),
            "a deletion on either side stays a deletion: {live:?}"
        );
        assert_eq!(
            merged.iter_all_entries().count(),
            3,
            "and nothing is dropped either"
        );
        // The losing bin is kept as a group rather than emptied into the
        // other, so the user can still see where each deletion came from and
        // restore from either.
        assert_eq!(merged.iter_all_groups().count(), 3, "root plus both bins");
    }

    /// A settings difference no clock can rank is not ours to keep quietly.
    ///
    /// The tie alone raised nothing, so any other local contribution carried
    /// the merge to a silent upload and our retained database name went over
    /// theirs. It has to be asked, like a tied entry or a tied group.
    #[test]
    fn a_tied_database_name_is_a_conflict() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let tied = keepass::db::Times::now();
        local.meta.database_name = Some("Team vault".into());
        local.meta.database_name_changed = Some(tied);

        let mut remote = fork(&local);
        remote.meta.database_name = Some("Their vault".into());
        remote.meta.database_name_changed = Some(tied);
        // The independent contribution that used to carry the silent upload.
        add(&mut local, "Bank", "secret");

        let report = diff(&local, &remote);

        let conflict = report
            .metadata_conflict
            .as_ref()
            .expect("a tied database name has to reach the user");
        assert!(
            conflict.fields.iter().any(|f| f.label == "Database name"
                && f.local == "Team vault"
                && f.remote == "Their vault"),
            "and the row has to say what each side holds: {:?}",
            conflict.fields
        );
        assert!(
            report.needs_a_decision(),
            "so the silent merge cannot apply the default"
        );
    }

    /// The gate has to ask the clock of the field that differs.
    ///
    /// Any newer metadata timestamp used to count as evidence for every
    /// metadata difference, so editing the history limit here made our tied
    /// database name look like ours to send.
    #[test]
    fn an_unrelated_local_edit_does_not_decide_a_tied_name() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let tied = keepass::db::Times::now();
        local.meta.database_name = Some("Team vault".into());
        local.meta.database_name_changed = Some(tied);

        let mut remote = fork(&local);
        remote.meta.database_name = Some("Their vault".into());
        remote.meta.database_name_changed = Some(tied);

        // A settings-block edit that is genuinely ours, on its own clock.
        local.meta.history_max_items = Some(20);
        local.meta.settings_changed = Some(tied + chrono::TimeDelta::minutes(5));

        let report = diff(&local, &remote);

        assert!(
            report.structural_writeback_required,
            "the history limit is ours and has to reach them"
        );
        let conflict = report
            .metadata_conflict
            .as_ref()
            .expect("the name is still tied and still has to be asked");
        assert!(
            conflict.fields.iter().all(|f| f.label == "Database name"),
            "and only the tied field is asked: {:?}",
            conflict.fields
        );
    }

    /// Keeping their settings must keep only the ones nobody could rank.
    ///
    /// Copying the whole metadata block was the first attempt and reverted
    /// the description this copy demonstrably edited last, which is the loss
    /// the screen exists to prevent.
    #[test]
    fn choosing_their_settings_leaves_the_ranked_fields_alone() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let tied = keepass::db::Times::now();
        local.meta.database_name = Some("Team vault".into());
        local.meta.database_name_changed = Some(tied);
        local.meta.database_description = Some("Shared credentials".into());
        local.meta.database_description_changed = Some(tied);

        let mut remote = fork(&local);
        remote.meta.database_name = Some("Their vault".into());
        remote.meta.database_name_changed = Some(tied);
        remote.meta.database_description = Some("Stale text".into());
        remote.meta.database_description_changed = Some(tied - chrono::TimeDelta::minutes(5));

        let report = diff(&local, &remote);
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::new(),
            metadata: Some(Side::Remote),
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");

        assert_eq!(
            merged.meta.database_name.as_deref(),
            Some("Their vault"),
            "the tied field follows the choice"
        );
        assert_eq!(
            merged.meta.database_description.as_deref(),
            Some("Shared credentials"),
            "the field we changed last is not part of that choice"
        );
    }

    /// The choice has to survive the merge that follows it and the next merge
    /// against a copy that still holds the other value. Without a stamp the
    /// fork ranked the two the same way it did before, and re-asked forever.
    #[test]
    fn a_settings_choice_outranks_both_sides() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let tied = keepass::db::Times::now();
        local.meta.database_name = Some("Team vault".into());
        local.meta.database_name_changed = Some(tied);

        let mut remote = fork(&local);
        remote.meta.database_name = Some("Their vault".into());
        remote.meta.database_name_changed = Some(tied);

        let report = diff(&local, &remote);
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::new(),
            metadata: Some(Side::Local),
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");

        assert_eq!(
            merged.meta.database_name.as_deref(),
            Some("Team vault"),
            "the merge that runs after the choice must not undo it"
        );
        // A third copy that never saw the decision meets it as settled.
        let third = diff(&merged, &remote);
        assert!(
            third.metadata_conflict.is_none(),
            "the decision is not re-asked"
        );
        assert!(
            merged.meta.database_name_changed > Some(tied),
            "because it now outranks the timestamp it was tied with"
        );
    }

    /// Custom data is decided per key, on that key's own modification time.
    /// A key only one side carries is a union, not a disagreement; a tied
    /// value is a disagreement nobody can rank.
    #[test]
    fn plugin_data_is_asked_per_key_and_only_when_tied() {
        use keepass::db::{CustomDataItem, CustomDataValue};
        let item = |value: &str, at: Option<NaiveDateTime>| CustomDataItem {
            value: Some(CustomDataValue::String(value.into())),
            last_modification_time: at,
        };
        let tied = keepass::db::Times::now();

        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        local
            .meta
            .custom_data
            .insert("Browser".into(), item("ours", Some(tied)));
        let mut remote = fork(&local);
        remote
            .meta
            .custom_data
            .insert("Browser".into(), item("theirs", Some(tied)));
        // A key only this copy has, and undated, which is how older clients
        // wrote them. The merge unions it, so nothing is lost and nothing is
        // asked, whatever the clocks say.
        local
            .meta
            .custom_data
            .insert("OnlyHere".into(), item("kept", None));

        let report = diff(&local, &remote);

        let conflict = report
            .metadata_conflict
            .as_ref()
            .expect("a tied plugin value has to be asked");
        assert_eq!(
            conflict
                .fields
                .iter()
                .map(|f| f.label.in_english())
                .collect::<Vec<_>>(),
            vec!["Plugin data \"Browser\""],
            "only the tied key, and named so the user can tell which"
        );
        assert!(
            report.structural_writeback_required,
            "the key only we have still has to reach them"
        );

        // And the choice applies to that key alone.
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::new(),
            metadata: Some(Side::Remote),
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged
                .meta
                .custom_data
                .get("Browser")
                .and_then(|i| i.value.clone()),
            Some(CustomDataValue::String("theirs".into()))
        );
        assert!(
            merged.meta.custom_data.contains_key("OnlyHere"),
            "the union is untouched by the choice"
        );
    }

    /// A setting the other copy changed last is theirs to send, not ours.
    /// Reporting every difference as ours meant a pull that only adopted
    /// their value still uploaded, on every tick.
    #[test]
    fn a_setting_they_changed_last_is_not_our_upload() {
        let mut local = Database::new();
        add(&mut local, "GitHub", "secret");
        let earlier = keepass::db::Times::now() - chrono::TimeDelta::minutes(5);
        local.meta.database_name = Some("Old name".into());
        local.meta.database_name_changed = Some(earlier);

        let mut remote = fork(&local);
        remote.meta.database_name = Some("New name".into());
        remote.meta.database_name_changed = Some(keepass::db::Times::now());

        let report = diff(&local, &remote);

        assert!(report.metadata_conflict.is_none(), "the clock ranks this");
        assert!(
            !report.structural_writeback_required,
            "adopting their name is a pull, not something to send back"
        );
    }

    /// Expiry lives in `times`, not in the field map, so the field diff never
    /// saw it. An entry whose only change was its expiry date read as no
    /// contribution at all: it was never uploaded, and the next edit from the
    /// other side erased it.
    #[test]
    fn an_expiry_only_edit_is_a_local_contribution() {
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Live".into();
            group.id()
        };
        let remote = fork(&local);

        assert!(!diff(&local, &remote).has_local_contribution());

        local.entry_mut(id).unwrap().times.expiry =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(30));
        local.entry_mut(id).unwrap().times.expires = Some(true);
        assert!(
            diff(&local, &remote).has_local_contribution(),
            "an expiry set here has to reach the other copy"
        );

        let mut local = fork(&remote);
        local.group_mut(group_id).unwrap().times.expires = Some(true);
        local.group_mut(group_id).unwrap().times.expiry =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(30));
        assert!(
            diff(&local, &remote).has_local_contribution(),
            "and so does one set on a group"
        );
    }

    /// KeePassXC writes an explicit far-future date on objects it marks as
    /// never expiring, without touching their modification time, while this
    /// app leaves the field empty. Comparing the raw pair made every sync
    /// after a KeePassXC save look like a local change, forever. A date that
    /// is not in force says nothing.
    #[test]
    fn a_date_on_something_that_never_expires_is_not_a_change() {
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Live".into();
            group.id()
        };
        let mut remote = fork(&local);

        // What the other client leaves behind on a non-expiring object.
        let far_future = keepass::db::Times::now() + chrono::TimeDelta::days(36_500);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry.times.expiry = Some(far_future);
            entry.times.expires = Some(false);
        }
        {
            let mut group = remote.group_mut(group_id).unwrap();
            group.times.expiry = Some(far_future);
            group.times.expires = Some(false);
        }

        assert!(
            !diff(&local, &remote).has_local_contribution(),
            "a date that is not in force is not somebody's edit"
        );

        // A date that is in force still is.
        remote.entry_mut(id).unwrap().times.expires = Some(true);
        assert!(diff(&local, &remote).structural_writeback_required);
    }

    /// KeePassXC rewrites two custom data keys on every save and treats both
    /// as generated. Comparing them made every sync after a KeePassXC save
    /// look like a local change and ask for an upload, forever.
    #[test]
    fn the_keys_other_clients_regenerate_are_not_a_local_change() {
        use keepass::db::{CustomDataItem, CustomDataValue};
        let mut local = Database::new();
        add(&mut local, "Bank", "secret");
        let mut remote = fork(&local);

        for (db, slug) in [(&mut local, "ours"), (&mut remote, "theirs")] {
            db.meta.custom_data.insert(
                "KPXC_RANDOM_SLUG".into(),
                CustomDataItem {
                    value: Some(CustomDataValue::String(slug.into())),
                    last_modification_time: None,
                },
            );
            db.meta.custom_data.insert(
                "_LAST_MODIFIED".into(),
                CustomDataItem {
                    value: Some(CustomDataValue::String(slug.into())),
                    last_modification_time: None,
                },
            );
        }

        assert!(
            !diff(&local, &remote).structural_writeback_required,
            "a value the other client regenerates on every save is not our edit"
        );

        // A key someone actually set still counts. The merge unions custom
        // data, so a key only this copy carries is one only this copy can
        // send, whatever the clocks say.
        local.meta.custom_data.insert(
            "Plugin".into(),
            CustomDataItem {
                value: Some(CustomDataValue::String("configured".into())),
                last_modification_time: None,
            },
        );
        assert!(diff(&local, &remote).structural_writeback_required);
    }

    fn plugin_text(value: &str, at: Option<NaiveDateTime>) -> CustomDataItem {
        CustomDataItem {
            value: Some(CustomDataValue::String(value.into())),
            last_modification_time: at,
        }
    }

    /// What KeePassXC writes into `_LAST_MODIFIED`: a date in the saving
    /// machine's locale, so nothing that could be ranked.
    fn keepassxc_stamp() -> CustomDataItem {
        plugin_text("Thu Oct 15 08:33:10 2026 GMT", None)
    }

    /// The Auto-Type block KeePassXC writes for an entry nobody set it up on,
    /// as this library reads it: `Enabled` True, `DataTransferObfuscation` 0
    /// and an empty `DefaultSequence`.
    fn keepassxc_autotype() -> AutoType {
        AutoType {
            enabled: true,
            default_sequence: None,
            data_transfer_obfuscation: Some(false),
            associations: Vec::new(),
        }
    }

    /// An entry and a group with plugin data the way this app writes it:
    /// every item dated, and the entry without an Auto-Type block. Neither
    /// value is valid base64, which this library reads back as binary.
    fn vault_with_plugin_data() -> (Database, EntryId, GroupId) {
        let dated = keepass::db::Times::now() - chrono::TimeDelta::days(14);
        let mut db = Database::new();
        let id = add(&mut db, "SAP PRD", "secret");
        db.entry_mut(id)
            .unwrap()
            .custom_data
            .insert("Plugin".into(), plugin_text("sap", Some(dated)));
        let group_id = {
            let mut root = db.root_mut();
            let mut group = root.add_group();
            group.name = "Customers".into();
            group
                .custom_data
                .insert("Plugin".into(), plugin_text("partner", Some(dated)));
            group.id()
        };
        (db, id, group_id)
    }

    /// From both sides, because the next sync runs from whichever copy saved
    /// last.
    fn assert_nothing_to_settle(a: &Database, b: &Database) {
        for (local, remote) in [(a, b), (b, a)] {
            let report = diff(local, remote);
            assert!(report.is_clean(), "{report:?}");
        }
    }

    /// KeePassXC adds `_LAST_MODIFIED` to every entry and group that carries
    /// plugin data and stamps it again on every load, and writes
    /// `KPXC_RANDOM_SLUG` too, without moving a modification time. Compared
    /// raw, each of those was a conflict after a KeePassXC save.
    #[test]
    fn plugin_data_keys_keepassxc_generates_are_not_a_conflict() {
        let (local, id, group_id) = vault_with_plugin_data();
        let mut remote = fork(&local);
        for key in ["_LAST_MODIFIED", "KPXC_RANDOM_SLUG"] {
            remote
                .entry_mut(id)
                .unwrap()
                .custom_data
                .insert(key.into(), keepassxc_stamp());
            remote
                .group_mut(group_id)
                .unwrap()
                .custom_data
                .insert(key.into(), keepassxc_stamp());
        }

        assert_nothing_to_settle(&local, &remote);
    }

    /// KeePassXC never writes the item times of plugin data on entries and
    /// groups, so a value this app dated comes back undated. The value is
    /// what somebody set, and it is the same.
    #[test]
    fn plugin_data_that_lost_its_item_times_is_not_a_conflict() {
        let (local, id, group_id) = vault_with_plugin_data();
        let mut remote = fork(&local);
        for item in remote.entry_mut(id).unwrap().custom_data.values_mut() {
            item.last_modification_time = None;
        }
        for item in remote.group_mut(group_id).unwrap().custom_data.values_mut() {
            item.last_modification_time = None;
        }

        assert_nothing_to_settle(&local, &remote);
    }

    /// This library writes no Auto-Type block for an entry it creates, and
    /// KeePassXC writes its default one on its next save without moving the
    /// entry's modification time. It reads a missing block as that default.
    #[test]
    fn keepassxcs_default_auto_type_block_is_no_block_at_all() {
        let (local, id, _) = vault_with_plugin_data();
        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().autotype = Some(keepassxc_autotype());

        assert_nothing_to_settle(&local, &remote);
    }

    /// The settings of an entry share a row. With two of them changed, one
    /// that reads the same on both sides was hidden behind the other.
    #[test]
    fn each_setting_of_an_entry_tells_the_two_sides_apart() {
        let (mut local, id, _) = vault_with_plugin_data();
        let mut remote = fork(&local);
        for (db, picture, color) in [(&mut local, 1, "#102030"), (&mut remote, 2, "#405060")] {
            let mut entry = db.entry_mut(id).unwrap();
            entry.set_icon_custom_new(vec![0x89, b'P', b'N', b'G', picture]);
            entry.foreground_color = Some(color.parse().unwrap());
        }

        let report = diff(&local, &remote);
        let row = report.conflicts[0]
            .fields
            .iter()
            .find(|field| field.label == "Entry settings")
            .expect("the picture and the color differ");
        assert_eq!(
            row.local,
            "Icon: Own picture · your version\nText color: #102030"
        );
        assert_eq!(
            row.remote,
            "Icon: Own picture · the other version\nText color: #405060"
        );
    }

    /// Two copies can each have made their own trash with the same name. The
    /// id says nothing to a person and is there only to tell those apart.
    #[test]
    fn the_id_of_a_trash_shows_only_where_the_names_are_the_same() {
        let row = |ours: &str, theirs: &str| {
            let mut local = Database::new();
            let mut remote = fork(&local);
            let mut ids = Vec::new();
            for (db, name) in [(&mut local, ours), (&mut remote, theirs)] {
                let mut root = db.root_mut();
                let mut bin = root.add_group();
                bin.name = name.to_string();
                let id = bin.id().uuid();
                db.meta.recyclebin_enabled = Some(true);
                db.meta.recyclebin_uuid = Some(id);
                ids.push(id.to_string());
            }
            let row = meta_divergences(&local, &remote)
                .into_iter()
                .find(|row| row.label == "Recycle bin")
                .expect("two of them");
            (row.local, row.remote, ids)
        };

        let (here, there, _) = row("Trash", "Recycle Bin");
        assert_eq!(
            (here.as_str(), there.as_str()),
            ("On, Trash", "On, Recycle Bin")
        );
        let (here, there, ids) = row("Trash", "Trash");
        assert_eq!(here, format!("On, Trash ({})", ids[0]));
        assert_eq!(there, format!("On, Trash ({})", ids[1]));
    }

    /// The times of a vault are in UTC.
    #[test]
    fn an_expiry_is_shown_in_the_time_of_this_mac() {
        use chrono::TimeZone as _;
        let here = chrono::Local
            .with_ymd_and_hms(2026, 12, 23, 18, 35, 7)
            .single()
            .expect("a time");
        assert_eq!(expiry_row(Some(here.naive_utc())), "2026-12-23 18:35:07");
        assert_eq!(expiry_row(None), "Never");
    }

    /// Only what clients write on their own is left out. A value somebody
    /// changed or a key somebody added is still asked about on a tie and
    /// ranked otherwise, and the row names the keys that count.
    #[test]
    fn a_real_plugin_data_change_still_conflicts() {
        let (local, id, group_id) = vault_with_plugin_data();

        let mut remote = fork(&local);
        for (key, value) in [("Plugin", "hana"), ("_LAST_MODIFIED", "stamp")] {
            remote
                .entry_mut(id)
                .unwrap()
                .custom_data
                .insert(key.into(), plugin_text(value, None));
            remote
                .group_mut(group_id)
                .unwrap()
                .custom_data
                .insert(key.into(), plugin_text(value, None));
        }
        let report = diff(&local, &remote);
        let entry_row = report
            .conflicts
            .first()
            .and_then(|conflict| {
                conflict
                    .fields
                    .iter()
                    .find(|field| field.label == "Entry settings")
            })
            .expect("a value changed on a tied entry is asked");
        assert_eq!(
            (entry_row.local.as_str(), entry_row.remote.as_str()),
            (
                "Plugin data: \"Plugin\" = ••• (3 characters)",
                "Plugin data: \"Plugin\" = ••• (4 characters)"
            ),
            "the generated key is not part of the question"
        );
        let group_row = report
            .group_conflicts
            .first()
            .and_then(|conflict| {
                conflict
                    .fields
                    .iter()
                    .find(|field| field.label == "Plugin data")
            })
            .expect("and on a tied group");
        assert_eq!(
            (group_row.local.as_str(), group_row.remote.as_str()),
            (
                "\"Plugin\" = ••• (7 characters)",
                "\"Plugin\" = ••• (4 characters)"
            ),
        );

        let mut remote = fork(&local);
        remote
            .entry_mut(id)
            .unwrap()
            .custom_data
            .insert("Other".into(), plugin_text("1", None));
        remote
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("Other".into(), plugin_text("1", None));
        let report = diff(&local, &remote);
        assert_eq!(report.conflicts.len(), 1, "a key added on a tied entry");
        assert_eq!(report.group_conflicts.len(), 1, "and on a tied group");

        remote.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::minutes(1));
        let report = diff(&local, &remote);
        assert!(report.conflicts.is_empty(), "a newer side is not asked");
        assert_eq!(
            report
                .auto_resolved
                .iter()
                .map(|resolved| (resolved.id.clone(), resolved.winner))
                .collect::<Vec<_>>(),
            vec![(id.to_string(), Side::Remote)],
            "it is taken"
        );
    }

    /// Only KeePassXC's exact default matches a missing block. Every setting
    /// somebody can make on it is still a difference: asked on a tie, taken
    /// from the newer side otherwise.
    #[test]
    fn a_real_auto_type_setting_still_conflicts() {
        let (local, id, _) = vault_with_plugin_data();
        let settings = [
            (
                "disabled",
                AutoType {
                    enabled: false,
                    ..keepassxc_autotype()
                },
            ),
            (
                "a sequence",
                AutoType {
                    default_sequence: Some("{USERNAME}{TAB}{PASSWORD}{ENTER}".into()),
                    ..keepassxc_autotype()
                },
            ),
            (
                "a window",
                AutoType {
                    associations: vec![keepass::db::AutoTypeAssociation {
                        window: "SAP Logon*".into(),
                        sequence: String::new(),
                    }],
                    ..keepassxc_autotype()
                },
            ),
            (
                "obfuscation",
                AutoType {
                    data_transfer_obfuscation: Some(true),
                    ..keepassxc_autotype()
                },
            ),
        ];
        for (what, setting) in settings {
            let mut remote = fork(&local);
            remote.entry_mut(id).unwrap().autotype = Some(setting);
            for report in [diff(&local, &remote), diff(&remote, &local)] {
                assert!(
                    report.conflicts.first().is_some_and(|conflict| conflict
                        .fields
                        .iter()
                        .any(|field| field.label == "Entry settings")),
                    "{what} on a tied entry is asked: {report:?}"
                );
            }

            remote.entry_mut(id).unwrap().times.last_modification =
                Some(keepass::db::Times::now() + chrono::TimeDelta::minutes(1));
            let report = diff(&local, &remote);
            assert!(report.conflicts.is_empty(), "{what} on a newer entry");
            assert_eq!(report.auto_resolved.len(), 1, "{what} is taken from it");
        }
    }

    /// The comparison leaves those differences out, the merge must not drop
    /// them. A tied pair that differs only there stopped the fork's merge
    /// ("same modification time but diverged") once nothing asked about it,
    /// so both copies get the union instead: every key, every item time,
    /// the Auto-Type block. No modification time moves, and the file written
    /// afterwards still holds all of it.
    #[test]
    fn a_keepassxc_save_merges_without_losing_anything() {
        let (ours, id, group_id) = vault_with_plugin_data();
        let dated = ours.entry(id).unwrap().custom_data["Plugin"].last_modification_time;
        let entry_time = ours.entry(id).unwrap().times.last_modification;
        let group_time = ours.group(group_id).unwrap().times.last_modification;

        let mut theirs = fork(&ours);
        {
            let mut entry = theirs.entry_mut(id).unwrap();
            for item in entry.custom_data.values_mut() {
                item.last_modification_time = None;
            }
            entry
                .custom_data
                .insert("_LAST_MODIFIED".into(), keepassxc_stamp());
            entry.autotype = Some(keepassxc_autotype());
        }
        {
            let mut group = theirs.group_mut(group_id).unwrap();
            for item in group.custom_data.values_mut() {
                item.last_modification_time = None;
            }
            group
                .custom_data
                .insert("_LAST_MODIFIED".into(), keepassxc_stamp());
        }

        for (local, remote) in [(&ours, &theirs), (&theirs, &ours)] {
            let report = diff(local, remote);
            assert!(!report.needs_a_decision(), "{report:?}");
            let merged = apply_picks(local, remote, &Resolutions::default(), &report)
                .expect("a tie that differs only in what nobody set still merges");
            let mut file = Vec::new();
            merged.save(&mut file, test_key()).expect("writable");
            let saved = Database::open(&mut file.as_slice(), test_key()).expect("readable");

            for db in [&merged, &saved] {
                let entry = db.entry(id).unwrap();
                assert_eq!(
                    entry.custom_data.get("Plugin"),
                    Some(&plugin_text("sap", dated)),
                    "the value keeps the time this app gave it"
                );
                assert_eq!(
                    entry.custom_data.get("_LAST_MODIFIED"),
                    Some(&keepassxc_stamp()),
                    "the key KeePassXC added stays"
                );
                assert_eq!(
                    entry.autotype,
                    Some(keepassxc_autotype()),
                    "so does its block"
                );
                assert_eq!(
                    entry.times.last_modification, entry_time,
                    "nothing was edited"
                );

                let group = db.group(group_id).unwrap();
                assert_eq!(
                    group.custom_data.get("Plugin"),
                    Some(&plugin_text("partner", dated))
                );
                assert_eq!(
                    group.custom_data.get("_LAST_MODIFIED"),
                    Some(&keepassxc_stamp())
                );
                assert_eq!(group.times.last_modification, group_time);
            }
        }
    }

    /// One value, dated twice: both copies hold it, each with its own item
    /// time. The later time is when the value was last set, so it is the one
    /// kept, whichever copy it came from, and both directions end up with the
    /// same plugin data.
    #[test]
    fn the_later_of_two_item_times_is_kept_either_way() {
        let (ours, id, group_id) = vault_with_plugin_data();
        let later = keepass::db::Times::now() - chrono::TimeDelta::days(1);
        let mut theirs = fork(&ours);
        theirs
            .entry_mut(id)
            .unwrap()
            .custom_data
            .insert("Plugin".into(), plugin_text("sap", Some(later)));
        theirs
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("Plugin".into(), plugin_text("partner", Some(later)));

        let mut results = Vec::new();
        for (local, remote) in [(&ours, &theirs), (&theirs, &ours)] {
            let report = diff(local, remote);
            assert!(report.is_clean(), "{report:?}");
            let merged = apply_picks(local, remote, &Resolutions::default(), &report)
                .expect("the values agree");
            assert_eq!(
                merged.entry(id).unwrap().custom_data.get("Plugin"),
                Some(&plugin_text("sap", Some(later)))
            );
            assert_eq!(
                merged.group(group_id).unwrap().custom_data.get("Plugin"),
                Some(&plugin_text("partner", Some(later)))
            );
            results.push(merged);
        }
        assert_eq!(
            results[0].entry(id).unwrap().custom_data,
            results[1].entry(id).unwrap().custom_data
        );
    }

    /// Without a modification time the fork merges on substitute times, which
    /// is harmless only when the two copies agree. These agree: they differ in
    /// nothing anybody set. Judged raw, that failed the merge on every retry,
    /// with nothing on screen that could unblock it.
    #[test]
    fn an_undated_pair_that_differs_only_in_generated_data_merges() {
        let (mut local, id, group_id) = vault_with_plugin_data();
        local.entry_mut(id).unwrap().times.last_modification = None;
        local.group_mut(group_id).unwrap().times.last_modification = None;
        let mut remote = fork(&local);
        {
            let mut entry = remote.entry_mut(id).unwrap();
            entry
                .custom_data
                .insert("_LAST_MODIFIED".into(), keepassxc_stamp());
            entry.autotype = Some(keepassxc_autotype());
        }
        remote
            .group_mut(group_id)
            .unwrap()
            .custom_data
            .insert("_LAST_MODIFIED".into(), keepassxc_stamp());

        let dated = local.entry(id).unwrap().custom_data["Plugin"].last_modification_time;
        for (local, remote) in [(&local, &remote), (&remote, &local)] {
            let report = diff(local, remote);
            assert!(!report.needs_a_decision(), "{report:?}");
            let merged = apply_picks(local, remote, &Resolutions::default(), &report)
                .expect("the two copies agree on everything that is compared");

            let entry = merged.entry(id).unwrap();
            assert_eq!(
                entry.custom_data.get("Plugin"),
                Some(&plugin_text("sap", dated)),
                "whichever side the fork keeps, nothing is lost"
            );
            assert_eq!(
                entry.custom_data.get("_LAST_MODIFIED"),
                Some(&keepassxc_stamp())
            );
            assert_eq!(entry.autotype, Some(keepassxc_autotype()));
            let group = merged.group(group_id).unwrap();
            assert_eq!(
                group.custom_data.get("Plugin"),
                Some(&plugin_text("partner", dated))
            );
            assert_eq!(
                group.custom_data.get("_LAST_MODIFIED"),
                Some(&keepassxc_stamp())
            );
        }
    }

    /// The outer configuration has no change time, so there is no evidence
    /// for whose version is newer. Adopting the other copy's was tried and
    /// silently re-encrypted the vault with whatever parameters that file
    /// carried, which can be weaker than the ones chosen here. Ours stays.
    #[test]
    fn our_own_file_settings_survive_a_merge() {
        let mut local = Database::new();
        let id = add(&mut local, "Bank", "secret");
        local.config.compression_config = keepass::config::CompressionConfig::None;
        let mut remote = fork(&local);
        remote.config.compression_config = keepass::config::CompressionConfig::GZip;
        remote
            .entry_mut(id)
            .unwrap()
            .set_unprotected(fields::NOTES, "edited remotely");
        remote.entry_mut(id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::minutes(1));

        let report = diff(&local, &remote);
        let merged =
            apply_picks(&local, &remote, &Resolutions::default(), &report).expect("resolvable");

        assert_eq!(
            merged.config.compression_config,
            keepass::config::CompressionConfig::None,
            "a sync must not re-encrypt this vault with someone else's parameters"
        );
        assert_eq!(
            merged.entry(id).unwrap().get(fields::NOTES),
            Some("edited remotely"),
            "while their entry edit still lands"
        );
        merged
            .save(&mut std::io::Cursor::new(Vec::new()), test_key())
            .expect("and the result is writable");
    }

    fn test_key() -> keepass::DatabaseKey {
        keepass::DatabaseKey::new().with_password("pw")
    }

    /// The fork gives a version with no timestamp the epoch and unions it
    /// like any other. Skipping those here made this report disagree with the
    /// merge that follows it: the merge added a version the report said was
    /// not there, and a caller that trusted the report wrote without it.
    #[test]
    fn a_version_without_a_timestamp_still_counts() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let mut remote = fork(&local);

        // A version some other client wrote without a modification time.
        let mut version = remote.entry(id).expect("entry").deref().clone();
        version.set_unprotected(fields::NOTES, "no timestamp");
        version.times.last_modification = None;
        version.history = None;
        remote
            .entry_mut(id)
            .expect("entry")
            .history
            .get_or_insert_default()
            .add_entry(version);

        let report = diff(&local, &remote);

        assert!(
            report.remote_history_ahead,
            "the merge will add it, so the report has to say so"
        );
    }

    /// A vault set to keep no history at all trimmed everything by
    /// definition, so nothing this copy holds is evidence the other side
    /// never saw it. Reading an empty history as "they had room" asked for an
    /// upload on every sync.
    #[test]
    fn a_remote_that_keeps_no_history_is_not_behind() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        add_history_at(
            &mut local,
            id,
            "kept here",
            keepass::db::Times::now() - chrono::TimeDelta::minutes(10),
        );

        // Set on both sides: a differing cap is itself a setting the merge
        // has to write back, which would mask what this test is about.
        local.meta.history_max_items = Some(0);
        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().history = None;

        let report = diff(&local, &remote);

        assert!(
            !report.local_history_ahead,
            "a vault that keeps nothing dropped it, so there is nothing to send"
        );
        assert!(!report.has_local_contribution());
    }

    /// Two different versions written in the same second are two versions.
    /// Identifying them by timestamp alone collapsed them into one, and then
    /// neither side counted as ahead of the other.
    #[test]
    fn two_versions_sharing_a_timestamp_are_not_one_version() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let same_second = keepass::db::Times::now() - chrono::TimeDelta::minutes(10);
        add_history_at(&mut local, id, "written here", same_second);

        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().history = None;
        add_history_at(&mut remote, id, "written there", same_second);

        let report = diff(&local, &remote);

        assert!(report.local_history_ahead, "our version is not theirs");
        assert!(report.remote_history_ahead, "and theirs is not ours");
    }

    /// Editing an entry and undoing the edit leaves the current fields exactly
    /// as the remote has them, and the intermediate version only here. With
    /// history out of the comparison entirely, the report said this copy
    /// contributed nothing and that version was never uploaded.
    #[test]
    fn a_version_the_remote_never_saw_is_uploaded() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let shared = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        add_history_at(&mut local, id, "shared", shared);

        let remote = fork(&local);

        // Edited here after the last sync, then reverted: same current fields,
        // one more version.
        add_history_at(
            &mut local,
            id,
            "typo",
            keepass::db::Times::now() - chrono::TimeDelta::minutes(2),
        );

        let report = diff(&local, &remote);

        assert!(report.conflicts.is_empty(), "no current field differs");
        assert!(report.local_history_ahead);
        assert!(
            report.has_local_contribution(),
            "the version exists only here, so it has to go up"
        );
        assert!(
            !report.remote_history_ahead,
            "nothing to write back the other way"
        );
    }

    /// The mirror case decides whether the CLI writes the merged database to
    /// disk. Without it, versions pulled from the remote were merged and then
    /// dropped.
    #[test]
    fn a_version_only_the_remote_holds_forces_a_local_save() {
        let mut local = Database::new();
        let id = add(&mut local, "GitHub", "secret");
        let shared = keepass::db::Times::now() - chrono::TimeDelta::minutes(30);
        add_history_at(&mut local, id, "shared", shared);

        let mut remote = fork(&local);
        add_history_at(
            &mut remote,
            id,
            "their-edit",
            keepass::db::Times::now() - chrono::TimeDelta::minutes(2),
        );

        let report = diff(&local, &remote);

        assert!(report.remote_history_ahead);
        assert!(!report.local_history_ahead);
        assert!(
            !report.has_local_contribution(),
            "pulling their version is still a fast-forward"
        );
    }

    /// The silent auto-merge path runs when nothing needs deciding, and it
    /// applies the default side. Letting a group conflict through there
    /// would upload that default over the other machine's version with no
    /// overlay and no log line.
    #[test]
    fn a_group_conflict_alone_still_needs_a_decision() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().name = "Finance".to_string();
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);

        assert!(report.conflicts.is_empty(), "no entry diverged");
        assert!(
            report.needs_a_decision(),
            "and the group still has to reach the user"
        );
    }

    /// A group renamed on both machines in the same second has no timestamp
    /// to decide by. The merge used to keep the local name and bump its
    /// timestamp, so the next upload deleted the other user's rename with
    /// only a line in a session-scoped log to show for it.
    #[test]
    fn a_tied_group_content_divergence_is_a_conflict_the_user_decides() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().name = "Finance".to_string();
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);
        assert_eq!(report.group_conflicts.len(), 1);
        let conflict = &report.group_conflicts[0];
        assert_eq!(conflict.name, "Banking");
        assert!(
            conflict.fields.iter().any(|field| field.label == "Name"
                && field.local == "Banking"
                && field.remote == "Finance"),
            "the row shows what each side holds: {:?}",
            conflict.fields
        );

        // Keeping the remote name applies it, and the result outranks both.
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(conflict.id.clone(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(merged.group(group_id).expect("group").name, "Finance");
        assert!(
            merged
                .group(group_id)
                .and_then(|group| group.times.last_modification)
                .is_some_and(|at| at > tied),
            "the resolution has to outrank the versions it replaces"
        );
    }

    /// The side picked has to actually hold against the fork's
    /// timestamp-ranked group merge, and without one there is no merge.
    #[test]
    fn a_group_conflict_is_refused_without_an_answer_and_keeps_the_side_picked() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().name = "Finance".to_string();
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);
        let refused = apply_picks(&local, &remote, &Resolutions::default(), &report);
        assert!(matches!(refused, Err(ApplyError::Unanswered { .. })));
        for (side, name) in [(Side::Local, "Banking"), (Side::Remote, "Finance")] {
            let picks = Resolutions {
                groups: [(group_id.to_string(), side)].into(),
                ..Resolutions::default()
            };
            let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
            assert_eq!(merged.group(group_id).expect("group").name, name);
        }
    }

    /// Group content has no last-write-wins path of its own: the fork ranks
    /// groups by timestamp, so anyone who can write the shared file could
    /// stamp a rename with the year 2099 and have it replace everyone
    /// else's, with nothing shown to anyone.
    #[test]
    fn a_group_timestamp_from_the_future_asks_instead_of_winning() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        local.group_mut(group_id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() - chrono::TimeDelta::hours(1));

        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().name = "Attacker".to_string();
        remote.group_mut(group_id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(365));

        let report = diff(&local, &remote);
        assert_eq!(
            report.group_conflicts.len(),
            1,
            "an unbelievable timestamp must not decide a group either"
        );

        let picks = all_from(Side::Local, &report);
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged.group(group_id).expect("group").name,
            "Banking",
            "and the default keeps this machine's version"
        );
        assert!(
            merged
                .group(group_id)
                .and_then(|group| group.times.last_modification)
                .is_some_and(|at| at <= keepass::db::Times::now() + MAX_CLOCK_SKEW),
            "without adopting the timestamp it refused as evidence"
        );
    }

    /// A group whose timestamps rank cleanly is the fork's business, not
    /// ours. Prompting for those would make every ordinary rename a
    /// question.
    #[test]
    fn a_group_with_a_newer_side_is_left_to_the_fork() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.id()
        };
        local.group_mut(group_id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() - chrono::TimeDelta::hours(1));

        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().name = "Finance".to_string();
        remote.group_mut(group_id).unwrap().times.last_modification =
            Some(keepass::db::Times::now() - chrono::TimeDelta::minutes(1));

        let report = diff(&local, &remote);

        assert!(report.group_conflicts.is_empty(), "the newer side decides");
        let merged =
            apply_picks(&local, &remote, &Resolutions::default(), &report).expect("resolvable");
        assert_eq!(merged.group(group_id).expect("group").name, "Finance");
    }

    /// A group's icon and its expiry are things a person picked, and both
    /// were missing from the content comparison. A tie on either was resolved
    /// in this copy's favour and uploaded over the other one, with no overlay
    /// and no way back: KDBX archives entry versions, not group versions.
    #[test]
    fn a_tied_group_icon_or_expiry_is_a_conflict_too() {
        let build = |icon: usize, expiry_days: i64| {
            let mut db = Database::new();
            let id = {
                let mut root = db.root_mut();
                let mut group = root.add_group();
                group.name = "Banking".to_string();
                group.id()
            };
            {
                let mut group = db.group_mut(id).unwrap();
                group.set_icon_builtin(icon);
                group.times.expiry =
                    Some(keepass::db::Times::now() + chrono::TimeDelta::days(expiry_days));
                group.times.expires = Some(true);
            }
            (db, id)
        };

        let (mut local, group_id) = build(3, 10);
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        // Same group, different icon, same second.
        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().set_icon_builtin(9);
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        let report = diff(&local, &remote);
        assert_eq!(
            report.group_conflicts.len(),
            1,
            "a tied icon has to reach the user"
        );
        assert!(
            report.group_conflicts[0]
                .fields
                .iter()
                .any(|field| field.label == "Icon"),
            "and the row has to say what each side holds: {:?}",
            report.group_conflicts[0].fields
        );
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(group_id.to_string(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged.group(group_id).unwrap().icon(),
            Some(&keepass::db::Icon::BuiltIn(9)),
            "choosing theirs has to apply theirs"
        );

        // Same group, different expiry, same second.
        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().times.expiry =
            Some(keepass::db::Times::now() + chrono::TimeDelta::days(20));
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);
        let report = diff(&local, &remote);
        assert_eq!(
            report.group_conflicts.len(),
            1,
            "and so does a tied expiry date"
        );
        assert!(
            report.group_conflicts[0]
                .fields
                .iter()
                .any(|field| field.label == "Expires")
        );
        let picks = Resolutions {
            entries: HashMap::new(),
            groups: HashMap::from([(group_id.to_string(), Side::Remote)]),
            metadata: None,
        };
        let merged = apply_picks(&local, &remote, &picks, &report).expect("resolvable");
        assert_eq!(
            merged.group(group_id).unwrap().times.expiry,
            remote.group(group_id).unwrap().times.expiry,
            "choosing theirs has to apply theirs"
        );
    }

    /// A collapse toggle is written without bumping the modification time, so
    /// ties on it are routine. Those must stay silent or the sync log fills
    /// with noise nobody can act on.
    #[test]
    fn a_tied_group_view_state_divergence_is_not_reported() {
        let mut local = Database::new();
        let group_id = {
            let mut root = local.root_mut();
            let mut group = root.add_group();
            group.name = "Banking".to_string();
            group.is_expanded = true;
            group.id()
        };
        let tied = keepass::db::Times::now();
        local.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let mut remote = fork(&local);
        remote.group_mut(group_id).unwrap().is_expanded = false;
        remote.group_mut(group_id).unwrap().times.last_modification = Some(tied);

        let report = diff(&local, &remote);
        assert!(
            report.group_conflicts.is_empty(),
            "a collapse toggle is not somebody's edit and must not be a question"
        );
    }

    /// A question asks the user to pick a side. Rendering the same
    /// change list in both columns asked them to choose between two identical
    /// cells.
    #[test]
    fn the_entry_settings_row_shows_what_each_side_holds() {
        let mut local = Database::new();
        let id = add(&mut local, "Site", "pw");
        local.entry_mut(id).unwrap().set_icon_builtin(3);
        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().set_icon_builtin(9);

        let report = diff(&local, &remote);
        let conflict = report.conflicts.first().expect("tied timestamps conflict");
        let settings = conflict
            .fields
            .iter()
            .find(|field| field.label == "Entry settings")
            .expect("settings row");

        assert_ne!(
            settings.local, settings.remote,
            "the two columns have to differ if the row says they do"
        );
        assert!(settings.local.contains('3'), "{}", settings.local);
        assert!(settings.remote.contains('9'), "{}", settings.remote);
    }

    /// A missing modification timestamp on an object that is byte-identical
    /// on both sides is harmless, and blocking on it would wedge sync forever
    /// against a vault some other client wrote. A missing timestamp on an
    /// object that diverged is not, because the substitute decides a
    /// comparison the file did not.
    ///
    /// The classifier used to read the fork's sentences positionally, so a
    /// reworded warning would have flipped one of those verdicts silently.
    #[test]
    fn a_missing_timestamp_is_judged_by_the_object_not_the_wording() {
        let mut local = Database::new();
        let id = add(&mut local, "Shared", "secret");
        let mut remote = fork(&local);
        // A client that wrote the entry without a modification time. The
        // content is identical, so the fork's warning is harmless and the
        // merge has to go through.
        remote.entry_mut(id).unwrap().times.last_modification = None;

        let report = diff(&local, &remote);
        apply_picks(&local, &remote, &Resolutions::default(), &report)
            .expect("a missing timestamp on an otherwise identical entry is harmless");

        let warning = MergeWarning::MissingEntryTimestamp {
            side: keepass::db::MergeSide::Source,
            entry: id,
        };
        assert!(warning_is_harmless(&warning, &local, &remote));

        // The same warning about an entry that actually diverged stays fatal.
        remote
            .entry_mut(id)
            .unwrap()
            .set_protected(fields::PASSWORD, "changed remotely");
        assert!(
            !warning_is_harmless(&warning, &local, &remote),
            "a substitute timestamp must not decide a real divergence"
        );
    }

    #[test]
    fn identical_custom_icon_stores_are_allowed() {
        let mut local = Database::new();
        let id = add(&mut local, "With shared icon", "pw");
        local
            .entry_mut(id)
            .unwrap()
            .set_icon_custom_new(vec![1, 2, 3]);
        let remote = fork(&local);

        let merged = apply_picks(
            &local,
            &remote,
            &Resolutions::default(),
            &diff(&local, &remote),
        )
        .expect("identical custom-icon stores are safe to retain");
        assert_eq!(merged.num_custom_icons(), 1);
        assert_eq!(
            merged.entry(id).unwrap().custom_icon().unwrap().data,
            vec![1, 2, 3]
        );
    }

    #[test]
    fn three_way_round_trip_does_not_duplicate_entries() {
        // The end-to-end canary that pins the user-reported sync bug:
        // FerrisPass → cloud → KeePass2-style merge → cloud → FerrisPass
        // should leave the entry count stable. Pre-fix, this test failed
        // because UUID drift made each side treat the entry as new on
        // every cycle.

        // Round 1: KP2 creates an entry, cloud has it; FP local is empty.
        let local_fp = Database::new();
        let mut cloud = fork(&local_fp);
        add(&mut cloud, "TestKP", "secret");
        let kp2_local_after_round1 = cloud.clone();

        // FP merges. report.remote_only contains the new entry.
        let report = diff(&local_fp, &cloud);
        assert_eq!(
            report.remote_only.len(),
            1,
            "expected exactly one remote-only entry"
        );
        let merged_fp = apply_picks(&local_fp, &cloud, &Resolutions::default(), &report)
            .expect("round-trip merge should succeed");
        assert_eq!(
            merged_fp.iter_all_entries().count(),
            1,
            "merged DB should have exactly the one entry, not more"
        );

        // FP uploads merged_fp; that's now the cloud state.
        let cloud_after_fp = merged_fp;

        // KP2 syncs against cloud_after_fp. KP2's local already had the
        // entry with its original UUID (because KP2 created it). With
        // UUID preservation, cloud_after_fp's entry has the *same* UUID,
        // so KP2's diff should be clean - no new entries to import,
        // no conflicts to resolve.
        let kp2_view = diff(&kp2_local_after_round1, &cloud_after_fp);
        assert!(
            kp2_view.is_clean(),
            "after FP merges with UUID preservation, KP2 should see a clean diff. \
             Got conflicts={:?} remote_only={:?} local_only={:?}",
            kp2_view.conflicts,
            kp2_view.remote_only,
            kp2_view.local_only,
        );

        // And the count stays at 1 across the round-trip.
        assert_eq!(
            cloud_after_fp.iter_all_entries().count(),
            1,
            "round-trip should preserve entry count, not multiply it"
        );
    }

    /// Regression: local has moved an entry to its recycle bin more recently
    /// than the remote copy was updated. The structural merge must retain the
    /// newer local location instead of resurrecting a second live copy.
    #[test]
    fn apply_picks_does_not_panic_when_remote_only_collides_with_local_bin() {
        use chrono::NaiveDate;

        let older = NaiveDate::from_ymd_opt(2025, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();
        let newer = NaiveDate::from_ymd_opt(2026, 1, 1)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap();

        let mut local = Database::new();
        let id = add(&mut local, "WasTrashed", "x");
        let mut remote = fork(&local);
        remote.entry_mut(id).unwrap().times.last_modification = Some(older);
        remote.entry_mut(id).unwrap().times.location_changed = Some(older);

        let bin_id = {
            let mut root = local.root_mut();
            let mut bin = root.add_group();
            bin.name = "Recycle Bin".into();
            let id = bin.id();
            let _ = bin;
            let _ = root;
            local.meta.recyclebin_uuid = Some(id.uuid());
            id
        };
        local.entry_mut(id).unwrap().move_to(bin_id).unwrap();
        local.entry_mut(id).unwrap().times.last_modification = Some(newer);
        local.entry_mut(id).unwrap().times.location_changed = Some(newer);

        let report = diff(&local, &remote);
        // Bug precondition: local has it in the bin (filtered), remote has
        // it live → diff classifies as remote_only.
        assert_eq!(report.remote_only.len(), 1);
        assert_eq!(report.remote_only[0].id, id.to_string());

        // Database::merge sees the same UUID on both sides and retains the
        // newer local location without adding another entry.
        let merged = apply_picks(&local, &remote, &all_from(Side::Local, &report), &report)
            .expect("recycle-bin collision should merge without resurrection");
        // Entry still exists exactly once - in the recycle bin.
        let live_count = merged
            .iter_all_entries()
            .filter(|e| e.parent().id() != bin_id)
            .count();
        assert_eq!(
            live_count, 0,
            "trashed entry must not get resurrected by the import",
        );
        let bin_count = merged
            .iter_all_entries()
            .filter(|e| e.parent().id() == bin_id)
            .count();
        assert_eq!(bin_count, 1);
    }

    /// The second an earlier version was replaced in, and its notes.
    type Version = (i64, &'static str);

    /// `base` with these earlier versions of the entry, in the order of the
    /// file.
    fn with_versions(base: &Database, id: EntryId, versions: &[Version]) -> Database {
        let mut db = base.clone();
        // `add_history_at` puts a version at the front.
        for (second, notes) in versions.iter().rev() {
            let at = Times::epoch() + chrono::TimeDelta::seconds(*second);
            add_history_at(&mut db, id, notes, at);
        }
        db
    }

    fn reversed(versions: &[Version]) -> Vec<Version> {
        versions.iter().rev().copied().collect()
    }

    /// The notes of the earlier versions in the order of the file.
    fn earlier_notes(db: &Database, id: EntryId) -> Vec<String> {
        let entry = db.entry(id).expect("entry");
        let history = entry.history.as_ref().expect("a history");
        history
            .get_entries()
            .iter()
            .map(|version| version.get(fields::NOTES).unwrap_or_default().to_string())
            .collect()
    }

    /// `db` written to a file and read back the way the app reads one.
    fn reopened(db: &Database) -> Database {
        let mut bytes = Vec::new();
        db.save(&mut bytes, test_key()).expect("writable");
        crate::keepass::repository::parse_database_bytes(&bytes, test_key()).expect("readable")
    }

    fn merged_with(local: &Database, remote: &Database, side: Side) -> Database {
        let report = diff(local, remote);
        let picks = report
            .conflicts
            .iter()
            .map(|conflict| (conflict.id.clone(), side))
            .collect();
        apply_picks(local, remote, &Resolutions::for_entries(picks), &report).expect("merges")
    }

    /// KeePass and KeePassXC write the oldest version first, FerrisPass wrote
    /// the newest first up to 0.9.5. Either file can meet either one.
    #[test]
    fn a_merge_keeps_every_version_once_whichever_way_round_the_files_are() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        // Two versions of one second are told apart by their place alone, and
        // a change taken back is a version of its own.
        let ours = [(1, "a"), (2, "b"), (2, "c"), (3, "a"), (5, "ours")];
        let theirs = [(1, "a"), (2, "b"), (2, "c"), (3, "a"), (4, "theirs")];
        for ours in [ours.to_vec(), reversed(&ours)] {
            for theirs in [theirs.to_vec(), reversed(&theirs)] {
                let local = reopened(&with_versions(&base, id, &ours));
                let remote = reopened(&with_versions(&base, id, &theirs));
                for (local, remote) in [(&local, &remote), (&remote, &local)] {
                    assert_eq!(
                        earlier_notes(&merged_with(local, remote, Side::Local), id),
                        ["a", "b", "c", "a", "theirs", "ours"],
                        "{ours:?} and {theirs:?}"
                    );
                }
            }
        }
    }

    /// The same when both files changed the entry in one second and somebody
    /// has to choose: the side that lost joins the earlier versions.
    #[test]
    fn a_decided_conflict_keeps_every_version_once_whichever_way_round_the_files_are() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let common = [(1, "a"), (2, "b"), (3, "c")];
        for ours in [common.to_vec(), reversed(&common)] {
            for theirs in [common.to_vec(), reversed(&common)] {
                let mut local = reopened(&with_versions(&base, id, &ours));
                let mut remote = reopened(&with_versions(&base, id, &theirs));
                for (db, notes) in [(&mut local, "ours"), (&mut remote, "theirs")] {
                    db.entry_mut(id)
                        .expect("entry")
                        .set_unprotected(fields::NOTES, notes);
                }
                for (side, lost) in [(Side::Local, "theirs"), (Side::Remote, "ours")] {
                    assert_eq!(
                        earlier_notes(&merged_with(&local, &remote, side), id),
                        ["a", "b", "c", lost],
                        "{ours:?} and {theirs:?}, {side:?} wins"
                    );
                }
            }
        }
    }

    /// One file can hold a version of a second the other has only one of.
    #[test]
    fn a_version_only_one_file_has_does_not_double_the_one_of_its_second() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let more = with_versions(&base, id, &[(1, "a"), (1, "b"), (2, "c")]);
        for held in ["a", "b"] {
            let fewer = with_versions(&base, id, &[(1, held), (2, "c")]);
            for (local, remote) in [(&more, &fewer), (&fewer, &more)] {
                let notes = earlier_notes(&merged_with(local, remote, Side::Local), id);
                assert_eq!(notes, ["a", "b", "c"], "the other file has {held}");
            }
        }
    }

    /// The group an entry is in counts as a difference between two versions
    /// in the fork, so a move doubled all of them. The limit then cut away
    /// the older half.
    #[test]
    fn a_moved_entry_keeps_its_versions_once() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let target = base.root_mut().add_group().id();
        let versions = [(1, "a"), (2, "b"), (3, "c")];
        let stayed = with_versions(&base, id, &versions);
        let mut moved = stayed.clone();
        let later = Times::now() + chrono::TimeDelta::seconds(5);
        let mut entry = moved.entry_mut(id).expect("entry");
        entry.move_to(target).expect("moves");
        entry.times.last_modification = Some(later);
        entry.times.location_changed = Some(later);
        let (stayed, moved) = (reopened(&stayed), reopened(&moved));
        for (local, remote) in [(&stayed, &moved), (&moved, &stayed)] {
            let merged = merged_with(local, remote, Side::Local);
            let mut notes = earlier_notes(&merged, id);
            notes.retain(|notes| !notes.is_empty());
            assert_eq!(notes, ["a", "b", "c"]);
            assert_eq!(merged.entry(id).expect("entry").parent().id(), target);
        }
    }

    /// The other file has moved on by two changes, so what is current here is
    /// an earlier version there, and not the newest one.
    #[test]
    fn the_version_another_file_has_already_replaced_is_not_archived_again() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let mut local = with_versions(&base, id, &[(1, "a")]);
        let at = |second| Some(Times::epoch() + chrono::TimeDelta::seconds(second));
        let mut entry = local.entry_mut(id).expect("entry");
        entry.set_unprotected(fields::NOTES, "b");
        entry.times.last_modification = at(2);
        let mut remote = with_versions(&base, id, &[(1, "a"), (2, "b"), (3, "c")]);
        let mut entry = remote.entry_mut(id).expect("entry");
        entry.set_unprotected(fields::NOTES, "d");
        entry.times.last_modification = at(4);
        for (local, remote) in [(&local, &remote), (&remote, &local)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(earlier_notes(&merged, id), ["a", "b", "c"]);
        }
    }

    /// A merge that brings nothing new has to leave the file alone: the
    /// command line writes the vault when the merged one differs from it.
    #[test]
    fn a_merge_with_nothing_new_changes_no_history() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let versions = [(1, "a"), (1, "b"), (2, "c"), (3, "d")];
        let local = reopened(&with_versions(&base, id, &versions));
        for theirs in [versions.to_vec(), reversed(&versions)] {
            let remote = reopened(&with_versions(&base, id, &theirs));
            let merged = merged_with(&local, &remote, Side::Local);
            assert!(merged == local, "{:?}", earlier_notes(&merged, id));
        }
    }

    /// The union is what turns a history round, and an entry only one file
    /// holds has not been through it.
    #[test]
    fn an_entry_only_one_file_holds_keeps_the_order_of_its_versions() {
        let base = Database::new();
        let mut other = base.clone();
        let id = add(&mut other, "GitHub", "secret");
        let other = with_versions(&other, id, &[(1, "a"), (1, "b"), (2, "c"), (3, "d")]);
        for (local, remote) in [(&base, &other), (&other, &base)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(earlier_notes(&merged, id), ["a", "b", "c", "d"]);
        }
    }

    /// `with_versions`, with this as what the entry holds now.
    fn with_versions_and(
        base: &Database,
        id: EntryId,
        versions: &[Version],
        now: Version,
    ) -> Database {
        let mut db = with_versions(base, id, versions);
        let mut entry = db.entry_mut(id).expect("entry");
        entry.set_unprotected(fields::NOTES, now.1);
        entry.times.last_modification = Some(Times::epoch() + chrono::TimeDelta::seconds(now.0));
        db
    }

    /// Versions of one second keep the order both files have them in, and what
    /// was replaced last on either side stands behind what that side had
    /// before, whatever the clocks said.
    #[test]
    fn a_merge_keeps_the_order_both_files_agree_on() {
        type Held = (&'static [Version], Version);
        let cases: [(&str, Held, Held, &[&str]); 5] = [
            (
                "one file has more of a second",
                (&[(1, "a")], (2, "b")),
                (&[(1, "a"), (2, "b"), (2, "c")], (4, "d")),
                &["a", "b", "c"],
            ),
            (
                "one second after what was replaced",
                (&[], (2, "a")),
                (&[(3, "b"), (3, "c")], (4, "d")),
                &["a", "b", "c"],
            ),
            (
                "a clock set back",
                (&[(9, "a"), (5, "b")], (6, "c")),
                (&[(9, "a")], (5, "b")),
                &["a", "b"],
            ),
            (
                "a clock ahead on one side",
                (&[(1, "a"), (90, "b"), (3, "c")], (8, "f")),
                (&[(1, "a"), (4, "d")], (5, "e")),
                &["a", "b", "c", "d", "e"],
            ),
            (
                "a version without a time",
                (&[(1, "a"), (0, "b"), (3, "c")], (8, "f")),
                (&[(1, "a"), (2, "d")], (5, "e")),
                &["a", "d", "b", "c", "e"],
            ),
        ];
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        for (case, ours, theirs, together) in cases {
            let ours = with_versions_and(&base, id, ours.0, ours.1);
            let theirs = with_versions_and(&base, id, theirs.0, theirs.1);
            for (local, remote) in [(&ours, &theirs), (&theirs, &ours)] {
                let merged = merged_with(local, remote, Side::Local);
                assert_eq!(earlier_notes(&merged, id), together, "{case}");
            }
        }
    }

    /// Without a time a version gets the epoch in the merge. It is the same
    /// version still, both devices end with the same one, and neither is
    /// written again after that.
    #[test]
    fn a_version_without_a_time_is_kept_once() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let ours = with_versions_and(&base, id, &[(1, "a"), (0, "b"), (2, "c")], (3, "d"));
        let mut without = ours.clone();
        let mut entry = without.entry_mut(id).expect("entry");
        let mut versions = entry
            .history
            .as_ref()
            .expect("history")
            .get_entries()
            .clone();
        versions[1].times.last_modification = None;
        let mut history = History::default();
        for version in versions.into_iter().rev() {
            history.add_entry(version);
        }
        entry.history = Some(history);
        for (local, remote) in [(&ours, &without), (&without, &ours)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(earlier_notes(&merged, id), ["a", "b", "c"]);
            assert!(merged == ours);
            for again in [&ours, &without] {
                assert!(merged_with(&merged, again, Side::Local) == ours);
            }
        }
    }

    /// The number of an attachment and the id of a picture count in their own
    /// file only. The version that loses has to come across with what it
    /// holds, not with what the other file has under that number.
    #[test]
    fn the_version_that_loses_keeps_its_attachment_and_picture() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let holding = |what: &str, second: i64| {
            let mut db = with_versions_and(&base, id, &[], (second, "same"));
            let mut entry = db.entry_mut(id).expect("entry");
            let bytes = what.as_bytes().to_vec();
            entry.add_attachment(format!("{what}.txt"), Value::unprotected(bytes.clone()));
            entry.set_icon_custom_new(bytes);
            db
        };
        for (second, decided_by) in [(5, "somebody"), (6, "the time")] {
            let (ours, theirs) = (holding("ours", second), holding("theirs", 5));
            for (local, remote, lost) in [(&ours, &theirs, "theirs"), (&theirs, &ours, "ours")] {
                // By time ours wins, so there only one direction decides.
                let lost = if second == 6 { "theirs" } else { lost };
                let merged = merged_with(local, remote, Side::Local);
                let entry = merged.entry(id).expect("entry");
                let version = entry.historical(0).expect("the version that lost");
                let file = version.attachment_by_name(&format!("{lost}.txt"));
                let case = format!("{lost} lost, decided by {decided_by}");
                assert_eq!(file.expect(&case).data.get(), lost.as_bytes(), "{case}");
                assert_eq!(version.custom_icon().expect(&case).data, lost.as_bytes());
                assert!(entry.historical(1).is_none(), "{case}");
            }
        }
    }

    /// The entry is changed on one device and deleted later on the other. The
    /// deletion counts, and the entry in the bin has the change, whichever
    /// device merges.
    #[test]
    fn a_change_comes_along_into_the_bin() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let bin = base.root_mut().add_group().id();
        base.meta.recyclebin_uuid = Some(bin.uuid());
        let changed = with_versions_and(&base, id, &[(1, "a")], (2, "b"));
        let mut deleted = with_versions_and(&base, id, &[(1, "a")], (3, "a"));
        let mut entry = deleted.entry_mut(id).expect("entry");
        entry.move_to(bin).expect("moves");
        entry.times.location_changed = Some(Times::now() + chrono::TimeDelta::seconds(5));
        for (local, remote) in [(&changed, &deleted), (&deleted, &changed)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(earlier_notes(&merged, id), ["a", "a"]);
            let entry = merged.entry(id).expect("entry");
            assert_eq!(entry.get(fields::NOTES), Some("b"));
            assert_eq!(entry.parent().id(), bin);
        }
    }

    /// One device changes the entry, the other had moved it a little earlier.
    /// The merge takes the content from one and the group from the other, and
    /// has to go through again when its upload failed.
    #[test]
    fn a_merge_with_the_group_from_here_and_the_content_from_there_can_be_repeated() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let at = |second| Some(Times::epoch() + chrono::TimeDelta::seconds(second));
        let mut changed = with_versions_and(&base, id, &[(1, "a")], (5, "b"));
        changed.entry_mut(id).expect("entry").times.location_changed = at(1);
        let mut moved = with_versions_and(&base, id, &[(1, "a")], (3, "a"));
        // A group the other file does not have yet.
        let group = moved.root_mut().add_group().id();
        let mut entry = moved.entry_mut(id).expect("entry");
        entry.move_to(group).expect("moves");
        entry.times.location_changed = at(3);

        let merged = merged_with(&moved, &changed, Side::Local);
        for (local, remote) in [(&merged, &changed), (&changed, &merged)] {
            let again = merged_with(local, remote, Side::Local);
            assert_eq!(again.entry(id).expect("entry").parent().id(), group);
            assert_eq!(current_notes(&again, id), "b");
            assert_eq!(earlier_notes(&again, id), earlier_notes(&merged, id));
        }
    }

    /// Some programs move an entry without a new modification time. The entry
    /// ends where it was moved last, on both devices and however often they
    /// meet, also when it has no time or one that says as little.
    #[test]
    fn the_later_move_decides_whichever_copy_it_was_made_in() {
        let at = |second| Some(Times::epoch() + chrono::TimeDelta::seconds(second));
        let times = [(at(5), at(5)), (at(0), at(0)), (None, None)];
        for (here, there) in times.into_iter().chain([(None, at(0)), (at(0), None)]) {
            for target in [0, 1] {
                let mut base = Database::new();
                let id = add(&mut base, "GitHub", "secret");
                let groups = with_a_bin(&mut base);
                let root = base.root().id();
                let mut stayed = with_versions_and(&base, id, &[(1, "a")], (5, "b"));
                let mut entry = stayed.entry_mut(id).expect("entry");
                entry.previous_parent_group = Some(groups[1 - target]);
                entry.times.last_modification = here;
                entry.times.location_changed = at(2);
                let mut moved = stayed.clone();
                let mut entry = moved.entry_mut(id).expect("entry");
                entry.previous_parent_group = Some(root);
                entry.move_to(groups[target]).expect("moves");
                entry.times.last_modification = there;
                entry.times.location_changed = at(7);
                for (local, remote) in [(&stayed, &moved), (&moved, &stayed)] {
                    let case = format!("{here:?} {there:?}");
                    assert!(!diff(local, remote).needs_a_decision());
                    let merged = merged_with(local, remote, Side::Local);
                    for other in [&merged, &stayed, &moved] {
                        let again = merged_with(&merged, other, Side::Local);
                        let entry = again.entry(id).expect("entry");
                        assert_eq!(entry.parent().id(), groups[target], "{case}");
                        assert_eq!(entry.previous_parent_group, Some(root), "{case}");
                        let time = entry.times.last_modification;
                        assert!(time == here || time == there, "{case}: {time:?}");
                        assert_eq!(earlier_notes(&again, id), ["a"], "{case}");
                    }
                }
            }
        }
    }

    /// A copied entry has the same file under a second number. The merge keeps
    /// one of the two, and an entry nobody touched, with its earlier versions,
    /// has to name that one.
    #[test]
    fn a_copied_file_stays_with_every_version_through_a_merge() {
        let mut base = Database::new();
        let ids = ["GitHub", "GitHub copy"].map(|title| add(&mut base, title, "secret"));
        for id in ids {
            let mut entry = base.entry_mut(id).expect("entry");
            entry.add_attachment("scan.pdf", Value::unprotected(b"the file".to_vec()));
            history::archive(&mut entry);
            entry.set_unprotected(fields::NOTES, "later");
        }
        for changed in ids {
            let mut other = base.clone();
            let mut entry = other.entry_mut(changed).expect("entry");
            history::archive(&mut entry);
            entry.set_unprotected(fields::NOTES, "changed");
            entry.times.last_modification = Some(Times::now() + chrono::TimeDelta::seconds(5));
            for (local, remote) in [(&base, &other), (&other, &base)] {
                let merged = merged_with(local, remote, Side::Local);
                assert_eq!(merged.num_attachments(), 1);
                let mut held = 0;
                for id in ids {
                    let entry = merged.entry(id).expect("entry");
                    let earlier = (0..).map_while(|at| entry.historical(at));
                    let scans = earlier.map(|version| {
                        let scan = version.attachment_by_name("scan.pdf").expect("its file");
                        scan.data.get().clone()
                    });
                    for scan in scans.collect::<Vec<_>>() {
                        assert_eq!(scan, b"the file");
                        held += 1;
                    }
                    let scan = entry.attachment_by_name("scan.pdf").expect("its file");
                    assert_eq!(scan.data.get(), b"the file");
                }
                assert_eq!(held, 3);
            }
        }
    }

    /// Old files can lack the time of a move. Nobody can tell then which one
    /// was later, so somebody is asked, and the entry goes where they say.
    /// It is still one version.
    #[test]
    fn a_move_without_a_time_goes_where_somebody_says() {
        let at = |second| Some(Times::epoch() + chrono::TimeDelta::seconds(second));
        for (moved_at, stayed_at) in [(at(7), None), (None, at(2)), (None, None)] {
            let mut base = Database::new();
            let id = add(&mut base, "GitHub", "secret");
            let group = base.root_mut().add_group().id();
            let mut stayed = with_versions_and(&base, id, &[(1, "a")], (5, "b"));
            let mut moved = stayed.clone();
            let mut entry = moved.entry_mut(id).expect("entry");
            entry.move_to(group).expect("moves");
            entry.times.location_changed = moved_at;
            let mut entry = stayed.entry_mut(id).expect("entry");
            entry.times.location_changed = stayed_at;
            for (local, remote) in [(&stayed, &moved), (&moved, &stayed)] {
                assert!(diff(local, remote).needs_a_decision());
                for (side, picked) in [(Side::Local, local), (Side::Remote, remote)] {
                    let merged = merged_with(local, remote, side);
                    let place = |db: &Database| db.entry(id).expect("entry").parent().id();
                    assert_eq!(place(&merged), place(picked), "{moved_at:?} {stayed_at:?}");
                    assert_eq!(earlier_notes(&merged, id), ["a"]);
                }
            }
        }
    }

    /// Two groups to move between, one of them the Recycle Bin.
    fn with_a_bin(db: &mut Database) -> [GroupId; 2] {
        let [bin, other] = [(); 2].map(|()| db.root_mut().add_group().id());
        db.meta.recyclebin_enabled = Some(true);
        db.meta.recyclebin_uuid = Some(bin.uuid());
        [bin, other]
    }

    /// A merge replaces a version without asking where the report leaves out
    /// the entry, because it is in the Recycle Bin, or the difference. That
    /// version is an earlier one then, also when a time is missing. The fork
    /// takes such a time for now on our side and for the beginning on theirs.
    #[test]
    fn what_a_merge_replaces_without_asking_is_kept() {
        let at = |second| Some(Times::epoch() + chrono::TimeDelta::seconds(second));
        let ahead = Some(Times::now() + chrono::TimeDelta::minutes(5));
        for (ours, theirs) in [
            (None, at(1)),
            (at(1), None),
            (None, None),
            (None, ahead),
            (at(1), at(2)),
            (at(2), at(1)),
        ] {
            for binned in [false, true] {
                let mut base = Database::new();
                let id = add(&mut base, "GitHub", "secret");
                let groups = with_a_bin(&mut base);
                if binned {
                    let mut entry = base.entry_mut(id).expect("entry");
                    entry.move_to(groups[0]).expect("moves");
                }
                let mut sides = [base.clone(), base];
                for (n, time) in [ours, theirs].into_iter().enumerate() {
                    let mut entry = sides[n].entry_mut(id).expect("entry");
                    entry.times.last_modification = time;
                    entry.times.expires = Some(true);
                    entry.times.expiry = at(1_000 + n as i64);
                    entry.previous_parent_group = Some(groups[n]);
                }
                let merged = merged_with(&sides[0], &sides[1], Side::Local);
                let entry = merged.entry(id).expect("entry");
                let earlier = entry.history.as_ref().expect("a history").get_entries();
                let mut held: Vec<_> = earlier
                    .iter()
                    .chain([&*entry])
                    .map(|version| in_force_expiry(&version.times))
                    .collect();
                held.sort();
                let case = format!("{ours:?} {theirs:?} in the bin: {binned}");
                assert_eq!(held, [at(1_000), at(1_001)], "{case}");
            }
        }
    }

    /// An entry that was moved here and changed there in the same second. In
    /// the Recycle Bin nobody is asked about it, and neither version is gone.
    /// The library alone refuses to merge them.
    #[test]
    fn a_tie_in_the_bin_keeps_both_versions() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let [bin, _] = with_a_bin(&mut base);
        let mut moved = with_versions_and(&base, id, &[(1, "a")], (5, "b"));
        let mut entry = moved.entry_mut(id).expect("entry");
        entry.move_to(bin).expect("moves");
        entry.times.location_changed = Some(Times::now() + chrono::TimeDelta::seconds(5));
        let changed = with_versions_and(&base, id, &[(1, "a")], (5, "c"));
        for (local, remote) in [(&moved, &changed), (&changed, &moved)] {
            assert!(matches!(
                local.clone().merge(remote),
                Err(keepass::db::MergeError::EntryModificationTimeNotUpdated(_))
            ));
            let merged = merged_with(local, remote, Side::Local);
            let entry = merged.entry(id).expect("entry");
            assert_eq!(entry.parent().id(), bin);
            let mut notes = earlier_notes(&merged, id);
            notes.extend(entry.get(fields::NOTES).map(str::to_string));
            notes.sort();
            assert_eq!(notes, ["a", "b", "c"]);
        }
    }

    /// Two devices drop the same versions and keep the same order, also when
    /// one of them has dropped some before, holds second copies from an
    /// earlier merge, or has had another limit.
    #[test]
    fn both_devices_keep_one_order_where_the_limit_drops_versions() {
        let copies = [(2, "b"), (2, "b"), (2, "b")];
        let versions = [(1, "a"), (2, "b"), (3, "c")];
        let mut cases = vec![(&copies[..], &versions[..], [3, 3], vec!["b", "c", "d"])];
        let in_one_second = [[(2, "b"), (2, "c")], [(2, "c"), (2, "b")]];
        let more = [
            [(1, "a"), (2, "c"), (2, "b")],
            [(1, "a"), (2, "b"), (2, "c")],
        ];
        for (held, more) in in_one_second.iter().zip(&more) {
            for limits in [[2, 2], [2, 3]] {
                cases.push((&held[..], &more[..], limits, vec![]));
            }
        }
        for (here, there, limits, expected) in cases {
            let mut base = Database::new();
            let id = add(&mut base, "GitHub", "secret");
            let current = if expected.is_empty() {
                (9, "now")
            } else {
                (4, "d")
            };
            let mut ours = with_versions_and(&base, id, here, (9, "now"));
            let mut theirs = with_versions_and(&base, id, there, current);
            for (db, limit, changed) in [(&mut ours, limits[0], 2), (&mut theirs, limits[1], 1)] {
                db.meta.history_max_items = Some(limit);
                db.meta.settings_changed =
                    Some(Times::epoch() + chrono::TimeDelta::seconds(changed));
            }
            let [here, there] = [(&ours, &theirs), (&theirs, &ours)]
                .map(|(local, remote)| merged_with(local, remote, Side::Local));
            let order = earlier_notes(&here, id);
            assert_eq!(order, earlier_notes(&there, id), "{limits:?}");
            assert!(expected.is_empty() || order == expected, "{order:?}");
            for other in [&there, &ours, &theirs] {
                let again = merged_with(&here, other, Side::Local);
                assert_eq!(earlier_notes(&again, id), order, "{limits:?}");
            }
        }
    }

    /// The limit can leave a version dated ahead in front. The next device
    /// reads that list in another order, and the next change here has to drop
    /// the same version as one there.
    #[test]
    fn a_merge_leaves_the_order_the_next_device_reads() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        base.meta.history_max_items = Some(3);
        let versions = [(1, "a"), (90, "ahead"), (4, "b"), (8, "c")];
        let ours = with_versions_and(&base, id, &versions[..3], (91, "now"));
        let theirs = with_versions_and(&base, id, &versions, (91, "now"));
        for (local, remote) in [(&ours, &theirs), (&theirs, &ours)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(earlier_notes(&merged, id), ["b", "c", "ahead"]);
            assert!(reopened(&merged) == merged);
        }
    }

    /// The limit drops from the front, so a list 0.9.5 wrote has to be put
    /// right before it does, whoever read the file.
    #[test]
    fn a_list_the_wrong_way_round_keeps_its_newest_versions_in_a_merge() {
        let mut empty = Database::new();
        empty.meta.history_max_items = Some(2);
        let mut base = empty.clone();
        let id = add(&mut base, "GitHub", "secret");
        let reversed = [(3, "c"), (2, "b"), (1, "a")];
        let there = with_versions_and(&base, id, &reversed, (4, "now"));
        let here = with_versions_and(&base, id, &[(1, "a"), (2, "b")], (4, "now"));
        for (local, remote) in [(&empty, &there), (&here, &there), (&there, &here)] {
            let merged = merged_with(local, remote, Side::Local);
            assert_eq!(earlier_notes(&merged, id), ["b", "c"]);
        }
    }

    /// Two lists can read alike and still hold different versions, because the
    /// picture or the attachment behind a number is another one in each file.
    #[test]
    fn versions_with_different_pictures_under_one_id_are_both_kept() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let picture = {
            let mut root = base.root_mut();
            let mut other = root.add_entry();
            other.set_icon_custom_new(vec![1]).id()
        };
        let mut entry = base.entry_mut(id).expect("entry");
        entry.set_icon_custom(picture).expect("the picture is here");
        let mut ours = with_versions(&base, id, &[(1, "a")]);
        ours.entry_mut(id).expect("entry").set_icon_none();
        let mut theirs = ours.clone();
        theirs.custom_icon_mut(picture).expect("picture").data = vec![2];
        let report = diff(&ours, &theirs);
        assert!(report.local_history_ahead && report.remote_history_ahead);
        let mut seen = Vec::new();
        for (local, remote) in [(&ours, &theirs), (&theirs, &ours)] {
            let merged = merged_with(local, remote, Side::Local);
            let entry = merged.entry(id).expect("entry");
            let pictures = (0..).map_while(|at| entry.historical(at));
            let pictures: Vec<Vec<u8>> = pictures
                .map(|version| version.custom_icon().expect("a picture").data.clone())
                .collect();
            assert_eq!(pictures.len(), 2, "{pictures:?}");
            assert_ne!(pictures[0], pictures[1]);
            seen.push(pictures);
        }
        assert_eq!(seen[0], seen[1], "the same order from both sides");
    }

    /// Two devices and the file they share, with clocks that run apart, jump
    /// or say nothing, several changes in a second, moves, conflicts somebody decides
    /// and lists in a different order. Whoever merges, the history is the
    /// same, and after a few turns nobody writes again.
    #[test]
    fn devices_that_merge_the_same_files_end_with_the_same_history() {
        const ROUNDS: u64 = 75;
        // xorshift: the same run every time.
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = move |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        let start = Times::now() - chrono::TimeDelta::days(1);
        for round in 0..ROUNDS {
            let mut base = Database::new();
            let id = add(&mut base, "GitHub", "secret");
            let mut entry = base.entry_mut(id).expect("entry");
            entry.times.last_modification = Some(start);
            entry.times.location_changed = Some(start);
            let group = base.root_mut().add_group().id();
            base.meta.history_max_items = Some([-1, 3, 6][random(3) as usize]);
            base.meta.settings_changed = Some(start);
            let mut devices = [base.clone(), base.clone()];
            // One of them has not heard of a new limit yet.
            if random(4) == 0 {
                let meta = &mut devices[1].meta;
                meta.history_max_items = Some([-1, 3, 6][random(3) as usize]);
                meta.settings_changed = Some(start - chrono::TimeDelta::seconds(1));
            }
            let unlimited = devices
                .iter()
                .all(|db| db.meta.history_max_items == Some(-1));
            let mut shared = base;
            let mut second = 0;
            let mut made = 0;
            let mut far_off = false;
            for _ in 0..4 + random(12) {
                let device = random(2) as usize;
                if random(5) == 0 {
                    devices[device] = by_the_smaller_notes(&devices[device], &shared, id);
                    shared = devices[device].clone();
                    continue;
                }
                second += random(3) as i64;
                let skew: i64 = [0, 0, 0, 2, -3, 90_000, -90_000][random(7) as usize];
                far_off |= skew.abs() > 3;
                let at = start + chrono::TimeDelta::seconds(second + skew);
                let root = devices[device].root().id();
                let mut entry = devices[device].entry_mut(id).expect("entry");
                let elsewhere = if entry.as_ref().parent().id() == root {
                    group
                } else {
                    root
                };
                // Some programs move an entry without a new modification time.
                if random(8) == 0 {
                    entry.move_to(elsewhere).expect("moves");
                    entry.times.location_changed = Some(at);
                    continue;
                }
                history::archive(&mut entry);
                made += 1;
                entry.set_unprotected(fields::NOTES, format!("{made}"));
                // Some programs write no time.
                entry.times.last_modification = (random(8) > 0).then_some(at);
                match random(8) {
                    0 | 1 => {
                        entry.move_to(elsewhere).expect("moves");
                        entry.times.location_changed = Some(at);
                    }
                    // Up to 0.9.5 a merge turned the list round.
                    2 => {
                        let mut history = History::default();
                        for version in entry.history.take().expect("history").get_entries() {
                            history.add_entry(version.clone());
                        }
                        entry.history = Some(history);
                        far_off = true;
                        history::put_in_order(&mut devices[device]);
                    }
                    _ => {}
                }
            }

            let [a, b] = &devices;
            let (ab, ba) = (
                by_the_smaller_notes(a, b, id),
                by_the_smaller_notes(b, a, id),
            );
            let versions = versions_once(&ab, id);
            assert_eq!(versions, versions_once(&ba, id), "round {round}");
            let held = earlier_notes(&ab, id).len() as isize;
            let limit = ab.meta.history_max_items.expect("a limit");
            assert!(limit < 0 || held <= limit, "round {round}: {held}");
            if unlimited {
                let now = current_notes(&ab, id);
                for db in [a, b] {
                    for note in earlier_notes(db, id).iter().chain([&current_notes(db, id)]) {
                        let kept = versions.iter().any(|version| version.0 == *note);
                        assert!(kept || *note == now, "round {round}: {note} is lost");
                    }
                }
            }
            // Merged again it stays, also with the files it came from.
            let again = [(&ab, &ba), (&ab, a), (&ab, b), (a, &ab), (b, &ab)];
            let stays = again.iter().all(|(local, remote)| {
                versions == versions_once(&by_the_smaller_notes(local, remote, id), id)
            });
            // It can move once more with a limit, because no file says what it
            // once dropped, or where a time or a list was far off.
            assert!(stays || !unlimited || far_off, "round {round}, again");

            sync_until_nobody_writes(&mut devices, &mut shared, id, &format!("round {round}"));
            // With a limit they can differ by a version the other copy may
            // have dropped. The report does not ask for an upload for that.
            let place = |db: &Database| db.entry(id).expect("entry").parent().id();
            assert_eq!(place(&devices[0]), place(&devices[1]), "round {round}");
            let [a, b] = devices.map(|db| versions_once(&db, id));
            assert!(a == b || !unlimited, "round {round}: {a:?} {b:?}");
        }
    }

    /// Both devices sync with the file they share, in turn: one saves when the
    /// merge changed something, and uploads when it has something to give.
    fn sync_until_nobody_writes(
        devices: &mut [Database; 2],
        shared: &mut Database,
        id: EntryId,
        case: &str,
    ) {
        for _ in 0..5 {
            let mut wrote = false;
            for device in devices.iter_mut() {
                let report = diff(device, shared);
                let merged = by_the_smaller_notes(device, shared, id);
                let upload = report.has_local_contribution() || report.needs_a_decision();
                wrote |= upload || merged != *device;
                *device = merged;
                if upload {
                    *shared = device.clone();
                    // As the next device reads it.
                    history::put_in_order(shared);
                }
            }
            if !wrote {
                return;
            }
        }
        panic!("{case}: written again and again");
    }

    /// The limit can leave a version dated ahead in front. The file is read in
    /// another order then, and two devices that went by their own order pushed
    /// each other's versions out at every sync.
    #[test]
    fn devices_with_a_version_dated_ahead_in_front_come_to_rest() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        base.meta.history_max_items = Some(3);
        let now = (91, "now");
        let mut devices = [
            with_versions_and(&base, id, &[(90, "ahead"), (4, "a"), (8, "c")], now),
            with_versions_and(&base, id, &[(90, "ahead"), (5, "b"), (8, "d")], now),
        ];
        let mut shared = reopened(&devices[1]);
        sync_until_nobody_writes(&mut devices, &mut shared, id, "one dated ahead");
        for db in [&devices[0], &devices[1], &shared] {
            assert_eq!(earlier_notes(db, id).len(), 3);
            assert_eq!(earlier_notes(db, id), earlier_notes(&shared, id));
        }
    }

    /// The earlier versions, each by its notes and time at the last place it
    /// has. One stands in the list twice when a merge went back to it because
    /// of its time and somebody changed the entry again.
    fn versions_once(db: &Database, id: EntryId) -> Vec<(String, Option<NaiveDateTime>)> {
        let entry = db.entry(id).expect("entry");
        let mut versions = Vec::new();
        for version in entry.history.as_ref().expect("a history").get_entries() {
            let notes = version.get(fields::NOTES).unwrap_or_default().to_string();
            // A merge writes the epoch for a time that is missing.
            let time = version.times.last_modification;
            let version = (notes, time.filter(|time| *time != Times::epoch()));
            versions.retain(|held| *held != version);
            versions.push(version);
        }
        versions
    }

    fn current_notes(db: &Database, id: EntryId) -> String {
        let entry = db.entry(id).expect("entry");
        entry.get(fields::NOTES).unwrap_or_default().to_string()
    }

    /// Two people asked about the same conflict give the same answer.
    fn by_the_smaller_notes(local: &Database, remote: &Database, id: EntryId) -> Database {
        // The same choice whichever of them does the merge.
        let choice = |db: &Database| {
            let folder = db.entry(id).expect("entry").parent().id().uuid();
            (current_notes(db, id), folder)
        };
        let ours = choice(local) <= choice(remote);
        merged_with(local, remote, if ours { Side::Local } else { Side::Remote })
    }

    /// Two versions of one second that differ in anything are two versions,
    /// also in what the report about a merge leaves out.
    #[test]
    fn versions_of_one_second_that_differ_are_both_kept() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "secret");
        let ours = with_versions(&base, id, &[(1, "a")]);
        type Change = fn(&mut Entry, GroupId);
        let differ: [(&str, Change); 4] = [
            ("a field", |entry, _| {
                entry.set_protected(fields::PASSWORD, "other")
            }),
            ("a tag", |entry, _| entry.tags.push("work".into())),
            ("a marker", |entry, _| {
                let item = CustomDataItem {
                    value: Some(CustomDataValue::String("sap".into())),
                    last_modification_time: None,
                };
                entry.custom_data.insert("FerrisPass.Any".into(), item);
            }),
            ("the former group", |entry, group| {
                entry.previous_parent_group = Some(group)
            }),
        ];
        for (what, change) in differ {
            let mut theirs = ours.clone();
            let mut entry = theirs.entry_mut(id).expect("entry");
            let mut version = entry.history.as_ref().expect("history").get_entries()[0].clone();
            change(&mut version, base.root().id());
            let mut history = History::default();
            history.add_entry(version);
            entry.history = Some(history);
            for (local, remote) in [(&ours, &theirs), (&theirs, &ours)] {
                let merged = merged_with(local, remote, Side::Local);
                assert_eq!(earlier_notes(&merged, id), ["a", "a"], "{what}");
            }
        }
    }

    /// Two devices change the password of one entry in the same second. Whoever
    /// is asked loses neither: the one that is not taken is an earlier version
    /// on both devices, and nobody is asked twice.
    #[test]
    fn what_loses_against_a_change_of_the_same_second_is_an_earlier_version() {
        let mut base = Database::new();
        let id = add(&mut base, "GitHub", "the first one");
        let [now, before] = [0, 60].map(|ago| Times::now() - chrono::TimeDelta::seconds(ago));
        base.entry_mut(id).expect("entry").times.last_modification = Some(before);
        let changed = |password: &str| {
            let mut changed = base.clone();
            let mut entry = changed.entry_mut(id).expect("entry");
            history::archive(&mut entry);
            entry.set_protected(fields::PASSWORD, password);
            entry.times.last_modification = Some(now);
            changed
        };
        let (ours, theirs) = (changed("ours"), changed("theirs"));
        for (side, kept, lost) in [
            (Side::Local, "ours", "theirs"),
            (Side::Remote, "theirs", "ours"),
        ] {
            assert_eq!(diff(&ours, &theirs).conflicts.len(), 1, "somebody is asked");
            let merged = merged_with(&ours, &theirs, side);
            let entry = merged.entry(id).expect("entry");
            assert_eq!(entry.get(fields::PASSWORD), Some(kept));
            assert_eq!(earlier_passwords(&merged, id), ["the first one", lost]);
            assert!(!diff(&theirs, &merged).needs_a_decision());
            let there = merged_with(&theirs, &merged, Side::Local);
            assert_eq!(earlier_passwords(&there, id), ["the first one", lost]);
        }
    }

    #[test]
    fn ordering_is_deterministic_alphabetical_by_title() {
        let local = Database::new();
        let mut remote = fork(&local);
        // Add in non-alphabetical order on remote
        add(&mut remote, "Zebra", "z");
        add(&mut remote, "Alpha", "a");
        add(&mut remote, "Mango", "m");

        let report = diff(&local, &remote);
        let titles: Vec<&str> = report
            .remote_only
            .iter()
            .map(|v| v.title.as_str())
            .collect();
        assert_eq!(titles, vec!["Alpha", "Mango", "Zebra"]);

        for title in ["Router 10", "Router 9", "router 11"] {
            add(&mut remote, title, "r");
        }
        let report = diff(&local, &remote);
        let titles = report.remote_only.iter().map(|view| view.title.as_str());
        let counted = ["Alpha", "Mango", "Router 9", "Router 10", "router 11"];
        assert!(titles.eq(counted.into_iter().chain(["Zebra"])));
    }
}
