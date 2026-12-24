//! What an entry is: an SAP system, remote access, a server, a Wi-Fi network,
//! a card or a web login.
//!
//! The kind is worked out from what the entry already holds (custom fields,
//! title, tags and URL) every time it is needed. Nothing is written back:
//! these functions take shared references and return plain data, so an entry
//! looks exactly the same to KeePassXC and to older versions of FerrisPass
//! whatever kind it is shown as. Nothing here knows about the UI either.
//!
//! ## Rules
//!
//! The first rule that matches decides:
//!
//! 1. A type marker, when the caller has one. Entries carry no marker yet, so
//!    every caller passes `None` for now. `sap`, `remote` and `web` are
//!    understood in any case; any other marker is ignored and the rules below
//!    decide.
//! 2. `SAP_HOST` and `SAP_INSTANCE` both set, or a valid `SAP_SID`: an SAP
//!    system, [`Source::Fields`].
//! 3. `REMOTE_CLIENT` set: remote access, [`Source::Fields`], with the
//!    program the field names.
//! 4. A title that starts with a SID and a three-digit client, like
//!    "NHP 100" (see [`title_pattern`]): an SAP system, [`Source::Title`].
//! 5. A URL that says how to connect, `ssh://`, `rdp://` or `vnc://`: a
//!    server, [`Source::Heuristic`].
//! 6. `SSID` set: a Wi-Fi network, [`Source::Fields`].
//! 7. `Number` set, together with `CVV`, `PIN`, `Holder` or the standard icon
//!    of a card: a card, [`Source::Fields`]. A login with a PIN has no number
//!    and stays a login.
//! 8. The title, the URL or a tag contains one of the words VPN, AnyConnect,
//!    GlobalProtect, Cisco, Forti, FortiClient, Citrix or Workspot, in any
//!    case: remote access, [`Source::Heuristic`]. A word is a run of letters,
//!    digits and underscores, so "vpn.example.com" counts and "myvpn" does
//!    not. Cisco and Citrix have websites as well, "Cisco Webex" for one: an
//!    entry with the address of a website that names only one of them, and
//!    neither VPN nor AnyConnect, is a web login.
//! 9. Anything else is a web login, [`Source::Fallback`]. One that holds
//!    nothing to sign in with is a note, see [`is_note`].
//!
//! A field that holds nothing but whitespace counts as empty in every rule.
//! The order matters where rules overlap: "NHP 100" tagged VPN is an SAP
//! system, and an entry with both `SAP_SID` and `REMOTE_CLIENT` is too. A
//! network called "Cisco-Guest" is a network: what a field says goes before
//! what a word may mean.

mod card;
mod remote;
mod sap;
mod server;
mod web;
mod wifi;

#[cfg(test)]
mod tests;

pub use card::{CARD_ICON, Card, KEY_CVV, KEY_HOLDER, KEY_NUMBER, KEY_PIN};
pub use remote::{KEY_REMOTE_CLIENT, RemoteAccess, RemoteProgram};
pub use sap::{KEY_LINE, KEY_ROLE, KEY_SID, SapRole, SapSystem, Sid, role_from_sid, title_pattern};
pub use server::{Server, ServerProgram};
pub use web::WebLogin;
pub use wifi::{KEY_NETWORK_TYPE, KEY_SSID, WIFI_ICON, Wifi};

use crate::domain::{self, CustomField, VaultEntry, VaultSnapshot, said};
use crate::launch::sap::{KEY_CLIENT, KEY_HOST, KEY_INSTANCE, KEY_LANG, KEY_USER};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Sap(SapSystem),
    Remote(RemoteAccess),
    Server(Server),
    Wifi(Wifi),
    Card(Card),
    Web(WebLogin),
}

impl EntryKind {
    pub fn source(&self) -> Source {
        match self {
            Self::Sap(sap) => sap.source,
            Self::Remote(remote) => remote.source,
            Self::Server(server) => server.source,
            Self::Wifi(wifi) => wifi.source,
            Self::Card(card) => card.source,
            Self::Web(web) => web.source,
        }
    }

    /// True only for an SAP system in the production role.
    pub fn is_production(&self) -> bool {
        matches!(self, Self::Sap(sap) if sap.is_production())
    }
}

/// Which rule decided the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The type marker the caller passed.
    Marker,
    /// Custom fields that belong to the kind (`SAP_*`, `REMOTE_CLIENT`,
    /// `SSID`, `Number` and the others of a card).
    Fields,
    /// A title of the form "SID client".
    Title,
    /// A telling word in the title, the URL or a tag, or the URL's scheme.
    Heuristic,
    /// Nothing matched.
    Fallback,
}

impl Source {
    /// Whether the kind is a guess from the title, the URL or the tags rather
    /// than something the entry states. The UI shows such a kind as
    /// recognised, so nobody mistakes it for a choice they made.
    pub fn is_recognised(self) -> bool {
        matches!(self, Self::Title | Self::Heuristic)
    }
}

/// Works out the kind of `entry`, by the rules in the module docs. `marker` is
/// the entry's type marker, `None` until entries carry one.
pub fn classify(entry: &VaultEntry, marker: Option<&str>) -> EntryKind {
    if let Some(kind) = marker.and_then(|marker| from_marker(entry, marker)) {
        return kind;
    }
    if sap::has_sap_fields(entry) {
        return EntryKind::Sap(SapSystem::read(entry, Source::Fields));
    }
    if field(entry, KEY_REMOTE_CLIENT).is_some() {
        return EntryKind::Remote(RemoteAccess::read(entry, Source::Fields));
    }
    if title_pattern(&entry.title).is_some() {
        return EntryKind::Sap(SapSystem::read(entry, Source::Title));
    }
    if let Some(server) = Server::at(&entry.url) {
        return EntryKind::Server(server);
    }
    if let Some(wifi) = Wifi::of(entry) {
        return EntryKind::Wifi(wifi);
    }
    if let Some(card) = Card::of(entry) {
        return EntryKind::Card(card);
    }
    if let Some(remote) = remote::guess(entry) {
        return EntryKind::Remote(remote);
    }
    EntryKind::Web(WebLogin::read(entry, Source::Fallback))
}

/// Whether a web login is a note: it has a text, a file or a field somebody
/// gave a name, and nothing to sign in with. Tags change nothing about it.
///
/// This reads the whole entry, its notes and protected fields too, and keeps
/// only the answer. What the entry is otherwise is for [`classify`] to say.
pub fn is_note(entry: &VaultEntry) -> bool {
    // One that is too long to look at has something in it, if only blanks.
    let has = |text: &str| domain::whole(text).is_none_or(|text| !text.trim().is_empty());
    let is_filled = |field: &&CustomField| has(&field.value);
    let mut filled = entry.custom_fields.iter().filter(is_filled);
    let has_own_field = filled.clone().next().is_some();
    let signs_in = has(&entry.username)
        || has(&entry.url)
        || entry.has_password
        || entry.has_otp
        || filled.any(|field| belongs_to_a_kind(&field.key));
    !signs_in && (has(&entry.notes) || entry.has_files || has_own_field)
}

/// Whether only one kind of entry has a field of this name. Those of a card
/// are words that anybody may have picked.
fn belongs_to_a_kind(key: &str) -> bool {
    key.starts_with("SAP_") || [KEY_REMOTE_CLIENT, KEY_SSID].contains(&key)
}

/// Whether a new field of this name is written as a protected one. KeePassDX
/// leaves the number of a card open and shows a protected one just as well.
pub fn is_secret(key: &str) -> bool {
    [KEY_NUMBER, KEY_CVV, KEY_PIN].contains(&key)
}

/// The kind of every entry in the snapshot, the Recycle Bin included, in the
/// order [`VaultSnapshot::entries_recursive`] lists them.
pub fn classify_all(snapshot: &VaultSnapshot) -> Vec<(String, EntryKind)> {
    snapshot
        .entries_recursive()
        .into_iter()
        .map(|entry| (entry.id.clone(), classify(entry, None)))
        .collect()
}

fn from_marker(entry: &VaultEntry, marker: &str) -> Option<EntryKind> {
    let marker = marker.trim();
    if marker.eq_ignore_ascii_case("sap") {
        Some(EntryKind::Sap(SapSystem::read(entry, Source::Marker)))
    } else if marker.eq_ignore_ascii_case("remote") {
        Some(EntryKind::Remote(RemoteAccess::read(entry, Source::Marker)))
    } else if marker.eq_ignore_ascii_case("web") {
        Some(EntryKind::Web(WebLogin::read(entry, Source::Marker)))
    } else {
        None
    }
}

/// The custom fields the kind of an entry can depend on. A field that is added
/// to the rules above has to be here as well.
const KEYS: [&str; 14] = [
    KEY_SID,
    KEY_ROLE,
    KEY_LINE,
    KEY_CLIENT,
    KEY_HOST,
    KEY_INSTANCE,
    KEY_USER,
    KEY_LANG,
    KEY_REMOTE_CLIENT,
    KEY_SSID,
    KEY_NUMBER,
    KEY_CVV,
    KEY_PIN,
    KEY_HOLDER,
];

/// The custom field `key` of `entry`, as the SAP launcher takes it.
fn first_field<'a>(entry: &'a VaultEntry, key: &str) -> Option<&'a CustomField> {
    domain::field(&entry.custom_fields, key)
}

/// The custom fields the kind of `entry` is read from.
fn fields(entry: &VaultEntry) -> impl Iterator<Item = &CustomField> {
    KEYS.iter().filter_map(|key| first_field(entry, key))
}

/// Whether the vault protects one of the custom fields the kind is read from.
pub(crate) fn reads_a_protected_field(entry: &VaultEntry) -> bool {
    fields(entry).any(|field| field.protected)
}

/// The custom fields the kind of `entry` is read from when the protected ones
/// count as not set. Behind a protected one no other with its key counts.
pub(crate) fn unprotected_fields(entry: &VaultEntry) -> impl Iterator<Item = &CustomField> {
    fields(entry).filter(|field| !field.protected)
}

/// The value of the custom field `key`, trimmed. `None` when the entry has no
/// such field or the value is only whitespace. Of a very long one it is the
/// start, and SAP GUI is not started with such a one.
fn field<'a>(entry: &'a VaultEntry, key: &str) -> Option<&'a str> {
    debug_assert!(KEYS.contains(&key), "{key} is missing in KEYS");
    first_field(entry, key).and_then(|field| said(&field.value))
}

/// Letters, digits and the underscore: what `\w` matches in a regular
/// expression, and so what a word boundary is measured against.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
