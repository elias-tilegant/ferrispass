//! A connection is about one vault, or it brings a new one. The settings can
//! bring another vault to the front meanwhile, and what is said and closed at
//! the end is never about that one.

use ::keepass::Database;
use gpui::{Entity, TestAppContext};

use super::*;
use crate::sync::config::SyncProvider;
use crate::sync::http::fake;
use crate::sync::icloud::fake_drive;
use crate::ui::windows::panel::tests::run_in_own_home;

fn path(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-connect-tests/{name}.kdbx").into()
}

fn open(state: &mut AppState, path: PathBuf) {
    state.park_active();
    let database = Database::new();
    let snapshot = crate::keepass::repository::snapshot_from_database(&database);
    let document = VaultDocument::new(database, snapshot, "pw".into(), None);
    state.open_for_test(path, document);
}

/// "Mine", and "Other" in front of it, with an error of its own.
fn mine_behind_another(cx: &mut TestAppContext) -> Entity<AppState> {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, _| {
        open(state, path("Mine"));
        open(state, path("Other"));
        state.sync_status = SyncStatus::Failed("no network".into());
    });
    state
}

fn status(state: &AppState, name: &str) -> String {
    format!(
        "{:?}",
        state.sync_status_for(&path(name)).expect("unlocked")
    )
}

fn notice(state: &mut AppState) -> String {
    state.take_pending_notice().unwrap_or_default()
}

/// The new sign-in of a vault, as far as the state knows it. It leads nowhere.
fn sign_in(vault: PathBuf) -> SyncConfig {
    let none = String::new();
    SyncConfig::new_icloud(vault.clone(), vault, none.clone(), none)
}

/// The vault is getting its first copy, as far as the state knows.
fn publish(state: &mut AppState, vault: PathBuf) -> u64 {
    let operation = state.connect_operations.advance();
    state.route_sync_status(&vault, SyncStatus::Connecting);
    state.connecting = Some((vault, operation));
    operation
}

const CONNECTING: &str = "Connecting";
const DISCONNECTED: &str = "Disconnected";
const FAILED: &str = "Failed(\"no network\")";
const SIGN_IN_NEEDED: &str = "Reconnect { detail: None }";

/// Whoever closes the dialog ends what it was about, and nothing else. A vault
/// that asked for a new sign-in asks for it again.
#[gpui::test]
fn closing_the_dialog_is_about_its_vault(cx: &mut TestAppContext) {
    type Begin = fn(&mut AppState);
    let steps: [(Begin, Option<&str>, &str); 5] = [
        (|state| state.connect_flow = None, None, DISCONNECTED),
        // The offer of a copy in iCloud Drive, and a new vault.
        (
            |state| state.connect_flow = Some(ConnectFlow::ICloudActions),
            None,
            DISCONNECTED,
        ),
        (
            |state| {
                state.connect_flow = Some(ConnectFlow::Authorizing);
                state.reconnect_target = Some(sign_in(path("Mine")));
                state.route_sync_status(&path("Mine"), SyncStatus::Connecting);
            },
            Some("Mine"),
            SIGN_IN_NEEDED,
        ),
        // Something else was heard of its sync meanwhile.
        (
            |state| {
                state.reconnect_target = Some(sign_in(path("Mine")));
                state.route_sync_status(&path("Mine"), SyncStatus::Failed("no network".into()));
            },
            Some("Mine"),
            FAILED,
        ),
        (
            |state| {
                publish(state, path("Mine"));
            },
            Some("Mine"),
            DISCONNECTED,
        ),
    ];
    for (begin, about, afterwards) in steps {
        mine_behind_another(cx).update(cx, |state, cx| {
            state.overlay = Overlay::Connect;
            begin(state);
            assert_eq!(state.connects_for(), about.map(path).as_deref());
            assert!(state.connects_another(&path("Other")));
            assert_eq!(state.connects_another(&path("Mine")), about.is_none());
            state.close_overlay(cx);
            assert!(state.connect_flow.is_none() && state.connects_for().is_none());
            assert_eq!(status(state, "Mine"), afterwards);
            assert_eq!(status(state, "Other"), FAILED);
            assert_eq!(notice(state), "", "whoever cancels knows it");
        });
    }
}

/// A new sign-in is over when it is written, or could not be. The end of an
/// earlier connection does not count.
#[gpui::test]
fn a_new_sign_in_ends_with_its_own_answer(cx: &mut TestAppContext) {
    mine_behind_another(cx).update(cx, |state, _| {
        let earlier = publish(state, path("Mine"));
        state.give_up_connection();
        state.reconnect_target = Some(sign_in(path("Mine")));
        state.connection_ended(earlier);
        assert_eq!(state.connects_for(), Some(&*path("Mine")));
        let operation = publish(state, path("Mine"));
        state.connection_ended(operation);
        assert_eq!(state.connects_for(), None);
    });
}

/// An offer is no connection yet: the vault in front keeps what it says.
#[gpui::test]
fn an_offer_changes_no_status(cx: &mut TestAppContext) {
    let state = mine_behind_another(cx);
    state.update(cx, |state, cx| {
        state.open_overlay(Overlay::Connect, cx);
        state.begin_connect_flow(cx);
        state.start_icloud_connect(cx);
        assert_eq!(status(state, "Other"), FAILED);
        open(state, path("Third"));
        assert_eq!(status(state, "Other"), FAILED);
        assert_eq!(state.overlay, Overlay::None);
    });
}

/// Somebody connects a new vault after a sign-in that did not work. The next
/// token is for the new one.
#[gpui::test]
fn a_new_vault_forgets_the_one_that_signs_in(cx: &mut TestAppContext) {
    let state = mine_behind_another(cx);
    state.update(cx, |state, cx| {
        state.overlay = Overlay::Connect;
        state.connect_flow = Some(ConnectFlow::Failed("expired".into()));
        state.reconnect_target = Some(sign_in(path("Mine")));
        state.route_sync_status(&path("Mine"), SyncStatus::Connecting);
        state.begin_connect_flow(cx);
        assert!(state.reconnect_target.is_none());
        assert_eq!(status(state, "Mine"), SIGN_IN_NEEDED);
        assert!(matches!(
            state.connect_flow,
            Some(ConnectFlow::PickProvider)
        ));
    });
}

/// Somebody chooses the place for the first copy while another vault comes to
/// the front. The vault says itself that it is being connected, and what came
/// of it is in the dialog only if that is still there for it.
#[gpui::test]
fn a_first_copy_says_so_at_its_own_vault(cx: &mut TestAppContext) {
    for is_offered in [true, false] {
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            if is_offered {
                assert!(state.switch_to_unlocked(&path("Mine"), cx));
                state.overlay = Overlay::Connect;
                state.connect_flow = Some(ConnectFlow::ICloudActions);
            }
            // There is no such folder, and no file behind the vault either.
            state.publish_to_icloud(path("Mine"), "/nowhere/Mine.kdbx".into(), cx);
            assert_eq!(state.connects_for(), Some(&*path("Mine")));
            assert_eq!(state.connect_flow.is_some(), is_offered);
            if is_offered {
                assert!(state.switch_to_unlocked(&path("Other"), cx));
            } else {
                state.overlay = Overlay::AddEntry;
            }
            assert_eq!(status(state, "Mine"), CONNECTING);
            assert_eq!(status(state, "Other"), FAILED);
        });
        cx.run_until_parked();
        state.update(cx, |state, _| {
            assert_eq!(status(state, "Mine"), DISCONNECTED);
            assert_eq!(status(state, "Other"), FAILED);
            assert!(state.connects_for().is_none());
            let said = notice(state);
            let in_the_dialog = match &state.connect_flow {
                Some(ConnectFlow::Failed(why)) => why.clone(),
                _ => String::new(),
            };
            let (here, nowhere) = if is_offered {
                (in_the_dialog, said)
            } else {
                (said, in_the_dialog)
            };
            assert!(here.contains("“Mine” was not copied"), "{here}");
            assert_eq!(nowhere, "");
            let stays = [Overlay::AddEntry, Overlay::Connect][usize::from(is_offered)].clone();
            assert_eq!(state.overlay, stays);
        });
    }
}

/// One that worked closes its own dialog and no editor.
#[gpui::test]
fn a_copy_that_came_about_closes_only_its_dialog(cx: &mut TestAppContext) {
    let steps = [
        (true, Overlay::Connect),
        (true, Overlay::AddEntry),
        (false, Overlay::AddEntry),
    ];
    for (is_shown, overlay) in steps {
        mine_behind_another(cx).update(cx, |state, _| {
            let operation = publish(state, path("Mine"));
            state.overlay = overlay.clone();
            state.connect_flow = is_shown.then(|| ConnectFlow::ICloudTransferring {
                message: String::new(),
                publishes: true,
            });
            let session = state.sync_session_for(&path("Mine")).expect("unlocked");
            let copied = Ok(Some((sign_in(path("Mine")), KeyNumber::default())));
            state.apply_icloud_publish_result(&path("Mine"), session, operation, copied);
            assert_eq!(status(state, "Mine"), "Idle");
            assert_eq!(status(state, "Other"), FAILED);
            let stays = match overlay {
                Overlay::Connect => Overlay::None,
                editor => editor,
            };
            assert_eq!(state.overlay, stays);
            assert!(state.connect_flow.is_none());
        });
    }
}

/// The dialog can be about the vault in front by the time the place is chosen.
/// It stays as it is.
#[gpui::test]
fn a_first_copy_does_not_end_another_connection(cx: &mut TestAppContext) {
    const ANOTHER: &str = "being connected right now";
    let others = [
        (
            ConnectFlow::Authorizing,
            Some(sign_in(path("Other"))),
            ANOTHER,
        ),
        (ConnectFlow::ICloudActions, None, ANOTHER),
        // This vault is what the dialog is about, which is there to see.
        (ConnectFlow::Authorizing, Some(sign_in(path("Mine"))), ""),
    ];
    for (step, target, says) in others {
        mine_behind_another(cx).update(cx, |state, cx| {
            state.overlay = Overlay::Connect;
            state.connect_flow = Some(step.clone());
            state.reconnect_target = target;
            let operation = state.connect_operations.advance();
            state.publish_to_icloud(path("Mine"), "/nowhere/Mine.kdbx".into(), cx);
            assert!(state.connect_operations.is_current(operation));
            let stays = format!("{:?}", Some(step));
            assert_eq!(format!("{:?}", state.connect_flow), stays);
            assert_eq!(status(state, "Mine"), DISCONNECTED);
            let said = notice(state);
            assert!(said.contains(says) && said.is_empty() == says.is_empty());
        });
    }
}

/// The dialogs for the two files stay open for as long as somebody likes. By
/// the time a place comes out of them that cannot be, something else can be
/// under way, and that goes on.
#[gpui::test]
fn a_place_that_cannot_be_ends_no_other_connection(cx: &mut TestAppContext) {
    let drive = tempfile::tempdir().expect("a folder");
    fake_drive::add(drive.path());
    let places = [path("Mine"), drive.path().join("New.kdbx")];
    let others = [
        (
            Overlay::Connect,
            ConnectFlow::Authorizing,
            Some(sign_in(path("Other"))),
        ),
        (
            Overlay::Connect,
            ConnectFlow::ICloudTransferring {
                message: String::new(),
                publishes: true,
            },
            None,
        ),
        (Overlay::None, ConnectFlow::Downloading, None),
    ];
    for place in places {
        for (overlay, step, target) in others.clone() {
            mine_behind_another(cx).update(cx, |state, cx| {
                state.overlay = overlay.clone();
                state.connect_flow = Some(step.clone());
                state.reconnect_target = target;
                let operation = state.connect_operations.advance();
                state.connect_icloud_existing("/nowhere/New.kdbx".into(), place.clone(), cx);
                assert!(state.connect_operations.is_current(operation));
                let stays = format!("{:?}", Some(step));
                assert_eq!(format!("{:?}", state.connect_flow), stays);
                assert_eq!(state.overlay, overlay);
                assert_ne!(notice(state), "", "and it is said");
            });
        }
        // The page that asked for the place says it itself.
        mine_behind_another(cx).update(cx, |state, cx| {
            state.overlay = Overlay::Connect;
            state.connect_flow = Some(ConnectFlow::ICloudActions);
            state.connect_icloud_existing("/nowhere/New.kdbx".into(), place.clone(), cx);
            assert!(matches!(state.connect_flow, Some(ConnectFlow::Failed(_))));
            assert_eq!(notice(state), "");
        });
    }
}

/// The vault was closed while somebody signed in for it. The dialog has
/// nothing more to say.
#[gpui::test]
fn a_new_sign_in_for_a_vault_that_is_gone_closes_the_dialog(cx: &mut TestAppContext) {
    mine_behind_another(cx).update(cx, |state, cx| {
        let gone = sign_in(path("Gone"));
        state.overlay = Overlay::Connect;
        state.connect_flow = Some(ConnectFlow::Authorizing);
        state.reconnect_target = Some(gone.clone());
        state.finish_reconnect(gone, AccessToken::provider_placeholder(), cx);
        assert_eq!(state.overlay, Overlay::None);
        assert!(state.connect_flow.is_none() && state.connects_for().is_none());
    });
}

/// A vault in iCloud Drive gets no copy there, and the dialog of another one
/// does not say so.
#[gpui::test]
fn a_vault_in_icloud_drive_is_told_so_itself(cx: &mut TestAppContext) {
    let drive = tempfile::tempdir().expect("a folder");
    fake_drive::add(drive.path());
    let there = drive.path().join("There.kdbx");
    std::fs::write(&there, "the file").expect("a file");
    let state = mine_behind_another(cx);
    state.update(cx, |state, cx| {
        open(state, there.clone());
        state.overlay = Overlay::Connect;
        state.connect_flow = Some(ConnectFlow::ICloudActions);
        state.publish_to_icloud(there.clone(), "/nowhere/There.kdbx".into(), cx);
        let Some(ConnectFlow::Failed(why)) = &state.connect_flow else {
            panic!("{:?}", state.connect_flow);
        };
        assert!(why.contains("“There” is already in iCloud Drive"), "{why}");
        assert_eq!(notice(state), "");

        state.close_overlay(cx);
        assert!(state.switch_to_unlocked(&path("Other"), cx));
        state.publish_to_icloud(there, "/nowhere/There.kdbx".into(), cx);
        assert!(state.connect_flow.is_none());
        assert!(notice(state).contains("“There” is already in iCloud Drive"));
    });
}

/// Nobody has cancelled a first copy that ends because something else is
/// connected. So it is said.
#[gpui::test]
fn a_connection_that_is_pushed_aside_says_so(cx: &mut TestAppContext) {
    type Begin = fn(&mut AppState, &mut Context<AppState>);
    let others: [Begin; 2] = [
        |state, cx| state.begin_connect_flow(cx),
        |state, cx| {
            state.connect_icloud_existing("/nowhere/New.kdbx".into(), path("New"), cx);
        },
    ];
    for begin in others {
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            publish(state, path("Mine"));
            begin(state, cx);
            assert_eq!(status(state, "Mine"), DISCONNECTED);
            let said = notice(state);
            assert!(said.contains("“Mine” was not connected"), "{said}");
            // A second one pushes nothing aside.
            begin(state, cx);
            assert_eq!(notice(state), "");
        });
        cx.run_until_parked();
    }
}

/// The same for a new sign-in, which is always for the vault in front. Nothing
/// comes of this one, and the vault asks for it again.
#[gpui::test]
fn a_new_sign_in_pushes_a_first_copy_aside(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_new_sign_in_pushes_a_first_copy_aside") {
        return;
    }
    let _server = fake::serve(|_| (400, "{}".into()));
    let mut config = sign_in(path("Other"));
    config.provider = SyncProvider::SharePoint;
    crate::sync::config::save(&config).expect("written down");
    let state = mine_behind_another(cx);
    state.update(cx, |state, cx| {
        publish(state, path("Mine"));
        state.start_sharepoint_reconnect(cx);
        assert_eq!(state.connects_for(), Some(&*path("Other")));
        assert_eq!(status(state, "Mine"), DISCONNECTED);
        assert!(notice(state).contains("“Mine” was not connected"));
    });
    cx.run_until_parked();
    state.update(cx, |state, cx| {
        assert!(matches!(state.connect_flow, Some(ConnectFlow::Failed(_))));
        state.close_overlay(cx);
        assert_eq!(status(state, "Other"), SIGN_IN_NEEDED);
        assert_eq!(status(state, "Mine"), DISCONNECTED);
    });
}

/// A vault comes out of iCloud Drive while somebody writes an entry. It does
/// not take its place, and it is not lost either.
#[gpui::test]
fn a_vault_that_arrives_leaves_an_editor_alone(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_vault_that_arrives_leaves_an_editor_alone",
    ) {
        return;
    }
    let folder = tempfile::tempdir().expect("a folder");
    let drive = folder.path().join("drive");
    std::fs::create_dir(&drive).expect("a folder");
    fake_drive::add(&drive);
    let there = drive.join("New.kdbx");
    let config = ::keepass::config::DatabaseConfig {
        kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    };
    let mut bytes = Vec::new();
    let key = ::keepass::DatabaseKey::new().with_password("pw");
    let database = Database::with_config(config);
    database.save(&mut bytes, key).expect("the vault's bytes");
    std::fs::write(&there, bytes).expect("a file");
    let editors = [
        Overlay::AddEntry,
        Overlay::EditEntry {
            entry_id: "one".into(),
        },
        Overlay::None,
    ];
    for (at, overlay) in editors.into_iter().enumerate() {
        let is_edited = overlay != Overlay::None;
        let copy = folder.path().join(format!("Copy {at}.kdbx"));
        let state = mine_behind_another(cx);
        state.update(cx, |state, cx| {
            state.overlay = overlay.clone();
            state.connect_icloud_existing(there.clone(), copy.clone(), cx);
        });
        cx.run_until_parked();
        assert!(copy.exists(), "it was fetched");
        state.update(cx, |state, _| {
            let said = notice(state);
            assert_eq!(said.contains("is on this Mac now"), is_edited, "{said}");
            assert_eq!(state.is_active_vault(&path("Other")), is_edited);
            assert_eq!(state.overlay, overlay);
            let is_listed = state.recents().iter().any(|recent| recent.path == copy);
            assert_eq!(is_listed, is_edited);
            assert_eq!(state.pending_unlock_path() == Some(copy), !is_edited);
            assert!(state.connect_flow.is_none());
        });
    }
}

/// What was written is what the vault goes on with: the settings as they are
/// on disk by then, and the account that signed in.
#[gpui::test]
fn a_new_sign_in_arrives_in_the_vault(cx: &mut TestAppContext) {
    use crate::sync::{config, tokens};
    let keychain = tokens::fake::empty();
    let _microsoft = fake::serve(|asked| {
        let is_me = asked.url.contains("/me?");
        let me = r#"{"id": "arrives", "mail": "arrives@example.invalid"}"#;
        let file = r#"{"id": "file", "eTag": "e", "name": "vault.kdbx"}"#;
        (200, if is_me { me } else { file }.into())
    });
    let state = cx.new(|_| AppState::default());
    let vault = path("a new sign-in arrives");
    let mut old = sign_in(vault.clone());
    old.provider = SyncProvider::SharePoint;
    old.account_email = "Arrives@example.invalid".into();
    config::save(&old).unwrap();
    let token = AccessToken {
        refresh_token: "new".into(),
        ..AccessToken::provider_placeholder()
    };
    state.update(cx, |state, cx| {
        open(state, vault.clone());
        state.finish_reconnect(old, token, cx);
    });
    cx.run_until_parked();
    let written = config::load(&vault).unwrap().expect("settings");
    assert_eq!(written.account_id, config::AccountId::new("arrives"));
    assert_eq!(written.account_email, "arrives@example.invalid");
    state.read_with(cx, |state, _| {
        let bound = state.sync_binding().expect("it syncs again");
        assert_eq!(bound.config, written);
    });
    assert_eq!(keychain.entries(), [("arrives".into(), "new".into())]);
    crate::sync::service::disconnect(&vault).unwrap();
}

/// One sign-in is enough for all vaults of an account, wherever they are. One of
/// another account still asks for its own, and one that syncs is left alone.
#[gpui::test]
fn a_new_sign_in_is_good_for_every_vault_of_the_account(cx: &mut TestAppContext) {
    use crate::sync::{config, tokens};
    tokens::fake::empty().put("one-for-all", "new");
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = asked.clone();
    let _microsoft = fake::serve(move |asked| {
        let address = asked.url.split('?').next().unwrap();
        if address.ends_with("/token") {
            assert!(asked.body.contains("refresh_token=new"), "the new one");
            let token = r#"{"access_token": "a", "refresh_token": "new", "expires_in": 3600}"#;
            return (200, token.into());
        }
        let file = address.split("/items/").nth(1).expect("a file");
        let file = file.trim_end_matches("/content").to_owned();
        log.borrow_mut().push(file.clone());
        (
            200,
            format!(r#"{{"id": "{file}", "eTag": "same", "name": "v.kdbx"}}"#),
        )
    });
    let folder = tempfile::tempdir().expect("a folder");
    let vault = |name: &str| folder.path().join(format!("{name}.kdbx"));
    let settings = |name: &str, account| {
        let settings = SyncConfig {
            provider: SyncProvider::SharePoint,
            account_id: config::AccountId::new(account),
            account_email: "one@for-all.invalid".into(),
            drive_id: "drive".into(),
            item_id: name.into(),
            // Nothing is new, here or there.
            last_etag: "same".into(),
            uploaded_local_revision: Some(AppState::make_file_for_test(&vault(name))),
            remote_bookmark: None,
            ..sign_in(vault(name))
        };
        config::save(&settings).unwrap();
        settings
    };
    let mine = settings("mine", "one-for-all");
    // Of the same account, and not open.
    settings("closed", "one-for-all");
    let needed = || SyncStatus::Reconnect { detail: None };
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        for (name, account, status, is_bound) in [
            ("mine", "one-for-all", needed(), false),
            // Its sign-in ran out while it was open, and before that.
            ("was bound", "one-for-all", needed(), true),
            ("never bound", "one-for-all", needed(), false),
            ("syncs", "one-for-all", SyncStatus::Idle, true),
            ("another", "not-this-one", needed(), true),
        ] {
            let config = match name {
                "mine" => mine.clone(),
                _ => settings(name, account),
            };
            state.open_file_for_test(&vault(name));
            state.sync = is_bound.then(|| SyncBinding {
                config,
                access_token: AccessToken {
                    expires_at: std::time::SystemTime::UNIX_EPOCH,
                    ..AccessToken::provider_placeholder()
                },
            });
            state.sync_status = status;
        }
        assert!(state.is_active_vault(&vault("another")));
        let token = AccessToken::provider_placeholder();
        state.signed_in_again(mine, token, cx);
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        let has_synced = |name| {
            let status = state.sync_status_for(&vault(name));
            matches!(status, Some(SyncStatus::Synced { .. }))
        };
        let status = |name| format!("{:?}", state.sync_status_for(&vault(name)).unwrap());
        for name in ["mine", "was bound", "never bound"] {
            assert!(has_synced(name), "{name}: {}", status(name));
        }
        assert_eq!(status("syncs"), "Idle");
        assert_eq!(status("another"), SIGN_IN_NEEDED);
        assert!(state.sync_status_for(&vault("closed")).is_none());
        assert!(state.is_active_vault(&vault("another")), "still in front");
    });
    let mut asked = asked.take();
    asked.sort_unstable();
    asked.dedup();
    assert_eq!(asked, ["mine", "never%20bound", "was%20bound"]);
}

/// Somebody disconnects the vault while the new sign-in is being stored. It
/// does not come back to life here.
#[gpui::test]
fn a_new_sign_in_leaves_a_vault_alone_that_is_disconnected(cx: &mut TestAppContext) {
    let state = mine_behind_another(cx);
    state.update(cx, |state, cx| {
        assert!(!state.unbind(&path("Mine")));
        let token = AccessToken::provider_placeholder();
        state.signed_in_again(sign_in(path("Mine")), token, cx);
        assert!(!state.has_sync_binding_for(&path("Mine")));
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert_eq!(status(state, "Mine"), DISCONNECTED);
        assert_eq!(status(state, "Other"), FAILED);
    });
}
