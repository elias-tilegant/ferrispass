//! Which entries with the same password are one login.
//!
//! Two entries are one login when they lead to the same place as the same
//! user. That is the rule in one sentence, and where a vault does not say
//! enough the answer is "two": a notice too many can be hidden, a password
//! used twice that nobody hears of cannot be found.
//!
//! The place is
//! - for an SAP system its SID, client and host,
//! - for a Wi-Fi network its name,
//! - for everything else the host and the port of the address. A word in
//!   front that only names the door, as in `www.` and `accounts.`, is left
//!   out ([`DOORS`]). Any other host below a domain is a place of its own:
//!   `nas.example.com` and `router.example.com` are two machines.
//!
//! An entry that names no place is one login with an entry of the same title
//! and user, or with its own copy in another vault. An entry without a user
//! is one login with the first at its place, or with the first of its title
//! when it names no place either. Two different users are never one login,
//! also not through a third entry that names none.
//!
//! So a copy in another folder, the same login in two vaults, and
//! `example.com` next to `accounts.example.com` are one login; two users of
//! one website are two.

use std::collections::HashMap;
use std::collections::hash_map::Entry as Slot;

use url::Url;

use crate::app::kinds::{EntryKind, classify};
use crate::domain::VaultEntry;
use crate::keepass::repository::UNTITLED;

use super::field;

/// The extra field with the name of a Wi-Fi network.
pub(super) const KEY_NETWORK: &str = "SSID";

/// First words of a host that name the way in and not another place.
const DOORS: [&str; 18] = [
    "www", "m", "mobile", "login", "logon", "signin", "sso", "auth", "id", "idmsa", "appleid",
    "identity", "account", "accounts", "konto", "my", "mein", "secure",
];

/// Second words of a host under which many people have a domain, before a
/// country: `co.uk`, `com.au`.
const SHARED_ENDINGS: [&str; 10] = [
    "co", "com", "org", "net", "ac", "gov", "edu", "or", "ne", "gv",
];

#[derive(Clone, PartialEq, Eq, Hash)]
enum Place {
    Sap {
        sid: Option<String>,
        client: Option<String>,
        host: Option<String>,
    },
    Network(String),
    Host(String, Option<u16>),
    /// An address that is none of a host.
    Address(String),
}

/// Numbers the logins of `entries`, which all have one password. Entries with
/// one number are one login. The numbers go up from 0 in the order in which
/// the logins come first.
pub(super) fn logins<'a>(entries: impl Iterator<Item = &'a VaultEntry>) -> Vec<usize> {
    let traits: Vec<Traits<'a>> = entries.map(Traits::of).collect();
    let mut known = Known::default();
    // What says most comes first, so that an entry that says less can join it
    // whatever the order of the list is.
    let mut order: Vec<usize> = (0..traits.len()).collect();
    order.sort_by_key(|at| (traits[*at].place.is_none(), traits[*at].user.is_empty()));
    let mut login = vec![0; traits.len()];
    for at in order {
        login[at] = known.login(&traits[at]);
    }
    let mut numbers: HashMap<usize, usize> = HashMap::new();
    for login in &mut login {
        let next = numbers.len();
        *login = *numbers.entry(*login).or_insert(next);
    }
    login
}

struct Traits<'a> {
    id: &'a str,
    /// Empty for an entry without one.
    title: String,
    /// Empty for an entry without one.
    user: String,
    place: Option<Place>,
}

impl<'a> Traits<'a> {
    fn of(entry: &'a VaultEntry) -> Self {
        let mut user = entry.username.trim().to_lowercase();
        let place = match classify(entry, None) {
            EntryKind::Sap(sap) => {
                if let Some(own) = &sap.user {
                    user = own.trim().to_lowercase();
                }
                let host = sap.host.map(|host| host.to_lowercase());
                let host = host.or_else(|| host_and_port(&entry.url).map(|(host, _)| host));
                let sid = sap.sid.map(|sid| sid.as_str().to_string());
                let known = sid.is_some() || host.is_some();
                known.then_some(Place::Sap {
                    sid,
                    client: sap.client,
                    host,
                })
            }
            EntryKind::Remote(_) | EntryKind::Web(_) => match field(entry, KEY_NETWORK) {
                Some(network) => Some(Place::Network(network.to_string())),
                None => place_of(&entry.url),
            },
        };
        Self {
            id: &entry.id,
            title: title_of(entry),
            user,
            place,
        }
    }
}

/// The title without what KeePass programs put behind it when they copy an
/// entry.
fn title_of(entry: &VaultEntry) -> String {
    let title = entry.title.trim();
    if title == UNTITLED {
        return String::new();
    }
    let title = title.to_lowercase();
    let copied = [" - copy", " - clone"];
    let original = copied.iter().find_map(|end| title.strip_suffix(end));
    original.map(str::to_string).unwrap_or(title)
}

fn place_of(address: &str) -> Option<Place> {
    let address = address.trim();
    if address.is_empty() {
        return None;
    }
    Some(match host_and_port(address) {
        Some((host, port)) => Place::Host(host, port),
        None => Place::Address(address.to_lowercase()),
    })
}

/// The host of an address without the door in front, and the port where it is
/// not the usual one. An address without a scheme counts as one of a website.
fn host_and_port(address: &str) -> Option<(String, Option<u16>)> {
    let address = address.trim();
    let url = match Url::parse(address) {
        Ok(url) if url.has_host() => url,
        // Also `localhost:8080`, which reads as the scheme `localhost`.
        _ => Url::parse(&format!("https://{address}")).ok()?,
    };
    let host = url.host_str()?.trim_end_matches('.').to_lowercase();
    if host.is_empty() {
        return None;
    }
    Some((without_door(&host).to_string(), url.port()))
}

fn without_door(host: &str) -> &str {
    let mut host = host;
    while let Some((door, rest)) = host.split_once('.') {
        if !DOORS.contains(&door) || !is_a_domain(rest) {
            break;
        }
        host = rest;
    }
    host
}

/// Whether `host` can be somebody's own, so that what stands in front of it is
/// only a door: `example.com`, but not `com` or `co.uk`.
fn is_a_domain(host: &str) -> bool {
    match host.split_once('.') {
        None => false,
        Some((name, country)) => {
            !(country.len() == 2 && !country.contains('.') && SHARED_ENDINGS.contains(&name))
        }
    }
}

/// The logins found so far, by what an entry can be recognised by.
#[derive(Default)]
struct Known<'a> {
    /// The user of each login, empty while none of its entries names one.
    users: Vec<String>,
    by_place: HashMap<(Place, String), usize>,
    first_at_place: HashMap<Place, usize>,
    by_title: HashMap<(String, String), usize>,
    first_with_title: HashMap<String, usize>,
    by_id: HashMap<&'a str, usize>,
}

impl<'a> Known<'a> {
    fn login(&mut self, traits: &Traits<'a>) -> usize {
        let login = match &traits.place {
            Some(place) => self.at_place(place, &traits.user),
            None => self.without_place(traits),
        };
        let login = login.filter(|login| self.may_be(*login, &traits.user));
        let login = login.unwrap_or_else(|| {
            self.users.push(String::new());
            self.users.len() - 1
        });
        if self.users[login].is_empty() {
            self.users[login].clone_from(&traits.user);
        }
        self.remember(traits, login);
        login
    }

    /// Whether `user` can be the one of this login: nothing says otherwise.
    fn may_be(&self, login: usize, user: &str) -> bool {
        let known = &self.users[login];
        user.is_empty() || known.is_empty() || known == user
    }

    fn at_place(&self, place: &Place, user: &str) -> Option<usize> {
        if user.is_empty() {
            return self.first_at_place.get(place).copied();
        }
        self.by_place
            .get(&(place.clone(), user.to_string()))
            .copied()
    }

    fn without_place(&self, traits: &Traits<'_>) -> Option<usize> {
        if let Some(login) = self.by_id.get(traits.id) {
            return Some(*login);
        }
        if traits.title.is_empty() {
            return None;
        }
        if traits.user.is_empty() {
            return self.first_with_title.get(&traits.title).copied();
        }
        // An entry of the same title that names no user does not say that it
        // is this one, so these are two.
        let key = (traits.title.clone(), traits.user.clone());
        self.by_title.get(&key).copied()
    }

    fn remember(&mut self, traits: &Traits<'a>, login: usize) {
        fn first<K: std::hash::Hash + Eq>(known: &mut HashMap<K, usize>, key: K, login: usize) {
            if let Slot::Vacant(slot) = known.entry(key) {
                slot.insert(login);
            }
        }
        first(&mut self.by_id, traits.id, login);
        if let Some(place) = &traits.place {
            let key = (place.clone(), traits.user.clone());
            first(&mut self.by_place, key, login);
            first(&mut self.first_at_place, place.clone(), login);
        }
        if !traits.title.is_empty() {
            let key = (traits.title.clone(), traits.user.clone());
            first(&mut self.by_title, key, login);
            first(&mut self.first_with_title, traits.title.clone(), login);
        }
    }
}
