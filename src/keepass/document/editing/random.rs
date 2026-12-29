//! Anything can happen between two tries of one edit, in any order. So this
//! does it at random, with two editors that can hold the same entry, and with
//! a file that is written later than the vault. Three things are checked after
//! each step:
//!
//! - The vault keeps of an entry with an unsaved edit what it would be without
//!   the edit. Here a second vault is that: everything happens to it except the
//!   edits that no file has.
//! - Whatever somebody has typed is in the vault, or an editor still has it and
//!   counts it as a change, or somebody has let go of it: typed something else
//!   there, given it up, answered a question.
//! - What is said to be in the file is there, what is said to wait for it is in
//!   the vault, and a number the vault gives a state never stands for two.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use chrono::NaiveDateTime;
use keepass::Database;
use keepass::db::{Entry, EntryRef, Icon, Times};
use zeroize::Zeroizing;

use super::tests::{another_database, picks};
use super::*;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::document::clock::{self, stopped::Clock};
use crate::keepass::document::{DecodedDatabase, EntryField, find_group_id, history_cap};
use crate::keepass::merge::question::Thing;
use crate::keepass::merge::{self, Side};
use crate::keepass::{BroughtBack, history};

const RUNS: u64 = 400;
const STEPS: usize = 50;

/// How many versions a vault keeps that is not roomy. So few that an edit
/// often pushes one out.
const FEW: isize = 4;

/// Always the same numbers for the same run.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    pub(super) fn one_in(&mut self, chances: usize) -> bool {
        self.below(chances) == 0
    }
}

/// Something that happens to a vault whoever edits the entry.
type Change = Rc<dyn Fn(&mut VaultDocument, &str)>;

/// An editor as the app has one: what it knows, and the form.
struct Editor {
    editing: Editing,
    form: EntryDraft,
    folder: String,
    /// Every text it has ever shown.
    has_shown: BTreeSet<String>,
    /// The other editor has saved since this one last read the entry.
    is_behind: bool,
}

impl Editor {
    fn new(editing: Editing, folder: &str) -> Self {
        let mut editor = Self {
            editing,
            form: a_draft(""),
            folder: folder.to_string(),
            has_shown: BTreeSet::new(),
            is_behind: false,
        };
        editor.show();
        editor
    }

    /// The form shows the vault after a save, and after giving up.
    fn show(&mut self) {
        self.is_behind = false;
        if let Some(entry) = self.editing.in_vault() {
            self.form = entry.fields().clone();
            self.folder = entry.group_id().to_string();
        }
        self.is_shown();
    }

    fn is_shown(&mut self) {
        let texts = [EntryField::Password, EntryField::Notes, portal()];
        let texts = texts.iter().filter_map(|field| text_of(&self.form, field));
        self.has_shown.extend(texts);
        self.has_shown
            .extend(files_and_tag(&self.form.files, &self.form.tags));
    }

    fn entry(&self) -> Option<&str> {
        self.editing.in_vault().map(OpenedEntry::entry_id)
    }

    fn has(&self, field: &EntryField, text: &str) -> bool {
        text_of(&self.form, field).as_deref() == Some(text)
    }

    /// Whether the editor says that the file has it.
    fn says_it_is_saved(&self, field: &EntryField, text: &str) -> bool {
        let in_file = self.editing.in_file();
        in_file.and_then(|entry| text_of(entry.fields(), field)) == Some(text.to_string())
    }
}

struct Typed {
    text: String,
    field: EntryField,
    by: usize,
    is_let_go: bool,
}

/// A save that has started and not ended.
struct Pending {
    generation: u64,
    database: Database,
    /// How much of what has happened is in it.
    has: usize,
    /// An edit in it was taken back since.
    is_taken_back: bool,
}

struct World {
    dice: Dice,
    vault: VaultDocument,
    /// The vault as it would be without the edits that are not in the file.
    plain: VaultDocument,
    file: VaultDocument,
    /// The copy another device has. It starts as the file was last written.
    remote: VaultDocument,
    folders: Vec<String>,
    /// Whether the disk is away most of the time, so that a lot happens to an
    /// edit until a file has it.
    is_away: bool,
    /// Whether no version is ever dropped because there are too many.
    is_roomy: bool,
    clock: Clock,
    /// Whether more happens than seconds go by, so that changes are dated
    /// ahead of the clock.
    is_fast: bool,
    editors: [Option<Editor>; 2],
    /// The entry everything happens to.
    entry: Option<String>,
    /// Counts the values, so that each is there once.
    values: usize,
    typed: Vec<Typed>,
    /// Passwords an editor saved into the open vault and that no file ever
    /// had.
    never_saved: Vec<String>,
    /// Those of versions that have stayed for somebody who has never seen them.
    have_stayed: BTreeSet<String>,
    /// Every text that was in the file at some time.
    saved: BTreeSet<String>,
    pending: Option<Pending>,
    /// What has happened since the state the file has, and when.
    since: Vec<(Change, String, NaiveDateTime)>,
    /// The vault without the edits, before the entry was deleted for good.
    before_it_went: Option<(String, Database)>,
    /// What an entry was without an edit before another device deleted it for
    /// good, and whether it was in the Trash then.
    gone_elsewhere: BTreeMap<String, (bool, EntryState)>,
    /// The unsaved edits there were since the file was written.
    edits: BTreeSet<u64>,
    folders_were_moved: bool,
    /// The entry had versions twice before anybody edited it.
    has_copies: bool,
    /// A merge has come in since the file was written. What stands without an
    /// edit can be theirs then, and as new as the edit.
    was_merged: bool,
    /// One of those has failed without the edit.
    has_failed: bool,
    /// Merges that came while an edit waited, and how many of them could not be
    /// made without the edit.
    merges: [usize; 2],
    /// Whether a list was full since the last save, so that a version can have
    /// gone.
    was_full: bool,
    /// The entries that have an open step in the file.
    steps_in_file: BTreeSet<String>,
    /// The file got an edit that was taken back while it was written.
    file_has_more: bool,
    /// What the vault was in each state, by its number.
    states: BTreeMap<u64, State>,
    done: Vec<String>,
    /// The files each entry had, together with its password.
    had_files: BTreeSet<(String, PasswordAndFiles)>,
}

type PasswordAndFiles = (String, Vec<(String, Vec<u8>)>);

fn password_and_files(entry: &EntryRef<'_>) -> PasswordAndFiles {
    let files = entry.named_attachments();
    let files = files.map(|(name, file)| (name.to_string(), file.data.get().clone()));
    let mut files: Vec<_> = files.collect();
    files.sort_unstable();
    let password = entry.get_password().unwrap_or_default();
    (password.to_string(), files)
}

fn document(database: Database) -> VaultDocument {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let mut document = VaultDocument::new(database, snapshot, "pw".into(), None);
    document.refresh_snapshot();
    document.note_in_file(document.generation());
    document
}

fn a_draft(password: &str) -> EntryDraft {
    EntryDraft {
        title: "Mail".into(),
        password: Zeroizing::new(password.into()),
        ..EntryDraft::default()
    }
}

fn portal() -> EntryField {
    EntryField::Extra("Portal".into())
}

fn text_of(draft: &EntryDraft, field: &EntryField) -> Option<String> {
    Some(draft.value(field)?.text.to_string())
}

/// The earlier versions, the newest one first.
pub(super) fn versions(history: &Option<History>) -> impl DoubleEndedIterator<Item = &Entry> {
    let history = history.iter();
    history.flat_map(|history| history.get_entries().iter().rev())
}

/// Puts a version behind the others, as the one the last change has replaced.
pub(super) fn add_version(history: &mut Option<History>, version: Entry) {
    let oldest_first = versions(history).rev().cloned();
    let with_it = oldest_first.chain([version]).collect();
    *history = Some(history::history_of(with_it));
}

fn passwords(document: &VaultDocument, entry: &str) -> Vec<String> {
    let id = document.entry_id(entry).expect("the entry");
    let entry = document.database.entry(id).expect("the entry");
    let earlier = versions(&entry.history);
    let password = |entry: &Entry| entry.get_password().unwrap_or_default().to_string();
    earlier.map(password).collect()
}

/// Every text an entry has or had.
fn texts(entry: &Entry) -> impl Iterator<Item = String> {
    let earlier = versions(&entry.history);
    let all = std::iter::once(entry).chain(earlier);
    all.flat_map(|entry| entry.fields.values().map(|value| value.get().clone()))
}

fn all_texts(database: &Database) -> BTreeSet<String> {
    let entries = database.iter_all_entries();
    let texts = entries.flat_map(|entry| texts(&entry).collect::<Vec<_>>());
    texts.collect()
}

/// One state of an entry, with its files by their contents: the number a file
/// has can differ between two vaults.
#[derive(Clone, PartialEq)]
pub(super) struct Look {
    written: Written,
    times: Times,
    /// With whether each is protected.
    files: BTreeMap<String, (bool, Vec<u8>)>,
    picture: Option<Vec<u8>>,
    icon: Option<usize>,
    /// What no editor shows.
    rest: String,
}

fn look(entry: &EntryRef<'_>) -> Look {
    let files = entry.named_attachments().map(|(name, file)| {
        let contents = (file.data.is_protected(), file.data.get().clone());
        (name.to_string(), contents)
    });
    let rest = (
        entry.custom_data.iter().collect::<BTreeMap<_, _>>(),
        entry.previous_parent_group,
        &entry.autotype,
        [&entry.foreground_color, &entry.background_color],
        &entry.override_url,
        entry.quality_check,
    );
    // The order of the tags says nothing.
    let mut written = Written::of(entry);
    written.tags.sort();
    Look {
        written,
        times: entry.times.clone(),
        files: files.collect(),
        picture: entry.custom_icon().map(|icon| icon.data.clone()),
        icon: standard_icon(entry),
        rest: format!("{rest:?}"),
    }
}

impl Look {
    /// The same without its times, which another vault can have a second
    /// later. The rest has times too.
    pub(super) fn without_times(mut self) -> Self {
        self.times = Times::default();
        self.rest.clear();
        self
    }

    pub(super) fn has_no_file(&self, name: &str) -> bool {
        !self.files.contains_key(name)
    }

    pub(super) fn has_file(&self, name: &str, contents: &[u8]) -> bool {
        self.files.get(name).is_some_and(|(_, it)| it == contents)
    }

    /// For the message of a test that wants the two to be the same.
    pub(super) fn differs_in(&self, other: &Self) -> Vec<&'static str> {
        let parts = [
            ("fields", self.written.fields == other.written.fields),
            ("tags", self.written.tags == other.written.tags),
            ("expiry", self.written.expiry == other.written.expiry),
            ("times", self.times == other.times),
            ("files", self.files == other.files),
            ("picture", self.picture == other.picture),
            ("icon", self.icon == other.icon),
            ("rest", self.rest == other.rest),
        ];
        let parts = parts.into_iter().filter(|(_, is_same)| !is_same);
        parts.map(|(name, _)| name).collect()
    }
}

/// Whether these are some of all, in the same order.
pub(super) fn are_among<T: PartialEq>(some: &[T], all: &[T]) -> bool {
    let mut all = all.iter();
    some.iter().all(|one| all.any(|other| other == one))
}

/// The entry as it is, and its earlier versions behind that, the last one
/// first.
pub(super) fn looks(document: &VaultDocument, entry: &str) -> Vec<Look> {
    let Some(id) = document.entry_id(entry) else {
        return Vec::new();
    };
    let entry = document.database.entry(id).expect("the entry");
    let mut looks = vec![look(&entry)];
    let earlier = (0..).map_while(|at| entry.historical(at));
    looks.extend(earlier.map(|version| look(&version)));
    looks[1..].reverse();
    looks
}

/// The folder of an entry, the one it was in before, and what [`looks`] says.
type EntryState = (GroupId, Option<GroupId>, Vec<Look>);

/// All that a file would have of a vault but for its settings.
#[derive(PartialEq)]
struct State {
    /// With the folder each is in and the one it was in before.
    entries: BTreeMap<String, EntryState>,
    folders: BTreeMap<String, (Option<GroupId>, Option<GroupId>, Times)>,
    deleted: BTreeMap<String, Option<chrono::NaiveDateTime>>,
}

impl State {
    /// Says what is different, and names no value.
    fn is(&self, plain: &Self) {
        let ids = |state: &Self| state.entries.keys().cloned().collect::<Vec<_>>();
        assert_eq!(ids(self), ids(plain), "the entries");
        for (id, (group, came_from, looks)) in &self.entries {
            let (its_group, it_came_from, its_looks) = &plain.entries[id];
            assert_eq!(group, its_group, "the folder");
            assert_eq!(came_from, it_came_from, "where it came from");
            assert_eq!(looks.len(), its_looks.len(), "how many versions");
            for (at, (look, its_look)) in looks.iter().zip(its_looks).enumerate() {
                assert_eq!(look.differs_in(its_look), [""; 0], "state {at}");
            }
        }
        assert!(self.folders == plain.folders, "the folders");
    }

    /// As a merge leaves the versions that are in the list twice: once, and each
    /// where its time says.
    fn with_versions_once(mut self) -> Self {
        for (_, _, looks) in self.entries.values_mut() {
            let mut once: Vec<Look> = Vec::new();
            for look in looks.drain(..) {
                if once.iter().skip(1).all(|it| *it != look) {
                    once.push(look);
                }
            }
            if let [_, versions @ ..] = &mut once[..] {
                versions.sort_by_key(|it| std::cmp::Reverse(it.times.last_modification));
            }
            *looks = once;
        }
        self
    }

    /// What one side protects is protected after a merge. An edit can have put
    /// the same file there again, which protects it, and a merge that leaves
    /// nothing else of the edit leaves that.
    fn without_the_protection_of_files(mut self) -> Self {
        let looks = self.entries.values_mut().flat_map(|(_, _, looks)| looks);
        for file in looks.flat_map(|look| look.files.values_mut()) {
            file.0 = false;
        }
        self
    }

    fn of(vault: &VaultDocument) -> Self {
        let entries = vault.database.iter_all_entries().map(|entry| {
            let id = entry.id().to_string();
            let before = entry.previous_parent_group;
            let looks = looks(vault, &id);
            (id, (entry.parent().id(), before, looks))
        });
        let folders = vault.database.iter_all_groups().map(|folder| {
            let parent = folder.parent().map(|parent| parent.id());
            let before = folder.previous_parent_group;
            (
                folder.id().to_string(),
                (parent, before, folder.times.clone()),
            )
        });
        let deleted = vault.database.deleted_objects.iter();
        Self {
            entries: entries.collect(),
            folders: folders.collect(),
            deleted: deleted.map(|(id, at)| (id.to_string(), *at)).collect(),
        }
    }
}

/// Gives the entry earlier versions, as many and in whatever order a file can
/// have them. There can be more than the vault keeps, and a merge up to 0.9.5
/// could leave a version in the list twice. Returns whether one is.
fn a_past(dice: &mut Dice, vault: &mut VaultDocument, entry: &str, clock: &Clock) -> bool {
    for number in 0..dice.below(6) {
        clock.goes_on(dice.below(3) as i64);
        let text = format!("older {number}");
        let which = dice.below(4);
        if which == 0 {
            let set = vault.set_entry_custom_icon(entry, text.into_bytes());
            set.expect("the entry");
            continue;
        }
        let changed = vault.change_entry(entry, |fields| match which {
            1 => fields.files.clear(),
            _ => fields.password = Zeroizing::new(text.clone()),
        });
        changed.expect("the entry");
    }
    let id = vault.entry_id(entry).expect("the entry");
    let mut entry = vault.database.entry_mut(id).expect("the entry");
    let mut all: Vec<Entry> = versions(&entry.history).rev().cloned().collect();
    // One without a time, or with the one a merge has given it instead. All that
    // an editor has to do to get the same entry once more is to set the tag.
    if dice.one_in(3) {
        let mut undated = Entry::clone(&entry);
        undated.history = None;
        undated.tags.push("a".into());
        undated.times.last_modification = dice.one_in(2).then(Times::epoch);
        all.insert(dice.below(all.len() + 1), undated);
    }
    if !all.is_empty() && dice.one_in(4) {
        let at = dice.below(all.len());
        all[at].times.last_modification = None;
    }
    if dice.one_in(8) {
        entry.times.last_modification = None;
    }
    let copies = if all.is_empty() { 0 } else { dice.below(4) };
    for _ in 0..copies {
        let version = all[dice.below(all.len())].clone();
        all.insert(dice.below(all.len() + 1), version);
    }
    entry.history = Some(history::history_of(all));
    copies > 0
}

fn names(held: &Held) -> Vec<&str> {
    held.files.iter().map(EntryFile::name).collect()
}

/// The same with another number for each file, as a merge can leave it.
pub(super) fn with_other_numbers(mut database: Database) -> Database {
    let mut root = database.root_mut();
    let mut other = root.add_entry();
    for number in 0..30u8 {
        let file = keepass::db::Value::unprotected(vec![number]);
        other.add_attachment(number.to_string(), file);
    }
    let other = other.id();
    let ids: Vec<_> = database
        .iter_all_entries()
        .map(|entry| entry.id())
        .collect();
    for id in ids.into_iter().filter(|id| *id != other) {
        let entry = database.entry(id).expect("the entry");
        let copy = |entry: &EntryRef<'_>| {
            let files = entry.named_attachments();
            let files = files.map(|(name, file)| (name.to_string(), file.data.clone()));
            (Entry::clone(entry), files.collect::<Vec<_>>())
        };
        let mut states = vec![copy(&entry)];
        let earlier = (0..).map_while(|at| entry.historical(at));
        let earlier: Vec<_> = earlier.map(|version| copy(&version)).collect();
        states.extend(earlier.into_iter().rev());
        let had_none = entry.history.is_none();
        let last = states.len() - 1;
        let mut entry = database.entry_mut(id).expect("the entry");
        entry.history = None;
        for (at, (state, files)) in states.into_iter().rev().enumerate() {
            let had = entry.as_ref();
            let had = had.named_attachments().map(|(name, _)| name.to_string());
            for name in had.collect::<Vec<_>>() {
                entry.remove_attachment_by_name(&name);
            }
            for (name, file) in files {
                entry.add_attachment(name, file);
            }
            match state.icon() {
                Some(Icon::Custom(icon)) => entry.set_icon_custom(*icon).expect("the icon"),
                Some(Icon::BuiltIn(icon)) => entry.set_icon_builtin(*icon),
                None => entry.set_icon_none(),
            }
            entry.fields = state.fields;
            entry.tags = state.tags;
            entry.times = state.times;
            entry.previous_parent_group = state.previous_parent_group;
            if at < last {
                history::append(&mut entry);
            }
        }
        if last == 0 && !had_none {
            entry.history = Some(keepass::db::History::default());
        }
    }
    database.entry_mut(other).expect("the entry").remove();
    // A file nobody has goes with a merge, and its number is free again.
    let mut used = Vec::new();
    for entry in database.iter_all_entries() {
        used.extend(entry.attachments().map(|file| file.id()));
        for version in (0..).map_while(|at| entry.historical(at)) {
            used.extend(version.attachments().map(|file| file.id()));
        }
    }
    let all = database.iter_all_attachments().map(|file| file.id());
    let unused: Vec<_> = all.filter(|id| !used.contains(id)).collect();
    for id in unused {
        database.attachment_mut(id).expect("the file").remove();
    }
    database
}

/// What an editor can have added to an entry besides texts: the contents of the
/// files, and the one tag it sets.
fn files_and_tag(files: &[EntryFile], tags: &[String]) -> Vec<String> {
    let contents = files
        .iter()
        .map(|file| String::from_utf8_lossy(file.value().get()).into_owned());
    let tag = tags.iter().filter(|tag| *tag == "a").cloned();
    contents.chain(tag).collect()
}

/// What an editor shows of an entry, part by part.
fn parts(entry: &OpenedEntry) -> BTreeMap<String, String> {
    let fields = entry.fields();
    let mut parts = BTreeMap::new();
    // A new entry has none in the file.
    if !entry.group_id().is_empty() {
        parts.insert("folder".to_string(), entry.group_id().to_string());
    }
    for field in [EntryField::Password, EntryField::Notes, portal()] {
        if let Some(text) = text_of(fields, &field).filter(|text| !text.is_empty()) {
            parts.insert(format!("{field:?}"), text);
        }
    }
    for file in &fields.files {
        let contents = format!("{:?}", file.value().get());
        parts.insert(format!("file {}", file.name()), contents);
    }
    if fields.tags.iter().any(|tag| tag == "a") {
        parts.insert("tag".into(), "a".into());
    }
    parts
}

/// What tells that two entries are the same for whoever looks at them.
pub(super) fn assert_same(one: &Held, other: &Held, what: &str) {
    let fields = |held: &Held| -> BTreeMap<String, (String, bool)> {
        let fields = held.written.fields.iter();
        let fields = fields.filter(|(_, value)| !value.get().is_empty());
        let parts = fields.map(|(key, value)| {
            let parts = (value.get().clone(), value.is_protected());
            (key.clone(), parts)
        });
        parts.collect()
    };
    assert_eq!(fields(one), fields(other), "{what}");
    let tags = |held: &Held| held.written.tags.iter().cloned().collect::<BTreeSet<_>>();
    assert_eq!(tags(one), tags(other), "{what}");
    assert_eq!(names(one), names(other), "{what}");
    assert_eq!(one.group, other.group, "{what}: the folder");
    // Where it goes when it leaves the Trash. Elsewhere nobody asks.
    if other.was_in_trash {
        assert_eq!(one.previous_group, other.previous_group, "{what}");
    }
}

/// A merge of a vault without an edit. What nobody was asked goes to the other
/// side and does not count as an answer, and one only counts for the entry as
/// it was `asked` about. `None` if no merge takes the two.
fn merged_without_a_question(
    vault: &VaultDocument,
    theirs: &Database,
    picks: &merge::Resolutions,
    asked: &BTreeMap<String, Held>,
) -> Option<DecodedDatabase> {
    let report = merge::diff(&vault.database, theirs);
    let mut answers = picks.answers(&report);
    for conflict in &report.conflicts {
        let id = &conflict.id;
        let is = vault.held(id).expect("the entry");
        let was_asked = asked.get(id).is_some_and(|asked| is.is_same_as(asked));
        if !was_asked || !picks.entries.contains_key(id) {
            let id = vault.entry_id(id).expect("the entry");
            answers.settle(Thing::Entry(id.uuid()), Side::Remote);
        }
    }
    let merged = merge::apply(&vault.database, theirs, &answers, &report);
    let merged = merged.ok()?;
    Some(DecodedDatabase::new(merged, vault.known_icons()))
}

impl World {
    fn new(run: u64) -> Self {
        let is_roomy = run % 4 < 2;
        let is_fast = run.is_multiple_of(3);
        let clock = Clock::stop();
        let mut dice = Dice(run);
        let mut vault = document(Database::new());
        vault.database.meta.history_max_items = Some(1000);
        let root = vault.database.root().id().to_string();
        let mut folders = vec![root.clone()];
        for name in ["North", "South", "West"] {
            folders.push(vault.create_group(&root, name).expect("a folder"));
        }
        let mut first = a_draft("the first one");
        let contents = Zeroizing::new(b"first".to_vec());
        first
            .files
            .push(EntryFile::new("first.txt", contents).expect("it is small"));
        let entry = vault.create_entry(&folders[1], &first);
        let entry = entry.expect("an entry");
        if run % 5 < 3 {
            // KeePass does not protect files.
            let id = vault.entry_id(&entry).expect("the entry");
            let mut entry = vault.database.entry_mut(id).expect("the entry");
            entry.remove_attachment_by_name("first.txt");
            let contents = keepass::db::Value::unprotected(b"first".to_vec());
            entry.add_attachment("first.txt", contents);
        }
        let bin = vault.create_entry(&root, &a_draft("in the Trash"));
        vault
            .delete_entry(&bin.expect("an entry"))
            .expect("it goes into the Trash");
        let has_copies = dice.one_in(2) && a_past(&mut dice, &mut vault, &entry, &clock);
        if !is_roomy {
            vault.database.meta.history_max_items = Some(FEW);
        }
        vault.refresh_snapshot();
        vault.note_in_file(vault.generation());
        let mut had_files = BTreeSet::new();
        for entry in vault.database.iter_all_entries() {
            let id = entry.id().to_string();
            let versions = (0..).map_while(|at| entry.historical(at));
            had_files.extend(versions.map(|it| (id.clone(), password_and_files(&it))));
        }
        let copy = || document(vault.database.clone());
        let (plain, file, remote) = (copy(), copy(), copy());
        let editing = vault.edit_entry(&entry).expect("the entry");
        Self {
            dice,
            plain,
            file,
            remote,
            editors: [Some(Editor::new(editing, &root)), None],
            entry: Some(entry),
            saved: all_texts(&vault.database),
            vault,
            folders,
            is_away: run % 5 == 4,
            is_roomy,
            clock,
            is_fast,
            values: 0,
            typed: Vec::new(),
            never_saved: Vec::new(),
            have_stayed: BTreeSet::new(),
            pending: None,
            since: Vec::new(),
            before_it_went: None,
            gone_elsewhere: BTreeMap::new(),
            edits: BTreeSet::new(),
            folders_were_moved: false,
            has_copies,
            was_merged: false,
            has_failed: false,
            merges: [0; 2],
            was_full: false,
            steps_in_file: BTreeSet::new(),
            file_has_more: false,
            states: BTreeMap::new(),
            had_files,
            done: Vec::new(),
        }
    }

    fn time_goes_by(&mut self) {
        // Not more, or a merge would not believe the times at the end of a
        // run.
        let seconds = if self.is_fast {
            i64::from(self.dice.one_in(8))
        } else {
            5
        };
        self.clock.goes_on(seconds);
    }

    fn value(&mut self, whose: &str) -> String {
        self.values += 1;
        format!("{whose} {}", self.values)
    }

    fn a_file(&mut self, whose: &str) -> EntryFile {
        let name = self.value(whose);
        let contents = Zeroizing::new(name.clone().into_bytes());
        EntryFile::new(&name, contents).expect("it is small")
    }

    fn a_folder(&mut self) -> String {
        self.folders[self.dice.below(self.folders.len())].clone()
    }

    /// How many versions an entry can have.
    fn limit(&self) -> usize {
        history_cap(&self.vault.database).expect("a limit")
    }

    fn let_go(&mut self, which: impl Fn(&Typed) -> bool) {
        for typed in self.typed.iter_mut().filter(|typed| which(typed)) {
            typed.is_let_go = true;
        }
    }

    /// Happens to both vaults, or to none if the one with the edits is that
    /// way already. An entry only one of them has is no error.
    fn elsewhere(
        &mut self,
        what: &'static str,
        change: impl Fn(&mut VaultDocument, &str) + 'static,
    ) {
        self.done.push(what.to_string());
        let entry = self.entry.clone().unwrap_or_default();
        let had = self.held_texts(&entry);
        let generation = self.vault.generation();
        change(&mut self.vault, &entry);
        if self.vault.generation() == generation {
            return;
        }
        change(&mut self.plain, &entry);
        self.since
            .push((Rc::new(change), entry.clone(), clock::now()));
        if self.vault.entry_id(&entry).is_none() {
            // Whoever deletes something for good wants to be rid of it.
            self.let_go(|typed| had.contains(&typed.text));
        }
    }

    fn held_texts(&self, entry: &str) -> BTreeSet<String> {
        let id = self.vault.entry_id(entry);
        let entry = id.and_then(|id| self.vault.database.entry(id));
        entry.iter().flat_map(|entry| texts(entry)).collect()
    }

    fn something_elsewhere(&mut self) {
        let folder = self.a_folder();
        match self.dice.below(25) {
            23.. => self.a_version_comes_back(),
            20.. => self.another_value(),
            18 if self.is_roomy => {}
            18 => {
                let limit = self.dice.below(6) as isize;
                self.elsewhere("another limit", move |vault, _| {
                    another_database(vault, |mut database| {
                        database.meta.history_max_items = Some(limit);
                        history::enforce_limits(&mut database);
                        database
                    });
                });
            }
            17 => self.elsewhere("other numbers", |vault, _| {
                another_database(vault, with_other_numbers);
            }),
            0 | 1 => {
                let is_starred = |vault: &VaultDocument, entry: &str| {
                    let entry = vault.snapshot().find_entry(entry);
                    entry.is_some_and(|entry| entry.starred)
                };
                let entry = self.entry.clone().unwrap_or_default();
                let star = !is_starred(&self.vault, &entry);
                self.elsewhere("star", move |vault, entry| {
                    if is_starred(vault, entry) != star {
                        let _ = vault.toggle_starred(entry);
                    }
                });
            }
            2 | 3 => {
                // Out of a folder in the Trash to the top is what taking back
                // does as well, if nothing says where the entry came from.
                let held = self.entry.as_ref().and_then(|id| self.vault.held(id));
                let came_from = held.filter(|held| held.was_in_trash);
                let is_the_same = came_from.is_some_and(|held| held.previous_group.is_none());
                if !(is_the_same && folder == self.folders[0]) {
                    self.elsewhere("move", move |vault, entry| {
                        let _ = vault.move_entry(entry, &folder);
                    });
                }
            }
            4 => {
                let icon = self.value("icon").into_bytes();
                self.elsewhere("icon", move |vault, entry| {
                    let _ = vault.set_entry_custom_icon(entry, icon.clone());
                });
            }
            5 | 6 => self.elsewhere("into the Trash", |vault, entry| {
                let _ = vault.delete_entry(entry);
            }),
            7 | 8 => self.elsewhere("out of the Trash", |vault, entry| {
                let _ = vault.restore_entry(entry);
            }),
            9 => self.elsewhere("another entry goes for good", |vault, _| {
                let root = vault.database.root().id().to_string();
                let other = vault.create_entry(&root, &a_draft("other"));
                let other = other.expect("an entry");
                let id = vault.entry_id(&other).expect("the entry").uuid();
                vault.delete_entry_permanent(&other).expect("it goes");
                // Each vault has made one of its own.
                let gone = &mut vault.database.deleted_objects;
                let at = gone.remove(&id).expect("it is gone");
                gone.insert(uuid::Uuid::from_u128(1), at);
                vault.refresh_snapshot();
            }),
            10 => {
                self.folders_were_moved = true;
                self.elsewhere("a folder goes or comes back", move |vault, _| {
                    let id = find_group_id(&vault.database, &folder);
                    let is_gone = id.is_none_or(|id| vault.is_in_trash(id));
                    let _ = if is_gone {
                        vault.restore_group(&folder)
                    } else {
                        vault.delete_group(&folder)
                    };
                });
            }
            11 if self.dice.one_in(2) => {
                let entry = self.entry.clone().unwrap_or_default();
                if self.plain.entry_id(&entry).is_some() {
                    self.before_it_went = Some((entry, self.plain.database.clone()));
                }
                // With and without an edit it goes in the same second.
                self.is_later_than_all();
                self.elsewhere("for good", |vault, entry| {
                    let _ = vault.delete_entry_permanent(entry);
                });
            }
            12 => self.it_comes_back(),
            _ => self.sync(),
        }
    }

    /// The clock goes on until it is ahead of every entry. A change of an entry
    /// that is ahead of the clock is dated by the entry and not by the clock.
    fn is_later_than_all(&self) {
        let vaults = [&self.vault, &self.plain];
        let entries = vaults.iter().flat_map(|it| it.database.iter_all_entries());
        let times = entries.flat_map(|it| [it.times.last_modification, it.times.location_changed]);
        let ahead = times
            .max()
            .flatten()
            .map(|at| (at - clock::now()).num_seconds());
        self.clock
            .goes_on(ahead.map_or(0, |ahead| (ahead + 1).max(0)));
    }

    /// Somebody wants the entry back as an earlier version has it. As long as
    /// an edit of it waits for the file, that is refused.
    fn a_version_comes_back(&mut self) {
        let entry = self.entry.clone().unwrap_or_default();
        let mut versions = looks(&self.vault, &entry);
        if versions.len() < 2 {
            return;
        }
        let number = self.dice.below(versions.len() - 1);
        let version = versions.swap_remove(number + 1);
        let texts = version.written.fields.values();
        let texts: Vec<String> = texts.map(|value| value.get().clone()).collect();
        let bring_back = |vault: &mut VaultDocument, entry: &str, number| {
            let seen = vault.versions(entry, 0).expect("the entry").seen;
            let came = vault.bring_back(entry, number, seen, true);
            came.expect("the entry")
        };
        if self.vault.unsaved.contains_key(&entry) {
            self.done.push("no version comes back".into());
            let before = self.vault.database.clone();
            let generation = self.vault.generation();
            let is_in_trash = self.vault.held(&entry).expect("it is there").was_in_trash;
            match bring_back(&mut self.vault, &entry, number) {
                BroughtBack::EditWaits => assert!(!is_in_trash),
                BroughtBack::InTrash => assert!(is_in_trash),
                BroughtBack::IsTheSame => {}
                came => panic!("{came:?} while an edit waits"),
            }
            assert!(*self.vault.database == before, "a refusal wrote");
            assert_eq!(self.vault.generation(), generation);
            return;
        }
        // A try can have stayed as a version. Once no edit waits for the file,
        // the vault is what it would be without one.
        if self.vault.unsaved.is_empty() {
            self.plain = document(self.vault.database.clone());
        }
        let number_in = move |vault: &VaultDocument, entry: &str| {
            let mut earlier = looks(vault, entry).into_iter().skip(1);
            earlier.position(|it| it == version)
        };
        if number_in(&self.plain, &entry).is_none() {
            return;
        }
        // It can be a try that no file ever had. From here on that is a change
        // of the vault like a star, and no editor waits for it any more.
        self.typed.retain(|typed| !texts.contains(&typed.text));
        self.elsewhere("a version comes back", move |vault, entry| {
            let number = number_in(vault, entry).expect("the version");
            bring_back(vault, entry, number);
        });
    }

    fn another_value(&mut self) {
        let (value, file) = (self.value("theirs"), self.a_file("theirs"));
        let mut which = self.dice.below(8);
        let entry = self.entry.clone().unwrap_or_default();
        let has_it = |vault: &VaultDocument| {
            let fields = vault.fields_of(&entry);
            fields.is_some_and(|fields| fields.value(&portal()).is_some())
        };
        // A text for a field that only one of the two has is no change that
        // can happen to both.
        if which == 4 && has_it(&self.vault) != has_it(&self.plain) {
            which = 0;
        }
        let protected = self.dice.one_in(2);
        let is_replaced = self.dice.one_in(2);
        let plain = self.plain.open_entry(&entry);
        let name = plain.and_then(|it| Some(it.fields().files.first()?.name().to_string()));
        self.elsewhere("another value", move |vault, entry| {
            let _ = vault.change_entry(entry, |fields| match which {
                0 => fields.password = Zeroizing::new(value.clone()),
                1 => fields.notes = value.clone(),
                2 => fields.put(&portal(), None),
                3 => {
                    for field in &mut fields.custom_fields {
                        field.protected = protected;
                    }
                }
                4 => {
                    for field in &mut fields.custom_fields {
                        field.value.clone_from(&value);
                    }
                }
                _ if is_replaced && name.is_some() => {
                    let name = name.clone().unwrap_or_default();
                    let contents = Zeroizing::new(value.clone().into_bytes());
                    fields.files.retain(|file| file.name() != name);
                    let file = EntryFile::new(&name, contents).expect("it is small");
                    fields.files.push(file);
                }
                _ => fields.files.push(file.clone()),
            });
        });
    }

    /// A merge with a copy that still has an entry that was deleted for good.
    fn it_comes_back(&mut self) {
        let Some((entry, copy)) = self.before_it_went.take() else {
            return;
        };
        let is_gone = self.vault.entry_id(&entry).is_none() && self.entry.as_ref() == Some(&entry);
        // The older copy has every entry, and only this one is to come back.
        let is_the_same = |it: EntryRef<'_>| copy.entry(it.id()).is_some_and(|old| *old == *it);
        let are_the_same = self.plain.database.iter_all_entries().all(is_the_same);
        let is_only_one = !self.vault.unsaved.keys().any(|id| *id != entry);
        if !is_gone || !is_only_one || !are_the_same {
            return;
        }
        self.elsewhere("it comes back", move |vault, _| {
            let mut copy = copy.clone();
            copy.meta.history_max_items = vault.database.meta.history_max_items;
            history::enforce_limits(&mut copy);
            another_database(vault, |_| copy.clone());
        });
    }

    /// A password somebody can have by chance or because they know it: one that is
    /// in some copy of the entry by now.
    fn a_known_password(&mut self) -> Option<String> {
        let entry = self.entry.clone().unwrap_or_default();
        let vaults = [&self.vault, &self.plain, &self.remote];
        let known = vaults.into_iter().flat_map(|vault| {
            let looks = looks(vault, &entry).into_iter();
            looks.filter_map(|look| Some(look.written.fields.get("Password")?.get().clone()))
        });
        // An editor does not know what something else has changed since the last
        // save, so it says of such a one that the file has it.
        let can_be = |it: &String| it.starts_with("mine") || self.saved.contains(it);
        let known: Vec<String> = known.filter(|it| !it.is_empty() && can_be(it)).collect();
        (!known.is_empty()).then(|| known[self.dice.below(known.len())].clone())
    }

    /// The other device changes something, and then the copies are merged. The
    /// file gets the result at once, or not yet.
    fn sync(&mut self) {
        self.done.push("sync".into());
        let mut value = self.value("remote");
        if self.dice.one_in(2) {
            value = self.a_known_password().unwrap_or(value);
        }
        let folder = self.a_folder();
        let entry = self.entry.clone().unwrap_or_default();
        for _ in 0..=self.dice.below(5) {
            let remote = &mut self.remote;
            let _ = match self.dice.below(8) {
                0 => remote.toggle_starred(&entry).map(|_| ()),
                1 => remote.move_entry(&entry, &folder),
                2 => remote.delete_entry(&entry),
                3 => remote.restore_entry(&entry),
                4 if self.dice.one_in(3) => remote.delete_entry_permanent(&entry),
                5 => remote.change_entry(&entry, |fields| fields.username = value.clone()),
                6 => remote.change_entry(&entry, |fields| {
                    for field in &mut fields.custom_fields {
                        field.protected = !field.protected;
                    }
                }),
                _ => remote.change_entry(&entry, |fields| {
                    fields.password = Zeroizing::new(value.clone());
                }),
            };
            self.remember_the_files();
        }
        // Its own file has it.
        self.saved.extend(all_texts(&self.remote.database));
        let saved = &self.saved;
        self.never_saved.retain(|it| !saved.contains(it));
        let side = if self.dice.one_in(2) {
            Side::Local
        } else {
            Side::Remote
        };
        let theirs = self.remote.database.clone();
        let report = merge::diff(&self.vault.database, &theirs);
        let picks = picks(&report, side);
        self.was_merged = true;
        let asked = report.conflicts.iter().map(|conflict| conflict.id.clone());
        let asked = asked.map(|id| {
            let held = self.vault.held(&id).expect("the entry");
            (id, held)
        });
        let asked: BTreeMap<String, Held> = asked.collect();
        let merges_into = {
            let (picks, theirs) = (picks.clone(), theirs.clone());
            move |vault: &VaultDocument| merged_without_a_question(vault, &theirs, &picks, &asked)
        };
        // An answer is dated by the real clock, and the plain vault has to get
        // the same time.
        let (answered, plain) = loop {
            let second = Times::now();
            let merged = merge::apply_picks(&self.vault.database, &theirs, &picks, &report);
            let merged = match merged {
                Ok(merged) => merged,
                Err(error) => {
                    // Deleted here and changed there, in the same second or
                    // without a time. Nobody is asked about the Trash.
                    let error = error.to_string();
                    let known = ["the same modification time", "last modification timestamp"];
                    let is_known = known.iter().any(|it| error.contains(it));
                    assert!(is_known, "a merge that fails: {error}");
                    return;
                }
            };
            let icons = self.vault.known_icons();
            let answered = self.vault.answered(
                merged,
                &theirs,
                &picks.answers(&report),
                &Default::default(),
                icons,
            );
            let plain = merges_into(&self.plain);
            if Times::now() == second {
                break (answered, plain);
            }
        };
        let entries = self.vault.database.iter_all_entries();
        let entries: Vec<String> = entries.map(|entry| entry.id().to_string()).collect();
        let had: Vec<_> = entries
            .iter()
            .map(|entry| (entry, self.held_texts(entry)))
            .collect();
        let is_written = self.pending.is_none() && self.dice.one_in(2);
        if is_written {
            self.vault.note_in_file(self.vault.generation());
        }
        let fails = matches!(answered.without, Some(Err(_)));
        assert!(
            fails || plain.is_some(),
            "only the plain vault can't be merged"
        );
        self.merges[0] += usize::from(answered.without.is_some());
        self.vault.replace_database(answered);
        let change = move |vault: &mut VaultDocument, _: &str| {
            if let Some(merged) = merges_into(vault) {
                vault.replace_database(merged);
            }
        };
        let had_plain = State::of(&self.plain).entries.into_iter();
        let had_plain = had_plain.map(|(id, state)| {
            let was_in_trash = self.plain.is_in_trash(state.0);
            (id, (was_in_trash, state))
        });
        let had_plain: Vec<_> = had_plain.collect();
        if let Some(plain) = plain {
            self.plain.replace_database(plain);
        }
        let is_gone = |(id, _): &(String, (bool, EntryState))| self.plain.entry_id(id).is_none();
        let gone = had_plain.into_iter().filter(is_gone);
        self.gone_elsewhere.extend(gone);
        self.since
            .push((Rc::new(change), entry.clone(), clock::now()));
        if fails {
            self.has_failed = true;
            // What it is without the edit is worked out then, and it can be what
            // the file has although theirs is later. See the bound at the end.
            self.done.push("and it fails without the edit".into());
            self.merges[1] += 1;
            self.plain = self.vault.copy_without_unsaved_edits();
            let all = all_texts(&self.plain.database);
            let theirs = all_texts(&self.remote.database);
            let is_gone = !self.vault.database.deleted_objects.is_empty();
            let has_all = is_gone || theirs.is_subset(&all);
            assert!(has_all || !self.is_roomy, "something of theirs is lost");
        }
        if self.has_copies && !is_written {
            // A merge drops second copies and puts the rest in order, but only
            // where it has something to do. That says nothing about the edit.
            let without = self.vault.copy_without_unsaved_edits();
            let once = |vault: &VaultDocument| {
                let state = State::of(vault).with_versions_once();
                state.without_the_protection_of_files()
            };
            once(&without).is(&once(&self.plain));
            self.plain = without;
        }
        // Deleted for good elsewhere, which can also happen to an entry that
        // no editor shows any more.
        for (entry, had) in had {
            if self.vault.entry_id(entry).is_none() {
                self.let_go(|typed| had.contains(&typed.text));
            }
        }
        if is_written {
            self.done.push("and the file has it".into());
            self.the_save_starts();
            self.the_save_ends(true);
        }
    }

    /// Somebody types into the form, once or several times.
    fn type_into(&mut self, who: usize, editor: &mut Editor) {
        for _ in 0..=self.dice.below(3) {
            match self.dice.below(13) {
                0 | 1 => self.type_text(who, editor, EntryField::Password),
                2 => self.type_text(who, editor, EntryField::Notes),
                3 | 4 => self.type_text(who, editor, portal()),
                5 => {
                    for field in &mut editor.form.custom_fields {
                        field.protected = !field.protected;
                    }
                }
                6 => {
                    self.forget_the_text(who, editor, &portal());
                    editor.form.put(&portal(), None);
                }
                7 | 11 | 12 => {
                    if !editor.form.files.is_empty() && self.dice.one_in(3) {
                        let name = editor.form.files[0].name().to_string();
                        let contents = Zeroizing::new(self.value("mine").into_bytes());
                        let file = EntryFile::new(&name, contents).expect("it is small");
                        editor.form.files[0] = file;
                    } else if editor.form.files.is_empty() || self.dice.one_in(2) {
                        editor.form.files.push(self.a_file("mine"));
                    } else {
                        editor.form.files.remove(0);
                    }
                }
                8 => {
                    let tags = &mut editor.form.tags;
                    if tags.iter().any(|tag| tag == "a") {
                        tags.retain(|tag| tag != "a");
                    } else {
                        tags.push("a".into());
                    }
                }
                // The kind of a new entry has an icon.
                9 if editor.editing.in_file().is_none() => {
                    editor.form.standard_icon = [None, Some(12), Some(37)][self.dice.below(3)];
                }
                _ => {
                    // Back to what the file has.
                    if let Some(in_file) = editor.editing.in_file() {
                        let form = in_file.fields().clone();
                        for field in [EntryField::Password, EntryField::Notes, portal()] {
                            self.forget_the_text(who, editor, &field);
                        }
                        editor.form = form;
                        editor.folder = in_file.group_id().to_string();
                    }
                }
            }
        }
    }

    fn type_text(&mut self, who: usize, editor: &mut Editor, field: EntryField) {
        self.forget_the_text(who, editor, &field);
        let mut text = self.value("mine");
        if field == EntryField::Password && self.dice.one_in(5) {
            text = self.a_known_password().unwrap_or(text);
        }
        let was = editor.form.value(&field);
        let protected = was.map_or_else(|| self.dice.one_in(2), |was| was.protected);
        let value = crate::keepass::FieldValue {
            text: Zeroizing::new(text.clone()),
            protected,
        };
        editor.form.put(&field, Some(value));
        self.typed.push(Typed {
            text,
            field,
            by: who,
            is_let_go: false,
        });
    }

    /// The text in this field of the form is about to be replaced by whoever
    /// looks at it.
    fn forget_the_text(&mut self, _who: usize, editor: &Editor, field: &EntryField) {
        if let Some(text) = text_of(&editor.form, field) {
            self.let_go(|typed| typed.text == text);
        }
    }

    /// The app lets nobody save or give up an entry whose last save is on its
    /// way into the file.
    fn has_to_wait(&self, editor: &Editor) -> bool {
        let waits = |entry| self.vault.unsaved.contains_key(entry);
        self.pending.is_some() && editor.entry().is_some_and(waits)
    }

    fn with_editor(&mut self, who: usize, act: impl FnOnce(&mut Self, &mut Editor)) {
        if let Some(mut editor) = self.editors[who].take() {
            act(self, &mut editor);
            self.editors[who] = Some(editor);
        }
    }

    fn only_type(&mut self, who: usize) {
        self.done.push(format!("{who} types"));
        self.with_editor(who, |world, editor| world.type_into(who, editor));
    }

    fn save(&mut self, who: usize) {
        self.done.push(format!("{who} saves"));
        self.with_editor(who, |world, editor| {
            if !world.has_to_wait(editor) {
                world.save_the_form(who, editor);
            }
        });
    }

    /// Whatever of the last save is not in the vault any more, the editor has
    /// to say so.
    fn settle(&self, editor: &mut Editor) {
        let was_unsaved = editor.editing.is_unsaved();
        let seen = editor.editing.in_vault().map(parts);
        let was = editor.editing.in_file().map(parts).unwrap_or_default();
        self.vault.settle_editing(&mut editor.editing);
        if editor.editing.is_unsaved() {
            // If only a part of it is there, no other editor has taken the
            // rest away.
            let edit = editor.entry().and_then(|it| self.vault.unsaved.get(it));
            let edit = edit.expect("it waits");
            if editor.editing.has_seen(edit) {
                return;
            }
            let seen = seen.unwrap_or_default();
            let now = editor.entry().and_then(|it| self.vault.open_entry(it));
            let now = now.as_ref().map(parts).unwrap_or_default();
            for key in seen.keys().chain(was.keys()) {
                let is_mine = seen.get(key) != was.get(key);
                assert!(
                    !is_mine || now.get(key) == seen.get(key),
                    "{key} is said to wait and is not there"
                );
            }
            return;
        }
        if !was_unsaved {
            return;
        }
        let (Some(seen), Some(entry)) = (seen, editor.entry()) else {
            return;
        };
        let Some(now) = self.vault.open_entry(entry) else {
            assert!(editor.editing.is_replaced(), "it is gone");
            return;
        };
        let now = parts(&now);
        // Another editor can have saved something else since, and the file has
        // what this one saved before that.
        let edit = self.vault.unsaved.get(entry);
        let without = edit.and_then(|edit| edit.without.as_ref());
        let in_file = without.map_or(now, |held| parts(&self.vault.opened_as(entry, held)));
        let keys: BTreeSet<&String> = seen.keys().chain(was.keys()).collect();
        let is_lost = |key: &&&String| {
            seen.get(**key) != was.get(**key) && in_file.get(**key) != seen.get(**key)
        };
        let lost = keys.iter().find(is_lost);
        let is_said = editor.editing.is_replaced() || lost.is_none();
        assert!(is_said, "{lost:?} is not there");
    }

    fn save_the_form(&mut self, who: usize, editor: &mut Editor) {
        self.settle(editor);
        if !self.dice.one_in(4) {
            self.type_into(who, editor);
        }
        if self.dice.one_in(4) {
            editor.folder = self.a_folder();
        }
        let is_wrong = self.dice.one_in(10);
        if is_wrong {
            let twice = CustomField {
                key: "Twice".into(),
                value: "x".into(),
                protected: false,
            };
            editor.form.custom_fields.extend([twice.clone(), twice]);
        }
        let mut bring_back = None;
        for _ in 0..20 {
            let generation = self.vault.generation();
            let vault = self.vault.database.clone();
            let is_in_file = self.vault.is_in_file();
            let was_unsaved = editor.editing.is_unsaved();
            let in_file = editor.editing.in_file().map(|it| it.fields().clone());
            let entry = editor.entry().map(str::to_string);
            let in_vault = entry.as_ref().and_then(|entry| self.vault.held(entry));
            let opened = entry.as_ref().and_then(|it| self.vault.open_entry(it));
            let icon = |entry: &OpenedEntry| entry.fields().standard_icon;
            let is_others_icon = opened.as_ref().map(icon) != editor.editing.in_vault().map(icon);
            let can_stay = self.what_this_editor_has_never_shown_can_stay(editor);
            // A password that was made here, for an entry that had another.
            let password = &editor.form.password;
            let replaces = |it: &EntryDraft| !it.password.is_empty() && it.password != *password;
            let opens_a_step =
                password.starts_with("mine") && in_file.as_ref().is_some_and(replaces);
            let saved = self.vault.save_editing(
                &mut editor.editing,
                &editor.form,
                &editor.folder,
                bring_back.take(),
                opens_a_step,
            );
            if !matches!(saved, Ok(EditOutcome::Done(_))) {
                assert!(*self.vault.database == vault, "a refused save wrote");
                assert_eq!(self.vault.generation(), generation);
                assert_eq!(self.vault.is_in_file(), is_in_file);
                assert_eq!(editor.editing.is_unsaved(), was_unsaved);
            }
            match saved {
                Err(error) => {
                    let reason = matches!(
                        error,
                        MutationError::FieldNameTwice
                            | MutationError::GroupInRecycleBin
                            | MutationError::GroupNotFound
                    );
                    assert!(reason, "{error:?}");
                    editor.form.custom_fields.retain(|it| it.key != "Twice");
                    return;
                }
                Ok(EditOutcome::Ask(questions)) => {
                    assert!(!is_wrong);
                    for question in questions {
                        self.answer(editor, &question);
                    }
                }
                Ok(EditOutcome::Deleted(deleted)) => {
                    if self.dice.one_in(2) {
                        return;
                    }
                    bring_back = Some(deleted);
                }
                Ok(EditOutcome::Done(done)) => {
                    assert!(!is_wrong, "two fields of one name");
                    self.a_long_list_was_trimmed(editor);
                    if can_stay {
                        self.what_has_stayed_counts(editor.entry().expect("the entry"));
                    }
                    self.after_a_save(editor, &done);
                    self.what_counted_as_changed_is_in_the_vault(
                        editor,
                        &in_file.unwrap_or_default(),
                        is_others_icon,
                    );
                    if let Some(in_vault) = in_vault {
                        self.it_is_an_earlier_one(editor, &in_vault);
                    }
                    editor.show();
                    self.the_other_one_is_behind();
                    return;
                }
            }
        }
        panic!("it never stops asking");
    }

    fn the_other_one_is_behind(&mut self) {
        for editor in self.editors.iter_mut().flatten() {
            editor.is_behind = true;
        }
    }

    /// Whoever is asked knows both values, and lets go of one.
    fn answer(&mut self, editor: &mut Editor, question: &FieldQuestion) {
        let take_other = self.dice.one_in(2);
        editor.editing.answered(question, take_other);
        let theirs = question.theirs.as_ref().map(|value| value.text.to_string());
        let mine = text_of(&editor.form, &question.field);
        let gone = if take_other { &mine } else { &theirs };
        self.let_go(|typed| gone.as_ref() == Some(&typed.text));
        if !take_other {
            return;
        }
        if question.field == EntryField::Folder {
            editor.folder = theirs.expect("a folder");
        } else {
            editor.form.put(&question.field, question.theirs.clone());
        }
    }

    /// Something else was put over an edit, and this editor has never shown
    /// what was typed there, or doesn't know the last try. The version that
    /// has it stays with all it says. Of an entry the file does not have, that
    /// goes for every text. Returns whether there is one.
    fn what_this_editor_has_never_shown_can_stay(&mut self, editor: &Editor) -> bool {
        let versions_in = |vault: &VaultDocument| {
            let looked_at = editor
                .entry()
                .and_then(|entry| vault.look_at(entry, &mut Contents::default()));
            looked_at.map_or_else(Vec::new, |(_, versions)| versions)
        };
        let besides = |version: &Version| -> Vec<String> {
            files_and_tag(&version.files, &version.entry.tags)
        };
        let without = versions_in(&self.plain);
        let is_there_anyway: BTreeSet<String> = without.iter().flat_map(besides).collect();
        let typed: BTreeSet<&String> = self.typed.iter().map(|typed| &typed.text).collect();
        let has_no_file = editor.editing.in_file().is_none();
        let knows = |text: &String| !editor.is_behind && editor.has_shown.contains(text);
        let versions = versions_in(&self.vault);
        // Typed back to what the file has, it is no text of its own.
        let plain = editor.entry().and_then(|entry| self.plain.held(entry));
        let is_one_more = |version: &Version| {
            let fields = &version.entry.fields;
            let count = |versions: &[Version]| {
                let same = versions.iter().filter(|it| it.entry.fields == *fields);
                same.count()
            };
            let is_plain = plain
                .as_ref()
                .is_some_and(|it| it.written.fields == *fields);
            count(&versions) > count(&without) + usize::from(is_plain)
        };
        let has_one_more_besides = |version: &Version| {
            let has = (&version.entry.fields, besides(version));
            let count = |versions: &[Version]| {
                let all = versions.iter().map(|it| (&it.entry.fields, besides(it)));
                all.filter(|it| *it == has).count()
            };
            let plain = plain.iter().map(|it| {
                let besides = files_and_tag(&it.files, &it.written.tags);
                (&it.written.fields, besides)
            });
            count(&versions) > count(&without) + plain.filter(|it| *it == has).count()
        };
        // A full list can have lost the version that has such a text. The
        // others stay all the same.
        let is_full = self.was_full || versions.len() >= self.limit();
        let has_lost_one = is_full && typed.iter().any(|text| !knows(text));
        let mut can_stay = has_lost_one;
        for version in &versions {
            let mut texts = version.entry.fields.values().map(|value| value.get());
            let mut others = besides(version).into_iter();
            let counts = has_no_file || is_one_more(version);
            let is_new = |text: &String| (counts || typed.contains(text)) && !knows(text);
            if has_lost_one || texts.any(is_new) {
                let password = version.entry.get_password().unwrap_or_default();
                self.never_saved.retain(|it| it != password);
                self.have_stayed.insert(password.to_string());
                can_stay = true;
            } else {
                let is_more = has_one_more_besides(version);
                let is_new = |it: String| is_more || !is_there_anyway.contains(&it);
                can_stay |= others.any(|it| !knows(&it) && is_new(it));
            }
        }
        can_stay
    }

    /// Versions of an edit have stayed for somebody who has never seen them. From
    /// here on the entry has them without the edit too, and nothing else is
    /// different.
    fn what_has_stayed_counts(&mut self, entry: &str) {
        let without = self.vault.copy_without_unsaved_edits();
        let all = |vault: &VaultDocument| -> Vec<Look> {
            let looks = looks(vault, entry).into_iter();
            looks.map(Look::without_times).collect()
        };
        let (now, plain) = (all(&without), all(&self.plain));
        assert!(
            now.first() == plain.first(),
            "more than a version has stayed"
        );
        let is_full = now.len() > self.limit();
        assert!(is_full || are_among(&plain, &now), "a version has gone");
        self.plain = document(without.database.clone());
    }

    /// The first change of an entry trims a list that is too long, whoever
    /// makes it. An edit does so too, and that is no part of it.
    fn a_long_list_was_trimmed(&mut self, editor: &Editor) {
        let entry = editor.entry().expect("the entry").to_string();
        let limit = self.limit();
        let is_too_long =
            |vault: &VaultDocument| looks(vault, &entry).len().saturating_sub(1) > limit;
        if !is_too_long(&self.plain) || is_too_long(&self.vault) {
            return;
        }
        self.done.push("and that has trimmed the list".into());
        let trim = |vault: &mut VaultDocument, entry: &str| {
            let id = vault.entry_id(entry);
            if let Some(mut entry) = id.and_then(|id| vault.database.entry_mut(id)) {
                history::enforce_limit(&mut entry);
            }
            vault.refresh_snapshot();
        };
        trim(&mut self.plain, &entry);
        self.since.push((Rc::new(trim), entry, clock::now()));
    }

    fn after_a_save(&mut self, editor: &Editor, done: &EditDone) {
        let entry = editor.entry().expect("the entry").to_string();
        let password = editor.form.password.to_string();
        // One that a sync was put over can be there, and is typed once more. It
        // is not in the list if there was no room for it.
        let is_there = passwords(&self.vault, &entry).contains(&password)
            || self.have_stayed.contains(&password);
        let is_new = !self.saved.contains(&password) && !is_there;
        if editor.editing.is_unsaved() && password.starts_with("mine") && is_new {
            self.never_saved.push(password);
        }
        if done.new_entry.is_some() {
            self.entry = Some(entry.clone());
        }
        let edit = self.vault.unsaved.get(&entry);
        self.edits.extend(edit.map(|edit| edit.number));
        self.the_versions_were_saved(&entry);
        assert!(!editor.editing.is_replaced());
        let is_left = edit.is_some_and(|edit| !edit.is_gone());
        assert_eq!(editor.editing.is_unsaved(), is_left);
        // Otherwise there was nothing new to save.
        let is_tried = edit.is_some_and(|edit| edit.generation == self.vault.generation());
        let has_been_there = edit.is_some_and(|edit| edit.without.is_some());
        if is_left && is_tried && has_been_there {
            // One earlier version more: the entry without the edit. If there is
            // no room for that, the same one goes as with any other change.
            let mut changed = document(self.plain.database.clone());
            let id = changed.entry_id(&entry).expect("the entry");
            let mut now = changed.database.entry_mut(id).expect("the entry");
            history::archive(&mut now);
            let (now, expected) = (looks(&self.vault, &entry), looks(&changed, &entry));
            let (now, expected) = (&now[1..], &expected[1..]);
            assert_eq!(now.len(), expected.len(), "the number of versions");
            for (at, (now, expected)) in now.iter().zip(expected).enumerate() {
                assert_eq!(now.differs_in(expected), [""; 0], "version {at}");
            }
        }
    }

    /// Everything that counted as changed was saved, text and protection each
    /// by itself.
    fn what_counted_as_changed_is_in_the_vault(
        &self,
        editor: &Editor,
        in_file: &EntryDraft,
        is_others_icon: bool,
    ) {
        let saved = editor.editing.in_vault().expect("the entry").fields();
        let form = &editor.form;
        for field in [EntryField::Password, EntryField::Notes, portal()] {
            let [typed, was, has] = [form, in_file, saved].map(|it| it.value(&field));
            let text = |value: &Option<crate::keepass::FieldValue>| {
                value.as_ref().map(|value| value.text.to_string())
            };
            if text(&typed) != text(&was) {
                assert_eq!(text(&has), text(&typed), "{field:?} was typed");
            }
            if let (Some(typed), Some(was)) = (&typed, &was)
                && typed.protected != was.protected
            {
                let has = has.map(|value| value.protected);
                assert_eq!(has, Some(typed.protected), "{field:?} is protected");
            }
        }
        for file in form.files.iter().filter(|it| !in_file.files.contains(it)) {
            let mut files = saved.files.iter();
            assert!(files.any(|it| it.value() == file.value()), "a file is lost");
        }
        let has = |draft: &EntryDraft| draft.tags.iter().any(|tag| tag == "a");
        assert!(
            has(form) == has(in_file) || has(saved) == has(form),
            "a tag"
        );
        let entry = editor.entry().expect("the entry");
        let has_a_picture = looks(&self.vault, entry)[0].picture.is_some();
        // If the other editor has chosen one, this one leaves it.
        if editor.editing.in_file().is_none() && !has_a_picture && !is_others_icon {
            assert_eq!(saved.standard_icon, form.standard_icon);
        }
    }

    /// What a save has replaced can be looked up, unless it was only ever a
    /// try: then the entry has never had it without the edits. A full list has
    /// lost its oldest, so there only the last one has to be found.
    fn it_is_an_earlier_one(&self, editor: &Editor, replaced: &Held) {
        let entry = editor.entry().expect("the entry");
        let now = self.vault.held(entry).expect("the entry");
        let Some(plain) = self.plain.held(entry) else {
            return;
        };
        let password = replaced.password().to_string();
        if password.is_empty() || now.password() == password {
            return;
        }
        let versions = passwords(&self.vault, entry);
        let is_full = versions.len() >= self.limit();
        let was_there = passwords(&self.plain, entry).contains(&password) && !is_full;
        let keeps_the_last = !is_full || self.limit() > 0;
        let is_last = plain.password() == password && keeps_the_last;
        if is_last || was_there {
            let is_there = versions.contains(&password);
            assert!(
                is_there,
                "what a save has replaced is not among the earlier versions"
            );
        }
    }

    fn give_up(&mut self, who: usize) {
        self.done.push(format!("{who} gives up"));
        let was_taken_back = self.file_has_more_soon();
        self.with_editor(who, |world, editor| {
            world.settle(editor);
            if world.pending.is_some() && editor.editing.is_unsaved() {
                return;
            }
            // Something else can have taken back all that the edit did. Then
            // nothing waits, and the versions of the tries go.
            let before = world.vault.database.clone();
            world.give_up_the_edit(editor);
            let is_other = *world.vault.database != before;
            if let Some(pending) = &mut world.pending {
                pending.is_taken_back |= is_other;
            }
        });
        if !was_taken_back && self.file_has_more_soon() && self.dice.one_in(2) {
            // Another edit, and then the save ends that had the first one.
            self.save(who);
            self.the_save_ends(true);
        }
    }

    /// Whether the save that is running has an edit that was taken back.
    fn file_has_more_soon(&self) -> bool {
        let pending = self.pending.as_ref();
        pending.is_some_and(|pending| pending.is_taken_back)
    }

    fn give_up_the_edit(&mut self, editor: &mut Editor) {
        self.settle(editor);
        let entry = editor.entry().map(str::to_string);
        let edit = entry.as_ref().and_then(|id| self.vault.unsaved.get(id));
        let edit = edit.filter(|edit| editor.editing.part_of == Some(edit.number));
        let edit = edit.filter(|edit| editor.editing.as_of >= edit.generation);
        let is_ours = edit.is_some();
        let is_touched = edit.is_some_and(|edit| edit.is_touched);
        let was_new = edit.is_some_and(|edit| edit.without.is_none());
        let gone = entry.as_ref().and_then(|id| self.gone_elsewhere.get(id));
        let gone = gone.filter(|_| edit.is_some_and(|edit| edit.deleted.is_some()));
        let gone = gone.cloned();
        let stays: BTreeSet<String> = match edit.and_then(|edit| edit.without.as_ref()) {
            Some(without) => {
                let now = without.written.fields.values().map(|it| it.get().clone());
                let earlier = edit.map(Unsaved::earlier).unwrap_or_default();
                let earlier = earlier.iter().flat_map(|it| texts(&it.entry));
                now.chain(earlier).collect()
            }
            None => BTreeSet::new(),
        };
        let some_can_stay = self.what_this_editor_has_never_shown_can_stay(editor);
        let had = entry.as_ref().map(|entry| self.held_texts(entry));
        let had = had.filter(|_| is_ours).unwrap_or_default();
        self.let_go(|typed| {
            let is_shown = editor.has(&typed.field, &typed.text);
            let counts = is_shown && !editor.says_it_is_saved(&typed.field, &typed.text);
            let goes = had.contains(&typed.text) && !stays.contains(&typed.text);
            counts || (goes && editor.has_shown.contains(&typed.text))
        });
        let before = self.vault.database.clone();
        let generation = self.vault.generation();
        let was_there = entry
            .as_ref()
            .is_some_and(|it| self.vault.entry_id(it).is_some());
        let is_untouched = self.since.is_empty();
        let only_edit = self.edits.len() == 1 && is_untouched && self.pending.is_none();
        let only_edit = only_edit && !self.file_has_more;
        let given_up = self.vault.discard_editing(&mut editor.editing);
        let given_up = given_up.expect("nothing stands in the way");
        editor.form = a_draft("");
        editor.show();
        self.the_other_one_is_behind();
        let Some(entry) = entry else {
            return;
        };
        if !is_ours || !was_there {
            assert!(*self.vault.database == before, "nobody has asked for that");
            assert_eq!(self.vault.generation(), generation);
            return;
        }
        if was_new {
            assert!(editor.entry().is_none() && editor.editing.in_file().is_none());
            if self.vault.entry_id(&entry).is_some() {
                // In the Trash, because something else changed it, or because it
                // is only gone elsewhere.
                assert!(is_touched || gone.is_some());
                if let Some((was_in_trash, (group, came_from, before))) = &gone {
                    // It lies there as it was before the edit.
                    let (_, goes_back_to, looks) = &State::of(&self.vault).entries[&entry];
                    let from = (!was_in_trash).then_some(*group).or(*came_from);
                    assert_eq!(*goes_back_to, from, "where it goes back to");
                    let content = |looks: &[Look]| looks[0].clone().without_times();
                    let differs = content(looks).differs_in(&content(before));
                    assert_eq!(differs, [""; 0], "it is not as it was");
                    let has_all = are_among(&before[1..], &looks[1..]);
                    assert!(has_all || self.was_full, "a version has gone");
                }
                // If it was there before the edit, it still has its past.
                let versions = passwords(&self.vault, &entry);
                let is_saved = |it: &String| it.is_empty() || self.saved.contains(it);
                assert!(some_can_stay || versions.iter().all(is_saved));
                assert!(self.vault.held(&entry).expect("the entry").was_in_trash);
                // The other vault has no such entry, so it goes here as well.
                let had = self.held_texts(&entry);
                self.let_go(|typed| had.contains(&typed.text));
                let removed = self.vault.delete_entry_permanent(&entry);
                removed.expect("it goes");
                self.vault.database.deleted_objects = self.plain.database.deleted_objects.clone();
                self.vault.refresh_snapshot();
            } else {
                // Nobody else has a new entry, so all of it is given up, also
                // what was typed in another editor and is an earlier version.
                self.let_go(|typed| had.contains(&typed.text));
            }
            if self.entry.as_ref() == Some(&entry) {
                self.entry = None;
            }
        } else {
            self.the_versions_were_saved(&entry);
            let edit = self.vault.unsaved.get(&entry);
            let stays = edit.is_some_and(|edit| !edit.is_gone());
            assert_eq!(stays, given_up == GivenUp::ButTheFolder);
            assert_eq!(editor.editing.is_unsaved(), stays);
            assert!(!stays || self.folders_were_moved || !is_untouched);
            if some_can_stay {
                self.what_has_stayed_counts(&entry);
            }
        }
        if only_edit && given_up == GivenUp::All {
            assert!(self.vault.is_in_file(), "nothing is left to be saved");
            let step = self.vault.has_open_step(&entry);
            let had_it = !was_new && self.steps_in_file.contains(&entry);
            assert_eq!(step, had_it, "the open step");
        }
    }

    fn the_save_starts(&mut self) {
        if self.pending.is_none() {
            self.done.push("a save starts".into());
            self.pending = Some(Pending {
                generation: self.vault.generation(),
                database: self.vault.save_payload().database,
                has: self.since.len(),
                is_taken_back: false,
            });
        }
    }

    fn the_save_ends(&mut self, works: bool) {
        let Some(Pending {
            generation,
            database,
            has,
            is_taken_back,
            ..
        }) = self.pending.take()
        else {
            return;
        };
        self.done.push(format!("it ends: {works}"));
        if !works {
            return;
        }
        self.vault.note_in_file(generation);
        self.since.drain(..has);
        self.saved.extend(all_texts(&database));
        let saved = &self.saved;
        self.never_saved
            .retain(|password| !saved.contains(password));
        self.file = document(database.clone());
        self.remote = document(database.clone());
        self.file_has_more = is_taken_back;
        if is_taken_back {
            // The vault is not what the file has got.
            let edits = self.vault.unsaved.values();
            self.edits = edits.map(|it| it.number).collect();
            self.plain = self.vault.copy_without_unsaved_edits();
            return;
        }
        self.plain = document(database);
        let now = clock::now();
        for (change, entry, at) in &self.since {
            self.clock.goes_on((*at - clock::now()).num_seconds());
            change(&mut self.plain, entry);
        }
        self.clock.goes_on((now - clock::now()).num_seconds());
        self.edits = self.vault.unsaved.values().map(|it| it.number).collect();
        if self.since.is_empty() {
            self.was_full = false;
            self.folders_were_moved = false;
            self.was_merged = false;
            self.has_failed = false;
        }
        if self.has_failed {
            // It can't be done once more.
            self.plain = self.vault.copy_without_unsaved_edits();
        }
        let entry = self.entry.clone().unwrap_or_default();
        if self.dice.one_in(4) {
            self.vault.finish_step(&entry);
        }
        let entries = self.vault.database.iter_all_entries();
        let ids = entries.map(|entry| entry.id().to_string());
        // One of the password in the file waits with an edit made since.
        let waits = |entry: &str| {
            let edit = self.vault.unsaved.get(entry);
            let step = edit.and_then(|edit| edit.step.as_ref());
            step.is_some_and(|step| step.is_in(generation))
        };
        let steps = ids.filter(|entry| self.vault.has_open_step(entry) || waits(entry));
        self.steps_in_file = steps.collect();
    }

    /// The window asks before it closes an editor with changes.
    fn close(&mut self, who: usize) {
        let Some(editor) = self.editors[who].take() else {
            return;
        };
        self.done.push(format!("{who} closes"));
        let in_vault = all_texts(&self.vault.database);
        self.let_go(|typed| {
            editor.has(&typed.field, &typed.text) && !in_vault.contains(&typed.text)
        });
    }

    fn open(&mut self, who: usize) {
        self.close(who);
        self.done.push(format!("{who} opens"));
        let chances = if self.is_away { 3 } else { 6 };
        let entry = self.entry.clone().filter(|_| !self.dice.one_in(chances));
        let editing = entry.and_then(|entry| self.vault.edit_entry(&entry));
        let folder = self.a_folder();
        self.editors[who] = Some(Editor::new(editing.unwrap_or_default(), &folder));
    }

    /// No earlier password was only ever in the open vault. The one the entry
    /// has now is none, even if a version has it too.
    fn the_versions_were_saved(&self, entry: &str) {
        let Some(now) = self.vault.held(entry) else {
            return;
        };
        let versions = passwords(&self.vault, entry);
        let is_wrong = |it: &String| *it != now.password() && self.never_saved.contains(it);
        let wrong = versions.iter().position(is_wrong);
        assert_eq!(wrong, None, "no file ever had that version");
    }

    /// An entry with an edit is newer than it is without, and no version is
    /// there twice. Two that differ can be of one second: something else was
    /// changed with and without the edit then, or somebody took an edit back
    /// and the try of another editor has stayed. A merge keeps both.
    fn the_versions_are_older(&self) {
        let time = |times: &Times| times.last_modification;
        for edit in self.vault.unsaved.values().filter(|edit| !edit.is_gone()) {
            let without = edit.without.as_ref();
            let is_newer = without.is_none_or(|it| time(&edit.with.times) > time(&it.times));
            let is_known = edit.is_touched || self.was_merged;
            assert!(is_newer || is_known, "as old as without the edit");
        }
        for vault in [&self.vault, &self.plain] {
            for entry in vault.database.iter_all_entries() {
                let looks = looks(vault, &entry.id().to_string());
                for (at, look) in looks.iter().enumerate() {
                    let has_time = time(&look.times) != Some(Times::epoch());
                    let is_twice = has_time
                        && looks[at + 1..].iter().any(|it| {
                            let mut differs = look.differs_in(it).into_iter();
                            time(&it.times) == time(&look.times)
                                && differs.all(|part| part == "times")
                        });
                    assert!(!is_twice, "a version is there twice");
                }
            }
        }
    }

    fn the_vault_knows_it_without_the_edits(&mut self) {
        let mut entries = self.vault.database.iter_all_entries();
        let limit = self.limit();
        self.was_full |= entries.any(|it| versions(&it.history).count() >= limit);
        if !self.has_copies {
            self.the_versions_are_older();
        }
        for entry in self.vault.database.iter_all_entries() {
            let id = entry.id().to_string();
            let now = self.vault.held(&id).expect("it is there");
            if let Some(edit) = self.vault.unsaved.get(&id) {
                assert!(edit.with == now, "looked at last");
                let plain = self.plain.held(&id);
                let is_same = plain.is_some_and(|plain| now.is_same_as(&plain));
                assert_eq!(edit.is_gone(), is_same, "something is left of it");
            }
        }
        let as_merged = |state: State| {
            if self.was_merged {
                state.without_the_protection_of_files()
            } else {
                state
            }
        };
        let without = as_merged(State::of(&self.vault.copy_without_unsaved_edits()));
        let mut plain = as_merged(State::of(&self.plain));
        if self.folders_were_moved {
            // An entry can be in the Trash because its folder is. Then it says
            // where it came from the last time it was there by itself, and an
            // edit nobody has any more can have had a part in that.
            for (id, (_, came_from, _)) in &mut plain.entries {
                let other = without.entries.get(id);
                *came_from = other.map_or(*came_from, |(_, other, _)| *other);
            }
        }
        without.is(&plain);
        // An entry can be gone elsewhere and still be here because of an edit.
        // And only the vault knows that one is gone which an edit had made.
        let mut gone = plain.deleted.keys();
        let is_here = |id: &String| self.vault.entry_id(id).is_some();
        let is_known = gone.all(|id| without.deleted.contains_key(id) || is_here(id));
        assert!(is_known, "what is gone");
    }

    /// Whoever keeps a number to see whether something has changed goes by that.
    fn a_number_stands_for_one_state(&mut self) {
        let number = self.vault.generation();
        let now = State::of(&self.vault);
        match self.states.get(&number) {
            Some(before) => assert!(*before == now, "{number} was another state"),
            None => drop(self.states.insert(number, now)),
        }
    }

    fn nothing_that_was_typed_is_lost(&mut self) {
        let in_vault = all_texts(&self.vault.database);
        for typed in &mut self.typed {
            let Typed {
                text,
                field,
                by,
                is_let_go,
            } = typed;
            let editor = self.editors[*by].as_ref();
            if let Some(editor) = editor.filter(|editor| editor.has(field, text)) {
                assert!(
                    self.saved.contains(text) || !editor.says_it_is_saved(field, text),
                    "{by} says that the file has it, {field:?}"
                );
            } else if !*is_let_go && !in_vault.contains(text) {
                assert!(!self.is_roomy, "{field:?} of {by} is lost");
                *is_let_go = true;
            }
        }
    }

    fn remember_the_files(&mut self) {
        for vault in [&self.vault, &self.plain, &self.file, &self.remote] {
            let entries = vault.database.iter_all_entries();
            let had = entries.map(|entry| (entry.id().to_string(), password_and_files(&entry)));
            self.had_files.extend(had);
        }
    }

    /// An earlier version has the files the entry had back then, and never what
    /// the number of one stands for by now.
    fn every_version_has_its_own_files(&mut self) {
        self.remember_the_files();
        for entry in self.vault.database.iter_all_entries() {
            for version in (0..).map_while(|at| entry.historical(at)) {
                let has = (entry.id().to_string(), password_and_files(&version));
                let had_them = self.had_files.contains(&has);
                assert!(had_them, "a version with files it never had");
            }
        }
    }

    /// Every entry and earlier version has the icon it points to. Without it a
    /// merge would end the app.
    fn every_icon_is_there(&self) {
        let vaults = [
            ("vault", &self.vault),
            ("plain", &self.plain),
            ("file", &self.file),
            ("remote", &self.remote),
        ];
        for (name, vault) in vaults {
            let has = |entry: &EntryRef<'_>| match entry.icon() {
                Some(Icon::Custom(icon)) => vault.database.custom_icon(*icon).is_some(),
                _ => true,
            };
            for entry in vault.database.iter_all_entries() {
                let mut versions = (0..).map_while(|at| entry.historical(at));
                let lost = versions.position(|it| !has(&it));
                let is_there = has(&entry);
                assert!(is_there && lost.is_none(), "{name}: {is_there} {lost:?}");
            }
        }
    }

    /// Whatever has happened: what is said to be in the file is there.
    fn the_file_has_what_is_said(&self) {
        if self.vault.is_in_file() {
            let is_there = State::of(&self.vault) == State::of(&self.file);
            assert!(is_there, "it is not in the file");
        }
        let Some(entry) = self.entry.as_deref() else {
            return;
        };
        if self.vault.has_open_step(entry) {
            // If it was deleted for good and has come back, the file had it. So
            // it had if it got an edit that was taken back meanwhile.
            let file = if self.file_has_more {
                &self.plain
            } else {
                &self.file
            };
            let was_saved = |vault: &VaultDocument| {
                let in_file = vault.held(entry).or_else(|| self.vault.held(entry));
                let password = in_file.as_ref().map_or("", Held::password);
                password.starts_with("mine") && self.saved.contains(password)
            };
            assert!(was_saved(file), "the file has another");
        }
    }
}

#[test]
fn whatever_happens_nothing_is_lost_and_nothing_is_made_up() {
    let mut merges = [0; 2];
    for run in 0..RUNS {
        let mut world = World::new(run);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            world.remember_the_files();
            for _ in 0..STEPS {
                world.time_goes_by();
                let who = world.dice.below(2);
                let one_works = world.dice.one_in(6);
                match world.dice.below(16) {
                    0..=3 => world.something_elsewhere(),
                    4..=7 => world.save(who),
                    8 => world.only_type(who),
                    9 => world.give_up(who),
                    10 => world.the_save_starts(),
                    11 => world.the_save_ends(!world.is_away || one_works),
                    12 => world.the_save_ends(false),
                    13 => {
                        world.the_save_starts();
                        world.the_save_ends(!world.is_away || one_works);
                    }
                    14 => world.open(who),
                    _ => world.close(who),
                }
                for who in 0..2 {
                    if world.dice.one_in(2) {
                        world.with_editor(who, |world, editor| world.settle(editor));
                    }
                }
                world.the_vault_knows_it_without_the_edits();
                world.nothing_that_was_typed_is_lost();
                world.the_file_has_what_is_said();
                world.a_number_stands_for_one_state();
                world.every_icon_is_there();
                world.every_version_has_its_own_files();
            }
        }));
        if let Err(panic) = result {
            eprintln!("run {run}: {:?}", world.done);
            std::panic::resume_unwind(panic);
        }
        merges = [0, 1].map(|at| merges[at] + world.merges[at]);
    }
    // Without the edit it is worked out then, and nothing above looks at that.
    // Such a merge has to stay a rare one.
    let [all, failed] = merges;
    assert!(failed < all / 20, "{failed} of {all} merges");
}
