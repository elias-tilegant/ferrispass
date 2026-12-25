use std::cell::RefCell;
use std::rc::Rc;
use std::time::SystemTime;

use super::*;
use crate::sync::http::fake;

const MINE: &str = r#"{"id": "b!drive", "owner": {"user": {"id": "me", "displayName": "Nora"}}}"#;

/// What it says about a file with this list, and the addresses it asked for.
fn asked(drive: &str, mine: &str, list: (u16, &str)) -> (Result<bool, GraphError>, Vec<String>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let (seen, mine) = (asked.clone(), mine.to_owned());
    let list = (list.0, list.1.to_owned());
    let _serving = fake::serve(move |asked| {
        assert_eq!(asked.method, "GET");
        let address = asked.url.trim_start_matches(GRAPH_BASE).to_owned();
        let is_drive = address.starts_with("/me/drive?");
        seen.borrow_mut().push(address);
        if is_drive && mine.is_empty() {
            (404, String::new())
        } else if is_drive {
            (200, mine.clone())
        } else {
            list.clone()
        }
    });
    let token = AccessToken {
        access_token: "token".into(),
        refresh_token: String::new(),
        expires_at: SystemTime::now(),
    };
    let answer = is_only_mine(drive, "item", &token);
    (answer, asked.take())
}

fn with(permissions: &str) -> String {
    format!(r#"{{"value": [{permissions}]}}"#)
}

/// As Microsoft writes them down. Whatever is not surely the owner alone counts as
/// somebody else.
#[test]
fn only_the_owner_alone_is_nobody_else() {
    let me = r#"{"id": "1", "roles": ["owner"], "grantedToV2": {"user": {"id": "ME"}}}"#;
    let before = r#"{"roles": ["owner"], "grantedTo": {"user": {"id": "me"}}}"#;
    let address = r#"{"roles": ["read"], "link": {"scope": "existingAccess", "type": "view"}}"#;
    let more = |list: String| list.replacen('{', r#"{"@odata.nextLink": "https://next", "#, 1);
    let cases = [
        (true, with("")),
        (true, with(me)),
        (true, with(before)),
        (true, with(&format!("{me}, {address}"))),
        (false, more(with(me))),
        // Links, also one that nobody has used, or of a kind nobody knows.
        (
            false,
            with(r#"{"roles": ["read"], "link": {"scope": "anonymous"}}"#),
        ),
        (
            false,
            with(r#"{"roles": ["write"], "link": {"scope": "organization"}}"#),
        ),
        (
            false,
            with(r#"{"link": {"scope": "users"}, "grantedToIdentitiesV2": []}"#),
        ),
        (
            false,
            with(r#"{"link": {"scope": "users"}, "grantedToV2": {"user": {"id": "me"}}}"#),
        ),
        (false, with(r#"{"link": {"type": "view"}}"#)),
        // Another person, also as an owner or by a folder above the file.
        (
            false,
            with(&format!(
                r#"{me}, {{"grantedToV2": {{"user": {{"id": "you"}}}}}}"#
            )),
        ),
        (
            false,
            with(r#"{"roles": ["owner"], "grantedToV2": {"user": {"id": "you"}}}"#),
        ),
        (
            false,
            with(r#"{"inheritedFrom": {"id": "a"}, "grantedToV2": {"user": {"id": "you"}}}"#),
        ),
        (false, with(r#"{"grantedToV2": {"group": {"id": "me"}}}"#)),
        (
            false,
            with(r#"{"grantedToV2": {"siteUser": {"id": "me"}}}"#),
        ),
        (
            false,
            with(r#"{"grantedToV2": {"user": {"displayName": "me"}}}"#),
        ),
        (
            false,
            with(r#"{"invitation": {"email": "you@nordhafen.example"}}"#),
        ),
        (
            false,
            with(r#"{"invitation": {}, "grantedToV2": {"user": {"id": "me"}}}"#),
        ),
        (false, with(r#"{"id": "1", "something": "new"}"#)),
        (false, with("{}")),
    ];
    for (case, (is_only_mine, list)) in cases.iter().enumerate() {
        let (answer, _) = asked("b!drive", MINE, (200, list));
        assert_eq!(answer.unwrap(), *is_only_mine, "{case}");
    }
}

/// In the drive of somebody else the list has only what this account gets, so
/// nobody asks for it.
#[test]
fn a_file_in_another_drive_is_shared() {
    let (answer, addresses) = asked("b!another", MINE, (200, &with("")));
    assert!(!answer.unwrap());
    assert_eq!(addresses, ["/me/drive?$select=id,owner"]);
    for nobody in [
        "",
        r#"{"id": "b!drive"}"#,
        r#"{"id": "b!drive", "owner": {"group": {"id": "me"}}}"#,
        r#"{"id": "b!drive", "owner": {"user": {"id": ""}}}"#,
    ] {
        let (answer, addresses) = asked("b!drive", nobody, (200, &with("")));
        assert!(!answer.unwrap());
        assert_eq!(addresses.len(), 1);
    }
    let (_, addresses) = asked("b!drive", MINE, (200, &with("")));
    assert_eq!(addresses[1], "/drives/b!drive/items/item/permissions");
}

/// No answer is not one of the two, and nothing out of the list is in the error.
#[test]
fn what_it_does_not_hear_it_does_not_say() {
    let odd = r#"{"value": ["nora@nordhafen.example"]}"#;
    let refused = r#"{"error": {"code": "nora", "message": "nora@nordhafen.example"}}"#;
    for (case, list) in [
        (200, odd),
        (200, "nora"),
        (403, refused),
        (429, refused),
        (0, ""),
    ]
    .into_iter()
    .enumerate()
    {
        let (answer, _) = asked("b!drive", MINE, list);
        let error = answer.expect_err("no answer");
        let said = format!("{error} {error:?}");
        assert!(!said.contains("nordhafen"), "{case}");
    }
}
