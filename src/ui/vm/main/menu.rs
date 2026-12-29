//! What the menus of the window offer: the commands of [`registry`] that go
//! with what a menu is about.
//!
//! "More" on the page has what stands nowhere else there. The menu of the
//! right mouse button has everything that can be done with its row, in parts
//! of what belongs together, and nothing that is only in there: each of its
//! commands has a key, a button on the page or a place in "More" as well.

use std::path::PathBuf;

use gpui::SharedString;

use super::detail::{DetailVm, Does, FieldId, FieldValue};
use super::index::ListKind;
use super::sidebar::{EndSign, SidebarItem, SyncState};
use super::{MainWindowVm, Page};
use crate::app::SyncQuestion;
use crate::app::read::VaultStanding;
use crate::app::registry::{
    CommandCtx, CommandId, CommandSpec, SelectedKind, Selection, Surface, UrlKind, Wording,
    command, for_surface, label_for,
};
use crate::launch::sap::KEY_USER;
use crate::tr;

/// What the menu of a row is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// The entry or the deleted folder that is shown.
    Shown,
    /// A folder of the sidebar.
    Folder(SharedString),
    Vault(PathBuf),
    /// A vault that is not in the list yet.
    NewVault,
    /// The accounts somebody has to sign in with again.
    Accounts,
}

/// A command in a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuCommand {
    pub id: CommandId,
    pub label: SharedString,
    /// The key that does the same.
    pub keys: Option<&'static str>,
    /// Whether it is on, for one that a check mark stands before then.
    pub chosen: Option<bool>,
    /// A line stands before it: what comes now is of another kind.
    pub apart: bool,
}

/// What belongs together in the menu of a row, in this order: what it is
/// there for, what can be copied, what changes it, and what takes it away.
fn part(id: CommandId) -> u8 {
    match id {
        CommandId::ENTRY_COPY_USERNAME
        | CommandId::ENTRY_COPY_PASSWORD
        | CommandId::ENTRY_COPY_CODE
        | CommandId::ENTRY_COPY_URL => 1,
        CommandId::ENTRY_EDIT
        | CommandId::ENTRY_FAVORITE
        | CommandId::ENTRY_DUPLICATE
        | CommandId::ENTRY_MOVE
        | CommandId::ENTRY_HIDE_NOTICE
        | CommandId::FOLDER_RENAME
        | CommandId::VAULT_SETTINGS
        | CommandId::APP_LOCK_ALL => 2,
        CommandId::ENTRY_TO_TRASH
        | CommandId::FOLDER_TO_TRASH
        | CommandId::TRASH_DELETE_FOREVER => 3,
        _ => 0,
    }
}

/// The entry of a page, as far as the commands care.
fn selection(page: &DetailVm) -> Selection {
    let has = |id: &FieldId| page.fields.iter().any(|field| field.id == *id);
    let url = page
        .fields
        .iter()
        .find_map(|field| match (&field.id, &field.value) {
            (FieldId::Address, FieldValue::Address { opens: true, .. }) => Some(UrlKind::Web),
            (FieldId::Address, _) => Some(UrlKind::Other),
            _ => None,
        });
    let signs_in =
        |action: &super::detail::MainAction| action.does == Does::SignIn && action.takes_return();
    Selection {
        kind: match page.kind {
            ListKind::Sap => SelectedKind::Sap {
                production: page.production,
            },
            ListKind::Remote => SelectedKind::Remote,
            _ => SelectedKind::Web,
        },
        explicit: true,
        url: url.unwrap_or(UrlKind::Empty),
        has_password: has(&FieldId::Password),
        sap_connection: page.action.as_ref().is_some_and(signs_in),
        has_otp: has(&FieldId::Code),
        // An SAP system can have its user in a field of its own only.
        has_username: has(&FieldId::User) || has(&FieldId::Custom(KEY_USER.into())),
    }
}

impl MainWindowVm {
    /// The commands behind "More" on the page of an entry.
    pub fn more_commands(&self) -> Vec<MenuCommand> {
        let live = self.page().and_then(Page::entry);
        let Some(page) = live.filter(|page| !page.in_trash) else {
            return Vec::new();
        };
        let mut rows = self.offered(Surface::MoreMenu, Some(page));
        for row in &mut rows {
            row.apart = false;
        }
        rows
    }

    /// The commands in the menu of a row, or none where there is nothing to
    /// do.
    pub fn commands_of(&self, subject: &Subject) -> Vec<MenuCommand> {
        match subject {
            Subject::Shown => match self.page() {
                Some(Page::Entry(page)) if !page.in_trash => {
                    self.offered(Surface::EntryMenu, Some(page))
                }
                Some(Page::Entry(_)) => self.offered(Surface::TrashMenu, None),
                Some(Page::Folder(page)) if page.in_trash => self.offered(Surface::TrashMenu, None),
                _ => Vec::new(),
            },
            Subject::Folder(folder) if self.folder_name(folder).is_some() => {
                self.offered(Surface::FolderMenu, None)
            }
            Subject::Folder(_) => Vec::new(),
            Subject::Vault(path) => {
                let Some(standing) = self.standing(path) else {
                    return Vec::new();
                };
                let mut rows = self.offered(Surface::VaultMenu, None);
                let signs_in = self.is_signed_out(path);
                rows.retain(|row| match row.id {
                    CommandId::VAULT_SIGN_IN => signs_in,
                    id => self.goes_with(id, standing),
                });
                if let Some(first) = rows.first_mut() {
                    first.apart = false;
                }
                rows
            }
            Subject::NewVault => self.offered(Surface::AddVaultMenu, None),
            // The window has them.
            Subject::Accounts => Vec::new(),
        }
    }

    /// What the menu of a row is called for VoiceOver: what it is about.
    pub fn name_of(&self, subject: &Subject) -> Option<SharedString> {
        match subject {
            Subject::Shown => match self.page()? {
                Page::Entry(page) => Some(page.title.clone()),
                Page::Folder(page) => Some(page.name.clone()),
                _ => None,
            },
            Subject::Folder(folder) => self.folder_name(folder),
            Subject::Vault(path) => self.vault_row(path).map(|(name, _)| name.clone()),
            Subject::NewVault => Some(tr!("main.sidebar.add_vault")),
            // The window knows the rows, and `name_of_the_list` goes by them.
            Subject::Accounts => None,
        }
    }

    fn vault_row(&self, path: &PathBuf) -> Option<(&SharedString, VaultStanding)> {
        self.sidebar()?.rows.iter().find_map(|row| match &row.item {
            SidebarItem::Vault {
                path: own,
                standing,
            } if own == path => Some((&row.name, *standing)),
            _ => None,
        })
    }

    fn standing(&self, path: &PathBuf) -> Option<VaultStanding> {
        self.vault_row(path).map(|(_, standing)| standing)
    }

    fn is_signed_out(&self, path: &PathBuf) -> bool {
        self.sidebar().is_some_and(|sidebar| {
            sidebar.rows.iter().any(|row| {
                row.end == Some(EndSign::SignIn)
                    && matches!(&row.item, SidebarItem::Vault { path: own, .. } if own == path)
            })
        })
    }

    /// Whether a command of the vault menu makes sense for a vault that
    /// stands like this. Only the vault that is shown is synced by hand, as
    /// at the foot of the sidebar, and a locked one is unlocked first.
    fn goes_with(&self, id: CommandId, standing: VaultStanding) -> bool {
        let sync = self.sidebar().map(|sidebar| sidebar.sync);
        match id {
            CommandId::VAULT_SHOW => standing == VaultStanding::Unlocked,
            CommandId::VAULT_UNLOCK => standing == VaultStanding::Locked,
            CommandId::VAULT_SYNC => {
                standing == VaultStanding::Shown
                    && matches!(
                        sync,
                        Some(
                            SyncState::UpToDate(_)
                                | SyncState::Offline
                                | SyncState::Failed(_)
                                | SyncState::Asks(SyncQuestion::OtherPassword)
                        )
                    )
            }
            CommandId::VAULT_SETTINGS => true,
            _ => standing != VaultStanding::Locked,
        }
    }

    fn offered(&self, surface: Surface, page: Option<&DetailVm>) -> Vec<MenuCommand> {
        let ctx = CommandCtx {
            locked: false,
            query_empty: !self.is_searching(),
            selection: page.map(selection),
        };
        let wording = Wording {
            starred: page.is_some_and(|page| page.starred),
            trash_is_off: self.trash_is_off(),
        };
        let mut rows: Vec<(u8, MenuCommand)> = for_surface(surface, &ctx)
            .filter_map(|(spec, _)| {
                let mut named = spec;
                let mut keys = spec.keys.first().copied();
                let mut chosen = None;
                match spec.id {
                    CommandId::ENTRY_PRIMARY => {
                        named = main_action(page?)?;
                        // Return does something else on "Security".
                        keys = keys.filter(|_| self.apart().is_none());
                    }
                    CommandId::ENTRY_HIDE_NOTICE => chosen = Some(self.notice_is_hidden()?),
                    _ => {}
                }
                Some((
                    part(spec.id),
                    MenuCommand {
                        id: spec.id,
                        label: label_for(named, wording),
                        keys,
                        chosen,
                        apart: false,
                    },
                ))
            })
            .collect();
        rows.sort_by_key(|(part, _)| *part);
        let mut before = None;
        rows.into_iter()
            .map(|(part, row)| {
                let apart = before.is_some_and(|before| before != part);
                before = Some(part);
                MenuCommand { apart, ..row }
            })
            .collect()
    }
}

/// The command whose word stands for the main action of an entry in its menu.
/// `None` when the button cannot act, or only copies the password, which has
/// a row of its own.
fn main_action(page: &DetailVm) -> Option<&'static CommandSpec> {
    let action = page
        .action
        .as_ref()
        .filter(|action| action.takes_return())?;
    match action.does {
        Does::SignIn => command(CommandId::ENTRY_SAP_LOGIN),
        Does::OpenWebsite => command(CommandId::ENTRY_OPEN_WEBSITE),
        _ => None,
    }
}
