//! Over real files in a folder of the test. A lock is what the lock service
//! does: the draft is kept, then the state locks.

use std::fs;

use gpui::{Entity, TestAppContext};
use keepass::config::KdfConfig;
use keepass::db::fields;

use super::*;
use crate::app::editor::{EditKind, FormField};
use crate::app::state::characterization_tests::WipeWitness;
use crate::app::unlock::held;
use crate::keepass::draft_key::tests::keys_there;
use crate::keepass::{EntryField, KeePassRepository, key_from_sources};

const PW: &str = "SENTINEL-MASTER";
/// What somebody types, and what must be nowhere once the vault is locked.
const TYPED: &str = "SENTINEL-TYPED";
const CHEAP: KdfConfig = KdfConfig::Aes { rounds: 1_000 };

struct Bench {
    state: Entity<AppState>,
    folder: tempfile::TempDir,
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
    Bench {
        state: cx.new(|_| AppState::default()),
        folder: tempfile::tempdir().expect("a folder for the vaults"),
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
        let mut editor = self.state.update(cx, |state, cx| {
            state.readies_a_draft_key(cx);
            state.open_editor(&file.entry).expect("the entry")
        });
        cx.run_until_parked();
        editor.set_text(EntryField::Password, TYPED);
        editor
    }

    /// Whether the draft was lost with the lock.
    fn lock_with(&self, editor: EditSession, cx: &mut TestAppContext) -> bool {
        let lost = self.state.update(cx, |state, cx| {
            state.keep_draft(&editor, &None);
            let lost = state.has_lost_a_draft();
            let _ = state.lock_vault(cx);
            lost
        });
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
    let readable = Draft::bytes_of(&editor, &None);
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
    let mut editor = bench.state.update(cx, |state, cx| {
        state.readies_a_draft_key(cx);
        state.open_editor(&file.entry).expect("the entry")
    });
    editor.set_text(EntryField::Password, TYPED);
    assert!(bench.lock_with(editor, cx), "it is lost");
    assert!(!bench.waits(&file, cx));
    // The key that came too late is for nobody.
    let keys = bench
        .state
        .read_with(cx, |state, _| state.drafts.keys.len());
    assert_eq!(keys, 0);
    // And the next lock has nothing to say.
    bench.unlock(&file, cx);
    let lost = |state: &mut AppState, _: &mut Context<AppState>| state.has_lost_a_draft();
    assert!(!bench.state.update(cx, lost));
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
    bench.state.update(cx, |state, cx| {
        let new = new.to_string().into();
        let fine = |_: &str, _: &[&str]| Ok::<(), ()>(());
        let began = state.change_master_password(&file.path, PW, new, &[], fine, cx);
        began.expect("it begins");
    });
    cx.run_until_parked();
    assert!(file.read(new).is_some(), "the file has it");
    // The window asks again whenever the state has changed.
    bench
        .state
        .update(cx, |state, cx| state.readies_a_draft_key(cx));
    cx.run_until_parked();
    assert!(!bench.lock_with(editor, cx));
    assert!(bench.unlock_with(&file, new, cx));
    let editor = bench.comes_back(cx).expect("the draft");
    assert_eq!(password_in(&editor), TYPED);
}

/// The moment before that key is made: the old one would seal it for nobody, so
/// it is not used, and somebody is told at once.
#[gpui::test]
fn the_key_of_the_former_password_seals_nothing(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.state.update(cx, |state, cx| {
        let new = "SENTINEL-NEW".to_string().into();
        let fine = |_: &str, _: &[&str]| Ok::<(), ()>(());
        let began = state.change_master_password(&file.path, PW, new, &[], fine, cx);
        began.expect("it begins");
    });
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
        bench.state.update(cx, |state, cx| {
            let harder = harder.clone();
            let change = move |database: &mut Database| database.config.kdf_config = harder;
            state.document_for_test().synced_for_test(change);
            if waits {
                state.readies_a_draft_key(cx);
            }
        });
        cx.run_until_parked();
        assert_eq!(bench.lock_with(editor, cx), !waits);
        let costs = bench.state.read_with(cx, |state, _| {
            let waiting = state.drafts.waiting.first();
            waiting.map(|waiting| waiting.draft.cost_for_test())
        });
        assert_eq!(costs, waits.then(|| harder.clone()));
    }
}

/// The draft was sealed with what the vault cost then. If the vault costs more
/// by the unlock, the key that comes with the draft is not used again.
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
        let editor = bench.comes_back(cx).expect("the draft");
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

/// The key fits and the draft is damaged. Half of one does not come back.
#[gpui::test]
fn a_damaged_draft_is_let_go_as_well(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    bench.state.update(cx, |state, _| {
        state.drafts.waiting[0].draft.damage_for_test();
    });
    bench.unlock(&file, cx);
    assert!(bench.comes_back(cx).is_none());
    assert_eq!(bench.says(cx).len(), 1);
    assert!(!bench.waits(&file, cx));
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
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    bench.state.read_with(cx, |state, _| {
        assert!(matches!(state.drafts.waiting[0].key, Opening::Not));
    });
    bench.unlock(&file, cx);
    assert!(bench.comes_back(cx).is_some());
}

/// Whoever quits is told once that something waits, and may go then. Another
/// draft is another thing to be told of.
#[gpui::test]
fn quitting_is_warned_about_once(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let warns =
        |cx: &mut TestAppContext| bench.state.update(cx, |state, _| state.warns_of_a_draft());
    assert!(!warns(cx), "nothing waits");
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    assert!(warns(cx));
    assert!(!warns(cx), "told already");
    assert!(warns(cx), "and somebody has changed their mind");
    bench.unlock(&file, cx);
    let editor = bench.comes_back(cx).expect("the draft");
    assert!(!warns(cx), "it is back");
    bench.lock_with(editor, cx);
    assert!(warns(cx));
    // Another one is another thing to lose.
    let work = bench.open("Work.kdbx", cx);
    let editor = bench.edit(&work, cx);
    bench.lock_with(editor, cx);
    assert!(warns(cx));
}

/// The vault cannot be taken off the list, which would leave a draft that
/// nobody ever sees again.
#[gpui::test]
fn a_vault_stays_on_the_list_for_its_draft(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let file = bench.open("Home.kdbx", cx);
    let refused = |cx: &mut TestAppContext| {
        let state = &bench.state;
        state.update(cx, |state, cx| state.what_holds_up_removal(&file.path, cx))
    };
    bench.lock(cx);
    assert_eq!(refused(cx), None);
    bench.unlock(&file, cx);
    let editor = bench.edit(&file, cx);
    bench.lock_with(editor, cx);
    assert_eq!(refused(cx), Some(RemovalRefused::DraftWaits));
    bench.unlock(&file, cx);
    assert_eq!(
        refused(cx),
        Some(RemovalRefused::DraftWaits),
        "not yet back"
    );
    assert!(bench.comes_back(cx).is_some());
    assert_eq!(refused(cx), None);
}
