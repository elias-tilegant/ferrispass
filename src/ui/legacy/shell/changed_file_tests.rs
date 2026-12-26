//! What the window does about a vault whose file another program has changed:
//! the notice, the question, and the way back from behind the lock. With the
//! mouse and the keyboard, over a real file.
use super::characterization_tests::take_error_notice;
use super::*;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::app::{SaveStatus, VaultStatus};
use crate::keepass::KeePassRepository;
use crate::platform::secure_input::fake::FakeApi;
use crate::ui::windows::panel::tests::{open_app_without_a_window, run_in_own_home};
use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use ::keepass::db::{Database, EntryId, fields};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use gpui_base::test_support::ElementSnapshot;

struct Bench {
    state: Entity<AppState>,
    main: AnyWindowHandle,
    path: PathBuf,
    entry: EntryId,
    _session: FakeSessionLock,
    _folder: tempfile::TempDir,
}

fn bench(cx: &mut TestAppContext) -> Bench {
    let session = cx.update(FakeSessionLock::install);
    cx.update(|cx| secure_input::fake::install(cx, FakeApi::new()));
    let (state, _) = open_app_without_a_window(cx, &[]);
    let folder = tempfile::tempdir().expect("a folder for the vault");
    let path = folder.path().join("Work.kdbx");
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let entry = {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Bank");
        entry.set_unprotected(fields::USERNAME, "before");
        entry.id()
    };
    write(&path, &database);
    let document = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
    state.update(cx, |state, cx| {
        state.open_for_test(path.clone(), document);
        cx.notify();
    });
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let main = cx
        .update(|cx| crate::app::actions::main_window(cx))
        .expect("the main window");
    main.update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    take_error_notice();
    Bench {
        state,
        main,
        path,
        entry,
        _session: session,
        _folder: folder,
    }
}

fn write(path: &std::path::Path, database: &Database) {
    let mut bytes = Vec::new();
    database
        .save(&mut bytes, DatabaseKey::new().with_password("pw"))
        .expect("the bytes");
    std::fs::write(path, bytes).expect("the vault file");
}

impl Bench {
    fn saved(&self) -> Database {
        let bytes = std::fs::read(&self.path).expect("the file");
        Database::parse(&bytes, DatabaseKey::new().with_password("pw")).expect("it opens")
    }

    fn saved_username(&self) -> Option<String> {
        let saved = self.saved();
        let entry = saved.entry(self.entry).expect("the entry");
        entry.get_username().map(str::to_string)
    }

    /// An entry only the other program has, and with `same` also a change of
    /// the entry that is changed here, without a word about which is newer.
    fn change_both(&self, same: bool, cx: &mut TestAppContext) {
        let here = self.state.update(cx, |state, _| {
            let document = state.document_for_test();
            document
                .change_entry(&self.entry.to_string(), |draft| {
                    draft.username = "ours".to_string();
                })
                .expect("the entry is there");
            let entry = document.database().entry(self.entry).expect("the entry");
            entry.times.last_modification
        });
        let mut theirs = self.saved();
        theirs
            .root_mut()
            .add_entry()
            .set_unprotected(fields::TITLE, "Theirs");
        if same {
            let mut entry = theirs.entry_mut(self.entry).expect("the entry");
            entry.set_unprotected(fields::USERNAME, "theirs");
            entry.times.last_modification = here;
        }
        write(&self.path, &theirs);
    }

    fn there(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        let mut window = VisualTestContext::from_window(self.main, cx);
        window.debug_bounds(id).is_some()
    }

    fn click(&self, id: &'static str, cx: &mut TestAppContext) {
        let mut window = VisualTestContext::from_window(self.main, cx);
        let bounds = window.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        window.simulate_click(bounds.center(), Modifiers::none());
        cx.run_until_parked();
    }

    /// The button that VoiceOver reads as `name`.
    fn button(&self, name: &str, cx: &mut TestAppContext) -> Option<ElementSnapshot> {
        let mut window = VisualTestContext::from_window(self.main, cx);
        let is_a_button = |role| matches!(role, gpui::Role::Button | gpui::Role::DefaultButton);
        window
            .update(|window, _| gpui_base::test_support::snapshots(window))
            .into_iter()
            .filter(|node| node.role().is_some_and(is_a_button))
            .find(|node| node.label() == Some(name))
    }

    fn press(&self, name: &str, cx: &mut TestAppContext) {
        let button = self.button(name, cx);
        let button = button.unwrap_or_else(|| panic!("no button {name}"));
        let mut window = VisualTestContext::from_window(self.main, cx);
        window.simulate_click(button.bounds().center(), Modifiers::none());
        cx.run_until_parked();
    }

    /// Decides the only question, on the page that the line above the list
    /// leads to: "fp-answer-0" is what is on this Mac.
    fn decide(&self, answer: &'static str, cx: &mut TestAppContext) {
        // The lock screen fades, and an answer counts once somebody could
        // read the question.
        let a_moment = Duration::from_millis(400);
        cx.executor().advance_clock(a_moment);
        cx.run_until_parked();
        let mut window = VisualTestContext::from_window(self.main, cx);
        let line = window.debug_bounds("fp-list-voice").expect("the line");
        let verb = gpui::point(line.right() - px(16.), line.center().y);
        window.simulate_click(verb, Modifiers::none());
        cx.run_until_parked();
        cx.executor().advance_clock(a_moment);
        cx.run_until_parked();
        self.click(answer, cx);
    }

    /// Whether an open vault has something to decide.
    fn asks(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            let mut vaults = state.open_vault_ids().into_iter();
            vaults.any(|vault| state.differences(vault).is_some())
        })
    }

    fn type_in_the_password_field(&self, password: &str, cx: &mut TestAppContext) {
        self.main
            .update(cx, |_, window, cx| {
                crate::app::with_shared_shell(cx, |shell, cx| {
                    shell
                        .password_input
                        .update(cx, |input, cx| input.focus(window, cx));
                })
            })
            .unwrap()
            .expect("the shell");
        cx.simulate_input(self.main, password);
    }

    fn save(&self, cx: &mut TestAppContext) {
        self.main
            .update(cx, |_, window, cx| {
                window.dispatch_action(Box::new(crate::app::actions::SaveVault), cx);
            })
            .unwrap();
        cx.run_until_parked();
    }

    fn notices(&self, cx: &mut TestAppContext) -> usize {
        self.main
            .update(cx, |_, window, cx| window.notifications(cx).len())
            .unwrap()
    }

    fn is_saved(&self, cx: &mut TestAppContext) {
        self.state.read_with(cx, |state, _| {
            assert_eq!(state.save_status(), &SaveStatus::Saved);
        });
    }
}

/// A merge without a question says one sentence, once, and nothing about an
/// error.
#[gpui::test]
fn a_merge_is_told_once(cx: &mut TestAppContext) {
    OLD_SHAPE.set(true);
    let app = bench(cx);
    app.change_both(false, cx);
    let before = app.notices(cx);
    app.save(cx);
    app.is_saved(cx);
    assert_eq!(app.notices(cx), before + 1);
    assert_eq!(take_error_notice(), None);
    app.state.update(cx, |_, cx| cx.notify());
    app.save(cx);
    assert_eq!(app.notices(cx), before + 1, "said twice");
}

/// The question takes the window, "Later" gives it back, and the button in
/// the status bar brings the question up again.
#[gpui::test]
fn the_question_can_wait_and_is_a_click_away(cx: &mut TestAppContext) {
    OLD_SHAPE.set(true);
    let app = bench(cx);
    app.change_both(true, cx);
    app.save(cx);
    assert!(app.there("apply-resolution", cx));
    app.click("conflict-cancel", cx);
    assert!(!app.there("apply-resolution", cx));
    app.press(&crate::tr!("save.choose"), cx);
    app.click("conflict-all-remote", cx);
    app.click("apply-resolution", cx);
    app.is_saved(cx);
    assert_eq!(app.saved_username().as_deref(), Some("theirs"));
    assert!(!app.there("status-save-help", cx));
}

/// "Save again" in the sheet about a save that failed can find two versions.
/// Then the question takes the place of the sheet.
#[gpui::test]
fn saving_again_from_the_sheet_leads_to_the_question(cx: &mut TestAppContext) {
    OLD_SHAPE.set(true);
    let app = bench(cx);
    app.change_both(true, cx);
    let away = app.path.with_extension("away");
    std::fs::rename(&app.path, &away).expect("the file moves");
    app.save(cx);
    std::fs::rename(&away, &app.path).expect("the file comes back");
    app.press(&crate::tr!("save.what_to_do"), cx);
    assert!(app.there("not-saved", cx));
    app.press(&crate::tr!("save.again"), cx);
    assert!(!app.there("not-saved", cx));
    app.click("conflict-all-local", cx);
    app.click("apply-resolution", cx);
    app.is_saved(cx);
    assert_eq!(app.saved_username().as_deref(), Some("ours"));
    take_error_notice();
}

/// Behind the lock there is a way back into the vault next to the one that
/// gives the changes up. The master password leads back to the question.
#[gpui::test]
fn the_password_leads_from_behind_the_lock_to_the_question(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_password_leads_from_behind_the_lock_to_the_question",
    ) {
        return;
    }
    let app = bench(cx);
    app.change_both(true, cx);
    app.save(cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    let waits = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            assert!(matches!(
                state.vault_status(),
                VaultStatus::LockedPendingSave
            ));
        });
        assert!(app.there("locked-unlock-unsaved", cx));
        assert!(app.there("locked-discard-arm", cx));
        assert!(!app.there("locked-retry-save", cx), "it can't help here");
    };
    waits(cx);

    let type_the_password = |password: &str, cx: &mut TestAppContext| {
        app.click("locked-unlock-unsaved", cx);
        app.type_in_the_password_field(password, cx);
    };
    // Escape on the lock screen leads back, and nothing is lost.
    type_the_password("p", cx);
    cx.simulate_keystrokes(app.main, "escape");
    cx.run_until_parked();
    waits(cx);

    type_the_password("pw", cx);
    cx.simulate_keystrokes(app.main, "enter");
    cx.run_until_parked();
    app.decide("fp-answer-0", cx);
    app.is_saved(cx);
    assert_eq!(app.saved_username().as_deref(), Some("ours"));
    assert_eq!(app.saved().num_entries(), 2);
}

/// A key file that only lies next to the vault is no part of the key it was
/// opened with. The lock screen looks for one after it is up and once more
/// with the password, and neither may take it here.
#[gpui::test]
fn the_password_alone_is_enough_beside_a_foreign_key_file(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_password_alone_is_enough_beside_a_foreign_key_file",
    ) {
        return;
    }
    let app = bench(cx);
    std::fs::write(app.path.with_extension("keyx"), b"for something else").expect("the key file");
    app.change_both(true, cx);
    app.save(cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.click("locked-unlock-unsaved", cx);
    app.type_in_the_password_field("pw", cx);
    cx.simulate_keystrokes(app.main, "enter");
    cx.run_until_parked();
    app.decide("fp-answer-0", cx);
    app.is_saved(cx);
}

/// The other program made the file much slower to unlock. FerrisPass doesn't
/// pay that on its own, and the way to allow it is the one the text names:
/// lock, unlock, and answer there. The save after it asks nothing more.
#[gpui::test]
fn the_lock_screen_asks_about_the_new_cost(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_lock_screen_asks_about_the_new_cost") {
        return;
    }
    let app = bench(cx);
    let mut theirs = app.saved();
    theirs.config = DatabaseConfig::default();
    let KdfConfig::Argon2 {
        iterations,
        memory,
        parallelism,
        ..
    } = &mut theirs.config.kdf_config
    else {
        panic!("another default");
    };
    // Every pass counts as a mebibyte at least, so this is a question. It
    // takes no time, though: a pass is 8 KiB.
    (*iterations, *memory, *parallelism) = (33_000, 8 * 1024, 1);
    write(&app.path, &theirs);
    let bytes = std::fs::read(&app.path).expect("the file");

    let entry = app.entry.to_string();
    app.state.update(cx, |state, _| {
        state
            .document_for_test()
            .change_entry(&entry, |draft| draft.username = "ours".to_string())
            .expect("the entry is there");
    });
    app.save(cx);
    app.state.read_with(cx, |state, _| {
        assert_eq!(
            state.save_trouble(),
            Some(crate::keepass::SaveTrouble::CostQuestion)
        );
    });
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.click("locked-unlock-unsaved", cx);
    let asked = app
        .main
        .update(cx, |_, window, cx| {
            crate::app::with_shared_shell(cx, |shell, cx| {
                match shell.lock_screen(window, cx).map(|screen| screen.stage) {
                    Some(crate::ui::vm::lock::Stage::Ask(ask)) => ask.cost.is_some(),
                    _ => false,
                }
            })
        })
        .unwrap();
    assert_eq!(asked, Some(true), "nobody asks");
    assert_eq!(std::fs::read(&app.path).expect("the file"), bytes);

    app.type_in_the_password_field("pw", cx);
    let allow = crate::ui::vm::lock::Way::MasterPassword.button(true);
    app.press(&allow, cx);
    app.is_saved(cx);
    assert_eq!(app.saved_username().as_deref(), Some("ours"));
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault_status(), VaultStatus::Open { .. }));
        assert!(state.save_trouble().is_none());
    });
}

/// Whoever doesn't know the password after all, or wants to give the changes
/// up, finds the way back on the lock screen, by its name and not only as a
/// key. It also stands there when the vault can't be opened at all.
#[gpui::test]
fn the_lock_screen_leads_back_to_the_unsaved_changes(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_lock_screen_leads_back_to_the_unsaved_changes",
    ) {
        return;
    }
    let app = bench(cx);
    app.change_both(true, cx);
    app.save(cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    let (back, choose) = (crate::tr!("common.back"), crate::tr!("lock.choose_vault"));

    app.click("locked-unlock-unsaved", cx);
    assert!(app.button(&choose, cx).is_none(), "it leads somewhere else");
    app.press(&back, cx);
    assert!(app.there("locked-unlock-unsaved", cx));
    assert!(app.there("locked-discard-arm", cx));

    // Without its file there is no field to type a password into.
    let theirs = std::fs::read(&app.path).expect("the file");
    std::fs::remove_file(&app.path).expect("the file goes");
    app.click("locked-unlock-unsaved", cx);
    app.press(&back, cx);
    std::fs::write(&app.path, &theirs).expect("the file comes back");

    app.click("locked-discard-arm", cx);
    app.click("locked-discard-confirm", cx);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault_status(), VaultStatus::Empty));
    });
    assert_eq!(std::fs::read(&app.path).expect("the file"), theirs);
}

/// The new window stays on the lock screen where nothing is open and offers the
/// other vaults. Not here: whoever goes back means the changes that wait.
#[gpui::test]
fn the_new_window_leads_back_to_the_unsaved_changes_too(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_new_window_leads_back_to_the_unsaved_changes_too",
    ) {
        return;
    }
    let app = bench(cx);
    app.change_both(true, cx);
    app.save(cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();

    app.click("locked-unlock-unsaved", cx);
    app.press(&crate::tr!("common.back"), cx);
    assert!(app.there("locked-unlock-unsaved", cx));
    app.state.read_with(cx, |state, _| {
        assert_eq!(*state.overlay(), crate::app::Overlay::None);
    });
}

/// Closing the window locks, and the question goes with it. What it was about
/// waits behind the lock.
#[gpui::test]
fn the_question_goes_with_the_window(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_question_goes_with_the_window") {
        return;
    }
    let app = bench(cx);
    app.change_both(true, cx);
    app.save(cx);
    // The first time it only warns, because the changes are not in the file.
    let closed = app
        .main
        .update(cx, |_, window, cx| {
            crate::app::actions::request_window_close(window, cx)
        })
        .unwrap();
    assert!(!closed);
    cx.run_until_parked();
    assert!(app.asks(cx));
    // What the second time does before it hides the app, which a test can't.
    cx.update(|cx| lock_service::lock_all(LockReason::WindowClosed, cx));
    cx.run_until_parked();
    assert!(!app.asks(cx));
    app.state.read_with(cx, |state, _| {
        assert!(matches!(
            state.vault_status(),
            VaultStatus::LockedPendingSave
        ));
        assert_eq!(
            state.save_trouble(),
            Some(crate::keepass::SaveTrouble::BothChanged)
        );
    });
}
