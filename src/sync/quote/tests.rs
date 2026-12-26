use std::io;
use std::path::PathBuf;

use super::*;
use crate::sync::http::NetworkErrorKind;

/// Whatever names somebody or something in the errors below has this in it.
const NAME: &str = "nordhafen";

fn file() -> PathBuf {
    format!("/Users/{NAME}/Library/{NAME}/sync/1.json").into()
}

fn io_error() -> io::Error {
    io::Error::from_raw_os_error(13)
}

/// What serde says about settings that it cannot read.
fn unread() -> serde_json::Error {
    let settings = format!(r#""n.weiss@{NAME}.example""#);
    serde_json::from_str::<u32>(&settings).unwrap_err()
}

#[test]
fn a_quote_names_nobody_and_no_place() {
    let account = || format!("n.weiss@{NAME}.example");
    let attribute = || keyring::Error::Invalid(account(), "too odd".into());
    let sentence = format!("invalid_client: AADSTS50034: The account {NAME} does not exist.");
    let later = format!("invalid_grant: {NAME} is blocked (AADSTS50020), says {NAME}.");
    let cases: [(ServiceError, &str); 21] = [
        (
            AuthError::Server(sentence).into(),
            "authorization server returned an error: invalid_client: AADSTS50034: …",
        ),
        (
            AuthError::Server(format!("invalid_scope: {NAME} says no")).into(),
            "authorization server returned an error: invalid_scope: …",
        ),
        (
            AuthError::Server(later).into(),
            "authorization server returned an error: invalid_grant: AADSTS50020: …",
        ),
        (
            AuthError::InvalidGrant(Some(format!("AADSTS700082: {NAME} is gone."))).into(),
            "refresh token is no longer valid; user must reconnect (AADSTS700082: …)",
        ),
        (
            AuthError::InvalidGrant(Some(format!("{NAME} is gone."))).into(),
            "refresh token is no longer valid; user must reconnect (…)",
        ),
        (
            AuthError::Server("server_error".into()).into(),
            "authorization server returned an error: server_error",
        ),
        (
            AuthError::Server(format!("{NAME} is gone: AADSTS50034")).into(),
            "authorization server returned an error: AADSTS50034: …",
        ),
        (
            GraphError::DriveNotFound(NAME.into()).into(),
            "no drive on this site matches library name '…'",
        ),
        (
            GraphError::Status {
                status: 500,
                code: Some("generalException".into()),
            }
            .into(),
            "graph returned HTTP 500 (generalException)",
        ),
        (
            GraphError::Network {
                kind: NetworkErrorKind::Other,
                detail: "error sending request".into(),
            }
            .into(),
            "network error: error sending request",
        ),
        (
            ConfigError::Io(file(), io_error()).into(),
            "io error on …: Permission denied (os error 13)",
        ),
        (
            ConfigError::Parse(file(), unread()).into(),
            "could not parse config at …: Data error at line 1, column 27",
        ),
        (
            ConfigError::Serialize(unread()).into(),
            "could not serialise config: Data error at line 1, column 27",
        ),
        (TokenError::Backend(attribute()).into(), "keychain error: …"),
        (
            TokenError::Backend(keyring::Error::NoEntry).into(),
            "keychain error: No matching entry found in secure storage",
        ),
        (
            ICloudError::Coordination("NSCocoaErrorDomain 257".into()).into(),
            "iCloud file coordination failed: NSCocoaErrorDomain 257",
        ),
        (
            ICloudError::Stays {
                path: file(),
                why: Box::new(ICloudError::Io {
                    path: file().parent().unwrap().into(),
                    source: io_error(),
                }),
            }
            .into(),
            "i/o error for …: Permission denied (os error 13). The new file is still there: …",
        ),
        (
            ServiceError::Io {
                path: file(),
                source: io_error(),
            },
            "io error on …: Permission denied (os error 13)",
        ),
        (
            ServiceError::AccountMismatch {
                expected: account(),
                got: format!("{NAME}@example.invalid"),
            },
            "signed in as …, but this vault is connected to …. Sign in with the original account, \
             or Disconnect and reconnect to pick a different file.",
        ),
        (
            ServiceError::FileRefused(account()),
            "… cannot open the file of this vault in SharePoint or OneDrive",
        ),
        (
            ServiceError::ConnectLeftConfigured {
                account: account(),
                source: TokenError::Backend(attribute()),
                removal: ConfigError::Io(file(), io_error()),
            },
            "could not save the sign-in for … (keychain error: …), and the sync configuration \
             written for it could not be removed either (io error on …: Permission denied \
             (os error 13)). The vault is connected without a credential: open it and use \
             Disconnect to clear it.",
        ),
    ];
    let wrong = |(error, expected): &(ServiceError, &str)| {
        let quote = error.to_quote();
        quote.contains(NAME) || quote != *expected
    };
    let wrong = cases.iter().enumerate().filter(|(_, case)| wrong(case));
    let wrong: Vec<_> = wrong.map(|(number, _)| number).collect();
    assert!(
        wrong.is_empty(),
        "the quotes {wrong:?} are not as they should be"
    );
}
