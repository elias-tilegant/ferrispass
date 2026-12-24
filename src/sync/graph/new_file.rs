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
//!     is ended, and what lies there now is compared with what was sent.
//!
//! <https://learn.microsoft.com/graph/api/driveitem-createuploadsession>

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;

use super::{
    GRAPH_BASE, GraphError, MAX_VAULT_CONTENT_BYTES, SharedVaultBytes, download_content,
    ensure_vault_size, http_get, network_error, parse_json, percent_encode_segment, send_metadata,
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
}

#[derive(Debug, Error)]
pub enum NotMade {
    /// The file that has the name is as it was.
    #[error("OneDrive already has a file with this name")]
    NameIsTaken,
    #[error("there is no room left in OneDrive")]
    NoRoom,
    #[error("no file was made: {0}")]
    Nothing(#[from] GraphError),
    /// The last part was sent, no answer came, and nobody could look then. Whoever
    /// is told has to hear that the file may be there.
    #[error("nobody knows whether the file was made")]
    NobodyKnows,
}

/// Makes the file `name` with `bytes` in the folder [`FOLDER`].
pub fn make(name: &str, bytes: &Arc<Vec<u8>>, token: &AccessToken) -> Result<NewFile, NotMade> {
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
    let (is_all_sent, error) = match send(&session, bytes) {
        Ok(made) => return Ok(place.file(made, None)),
        Err(failed) => failed,
    };
    let is_over = end(&session);
    match not_made(error) {
        // Without the last part there is no file.
        why @ (NotMade::Nothing(_) | NotMade::NoRoom) if is_all_sent => {
            place.what_is_there(bytes, is_over, why)
        }
        why => Err(why),
    }
}

/// Deletes a file that was just made, if nobody has changed it since. Microsoft
/// keeps it in the recycle bin.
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
    send_metadata(request).map(drop)
}

/// The two refusals that Microsoft documents. Anything else is just an error.
fn not_made(error: GraphError) -> NotMade {
    match &error {
        GraphError::Status { status: 507, .. } => NotMade::NoRoom,
        GraphError::Status { status: 409, body } if code(body) == "nameAlreadyExists" => {
            NotMade::NameIsTaken
        }
        _ => NotMade::Nothing(error),
    }
}

fn code(body: &str) -> String {
    let said: Value = serde_json::from_str(body).unwrap_or_default();
    said["error"]["code"].as_str().unwrap_or_default().into()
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
fn folder(drive: &str, token: &AccessToken) -> Result<String, GraphError> {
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
                made => made?,
            }
        }
    };
    let found: Folder = parse_json(&body)?;
    if found.folder.is_none() || found.remote_item.is_some() {
        return Err(GraphError::MissingField("folder"));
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
    #[serde(default)]
    web_url: String,
    #[serde(default, rename = "eTag")]
    etag: String,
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
        let answer = http_get(&format!("{address}?$select=id,webUrl"), self.token);
        if_there(answer)?.map(|body| parse_json(&body)).transpose()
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
        let body = post(&url, &what, self.token)?;
        let begun = serde_json::from_str::<Begun>(&body);
        let begun = begun.map_err(|_| GraphError::MissingField("uploadUrl"))?;
        Ok(Session(begun.upload_url))
    }

    fn file(&self, made: Made, etag: Option<String>) -> NewFile {
        NewFile {
            drive_id: self.drive_id.clone(),
            item_id: made.id,
            web_url: made.web_url,
            etag: etag.unwrap_or(made.etag),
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
        // An encrypted vault has the bytes of no other one.
        match download_content(&self.drive_id, &found.id, self.token) {
            Ok((there, etag)) if there == bytes => Ok(self.file(found, Some(etag))),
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
            return serde_json::from_str(&answer)
                .map_err(|_| failed(GraphError::MissingField("id")));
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
