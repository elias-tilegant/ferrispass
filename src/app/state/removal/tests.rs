use gpui::{Entity, TestAppContext};

use super::*;
use crate::app::confirmed::SignInTarget;
use crate::app::health::notes::{self, VaultNotes};
use crate::biometric::memory::InMemoryBiometricStore;
use crate::ui::windows::panel::tests::run_in_own_home;

const PASSWORD: &str = "SENTINEL-MASTER";

/// Vaults in the list, each a file that nothing here may touch.
struct Bench {
    folder: tempfile::TempDir,
    state: Entity<AppState>,
    keychain: Arc<InMemoryBiometricStore>,
}

fn bench(vaults: &[&str], cx: &mut TestAppContext) -> Bench {
    let folder = tempfile::tempdir().expect("a folder");
    let keychain = Arc::new(InMemoryBiometricStore::available());
    let store = keychain.clone();
    let state = cx.new(|_| AppState::with_biometric(store, BiometricRegistry::new()));
    let app = Bench {
        folder,
        state,
        keychain,
    };
    for name in vaults {
        let path = app.path(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(&path, "the file").expect("a file");
        app.state.update(cx, |state, _| {
            state.recents.push(crate::app::recents::RecentEntry {
                path: app.path(name),
                last_opened_at: Local::now(),
            });
        });
    }
    app
}

impl Bench {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name).with_extension("kdbx")
    }

    /// Unlocks it, in front of those that are unlocked already.
    fn open(&self, name: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, _| {
            state.park_active();
            let database = Database::new();
            let snapshot = crate::keepass::repository::snapshot_from_database(&database);
            let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
            state.open_for_test(self.path(name), document);
        });
    }

    /// Turns on Touch ID, and sync with iCloud Drive.
    fn store_everything(&self, name: &str, cx: &mut TestAppContext) {
        let path = self.path(name);
        self.state.update(cx, |state, cx| {
            state
                .complete_biometric_enrollment(path.clone(), None, PASSWORD, cx)
                .expect("it is stored");
        });
        crate::sync::config::save(&icloud(&path)).expect("it is written");
    }

    fn stored(&self, name: &str, cx: &TestAppContext) -> StoredForVault {
        self.state
            .read_with(cx, |state, _| state.stored_for(&self.path(name)))
    }

    /// Asks for it, without waiting for the background.
    fn start(&self, name: &str, cx: &mut TestAppContext) -> Result<(), RemovalRefused> {
        self.state
            .update(cx, |state, cx| state.remove_vault(&self.path(name), cx))
    }

    fn remove(&self, name: &str, cx: &mut TestAppContext) -> Result<(), RemovalRefused> {
        let outcome = self.start(name, cx);
        cx.run_until_parked();
        outcome
    }

    fn listed(&self, cx: &TestAppContext) -> Vec<String> {
        self.state.read_with(cx, |state, _| {
            let names = state.recents().iter().map(|recent| {
                let name = recent.path.file_stem().expect("a name");
                name.to_string_lossy().into_owned()
            });
            names.collect()
        })
    }

    fn in_front(&self, cx: &TestAppContext) -> Option<PathBuf> {
        self.state.read_with(cx, |state, _| match &state.vault {
            VaultStatus::Open { path, .. } => Some(path.clone()),
            _ => None,
        })
    }

    fn unlocked(&self, name: &str, cx: &TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            state.vault_session_id_for(&self.path(name)).is_some()
        })
    }

    fn sign_in(&self, name: &str, cx: &TestAppContext) -> SignInAfterwards {
        self.state.read_with(cx, |state, _| {
            state.sign_in_after_disconnect(&self.path(name))
        })
    }
}

fn icloud(path: &Path) -> SyncConfig {
    SyncConfig::new_icloud(
        path.into(),
        path.into(),
        "not a bookmark".into(),
        "e".into(),
    )
}

/// Whoever deletes these needs a keychain of the test.
fn sharepoint(path: &Path, account: &str) -> SyncConfig {
    let mut config = icloud(path);
    config.provider = crate::sync::config::SyncProvider::SharePoint;
    config.account_email = account.into();
    config
}

const NOTHING: StoredForVault = StoredForVault {
    touch_id: false,
    sync: false,
    hidden_notices: false,
};
/// But for the notices, which a private vault keeps in its file.
const EVERYTHING: StoredForVault = StoredForVault {
    touch_id: true,
    sync: true,
    hidden_notices: false,
};

#[gpui::test]
fn everything_stored_for_the_vault_goes_and_its_file_stays(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "everything_stored_for_the_vault_goes_and_its_file_stays",
    ) {
        return;
    }
    let app = bench(&["one", "two"], cx);
    assert_eq!(app.stored("one", cx), NOTHING);
    app.store_everything("one", cx);
    app.store_everything("two", cx);
    assert_eq!(app.stored("one", cx), EVERYTHING);

    // A locked one.
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(app.listed(cx), ["two"]);
    assert_eq!(app.stored("one", cx), NOTHING);
    assert_eq!(app.stored("two", cx), EVERYTHING);
    assert_eq!(app.keychain.entry_count(), 1);
    let on_disk = crate::biometric::registry::load_or_default();
    assert!(on_disk.get(&app.path("one")).is_none());
    assert!(on_disk.get(&app.path("two")).is_some());
    assert_eq!(std::fs::read(app.path("one")).unwrap(), b"the file");

    // An unlocked one, with a sync that is running.
    app.open("two", cx);
    app.state.update(cx, |state, cx| {
        state.sync_for_test(&app.path("two"), SyncStatus::Syncing, cx);
    });
    assert_eq!(app.remove("two", cx), Ok(()));
    assert!(app.listed(cx).is_empty());
    assert_eq!(app.stored("two", cx), NOTHING);
    assert!(!app.unlocked("two", cx));
    assert_eq!(std::fs::read(app.path("two")).unwrap(), b"the file");
}

fn some_notes() -> VaultNotes {
    VaultNotes {
        hidden: [("an-id".to_owned(), true)].into(),
        last_day: chrono::NaiveDate::from_ymd_opt(2026, 11, 30),
        own_marks: ["another-id".to_owned()].into(),
    }
}

/// What the page Security keeps about a vault on this Mac goes with it, from
/// the disk and from memory, and nothing of another vault does. Whoever adds
/// the vault again begins anew.
#[gpui::test]
fn the_notes_about_the_vault_go_with_it(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_notes_about_the_vault_go_with_it") {
        return;
    }
    let app = bench(&["one", "two"], cx);
    let day = some_notes().last_day;
    let last_day = |app: &Bench, name: &str, cx: &TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let vault = state.vault_session_id_for(&app.path(name)).expect("open");
            let passwords = state.vault_passwords(OpenVaultId(vault));
            passwords.expect("open").last_day
        })
    };
    for name in ["one", "two"] {
        notes::save(&app.path(name), &some_notes()).expect("kept");
        app.open(name, cx);
        assert_eq!(last_day(&app, name, cx), day, "read into memory");
    }
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(app.listed(cx), ["two"]);
    let kept = |name: &str| notes::load(&app.path(name)).expect("notes");
    assert_eq!(kept("one"), VaultNotes::default());
    assert_eq!(kept("two"), some_notes());
    app.open("one", cx);
    assert_eq!(last_day(&app, "one", cx), None);
    assert_eq!(last_day(&app, "two", cx), day);
}

/// The question before it names the notices that are hidden here, for a locked
/// vault as well, and only if there are any: a day that was noted is none, and
/// neither is a notice that shows here although the vault hides it.
#[gpui::test]
fn hidden_notices_are_known_before_the_vault_goes(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "hidden_notices_are_known_before_the_vault_goes",
    ) {
        return;
    }
    let app = bench(&["one", "two", "three"], cx);
    notes::save(&app.path("one"), &some_notes()).expect("kept");
    let shows = VaultNotes {
        hidden: [("an-id".to_owned(), false)].into(),
        ..some_notes()
    };
    notes::save(&app.path("two"), &shows).expect("kept");
    let hides = |name, cx: &TestAppContext| app.stored(name, cx).hidden_notices;
    let all = ["one", "two", "three"];
    assert_eq!(all.map(|name| hides(name, cx)), [true, false, false]);
    assert_eq!(app.remove("one", cx), Ok(()));
    assert!(!hides("one", cx));
}

/// Notes that cannot be deleted keep the vault in the list, where somebody can
/// try again, and it is said what is off by then. A vault that stays for
/// another reason keeps them.
#[gpui::test]
fn notes_that_stay_keep_the_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "notes_that_stay_keep_the_vault") {
        return;
    }
    let app = bench(&["one"], cx);
    let path = app.path("one");
    let settings = crate::sync::config::config_path_for(&path).expect("a name");
    let support = crate::sync::config::app_support_dir().expect("a folder");
    let file = support
        .join("security")
        .join(settings.file_name().expect("a name"));
    let notice = |cx: &mut TestAppContext| {
        let notice = app.state.update(cx, |state, _| state.take_pending_notice());
        notice.expect("it says so")
    };
    // A folder in the place of the file.
    std::fs::create_dir_all(file.join("in the way")).expect("a folder");
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(app.listed(cx), ["one"]);
    let said = notice(cx);
    assert!(
        said.contains("“one”") && !said.contains("Touch ID"),
        "{said}"
    );
    assert!(!said.contains("Sync"), "{said}");
    // It is a vault like the others again.
    let next = (app.state).read_with(cx, |state, _| state.next_vault());
    assert_eq!(next.as_ref(), Some(&path));
    app.store_everything("one", cx);
    assert_eq!(app.remove("one", cx), Ok(()));
    let said = notice(cx);
    assert!(said.contains("Touch ID") && said.contains("Sync"), "{said}");
    assert_eq!(app.stored("one", cx), NOTHING);
    std::fs::remove_dir_all(&file).expect("out of the way");

    // Unlocked again meanwhile, or its sync settings stay.
    notes::save(&path, &some_notes()).expect("kept");
    assert_eq!(app.start("one", cx), Ok(()));
    app.open("one", cx);
    cx.run_until_parked();
    assert_eq!(app.listed(cx), ["one"]);
    assert_eq!(notes::load(&path).expect("notes"), some_notes());
    std::fs::create_dir_all(settings.join("in the way")).expect("a folder");
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(app.listed(cx), ["one"]);
    assert_eq!(notes::load(&path).expect("notes"), some_notes());
    std::fs::remove_dir_all(&settings).expect("out of the way");
    assert_eq!(app.remove("one", cx), Ok(()));
    assert!(app.listed(cx).is_empty());
    assert_eq!(notes::load(&path).expect("notes"), VaultNotes::default());
}

/// While a password is in the keychain, the vault has to be where Touch ID
/// can be turned off.
#[gpui::test]
fn a_password_that_stays_in_the_keychain_keeps_the_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_password_that_stays_in_the_keychain_keeps_the_vault",
    ) {
        return;
    }
    let app = bench(&["one"], cx);
    app.store_everything("one", cx);
    app.open("one", cx);
    app.state.update(cx, |state, cx| {
        state.sync_for_test(&app.path("one"), SyncStatus::Idle, cx);
    });
    app.keychain.fail_next_forget(BiometricError::AuthFailed);
    assert_eq!(app.remove("one", cx), Err(RemovalRefused::TouchIdStays));
    assert_eq!(app.listed(cx), ["one"]);
    assert_eq!(app.stored("one", cx), EVERYTHING);
    assert!(crate::sync::config::is_on_record(&app.path("one")));
    assert_eq!(app.in_front(cx), Some(app.path("one")));
    app.state.read_with(cx, |state, _| {
        assert!(state.sync_binding().is_some());
        assert!(matches!(state.sync_status(), SyncStatus::Idle));
    });

    assert_eq!(app.remove("one", cx), Ok(()));
    assert!(app.listed(cx).is_empty());
}

/// Settings that cannot be deleted would start the sync again with the next
/// unlock, so the vault stays where somebody can try again. The notice says
/// which one it is and that its Touch ID is gone by then.
#[gpui::test]
fn sync_settings_that_stay_keep_the_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "sync_settings_that_stay_keep_the_vault") {
        return;
    }
    let app = bench(&["one", "two/one"], cx);
    let one = app.path("one");
    let settings = crate::sync::config::config_path_for(&one).unwrap();
    // They can be read, and nothing in their folder can be deleted.
    let folder_is = |is_read_only: bool| {
        let mode = if is_read_only { 0o500 } else { 0o700 };
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        std::fs::set_permissions(settings.parent().unwrap(), mode).unwrap();
    };
    let written_for_good = || {
        crate::sync::config::save(&icloud(&one)).expect("it is written");
        folder_is(true);
    };
    // Known before, and written while it goes. Unlocked again meanwhile or not.
    for (known, touch_id, unlocked) in [
        (true, false, false),
        (false, true, false),
        (true, true, true),
    ] {
        if touch_id {
            app.state.update(cx, |state, cx| {
                state
                    .complete_biometric_enrollment(app.path("one"), None, PASSWORD, cx)
                    .expect("it is stored");
            });
        }
        if known {
            written_for_good();
        }
        assert_eq!(app.start("one", cx), Ok(()));
        assert_eq!(app.listed(cx).len(), 2, "they go first");
        if !known {
            written_for_good();
        }
        if unlocked {
            app.open("one", cx);
        }
        cx.run_until_parked();
        assert_eq!(app.listed(cx).len(), 2);
        let notice = app
            .state
            .update(cx, |state, _| state.take_pending_notice())
            .expect("it says so");
        let folder = app.folder.path().file_name().unwrap().to_string_lossy();
        assert!(notice.contains(&*folder), "one of the two: {notice}");
        assert_eq!(notice.contains("Touch ID"), touch_id, "{notice}");
        assert!(notice.contains("could not be deleted"), "{notice}");
        folder_is(false);
        std::fs::remove_file(&settings).unwrap();
    }

    // The same after disconnecting it alone, and then it says it is synced.
    let take_notice = |cx: &mut TestAppContext| {
        let notice = app.state.update(cx, |state, _| state.take_pending_notice());
        notice.expect("it says so")
    };
    let disconnect = |cx: &mut TestAppContext| {
        let ended = (app.state).update(cx, |state, cx| state.disconnect_sync_for(&one, cx));
        assert_eq!(ended, Ok(()));
        cx.run_until_parked();
        assert!(app.stored("one", cx).sync);
    };
    written_for_good();
    disconnect(cx);
    let notice = take_notice(cx);
    assert!(notice.contains("not fully disconnected"), "{notice}");
    folder_is(false);
    std::fs::remove_file(&settings).unwrap();

    // Nobody can read them. Nothing was deleted then, and nobody says so. The
    // file is for the button and in no sentence.
    std::fs::create_dir(&settings).unwrap();
    let names_it = |begins: &str, cx: &mut TestAppContext| {
        let about = app.state.read_with(cx, |state, _| {
            state.notice().map(|(notice, _)| notice.about.clone())
        });
        let notice = take_notice(cx);
        assert!(notice.contains(begins), "{notice}");
        assert!(!notice.contains('/'), "{notice}");
        about.expect("it is about something")
    };
    disconnect(cx);
    let about = names_it("is still connected.", cx);
    let About::StillConnected { vault, file } = about else {
        panic!("another matter");
    };
    let file = file.expect("the button shows it");
    assert_eq!((vault, file.file), (one.clone(), settings.clone()));
    assert!(
        file.without
            .ends_with("You can disconnect it in the settings.")
    );
    app.state.update(cx, |state, cx| {
        state
            .complete_biometric_enrollment(app.path("one"), None, PASSWORD, cx)
            .expect("it is stored");
    });
    assert_eq!(app.remove("one", cx), Ok(()));
    let about = names_it("is still in the list. A file", cx);
    let About::StillListed { vault, file } = about else {
        panic!("another matter");
    };
    let file = file.expect("the button shows it");
    assert_eq!((vault, file.file), (one.clone(), settings.clone()));
    let without = file.without;
    let is_so = without.ends_with("is still in the list. Touch ID is turned off for it.");
    assert!(is_so, "{without}");
    assert_eq!(app.listed(cx).len(), 2);
    std::fs::remove_dir(&settings).unwrap();

    // Damaged ones are deleted like any other.
    std::fs::write(&settings, "damaged").unwrap();
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(app.listed(cx).len(), 1);
    assert!(!settings.exists());
}

#[gpui::test]
fn whoever_unlocks_it_again_meanwhile_keeps_it(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "whoever_unlocks_it_again_meanwhile_keeps_it",
    ) {
        return;
    }
    let app = bench(&["one"], cx);
    let one = app.path("one");
    let take_notice =
        |cx: &mut TestAppContext| app.state.update(cx, |state, _| state.take_pending_notice());
    app.store_everything("one", cx);
    assert_eq!(app.start("one", cx), Ok(()));
    app.open("one", cx);
    app.state.update(cx, |state, _| {
        // The unlock was faster than the deletion and still found them.
        state.sync = Some(SyncBinding {
            config: icloud(&one),
            access_token: AccessToken::provider_placeholder(),
        });
        state.sync_status = SyncStatus::Idle;
    });
    cx.run_until_parked();
    assert_eq!(app.listed(cx), ["one"]);
    assert_eq!(app.stored("one", cx), NOTHING);
    assert!(app.unlocked("one", cx));
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.sync_status, SyncStatus::Disconnected));
    });
    assert_eq!(
        take_notice(cx).expect("it says what is off"),
        "The vault “one” was unlocked again and stays in the list. \
         Sync is disconnected, and Touch ID is turned off."
    );

    // Nothing was stored for it, so nothing is off.
    assert_eq!(app.start("one", cx), Ok(()));
    app.open("one", cx);
    cx.run_until_parked();
    assert_eq!(app.listed(cx), ["one"]);
    assert_eq!(take_notice(cx), None);
}

/// The same if it could not be removed. Whoever has unlocked it again wants it,
/// so the notice has no button that would take it away, and it says only what is
/// off by now.
#[gpui::test]
fn a_removal_that_fails_for_an_open_vault_offers_nothing(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_removal_that_fails_for_an_open_vault_offers_nothing",
    ) {
        return;
    }
    let app = bench(&["one"], cx);
    let one = app.path("one");
    let settings = crate::sync::config::config_path_for(&one).expect("a place");
    for (is_open, touch_id_again) in [(true, false), (true, true), (false, false)] {
        app.state.update(cx, |state, cx| {
            state
                .complete_biometric_enrollment(one.clone(), None, PASSWORD, cx)
                .expect("it is stored");
        });
        // Nobody can read them.
        std::fs::create_dir_all(&settings).expect("a folder");
        assert_eq!(app.start("one", cx), Ok(()));
        if is_open {
            app.open("one", cx);
        } else {
            app.state.update(cx, |state, cx| {
                state.request_password(one.clone(), cx);
                state.begin_open(one.clone(), cx);
            });
        }
        if touch_id_again {
            app.state.update(cx, |state, cx| {
                state
                    .turn_on_touch_id(&one, PASSWORD, cx)
                    .expect("the password fits");
            });
        }
        cx.run_until_parked();
        assert_eq!(app.listed(cx), ["one"]);
        app.state.update(cx, |state, cx| {
            let (notice, _) = state.notice().expect("it says so");
            let (text, number) = (notice.text.clone(), notice.number);
            assert_eq!(notice.about, About::Nothing, "{text}");
            assert!(text.contains("is still in the list."), "{text}");
            assert!(!text.contains("cannot be read"), "nothing shows it: {text}");
            let is_off = text.contains("Touch ID is turned off");
            assert_eq!(is_off, !touch_id_again, "{text}");
            state.close_notice(number, cx);
        });
        std::fs::remove_dir(&settings).expect("it goes");
    }
}

/// What was said about a vault that is still connected goes as soon as somebody
/// disconnects or removes it again. It would not be true any more.
#[gpui::test]
fn no_word_about_a_sync_outlives_it(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "no_word_about_a_sync_outlives_it") {
        return;
    }
    for removes in [false, true] {
        let app = bench(&["one"], cx);
        let one = app.path("one");
        let settings = crate::sync::config::config_path_for(&one).expect("a place");
        let disconnect = |cx: &mut TestAppContext| {
            let ended = (app.state).update(cx, |state, cx| state.disconnect_sync_for(&one, cx));
            assert_eq!(ended, Ok(()));
            cx.run_until_parked();
        };
        let is_said = |cx: &mut TestAppContext| {
            app.state.read_with(cx, |state, _| {
                let about = state.notice().map(|(notice, _)| &notice.about);
                matches!(about, Some(About::StillConnected { vault, .. }) if *vault == one)
            })
        };
        std::fs::create_dir_all(&settings).expect("a folder");
        disconnect(cx);
        assert!(is_said(cx));
        std::fs::remove_dir(&settings).expect("it goes");
        crate::sync::config::save(&icloud(&one)).expect("it is written");
        if removes {
            assert_eq!(app.remove("one", cx), Ok(()));
        } else {
            disconnect(cx);
        }
        app.state
            .read_with(cx, |state, _| assert!(state.notice().is_none()));
    }
}

/// Somebody types the password again while the settings of the sync are deleted.
/// The vault stays, with its notes, whether or not the password is right.
#[gpui::test]
fn a_vault_that_is_just_being_unlocked_stays(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_vault_that_is_just_being_unlocked_stays") {
        return;
    }
    let app = bench(&["one"], cx);
    let one = app.path("one");
    app.store_everything("one", cx);
    notes::save(&one, &some_notes()).expect("kept");
    app.open("one", cx);
    assert_eq!(app.start("one", cx), Ok(()));
    app.state.update(cx, |state, cx| {
        state.request_password(one.clone(), cx);
        state.begin_open(one.clone(), cx);
    });
    cx.run_until_parked();
    assert_eq!(app.listed(cx), ["one"]);
    assert_eq!(notes::load(&one).expect("notes"), some_notes());
    let notice = app.state.update(cx, |state, _| {
        state.take_pending_notice().expect("it says so")
    });
    assert_eq!(
        notice,
        "The vault “one” is being unlocked again and stays in the list. \
         Sync is disconnected, and Touch ID is turned off."
    );
}

/// What another program had written into a vault is told once somebody looks.
/// Not about a vault that is off the list by then.
#[gpui::test]
fn no_word_about_a_merge_outlives_the_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "no_word_about_a_merge_outlives_the_vault") {
        return;
    }
    let app = bench(&["one", "two"], cx);
    app.open("one", cx);
    app.open("two", cx);
    app.state.update(cx, |state, _| {
        state.merged_files = vec![app.path("one"), app.path("two")];
    });
    assert_eq!(app.remove("one", cx), Ok(()));
    app.state.update(cx, |state, _| {
        assert_eq!(state.take_merged_files(), ["two.kdbx"]);
    });
}

/// Whoever is even faster and connects it anew keeps that as well, and Touch ID
/// too. There is nothing to say then.
#[gpui::test]
fn what_is_turned_on_again_meanwhile_stays_on(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "what_is_turned_on_again_meanwhile_stays_on") {
        return;
    }
    let app = bench(&["one"], cx);
    let one = app.path("one");
    for is_written in [true, false] {
        app.store_everything("one", cx);
        assert_eq!(app.start("one", cx), Ok(()));
        app.open("one", cx);
        app.state.update(cx, |state, cx| {
            state
                .turn_on_touch_id(&one, PASSWORD, cx)
                .expect("the password fits");
            if is_written {
                state.sync = Some(SyncBinding {
                    config: icloud(&one),
                    access_token: AccessToken::provider_placeholder(),
                });
                state.sync_status = SyncStatus::Idle;
            } else {
                let operation = state.connect_operations.advance();
                state.connecting = Some((one.clone(), operation));
            }
        });
        // The deletion has run, and the state has not heard of it yet.
        let is_gone = || known_to_have_no_sync_config(crate::sync::config::config_path_for(&one));
        while !is_gone() {
            assert!(cx.executor().tick(), "nothing was deleted");
        }
        if is_written {
            crate::sync::config::save(&icloud(&one)).expect("it is written");
        }
        cx.run_until_parked();
        app.state.update(cx, |state, _| {
            assert_eq!(state.take_pending_notice(), None);
            assert_eq!(state.has_sync_binding_for(&one), is_written);
            assert!(state.is_being_connected(&one) != is_written);
            assert!(state.stored_for(&one).touch_id);
            state.connecting = None;
        });
    }
}

/// The button of the window from before asks the same question.
#[gpui::test]
fn the_vault_in_front_is_no_exception(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_vault_in_front_is_no_exception") {
        return;
    }
    let app = bench(&["one", "two"], cx);
    app.store_everything("one", cx);
    app.open("one", cx);
    let one = app.path("one");
    let disconnect = |cx: &mut TestAppContext| {
        let ended = app.state.update(cx, |state, cx| state.disconnect_sync(cx));
        cx.run_until_parked();
        ended
    };
    let operation = app.state.update(cx, |state, _| {
        state.sync = Some(SyncBinding {
            config: icloud(&one),
            access_token: AccessToken::provider_placeholder(),
        });
        state.connect_flow = Some(ConnectFlow::Downloading);
        state.connect_operations.advance()
    });
    assert_eq!(disconnect(cx), Err(AnotherConnects));
    app.state.update(cx, |state, cx| {
        assert!(state.connect_operations.is_current(operation));
        assert!(state.has_sync_binding_for(&one));
        let notice = state.take_pending_notice().expect("it says why");
        assert!(notice.contains("being connected"), "{notice}");
        state.unwind_connect_flow(cx);
    });
    assert_eq!(app.stored("one", cx), EVERYTHING);
    assert_eq!(disconnect(cx), Ok(()));
    assert!(!app.stored("one", cx).sync);
}

/// Only that one. The others stay as they are, and the last one leaves a
/// lock behind.
#[gpui::test]
fn removing_an_unlocked_vault_locks_only_that_one(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "removing_an_unlocked_vault_locks_only_that_one",
    ) {
        return;
    }
    let app = bench(&["one", "two", "three"], cx);
    for name in ["one", "two", "three"] {
        app.open(name, cx);
    }
    // Behind another one.
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(app.in_front(cx), Some(app.path("three")));
    assert!(!app.unlocked("one", cx) && app.unlocked("two", cx));
    // In front: the next one takes its place.
    assert_eq!(app.remove("three", cx), Ok(()));
    assert_eq!(app.in_front(cx), Some(app.path("two")));
    assert!(!app.unlocked("three", cx));
    assert_eq!(app.remove("two", cx), Ok(()));
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty));
        assert!(state.parked.is_empty() && state.parked_order.is_empty());
        assert!(state.active_vault_session_id.is_none());
    });
    assert!(app.listed(cx).is_empty());
}

/// A yes to a production system counts for the vault it was said in, and an
/// entry that is to be shown is one of the vault in front. Both go with their
/// vault, wherever it is, and no other vault loses its own.
#[gpui::test]
fn what_was_said_goes_with_its_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "what_was_said_goes_with_its_vault") {
        return;
    }
    let names = ["one", "two", "three", "four"];
    let app = bench(&names, cx);
    let system = SignInTarget::for_test(1);
    let vaults = names.map(|name| {
        app.open(name, cx);
        app.state.read_with(cx, |state, _| {
            let vault = read::VaultSession(state.active_vault_session_id);
            state.confirmed().add(vault, system);
            vault
        })
    });
    let said_in = |cx: &TestAppContext| {
        let confirmed = app.state.read_with(cx, |state, _| state.confirmed());
        vaults.map(|vault| confirmed.contains(vault, system))
    };
    let ask_to_show = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, _| state.ask_to_show("an-entry".into()));
    };
    let is_asked = |cx: &TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.show_request.is_some())
    };
    assert_eq!(said_in(cx), [true; 4]);

    // Behind another one, whose entry is still to be shown.
    ask_to_show(cx);
    assert_eq!(app.remove("one", cx), Ok(()));
    assert_eq!(said_in(cx), [false, true, true, true]);
    assert!(is_asked(cx));
    // In front, with others behind it.
    assert_eq!(app.remove("four", cx), Ok(()));
    assert_eq!(said_in(cx), [false, true, true, false]);
    assert!(!is_asked(cx));
    assert_eq!(app.remove("three", cx), Ok(()));
    assert_eq!(said_in(cx), [false, true, false, false]);
    // The last one.
    ask_to_show(cx);
    assert_eq!(app.remove("two", cx), Ok(()));
    assert_eq!(said_in(cx), [false; 4]);
    assert!(!is_asked(cx));
}

/// The lock screen that asks for the password of a removed vault goes too.
#[gpui::test]
fn nobody_asks_for_the_password_of_a_removed_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "nobody_asks_for_the_password_of_a_removed_vault",
    ) {
        return;
    }
    let app = bench(&["one", "two"], cx);
    app.state.update(cx, |state, cx| {
        state.request_password(app.path("one"), cx);
        assert!(matches!(state.vault, VaultStatus::AwaitingPassword { .. }));
        state.remove_vault(&app.path("two"), cx).expect("it goes");
        assert!(matches!(state.vault, VaultStatus::AwaitingPassword { .. }));
        state.remove_vault(&app.path("one"), cx).expect("it goes");
        assert!(matches!(state.vault, VaultStatus::Empty));
    });
}

/// What a removal reserves for its cleanup is given back: the next connection
/// waits for that.
#[gpui::test]
fn a_removal_holds_up_no_later_connection(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_removal_holds_up_no_later_connection") {
        return;
    }
    let app = bench(&["one", "two", "three"], cx);
    app.open("three", cx);
    app.open("two", cx);
    let gate = app
        .state
        .read_with(cx, |state, _| state.connect_operations.clone());
    for name in ["one", "two"] {
        assert_eq!(app.remove(name, cx), Ok(()));
        assert_eq!(unpoisoned(&gate.inner.cleanups).pending, 0);
    }
    assert_eq!(app.listed(cx), ["three"]);
}

/// Ending a sync ends every connection on its way. So it is refused while
/// another vault is being connected, whether that still has a screen or not,
/// and nothing has changed then.
#[gpui::test]
fn nothing_ends_while_another_vault_is_being_connected(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "nothing_ends_while_another_vault_is_being_connected",
    ) {
        return;
    }
    let _keychain = crate::sync::tokens::fake::empty();
    let app = bench(&["one", "two", "three", "four"], cx);
    app.store_everything("one", cx);
    app.open("two", cx);
    app.open("four", cx);
    let four = app.path("four");
    let signs_in = Some(sharepoint(&four, "me@example.invalid"));
    let message = String::new();
    // The step, the vault that signs in again, and whether there is a screen.
    let on_their_way = [
        (Some(ConnectFlow::PickProvider), None, true),
        (Some(ConnectFlow::Failed("no network".into())), None, true),
        (Some(ConnectFlow::Downloading), None, false),
        (
            Some(ConnectFlow::ICloudTransferring {
                message,
                publishes: Some(CopyNumber::next()),
            }),
            None,
            false,
        ),
        (Some(ConnectFlow::Authorizing), signs_in, true),
        // Its screen has closed, and the new sign-in is being written.
        (None, None, false),
    ];
    for (step, signs_in, has_screen) in on_their_way {
        let belongs_to_four = signs_in.is_some() || step.is_none();
        let rebinds = step.is_none();
        let said = format!("{step:?}");
        let operation = app.state.update(cx, |state, _| {
            let operation = state.connect_operations.advance();
            state.connecting = rebinds.then(|| (four.clone(), operation));
            state.connect_flow = step;
            state.reconnect_target = signs_in;
            state.overlay = if has_screen {
                Overlay::Connect
            } else {
                Overlay::None
            };
            operation
        });
        for name in ["one", "two", "three"] {
            let refused = app.remove(name, cx);
            assert_eq!(refused, Err(RemovalRefused::AnotherConnects), "{said}");
            let refused = app.state.update(cx, |state, cx| {
                state.disconnect_sync_for(&app.path(name), cx)
            });
            assert_eq!(refused, Err(AnotherConnects), "{said}");
        }
        app.state.read_with(cx, |state, _| {
            assert!(state.connect_operations.is_current(operation), "{said}");
            assert_eq!(format!("{:?}", state.connect_flow), said);
            assert_eq!(matches!(state.overlay, Overlay::Connect), has_screen);
        });
        assert_eq!(app.stored("one", cx), EVERYTHING);
        assert!(app.unlocked("two", cx));

        // Its own vault may go, and its screen goes with it.
        let own = app
            .state
            .update(cx, |state, cx| state.disconnect_sync_for(&four, cx));
        assert_eq!(own.is_ok(), belongs_to_four, "{said}");
        app.state.update(cx, |state, cx| {
            if belongs_to_four {
                assert!(!state.connect_operations.is_current(operation));
                assert!(state.connect_flow.is_none() && state.reconnect_target.is_none());
                assert!(matches!(state.overlay, Overlay::None));
            } else {
                state.overlay = Overlay::Connect;
                state.close_overlay(cx);
            }
        });
        cx.run_until_parked();
    }
    // One that ends without a word is over as well, and an earlier one ends
    // no later one.
    app.state.update(cx, |state, _| {
        let earlier = state.connect_operations.advance();
        let operation = state.connect_operations.advance();
        state.connecting = Some((four.clone(), operation));
        state.connection_ended(earlier);
        assert!(state.connects_another(&app.path("one")));
        state.connection_ended(operation);
        assert!(state.connect_operations.is_current(operation));
        assert!(!state.connects_another(&app.path("one")));
    });
    // Nothing stands in the way any more.
    for name in ["one", "two", "three"] {
        assert_eq!(app.remove(name, cx), Ok(()));
    }
    assert_eq!(app.listed(cx), ["four"]);
}

/// Its dialog goes along, whichever page it shows, and does not lie over the
/// vault that comes to the front.
#[gpui::test]
fn a_dialog_goes_with_the_vault_it_is_about(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_dialog_goes_with_the_vault_it_is_about") {
        return;
    }
    let _keychain = crate::sync::tokens::fake::empty();
    let steps = [
        (Some(ConnectFlow::Authorizing), true),
        (Some(ConnectFlow::Failed("expired".into())), true),
        // The dialog of a first copy.
        (None, false),
    ];
    for (step, signs_in) in steps {
        for in_front in [true, false] {
            let said = format!("{step:?}, in front: {in_front}");
            let app = bench(&["one", "two"], cx);
            for name in if in_front {
                ["two", "one"]
            } else {
                ["one", "two"]
            } {
                app.open(name, cx);
            }
            let one = app.path("one");
            app.state.update(cx, |state, _| {
                state.overlay = Overlay::Connect;
                state.connect_flow = step.clone();
                if signs_in {
                    state.reconnect_target = Some(sharepoint(&one, "me@example.invalid"));
                } else {
                    let (copy, _) = state.a_copy_begins(&one);
                    state.connect_flow = Some(ConnectFlow::ICloudTransferring {
                        message: String::new(),
                        publishes: Some(copy),
                    });
                }
            });
            assert_eq!(app.remove("one", cx), Ok(()), "{said}");
            assert_eq!(app.in_front(cx), Some(app.path("two")), "{said}");
            app.state.read_with(cx, |state, _| {
                assert_eq!(state.overlay, Overlay::None, "{said}");
                assert!(state.connect_flow.is_none(), "{said}");
                assert!(state.connects_for().is_none(), "{said}");
            });
        }
    }
}

/// A connection that wrote its settings just before the vault went leaves
/// none behind, also when the vault was locked over it.
#[gpui::test]
fn a_connection_on_its_way_ends_with_its_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_connection_on_its_way_ends_with_its_vault",
    ) {
        return;
    }
    for locked in [false, true] {
        let app = bench(&["one", "two"], cx);
        app.open("one", cx);
        let one = app.path("one");
        let connection = app.state.update(cx, |state, cx| {
            state.sync_status = SyncStatus::Connecting;
            let connection = state.connect_operations.advance();
            state.connecting = Some((one.clone(), connection));
            if locked {
                assert!(state.lock_vault(cx));
            }
            connection
        });
        app.open("two", cx);
        app.state.update(cx, |state, cx| {
            state.remove_vault(&one, cx).expect("it goes");
            assert!(!state.connect_operations.is_current(connection));
        });
        // What it wrote after the look at what there is.
        crate::sync::config::save(&icloud(&one)).expect("it is written");
        cx.run_until_parked();
        assert_eq!(app.stored("one", cx), NOTHING);
        assert_eq!(app.listed(cx), ["two"]);
    }
}

/// A new vault that was connected and not unlocked yet takes its sign-in
/// along.
#[gpui::test]
fn a_vault_nobody_has_unlocked_yet_keeps_no_sign_in(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_vault_nobody_has_unlocked_yet_keeps_no_sign_in",
    ) {
        return;
    }
    let app = bench(&["one", "two"], cx);
    let one = app.path("one");
    app.state.update(cx, |state, cx| {
        state.pending_sync = Some(PendingSync {
            local_path: one.clone(),
            binding: SyncBinding {
                config: icloud(&one),
                access_token: AccessToken::provider_placeholder(),
            },
        });
        state.request_password(one.clone(), cx);
        assert!(state.pending_sync.is_some());
        state.remove_vault(&app.path("two"), cx).expect("it goes");
        assert!(state.pending_sync.is_some(), "that of another vault stays");
        state.remove_vault(&one, cx).expect("it goes");
        assert!(state.pending_sync.is_none());
    });
}

/// It goes while it is being opened. What comes of that opens nothing, puts
/// nothing back into the list and nothing into the keychain.
#[gpui::test]
fn a_vault_that_is_being_opened_does_not_come_back(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_vault_that_is_being_opened_does_not_come_back",
    ) {
        return;
    }
    // Alone, and in front of one that is unlocked.
    for behind in [false, true] {
        let app = bench(&["one", "two"], cx);
        if behind {
            app.open("two", cx);
        }
        let one = app.path("one");
        let attempt = app.state.update(cx, |state, cx| {
            state.request_password(one.clone(), cx);
            state.set_pending_biometric_enrollment(true, cx);
            state.begin_open(one.clone(), cx);
            state.open_attempt()
        });
        assert_eq!(app.remove("one", cx), Ok(()));
        let database = Database::new();
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
        // The window asks this before it stores the password for Touch ID.
        app.state.update(cx, |state, cx| {
            assert!(!state.open_attempt_is_current(&one, attempt));
            assert!(!state.finish_open_attempt(one.clone(), Ok(document), cx));
        });
        cx.run_until_parked();
        assert!(!app.unlocked("one", cx));
        assert_eq!(app.unlocked("two", cx), behind);
        assert_eq!(app.listed(cx), ["two"]);
        assert_eq!(app.stored("one", cx), NOTHING);
        assert_eq!(app.keychain.entry_count(), 0);

        // The same with a finger that is asked for.
        app.store_everything("two", cx);
        app.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
            state.request_password(app.path("two"), cx);
        });
        let finger = app.state.update(cx, |state, cx| {
            let launch = state.begin_biometric_unlock(cx);
            launch.expect("it asks").generation
        });
        assert_eq!(app.remove("two", cx), Ok(()));
        app.state.read_with(cx, |state, _| {
            assert!(!state.biometric_unlock_is_current(finger));
        });
        assert_eq!(app.keychain.entry_count(), 0);
        assert!(app.listed(cx).is_empty());
    }
}

#[gpui::test]
fn nothing_unsaved_is_removed(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "nothing_unsaved_is_removed") {
        return;
    }
    let app = bench(&["one", "two"], cx);
    app.store_everything("one", cx);
    app.open("two", cx);
    app.open("one", cx);
    let refused = |app: &Bench, cx: &mut TestAppContext| {
        assert_eq!(app.remove("one", cx), Err(RemovalRefused::Unsaved));
        assert_eq!(app.stored("one", cx), EVERYTHING);
        assert!(app.unlocked("one", cx));
    };
    let entry_id = || "id".to_owned();
    for form in [
        Overlay::AddEntry,
        Overlay::EditEntry {
            entry_id: entry_id(),
        },
        Overlay::AddGroup {
            parent_group_id: entry_id(),
        },
        Overlay::RenameGroup {
            group_id: entry_id(),
        },
    ] {
        app.state.update(cx, |state, _| state.overlay = form);
        refused(&app, cx);
    }
    // A form on another vault is not in the way.
    assert_eq!(app.remove("two", cx), Ok(()));
    app.state.update(cx, |state, _| {
        state.overlay = Overlay::None;
        let session = state.vault_session_id_for(&app.path("one")).unwrap();
        state.mark_vault_session_unpersisted(session);
    });
    refused(&app, cx);

    // One that runs only needs a moment.
    let one = app.path("one");
    let still_saving = Err(RemovalRefused::StillSaving);
    app.state.update(cx, |state, _| {
        let session = state.vault_session_id_for(&one).unwrap();
        let save = QueuedSave::new(session);
        state.saves_in_flight.insert(one.clone(), save);
    });
    assert_eq!(app.remove("one", cx), still_saving);

    // Locked, with a save that did not get through: it still has the only copy.
    app.state.update(cx, |state, cx| {
        assert!(!state.lock_vault(cx));
        assert_eq!(state.remove_vault(&one, cx), still_saving);
        state.saves_in_flight.remove(&one);
        let refused = state.remove_vault(&one, cx);
        assert_eq!(refused, Err(RemovalRefused::UnsavedBehindTheLock));
    });
}

/// The editor of the main window says which vault its form is of. Whichever
/// one is in front, only that one stays because of it.
#[gpui::test]
fn a_form_holds_up_its_own_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_form_holds_up_its_own_vault") {
        return;
    }
    for of in ["one", "two"] {
        let app = bench(&["one", "two"], cx);
        app.open("one", cx);
        app.open("two", cx);
        app.state.update(cx, |state, _| {
            let vault = VaultSession(state.vault_session_id_for(&app.path(of)));
            state.ask_for_an_unsaved_form(move |_| Some(vault));
        });
        let other = if of == "one" { "two" } else { "one" };
        assert_eq!(app.remove(of, cx), Err(RemovalRefused::Unsaved), "{of}");
        assert_eq!(app.remove(other, cx), Ok(()), "{of}");
        assert_eq!(app.remove(of, cx), Err(RemovalRefused::Unsaved), "{of}");
        assert!(app.unlocked(of, cx) && !app.unlocked(other, cx), "{of}");
    }
}

/// What the question before "Disconnect" says about the Microsoft sign-in.
#[gpui::test]
fn the_sign_in_stays_for_the_vaults_that_need_it(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_sign_in_stays_for_the_vaults_that_need_it",
    ) {
        return;
    }
    let app = bench(&["one", "two", "three", "four"], cx);
    let save = |config: SyncConfig| crate::sync::config::save(&config).expect("it is written");
    assert_eq!(app.sign_in("one", cx), SignInAfterwards::NotUsed);
    save(icloud(&app.path("one")));
    save(sharepoint(&app.path("two"), "me@example.invalid"));
    save(sharepoint(&app.path("three"), "somebody@example.invalid"));
    assert_eq!(app.sign_in("one", cx), SignInAfterwards::NotUsed);
    assert_eq!(app.sign_in("two", cx), SignInAfterwards::Deleted);

    save(sharepoint(&app.path("four"), "me@example.invalid"));
    let needed_by = |name: &str| SignInAfterwards::NeededBy(vec![app.path(name)]);
    assert_eq!(app.sign_in("two", cx), needed_by("four"));
    assert_eq!(app.sign_in("four", cx), needed_by("two"));
    assert_eq!(app.sign_in("three", cx), SignInAfterwards::Deleted);

    // Two accounts can have the same address.
    for (name, id) in [("two", "work"), ("four", "private")] {
        let mut config = sharepoint(&app.path(name), "me@example.invalid");
        config.account_id = crate::sync::config::AccountId::new(id);
        save(config);
    }
    assert_eq!(app.sign_in("two", cx), SignInAfterwards::Deleted);

    let damaged = crate::sync::config::config_path_for(&app.path("two")).unwrap();
    std::fs::write(damaged, "damaged").unwrap();
    assert_eq!(app.sign_in("two", cx), SignInAfterwards::Unknown);
}

/// By path, so that the page of a vault can do it for one that is not in
/// front.
#[gpui::test]
fn disconnecting_a_vault_leaves_the_others_alone(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "disconnecting_a_vault_leaves_the_others_alone",
    ) {
        return;
    }
    let app = bench(&["one", "two", "three"], cx);
    for name in ["one", "two", "three"] {
        app.store_everything(name, cx);
    }
    app.open("one", cx);
    app.open("two", cx);
    app.state.update(cx, |state, cx| {
        for name in ["one", "two"] {
            state.sync_for_test(&app.path(name), SyncStatus::Idle, cx);
        }
        state.put_off_conflict_for_test(&app.path("one"), cx);
        // Behind another one, and locked.
        for name in ["one", "three"] {
            let ended = state.disconnect_sync_for(&app.path(name), cx);
            assert_eq!(ended, Ok(()));
        }
        let parked = &state.parked[&app.path("one")];
        assert!(parked.sync.is_none());
        assert!(matches!(parked.sync_status, SyncStatus::Disconnected));
        assert!(state.deferred_conflicts.is_empty());
        assert!(state.sync_binding().is_some());
        assert!(matches!(state.sync_status(), SyncStatus::Idle));
    });
    cx.run_until_parked();
    let only_touch_id = StoredForVault {
        touch_id: true,
        ..NOTHING
    };
    assert_eq!(app.stored("one", cx), only_touch_id);
    assert_eq!(app.stored("three", cx), only_touch_id);
    assert_eq!(app.stored("two", cx), EVERYTHING);

    app.state.update(cx, |state, cx| {
        let ended = state.disconnect_sync_for(&app.path("two"), cx);
        assert_eq!(ended, Ok(()));
        assert!(matches!(state.sync_status(), SyncStatus::Disconnected));
    });
    cx.run_until_parked();
    assert_eq!(app.stored("two", cx), only_touch_id);
    assert_eq!(app.listed(cx).len(), 3);
}

/// What the settings show is read here, where vaults are in the list, with
/// Touch ID and a sync.
#[gpui::test]
fn the_settings_read_what_there_is(cx: &mut TestAppContext) {
    use crate::ui::vm::settings::{touch_id, vault};

    if !run_in_own_home(module_path!(), "the_settings_read_what_there_is") {
        return;
    }
    let app = bench(&["one", "two", "three"], cx);
    let read = |name: &str, cx: &mut TestAppContext| {
        let path = app.path(name);
        cx.update(|cx| vault::Facts::read(&path, &app.state, cx))
    };
    let alone = read("one", cx);
    assert_eq!(
        (alone.synced_vaults, alone.any_in_sharepoint),
        (Some(0), false)
    );
    assert!(alone.open.is_none() && alone.file_is_there && !alone.in_icloud);
    assert_eq!(alone.stored, NOTHING);
    assert_eq!(alone.name, "one");
    let folder = app.folder.path().file_name().expect("a name");
    assert_eq!(alone.folder, folder.to_string_lossy().into_owned());

    app.store_everything("one", cx);
    app.open("one", cx);
    for name in ["two", "three"] {
        let config = sharepoint(&app.path(name), "anna@example.invalid");
        crate::sync::config::save(&config).expect("it is written");
    }
    // One that is not in the list any more counts for nothing.
    crate::sync::config::save(&icloud(Path::new("/nowhere/gone.kdbx"))).expect("it is written");
    let one = read("one", cx);
    assert_eq!((one.synced_vaults, one.any_in_sharepoint), (Some(3), true));
    assert_eq!(one.stored, EVERYTHING);
    assert_eq!(one.sign_in, vault::SignIn::Unsaid);
    assert!(one.open.expect("unlocked").sync.is_some());
    let two = read("two", cx);
    assert!(two.open.is_none());
    assert_eq!(two.sign_in, vault::SignIn::NeededBy(vec!["three".into()]));

    std::fs::remove_file(app.path("three")).expect("it goes");
    assert!(!read("three", cx).file_is_there);
    cx.update(|cx| vault::set_often(None, cx));
    assert_eq!(read("two", cx).often, None);
    cx.update(|cx| vault::set_often(Some(1800), cx));
    assert_eq!(read("two", cx).often, Some(1800));

    let facts = cx.update(|cx| touch_id::Facts::read(&app.state, cx));
    assert!(facts.sensor && !facts.mac_password);
    let rows: Vec<(&str, bool, bool)> = facts
        .vaults
        .iter()
        .map(|vault| (&*vault.name, vault.on, vault.open))
        .collect();
    let expected = [
        ("one", true, true),
        ("two", false, false),
        ("three", false, false),
    ];
    assert_eq!(rows, expected);
    cx.update(|cx| touch_id::set_mac_password(true, cx));
    assert!(cx.update(|cx| touch_id::Facts::read(&app.state, cx).mac_password));
}

/// That a vault was made on this Mac stands in a file with its path, and goes
/// with it.
#[gpui::test]
fn nothing_remembers_where_it_was_made(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "nothing_remembers_where_it_was_made") {
        return;
    }
    let app = bench(&["Work", "Home"], cx);
    app.state.update(cx, |state, cx| {
        for name in ["Work", "Home"] {
            state.remember_new_vault(app.path(name), cx);
        }
    });
    cx.run_until_parked();
    app.remove("Work", cx).expect("it goes");
    let kept = crate::app::start::made_here::MadeHere::load();
    // A vault that is not in there is offered Touch ID at once.
    assert!(kept.offers_touch_id(&app.path("Work")));
    assert!(!kept.offers_touch_id(&app.path("Home")));
}

/// The sync comes back after the unlock, and before the provider has answered
/// somebody disconnects the vault or removes it. The settings it began with
/// are gone by then. They stay away, or the next unlock would connect the
/// vault once more.
#[gpui::test]
fn a_sync_that_comes_back_too_late_leaves_no_settings(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_sync_that_comes_back_too_late_leaves_no_settings",
    ) {
        return;
    }
    use crate::sync::config;
    let app = bench(&["kept", "disconnected", "removed"], cx);
    let cloud = crate::sync::test_cloud::TestCloud::with(Vec::new());
    for name in ["kept", "disconnected", "removed"] {
        let path = app.path(name);
        config::save(&icloud(&path)).expect("it is written");
        app.open(name, cx);
        let (state, vault, mut others) = (app.state.clone(), path.clone(), cx.clone());
        cloud.before_it_answers(move || {
            state.update(&mut others, |state, cx| match name {
                "disconnected" => state.disconnect_sync_for(&vault, cx).expect("it ends"),
                "removed" => state.remove_vault(&vault, cx).expect("it goes"),
                _ => {}
            });
            others.run_until_parked();
            assert_eq!(config::is_on_record(&vault), name == "kept", "{name}");
        });
        app.state.update(cx, |state, cx| {
            state.try_restore_sync_binding(path.clone(), cx);
        });
        cx.run_until_parked();
        let settings = config::load(&path).expect("they can be read");
        // What the provider said about the copy is written down.
        let place = settings.map(|settings| settings.remote_url);
        let answered = (name == "kept").then(|| "/nowhere/personal.kdbx".to_owned());
        assert_eq!(place, answered, "{name}");
    }
}

/// Somebody disconnects a vault and opens it again at once, or saves in it. The
/// settings are still there for a moment, and it does not take them up again.
#[gpui::test]
fn a_vault_that_is_being_disconnected_finds_no_sync(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_vault_that_is_being_disconnected_finds_no_sync",
    ) {
        return;
    }
    use crate::sync::config;
    let _cloud = crate::sync::test_cloud::TestCloud::with(Vec::new());
    // The tasks run in another order each time.
    for round in 0..20 {
        let was_open = round % 2 == 1;
        let app = bench(&["Haus"], cx);
        let vault = app.path("Haus");
        config::save(&icloud(&vault)).expect("it is written");
        if was_open {
            app.open("Haus", cx);
        }
        app.state.update(cx, |state, cx| {
            assert_eq!(state.disconnect_sync_for(&vault, cx), Ok(()));
        });
        if !was_open {
            app.open("Haus", cx);
        }
        app.state.update(cx, |state, cx| {
            state.try_restore_sync_binding(vault.clone(), cx);
        });
        cx.run_until_parked();
        assert!(!config::is_on_record(&vault), "{round}");
        app.state.read_with(cx, |state, _| {
            assert!(!state.has_sync_binding_for(&vault), "{round}");
            let status = state.sync_status();
            assert!(matches!(status, SyncStatus::Disconnected), "{round}");
        });
    }
}

/// macOS says that the sign-in is deleted, and it is still there. The vault is
/// as connected as before, on screen too, and whoever tries again gets there.
#[gpui::test]
fn a_sign_in_that_stays_keeps_the_vault_connected(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_sign_in_that_stays_keeps_the_vault_connected",
    ) {
        return;
    }
    use crate::sync::tokens::fake::{Odd, empty};
    let keychain = empty();
    let _microsoft = crate::sync::http::fake::serve(|asked| {
        let token = r#"{"access_token": "a", "refresh_token": "r", "expires_in": 3600}"#;
        match asked.url.ends_with("/token") {
            true => (200, token.into()),
            false => (404, "{}".into()),
        }
    });
    let vaults = ["in front", "behind", "locked"];
    let app = bench(&vaults, cx);
    let account = |name: &str| format!("{}@example.invalid", name.replace(' ', "-"));
    let notice = |cx: &mut TestAppContext| {
        let notice = app.state.update(cx, |state, _| state.take_pending_notice());
        notice.unwrap_or_default()
    };
    for name in vaults {
        app.store_everything(name, cx);
        crate::sync::config::save(&sharepoint(&app.path(name), &account(name))).expect("written");
        keychain.put(&account(name), "r");
        keychain.set_odd(&account(name), Some(Odd::Keeps));
    }
    for name in ["behind", "in front"] {
        app.open(name, cx);
        app.state.update(cx, |state, cx| {
            state.try_restore_sync_binding(app.path(name), cx);
        });
        cx.run_until_parked();
    }
    let disconnect = |name: &str, cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            let path = app.path(name);
            assert_eq!(state.disconnect_sync_for(&path, cx), Ok(()));
            assert!(!state.has_sync_binding_for(&path), "until macOS answers");
        });
        cx.run_until_parked();
    };
    for name in vaults {
        disconnect(name, cx);
        let says = notice(cx);
        assert!(
            says.contains(&format!("“{name}” is still connected.")),
            "{says}"
        );
        assert!(app.stored(name, cx).sync, "{name}");
        app.state.read_with(cx, |state, _| {
            let is_unlocked = name != "locked";
            assert_eq!(state.has_sync_binding_for(&app.path(name)), is_unlocked);
        });
    }

    // Taken off the list, it is still in there.
    assert_eq!(app.remove("behind", cx), Ok(()));
    let says = notice(cx);
    assert!(
        says.contains("“behind” could not be removed")
            && says.contains("still in the list and still connected."),
        "{says}"
    );
    assert!(says.contains("Touch ID is turned off"), "{says}");
    assert_eq!(app.listed(cx).len(), 3);
    assert!(app.stored("behind", cx).sync);

    for name in vaults {
        keychain.set_odd(&account(name), None);
    }
    assert_eq!(app.remove("behind", cx), Ok(()));
    assert_eq!(app.listed(cx).len(), 2);
    for name in ["in front", "locked"] {
        disconnect(name, cx);
        assert!(!app.stored(name, cx).sync, "{name}");
    }
    assert_eq!(notice(cx), "");
    assert_eq!(keychain.entries(), []);
}

/// What was said about a vault that is still in the list goes at once when
/// somebody removes it again, takes it from the list or unlocks it. One that
/// only waited behind another is told of no more once it is on the screen.
#[gpui::test]
fn no_word_about_a_vault_outlives_its_reason(cx: &mut TestAppContext) {
    let app = bench(&["Work", "Home"], cx);
    let still = |name| About::StillListed {
        vault: app.path(name),
        file: None,
    };
    let is_left = |cx: &mut TestAppContext, about: About| {
        app.state.update(cx, |state, _| {
            state.leave_notice("a word about it", about);
        });
    };
    let says = |cx: &TestAppContext| app.state.read_with(cx, |state, _| state.notice().is_some());

    is_left(cx, still("Work"));
    app.state.update(cx, |state, cx| {
        state.request_password(app.path("Work"), cx);
    });
    assert!(says(cx), "it is still in the list");
    app.state.update(cx, |state, cx| {
        state.remove_recent(&app.path("Work"), cx);
    });
    assert!(!says(cx), "taken from the list");

    is_left(cx, still("Home"));
    app.start("Home", cx).expect("it is removed");
    assert!(!says(cx), "before the background has done anything");
    cx.run_until_parked();

    is_left(cx, still("Work"));
    app.state.update(cx, |state, cx| {
        state.push_recent(app.path("Work"), cx);
    });
    assert!(!says(cx), "unlocked");

    is_left(cx, About::Waits(app.path("Work")));
    app.state.update(cx, |state, cx| {
        state.request_password(app.path("Home"), cx);
    });
    assert!(says(cx), "another one is on the screen");
    app.state.update(cx, |state, cx| {
        state.request_password(app.path("Work"), cx);
    });
    assert!(!says(cx), "it is on the screen");
}

/// Another vault stays open, so nothing is locked. All the same nothing of what was
/// known about the sync of the one that goes is left.
#[gpui::test]
fn nothing_about_its_sync_stays_in_memory(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "nothing_about_its_sync_stays_in_memory") {
        return;
    }
    let app = bench(&["one", "two"], cx);
    for name in ["one", "two"] {
        app.open(name, cx);
        app.state.update(cx, |state, _| {
            let path = app.path(name);
            let session = state.sync_session_for(&path).expect("open");
            let moved = (0, String::new());
            state.may_only_read.insert(path.clone(), session);
            let known = (session, only_mine::Access::SeenShared);
            state.who_gets_to_it.insert(path.clone(), known);
            state.gone_once.insert(path, session);
            state.only_folders_moved.insert(session.vault, moved);
        });
    }
    assert_eq!(app.remove("one", cx), Ok(()));
    app.state.read_with(cx, |state, _| {
        let two = app.path("two");
        assert_eq!(state.may_only_read.keys().collect::<Vec<_>>(), [&two]);
        assert_eq!(state.who_gets_to_it.keys().collect::<Vec<_>>(), [&two]);
        assert_eq!(state.gone_once.keys().collect::<Vec<_>>(), [&two]);
        let open = state.vault_session_id_for(&two).expect("open");
        let moved: Vec<_> = state.only_folders_moved.keys().collect();
        assert_eq!(moved, [&open]);
    });
}
