use std::fs;
use std::io::{Error, ErrorKind};

use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::DatabaseOpenError;

use super::*;
use crate::keepass::KeePassRepository;
use crate::keepass::limits::{Argon2Variant, KdfConfirmationRequired};
use crate::ui::windows::panel::tests::run_in_own_home;

const HEAVY: KdfCost = KdfCost {
    variant: Argon2Variant::Argon2id,
    memory: 256 * 1024 * 1024,
    iterations: 160,
    parallelism: 4,
};

struct Bench {
    folder: tempfile::TempDir,
    state: Entity<AppState>,
}

fn bench(cx: &mut TestAppContext) -> Bench {
    Bench {
        folder: tempfile::tempdir().expect("a folder"),
        state: cx.new(|_| AppState::default()),
    }
}

impl Bench {
    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Unlocked and in front, with a sync that has something to send. Its
    /// bookmark is none, so a sync fails before it reaches anything.
    fn open(&self, name: &str, cx: &mut TestAppContext) {
        let path = self.path(name);
        let database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let mut bytes = Vec::new();
        let key = DatabaseKey::new().with_password("pw");
        database.save(&mut bytes, key).expect("its bytes");
        fs::write(&path, bytes).expect("the file");
        let document = KeePassRepository::open_with_password(&path, "pw").expect("it opens");
        let config = SyncConfig::new_icloud(
            path.clone(),
            "/nowhere/copy.kdbx".into(),
            "not a bookmark".into(),
            "what was sent before".into(),
        );
        self.state.update(cx, |state, _| {
            state.park_active();
            state.open_for_test(path, document);
            state.sync = Some(SyncBinding {
                config,
                access_token: AccessToken::provider_placeholder(),
            });
            state.sync_status = SyncStatus::Idle;
        });
    }

    /// A check in the background that found a copy with this cost.
    fn ask(&self, name: &str, ours: Database, cx: &mut TestAppContext) {
        let path = self.path(name);
        let too_long = Error::new(ErrorKind::InvalidData, KdfConfirmationRequired(HEAVY));
        self.state.update(cx, |state, cx| {
            let session = state.sync_session_for(&path).expect("unlocked");
            let generation = state.document_generation_for_session(&path, session.vault);
            state.continue_remote_conflict_for(
                &path,
                session,
                Err(DatabaseOpenError::Io(too_long)),
                ours,
                generation.expect("unlocked"),
                "etag-1".into(),
                false,
                cx,
            );
        });
    }

    fn question(&self, name: &str, cx: &TestAppContext) -> Option<SyncQuestion> {
        self.state
            .read_with(cx, |state, _| state.sync_question(&self.path(name)))
    }

    /// Whether a sync was tried, which is as far as it gets here.
    fn tried(&self, name: &str, cx: &TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            match state.sync_status_for(&self.path(name)).expect("unlocked") {
                SyncStatus::Failed(error) => {
                    assert!(error.contains("bookmark"), "{error}");
                    true
                }
                SyncStatus::Question { .. } | SyncStatus::Idle => false,
                status => panic!("{status:?}"),
            }
        })
    }

    fn tick(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| state.auto_sync_all(cx));
        cx.run_until_parked();
    }

    fn save(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| state.save_async(cx));
        cx.run_until_parked();
    }
}

fn cost(here: Option<KdfCost>, put_off: bool) -> Option<SyncQuestion> {
    Some(SyncQuestion::Cost {
        here,
        there: HEAVY,
        put_off,
    })
}

#[gpui::test]
fn a_cost_nobody_allowed_is_a_question_with_the_numbers_of_both(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.open("one.kdbx", cx);
    let ours = Database::new();
    let here = KdfCost::of(&ours.config.kdf_config);
    assert!(here.is_some());
    app.ask("one.kdbx", ours, cx);
    assert_eq!(app.question("one.kdbx", cx), cost(here, false));
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.sync_activity(), SyncActivity::Waiting);
        let revision = state.questioned_revision(&app.path("one.kdbx"));
        assert_eq!(revision, Some("etag-1"));
        assert_eq!(state.remote_kdf_confirmation_for_active(), Some(HEAVY));
    });
    // The older settings have no such numbers.
    let mut older = Database::new();
    older.config.kdf_config = KdfConfig::Aes { rounds: 1_000 };
    app.ask("one.kdbx", older, cx);
    assert_eq!(app.question("one.kdbx", cx), cost(None, false));
}

/// Nothing is sent before somebody has answered, neither with a save nor by
/// the background, although this Mac has something the copy lacks.
#[gpui::test]
fn the_sync_rests_while_a_question_stands(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.open("one.kdbx", cx);
    let one = app.path("one.kdbx");
    for act in [Bench::tick, Bench::save] {
        app.state.update(cx, |state, _| {
            state.route_sync_status(&one, SyncStatus::Idle)
        });
        act(&app, cx);
        assert!(app.tried("one.kdbx", cx), "without a question it is sent");
        app.ask("one.kdbx", Database::new(), cx);
        act(&app, cx);
        assert!(app.question("one.kdbx", cx).is_some());
    }
    // Also behind another vault.
    app.open("two.kdbx", cx);
    app.tick(cx);
    assert!(app.question("one.kdbx", cx).is_some());
    assert!(app.tried("two.kdbx", cx));
    // Whoever asks for it gets another try.
    app.state
        .update(cx, |state, cx| state.sync_now_for_path(&one, cx));
    cx.run_until_parked();
    assert!(app.tried("one.kdbx", cx));
}

#[gpui::test]
fn who_leaves_the_question_can_still_answer_it(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "who_leaves_the_question_can_still_answer_it",
    ) {
        return;
    }
    let app = bench(cx);
    app.open("one.kdbx", cx);
    let one = app.path("one.kdbx");
    let allowed = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let settings = SettingsStore::handle(cx);
            settings.read(cx).get().confirmed_kdf_costs.clone()
        })
    };
    // Without a question there is nothing to answer.
    app.state
        .update(cx, |state, cx| state.accept_cost(&one, cx));
    assert!(allowed(cx).is_empty());

    app.ask("one.kdbx", Database::new(), cx);
    // Behind another vault, whose page is not shown either.
    app.open("two.kdbx", cx);
    app.state
        .update(cx, |state, cx| state.put_off_cost(&one, cx));
    cx.run_until_parked();
    let here = KdfCost::of(&Database::new().config.kdf_config);
    assert_eq!(app.question("one.kdbx", cx), cost(here, true));
    assert!(allowed(cx).is_empty());
    app.state.update(cx, |state, _| {
        assert!(state.unpark(&one) || state.is_active_vault(&one));
        // The old window asks once.
        assert!(state.remote_kdf_confirmation_for_active().is_none());
    });

    for _ in 0..2 {
        app.state
            .update(cx, |state, cx| state.accept_cost(&one, cx));
        cx.run_until_parked();
        assert_eq!(allowed(cx), [HEAVY]);
        assert!(app.tried("one.kdbx", cx));
        app.ask("one.kdbx", Database::new(), cx);
    }
}
