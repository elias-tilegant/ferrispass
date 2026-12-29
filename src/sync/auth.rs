//! OAuth 2.0 device-code flow against Microsoft identity platform, plus
//! refresh-token exchange. No tokens are persisted here - this module is
//! pure HTTP + parsing; persistence is `tokens.rs`'s job (Keychain).
//!
//! Why device code (vs. loopback PKCE)? No local web server, works behind
//! NATs and corporate firewalls, no platform plumbing. Two-step UX is the
//! cost: user copies a code into a browser. Acceptable for a desktop
//! password manager that signs in once per device.

use std::{
    fmt,
    time::{Duration, SystemTime},
};

use serde::Deserialize;
use thiserror::Error;

use crate::sync::http;
use crate::sync::shared_vault::{Stop, is_unknown_tenant};

/// Where to sign in. `None` lets Microsoft find the organization of the
/// account, and takes private accounts too. With a tenant, such as
/// `contoso.onmicrosoft.com`, the token is for that organization, which is the
/// only way in for somebody who was invited there from another one.
fn authority(tenant: Option<&str>) -> String {
    let tenant = tenant.unwrap_or("common");
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0")
}

/// Delegated scopes the device-code flow requests.
///
/// - `Files.ReadWrite.All` covers SharePoint document libraries the user
///   has access to (the bare `Files.ReadWrite` only covers the user's own
///   OneDrive). This is also the minimum scope `/search/query` needs to
///   return SharePoint hits.
/// - `offline_access` returns a refresh token so we don't have to re-prompt
///   sign-in every hour.
///
/// Some enterprise tenants require admin consent for `Files.ReadWrite.All`.
/// If the user hits "needs admin approval" at sign-in, a tenant admin must
/// approve the app once.
pub const SCOPE: &str = "Files.ReadWrite.All offline_access";

/// Public Azure AD app registration owned by this project. Public client
/// IDs are *not* secrets - they appear in every sign-in URL the user sees;
/// committing this to a public repo is intended and standard for Azure AD
/// public clients (no client secret involved). Forks can override this at
/// build time without touching source:
///
/// ```sh
/// FERRISPASS_CLIENT_ID=<your-guid> cargo build --release
/// ```
pub const DEFAULT_CLIENT_ID: &str = "39481acc-7592-42c8-a8ae-3481cb76bb27";

/// Resolves to the active Azure AD client ID - env override at build time
/// wins over the default const so forks don't have to patch source.
pub fn client_id() -> &'static str {
    match option_env!("FERRISPASS_CLIENT_ID") {
        Some(s) if !s.is_empty() => s,
        _ => DEFAULT_CLIENT_ID,
    }
}

#[derive(Debug, Error)]
pub enum AuthError {
    /// Sign-in never reached the token endpoint. `kind` is reqwest's own
    /// verdict rather than a guess made from its message text.
    #[error("network error: {detail}")]
    Network {
        kind: http::NetworkErrorKind,
        detail: String,
    },

    #[error("response was not valid JSON: {0}")]
    Parse(String),

    #[error("authorization server returned an error: {0}")]
    Server(String),

    /// The sign-in server has trouble of its own (5xx) and says nothing about
    /// the sign-in.
    #[error("sign-in server returned HTTP {status}")]
    Unavailable { status: u16 },

    #[error("user declined the sign-in request")]
    Declined,

    #[error("device code expired before sign-in completed")]
    Expired,

    /// Refresh failed terminally - the user must re-run Connect. The
    /// optional payload carries the Azure `error_description` (e.g. the
    /// `AADSTS700082: …` line) so the UI and our diagnostics can tell
    /// *why* the grant died: short inactivity window vs. a tenant
    /// sign-in-frequency policy vs. a revoked token look identical
    /// otherwise, and the AADSTS code is the only reliable discriminator.
    #[error("refresh token is no longer valid; user must reconnect{}", match .0 { Some(d) => format!(" ({d})"), None => String::new() })]
    InvalidGrant(Option<String>),
}

/// Result of a `request_device_code` call. Carries everything the user-facing
/// code needs to display + everything the polling loop needs to keep going.
#[derive(Clone)]
pub struct DeviceCodeChallenge {
    /// Short alphanumeric code the user types into the verification URL.
    pub user_code: String,
    /// URL the user opens in the browser (e.g. `https://microsoft.com/devicelogin`).
    pub verification_uri: String,
    /// Opaque blob passed back to `poll_token`. Not shown to the user.
    pub device_code: String,
    /// Wall-clock deadline after which `poll_token` will start returning
    /// `Failed(Expired)`. Comes from the server's `expires_in` (typically
    /// 900 s = 15 min) added to "now".
    pub expires_at: SystemTime,
    /// Server-recommended polling interval. We honour this exactly to avoid
    /// `slow_down` responses; if we get `slow_down` anyway we double it.
    pub interval: Duration,
    /// The organization the code is for, see [`authority`].
    pub tenant: Option<String>,
}

impl fmt::Debug for DeviceCodeChallenge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceCodeChallenge")
            .field("user_code", &"<redacted>")
            .field("verification_uri", &self.verification_uri)
            .field("device_code", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .field("interval", &self.interval)
            .finish()
    }
}

/// Successful token bundle. `expires_at` is computed locally as
/// `now + expires_in` so callers can compare without knowing when the
/// token was issued.
#[derive(Clone)]
pub struct AccessToken {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: SystemTime,
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessToken")
            .field("access_token", &"<redacted>")
            .field("refresh_token", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

impl AccessToken {
    pub(crate) fn provider_placeholder() -> Self {
        Self {
            access_token: String::new(),
            refresh_token: String::new(),
            expires_at: SystemTime::now() + Duration::from_secs(365 * 24 * 60 * 60),
        }
    }

    /// True when the token is within `slack` of expiring. Caller should
    /// refresh before making the next API call. 60 s is a reasonable slack
    /// to ride out clock skew + network round-trip.
    pub fn is_near_expiry(&self, slack: Duration) -> bool {
        match self.expires_at.duration_since(SystemTime::now()) {
            Ok(remaining) => remaining < slack,
            Err(_) => true, // already past
        }
    }
}

/// Outcome of one `poll_token` call. The polling loop should keep going on
/// `Pending`, treat `SlowDown` as `Pending` with a longer interval, stop
/// happily on `Token`, and stop unhappily on `Failed(_)`.
#[derive(Debug)]
pub enum PollOutcome {
    Pending,
    SlowDown,
    Token(AccessToken),
    Failed(AuthError),
}

/// Step 1 of device code flow: request a code. Doesn't sign anyone in yet.
///
/// The name of an organization is a guess from the address of its SharePoint.
/// If Microsoft does not know it, the account decides.
pub fn request_device_code(tenant: Option<&str>) -> Result<DeviceCodeChallenge, AuthError> {
    match device_code_at(tenant) {
        Err(error) if tenant.is_some() && is_unknown_tenant(&error) => device_code_at(None),
        answer => answer,
    }
}

fn device_code_at(tenant: Option<&str>) -> Result<DeviceCodeChallenge, AuthError> {
    let url = format!("{}/devicecode", authority(tenant));
    let body = post_form(&url, &[("client_id", client_id()), ("scope", SCOPE)])?.body;

    let resp: DeviceCodeResponse = serde_json::from_str(&body).map_err(|e| {
        match serde_json::from_str::<ErrorResponse>(&body) {
            Ok(error) => server_error(&error),
            Err(_) => AuthError::Parse(http::unreadable(&e)),
        }
    })?;

    Ok(DeviceCodeChallenge {
        user_code: resp.user_code,
        verification_uri: resp.verification_uri,
        device_code: resp.device_code,
        expires_at: SystemTime::now() + Duration::from_secs(resp.expires_in),
        interval: Duration::from_secs(resp.interval),
        tenant: tenant.map(str::to_owned),
    })
}

/// Step 2 of device code flow: poll once for the token. Caller drives the
/// loop (so they can `cx.background_spawn` between polls).
pub fn poll_token(challenge: &DeviceCodeChallenge) -> PollOutcome {
    let url = format!("{}/token", authority(challenge.tenant.as_deref()));
    let result = post_form(
        &url,
        &[
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ("client_id", client_id()),
            ("device_code", &challenge.device_code),
        ],
    );

    let body = match result {
        Ok(answer) => answer.body,
        Err(e) => return PollOutcome::Failed(e),
    };

    classify_token_response(&body)
}

/// Refresh an access token. Returns a fresh `AccessToken` (with a possibly
/// rotated refresh token - Microsoft sometimes does, sometimes doesn't,
/// callers should always persist whatever comes back).
///
/// A refresh token belongs to the account and not to an organization, so the
/// one that is stored for an account serves all its vaults.
pub fn refresh(refresh_token: &str, tenant: Option<&str>) -> Result<AccessToken, AuthError> {
    let url = format!("{}/token", authority(tenant));
    let answer = post_form(
        &url,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", client_id()),
            ("refresh_token", refresh_token),
            ("scope", SCOPE),
        ],
    )?;

    match parse_refresh_response(&answer.body) {
        Err(AuthError::Server(_) | AuthError::Parse(_)) if answer.status >= 500 => {
            Err(AuthError::Unavailable {
                status: answer.status,
            })
        }
        token => token,
    }
}

fn parse_refresh_response(body: &str) -> Result<AccessToken, AuthError> {
    match parse_token_response(body) {
        Ok(token) => Ok(token),
        Err(AuthError::Server(message)) => {
            // Distinguish `invalid_grant` (terminal - user must reconnect)
            // from generic server errors so the caller can render a clear
            // "sign-in expired" message.
            if serde_json::from_str::<ErrorResponse>(body)
                .is_ok_and(|response| response.error == "invalid_grant")
            {
                Err(AuthError::InvalidGrant(extract_error_detail(body)))
            } else {
                Err(AuthError::Server(message))
            }
        }
        Err(other) => Err(other),
    }
}

// --------------- internals ---------------

/// One conversion for every transport failure on the sign-in path.
fn network_error(error: http::TransferError) -> AuthError {
    AuthError::Network {
        kind: error
            .network_kind()
            .unwrap_or(http::NetworkErrorKind::Other),
        detail: error.to_string(),
    }
}

fn post_form(url: &str, params: &[(&str, &str)]) -> Result<http::MetadataResponse, AuthError> {
    let client = http::metadata_client().map_err(network_error)?;
    // The answer is returned for every status. The device-code poll reads its
    // "authorization_pending" signal out of the JSON envelope of an HTTP 400,
    // so a non-2xx response here is data, not a failure.
    http::send_metadata(
        client
            .post(url)
            .header(reqwest::header::ACCEPT, "application/json")
            .form(params),
    )
    .map_err(network_error)
}

/// Map a token-endpoint response body to a `PollOutcome`. Public for tests.
fn classify_token_response(body: &str) -> PollOutcome {
    // Try success path first.
    match parse_token_response(body) {
        Ok(token) => return PollOutcome::Token(token),
        Err(AuthError::Server(_)) => { /* fall through to error parsing */ }
        Err(other) => return PollOutcome::Failed(other),
    }

    // Parse the OAuth error envelope.
    let err = match serde_json::from_str::<ErrorResponse>(body) {
        Ok(e) => e,
        Err(e) => return PollOutcome::Failed(AuthError::Parse(http::unreadable(&e))),
    };
    match err.error.as_str() {
        "authorization_pending" => PollOutcome::Pending,
        "slow_down" => PollOutcome::SlowDown,
        "expired_token" => PollOutcome::Failed(AuthError::Expired),
        // A rule of the organization can say it with the same word.
        "authorization_declined" | "access_denied"
            if Stop::from(&server_error(&err)) != Stop::Blocked =>
        {
            PollOutcome::Failed(AuthError::Declined)
        }
        _ => PollOutcome::Failed(server_error(&err)),
    }
}

fn parse_token_response(body: &str) -> Result<AccessToken, AuthError> {
    let resp: TokenResponse = serde_json::from_str(body).map_err(|e| {
        // Distinguish "this is an OAuth error envelope, not a success" from
        // truly malformed JSON. The token endpoint returns 4xx with a JSON
        // body containing `{"error": "..."}` when something's wrong; in that
        // case we want callers to fall through to error classification.
        serde_json::from_str::<ErrorResponse>(body)
            .map(|response| server_error(&response))
            .unwrap_or_else(|_| AuthError::Parse(http::unreadable(&e)))
    })?;
    Ok(AccessToken {
        access_token: resp.access_token,
        refresh_token: resp.refresh_token,
        expires_at: SystemTime::now() + Duration::from_secs(resp.expires_in),
    })
}

/// Pull a short, human-readable reason out of an OAuth error body. Azure's
/// `error_description` leads with the `AADSTS<code>: <message>` line we care
/// about, then appends a multi-line trace dump we don't. Keep only the first
/// line and cap the length so it fits a status pill / log line without
/// leaking the full trace id into the UI. No word of a sentence is longer than 64
/// characters, and a token is one word, so such a word is left out.
fn extract_error_detail(body: &str) -> Option<String> {
    let description = serde_json::from_str::<ErrorResponse>(body)
        .ok()
        .and_then(|e| e.error_description)?;
    sanitize_error_detail(&description)
}

fn sanitize_error_detail(description: &str) -> Option<String> {
    let first_line = description.lines().next().unwrap_or(description).trim();
    if first_line.is_empty() {
        return None;
    }
    let is_short = |word: &str| word.chars().count() <= 64;
    let words = (first_line.split(' ')).map(|word| if is_short(word) { word } else { "…" });
    let first_line = words.collect::<Vec<_>>().join(" ");
    const MAX: usize = 200;
    let trimmed = if first_line.chars().count() > MAX {
        let head: String = first_line.chars().take(MAX).collect();
        format!("{head}…")
    } else {
        first_line
    };
    Some(trimmed)
}

fn server_error(response: &ErrorResponse) -> AuthError {
    let code = http::name_of_error(response.error.trim()).unwrap_or("unknown_oauth_error");
    let detail = response
        .error_description
        .as_deref()
        .and_then(sanitize_error_detail);

    AuthError::Server(match detail {
        Some(detail) => format!("{code}: {detail}"),
        None => code.to_string(),
    })
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    user_code: String,
    device_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct ErrorResponse {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_response_classifies_as_pending() {
        let body = r#"{"error":"authorization_pending","error_description":"User has not yet completed the sign-in."}"#;
        match classify_token_response(body) {
            PollOutcome::Pending => {}
            other => panic!("expected Pending, got {other:?}"),
        }
    }

    #[test]
    fn slow_down_classifies_as_slow_down() {
        let body = r#"{"error":"slow_down"}"#;
        assert!(matches!(
            classify_token_response(body),
            PollOutcome::SlowDown
        ));
    }

    #[test]
    fn expired_token_classifies_as_failed_expired() {
        let body = r#"{"error":"expired_token","error_description":"..."}"#;
        match classify_token_response(body) {
            PollOutcome::Failed(AuthError::Expired) => {}
            other => panic!("expected Failed(Expired), got {other:?}"),
        }
    }

    #[test]
    fn user_decline_classifies_as_failed_declined() {
        // Microsoft uses `authorization_declined` in the device-code flow;
        // some samples use `access_denied`. Handle both.
        for body in [
            r#"{"error":"authorization_declined"}"#,
            r#"{"error":"access_denied"}"#,
        ] {
            match classify_token_response(body) {
                PollOutcome::Failed(AuthError::Declined) => {}
                other => panic!("expected Failed(Declined), got {other:?} for body {body}"),
            }
        }
    }

    #[test]
    fn success_response_parses_into_access_token() {
        let body = r#"{
            "token_type": "Bearer",
            "scope": "Files.ReadWrite offline_access",
            "expires_in": 3600,
            "access_token": "eyJ-fake-access",
            "refresh_token": "M.R3-fake-refresh"
        }"#;
        match classify_token_response(body) {
            PollOutcome::Token(t) => {
                assert_eq!(t.access_token, "eyJ-fake-access");
                assert_eq!(t.refresh_token, "M.R3-fake-refresh");
                // expires_at should be ~3600 s in the future, allow generous slack.
                let remaining = t
                    .expires_at
                    .duration_since(SystemTime::now())
                    .unwrap()
                    .as_secs();
                assert!(
                    (3590..=3600).contains(&remaining),
                    "remaining = {remaining}"
                );
            }
            other => panic!("expected Token, got {other:?}"),
        }
    }

    #[test]
    fn malformed_response_classifies_as_parse_error() {
        let body = "this is not json";
        match classify_token_response(body) {
            PollOutcome::Failed(AuthError::Parse(_)) => {}
            other => panic!("expected Failed(Parse), got {other:?}"),
        }
    }

    #[test]
    fn extract_error_detail_pulls_first_aadsts_line() {
        // Azure's invalid_grant body leads with the AADSTS line we want,
        // then dumps a multi-line trace we don't. Keep only the first line.
        let body = r#"{"error":"invalid_grant","error_description":"AADSTS700082: The refresh token has expired due to inactivity.\r\nTrace ID: abc\r\nCorrelation ID: def"}"#;
        let detail = extract_error_detail(body).expect("detail present");
        assert_eq!(
            detail,
            "AADSTS700082: The refresh token has expired due to inactivity."
        );
        assert!(!detail.contains("Trace ID"));
    }

    #[test]
    fn extract_error_detail_none_when_no_description() {
        assert_eq!(extract_error_detail(r#"{"error":"invalid_grant"}"#), None);
        assert_eq!(extract_error_detail("not json at all"), None);
    }

    #[test]
    fn refresh_error_drops_token_fields_and_trace_data() {
        let access_token = "ACCESS-TOKEN-SENTINEL-cd83";
        let refresh_token = "REFRESH-TOKEN-SENTINEL-57a1";
        let body = format!(
            r#"{{"error":"temporarily_unavailable","error_description":"Try again later.\r\nTrace ID: trace-secret","access_token":"{access_token}","refresh_token":"{refresh_token}"}}"#
        );

        let error = parse_refresh_response(&body).expect_err("error envelope must fail");
        let rendered = format!("{error:?} {error}");

        assert!(rendered.contains("temporarily_unavailable: Try again later."));
        assert!(!rendered.contains(access_token));
        assert!(!rendered.contains(refresh_token));
        assert!(!rendered.contains("trace-secret"));
    }

    #[test]
    fn refresh_invalid_grant_keeps_only_the_bounded_reason() {
        let token = "REFRESH-TOKEN-SENTINEL-5b11";
        let body = format!(
            r#"{{"error":"invalid_grant","error_description":"AADSTS700082: Grant expired.\r\nCorrelation ID: private-id","refresh_token":"{token}"}}"#
        );

        let error = parse_refresh_response(&body).expect_err("invalid grant must fail");
        let rendered = format!("{error:?} {error}");

        assert!(matches!(error, AuthError::InvalidGrant(_)));
        assert!(rendered.contains("AADSTS700082: Grant expired."));
        assert!(!rendered.contains(token));
        assert!(!rendered.contains("private-id"));
    }

    /// The answers have the tokens themselves, and whoever says no can repeat what
    /// it was sent.
    #[test]
    fn no_error_has_a_token_in_it() {
        let token = "0.AXoA-b_".repeat(20);
        let start = &token[..18];
        for (body, rest) in [
            (
                r#"{"access_token": "§", "refresh_token": "§", "expires_in": "§"}"#,
                " error at line 1, column ",
            ),
            (r#""§""#, "Data error at line 1, column "),
            (r#"{"access_token": "§"#, "Eof error at line 1, column "),
            (r#"{"error": "§"}"#, "unknown_oauth_error"),
            (
                r#"{"error": "x", "error_description": "AADSTS70000: The value '§' is malformed. refresh_token=§"}"#,
                "AADSTS70000: The value … is malformed. …",
            ),
            (
                r#"{"error": "invalid_grant", "error_description": "AADSTS70000: '§' is over."}"#,
                "AADSTS70000: … is over.",
            ),
        ] {
            let body = body.replace('§', &token);
            let PollOutcome::Failed(polled) = classify_token_response(&body) else {
                panic!("no failure: {rest}");
            };
            let refreshed = parse_refresh_response(&body).unwrap_err();
            let _server = http::fake::serve({
                let body = body.clone();
                move |_| (400, body.clone())
            });
            let begun = request_device_code(None).unwrap_err();
            for error in [polled, refreshed, begun] {
                let text = format!("{error} {error:?}");
                assert!(text.contains(rest), "{rest}");
                assert!(!text.contains(start), "{rest}");
            }
        }
    }

    #[test]
    fn token_is_near_expiry_when_clock_passed() {
        let token = AccessToken {
            access_token: "x".into(),
            refresh_token: "y".into(),
            expires_at: SystemTime::now() - Duration::from_secs(1),
        };
        assert!(token.is_near_expiry(Duration::from_secs(60)));
    }

    #[test]
    fn token_is_not_near_expiry_when_far_future() {
        let token = AccessToken {
            access_token: "x".into(),
            refresh_token: "y".into(),
            expires_at: SystemTime::now() + Duration::from_secs(3600),
        };
        assert!(!token.is_near_expiry(Duration::from_secs(60)));
    }

    #[test]
    fn device_code_debug_redacts_credentials() {
        let challenge = DeviceCodeChallenge {
            user_code: "USER-CODE-SENTINEL-8f1b".into(),
            verification_uri: "https://microsoft.com/devicelogin".into(),
            device_code: "DEVICE-CODE-SENTINEL-2ca7".into(),
            expires_at: SystemTime::UNIX_EPOCH + Duration::from_secs(900),
            interval: Duration::from_secs(5),
            tenant: None,
        };

        let debug = format!("{challenge:?}");
        assert!(!debug.contains("USER-CODE-SENTINEL-8f1b"));
        assert!(!debug.contains("DEVICE-CODE-SENTINEL-2ca7"));
        assert!(debug.contains("https://microsoft.com/devicelogin"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn access_token_debug_redacts_credentials_directly_and_in_poll_outcome() {
        let token = AccessToken {
            access_token: "ACCESS-TOKEN-SENTINEL-a104".into(),
            refresh_token: "REFRESH-TOKEN-SENTINEL-e392".into(),
            expires_at: SystemTime::UNIX_EPOCH + Duration::from_secs(3600),
        };

        let direct_debug = format!("{token:?}");
        let outcome_debug = format!("{:?}", PollOutcome::Token(token));
        for debug in [&direct_debug, &outcome_debug] {
            assert!(!debug.contains("ACCESS-TOKEN-SENTINEL-a104"));
            assert!(!debug.contains("REFRESH-TOKEN-SENTINEL-e392"));
            assert!(debug.contains("<redacted>"));
        }
    }

    const CODE: &str = r#"{"user_code": "KTRW4HPQ", "device_code": "secret",
        "verification_uri": "https://microsoft.com/devicelogin",
        "expires_in": 900, "interval": 5}"#;

    /// The organizations that were asked, in the order of the questions.
    fn asked(
        answer: impl Fn(&str) -> &'static str + 'static,
    ) -> (
        http::fake::Serving,
        std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    ) {
        let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let log = asked.clone();
        let server = http::fake::serve(move |request| {
            let path = (request.url)
                .strip_prefix("https://login.microsoftonline.com/")
                .unwrap();
            let (tenant, _) = path.split_once('/').unwrap();
            log.borrow_mut().push(tenant.to_owned());
            (200, answer(tenant).to_owned())
        });
        (server, asked)
    }

    #[test]
    fn the_sign_in_stays_at_the_organization_of_the_link() {
        let tenant = "contoso.onmicrosoft.com";
        let (_server, asked) = asked(|_| CODE);
        let challenge = request_device_code(Some(tenant)).unwrap();
        poll_token(&challenge);
        let _ = refresh("a refresh token", Some(tenant));
        assert_eq!(*asked.borrow(), [tenant; 3]);

        asked.borrow_mut().clear();
        poll_token(&request_device_code(None).unwrap());
        let _ = refresh("a refresh token", None);
        assert_eq!(*asked.borrow(), ["common"; 3]);
    }

    #[test]
    fn an_organization_that_microsoft_does_not_know_by_that_name_is_no_obstacle() {
        let (_server, asked) = asked(|tenant| match tenant {
            "common" => CODE,
            _ => {
                r#"{"error": "invalid_request", "error_description":
                "AADSTS90002: Tenant 'renamed.onmicrosoft.com' not found."}"#
            }
        });
        let challenge = request_device_code(Some("renamed.onmicrosoft.com")).unwrap();
        assert_eq!(challenge.tenant, None);
        assert_eq!(*asked.borrow(), ["renamed.onmicrosoft.com", "common"]);
    }

    #[test]
    fn a_rule_of_the_organization_is_not_taken_for_a_no_of_the_person() {
        let answer = |said: &str| {
            let body = format!(r#"{{"error": "access_denied", "error_description": "{said}"}}"#);
            match classify_token_response(&body) {
                PollOutcome::Failed(error) => Stop::from(&error),
                _ => panic!("no failure"),
            }
        };
        assert_eq!(
            answer("AADSTS53003: Access has been blocked"),
            Stop::Blocked
        );
        assert_eq!(answer("The user declined"), Stop::Declined);
    }
}
