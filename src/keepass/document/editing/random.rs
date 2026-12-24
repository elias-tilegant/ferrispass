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

use super::*;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::document::clock::{self, stopped::Clock};
use crate::keepass::document::{DecodedDatabase, EntryField, find_group_id, history_cap};
use crate::keepass::merge::{self, Resolutions, Side};
use crate::keepass::{BroughtBack, history};

const RUNS: u64 = 400;
const STEPS: usize = 50;

/// How many versions a vault keeps that is not roomy. So few that an edit
/// often pushes one out.
const FEW: isize = 4;

/// Always the same numbers for the same run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    fn one_in(&mut self, chances: usize) -> bool {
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
    /// The entries with an edit that is in it.
    edits: Vec<String>,
    /// That edit was taken back since.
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
    /// Whether this run has real merges.
    syncs: bool,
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
    /// The unsaved edits there were since the file was written.
    edits: BTreeSet<u64>,
    folders_were_moved: bool,
    /// The entry had versions twice before anybody edited it.
    has_copies: bool,
    /// The vault was merged with the other copy since then. Which side of an
    /// entry wins depends on its times, so the two vaults can differ.
    is_synced: bool,
    /// An edit has left versions behind that the entry does not have without
    /// it.
    versions_can_differ: bool,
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
#[derive(PartialEq)]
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
    Look {
        written: Written::of(entry),
        times: entry.times.clone(),
        files: files.collect(),
        picture: entry.custom_icon().map(|icon| icon.data.clone()),
        icon: standard_icon(entry),
        rest: format!("{rest:?}"),
    }
}

impl Look {
    /// The same without its times, which another vault can have a second
    /// later, and without the order of the tags. The rest has times too.
    pub(super) fn without_times(mut self) -> Self {
        self.times = Times::default();
        self.rest.clear();
        self.written.tags.sort();
        self
    }

    pub(super) fn picture(&self) -> Option<&[u8]> {
        self.picture.as_deref()
    }

    /// One change of the entry, if it has another picture.
    fn gives_its_picture(&self, vault: &mut VaultDocument, entry: &str) {
        let Some(now) = looks(vault, entry).into_iter().next() else {
            return;
        };
        if (&now.picture, now.icon) == (&self.picture, self.icon) {
            return;
        }
        if let Some(picture) = &self.picture {
            let set = vault.set_entry_custom_icon(entry, picture.clone());
            set.expect("the entry");
            return;
        }
        let id = vault.entry_id(entry).expect("the entry");
        let mut entry = vault.database.entry_mut(id).expect("the entry");
        history::archive(&mut entry);
        match self.icon {
            Some(icon) => entry.set_icon_builtin(icon),
            None => entry.set_icon_none(),
        }
        let changed_at = next_change_time(entry.times.last_modification);
        entry.times.last_modification = Some(changed_at);
        vault.refresh_snapshot();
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

/// All that a file would have of a vault but for its settings.
#[derive(PartialEq)]
struct State {
    /// With the folder each is in and the one it was in before.
    entries: BTreeMap<String, (GroupId, Option<GroupId>, Vec<Look>)>,
    folders: BTreeMap<String, (Option<GroupId>, Option<GroupId>, Times)>,
    deleted: BTreeMap<String, Option<chrono::NaiveDateTime>>,
}

impl State {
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
    // One that has lost a merge somebody had to decide. All that an editor has
    // to do to get the same entry once more is to set the tag.
    if dice.one_in(3) {
        let mut lost = Entry::clone(&entry);
        lost.history = None;
        lost.tags.push("a".into());
        lost.times.last_modification = Some(Times::epoch());
        all.insert(dice.below(all.len() + 1), lost);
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

impl World {
    fn new(run: u64) -> Self {
        let is_roomy = run % 4 < 2;
        let (is_fast, syncs) = (run.is_multiple_of(3), run % 2 == 1);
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
            syncs,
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
            edits: BTreeSet::new(),
            folders_were_moved: false,
            has_copies,
            is_synced: false,
            versions_can_differ: false,
            was_full: false,
            steps_in_file: BTreeSet::new(),
            file_has_more: false,
            states: BTreeMap::new(),
            had_files,
            done: Vec::new(),
        }
    }

    /// Whether the last version in the list is the oldest one by its time too,
    /// so that a full list gives that one up. A merge dates the side that has
    /// lost far back.
    fn is_in_order(&self) -> bool {
        !self.syncs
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
            19 => self.a_version_is_deleted(),
            18 if self.is_roomy => {}
            18 => {
                let limit = self.dice.below(6) as isize;
                self.elsewhere("another limit", move |vault, _| {
                    vault.database.meta.history_max_items = Some(limit);
                    // Only a merge brings one, and that looks at all entries.
                    history::enforce_limits(&mut vault.database);
                    vault.refresh_snapshot();
                });
            }
            15..=17 => self.elsewhere("other numbers", |vault, _| {
                let other = with_other_numbers(vault.database.clone());
                let other = DecodedDatabase::new(other, vault.known_icons());
                vault.replace_database(other);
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
                let gone = vault.delete_entry_permanent(&other.expect("an entry"));
                gone.expect("it goes");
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
                self.elsewhere("for good", |vault, entry| {
                    let _ = vault.delete_entry_permanent(entry);
                });
            }
            // Not together with a real one: the version it adds has the time of
            // another, and a merge can't rank those.
            _ if self.syncs => self.sync(),
            12 => self.it_comes_back(),
            13 => self.their_change_wins(),
            _ => self.another_value(),
        }
    }

    /// On another device, and the versions that are only there because of an
    /// edit are not known there. A version is known by its time, so nothing
    /// happens if the same one is of another second without the edits.
    fn a_version_is_deleted(&mut self) {
        let entry = self.entry.clone().unwrap_or_default();
        let mut versions = looks(&self.plain, &entry);
        let earlier = self.vault.unsaved.get(&entry).map(Unsaved::earlier);
        let differs = earlier.is_some_and(|earlier| {
            let plain = versions.iter().skip(1).map(|it| it.times.last_modification);
            !earlier.iter().map(Version::time).eq(plain)
        });
        if differs || versions.len() < 2 {
            return;
        }
        let gone = versions.remove(1 + self.dice.below(versions.len() - 1));
        // Whoever deletes it wants to be rid of what is in it.
        let had: BTreeSet<_> = gone
            .written
            .fields
            .values()
            .map(|it| it.get().clone())
            .collect();
        self.let_go(|typed| had.contains(&typed.text));
        self.elsewhere("a version is deleted", move |vault, entry| {
            let mut versions = looks(vault, entry).into_iter().skip(1);
            let at = versions.position(|version| version == gone);
            let (Some(at), Some(id)) = (at, vault.entry_id(entry)) else {
                return;
            };
            let mut entry = vault.database.entry_mut(id).expect("the entry");
            let mut stay = None;
            let all: Vec<Entry> = self::versions(&entry.history).cloned().collect();
            for (place, version) in all.into_iter().enumerate().rev() {
                if place != at {
                    add_version(&mut stay, version);
                }
            }
            entry.history = stay;
            vault.refresh_snapshot();
        });
    }

    /// Somebody gives the entry back what an earlier version holds. If only a
    /// try has made that one, it is still the edit. Then nothing but its picture
    /// comes back without the edit, because no editor changes that.
    fn a_version_comes_back(&mut self) {
        let entry = self.entry.clone().unwrap_or_default();
        let earlier = |vault: &VaultDocument, entry: &str| {
            let versions = looks(vault, entry).into_iter().skip(1);
            versions.map(Look::without_times)
        };
        let mut versions: Vec<Look> = earlier(&self.vault, &entry).collect();
        if versions.is_empty() {
            return;
        }
        let back = versions.swap_remove(self.dice.below(versions.len()));
        let is_a_try = !earlier(&self.plain, &entry).any(|version| version == back);
        // Nothing comes back to an entry in the Trash. The edit can have taken
        // it out, and then this is no change that can happen to both.
        let held = self.plain.held(&entry);
        if !is_a_try && held.is_some_and(|held| held.was_in_trash) {
            return;
        }
        // One that a try has left behind for good can be either.
        if is_a_try && self.versions_can_differ {
            return;
        }
        let what = if is_a_try {
            "a try comes back"
        } else {
            "a version comes back"
        };
        self.elsewhere(what, move |vault, entry| {
            let number = earlier(vault, entry).position(|version| version == back);
            let Some(number) = number else {
                back.gives_its_picture(vault, entry);
                return;
            };
            let seen = vault.versions(entry, 0).expect("the entry").seen;
            let came = vault.bring_back(entry, number, seen, true);
            assert!(!matches!(came, Ok(BroughtBack::Changed) | Err(_)));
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

    /// A merge with a copy where the entry was changed later. There the later
    /// change wins without a question, and what was here is an earlier
    /// version. The other copy has never seen the edits.
    fn their_change_wins(&mut self) {
        let entry = self.entry.clone().unwrap_or_default();
        let (Some(mut theirs), Some(ours)) = (self.plain.held(&entry), self.vault.held(&entry))
        else {
            return;
        };
        if theirs.files != ours.files {
            return;
        }
        let value = self.value("remote");
        if self.dice.one_in(2) {
            let value = keepass::db::Value::protected(value);
            theirs.written.fields.insert("Password".into(), value);
        } else {
            let value = keepass::db::Value::unprotected(value);
            theirs.written.fields.insert("UserName".into(), value);
        }
        let latest = theirs
            .times
            .last_modification
            .max(ours.times.last_modification);
        let is_same_second = self.dice.one_in(2);
        let after = chrono::TimeDelta::seconds(i64::from(!is_same_second));
        theirs.times.last_modification = latest.map(|time| time + after);
        let folder = self.a_folder();
        let folder = find_group_id(&self.vault.database, &folder);
        let folder = folder.filter(|folder| !self.vault.is_in_trash(*folder));
        // Out of the Trash into the folder the edit had put it into looks as
        // if it was taken back. And if it is moved there in the same second,
        // it looks as if nothing had been done.
        let is_clear =
            |folder: &GroupId| !ours.was_in_trash && !(is_same_second && *folder == ours.group);
        if let Some(folder) = folder.filter(|it| is_clear(it) && self.dice.one_in(2)) {
            let latest = theirs.times.location_changed;
            let latest = latest.max(ours.times.location_changed);
            theirs.times.location_changed = latest.map(|time| time + after);
            theirs.group = folder;
        }
        self.elsewhere("their later change wins", move |vault, entry| {
            let mut merged = vault.database.clone();
            if let Some(id) = vault.entry_id(entry) {
                let mut entry = merged.entry_mut(id).expect("the entry");
                let mut lost = Entry::clone(&entry);
                // Somebody had to decide.
                if lost.times.last_modification >= theirs.times.last_modification {
                    lost.times.last_modification = Some(Times::epoch());
                }
                add_version(&mut entry.history, lost);
                entry.fields.clone_from(&theirs.written.fields);
                entry.tags.clone_from(&theirs.written.tags);
                entry.times = theirs.times.clone();
                entry.move_to(theirs.group).expect("the folder is there");
                entry.previous_parent_group = theirs.previous_group;
            }
            history::enforce_limits(&mut merged);
            let merged = DecodedDatabase::new(merged, vault.known_icons());
            vault.replace_database(merged);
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
            let copy = DecodedDatabase::new(copy, vault.known_icons());
            vault.replace_database(copy);
        });
    }

    /// The other device changes something, and then the copies are merged. The
    /// file gets the result at once, or not yet.
    fn sync(&mut self) {
        if self.pending.is_some() {
            return;
        }
        self.done.push("sync".into());
        let value = self.value("remote");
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
        let side = if self.dice.one_in(2) {
            Side::Local
        } else {
            Side::Remote
        };
        let merge = |vault: &VaultDocument| {
            let report = merge::diff(&vault.database, &self.remote.database);
            let conflicts = report.conflicts.iter();
            let picks = conflicts.map(|conflict| (conflict.id.clone(), side));
            let picks = Resolutions::for_entries(picks.collect());
            let merged =
                merge::apply_picks(&vault.database, &self.remote.database, &picks, &report);
            match merged {
                Ok(merged) => Some(DecodedDatabase::new(merged, vault.known_icons())),
                Err(error) => {
                    let error = error.to_string();
                    // Deleted here and changed there in the same second.
                    let is_known = error.contains("the same modification time");
                    assert!(is_known, "a merge that fails");
                    None
                }
            }
        };
        let (Some(vault), Some(plain)) = (merge(&self.vault), merge(&self.plain)) else {
            return;
        };
        let entries = self.vault.database.iter_all_entries();
        let entries: Vec<String> = entries.map(|entry| entry.id().to_string()).collect();
        let had: Vec<_> = entries
            .iter()
            .map(|entry| (entry, self.held_texts(entry)))
            .collect();
        let is_written = self.dice.one_in(2);
        if is_written {
            self.vault.note_in_file(self.vault.generation());
        }
        self.vault.replace_database(vault);
        self.plain.replace_database(plain);
        self.is_synced = true;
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
        let text = self.value("mine");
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
            self.what_this_editor_has_never_shown_can_stay(editor);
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
            } else if others.any(|it| !is_there_anyway.contains(&it) && !knows(&it)) {
                can_stay = true;
            }
        }
        self.versions_can_differ |= can_stay;
        can_stay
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
        let can_differ = self.versions_can_differ || self.is_synced;
        if is_left && is_tried && has_been_there && !can_differ {
            // One earlier version more: the entry without the edit. If there is
            // no room for that, the same one goes as with any other change.
            let mut changed = document(self.plain.database.clone());
            let id = changed.entry_id(&entry).expect("the entry");
            let mut now = changed.database.entry_mut(id).expect("the entry");
            history::archive(&mut now);
            let is_untouched = self.since.is_empty() && !self.file_has_more;
            let seen = |document: &VaultDocument| -> Vec<Look> {
                let looks = looks(document, &entry).into_iter();
                if is_untouched {
                    looks.collect()
                } else {
                    looks.map(Look::without_times).collect()
                }
            };
            let (now, expected) = (seen(&self.vault), seen(&changed));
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
        let keeps_the_last = !is_full || (self.is_in_order() && self.limit() > 0);
        let is_last = plain.password() == password && keeps_the_last;
        if is_last || was_there {
            let is_there = versions.contains(&password);
            assert!(is_there, "not in {} versions", versions.len());
        }
    }

    fn give_up(&mut self, who: usize) {
        self.done.push(format!("{who} gives up"));
        let was_taken_back = self.file_has_more_soon();
        self.with_editor(who, |world, editor| {
            if !world.has_to_wait(editor) {
                world.give_up_the_edit(editor);
            } else if world.is_all_that_is_written(editor) {
                world.done.push("while it is saved".into());
                if world.dice.one_in(2) {
                    world.give_up_the_edit(editor);
                } else {
                    world.type_it_back(editor);
                }
                if let Some(pending) = &mut world.pending {
                    pending.is_taken_back = true;
                }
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
        let is_untouched = self.since.is_empty() && !self.is_synced;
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
                // In the Trash, because something else changed it.
                assert!(is_touched);
                assert!(some_can_stay || passwords(&self.vault, &entry).is_empty());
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
            assert!(!stays || self.folders_were_moved || self.is_synced);
        }
        if only_edit && given_up == GivenUp::All {
            assert!(self.vault.is_in_file(), "nothing is left to be saved");
            let step = self.vault.has_open_step(&entry);
            let had_it = !was_new && self.steps_in_file.contains(&entry);
            assert_eq!(step, had_it, "the open step");
        }
    }

    /// Whether the save that is running has this edit and no other one.
    fn is_all_that_is_written(&self, editor: &Editor) -> bool {
        let written = self.pending.iter().flat_map(|pending| &pending.edits);
        let edit = editor.entry().and_then(|id| self.vault.unsaved.get(id));
        written.eq(editor.entry())
            && edit.is_some_and(|edit| {
                editor.editing.has_part_in(edit) && editor.editing.as_of >= edit.generation
            })
    }

    fn type_it_back(&mut self, editor: &mut Editor) {
        let id = editor.entry().expect("the entry");
        let edit = self.vault.unsaved.get(id).expect("the edit");
        let is_untouched = edit.generation == self.vault.generation();
        let in_file = editor.editing.in_file().cloned();
        let is_outside = |it: &OpenedEntry| {
            let folder = find_group_id(&self.vault.database, it.group_id());
            folder.is_some_and(|folder| !self.vault.is_in_trash(folder))
        };
        let in_file = in_file.filter(|it| is_untouched && is_outside(it));
        let Some(in_file) = in_file else {
            self.give_up_the_edit(editor);
            return;
        };
        let had = self.held_texts(in_file.entry_id());
        self.let_go(|typed| had.contains(&typed.text) || editor.has(&typed.field, &typed.text));
        editor.form = in_file.fields().clone();
        editor.folder = in_file.group_id().to_string();
        let editing = &mut editor.editing;
        let saved = self
            .vault
            .save_editing(editing, &editor.form, &editor.folder, None, false);
        assert!(matches!(saved, Ok(EditOutcome::Done(_))), "{saved:?}");
        assert!(!editor.editing.is_unsaved(), "typed back");
        editor.show();
        self.the_other_one_is_behind();
    }

    fn the_save_starts(&mut self) {
        if self.pending.is_none() {
            self.done.push("a save starts".into());
            self.pending = Some(Pending {
                generation: self.vault.generation(),
                database: self.vault.save_payload().database,
                has: self.since.len(),
                edits: self.vault.unsaved.keys().cloned().collect(),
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
            // The vault is not what the file has got, and nobody has an edit
            // of it.
            let edits = self.vault.unsaved.values();
            self.edits = edits.map(|it| it.number).collect();
            return;
        }
        self.plain = document(database);
        let now = clock::now();
        for (change, entry, at) in &self.since {
            self.clock.goes_on((*at - clock::now()).num_seconds());
            change(&mut self.plain, entry);
        }
        self.clock.goes_on((now - clock::now()).num_seconds());
        self.is_synced = false;
        self.edits = self.vault.unsaved.values().map(|it| it.number).collect();
        if self.since.is_empty() {
            self.versions_can_differ = false;
            self.was_full = false;
            self.folders_were_moved = false;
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
            assert!(is_newer || edit.is_touched, "as old as without the edit");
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
        if self.is_synced {
            return;
        }
        let mut new = 0;
        if self.is_in_order() && !self.has_copies {
            self.the_versions_are_older();
        }
        for entry in self.vault.database.iter_all_entries() {
            let id = entry.id().to_string();
            let now = self.vault.held(&id).expect("it is there");
            let plain = self.plain.held(&id);
            let edit = self.vault.unsaved.get(&id);
            let without = edit.map_or(Some(&now), |edit| edit.without.as_ref());
            assert!(edit.is_none_or(|edit| edit.with == now), "looked at last");
            let (Some(without), Some(plain)) = (without, &plain) else {
                assert!(without.is_none() && plain.is_none(), "only one has it");
                new += 1;
                continue;
            };
            let mut looks = without.clone();
            if self.folders_were_moved {
                // It can be in the Trash because its folder is. Then it says
                // where it came from the last time it was there by itself, and
                // an edit nobody has any more can have had a part in that.
                looks.previous_group = plain.previous_group;
            }
            assert_same(&looks, plain, "without the edit");
            let times = |held: &Held| {
                let times = &held.times;
                [times.last_modification, times.location_changed]
            };
            let (is, would_be) = (times(without), times(plain));
            assert!(
                is[0] >= would_be[0] && is[1] >= would_be[1],
                "older than without the edit: {is:?} {would_be:?}"
            );
            if let Some(edit) = edit {
                let is_same = now.is_same_as(plain);
                assert_eq!(edit.is_gone(), is_same, "something is left of it");
            }
            if self.versions_can_differ {
                continue;
            }
            let of = |vault: &VaultDocument| {
                let looked_at = vault.look_at(&id, &mut Contents::default());
                looked_at.expect("the entry").1
            };
            let says = |vault: &VaultDocument, versions: Vec<Version>| -> Vec<_> {
                let versions = versions.iter().map(|version| {
                    let texts = texts(&version.entry).filter(|text| !text.is_empty());
                    let tags = version.entry.tags.iter().cloned();
                    let mut texts: Vec<_> = texts.chain(tags).collect();
                    texts.sort();
                    let files = version.files.iter().map(|file| {
                        let value = file.value();
                        let contents = String::from_utf8_lossy(value.get()).into_owned();
                        (file.name().to_string(), value.is_protected(), contents)
                    });
                    let picture = match version.entry.icon() {
                        Some(Icon::Custom(icon)) => vault.database.custom_icon(*icon),
                        _ => None,
                    };
                    let picture = picture.map(|picture| picture.data.clone());
                    (texts, files.collect::<Vec<_>>(), picture)
                });
                versions.collect()
            };
            let now = edit.map_or_else(|| of(&self.vault), Unsaved::earlier);
            let (now, plain) = (says(&self.vault, now), says(&self.plain, of(&self.plain)));
            assert_eq!(now, plain, "its versions");
        }
        let count = |document: &VaultDocument| document.database.num_entries();
        assert_eq!(count(&self.vault), count(&self.plain) + new);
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
        if self.is_synced {
            // A file that the edit removed and that a sync does not bring
            // either counts as removed by the edit. Without that the entry
            // still has it.
            for (id, edit) in &self.vault.unsaved {
                let has = edit.without.as_ref().map(|without| {
                    let files = without.files.iter();
                    let files = files.map(|file| {
                        let name = file.name().to_string();
                        (name, file.value().get().clone())
                    });
                    let mut files: Vec<_> = files.collect();
                    files.sort_unstable();
                    (id.clone(), (without.password().to_string(), files))
                });
                self.had_files.extend(has);
            }
        }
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
            // The vault can have kept its own where the one without the edit
            // took what a sync brought.
            let kept_its_own = self.is_synced && was_saved(&self.file);
            assert!(was_saved(file) || kept_its_own, "the file has another");
        }
    }
}

#[test]
fn whatever_happens_nothing_is_lost_and_nothing_is_made_up() {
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
    }
}
