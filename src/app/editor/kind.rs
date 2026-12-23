//! The kinds of entries the editor tells apart.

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
