//! What the menus offer, for each thing they can be about.

use super::*;
use crate::app::read::VaultStanding;
use crate::app::registry::{CommandId, Surface, commands};

/// The words of a menu, with a line for what stands apart and the keys.
fn words(rows: &[MenuCommand]) -> Vec<String> {
    let mut words = Vec::new();
    for row in rows {
        if row.apart {
            words.push("-".into());
        }
        words.push(match row.keys {
            Some(keys) => format!("{} [{keys}]", row.label),
            None => row.label.to_string(),
        });
    }
    words
}

fn of(window: &Window, subject: &Subject) -> Vec<String> {
    words(&window.vm.commands_of(subject))
}

/// A system with everything has all of it, a note only what changes it, and
/// a password that Return copies stands in the menu once.
#[test]
fn the_menu_of_an_entry_has_what_goes_with_it() {
    let mut window = open(vault(|root| {
        new("NHP 100")
            .login("N.WEISS")
            .server("nhp.nordhafen.example")
            .field("SAP_CLIENT", "100")
            .url("https://nhp.nordhafen.example/start")
            .code()
            .starred()
            .add(root);
        new("Bank")
            .login("nora")
            .url("https://bank.example")
            .add(root);
        new("Wi-Fi").password("pw").add(root);
        new("Door").notes("It sticks.").add(root);
    }));
    window.pick("NHP 100");
    let everything = [
        "Sign in [enter]",
        "Type into another window [cmd-shift-t]",
        "-",
        "Copy user name [cmd-c]",
        "Copy password [cmd-shift-c]",
        "Copy code [alt-cmd-c]",
        "Copy address [cmd-shift-l]",
        "-",
        "Edit [cmd-e]",
        "Remove from favorites [cmd-d]",
        "Duplicate",
        "Move to folder…",
        "-",
        "Move to trash [cmd-backspace]",
    ];
    assert_eq!(of(&window, &Subject::Shown), everything);
    window.pick("Bank");
    assert_eq!(of(&window, &Subject::Shown)[0], "Open website [enter]");
    window.pick("Wi-Fi");
    assert_eq!(
        of(&window, &Subject::Shown)[..3],
        [
            "Type into another window [cmd-shift-t]",
            "-",
            "Copy password [cmd-shift-c]"
        ]
    );
    window.pick("Door");
    assert_eq!(
        of(&window, &Subject::Shown),
        [
            "Edit [cmd-e]",
            "Add to favorites [cmd-d]",
            "Duplicate",
            "Move to folder…",
            "-",
            "Move to trash [cmd-backspace]",
        ]
    );
}

/// "More" has what stands nowhere else on the page. Typing into another window
/// has no button there, so it is in here with its keys, where there is a user
/// name or a password to type.
#[test]
fn more_has_what_stands_nowhere_else_on_the_page() {
    let mut window = open(vault(|root| {
        new("NHP 100").login("N.WEISS").add(root);
        new("Wi-Fi").password("pw").add(root);
        new("Door").notes("It sticks.").add(root);
    }));
    let changes = [
        "Duplicate",
        "Move to folder…",
        "Move to trash [cmd-backspace]",
    ];
    for title in ["NHP 100", "Wi-Fi"] {
        window.pick(title);
        let more = words(&window.vm.more_commands());
        assert_eq!(more[0], "Type into another window [cmd-shift-t]", "{title}");
        assert_eq!(more[1..], changes, "{title}");
    }
    window.pick("Door");
    assert_eq!(words(&window.vm.more_commands()), changes);
}

#[test]
fn the_menu_goes_with_where_a_thing_is() {
    let mut window = open(vault(|root| {
        new("Mail").login("nora").add(root);
        folder(root, "Familie", |family| {
            new("WLAN").password("pw").add(family);
        });
    }));
    let Place::Group(id) = window.folder("Familie") else {
        panic!("a folder");
    };
    let folder = Subject::Folder(id.into());
    assert_eq!(
        of(&window, &folder),
        [
            "New entry [cmd-n]",
            "New folder [cmd-shift-n]",
            "-",
            "Rename [cmd-e]",
            "-",
            "Move to trash [cmd-backspace]",
        ]
    );
    // Nothing is selected, so there is nothing a menu could be about.
    assert!(of(&window, &Subject::Shown).is_empty());
    assert!(window.vm.more_commands().is_empty());

    let gone = window.delete("Mail");
    window.go_to(Place::Trash);
    window.vm.pick(&gone);
    window.refresh();
    let in_the_trash = ["Restore [enter]", "-", "Delete forever…"];
    assert_eq!(of(&window, &Subject::Shown), in_the_trash);
    assert!(window.vm.more_commands().is_empty());

    let Subject::Folder(id) = &folder else {
        unreachable!();
    };
    let key = window.vm.folder_key(id).expect("a live folder");
    window
        .change(|document| document.delete_group(key.as_str()))
        .expect("deleted");
    window.refresh();
    assert!(of(&window, &folder).is_empty(), "it is a line of the trash");
    window.vm.pick(&key);
    window.refresh();
    assert_eq!(of(&window, &Subject::Shown), in_the_trash);
}

/// Only what can be done with a vault that stands like this. The one that is
/// shown has no "Open", and a locked one only the way in and to its settings.
#[test]
fn the_menu_of_a_vault_goes_with_its_lock() {
    let mut window = open(household());
    window.state.remember_for_test(LOCKED_VAULT);
    window.refresh();
    let shown = Subject::Vault(VAULT.into());
    let locked = Subject::Vault(LOCKED_VAULT.into());
    assert_eq!(
        of(&window, &shown),
        ["Vault settings…", "Lock everything [cmd-l]"]
    );
    assert_eq!(of(&window, &locked), ["Unlock…", "-", "Vault settings…"]);
    assert_eq!(
        window.vm.name_of(&locked).as_deref(),
        Some("Archiv"),
        "VoiceOver says which one"
    );
    let synced = SyncStatus::Synced {
        at: now(),
        auto_merged: 0,
    };
    window.state.set_status_for_test(SaveStatus::Idle, synced);
    window.refresh();
    assert_eq!(
        of(&window, &shown),
        [
            "Sync now [cmd-r]",
            "-",
            "Vault settings…",
            "Lock everything [cmd-l]"
        ]
    );
    assert!(of(&window, &Subject::Vault("/gone.kdbx".into())).is_empty());
    let standing = |path: &str| {
        let rows = window.vm.sidebar().expect("places").rows.iter();
        rows.into_iter().find_map(|row| match &row.item {
            SidebarItem::Vault {
                path: own,
                standing,
            } if own.as_os_str() == path => Some(*standing),
            _ => None,
        })
    };
    assert_eq!(standing(VAULT), Some(VaultStanding::Shown));
}

/// Whoever never uses the right mouse button misses nothing: what is in the
/// menu of a row has a key as well, or stands in "More", or is a button on
/// the page, or what a click on the row does.
#[test]
fn nothing_is_only_in_the_menu_of_a_row() {
    let elsewhere = [
        CommandId::TRASH_DELETE_FOREVER,
        CommandId::VAULT_SHOW,
        CommandId::VAULT_UNLOCK,
        // The foot of the sidebar, for the vault that is shown.
        CommandId::VAULT_SIGN_IN,
        // The settings have a list of the vaults.
        CommandId::VAULT_SETTINGS,
    ];
    let mut seen = 0;
    for spec in commands() {
        if !Surface::OF_A_ROW
            .iter()
            .any(|menu| spec.surfaces.contains(menu))
        {
            continue;
        }
        seen += 1;
        let in_more = spec.surfaces.contains(&Surface::MoreMenu);
        assert!(
            !spec.keys.is_empty() || in_more || elsewhere.contains(&spec.id),
            "{} is only in there",
            spec.id.as_str()
        );
    }
    assert!(seen > elsewhere.len(), "the menus have commands");
}
