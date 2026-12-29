//! The errors of a sync as a window quotes them, see
//! [`ServiceError::to_quote`].

use std::cmp::Reverse;
use std::path::Path;

use super::auth::AuthError;
use super::config::ConfigError;
use super::graph::GraphError;
use super::http::unreadable;
use super::icloud::ICloudError;
use super::service::ServiceError;
use super::shared_vault::number_in;
use super::tokens::TokenError;

/// What is cut out of an error, and what stands there instead.
pub(crate) type Cut = (String, String);

impl ServiceError {
    /// The error in its own words, without whatever names a person, an
    /// organization, a file or a folder. Somebody shows this to whoever helps.
    pub fn to_quote(&self) -> String {
        without(self.to_string(), cuts(self))
    }
}

/// The longest one goes first: a file has the folder it is in at its front, and
/// without that nobody would find it any more.
pub(crate) fn without(said: String, mut cuts: Vec<Cut>) -> String {
    cuts.retain(|(what, _)| !what.is_empty());
    cuts.sort_by_key(|(what, _)| Reverse(what.len()));
    let cut = |said: String, (what, instead): &Cut| said.replace(what, instead);
    cuts.iter().fold(said, cut)
}

fn left_out(what: impl ToString) -> Cut {
    (what.to_string(), "…".into())
}

pub(crate) fn path(path: &Path) -> Cut {
    left_out(path.display())
}

/// Every error is named here, so that a new one is looked at as well.
fn cuts(error: &ServiceError) -> Vec<Cut> {
    match error {
        ServiceError::Auth(error) => of_the_sign_in(error),
        ServiceError::Graph(error) | ServiceError::MayNotChange(error) => of_microsoft(error),
        ServiceError::Config(error) => of_the_settings(error),
        ServiceError::Tokens(error) => of_the_keychain(error),
        ServiceError::ICloud(error) => of_icloud(error),
        ServiceError::Io { path: file, .. } => vec![path(file)],
        ServiceError::AccountMismatch { expected, got } => vec![left_out(expected), left_out(got)],
        ServiceError::AccountOfTheSameAddress(account) | ServiceError::FileRefused(account) => {
            vec![left_out(account)]
        }
        ServiceError::ConnectLeftConfigured {
            account,
            source,
            removal,
        } => {
            let mut cuts = vec![left_out(account)];
            cuts.extend(of_the_keychain(source));
            cuts.extend(of_the_settings(removal));
            cuts
        }
        // Whoever makes the last one leaves the path out.
        ServiceError::SettingsChanged
        | ServiceError::MissingRemoteEtag
        | ServiceError::UnstableRemoteDownload
        | ServiceError::LocalVault(_) => Vec::new(),
    }
}

/// Microsoft's sentence can name an account, an organization or an app. Its
/// number says the same and names nobody, and it can stand anywhere in there.
fn of_the_sign_in(error: &AuthError) -> Vec<Cut> {
    let only_the_number = |sentence: &str| {
        let number = number_in(sentence).map(|number| format!("AADSTS{number}: …"));
        (sentence.to_string(), number.unwrap_or("…".into()))
    };
    match error {
        // In front of it is a code like `access_denied`, see `auth::server_error`.
        AuthError::Server(said) => {
            let (code, sentence) = said.split_once(": ").unwrap_or((said, ""));
            let is_a_code = code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            match (is_a_code, sentence) {
                (true, "") => Vec::new(),
                (true, sentence) => vec![only_the_number(sentence)],
                (false, _) => vec![only_the_number(said)],
            }
        }
        AuthError::InvalidGrant(Some(sentence)) => vec![only_the_number(sentence)],
        AuthError::Network { .. }
        | AuthError::Parse(_)
        | AuthError::Unavailable { .. }
        | AuthError::Declined
        | AuthError::Expired
        | AuthError::InvalidGrant(None) => Vec::new(),
    }
}

/// The addresses are gone by now, see [`super::http::TransferError::transport`],
/// and of an answer only the status and the code are kept.
fn of_microsoft(error: &GraphError) -> Vec<Cut> {
    match error {
        GraphError::DriveNotFound(library) => vec![left_out(library)],
        GraphError::Network { .. }
        | GraphError::Status { .. }
        | GraphError::Throttled { .. }
        | GraphError::Parse(_)
        | GraphError::VaultTooLarge
        | GraphError::InvalidContentLength
        | GraphError::Buffer(_)
        | GraphError::MissingField(_) => Vec::new(),
    }
}

/// The settings have the account and the address of the file in them, and serde
/// quotes what it cannot read.
fn of_the_settings(error: &ConfigError) -> Vec<Cut> {
    match error {
        ConfigError::Io(file, _) => vec![path(file)],
        ConfigError::Parse(file, error) => {
            vec![path(file), (error.to_string(), unreadable(error))]
        }
        ConfigError::Serialize(error) => vec![(error.to_string(), unreadable(error))],
        ConfigError::NoSupportDir(_) | ConfigError::Busy | ConfigError::Lock(_) => Vec::new(),
    }
}

/// An entry of the keychain has the account in its name.
fn of_the_keychain(error: &TokenError) -> Vec<Cut> {
    use keyring::Error;
    match error {
        TokenError::StillThere => Vec::new(),
        TokenError::Backend(
            Error::PlatformFailure(_)
            | Error::NoStorageAccess(_)
            | Error::NoEntry
            | Error::BadEncoding(_),
        ) => Vec::new(),
        TokenError::Backend(error) => vec![left_out(error)],
    }
}

/// What macOS has said is only its number by now, see `icloud`.
fn of_icloud(error: &ICloudError) -> Vec<Cut> {
    match error {
        ICloudError::Io { path: file, .. } => vec![path(file)],
        ICloudError::Stays { path: file, why } => {
            let mut cuts = of_icloud(why);
            cuts.push(path(file));
            cuts
        }
        ICloudError::Unsupported
        | ICloudError::NotKdbx
        | ICloudError::NotICloud
        | ICloudError::Missing
        | ICloudError::Conflict
        | ICloudError::Bookmark(_)
        | ICloudError::Coordination(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
