use std::cell::RefCell;
use std::rc::Rc;
use std::time::SystemTime;

use super::*;
use crate::sync::http::fake;

const MINE: &str = r#"{"id": "b!drive", "owner": {"user": {"id": "me", "displayName": "Nora"}}}"#;

/// What it says about a file with this list, and the addresses it asked for.
fn asked(drive: &str, mine: &str, list: (u16, &str)) -> (Result<bool, GraphError>, Vec<String>) {
    asked_with(drive, (200, mine), list)
}

fn asked_with(
    drive: &str,
    mine: (u16, &str),
    list: (u16, &str),
) -> (Result<bool, GraphError>, Vec<String>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let (seen, mine) = (asked.clone(), (mine.0, mine.1.to_owned()));
    let list = (list.0, list.1.to_owned());
    let _serving = fake::serve(move |asked| {
        assert_eq!(asked.method, "GET");
        let address = asked.url.trim_start_matches(GRAPH_BASE).to_owned();
        let is_drive = address.starts_with("/me/drive?");
        seen.borrow_mut().push(address);
        if is_drive { mine.clone() } else { list.clone() }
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
    let organization = r#"{"shareId": "s", "inheritedFrom": {"id": "a"}, "grantedToV2":
        {"user": {"id": "me"}, "siteUser": {"id": "6", "loginName": "me"}}}"#;
    let all_of_them = r#"{"link": {"scope": "existingAccess"},
        "grantedToIdentitiesV2": [{"user": {"id": "me"}}], "grantedToIdentities": []}"#;
    let nothing_more = r#"{"invitation": null, "roles@odata.type": "a",
        "grantedToV2": {"@odata.type": "b", "user": {"id": "me"}, "group": null}}"#;
    let more = |list: String| list.replacen('{', r#"{"@odata.nextLink": "https://next", "#, 1);
    let cases = [
        (true, with("")),
        (true, with(me)),
        (true, with(before)),
        (true, with(&format!("{me}, {address}"))),
        (true, with(organization)),
        (true, with(&format!("{me}, {all_of_them}"))),
        (true, with(nothing_more)),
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
        // Somebody else beside the owner.
        (
            false,
            with(r#"{"grantedToV2": {"user": {"id": "me"}, "group": {"id": "g"}}}"#),
        ),
        (
            false,
            with(r#"{"grantedToV2": {"user": {"id": "me"}, "siteGroup": {"id": "g"}}}"#),
        ),
        (
            false,
            with(r#"{"grantedToV2": {"user": {"id": "me"}, "application": {"id": "a"}}}"#),
        ),
        (
            false,
            with(r#"{"grantedToV2": {"user": {"id": "me"}, "device": {"id": "d"}}}"#),
        ),
        (
            false,
            with(
                r#"{"grantedToV2": {"user": {"id": "me"}},
                    "grantedToIdentitiesV2": [{"user": {"id": "me"}}, {"user": {"id": "you"}}]}"#,
            ),
        ),
        (
            false,
            with(
                r#"{"grantedToV2": {"user": {"id": "me"}},
                    "grantedToIdentities": [{"group": {"id": "g"}}]}"#,
            ),
        ),
        (
            false,
            with(
                r#"{"grantedToV2": {"user": {"id": "me"}}, "grantedTo": {"user": {"id": "you"}}}"#,
            ),
        ),
        (
            false,
            with(r#"{"link": {"scope": "existingAccess"}, "invitation": {"email": "you"}}"#),
        ),
        (
            false,
            with(
                r#"{"link": {"scope": "existingAccess"}, "grantedToV2": {"user": {"id": "you"}}}"#,
            ),
        ),
        (
            false,
            with(
                r#"{"link": {"scope": "existingAccess"},
                    "grantedToIdentitiesV2": [{"user": {"id": "you"}}]}"#,
            ),
        ),
        // What nobody knows here can be somebody.
        (false, with(r#"{"id": "1", "something": "new"}"#)),
        (
            false,
            with(r#"{"grantedToV2": {"user": {"id": "me"}}, "something": "new"}"#),
        ),
        (false, with(r#"{"grantedToIdentitiesV2": []}"#)),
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

/// Guests and accounts without a license are told in another way that they have no
/// OneDrive. What can be over in a moment is no answer.
#[test]
fn an_account_without_a_onedrive_has_its_answer() {
    for status in [400, 403, 404] {
        let (answer, addresses) = asked_with("b!drive", (status, "{}"), (200, &with("")));
        assert!(!answer.unwrap(), "{status}");
        assert_eq!(addresses.len(), 1, "{status}");
    }
    for status in [0, 429, 500, 503] {
        let (answer, _) = asked_with("b!drive", (status, "{}"), (200, &with("")));
        answer.expect_err("no answer");
    }
}

/// The drive and the person of a private account have the same number, and not every
/// answer has the zeros in front of it.
#[test]
fn an_id_is_the_same_without_the_zeros_in_front() {
    let mine = |id: &str| format!(r#"{{"id": "{id}", "owner": {{"user": {{"id": "{id}"}}}}}}"#);
    let list = |id: &str| with(&format!(r#"{{"grantedTo": {{"user": {{"id": "{id}"}}}}}}"#));
    let [long, short, other] = ["00AB40CD12EF3400", "ab40cd12ef3400", "ab40cd12ef34"];
    for (is_only_mine, drive, me, who) in [
        (true, long, short, long),
        (true, short, long, short),
        (false, long, short, other),
        (false, other, short, short),
    ] {
        let (answer, _) = asked(drive, &mine(me), (200, &list(who)));
        assert_eq!(answer.unwrap(), is_only_mine);
    }
}

/// No answer is not one of the two, and nothing out of the list is in the error.
#[test]
fn what_it_does_not_hear_it_does_not_say() {
    let odd = r#"{"value": ["nora@nordhafen.example"]}"#;
    let refused = r#"{"error": {"code": "nora", "message": "nora@nordhafen.example"}}"#;
    for (case, list) in [
        (200, odd),
        (200, "nordhafen"),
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
