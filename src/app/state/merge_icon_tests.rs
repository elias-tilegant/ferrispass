//! Where the icons of a merge are decoded: in the background with the save
//! of the merged vault, on every way it gets into a session.
//!
//! The vaults are files in a temporary folder, and the remote copy is handed
//! to the merge as bytes. No test gets as far as the network: a merge that
//! only pulls uploads nothing, and where one would upload, its sync
//! relationship ends while the save runs.
use super::*;
use crate::app::read::VaultSession;
use crate::custom_icon::decodes::{self, Decodes};
use crate::custom_icon::{decode, tests::png};
use crate::domain::FaviconImage;
use crate::keepass::KeePassRepository;
use crate::sync::config::SyncProvider;
use crate::sync::http::fake;
use gpui::{Entity, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{EntryId, fields};

/// Decoded with the merge, and nowhere else.
const ONE_IN_BACKGROUND: Decodes = Decodes {
    on_main: 0,
    in_background: 1,
};

/// A vault that is open and syncs. Its one entry, "Ours", has an icon, which
/// was decoded when the vault opened.
struct Synced {
    state: Entity<AppState>,
    path: PathBuf,
    session: SyncSession,
    /// The database as it was opened, and the id of "Ours" in it.
    database: Database,
    ours: EntryId,
    _dir: tempfile::TempDir,
    _microsoft: fake::Serving,
}

fn key() -> DatabaseKey {
    DatabaseKey::new().with_password("pw")
}

fn our_icon() -> Vec<u8> {
    png(32, 32)
}

/// The icon that comes in with the merge.
fn their_icon() -> Vec<u8> {
    png(48, 48)
}

fn bytes_of(database: &Database) -> Vec<u8> {
    let mut bytes = Vec::new();
    database.save(&mut bytes, key()).expect("write the vault");
    bytes
}

fn synced(cx: &mut TestAppContext) -> Synced {
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..DatabaseConfig::default()
    });
    let ours = {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Ours");
        entry.set_icon_custom_new(our_icon());
        entry.id()
    };
    let dir = tempfile::tempdir().expect("a folder for the vault");
    let path = dir.path().join("vault.kdbx");
    std::fs::write(&path, bytes_of(&database)).expect("write the vault");
    let document = KeePassRepository::open(&path, "pw", None).expect("open the vault");
    let database = document.database().clone();

    let binding = SyncBinding {
        config: SyncConfig {
            schema_version: 2,
            provider: SyncProvider::SharePoint,
            account_id: None,
            account_email: "nora@example.invalid".into(),
            site_id: "site".into(),
            drive_id: "drive".into(),
            item_id: "item".into(),
            last_etag: "etag-0".into(),
            local_path: path.clone(),
            remote_url: "https://example.invalid/vault.kdbx".into(),
            authenticated_at: None,
            remote_bookmark: None,
            tenant: None,
            uploaded_local_revision: None,
            last_exchange: Default::default(),
            only_mine: false,
        },
        access_token: AccessToken {
            access_token: "token-0".into(),
            refresh_token: "refresh-0".into(),
            expires_at: SystemTime::now() + Duration::from_secs(3600),
        },
    };
    let state = cx.new(|_| {
        let mut state = AppState::default();
        state.open_for_test(path.clone(), document);
        state.sync = Some(binding);
        state
    });
    let session = state
        .read_with(cx, |state, _| state.sync_session_for(&path))
        .expect("the vault is open");
    Synced {
        state,
        path,
        session,
        database,
        ours,
        _dir: dir,
        // It is asked who else gets to the file.
        _microsoft: fake::serve(|_| (404, String::new())),
    }
}

impl Synced {
    /// The remote copy with one more entry, "Theirs", which has an icon.
    fn with_theirs(&self) -> Database {
        self.with([their_icon()])
    }

    /// The same with an entry for each of `icons`.
    fn with(&self, icons: impl IntoIterator<Item = Vec<u8>>) -> Database {
        let mut remote = self.database.clone();
        for icon in icons {
            let mut root = remote.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, "Theirs");
            entry.set_icon_custom_new(icon);
        }
        remote
    }

    /// Starts a merge that brings in three icons and locks the vault while it
    /// runs, long enough ago that "Discard changes and lock" is offered.
    fn locked_with_three_icons_to_decode(&self, cx: &mut TestAppContext) {
        self.merge(cx, &self.with([48, 49, 50].map(|side| png(side, side))));
        self.up_to_the_save(cx);
        self.state.update(cx, |state, cx| {
            assert!(!state.lock_vault(cx), "the lock waits for the save");
            state.deferred_lock_since =
                std::time::Instant::now().checked_sub(DEFERRED_LOCK_STUCK_AFTER);
            assert!(state.can_discard_deferred_saves());
        });
    }

    /// "Discard changes and lock", to be chosen at any time.
    fn discard(&self, cx: &TestAppContext) -> impl Fn() + 'static {
        let (state, cx) = (self.state.clone(), cx.clone());
        move || {
            state.update(&mut cx.clone(), |state, cx| {
                state.discard_deferred_saves_and_lock(cx);
            });
        }
    }

    /// All that is in the folder of the vault, by name.
    fn files(&self) -> Vec<(std::ffi::OsString, Vec<u8>)> {
        let folder = std::fs::read_dir(self.path.parent().expect("a folder"));
        let mut files: Vec<_> = folder
            .expect("read the folder")
            .map(|file| file.expect("a file"))
            .map(|file| (file.file_name(), std::fs::read(file.path()).expect("read")))
            .collect();
        files.sort();
        files
    }

    /// Hands the remote copy to the merge, as a sync does that finds the
    /// remote file changed, and counts the decoded icons from here on.
    fn merge(&self, cx: &mut TestAppContext, remote: &Database) {
        let remote = bytes_of(remote);
        decodes::watch(cx.executor());
        self.state.update(cx, |state, cx| {
            state.handle_remote_conflict_for(
                &self.path,
                self.session,
                remote,
                "etag-1".into(),
                true,
                cx,
            );
        });
    }

    /// Lets the merge run up to its save, which is started and not yet done.
    fn up_to_the_save(&self, cx: &mut TestAppContext) {
        while !self.state.read_with(cx, |state, _| {
            state.saves_in_flight.contains_key(&self.path)
        }) {
            assert!(cx.executor().tick(), "the merge ended without a save");
        }
        assert_eq!(self.icon(cx, "Theirs"), None, "not merged yet");
    }

    /// The document of the session, wherever that is by now.
    fn document<R>(&self, cx: &TestAppContext, read: impl FnOnce(&VaultDocument) -> R) -> R {
        self.state.read_with(cx, |state, _| {
            let document = state.document_for_session(&self.path, self.session.vault);
            read(document.expect("the session is still there"))
        })
    }

    /// The icon the entry titled `title` shows.
    fn icon(&self, cx: &TestAppContext, title: &str) -> Option<FaviconImage> {
        self.document(cx, |document| {
            let entries = document.snapshot().live_entries();
            let entry = entries.into_iter().find(|entry| entry.title == title)?;
            entry.favicon.image.clone()
        })
    }

    /// Both entries show the icon that is theirs.
    fn shows_both(&self, cx: &TestAppContext) {
        assert_eq!(self.icon(cx, "Ours"), decode(&our_icon()));
        assert_eq!(self.icon(cx, "Theirs"), decode(&their_icon()));
    }
}

/// The merge of a sync without anything to decide. The icon that was there
/// before is not decoded again.
#[gpui::test]
fn a_silent_merge_decodes_new_icons_in_the_background(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.merge(cx, &vault.with_theirs());
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    vault.shows_both(cx);
}

/// The same for a vault that is parked while its merge runs.
#[gpui::test]
fn a_merge_into_a_parked_vault_decodes_new_icons_in_the_background(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.merge(cx, &vault.with_theirs());
    vault.up_to_the_save(cx);
    vault.state.update(cx, |state, _| state.park_active());
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    assert!(
        vault
            .state
            .read_with(cx, |state, _| { state.parked.contains_key(&vault.path) })
    );
    vault.shows_both(cx);
}

/// A vault that is locked while its merge is saved is wiped once that is
/// done. Until then it is held back, and the merge still goes into it.
#[gpui::test]
fn a_merge_into_a_locked_vault_decodes_new_icons_in_the_background(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.merge(cx, &vault.with_theirs());
    vault.up_to_the_save(cx);
    let locked = vault.state.update(cx, |state, cx| state.lock_vault(cx));
    assert!(!locked, "the lock waits for the save");
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    vault.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::Empty));
        assert!(state.deferred_lock_sessions.is_empty());
    });
    let merged = KeePassRepository::open(&vault.path, "pw", None).expect("open the vault");
    assert_eq!(merged.snapshot().live_entries().len(), 2);
}

/// The save of a merge fails after the vault was locked. The merged database
/// is kept for another try, with its icons.
#[gpui::test]
fn a_merge_kept_for_another_save_decodes_new_icons_in_the_background(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.merge(cx, &vault.with_theirs());
    vault.up_to_the_save(cx);
    // Another program writes the file, so the save refuses to replace it.
    std::fs::write(&vault.path, b"written by another program").expect("write the file");
    let locked = vault.state.update(cx, |state, cx| state.lock_vault(cx));
    assert!(!locked, "the lock waits for the save");
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    vault.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::LockedPendingSave));
        assert!(matches!(state.save_status, SaveStatus::Failed(_)));
    });
    vault.shows_both(cx);
}

/// A merge the user had to decide about, and in which the other side won.
#[gpui::test]
fn a_decided_merge_decodes_new_icons_in_the_background(cx: &mut TestAppContext) {
    let vault = synced(cx);
    // The same time of change on both sides, so none of them is the newer.
    let mut remote = vault.database.clone();
    {
        let mut entry = remote.entry_mut(vault.ours).expect("the entry");
        entry.set_unprotected(fields::USERNAME, "nora");
        entry.set_icon_custom_new(their_icon());
    }
    vault.merge(cx, &remote);
    cx.run_until_parked();
    vault.state.update(cx, |state, cx| {
        assert_eq!(state.overlay, Overlay::Conflict);
        state.set_all_conflict_picks(Side::Remote, cx);
        state.apply_conflict_resolution(cx);
        assert!(state.saves_in_flight.contains_key(&vault.path));
        // A decision is uploaded, and there is nowhere to upload it to.
        state.unbind(&vault.path);
    });
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    assert_eq!(vault.icon(cx, "Ours"), decode(&their_icon()));
}

/// The same question while somebody types in the form of an entry. It would
/// take the keys away from them, so it waits for "Sync now".
#[gpui::test]
fn a_question_waits_for_who_is_typing(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, PartialEq)]
    enum Form {
        OfThisVault,
        OfAnother,
        Nothing,
    }
    for form in [Form::OfThisVault, Form::OfAnother, Form::Nothing] {
        let vault = synced(cx);
        let waits = form == Form::OfThisVault;
        let mut remote = vault.database.clone();
        let mut entry = remote.entry_mut(vault.ours).expect("the entry");
        entry.set_unprotected(fields::USERNAME, "nora");
        vault.state.update(cx, |state, _| {
            let of = match form {
                Form::OfThisVault => state.active_vault_session_id,
                Form::OfAnother => Some(VaultSessionId::next()),
                Form::Nothing => None,
            };
            state.ask_for_an_unsaved_form(move |_| of.map(|it| VaultSession(Some(it))));
        });
        vault.merge(cx, &remote);
        cx.run_until_parked();
        vault.state.read_with(cx, |state, _| {
            assert_eq!(state.overlay == Overlay::Conflict, !waits);
            assert_eq!(state.deferred_conflicts.contains_key(&vault.path), waits);
        });
    }
}

/// Slow icons hold up a merge before its file is written, not after. Behind
/// a file that is there already, the session would show the old state for as
/// long, and "Discard changes and lock" would be refused.
#[gpui::test]
fn the_icons_of_a_merge_are_decoded_before_its_file_is_written(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.merge(cx, &vault.with_theirs());
    vault.up_to_the_save(cx);
    let path = vault.path.clone();
    let before = std::fs::read(&path).expect("read the file");
    let old = before.clone();
    decodes::watch_each(cx.executor(), move || {
        let now = std::fs::read(&path).expect("read the file");
        assert!(now == old, "the merged file is there already");
    });
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    let after = std::fs::read(&vault.path).expect("read the file");
    assert!(after != before, "the merge was not saved");
}

/// "Discard changes and lock" before the icons of a merge are decoded or at
/// the first of three. That one is finished and no other is begun, nothing is
/// written, not even the file that locks the vault for a save, and the vault
/// is locked.
#[gpui::test]
fn discarding_a_merge_stops_decoding_its_icons(cx: &mut TestAppContext) {
    for decoded in [0, 1] {
        let vault = synced(cx);
        vault.locked_with_three_icons_to_decode(cx);
        let files = vault.files();
        let discard = vault.discard(cx);
        match decoded {
            0 => discard(),
            _ => decodes::watch_each(cx.executor(), discard),
        }
        cx.run_until_parked();

        let seen = decodes::take();
        assert_eq!((seen.on_main, seen.in_background), (0, decoded));
        assert!(vault.files() == files, "{decoded}: something was written");
        vault.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "{decoded}");
            assert!(state.deferred_lock_sessions.is_empty());
            assert!(!state.has_unpersisted_save_work());
        });
    }
}

/// Another vault is being written at that moment, so nothing can be discarded
/// yet and this one is still held back. What was decoded of its merge is not
/// put into it.
#[gpui::test]
fn a_merge_stopped_halfway_is_not_installed(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.locked_with_three_icons_to_decode(cx);
    let generation = vault.document(cx, |document| document.generation());
    let files = vault.files();
    vault.state.update(cx, |state, _| {
        let other = QueuedSave::new(VaultSessionId::next());
        assert!(other.abort.try_begin_publish());
        let path = PathBuf::from("/nonexistent/other.kdbx");
        state.saves_in_flight.insert(path, other);
    });
    decodes::watch_each(cx.executor(), vault.discard(cx));
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    assert!(vault.files() == files, "something was written");
    vault.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::LockedPendingSave));
        assert!(matches!(state.save_status, SaveStatus::Failed(_)));
    });
    vault.document(cx, |document| {
        assert_eq!(document.generation(), generation);
        assert_eq!(document.snapshot().live_entries().len(), 1);
    });
}

/// What the user changes while the merge is saved stays, on the screen and in
/// the file. The merge is not put over it, so no icon can be at the wrong
/// entry either; the next sync brings the merge again.
#[gpui::test]
fn a_change_during_a_merge_is_kept(cx: &mut TestAppContext) {
    let vault = synced(cx);
    vault.merge(cx, &vault.with_theirs());
    vault.up_to_the_save(cx);
    vault.state.update(cx, |state, cx| {
        let VaultStatus::Open { document, .. } = &mut state.vault else {
            panic!("the vault is open");
        };
        let ours = vault.ours.to_string();
        document.toggle_starred(&ours).expect("the entry");
        state.request_save_for_session(vault.path.clone(), vault.session.vault, false, cx);
        // The save of the change would start the next sync.
        state.unbind(&vault.path);
    });
    cx.run_until_parked();

    assert_eq!(decodes::take(), ONE_IN_BACKGROUND);
    let saved = KeePassRepository::open(&vault.path, "pw", None).expect("open the vault");
    let shown = vault.document(cx, |document| document.snapshot_rc());
    for (place, snapshot) in [("shown", &*shown), ("saved", saved.snapshot())] {
        let entries = snapshot.live_entries();
        assert_eq!(entries.len(), 1, "{place}");
        assert_eq!(entries[0].title, "Ours", "{place}");
        assert!(entries[0].starred, "{place}: the change is gone");
        assert_eq!(entries[0].favicon.image, decode(&our_icon()), "{place}");
    }
}
