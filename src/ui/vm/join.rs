//! What the pages for joining a shared vault say, where that depends on
//! something. The titles and the sentences that never change are under
//! `join` in the catalogue, for the window to take directly.
//!
//! - Names out of a link or from Microsoft are written by somebody else. They
//!   are shown through [`display_untrusted`], and an address is the one the
//!   request went to, not the one in the text of a mail.
//! - Another organization is no error. Suppliers, customers and families
//!   share this way, so there is a sign and a sentence and no barrier.
//! - An organization, its IT and SharePoint are named only if the link or the
//!   account has brought them. Most people have none of the three.

use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Local};
use gpui::SharedString;

use crate::app::start::join::{Code, Join, Page, Refusal};
use crate::i18n::fmt;
use crate::sync::auth;
use crate::sync::config::CloudPlace;
use crate::sync::graph::DriveItemHit;
use crate::sync::link::Keeper;
use crate::sync::shared_vault::{Account, RemotePlace, Stop, place_of};
use crate::ui::ds::components::Snag;
use crate::ui::vm::panel::{display_untrusted, vault_name, web_url};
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
            (Some(_), _) => Some(tr!("join.link.odd.no_vault_why_not")),
            (_, "") => Some(tr!("join.link.nothing_yet")),
            _ => Some(tr!("join.link.odd.why_not")),
        },
        says,
    }
}

pub(super) fn keeper_name(keeper: Keeper) -> SharedString {
    CloudPlace::from(keeper).name().into()
}

/// The sentence of the page before the browser.
pub fn sign_in_text(join: &Join) -> SharedString {
    match join.link_in_use() {
        Some(link) => tr!("join.sign_in.text", keeper = keeper_name(link.keeper())),
        None => tr!("join.sign_in.without_link"),
    }
}

/// The page with the code.
#[derive(Clone, PartialEq, Eq)]
pub struct CodePage {
    pub title: SharedString,
    pub text: SharedString,
    pub code: CodeIs,
}

#[derive(Clone, PartialEq, Eq)]
pub enum CodeIs {
    /// Somebody types it in the browser, and FerrisPass waits for that.
    Good {
        letters: SharedString,
        /// How long it is good for.
        valid: SharedString,
    },
    /// Microsoft was asked for a new one.
    OnItsWay,
    /// The button is "Get a new code".
    Over,
}

pub fn code_page(join: &Join, now: SystemTime) -> Option<CodePage> {
    let code = join.code()?;
    if !code.is_there() {
        return Some(CodePage {
            title: tr!("join.code.on_its_way.title"),
            text: tr!("join.code.on_its_way.text"),
            code: CodeIs::OnItsWay,
        });
    }
    let left = minutes_left(code, now).filter(|_| join.trouble() != Some(Stop::CodeExpired));
    Some(match left {
        Some(minutes) => CodePage {
            title: tr!("join.code.title"),
            text: tr!("join.code.text", page = page_name(&code.address)),
            code: CodeIs::Good {
                letters: code.code.clone().into(),
                valid: tp!("join.code.valid", minutes),
            },
        },
        None => CodePage {
            title: tr!("join.code.over.title"),
            text: tr!("join.code.over.text"),
            code: CodeIs::Over,
        },
    })
}

/// Begun minutes, so that the last one is not called none.
pub(super) fn minutes_left(code: &Code, now: SystemTime) -> Option<usize> {
    let left = code.valid_until.duration_since(now).ok()?.as_secs();
    (left > 0).then(|| left.div_ceil(60) as usize)
}

/// `https://microsoft.com/devicelogin` as the browser opens it, without what
/// nobody types.
pub(super) fn page_name(address: &str) -> SharedString {
    let opens = web_url(address);
    let address = opens.as_deref().unwrap_or(address);
    let name = address.strip_prefix("https://").unwrap_or(address);
    display_untrusted(name.strip_prefix("www.").unwrap_or(name))
}

/// After the sign-in, while Microsoft looks for the vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LookingPage {
    pub text: SharedString,
    /// Why there is no answer. Then the button is "Try once more", and before
    /// that there is nothing to press.
    pub trouble: Option<SharedString>,
    /// What Ferris shows beside it. He stays while the same is tried once more,
    /// or the page would go up and down with every try.
    pub snag: Option<Snag>,
}

pub fn looking_page(join: &Join) -> LookingPage {
    let has_link = join.link_in_use().is_some();
    LookingPage {
        text: match (join.trouble(), has_link) {
            (Some(_), _) => tr!("join.looking.stopped"),
            (None, true) => tr!("join.looking.for_the_link"),
            (None, false) => tr!("join.looking.for_the_list"),
        },
        trouble: join.trouble().map(trouble),
        snag: join.trouble_so_far().and_then(nobody_answers),
    }
}

/// The one trouble of that page with a picture: nobody answers at the other
/// end. What else it can be, nobody knows, and a picture would only guess.
fn nobody_answers(stop: Stop) -> Option<Snag> {
    match stop {
        Stop::Offline | Stop::Busy => Some(Snag::NoConnection),
        Stop::Blocked
        | Stop::NoAccess
        | Stop::NoVault
        | Stop::CodeExpired
        | Stop::Declined
        | Stop::Other => None,
    }
}

/// The page for a sign-in that Microsoft refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedPage {
    pub title: SharedString,
    pub text: SharedString,
    pub way: WayOn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WayOn {
    /// There is an organization, and somebody there can change it.
    Ask(Letter),
    /// Nobody knows of one. What a person can try, line by line.
    Try(Vec<(SharedString, SharedString)>),
}

/// What is asked of the IT, and the lines below it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Letter {
    pub text: SharedString,
    pub facts: Vec<(SharedString, SharedString)>,
}

impl Letter {
    /// All of it, for a mail.
    pub fn to_copy(&self) -> String {
        let facts = (self.facts.iter()).map(|(name, fact)| format!("{name}: {fact}\n"));
        format!("{}\n\n{}", self.text, facts.collect::<String>())
    }
}

pub fn blocked_page(join: &Join) -> BlockedPage {
    blocked_page_for(join, false)
}

/// `asks`: somebody wants the text for the IT although nobody knows of an
/// organization.
pub(super) fn blocked_page_for(join: &Join, asks: bool) -> BlockedPage {
    let of_the_link = join.link_in_use().and_then(|link| link.organization());
    let one_drive = join
        .account()
        .and_then(|account| account.one_drive.as_ref());
    let of_the_account = one_drive.map(|one_drive| one_drive.organization.as_str());
    let is_managed = join.refusal() == Some(Refusal::ForTheAdministrator);
    let of_the_link = of_the_link.as_deref();
    blocked(of_the_link, of_the_account, is_managed || asks, true)
}

/// `kept_by` and `belongs_to` are the organizations that can have refused:
/// where the vault is kept, and where the account belongs. Microsoft does not
/// tell FerrisPass which one it was. `is_managed` if there has to be one, and
/// `has_a_vault` if there is one already that the account needs access to.
pub(super) fn blocked(
    kept_by: Option<&str>,
    belongs_to: Option<&str>,
    is_managed: bool,
    has_a_vault: bool,
) -> BlockedPage {
    let is_kept_by_one = kept_by.is_some();
    let kept_by = kept_by.map(|host| (tr!("join.found.kept_in"), display_untrusted(host)));
    let belongs_to =
        belongs_to.map(|host| (tr!("join.found.organization"), display_untrusted(host)));
    let organizations: Vec<_> = kept_by.into_iter().chain(belongs_to).collect();
    if organizations.is_empty() && !is_managed {
        let code = (
            tr!("join.blocked.nobody.code.title"),
            tr!("join.blocked.nobody.code.text"),
        );
        let account = (
            tr!("join.blocked.nobody.account.title"),
            tr!("join.blocked.nobody.account.text"),
        );
        let managed = (
            tr!("join.blocked.nobody.managed.title"),
            tr!("join.blocked.nobody.managed.text"),
        );
        let ways = [code].into_iter();
        let ways = ways.chain(has_a_vault.then_some(account));
        return BlockedPage {
            title: tr!("join.blocked.nobody.title"),
            text: tr!("join.blocked.nobody.text"),
            way: WayOn::Try(ways.chain([managed]).collect()),
        };
    }
    let app = (
        tr!("join.blocked.letter.app"),
        SharedString::from(auth::client_id()),
    );
    let permissions = (
        tr!("join.blocked.letter.permissions"),
        SharedString::from(auth::SCOPE.replace(' ', ", ")),
    );
    BlockedPage {
        title: tr!("join.blocked.title"),
        text: if is_kept_by_one {
            tr!("join.blocked.has_to_allow")
        } else {
            tr!("join.blocked.yours_has_to_allow")
        },
        way: WayOn::Ask(Letter {
            text: tr!("join.blocked.letter.text"),
            facts: (organizations.into_iter())
                .chain([app, permissions])
                .collect(),
        }),
    }
}

/// The page for an account that may not do what somebody wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoAccessPage {
    pub title: SharedString,
    pub text: SharedString,
    /// A link is the way on. Another try would end here again.
    pub needs_a_link: bool,
    pub account: SharedString,
    /// Only the one of the link.
    pub organization: Option<SharedString>,
}

pub fn no_access_page(join: &Join) -> Option<NoAccessPage> {
    let link = join.link_in_use();
    let needs_a_link = join.refusal() == Some(Refusal::ToSearch);
    Some(NoAccessPage {
        title: if needs_a_link {
            tr!("join.no_access.may_not_search")
        } else {
            tr!("join.no_access.title")
        },
        text: match link.and_then(|link| link.site()) {
            _ if needs_a_link => tr!("join.no_access.search"),
            Some(site) => tr!("msg.no_access_read", site = display_untrusted(&site)),
            None => tr!("join.no_access.file"),
        },
        needs_a_link,
        account: display_untrusted(&join.account()?.address),
        organization: (link.and_then(|link| link.organization()))
            .map(|host| display_untrusted(&host)),
    })
}

/// "Is this the right one?"
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundPage {
    pub vault: SharedString,
    pub file: SharedString,
    /// `None` if its address does not say.
    pub place: Option<SharedString>,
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
    // A guest is at home somewhere else, and an account with a OneDrive at an
    // organization at that one. Of any other nobody knows.
    let knows_its_own = account.is_guest || account.one_drive.is_some();
    let organization = place.organization.as_ref().map(|host| Organization {
        address: display_untrusted(host),
        compared: match (is_own, knows_its_own) {
            (true, _) => Some(tr!("join.found.own")),
            (false, true) => Some(tr!("join.found.not_own")),
            (false, false) => None,
        },
        is_own,
    });
    Some(FoundPage {
        vault: name_of(file),
        file: display_untrusted(&file.name),
        place: place_name(&place, account),
        hint: match (&place.organization, place.is_private) {
            _ if is_own => None,
            (Some(_), _) if knows_its_own => Some(tr!("join.found.not_own_hint")),
            (Some(_), _) => Some(tr!("join.found.maybe_own_hint")),
            (None, true) => Some(tr!("join.found.private_hint")),
            (None, false) => Some(tr!("join.found.unknown_hint")),
        },
        organization,
        saved: saved(file, now),
        account: display_untrusted(&account.address),
    })
}

fn name_of(file: &DriveItemHit) -> SharedString {
    vault_name(Path::new(&file.name))
}

/// Above the list, and where it is empty: whose vaults these are.
pub fn list_text(join: &Join) -> Option<SharedString> {
    let account = display_untrusted(&join.account()?.address);
    Some(match join.page() {
        Page::Nothing => tr!("join.which.none.text", account = account),
        _ => tr!("join.which.text", account = account),
    })
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub vault: SharedString,
    pub place: Option<SharedString>,
    pub saved: Option<SharedString>,
    pub chosen: bool,
}

pub fn rows(join: &Join, now: DateTime<Local>) -> Vec<Row> {
    let Some(account) = join.account() else {
        return Vec::new();
    };
    (join.choices().into_iter().enumerate())
        .map(|(n, file)| Row {
            vault: name_of(file),
            place: place_of_it(file, account),
            saved: saved(file, now),
            chosen: n == join.chosen(),
        })
        .collect()
}

/// Where `file` is, as a line of the list says it.
pub fn place_of_it(file: &DriveItemHit, account: &Account) -> Option<SharedString> {
    place_in_the_list(&place_of(file), account)
}

/// What a line of the list says about `file`, for the search.
pub fn in_the_list(file: &DriveItemHit, account: &Account) -> String {
    let place = place_of_it(file, account);
    format!("{} {}", name_of(file), place.unwrap_or_default())
}

/// The list has no line for the organization. So the place begins with it,
/// unless it is known to be the one of the account.
fn place_in_the_list(place: &RemotePlace, account: &Account) -> Option<SharedString> {
    let host = (place.organization.as_ref())
        .filter(|_| !place.is_at_the_organization_of(account))
        .map(|host| display_untrusted(host));
    one_after_the_other(host.into_iter().chain(place_name(place, account)))
}

/// "Consulting, Documents". SharePoint calls its first library by a name that
/// depends on the language it was made in, and shows another one.
fn place_name(place: &RemotePlace, account: &Account) -> Option<SharedString> {
    const LIBRARIES: [&str; 3] = ["Shared Documents", "Freigegebene Dokumente", "Documents"];
    let is_library = |name: &String| LIBRARIES.contains(&name.as_str());
    let is_own = place.is_one_drive_of(account);
    let is_one_drive = place.is_private || place.one_drive.is_some();
    let first = match (is_own, is_one_drive) {
        (true, _) => Some(tr!("join.place.own_one_drive")),
        (false, true) => Some(keeper_name(Keeper::OneDrive)),
        (false, false) => None,
    };
    // Whoever opens their own OneDrive is in that library already.
    let skipped = usize::from(is_own && place.names.first().is_some_and(is_library));
    let names = place.names[skipped..].iter().map(|name| match name {
        name if is_library(name) => tr!("join.place.documents"),
        name => display_untrusted(name),
    });
    one_after_the_other(first.into_iter().chain(names))
}

fn one_after_the_other(names: impl Iterator<Item = SharedString>) -> Option<SharedString> {
    let names: Vec<SharedString> = names.filter(|name| !name.trim().is_empty()).collect();
    (!names.is_empty()).then(|| names.join(", ").into())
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
        // Of the list. Another link has a page for that.
        Stop::NoVault => tr!("join.trouble.gone"),
        Stop::Blocked | Stop::NoAccess | Stop::Declined | Stop::Other => {
            tr!("join.trouble.unknown")
        }
    }
}

#[cfg(test)]
mod tests;
