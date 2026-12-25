//! Whether somebody else gets to a file in the OneDrive of the account.
//!
//! Microsoft does not say at the file that nobody does. `shared` is there if it was
//! shared, and what is there for a file in a shared folder is not written anywhere.
//! The list of permissions has those of the folders above the file too, and whoever
//! owns the file gets all of them.
//!
//! <https://learn.microsoft.com/graph/api/resources/shared>
//! <https://learn.microsoft.com/graph/api/driveitem-list-permissions>
//!
//! The list has names and addresses of people in it. Nothing but the answer leaves
//! this file.

use super::*;

/// `false` also if the list has something in it that this does not know. To call a
/// vault shared that is not one costs a page too many. The other way round, one
/// person decides for others what they get to see.
pub fn is_only_mine(
    drive_id: &str,
    item_id: &str,
    token: &AccessToken,
) -> Result<bool, GraphError> {
    let url = format!("{GRAPH_BASE}/me/drive?$select=id,owner");
    let mine: MyDrive = match http_get(&url, token) {
        // The account has no OneDrive.
        Err(GraphError::Status { status: 404, .. }) => return Ok(false),
        answer => parse_json(&answer?)?,
    };
    let Some(me) = mine.owner.and_then(Identities::user) else {
        return Ok(false);
    };
    if !mine.id.eq_ignore_ascii_case(drive_id) {
        return Ok(false);
    }
    let url = format!("{GRAPH_BASE}/drives/{drive_id}/items/{item_id}/permissions");
    let list: Permissions = parse_json(&http_get(&url, token)?)?;
    let is_all = list.next_page.is_none();
    Ok(is_all && (list.value.into_iter()).all(|permission| permission.lets_in_only(&me)))
}

#[derive(Deserialize)]
struct MyDrive {
    id: String,
    owner: Option<Identities>,
}

#[derive(Deserialize)]
struct Identities {
    user: Option<Identity>,
}

#[derive(Deserialize)]
struct Identity {
    id: Option<String>,
}

impl Identities {
    fn user(self) -> Option<String> {
        self.user?.id.filter(|id| !id.is_empty())
    }
}

#[derive(Deserialize)]
struct Permissions {
    value: Vec<Permission>,
    #[serde(rename = "@odata.nextLink")]
    next_page: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Permission {
    link: Option<Link>,
    invitation: Option<Value>,
    granted_to_v2: Option<Identities>,
    /// The name of it before. Microsoft still sends both.
    granted_to: Option<Identities>,
}

#[derive(Deserialize)]
struct Link {
    scope: Option<String>,
}

impl Permission {
    /// Whether it lets nobody in but `me`.
    fn lets_in_only(self, me: &str) -> bool {
        if let Some(link) = self.link {
            // The address of the file. It opens for those who get to it anyway.
            return link.scope.as_deref() == Some("existingAccess");
        }
        let who = self.granted_to_v2.or(self.granted_to);
        let who = who.and_then(Identities::user);
        self.invitation.is_none() && who.is_some_and(|who| who.eq_ignore_ascii_case(me))
    }
}

#[cfg(test)]
mod tests;
