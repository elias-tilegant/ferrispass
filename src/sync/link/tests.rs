use proptest::prelude::*;

use super::*;

const SHARED: &str = "https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD123?e=x1Y2z3";

fn read(pasted: &str) -> Option<(Keeper, String)> {
    FileLink::from_pasted(pasted).map(|link| (link.keeper(), link.url.to_string()))
}

#[test]
fn every_way_to_copy_a_link_to_a_file_is_understood() {
    let sharepoint = [
        SHARED,
        // For people who have access already.
        "https://nordhafen.sharepoint.com/:u:/r/sites/Beratung/Freigegebene%20Dokumente/Team.kdbx?csf=1&web=1&e=abc",
        // Out of the address field, or from the details of the file.
        "https://nordhafen.sharepoint.com/sites/Beratung/Shared%20Documents/Team.kdbx",
        "https://nordhafen.sharepoint.com/sites/Beratung/Shared%20Documents/Team.KDBX?web=1",
    ];
    for link in sharepoint {
        assert_eq!(
            read(link),
            Some((Keeper::SharePoint, link.into())),
            "{link}"
        );
    }
    let onedrive = [
        "https://nordhafen-my.sharepoint.com/:u:/g/personal/anna_nordhafen_example/EaB?e=1",
        "https://1drv.ms/u/s!AbCdEf?e=1",
        "https://1drv.ms/u/c/0123456789abcdef/EaBcD?e=1",
        "https://onedrive.live.com/?authkey=%21A&id=0123%21456&cid=0123",
    ];
    for link in onedrive {
        assert_eq!(read(link), Some((Keeper::OneDrive, link.into())), "{link}");
    }
}

#[test]
fn what_a_mail_or_a_chat_puts_around_it_is_taken_off() {
    let around = [
        format!("  {SHARED}\n"),
        format!("<{SHARED}>"),
        format!("Team.kdbx<{SHARED}>"),
        format!("Hier ist der Tresor: {SHARED}."),
        format!("[Team.kdbx]({SHARED})"),
        format!("\"{SHARED}\""),
        format!("Schau auf https://example.com nach, oder nimm {SHARED}, bitte"),
        "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fnordhafen.sharepoint.com%2F%3Au%3A%2Fs%2FBeratung%2FEaBcD123%3Fe%3Dx1Y2z3&data=05%7C01&reserved=0".into(),
    ];
    for pasted in around {
        assert_eq!(
            read(&pasted),
            Some((Keeper::SharePoint, SHARED.into())),
            "{pasted}"
        );
    }
}

#[test]
fn a_file_chosen_in_the_browser_is_found_in_its_address() {
    let address = "https://nordhafen.sharepoint.com/sites/Beratung/Freigegebene%20Dokumente/Forms/AllItems.aspx?id=%2Fsites%2FBeratung%2FFreigegebene%20Dokumente%2FZug%C3%A4nge%2FTeam%2Ekdbx&parent=%2Fsites%2FBeratung";
    let file = "https://nordhafen.sharepoint.com/sites/Beratung/Freigegebene%20Dokumente/Zug%C3%A4nge/Team.kdbx";
    assert_eq!(read(address), Some((Keeper::SharePoint, file.into())));
}

#[test]
fn what_leads_to_no_vault_is_no_link() {
    let others = [
        "",
        "Team.kdbx",
        "nordhafen.sharepoint.com",
        "http://nordhafen.sharepoint.com/:u:/s/Beratung/EaB",
        // A site, a library, a folder, a document of Office.
        "https://nordhafen.sharepoint.com",
        "https://nordhafen.sharepoint.com/sites/Beratung",
        "https://nordhafen.sharepoint.com/sites/Beratung/Shared%20Documents/Forms/AllItems.aspx",
        "https://nordhafen.sharepoint.com/:f:/s/Beratung/EaBcD?e=1",
        "https://nordhafen.sharepoint.com/:x:/s/Beratung/EaBcD?e=1",
        "https://1drv.ms/f/s!AbCdEf",
        // Another cloud, and addresses that only look like Microsoft.
        "https://www.dropbox.com/s/abc/Team.kdbx",
        "https://sharepoint.com/:u:/s/Beratung/EaB",
        "https://nordhafen.sharepoint.com.example.com/:u:/s/Beratung/EaB",
        "https://a.nordhafen.sharepoint.com/:u:/s/Beratung/EaB",
        "https://nordhafen.sharepoint.com@example.com/:u:/s/Beratung/EaB",
        "https://nordhafen.sharepoint.com:8443/:u:/s/Beratung/EaB",
        "https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Fexample.com%2FTeam.kdbx",
        "https://safelinks.protection.outlook.com.example.com/?url=x",
    ];
    for pasted in others {
        assert_eq!(read(pasted), None, "{pasted}");
    }
}

#[test]
fn a_link_names_its_organization_and_its_site() {
    let link = |pasted: &str| FileLink::from_pasted(pasted).unwrap();
    let shared = link(SHARED);
    assert_eq!(shared.organization().unwrap(), "nordhafen.sharepoint.com");
    assert_eq!(shared.tenant().unwrap(), "nordhafen.onmicrosoft.com");
    assert_eq!(shared.site().as_deref(), Some("Beratung"));
    let path = link("https://a.sharepoint.com/:u:/r/teams/Umbau%20Halle/s/sites/X.kdbx");
    assert_eq!(path.site().as_deref(), Some("Umbau Halle"));
    let root = link("https://a.sharepoint.com/Shared%20Documents/Alt/sites/Neu/X.kdbx");
    assert_eq!(root.site(), None);

    let mine = link("https://a-my.sharepoint.com/personal/anna_a/Documents/X.kdbx");
    assert_eq!(mine.organization().unwrap(), "a.sharepoint.com");
    assert_eq!(mine.site(), None);
    let private = link("https://1drv.ms/u/s!AbCdEf");
    assert_eq!((private.organization(), private.tenant()), (None, None));
}

/// The example of the documentation.
#[test]
fn graph_gets_the_link_as_it_wants_it() {
    let link = FileLink::from_pasted(
        "https://onedrive.live.com/redir?resid=1231244193912!12&authKey=1201919!12921!1",
    )
    .unwrap();
    assert_eq!(
        link.sharing_token(),
        "u!aHR0cHM6Ly9vbmVkcml2ZS5saXZlLmNvbS9yZWRpcj9yZXNpZD0xMjMxMjQ0MTkzOTEyITEyJmF1dGhLZXk9MTIwMTkxOSExMjkyMSEx"
    );
}

#[test]
fn a_link_does_not_show_in_a_log() {
    let link = format!("{:?}", FileLink::from_pasted(SHARED));
    assert!(
        !link.contains("EaBcD") && !link.contains("nordhafen"),
        "{link}"
    );
}

proptest! {
    /// Whatever is pasted, the result leads to Microsoft.
    #[test]
    fn a_link_always_leads_to_microsoft(
        pasted in "(\\PC|https://|\\.sharepoint\\.com|/:u:/|1drv\\.ms|[/@:.?=%]|\\.kdbx){0,20}"
    ) {
        if let Some(link) = FileLink::from_pasted(&pasted) {
            let host = link.url.host_str().unwrap();
            prop_assert!(host.ends_with(".sharepoint.com") || host == "1drv.ms" || host == "onedrive.live.com");
            prop_assert_eq!(link.url.scheme(), "https");
            let _ = (link.site(), link.organization(), link.sharing_token());
        }
    }
}
