//! Over real files in a folder of the test. A lock is what the lock service
//! does: the draft is kept, then the state locks. As there, whatever waits is
//! looked after whenever the state has changed.

use std::cell::RefCell;
use std::fs;

use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::fields;

use super::*;
use crate::app::editor::{EditKind, FormField};
use crate::app::state::characterization_tests::WipeWitness;
use crate::app::unlock::held;
use crate::keepass::draft_key::tests::{keys_there, refused, rolls_left};
use crate::keepass::{EntryField, KeePassRepository, key_from_sources};

const PW: &str = "SENTINEL-MASTER";
/// What somebody types, and what must be nowhere once the vault is locked.
const TYPED: &str = "SENTINEL-TYPED";
const CHEAP: KdfConfig = KdfConfig::Aes { rounds: 1_000 };

struct Bench {
    state: Entity<AppState>,
    /// What the window has while an entry is edited there.
    editor: RefCell<Option<NeedsAKey>>,
    folder: tempfile::TempDir,
    _service: gpui::Subscription,
}

impl AppState {
    /// Whether an entry waits for any vault.
    pub(crate) fn a_draft_waits(&self) -> bool {
        !self.drafts.waiting.is_empty()
    }
}

/// A vault file with one entry.
#[derive(Clone)]
struct File {
    path: PathBuf,
    entry: String,
}

impl File {
    fn read(&self, password: &str) -> Option<VaultDocument> {
        KeePassRepository::open_with_password(&self.path, password).ok()
    }

    /// Another program writes the file.
    fn written_elsewhere(&self, password: &str, change: impl FnOnce(&mut Database)) {
        let bytes = fs::read(&self.path).expect("the file");
        let key = |password| DatabaseKey::new().with_password(password);
        let mut database = Database::parse(&bytes, key(PW)).expect("it opens");
        change(&mut database);
        let mut bytes = Vec::new();
        database.save(&mut bytes, key(password)).expect("the bytes");
        fs::write(&self.path, bytes).expect("the file");
    }

    fn username(&self) -> Option<String> {
        let file = self.read(PW).expect("it opens");
        let opened = file.open_entry(&self.entry)?;
        Some(opened.fields().username.clone())
    }
}

fn bench(cx: &mut TestAppContext) -> Bench {
    let state = cx.new(|_| AppState::default());
    let service = cx.update(|cx| {
        cx.observe(&state, |state, cx| {
            state.update(cx, |state, cx| state.looks_after_the_drafts(cx));
        })
    });
    Bench {
        state,
        editor: RefCell::default(),
        folder: tempfile::tempdir().expect("a folder for the vaults"),
        _service: service,
    }
}

impl Bench {
    /// A new vault file, unlocked and in front.
    fn open(&self, name: &str, cx: &mut TestAppContext) -> File {
        let mut database = Database::with_config(DatabaseConfig {
            kdf_config: CHEAP,
            ..Default::default()
        });
        let entry = {
            let mut root = database.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, "Bank");
            entry.set_unprotected(fields::USERNAME, "before");
            entry.id().to_string()
        };
        let mut bytes = Vec::new();
        let key = DatabaseKey::new().with_password(PW);
        database.save(&mut bytes, key).expect("the bytes");
        let path = self.folder.path().join(name);
        fs::write(&path, bytes).expect("the vault file");
        let file = File { path, entry };
        self.unlock(&file, cx);
        file
    }

    /// Without waiting for what goes on in the background.
    fn unlock_with(&self, file: &File, password: &str, cx: &mut TestAppContext) -> bool {
        let held = (self.state).read_with(cx, |state, _| state.held_key(&file.path));
        let password = Zeroizing::new(password.to_string());
        let opened = held::open(&file.path, password, None, held);
        self.state.update(cx, |state, cx| {
            state.begin_open(file.path.clone(), cx);
            let opened = opened.map_err(|refusal| refusal.failure);
            state.finish_open_attempt(file.path.clone(), opened, cx)
        })
    }

    fn unlock(&self, file: &File, cx: &mut TestAppContext) {
        assert!(self.unlock_with(file, PW, cx), "it opens");
    }

    /// An editor of the entry with something typed into it, which has been open
    /// for a while.
    fn edit(&self, file: &File, cx: &mut TestAppContext) -> EditSession {
        let editor = self.begin_to_edit(file, cx);
        cx.run_until_parked();
        editor
    }

    /// The same, and the key is not there yet.
    fn begin_to_edit(&self, file: &File, cx: &mut TestAppContext) -> EditSession {
        let mut editor = self.state.update(cx, |state, cx| {
            *self.editor.borrow_mut() = state.readies_a_draft_key(cx);
            state.open_editor(&file.entry).expect("the entry")
        });
        editor.set_text(EntryField::Password, TYPED);
        editor
    }

    fn close_the_editor(&self) {
        *self.editor.borrow_mut() = None;
    }

    /// The state has changed, and the window with the editor hears of it.
    fn the_editor_hears(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.keeps_a_draft_key_ready(cx);
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// Whether the vault in front has a key that seals for it as it is now.
    fn seals(&self, cx: &mut TestAppContext) -> bool {
        self.state.update(cx, |state, _| {
            let vault = state.vault_in_front().expect("it is open");
            let door = Door::of(vault, state.document_for_test());
            state.drafts.key_for(&door).is_some()
        })
    }

    /// Whether the draft was lost with the lock.
    fn lock_with(&self, editor: EditSession, cx: &mut TestAppContext) -> bool {
        let lost = self.state.update(cx, |state, cx| {
            let before = state.drafts.waiting.len();
            state.keep_draft(&editor, &None);
            let lost = state.drafts.waiting.len() == before;
            let _ = state.lock_vault(cx);
            lost
        });
        self.close_the_editor();
        cx.run_until_parked();
        lost
    }

    fn lock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        cx.run_until_parked();
    }

    /// What the main window does when nobody edits an entry.
    fn comes_back(&self, cx: &mut TestAppContext) -> Option<EditSession> {
        for _ in 0..2 {
            let state = &self.state;
            let draft = state.update(cx, |state, cx| state.bring_back_a_draft(cx));
            cx.run_until_parked();
            if let Some(draft) = draft {
                return Some(draft.session);
            }
        }
        None
    }

    /// What there is to say, once.
    fn says(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.update(cx, |state, _| {
            std::iter::from_fn(|| state.take_pending_notice()).collect()
        })
    }

    /// Begins to give the vault the master password `new`. It has it once its
    /// file is written.
    fn new_password(&self, file: &File, was: &str, new: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let new = new.to_string().into();
            let fine = |_: &str, _: &[&str]| Ok::<(), ()>(());
            let began = state.change_master_password(&file.path, was, new, &[], fine, cx);
            began.expect("it begins");
        });
    }

    /// Lets the app go on only until `done`.
    fn run_until(&self, cx: &mut TestAppContext, done: impl Fn(&AppState) -> bool) {
        for _ in 0..1_000 {
            if self.state.read_with(cx, |state, _| done(state)) {
                return;
            }
            assert!(cx.executor().tick(), "nothing is left to run");
        }
        panic!("it never came to that");
    }

    /// Another key derivation, as from a merge.
    fn costs_now(&self, cost: &KdfConfig, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let cost = cost.clone();
            let change = move |database: &mut Database| database.config.kdf_config = cost;
            state.document_for_test().synced_for_test(change);
            cx.notify();
        });
    }

    /// What a guess on each of those that wait costs.
    fn costs(&self, cx: &mut TestAppContext) -> Vec<KdfConfig> {
        self.state.read_with(cx, |state, _| {
            let waiting = state.drafts.waiting.iter();
            waiting
                .map(|waiting| waiting.draft.cost().clone())
                .collect()
        })
    }

    fn waits(&self, file: &File, cx: &mut TestAppContext) -> bool {
        (self.state).read_with(cx, |state, _| state.has_a_draft_of(&file.path))
    }

    fn save(&self, editor: &mut EditSession, cx: &mut TestAppContext) -> EditorSave {
        let saved = self.state.update(cx, |state, cx| {
            let saved = state.save_editor(editor, None, cx);
            saved.expect("it works")
        });
        cx.run_until_parked();
        saved
    }
}

fn password_in(editor: &EditSession) -> String {
    editor.text(EntryField::Password).to_string()
}

#[gpui::test]
fn what_was_typed_comes_back_with_the_vault(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    let changes = editor.changes();
    assert!(!bench.lock_with(editor, cx));
    assert!(bench.waits(&file, cx));
    // Behind the lock there is no vault to bring it back for.
    assert!(bench.comes_back(cx).is_none());

    bench.unlock(&file, cx);
    let mut editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
    assert_eq!(editor.changes(), changes);
    assert!(!bench.waits(&file, cx), "it comes back once");
    assert!(bench.comes_back(cx).is_none());
    assert!(matches!(bench.save(&mut editor, cx), EditorSave::Done(_)));
    let saved = file.read(PW).expect("it opens");
    let entry = saved.open_entry(&file.entry).expect("the entry");
    assert_eq!(entry.fields().password.as_str(), TYPED);
    assert!(bench.says(cx).is_empty());
}

/// It is the first thing the lock does: once the vault goes, no key for a draft
/// is there any more, neither the one that seals nor one that was opened and
/// that nobody has used yet.
#[gpui::test]
fn the_keys_are_gone_before_the_vault_is(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let witness = Arc::clone(&seen);
    bench.state.update(cx, |state, _| {
        let sees = move || witness.lock().expect("it").push(keys_there());
        state.wipe_witness = Some(WipeWitness::new(sees));
    });
    assert_eq!(keys_there(), 1);
    bench.lock_with(editor, cx);

    bench.unlock(&file, cx);
    let state = bench.state.clone();
    state.update(cx, |state, cx| {
        assert!(state.bring_back_a_draft(cx).is_none())
    });
    cx.run_until_parked();
    assert_eq!(keys_there(), 1);
    bench.lock(cx);
    assert_eq!(*seen.lock().expect("it"), [0, 0]);
    assert!(bench.waits(&file, cx), "the draft itself stays");
    bench.unlock(&file, cx);
    assert!(bench.comes_back(cx).is_some());
}

/// All that the state has of it while the vault is locked, byte by byte.
#[gpui::test]
fn what_waits_can_be_read_by_nobody(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let mut editor = bench.edit(&file, cx);
    editor.set_text(EntryField::Notes, "SENTINEL-NOTES");
    let root = bench.state.update(cx, |state, _| {
        let document = state.document_for_test();
        document.database().root().id()
    });
    let readable = Draft::bytes_of(&editor, &None, root);
    let has = |bytes: &[u8], part: &[u8]| bytes.windows(part.len()).any(|it| it == part);
    for part in [
        TYPED,
        "SENTINEL-NOTES",
        "Bank",
        "before",
        file.entry.as_str(),
    ] {
        assert!(has(&readable, part.as_bytes()), "{part} is in the draft");
    }
    bench.lock_with(editor, cx);
    let sealed = bench.state.read_with(cx, |state, _| {
        let [waiting] = state.drafts.waiting.as_slice() else {
            panic!("one draft");
        };
        waiting.draft.bytes_for_test()
    });
    assert!(sealed.len() > readable.len());
    for part in [TYPED, "SENTINEL", "Bank", "before", file.entry.as_str(), PW] {
        assert!(!has(&sealed, part.as_bytes()), "{part}");
    }
    // Nor any other piece of it that is not only zeros and small numbers.
    let says_something = |part: &&[u8]| part.iter().filter(|byte| **byte > 31).count() > 8;
    let parts: Vec<_> = readable.windows(12).filter(says_something).collect();
    assert!(parts.len() > 40, "{}", parts.len());
    assert!(parts.into_iter().all(|part| !has(&sealed, part)));
}

/// What is left of it in the state says nothing, however it is printed.
#[gpui::test]
fn nothing_that_is_printed_tells_of_it(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    let printed = |cx: &mut TestAppContext| {
        (bench.state).read_with(cx, |state, _| format!("{:?}", state.drafts))
    };
    let open = printed(cx);
    bench.lock_with(editor, cx);
    let locked = printed(cx);
    for text in [open, locked] {
        assert!(
            !text.contains("SENTINEL") && !text.contains("Bank"),
            "{text}"
        );
        assert!(
            text.contains("DraftKey {") || text.contains("SealedDraft {"),
            "{text}"
        );
    }
}

/// Nobody waits for the key: a lock in the first moment of an editor takes what
/// was typed in it, and says so.
#[gpui::test]
fn a_lock_right_after_the_editor_opened_loses_it(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.begin_to_edit(&file, cx);
    assert!(bench.lock_with(editor, cx), "it is lost");
    assert!(!bench.waits(&file, cx));
    // The key that came too late is for nobody.
    let keys = bench
        .state
        .read_with(cx, |state, _| state.drafts.keys.len());
    assert_eq!(keys, 0);
    assert_eq!(bench.says(cx), [crate::tr!("notice.lost_draft")]);
    // And the next lock has nothing to say.
    bench.unlock(&file, cx);
    bench.lock(cx);
    assert!(bench.says(cx).is_empty());
}

/// One for a vault, as long as it is unlocked, however many editors open.
#[gpui::test]
fn the_key_is_made_once_for_an_unlock(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    bench.edit(&file, cx);
    let locked = |cx: &mut TestAppContext| {
        bench.state.read_with(cx, |state, _| {
            let known = state.drafts.keys.values().next().expect("a key");
            let Making::Done(key) = &known.key else {
                panic!("it is made");
            };
            key.file_for_test().to_vec()
        })
    };
    let first = locked(cx);
    bench.edit(&file, cx);
    assert!(first == locked(cx));
}

/// The vault got another master password while an entry was edited. A draft
/// sealed for the one before could not be opened any more.
#[gpui::test]
fn a_new_master_password_brings_a_new_key(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    let new = "SENTINEL-NEW";
    bench.new_password(&file, PW, new, cx);
    cx.run_until_parked();
    assert!(file.read(new).is_some(), "the file has it");
    // The window asks again whenever the state has changed.
    bench
        .state
        .update(cx, |state, cx| state.keeps_a_draft_key_ready(cx));
    cx.run_until_parked();
    assert!(!bench.lock_with(editor, cx));
    assert!(bench.unlock_with(&file, new, cx));
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// Nobody edits anything any more when the vault gets another master password or
/// costs something else to open. The key for the one before goes, and no other
/// one is made.
#[gpui::test]
fn the_key_for_the_vault_as_it_was_does_not_stay(cx: &mut TestAppContext) {
    for other_password in [true, false] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        bench.edit(&file, cx);
        bench.close_the_editor();
        bench.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(keys_there(), 1, "the next editor needs it again");
        if other_password {
            bench.new_password(&file, PW, "SENTINEL-NEW", cx);
        } else {
            bench.costs_now(&KdfConfig::Aes { rounds: 9_000 }, cx);
        }
        cx.run_until_parked();
        assert_eq!(keys_there(), 0, "{other_password}");
        let keys = |state: &AppState, _: &gpui::App| state.drafts.keys.len();
        assert_eq!(bench.state.read_with(cx, keys), 0, "{other_password}");
    }
}

/// The vault got harder to open, or the editor was closed, in the moment it
/// took to make the key. Only what fits and is needed is kept.
#[gpui::test]
fn a_key_that_comes_too_late_is_not_kept(cx: &mut TestAppContext) {
    for (is_open, is_harder) in [(true, true), (false, true), (false, false)] {
        let name = format!("open {is_open}, harder {is_harder}");
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        bench.begin_to_edit(&file, cx);
        if !is_open {
            bench.close_the_editor();
        }
        if is_harder {
            // Nobody has heard of it yet.
            bench.state.update(cx, |state, _| {
                let harder = KdfConfig::Aes { rounds: 9_000 };
                let document = state.document_for_test();
                document.synced_for_test(|database| database.config.kdf_config = harder);
            });
        }
        cx.run_until_parked();
        assert_eq!(keys_there(), usize::from(is_open), "{name}");
        assert_eq!(bench.seals(cx), is_open, "{name}");
    }
}

/// The moment before that key is made: the old one would seal it for nobody, so
/// it is not used, and somebody is told at once.
#[gpui::test]
fn the_key_of_the_former_password_seals_nothing(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.new_password(&file, PW, "SENTINEL-NEW", cx);
    cx.run_until_parked();
    assert!(bench.lock_with(editor, cx));
    assert!(!bench.waits(&file, cx));
}

/// Somebody made the vault cost more to open. A draft sealed as before would
/// be the easier way to the master password.
#[gpui::test]
fn a_vault_that_got_harder_to_open_brings_a_new_key(cx: &mut TestAppContext) {
    let harder = KdfConfig::Aes { rounds: 9_000 };
    for waits in [false, true] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        let editor = bench.edit(&file, cx);
        bench.costs_now(&harder, cx);
        if waits {
            let state = &bench.state;
            state.update(cx, |state, cx| state.keeps_a_draft_key_ready(cx));
        }
        cx.run_until_parked();
        assert_eq!(bench.lock_with(editor, cx), !waits);
        let costs: Vec<_> = waits.then(|| harder.clone()).into_iter().collect();
        assert_eq!(bench.costs(cx), costs);
    }
}

/// The draft was sealed with what the vault cost then. If the vault costs more
/// by the unlock, the key that comes with the draft is not used again, and the
/// one for the vault as it is takes a moment.
#[gpui::test]
fn the_key_of_a_draft_goes_on_only_if_it_costs_as_much(cx: &mut TestAppContext) {
    for harder in [false, true] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        let editor = bench.edit(&file, cx);
        bench.lock_with(editor, cx);
        if harder {
            file.written_elsewhere(PW, |database| {
                database.config.kdf_config = KdfConfig::Aes { rounds: 9_000 };
            });
        }
        bench.unlock(&file, cx);
        bench.run_until(cx, |state| state.drafts.waiting[0].opened.is_some());
        let state = &bench.state;
        let editor = state.update(cx, |state, cx| state.bring_back_a_draft(cx));
        let editor = editor.expect("the draft").session;
        // The next lock comes right away.
        assert_eq!(bench.lock_with(editor, cx), harder);
        assert_eq!(bench.waits(&file, cx), !harder);
    }
}

/// Another Mac gave the vault another master password while this one was locked.
/// Nobody can open the draft any more. That is said once, and nothing is left.
#[gpui::test]
fn a_vault_with_another_key_lets_the_draft_go(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    file.written_elsewhere("SENTINEL-OTHER", |_| {});
    assert!(!bench.unlock_with(&file, PW, cx));
    assert!(bench.waits(&file, cx), "a wrong password costs nothing");
    assert!(bench.unlock_with(&file, "SENTINEL-OTHER", cx));
    assert!(bench.comes_back(cx).is_none());
    let says = crate::tr!("notice.draft_not_opened").to_string();
    assert_eq!(bench.says(cx), [says]);
    assert!(!bench.waits(&file, cx));
    assert!(bench.comes_back(cx).is_none());
    assert_eq!(bench.says(cx), Vec::<String>::new(), "said once");
}

/// The key fits, and the draft or the file with its key is damaged. Half of one
/// does not come back, and nobody blames the master password.
#[gpui::test]
fn a_damaged_draft_is_let_go_as_well(cx: &mut TestAppContext) {
    for damaged in ["draft", "file", "sealed anew"] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        let editor = bench.edit(&file, cx);
        bench.lock_with(editor, cx);
        bench.state.update(cx, |state, _| {
            let draft = &mut state.drafts.waiting[0].draft;
            if damaged == "file" {
                draft.damage_the_file_for_test();
            } else {
                draft.damage_for_test();
            }
        });
        bench.unlock(&file, cx);
        if damaged == "sealed anew" {
            bench.costs_now(&KdfConfig::Aes { rounds: 9_000 }, cx);
            cx.run_until_parked();
            assert!(!bench.waits(&file, cx), "nobody has asked for it yet");
        }
        assert!(bench.comes_back(cx).is_none(), "{damaged}");
        let says = crate::tr!("notice.draft_damaged");
        assert_eq!(bench.says(cx), [says], "{damaged}");
        assert!(!bench.waits(&file, cx), "{damaged}");
    }
}

/// The entry is another one by then. The draft goes on from what it was when
/// somebody opened it, so a save asks as it does today, and nothing of the other
/// change is written over unseen.
#[gpui::test]
fn a_change_elsewhere_is_asked_about_as_ever(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    file.written_elsewhere(PW, |database| {
        let id = database.iter_all_entries().next().expect("it").id();
        let mut entry = database.entry_mut(id).expect("it");
        entry.set_protected(fields::PASSWORD, "elsewhere");
        entry.set_unprotected(fields::USERNAME, "elsewhere");
    });
    bench.unlock(&file, cx);
    let mut editor = bench.comes_back(cx).expect("the draft");
    let EditorSave::Ask(questions) = bench.save(&mut editor, cx) else {
        panic!("both changed the password");
    };
    let asked: Vec<_> = questions
        .iter()
        .map(|question| question.field.clone())
        .collect();
    assert_eq!(asked, [EntryField::Password]);
    editor.answer(&questions[0], false);
    assert!(matches!(bench.save(&mut editor, cx), EditorSave::Done(_)));
    let saved = file.read(PW).expect("it opens");
    let entry = saved.open_entry(&file.entry).expect("the entry");
    assert_eq!(entry.fields().password.as_str(), TYPED);
    assert_eq!(
        entry.fields().username,
        "elsewhere",
        "nobody touched it here"
    );
}

#[gpui::test]
fn an_entry_deleted_elsewhere_is_asked_about_as_ever(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    file.written_elsewhere(PW, |database| {
        let id = database.iter_all_entries().next().expect("it").id();
        database.entry_mut(id).expect("it").remove();
    });
    bench.unlock(&file, cx);
    let mut editor = bench.comes_back(cx).expect("the draft");
    let EditorSave::Deleted(deleted) = bench.save(&mut editor, cx) else {
        panic!("it is not there any more");
    };
    let saved = bench.state.update(cx, |state, cx| {
        state.save_editor(&mut editor, Some(deleted), cx)
    });
    assert!(matches!(saved, Ok(EditorSave::Done(_))));
    cx.run_until_parked();
    let saved = file.read(PW).expect("it opens");
    let entry = saved
        .database()
        .iter_all_entries()
        .next()
        .expect("it is back");
    assert_eq!(entry.get_password(), Some(TYPED));
}

/// The entry is in no vault yet, and its first save makes it.
#[gpui::test]
fn a_new_entry_and_a_copy_come_back_too(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    bench.edit(&file, cx);
    for is_copy in [false, true] {
        let mut editor = bench.state.read_with(cx, |state, _| {
            if is_copy {
                return state.open_copy(&file.entry).expect("a copy");
            }
            let root = state.database_clone_for(&file.path).expect("the vault");
            let root = root.root().id().to_string();
            state.open_new_editor(EditKind::Login, &root).expect("it")
        });
        editor.set_text(EntryField::Title, "Mine");
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
        let mut editor = bench.comes_back(cx).expect("the draft");
        assert_eq!(editor.is_new_copy(), is_copy);
        assert_eq!(editor.entry_id(), None);
        assert!(matches!(bench.save(&mut editor, cx), EditorSave::Done(_)));
        let saved = file.read(PW).expect("it opens");
        let mine = |entry: &::keepass::db::EntryRef<'_>| entry.get_title() == Some("Mine");
        let count = saved.database().iter_all_entries().filter(mine).count();
        assert_eq!(count, 1 + usize::from(is_copy));
    }
}

/// A draft belongs to one vault. Another one leaves it alone, also while both
/// are unlocked, and the lock keeps one for each.
#[gpui::test]
fn each_vault_brings_back_its_own(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let home = bench.open("Home.kdbx", cx);
    let work = bench.open("Work.kdbx", cx);
    let editor = bench.edit(&work, cx);
    bench.lock_with(editor, cx);

    bench.unlock(&home, cx);
    assert!(bench.comes_back(cx).is_none());
    assert!(bench.waits(&work, cx) && !bench.waits(&home, cx));
    let mut editor = bench.edit(&home, cx);
    editor.set_text(EntryField::Password, "at home");
    bench.lock_with(editor, cx);
    assert!(bench.waits(&work, cx) && bench.waits(&home, cx));

    bench.unlock(&home, cx);
    bench.unlock(&work, cx);
    let editor = bench.comes_back(cx).expect("the one in front");
    assert_eq!(password_in(&editor), TYPED);
    // Home is unlocked still, behind this one.
    bench
        .state
        .update(cx, |state, cx| state.begin_open(home.path.clone(), cx));
    let editor = bench.comes_back(cx).expect("the other one");
    assert_eq!(password_in(&editor), "at home");
}

/// Another vault can have come to the front in the update that locks, with the
/// editor still there. That one's key seals nothing of the vault before it.
#[gpui::test]
fn no_vault_seals_an_entry_of_another(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let home = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&home, cx);
    let work = bench.open("Work.kdbx", cx);
    bench.edit(&work, cx);
    assert!(bench.lock_with(editor, cx), "it is lost, and that is said");
    assert!(!bench.waits(&home, cx) && !bench.waits(&work, cx));
}

/// Two of one vault: the second one was begun before the first was back.
#[gpui::test]
fn the_newest_of_two_comes_back_first(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    for text in ["first", "second"] {
        let mut editor = bench.edit(&file, cx);
        editor.set_text(EntryField::Password, text);
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
    }
    let back: Vec<_> = (0..2).filter_map(|_| bench.comes_back(cx)).collect();
    let back: Vec<_> = back.iter().map(password_in).collect();
    assert_eq!(back, ["second", "first"]);
}

/// The vault waits as well, with a change that did not get into its file. It
/// comes back as it was, and the editor goes on in it.
#[gpui::test]
fn a_vault_that_waits_and_a_draft_come_back_together(cx: &mut TestAppContext) {
    for discards in [false, true] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        // The first save of this editor fails, and somebody types on.
        let mut editor = bench.edit(&file, cx);
        editor.set_text(EntryField::Username, "not in the file");
        let away = bench.folder.path().with_extension("away");
        fs::rename(bench.folder.path(), &away).expect("the disk goes");
        assert!(matches!(bench.save(&mut editor, cx), EditorSave::Done(_)));
        editor.set_text(EntryField::Notes, "typed after that");
        let changes = editor.changes();
        assert!(!bench.lock_with(editor, cx));
        fs::rename(&away, bench.folder.path()).expect("the disk is back");
        bench.state.update(cx, |state, cx| {
            assert!(state.holds_unsaved_changes_of(&file.path));
            if discards {
                state.discard_deferred_saves_and_lock(cx);
            }
            assert_eq!(state.holds_unsaved_changes_of(&file.path), !discards);
        });

        if !discards {
            bench
                .state
                .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
        }
        bench.unlock(&file, cx);
        let mut editor = bench.comes_back(cx).expect("the draft");
        assert_eq!(
            editor.text(EntryField::Username).as_str(),
            "not in the file"
        );
        assert_eq!(editor.changes(), changes);
        // Only the vault was given up. What is in the form is saved from there.
        assert!(matches!(bench.save(&mut editor, cx), EditorSave::Done(_)));
        assert_eq!(file.username().as_deref(), Some("not in the file"));
        let saved = file.read(PW).expect("it opens");
        let entry = saved.open_entry(&file.entry).expect("the entry");
        assert_eq!(entry.fields().notes, "typed after that");
    }
}

/// Giving up the form afterwards gives up what is in the vault from it too.
#[gpui::test]
fn a_draft_can_be_given_up_after_it_came_back(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.unlock(&file, cx);
    let mut editor = bench.comes_back(cx).expect("the draft");
    let given_up = bench
        .state
        .update(cx, |state, cx| state.discard_editor(&mut editor, cx));
    assert_eq!(given_up.expect("it works"), EditorDiscard::Done);
    assert_eq!(editor.changes(), Vec::<FormField>::new());
    assert_eq!(password_in(&editor), "");
}

/// A key file alone opens the vault, so it opens the draft.
#[gpui::test]
fn a_key_file_alone_brings_it_back(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let key_file = bench.folder.path().join("vault.keyx");
    fs::write(&key_file, [7; 32]).expect("the key file");
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: CHEAP,
        ..Default::default()
    });
    let entry = database.root_mut().add_entry().id().to_string();
    let mut bytes = Vec::new();
    let key = key_from_sources("", Some(&key_file)).expect("a key");
    database.save(&mut bytes, key).expect("the bytes");
    let path = bench.folder.path().join("Key.kdbx");
    fs::write(&path, bytes).expect("the vault file");
    let file = File { path, entry };
    let unlock = |cx: &mut TestAppContext| {
        let nothing = Zeroizing::new(String::new());
        let opened = KeePassRepository::open(&file.path, nothing, Some(&key_file));
        bench.state.update(cx, |state, cx| {
            state.begin_open(file.path.clone(), cx);
            let opened = Ok::<_, UnlockFailure>(opened.expect("it opens"));
            assert!(state.finish_open_attempt(file.path.clone(), opened, cx));
        });
    };
    unlock(cx);
    let editor = bench.edit(&file, cx);
    assert!(!bench.lock_with(editor, cx));
    unlock(cx);
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// A lock while the key of the draft is being opened. What comes of it is for
/// nobody, and the next unlock begins anew.
#[gpui::test]
fn a_lock_in_the_middle_keeps_the_draft(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.unlock(&file, cx);
    bench.state.update(cx, |state, cx| {
        assert!(state.bring_back_a_draft(cx).is_none());
        assert_eq!(state.drafts.openings.len(), 1);
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    bench.state.read_with(cx, |state, _| {
        assert!(state.drafts.waiting[0].opened.is_none());
        assert!(state.drafts.openings.is_empty());
    });
    bench.unlock(&file, cx);
    assert!(bench.comes_back(cx).is_some());
}

/// Whoever quits is told once what waits, and may go then, however often they
/// ask. Another draft is another thing to be told of.
#[gpui::test]
fn quitting_is_warned_about_once(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let warns =
        |cx: &mut TestAppContext| bench.state.update(cx, |state, _| state.warns_of_drafts());
    assert_eq!(warns(cx), None, "nothing waits");
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    assert_eq!(warns(cx), Some(1));
    for _ in 0..3 {
        assert_eq!(warns(cx), None, "told already");
    }
    bench.unlock(&file, cx);
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(warns(cx), None, "it is back");
    bench.lock_with(editor, cx);
    assert_eq!(warns(cx), Some(1));
    // Another one is another thing to lose.
    let work = bench.open("Work.kdbx", cx);
    let editor = bench.edit(&work, cx);
    bench.lock_with(editor, cx);
    assert_eq!(warns(cx), Some(2));
    assert_eq!(warns(cx), None);
    bench.unlock(&work, cx);
    assert!(bench.comes_back(cx).is_some());
    assert_eq!(warns(cx), Some(1), "one is back, and the other still waits");
}

/// It was opened with the former master password and waits for a free editor.
/// It goes on with the vault as it is now, whether it still waits at the next
/// lock or was in an editor by then.
#[gpui::test]
fn a_draft_follows_the_vault_to_a_new_master_password(cx: &mut TestAppContext) {
    for is_back in [false, true] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        let editor = bench.edit(&file, cx);
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
        cx.run_until_parked();
        let new = "SENTINEL-NEW";
        bench.new_password(&file, PW, new, cx);
        cx.run_until_parked();
        assert!(file.read(new).is_some(), "the file has it");
        if is_back {
            let editor = bench.comes_back(cx).expect("the draft");
            assert!(!bench.lock_with(editor, cx));
        } else {
            bench.lock(cx);
        }
        assert!(bench.waits(&file, cx));
        assert!(bench.unlock_with(&file, new, cx));
        let editor = bench.comes_back(cx).expect("the draft");
        assert_eq!(password_in(&editor), TYPED);
        assert_eq!(bench.says(cx), Vec::<String>::new());
    }
}

/// The vault gets the new key while the draft is being opened with the old one.
/// What comes of that is noted for the old one.
#[gpui::test]
fn an_opening_is_noted_for_the_key_it_began_with(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.unlock(&file, cx);
    let new = "SENTINEL-NEW";
    bench.state.update(cx, |state, cx| {
        assert!(state.bring_back_a_draft(cx).is_none(), "it begins");
        let document = state.document_for_test();
        let key = document.new_key(new);
        document.take_key(key, false);
        cx.notify();
    });
    bench.run_until(cx, |state| state.drafts.waiting[0].opened.is_some());
    bench.state.update(cx, |state, _| {
        let vault = state.vault_in_front().expect("it is open");
        let now = Door::of(vault, state.document_for_test());
        let (of, _) = state.drafts.waiting[0].opened.as_ref().expect("opened");
        assert_ne!(*of, now);
        assert!(state.drafts.key_for(&now).is_none(), "it seals nothing now");
    });
    file.written_elsewhere(new, |_| {});
    cx.run_until_parked();
    bench.lock(cx);
    assert!(bench.unlock_with(&file, new, cx));
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// A lock before the draft is sealed anew. The old wrapping still opens with the
/// former master password, or costs less than the vault, so it does not stay,
/// whether it is opened by then or not.
#[gpui::test]
fn a_lock_before_that_lets_the_draft_go(cx: &mut TestAppContext) {
    for (other_password, is_opened) in [(true, true), (true, false), (false, true), (false, false)]
    {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        let work = bench.open("Work.kdbx", cx);
        let editor = bench.edit(&work, cx);
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
        let editor = bench.edit(&file, cx);
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
        if is_opened {
            cx.run_until_parked();
        }
        bench.state.update(cx, |state, cx| {
            assert_eq!(state.drafts.waiting[1].opened.is_some(), is_opened);
            let document = state.document_for_test();
            if other_password {
                let key = document.new_key("SENTINEL-NEW");
                document.take_key(key, false);
            } else {
                let harder = KdfConfig::Aes { rounds: 9_000 };
                document.synced_for_test(|database| database.config.kdf_config = harder);
            }
            let _ = state.lock_vault(cx);
        });
        cx.run_until_parked();
        assert!(!bench.waits(&file, cx));
        let says = crate::tr!("notice.draft_locked_too_soon");
        assert_eq!(bench.says(cx), [says]);
        assert!(
            bench.waits(&work, cx),
            "another vault has nothing to do with it"
        );
        assert_eq!(keys_there(), 0);
    }
}

/// The vault got harder to open while its drafts wait. All of them do, also the
/// one that was sealed by another key.
#[gpui::test]
fn drafts_that_wait_get_harder_to_open_with_the_vault(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    for text in ["first", "second"] {
        let mut editor = bench.edit(&file, cx);
        editor.set_text(EntryField::Password, text);
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
        cx.run_until_parked();
    }
    assert_eq!(bench.costs(cx), [CHEAP, CHEAP]);
    let harder = KdfConfig::Aes { rounds: 9_000 };
    bench.costs_now(&harder, cx);
    cx.run_until_parked();
    assert_eq!(bench.costs(cx), [harder.clone(), harder.clone()]);
    // Written by somebody else, too. Each lock leaves both.
    file.written_elsewhere(PW, |database| database.config.kdf_config = harder);
    bench.lock(cx);
    bench.unlock(&file, cx);
    let back: Vec<_> = (0..2).filter_map(|_| bench.comes_back(cx)).collect();
    let back: Vec<_> = back.iter().map(password_in).collect();
    assert_eq!(back, ["second", "first"]);
    assert!(bench.says(cx).is_empty());
}

/// The vault cost more to open by the unlock, and nothing else happens. The
/// draft is sealed for that before anybody asks for it.
#[gpui::test]
fn a_draft_catches_up_with_a_vault_that_changed_elsewhere(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    let harder = KdfConfig::Aes { rounds: 9_000 };
    file.written_elsewhere(PW, |database| database.config.kdf_config = harder.clone());
    bench.unlock(&file, cx);
    cx.run_until_parked();
    assert_eq!(bench.costs(cx), [harder]);
    bench.lock(cx);
    bench.unlock(&file, cx);
    assert!(bench.comes_back(cx).is_some());
}

/// A key that was made for the vault as it is stays the one that seals, when a
/// draft comes with a key of its own.
#[gpui::test]
fn a_key_that_fits_is_not_replaced(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.unlock(&file, cx);
    // An editor opens before anything of the draft is there.
    let sealing = |cx: &mut TestAppContext| {
        bench.state.update(cx, |state, _| {
            let vault = state.vault_in_front().expect("it is open");
            let door = Door::of(vault, state.document_for_test());
            state.drafts.key_for(&door).cloned()
        })
    };
    bench.state.update(cx, |state, cx| {
        let document = state.document_for_test();
        let (cost, key) = (CHEAP, document.database_key());
        let made = DraftKey::make(cost, key).expect("a key");
        let vault = state.vault_in_front().expect("it is open");
        let door = Door::of(vault, state.document_for_test());
        let key = Making::Done(Rc::new(made));
        state.drafts.keys.insert(vault, KeyOfAVault { door, key });
        cx.notify();
    });
    let before = sealing(cx).expect("a key");
    assert!(bench.comes_back(cx).is_some());
    assert!(Rc::ptr_eq(&before, &sealing(cx).expect("a key")));
}

/// One vault is locked while another one stays unlocked. The key of what waits
/// for it goes with it.
#[gpui::test]
fn a_vault_that_is_locked_alone_takes_its_keys_along(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    assert!(!bench.lock_with(editor, cx));
    bench.unlock(&file, cx);
    cx.run_until_parked();
    assert_eq!(keys_there(), 1, "it is opened, and no window asks for it");
    bench.open("Work.kdbx", cx);
    bench.state.update(cx, |state, cx| {
        state.close_vault(&file.path);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(keys_there(), 0);
    assert!(bench.waits(&file, cx));
    bench.unlock(&file, cx);
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// What else can happen to the vault while the entry is being opened, or is open
/// and waits for a window with room for it. None of it loses the entry.
#[gpui::test]
fn what_happens_meanwhile_loses_nothing(cx: &mut TestAppContext) {
    for is_opened in [false, true] {
        for what in ["file gone", "save fails", "another vault", "quit"] {
            let name = format!("{what}, {is_opened}");
            let bench = bench(cx);
            let file = bench.open("Home.kdbx", cx);
            let editor = bench.edit(&file, cx);
            bench.lock_with(editor, cx);
            bench.unlock(&file, cx);
            if is_opened {
                cx.run_until_parked();
            }
            let opened = |state: &AppState, _: &gpui::App| state.drafts.waiting[0].opened.is_some();
            assert_eq!(bench.state.read_with(cx, opened), is_opened, "{name}");
            match what {
                "file gone" => fs::remove_file(&file.path).expect("somebody moves it"),
                "save fails" => {
                    fs::remove_dir_all(bench.folder.path()).expect("the disk goes");
                    bench.state.update(cx, |state, cx| {
                        let document = state.document_for_test();
                        let root = document.database().root().id().to_string();
                        let made = crate::keepass::EntryDraft::default();
                        document.create_entry(&root, &made).expect("an entry");
                        state.save_async(cx);
                    });
                }
                "another vault" => {
                    bench.open("Work.kdbx", cx);
                    assert!(bench.comes_back(cx).is_none(), "{name}: it is not its own");
                    (bench.state).update(cx, |state, cx| state.begin_open(file.path.clone(), cx));
                }
                _ => {
                    let warns = |state: &mut AppState, _: &mut Context<AppState>| {
                        [state.warns_of_drafts(), state.warns_of_drafts()]
                    };
                    assert_eq!(bench.state.update(cx, warns), [Some(1), None], "{name}");
                }
            }
            cx.run_until_parked();
            let editor = bench.comes_back(cx).expect("the draft");
            assert_eq!(password_in(&editor), TYPED, "{name}");
            assert!(bench.says(cx).is_empty(), "{name}");
        }
    }
}

/// The disk with the vault is unplugged for a while. Nobody can unlock it, and
/// the entry waits until it is back.
#[gpui::test]
fn it_waits_for_a_file_that_is_gone(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    let away = file.path.with_extension("away");
    fs::rename(&file.path, &away).expect("it goes");
    assert!(!bench.unlock_with(&file, PW, cx));
    assert!(bench.waits(&file, cx) && bench.says(cx).is_empty());
    fs::rename(&away, &file.path).expect("it is back");
    bench.unlock(&file, cx);
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// Another vault lies where the first one was, with the same master password.
/// It has nothing to do with the entry, so it does not get it.
#[gpui::test]
fn another_vault_in_its_place_does_not_get_it(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let work = bench.open("Work.kdbx", cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    fs::copy(&work.path, &file.path).expect("another vault");
    bench.unlock(&file, cx);
    assert!(bench.comes_back(cx).is_none());
    let says = crate::tr!("notice.draft_of_another_vault");
    assert_eq!(bench.says(cx), [says]);
    assert!(!bench.waits(&file, cx));
}

/// The same, and that vault has another master password as well. The small file
/// does not open then, and nobody can tell why. So what is said is true of both.
#[gpui::test]
fn another_vault_with_another_password_does_not_get_it(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let work = bench.open("Work.kdbx", cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    work.written_elsewhere("SENTINEL-OTHER", |_| {});
    fs::copy(&work.path, &file.path).expect("another vault");
    assert!(bench.unlock_with(&file, "SENTINEL-OTHER", cx));
    assert!(bench.comes_back(cx).is_none());
    let says = "This vault unlocks with another master password or key file than before the lock. \
                That is why the unsaved changes to your entry are lost.";
    assert_eq!(bench.says(cx), [says]);
    assert!(!bench.waits(&file, cx));
}

/// There was no memory for a key once. The next editor gets another try at once.
/// In one that stays open somebody types on, and nothing else happens: the next
/// try comes by itself, one for each failure, and the lock loses nothing.
#[gpui::test]
fn a_key_that_failed_is_tried_again(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    rolls_left(0);
    bench.edit(&file, cx);
    assert_eq!(refused(), 1);
    bench.the_editor_hears(cx);
    cx.executor().advance_clock(TRY_AGAIN_AFTER / 2);
    bench.the_editor_hears(cx);
    assert_eq!(refused(), 1, "not with every change");
    let editor = bench.edit(&file, cx);
    assert_eq!(refused(), 2, "an editor opens");
    // That began anew, so what was left of the first wait is over.
    cx.executor().advance_clock(TRY_AGAIN_AFTER / 2);
    cx.run_until_parked();
    assert_eq!(refused(), 2);
    for tries in 3..6 {
        cx.executor().advance_clock(TRY_AGAIN_AFTER);
        cx.run_until_parked();
        assert_eq!(refused(), tries);
    }
    assert!(!bench.seals(cx));
    rolls_left(usize::MAX);
    cx.executor().advance_clock(TRY_AGAIN_AFTER);
    cx.run_until_parked();
    assert!(bench.seals(cx));
    assert!(!bench.lock_with(editor, cx));
    bench.unlock(&file, cx);
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// The next try is for somebody who needs it. It ends with the editor, and with
/// a lock.
#[gpui::test]
fn no_try_is_made_for_nobody(cx: &mut TestAppContext) {
    for is_locked in [false, true] {
        let bench = bench(cx);
        let file = bench.open("Home.kdbx", cx);
        rolls_left(0);
        let editor = bench.edit(&file, cx);
        assert_eq!(refused(), 1);
        if is_locked {
            assert!(bench.lock_with(editor, cx));
        } else {
            bench.close_the_editor();
        }
        for _ in 0..3 {
            cx.executor().advance_clock(TRY_AGAIN_AFTER);
            cx.run_until_parked();
        }
        assert_eq!(refused(), 1, "{is_locked}");
        rolls_left(usize::MAX);
        let keys = |state: &AppState, _: &gpui::App| state.drafts.keys.len();
        assert_eq!(bench.state.read_with(cx, keys), 0, "{is_locked}");
    }
}

/// A draft waits, and there was no key for the vault as it is now. Nobody edits
/// anything, and nothing else happens either.
#[gpui::test]
fn a_draft_that_waits_gets_another_try_too(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.unlock(&file, cx);
    cx.run_until_parked();
    let harder = KdfConfig::Aes { rounds: 9_000 };
    rolls_left(0);
    bench.costs_now(&harder, cx);
    cx.run_until_parked();
    assert_eq!((refused(), bench.costs(cx)), (1, vec![CHEAP]));
    rolls_left(usize::MAX);
    cx.executor().advance_clock(TRY_AGAIN_AFTER);
    cx.run_until_parked();
    assert_eq!(bench.costs(cx), [harder]);
    assert!(bench.says(cx).is_empty());
}

/// There is a key for the vault as it is now, and sealing with it does not work.
/// The draft does not stay behind with the wrapping it had.
#[gpui::test]
fn a_draft_that_cannot_be_sealed_anew_is_let_go(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.unlock(&file, cx);
    cx.run_until_parked();
    // One for the key.
    rolls_left(1);
    bench.costs_now(&KdfConfig::Aes { rounds: 9_000 }, cx);
    cx.run_until_parked();
    assert_eq!(refused(), 1);
    rolls_left(usize::MAX);
    assert!(!bench.waits(&file, cx));
    assert_eq!(bench.says(cx), [crate::tr!("notice.draft_damaged")]);
    assert!(bench.comes_back(cx).is_none());
}

/// The newest one is damaged. The one before it is there at once, somebody hears
/// of the loss, and the key that did not open it seals nothing any more.
#[gpui::test]
fn a_damaged_draft_does_not_hold_up_the_next(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    for text in ["first", "second"] {
        let mut editor = bench.edit(&file, cx);
        editor.set_text(EntryField::Password, text);
        bench.lock_with(editor, cx);
        bench.unlock(&file, cx);
        cx.run_until_parked();
    }
    let told = Rc::new(std::cell::Cell::new(0));
    let hears = Rc::clone(&told);
    let _hears = cx.update(|cx| cx.observe(&bench.state, move |_, _| hears.set(hears.get() + 1)));
    let draft = bench.state.update(cx, |state, cx| {
        state.drafts.waiting[1].draft.damage_for_test();
        state.bring_back_a_draft(cx)
    });
    let editor = draft.expect("the one before").session;
    assert_eq!(password_in(&editor), "first");
    cx.run_until_parked();
    assert!(told.get() > 0, "nobody would look for the notice");
    assert_eq!(bench.says(cx), [crate::tr!("notice.draft_damaged")]);
    let keys = |state: &AppState, _: &gpui::App| state.drafts.keys.len();
    assert_eq!(bench.state.read_with(cx, keys), 0);
}

/// FerrisPass cannot write such a vault, and its entries open for editing all
/// the same. A lock keeps what was typed as in any other vault.
#[gpui::test]
fn a_vault_in_an_old_format_keeps_its_drafts(cx: &mut TestAppContext) {
    let old = include_bytes!("../../../../tests/fixtures/kdbx3/keepass-rs.kdbx");
    let bench = bench(cx);
    let path = bench.folder.path().join("Old.kdbx");
    fs::write(&path, old).expect("the vault file");
    let document = KeePassRepository::open_with_password(&path, "demopass").expect("it opens");
    assert!(!document.can_be_written());
    let cost = document.database().config.kdf_config.clone();
    let entry = document.database().iter_all_entries().next().expect("one");
    let file = File {
        entry: entry.id().to_string(),
        path,
    };
    assert!(bench.unlock_with(&file, "demopass", cx));
    let editor = bench.edit(&file, cx);
    assert!(!bench.lock_with(editor, cx));
    assert_eq!(bench.costs(cx), [cost]);
    assert!(bench.unlock_with(&file, "demopass", cx));
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// The save with the new master password had begun before the lock and ends
/// behind it. The entry was sealed for the one before, and nobody could open it
/// any more after the unlock. It does not wait for that.
#[gpui::test]
fn a_new_password_behind_the_lock_lets_the_draft_go(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    let new = "SENTINEL-NEW";
    bench.new_password(&file, PW, new, cx);
    bench.state.update(cx, |state, cx| {
        state.keep_draft(&editor, &None);
        let _ = state.lock_vault(cx);
        assert!(state.a_draft_waits(), "it waits like the save");
        assert!(state.holds_unsaved_changes_of(&file.path));
    });
    cx.run_until_parked();
    assert!(file.read(new).is_some(), "the file has it");
    assert!(!bench.waits(&file, cx));
    assert_eq!(bench.says(cx), [crate::tr!("notice.draft_not_opened")]);
}
