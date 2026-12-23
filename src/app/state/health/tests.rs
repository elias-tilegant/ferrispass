use super::*;
use crate::keepass::repository::snapshot_from_database;
use gpui::{Entity, TestAppContext};
use keepass::db::fields;

fn database(entries: &[(&str, &str)]) -> Database {
    let mut database = Database::new();
    let mut root = database.root_mut();
    for (title, password) in entries {
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, *title);
        entry.set_unprotected(fields::USERNAME, "me");
        entry.set_protected(fields::PASSWORD, *password);
    }
    database
}

/// A path of its own for each test: the notes on this Mac go by it.
fn vault(name: &str) -> PathBuf {
    PathBuf::from(format!("/tmp/ferrispass-health/{name}.kdbx"))
}

/// What the tests of the view models need as well.
impl AppState {
    /// Opens a vault in front and sets the one before it aside.
    pub(crate) fn open_in_front_for_test(
        &mut self,
        path: &Path,
        database: Database,
    ) -> OpenVaultId {
        self.park_active();
        let snapshot = snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, "pw".into(), None);
        self.open_for_test(path.to_path_buf(), document);
        OpenVaultId(self.active_vault_session_id.expect("a session"))
    }

    /// Estimates `at_most` of the passwords that wait for it, at once.
    pub(crate) fn estimate_for_test(&mut self, at_most: usize) {
        let mut left = at_most;
        while left > 0 {
            let mut batch = self.next_to_estimate(&mut Vec::new());
            if batch.is_empty() {
                break;
            }
            batch.truncate(left);
            left -= batch.len();
            let done = estimate_all(batch, &AtomicBool::new(false));
            self.keep_estimates(done);
        }
        self.health.changes += 1;
    }

    /// Makes the vault at `path` one that comes from SharePoint.
    pub(crate) fn share_for_test(path: &Path) {
        sync_config::save_unlocked(&config(path, SyncProvider::SharePoint)).expect("saved");
    }

    pub(crate) fn lock_for_test(&mut self) {
        self.lock_vault_now();
    }

    /// The last save of a vault failed.
    pub(crate) fn fail_save_for_test(&mut self, vault: OpenVaultId) {
        self.mark_vault_session_unpersisted(vault.0);
    }
}

fn open(state: &mut AppState, path: &Path, entries: &[(&str, &str)]) -> OpenVaultId {
    state.open_in_front_for_test(path, database(entries))
}

fn config(path: &Path, provider: SyncProvider) -> SyncConfig {
    SyncConfig {
        schema_version: 2,
        provider,
        account_email: "someone@example.com".into(),
        site_id: "site".into(),
        drive_id: "drive".into(),
        item_id: "item".into(),
        last_etag: "etag".into(),
        local_path: path.to_path_buf(),
        remote_url: "https://example.invalid/team.kdbx".into(),
        authenticated_at: None,
        remote_bookmark: None,
        uploaded_local_revision: None,
    }
}

fn connect(state: &mut AppState, path: &Path, provider: SyncProvider) {
    state.sync = Some(SyncBinding {
        config: config(path, provider),
        access_token: AccessToken {
            access_token: "token".into(),
            refresh_token: "refresh".into(),
            expires_at: SystemTime::now(),
        },
    });
}

fn key(state: &AppState, title: &str) -> EntryInVault {
    let health = state.vault_health().expect("a vault");
    let at = (0..health.entries.len()).find(|at| health.entry(*at).title == title);
    health.key(at.expect("the entry"))
}

fn titles(state: &AppState, which: fn(&EntryToCheck<'_>) -> bool) -> Vec<String> {
    let health = state.vault_health().expect("a vault");
    let entries = health.entries.iter().filter(|entry| which(entry));
    entries
        .map(|entry| entry.held.entry.title.clone())
        .collect()
}

fn pending(state: &AppState) -> Vec<String> {
    titles(state, |entry| entry.estimate == Estimate::Pending)
}

fn estimated(cx: &mut TestAppContext, entries: &[(&str, &str)], name: &str) -> Entity<AppState> {
    let state = cx.new(|_| {
        let mut state = AppState::default();
        open(&mut state, &vault(name), entries);
        state
    });
    state.update(cx, |state, cx| state.check_passwords(cx));
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert!(!state.is_checking_passwords());
        assert_eq!(pending(state), [""; 0]);
    });
    state
}

#[test]
fn every_open_vault_is_checked_and_a_locked_one_is_named() {
    let mut state = AppState::default();
    assert!(state.vault_health().is_none(), "nothing is open");
    let behind = open(&mut state, &vault("behind"), &[("One", "the same")]);
    let shown = open(&mut state, &vault("shown"), &[("Two", "the same")]);
    for path in [vault("shown"), vault("behind"), vault("closed")] {
        recents::push_front_in(&mut state.recents, path, 8);
    }
    let health = state.vault_health().expect("open vaults");
    let vaults: Vec<_> = health
        .vaults
        .iter()
        .map(|one| (one.id, one.shown))
        .collect();
    assert_eq!(vaults, [(shown, true), (behind, false)]);
    assert_eq!(health.locked, [vault("closed")]);
    let found = health.findings(&Utc::now());
    let places: Vec<_> = found
        .shown
        .iter()
        .map(|one| health.key(one.at).vault)
        .collect();
    assert_eq!(places, [behind, shown], "one password in two vaults");
    assert_eq!(health.find(&health.key(1)), Some(1));
}

/// Its documents wait for their last save. Nobody may read them.
#[test]
fn a_vault_behind_the_lock_is_not_open() {
    let mut state = AppState::default();
    let id = open(&mut state, &vault("quarantine"), &[("One", "a")]);
    state.mark_vault_session_unpersisted(id.0);
    state.quarantine_sessions_for_deferred_lock();
    assert!(state.vault_health().is_none());
    assert!(state.vault_passwords(id).is_none());
    assert!(state.file_state(id).is_none());
    assert!(state.shared_vaults().is_empty());
}

#[gpui::test]
fn only_what_changed_is_estimated_again(cx: &mut TestAppContext) {
    let entries: Vec<(String, String)> = (0..40)
        .map(|at| (format!("Entry {at}"), format!("password{at}")))
        .collect();
    let entries: Vec<(&str, &str)> = entries.iter().map(|(a, b)| (&**a, &**b)).collect();
    let state = estimated(cx, &entries, "again");
    state.update(cx, |state, cx| {
        let before = state.health_stamp();
        state.check_passwords(cx);
        assert!(!state.is_checking_passwords(), "there is nothing to do");
        assert!(state.health_stamp() == before);
        let changed = key(state, "Entry 7");
        let document = state.document_for_test();
        let change = |draft: &mut EntryDraft| draft.password = "kGx7#pQ!v2Lm9Rt".to_string().into();
        document.change_entry(&changed.id, change).expect("changed");
        assert_eq!(pending(state), ["Entry 7"]);
        state.check_passwords(cx);
        assert!(state.is_checking_passwords());
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        let strong = titles(state, |entry| {
            entry.estimate == Estimate::Done(Strength::Strong)
        });
        assert_eq!(strong, ["Entry 7"]);
    });
}

/// What comes up during a run is part of it.
#[gpui::test]
fn a_run_ends_only_when_nothing_is_left(cx: &mut TestAppContext) {
    let state = cx.new(|_| {
        let mut state = AppState::default();
        open(&mut state, &vault("first"), &[("One", "one"), ("None", "")]);
        state
    });
    state.update(cx, |state, cx| {
        state.check_passwords(cx);
        open(state, &vault("second"), &[("Two", "two")]);
        state.check_passwords(cx);
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert_eq!(pending(state), [""; 0]);
        assert_eq!(
            titles(state, |entry| entry.estimate == Estimate::None),
            ["None"]
        );
    });
}

#[gpui::test]
fn a_lock_ends_the_run_and_forgets_every_estimate(cx: &mut TestAppContext) {
    type Lock = fn(&mut AppState);
    let locks: [Lock; 2] = [AppState::lock_vault_now, |state| {
        let session = state.active_vault_session_id.expect("a session");
        state.mark_vault_session_unpersisted(session);
        state.quarantine_sessions_for_deferred_lock();
    }];
    for lock in locks {
        let state = estimated(cx, &[("One", "one"), ("Two", "two")], "lock");
        let stop = state.update(cx, |state, cx| {
            open(state, &vault("lock-too"), &[("Three", "three")]);
            state.check_passwords(cx);
            let run = state.health.run.as_ref().expect("a run");
            let stop = Arc::clone(&run.stop);
            assert!(!stop.load(Ordering::Relaxed));
            lock(state);
            assert!(state.health.estimates.is_empty());
            assert!(!state.is_checking_passwords());
            stop
        });
        assert!(stop.load(Ordering::Relaxed), "the run was told to stop");
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert!(state.health.estimates.is_empty(), "nothing comes in late");
        });
    }
}

/// Also when the answer is on its way already.
#[test]
fn an_answer_for_a_closed_vault_is_dropped() {
    let mut state = AppState::default();
    open(
        &mut state,
        &vault("late"),
        &[("One", "one"), ("Two", "two")],
    );
    let batch = state.next_to_estimate(&mut Vec::new());
    assert_eq!(batch.len(), 2);
    let done = estimate_all(batch, &AtomicBool::new(false));
    assert_eq!(done.len(), 2);
    state.lock_vault_now();
    state.keep_estimates(done);
    assert!(state.health.estimates.is_empty());
}

#[test]
fn a_run_that_was_stopped_estimates_nothing_more() {
    let mut state = AppState::default();
    open(
        &mut state,
        &vault("stop"),
        &[("One", "one"), ("Two", "two")],
    );
    let batch = state.next_to_estimate(&mut Vec::new());
    assert!(estimate_all(batch, &AtomicBool::new(true)).is_empty());
}

#[gpui::test]
fn estimates_of_entries_that_are_gone_are_forgotten(cx: &mut TestAppContext) {
    let state = estimated(cx, &[("One", "one"), ("Two", "two")], "gone");
    state.update(cx, |state, cx| {
        let one = key(state, "One");
        let document = state.document_for_test();
        let empty = |draft: &mut EntryDraft| draft.password = String::new().into();
        document.change_entry(&one.id, empty).expect("changed");
        state.check_passwords(cx);
        let kept: usize = state.health.estimates.values().map(HashMap::len).sum();
        assert_eq!(kept, 1);
    });
}

#[test]
fn a_vault_is_shared_when_it_comes_from_sharepoint() {
    let mut state = AppState::default();
    let path = vault("shared-or-not");
    open(&mut state, &path, &[]);
    assert!(!state.is_shared(&path));
    connect(&mut state, &path, SyncProvider::ICloudDrive);
    assert!(!state.is_shared(&path));
    connect(&mut state, &path, SyncProvider::SharePoint);
    assert!(state.is_shared(&path));
    open(&mut state, &vault("in-front"), &[]);
    assert!(state.is_shared(&path), "also behind another vault");
    assert_eq!(state.shared_vaults().len(), 1);
}

/// Before the connection is there the settings on disk say it, and what
/// cannot be read is taken for shared.
#[test]
fn the_settings_on_disk_say_whether_a_vault_is_shared() {
    let mut state = AppState::default();
    let path = vault("not-connected-yet");
    open(&mut state, &path, &[]);
    for (provider, shared) in [
        (SyncProvider::SharePoint, true),
        (SyncProvider::ICloudDrive, false),
    ] {
        sync_config::save_unlocked(&config(&path, provider)).expect("saved");
        assert_eq!(state.is_shared(&path), shared);
    }
    let file = sync_config::config_path_for(&path).expect("a file");
    std::fs::write(&file, "{ broken").expect("written");
    assert!(state.is_shared(&path));
    std::fs::remove_file(&file).expect("removed");
    assert!(!state.is_shared(&path));
}

#[gpui::test]
fn a_notice_is_hidden_in_the_vault_or_on_this_mac(cx: &mut TestAppContext) {
    for shared in [false, true] {
        let path = vault(if shared { "hide-shared" } else { "hide-own" });
        let state = cx.new(|_| {
            let mut state = AppState::default();
            open(&mut state, &path, &[("One", "one"), ("Two", "two")]);
            if shared {
                connect(&mut state, &path, SyncProvider::SharePoint);
            }
            state
        });
        state.update(cx, |state, cx| {
            let one = key(state, "One");
            let hidden = |state: &AppState| titles(state, |entry| entry.hidden);
            let said_in_the_vault = |state: &AppState| titles(state, |entry| entry.held.left_out());
            let (stamp, generation) =
                (state.health_stamp(), state.document_for_test().generation());
            state.hide_notice(&one, true, cx).expect("hidden");
            assert_eq!(hidden(state), ["One"]);
            assert_ne!(state.health_stamp(), stamp);
            let kept = notes::load(&path).expect("notes");
            if shared {
                assert_eq!(state.document_for_test().generation(), generation);
                assert_eq!(state.file_state(one.vault), Some(FileState::Written));
                assert_eq!(kept.hidden.get(&*one.id), Some(&true));
            } else {
                assert_eq!(said_in_the_vault(state), ["One"]);
                assert_eq!(state.file_state(one.vault), Some(FileState::Writing));
                assert_eq!(kept, VaultNotes::default());
            }
            state.hide_notice(&one, false, cx).expect("shown");
            assert_eq!(hidden(state), [""; 0]);
            assert_eq!(notes::load(&path).expect("notes"), VaultNotes::default());
        });
    }
}

/// Somebody else has hidden it in the shared vault. Showing it here changes
/// nothing for them.
#[gpui::test]
fn what_others_hid_in_a_shared_vault_can_be_shown_here(cx: &mut TestAppContext) {
    let path = vault("hidden-by-others");
    let state = cx.new(|_| {
        let mut state = AppState::default();
        open(&mut state, &path, &[("One", "one")]);
        connect(&mut state, &path, SyncProvider::SharePoint);
        state
    });
    state.update(cx, |state, cx| {
        let one = key(state, "One");
        let document = state.document_for_test();
        document.set_left_out(&one.id, true).expect("left out");
        assert_eq!(titles(state, |entry| entry.hidden), ["One"]);
        state.hide_notice(&one, false, cx).expect("shown");
        assert_eq!(titles(state, |entry| entry.hidden), [""; 0]);
        assert_eq!(titles(state, |entry| entry.held.left_out()), ["One"]);
        state.hide_notice(&one, true, cx).expect("hidden again");
        assert_eq!(notes::load(&path).expect("notes"), VaultNotes::default());
        // Not for an entry or a vault that is gone.
        let gone = EntryInVault {
            id: "gone".into(),
            ..one.clone()
        };
        assert!(state.hide_notice(&gone, true, cx).is_err());
        state.lock_vault_now();
        assert!(state.hide_notice(&one, true, cx).is_err());
    });
}

#[gpui::test]
fn the_last_day_is_not_in_the_vault(cx: &mut TestAppContext) {
    let path = vault("last-day");
    let state = cx.new(|_| {
        let mut state = AppState::default();
        open(&mut state, &path, &[("One", "one"), ("None", "")]);
        state
    });
    state.update(cx, |state, cx| {
        let id = OpenVaultId(state.active_vault_session_id.expect("a session"));
        let day = NaiveDate::from_ymd_opt(2026, 11, 30);
        let kept = |state: &AppState| state.vault_passwords(id).expect("open").last_day;
        let generation = state.document_for_test().generation();
        assert_eq!(kept(state), None);
        state.set_last_day(id, day, cx).expect("kept");
        assert_eq!(kept(state), day);
        assert_eq!(state.document_for_test().generation(), generation);
        assert_eq!(state.file_state(id), Some(FileState::Written));
        let passwords = state.vault_passwords(id).expect("open");
        assert_eq!(passwords.standings(day, &Utc).len(), 1, "with a password");
        state.set_last_day(id, None, cx).expect("forgotten");
        assert_eq!(kept(state), None);
        assert_eq!(notes::load(&path).expect("notes"), VaultNotes::default());
    });
}

#[test]
fn what_is_remembered_is_not_in_a_debug_text() {
    let mut state = AppState::default();
    open(&mut state, &vault("debug"), &[("One", "a-secret-word")]);
    let done = estimate_all(
        state.next_to_estimate(&mut Vec::new()),
        &AtomicBool::new(false),
    );
    state.keep_estimates(done);
    assert_eq!(
        format!("{:?}", state.health),
        "Health { estimates: 1, running: false }"
    );
    assert!(!format!("{state:?}").contains("a-secret-word"));
}
