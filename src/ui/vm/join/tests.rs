use std::time::Duration;

use chrono::TimeZone as _;

use super::*;
use crate::i18n::Language;
use crate::i18n::shown_in::with;
use crate::sync::shared_vault::OneDrive;

const TEAM: &str = "https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD?e=1";
const FOLDER: &str = "https://nordhafen.sharepoint.com/:f:/s/Beratung/EaBcD";

fn german<R>(what: impl FnOnce() -> R) -> R {
    with(Language::German, what)
}

fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 23, 15, 0, 0).unwrap()
}

/// With a OneDrive at `nordhafen`, or invited there.
fn account(is_guest: bool) -> Account {
    Account {
        address: "n.weiss@nordhafen.example".into(),
        is_guest,
        one_drive: (!is_guest).then(|| OneDrive {
            organization: "nordhafen.sharepoint.com".into(),
            of: "n_weiss_nordhafen_example".into(),
        }),
    }
}

fn file(web_url: &str, name: &str, saved: DateTime<Local>) -> DriveItemHit {
    DriveItemHit {
        item_id: String::new(),
        site_id: String::new(),
        drive_id: String::new(),
        name: name.into(),
        web_url: web_url.into(),
        path: String::new(),
        last_modified: saved.to_rfc3339(),
    }
}

fn with_link(link: &str) -> Join {
    let mut join = Join::new();
    join.type_link(link);
    join.link_done();
    join
}

fn at_the_code(mut join: Join) -> Join {
    join.sign_in().unwrap();
    join.code_came(Code {
        code: "KTRW4HPQ".into(),
        address: "https://www.microsoft.com/devicelogin".into(),
        valid_until: SystemTime::UNIX_EPOCH + Duration::from_secs(900),
    });
    join
}

fn found(is_guest: bool, web_url: &str) -> FoundPage {
    found_by(account(is_guest), web_url)
}

fn found_by(account: Account, web_url: &str) -> FoundPage {
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account);
    let saved = Local.with_ymd_and_hms(2026, 12, 23, 9, 12, 0).unwrap();
    join.found(file(web_url, "Team.kdbx", saved));
    german(|| found_page(&join, now()).unwrap())
}

#[test]
fn the_link_says_where_it_leads() {
    let page = |link: &str| german(|| link_page(&with_link(link)));
    let nothing = page("");
    assert_eq!(nothing.says, LinkSays::Nothing);
    assert!(nothing.why_not.is_some());

    let mut join = Join::new();
    join.type_link(TEAM);
    let points = german(|| link_page(&join));
    let said = "Der Link zeigt auf eine Datei in SharePoint.";
    assert_eq!(points.says, LinkSays::PointsTo(said.into()));
    assert_eq!(points.why_not, None);

    let odd = page(FOLDER);
    assert!(
        matches!(&odd.says, LinkSays::Odd { said, .. } if said.contains("nichts anfangen")),
        "{odd:?}"
    );
    assert_eq!(odd.why_not.unwrap(), "Der Link führt nicht zu einer Datei");
}

#[test]
fn a_link_without_a_vault_behind_it_says_so() {
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account(false));
    join.failed(Stop::NoVault);
    let page = german(|| link_page(&join));
    assert!(
        matches!(&page.says, LinkSays::Odd { said, .. } if said.contains("kein Tresor")),
        "{page:?}"
    );
    assert!(page.why_not.is_some());

    // Offline is not the fault of the link, and it can be tried again.
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account(false));
    join.failed(Stop::Offline);
    let page = german(|| link_page(&join));
    assert!(
        matches!(&page.says, LinkSays::Trouble(said) if said.contains("nicht erreichbar")),
        "{page:?}"
    );
    assert_eq!(page.why_not, None);
}

#[test]
fn the_code_counts_down_and_runs_out() {
    let mut join = at_the_code(with_link(TEAM));
    let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let page = |join: &Join, seconds| german(|| code_page(join, at(seconds)).unwrap());
    let first = page(&join, 30);
    assert_eq!(first.code, "KTRW4HPQ");
    assert_eq!(first.valid, "noch 15 Minuten gültig");
    assert!(first.text.contains(" microsoft.com/devicelogin "));
    assert_eq!(page(&join, 899).valid, "noch 1 Minute gültig");
    assert!(!page(&join, 899).has_expired);
    assert!(page(&join, 900).has_expired);

    join.failed(Stop::CodeExpired);
    let expired = page(&join, 30);
    assert_eq!(expired.valid, "Der Code ist abgelaufen.");
    assert!(expired.has_expired);

    // The new one is on its way. Nobody types the old one now.
    join.sign_in().unwrap();
    let none = page(&join, 900);
    assert_eq!((&*none.code, &*none.valid), ("", ""));
    assert!(!none.has_expired);
    assert_eq!(none.text, first.text);

    // Somebody was in time, and the vault is looked for.
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account(false));
    assert!(!page(&join, 900).has_expired);
}

#[test]
fn the_text_for_the_it_has_all_it_needs() {
    let mut join = at_the_code(with_link(TEAM));
    join.browser_says_no();
    let text = german(|| blocked_page(&join).to_copy());
    for part in [
        "KeePass-Tresor in SharePoint zugreifen",
        "\n\nOrganisation: nordhafen.sharepoint.com\n",
        &format!("\nApp-ID: {}\n", auth::client_id()),
        "\nRechte: Files.ReadWrite.All, offline_access\n",
    ] {
        assert!(text.contains(part), "{part:?} is not in {text}");
    }
    // The link opens the file, so it does not go into a mail.
    assert!(!text.contains("EaBcD"));

    let mut join = Join::new();
    join.no_link();
    let page = german(|| blocked_page(&at_the_code(join)));
    assert!(page.letter.contains("SharePoint oder OneDrive"));
    assert_eq!(page.facts.len(), 2, "nobody knows the organization");
}

#[test]
fn a_missing_access_names_the_site_if_there_is_one() {
    let site = german(|| no_access_text(&with_link(TEAM)));
    assert!(site.contains("Beratung"));
    let private = "https://1drv.ms/u/s!AbCdEf";
    let file = german(|| no_access_text(&with_link(private)));
    assert!(file.starts_with("Dieses Konto darf die Datei nicht öffnen."));
}

#[test]
fn the_facts_before_the_master_password() {
    let url = "https://nordhafen.sharepoint.com/sites/Beratung/Freigegebene%20Dokumente/Team.kdbx";
    let own = found(false, url);
    assert_eq!((&*own.vault, &*own.file), ("Team", "Team.kdbx"));
    assert_eq!(own.place, "Beratung, Dokumente");
    assert_eq!(own.account, "n.weiss@nordhafen.example");
    assert!(own.saved.unwrap().starts_with("heute um "));
    let organization = own.organization.unwrap();
    assert_eq!(organization.address, "nordhafen.sharepoint.com");
    assert_eq!(
        organization.compared.unwrap(),
        "Dieselbe wie bei deinem Konto"
    );
    assert_eq!(own.hint, None);

    let other = found(true, url);
    let organization = other.organization.unwrap();
    assert!(!organization.is_own);
    assert_eq!(
        organization.compared.unwrap(),
        "Eine andere als bei deinem Konto"
    );
    assert!(other.hint.unwrap().starts_with("Das passt, wenn"));

    let private = found(false, "https://onedrive.live.com/?cid=1&id=2");
    assert_eq!(private.organization, None);
    assert_eq!(private.place, "OneDrive");
    assert!(private.hint.unwrap().contains("privaten OneDrive"));
}

/// The page says less, and what to do, where nobody has told whose it is.
#[test]
fn a_strange_organization_is_never_called_the_own_one() {
    let strange = "https://acme-it.sharepoint.com/personal/n_weiss_nordhafen_example/Team.kdbx";
    let own = "https://nordhafen.sharepoint.com/sites/Beratung/Team.kdbx";
    let mut unknown = account(false);
    unknown.one_drive = None;
    for (account, address, host) in [
        (account(false), strange, "acme-it.sharepoint.com"),
        (unknown.clone(), strange, "acme-it.sharepoint.com"),
        (unknown, own, "nordhafen.sharepoint.com"),
    ] {
        let page = found_by(account, address);
        let organization = page.organization.unwrap();
        assert_eq!(organization.address, host);
        assert!(!organization.is_own && organization.compared.is_none());
        assert!(page.hint.unwrap().starts_with("Das passt, wenn"));
        assert!(!page.place.contains("OneDrive"), "{}", page.place);
    }
}

#[test]
fn a_name_cannot_turn_the_line_around() {
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account(false));
    let name = "Team\u{202e}xbdk.kdbx";
    join.found(file(
        "https://nordhafen.sharepoint.com/%E2%80%AEa/x",
        name,
        now(),
    ));
    let page = found_page(&join, now()).unwrap();
    for text in [&page.vault, &page.file, &page.place] {
        assert!(!text.contains('\u{202e}'), "{text:?}");
    }
}

#[test]
fn the_list_tells_the_vaults_apart() {
    let mut join = Join::new();
    join.no_link();
    let mut join = at_the_code(join);
    join.signed_in(account(false));
    let at = |day, hour| Local.with_ymd_and_hms(2026, 12, day, hour, 40, 0).unwrap();
    let mine =
        "https://nordhafen-my.sharepoint.com/personal/n_weiss_nordhafen_example/Documents/A.kdbx";
    let hers = "https://nordhafen-my.sharepoint.com/personal/a_nordhafen_example/Documents/B.kdbx";
    let strange = "https://acme-it.sharepoint.com/sites/IT/Documents/C.kdbx";
    let mut without = file(strange, "C.kdbx", now());
    without.last_modified.clear();
    join.listed(vec![
        file(mine, "A.kdbx", at(22, 23)),
        file(hers, "B.kdbx", at(14, 9)),
        without,
    ]);
    join.choose(1);
    let rows = german(|| rows(&join, now()));
    let places: Vec<&str> = rows.iter().map(|row| &*row.place).collect();
    // Another organization has no line of its own here.
    let strange = "acme-it.sharepoint.com, IT, Dokumente";
    assert_eq!(places, ["Dein OneDrive", "OneDrive, Dokumente", strange]);
    assert!(rows[0].saved.as_ref().unwrap().starts_with("gestern um "));
    assert!(!rows[1].saved.as_ref().unwrap().contains(" um "));
    assert_eq!(rows[2].saved, None);
    let chosen: Vec<bool> = rows.iter().map(|row| row.chosen).collect();
    assert_eq!(chosen, [false, true, false]);
}
