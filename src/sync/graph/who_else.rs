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
        // The account has no OneDrive. Guests and accounts without a license get
        // another answer to that than the others.
        Err(GraphError::Status {
            status: 400 | 403 | 404,
            ..
        }) => return Ok(false),
        answer => parse_json(&answer?)?,
    };
    let me = mine.owner.and_then(|owner| owner.user?.id);
    let Some(me) = me.filter(|id| !id.is_empty()) else {
        return Ok(false);
    };
    if !is_same_id(&mine.id, drive_id) {
        return Ok(false);
    }
    let url = format!("{GRAPH_BASE}/drives/{drive_id}/items/{item_id}/permissions");
    let list: Permissions = parse_json(&http_get(&url, token)?)?;
    let is_all = list.next_page.is_none();
    Ok(is_all && (list.value.iter()).all(|permission| lets_in_only(permission, &me)))
}

/// Microsoft leaves out the zeros in front of the ids of private accounts, but not
/// everywhere.
fn is_same_id(one: &str, other: &str) -> bool {
    let [one, other] = [one, other].map(|id| id.trim_start_matches('0'));
    one.eq_ignore_ascii_case(other)
}

/// Whether a permission lets nobody in but `me`. Every field has to be one of those
/// that say so, or say nothing about people.
fn lets_in_only(permission: &Fields, me: &str) -> bool {
    let says = |field: &str| permission.get(field).is_some_and(|value| !value.is_null());
    let says_who = says("link") || says("grantedToV2") || says("grantedTo");
    let is_nobody_else = |(field, value): (&String, &Value)| match field.as_str() {
        _ if value.is_null() => true,
        "id" | "roles" | "shareId" | "inheritedFrom" => true,
        "expirationDateTime" | "hasPassword" => true,
        // The address of the file. It opens for those who get to it anyway.
        "link" => value["scope"] == "existingAccess",
        // The second one is the name of it before. Microsoft still sends both.
        "grantedToV2" | "grantedTo" => is_only(value, me),
        "grantedToIdentitiesV2" | "grantedToIdentities" => {
            (value.as_array()).is_some_and(|all| all.iter().all(|who| is_only(who, me)))
        }
        field => field.contains('@'),
    };
    says_who && permission.iter().all(is_nobody_else)
}

/// `siteUser` is the same person, as a website of an organization calls them.
fn is_only(who: &Value, me: &str) -> bool {
    let is_me = who["user"]["id"]
        .as_str()
        .is_some_and(|id| is_same_id(id, me));
    let mut names = who.as_object().into_iter().flatten();
    let is_nobody_else = names.all(|(kind, who)| {
        who.is_null() || matches!(kind.as_str(), "user" | "siteUser") || kind.contains('@')
    });
    is_me && is_nobody_else
}

type Fields = serde_json::Map<String, Value>;

#[derive(Deserialize)]
struct MyDrive {
    id: String,
    owner: Option<Owner>,
}

#[derive(Deserialize)]
struct Owner {
    user: Option<User>,
}

#[derive(Deserialize)]
struct User {
    id: Option<String>,
}

#[derive(Deserialize)]
struct Permissions {
    value: Vec<Fields>,
    #[serde(rename = "@odata.nextLink")]
    next_page: Option<Value>,
}

#[cfg(test)]
mod tests;
