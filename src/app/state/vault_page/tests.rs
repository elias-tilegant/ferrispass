use std::fs;

use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};

use super::*;
use crate::keepass::KeePassRepository;
use crate::sync::auth::AuthError;
use crate::sync::config::local_revision;
use crate::sync::http::NetworkErrorKind;
use crate::ui::windows::panel::tests::run_in_own_home;

const PASSWORD: &str = "SENTINEL-MASTER";

/// An unlocked vault with a file of its own.
fn unlocked(folder: &Path, cx: &mut TestAppContext) -> (Entity<AppState>, PathBuf) {
    let database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let mut bytes = Vec::new();
    let key = DatabaseKey::new().with_password(PASSWORD);
    database.save(&mut bytes, key).expect("its bytes");
    let path = folder.join("personal.kdbx");
    fs::write(&path, bytes).expect("the file");
    let document = KeePassRepository::open_with_password(&path, PASSWORD).expect("it opens");
    let store = Arc::new(NoopBiometricStore);
    let state = cx.new(|_| AppState::with_biometric(store, BiometricRegistry::new()));
    state.update(cx, |state, _| state.open_for_test(path.clone(), document));
    (state, path)
}

fn binding(path: &Path, sent: Option<String>) -> SyncBinding {
    let mut config = SyncConfig::new_icloud(
        path.into(),
        path.into(),
        "not a bookmark".into(),
        "etag".into(),
    );
    config.uploaded_local_revision = sent;
    SyncBinding {
        config,
        access_token: AccessToken::provider_placeholder(),
    }
}

#[gpui::test]
fn the_page_knows_what_is_true_of_an_unlocked_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_page_knows_what_is_true_of_an_unlocked_vault",
    ) {
        return;
    }
    let folder = tempfile::tempdir().expect("a folder");
    let (state, path) = unlocked(folder.path(), cx);
    let page = |cx: &TestAppContext| state.read_with(cx, |state, _| state.open_vault(&path));

    let open = page(cx).expect("it is unlocked");
    assert!(open.has_password && open.key_file.is_none() && open.sync.is_none());
    assert_eq!(open.icons, Some(FaviconDownloadStatus::Idle));
    state.read_with(cx, |state, _| {
        assert_eq!(state.open_vault(Path::new("/nowhere/other.kdbx")), None);
    });

    // The settings alone, before anything has come of them.
    let sent = local_revision(&fs::read(&path).expect("the file"));
    let bound = binding(&path, Some(sent));
    crate::sync::config::save(&bound.config).expect("they are written");
    let sync = |cx: &TestAppContext| page(cx).expect("unlocked").sync.expect("it syncs");
    assert_eq!(sync(cx).stage, SyncStage::Ready);
    assert_eq!(
        sync(cx).place,
        Some((SyncProvider::ICloudDrive, String::new()))
    );
    assert!(!sync(cx).ahead);
    // Unreadable ones are a sync all the same, with a place nobody knows.
    let settings = crate::sync::config::config_path_for(&path).unwrap();
    fs::write(&settings, "damaged").unwrap();
    assert_eq!(sync(cx).place, None);
    fs::remove_file(&settings).unwrap();

    // Behind another vault everything but the icons is the same.
    state.update(cx, |state, _| {
        state.sync = Some(bound);
        state.sync_status = SyncStatus::Idle;
    });
    let in_front = page(cx).expect("unlocked");
    state.update(cx, |state, _| state.park_active());
    let behind = page(cx).expect("still unlocked");
    assert_eq!(behind.icons, None);
    assert_eq!(
        behind,
        OpenVault {
            icons: None,
            ..in_front
        }
    );
}

/// "Your latest changes are on this Mac only" is said only if somebody can
/// know it.
#[gpui::test]
fn a_file_that_was_not_sent_like_this_is_ahead(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (state, path) = unlocked(folder.path(), cx);
    let the_file = local_revision(&fs::read(&path).expect("the file"));
    let another = local_revision(b"an earlier one");
    for (sent, ahead) in [
        (Some(the_file), false),
        (Some(another), true),
        (None, false),
    ] {
        state.update(cx, |state, _| {
            state.sync = Some(binding(&path, sent.clone()));
            let sync = state.open_vault(&path).expect("unlocked").sync;
            assert_eq!(sync.expect("it syncs").ahead, ahead, "{sent:?}");
        });
    }
}

#[gpui::test]
fn why_it_failed_lasts_as_long_as_the_failure(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (state, path) = unlocked(folder.path(), cx);
    let status = |status: u16| {
        let body = String::new();
        ServiceError::Graph(GraphError::Status { status, body })
    };
    let network = |kind| {
        let detail = String::new();
        ServiceError::Graph(GraphError::Network { kind, detail })
    };
    state.update(cx, |state, cx| {
        state.sync = Some(binding(&path, None));
        let session = state.sync_session_for(&path).expect("unlocked");
        let stage = |state: &AppState| {
            let open = state.open_vault(&path).expect("unlocked");
            open.sync.expect("it syncs").stage
        };
        let cases = [
            (network(NetworkErrorKind::Connect), SyncFailure::Offline),
            (network(NetworkErrorKind::Timeout), SyncFailure::Offline),
            (network(NetworkErrorKind::Other), SyncFailure::Other),
            (status(404), SyncFailure::FileGone),
            (status(500), SyncFailure::Other),
            (ICloudError::Missing.into(), SyncFailure::FileGone),
            (ICloudError::NotICloud.into(), SyncFailure::Other),
        ];
        for (error, expected) in cases {
            let said = format!("{error:?}");
            let failed = state.note_sync_failure(&path, error);
            state.apply_sync_status(&path, failed, cx);
            assert_eq!(stage(state), SyncStage::Failed(expected), "{said}");
        }
        // The next one that fails for a reason of its own does not inherit.
        let gone = state.note_sync_failure(&path, status(404));
        state.apply_sync_status(&path, gone, cx);
        state.apply_sync_status(&path, SyncStatus::Syncing, cx);
        assert_eq!(stage(state), SyncStage::Running);
        state.apply_sync_status(&path, SyncStatus::Failed("Merge blocked".into()), cx);
        assert_eq!(stage(state), SyncStage::Failed(SyncFailure::Other));

        // A sign-in that is over is no failure but something to do.
        let over = ServiceError::Auth(AuthError::InvalidGrant(None));
        let over = state.note_sync_failure(&path, over);
        state.apply_sync_status(&path, over, cx);
        assert_eq!(stage(state), SyncStage::SignInNeeded);

        // Put off, a decision between two versions is still that decision.
        state.put_off_conflict_for_test(&path, cx);
        assert_eq!(stage(state), SyncStage::Conflict);

        // Without a binding, for a sign-in that could not be restored.
        state.sync = None;
        let offline = network(NetworkErrorKind::Connect);
        state.apply_sync_binding_restore(&path, session, Err(offline));
        assert_eq!(state.sync_failures.get(&path), Some(&SyncFailure::Offline));
    });
}
