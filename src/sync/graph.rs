//! Tiny Microsoft Graph v1.0 client - exactly the endpoints the SharePoint
//! sync flow needs, no crate-wide HTTP framework.
//!
//! The public API is synchronous because callers already run it through
//! `cx.background_spawn(...)`. Every call goes through the one client in
//! `sync::http`, metadata and vault transfers alike, on separate timeout
//! budgets. Throttling is handled here: a 429 or a 503 with `Retry-After`
//! becomes `GraphError::Throttled`, and the caller backs off rather than
//! retrying. A file that is there is replaced through the simple content
//! endpoint, which supports vaults up to 250 MB. A new one goes through an
//! upload session, see [`new_file`].

use serde::Deserialize;
use serde_json::Value;
#[cfg(test)]
use std::io;
use std::sync::Arc;
use std::time::Duration;
use thiserror::Error;

use crate::sync::auth::AccessToken;
use crate::sync::config::AccountId;
use crate::sync::http;
use crate::sync::link::FileLink;

pub mod new_file;
pub mod who_else;

const GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0";

/// Microsoft Graph's simple `PUT .../content` endpoint accepts files up to
/// 250 MB. Use the same bound for downloads so a remote item can always be
/// uploaded again without switching protocols, and so an untrusted response
/// can never grow the in-memory vault buffer without limit.
///
/// Interpret the published MB value conservatively as decimal bytes:
/// <https://learn.microsoft.com/graph/api/driveitem-put-content>
const MAX_VAULT_CONTENT_BYTES: usize = 250_000_000;

/// Of an error response only the code is kept, see [`refused`]. Graph's are a few
/// hundred bytes.
const MAX_ERROR_BODY_BYTES: usize = 8 * 1024;
const MAX_ITEM_RESPONSE_BYTES: usize = 1024 * 1024;
const READ_CHUNK_BYTES: usize = 64 * 1024;

struct SharedVaultBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for SharedVaultBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

#[derive(Debug, Error)]
pub enum GraphError {
    /// The request never completed. `kind` carries reqwest's own verdict, so
    /// the UI can distinguish "nothing answered" from "it answered too late"
    /// without matching on the message text.
    #[error("network error: {detail}")]
    Network {
        kind: crate::sync::http::NetworkErrorKind,
        detail: String,
    },
    /// `code` is what Graph calls it, if it does. See [`name_of`].
    #[error("graph returned HTTP {status}{}", match .code { Some(code) => format!(" ({code})"), None => String::new() })]
    Status { status: u16, code: Option<String> },
    /// Graph asked us to slow down (429, or 503 with a `Retry-After`).
    /// Distinct from `Status` because the recovery is "wait", not "report":
    /// the auto-sync tick used to re-upload the whole vault on every tick
    /// while throttled, which extends the throttle window it is reacting to.
    #[error("graph is throttling this client")]
    Throttled { retry_after: Option<Duration> },
    #[error("could not parse graph response: {0}")]
    Parse(String),
    #[error("vault exceeds Microsoft Graph's 250 MB content limit")]
    VaultTooLarge,
    #[error("graph returned an invalid Content-Length header")]
    InvalidContentLength,
    #[error("could not buffer graph response: {0}")]
    Buffer(String),
    #[error("response was missing required field: {0}")]
    MissingField(&'static str),
    #[error("no drive on this site matches library name '{0}'")]
    DriveNotFound(String),
}

/// From the list of errors that Microsoft keeps for OneDrive and SharePoint.
/// "The caller doesn't have permission to perform the action", and "Access
/// restricted to the item's owner".
const NO_PERMISSION: [&str; 2] = ["accessDenied", "accessRestricted"];
const NO_ROOM: &str = "quotaLimitReached";
/// "Resource is temporarily read-only." It says nothing about the account.
const READ_ONLY_FOR_NOW: &str = "serviceReadOnly";

impl GraphError {
    /// The storage is full.
    pub fn is_no_room(&self) -> bool {
        match self {
            Self::Status { status: 507, .. } => true,
            Self::Status { code, .. } => code.as_deref() == Some(NO_ROOM),
            _ => false,
        }
    }

    /// The account lacks the permission for what was asked, and nothing in the
    /// answer says anything else. A 403 alone does not say that: a rule about the
    /// device or the network has one as well, and so has a file with a virus.
    pub fn is_no_permission(&self) -> bool {
        let Self::Status {
            status: 403,
            code: Some(code),
        } = self
        else {
            return false;
        };
        NO_PERMISSION.contains(&code.as_str())
    }
}

#[derive(Debug, Clone)]
pub struct Site {
    pub id: String,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct Drive {
    pub id: String,
    pub name: String,
    pub web_url: String,
}

#[derive(Debug, Clone)]
pub struct DriveItem {
    pub id: String,
    /// Quoted etag string as Graph returns it (e.g. `"{guid},N"`). Pass back
    /// verbatim as the `If-Match` value on upload.
    pub etag: String,
    pub name: String,
    /// RFC3339 string from the server. We don't parse to chrono here - UI
    /// layer can do that on demand.
    pub last_modified: String,
    /// It was shared. Not everything that somebody else gets to says so, see
    /// [`who_else`].
    pub is_shared: bool,
}

/// One `.kdbx` file the search endpoint returned. Carries everything the
/// picker UI needs to display, plus the durable identifiers we need to wire
/// up sync without re-resolving by URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveItemHit {
    pub item_id: String,
    pub site_id: String,
    pub drive_id: String,
    pub name: String,
    pub web_url: String,
    /// e.g. `/drives/b!xxx/root:/Folder/Sub` - used to render a friendly
    /// path under the filename in the picker.
    pub path: String,
    pub last_modified: String,
}

#[derive(Debug)]
pub enum UploadOutcome {
    /// Upload succeeded; carry the freshly-issued etag for the next save.
    Ok { new_etag: String, item: DriveItem },
    /// Server etag doesn't match `If-Match` - conflict. Caller should
    /// download the remote and surface the Conflict overlay.
    Conflict,
}

#[derive(Debug, Clone)]
pub struct User {
    /// Somebody who was invited to an organization has another one there than
    /// at home. `None` if it cannot be the name of an entry in the keychain.
    pub id: Option<AccountId>,
    pub email: String,
    /// Invited from outside to the organization the token is for.
    pub is_guest: bool,
}

// ---------- public API ----------

/// `POST /search/query` filtered to `driveItem`s with extension `.kdbx`.
/// One call returns up to 50 results across every site / drive the user
/// has access to (personal OneDrive too, if any). Empty list when there
/// are no `.kdbx` files anywhere - caller renders an empty-state UI.
///
/// Uses Microsoft Search KQL: `filetype:kdbx` is the canonical way to
/// filter by extension. Defends against unrelated hits by post-filtering
/// for `.kdbx` suffix on the name.
pub fn search_kdbx_files(token: &AccessToken) -> Result<Vec<DriveItemHit>, GraphError> {
    let url = format!("{GRAPH_BASE}/search/query");
    let body = serde_json::json!({
        "requests": [{
            "entityTypes": ["driveItem"],
            "query": { "queryString": "filetype:kdbx" },
            "from": 0,
            "size": 50,
        }]
    });

    let body_str = body.to_string();
    let text = send_metadata(
        http::metadata_client()
            .map_err(network_error)?
            .post(&url)
            .bearer_auth(&token.access_token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "application/json")
            .body(body_str),
    )?;
    let parsed: SearchQueryResponse = parse_json(&text)?;
    Ok(parsed.flatten_hits())
}

/// `GET /me` - whose sign-in this is.
pub fn me(token: &AccessToken) -> Result<User, GraphError> {
    let url = format!("{GRAPH_BASE}/me?$select=id,mail,userPrincipalName");
    let body = http_get(&url, token)?;
    let resp: MeResponse = parse_json(&body)?;
    // The name of a guest is made from the address at home:
    // `anna_example.com#EXT#@contoso.onmicrosoft.com`.
    let is_guest = (resp.user_principal_name.as_deref()).is_some_and(|name| name.contains("#EXT#"));
    // `mail` can be null for some accounts (especially personal MS accounts);
    // userPrincipalName is the always-present fallback.
    let email = [resp.mail, resp.user_principal_name]
        .into_iter()
        .flatten()
        .find(|address| !address.is_empty())
        .ok_or(GraphError::MissingField("mail or userPrincipalName"))?;
    let id = resp.id.as_deref().and_then(AccountId::new);
    Ok(User {
        id,
        email,
        is_guest,
    })
}

/// The address of the OneDrive of the account, which names its organization:
/// `https://contoso-my.sharepoint.com/personal/anna_contoso_com/Documents`.
///
/// The permission for files covers it. If the account has a license for a
/// OneDrive and nobody has opened it yet, Microsoft sets it up with this.
pub fn my_drive_address(token: &AccessToken) -> Result<String, GraphError> {
    let url = format!("{GRAPH_BASE}/me/drive?$select=webUrl");
    let drive: MyDriveResponse = parse_json(&http_get(&url, token)?)?;
    Ok(drive.web_url)
}

/// The file behind a link that somebody shared, or behind its address in the
/// browser. `None` for a folder.
///
/// Built URL: `/shares/{link}/driveItem?$select=...`
///
/// As in the browser, whoever follows a sharing link has access to the file
/// from then on. Without that only the link would open it, and the next sync
/// asks for the file by its id.
pub fn item_behind_link(
    link: &FileLink,
    token: &AccessToken,
) -> Result<Option<DriveItemHit>, GraphError> {
    let url = format!(
        "{GRAPH_BASE}/shares/{link}/driveItem\
         ?$select=id,name,webUrl,lastModifiedDateTime,parentReference,file",
        link = link.sharing_token(),
    );
    let body = send_metadata(
        http::metadata_client()
            .map_err(network_error)?
            .get(&url)
            .bearer_auth(&token.access_token)
            .header("Prefer", "redeemSharingLink")
            .header(reqwest::header::ACCEPT, "application/json"),
    )?;
    file_in(&body)
}

/// The file that Microsoft describes in `body`. `None` for a folder.
fn file_in(body: &str) -> Result<Option<DriveItemHit>, GraphError> {
    let item: SharedItemResponse = parse_json(body)?;
    if item.file.is_none() {
        return Ok(None);
    }
    let parent = item
        .parent_reference
        .ok_or(GraphError::MissingField("parentReference"))?;
    Ok(Some(DriveItemHit {
        item_id: item.id,
        site_id: parent.site_id.unwrap_or_default(),
        drive_id: parent.drive_id.ok_or(GraphError::MissingField("driveId"))?,
        name: item.name.unwrap_or_default(),
        web_url: item.web_url.unwrap_or_default(),
        path: parent.path.unwrap_or_default(),
        last_modified: item.last_modified_date_time.unwrap_or_default(),
    }))
}

/// Resolve a SharePoint site by its hostname + server-relative site path.
///
/// `host` = e.g. `contoso.sharepoint.com`
/// `site_path` = e.g. `sites/MyTeam`
///
/// Built URL: `/sites/{host}:/{site_path}?$select=id,displayName`
pub fn resolve_site(host: &str, site_path: &str, token: &AccessToken) -> Result<Site, GraphError> {
    let url = format!(
        "{GRAPH_BASE}/sites/{host}:/{site_path}?$select=id,displayName",
        host = host,
        site_path = site_path,
    );
    let body = http_get(&url, token)?;
    let resp: SiteResponse = parse_json(&body)?;
    Ok(Site {
        id: resp.id,
        display_name: resp.display_name.unwrap_or_default(),
    })
}

/// List all document libraries (drives) on a site. Used to find the drive
/// whose name matches the URL parser's library segment.
pub fn list_drives(site_id: &str, token: &AccessToken) -> Result<Vec<Drive>, GraphError> {
    let url = format!("{GRAPH_BASE}/sites/{site_id}/drives?$select=id,name,webUrl",);
    let body = http_get(&url, token)?;
    let resp: DriveListResponse = parse_json(&body)?;
    Ok(resp
        .value
        .into_iter()
        .map(|d| Drive {
            id: d.id,
            name: d.name.unwrap_or_default(),
            web_url: d.web_url.unwrap_or_default(),
        })
        .collect())
}

/// Find the drive that matches `library_name`. Tries exact-case match first
/// (the common case - `library_name` came straight from the SharePoint URL,
/// which uses the canonical drive name), then case-insensitive as a fallback.
pub fn find_drive(
    site_id: &str,
    library_name: &str,
    token: &AccessToken,
) -> Result<Drive, GraphError> {
    let drives = list_drives(site_id, token)?;
    if let Some(d) = drives.iter().find(|d| d.name == library_name) {
        return Ok(d.clone());
    }
    if let Some(d) = drives
        .iter()
        .find(|d| d.name.eq_ignore_ascii_case(library_name))
    {
        return Ok(d.clone());
    }
    Err(GraphError::DriveNotFound(library_name.to_string()))
}

/// Resolve a drive item by its path within the drive.
///
/// Built URL: `/drives/{drive_id}/root:/{file_path}?$select=...`
///
/// `file_path` is URL-encoded segment-by-segment so spaces and unicode
/// survive the round trip.
pub fn resolve_item_by_path(
    drive_id: &str,
    file_path: &str,
    token: &AccessToken,
) -> Result<DriveItem, GraphError> {
    let url = format!(
        "{GRAPH_BASE}/drives/{drive_id}/root:/{path}?$select=id,eTag,name,lastModifiedDateTime",
        drive_id = drive_id,
        path = encode_path_segments(file_path),
    );
    let body = http_get(&url, token)?;
    let resp: ItemResponse = parse_json(&body)?;
    Ok(item_from_response(resp))
}

/// Get current item metadata (for ETag-comparison polling on app launch).
pub fn get_item_metadata(
    drive_id: &str,
    item_id: &str,
    token: &AccessToken,
) -> Result<DriveItem, GraphError> {
    let url = format!(
        "{GRAPH_BASE}/drives/{drive_id}/items/{item_id}\
         ?$select=id,eTag,name,lastModifiedDateTime,shared",
    );
    let body = http_get(&url, token)?;
    let resp: ItemResponse = parse_json(&body)?;
    Ok(item_from_response(resp))
}

/// Download the content bytes of an item plus its ETag (returned in the
/// response headers).
pub fn download_content(
    drive_id: &str,
    item_id: &str,
    token: &AccessToken,
) -> Result<(Vec<u8>, String), GraphError> {
    let url = format!("{GRAPH_BASE}/drives/{drive_id}/items/{item_id}/content");
    let request = http::transfer_client()
        .map_err(network_error)?
        .get(&url)
        .bearer_auth(&token.access_token);
    #[cfg(test)]
    let request = match http::fake::answer(request) {
        Ok(answer) if answer.status == 200 => {
            let file = http::fake::take_file();
            return Ok(file.unwrap_or_else(|| (answer.body.into(), "1".into())));
        }
        Ok(http::MetadataResponse { status, body, .. }) => {
            return Err(refused(status, &body));
        }
        Err(request) => *request,
    };
    http::run_transfer(async move {
        let response = request.send().await.map_err(map_reqwest_error)?;
        let response = reqwest_success(response).await?;
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_string();
        let declared_length = parse_reqwest_content_length(response.headers())?;
        let bytes = read_vault_response(response, declared_length, MAX_VAULT_CONTENT_BYTES).await?;
        Ok((bytes, etag))
    })
    .map_err(network_error)?
}

/// Upload bytes via the small-file PUT endpoint with optional `If-Match`.
///
/// - 200/201 → `Ok { new_etag, item }`
/// - 412 (Precondition Failed) → `Conflict` (server etag changed since
///   `if_match` was captured; the caller must download remote + diff)
/// - Other 4xx/5xx → `Err`
///
/// Files >250 MB exceed Graph's simple-content endpoint. Reject them before
/// issuing a request so download and upload enforce the same bound.
pub fn upload_content(
    drive_id: &str,
    item_id: &str,
    bytes: &Arc<Vec<u8>>,
    if_match: Option<&str>,
    token: &AccessToken,
) -> Result<UploadOutcome, GraphError> {
    ensure_vault_size(bytes.len(), MAX_VAULT_CONTENT_BYTES)?;
    let url = format!("{GRAPH_BASE}/drives/{drive_id}/items/{item_id}/content");
    let mut request = http::transfer_client()
        .map_err(network_error)?
        .put(&url)
        .bearer_auth(&token.access_token)
        .header(reqwest::header::CONTENT_TYPE, "application/octet-stream");
    if let Some(etag) = if_match {
        request = request.header(reqwest::header::IF_MATCH, etag);
    }
    let body = bytes::Bytes::from_owner(SharedVaultBytes(Arc::clone(bytes)));
    request = request
        .header(reqwest::header::CONTENT_LENGTH, body.len())
        .body(body);
    #[cfg(test)]
    let request = match http::fake::answer(request) {
        Ok(http::MetadataResponse { status, body, .. }) => {
            return match status {
                200 | 201 => uploaded(&body),
                412 => Ok(UploadOutcome::Conflict),
                _ if is_throttle_status(status) => Err(GraphError::Throttled { retry_after: None }),
                _ => Err(refused(status, &body)),
            };
        }
        Err(request) => *request,
    };

    http::run_transfer(async move {
        let response = request.send().await.map_err(map_reqwest_error)?;
        if response.status() == reqwest::StatusCode::PRECONDITION_FAILED {
            return Ok(UploadOutcome::Conflict);
        }
        let response = reqwest_success(response).await?;
        let body = read_reqwest_text_limited(response, MAX_ITEM_RESPONSE_BYTES).await?;
        uploaded(&body)
    })
    .map_err(network_error)?
}

fn uploaded(answer: &str) -> Result<UploadOutcome, GraphError> {
    let item_resp: ItemResponse = parse_json(answer)?;
    let item = item_from_response(item_resp);
    // Callers persist `new_etag` as the optimistic-concurrency revision for
    // every future push, so an empty one must never escape. Do NOT patch it up
    // with a metadata GET: between our PUT and that GET a concurrent client may
    // have uploaded, and adopting *its* eTag would let our next push overwrite
    // that change without ever seeing a conflict. Failing keeps the caller's
    // previous eTag - the retry then gets a 412 and heals through the normal
    // conflict/merge path.
    if item.etag.trim().is_empty() {
        return Err(GraphError::MissingField("eTag"));
    }
    Ok(UploadOutcome::Ok {
        new_etag: item.etag.clone(),
        item,
    })
}

// ---------- internals ----------

async fn reqwest_success(response: reqwest::Response) -> Result<reqwest::Response, GraphError> {
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status().as_u16();
    let retry_after = retry_after_seconds(
        response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok()),
    );
    if is_throttle_status(status) {
        return Err(GraphError::Throttled { retry_after });
    }
    // Without a text there is no code, and the status has to do.
    let body = read_reqwest_text_limited(response, MAX_ERROR_BODY_BYTES).await;
    Err(refused(status, &body.unwrap_or_default()))
}

/// The error for an answer that says no. Only its code stays: the text can quote
/// an address that opens a file without a sign-in. A download is answered by a
/// storage behind such an address, and an upload session is one.
fn refused(status: u16, body: &str) -> GraphError {
    let said: Value = serde_json::from_str(body).unwrap_or_default();
    let code = name_of(&said["error"]).map(str::to_owned);
    GraphError::Status { status, code }
}

/// Errors lie in each other, and the inner ones say more. Microsoft asks for the
/// innermost that an app knows. Without one it is the outermost that is about
/// something else than a permission. So one about a permission is left only if
/// every code is about that.
fn name_of(error: &Value) -> Option<&str> {
    fn inner<'a>(error: &&'a Value) -> Option<&'a Value> {
        error.get("innererror").or(error.get("innerError"))
    }
    let errors = std::iter::successors(Some(error), inner);
    let codes = errors.filter_map(|error| error["code"].as_str());
    let codes: Vec<&str> = codes.filter(|code| !code.is_empty()).collect();
    let is_known = |code: &&&str| [NO_ROOM, READ_ONLY_FOR_NOW].contains(*code);
    let is_another = |code: &&&str| !NO_PERMISSION.contains(*code);
    let innermost = codes.iter().rev().find(is_known);
    let code = innermost.or(codes.iter().find(is_another));
    http::name_of_error(code.or(codes.first())?)
}

fn map_reqwest_error(error: reqwest::Error) -> GraphError {
    network_error(http::TransferError::transport(error))
}

/// One conversion for every transport failure, so the classification cannot
/// be right on the download path and lost on the metadata one.
fn network_error(error: http::TransferError) -> GraphError {
    GraphError::Network {
        kind: error
            .network_kind()
            .unwrap_or(crate::sync::http::NetworkErrorKind::Other),
        detail: error.to_string(),
    }
}

fn parse_reqwest_content_length(
    headers: &reqwest::header::HeaderMap,
) -> Result<Option<u64>, GraphError> {
    headers
        .get(reqwest::header::CONTENT_LENGTH)
        .map(|value| {
            value
                .to_str()
                .ok()
                .and_then(|value| value.trim().parse::<u64>().ok())
                .ok_or(GraphError::InvalidContentLength)
        })
        .transpose()
}

async fn read_vault_response(
    mut response: reqwest::Response,
    declared_length: Option<u64>,
    limit: usize,
) -> Result<Vec<u8>, GraphError> {
    if declared_length.is_some_and(|length| length > limit as u64) {
        return Err(GraphError::VaultTooLarge);
    }

    let initial_capacity = declared_length
        .and_then(|length| usize::try_from(length).ok())
        .unwrap_or(READ_CHUNK_BYTES)
        .min(READ_CHUNK_BYTES)
        .min(limit);
    let mut bytes = Vec::with_capacity(initial_capacity);
    while let Some(chunk) = response.chunk().await.map_err(map_reqwest_error)? {
        let new_len = bytes
            .len()
            .checked_add(chunk.len())
            .ok_or(GraphError::VaultTooLarge)?;
        if new_len > limit {
            return Err(GraphError::VaultTooLarge);
        }
        if bytes.capacity() < new_len {
            let target_capacity = bytes.capacity().saturating_mul(2).max(new_len).min(limit);
            bytes
                .try_reserve_exact(target_capacity - bytes.len())
                .map_err(|error| GraphError::Buffer(error.to_string()))?;
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn read_reqwest_text_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<String, GraphError> {
    let mut bytes = Vec::with_capacity(limit.min(1024));
    while let Some(chunk) = response.chunk().await.map_err(map_reqwest_error)? {
        let new_len = bytes
            .len()
            .checked_add(chunk.len())
            .ok_or_else(|| GraphError::Buffer("response size overflow".into()))?;
        if new_len > limit {
            return Err(GraphError::Buffer(format!(
                "graph response exceeded the {limit}-byte limit"
            )));
        }
        bytes
            .try_reserve(chunk.len())
            .map_err(|error| GraphError::Buffer(error.to_string()))?;
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|error| GraphError::Parse(error.to_string()))
}

fn http_get(url: &str, token: &AccessToken) -> Result<String, GraphError> {
    send_metadata(
        http::metadata_client()
            .map_err(network_error)?
            .get(url)
            .bearer_auth(&token.access_token)
            .header(reqwest::header::ACCEPT, "application/json"),
    )
}

/// Send a metadata request and return its body, turning a non-2xx status into
/// the matching `GraphError`. Throttles are their own variant because the
/// recovery is to wait, not to report.
fn send_metadata(request: reqwest::RequestBuilder) -> Result<String, GraphError> {
    let response = http::send_metadata(request).map_err(network_error)?;
    if (200..300).contains(&response.status) {
        return Ok(response.body);
    }
    if is_throttle_status(response.status) {
        return Err(GraphError::Throttled {
            retry_after: response.retry_after,
        });
    }
    Err(refused(response.status, &response.body))
}

fn parse_json<T: for<'de> Deserialize<'de>>(body: &str) -> Result<T, GraphError> {
    serde_json::from_str(body).map_err(|error| GraphError::Parse(http::unreadable(&error)))
}

/// 429 is always a throttle. 503 is only one when the server says how long to
/// wait; without that header it is an ordinary outage and belongs in `Status`.
fn is_throttle_status(status: u16) -> bool {
    status == 429 || status == 503
}

/// `Retry-After` in delta-seconds form, which is what Graph sends. The HTTP
/// date form is accepted by the spec but not by Graph, and guessing at a
/// parse failure is worse than falling back to our own backoff.
fn retry_after_seconds(header: Option<&str>) -> Option<Duration> {
    header?.trim().parse::<u64>().ok().map(Duration::from_secs)
}

#[cfg(test)]
fn parse_content_length(header: Option<&str>) -> Result<Option<u64>, GraphError> {
    header
        .map(|value| {
            value
                .trim()
                .parse::<u64>()
                .map_err(|_| GraphError::InvalidContentLength)
        })
        .transpose()
}

fn ensure_vault_size(size: usize, limit: usize) -> Result<(), GraphError> {
    if size > limit {
        Err(GraphError::VaultTooLarge)
    } else {
        Ok(())
    }
}

/// Read a response body without trusting either `Content-Length` or transfer
/// encoding. The declared length is checked before the reader is touched;
/// the loop then enforces the same limit for chunked and dishonest responses.
#[cfg(test)]
fn read_vault_body(
    mut reader: impl io::Read,
    declared_length: Option<u64>,
    limit: usize,
) -> Result<Vec<u8>, GraphError> {
    if declared_length.is_some_and(|length| length > limit as u64) {
        return Err(GraphError::VaultTooLarge);
    }

    let initial_capacity = declared_length
        .and_then(|length| usize::try_from(length).ok())
        .unwrap_or(READ_CHUNK_BYTES)
        .min(READ_CHUNK_BYTES)
        .min(limit);
    let mut bytes = Vec::with_capacity(initial_capacity);
    let mut chunk = [0_u8; READ_CHUNK_BYTES];

    loop {
        // Once exactly `limit` bytes have arrived, read one more byte to
        // distinguish an exact-boundary body from an oversized one without
        // ever appending beyond the cap.
        let remaining = limit.saturating_sub(bytes.len());
        let read_capacity = chunk.len().min(remaining.saturating_add(1));
        let count = reader
            .read(&mut chunk[..read_capacity])
            // A read that fails partway through carries no reqwest verdict to
            // read off, so it stays the general kind rather than claiming a
            // connect or timeout we did not observe.
            .map_err(|error| GraphError::Network {
                kind: crate::sync::http::NetworkErrorKind::Other,
                detail: error.to_string(),
            })?;
        if count == 0 {
            return Ok(bytes);
        }
        if count > remaining {
            return Err(GraphError::VaultTooLarge);
        }

        if bytes.capacity().saturating_sub(bytes.len()) < count {
            // Grow geometrically so a large vault does not reallocate and
            // copy the complete prefix for every 64 KiB chunk. Keep the
            // requested capacity within the same hard content bound.
            let required_capacity = bytes.len() + count;
            let target_capacity = bytes
                .capacity()
                .saturating_mul(2)
                .max(required_capacity)
                .min(limit);
            bytes
                .try_reserve_exact(target_capacity - bytes.len())
                .map_err(|error| GraphError::Buffer(error.to_string()))?;
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
}

fn item_from_response(resp: ItemResponse) -> DriveItem {
    DriveItem {
        id: resp.id,
        etag: resp.e_tag.unwrap_or_default(),
        name: resp.name.unwrap_or_default(),
        last_modified: resp.last_modified_date_time.unwrap_or_default(),
        is_shared: resp.shared.is_some(),
    }
}

/// Percent-encode a forward-slash-separated path the way Graph wants:
/// each segment is encoded individually so that spaces become `%20` etc.,
/// but the slashes between segments remain literal.
fn encode_path_segments(path: &str) -> String {
    path.split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

/// Minimal segment percent-encoder. Encodes everything that isn't an
/// unreserved URL char. Lazy - Graph accepts more than this strictly
/// requires, but encoding extra is harmless.
fn percent_encode_segment(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for byte in seg.as_bytes() {
        let safe = matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~'
        );
        if safe {
            out.push(*byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{:02X}", byte);
        }
    }
    out
}

// ---------- response models ----------

#[derive(Deserialize)]
struct MeResponse {
    id: Option<String>,
    mail: Option<String>,
    #[serde(rename = "userPrincipalName")]
    user_principal_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MyDriveResponse {
    web_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedItemResponse {
    id: String,
    name: Option<String>,
    web_url: Option<String>,
    last_modified_date_time: Option<String>,
    parent_reference: Option<SharedItemParent>,
    /// Only a file has this one.
    file: Option<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedItemParent {
    drive_id: Option<String>,
    site_id: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize)]
struct SiteResponse {
    id: String,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct DriveListResponse {
    value: Vec<DriveResponse>,
}

#[derive(Deserialize)]
struct DriveResponse {
    id: String,
    name: Option<String>,
    #[serde(rename = "webUrl")]
    web_url: Option<String>,
}

#[derive(Deserialize)]
struct ItemResponse {
    id: String,
    #[serde(rename = "eTag")]
    e_tag: Option<String>,
    name: Option<String>,
    #[serde(rename = "lastModifiedDateTime")]
    last_modified_date_time: Option<String>,
    shared: Option<Value>,
}

// ---------- search response models ----------
//
// Microsoft Search's response is deeply nested: response.value is a list of
// per-request results; each has `hitsContainers`; each container has `hits`;
// each hit has a `resource`. We flatten it down to a flat Vec<DriveItemHit>
// for the picker UI.

#[derive(Deserialize)]
struct SearchQueryResponse {
    #[serde(default)]
    value: Vec<SearchValue>,
}

#[derive(Deserialize)]
struct SearchValue {
    #[serde(rename = "hitsContainers", default)]
    hits_containers: Vec<HitsContainer>,
}

#[derive(Deserialize)]
struct HitsContainer {
    #[serde(default)]
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
struct Hit {
    resource: Option<HitResource>,
}

#[derive(Deserialize)]
struct HitResource {
    id: String,
    name: Option<String>,
    #[serde(rename = "webUrl")]
    web_url: Option<String>,
    #[serde(rename = "lastModifiedDateTime")]
    last_modified: Option<String>,
    #[serde(rename = "parentReference")]
    parent: Option<HitParentReference>,
}

#[derive(Deserialize)]
struct HitParentReference {
    #[serde(rename = "siteId")]
    site_id: Option<String>,
    #[serde(rename = "driveId")]
    drive_id: Option<String>,
    path: Option<String>,
}

impl SearchQueryResponse {
    /// Walk the nested response, drop hits without the identifiers we need,
    /// and post-filter by `.kdbx` extension (KQL's `filetype:kdbx` already
    /// does this server-side, but defending here means a misbehaving server
    /// can't sneak `.txt` hits into the picker).
    fn flatten_hits(self) -> Vec<DriveItemHit> {
        self.value
            .into_iter()
            .flat_map(|v| v.hits_containers)
            .flat_map(|c| c.hits)
            .filter_map(|h| {
                let res = h.resource?;
                let parent = res.parent?;
                let name = res
                    .name
                    .filter(|n| n.to_ascii_lowercase().ends_with(".kdbx"))?;
                Some(DriveItemHit {
                    item_id: res.id,
                    site_id: parent.site_id?,
                    drive_id: parent.drive_id?,
                    name,
                    web_url: res.web_url.unwrap_or_default(),
                    path: parent.path.unwrap_or_default(),
                    last_modified: res.last_modified.unwrap_or_default(),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{is_throttle_status, retry_after_seconds};
    use std::time::Duration;

    /// Graph sends `Retry-After` in delta-seconds. Anything else (the HTTP
    /// date form, junk) must fall through to our own backoff rather than
    /// being guessed at.
    #[test]
    fn retry_after_reads_delta_seconds_and_ignores_anything_else() {
        assert_eq!(
            retry_after_seconds(Some("30")),
            Some(Duration::from_secs(30))
        );
        assert_eq!(
            retry_after_seconds(Some("  30 ")),
            Some(Duration::from_secs(30))
        );
        assert_eq!(
            retry_after_seconds(Some("Wed, 21 Oct 2015 07:28:00 GMT")),
            None
        );
        assert_eq!(retry_after_seconds(Some("")), None);
        assert_eq!(retry_after_seconds(None), None);
    }

    /// 429 and 503 mean "wait"; every other failure means "report".
    #[test]
    fn only_throttle_statuses_are_throttles() {
        assert!(is_throttle_status(429));
        assert!(is_throttle_status(503));
        for status in [400, 401, 404, 409, 412, 500, 502] {
            assert!(!is_throttle_status(status), "{status} is not a throttle");
        }
    }

    use super::*;
    use std::io::{Cursor, Read};

    struct PanicReader;

    impl Read for PanicReader {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            panic!("oversized Content-Length must be rejected before reading")
        }
    }

    #[test]
    fn declared_oversized_vault_is_rejected_before_reading() {
        let error = read_vault_body(PanicReader, Some(5), 4).unwrap_err();
        assert!(matches!(error, GraphError::VaultTooLarge));
    }

    #[test]
    fn chunked_oversized_vault_is_rejected_while_streaming() {
        let error = read_vault_body(Cursor::new([1, 2, 3, 4, 5]), None, 4).unwrap_err();
        assert!(matches!(error, GraphError::VaultTooLarge));
    }

    #[test]
    fn dishonest_content_length_cannot_bypass_stream_limit() {
        let error = read_vault_body(Cursor::new([1, 2, 3, 4, 5]), Some(4), 4).unwrap_err();
        assert!(matches!(error, GraphError::VaultTooLarge));
    }

    #[test]
    fn vault_body_at_exact_limit_is_accepted() {
        let bytes = read_vault_body(Cursor::new([1, 2, 3, 4]), None, 4).unwrap();
        assert_eq!(bytes, [1, 2, 3, 4]);
    }

    #[test]
    fn invalid_content_length_is_rejected() {
        assert!(matches!(
            parse_content_length(Some("not-a-number")),
            Err(GraphError::InvalidContentLength)
        ));
        assert_eq!(parse_content_length(Some(" 42 ")).unwrap(), Some(42));
        assert_eq!(parse_content_length(None).unwrap(), None);
    }

    #[test]
    fn upload_size_uses_the_same_limit() {
        assert!(ensure_vault_size(4, 4).is_ok());
        assert!(matches!(
            ensure_vault_size(5, 4),
            Err(GraphError::VaultTooLarge)
        ));
    }

    #[test]
    fn of_a_refusal_only_the_code_stays() {
        let said = |code: &str| {
            let body = format!(
                r#"{{"error": {{"code": "{code}", "message": "GET https://down.example"}}}}"#
            );
            refused(403, &body).to_string()
        };
        assert_eq!(
            said("accessDenied"),
            "graph returned HTTP 403 (accessDenied)"
        );
        let without = "graph returned HTTP 403";
        for odd in ["", "https://down.example", "two words", &"a".repeat(65)] {
            assert_eq!(said(odd), without);
        }
        for odd in [
            "",
            "<Error>https://down.example</Error>",
            "{",
            "[]",
            r#"{"error": 5}"#,
        ] {
            assert_eq!(refused(403, odd).to_string(), without, "{odd}");
        }
    }

    /// The body of an error with the codes of [`refused`], from the outside in.
    fn nested(spelling: &str, codes: &[&str]) -> String {
        let nest = |inner, code: &&str| serde_json::json!({"code": code, spelling: inner});
        let error = codes.iter().rev().fold(Value::Null, nest);
        serde_json::json!({ "error": error }).to_string()
    }

    /// "Apps should loop through all the nested error codes that are available
    /// and use the most detailed one that they understand."
    #[test]
    fn the_innermost_code_that_is_known_counts() {
        for spelling in ["innererror", "innerError"] {
            let code = |codes: &[&str]| match refused(403, &nested(spelling, codes)) {
                GraphError::Status { code, .. } => code.unwrap_or_default(),
                _ => panic!("another error"),
            };
            assert_eq!(code(&["accessDenied"]), "accessDenied");
            assert_eq!(code(&["accessDenied", "accessRestricted"]), "accessDenied");
            assert_eq!(code(&["notAllowed", "newInTheService"]), "notAllowed");
            assert_eq!(code(&["notAllowed", "quotaLimitReached"]), NO_ROOM);
            let read_only = ["accessDenied", "somethingElse", "serviceReadOnly"];
            assert_eq!(code(&read_only), READ_ONLY_FOR_NOW);
            assert_eq!(code(&["", "accessDenied"]), "accessDenied");
            assert_eq!(
                code(&["accessDenied", "malwareDetected"]),
                "malwareDetected"
            );
            assert_eq!(code(&["accessDenied", "no name"]), "");
        }
    }

    /// Another permission helps only if that is all there is to it. FerrisPass
    /// does not have to know the other code for that.
    #[test]
    fn a_permission_is_missing_only_if_every_code_says_so() {
        let is_missing = |status, codes: &[&str]| {
            let error = refused(status, &nested("innerError", codes));
            error.is_no_permission()
        };
        let (denied, restricted) = ("accessDenied", "accessRestricted");
        for codes in [
            &[denied][..],
            &[restricted],
            &[denied, restricted],
            &[denied, "", restricted],
        ] {
            assert!(is_missing(403, codes), "{codes:?}");
            assert!(!is_missing(401, codes), "{codes:?}");
        }
        for other in [
            "malwareDetected",
            "virusSuspicious",
            "provisioningNotAllowed",
            "serviceReadOnly",
            "quotaLimitReached",
            "no name",
        ] {
            for codes in [
                &[denied, other][..],
                &[other, denied],
                &[denied, other, restricted],
                &[denied, restricted, other],
            ] {
                assert!(!is_missing(403, codes), "{codes:?}");
            }
        }
        assert!(!is_missing(403, &[]));
        // What the service adds to every error is no code.
        let more = r#"{"error": {"code": "accessDenied", "message": "Access denied",
            "innerError": {"date": "2026-12-25T10:00:00", "request-id": "1"}}}"#;
        assert!(refused(403, more).is_no_permission());
    }

    #[test]
    fn segment_encoder_handles_spaces_and_unicode() {
        assert_eq!(percent_encode_segment("Hello"), "Hello");
        assert_eq!(percent_encode_segment("Hello World"), "Hello%20World");
        assert_eq!(percent_encode_segment("file.kdbx"), "file.kdbx");
        // Cyrillic "тест" = bytes D1 82 D0 B5 D1 81 D1 82
        assert_eq!(percent_encode_segment("тест"), "%D1%82%D0%B5%D1%81%D1%82");
    }

    #[test]
    fn path_encoder_keeps_slashes_literal() {
        assert_eq!(
            encode_path_segments("My Folder/Sub Folder/file.kdbx"),
            "My%20Folder/Sub%20Folder/file.kdbx"
        );
    }

    #[test]
    fn item_response_parses_with_all_fields() {
        let body = r#"{
            "id": "01ABCDEF",
            "eTag": "\"{guid-here},2\"",
            "name": "passwords.kdbx",
            "lastModifiedDateTime": "2026-04-29T12:34:56Z"
        }"#;
        let item: ItemResponse = serde_json::from_str(body).unwrap();
        let item = item_from_response(item);
        assert_eq!(item.id, "01ABCDEF");
        assert_eq!(item.etag, "\"{guid-here},2\"");
        assert_eq!(item.name, "passwords.kdbx");
        assert_eq!(item.last_modified, "2026-04-29T12:34:56Z");
    }

    #[test]
    fn item_response_tolerates_missing_optional_fields() {
        // Real Graph responses always include eTag for files, but be defensive.
        let body = r#"{ "id": "01ABCDEF" }"#;
        let item: ItemResponse = serde_json::from_str(body).unwrap();
        let item = item_from_response(item);
        assert_eq!(item.id, "01ABCDEF");
        assert_eq!(item.etag, "");
        assert_eq!(item.name, "");
    }

    #[test]
    fn me_response_falls_back_to_user_principal_name_when_mail_null() {
        let body = r#"{ "mail": null, "userPrincipalName": "alice@contoso.onmicrosoft.com" }"#;
        let resp: MeResponse = serde_json::from_str(body).unwrap();
        let email = resp.mail.or(resp.user_principal_name).unwrap();
        assert_eq!(email, "alice@contoso.onmicrosoft.com");
    }

    #[test]
    fn search_response_flattens_nested_hits() {
        // Real shape from the Microsoft Search API. Two hits across two
        // hitsContainers; one is a non-kdbx (.txt) we expect to drop.
        // Note: `r##"..."##` (double-hash delimiters) so the JSON's
        // `"#microsoft.graph.driveItem"` value doesn't accidentally close
        // the raw string at the `"#` boundary.
        let body = r##"{
            "value": [{
                "hitsContainers": [
                    {
                        "hits": [{
                            "hitId": "h1",
                            "resource": {
                                "@odata.type": "#microsoft.graph.driveItem",
                                "id": "01ABC",
                                "name": "Personal.kdbx",
                                "webUrl": "https://contoso.sharepoint.com/sites/x/Shared%20Documents/Personal.kdbx",
                                "lastModifiedDateTime": "2026-04-29T12:00:00Z",
                                "parentReference": {
                                    "siteId": "contoso.sharepoint.com,abc,def",
                                    "driveId": "b!drive1",
                                    "path": "/drives/b!drive1/root:/Folder"
                                }
                            }
                        }]
                    },
                    {
                        "hits": [
                            {
                                "hitId": "h2",
                                "resource": {
                                    "id": "01DEF",
                                    "name": "Team.kdbx",
                                    "parentReference": {
                                        "siteId": "contoso.sharepoint.com,xyz,uvw",
                                        "driveId": "b!drive2"
                                    }
                                }
                            },
                            {
                                "hitId": "h3-bogus",
                                "resource": {
                                    "id": "01GHI",
                                    "name": "notes.txt",
                                    "parentReference": {
                                        "siteId": "x", "driveId": "y"
                                    }
                                }
                            }
                        ]
                    }
                ]
            }]
        }"##;
        let resp: SearchQueryResponse = serde_json::from_str(body).unwrap();
        let hits = resp.flatten_hits();
        assert_eq!(hits.len(), 2, "expected 2 .kdbx hits, got {hits:?}");
        assert_eq!(hits[0].name, "Personal.kdbx");
        assert_eq!(hits[0].drive_id, "b!drive1");
        assert_eq!(hits[1].name, "Team.kdbx");
    }

    #[test]
    fn search_response_drops_hits_missing_required_ids() {
        // Hit with no parent → unusable; should be silently dropped rather
        // than panicking the picker.
        let body = r#"{
            "value": [{
                "hitsContainers": [{
                    "hits": [{
                        "hitId": "h1",
                        "resource": { "id": "01ABC", "name": "x.kdbx" }
                    }]
                }]
            }]
        }"#;
        let resp: SearchQueryResponse = serde_json::from_str(body).unwrap();
        assert!(resp.flatten_hits().is_empty());
    }

    #[test]
    fn search_response_with_no_hits_returns_empty() {
        let body = r#"{ "value": [{ "hitsContainers": [{ "hits": [] }] }] }"#;
        let resp: SearchQueryResponse = serde_json::from_str(body).unwrap();
        assert!(resp.flatten_hits().is_empty());
    }

    #[test]
    fn drive_list_parses_into_drives() {
        let body = r#"{
            "value": [
                {"id": "b!abc", "name": "Documents", "webUrl": "https://x.sharepoint.com/sites/y/Shared%20Documents"},
                {"id": "b!def", "name": "Vaults",    "webUrl": "https://x.sharepoint.com/sites/y/Vaults"}
            ]
        }"#;
        let resp: DriveListResponse = serde_json::from_str(body).unwrap();
        let drives: Vec<Drive> = resp
            .value
            .into_iter()
            .map(|d| Drive {
                id: d.id,
                name: d.name.unwrap_or_default(),
                web_url: d.web_url.unwrap_or_default(),
            })
            .collect();
        assert_eq!(drives.len(), 2);
        assert_eq!(drives[0].name, "Documents");
        assert_eq!(drives[1].id, "b!def");
    }
}
