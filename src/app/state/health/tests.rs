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

    /// The same for one that somebody has in their OneDrive.
    pub(crate) fn share_in_onedrive_for_test(path: &Path) {
        sync_config::save_unlocked(&in_onedrive(path)).expect("saved");
    }

    /// The vault at `path` does not come from SharePoint any more.
    pub(crate) fn share_no_more_for_test(path: &Path) {
        sync_config::delete(path).expect("deleted");
    }

    /// Shows another open vault and sets the one before it aside.
    pub(crate) fn show_for_test(&mut self, vault: OpenVaultId) {
        let path = self.open_vault_path(vault).expect("open").to_path_buf();
        if self.active_vault_session_id != Some(vault.0) {
            self.park_active();
            assert!(self.unpark(&path));
        }
    }

    /// An entry of any open vault, also one that is not on screen.
    pub(crate) fn entry_in(&self, key: &EntryInVault) -> Option<&VaultEntry> {
        let (_, document) = self.open_document(key.vault)?;
        document.snapshot().find_entry(&key.id)
    }

    /// Closes one open vault. The others stay.
    pub(crate) fn close_for_test(&mut self, vault: OpenVaultId) {
        let path = self.open_vault_path(vault).expect("open").to_path_buf();
        self.close_vault(&path);
    }

    pub(crate) fn lock_for_test(&mut self) {
        self.lock_vault_now();
    }

    /// The last save of a vault failed.
    pub(crate) fn fail_vault_save_for_test(&mut self, vault: OpenVaultId) {
        self.mark_vault_session_unpersisted(vault.0);
    }

    /// The next one went through.
    pub(crate) fn save_for_test(&mut self, vault: OpenVaultId) {
        self.mark_vault_session_persisted(vault.0);
        if self.active_vault_session_id == Some(vault.0) {
            self.save_status = SaveStatus::Saved;
        }
    }

    /// Hides a notice as in a vault other people read.
    pub(crate) fn hide_here_for_test(&mut self, key: &EntryInVault, hidden: bool) {
        let path = self.open_vault_path(key.vault).expect("open").to_path_buf();
        let mut kept = self.notes_about(&path).expect("notes");
        kept.hidden.insert(key.id.to_string(), hidden);
        self.keep_notes_about(&path, kept).expect("kept");
        self.health.changes += 1;
    }

    /// How many estimates the open vaults hold.
    fn estimates_kept(&self) -> usize {
        let open = self.open_documents().into_iter();
        open.map(|(_, _, document)| document.strengths_kept()).sum()
    }
}

fn open(state: &mut AppState, path: &Path, entries: &[(&str, &str)]) -> OpenVaultId {
    state.open_in_front_for_test(path, database(entries))
}

fn config(path: &Path, provider: SyncProvider) -> SyncConfig {
    SyncConfig {
        schema_version: 2,
        provider,
        account_id: None,
        account_email: "someone@example.com".into(),
        tenant: None,
        site_id: "site".into(),
        drive_id: "drive".into(),
        item_id: "item".into(),
        last_etag: "etag".into(),
        local_path: path.to_path_buf(),
        remote_url: "https://example.invalid/team.kdbx".into(),
        authenticated_at: None,
        remote_bookmark: None,
        uploaded_local_revision: None,
        last_exchange: Default::default(),
        only_mine: false,
    }
}

fn in_onedrive(path: &Path) -> SyncConfig {
    let address = "https://nordhafen-my.sharepoint.com/personal/n_weiss/Documents/Team.kdbx";
    SyncConfig {
        remote_url: address.into(),
        ..config(path, SyncProvider::SharePoint)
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
    titles(state, |entry| {
        matches!(estimate(&entry.held), Estimate::Pending(_))
    })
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
            estimate(&entry.held) == Estimate::Done(Strength::Strong)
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
            titles(state, |entry| estimate(&entry.held) == Estimate::None),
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
            assert!(!state.is_checking_passwords());
            stop
        });
        assert!(stop.load(Ordering::Relaxed), "the run was told to stop");
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert_eq!(state.estimates_kept(), 0);
            let waiting = state.deferred_lock_sessions.values();
            for session in waiting {
                assert_eq!(session.document.strengths_kept(), 0, "nothing stays");
            }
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
    assert_eq!(state.estimates_kept(), 0);
}

/// One of two vaults is closed while its passwords are out for the estimate.
/// The copies are not used any more, and those of the other vault are.
#[test]
fn a_vault_that_is_closed_alone_takes_everything_with_it() {
    let mut state = AppState::default();
    let closed = open(
        &mut state,
        &vault("closed"),
        &[("One", "one"), ("Two", "two")],
    );
    let stays = open(&mut state, &vault("stays"), &[("Three", "three")]);
    let batch = state.next_to_estimate(&mut Vec::new());
    assert_eq!(batch.len(), 3);
    state
        .parked
        .remove(&vault("closed"))
        .expect("behind the other");
    let done = estimate_all(batch, &AtomicBool::new(false));
    let vaults: Vec<_> = done.iter().map(|one| one.vault).collect();
    assert_eq!(vaults, [stays], "nothing of {closed:?} is estimated");
    state.keep_estimates(done);
    assert_eq!(state.estimates_kept(), 1);
}

/// FerrisPass tries again by itself, every few seconds at first. What the page
/// says about it does not change with every try.
#[test]
fn a_vault_stays_unsaved_during_another_try() {
    let mut state = AppState::default();
    let path = vault("again");
    let id = open(&mut state, &path, &[("One", "one")]);
    let tries = |state: &mut AppState| {
        let save = QueuedSave::new(id.0);
        state.saves_in_flight.insert(path.clone(), save);
    };
    state.fail_vault_save_for_test(id);
    tries(&mut state);
    assert_eq!(state.file_state(id), Some(FileState::Writing));
    state.saves_in_flight.clear();
    state.fail_save_for_test(SaveTrouble::NoRoom);
    let failed = Some(FileState::Failed(SaveTrouble::NoRoom));
    assert_eq!(state.file_state(id), failed);
    tries(&mut state);
    assert_eq!(state.file_state(id), failed);
    state.saves_in_flight.clear();
    state.save_for_test(id);
    assert_eq!(state.file_state(id), Some(FileState::Written));
}

/// A lock takes the vault away from the window at once, but its document has
/// to wait for the last save. What the page knew does not wait with it.
#[test]
fn a_vault_that_waits_for_its_last_save_keeps_no_estimate() {
    let mut state = AppState::default();
    let id = open(
        &mut state,
        &vault("waits"),
        &[("One", "one"), ("Two", "two")],
    );
    state.estimate_for_test(1);
    assert_eq!(state.estimates_kept(), 1);
    let batch = state.next_to_estimate(&mut Vec::new());
    assert_eq!(batch.len(), 1);
    state.fail_vault_save_for_test(id);
    state.quarantine_sessions_for_deferred_lock();
    let waiting = &state.deferred_lock_sessions[&id.0];
    assert_eq!(waiting.document.strengths_kept(), 0);
    assert!(estimate_all(batch, &AtomicBool::new(false)).is_empty());
}

/// The entry got another password while the old one was being estimated.
#[test]
fn an_answer_for_an_old_password_is_dropped() {
    let mut state = AppState::default();
    open(&mut state, &vault("too-late"), &[("One", "one")]);
    let batch = state.next_to_estimate(&mut Vec::new());
    let one = key(&state, "One");
    let change = |draft: &mut EntryDraft| draft.password = "two".to_string().into();
    let document = state.document_for_test();
    document.change_entry(&one.id, change).expect("changed");
    let done = estimate_all(batch, &AtomicBool::new(false));
    state.keep_estimates(done);
    assert_eq!(state.estimates_kept(), 0);
}

/// Another title says nothing about the password, so what was known counts
/// until the next estimate. With a new password nothing is known.
#[test]
fn an_estimate_from_before_a_change_is_known_as_such() {
    let mut state = AppState::default();
    open(&mut state, &vault("before"), &[("One", "one")]);
    state.estimate_for_test(usize::MAX);
    let one = key(&state, "One");
    let said = |state: &AppState| {
        let health = state.vault_health().expect("open");
        estimate(&health.entries[0].held)
    };
    assert_eq!(said(&state), Estimate::Done(Strength::Weak));
    let document = state.document_for_test();
    let rename = |draft: &mut EntryDraft| draft.title = "Uno".into();
    document.change_entry(&one.id, rename).expect("renamed");
    assert_eq!(said(&state), Estimate::Pending(Some(Strength::Weak)));
    let document = state.document_for_test();
    let change = |draft: &mut EntryDraft| draft.password = "two".to_string().into();
    document.change_entry(&one.id, change).expect("changed");
    assert_eq!(said(&state), Estimate::Pending(None));
}

/// Hiding a notice writes to the entry and leaves the password as it is.
#[gpui::test]
fn a_hidden_notice_costs_no_new_estimate(cx: &mut TestAppContext) {
    let state = estimated(cx, &[("One", "one")], "hide-estimate");
    state.update(cx, |state, cx| {
        let one = key(state, "One");
        for hidden in [true, false] {
            state.hide_notice(&one, hidden, cx).expect("done");
            assert_eq!(pending(state), [""; 0], "hidden: {hidden}");
        }
        // One that did not hold before does not hold after it either.
        let document = state.document_for_test();
        let rename = |draft: &mut EntryDraft| draft.title = "Uno".into();
        document.change_entry(&one.id, rename).expect("renamed");
        state.hide_notice(&one, true, cx).expect("done");
        assert_eq!(pending(state), ["Uno"]);
    });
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
        assert_eq!(state.estimates_kept(), 1);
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
    let path = vault("not-connected-yet");
    let opened = || {
        let mut state = AppState::default();
        open(&mut state, &path, &[]);
        state
    };
    let state = opened();
    for (provider, shared) in [
        (SyncProvider::SharePoint, true),
        (SyncProvider::ICloudDrive, false),
    ] {
        sync_config::save_unlocked(&config(&path, provider)).expect("saved");
        assert_eq!(state.is_shared(&path), shared);
    }
    let file = sync_config::config_path_for(&path).expect("a file");
    std::fs::write(&file, "{ broken").expect("written");
    assert!(opened().is_shared(&path));
    std::fs::remove_file(&file).expect("removed");
    assert!(!opened().is_shared(&path));
}

/// Whoever shares a file out of their OneDrive may never have heard of SharePoint.
#[test]
fn it_is_known_where_others_get_to_the_file() {
    let path = vault("shared-where");
    let mut state = AppState::default();
    open(&mut state, &path, &[]);
    assert_eq!(state.shared_in(&path), None);
    AppState::share_for_test(&path);
    assert_eq!(state.shared_in(&path), Some(CloudPlace::SharePoint));
    let before = state.health_stamp();
    AppState::share_in_onedrive_for_test(&path);
    assert_eq!(state.shared_in(&path), Some(CloudPlace::OneDrive));
    assert!(state.health_stamp() != before, "the page says it");
    // With the connection there, and of a vault nobody else gets to.
    connect(&mut state, &path, SyncProvider::SharePoint);
    assert_eq!(state.shared_in(&path), Some(CloudPlace::SharePoint));
    let binding = state.sync.as_mut().expect("connected");
    binding.config = in_onedrive(&path);
    assert_eq!(state.shared_in(&path), Some(CloudPlace::OneDrive));
    let binding = state.sync.as_mut().expect("connected");
    binding.config.only_mine = true;
    assert_eq!(state.shared_in(&path), None);
}

/// What a sign or a sentence says about others has to be true. A vault in
/// OneDrive counts as shared until Microsoft has answered, and nothing is said
/// about it before that.
#[test]
fn others_are_named_once_they_are_known() {
    use crate::app::state::only_mine::Access;
    let path = vault("known-others");
    let mut state = AppState::default();
    open(&mut state, &path, &[]);
    let says = |state: &AppState| (state.is_shared(&path), state.others_get_to_it(&path));
    assert_eq!(says(&state), (false, false));
    AppState::share_for_test(&path);
    assert_eq!(says(&state), (true, true));
    AppState::share_in_onedrive_for_test(&path);
    assert_eq!(says(&state), (true, false));

    connect(&mut state, &path, SyncProvider::SharePoint);
    assert_eq!(says(&state), (true, true), "a site is there to be shared");
    state.sync.as_mut().expect("connected").config = in_onedrive(&path);
    assert_eq!(says(&state), (true, false), "nobody has answered");
    let session = state.sync_session_for(&path).expect("open");
    let marked = std::collections::BTreeSet::new();
    for seen in [Access::SeenShared, Access::Known { marked }] {
        state.who_gets_to_it.insert(path.clone(), (session, seen));
        assert_eq!(says(&state), (true, true));
    }
    let binding = state.sync.as_mut().expect("connected");
    binding.config.only_mine = true;
    assert_eq!(says(&state), (false, false), "nobody else does");

    let file = sync_config::config_path_for(&path).expect("a file");
    std::fs::write(&file, "{ broken").expect("written");
    let mut state = AppState::default();
    open(&mut state, &path, &[]);
    assert_eq!(says(&state), (true, false), "nobody knows");
    std::fs::remove_file(&file).expect("removed");
}

/// The window asks for the stamp with every change of the state. What it needs
/// from the disk is read once, and again when this app has written it.
#[test]
fn asking_again_reads_no_file() {
    let path = vault("read-once");
    AppState::share_for_test(&path);
    let mut state = AppState::default();
    let id = open(&mut state, &path, &[("One", "one")]);
    let one = key(&state, "One");
    state.hide_here_for_test(&one, true);
    state
        .keep_last_day(id, NaiveDate::from_ymd_opt(2026, 11, 30))
        .expect("kept");
    // Whoever looks into the files after this finds nothing.
    let settings = sync_config::config_path_for(&path).expect("a file");
    loop {
        AppState::share_for_test(&path);
        let writes = sync_config::writes();
        let before = state.health_stamp();
        assert!(state.is_shared(&path));
        std::fs::remove_file(&settings).expect("removed");
        let answers = (state.is_shared(&path), state.health_stamp() == before);
        // Another test may have written settings meanwhile.
        if sync_config::writes() == writes {
            assert_eq!(answers, (true, true));
            break;
        }
    }
    notes::save(&path, &VaultNotes::default()).expect("emptied");
    assert_eq!(titles(&state, |entry| entry.hidden), ["One"]);
    assert!(state.vault_passwords(id).expect("open").last_day.is_some());
    // Settings that this app writes are read again, whoever wrote them.
    sync_config::delete(&path).expect("deleted");
    assert!(!state.is_shared(&path));
}

/// The command line connected the vault to SharePoint while it was open here.
#[gpui::test]
fn a_notice_is_hidden_by_what_the_settings_say_now(cx: &mut TestAppContext) {
    let path = vault("shared-meanwhile");
    let state = estimated(cx, &[("One", "one")], "shared-meanwhile");
    state.update(cx, |state, cx| {
        assert!(!state.is_shared(&path));
        let file = sync_config::config_path_for(&path).expect("a file");
        let settings = config(&path, SyncProvider::SharePoint);
        let text = serde_json::to_string(&settings).expect("text");
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("made");
        std::fs::write(&file, text).expect("written");
        let one = key(state, "One");
        state.hide_notice(&one, true, cx).expect("hidden");
        std::fs::remove_file(file).expect("removed");
        assert_eq!(titles(state, |entry| entry.held.left_out()), [""; 0]);
        assert_eq!(titles(state, |entry| entry.hidden), ["One"]);
    });
}

/// With nothing to do not even the entries are looked at.
#[gpui::test]
fn a_vault_is_gone_through_once_for_each_of_its_versions(cx: &mut TestAppContext) {
    let state = estimated(cx, &[("One", "one")], "once");
    state.update(cx, |state, cx| {
        // Whoever goes through the entries now finds one to estimate.
        state.document_for_test().forget_strengths();
        state.check_passwords(cx);
        assert!(!state.is_checking_passwords(), "nothing has changed");
        let one = key(state, "One");
        let document = state.document_for_test();
        let rename = |draft: &mut EntryDraft| draft.title = "Uno".into();
        document.change_entry(&one.id, rename).expect("renamed");
        state.check_passwords(cx);
        assert!(state.is_checking_passwords(), "a changed vault");
    });
    cx.run_until_parked();
    state.update(cx, |state, cx| {
        assert_eq!(state.estimates_kept(), 1);
        open(state, &vault("once-more"), &[("Two", "two")]);
        state.check_passwords(cx);
        assert!(state.is_checking_passwords(), "another vault");
    });
    cx.run_until_parked();
    state.read_with(cx, |state, _| assert_eq!(state.estimates_kept(), 2));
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

/// Somebody has marked it in the shared vault, or before it was shared. That
/// decides nothing for the others.
#[gpui::test]
fn what_others_hid_in_a_shared_vault_is_shown_here(cx: &mut TestAppContext) {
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
        assert_eq!(titles(state, |entry| entry.hidden), [""; 0]);
        state.hide_notice(&one, true, cx).expect("hidden here");
        assert_eq!(titles(state, |entry| entry.hidden), ["One"]);
        state.hide_notice(&one, false, cx).expect("shown");
        assert_eq!(titles(state, |entry| entry.hidden), [""; 0]);
        assert_eq!(titles(state, |entry| entry.held.left_out()), ["One"]);
        // Also if nobody else gets to the vault one day, and the mark counts.
        let kept = notes::load(&path).expect("notes");
        assert_eq!(kept.hidden.get(&*one.id), Some(&false));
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
    assert_eq!(format!("{:?}", state.health), "Health { running: false }");
    assert!(!format!("{state:?}").contains("a-secret-word"));
}
