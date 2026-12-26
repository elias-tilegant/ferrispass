use std::fs;

use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};

use super::*;
use crate::app::differences::made_up::MadeUp;
use crate::keepass::KeePassRepository;
use crate::sync::auth::AuthError;
use crate::sync::config::local_revision;
use crate::sync::http::NetworkErrorKind;
use crate::ui::vm::main::tests::differences::two_passwords;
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
    let page = |cx: &TestAppContext| state.read_with(cx, |state, _| state.unlocked_vault(&path));

    let open = page(cx).expect("it is unlocked");
    assert!(open.has_password && open.key_file.is_none() && open.sync.is_none());
    assert_eq!(open.icons, VaultIcons::default());
    state.read_with(cx, |state, _| {
        assert_eq!(state.unlocked_vault(Path::new("/nowhere/other.kdbx")), None);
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
    assert_eq!(sync(cx).stage, SyncStage::Ready);
    // Whoever only looks at them does not wait for somebody who writes them.
    let before = crate::sync::lock::holds();
    assert_eq!(sync(cx).place, None);
    assert_eq!(crate::sync::lock::holds(), before);
    fs::remove_file(&settings).unwrap();

    // Behind another vault everything is the same.
    state.update(cx, |state, _| {
        state.sync = Some(bound);
        state.sync_status = SyncStatus::Idle;
    });
    let in_front = page(cx).expect("unlocked");
    state.update(cx, |state, _| state.park_active());
    assert_eq!(page(cx).expect("still unlocked"), in_front);
}

/// The icons that are missing are those a download would ask for, and how it
/// went is said about the vault it was for.
#[gpui::test]
fn the_icons_belong_to_one_vault(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (state, path) = unlocked(folder.path(), cx);
    state.update(cx, |state, _| {
        for url in ["https://example.invalid/login", "", "in the drawer"] {
            let document = state.document_for_test();
            let group = document.snapshot().root.id.clone();
            let draft = crate::keepass::EntryDraft {
                title: "A site".into(),
                url: url.into(),
                ..Default::default()
            };
            document.create_entry(&group, &draft).expect("an entry");
        }
        let icons =
            |state: &AppState, path: &Path| state.unlocked_vault(path).expect("unlocked").icons;
        assert_eq!(icons(state, &path).missing, 1);

        let session = state.vault_session_id_for(&path);
        let running = FaviconDownloadStatus::Running {
            done: 0,
            total: 1,
            succeeded: 0,
        };
        state.favicon_status = running.clone();
        state.favicon_session = session;
        state.park_active();
        let database = Database::new();
        let snapshot = crate::keepass::repository::snapshot_from_database(&database);
        let other = path.with_file_name("other.kdbx");
        let document = VaultDocument::new(database, snapshot, PASSWORD.into(), None);
        state.open_for_test(other.clone(), document);
        let own = icons(state, &path);
        assert_eq!((own.download, own.others_run), (running, false));
        let others = icons(state, &other);
        assert_eq!(others.download, FaviconDownloadStatus::Idle);
        assert!(others.others_run, "there is one at a time");
        state.favicon_status = FaviconDownloadStatus::Finished {
            succeeded: 1,
            total: 1,
            unanswered: 0,
        };
        assert_eq!(icons(state, &other), VaultIcons::default());
    });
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
            let sync = state.unlocked_vault(&path).expect("unlocked").sync;
            assert_eq!(sync.expect("it syncs").ahead, ahead, "{sent:?}");
        });
    }
}

/// What Microsoft answers decides, and which of the two it was asked: to change
/// the file or to read it. The answers are those of its lists of errors.
#[test]
fn the_reason_is_in_the_answer() {
    use crate::sync::service::{download_remote, refresh_check, upload_after_save};
    use SyncFailure::{FileGone, MayNotChange, NoAccess, NoRoom, Other};
    let mut config = binding(Path::new("/v.kdbx"), None).config;
    config.provider = SyncProvider::SharePoint;
    config.drive_id = "drive".into();
    config.item_id = "item".into();
    let token = AccessToken::provider_placeholder();
    let error = |codes: [&str; 2]| {
        let [code, inner] = codes;
        let inner = serde_json::json!({"code": inner});
        serde_json::json!({"error": {"code": code, "message": "", "innerError": inner}}).to_string()
    };
    // The answer, then why it could not be sent, and why it could not be read.
    let cases = [
        (403, error(["accessDenied", ""]), MayNotChange, NoAccess),
        (
            403,
            error(["accessDenied", "accessRestricted"]),
            MayNotChange,
            NoAccess,
        ),
        (403, error(["accessRestricted", ""]), MayNotChange, NoAccess),
        (507, error(["quotaLimitReached", ""]), NoRoom, NoRoom),
        (507, String::new(), NoRoom, NoRoom),
        (400, error(["quotaLimitReached", ""]), NoRoom, NoRoom),
        (
            403,
            error(["accessDenied", "quotaLimitReached"]),
            NoRoom,
            NoRoom,
        ),
        // They say nothing about the account.
        (
            403,
            error(["accessDenied", "serviceReadOnly"]),
            Other,
            Other,
        ),
        // A permission would not help.
        (
            403,
            error(["accessDenied", "malwareDetected"]),
            Other,
            Other,
        ),
        (
            403,
            error(["accessDenied", "newInTheService"]),
            Other,
            Other,
        ),
        (403, error(["notAllowed", ""]), Other, Other),
        (403, error(["insufficient_claims", ""]), Other, Other),
        (403, String::new(), Other, Other),
        (401, error(["accessDenied", ""]), Other, Other),
        (423, error(["resourceLocked", ""]), Other, Other),
        (404, error(["itemNotFound", ""]), FileGone, FileGone),
    ];
    for (status, body, sent, read) in cases {
        let answer = body.clone();
        let _server = crate::sync::http::fake::serve(move |_| (status, answer.clone()));
        let bytes = Arc::new(b"ours".to_vec());
        let why = |error: ServiceError| SyncFailure::of(&error);
        let upload = upload_after_save(&config, &token, &bytes).map(drop);
        assert_eq!(upload.map_err(why), Err(sent), "{status} {body}");
        let look = refresh_check(&config, &token).map(drop);
        assert_eq!(look.map_err(why), Err(read), "{status} {body}");
        let download = download_remote(&config, &token).map(drop);
        assert_eq!(download.map_err(why), Err(read), "{status} {body}");
    }
}

#[gpui::test]
fn why_it_failed_lasts_as_long_as_the_failure(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let (state, path) = unlocked(folder.path(), cx);
    let status = |status: u16| ServiceError::Graph(GraphError::Status { status, code: None });
    let network = |kind| {
        let detail = String::new();
        ServiceError::Graph(GraphError::Network { kind, detail })
    };
    state.update(cx, |state, cx| {
        state.sync = Some(binding(&path, None));
        let session = state.sync_session_for(&path).expect("unlocked");
        let stage = |state: &AppState| {
            let open = state.unlocked_vault(&path).expect("unlocked");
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
            (
                GraphError::VaultTooLarge.into(),
                SyncFailure::CopyUnreadable,
            ),
            (
                GraphError::Throttled { retry_after: None }.into(),
                SyncFailure::Paused,
            ),
        ];
        for (error, expected) in cases {
            let said = format!("{error:?}");
            // The error itself is there only while nothing else names it.
            let quote = (expected == SyncFailure::Other).then(|| error.to_quote());
            let failed = state.note_sync_failure(&path, error);
            state.apply_sync_status(&path, failed, cx);
            assert_eq!(stage(state), SyncStage::Failed(expected), "{said}");
            let open = state.unlocked_vault(&path).expect("unlocked");
            assert_eq!(open.sync.expect("it syncs").exactly, quote, "{said}");
        }
        // The next one that fails for a reason of its own does not inherit.
        let gone = state.note_sync_failure(&path, status(404));
        state.apply_sync_status(&path, gone, cx);
        state.apply_sync_status(&path, SyncStatus::Syncing, cx);
        assert_eq!(stage(state), SyncStage::Running);
        state.apply_sync_status(&path, SyncStatus::Failed(SyncFailure::Other.into()), cx);
        assert_eq!(stage(state), SyncStage::Failed(SyncFailure::Other));

        // A sign-in that is over is no failure but something to do.
        let over = ServiceError::Auth(AuthError::InvalidGrant(None));
        let over = state.note_sync_failure(&path, over);
        state.apply_sync_status(&path, over, cx);
        assert_eq!(stage(state), SyncStage::SignInNeeded);

        // Without a binding, for a sign-in that could not be restored.
        state.sync = None;
        let offline = network(NetworkErrorKind::Connect);
        state.apply_sync_binding_restore(&path, session, Err(offline));
        let offline = SyncFailure::Offline;
        assert!(matches!(&state.sync_status, SyncStatus::Failed(it) if it.why == offline));
    });
}

/// A sync that waits goes on by itself with the next save. One that waits for
/// an answer in the main window does not, and the page has to say so. But a try
/// that failed says why: that is what somebody has to do something about.
#[gpui::test]
fn a_sync_that_waits_for_an_answer_is_a_decision(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_sync_that_waits_for_an_answer_is_a_decision",
    ) {
        return;
    }
    let folder = tempfile::tempdir().expect("a folder");
    let (state, path) = unlocked(folder.path(), cx);
    state.update(cx, |state, cx| {
        state.sync = Some(binding(&path, None));
        let stage = |state: &AppState| {
            let open = state.unlocked_vault(&path).expect("unlocked");
            open.sync.expect("it syncs").stage
        };
        state.apply_sync_status(&path, SyncStatus::Waiting, cx);
        assert_eq!(stage(state), SyncStage::Waiting);
        let vault = OpenVaultId(state.active_vault_session_id.expect("an open vault"));
        state.make_up(vault, MadeUp::new(vec![two_passwords()]));
        assert_eq!(stage(state), SyncStage::Conflict);
        state.apply_sync_status(&path, SyncStatus::Failed(SyncFailure::Offline.into()), cx);
        assert_eq!(stage(state), SyncStage::Failed(SyncFailure::Offline));
    });
}
