//! The kinds of entries the editor tells apart.

use crate::app::kinds::{EntryKind, RemoteProgram, classify};
use crate::app::registry::UrlKind;
use crate::domain::VaultEntry;
use crate::keepass::EntryDraft;

#[cfg(test)]
mod tests;

/// What an entry is while it is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EditKind {
    Login,
    Note,
    Server,
    Remote,
    Sap,
}

impl EditKind {
    pub const ALL: [EditKind; 5] = [
        EditKind::Login,
        EditKind::Note,
        EditKind::Server,
        EditKind::Remote,
        EditKind::Sap,
    ];

    /// What an entry is by what it holds. A file has no place that says it, so
    /// it is worked out each time, as [`crate::app::kinds`] does. That one
    /// tells SAP systems and remote access from everything else. Here a server
    /// is told by the scheme of its address, and a note by having nothing
    /// else.
    pub fn of(fields: &EntryDraft) -> Self {
        let is_server = matches!(scheme(&fields.url).as_str(), "ssh" | "rdp" | "vnc");
        let entry = VaultEntry {
            title: fields.title.clone(),
            url: fields.url.clone(),
            tags: fields.tags.clone(),
            custom_fields: fields.custom_fields.clone(),
            ..VaultEntry::default()
        };
        match classify(&entry, None) {
            EntryKind::Sap(_) => Self::Sap,
            EntryKind::Remote(remote) if !remote.source.is_recognised() => Self::Remote,
            _ if is_server => Self::Server,
            EntryKind::Remote(remote) => {
                // Both make websites as well, "Cisco Webex" for one.
                let a_maker = matches!(
                    remote.program,
                    Some(RemoteProgram::Cisco | RemoteProgram::Citrix)
                );
                let texts = [&fields.title, &fields.url];
                let says_vpn = texts.into_iter().chain(&fields.tags).any(|text| {
                    text.split(|sign: char| !sign.is_alphanumeric())
                        .any(|word| ["vpn", "anyconnect"].contains(&&*word.to_lowercase()))
                });
                if a_maker && !says_vpn && UrlKind::of(&fields.url) == UrlKind::Web {
                    Self::Login
                } else {
                    Self::Remote
                }
            }
            EntryKind::Web(_) if is_only_a_note(fields) => Self::Note,
            EntryKind::Web(_) => Self::Login,
        }
    }

    /// The name it has in the settings file.
    pub(crate) fn key(self) -> &'static str {
        match self {
            EditKind::Login => "login",
            EditKind::Note => "note",
            EditKind::Server => "server",
            EditKind::Remote => "remote",
            EditKind::Sap => "sap",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
}

/// `ssh` or `https`, in lower case. Empty without one.
fn scheme(url: &str) -> String {
    let scheme = url.trim().split_once("://").map(|(scheme, _)| scheme);
    scheme.unwrap_or_default().to_ascii_lowercase()
}

fn is_only_a_note(fields: &EntryDraft) -> bool {
    let has = |text: &str| !text.trim().is_empty();
    has(&fields.notes)
        && !has(&fields.username)
        && !has(&fields.password)
        && !has(&fields.url)
        && !has(&fields.otp)
        && fields.custom_fields.is_empty()
}
