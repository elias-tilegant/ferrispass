//! The commands of the new surfaces, in one table.
//!
//! Quick Access, the menu bar item's menu and the menus of the main window
//! take their commands from here, and the command palette will once it is
//! built: what a command is called, its keys, where it appears, what it acts
//! on and when it is available. Each of them shows the same word for a
//! command, `action.<verb>.label` in `locales/action.yml`, so a command
//! never goes by two names. Where the word depends on what the command is
//! about, [`label_for`] knows it.
//!
//! Return runs the main action of the selected entry, which depends on what
//! the entry is and has ([`primary_command`]), and takes that action's word
//! ([`primary_label`]). Before some commands act on a production system the
//! surface asks, and the same press again is the answer. Which ones is
//! [`asks_first`], and is written down nowhere else.
//!
//! Nothing here binds a key or builds a menu. The surfaces do that, and the
//! old main window has its own bindings and menus in `src/app/actions.rs`.

#![forbid(unsafe_code)]

mod commands;
#[cfg(test)]
mod tests;

use gpui::SharedString;
use url::{ParseError, Url};

use crate::tr;

/// A command's stable name, `<area>.<verb>`: `entry.copy_password`,
/// `app.quit`. Its label is `action.<verb>.label`. The names are constants
/// on this type, such as [`CommandId::ENTRY_COPY_PASSWORD`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CommandId(&'static str);

impl CommandId {
    pub fn as_str(self) -> &'static str {
        self.0
    }

    /// Whether the command acts only on a row the user has had in view, and
    /// asks before it acts on a production system nobody picked
    /// ([`asks_first`]): every command that touches a secret, and Copy user
    /// name and Copy network, which sit on the key people press without
    /// looking. A command that is not in the table counts as one that does.
    pub fn waits_for_the_row(self) -> bool {
        [Self::ENTRY_COPY_USERNAME, Self::ENTRY_COPY_NETWORK].contains(&self)
            || command(self).is_none_or(|spec| spec.touches_secret)
    }
}

/// Where a command can appear.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    /// Quick Access, the panel that opens over any app, with the action list
    /// for the selected entry.
    Panel,
    /// The right-click menu of the menu bar item.
    StatusMenu,
    /// The main window: "More" on the page of an entry, with what has no
    /// other place there.
    MoreMenu,
    /// The menu of an entry in the list of the main window, for the right
    /// mouse button.
    EntryMenu,
    /// The same for an entry or a folder in the trash.
    TrashMenu,
    /// The menu of a folder in the sidebar.
    FolderMenu,
    /// The menu of a vault in the sidebar.
    VaultMenu,
    /// What adds a vault: under the plus at the head of the vaults, and at
    /// the foot of the switcher.
    AddVaultMenu,
}

impl Surface {
    /// The menus the right mouse button opens in the main window. Nothing is
    /// in them alone: whoever does not look there misses nothing.
    pub const OF_A_ROW: [Surface; 4] = [
        Self::EntryMenu,
        Self::TrashMenu,
        Self::FolderMenu,
        Self::VaultMenu,
    ];
}

/// What a command acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// The app as a whole.
    None,
    /// The selected entry.
    Entry,
    /// An entry or a folder in the trash.
    Trashed,
    /// A folder.
    Folder,
    /// A vault, open or locked.
    Vault,
    /// The window the command is given in.
    Window,
}

/// One command.
#[derive(Debug)]
pub struct CommandSpec {
    pub id: CommandId,
    /// The key `label` reads, kept as text so tests can check it.
    pub label_key: &'static str,
    /// The command's word in the UI language.
    pub label: fn() -> SharedString,
    /// The shortcuts, as GPUI key strings (`cmd-shift-c`), written the way
    /// `gpui::Keystroke` writes them back. On some entries they run another
    /// command, see [`keys_on`]. How a key looks on a keycap is up
    /// to whoever draws it.
    pub keys: &'static [&'static str],
    /// Where the command appears, in no particular order. A command without
    /// a surface is reached through another one.
    pub surfaces: &'static [Surface],
    pub target: TargetKind,
    /// Whether the command can be used in this situation.
    pub enabled: fn(&CommandCtx) -> Enablement,
    /// Whether the command reads a password, a one-time code or one of the
    /// numbers of a card, or hands one on. Quick Access runs such a command,
    /// Copy user name and Copy network only on a row that has been in view
    /// for a moment ([`CommandId::waits_for_the_row`]).
    pub touches_secret: bool,
}

/// Whether a command can be used right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enablement {
    Enabled,
    /// Shown, but it does nothing. The text is the key of the reason a
    /// surface shows instead, such as `menubar.sync.unlock_first`.
    Disabled(&'static str),
    /// Not shown, because it does not apply: the app is locked, nothing is
    /// selected, or the entry lacks what the command needs.
    Hidden,
}

/// Why a command asks before it acts on a production system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsksFirst {
    /// It signs in to one. The answer counts for the system until its vault
    /// locks.
    SignIn,
    /// The search is empty and nobody picked the row. The answer picks it.
    Unpicked,
}

/// What a command's availability depends on, as the surface asking sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandCtx {
    /// Every vault is locked. No command on an entry is offered then.
    pub locked: bool,
    /// The search field is empty, as it is when Quick Access opens.
    pub query_empty: bool,
    /// The selected entry, if any.
    pub selection: Option<Selection>,
}

/// The selected entry, as far as the commands care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub kind: SelectedKind,
    /// The user picked this row, with the arrow keys, Cmd+1 to Cmd+9 or a
    /// click. A row that is selected because it came first, or because it
    /// is the only match, is not picked.
    pub explicit: bool,
    pub url: UrlKind,
    pub has_password: bool,
    /// The entry has the host and the instance SAP GUI needs to connect.
    pub sap_connection: bool,
    pub has_otp: bool,
    pub has_username: bool,
}

/// What the selected entry is, as far as its main action goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectedKind {
    /// An SAP system, `production` when it has the production role.
    Sap {
        production: bool,
    },
    /// Remote access, or a server.
    Remote,
    /// A Wi-Fi network, which always has a name.
    Wifi,
    /// A card, which always has a number, with what else there is to copy.
    Card {
        pin: bool,
        security_code: bool,
    },
    Web,
}

impl SelectedKind {
    pub fn is_production(self) -> bool {
        matches!(self, SelectedKind::Sap { production: true })
    }
}

/// What the selected entry's address field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UrlKind {
    /// Nothing, or only spaces.
    Empty,
    /// An http or https address with a host. An address without a scheme,
    /// such as `github.com/login`, counts too: it opens as https, as in the
    /// main window.
    Web,
    /// Anything else: `ftp:`, `javascript:`, `file:` and other schemes, and
    /// text that is no address. It can be copied but is never opened. URL
    /// rules read `localhost:8080` as the scheme `localhost`, so a host and
    /// port without `https://` lands here as well.
    Other,
}

impl UrlKind {
    pub fn of(url: &str) -> UrlKind {
        let url = url.trim();
        if url.is_empty() {
            return UrlKind::Empty;
        }
        let parsed = match Url::parse(url) {
            Err(ParseError::RelativeUrlWithoutBase) => Url::parse(&format!("https://{url}")),
            parsed => parsed,
        };
        match parsed {
            Ok(parsed)
                if matches!(parsed.scheme(), "http" | "https") && parsed.host().is_some() =>
            {
                UrlKind::Web
            }
            _ => UrlKind::Other,
        }
    }
}

/// What the word of a command depends on, besides the main action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wording {
    /// The entry is a favorite.
    pub starred: bool,
    /// The vault has its trash switched off, so whatever is deleted in it is
    /// gone.
    pub trash_is_off: bool,
}

/// The word for a command in the menu of what it is about.
pub fn label_for(spec: &CommandSpec, wording: Wording) -> SharedString {
    match spec.id {
        CommandId::ENTRY_FAVORITE if wording.starred => tr!("action.favorite.remove"),
        CommandId::ENTRY_FAVORITE => tr!("action.favorite.add"),
        CommandId::ENTRY_TO_TRASH | CommandId::FOLDER_TO_TRASH if wording.trash_is_off => {
            tr!("action.delete_forever.label")
        }
        _ => (spec.label)(),
    }
}

/// Every command, in the order a list of them shows them.
pub fn commands() -> &'static [CommandSpec] {
    commands::COMMANDS
}

/// The command with this name.
pub fn command(id: CommandId) -> Option<&'static CommandSpec> {
    commands().iter().find(|spec| spec.id == id)
}

/// What the keys of `command` do on an entry of this kind. A card has other
/// values under the keys for the user name, the password and the one-time
/// code, and a Wi-Fi network its name under those for the user name. Whoever
/// binds the keys of a copy asks here which one was meant.
pub fn by_the_same_keys(command: CommandId, kind: SelectedKind) -> CommandId {
    match (command, kind) {
        (CommandId::ENTRY_COPY_USERNAME, SelectedKind::Wifi) => CommandId::ENTRY_COPY_NETWORK,
        (CommandId::ENTRY_COPY_USERNAME, SelectedKind::Card { .. }) => CommandId::ENTRY_COPY_NUMBER,
        (CommandId::ENTRY_COPY_PASSWORD, SelectedKind::Card { pin: true, .. }) => {
            CommandId::ENTRY_COPY_PIN
        }
        (
            CommandId::ENTRY_COPY_CODE,
            SelectedKind::Card {
                security_code: true,
                ..
            },
        ) => CommandId::ENTRY_COPY_SECURITY_CODE,
        (command, _) => command,
    }
}

/// The keys that run `spec` on an entry of this kind, for whoever shows them.
/// None where they run another command there, see [`by_the_same_keys`]: a
/// network can have a user name as well, and that is copied without keys.
pub fn keys_on(spec: &CommandSpec, kind: Option<SelectedKind>) -> &'static [&'static str] {
    let runs = kind.map_or(spec.id, |kind| by_the_same_keys(spec.id, kind));
    if runs == spec.id { spec.keys } else { &[] }
}

/// The command Return runs on this entry: signing in to an SAP system, opening
/// a web login's website, or copying the number of a card. An entry that lacks
/// what that takes, and any other entry, copies its password; one without a
/// password is shown in FerrisPass. So Return never promises what cannot work. Whether Return asks
/// first is [`asks_first`]'s answer for `entry.primary`, whichever command
/// this is, opening a website too.
pub fn primary_command(selection: &Selection) -> CommandId {
    match selection.kind {
        SelectedKind::Sap { .. } if selection.sap_connection && selection.has_password => {
            CommandId::ENTRY_SAP_LOGIN
        }
        SelectedKind::Web if selection.url == UrlKind::Web => CommandId::ENTRY_OPEN_WEBSITE,
        SelectedKind::Card { .. } => CommandId::ENTRY_COPY_NUMBER,
        _ if selection.has_password => CommandId::ENTRY_COPY_PASSWORD,
        _ => CommandId::ENTRY_SHOW_IN_APP,
    }
}

/// Return's word for this entry: the word of its main action, Sign in, Open
/// website, Copy card number, Copy password or Show in FerrisPass. Wherever an entry is in view,
/// Return goes by this word. `entry.primary`'s own word is for lists of
/// shortcuts, where there is no entry to name an action for.
pub fn primary_label(selection: &Selection) -> SharedString {
    // Every main action is a row in the table; the tests make sure of it.
    command(primary_command(selection))
        .map_or_else(|| tr!("action.primary.label"), |spec| (spec.label)())
}

/// Whether `command` asks before it acts on the selected entry, because that
/// is a production system, and why. See `asks_first` in `commands.rs`.
pub fn asks_first(command: CommandId, ctx: &CommandCtx) -> Option<AsksFirst> {
    commands::asks_first(command, ctx)
}

/// The commands `surface` shows in this situation, in table order, each with
/// its availability. Hidden commands are left out.
pub fn for_surface(
    surface: Surface,
    ctx: &CommandCtx,
) -> impl Iterator<Item = (&'static CommandSpec, Enablement)> + use<> {
    let ctx = *ctx;
    commands()
        .iter()
        .filter(move |spec| spec.surfaces.contains(&surface))
        .filter_map(move |spec| match (spec.enabled)(&ctx) {
            Enablement::Hidden => None,
            enablement => Some((spec, enablement)),
        })
}
