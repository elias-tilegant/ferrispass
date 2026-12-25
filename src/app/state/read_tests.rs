//! What the readers answer, and that they leave the state as it was.
use super::read::{KnownVault, VaultStanding};
use super::*;
use crate::domain::VaultGroup;
use crate::keepass::FAVORITE_TAG;
use crate::keepass::repository::{find_entry_id, snapshot_from_database};
use crate::keepass::{BroughtBack, VersionPart};
use gpui::TestAppContext;
use keepass::db::{GroupMut, fields};

/// The parent folder does not exist, so nothing could ever be written here.
const VAULT: &str = "/nonexistent/ferrispass-read-tests/sample.kdbx";
const OTHER_VAULT: &str = "/nonexistent/ferrispass-read-tests/other.kdbx";
const LOCKED_VAULT: &str = "/nonexistent/ferrispass-read-tests/locked.kdbx";

/// What the tests of the window model and of the menu bar need of the state:
/// a change without the save that follows one, and the traces of things they
/// do not run.
impl AppState {
    pub(crate) fn set_status_for_test(&mut self, save: SaveStatus, sync: SyncStatus) {
        self.save_status = save;
        self.sync_status = sync;
    }

    /// The reason that is noted for the open vault's last failed sync.
    pub(crate) fn set_sync_failure_for_test(&mut self, why: Option<SyncFailure>) {
        let VaultStatus::Open { path, .. } = &self.vault else {
            panic!("no vault is open");
        };
        let path = path.clone();
        match why {
            Some(why) => self.sync_failures.insert(path, why),
            None => self.sync_failures.remove(&path),
        };
    }

    pub(crate) fn set_update_status_for_test(&mut self, status: UpdateStatus) {
        self.update_status = status;
    }

    pub(crate) fn use_entry_for_test(&mut self, id: &str, at: DateTime<Local>) {
        let VaultStatus::Open { last_used, .. } = &mut self.vault else {
            panic!("no vault is open");
        };
        last_used.insert(id.to_string(), at);
    }

    /// Makes a vault one that was opened before.
    pub(crate) fn remember_for_test(&mut self, path: impl Into<PathBuf>) {
        self.recents.push(RecentEntry {
            path: path.into(),
            last_opened_at: Local::now(),
        });
    }

    /// Sets the open vault aside, still unlocked.
    /// Makes a small vault file at `path`. Returns its revision.
    pub(crate) fn make_file_for_test(path: &Path) -> String {
        let database = keepass::Database::with_config(keepass::config::DatabaseConfig {
            kdf_config: keepass::config::KdfConfig::Aes { rounds: 1_000 },
            ..Default::default()
        });
        let key = keepass::DatabaseKey::new().with_password("pw");
        let mut bytes = Vec::new();
        database.save(&mut bytes, key).expect("its bytes");
        std::fs::write(path, &bytes).expect("the vault file");
        crate::sync::config::local_revision(&bytes)
    }

    /// Opens it in front of the others. It can be synced.
    pub(crate) fn open_file_for_test(&mut self, path: &Path) {
        let document = crate::keepass::KeePassRepository::open_with_password(path, "pw");
        self.park_active();
        self.open_for_test(path.to_path_buf(), document.expect("it opens"));
    }

    pub(crate) fn sync_status_for_test(&self, path: &Path) -> &SyncStatus {
        self.sync_status_for(path).expect("it is unlocked")
    }

    /// Whether a first copy is on its way, or its cleanup.
    pub(crate) fn has_a_copy_for_test(&self) -> bool {
        !self.copies.is_empty()
    }

    pub(crate) fn park_for_test(&mut self) {
        self.park_active();
    }
}

struct Sample<'a> {
    title: &'a str,
    user: &'a str,
    url: &'a str,
    tags: &'a [&'a str],
    code: bool,
}

const PLAIN: Sample<'static> = Sample {
    title: "",
    user: "",
    url: "",
    tags: &[],
    code: false,
};

fn add(group: &mut GroupMut<'_>, sample: Sample<'_>) -> String {
    let mut entry = group.add_entry();
    entry.set_unprotected(fields::TITLE, sample.title);
    entry.set_unprotected(fields::USERNAME, sample.user);
    entry.set_unprotected(fields::URL, sample.url);
    entry.tags = sample.tags.iter().map(ToString::to_string).collect();
    if sample.code {
        entry.set_protected(
            fields::OTP,
            "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&issuer=x",
        );
    }
    entry.id().to_string()
}

/// Two customers with the same system, a folder in a folder, entries of
/// every kind, tags, favorites, codes, and one entry in the trash.
fn mixed_vault() -> VaultDocument {
    let mut database = Database::new();
    {
        let mut root = database.root_mut();
        add(
            &mut root,
            Sample {
                title: "Mail",
                user: "nora@example.org",
                url: "https://mail.example.org",
                tags: &[FAVORITE_TAG],
                code: true,
            },
        );
        let mut nordhafen = root.add_group();
        nordhafen.name = "Nordhafen AG".into();
        for (title, tags) in [
            ("NHP 100 PRD", &["erp", FAVORITE_TAG][..]),
            ("NHQ 100", &["erp"]),
            ("NHD 100", &["erp"]),
        ] {
            add(
                &mut nordhafen,
                Sample {
                    title,
                    user: "N.WEISS",
                    tags,
                    ..PLAIN
                },
            );
        }
        add(
            &mut nordhafen,
            Sample {
                title: "Nordhafen VPN",
                user: "nora",
                ..PLAIN
            },
        );
        let mut archive = nordhafen.add_group();
        archive.name = "Archiv".into();
        add(
            &mut archive,
            Sample {
                title: "NHP 100 alt",
                tags: &[FAVORITE_TAG],
                ..PLAIN
            },
        );
        let mut brenner = root.add_group();
        brenner.name = "Brenner GmbH".into();
        add(
            &mut brenner,
            Sample {
                title: "NHP 100",
                user: "NORA",
                ..PLAIN
            },
        );
        add(
            &mut brenner,
            Sample {
                title: "Ticketportal",
                url: "https://tickets.brenner.example",
                code: true,
                ..PLAIN
            },
        );
        add(
            &mut brenner,
            Sample {
                title: "Zugang alt",
                ..PLAIN
            },
        );
    }
    let mut document = document(database);
    let old = id_of(&document, "Zugang alt");
    document.delete_entry(&old).expect("deleted");
    document
}

fn document(database: Database) -> VaultDocument {
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

fn id_of(document: &VaultDocument, title: &str) -> String {
    document
        .snapshot()
        .live_entries()
        .into_iter()
        .find(|entry| entry.title == title)
        .map(|entry| entry.id.clone())
        .unwrap_or_else(|| panic!("no entry {title}"))
}

fn open(document: VaultDocument) -> AppState {
    let mut state = AppState::default();
    state.open_for_test(PathBuf::from(VAULT), document);
    state
}

/// Everything a reader could move by mistake.
fn footprint(state: &AppState) -> String {
    let VaultStatus::Open {
        document,
        selection,
        selected_entry_id,
        search_query,
        visible_entries,
        last_used,
        ..
    } = &state.vault
    else {
        panic!("no vault is open");
    };
    format!(
        "{} {selection:?} {selected_entry_id:?} {search_query:?} {:?} {}",
        document.generation(),
        visible_entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        last_used.len(),
    )
}

/// The two implementations stay together for every place and for searches
/// that hit titles, users, addresses, folders, tags, system ids and typing
/// mistakes.
#[test]
fn lists_what_the_old_window_lists() {
    let mut state = open(mixed_vault());
    let now = Local::now();
    for (at, title) in ["NHQ 100", "Mail", "Ticketportal"].iter().enumerate() {
        let id = id_of(state.document_for_test(), title);
        state.use_entry_for_test(&id, now + chrono::Duration::seconds(at as i64));
    }
    let groups: Vec<String> = {
        let snapshot = state.document_for_test().snapshot();
        fn walk(group: &VaultGroup, out: &mut Vec<String>) {
            out.push(group.id.clone());
            group.groups.iter().for_each(|group| walk(group, out));
        }
        let mut out = Vec::new();
        walk(&snapshot.root, &mut out);
        out
    };
    let mut places = vec![
        LibrarySelection::AllItems,
        LibrarySelection::Favorites,
        LibrarySelection::RecentlyUsed,
        LibrarySelection::Trash,
        LibrarySelection::TotpEnabled,
        LibrarySelection::Tag("erp".into()),
        LibrarySelection::Tag("nobody".into()),
        LibrarySelection::Group("nobody".into()),
    ];
    places.extend(groups.into_iter().map(LibrarySelection::Group));
    let queries = [
        "",
        "  ",
        "nhp",
        " NHP 100 ",
        "nhp nordhafen",
        "nordhafen",
        "brenner nhp 100",
        "erp",
        "weiss",
        "nora",
        "example",
        "https",
        "alt",
        "vpn",
        "ticketprotal",
        "archiv",
        "x",
        "nothing like it",
    ];
    let vault = state.open_vault().expect("open");
    let mut found = 0;
    for place in &places {
        for query in queries {
            let old: Vec<String> =
                entries_for_selection(vault.snapshot(), place, query, &last_used(&state))
                    .into_iter()
                    .map(|entry| entry.id)
                    .collect();
            let new: Vec<String> = vault
                .entries_in(place, query)
                .into_iter()
                .map(|entry| entry.id.clone())
                .collect();
            assert_eq!(new, old, "{place:?} {query:?}");
            found += new.len();
        }
    }
    assert!(found > 200, "the comparison has something to compare");
}

/// The texts a search looks through are kept from one letter to the next. After
/// a change they are those of the vault as it is now.
#[test]
fn a_search_finds_what_has_just_changed() {
    let mut state = open(mixed_vault());
    let titles = |state: &AppState, query: &str| -> Vec<String> {
        let vault = state.open_vault().expect("open");
        let found = vault.entries_in(&LibrarySelection::AllItems, query);
        found.iter().map(|entry| entry.title.clone()).collect()
    };
    assert_eq!(titles(&state, "ticketportal"), ["Ticketportal"]);
    assert!(titles(&state, "zeiterfassung").is_empty());

    // One that is called something else, and as many as before.
    let document = state.document_for_test();
    let id = find_entry_id(document.database(), &id_of(document, "Ticketportal"));
    document.synced_for_test(|database| {
        let mut entry = database.entry_mut(id.expect("there")).expect("there");
        entry.set_unprotected(fields::TITLE, "Zeiterfassung");
    });
    assert_eq!(titles(&state, "zeiterfassung"), ["Zeiterfassung"]);
    assert!(titles(&state, "ticketportal").is_empty());
}

fn last_used(state: &AppState) -> HashMap<String, DateTime<Local>> {
    let VaultStatus::Open { last_used, .. } = &state.vault else {
        panic!("no vault is open");
    };
    last_used.clone()
}

#[gpui::test]
fn reading_moves_nothing_in_the_old_window(cx: &mut TestAppContext) {
    let state = cx.new(|_| open(mixed_vault()));
    state.update(cx, |state, cx| {
        state.set_search_query("nordhafen", cx);
        let id = id_of(state.document_for_test(), "NHD 100");
        state.select_entry(id.clone(), cx);
        let before = footprint(state);

        let vault = state.open_vault().expect("open");
        for place in [
            LibrarySelection::Trash,
            LibrarySelection::RecentlyUsed,
            LibrarySelection::Favorites,
        ] {
            vault.entries_in(&place, "");
            vault.entries_in(&place, "brenner");
        }
        vault.entry_times();
        vault.use_mark();
        state.known_vaults();
        vault.versions(&id, usize::MAX);
        vault.version(&id, 0);
        state.version_secret(&id, 0, VersionPart::Password, vault.id());

        assert_eq!(footprint(state), before);
        assert!(state.selection_is_explicit(), "the pick is still a pick");
    });
}

#[test]
fn known_vaults_say_how_far_each_is_from_being_read() {
    let mut state = AppState::default();
    assert!(state.known_vaults().is_empty());
    for path in [LOCKED_VAULT, VAULT, OTHER_VAULT] {
        state.remember_for_test(path);
    }
    state.open_for_test(PathBuf::from(OTHER_VAULT), document(Database::new()));
    state.park_for_test();
    state.open_for_test(PathBuf::from(VAULT), mixed_vault());
    let known = |path: &str, standing| KnownVault {
        path: PathBuf::from(path),
        standing,
        signed_out: false,
        decides: false,
    };
    assert_eq!(
        state.known_vaults(),
        [
            known(OTHER_VAULT, VaultStanding::Unlocked),
            known(VAULT, VaultStanding::Shown),
            known(LOCKED_VAULT, VaultStanding::Locked),
        ],
        "each vault once, although all three were opened before"
    );
}

#[test]
fn an_earlier_password_is_read_only_from_the_list_it_was_pointed_at_in() {
    let mut database = Database::new();
    let id = {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Mail");
        entry.set_protected(fields::PASSWORD, "first-pw");
        entry.id().to_string()
    };
    let mut state = open(document(database));
    let change = |state: &mut AppState, password: &str| {
        state
            .document_for_test()
            .change_entry(&id, |draft| {
                draft.password = Zeroizing::new(password.into())
            })
            .expect("changed");
    };
    change(&mut state, "second-pw");
    let vault = |state: &AppState| state.open_vault().expect("open").id();
    let seen = vault(&state);
    let read = |state: &AppState, seen| {
        state
            .version_secret(&id, 0, VersionPart::Password, seen)
            .map(|password| password.to_string())
    };
    assert_eq!(read(&state, seen).as_deref(), Some("first-pw"));

    // A sync brings another change while the list is on the screen. Number 0
    // is another password from here on.
    change(&mut state, "third-pw");
    assert_eq!(read(&state, seen), None, "the list is out of date");
    let seen = vault(&state);
    assert_eq!(read(&state, seen).as_deref(), Some("second-pw"));

    // The same file, unlocked again.
    let document = document(state.document_for_test().database().clone());
    state.open_for_test(PathBuf::from(VAULT), document);
    assert_eq!(read(&state, seen), None, "another session");
}

/// A version that came back is saved like every change. When nothing was
/// written, nothing is saved.
#[gpui::test]
fn a_version_that_came_back_is_saved(cx: &mut TestAppContext) {
    let state = cx.new(|_| open(mixed_vault()));
    state.update(cx, |state, cx| {
        let id = id_of(state.document_for_test(), "NHD 100");
        let password = |state: &AppState| {
            let password = state.password_for_entry(&id);
            password.map(|password| password.to_string())
        };
        let first = password(state);
        let change = |draft: &mut EntryDraft| draft.password = Zeroizing::new("new-pw".into());
        let changed = state.document_for_test().change_entry(&id, change);
        changed.expect("changed");
        let seen = |state: &AppState| {
            let vault = state.open_vault().expect("open");
            vault.versions(&id, 1).expect("versions").seen
        };
        let old = seen(state);
        let star = state.document_for_test().toggle_starred(&id);
        star.expect("a star");
        let came = state.bring_back_version(&id, 1, old, false, cx);
        assert_eq!(came.expect("there"), BroughtBack::Changed);
        assert!(matches!(state.save_status, SaveStatus::Idle));

        let came = state.bring_back_version(&id, 1, seen(state), false, cx);
        assert_eq!(came.expect("there"), BroughtBack::Done);
        assert!(password(state) == first);
        assert!(!matches!(state.save_status, SaveStatus::Idle), "a save");
    });
}

#[test]
fn a_snapshot_id_changes_with_the_vault_and_with_the_session() {
    let mut state = open(mixed_vault());
    let id = |state: &AppState| state.open_vault().expect("open").id();
    let first = id(&state);
    assert_eq!(id(&state), first);

    let mail = id_of(state.document_for_test(), "Mail");
    state.use_entry_for_test(&mail, Local::now());
    assert_eq!(id(&state), first, "using an entry changes no vault");

    state
        .document_for_test()
        .toggle_starred(&mail)
        .expect("starred");
    let second = id(&state);
    assert_ne!(second, first);
    assert!(second.same_session(first));

    let again = open(mixed_vault());
    assert!(!id(&again).same_session(first));
    assert!(AppState::default().open_vault().is_none());
}
