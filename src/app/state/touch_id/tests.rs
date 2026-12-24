use gpui::{Entity, TestAppContext};

use super::*;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::biometric::notes;
use crate::ui::windows::panel::tests::run_in_own_home;

const PASSWORD: &str = "SENTINEL-MASTER";

struct Bench {
    state: Entity<AppState>,
    keychain: Arc<InMemoryBiometricStore>,
}

/// Two vaults, "one" behind "two". The files are not there and nobody asks
/// for them.
fn bench(cx: &mut TestAppContext) -> Bench {
    let keychain = Arc::new(InMemoryBiometricStore::available());
    let store = keychain.clone();
    let state = cx.new(|_| {
        let mut state = AppState::with_biometric(store, BiometricRegistry::new());
        for name in ["one", "two"] {
            state.park_active();
            let database = Database::new();
            let snapshot = crate::keepass::repository::snapshot_from_database(&database);
            let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
            state.open_for_test(path(name), document);
        }
        state
    });
    Bench { state, keychain }
}

fn path(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-touch-id-tests/{name}.kdbx").into()
}

impl Bench {
    fn turn_on(
        &self,
        name: &str,
        password: &str,
        cx: &mut TestAppContext,
    ) -> Result<(), TouchIdRefused> {
        self.state.update(cx, |state, cx| {
            state.turn_on_touch_id(&path(name), password, cx)
        })
    }

    fn turn_off(&self, name: &str, cx: &mut TestAppContext) -> bool {
        self.state
            .update(cx, |state, cx| state.forget_biometric(&path(name), cx))
    }

    fn is_on(&self, name: &str, cx: &TestAppContext) -> bool {
        self.state
            .read_with(cx, |state, _| state.uses_touch_id(&path(name)))
    }
}

fn mac_password(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        let settings = SettingsStore::handle(cx);
        settings.read(cx).get().biometric_allow_passcode_fallback
    })
}

fn allow_mac_password(cx: &mut TestAppContext) {
    cx.update(|cx| {
        SettingsStore::handle(cx).update(cx, |settings, cx| {
            settings.update(
                |settings| settings.biometric_allow_passcode_fallback = true,
                cx,
            );
        });
    });
}

#[gpui::test]
fn only_the_password_of_the_vault_goes_into_the_keychain(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "only_the_password_of_the_vault_goes_into_the_keychain",
    ) {
        return;
    }
    let app = bench(cx);
    for wrong in ["", "wrong", "sentinel-master"] {
        let refused = app.turn_on("one", wrong, cx);
        assert_eq!(refused, Err(TouchIdRefused::WrongPassword));
    }
    assert_eq!(app.keychain.enroll_calls().len(), 0);

    // The one that is not in front.
    assert_eq!(app.turn_on("one", PASSWORD, cx), Ok(()));
    assert!(app.is_on("one", cx) && !app.is_on("two", cx));
    let id = app.state.read_with(cx, |state, _| {
        state
            .biometric_registry()
            .get(&path("one"))
            .expect("on")
            .id
            .clone()
    });
    let kept = app.keychain.retrieve(&id, "", Default::default());
    assert_eq!(kept.expect("it is there").as_str(), PASSWORD);

    let locked = app.turn_on("three", PASSWORD, cx);
    assert_eq!(locked, Err(TouchIdRefused::Locked));
}

#[gpui::test]
fn a_keychain_that_refuses_leaves_touch_id_as_it_was(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_keychain_that_refuses_leaves_touch_id_as_it_was",
    ) {
        return;
    }
    let app = bench(cx);
    app.keychain
        .fail_next_enroll(BiometricError::Backend("status -34018".into()));
    let refused = app.turn_on("one", PASSWORD, cx);
    assert_eq!(refused, Err(TouchIdRefused::NotStored));
    assert!(!app.is_on("one", cx));
    assert_eq!(app.keychain.entry_count(), 0);
    assert!(mac_password(cx), "nothing was turned on");
    // The reason is for the log, and there is no password in it.
    let noted = notes::take().join("\n");
    assert!(noted.contains("-34018") && !noted.contains(PASSWORD));

    assert_eq!(app.turn_on("one", PASSWORD, cx), Ok(()));
    app.keychain.fail_next_forget(BiometricError::AuthFailed);
    assert!(!app.turn_off("one", cx), "and it says that it could not");
    assert!(app.is_on("one", cx));
    assert_eq!(app.keychain.entry_count(), 1);
    assert!(app.turn_off("one", cx));
    assert!(!app.is_on("one", cx));
    assert_eq!(app.keychain.entry_count(), 0);
}

/// It would only keep an empty password, and the key file opens the vault
/// without a finger.
#[gpui::test]
fn a_vault_without_a_password_has_nothing_for_touch_id(cx: &mut TestAppContext) {
    let app = bench(cx);
    let vault = path("three");
    app.state.update(cx, |state, _| {
        let database = Database::new();
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, String::new().into(), None);
        state.park_active();
        state.open_for_test(vault.clone(), document.opened_without_password(true));
        assert_eq!(state.has_password(&vault), Some(false));
        assert_eq!(state.has_password(&path("one")), Some(true));
        assert_eq!(state.has_password(&path("four")), None);
    });
    for password in ["", PASSWORD] {
        let refused = app.turn_on("three", password, cx);
        assert_eq!(refused, Err(TouchIdRefused::NoPassword));
    }
    assert!(!app.is_on("three", cx));
}

/// The item of before is gone when the new one is refused. The list on disk
/// has to say so too.
#[gpui::test]
fn a_renewal_that_fails_leaves_no_trace_on_disk(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_renewal_that_fails_leaves_no_trace_on_disk",
    ) {
        return;
    }
    let app = bench(cx);
    assert_eq!(app.turn_on("one", PASSWORD, cx), Ok(()));
    let on_disk = || crate::biometric::registry::load_or_default();
    assert!(on_disk().get(&path("one")).is_some());
    app.keychain.fail_next_enroll(BiometricError::AuthFailed);
    let refused = app.turn_on("one", PASSWORD, cx);
    assert_eq!(refused, Err(TouchIdRefused::NotStored));
    assert_eq!(app.keychain.entry_count(), 0);
    assert!(!app.is_on("one", cx));
    assert!(on_disk().get(&path("one")).is_none());
}

/// The first finger turns the Mac password off. What somebody sets after that
/// stays, also when the next vault follows.
#[gpui::test]
fn the_mac_password_is_off_for_whoever_turns_touch_id_on_anew(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_mac_password_is_off_for_whoever_turns_touch_id_on_anew",
    ) {
        return;
    }
    let app = bench(cx);
    assert!(mac_password(cx), "as it always was");
    assert_eq!(app.turn_on("one", PASSWORD, cx), Ok(()));
    assert!(!mac_password(cx));

    allow_mac_password(cx);
    assert_eq!(app.turn_on("two", PASSWORD, cx), Ok(()));
    assert!(mac_password(cx), "the second vault changes nothing");
    assert_eq!(app.turn_on("one", PASSWORD, cx), Ok(()));
    assert!(app.turn_off("two", cx));
    assert_eq!(app.turn_on("one", PASSWORD, cx), Ok(()));
    assert!(mac_password(cx), "one that is on already is not the first");

    assert!(app.turn_off("one", cx));
    assert_eq!(app.turn_on("two", PASSWORD, cx), Ok(()));
    assert!(!mac_password(cx), "nobody had it on");

    // The same from the lock screen, which stores what it was given.
    allow_mac_password(cx);
    assert!(app.turn_off("two", cx));
    app.state.update(cx, |state, cx| {
        state
            .complete_biometric_enrollment(path("two"), None, PASSWORD, cx)
            .expect("it is stored");
    });
    assert!(!mac_password(cx));
}

/// What the keychain should have afterwards is not known yet.
#[gpui::test]
fn touch_id_waits_for_a_password_that_is_being_changed(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "touch_id_waits_for_a_password_that_is_being_changed",
    ) {
        return;
    }
    let app = bench(cx);
    app.state.update(cx, |state, _| {
        let session = state.vault_session_id_for(&path("one")).expect("unlocked");
        let document = state.document_for_session(&path("one"), session);
        let new = document.expect("unlocked").new_key("another");
        state.start_key_change(&path("one"), session, new, String::from("another").into());
    });
    for password in [PASSWORD, "another"] {
        let refused = app.turn_on("one", password, cx);
        assert_eq!(refused, Err(TouchIdRefused::PasswordChanging));
    }
    assert_eq!(app.turn_on("two", PASSWORD, cx), Ok(()));
}
