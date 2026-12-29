use std::time::Duration;

use chrono::TimeZone as _;

use super::*;
use crate::i18n::Language;
use crate::i18n::shown_in::with;
use crate::sync::shared_vault::OneDrive;
use crate::ui::vm::start::whole::{STRANGE, STRANGE_SHOWN, Texts, whole};

const TEAM: &str = "https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD?e=1";
const PRIVATE: &str = "https://1drv.ms/u/s!AbCdEf";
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
    let said = "Dieser Link führt zu SharePoint.";
    assert_eq!(points.says, LinkSays::PointsTo(said.into()));
    assert_eq!(points.why_not, None);

    let odd = page(FOLDER);
    assert!(
        matches!(&odd.says, LinkSays::Odd { said, .. } if said.contains("nichts anfangen")),
        "{odd:?}"
    );
    assert_eq!(
        odd.why_not.unwrap(),
        "Der Link muss zu SharePoint oder OneDrive führen"
    );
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
    let why_not = page.why_not.unwrap();
    assert_eq!(why_not, "Hinter dem Link ist kein Tresor");

    // Offline is not the fault of the link, and it can be tried again.
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account(false));
    join.back();
    join.link_done();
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
    let good = |valid: &'static str| CodeIs::Good {
        letters: "KTRW4HPQ".into(),
        valid: valid.into(),
    };
    let first = page(&join, 30);
    assert!(first.code == good("noch 15 Minuten gültig"));
    assert!(first.text.contains(" „microsoft.com/devicelogin“ "));
    // The page names what the browser opens.
    let name = page_name("https:\\\\microsoft.com\\devicelogin");
    assert_eq!(name, "microsoft.com/devicelogin");
    assert!(page(&join, 899).code == good("noch 1 Minute gültig"));
    assert!(page(&join, 900).code == CodeIs::Over);

    join.failed(Stop::CodeExpired);
    let expired = page(&join, 30);
    assert!(expired.code == CodeIs::Over);
    assert_eq!(expired.title, "Code abgelaufen");

    // The new one is on its way. Nobody types the old one now.
    join.sign_in().unwrap();
    let none = page(&join, 900);
    assert!(none.code == CodeIs::OnItsWay);
    assert!(!none.text.contains("Browser"));

    // Somebody was in time, and the vault is looked for.
    let mut join = at_the_code(with_link(TEAM));
    join.signed_in(account(false));
    assert!(german(|| code_page(&join, at(30))).is_none());
    let page = german(|| looking_page(&join));
    assert_eq!(page.text, "Jetzt sucht FerrisPass den Tresor.");
    assert_eq!(page.trouble, None);
}

#[test]
fn the_text_for_the_it_has_all_it_needs() {
    let mut join = at_the_code(with_link(TEAM));
    join.browser_says_no();
    let page = german(|| blocked_page(&join));
    // Which one refused is not known: the one of the link, or the one of the
    // account, which may be another one.
    assert!((page.text).starts_with("Vielleicht muss eine Organisation FerrisPass"));
    assert!(!page.text.contains("nordhafen"));
    let WayOn::Ask(letter) = page.way else {
        panic!("the link names an organization");
    };
    let text = german(|| letter.to_copy());
    for part in [
        "mit FerrisPass einen KeePass-Tresor benutzen",
        "\n\nLiegt in: nordhafen.sharepoint.com\n",
        &format!("\nApp-ID: {}\n", auth::client_id()),
        "\nRechte: Files.ReadWrite.All, offline_access\n",
    ] {
        assert!(text.contains(part), "{part:?} is not in {text}");
    }
    // The link opens the file, so it does not go into a mail.
    assert!(!text.contains("EaBcD"));

    // The letter has both, each with what it is.
    let mut join = at_the_code(with_link(
        "https://brenner.sharepoint.com/:u:/s/Halle/EaBcD",
    ));
    join.signed_in(account(false));
    join.failed(Stop::Blocked);
    let WayOn::Ask(letter) = german(|| blocked_page(&join)).way else {
        panic!("two organizations are known");
    };
    let text = german(|| letter.to_copy());
    let both = "\nLiegt in: brenner.sharepoint.com\nOrganisation: nordhafen.sharepoint.com\n";
    assert!(text.contains(both), "{text}");

    // Microsoft says there is an administrator, and nobody knows of what.
    // Without a link that names an organization it is the one of the account.
    let mut without = Join::new();
    without.no_link();
    for join in [without, with_link(PRIVATE)] {
        let mut join = at_the_code(join);
        join.failed(Stop::Blocked);
        let page = german(|| blocked_page(&join));
        assert!((page.text).contains("Organisation deines Kontos"));
        assert!(!page.text.contains("Tresor"), "{}", page.text);
        assert!(matches!(page.way, WayOn::Ask(letter) if letter.facts.len() == 2));
    }
}

/// Most people have no IT, and whoever has a private OneDrive has none for it.
#[test]
fn without_an_organization_nobody_is_sent_to_the_it() {
    let mut without = with_link(TEAM);
    without.back();
    without.no_link();
    for join in [with_link(PRIVATE), without] {
        let mut join = at_the_code(join);
        join.browser_says_no();
        let page = german(|| blocked_page(&join));
        assert_eq!(page.title, "Microsoft lehnt die Anmeldung ab");
        assert!(matches!(page.way, WayOn::Try(rows) if rows.len() == 3));
    }
}

#[test]
fn a_missing_access_names_the_site_if_there_is_one() {
    let refused = |mut join: Join| {
        join.signed_in(account(false));
        join.failed(Stop::NoAccess);
        german(|| no_access_page(&join)).unwrap()
    };
    let site = refused(at_the_code(with_link(TEAM)));
    assert!(site.text.contains("„Beratung“"));
    assert_eq!(site.title, "Hier fehlt dir der Zugriff");
    let host = "nordhafen.sharepoint.com".into();
    assert_eq!(site.organization, Some(host));
    let file = refused(at_the_code(with_link(PRIVATE)));
    let said = "Dieses Konto darf die Datei nicht öffnen.";
    assert!(file.text.starts_with(said) && file.organization.is_none());

    // The link that is still in the field has nothing to do with it.
    let mut join = with_link(TEAM);
    join.back();
    join.no_link();
    let search = refused(at_the_code(join));
    assert!(search.text.contains("nicht nach Dateien suchen"));
    assert_eq!(search.title, "Dieses Konto darf nicht suchen");
    assert_eq!(search.organization, None);
    assert_eq!(
        [site, file, search].map(|page| page.needs_a_link),
        [false, false, true]
    );
}

#[test]
fn the_facts_before_the_master_password() {
    let url = "https://nordhafen.sharepoint.com/sites/Beratung/Freigegebene%20Dokumente/Team.kdbx";
    let own = found(false, url);
    assert_eq!((&*own.vault, &*own.file), ("Team", "Team.kdbx"));
    assert_eq!(own.place.unwrap(), "Beratung, Dokumente");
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
    assert_eq!(private.place.unwrap(), "OneDrive");
    assert!(private.hint.unwrap().contains("privaten OneDrive"));

    let nowhere = found(false, "no address");
    assert!(nowhere.organization.is_none() && nowhere.place.is_none());
    assert!(nowhere.hint.unwrap().starts_with("Microsoft sagt nicht"));
}

/// "Dein OneDrive", and no question whose it is. Of a private one nobody
/// says that it is one's own.
#[test]
fn nobody_is_warned_of_their_own_one_drive() {
    let mine = Account {
        address: "anna@outlook.example".into(),
        is_guest: false,
        one_drive: None,
    };
    let place = "https://onedrive.live.com/?cid=1&id=2";
    let page = found_by(mine, place);
    assert_eq!(page.place.as_deref(), Some("OneDrive"));
    assert!(page.hint.is_some(), "it may be somebody else's");
    let own = "https://nordhafen-my.sharepoint.com/personal/n_weiss_nordhafen_example/Documents/Team.kdbx";
    let page = found(false, own);
    assert_eq!(page.place.as_deref(), Some("Dein OneDrive"));
    assert_eq!(page.hint, None);
}

/// The page says less, and what to do, where nobody has told whose it is.
#[test]
fn a_strange_organization_is_never_called_the_own_one() {
    let strange = "https://acme-it.sharepoint.com/personal/n_weiss_nordhafen_example/Team.kdbx";
    let own = "https://nordhafen.sharepoint.com/sites/Beratung/Team.kdbx";
    let mut unknown = account(false);
    unknown.one_drive = None;
    let another = Some("Eine andere als bei deinem Konto");
    for (account, address, host, compared) in [
        (account(false), strange, "acme-it.sharepoint.com", another),
        (unknown.clone(), strange, "acme-it.sharepoint.com", None),
        (unknown, own, "nordhafen.sharepoint.com", None),
    ] {
        let page = found_by(account, address);
        let organization = page.organization.unwrap();
        assert_eq!(organization.address, host);
        assert!(!organization.is_own);
        assert_eq!(organization.compared.as_deref(), compared);
        let hint = page.hint.unwrap();
        assert_eq!(hint.starts_with("Das passt, wenn"), compared.is_some());
        assert_eq!(
            hint.starts_with("Ob das die Organisation"),
            compared.is_none()
        );
        assert!(!page.place.unwrap().contains("OneDrive"));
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
    for text in [&page.vault, &page.file, &page.place.unwrap()] {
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
    let mine = "https://nordhafen-my.sharepoint.com/personal/n_weiss_nordhafen_example/Documents/Privat/A.kdbx";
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
    let places: Vec<&str> = (rows.iter())
        .map(|row| row.place.as_deref().unwrap())
        .collect();
    // Another organization has no line of its own here.
    let strange = "acme-it.sharepoint.com, IT, Dokumente";
    let hers = "OneDrive, Dokumente";
    assert_eq!(places, ["Dein OneDrive, Privat", hers, strange]);
    assert!(rows[0].saved.as_ref().unwrap().starts_with("gestern um "));
    assert!(!rows[1].saved.as_ref().unwrap().contains(" um "));
    assert_eq!(rows[2].saved, None);
    let chosen: Vec<bool> = rows.iter().map(|row| row.chosen).collect();
    assert_eq!(chosen, [false, true, false]);
}

// ------------------------------------------ every page with every fact --

/// Whose account it is.
fn accounts() -> [Account; 4] {
    let mut private = account(false);
    private.address = "anna@example.invalid".into();
    private.one_drive = None;
    let mut strange = account(true);
    strange.address = STRANGE.into();
    [account(false), account(true), private, strange]
}

/// Where a file can be. The last ones are nowhere anybody could name.
fn addresses() -> Vec<String> {
    let strange = STRANGE.replace(' ', "%20").replace('\u{202e}', "%E2%80%AE");
    let mine = "https://nordhafen-my.sharepoint.com/personal/n_weiss_nordhafen_example";
    vec![
        "https://nordhafen.sharepoint.com/sites/Beratung/Dokumente/a.kdbx".into(),
        format!("https://nordhafen.sharepoint.com/sites/{strange}/a.kdbx"),
        "https://nordhafen.sharepoint.com/a.kdbx".into(),
        format!("{mine}/Documents/a.kdbx"),
        format!("{mine}/Documents/Privat/a.kdbx"),
        "https://nordhafen-my.sharepoint.com/personal/other/Documents/a.kdbx".into(),
        "https://acme-it.sharepoint.com/sites/IT/a.kdbx".into(),
        "https://onedrive.live.com/?cid=1&id=2".into(),
        "https://example.invalid/a.kdbx".into(),
        String::new(),
    ]
}

/// Before the sign-in: with a link to a site, to somebody's OneDrive at an
/// organization, to a private OneDrive, without one, and without one after a
/// link was in the field.
fn before_the_sign_in() -> Vec<Join> {
    let mut without = Join::new();
    without.no_link();
    let mut after_a_link = with_link(TEAM);
    after_a_link.back();
    after_a_link.no_link();
    let colleague = "https://nordhafen-my.sharepoint.com/:u:/p/anna/EaBcD";
    let links = [TEAM, colleague, PRIVATE].map(with_link);
    links.into_iter().chain([without, after_a_link]).collect()
}

const STOPS: [Stop; 8] = [
    Stop::Blocked,
    Stop::NoAccess,
    Stop::NoVault,
    Stop::CodeExpired,
    Stop::Declined,
    Stop::Offline,
    Stop::Busy,
    Stop::Other,
];

/// Only that nobody answers can be told by a picture. The other troubles of a
/// search are none of a connection, or nobody knows what they are.
#[test]
fn ferris_holds_the_plug_only_if_nobody_answers() {
    for stop in STOPS {
        let is_quiet = matches!(stop, Stop::Offline | Stop::Busy);
        let snag = is_quiet.then_some(Snag::NoConnection);
        assert_eq!(nobody_answers(stop), snag, "{stop:?}");

        // He stays while the same is tried once more, whose words are there at
        // once.
        let mut join = Join::with_account(account(false));
        join.no_link();
        let first = looking_page(&join);
        assert_eq!(first.snag, None, "nothing has gone wrong yet");
        join.failed(stop);
        if join.page() == Page::Looking {
            assert_eq!(looking_page(&join).snag, snag, "{stop:?}");
            join.try_again();
            let again = looking_page(&join);
            assert_eq!(again, LookingPage { snag, ..first }, "{stop:?}");
        }
    }
}

/// Everything the page of `join` says.
fn texts(join: &Join, now: DateTime<Local>) -> Texts {
    let mut texts = Texts::default();
    match join.page() {
        Page::Link => {
            let page = link_page(join);
            texts.say([tr!("join.link.text")]).say(page.why_not);
            match page.says {
                LinkSays::Nothing => {}
                LinkSays::PointsTo(said) | LinkSays::Trouble(said) => drop(texts.say([said])),
                LinkSays::Odd { said, what_helps } => drop(texts.say([said, what_helps])),
            }
        }
        Page::SignIn => {
            texts
                .say([sign_in_text(join)])
                .say(join.trouble().map(trouble));
        }
        Page::Code => {
            let page = code_page(join, SystemTime::UNIX_EPOCH).unwrap();
            texts.say([page.title, page.text]);
            if let CodeIs::Good { letters, valid } = page.code {
                texts.say([tr!("join.code.waiting")]).show([letters, valid]);
            }
        }
        Page::Looking => {
            let page = looking_page(join);
            texts
                .say([tr!("join.looking.title"), page.text])
                .say(page.trouble);
        }
        Page::Blocked => {
            let page = blocked_page(join);
            texts.say([page.title, page.text]);
            match page.way {
                WayOn::Ask(letter) => {
                    texts.say([letter.text, tr!("join.blocked.then")]);
                    texts.show(
                        letter
                            .facts
                            .into_iter()
                            .flat_map(|(name, fact)| [name, fact]),
                    );
                }
                WayOn::Try(rows) => {
                    texts.say(rows.into_iter().flat_map(|(title, text)| [title, text]));
                }
            }
        }
        Page::NoAccess => {
            let page = no_access_page(join).unwrap();
            texts.say([page.title, page.text, tr!("join.no_access.other_account")]);
            texts.show([page.account]).show(page.organization);
        }
        Page::Nothing => {
            texts.say(list_text(join));
        }
        Page::Which => {
            texts.say(list_text(join)).say(join.trouble().map(trouble));
            for row in rows(join, now) {
                texts.show([row.vault]).show(row.place).show(row.saved);
            }
        }
        Page::Found => {
            let page = found_page(join, now).unwrap();
            texts.say([tr!("join.found.copy_kept")]);
            texts.say(page.hint).say(join.trouble().map(trouble));
            texts.show([page.vault, page.file, page.account]);
            texts.show(page.place).show(page.saved);
            if let Some(organization) = page.organization {
                texts
                    .show([organization.address])
                    .show(organization.compared);
            }
        }
    }
    texts
}

/// [`whole`], and the rules about what may be said at all.
fn check(join: &Join) {
    let page = whole(&[STRANGE_SHOWN, "n.weiss@", "Beratung"], || {
        texts(join, now())
    });
    let on = |page| join.page() == page;
    let said = |what: &str| page.has(what);
    let about = || format!("on {:?} after {:?}: {page:#?}", join.page(), join.trouble());

    // An organization, its IT and SharePoint are there only if somebody
    // brought them. The page for the link says where a link can come from.
    let link = join.link_in_use();
    let has_organization = link.is_some_and(|link| link.organization().is_some())
        || join.account().is_some_and(|it| it.one_drive.is_some())
        || join.refusal() == Some(Refusal::ForTheAdministrator)
        || join
            .file()
            .is_some_and(|it| place_of(it).organization.is_some());
    if !on(Page::Link) && !has_organization {
        for word in ["IT", "organization", "SharePoint", "site"] {
            assert!(!said(word), "{word:?} {}", about());
        }
    }
    if on(Page::Blocked) {
        assert_eq!(said("IT can help here"), has_organization, "{}", about());
        assert_eq!(said("Only the browser says why"), !has_organization);
    }
    // The person who shares it, only if there is a link.
    if on(Page::NoAccess) {
        let (to_open, to_search) = (Some(Refusal::ToOpen), Some(Refusal::ToSearch));
        let asks_somebody = said("to share it") || said("to add you");
        assert_eq!(asks_somebody, join.refusal() == to_open, "{}", about());
        assert_eq!(
            said("can’t look for files with this account"),
            join.refusal() == to_search
        );
    }
    // Nobody waits, looks or types where nothing goes on.
    let is_there = join.code().is_some_and(Code::is_there);
    let is_good = on(Page::Code) && is_there && join.trouble().is_none();
    for what in ["Waiting for you", "in your browser, at"] {
        assert_eq!(said(what), is_good, "{what:?} {}", about());
    }
    let looks = on(Page::Looking) && join.is_waiting();
    let now = said("Now FerrisPass looks") || said("Now the vaults come");
    assert_eq!(now, looks, "{}", about());
    if on(Page::Looking) {
        assert!(looks != join.trouble().is_some(), "{}", about());
    }
}

#[test]
fn every_page_on_the_way_is_right_with_every_fact() {
    let mut pages = std::collections::HashSet::new();
    let mut look = |join: &Join| {
        check(join);
        pages.insert(join.page() as u8);
    };
    let ways = || before_the_sign_in().into_iter();
    // Up to the code, and what goes wrong until then.
    for join in ways() {
        look(&join);
        look(&at_the_code(join));
    }
    for stop in STOPS {
        for mut join in ways().map(at_the_code) {
            join.failed(stop);
            look(&join);
            join.sign_in();
            look(&join);
            join.failed(stop);
            look(&join);
        }
    }
    for mut join in ways().map(at_the_code) {
        join.browser_says_no();
        look(&join);
    }
    // Signed in.
    for account in accounts() {
        let signed_in = || {
            let account = account.clone();
            ways().map(at_the_code).map(move |mut join| {
                join.signed_in(account.clone());
                join
            })
        };
        for mut join in signed_in() {
            look(&join);
            join.listed(Vec::new());
            look(&join);
        }
        for stop in STOPS {
            for mut join in signed_in() {
                join.failed(stop);
                look(&join);
            }
            for mut join in signed_in() {
                let files = addresses();
                let files = files
                    .iter()
                    .map(|it| file(it, &format!("{STRANGE}.kdbx"), now()));
                join.listed(files.collect());
                look(&join);
                join.take();
                join.failed(stop);
                look(&join);
            }
        }
    }
    assert_eq!(pages.len(), 8, "all but the one with the facts");
}

#[test]
fn the_page_with_the_facts_is_right_for_every_place() {
    for ((at, account), address) in accounts()
        .iter()
        .enumerate()
        .flat_map(|account| addresses().into_iter().map(move |it| (account, it)))
    {
        for name in ["Team.kdbx", &format!("{STRANGE}.kdbx"), ".kdbx"] {
            let mut join = at_the_code(with_link(TEAM));
            join.signed_in(account.clone());
            let place = place_of(&file(&address, name, now()));
            join.found(file(&address, name, now()));
            check(&join);
            let page = whole(&[], || texts(&join, now()));
            let is_own = place.is_at_the_organization_of(account);
            let is = |what: &str, fact: bool| {
                assert_eq!(page.has(what), fact, "{what:?} for {address}, account {at}");
            };
            let knows = account.is_guest || account.one_drive.is_some();
            let elsewhere = !is_own && place.organization.is_some();
            is("from there", elsewhere && knows);
            is("cannot tell whether", elsewhere && !knows);
            is("private OneDrive", place.is_private);
            is(
                "does not say",
                place.organization.is_none() && !place.is_private,
            );
        }
    }
}
