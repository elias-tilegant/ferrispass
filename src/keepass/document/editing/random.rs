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
//! - What is said to be in the file is there.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use keepass::Database;
use keepass::db::{Entry, EntryRef, Icon, Times};
use zeroize::Zeroizing;

use super::unsaved::versions;
use super::*;
use crate::domain::{CustomField, VaultGroup, VaultSnapshot};
use crate::keepass::document::clock::stopped::Clock;
use crate::keepass::document::{DecodedDatabase, EntryField, EntryFile, find_group_id};
use crate::keepass::merge::{self, Resolutions, Side};

const RUNS: u64 = 400;
const STEPS: usize = 50;

/// Not yet: a merge moves a version from one vault into the other and leaves
/// its files behind. Until it takes them along, a run with real merges has no
/// files.
const A_MERGE_KEEPS_FILES: bool = false;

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
    /// Every text that was in the file at some time.
    saved: BTreeSet<String>,
    pending: Option<Pending>,
    /// What has happened since the state the file has.
    since: Vec<(Change, String)>,
    /// The vault without the edits, before the entry was deleted for good.
    before_it_went: Option<(String, Database)>,
    /// The unsaved edits there were since the file was written.
    edits: BTreeSet<u64>,
    folders_were_moved: bool,
    /// The vault was merged with the other copy since then. Which side of an
    /// entry wins depends on its times, so the two vaults can differ.
    is_synced: bool,
    /// The versions need not be the same: one that never was in the vault can
    /// be missing, and one can be there that an edit has left behind.
    versions_can_lack: bool,
    /// Something else has happened to an entry with an edit of its files.
    /// Nothing can make a version with other files, so one that never was in
    /// the vault can be missing. The others are the ones there have to be. A
    /// full list has older ones in its place, so that is left out.
    some_are_missing: bool,
    /// A merge can leave a version twice. Then either can be the one.
    has_twins: bool,
    /// The entries that had as many versions as there is room for.
    were_full: BTreeSet<String>,
    /// The entries that have an open step in the file.
    steps_in_file: BTreeSet<String>,
    done: Vec<String>,
}

/// Forgets no version, so that it knows all that the entry has ever had.
fn without_limit(mut document: VaultDocument) -> VaultDocument {
    document.database.meta.history_max_items = Some(1000);
    document.refresh_snapshot();
    document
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
    files: BTreeMap<String, Vec<u8>>,
    picture: Option<Vec<u8>>,
    icon: Option<usize>,
}

fn look(entry: &EntryRef<'_>) -> Look {
    let files = entry
        .named_attachments()
        .map(|(name, file)| (name.to_string(), file.data.get().clone()));
    Look {
        written: Written::of(entry),
        times: entry.times.clone(),
        files: files.collect(),
        picture: entry.custom_icon().map(|icon| icon.data.clone()),
        icon: standard_icon(entry),
    }
}

impl Look {
    /// The same without its times, which another vault can have a second
    /// later, and without the order of the tags.
    pub(super) fn without_times(mut self) -> Self {
        self.times = Times::default();
        self.written.tags.sort();
        self
    }

    pub(super) fn has_no_file(&self, name: &str) -> bool {
        !self.files.contains_key(name)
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
        ];
        let parts = parts.into_iter().filter(|(_, is_same)| !is_same);
        parts.map(|(name, _)| name).collect()
    }
}

/// The entry as it is, and its earlier versions behind that.
pub(super) fn looks(document: &VaultDocument, entry: &str) -> Vec<Look> {
    let Some(id) = document.entry_id(entry) else {
        return Vec::new();
    };
    let entry = document.database.entry(id).expect("the entry");
    let mut looks = vec![look(&entry)];
    let earlier = (0..).map_while(|at| entry.historical(at));
    looks.extend(earlier.map(|version| look(&version)));
    looks
}

fn names(held: &Held) -> Vec<&str> {
    held.files.iter().map(EntryFile::name).collect()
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

/// Whether these are some of all, in the same order.
pub(super) fn are_among<T: PartialEq>(some: &[T], all: &[T]) -> bool {
    let mut all = all.iter();
    some.iter().all(|one| all.any(|other| other == one))
}

/// Whether two versions of an entry say the same and are of the same second.
fn have_twins(versions: &[(Written, Times)]) -> bool {
    let mut all = versions.iter().enumerate();
    all.any(|(at, (written, times))| {
        let mut others = versions[at + 1..].iter();
        others
            .any(|(other, at)| at.last_modification == times.last_modification && other == written)
    })
}

impl World {
    fn new(run: u64) -> Self {
        let is_roomy = run % 4 < 2;
        let (is_fast, syncs) = (run.is_multiple_of(3), run % 2 == 1);
        let clock = Clock::stop();
        let mut vault = document(Database::new());
        if is_roomy {
            vault.database.meta.history_max_items = Some(1000);
        }
        let root = vault.database.root().id().to_string();
        let mut folders = vec![root.clone()];
        for name in ["North", "South", "West"] {
            folders.push(vault.create_group(&root, name).expect("a folder"));
        }
        let entry = vault.create_entry(&folders[1], &a_draft("the first one"));
        let entry = entry.expect("an entry");
        let bin = vault.create_entry(&root, &a_draft("in the Trash"));
        vault
            .delete_entry(&bin.expect("an entry"))
            .expect("it goes into the Trash");
        vault.note_in_file(vault.generation());
        let copy = || document(vault.database.clone());
        let (plain, file, remote) = (without_limit(copy()), copy(), copy());
        let editing = vault.edit_entry(&entry).expect("the entry");
        Self {
            dice: Dice(run),
            plain,
            file,
            remote,
            editors: [Some(Editor::new(editing, &root)), None],
            entry: Some(entry),
            saved: all_texts(&vault.database),
            vault,
            folders,
            syncs,
            is_roomy,
            clock,
            is_fast,
            values: 0,
            typed: Vec::new(),
            never_saved: Vec::new(),
            pending: None,
            since: Vec::new(),
            before_it_went: None,
            edits: BTreeSet::new(),
            folders_were_moved: false,
            is_synced: false,
            versions_can_lack: false,
            some_are_missing: false,
            has_twins: false,
            were_full: BTreeSet::new(),
            steps_in_file: BTreeSet::new(),
            done: Vec::new(),
        }
    }

    /// Whether the last version in the list is the oldest one by its time too,
    /// so that a full list gives that one up. A merge dates the side that has
    /// lost far back.
    fn is_in_order(&self) -> bool {
        !self.syncs
    }

    /// Between two steps, and if it is fast, sometimes in the middle of one.
    fn time_goes_by(&mut self, is_between_steps: bool) {
        if self.is_fast {
            let seconds = i64::from(self.dice.one_in(8));
            self.clock.goes_on(seconds);
        } else if is_between_steps {
            // Not more, or a merge would not believe the times at the end of a
            // run.
            self.clock.goes_on(5);
        }
    }

    fn value(&mut self, whose: &str) -> String {
        self.values += 1;
        format!("{whose} {}", self.values)
    }

    fn has_files(&self) -> bool {
        A_MERGE_KEEPS_FILES || !self.syncs
    }

    fn a_file(&mut self, whose: &str) -> EntryFile {
        let name = self.value(whose);
        let contents = Zeroizing::new(name.clone().into_bytes());
        EntryFile::new(&name, contents).expect("it is small")
    }

    fn a_folder(&mut self) -> String {
        self.folders[self.dice.below(self.folders.len())].clone()
    }

    fn the_edit(&self) -> Option<&Unsaved> {
        self.vault.unsaved.get(self.entry.as_ref()?)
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
        let edit = self.the_edit();
        let files_differ = edit.is_some_and(|edit| {
            let without = edit.without.as_ref();
            without.is_some_and(|without| without.files != edit.with.files)
        });
        self.some_are_missing |= files_differ;
        let entry = self.entry.clone().unwrap_or_default();
        let had = self.held_texts(&entry);
        let generation = self.vault.generation();
        change(&mut self.vault, &entry);
        if self.vault.generation() == generation {
            return;
        }
        self.time_goes_by(false);
        change(&mut self.plain, &entry);
        self.since.push((Rc::new(change), entry.clone()));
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
        match self.dice.below(15) {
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

    fn another_value(&mut self) {
        let (value, file) = (self.value("theirs"), self.a_file("theirs"));
        let mut which = self.dice.below(if self.has_files() { 6 } else { 5 });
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
        let later = latest.map(|time| time + chrono::TimeDelta::seconds(1));
        theirs.times.last_modification = later;
        self.versions_can_lack = true;
        self.elsewhere("their later change wins", move |vault, entry| {
            let mut merged = vault.database.clone();
            if let Some(id) = vault.entry_id(entry) {
                let mut entry = merged.entry_mut(id).expect("the entry");
                let lost = Entry::clone(&entry);
                entry.history.get_or_insert_default().add_entry(lost);
                entry.fields.clone_from(&theirs.written.fields);
                entry.tags.clone_from(&theirs.written.tags);
                entry.times = theirs.times.clone();
                entry.move_to(theirs.group).expect("the folder is there");
                entry.previous_parent_group = theirs.previous_group;
            }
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
        self.versions_can_lack = true;
        self.elsewhere("it comes back", move |vault, _| {
            let mut copy = copy.clone();
            copy.meta.history_max_items = vault.database.meta.history_max_items;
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
                    assert!(error.contains("the same modification time"), "{error}");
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
            match self.dice.below(11) {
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
                7 if self.has_files() => {
                    if editor.form.files.is_empty() || self.dice.one_in(2) {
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

    fn save_the_form(&mut self, who: usize, editor: &mut Editor) {
        self.vault.settle_editing(&mut editor.editing);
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
        let entry = editor.entry().and_then(|entry| self.vault.held(entry));
        let typed: BTreeSet<&String> = self.typed.iter().map(|typed| &typed.text).collect();
        let has_no_file = editor.editing.in_file().is_none();
        let counts = |text: &String| has_no_file || typed.contains(text);
        let knows = |text: &String| !editor.is_behind && editor.has_shown.contains(text);
        let is_new = |text: &String| counts(text) && !knows(text);
        let mut can_stay = false;
        for version in entry.iter().flat_map(|entry| versions(&entry.history)) {
            let mut texts = version.fields.values().map(|value| value.get());
            if texts.any(is_new) {
                let password = version.get_password().unwrap_or_default();
                self.never_saved.retain(|it| it != password);
                self.versions_can_lack = true;
                can_stay = true;
            }
        }
        can_stay
    }

    fn after_a_save(&mut self, editor: &Editor, done: &EditDone) {
        let entry = editor.entry().expect("the entry").to_string();
        let password = editor.form.password.to_string();
        // One that a sync was put over can be there, and is typed once more.
        let is_there = passwords(&self.vault, &entry).contains(&password);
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
        let without = edit.and_then(|edit| edit.without.as_ref());
        if is_left && without.is_some() && !self.versions_can_lack && !self.is_synced {
            // One earlier version more: the entry without the edit.
            let limit = if self.is_roomy { 1000 } else { 10 };
            let is_untouched = self.since.is_empty();
            let seen = |document: &VaultDocument| -> Vec<Look> {
                let looks = looks(document, &entry).into_iter();
                if is_untouched {
                    looks.collect()
                } else {
                    looks.map(Look::without_times).collect()
                }
            };
            let (now, expected) = (seen(&self.vault), seen(&self.plain));
            let now = &now[1..];
            if self.some_are_missing {
                let is_right = !self.is_roomy || self.has_twins || are_among(now, &expected);
                assert!(is_right, "versions of files");
                return;
            }
            if !self.is_roomy && !self.is_in_order() {
                assert!(self.has_twins || are_among(now, &expected), "its versions");
                return;
            }
            if !self.were_full.contains(&entry) {
                let count = expected.len().min(limit);
                assert_eq!(now.len(), count, "the number of versions");
            }
            for (at, (now, expected)) in now.iter().zip(&expected).enumerate() {
                let mut differs = now.differs_in(expected);
                if self.has_twins {
                    differs.retain(|part| !["picture", "icon"].contains(part));
                }
                assert_eq!(differs, [""; 0], "version {at}");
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
        let is_full = !self.is_roomy && versions.len() >= 10;
        let was_there = passwords(&self.plain, entry).contains(&password) && !is_full;
        let is_last = plain.password() == password && (!is_full || self.is_in_order());
        if is_last || was_there {
            assert!(versions.contains(&password), "{password}: {versions:?}");
        }
    }

    fn give_up(&mut self, who: usize) {
        self.done.push(format!("{who} gives up"));
        self.with_editor(who, |world, editor| {
            if !world.has_to_wait(editor) {
                world.give_up_the_edit(editor);
            }
        });
    }

    fn give_up_the_edit(&mut self, editor: &mut Editor) {
        self.vault.settle_editing(&mut editor.editing);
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
                let earlier = versions(&without.history);
                now.chain(earlier.flat_map(|it| texts(it).collect::<Vec<_>>()))
                    .collect()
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
                self.versions_can_lack = true;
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

    fn the_save_starts(&mut self) {
        if self.pending.is_none() {
            self.done.push("a save starts".into());
            self.pending = Some(Pending {
                generation: self.vault.generation(),
                database: self.vault.save_payload().database,
                has: self.since.len(),
            });
        }
    }

    fn the_save_ends(&mut self, works: bool) {
        let Some(Pending {
            generation,
            database,
            has,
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
        self.plain = without_limit(document(database));
        for (change, entry) in &self.since {
            change(&mut self.plain, entry);
        }
        self.is_synced = false;
        self.edits = self.vault.unsaved.values().map(|it| it.number).collect();
        if self.since.is_empty() {
            self.were_full.clear();
            self.versions_can_lack = false;
            self.some_are_missing = false;
            self.has_twins = false;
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
        let entry = self.entry.clone().filter(|_| !self.dice.one_in(6));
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
        let mut earlier = versions.iter().filter(|it| *it != now.password());
        let wrong = earlier.find(|it| self.never_saved.contains(it));
        assert_eq!(wrong, None, "no file ever had it: {versions:?}");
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
                    let is_twice = looks[at + 1..].iter().any(|it| {
                        let mut differs = look.differs_in(it).into_iter();
                        time(&it.times) == time(&look.times) && differs.all(|part| part == "times")
                    });
                    assert!(!is_twice, "a version is there twice");
                }
            }
        }
    }

    fn the_vault_knows_it_without_the_edits(&mut self) {
        if self.is_synced {
            return;
        }
        let mut new = 0;
        let is_full = |entry: &EntryRef<'_>| {
            let history = entry.history.as_ref();
            history.is_some_and(|history| history.get_entries().len() >= 10)
        };
        let entries = self.vault.database.iter_all_entries();
        let entries = entries.chain(self.plain.database.iter_all_entries());
        let full = entries.filter(|entry| is_full(entry));
        self.were_full
            .extend(full.map(|entry| entry.id().to_string()));
        for vault in [&self.vault, &self.plain] {
            let entries = vault.database.iter_all_entries();
            let held = entries.filter_map(|entry| vault.held(&entry.id().to_string()));
            let edits = vault.unsaved.values();
            let without = edits.filter_map(|edit| edit.without.clone());
            self.has_twins |= held.chain(without).any(|held| {
                let earlier = versions(&held.history);
                let earlier = earlier.map(|it| (Written::of(it), it.times.clone()));
                let mut versions: Vec<_> = earlier.collect();
                versions.push((held.written.clone(), held.times.clone()));
                have_twins(&versions)
            });
        }
        if self.is_in_order() {
            self.the_versions_are_older();
        }
        let was_full = &self.were_full;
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
            assert_same(without, plain, "without the edit");
            if let Some(edit) = edit {
                let is_same = now.is_same_as(plain);
                assert_eq!(edit.is_gone(), is_same, "something is left of it");
            }
            if self.versions_can_lack {
                continue;
            }
            let earlier = |held: &Held| -> Vec<Vec<String>> {
                let versions = versions(&held.history);
                let texts = versions.map(|version| {
                    let texts = texts(version).filter(|text| !text.is_empty());
                    let mut texts: Vec<_> = texts.chain(version.tags.iter().cloned()).collect();
                    texts.sort();
                    texts
                });
                texts.collect()
            };
            // A full list gives up its oldest ones for those of the edit. They
            // can't come back once another entry has gone for good.
            let is_full = !self.is_roomy && was_full.contains(&id);
            let (now, plain) = (earlier(without), earlier(plain));
            let is_short = is_full
                && if self.is_in_order() {
                    plain.starts_with(&now)
                } else {
                    are_among(&now, &plain)
                };
            let files = |vault: &VaultDocument| {
                let looks = looks(vault, &id).into_iter().skip(1);
                looks.map(|look| look.files).collect::<Vec<_>>()
            };
            let has_older = is_full && self.some_are_missing;
            if edit.is_none() && !self.has_twins && !has_older {
                let is_same = are_among(&files(&self.vault), &files(&self.plain));
                assert!(is_same, "the files of its versions");
            }
            let is_short =
                is_short || has_older || (self.some_are_missing && are_among(&now, &plain));
            // Only a full list has lost any, so that it matters which.
            let is_twin = is_full && self.has_twins;
            let what = format!("its versions: {now:?} and not {plain:?}");
            assert!(now == plain || is_short || is_twin, "{what}");
        }
        let count = |document: &VaultDocument| document.database.num_entries();
        assert_eq!(count(&self.vault), count(&self.plain) + new);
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
                    "{by} says that the file has {text}"
                );
            } else if !*is_let_go && !in_vault.contains(text) {
                assert!(!self.is_roomy, "{text} is lost, {field:?} of {by}");
                *is_let_go = true;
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
        let Some(entry) = self.entry.as_deref() else {
            return;
        };
        if self.vault.is_in_file() {
            let is_there = looks(&self.vault, entry) == looks(&self.file, entry);
            assert!(is_there, "it is not in the file");
        }
        if self.vault.has_open_step(entry) {
            // If it was deleted for good and has come back, the file had it.
            let in_file = self.file.held(entry).or_else(|| self.vault.held(entry));
            let password = in_file.as_ref().map_or("", Held::password);
            let was_saved = password.starts_with("mine") && self.saved.contains(password);
            assert!(was_saved, "the file has {password}");
        }
    }
}

#[test]
fn whatever_happens_nothing_is_lost_and_nothing_is_made_up() {
    for run in 0..RUNS {
        let mut world = World::new(run);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for _ in 0..STEPS {
                world.time_goes_by(true);
                let who = world.dice.below(2);
                match world.dice.below(16) {
                    0..=3 => world.something_elsewhere(),
                    4..=7 => world.save(who),
                    8 => world.only_type(who),
                    9 => world.give_up(who),
                    10 => world.the_save_starts(),
                    11 => world.the_save_ends(true),
                    12 => world.the_save_ends(false),
                    13 => {
                        world.the_save_starts();
                        world.the_save_ends(true);
                    }
                    14 => world.open(who),
                    _ => world.close(who),
                }
                for editor in world.editors.iter_mut().flatten() {
                    if world.dice.one_in(2) {
                        world.vault.settle_editing(&mut editor.editing);
                    }
                }
                world.the_vault_knows_it_without_the_edits();
                world.nothing_that_was_typed_is_lost();
                world.the_file_has_what_is_said();
                world.every_icon_is_there();
            }
        }));
        if let Err(panic) = result {
            eprintln!("run {run}: {:?}", world.done);
            std::panic::resume_unwind(panic);
        }
    }
}
