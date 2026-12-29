//! The table. A new command gets a name below, a row in `COMMANDS` and a
//! label in `locales/action.yml`; the tests check that the three agree.

use super::{
    AsksFirst, CommandCtx, CommandId, CommandSpec, Enablement, SelectedKind, Selection, Surface,
    TargetKind, UrlKind, primary_command,
};
use crate::tr;

impl CommandId {
    pub const ENTRY_PRIMARY: CommandId = CommandId("entry.primary");
    pub const ENTRY_SAP_LOGIN: CommandId = CommandId("entry.sap_login");
    pub const ENTRY_OPEN_WEBSITE: CommandId = CommandId("entry.open_website");
    pub const ENTRY_COPY_PASSWORD: CommandId = CommandId("entry.copy_password");
    pub const ENTRY_COPY_USERNAME: CommandId = CommandId("entry.copy_username");
    pub const ENTRY_COPY_CODE: CommandId = CommandId("entry.copy_code");
    pub const ENTRY_COPY_NETWORK: CommandId = CommandId("entry.copy_network");
    pub const ENTRY_COPY_NUMBER: CommandId = CommandId("entry.copy_number");
    pub const ENTRY_COPY_PIN: CommandId = CommandId("entry.copy_pin");
    pub const ENTRY_COPY_SECURITY_CODE: CommandId = CommandId("entry.copy_security_code");
    pub const ENTRY_COPY_URL: CommandId = CommandId("entry.copy_url");
    pub const ENTRY_OPEN_URL: CommandId = CommandId("entry.open_url");
    pub const ENTRY_SHOW_IN_APP: CommandId = CommandId("entry.show_in_app");
    pub const ENTRY_EDIT: CommandId = CommandId("entry.edit");
    pub const ENTRY_FAVORITE: CommandId = CommandId("entry.favorite");
    pub const ENTRY_TYPE: CommandId = CommandId("entry.type_elsewhere");
    pub const ENTRY_DUPLICATE: CommandId = CommandId("entry.duplicate");
    pub const ENTRY_MOVE: CommandId = CommandId("entry.move_entry");
    pub const ENTRY_HIDE_NOTICE: CommandId = CommandId("entry.hide_notice");
    pub const ENTRY_TO_TRASH: CommandId = CommandId("entry.to_trash");
    pub const TRASH_RESTORE: CommandId = CommandId("trash.restore");
    pub const TRASH_DELETE_FOREVER: CommandId = CommandId("trash.delete_forever");
    pub const FOLDER_NEW: CommandId = CommandId("folder.new_folder");
    pub const FOLDER_RENAME: CommandId = CommandId("folder.rename");
    pub const FOLDER_TO_TRASH: CommandId = CommandId("folder.folder_to_trash");
    pub const VAULT_SHOW: CommandId = CommandId("vault.show_vault");
    pub const VAULT_UNLOCK: CommandId = CommandId("vault.unlock");
    pub const VAULT_SIGN_IN: CommandId = CommandId("vault.sign_in_vault");
    pub const VAULT_SYNC: CommandId = CommandId("vault.sync_vault");
    pub const VAULT_SETTINGS: CommandId = CommandId("vault.vault_settings");
    pub const VAULT_NEW: CommandId = CommandId("vault.new_vault");
    pub const VAULT_OPEN_FILE: CommandId = CommandId("vault.open_vault_file");
    pub const VAULT_ADD_SHAREPOINT: CommandId = CommandId("vault.add_sharepoint");
    pub const APP_NEW_ENTRY: CommandId = CommandId("app.new_entry");
    pub const APP_GENERATE_PASSWORD: CommandId = CommandId("app.generate_password");
    pub const APP_QUICK_ACCESS: CommandId = CommandId("app.quick_access");
    pub const APP_OPEN: CommandId = CommandId("app.open");
    pub const APP_SYNC_NOW: CommandId = CommandId("app.sync_now");
    pub const APP_CLEAR_COPY: CommandId = CommandId("app.clear_copy");
    pub const APP_LOCK_ALL: CommandId = CommandId("app.lock_all");
    pub const APP_SETTINGS: CommandId = CommandId("app.settings");
    pub const APP_QUIT: CommandId = CommandId("app.quit");
    pub const PANEL_CLOSE: CommandId = CommandId("panel.close");
}

pub(super) static COMMANDS: &[CommandSpec] = &[
    // Return runs the main action of the selected entry, which depends on
    // what the entry is and has. Its own word is for lists of shortcuts;
    // with an entry in view, primary_label gives the main action's word
    // instead.
    CommandSpec {
        id: CommandId::ENTRY_PRIMARY,
        label_key: "action.primary.label",
        label: || tr!("action.primary.label"),
        keys: &["enter"],
        surfaces: &[Surface::Panel, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: true,
    },
    // The main actions of SAP systems and web logins. They have no keys and
    // no surface of their own: Return reaches them through entry.primary.
    // Every other entry's main action is Copy password or Show in
    // FerrisPass, which have rows of their own.
    CommandSpec {
        id: CommandId::ENTRY_SAP_LOGIN,
        label_key: "action.sap_login.label",
        label: || tr!("action.sap_login.label"),
        keys: &[],
        surfaces: &[],
        target: TargetKind::Entry,
        enabled: sap_system,
        touches_secret: true,
    },
    CommandSpec {
        id: CommandId::ENTRY_OPEN_WEBSITE,
        label_key: "action.open_website.label",
        label: || tr!("action.open_website.label"),
        keys: &[],
        surfaces: &[],
        target: TargetKind::Entry,
        enabled: web_login,
        touches_secret: false,
    },
    // The copies in the order of their keys: Cmd+C is the harmless one, and
    // it takes Shift to copy a password and Option to copy a code.
    CommandSpec {
        id: CommandId::ENTRY_COPY_USERNAME,
        label_key: "action.copy_username.label",
        label: || tr!("action.copy_username.label"),
        keys: &["cmd-c"],
        surfaces: &[Surface::Panel, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: with_username,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::ENTRY_COPY_PASSWORD,
        label_key: "action.copy_password.label",
        label: || tr!("action.copy_password.label"),
        keys: &["cmd-shift-c"],
        surfaces: &[Surface::Panel, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: with_password,
        touches_secret: true,
    },
    CommandSpec {
        id: CommandId::ENTRY_COPY_CODE,
        label_key: "action.copy_code.label",
        label: || tr!("action.copy_code.label"),
        keys: &["alt-cmd-c"],
        surfaces: &[Surface::Panel, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: with_one_time_code,
        touches_secret: true,
    },
    // These four take the keys of the three above on a Wi-Fi network and on a
    // card, see `by_the_same_keys`. The name of a network is no secret:
    // every phone nearby lists it.
    CommandSpec {
        id: CommandId::ENTRY_COPY_NETWORK,
        label_key: "action.copy_network.label",
        label: || tr!("action.copy_network.label"),
        keys: &["cmd-c"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Entry,
        enabled: wifi,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::ENTRY_COPY_NUMBER,
        label_key: "action.copy_number.label",
        label: || tr!("action.copy_number.label"),
        keys: &["cmd-c"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Entry,
        enabled: card,
        touches_secret: true,
    },
    CommandSpec {
        id: CommandId::ENTRY_COPY_PIN,
        label_key: "action.copy_pin.label",
        label: || tr!("action.copy_pin.label"),
        keys: &["cmd-shift-c"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Entry,
        enabled: card_with_a_pin,
        touches_secret: true,
    },
    CommandSpec {
        id: CommandId::ENTRY_COPY_SECURITY_CODE,
        label_key: "action.copy_security_code.label",
        label: || tr!("action.copy_security_code.label"),
        keys: &["alt-cmd-c"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Entry,
        enabled: card_with_a_security_code,
        touches_secret: true,
    },
    CommandSpec {
        id: CommandId::ENTRY_COPY_URL,
        label_key: "action.copy_url.label",
        label: || tr!("action.copy_url.label"),
        keys: &["cmd-shift-l"],
        surfaces: &[Surface::Panel, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: with_address,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::ENTRY_OPEN_URL,
        label_key: "action.open_url.label",
        label: || tr!("action.open_url.label"),
        keys: &["alt-enter"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Entry,
        enabled: with_web_address,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::ENTRY_SHOW_IN_APP,
        label_key: "action.show_in_app.label",
        label: || tr!("action.show_in_app.label"),
        keys: &["cmd-o"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    // The main window changes entries, folders and vaults with these. A key
    // means the entry that is shown, or the folder the keyboard is on in the
    // sidebar.
    CommandSpec {
        id: CommandId::ENTRY_EDIT,
        label_key: "action.edit.label",
        label: || tr!("action.edit.label"),
        keys: &["cmd-e"],
        surfaces: &[Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    // One command for both ways; `label_for` says which one it is.
    CommandSpec {
        id: CommandId::ENTRY_FAVORITE,
        label_key: "action.favorite.label",
        label: || tr!("action.favorite.label"),
        keys: &["cmd-d"],
        surfaces: &[Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    // Types the user and the password into the window somebody goes to next.
    CommandSpec {
        id: CommandId::ENTRY_TYPE,
        label_key: "action.type_elsewhere.label",
        label: || tr!("action.type_elsewhere.label"),
        keys: &["cmd-shift-t"],
        surfaces: &[Surface::MoreMenu, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: with_a_login,
        touches_secret: true,
    },
    CommandSpec {
        id: CommandId::ENTRY_DUPLICATE,
        label_key: "action.duplicate.label",
        label: || tr!("action.duplicate.label"),
        keys: &[],
        surfaces: &[Surface::MoreMenu, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::ENTRY_MOVE,
        label_key: "action.move_entry.label",
        label: || tr!("action.move_entry.label"),
        keys: &[],
        surfaces: &[Surface::MoreMenu, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    // On "Security" only, where the window knows whether there is a notice.
    CommandSpec {
        id: CommandId::ENTRY_HIDE_NOTICE,
        label_key: "action.hide_notice.label",
        label: || tr!("action.hide_notice.label"),
        keys: &[],
        surfaces: &[Surface::MoreMenu, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::ENTRY_TO_TRASH,
        label_key: "action.to_trash.label",
        label: || tr!("action.to_trash.label"),
        keys: &["cmd-backspace"],
        surfaces: &[Surface::MoreMenu, Surface::EntryMenu],
        target: TargetKind::Entry,
        enabled: any_entry,
        touches_secret: false,
    },
    // Return restores, as the main action of what is in the trash.
    CommandSpec {
        id: CommandId::TRASH_RESTORE,
        label_key: "action.restore.label",
        label: || tr!("action.restore.label"),
        keys: &["enter"],
        surfaces: &[Surface::TrashMenu],
        target: TargetKind::Trashed,
        enabled: unlocked,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::TRASH_DELETE_FOREVER,
        label_key: "action.delete_forever.label",
        label: || tr!("action.delete_forever.label"),
        keys: &[],
        surfaces: &[Surface::TrashMenu],
        target: TargetKind::Trashed,
        enabled: unlocked,
        touches_secret: false,
    },
    // Quick Access offers it where no entry is selected: a search without a
    // match, or a vault without an entry. It stands first there, since it is
    // what helps. Next to an entry the list is about that entry, and Cmd+N
    // still works. From the menu of a folder the entry comes into that folder.
    CommandSpec {
        id: CommandId::APP_NEW_ENTRY,
        label_key: "action.new_entry.label",
        label: || tr!("action.new_entry.label"),
        keys: &["cmd-n"],
        surfaces: &[Surface::Panel, Surface::FolderMenu],
        target: TargetKind::None,
        enabled: without_an_entry,
        touches_secret: false,
    },
    // Opens the generator the main window has, in the form for a new entry.
    // The password is made there; none comes back here.
    CommandSpec {
        id: CommandId::APP_GENERATE_PASSWORD,
        label_key: "action.generate_password.label",
        label: || tr!("action.generate_password.label"),
        keys: &["alt-cmd-g"],
        surfaces: &[Surface::Panel],
        target: TargetKind::None,
        enabled: unlocked,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::FOLDER_NEW,
        label_key: "action.new_folder.label",
        label: || tr!("action.new_folder.label"),
        keys: &["cmd-shift-n"],
        surfaces: &[Surface::FolderMenu],
        target: TargetKind::Folder,
        enabled: unlocked,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::FOLDER_RENAME,
        label_key: "action.rename.label",
        label: || tr!("action.rename.label"),
        keys: &["cmd-e"],
        surfaces: &[Surface::FolderMenu],
        target: TargetKind::Folder,
        enabled: unlocked,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::FOLDER_TO_TRASH,
        label_key: "action.folder_to_trash.label",
        label: || tr!("action.folder_to_trash.label"),
        keys: &["cmd-backspace"],
        surfaces: &[Surface::FolderMenu],
        target: TargetKind::Folder,
        enabled: unlocked,
        touches_secret: false,
    },
    // What a click on its row does. The window shows the first one for a vault
    // that is unlocked, and the other one for a locked vault.
    CommandSpec {
        id: CommandId::VAULT_SHOW,
        label_key: "action.show_vault.label",
        label: || tr!("action.show_vault.label"),
        keys: &[],
        surfaces: &[Surface::VaultMenu],
        target: TargetKind::Vault,
        enabled: always,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::VAULT_UNLOCK,
        label_key: "action.unlock.label",
        label: || tr!("action.unlock.label"),
        keys: &[],
        surfaces: &[Surface::VaultMenu],
        target: TargetKind::Vault,
        enabled: always,
        touches_secret: false,
    },
    // While Microsoft wants somebody to sign in again.
    CommandSpec {
        id: CommandId::VAULT_SIGN_IN,
        label_key: "action.sign_in_vault.label",
        label: || tr!("action.sign_in_vault.label"),
        keys: &[],
        surfaces: &[Surface::VaultMenu],
        target: TargetKind::Vault,
        enabled: unlocked,
        touches_secret: false,
    },
    // Only the vault that is shown, and only where it syncs.
    CommandSpec {
        id: CommandId::VAULT_SYNC,
        label_key: "action.sync_vault.label",
        label: || tr!("action.sync_vault.label"),
        keys: &["cmd-r"],
        surfaces: &[Surface::VaultMenu],
        target: TargetKind::Vault,
        enabled: unlocked,
        touches_secret: false,
    },
    // The settings have a page for each vault, also for one that is locked.
    CommandSpec {
        id: CommandId::VAULT_SETTINGS,
        label_key: "action.vault_settings.label",
        label: || tr!("action.vault_settings.label"),
        keys: &[],
        surfaces: &[Surface::VaultMenu],
        target: TargetKind::Vault,
        enabled: always,
        touches_secret: false,
    },
    // The ways to a vault that is not in the list of vaults.
    CommandSpec {
        id: CommandId::VAULT_NEW,
        label_key: "action.new_vault.label",
        label: || tr!("action.new_vault.label"),
        keys: &[],
        surfaces: &[Surface::AddVaultMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::VAULT_OPEN_FILE,
        label_key: "action.open_vault_file.label",
        label: || tr!("action.open_vault_file.label"),
        keys: &[],
        surfaces: &[Surface::AddVaultMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::VAULT_ADD_SHAREPOINT,
        label_key: "action.add_sharepoint.label",
        label: || tr!("action.add_sharepoint.label"),
        keys: &[],
        surfaces: &[Surface::AddVaultMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    // The menu bar item's menu lists the commands it offers in this order.
    CommandSpec {
        id: CommandId::APP_QUICK_ACCESS,
        label_key: "action.quick_access.label",
        label: || tr!("action.quick_access.label"),
        keys: &[],
        surfaces: &[Surface::StatusMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::APP_OPEN,
        label_key: "action.open.label",
        label: || tr!("action.open.label"),
        keys: &[],
        surfaces: &[Surface::Panel, Surface::StatusMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    // Syncs every unlocked vault that can. The menu bar item shows it only
    // where a vault syncs, which the situation here does not tell.
    CommandSpec {
        id: CommandId::APP_SYNC_NOW,
        label_key: "action.sync_now.label",
        label: || tr!("action.sync_now.label"),
        keys: &[],
        surfaces: &[Surface::StatusMenu],
        target: TargetKind::None,
        enabled: sync,
        touches_secret: false,
    },
    // Takes our copy off the clipboard. The menu bar item shows it only while
    // that copy is there. It reads no secret and hands none on.
    CommandSpec {
        id: CommandId::APP_CLEAR_COPY,
        label_key: "action.clear_copy.label",
        label: || tr!("action.clear_copy.label"),
        keys: &[],
        surfaces: &[Surface::StatusMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    // Hidden rather than disabled while everything is locked: there is
    // nothing to lock, and nothing to explain.
    CommandSpec {
        id: CommandId::APP_LOCK_ALL,
        label_key: "action.lock_all.label",
        label: || tr!("action.lock_all.label"),
        keys: &["cmd-l"],
        surfaces: &[Surface::Panel, Surface::StatusMenu, Surface::VaultMenu],
        target: TargetKind::None,
        enabled: unlocked,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::APP_SETTINGS,
        label_key: "action.settings.label",
        label: || tr!("action.settings.label"),
        keys: &["cmd-,"],
        surfaces: &[Surface::Panel, Surface::StatusMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::APP_QUIT,
        label_key: "action.quit.label",
        label: || tr!("action.quit.label"),
        keys: &["cmd-q"],
        surfaces: &[Surface::StatusMenu],
        target: TargetKind::None,
        enabled: always,
        touches_secret: false,
    },
    CommandSpec {
        id: CommandId::PANEL_CLOSE,
        label_key: "action.close.label",
        label: || tr!("action.close.label"),
        keys: &["cmd-w", "escape"],
        surfaces: &[Surface::Panel],
        target: TargetKind::Window,
        enabled: always,
        touches_secret: false,
    },
];

/// Whether `command` asks before it acts on a production system, and why.
///
/// Signing in always asks, however the row was selected. It asks once for
/// each system until the vault locks; which ones were answered is the
/// surface's to remember. From an empty search every command that touches a
/// secret, the copy of the user name and whatever Return does ask as well,
/// as long as nobody has picked the row with the arrow keys, Cmd+1 to Cmd+9
/// or a click. A production system that is selected because it came first, or
/// because it is the only entry, has not been picked.
///
/// Return is asked about as [`CommandId::ENTRY_PRIMARY`]. This is the one
/// place the rule is written down.
pub(super) fn asks_first(command: CommandId, ctx: &CommandCtx) -> Option<AsksFirst> {
    let selection = entry(ctx).filter(|selection| selection.kind.is_production())?;
    let by_return = command == CommandId::ENTRY_PRIMARY;
    let runs = if by_return {
        primary_command(selection)
    } else {
        command
    };
    let unpicked = ctx.query_empty && !selection.explicit;
    if runs == CommandId::ENTRY_SAP_LOGIN {
        Some(AsksFirst::SignIn)
    } else if unpicked && (by_return || runs.waits_for_the_row()) {
        Some(AsksFirst::Unpicked)
    } else {
        None
    }
}

/// Why a sync waits. The menu bar item shows it for the greyed out command.
const UNLOCK_FIRST: &str = "menubar.sync.unlock_first";

fn sync(ctx: &CommandCtx) -> Enablement {
    if ctx.locked {
        Enablement::Disabled(UNLOCK_FIRST)
    } else {
        Enablement::Enabled
    }
}

/// The selected entry, while the app is unlocked. Every command on an entry
/// starts here, so none of them is offered while the app is locked.
fn entry(ctx: &CommandCtx) -> Option<&Selection> {
    if ctx.locked {
        None
    } else {
        ctx.selection.as_ref()
    }
}

fn shown_if(applies: bool) -> Enablement {
    if applies {
        Enablement::Enabled
    } else {
        Enablement::Hidden
    }
}

// Signing in and opening the website are there only as an entry's main
// action, so `primary_command` says when they can work.

fn sap_system(ctx: &CommandCtx) -> Enablement {
    shown_if(
        entry(ctx)
            .is_some_and(|selection| primary_command(selection) == CommandId::ENTRY_SAP_LOGIN),
    )
}

fn web_login(ctx: &CommandCtx) -> Enablement {
    shown_if(
        entry(ctx)
            .is_some_and(|selection| primary_command(selection) == CommandId::ENTRY_OPEN_WEBSITE),
    )
}

fn any_entry(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some())
}

fn without_an_entry(ctx: &CommandCtx) -> Enablement {
    shown_if(!ctx.locked && ctx.selection.is_none())
}

fn with_password(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.has_password))
}

fn with_username(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.has_username))
}

fn with_a_login(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.has_username || selection.has_password))
}

fn with_one_time_code(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.has_otp))
}

fn wifi(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.kind == SelectedKind::Wifi))
}

fn card(ctx: &CommandCtx) -> Enablement {
    let is_card = |selection: &Selection| matches!(selection.kind, SelectedKind::Card { .. });
    shown_if(entry(ctx).is_some_and(is_card))
}

fn card_with_a_pin(ctx: &CommandCtx) -> Enablement {
    let has_pin =
        |selection: &Selection| matches!(selection.kind, SelectedKind::Card { pin: true, .. });
    shown_if(entry(ctx).is_some_and(has_pin))
}

fn card_with_a_security_code(ctx: &CommandCtx) -> Enablement {
    let has_code = |selection: &Selection| {
        let kind = selection.kind;
        matches!(
            kind,
            SelectedKind::Card {
                security_code: true,
                ..
            }
        )
    };
    shown_if(entry(ctx).is_some_and(has_code))
}

fn with_address(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.url != UrlKind::Empty))
}

/// Only http and https addresses are opened.
fn with_web_address(ctx: &CommandCtx) -> Enablement {
    shown_if(entry(ctx).is_some_and(|selection| selection.url == UrlKind::Web))
}

fn unlocked(ctx: &CommandCtx) -> Enablement {
    shown_if(!ctx.locked)
}

fn always(_: &CommandCtx) -> Enablement {
    Enablement::Enabled
}
