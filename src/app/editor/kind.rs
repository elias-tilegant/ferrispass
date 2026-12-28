//! The kinds of entries the editor tells apart.

use crate::app::kinds::{CARD_ICON, EntryKind, WIFI_ICON, classify, is_note};
use crate::domain::VaultEntry;
use crate::keepass::EntryDraft;
use crate::keepass::packed::packed_choice;

#[cfg(test)]
mod tests;

/// What an entry is while it is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EditKind {
    Login,
    Note,
    Wifi,
    Card,
    Server,
    Remote,
    Sap,
}

packed_choice!(EditKind {
    Login,
    Note,
    Wifi,
    Card,
    Server,
    Remote,
    Sap
});

impl EditKind {
    pub const ALL: [EditKind; 7] = [
        EditKind::Login,
        EditKind::Note,
        EditKind::Wifi,
        EditKind::Card,
        EditKind::Server,
        EditKind::Remote,
        EditKind::Sap,
    ];

    /// What an entry is by what it holds. A file has no place that says it, so
    /// it is worked out each time, by the rules in [`crate::app::kinds`].
    pub fn of(fields: &EntryDraft) -> Self {
        let entry = as_shown(fields);
        match classify(&entry, None) {
            EntryKind::Sap(_) => Self::Sap,
            EntryKind::Remote(_) => Self::Remote,
            EntryKind::Server(_) => Self::Server,
            EntryKind::Wifi(_) => Self::Wifi,
            EntryKind::Card(_) => Self::Card,
            EntryKind::Web(_) if is_note(&entry) => Self::Note,
            EntryKind::Web(_) => Self::Login,
        }
    }

    /// The icon a new entry of this kind gets, by its number. Other programs
    /// show it, and it tells a card that has nothing but a number.
    pub(super) fn standard_icon(self) -> Option<usize> {
        match self {
            Self::Wifi => Some(WIFI_ICON),
            Self::Card => Some(CARD_ICON),
            Self::Login | Self::Note | Self::Server | Self::Remote | Self::Sap => None,
        }
    }
}

/// The entry as [`classify`] looks at it. Neither the password nor the
/// one-time key goes along, only that there is one.
pub(super) fn as_shown(fields: &EntryDraft) -> VaultEntry {
    VaultEntry {
        title: fields.title.clone(),
        username: fields.username.clone(),
        url: fields.url.clone(),
        notes: fields.notes.clone(),
        tags: fields.tags.clone(),
        has_password: !fields.password.is_empty(),
        has_otp: !fields.otp.trim().is_empty(),
        custom_fields: fields.custom_fields.clone(),
        has_files: !fields.files.is_empty(),
        standard_icon: fields.standard_icon,
        ..VaultEntry::default()
    }
}
