use gpui::{Entity, TestAppContext};

use super::*;
use crate::app::actions::quit_waits_for_a_save;
use crate::app::editor::{FormField, Wrong};
use crate::app::kinds::KEY_NUMBER;
use crate::app::services::settings::change_in_memory;
use crate::clipboard::AccessBehavior;
use crate::clipboard::fake::FakePasteboard;
use crate::domain::{CustomField, VaultGroup};
use crate::keepass::merge::{self, Resolutions, Side};
use crate::keepass::password_rule::{PasswordRule, RuleKind};
use crate::keepass::{EntryField, EntryFile, KeePassRepository};

mod random;

fn rule() -> PasswordRule {
    PasswordRule::new(RuleKind::Mixed)
}

const AWAY: &str = "/nonexistent/ferrispass-editor/work.kdbx";

fn document() -> (VaultDocument, String) {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let mut document = VaultDocument::new(Database::new(), snapshot, "pw".to_string(), None);
    let root = document.database().root().id().to_string();
    let draft = EntryDraft {
        title: "Mail".into(),
        password: Zeroizing::new("in the file".into()),
        ..EntryDraft::default()
    };
    let entry = document.create_entry(&root, &draft).expect("an entry");
    document.note_in_file(document.generation());
    (document, entry)
}

/// The editor goes over all of it with every key.
#[test]
fn an_entry_with_too_much_in_it_has_no_editor() {
    for (letters, opens) in [(1_000, true), (2_000_000, false)] {
        let (mut document, entry) = document();
        let notes = "a".repeat(letters);
        document
            .change_entry(&entry, |draft| draft.notes = notes)
            .expect("changed");
        let mut state = AppState::default();
        state.open_for_test(PathBuf::from(AWAY), document);
        assert_eq!(state.open_editor(&entry).is_some(), opens, "{letters}");
    }
}

struct Bench {
    state: Entity<AppState>,
    folder: tempfile::TempDir,
    editor: EditSession,
    entry: String,
}

/// A vault whose file can't be written, and an editor with a new password.
fn bench(cx: &mut TestAppContext) -> Bench {
    let state = cx.new(|_| AppState::default());
    let (document, entry) = document();
    let mut editor = state.update(cx, |state, _| {
        state.open_for_test(PathBuf::from(AWAY), document);
        state.open_editor(&entry).expect("the entry")
    });
    editor.set_text(EntryField::Password, "first try");
    Bench {
        state,
        folder: tempfile::tempdir().expect("a folder"),
        editor,
        entry,
    }
}

impl Bench {
    fn save(&mut self, cx: &mut TestAppContext) -> EditorSave {
        self.state.update(cx, |state, cx| {
            let saved = state.save_editor(&mut self.editor, None, cx);
            saved.expect("no field is wrong")
        })
    }

    fn discard(&mut self, cx: &mut TestAppContext) -> bool {
        self.state.update(cx, |state, cx| {
            let discarded = state.discard_editor(&mut self.editor, cx);
            discarded.expect("it works") == EditorDiscard::Done
        })
    }

    fn now(&mut self, cx: &mut TestAppContext) -> EditorState {
        self.state
            .read_with(cx, |state, _| state.editor_state(&mut self.editor))
    }

    fn there(&self) -> PathBuf {
        self.folder.path().join("work.kdbx")
    }

    /// The file can be written from here on.
    fn repair(&self, cx: &mut TestAppContext) {
        self.point_to(cx, self.there());
    }

    fn point_to(&self, cx: &mut TestAppContext, there: PathBuf) -> PathBuf {
        self.state.update(cx, |state, _| {
            let VaultStatus::Open { path, .. } = &mut state.vault else {
                panic!("the vault is open");
            };
            std::mem::replace(path, there)
        })
    }

    /// The file can't be written until it is pointed to again.
    fn break_file(&self, cx: &mut TestAppContext) -> PathBuf {
        self.point_to(cx, AWAY.into())
    }

    fn password(&self, cx: &mut TestAppContext) -> String {
        self.state.update(cx, |state, _| {
            let password = state.document_for_test().password_for_entry(&self.entry);
            password.expect("the entry").to_string()
        })
    }
}

/// A save that fails changes nothing about what the editor shows as changed,
/// and the one that works leaves one earlier version in the file: the password
/// it really had.
#[gpui::test]
fn a_save_that_failed_is_replaced_by_the_next_one(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let password = FormField::from(EntryField::Password);
    assert_eq!(bench.now(cx), EditorState::InFile, "nothing was saved yet");
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    assert_eq!(bench.now(cx), EditorState::OnItsWay);
    cx.run_until_parked();
    assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
    assert_eq!(bench.editor.changes(), std::slice::from_ref(&password));
    let in_file = &bench.editor.fields_in_file().password;
    assert_eq!(in_file.as_str(), "in the file");

    bench.repair(cx);
    bench.editor.set_text(EntryField::Password, "second try");
    let day = chrono::NaiveDate::from_ymd_opt(2030, 1, 31);
    bench.editor.set_valid_until(day);
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(!bench.editor.has_changes(), "the file has it");

    let file = KeePassRepository::open_with_password(bench.there(), "pw").expect("it opens");
    let entry = file.database().iter_all_entries().next().expect("an entry");
    assert_eq!(entry.get_password(), Some("second try"));
    let id = entry.id().to_string();
    let read_again = file.open_entry(&id).expect("the entry");
    assert_eq!(read_again.fields(), bench.editor.fields());
    assert_eq!(bench.editor.valid_until(), day);
    let earlier = entry.history.as_ref().expect("an earlier version");
    let earlier: Vec<_> = earlier.get_entries().iter().collect();
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[0].get_password(), Some("in the file"));
}

/// The window doesn't have to ask first whether everything is right.
#[gpui::test]
fn a_wrong_value_is_not_saved(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.editor.set_text(EntryField::OneTimeCode, "123456");
    let wrong = Unready::Wrong(EntryField::OneTimeCode, Wrong::CodeNotKey);
    assert_eq!(bench.save(cx), EditorSave::Unready(wrong));
    assert_eq!(bench.password(cx), "in the file");
}

/// Giving up a save that failed leaves nothing to save, so nothing warns about
/// it either, not even when quitting.
#[gpui::test]
fn giving_up_a_failed_save_ends_its_warning(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.save(cx);
    cx.run_until_parked();
    assert!(cx.update(quit_waits_for_a_save));
    assert!(bench.discard(cx));
    assert_eq!(bench.password(cx), "in the file");
    assert!(!bench.editor.has_changes());
    assert_eq!(bench.now(cx), EditorState::InFile);
    bench.state.read_with(cx, |state, _| {
        assert_eq!(state.unsaved_vaults(), []);
        assert_eq!(state.save_trouble(), None);
        assert_eq!(state.save_status, SaveStatus::Idle);
    });
    assert!(!cx.update(quit_waits_for_a_save));
}

/// Something else in the vault still waits for its file, so giving up the edit
/// tries again for that.
#[gpui::test]
fn giving_up_saves_what_else_is_waiting(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.state.update(cx, |state, cx| {
        let root = state.document_for_test().database().root().id().to_string();
        state.create_group(&root, "Added", cx).expect("a folder");
    });
    cx.run_until_parked();
    bench.save(cx);
    cx.run_until_parked();
    bench.repair(cx);
    assert!(bench.discard(cx));
    cx.run_until_parked();
    let file = KeePassRepository::open_with_password(bench.there(), "pw").expect("it opens");
    let mut folders = file.snapshot().root.groups.iter();
    assert!(folders.any(|folder| folder.name == "Added"));
    let entry = file.database().iter_all_entries().next().expect("an entry");
    assert_eq!(entry.get_password(), Some("in the file"));
}

/// While a save is on its way nobody knows what the file will have. So it is
/// neither replaced nor taken back.
#[gpui::test]
fn nothing_is_taken_back_while_a_save_is_on_its_way(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.repair(cx);
    bench.editor.roll_password(rule());
    let saved = bench.editor.text(EntryField::Password);
    bench.save(cx);
    bench.editor.set_text(EntryField::Password, "second try");
    assert_eq!(bench.save(cx), EditorSave::StillSaving);
    let typed = bench.editor.text(EntryField::Password);
    assert_eq!(
        typed.as_str(),
        "second try",
        "a refused save changes nothing"
    );

    bench.editor.roll_password(rule());
    assert!(!bench.discard(cx));
    assert_eq!(bench.password(cx), *saved);
    assert_eq!(bench.editor.text(EntryField::Password), saved);
    assert_eq!(bench.editor.rolled(), None);
    assert_eq!(bench.now(cx), EditorState::OnItsWay, "that goes on");
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    let state = &bench.state;
    let step = state.read_with(cx, |state, _| state.open_step(&bench.entry));
    assert!(step.is_some(), "it was made here, and the file has it");
}

/// Another editor of the same entry was opened before that save. What it would
/// save on top has to wait just as well. It can give up what is only in its
/// own form, and that changes nothing about the save.
#[gpui::test]
fn another_editor_waits_for_the_save_too(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.repair(cx);
    let state = bench.state.clone();
    let mut other = state.read_with(cx, |state, _| {
        let other = state.open_editor(&bench.entry);
        other.expect("the entry")
    });
    bench.save(cx);
    other.set_text(EntryField::Password, "other");
    let saved = state.update(cx, |state, cx| state.save_editor(&mut other, None, cx));
    assert!(matches!(saved, Ok(EditorSave::StillSaving)));
    let given_up = state.update(cx, |state, cx| state.discard_editor(&mut other, cx));
    assert!(matches!(given_up, Ok(EditorDiscard::Done)));
    assert_eq!(other.text(EntryField::Password).as_str(), "first try");
    assert_eq!(bench.password(cx), "first try");
    cx.run_until_parked();

    let file = KeePassRepository::open_with_password(bench.there(), "pw").expect("it opens");
    let in_file = file.password_for_entry(&bench.entry).expect("a password");
    assert_eq!(in_file.as_str(), "first try");
    assert_eq!(bench.password(cx), "first try");
    let other_state = state.read_with(cx, |state, _| state.editor_state(&mut other));
    assert_eq!(other_state, EditorState::InFile);
    assert!(!other.has_changes());
}

impl Bench {
    fn vault_has_all(&self, cx: &mut TestAppContext) -> bool {
        let state = &self.state;
        state.read_with(cx, |state, _| state.vault_has_all_of(&self.editor))
    }
}

/// Whoever closes an editor is asked only if something would be lost. What a
/// save has brought into the open vault is not, whether the file has it or not.
#[gpui::test]
fn closing_loses_nothing_that_the_vault_has(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    assert!(!bench.vault_has_all(cx), "it is not saved yet");
    bench.save(cx);
    assert!(bench.vault_has_all(cx));
    cx.run_until_parked();
    assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
    assert!(bench.vault_has_all(cx), "the save has failed");

    bench.editor.set_text(EntryField::Password, "in the file");
    assert!(
        !bench.vault_has_all(cx),
        "that is taken back in the form only"
    );
    bench.editor.set_text(EntryField::Password, "first try");
    assert!(bench.vault_has_all(cx));
    let expires = EntryField::Expires;
    bench.editor.set_text(expires.clone(), "13/99");
    assert!(!bench.vault_has_all(cx), "no month yet");
    bench.editor.set_text(expires, "");
    bench.editor.set_tags(vec!["mail".into()]);
    assert!(!bench.vault_has_all(cx));
    bench.editor.set_tags(Vec::new());
    let file = EntryFile::new("key.txt", Zeroizing::new(b"key".to_vec()));
    bench.editor.add_file(file.expect("it is small"));
    assert!(!bench.vault_has_all(cx));
    bench.editor.remove_file("key.txt");
    assert!(bench.vault_has_all(cx));

    let entry = bench.entry.clone();
    bench.state.update(cx, |state, cx| {
        state.toggle_starred(&entry, cx).expect("the entry");
    });
    assert!(bench.vault_has_all(cx), "only changed elsewhere");
    let state = &bench.state;
    state.update(cx, |state, _| {
        let gone = state.document_for_test().delete_entry_permanent(&entry);
        gone.expect("it goes");
    });
    assert!(!bench.vault_has_all(cx), "the entry is gone");
}

/// A password and another folder are saved and the save fails. Then a sync
/// brings another password. The folder is still the one from here, so the edit
/// is as unsaved as before, but the vault does not have all of it.
#[gpui::test]
fn closing_loses_what_a_sync_was_put_over(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let folder = bench.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let root = document.database().root().id().to_string();
        document.create_group(&root, "Work").expect("a folder")
    });
    bench.editor.set_folder(&folder);
    assert!(!bench.vault_has_all(cx));
    bench.save(cx);
    cx.run_until_parked();
    bench.sync_brings(cx, "theirs");
    assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
    assert!(!bench.vault_has_all(cx));

    bench.editor.set_text(EntryField::Password, "theirs");
    assert!(bench.vault_has_all(cx), "both are there");
    bench.editor.set_text(EntryField::Password, "in the file");
    assert!(!bench.vault_has_all(cx), "nobody has saved that one again");
}

/// A new entry is in no vault before its first save.
#[gpui::test]
fn closing_loses_a_new_entry_that_was_never_saved(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let (first, second) = bench.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let root = document.database().root().id().to_string();
        let folder = document.create_group(&root, "Work").expect("a folder");
        (root, folder)
    });
    let new = |state: &AppState, _: &gpui::App| state.open_new_editor(EditKind::Login, &first);
    bench.editor = bench.state.read_with(cx, new).expect("an open vault");
    assert!(bench.vault_has_all(cx), "nothing is in the form");
    bench.editor.set_text(EntryField::Title, "Bank");
    bench.editor.add_extra(CustomField {
        key: KEY_NUMBER.into(),
        value: "4111 1111 1111 1111".into(),
        protected: false,
    });
    assert!(!bench.vault_has_all(cx));
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    cx.run_until_parked();
    assert!(bench.vault_has_all(cx), "the file does not have it");

    // Only the icon tells that this is a card.
    bench.editor.set_kind(EditKind::Card);
    assert!(!bench.vault_has_all(cx), "the kind is new");
    bench.editor.set_kind(EditKind::Login);
    assert!(bench.vault_has_all(cx));
    bench.editor.set_folder(&second);
    assert!(!bench.vault_has_all(cx), "the folder is new");
}

/// Written, and only macOS's word is missing: the file has it, so there is
/// nothing to replace or to take back.
#[gpui::test]
fn a_save_that_only_waits_to_be_confirmed_is_in_the_file(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let mut bench = bench(cx);
    bench.repair(cx);
    let mode = |mode: u32| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(bench.folder.path(), mode).expect("the folder's permissions");
    };
    // Files can be made and renamed in it, and it can't be opened.
    mode(0o300);
    bench.state.update(cx, |state, cx| {
        let saved = state.save_editor(&mut bench.editor, None, cx);
        assert!(matches!(saved, Ok(EditorSave::Done(_))));
    });
    cx.run_until_parked();
    mode(0o700);
    let trouble = bench.state.read_with(cx, |state, _| state.save_trouble());
    assert_eq!(trouble, Some(SaveTrouble::Unconfirmed));
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(!bench.editor.has_changes());
    assert!(bench.discard(cx));
    assert_eq!(bench.password(cx), "first try");
    let trouble =
        |cx: &mut TestAppContext| bench.state.read_with(cx, |state, _| state.save_trouble());
    assert_eq!(trouble(cx), Some(SaveTrouble::Unconfirmed), "still open");

    // "Save again" asks macOS once more, though there is nothing to write.
    bench.state.update(cx, |state, cx| {
        let saved = state.save_editor(&mut bench.editor, None, cx);
        let Ok(EditorSave::Done(done)) = saved else {
            panic!("{saved:?}");
        };
        assert!(!done.wrote(), "{done:?}");
        assert!(!state.saves_in_flight.is_empty(), "nobody asked");
    });
    cx.run_until_parked();
    assert_eq!(trouble(cx), None);
}

/// Two copies of a vault have the same entries, so an editor must know which
/// one it belongs to.
#[gpui::test]
fn an_edit_is_never_saved_into_another_vault(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.state.update(cx, |state, _| {
        let copy = state.document_for_test().database().clone();
        state.park_active();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let copy = VaultDocument::new(copy, snapshot, "pw".to_string(), None);
        state.open_for_test(PathBuf::from("/nonexistent/copy.kdbx"), copy);
    });
    assert_eq!(bench.save(cx), EditorSave::OtherVault);
    assert!(!bench.discard(cx));
    assert_eq!(bench.password(cx), "in the file");
    let typed = bench.editor.text(EntryField::Password);
    assert_eq!(typed.as_str(), "first try", "it stays in the form");
}

/// A merge writes the whole vault, and the edit with it.
#[gpui::test]
fn a_merge_brings_the_edit_into_the_file(cx: &mut TestAppContext) {
    // The upload after it gets no answer.
    let _server = crate::sync::http::fake::serve(|_| (0, String::new()));
    let mut bench = bench(cx);
    bench.save(cx);
    cx.run_until_parked();
    bench.repair(cx);
    let there = bench.there();
    bench.state.update(cx, |state, cx| {
        let binding =
            super::super::park_tests::fake_binding_for("a@example.invalid", there.clone(), "item");
        state.sync = Some(binding);
        let vault = bench.editor.vault();
        let owner = state.sync_session_for(&there).expect("its sync session");
        let mut merged = state.database_clone_for(&there).expect("the vault");
        merged.root_mut().add_entry();
        let generation = state.document_generation_for_session(&there, vault);
        state.commit_merged_for(
            &there,
            owner,
            merged,
            "etag-1".to_string(),
            0,
            true,
            Vec::new(),
            generation.expect("the vault"),
            true,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(there.exists());
    assert_eq!(bench.now(cx), EditorState::InFile);
    let in_file = &bench.editor.fields_in_file().password;
    assert_eq!(in_file.as_str(), "first try");
    let is_in_file = bench
        .state
        .update(cx, |state, _| state.document_for_test().is_in_file());
    assert!(is_in_file, "the merge was counted as unsaved");
}

/// A new master password is written with everything the vault has by then. The
/// editor hears that its entry is in the file, and has nothing to take back.
#[gpui::test]
fn a_new_master_password_takes_the_edit_along(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.save(cx);
    cx.run_until_parked();
    assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
    bench.repair(cx);
    let there = bench.there();
    let begun = bench.state.update(cx, |state, cx| {
        let judge = |_: &str, _: &[&str]| Ok::<(), ()>(());
        state.change_master_password(&there, "pw", "new".to_string().into(), &[], judge, cx)
    });
    begun.expect("it begins");
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    let in_file = |file: &std::path::Path, entry: &str| {
        let vault = KeePassRepository::open_with_password(file, "new").expect("the file");
        vault.password_for_entry(entry).expect("the entry")
    };
    assert_eq!(in_file(&there, &bench.entry).as_str(), "first try");
    assert!(bench.discard(cx));
    assert_eq!(bench.password(cx), "first try");
    bench
        .editor
        .set_text(EntryField::Password, "after the change");
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert_eq!(in_file(&there, &bench.entry).as_str(), "after the change");
}

/// The list and the new entry are on screen at once, and gone again when it is
/// given up.
#[gpui::test]
fn a_new_entry_is_shown_and_goes_when_it_is_given_up(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let root = bench.state.update(cx, |state, _| {
        state.document_for_test().database().root().id().to_string()
    });
    bench.editor = bench.state.read_with(cx, |state, _| {
        state
            .open_new_editor(EditKind::Login, &root)
            .expect("the vault is open")
    });
    bench.editor.set_text(EntryField::Title, "New");
    bench.save(cx);
    let titles = |cx: &mut TestAppContext| {
        bench.state.read_with(cx, |state, _| {
            let VaultStatus::Open {
                visible_entries, ..
            } = &state.vault
            else {
                panic!("the vault is open");
            };
            let mut titles: Vec<_> = visible_entries.iter().map(|it| it.title.clone()).collect();
            titles.sort();
            titles
        })
    };
    assert_eq!(titles(cx), ["Mail", "New"]);
    let selected = bench.state.read_with(cx, |state, _| match &state.vault {
        VaultStatus::Open {
            selected_entry_id, ..
        } => selected_entry_id.clone(),
        _ => None,
    });
    assert_eq!(selected.as_deref(), bench.editor.entry_id());
    cx.run_until_parked();
    let discarded = bench
        .state
        .update(cx, |state, cx| state.discard_editor(&mut bench.editor, cx));
    assert!(matches!(discarded, Ok(EditorDiscard::Done)));
    assert_eq!(titles(cx), ["Mail"]);
    assert_eq!(bench.editor.entry_id(), None);
}

/// The website asks for the old password, and it goes the way of every other
/// one: as a secret, and gone again after the time in the settings.
#[gpui::test]
fn the_previous_password_is_copied_like_any_other(cx: &mut TestAppContext) {
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    cx.update(|cx| {
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
        change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(30));
    });
    let mut bench = bench(cx);
    let entry = bench.entry.clone();
    let copy = |state: &Entity<AppState>, cx: &mut TestAppContext| {
        state.update(cx, |state, cx| {
            let copied = state.copy_previous_password(&entry, cx);
            let has_one = state.has_previous_password(&entry);
            assert_eq!(has_one, copied != PreviousCopy::NothingToCopy);
            copied
        })
    };
    assert_eq!(copy(&bench.state, cx), PreviousCopy::NothingToCopy);
    assert_eq!(pasteboard.ledger().writes, 0);

    bench.save(cx);
    let clear_after = Some(Duration::from_secs(30));
    assert_eq!(copy(&bench.state, cx), PreviousCopy::Copied { clear_after });
    assert_eq!(pasteboard.ledger().text.as_deref(), Some("in the file"));
    assert!(pasteboard.ledger().marked);
    cx.executor().advance_clock(Duration::from_secs(31));
    cx.run_until_parked();
    assert_eq!(pasteboard.ledger().text, None);

    pasteboard.fail_writes(true);
    assert_eq!(copy(&bench.state, cx), PreviousCopy::Failed);
}

/// The website still has the old password. That is remembered until somebody
/// says it is done, whatever else is saved in between, and only for a password
/// that was made here.
#[gpui::test]
fn a_new_password_leaves_a_step_open(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.repair(cx);
    let entry = bench.entry.clone();
    let step = |bench: &Bench, cx: &mut TestAppContext| {
        bench
            .state
            .read_with(cx, |state, _| state.open_step(&entry))
    };
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert_eq!(step(&bench, cx), None, "it was typed");

    bench.editor.roll_password(rule());
    assert_eq!(step(&bench, cx), None, "it is not saved yet");
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    let open = step(&bench, cx).expect("a step");
    assert!(open.has_previous);
    assert!(open.text.starts_with("The new password is saved."));

    bench.editor.set_text(EntryField::Notes, "x");
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(step(&bench, cx).is_some(), "the notes are no answer");
    let file = KeePassRepository::open_with_password(bench.there(), "pw").expect("it opens");
    assert!(!file.has_open_step(&entry), "it is in no file");

    bench
        .state
        .update(cx, |state, cx| state.finish_step(&entry, cx));
    assert_eq!(step(&bench, cx), None);

    bench.editor.roll_password(rule());
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(step(&bench, cx).is_some());
    bench
        .editor
        .set_text(EntryField::Password, "from the website");
    bench.save(cx);
    assert_eq!(step(&bench, cx), None, "this one may be the one there");
}

/// Before the file has the new password, nobody should change it anywhere
/// else. A save that failed and is given up or replaced leaves the step as it
/// was.
#[gpui::test]
fn a_step_waits_for_the_file_and_goes_with_a_save_that_failed(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let entry = bench.entry.clone();
    let is_open = |bench: &Bench, cx: &mut TestAppContext| {
        let state = &bench.state;
        state.read_with(cx, |state, _| state.open_step(&entry).is_some())
    };
    let roll = |bench: &mut Bench, cx: &mut TestAppContext| {
        bench.editor.roll_password(rule());
        bench.save(cx);
        cx.run_until_parked();
        assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
        assert!(!is_open(bench, cx), "the file has the old one");
    };
    roll(&mut bench, cx);
    assert!(bench.discard(cx));
    roll(&mut bench, cx);
    bench.editor.take_back(&EntryField::Password.into());
    bench.editor.set_text(EntryField::Notes, "x");
    bench.repair(cx);
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(!is_open(&bench, cx), "neither try counted");

    bench.editor.roll_password(rule());
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(is_open(&bench, cx));
    let good = bench.break_file(cx);
    bench.editor.set_text(EntryField::Password, "typed");
    bench.save(cx);
    cx.run_until_parked();
    assert!(!is_open(&bench, cx));
    assert!(bench.discard(cx));
    assert!(is_open(&bench, cx), "the one before is still to be done");
    bench.point_to(cx, good);

    // Typed here what somebody else put into the vault: nothing to write, and
    // nothing to put back later.
    bench.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let changed = document.change_entry(&entry, |fields| {
            fields.password = Zeroizing::new("theirs".into());
        });
        changed.expect("changed elsewhere");
    });
    bench.editor.set_text(EntryField::Password, "theirs");
    bench.save(cx);
    cx.run_until_parked();
    assert!(!is_open(&bench, cx));
    bench.editor.set_text(EntryField::Notes, "y");
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(!is_open(&bench, cx));
}

/// Nothing about it outlives the open vault.
#[gpui::test]
fn a_lock_ends_every_open_step(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.repair(cx);
    let entry = bench.entry.clone();
    bench.editor.roll_password(rule());
    bench.save(cx);
    cx.run_until_parked();
    let there = bench.there();
    bench.state.update(cx, |state, cx| {
        assert!(state.open_step(&entry).is_some());
        assert!(state.lock_vault(cx));
        assert_eq!(state.open_step(&entry), None);
        let file = KeePassRepository::open_with_password(there.clone(), "pw");
        state.open_for_test(there, file.expect("it opens"));
        assert_eq!(state.open_step(&entry), None);
    });
}

/// A file that is added while the vault can't be saved reaches it with the
/// next try, without being chosen again.
#[gpui::test]
fn a_file_is_saved_with_its_entry(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let contents = Zeroizing::new(b"ssh-ed25519".to_vec());
    let key = EntryFile::new("key.pub", contents).expect("it is small");
    bench.editor.add_file(key.clone());
    bench.save(cx);
    cx.run_until_parked();
    assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
    let is_new = FormField::File("key.pub".into());
    assert!(bench.editor.is_changed(&is_new), "the file lacks it");
    bench.repair(cx);
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert!(!bench.editor.has_changes());
    let file = KeePassRepository::open_with_password(bench.there(), "pw").expect("it opens");
    let entry = file.open_entry(&bench.entry).expect("the entry");
    assert_eq!(entry.fields().files, [key]);
}

/// A folder made while an entry is edited is picked there. Nothing else in the
/// window moves, and the entry is not saved with it.
#[gpui::test]
fn a_new_folder_is_picked_in_the_editor(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.repair(cx);
    let state = bench.state.clone();
    let editor = &mut bench.editor;
    state.update(cx, |state, cx| {
        let list = state.folders_for_editor(editor, "").expect("the vault");
        assert!(list.folders.is_empty());
        assert_eq!(editor.folder(), list.top);
        let selection = |state: &AppState| {
            let VaultStatus::Open { selection, .. } = &state.vault else {
                panic!("the vault is open");
            };
            selection.clone()
        };
        let before = selection(state);

        let made = state.create_folder_for_editor(editor, &list.top, " North ", cx);
        assert!(made.is_ok());
        let north = editor.folder().to_string();
        let made = state.create_folder_for_editor(editor, &north, "Portals", cx);
        assert!(made.is_ok());
        let list = state.folders_for_editor(editor, "port").expect("the vault");
        assert_eq!(list.folders.len(), 1);
        assert_eq!(list.folders[0].id, editor.folder());
        assert_eq!(list.folders[0].inside, "North");
        assert!(editor.is_changed(&EntryField::Folder.into()));
        assert_eq!(selection(state), before);
    });
    cx.run_until_parked();
    let file = KeePassRepository::open_with_password(bench.there(), "pw").expect("it opens");
    assert_eq!(file.snapshot().root.groups[0].name, "North");
    let entry = file.password_for_entry(&bench.entry).expect("the entry");
    assert_eq!(
        entry.as_str(),
        "in the file",
        "the entry waits for its own save"
    );

    let editor = &mut bench.editor;
    state.update(cx, |state, cx| {
        let north = state.document_for_test().snapshot().root.groups[0]
            .id
            .clone();
        let portals = editor.folder().to_string();
        let nameless = state.create_folder_for_editor(editor, &portals, " ", cx);
        assert!(matches!(nameless, Err(MutationError::GroupNameEmpty)));
        state.delete_group(&north, cx).expect("into the Trash");
        let gone = state.create_folder_for_editor(editor, &portals, "Test", cx);
        assert!(matches!(gone, Err(MutationError::GroupInRecycleBin)));
        assert_eq!(editor.folder(), portals);
        let list = state.folders_for_editor(editor, "").expect("the vault");
        assert!(list.folders.is_empty(), "the Trash is no folder");
    });
}

/// The folders of another vault are no place for this entry.
#[gpui::test]
fn an_editor_makes_no_folder_in_another_vault(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let editor = &mut bench.editor;
    bench.state.update(cx, |state, cx| {
        let (other, _) = document();
        let top = other.database().root().id().to_string();
        state.open_for_test(PathBuf::from("/nonexistent/other.kdbx"), other);
        assert!(state.folders_for_editor(editor, "").is_none());
        let made = state.create_folder_for_editor(editor, &top, "North", cx);
        assert!(matches!(made, Err(MutationError::GroupNotFound)));
        let snapshot = state.document_for_test().snapshot();
        assert!(snapshot.root.groups.is_empty());
    });
}

fn selected(state: &AppState) -> Option<String> {
    let VaultStatus::Open {
        selected_entry_id,
        selected_strength,
        ..
    } = &state.vault
    else {
        panic!("the vault is open");
    };
    let has_password = selected_entry_id.as_ref().and_then(|id| {
        let VaultStatus::Open { document, .. } = &state.vault else {
            return None;
        };
        document.strength_for_entry(id)
    });
    assert_eq!(*selected_strength, has_password);
    selected_entry_id.clone()
}

/// A try that can't even be made changes nothing about where the last one is.
#[gpui::test]
fn a_refused_save_does_not_open_the_step(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.editor.roll_password(rule());
    bench.save(cx);
    cx.run_until_parked();
    for _ in 0..2 {
        bench.editor.add_extra(crate::domain::CustomField {
            key: "Portal".into(),
            value: "x".into(),
            protected: false,
        });
    }
    bench.state.update(cx, |state, cx| {
        let refused = state.save_editor(&mut bench.editor, None, cx);
        assert!(matches!(refused, Err(MutationError::FieldNameTwice)));
        assert_eq!(state.open_step(&bench.entry), None, "the file lacks it");
        assert!(!state.document_for_test().is_in_file());
    });
    assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
}

/// The save before the one that failed is in the file, and macOS never said
/// that it is safe there. Giving up the second one does not settle that.
#[gpui::test]
fn giving_up_does_not_confirm_the_save_before(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let mut bench = bench(cx);
    bench.repair(cx);
    let mode = |mode: u32| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(bench.folder.path(), mode).expect("the folder's permissions");
    };
    mode(0o300);
    let save = |editor: &mut EditSession, cx: &mut TestAppContext| {
        bench.state.update(cx, |state, cx| {
            let saved = state.save_editor(editor, None, cx);
            assert!(matches!(saved, Ok(EditorSave::Done(_))));
        });
        cx.run_until_parked();
    };
    save(&mut bench.editor, cx);
    let trouble =
        |cx: &mut TestAppContext| bench.state.read_with(cx, |state, _| state.save_trouble());
    assert_eq!(trouble(cx), Some(SaveTrouble::Unconfirmed));

    let good = bench.point_to(cx, AWAY.into());
    let only_asks = |state: &AppState, target: &Path| {
        let session = state.active_vault_session_id.expect("an open vault");
        state.only_confirmation_is_missing(target, session)
    };
    let again = |cx: &mut TestAppContext| {
        bench
            .state
            .update(cx, |state, cx| state.save_on_request(cx));
        cx.run_until_parked();
    };
    again(cx);
    bench.state.read_with(cx, |state, _| {
        assert!(
            !only_asks(state, Path::new(AWAY)),
            "there was no answer, so all is written again"
        );
    });
    bench.point_to(cx, good.clone());
    again(cx);
    assert_eq!(trouble(cx), Some(SaveTrouble::Unconfirmed));

    bench.point_to(cx, AWAY.into());
    bench.editor.set_text(EntryField::Password, "never saved");
    save(&mut bench.editor, cx);
    assert!(trouble(cx).is_some_and(|it| it != SaveTrouble::Unconfirmed));
    bench.point_to(cx, good);
    bench.state.update(cx, |state, cx| {
        let discarded = state.discard_editor(&mut bench.editor, cx);
        assert!(discarded.is_ok());
        assert!(state.document_for_test().is_in_file());
        assert!(!state.saves_in_flight.is_empty(), "nobody asks macOS");
    });
    cx.run_until_parked();
    assert_eq!(trouble(cx), Some(SaveTrouble::Unconfirmed), "still open");
    mode(0o700);
    bench
        .state
        .update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert_eq!(trouble(cx), None);
}

/// A new entry that is given up is gone, so nothing may go on pointing at it.
#[gpui::test]
fn nothing_points_at_a_new_entry_that_was_given_up(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    let root = bench.editor.folder().to_string();
    let mut editor = bench.state.read_with(cx, |state, _| {
        let editor = state.open_new_editor(EditKind::Login, &root);
        editor.expect("the vault is open")
    });
    editor.set_text(EntryField::Title, "New");
    std::mem::swap(&mut editor, &mut bench.editor);
    bench.save(cx);
    cx.run_until_parked();
    let new = bench.editor.entry_id().map(str::to_string);
    bench
        .state
        .update(cx, |state, _| assert_eq!(selected(state), new));
    bench.discard(cx);
    let mail = Some(bench.entry.clone());
    bench.state.update(cx, |state, _| {
        assert_eq!(selected(state), mail, "the list has only this one");
    });
}

/// An entry that was deleted for good and is wanted back is another one, and
/// what was still to be done about its password goes along. It waits for the
/// file as any other step.
#[gpui::test]
fn an_open_step_follows_the_entry_that_comes_back(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.repair(cx);
    bench.editor.roll_password(rule());
    bench.save(cx);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    let good = bench.break_file(cx);
    let rolled = bench.editor.text(EntryField::Password);
    bench.editor.set_text(EntryField::Password, "typed");
    bench.save(cx);
    cx.run_until_parked();
    let old = bench.entry.clone();
    bench.state.update(cx, |state, _| {
        let removed = state.document_for_test().delete_entry_permanent(&old);
        removed.expect("the entry");
    });
    bench.editor.set_text(EntryField::Password, &rolled);
    bench.state.update(cx, |state, cx| {
        let answer = Some(Deleted::ForGood);
        let saved = state.save_editor(&mut bench.editor, answer, cx);
        assert!(matches!(saved, Ok(EditorSave::Done(_))));
    });
    cx.run_until_parked();
    let new = bench.editor.entry_id().expect("a new entry").to_string();
    assert_ne!(new, old);
    let step = |entry: &str, cx: &mut TestAppContext| {
        bench
            .state
            .read_with(cx, |state, _| state.open_step(entry).is_some())
    };
    assert!(!step(&new, cx), "the file has no such entry");
    bench.point_to(cx, good);
    bench
        .state
        .update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert!(step(&new, cx));
}

/// An editor that stayed after that would keep the entry in memory.
#[gpui::test]
fn an_editor_is_told_that_its_vault_is_locked(cx: &mut TestAppContext) {
    for is_saved in [true, false] {
        let mut bench = bench(cx);
        if is_saved {
            bench.repair(cx);
        }
        bench.save(cx);
        cx.run_until_parked();
        assert_eq!(bench.now(cx) == EditorState::InFile, is_saved);
        let is_gone = bench.state.update(cx, |state, cx| state.lock_vault(cx));
        assert_eq!(is_gone, is_saved, "what is not saved is kept");
        assert_eq!(bench.now(cx), EditorState::Locked);
    }
}

/// What each copy command stands for, whichever window asks. A field without a
/// value is as good as none, and what copies nothing has no value.
#[gpui::test]
fn each_copy_command_has_its_value(cx: &mut TestAppContext) {
    use crate::app::registry::{CommandId, commands};
    let bench = bench(cx);
    let extra = |key: &str, value: &str| crate::domain::CustomField {
        key: key.into(),
        value: value.into(),
        protected: true,
    };
    let entry = bench.state.update(cx, |state, _| {
        let VaultStatus::Open { document, .. } = &mut state.vault else {
            panic!("it is open");
        };
        let root = document.database().root().id().to_string();
        let draft = EntryDraft {
            title: "Everyday".into(),
            username: "alice".into(),
            password: Zeroizing::new("portal".into()),
            url: "https://bank.example".into(),
            otp: Zeroizing::new("JBSWY3DPEHPK3PXP".into()),
            custom_fields: vec![
                extra("Number", "4000 0012"),
                extra("PIN", "4711"),
                extra("CVV", "123"),
                extra("SSID", "Seven Gulls"),
            ],
            ..EntryDraft::default()
        };
        document.create_entry(&root, &draft).expect("an entry")
    });
    let values = |entry: &str, cx: &mut TestAppContext| -> Vec<(&'static str, String)> {
        bench.state.read_with(cx, |state, _| {
            let value = |command: CommandId| {
                let value = state.value_copied_by(command, entry)?;
                Some((command.as_str(), value.to_string()))
            };
            commands()
                .iter()
                .filter_map(|spec| value(spec.id))
                .collect()
        })
    };
    let expected = [
        ("entry.copy_username", "alice"),
        ("entry.copy_password", "portal"),
        ("entry.copy_network", "Seven Gulls"),
        ("entry.copy_number", "4000 0012"),
        ("entry.copy_pin", "4711"),
        ("entry.copy_security_code", "123"),
        ("entry.copy_url", "https://bank.example"),
    ];
    let expected = expected.map(|(command, value)| (command, value.to_string()));
    assert_eq!(values(&entry, cx), expected);
    let only_a_password = [("entry.copy_password", "in the file".to_string())];
    assert_eq!(values(&bench.entry, cx), only_a_password);
    assert_eq!(values("nobody", cx), []);
}

/// The file has the save, macOS did not confirm it, and the question fails
/// each time it is asked again. Giving up a later edit brings back the state in
/// the file, and that one is still not confirmed.
#[gpui::test]
fn a_confirmation_that_fails_again_and_again_is_not_forgotten(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.save_unconfirmed(cx);
    assert_eq!(bench.trouble(cx), Some(SaveTrouble::Unconfirmed));

    let good = bench.break_file(cx);
    for _ in 0..2 {
        bench.save_again(cx);
        assert!(bench.trouble(cx).is_some(), "there was no answer");
    }
    bench.editor.set_text(EntryField::Password, "never saved");
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    cx.run_until_parked();
    bench.point_to(cx, good);
    assert!(bench.discard(cx));
    bench.state.update(cx, |state, _| {
        assert!(state.document_for_test().is_in_file());
        assert!(!state.saves_in_flight.is_empty(), "nobody asks macOS");
        assert_eq!(state.unpersisted_vault_sessions.len(), 1);
    });
    cx.run_until_parked();
    assert_eq!(bench.trouble(cx), None);
}

impl Bench {
    /// The save is written, and macOS does not confirm it.
    fn save_unconfirmed(&mut self, cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = self.folder.path().to_path_buf();
        let mode = |mode: u32| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&folder, mode).expect("the folder's permissions");
        };
        self.repair(cx);
        // Files can be made and renamed in it, and it can't be opened.
        mode(0o300);
        assert!(matches!(self.save(cx), EditorSave::Done(_)));
        cx.run_until_parked();
        mode(0o700);
    }

    fn save_again(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| state.save_on_request(cx));
        cx.run_until_parked();
    }

    fn trouble(&self, cx: &mut TestAppContext) -> Option<SaveTrouble> {
        self.state.read_with(cx, |state, _| state.save_trouble())
    }
}

impl AppState {
    /// A sync brings another copy of the vault on screen, which has none of the
    /// edits that are not saved here. There, somebody has made `change` to the
    /// entry ten seconds later, so it wins. Where somebody is asked, they take
    /// the other side. The file does not get the result by itself.
    pub(crate) fn pretend_a_sync_came(
        &mut self,
        entry_id: &str,
        change: impl FnOnce(&mut EntryDraft),
        cx: &mut Context<Self>,
    ) {
        let VaultStatus::Open { document, path, .. } = &self.vault else {
            panic!("no vault is open");
        };
        let mut theirs = document.copy_without_unsaved_edits();
        theirs.change_entry_later(entry_id, change);
        let (ours, theirs) = (document.database(), theirs.database());
        let report = merge::diff(ours, theirs);
        let asked = report.conflicts.iter();
        let picks = asked.map(|it| (it.id.clone(), Side::Remote)).collect();
        let picks = Resolutions::for_entries(picks);
        let merged = merge::apply_picks(ours, theirs, &picks, &report).expect("a merge");
        let merged = {
            let (answers, icons) = (picks.answers(&report), document.known_icons());
            document.answered(merged, theirs, &answers, &Default::default(), icons)
        };
        let (path, session) = (path.clone(), self.active_vault_session_id);
        let session = session.expect("an open vault");
        self.mark_vault_session_unpersisted(session);
        assert!(self.replace_database_for_session(&path, session, merged, cx));
    }
}

impl Bench {
    /// The save fails, and then a sync brings another password for the entry.
    fn overwritten(cx: &mut TestAppContext) -> Self {
        let mut bench = bench(cx);
        assert!(matches!(bench.save(cx), EditorSave::Done(_)));
        cx.run_until_parked();
        assert!(matches!(bench.now(cx), EditorState::NotSaved(_)));
        bench.sync_brings(cx, "theirs");
        bench
    }

    fn sync_brings(&mut self, cx: &mut TestAppContext, password: &str) {
        let password = Zeroizing::new(password.to_string());
        self.state.update(cx, |state, cx| {
            state.pretend_a_sync_came(&self.entry, |fields| fields.password = password, cx);
        });
    }

    fn earlier_passwords(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.update(cx, |state, _| {
            let database = state.document_for_test().database();
            let mut entries = database.iter_all_entries();
            let entry = entries.find(|entry| entry.id().to_string() == self.entry);
            let entry = entry.expect("the entry");
            let versions = entry.history.iter().flat_map(|it| it.get_entries());
            let password = |entry: &keepass::db::Entry| entry.get_password().map(str::to_string);
            versions.filter_map(password).collect()
        })
    }
}

const REPLACED: EditorState = EditorState::Replaced { is_gone: false };

/// The vault has another password by now and the file never had the one that
/// was typed. The editor says so, keeps it, and asks before it saves it over
/// the other one.
#[gpui::test]
fn an_edit_that_a_sync_replaced_is_not_said_to_be_saved(cx: &mut TestAppContext) {
    let mut bench = Bench::overwritten(cx);
    let password = FormField::from(EntryField::Password);
    assert_eq!(bench.now(cx), REPLACED);
    assert_eq!(bench.editor.changes(), std::slice::from_ref(&password));
    let typed = bench.editor.text(EntryField::Password);
    assert_eq!(typed.as_str(), "first try", "it stays in the form");
    bench.editor.set_text(EntryField::Notes, "more");
    assert_eq!(bench.now(cx), REPLACED, "also while somebody types on");

    let EditorSave::Ask(questions) = bench.save(cx) else {
        panic!("nobody asked");
    };
    assert_eq!(bench.now(cx), REPLACED, "nothing was written");
    let theirs = questions[0].theirs.as_ref().map(|it| it.text.to_string());
    assert_eq!(theirs.as_deref(), Some("theirs"));
    bench.editor.answer(&questions[0], false);
    bench.repair(cx);
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    assert_eq!(bench.now(cx), EditorState::OnItsWay);
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert_eq!(bench.password(cx), "first try");
    let mut earlier = bench.earlier_passwords(cx);
    earlier.sort();
    assert_eq!(earlier, ["in the file", "theirs"]);
}

/// Somebody types back what was there before, so nothing of theirs is missing.
/// What the vault has by now can be typed as well, and nobody is asked then.
#[gpui::test]
fn nothing_is_replaced_once_it_is_typed_back(cx: &mut TestAppContext) {
    let mut bench = Bench::overwritten(cx);
    assert_eq!(bench.now(cx), REPLACED);
    bench.editor.set_text(EntryField::Password, "in the file");
    assert_eq!(bench.now(cx), EditorState::InFile);
    bench.editor.set_text(EntryField::Password, "theirs");
    assert_eq!(bench.now(cx), REPLACED);
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    assert_eq!(bench.now(cx), EditorState::InFile);
    assert_eq!(bench.password(cx), "theirs");
}

/// Giving up leaves what the sync has brought, and no trace of the try, also
/// in the file.
#[gpui::test]
fn giving_up_what_was_replaced_leaves_the_other_change(cx: &mut TestAppContext) {
    for while_saving in [false, true] {
        let mut bench = Bench::overwritten(cx);
        bench.repair(cx);
        if while_saving {
            bench.state.update(cx, |state, cx| state.save_async(cx));
        }
        assert_eq!(bench.now(cx), REPLACED);
        assert!(bench.discard(cx));
        assert_eq!(bench.now(cx), EditorState::InFile);
        assert_eq!(bench.password(cx), "theirs");
        assert_eq!(bench.earlier_passwords(cx), ["in the file"]);
        cx.run_until_parked();
        bench.state.update(cx, |state, _| {
            assert!(state.document_for_test().is_in_file(), "{while_saving}");
            assert!(state.unpersisted_vault_sessions.is_empty());
        });
    }
}

/// Deleted for good while the save waits: that is said, and the form keeps
/// what was typed.
#[gpui::test]
fn an_edit_of_an_entry_that_is_gone_stays_in_the_form(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.save(cx);
    cx.run_until_parked();
    let entry = bench.entry.clone();
    bench.state.update(cx, |state, cx| {
        let deleted = state.delete_entry_permanent(&entry, cx);
        deleted.expect("the entry");
    });
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::Replaced { is_gone: true });
    let typed = bench.editor.text(EntryField::Password);
    assert_eq!(typed.as_str(), "first try");
    assert!(matches!(bench.save(cx), EditorSave::Deleted(_)));
}

/// A password that was made here has to be changed where somebody signs in,
/// however often the save has to be repeated.
#[gpui::test]
fn a_made_password_still_opens_a_step_after_it_was_replaced(cx: &mut TestAppContext) {
    let mut bench = bench(cx);
    bench.editor.roll_password(rule());
    bench.save(cx);
    cx.run_until_parked();
    bench.sync_brings(cx, "theirs");
    assert_eq!(bench.now(cx), REPLACED);
    let EditorSave::Ask(questions) = bench.save(cx) else {
        panic!("nobody asked");
    };
    bench.editor.answer(&questions[0], false);
    bench.repair(cx);
    assert!(matches!(bench.save(cx), EditorSave::Done(_)));
    cx.run_until_parked();
    assert_eq!(bench.now(cx), EditorState::InFile);
    let step = bench
        .state
        .read_with(cx, |state, _| state.open_step(&bench.entry));
    assert!(step.is_some(), "nobody is told to change it there");
}
