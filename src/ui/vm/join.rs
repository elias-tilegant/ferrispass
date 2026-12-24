//! What the pages for joining a shared vault say, where that depends on
//! something. The titles and the sentences that never change are under
//! `join` in the catalogue, for the window to take directly.
//!
//! - Names out of a link or from Microsoft are written by somebody else. They
//!   are shown through [`display_untrusted`], and an address is the one the
//!   request went to, not the one in the text of a mail.
//! - Another organization is no error. Suppliers, customers and families
//!   share this way, so there is a sign and a sentence and no barrier.

use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Local};
use gpui::SharedString;

use crate::app::start::join::{Code, Join};
use crate::i18n::fmt;
use crate::sync::auth;
use crate::sync::graph::DriveItemHit;
use crate::sync::link::Keeper;
use crate::sync::shared_vault::{Account, RemotePlace, Stop, place_of};
use crate::ui::vm::panel::{display_untrusted, vault_name};
use crate::{tp, tr};

/// What stands below the field with the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkSays {
    Nothing,
    /// With a tick.
    PointsTo(SharedString),
    /// With the sign for attention. It is not the fault of the person.
    Odd {
        said: SharedString,
        what_helps: SharedString,
    },
    /// Microsoft did not answer, and the button can be pressed again.
    Trouble(SharedString),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkPage {
    pub says: LinkSays,
    /// `None` if the button does something.
    pub why_not: Option<SharedString>,
}

pub fn link_page(join: &Join) -> LinkPage {
    let odd = |said| LinkSays::Odd {
        said,
        what_helps: tr!("join.link.odd.what_helps"),
    };
    let says = match (join.trouble(), join.link()) {
        (Some(stop), _) => LinkSays::Trouble(trouble(stop)),
        (_, Some(_)) if join.link_is_odd() => odd(tr!("join.link.odd.no_vault")),
        (_, Some(link)) => LinkSays::PointsTo(tr!(
            "join.link.points_to",
            keeper = keeper_name(link.keeper())
        )),
        (_, None) if join.link_is_odd() => odd(tr!("join.link.odd.title")),
        _ => LinkSays::Nothing,
    };
    LinkPage {
        why_not: match (join.link(), join.typed().trim()) {
            (Some(_), _) if !join.link_is_odd() => None,
            (_, "") => Some(tr!("join.link.nothing_yet")),
            _ => Some(tr!("join.link.odd.why_not")),
        },
        says,
    }
}

fn keeper_name(keeper: Keeper) -> SharedString {
    match keeper {
        Keeper::SharePoint => "SharePoint".into(),
        Keeper::OneDrive => "OneDrive".into(),
    }
}

/// Where the vault is, as far as that is known before the sign-in.
fn kept_in(join: &Join) -> SharedString {
    match join.link() {
        Some(link) if !join.is_without_link() => keeper_name(link.keeper()),
        _ => tr!("join.place.either"),
    }
}

/// The sentence of the page before the browser.
pub fn sign_in_text(join: &Join) -> SharedString {
    if join.is_without_link() {
        tr!("join.sign_in.without_link")
    } else {
        tr!("join.sign_in.text", keeper = kept_in(join))
    }
}

/// The page with the code.
#[derive(Clone, PartialEq, Eq)]
pub struct CodePage {
    /// Empty while a new one is on its way.
    pub code: SharedString,
    pub text: SharedString,
    /// How long the code is good for, or that it no longer is. In the second
    /// case the button is "Get a new code".
    pub valid: SharedString,
    pub has_expired: bool,
}

pub fn code_page(join: &Join, now: SystemTime) -> Option<CodePage> {
    let code = join.code()?;
    let left = minutes_left(code, now).filter(|_| join.trouble() != Some(Stop::CodeExpired));
    // Nobody has to type anything while a new one is on its way, nor once
    // Microsoft has let them in.
    let is_needed = code.is_there() && join.account().is_none();
    Some(CodePage {
        code: code.code.clone().into(),
        text: tr!("join.code.text", page = page_name(&code.address)),
        valid: match left {
            _ if !is_needed => SharedString::default(),
            Some(minutes) => tp!("join.code.valid", minutes),
            None => tr!("join.code.expired"),
        },
        has_expired: is_needed && left.is_none(),
    })
}

/// Begun minutes, so that the last one is not called none.
fn minutes_left(code: &Code, now: SystemTime) -> Option<usize> {
    let left = code.valid_until.duration_since(now).ok()?.as_secs();
    (left > 0).then(|| left.div_ceil(60) as usize)
}

/// `https://microsoft.com/devicelogin` without what nobody types.
fn page_name(address: &str) -> SharedString {
    let name = address.strip_prefix("https://").unwrap_or(address);
    display_untrusted(name.strip_prefix("www.").unwrap_or(name))
}

/// The page where only the IT can help.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedPage {
    pub text: SharedString,
    /// What is asked of the IT, and the lines below it.
    pub letter: SharedString,
    pub facts: Vec<(SharedString, SharedString)>,
}

impl BlockedPage {
    /// All of it, for a mail.
    pub fn to_copy(&self) -> String {
        let facts = (self.facts.iter()).map(|(name, fact)| format!("{name}: {fact}\n"));
        format!("{}\n\n{}", self.letter, facts.collect::<String>())
    }
}

pub fn blocked_page(join: &Join) -> BlockedPage {
    let organization = (join.link().filter(|_| !join.is_without_link()))
        .and_then(|link| link.organization())
        .map(|host| (tr!("join.found.organization"), host.into()));
    let app = (
        tr!("join.blocked.letter.app"),
        SharedString::from(auth::client_id()),
    );
    let permissions = (
        tr!("join.blocked.letter.permissions"),
        SharedString::from(auth::SCOPE.replace(' ', ", ")),
    );
    BlockedPage {
        text: format!(
            "{} {}",
            tr!("msg.consent_missing"),
            tr!("join.blocked.or_code")
        )
        .into(),
        letter: tr!("join.blocked.letter.text", keeper = kept_in(join)),
        facts: (organization.into_iter())
            .chain([app, permissions])
            .collect(),
    }
}

/// The sentence for an account that may not open the file. The account itself
/// is a row of the page.
pub fn no_access_text(join: &Join) -> SharedString {
    match join.link().and_then(|link| link.site()) {
        Some(site) => tr!("msg.no_access_read", site = display_untrusted(&site)),
        None => tr!("join.no_access.file"),
    }
}

/// "Is this the right one?"
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundPage {
    pub vault: SharedString,
    pub file: SharedString,
    pub place: SharedString,
    pub organization: Option<Organization>,
    /// Below the rows, with the sign for attention.
    pub hint: Option<SharedString>,
    pub saved: Option<SharedString>,
    pub account: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Organization {
    pub address: SharedString,
    /// `None` if nobody knows.
    pub compared: Option<SharedString>,
    /// It is known to be the one of the account.
    pub is_own: bool,
}

pub fn found_page(join: &Join, now: DateTime<Local>) -> Option<FoundPage> {
    let (file, account) = (join.file()?, join.account()?);
    let place = place_of(file);
    let is_own = place.is_at_the_organization_of(account);
    let organization = place.organization.clone().map(|address| Organization {
        address: address.into(),
        compared: match (is_own, account.is_guest) {
            (true, _) => Some(tr!("join.found.own")),
            (false, true) => Some(tr!("join.found.not_own")),
            (false, false) => None,
        },
        is_own,
    });
    Some(FoundPage {
        vault: vault_name(Path::new(&file.name)),
        file: display_untrusted(&file.name),
        place: place_name(&place, account),
        hint: match (is_own, place.is_private) {
            (true, _) => None,
            (_, true) => Some(tr!("join.found.private_hint")),
            (_, false) => Some(tr!("join.found.not_own_hint")),
        },
        organization,
        saved: saved(file, now),
        account: account.address.clone().into(),
    })
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub vault: SharedString,
    pub place: SharedString,
    pub saved: Option<SharedString>,
    pub chosen: bool,
}

pub fn rows(join: &Join, now: DateTime<Local>) -> Vec<Row> {
    let Some(account) = join.account() else {
        return Vec::new();
    };
    (join.choices().into_iter().enumerate())
        .map(|(n, file)| Row {
            vault: vault_name(Path::new(&file.name)),
            place: place_in_the_list(&place_of(file), account),
            saved: saved(file, now),
            chosen: n == join.chosen(),
        })
        .collect()
}

/// The list has no line for the organization. So the place begins with it,
/// unless it is known to be the one of the account.
fn place_in_the_list(place: &RemotePlace, account: &Account) -> SharedString {
    let name = place_name(place, account);
    match &place.organization {
        Some(host) if !place.is_at_the_organization_of(account) => match &*name {
            "" => host.clone().into(),
            name => format!("{host}, {name}").into(),
        },
        _ => name,
    }
}

/// "Consulting, Documents". SharePoint calls its first library by a name that
/// depends on the language it was made in, and shows another one.
fn place_name(place: &RemotePlace, account: &Account) -> SharedString {
    if place.is_one_drive_of(account) {
        return tr!("join.place.own_one_drive");
    }
    let is_one_drive = place.is_private || place.one_drive.is_some();
    let first = is_one_drive.then(|| keeper_name(Keeper::OneDrive));
    let names = place.names.iter().map(|name| match name.as_str() {
        "Shared Documents" | "Freigegebene Dokumente" | "Documents" => tr!("join.place.documents"),
        name => display_untrusted(name),
    });
    let all: Vec<SharedString> = first.into_iter().chain(names).collect();
    all.join(", ").into()
}

/// When the file was saved, next to `now`.
fn saved(file: &DriveItemHit, now: DateTime<Local>) -> Option<SharedString> {
    let at = DateTime::parse_from_rfc3339(&file.last_modified)
        .ok()?
        .with_timezone(&now.timezone());
    let days = (now.date_naive() - at.date_naive()).num_days();
    Some(match days {
        0 => tr!("join.when.today", time = fmt::time(&at)),
        1 => tr!("join.when.yesterday", time = fmt::time(&at)),
        _ => fmt::date(&at).into(),
    })
}

/// What went wrong without a page of its own.
pub fn trouble(stop: Stop) -> SharedString {
    match stop {
        Stop::Offline => tr!("join.trouble.offline"),
        Stop::Busy => tr!("join.trouble.busy"),
        Stop::CodeExpired => tr!("join.code.expired"),
        Stop::Blocked | Stop::NoAccess | Stop::NoVault | Stop::Declined | Stop::Other => {
            tr!("join.trouble.unknown")
        }
    }
}

#[cfg(test)]
mod tests;
