//! What it takes to join a vault that somebody shares: who is signed in,
//! what is behind the link, and what stands in the way.

use url::Url;

use crate::sync::auth::{AccessToken, AuthError};
use crate::sync::graph::{self, DriveItemHit, GraphError};
use crate::sync::link::{FileLink, decoded};
use crate::sync::service::{self, ServiceError};

/// What stands between somebody and the vault. Each one has another way on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The organization has to allow FerrisPass, or it blocks signing in with
    /// a code. Only an administrator can change that.
    Blocked,
    /// The account may not open the file, or the site it is in.
    NoAccess,
    /// There is no file behind the link any more, or it is not a vault.
    NoVault,
    /// The code was not used in time.
    CodeExpired,
    /// Somebody chose "Cancel" in the browser.
    Declined,
    /// Microsoft could not be reached.
    Offline,
    /// Microsoft asked to wait.
    Busy,
    /// Anything else.
    Other,
}

/// What the sign-in of Microsoft says when it is for an administrator, by the
/// number behind "AADSTS":
/// <https://learn.microsoft.com/entra/identity-platform/reference-error-codes>
const FOR_THE_ADMINISTRATOR: [u32; 13] = [
    // Nobody, or no administrator, has agreed to the app.
    65001, 90093, 90094, // The person or the app is not on the list, or switched off.
    50105, 700016, 7000112, // A rule of the organization, such as one against codes.
    50097, 53000, 53001, 53002, 53003, 53004, 530032,
];

impl From<&AuthError> for Stop {
    fn from(error: &AuthError) -> Self {
        match error {
            AuthError::Network { .. } => Self::Offline,
            AuthError::Expired => Self::CodeExpired,
            AuthError::Declined => Self::Declined,
            AuthError::Server(said) => match number_in(said) {
                Some(number) if FOR_THE_ADMINISTRATOR.contains(&number) => Self::Blocked,
                // The person said no to the permissions.
                Some(65004) => Self::Declined,
                _ => Self::Other,
            },
            AuthError::Parse(_) | AuthError::InvalidGrant(_) => Self::Other,
        }
    }
}

/// Whether the sign-in does not know the organization under that name.
pub(super) fn is_unknown_tenant(error: &AuthError) -> bool {
    matches!(error, AuthError::Server(said) if number_in(said) == Some(90002))
}

fn number_in(said: &str) -> Option<u32> {
    let (_, rest) = said.split_once("AADSTS")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit());
    rest[..digits.unwrap_or(rest.len())].parse().ok()
}

impl From<&GraphError> for Stop {
    fn from(error: &GraphError) -> Self {
        match error {
            GraphError::Network { .. } => Self::Offline,
            GraphError::Throttled { .. } => Self::Busy,
            GraphError::Status { status: 403, .. } => Self::NoAccess,
            // The link is worded wrong for Microsoft, or leads nowhere.
            GraphError::Status {
                status: 400 | 404 | 410,
                ..
            } => Self::NoVault,
            _ => Self::Other,
        }
    }
}

impl From<&ServiceError> for Stop {
    fn from(error: &ServiceError) -> Self {
        match error {
            ServiceError::Auth(error) => error.into(),
            ServiceError::Graph(error) => error.into(),
            _ => Self::Other,
        }
    }
}

/// Who is signed in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub address: String,
    /// The account belongs to another organization, or to nobody but the
    /// person, and was invited to this one.
    pub is_guest: bool,
}

pub fn account(token: &AccessToken) -> Result<Account, Stop> {
    let user = graph::me(token).map_err(|error| Stop::from(&error))?;
    Ok(Account {
        address: user.email,
        is_guest: user.is_guest,
    })
}

/// The vault behind `link`.
pub fn look(link: &FileLink, token: &AccessToken) -> Result<DriveItemHit, Stop> {
    let file = graph::item_behind_link(link, token).map_err(|error| Stop::from(&error))?;
    // A folder has no name with this ending either, or it is no loss.
    match file {
        Some(file) if file.name.to_lowercase().ends_with(".kdbx") => Ok(file),
        _ => Err(Stop::NoVault),
    }
}

/// Where a file is, as somebody would say it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemotePlace {
    /// The host of the organization. `None` for a private OneDrive.
    pub organization: Option<String>,
    /// Whose OneDrive it is in, written the way it is in the address:
    /// `anna_nordhafen_example`.
    pub one_drive_of: Option<String>,
    /// The site, the library and the folders, from the outside in.
    pub names: Vec<String>,
}

impl RemotePlace {
    /// Whether it is the OneDrive of `account`.
    pub fn is_one_drive_of(&self, account: &Account) -> bool {
        let written = account
            .address
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        (self.one_drive_of.as_ref()).is_some_and(|whose| whose.eq_ignore_ascii_case(&written))
    }
}

/// Reads the place of `file` from its address.
pub fn place_of(file: &DriveItemHit) -> RemotePlace {
    let Ok(url) = Url::parse(&file.web_url) else {
        return RemotePlace::default();
    };
    let organization = url
        .host_str()
        .filter(|host| host.ends_with(".sharepoint.com"))
        .map(|host| host.replacen("-my.sharepoint.com", ".sharepoint.com", 1));
    let mut names: Vec<String> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter_map(decoded)
        .filter(|name| !name.is_empty())
        .collect();
    names.pop();
    let mut one_drive_of = None;
    match names.first().map(String::as_str) {
        Some("sites" | "teams") => {
            names.remove(0);
        }
        Some("personal") if names.len() > 1 => {
            one_drive_of = Some(names.remove(1));
            names.remove(0);
        }
        _ => {}
    }
    RemotePlace {
        organization,
        one_drive_of,
        names,
    }
}

/// The vaults the account can open, the newest first.
pub fn list(token: &AccessToken) -> Result<Vec<DriveItemHit>, Stop> {
    let mut found = graph::search_kdbx_files(token).map_err(|error| Stop::from(&error))?;
    service::sort_kdbx_files(&mut found);
    Ok(found)
}

#[cfg(test)]
mod tests;
