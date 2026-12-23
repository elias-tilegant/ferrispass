use super::*;
use crate::sync::http::fake;

fn token() -> AccessToken {
    AccessToken {
        access_token: "a token".into(),
        refresh_token: "a refresh token".into(),
        expires_at: std::time::SystemTime::now(),
    }
}

fn file(web_url: &str) -> DriveItemHit {
    DriveItemHit {
        item_id: String::new(),
        site_id: String::new(),
        drive_id: String::new(),
        name: String::new(),
        web_url: web_url.into(),
        path: String::new(),
        last_modified: String::new(),
    }
}

fn link() -> FileLink {
    FileLink::from_pasted("https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD?e=1").unwrap()
}

/// What Microsoft answers for a file.
const FILE: &str = r#"{
    "id": "01ABC", "name": "Team.KDBX",
    "webUrl": "https://nordhafen.sharepoint.com/sites/Beratung/Freigegebene%20Dokumente/Team.KDBX",
    "lastModifiedDateTime": "2026-12-23T08:12:00Z",
    "parentReference": {"driveId": "b!drive", "siteId": "nordhafen,1,2", "path": "/drives/x/root:"},
    "file": {"mimeType": "application/octet-stream"}
}"#;

#[test]
fn a_link_leads_to_its_file() {
    fake::serve(|asked| {
        assert_eq!(asked.method, "GET");
        let link = link();
        let (address, _) = asked.url.split_once('?').unwrap();
        assert_eq!(
            address,
            format!(
                "https://graph.microsoft.com/v1.0/shares/{}/driveItem",
                link.sharing_token()
            )
        );
        // Without this the next sync would not get at the file.
        assert_eq!(asked.headers["Prefer"], "redeemSharingLink");
        assert_eq!(asked.headers["Authorization"], "Bearer a token");
        (200, FILE.into())
    });
    let found = look(&link(), &token()).unwrap();
    assert_eq!(found.item_id, "01ABC");
    assert_eq!(found.drive_id, "b!drive");
    assert_eq!(found.name, "Team.KDBX");
    assert_eq!(found.last_modified, "2026-12-23T08:12:00Z");
}

#[test]
fn a_folder_or_another_file_is_no_vault() {
    let folder = FILE.replace("\"file\"", "\"folder\"");
    let letter = FILE.replace(".KDBX", ".docx");
    for answer in [folder, letter] {
        fake::serve(move |_| (200, answer.clone()));
        assert_eq!(look(&link(), &token()).unwrap_err(), Stop::NoVault);
    }
}

#[test]
fn what_microsoft_refuses_becomes_a_stop() {
    for (status, stop) in [
        (403, Stop::NoAccess),
        (404, Stop::NoVault),
        (400, Stop::NoVault),
        (429, Stop::Busy),
        (500, Stop::Other),
    ] {
        let error = r#"{"error": {"code": "accessDenied", "message": "no"}}"#;
        fake::serve(move |_| (status, error.into()));
        assert_eq!(look(&link(), &token()).unwrap_err(), stop, "{status}");
    }
}

#[test]
fn somebody_invited_from_outside_is_a_guest() {
    for (name, is_guest) in [
        ("n.weiss@nordhafen.example", false),
        ("anna_example.com#EXT#@nordhafen.onmicrosoft.com", true),
    ] {
        fake::serve(move |_| {
            let me = format!(r#"{{"mail": "anna@example.com", "userPrincipalName": "{name}"}}"#);
            (200, me)
        });
        let account = account(&token()).unwrap();
        assert_eq!(account.address, "anna@example.com");
        assert_eq!(account.is_guest, is_guest, "{name}");
    }
}

#[test]
fn a_sign_in_that_only_the_it_can_allow() {
    let said = |text: &str| Stop::from(&AuthError::Server(text.into()));
    for (text, stop) in [
        (
            "invalid_client: AADSTS65001: The user has not",
            Stop::Blocked,
        ),
        ("AADSTS90094: The grant requires admin", Stop::Blocked),
        ("access_denied: AADSTS53003: Access has been", Stop::Blocked),
        ("AADSTS530032: blocked", Stop::Blocked),
        ("AADSTS65004: the user declined", Stop::Declined),
        ("AADSTS50034: no such account", Stop::Other),
        ("AADSTS", Stop::Other),
        ("something else", Stop::Other),
    ] {
        assert_eq!(said(text), stop, "{text}");
    }
    assert_eq!(Stop::from(&AuthError::Expired), Stop::CodeExpired);
    assert_eq!(Stop::from(&AuthError::Declined), Stop::Declined);
}

#[test]
fn the_place_is_read_from_the_address() {
    let place = |url: &str| place_of(&file(url));
    let team = place(
        "https://nordhafen.sharepoint.com/sites/Beratung/Freigegebene%20Dokumente/Zug%C3%A4nge/Team.kdbx",
    );
    assert_eq!(team.organization.unwrap(), "nordhafen.sharepoint.com");
    assert_eq!(
        team.names,
        ["Beratung", "Freigegebene Dokumente", "Zugänge"]
    );
    assert_eq!(team.one_drive_of, None);

    let anna = place(
        "https://nordhafen-my.sharepoint.com/personal/anna_nordhafen_example/Documents/A.kdbx",
    );
    assert_eq!(
        anna.organization.as_deref(),
        Some("nordhafen.sharepoint.com")
    );
    assert_eq!(anna.names, ["Documents"]);
    let account = |address: &str| Account {
        address: address.into(),
        is_guest: false,
    };
    assert!(anna.is_one_drive_of(&account("Anna@nordhafen.example")));
    assert!(!anna.is_one_drive_of(&account("ann@nordhafen.example")));

    // The site at the top, a private OneDrive, and nothing.
    let top = place("https://nordhafen.sharepoint.com/Documents/A.kdbx");
    assert_eq!(top.names, ["Documents"]);
    let private = place("https://onedrive.live.com/?cid=1&id=2");
    assert_eq!(private, RemotePlace::default());
    assert_eq!(place(""), RemotePlace::default());
}

#[test]
fn the_list_has_only_vaults_and_the_newest_first() {
    let hit = |name: &str, saved: &str| {
        format!(
            r#"{{"resource": {{"id": "{name}", "name": "{name}", "webUrl": "https://x/{name}",
            "lastModifiedDateTime": "{saved}", "parentReference": {{"driveId": "d", "siteId": "s"}}}}}}"#
        )
    };
    let hits = [
        hit("Alt.kdbx", "2026-11-02T08:00:00Z"),
        hit("Neu.kdbx", "2026-12-23T08:00:00Z"),
        hit("Brief.docx", "2026-12-23T09:00:00Z"),
    ]
    .join(",");
    fake::serve(move |asked| {
        assert_eq!(asked.method, "POST");
        let body = format!(r#"{{"value": [{{"hitsContainers": [{{"hits": [{hits}]}}]}}]}}"#);
        (200, body)
    });
    let names: Vec<_> = (list(&token()).unwrap().into_iter())
        .map(|file| file.name)
        .collect();
    assert_eq!(names, ["Neu.kdbx", "Alt.kdbx"]);
}
