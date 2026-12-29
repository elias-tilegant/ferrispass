use std::fs;

use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};
use tempfile::TempDir;

use super::*;
use crate::app::import::Part;
use crate::keepass::KeePassRepository;
use crate::ui::windows::panel::tests::run_in_own_home;

const PASSWORD: &str = "SENTINEL-MASTER";

struct Desk {
    state: Entity<AppState>,
    folder: TempDir,
}

impl Desk {
    fn new(cx: &mut TestAppContext) -> Self {
        let store = Arc::new(NoopBiometricStore);
        Self {
            state: cx.new(|_| AppState::with_biometric(store, BiometricRegistry::new())),
            folder: tempfile::tempdir().expect("a folder"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(format!("{name}.kdbx"))
    }

    /// Opens a vault with a file of its own in front of the others.
    fn open(&self, name: &str, cx: &mut TestAppContext) -> OpenVaultId {
        let database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let mut bytes = Vec::new();
        let key = DatabaseKey::new().with_password(PASSWORD);
        database.save(&mut bytes, key).expect("its bytes");
        let path = self.path(name);
        fs::write(&path, bytes).expect("the file");
        let document = KeePassRepository::open_with_password(&path, PASSWORD).expect("it opens");
        self.state.update(cx, |state, _| {
            state.park_active();
            state.open_for_test(path, document);
            OpenVaultId(state.active_vault_session_id.expect("a session"))
        })
    }

    /// The titles in the file of a vault.
    fn in_file(&self, name: &str) -> Vec<String> {
        let vault = KeePassRepository::open_with_password(self.path(name), PASSWORD);
        let vault = vault.expect("it opens");
        let entries = vault.snapshot().live_entries().into_iter();
        let mut titles: Vec<String> = entries.map(|entry| entry.title.clone()).collect();
        titles.sort();
        titles
    }
}

fn new(title: &str, password: &str) -> NewEntry {
    NewEntry {
        draft: EntryDraft {
            title: title.into(),
            username: "nora".into(),
            password: password.to_string().into(),
            url: format!("https://{title}.example"),
            ..EntryDraft::default()
        },
        created: None,
        changed: None,
    }
}

#[gpui::test]
fn all_entries_are_in_the_file_after_one_save(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "all_entries_are_in_the_file_after_one_save") {
        return;
    }
    let desk = Desk::new(cx);
    let vault = desk.open("Personal", cx);
    let entries = ["bank", "mail", "shop"].map(|title| new(title, "pw"));

    desk.state.update(cx, |state, cx| {
        let folder = state.import(vault, Some("Imported"), &entries, cx);
        folder.expect("they are added");
        assert_eq!(state.file_state(vault), Some(FileState::Writing));
    });
    cx.run_until_parked();

    desk.state.read_with(cx, |state, _| {
        assert_eq!(state.file_state(vault), Some(FileState::Written));
        let there = state.compare_import(vault, &entries).expect("it is open");
        assert!(there.iter().all(|it| matches!(it, Standing::There(_))));
    });
    assert_eq!(desk.in_file("Personal"), ["bank", "mail", "shop"]);
}

/// Somebody can look at another vault meanwhile.
#[gpui::test]
fn they_go_into_the_vault_that_was_chosen(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "they_go_into_the_vault_that_was_chosen") {
        return;
    }
    let desk = Desk::new(cx);
    let chosen = desk.open("Personal", cx);
    let shown = desk.open("Team", cx);
    let entries = [new("bank", "pw")];

    desk.state.update(cx, |state, cx| {
        let added = state.import(chosen, None, &entries, cx);
        added.expect("they are added");
    });
    cx.run_until_parked();

    assert_eq!(desk.in_file("Personal"), ["bank"]);
    assert!(desk.in_file("Team").is_empty());
    desk.state.read_with(cx, |state, _| {
        let there = state.compare_import(shown, &entries);
        assert_eq!(there, Some(vec![Standing::New]));
        let other = state.compare_import(chosen, &[new("bank", "other")]);
        let part = other.expect("it is open").pop();
        assert!(matches!(part, Some(Standing::Different(_, Part::Password))));
    });
}

#[gpui::test]
fn a_locked_vault_takes_nothing(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_locked_vault_takes_nothing") {
        return;
    }
    let desk = Desk::new(cx);
    let vault = desk.open("Personal", cx);
    desk.state.update(cx, |state, cx| {
        state.lock_for_test();
        assert!(state.import_targets().is_empty());
        assert!(state.compare_import(vault, &[new("bank", "pw")]).is_none());
        assert!(state.import(vault, None, &[new("bank", "pw")], cx).is_err());
    });
    cx.run_until_parked();
    assert!(desk.in_file("Personal").is_empty());
}

/// It opens like any other, so the page has to say it before somebody has
/// looked for the file.
#[gpui::test]
fn a_vault_that_cannot_be_written_is_the_last_choice(cx: &mut TestAppContext) {
    let desk = Desk::new(cx);
    let old = include_bytes!("../../../../tests/fixtures/kdbx3/keepass-rs.kdbx");
    let path = desk.path("Old");
    fs::write(&path, old).expect("the file");
    let document = KeePassRepository::open_with_password(&path, "demopass").expect("it opens");
    let old = desk.open("Personal", cx);
    desk.state.update(cx, |state, cx| {
        state.close_for_test(old);
        state.open_for_test(path, document);
        let only = state.first_import_target().expect("one is open");
        assert!(!only.can_be_written && !only.is_empty);
        // They would be gone with the next lock.
        let only = only.vault;
        assert!(state.import(only, None, &[new("bank", "pw")], cx).is_err());
        assert_eq!(state.file_state(only), Some(FileState::Written));
    });
    let personal = desk.open("Personal", cx);
    desk.state.update(cx, |state, _| {
        let old = state.import_targets()[1].vault;
        state.show_for_test(old);
        let first = state.first_import_target().map(|target| target.vault);
        assert_eq!(first, Some(personal));
    });
}

#[gpui::test]
fn the_first_choice_is_a_vault_nobody_else_reads(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_first_choice_is_a_vault_nobody_else_reads",
    ) {
        return;
    }
    let desk = Desk::new(cx);
    let first = |cx: &TestAppContext| {
        let first = |state: &AppState, _: &gpui::App| {
            let target = state.first_import_target();
            target.map(|it| (it.vault, it.is_shared, it.is_empty, it.can_be_written))
        };
        desk.state.read_with(cx, first)
    };
    assert_eq!(first(cx), None);

    AppState::share_for_test(&desk.path("Team"));
    let team = desk.open("Team", cx);
    assert_eq!(first(cx), Some((team, true, true, true)), "the only one");

    let personal = desk.open("Personal", cx);
    let added = |state: &mut AppState, cx: &mut Context<AppState>| {
        let added = state.import(personal, None, &[new("bank", "pw")], cx);
        added.expect("it is added");
        state.show_for_test(team);
    };
    desk.state.update(cx, added);
    cx.run_until_parked();
    assert_eq!(first(cx), Some((personal, false, false, true)));

    // One on screen that is as good is not passed over.
    let other = desk.open("Another", cx);
    assert_eq!(first(cx), Some((other, false, true, true)));
}
