//! A file can be written, or not, or written without macOS saying that it is
//! there for good. So this saves, asks again and gives up in any order while
//! that changes. After each step the window has to warn exactly as long as
//! something is missing, and the file has to hold what the editor says.

use std::collections::BTreeSet;

use super::*;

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

struct World {
    dice: Dice,
    bench: Bench,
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
            disk: Disk::Works,
            waits: false,
            asked_in_vain: false,
            is_as_saved: true,
            is_current: true,
            were_in_file: BTreeSet::from(["in the file".to_string()]),
            done: Vec::new(),
        };
        world.nothing_is_missing_without_a_word(cx);
        world
    }

    fn step(&mut self, number: usize, cx: &mut TestAppContext) {
        let step = self.dice.below(12);
        let what = match step {
            0..=2 => "types and saves",
            3 => "saves again",
            4 => "types it back and saves",
            5 | 6 => "gives up",
            7 => "asks for a save",
            8 => "a star",
            9 => "a sync",
            _ => "the disk",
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
                assert!(self.bench.discard(cx), "no save is on its way");
                self.is_as_saved = true;
                self.is_current = true;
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
                self.were_in_file.insert(self.bench.password(cx));
                self.bench.sync_brings(cx, &format!("theirs {number}"));
                self.is_current = false;
                self.bench
                    .state
                    .update(cx, |state, cx| state.save_async(cx));
            }
            _ => {
                let disks = [Disk::Works, Disk::Fails, Disk::IsSilent];
                self.disk = disks[self.dice.below(3)];
                let there = match self.disk {
                    Disk::Fails => AWAY.into(),
                    Disk::Works | Disk::IsSilent => self.bench.there(),
                };
                self.bench.point_to(cx, there);
                self.done.push(format!("{:?}", self.disk));
            }
        }
        self.the_save_ends(cx);
        self.nothing_is_missing_without_a_word(cx);
    }

    fn type_and_save(&mut self, password: Option<String>, cx: &mut TestAppContext) {
        if let Some(password) = password {
            self.bench.editor.set_text(EntryField::Password, &password);
        }
        for _ in 0..5 {
            match self.bench.save(cx) {
                EditorSave::Ask(questions) => {
                    let take_other = self.dice.below(2) == 0;
                    for question in &questions {
                        self.bench.editor.answer(question, take_other);
                    }
                    self.is_as_saved = false;
                }
                saved => {
                    assert!(matches!(saved, EditorSave::Done(_)), "{saved:?}");
                    self.is_as_saved = true;
                    self.is_current = true;
                    return;
                }
            }
        }
        panic!("it never stops asking");
    }

    /// Lets whatever was started come to its end.
    fn the_save_ends(&mut self, cx: &mut TestAppContext) {
        let state = &self.bench.state;
        let is_running = state.read_with(cx, |state, _| !state.saves_in_flight.is_empty());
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
            let was_in_file = self.were_in_file.contains(password);
            assert!(was_in_file || password.starts_with("theirs"), "{password}");
        }

        let now = self.bench.now(cx);
        let editor = &self.bench.editor;
        let says = editor.fields_in_file().password.to_string();
        if is_in_file && self.is_current && self.is_as_saved {
            assert_eq!(*editor.text(EntryField::Password), in_file);
        }
        if self.is_current {
            // A sync that is not in the file yet counts as what it will have.
            assert!(
                says == in_file || says.starts_with("theirs"),
                "{says}: {in_file}"
            );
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
