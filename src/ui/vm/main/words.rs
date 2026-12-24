//! The words for kinds and roles, in one place for list, entry and
//! VoiceOver.

use gpui::SharedString;

use super::index::ListKind;
use super::landscape::SystemRole;
use crate::app::kinds::SapRole;
use crate::tr;

/// The kind of an entry: "SAP system", "Login" for one with a website, "Note"
/// for one that is text and nothing else. `None` where it is not certain, and
/// then neither the page nor the row claims one.
pub(super) fn kind(kind: ListKind) -> Option<SharedString> {
    Some(match kind {
        ListKind::Remote => tr!("glossary.type.remote_access"),
        ListKind::Sap => tr!("glossary.type.sap_system"),
        ListKind::Web => tr!("glossary.type.web_login"),
        ListKind::Server => tr!("glossary.type.server"),
        ListKind::Wifi => tr!("glossary.type.wifi"),
        ListKind::Card => tr!("glossary.type.card"),
        ListKind::Password => tr!("main.kind.password"),
        ListKind::Note => tr!("glossary.type.secure_note"),
        ListKind::Other => return None,
    })
}

/// The kind where a list is narrowed to it: "SAP".
pub(super) fn kind_choice(kind: ListKind) -> SharedString {
    match kind {
        ListKind::Remote => tr!("glossary.type.remote_access"),
        ListKind::Sap => tr!("main.kind.sap"),
        ListKind::Web => tr!("main.kind.web"),
        ListKind::Server => tr!("main.group.servers"),
        ListKind::Wifi => tr!("glossary.type.wifi"),
        ListKind::Card => tr!("main.group.cards"),
        ListKind::Password => tr!("main.group.passwords"),
        ListKind::Note => tr!("main.group.notes"),
        ListKind::Other => tr!("main.group.rest"),
    }
}

/// A role in a list and in a system line: "Production".
pub(super) fn role(role: SystemRole) -> SharedString {
    match role {
        SystemRole::Sandbox => tr!("glossary.role_in_a_list.sandbox"),
        SystemRole::Development => tr!("glossary.role_in_a_list.development"),
        SystemRole::Quality => tr!("glossary.role_in_a_list.quality"),
        SystemRole::PreProduction => tr!("main.role.pre_production"),
        SystemRole::Production => tr!("glossary.role_in_a_list.production"),
    }
}

/// The same for a role as an entry has it.
pub fn role_word(of: SapRole) -> SharedString {
    role(of.into())
}

/// A role as the kind of the system: "Production system".
pub(super) fn system(role: SystemRole) -> SharedString {
    match role {
        SystemRole::Sandbox => tr!("glossary.role.sandbox_system"),
        SystemRole::Development => tr!("glossary.role.development_system"),
        SystemRole::Quality => tr!("glossary.role.quality_system"),
        // The glossary has no word of its own for it.
        SystemRole::PreProduction => tr!("main.role.pre_production"),
        SystemRole::Production => tr!("glossary.role.production_system"),
    }
}
