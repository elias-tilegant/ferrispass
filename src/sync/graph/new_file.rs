//! A new file in the OneDrive of the account.
//!
//! None of this replaces a file that is there:
//!
//!   - Before anything is sent, somebody looks whether the name is free.
//!   - The file comes through an upload session that has to fail if the name is
//!     taken. For those Microsoft documents what happens then: status 409 and
//!     `nameAlreadyExists`. For a simple upload it does not.
//!   - An answer that nobody knows counts as "nothing was made". If the last
//!     part was sent by then, the file can be there all the same. So the session
//!     is ended, and what lies there now is compared with what was sent. The
//!     same bytes can come from another Mac that has the same vault. So such a
//!     file is good to sync with, and never deleted from here.
//!
//! <https://learn.microsoft.com/graph/api/driveitem-createuploadsession>

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;

use super::{
    DriveItemHit, GRAPH_BASE, GraphError, MAX_VAULT_CONTENT_BYTES, SharedVaultBytes,
    download_content, ensure_vault_size, file_in, http_get, network_error, parse_json,
    percent_encode_segment, send_metadata,
};
use crate::sync::auth::AccessToken;
use crate::sync::http;

/// The folder that all of them go into. It is made with the first one and stays
/// if that fails, as an empty folder.
pub const FOLDER: &str = "FerrisPass";

/// What one request sends at most. It has to be a multiple of 320 KiB, and
/// Microsoft recommends 5 to 10 MiB.
const PART: usize = 32 * 320 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    pub drive_id: String,
    pub item_id: String,
    /// Empty if Microsoft did not say it.
    pub web_url: String,
    /// The version with the bytes that were sent. Empty if Microsoft did not say
    /// it. Asking for it later could give the one of somebody else's change.
    pub etag: String,
    /// Microsoft has said that this call made it. Otherwise it was found by its
    /// bytes, and can be the copy of somebody who has sent the same vault.
    pub is_ours: bool,
}

#[derive(Debug, Error)]
pub enum NotMade {
    /// See [`is_name_allowed`]. Nothing was sent.
    #[error("OneDrive takes no file with this name")]
    NameNotAllowed,
    /// Nothing was sent.
    #[error("the vault has no content")]
    NoContent,
    /// The file that has the name is as it was.
    #[error("OneDrive already has a file with this name")]
    NameIsTaken,
    #[error("there is no room left in OneDrive")]
    NoRoom,
    /// Something else has the name of the folder: a file, or a shortcut to a
    /// folder of somebody else. Trying again does not help.
    #[error("OneDrive has something else that is called {FOLDER}")]
    FolderIsTaken,
    #[error("no file was made: {0}")]
    Nothing(#[from] GraphError),
    /// The last part was sent, no answer came, and nobody could look then. Whoever
    /// is told has to hear that the file may be there.
    #[error("nobody knows whether the file was made")]
    NobodyKnows,
}

/// Whether OneDrive takes a file with this name. Without a name, or with one like
/// `..`, the address of the file would lead somewhere else.
///
/// <https://support.microsoft.com/office/64883a5d-228e-48f5-b3d2-eb39e07630fa>
/// <https://learn.microsoft.com/graph/onedrive-addressing-driveitems>
pub fn is_name_allowed(name: &str) -> bool {
    let is_too_long = name.encode_utf16().count() > 255;
    let has_odd_sign = name.contains(|c: char| c.is_control() || "\"*:<>?/\\|".contains(c));
    let has_odd_end = name.trim() != name || name.starts_with('~') || name.ends_with('.');
    let name = name.to_ascii_lowercase();
    // Windows takes some for a device, whatever comes after the dot.
    let stem = name.split('.').next().unwrap_or_default();
    let port = (stem.strip_prefix("com")).or_else(|| stem.strip_prefix("lpt"));
    let is_device = matches!(stem, "con" | "prn" | "aux" | "nul")
        || port.is_some_and(|port| matches!(port.as_bytes(), [b'0'..=b'9']));
    let is_reserved =
        is_device || matches!(&*name, "" | ".lock" | "desktop.ini") || name.contains("_vti_");
    !(is_too_long || has_odd_sign || has_odd_end || is_reserved)
}

/// Makes the file `name` with `bytes` in the folder [`FOLDER`].
pub fn make(name: &str, bytes: &Arc<Vec<u8>>, token: &AccessToken) -> Result<NewFile, NotMade> {
    if !is_name_allowed(name) {
        return Err(NotMade::NameNotAllowed);
    }
    if bytes.is_empty() {
        return Err(NotMade::NoContent);
    }
    ensure_vault_size(bytes.len(), MAX_VAULT_CONTENT_BYTES)?;
    let drive: HasId = parse_json(&http_get(
        &format!("{GRAPH_BASE}/me/drive?$select=id"),
        token,
    )?)?;
    let folder = folder(&drive.id, token)?;
    let place = Place {
        address: format!(
            "{GRAPH_BASE}/drives/{}/items/{folder}:/{}:",
            drive.id,
            percent_encode_segment(name)
        ),
        drive_id: drive.id,
        token,
    };
    if place.look()?.is_some() {
        return Err(NotMade::NameIsTaken);
    }
    let session = place.begin(name).map_err(not_made)?;
    let (is_all_sent, why) = match send(&session, bytes) {
        Ok(made) => return Ok(place.file(made, true)),
        Err((is_all_sent, error)) => (is_all_sent, not_made(error)),
    };
    let is_over = end(&session);
    match why {
        // Without the last part there is no file.
        why @ (NotMade::Nothing(_) | NotMade::NoRoom) if is_all_sent => {
            place.what_is_there(bytes, is_over, why)
        }
        why => Err(why),
    }
}

/// The file `name` in the folder [`FOLDER`], if there is one. Nothing is made for
/// the look, and no folder either.
pub fn find(name: &str, token: &AccessToken) -> Result<Option<DriveItemHit>, GraphError> {
    if !is_name_allowed(name) {
        return Ok(None);
    }
    let drive: HasId = parse_json(&http_get(
        &format!("{GRAPH_BASE}/me/drive?$select=id"),
        token,
    )?)?;
    let url = format!(
        "{GRAPH_BASE}/drives/{}/root:/{FOLDER}/{}\
         ?$select=id,name,webUrl,lastModifiedDateTime,parentReference,file",
        drive.id,
        percent_encode_segment(name)
    );
    match if_there(http_get(&url, token))? {
        Some(body) => file_in(&body),
        None => Ok(None),
    }
}

/// Deletes a file that was just made, if nobody has changed it since. Microsoft
/// keeps it in the recycle bin. Only for one that [is ours](NewFile::is_ours).
///
/// After an error it can be gone all the same: the answer can have got lost.
pub fn take_back(file: &NewFile, token: &AccessToken) -> Result<(), GraphError> {
    if file.etag.is_empty() {
        return Err(GraphError::MissingField("eTag"));
    }
    let (drive, item) = (&file.drive_id, &file.item_id);
    let request = http::metadata_client()
        .map_err(network_error)?
        .delete(format!("{GRAPH_BASE}/drives/{drive}/items/{item}"))
        .bearer_auth(&token.access_token)
        .header(reqwest::header::IF_MATCH, &file.etag);
    // Without it there is nothing to delete.
    if_there(send_metadata(request)).map(drop)
}

/// The two refusals that Microsoft documents. Anything else is just an error.
fn not_made(error: GraphError) -> NotMade {
    match &error {
        full if full.is_no_room() => NotMade::NoRoom,
        GraphError::Status {
            status: 409,
            code: Some(code),
        } if code == "nameAlreadyExists" => NotMade::NameIsTaken,
        _ => NotMade::Nothing(error),
    }
}

#[derive(Deserialize)]
struct HasId {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Folder {
    id: String,
    folder: Option<Value>,
    /// Somebody else's folder that this account has a shortcut to.
    remote_item: Option<Value>,
}

/// The id of [`FOLDER`], which is made if it is not there.
fn folder(drive: &str, token: &AccessToken) -> Result<String, NotMade> {
    let here = format!("{GRAPH_BASE}/drives/{drive}/root:/{FOLDER}?$select=id,folder,remoteItem");
    let body = match if_there(http_get(&here, token))? {
        Some(body) => body,
        None => {
            let new = json!({
                "name": FOLDER, "folder": {}, "@microsoft.graph.conflictBehavior": "fail",
            });
            let root = format!("{GRAPH_BASE}/drives/{drive}/root/children");
            match post(&root, &new, token) {
                // Another device has made it meanwhile.
                Err(GraphError::Status { status: 409, .. }) => http_get(&here, token)?,
                made => made.map_err(not_made)?,
            }
        }
    };
    let found: Folder = parse_json(&body)?;
    if found.folder.is_none() || found.remote_item.is_some() {
        return Err(NotMade::FolderIsTaken);
    }
    Ok(found.id)
}

fn if_there(answer: Result<String, GraphError>) -> Result<Option<String>, GraphError> {
    match answer {
        Err(GraphError::Status { status: 404, .. }) => Ok(None),
        answer => answer.map(Some),
    }
}

fn post(url: &str, body: &Value, token: &AccessToken) -> Result<String, GraphError> {
    send_metadata(
        http::metadata_client()
            .map_err(network_error)?
            .post(url)
            .bearer_auth(&token.access_token)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "application/json")
            .body(body.to_string()),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Made {
    id: String,
    web_url: Option<String>,
    #[serde(rename = "eTag")]
    etag: Option<String>,
    size: Option<u64>,
}

/// Where whoever has it can send the file, without signing in. So it is as
/// secret as a token, and no error may contain it.
struct Session(String);

/// The place of a file that is not there yet.
struct Place<'a> {
    address: String,
    drive_id: String,
    token: &'a AccessToken,
}

impl Place<'_> {
    fn look(&self) -> Result<Option<Made>, GraphError> {
        let address = self.address.trim_end_matches(':');
        let address = format!("{address}?$select=id,webUrl,eTag,size");
        if_there(http_get(&address, self.token))?
            .map(|body| parse_json(&body))
            .transpose()
    }

    fn begin(&self, name: &str) -> Result<Session, GraphError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Begun {
            upload_url: String,
        }
        let what = json!({
            "item": { "@microsoft.graph.conflictBehavior": "fail", "name": name },
        });
        let url = format!("{}/createUploadSession", self.address);
        let begun: Begun = parse_json(&post(&url, &what, self.token)?)?;
        Ok(Session(begun.upload_url))
    }

    fn file(&self, made: Made, is_ours: bool) -> NewFile {
        NewFile {
            drive_id: self.drive_id.clone(),
            item_id: made.id,
            web_url: made.web_url.unwrap_or_default(),
            etag: made.etag.unwrap_or_default(),
            is_ours,
        }
    }

    /// All of `bytes` was sent, and still it seems as if there were no file.
    /// Without `is_over` it can still appear.
    fn what_is_there(&self, bytes: &[u8], is_over: bool, why: NotMade) -> Result<NewFile, NotMade> {
        let found = match self.look() {
            Ok(Some(found)) => found,
            Ok(None) if is_over => return Err(why),
            _ => return Err(NotMade::NobodyKnows),
        };
        if found.size.is_some_and(|size| size != bytes.len() as u64) {
            return Err(NotMade::NameIsTaken);
        }
        // Two vaults never have the same bytes, but two Macs can have the same
        // vault. The version was asked for before the bytes: if somebody changes
        // the file in between, they are others.
        match download_content(&self.drive_id, &found.id, self.token) {
            Ok((there, _)) if there == bytes => Ok(self.file(found, false)),
            Ok(_) => Err(NotMade::NameIsTaken),
            Err(_) => Err(NotMade::NobodyKnows),
        }
    }
}

/// Sends all of it, one part after the other. An error says whether the last one
/// was sent.
fn send(session: &Session, bytes: &Arc<Vec<u8>>) -> Result<Made, (bool, GraphError)> {
    let all = bytes::Bytes::from_owner(SharedVaultBytes(Arc::clone(bytes)));
    let mut sent = 0;
    loop {
        let end = all.len().min(sent + PART);
        let is_last = end == all.len();
        let failed = |error| (is_last, error);
        let range = format!("bytes {sent}-{}/{}", end.saturating_sub(1), all.len());
        // No `Authorization`: Microsoft can refuse the request then.
        let client = http::transfer_client().map_err(|error| failed(network_error(error)))?;
        let request = client
            .put(&session.0)
            .header(reqwest::header::CONTENT_RANGE, range)
            .header(reqwest::header::CONTENT_LENGTH, end - sent)
            .body(all.slice(sent..end));
        let answer = send_metadata(request).map_err(failed)?;
        if is_last {
            return parse_json(&answer).map_err(failed);
        }
        sent = end;
    }
}

/// Ends a session, so that nothing comes of it any more. Whether it is over, also
/// if it was before.
fn end(session: &Session) -> bool {
    let Ok(client) = http::metadata_client() else {
        return false;
    };
    let answer = send_metadata(client.delete(&session.0));
    matches!(answer, Ok(_) | Err(GraphError::Status { status: 404, .. }))
}

#[cfg(test)]
mod tests;
