//! What it takes to join a vault that somebody shares: who is signed in,
//! what is behind the link, and what stands in the way.

use url::Url;

use crate::sync::auth::{AccessToken, AuthError};
use crate::sync::config;
use crate::sync::graph::{self, DriveItemHit, GraphError};
use crate::sync::link::{FileLink, decoded};
use crate::sync::service::{self, ServiceError};
use crate::sync::sign_in;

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
            AuthError::Parse(_) | AuthError::Unavailable { .. } | AuthError::InvalidGrant(_) => {
                Self::Other
            }
        }
    }
}

/// Whether the sign-in does not know the organization under that name.
pub(super) fn is_unknown_tenant(error: &AuthError) -> bool {
    matches!(error, AuthError::Server(said) if number_in(said) == Some(90002))
}

pub(super) fn number_in(said: &str) -> Option<u32> {
    let (_, rest) = said.split_once("AADSTS")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit());
    rest[..digits.unwrap_or(rest.len())].parse().ok()
}

impl From<&GraphError> for Stop {
    fn from(error: &GraphError) -> Self {
        match error {
            GraphError::Network { .. } => Self::Offline,
            GraphError::Throttled { .. } => Self::Busy,
            error if error.is_no_permission() => Self::NoAccess,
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
    /// Its OneDrive at its own organization. Only this says which one that
    /// is. `None` for a guest, for a private account, for one without a
    /// OneDrive, and if Microsoft did not say.
    pub one_drive: Option<OneDrive>,
}

/// A OneDrive at an organization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneDrive {
    /// The host of the organization, as in [`RemotePlace::organization`].
    pub organization: String,
    /// Whose it is, written the way it is in the address:
    /// `anna_nordhafen_example`.
    pub of: String,
}

impl OneDrive {
    /// Any site can have a library with the name "personal". A OneDrive has a
    /// host of its own, which only Microsoft gives out.
    fn at(url: &Url) -> Option<Self> {
        let host = url.host_str()?;
        let mut path = url.path_segments()?;
        if !host.ends_with(ONE_DRIVES) || path.next() != Some("personal") {
            return None;
        }
        let of = decoded(path.next()?).filter(|of| !of.is_empty())?;
        Some(Self {
            organization: organization_at(host),
            of: of.to_lowercase(),
        })
    }
}

/// How the host for the OneDrives of an organization ends.
const ONE_DRIVES: &str = "-my.sharepoint.com";

/// Where the OneDrives of private accounts are.
const PRIVATE: [&str; 3] = [
    "onedrive.live.com",
    "1drv.ms",
    "my.microsoftpersonalcontent.com",
];

/// The OneDrives of an organization and its sites have two hosts. This is the
/// one of the sites.
fn organization_at(host: &str) -> String {
    match host.strip_suffix(ONE_DRIVES) {
        Some(name) => format!("{name}.sharepoint.com"),
        None => host.to_owned(),
    }
}

pub fn account(token: &AccessToken) -> Result<Account, Stop> {
    let user = graph::me(token).map_err(|error| Stop::from(&error))?;
    // Without an answer the pages say less, and that is all.
    let own = (!user.is_guest)
        .then(|| graph::my_drive_address(token).ok())
        .flatten()
        .and_then(|address| Url::parse(&address).ok());
    Ok(Account {
        address: user.email,
        is_guest: user.is_guest,
        one_drive: own.as_ref().and_then(OneDrive::at),
    })
}

/// The account that the vaults on this Mac sync with, if its sign-in still works.
/// `None` if there are several, because nobody but the person knows which one is
/// meant, and for a guest, who has no OneDrive where the vault is.
pub fn known_account() -> Option<(AccessToken, Account)> {
    let mut known = config::on_record().into_iter();
    let first = known.find(|it| it.account_id.is_some())?;
    if known.any(|it| it.account_id.is_some() && it.account_id != first.account_id) {
        return None;
    }
    let token = sign_in::refresh(&first).ok()?;
    let account = account(&token).ok()?;
    (!account.is_guest).then_some((token, account))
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
    /// The OneDrive of a private account.
    pub is_private: bool,
    /// Somebody's OneDrive at the organization.
    pub one_drive: Option<OneDrive>,
    /// The site, the library and the folders, from the outside in.
    pub names: Vec<String>,
}

impl RemotePlace {
    /// Whether it is at the organization of `account`. False as well if that
    /// is not known: somebody decides by this whom they give their passwords.
    pub fn is_at_the_organization_of(&self, account: &Account) -> bool {
        let own = account.one_drive.as_ref().filter(|_| !account.is_guest);
        own.is_some_and(|own| self.organization.as_ref() == Some(&own.organization))
    }

    /// Whether it is the OneDrive of `account`, and that is known.
    pub fn is_one_drive_of(&self, account: &Account) -> bool {
        self.is_at_the_organization_of(account) && self.one_drive == account.one_drive
    }
}

/// Reads the place of `file` from its address.
pub fn place_of(file: &DriveItemHit) -> RemotePlace {
    let Ok(url) = Url::parse(&file.web_url) else {
        return RemotePlace::default();
    };
    let host = url.host_str();
    let is_private = host.is_some_and(|host| PRIVATE.contains(&host));
    let one_drive = OneDrive::at(&url);
    let mut names: Vec<String> = url
        .path_segments()
        .into_iter()
        .flatten()
        .filter_map(decoded)
        .filter(|name| !name.is_empty())
        .collect();
    names.pop();
    match names.first().map(String::as_str) {
        Some("sites" | "teams") => {
            names.remove(0);
        }
        Some("personal") if names.len() > 1 && (is_private || one_drive.is_some()) => {
            names.drain(..2);
        }
        _ => {}
    }
    RemotePlace {
        organization: host.filter(|_| !is_private).map(organization_at),
        is_private,
        one_drive,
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
