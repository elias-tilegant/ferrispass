//! The sidebar: its places, its folders, its vaults and its foot.

use std::path::Path;

use super::*;
use crate::app::{SyncFailure, SyncQuestion};

use crate::keepass::limits::{Argon2Variant, KdfCost};
use crate::ui::windows::panel::tests::run_in_own_home;

/// The rows as they read: heads in brackets, folders set in, counts and
/// signs behind the names, and three dots behind one that is written now.
pub(super) fn rows(window: &Window) -> Vec<String> {
    window
        .vm
        .sidebar()
        .expect("a sidebar")
        .rows
        .iter()
        .map(|row| {
            if let SidebarItem::Head(_) = row.item {
                return format!("[{}]", row.name);
            }
            let mut said = format!("{}{}", "  ".repeat(row.indent), row.name);
            if let Some(count) = row.count {
                said += &format!(" {count}");
            }
            if let Some(end) = row.end {
                said += &format!(" {end:?}");
            }
            if row.current {
                said += " *";
            }
            if row.naming {
                said += " ...";
            }
            said
        })
        .collect()
}

#[test]
fn folders_stand_in_the_middle_below_the_vault_and_its_places() {
    in_german(|| {
        let window = open(consultant());
        assert_eq!(
            rows(&window),
            [
                "Beratung",
                "Alle Einträge 11 *",
                "Favoriten 1",
                "Zuletzt benutzt",
                "[Ordner]",
                "Brenner GmbH 2",
                "Nordhafen AG 8",
                "[Tresore]",
                "Tresor hinzufügen",
                "Sicherheit 9",
                "Papierkorb 0",
            ]
        );
        let sidebar = window.vm.sidebar().expect("a sidebar");
        let zones: Vec<Zone> = sidebar.rows.iter().map(|row| row.zone).collect();
        assert_eq!(zones[..4], [Zone::Top; 4]);
        assert_eq!(zones[4..9], [Zone::Middle; 5]);
        assert_eq!(zones[9..], [Zone::Foot; 2]);
        // The vault is no place in itself.
        let top = sidebar.groups.iter().filter(|it| it.zone == Zone::Top);
        let top: Vec<_> = top.map(|it| (it.head, it.rows.clone())).collect();
        assert_eq!(top, [(None, 0..1), (None, 1..4)]);
        assert_eq!(sidebar.rows[1].among, (0, 3));
    });
}

#[test]
fn a_vault_without_folders_offers_the_first_one() {
    let window = open(vault(|root| {
        new("Mail").login("nora").add(root);
    }));
    assert_eq!(
        rows(&window),
        [
            "Beratung",
            "All entries 1 *",
            "Favorites 0",
            "Recently used",
            "[Folders]",
            "New folder",
            "[Vaults]",
            "Add vault",
            "Security",
            "Trash 0",
        ]
    );
    // With nothing to put into one there is no talk of folders yet.
    let window = open(vault(|_| {}));
    assert_eq!(rows(&window)[3..5], ["Recently used", "[Vaults]"]);
}

/// After a menu or a name the keyboard goes back to the part of the sidebar it
/// was in. There is a row for it in each, also in a vault without anything in
/// it whose trash is switched off.
#[test]
fn every_part_of_the_sidebar_has_a_row() {
    let mut window = open(vault(|_| {}));
    for trash_is_on in [true, false] {
        window.change(|document| {
            document.synced_for_test(|vault| {
                vault.meta.recyclebin_enabled = Some(trash_is_on);
            });
        });
        window.refresh();
        assert_eq!(window.vm.trash_is_off(), !trash_is_on);
        let sidebar = window.vm.sidebar().expect("a sidebar");
        for zone in [Zone::Top, Zone::Middle, Zone::Foot] {
            let mut rows = sidebar.rows.iter().filter(|row| row.zone == zone);
            assert!(
                rows.any(|row| !matches!(row.item, SidebarItem::Head(_))),
                "{zone:?}, with the trash: {trash_is_on}"
            );
        }
    }
}

#[test]
fn only_an_unfolded_folder_shows_what_is_in_it() {
    let nested = |expanded: bool| {
        vault(move |root| {
            let mut travel = root.add_group();
            travel.name = "Reisen".into();
            travel.is_expanded = expanded;
            new("Bahn").login("nora").add(&mut travel);
            folder(&mut travel, "Alt", |old| {
                new("Fähre").login("nora").add(old);
            });
        })
    };
    let mut window = open(nested(true));
    assert_eq!(rows(&window)[5..7], ["Reisen 2 Unfolded", "  Alt 1"]);
    window.go_to_folder("Alt");
    assert_eq!(rows(&window)[6], "  Alt 1 *");

    let window = open(nested(false));
    assert_eq!(rows(&window)[5..7], ["Reisen 2 Folded", "[Vaults]"]);
}

/// Customers are what somebody called that, and the head says their word for
/// it. It never comes from what the entries hold.
#[test]
fn customers_stand_under_their_own_head_only_when_a_folder_is_called_that() {
    in_german(|| {
        let with = |name: &'static str, loose: bool| {
            open(vault(move |root| {
                folder(root, "Familie", |family| {
                    new("WLAN").password("pw").add(family);
                });
                folder(root, name, |customers| {
                    if loose {
                        new("Preisliste").notes("2027").add(customers);
                    }
                    folder(customers, "Nordhafen AG", |nordhafen| {
                        new("NHP 100").login("N.WEISS").add(nordhafen);
                        folder(nordhafen, "Archiv", |_| {});
                    });
                });
            }))
        };
        for name in ["Kunden", "kunden", "Customers"] {
            let head = format!("[{name}]");
            assert_eq!(
                rows(&with(name, false))[4..9],
                [
                    head.as_str(),
                    "Nordhafen AG 1 Unfolded",
                    "  Archiv 0",
                    "[Ordner]",
                    "Familie 1",
                ],
                "{name}"
            );
        }
        assert_eq!(
            rows(&with("Kunden", true))[4..7],
            ["[Kunden]", "Alle Kunden 2", "Nordhafen AG 1 Unfolded"],
            "the entry beside the customers can be reached"
        );
        assert_eq!(
            rows(&with("Kunden alt", false))[4..8],
            [
                "[Ordner]",
                "Familie 1",
                "Kunden alt 1 Unfolded",
                "  Nordhafen AG 1 Unfolded",
            ]
        );
        assert!(!rows(&open(consultant())).contains(&"[Kunden]".to_string()));
    });
}

#[test]
fn a_locked_vault_carries_the_shut_chest() {
    in_german(|| {
        let mut state = AppState::default();
        for path in [VAULT, LOCKED_VAULT, OTHER_VAULT] {
            state.remember_for_test(path);
        }
        state.open_for_test(PathBuf::from(OTHER_VAULT), household());
        state.park_for_test();
        state.open_for_test(PathBuf::from(VAULT), consultant());
        let mut window = open(consultant());
        window.state = state;
        window.refresh();
        assert_eq!(rows(&window)[0], "Beratung", "over all that is in it");
        assert_eq!(
            rows(&window)[7..11],
            [
                "[Weitere Tresore]",
                "Archiv ShutChest",
                "Privat",
                "Sicherheit 15"
            ],
            "by name, and the shown one is not there once more"
        );
        let sidebar = window.vm.sidebar().expect("a sidebar");
        let shown: Vec<_> = (sidebar.rows.iter())
            .filter(|row| row.shown)
            .map(|row| (row.zone, row.accessible_name()))
            .collect();
        assert_eq!(shown, [(Zone::Top, "Beratung, angezeigt".into())]);
        assert_eq!(sidebar.rows[9].accessible_name(), "Privat");
        assert_eq!(sidebar.rows[8].accessible_name(), "Archiv, gesperrt");
        assert_eq!(
            sidebar.rows[9].item,
            SidebarItem::Vault {
                path: PathBuf::from(OTHER_VAULT),
                standing: crate::app::read::VaultStanding::Unlocked,
            }
        );
    });
}

/// One that others get to says so, shown or not, and its page does.
#[test]
fn a_shared_vault_says_so() {
    if !run_in_own_home(module_path!(), "a_shared_vault_says_so") {
        return;
    }
    in_german(|| {
        let mut window = open(consultant());
        window.state = AppState::default();
        (window.state).open_for_test(PathBuf::from(OTHER_VAULT), household());
        window.state.park_for_test();
        (window.state).open_for_test(PathBuf::from(VAULT), consultant());
        for (shared, own) in [(VAULT, OTHER_VAULT), (OTHER_VAULT, VAULT)] {
            AppState::share_no_more_for_test(Path::new(own));
            AppState::share_for_test(Path::new(shared));
            window.vm = MainWindowVm::default();
            window.refresh();
            let sidebar = window.vm.sidebar().expect("a sidebar");
            assert_eq!(sidebar.shared, shared == VAULT);
            let said: Vec<_> = (sidebar.rows.iter())
                .filter(|row| row.shared)
                .map(|row| row.accessible_name())
                .collect();
            let name = match shared {
                VAULT => "Beratung, geteilt, angezeigt",
                _ => "Privat, geteilt",
            };
            assert_eq!(said, [name]);
        }
    });
}

/// What it would be told from is not there.
#[test]
fn the_only_vault_has_no_mark() {
    let window = open(household());
    let rows = &window.vm.sidebar().expect("a sidebar").rows;
    let vaults = |row: &&SidebarRow| matches!(row.item, SidebarItem::Vault { .. });
    let vaults: Vec<bool> = rows.iter().filter(vaults).map(|row| row.shown).collect();
    assert_eq!(vaults, [false]);
}

#[test]
fn vaults_with_numbers_stand_as_in_finder() {
    let mut window = open(household());
    for number in [10, 2, 11, 1] {
        let path = format!("/nonexistent/Client {number}.kdbx");
        window.state.remember_for_test(&path);
    }
    window.refresh();
    let vaults = rows(&window).into_iter();
    let vaults = vaults.filter(|name| name.starts_with("Client"));
    let counted = [1, 2, 10, 11].map(|number| format!("Client {number} ShutChest"));
    assert_eq!(vaults.collect::<Vec<_>>(), counted);
}

#[test]
fn two_vaults_of_one_name_say_the_folder_they_are_in() {
    let mut window = open(household());
    for path in [
        "/nonexistent/a/Beratung.kdbx",
        "/nonexistent/b/Beratung.kdbx",
    ] {
        window.state.remember_for_test(path);
    }
    window.refresh();
    let names: Vec<String> = rows(&window)
        .into_iter()
        .filter(|name| name.starts_with("Beratung"))
        .collect();
    assert_eq!(
        names,
        [
            "Beratung in ferrispass-window-tests",
            "Beratung in a ShutChest",
            "Beratung in b ShutChest",
        ]
    );
}

#[test]
fn the_foot_says_how_the_sync_stands_and_a_failed_save_comes_first() {
    in_german(|| {
        let at = Local::now();
        let time = crate::i18n::fmt::time(&at);
        let failed = || SyncStatus::Failed(SyncFailure::Other.into());
        let asks = |about| SyncStatus::Question {
            about,
            revision: "geheim".into(),
        };
        let cost = SyncQuestion::Cost {
            here: None,
            there: KdfCost {
                variant: Argon2Variant::Argon2id,
                memory: 256 * 1024 * 1024,
                iterations: 160,
                parallelism: 4,
            },
            put_off: false,
        };
        for (save, sync, state, text) in [
            (
                SaveStatus::Idle,
                SyncStatus::Disconnected,
                SyncState::Silent,
                None,
            ),
            (SaveStatus::Saved, SyncStatus::Idle, SyncState::Silent, None),
            (
                SaveStatus::Saved,
                SyncStatus::Synced { at, auto_merged: 0 },
                SyncState::UpToDate(at),
                Some(format!("Aktuell, {time}")),
            ),
            (
                SaveStatus::Saving,
                SyncStatus::Syncing,
                SyncState::Running,
                Some("Abgleich läuft …".into()),
            ),
            (
                SaveStatus::Idle,
                SyncStatus::Reconnect,
                SyncState::SignInNeeded,
                Some("Anmeldung nötig".into()),
            ),
            (
                SaveStatus::Idle,
                failed(),
                SyncState::Failed(SyncFailure::Other),
                Some("Nicht abgeglichen".into()),
            ),
            (
                SaveStatus::Idle,
                asks(cost),
                SyncState::Asks(cost),
                Some("Entscheidung nötig".into()),
            ),
            // The copy has another password. There is nothing to choose.
            (
                SaveStatus::Idle,
                asks(SyncQuestion::OtherPassword),
                SyncState::Asks(SyncQuestion::OtherPassword),
                Some("Nicht abgeglichen".into()),
            ),
            // It goes on by itself, so the vault gets no mark.
            (
                SaveStatus::Idle,
                SyncStatus::Waiting,
                SyncState::Waiting,
                Some("Abgleich beim Sichern".into()),
            ),
            (
                SaveStatus::Failed("/Volumes/geheim".into()),
                SyncStatus::Waiting,
                SyncState::NotSaved,
                Some("Nicht gesichert".into()),
            ),
            (
                SaveStatus::Failed("/Volumes/geheim".into()),
                failed(),
                SyncState::NotSaved,
                Some("Nicht gesichert".into()),
            ),
        ] {
            let mut window = open(household());
            window.state.set_status_for_test(save, sync);
            window.refresh();
            let sidebar = window.vm.sidebar().expect("a sidebar");
            assert_eq!(sidebar.sync, state);
            assert_eq!(sidebar.sync_text.as_deref(), text.as_deref());
            let vault = sidebar
                .rows
                .iter()
                .find(|row| row.name == "Beratung")
                .expect("the vault");
            let sign = match state {
                SyncState::SignInNeeded => EndSign::SignIn,
                _ => EndSign::Attention,
            };
            assert_eq!(vault.end, state.needs_somebody().then_some(sign));
        }
    });
}

/// With large text the foot of the smallest window has room for eleven letters
/// beside its two tools, and for twelve in the lighter type of a sync that
/// runs. A state that needs more has fewer words for it.
#[test]
fn every_state_of_the_sync_has_words_for_little_room() {
    let cost = KdfCost {
        variant: Argon2Variant::Argon2id,
        memory: 256 * 1024 * 1024,
        iterations: 160,
        parallelism: 4,
    };
    for language in Language::ALL {
        shown_in::with(language, || {
            for state in [
                SyncState::Silent,
                SyncState::UpToDate(Local::now()),
                SyncState::Running,
                SyncState::Saving,
                SyncState::SignInNeeded,
                SyncState::Asks(SyncQuestion::OtherPassword),
                SyncState::Asks(SyncQuestion::Cost {
                    here: None,
                    there: cost,
                    put_off: false,
                }),
                SyncState::Failed(SyncFailure::Other),
                SyncState::Waiting,
                SyncState::Undecided,
                SyncState::Offline,
                SyncState::NotSaved,
            ] {
                let shortest = state.shorter().pop();
                let words = shortest.or(state.text()).unwrap_or_default();
                let letters = words.chars().count();
                let runs = matches!(state, SyncState::Running | SyncState::Saving);
                let room = if runs { 12 } else { 11 };
                assert!(letters <= room, "{language:?}, {state:?}: {letters}");
            }
        });
    }
}

/// On a train nothing is wrong with the vault, and nobody has to do anything.
/// Nor while Microsoft wants a pause. Any other reason is a fault.
#[test]
fn a_sync_without_a_network_is_no_fault() {
    in_german(|| {
        for why in [
            SyncFailure::Offline,
            SyncFailure::FileGone,
            SyncFailure::NoAccess,
            SyncFailure::MayNotChange,
            SyncFailure::NoRoom,
            SyncFailure::Paused,
            SyncFailure::CopyUnreadable,
            SyncFailure::CannotMerge,
            SyncFailure::Other,
        ] {
            let is_no_fault = [SyncFailure::Offline, SyncFailure::Paused].contains(&why);
            let (state, text) = match why {
                SyncFailure::Offline => (SyncState::Offline, "Offline"),
                why => (SyncState::Failed(why), "Nicht abgeglichen"),
            };
            let mut window = open(household());
            window
                .state
                .set_status_for_test(SaveStatus::Saved, SyncStatus::Failed(why.into()));
            window.refresh();
            let sidebar = window.vm.sidebar().expect("a sidebar");
            assert_eq!(
                (sidebar.sync, sidebar.sync_text.as_deref()),
                (state, Some(text))
            );
            let vault = sidebar.rows.iter().find(|row| row.name == "Beratung");
            let sign = vault.expect("the vault").end;
            assert_eq!(sign.is_none(), is_no_fault, "{why:?}");
            // What is saved here is not held back either.
            assert_eq!(state.needs_somebody(), sign.is_some());
        }
    });
}
