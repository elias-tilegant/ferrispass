//! A file can be written, or not, or written without macOS saying that it is
//! there for good. So this saves, asks again and gives up in any order while
//! that changes, with two editors that hold the same entry, and with a save
//! that is still running when the next thing happens. Once it is over the
//! window has to warn exactly as long as something is missing, and the file has
//! to hold what the editor says.

use std::collections::BTreeSet;

use super::*;
use crate::keepass::DecodedDatabase;

const RUNS: u64 = 30;
const STEPS: usize = 25;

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
}

/// What becomes of a save.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Disk {
    Works,
    Fails,
    /// The file is written, and macOS does not confirm it. Nor does it answer
    /// when it is asked again.
    IsSilent,
}

#[derive(Default)]
struct Shown {
    here: String,
    in_the_other: String,
}

struct World {
    dice: Dice,
    bench: Bench,
    /// Another editor of the same entry.
    other: Option<EditSession>,
    /// The password the vault had when each of the two last read the entry.
    shown: Shown,
    disk: Disk,
    /// The file has a state that macOS has not confirmed.
    waits: bool,
    /// Somebody has asked for a save that did not work. They can be told so
    /// although the file has everything.
    asked_in_vain: bool,
    /// Whether the form is as it was when it was last saved.
    is_as_saved: bool,
    /// Whether nothing has changed the entry since the editor last read it.
    is_current: bool,
    /// Every password that was in the file at some time, or may be there as
    /// an earlier one.
    were_in_file: BTreeSet<String>,
    /// Those a merge was put over while the file did not have them. They are
    /// earlier versions, and go with the edit they came from.
    lost_to_a_merge: BTreeSet<String>,
    /// Those of them that stay for good: an editor that had never shown them
    /// went on with the entry, and nothing else has them.
    left_behind: BTreeSet<String>,
    done: Vec<String>,
}

impl World {
    fn new(run: u64, cx: &mut TestAppContext) -> Self {
        let mut bench = bench(cx);
        bench.state.update(cx, |state, _| {
            let kdf = keepass::config::KdfConfig::Aes { rounds: 10 };
            let document = state.document_for_test();
            let mut database = document.database().clone();
            database.config.kdf_config = kdf;
            document.replace_database(DecodedDatabase::new(database, document.known_icons()));
            document.note_in_file(document.generation());
        });
        bench.repair(cx);
        bench.save(cx);
        cx.run_until_parked();
        let mut world = Self {
            dice: Dice(run),
            bench,
            other: None,
            shown: Shown::default(),
            disk: Disk::Works,
            waits: false,
            asked_in_vain: false,
            is_as_saved: true,
            is_current: true,
            were_in_file: BTreeSet::from(["in the file".to_string()]),
            lost_to_a_merge: BTreeSet::new(),
            left_behind: BTreeSet::new(),
            done: Vec::new(),
        };
        world.shown.here = world.bench.password(cx);
        world.nothing_is_missing_without_a_word(cx);
        world
    }

    fn step(&mut self, number: usize, cx: &mut TestAppContext) {
        let step = self.dice.below(15);
        if step >= 9 {
            // The file is another one afterwards, and a real sync waits for a
            // save that is running.
            self.the_save_ends(cx);
        }
        let what = match step {
            0..=2 => "types and saves",
            3 => "saves again",
            4 => "types it back and saves",
            5 | 6 => "gives up",
            7 => "asks for a save",
            8 => "a star",
            9 => "a sync",
            10 | 11 => "the disk",
            _ => "the other editor",
        };
        self.done.push(what.to_string());
        match step {
            0..=2 => {
                let password = format!("mine {number}");
                self.type_and_save(Some(password), cx);
            }
            3 => self.type_and_save(None, cx),
            4 => {
                let in_file = self.bench.editor.fields_in_file().password.to_string();
                self.type_and_save(Some(in_file), cx);
            }
            5 | 6 => {
                let versions = self.bench.earlier_passwords(cx);
                let is_done = self.bench.discard(cx);
                assert!(is_done || self.is_running(cx), "no save is on its way");
                if is_done {
                    let shown = std::mem::take(&mut self.shown.here);
                    self.shown.here = self.goes_on(&shown, &versions, cx);
                }
                self.is_as_saved = true;
                self.is_current |= is_done;
            }
            7 => {
                let state = &self.bench.state;
                state.update(cx, |state, cx| state.save_on_request(cx));
                self.asked_in_vain = self.disk == Disk::Fails;
            }
            8 => {
                let entry = self.bench.entry.clone();
                self.bench.state.update(cx, |state, cx| {
                    state.toggle_starred(&entry, cx).expect("the entry");
                });
            }
            9 => {
                // The merge keeps what it was put over as an earlier version.
                self.lost_to_a_merge.insert(self.bench.password(cx));
                self.bench.sync_brings(cx, &format!("theirs {number}"));
                self.is_current = false;
                self.bench
                    .state
                    .update(cx, |state, cx| state.save_async(cx));
            }
            10 | 11 => {
                let disks = [Disk::Works, Disk::Fails, Disk::IsSilent];
                self.disk = disks[self.dice.below(3)];
                let there = match self.disk {
                    Disk::Fails => AWAY.into(),
                    Disk::Works | Disk::IsSilent => self.bench.there(),
                };
                self.bench.point_to(cx, there);
                self.done.push(format!("{:?}", self.disk));
            }
            _ => self.use_the_other_one(number, cx),
        }
        if self.is_running(cx) && self.disk != Disk::Fails {
            // The next save can start before anybody looks at the file.
            self.were_in_file.insert(self.bench.password(cx));
        }
        if self.dice.below(3) > 0 {
            self.the_save_ends(cx);
            self.nothing_is_missing_without_a_word(cx);
        }
    }

    /// An editor that had last read the password `shown` has saved the entry or
    /// given it up. It has cleared nothing away that it never showed. Returns
    /// what it shows now.
    fn goes_on(&mut self, shown: &str, before: &[String], cx: &mut TestAppContext) -> String {
        let versions = self.bench.earlier_passwords(cx);
        for lost in self.lost_to_a_merge.iter().filter(|it| *it != shown) {
            let is_left = !before.contains(lost) || versions.contains(lost);
            assert!(is_left, "nobody has shown it, and it is gone");
            self.left_behind.insert(lost.clone());
        }
        self.bench.password(cx)
    }

    fn is_running(&self, cx: &mut TestAppContext) -> bool {
        let state = &self.bench.state;
        state.read_with(cx, |state, _| !state.saves_in_flight.is_empty())
    }

    /// The other editor was opened some time ago and may have seen nothing of
    /// what has happened since.
    fn use_the_other_one(&mut self, number: usize, cx: &mut TestAppContext) {
        let Some(mut other) = self.other.take() else {
            let state = &self.bench.state;
            self.other = state.read_with(cx, |state, _| state.open_editor(&self.bench.entry));
            self.shown.in_the_other = self.bench.password(cx);
            return;
        };
        let state = self.bench.state.clone();
        let shown = std::mem::take(&mut self.shown.in_the_other);
        let versions = self.bench.earlier_passwords(cx);
        if self.dice.below(4) == 0 {
            let discarded = state.update(cx, |state, cx| state.discard_editor(&mut other, cx));
            let is_done = discarded.expect("it works") == EditorDiscard::Done;
            self.is_current &= !is_done;
            if is_done {
                self.goes_on(&shown, &versions, cx);
            }
            return;
        }
        self.shown.in_the_other.clone_from(&shown);
        let in_file = other.fields_in_file().password.to_string();
        let password = match self.dice.below(3) {
            0 => in_file.clone(),
            _ => format!("other {number}"),
        };
        other.set_text(EntryField::Password, &password);
        for _ in 0..5 {
            let saved = state.update(cx, |state, cx| state.save_editor(&mut other, None, cx));
            match saved.expect("no field is wrong") {
                EditorSave::Ask(questions) => {
                    let take_other = self.dice.below(3) == 0;
                    for question in &questions {
                        other.answer(question, take_other);
                    }
                    // Whoever has read the question can change his mind.
                    if self.dice.below(3) == 0 {
                        other.set_text(EntryField::Password, &in_file);
                    }
                }
                EditorSave::StillSaving => {
                    assert!(self.is_running(cx), "no save is on its way");
                    break;
                }
                saved => {
                    assert!(matches!(saved, EditorSave::Done(_)), "{saved:?}");
                    self.is_current = false;
                    self.shown.in_the_other = self.goes_on(&shown, &versions, cx);
                    break;
                }
            }
        }
        self.other = Some(other);
    }

    fn type_and_save(&mut self, password: Option<String>, cx: &mut TestAppContext) {
        if let Some(password) = password {
            self.bench.editor.set_text(EntryField::Password, &password);
        }
        let versions = self.bench.earlier_passwords(cx);
        for _ in 0..5 {
            match self.bench.save(cx) {
                EditorSave::Ask(questions) => {
                    let take_other = self.dice.below(2) == 0;
                    for question in &questions {
                        self.bench.editor.answer(question, take_other);
                    }
                    self.is_as_saved = false;
                }
                EditorSave::StillSaving => {
                    assert!(self.is_running(cx), "no save is on its way");
                    self.is_as_saved = false;
                    return;
                }
                saved => {
                    assert!(matches!(saved, EditorSave::Done(_)), "{saved:?}");
                    self.is_as_saved = true;
                    self.is_current = true;
                    let shown = std::mem::take(&mut self.shown.here);
                    self.shown.here = self.goes_on(&shown, &versions, cx);
                    return;
                }
            }
        }
        panic!("it never stops asking");
    }

    /// Lets whatever was started come to its end.
    fn the_save_ends(&mut self, cx: &mut TestAppContext) {
        let is_running = self.is_running(cx);
        let folder = self.bench.folder.path().to_path_buf();
        let mode = |mode: u32| {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&folder, mode).expect("the folder's permissions");
        };
        // Files can be made and renamed in it, and it can't be opened.
        mode(if self.disk == Disk::IsSilent {
            0o300
        } else {
            0o700
        });
        cx.run_until_parked();
        mode(0o700);
        if is_running && self.disk != Disk::Fails {
            self.waits = self.disk == Disk::IsSilent;
            self.asked_in_vain = false;
        }
    }

    fn nothing_is_missing_without_a_word(&mut self, cx: &mut TestAppContext) {
        let (waits, asked_in_vain) = (self.waits, self.asked_in_vain);
        let is_in_file = self.bench.state.update(cx, |state, _| {
            let is_in_file = state.document_for_test().is_in_file();
            let is_warned = state.save_trouble().is_some();
            let has_to_warn = waits || !is_in_file;
            if !(asked_in_vain && is_warned) {
                assert_eq!(is_warned, has_to_warn, "in file: {is_in_file}");
            }
            assert_eq!(
                state.unpersisted_vault_sessions.len(),
                usize::from(is_warned)
            );
            is_in_file
        });

        let file = KeePassRepository::open_with_password(self.bench.there(), "pw");
        let file = file.expect("it opens");
        let entry = file.database().iter_all_entries().next().expect("an entry");
        let in_file = entry.get_password().unwrap_or_default().to_string();
        self.were_in_file.insert(in_file.clone());
        for version in entry.history.iter().flat_map(|it| it.get_entries()) {
            let password = version.get_password().unwrap_or_default();
            // Those of the other device were in the file there.
            let has_lost = self.lost_to_a_merge.contains(password);
            let is_theirs = password.starts_with("theirs");
            let is_left = self.left_behind.contains(password);
            let was_in_file = self.were_in_file.contains(password);
            assert!(
                was_in_file || is_theirs || has_lost || is_left,
                "a version no file ever had"
            );
            self.were_in_file.insert(password.to_string());
        }
        // Without an edit that waits the vault has nothing else either: it was
        // saved, or somebody has given it up who had shown it.
        let waits = self.bench.state.update(cx, |state, _| {
            let document = state.document_for_test();
            document.has_unsaved_edit(&self.bench.entry)
        });
        if !waits {
            self.lost_to_a_merge.clear();
            for password in self.bench.earlier_passwords(cx) {
                let is_known = self.were_in_file.contains(&password);
                let is_theirs = password.starts_with("theirs");
                let is_left = self.left_behind.contains(&password);
                assert!(
                    is_known || is_theirs || is_left,
                    "a version of what was given up"
                );
            }
        }

        // The file is the judge, whatever anybody says.
        if is_in_file {
            assert_eq!(self.bench.password(cx), in_file, "it is not in the file");
        }

        let now = self.bench.now(cx);
        let editor = &self.bench.editor;
        if matches!(now, EditorState::OnItsWay | EditorState::NotSaved(_)) {
            let saved = editor.editing.in_vault().expect("it was saved").fields();
            let password = saved.password.to_string();
            assert_eq!(
                password,
                self.bench.password(cx),
                "{now:?}, and is not there"
            );
        }
        let says = editor.fields_in_file().password.to_string();
        if is_in_file && self.is_current && self.is_as_saved {
            assert_eq!(*editor.text(EntryField::Password), in_file);
        }
        if self.is_current {
            // A sync that is not in the file yet counts as what it will have.
            assert!(
                says == in_file || says.starts_with("theirs"),
                "it says that the file has something else"
            );
        }
        let typed = editor.text(EntryField::Password).to_string();
        let has_all = self.bench.vault_has_all(cx);
        if typed == self.bench.password(cx) {
            assert!(has_all, "what was typed is in the vault");
        } else if has_all {
            assert!(!editor.has_changes(), "what was typed would be lost");
        }
        if self.is_as_saved {
            assert_eq!(now == EditorState::InFile, !editor.has_changes(), "{now:?}");
        }
    }
}

#[gpui::test]
fn whatever_the_disk_does_the_window_says_what_is_missing(cx: &mut TestAppContext) {
    for run in 0..RUNS {
        let mut world = World::new(run, cx);
        for number in 0..STEPS {
            let step = std::panic::AssertUnwindSafe(|| world.step(number, cx));
            if let Err(panic) = std::panic::catch_unwind(step) {
                eprintln!("run {run}: {:?}", world.done);
                std::panic::resume_unwind(panic);
            }
        }
    }
}
