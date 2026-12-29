//! Which fields the editor shows, in which order and under which names.
//!
//! Each kind has a line in one table. A value the kind has no field for is
//! shown as well, under the name it had: changing the kind moves nothing and
//! loses nothing.

use url::Url;

use super::address::{ServerAddress, split_scheme};
use super::{EditKind, EditSession, FormField};
use crate::app::kinds::{
    EntryKind, KEY_CVV, KEY_HOLDER, KEY_LINE, KEY_NUMBER, KEY_PIN, KEY_REMOTE_CLIENT, KEY_ROLE,
    KEY_SID, KEY_SSID, RemoteProgram, SapRole, classify, is_secret,
};
use crate::domain::{CustomField, can_be_read};
use crate::keepass::{EntryDraft, EntryField};
use crate::launch::sap::{KEY_CLIENT, KEY_HOST, KEY_INSTANCE};
use crate::tr;

#[cfg(test)]
mod tests;

/// A field some kind has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Website,
    Address,
    ConnectWith,
    Port,
    App,
    Portal,
    User,
    Password,
    Sid,
    Client,
    SystemNumber,
    Role,
    SystemLine,
    Server,
    Network,
    CardNumber,
    /// The last month a card is valid in.
    ValidMonth,
    SecurityCode,
    Pin,
    Holder,
    Notes,
    /// The notes of an entry that has nothing else.
    Note,
}

/// Something that is not there until somebody wants it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Addition {
    OneTimeCode,
    ValidUntil,
    Tags,
    /// A field the person gives a name.
    OwnField,
    File,
}

/// One kind: its name in the settings, its lines of fields, and what can be
/// added to it. The last line always holds the notes.
pub(super) struct KindRow {
    pub kind: EditKind,
    pub key: &'static str,
    pub lines: &'static [&'static [Place]],
    pub additions: &'static [Addition],
}

const EVERYTHING: &[Addition] = &[
    Addition::OneTimeCode,
    Addition::ValidUntil,
    Addition::Tags,
    Addition::OwnField,
    Addition::File,
];

/// A new kind needs its line here, and in [`crate::app::kinds`] what tells it
/// from the others. For everything else about it the compiler asks.
pub(super) const KINDS: [KindRow; 7] = [
    KindRow {
        kind: EditKind::Login,
        key: "login",
        lines: &[
            &[Place::Website],
            &[Place::User],
            &[Place::Password],
            &[Place::Notes],
        ],
        additions: EVERYTHING,
    },
    KindRow {
        kind: EditKind::Note,
        key: "note",
        lines: &[&[Place::Note]],
        additions: &[Addition::Tags, Addition::OwnField, Addition::File],
    },
    KindRow {
        kind: EditKind::Wifi,
        key: "wifi",
        lines: &[&[Place::Network], &[Place::Password], &[Place::Notes]],
        additions: &[
            Addition::ValidUntil,
            Addition::Tags,
            Addition::OwnField,
            Addition::File,
        ],
    },
    KindRow {
        kind: EditKind::Card,
        key: "card",
        lines: &[
            &[Place::CardNumber],
            &[Place::ValidMonth, Place::SecurityCode],
            &[Place::Pin],
            &[Place::Holder],
            &[Place::Notes],
        ],
        additions: &[Addition::Tags, Addition::OwnField, Addition::File],
    },
    KindRow {
        kind: EditKind::Server,
        key: "server",
        lines: &[
            &[Place::Address],
            &[Place::ConnectWith, Place::Port],
            &[Place::User],
            &[Place::Password],
            &[Place::Notes],
        ],
        additions: EVERYTHING,
    },
    KindRow {
        kind: EditKind::Remote,
        key: "remote",
        lines: &[
            &[Place::App, Place::Portal],
            &[Place::User],
            &[Place::Password],
            &[Place::Notes],
        ],
        additions: EVERYTHING,
    },
    KindRow {
        kind: EditKind::Sap,
        key: "sap",
        lines: &[
            &[Place::Sid, Place::Client, Place::SystemNumber],
            &[Place::User],
            &[Place::Password],
            &[Place::Role, Place::SystemLine],
            &[Place::Server],
            &[Place::Notes],
        ],
        additions: EVERYTHING,
    },
];

/// The apps for remote access to choose from. Another one can be typed.
pub const REMOTE_APPS: [&str; 5] = [
    "GlobalProtect",
    "Cisco",
    "FortiClient",
    "Citrix",
    "Workspot",
];

/// One field as the editor shows it.
#[derive(Clone, PartialEq, Eq)]
pub struct Slot {
    pub field: FormField,
    /// What stands in front of it. For an own field the name it has, which is
    /// empty until somebody types one.
    pub label: String,
    /// The row in `fields().custom_fields`, for an own field. Its name can be
    /// changed.
    pub own: Option<usize>,
    /// Whether it has a button that takes it away. A field of the kind has
    /// none.
    pub removable: bool,
}

/// The name of an own field is the person's own text, so it is not printed.
impl std::fmt::Debug for Slot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Slot")
            .field("field", &self.field)
            .field("own", &self.own)
            .field("removable", &self.removable)
            .finish_non_exhaustive()
    }
}

impl Place {
    /// What of the entry it holds.
    fn stored(self) -> EntryField {
        let extra = |key: &str| EntryField::Extra(key.to_string());
        match self {
            Self::Website | Self::Address | Self::ConnectWith | Self::Port | Self::Portal => {
                EntryField::Url
            }
            Self::App => extra(KEY_REMOTE_CLIENT),
            Self::User => EntryField::Username,
            Self::Password => EntryField::Password,
            Self::Sid => extra(KEY_SID),
            Self::Client => extra(KEY_CLIENT),
            Self::SystemNumber => extra(KEY_INSTANCE),
            Self::Role => extra(KEY_ROLE),
            Self::SystemLine => extra(KEY_LINE),
            Self::Server => extra(KEY_HOST),
            Self::Network => extra(KEY_SSID),
            Self::CardNumber => extra(KEY_NUMBER),
            Self::ValidMonth => EntryField::Expires,
            Self::SecurityCode => extra(KEY_CVV),
            Self::Pin => extra(KEY_PIN),
            Self::Holder => extra(KEY_HOLDER),
            Self::Notes | Self::Note => EntryField::Notes,
        }
    }

    /// Whether its field has a name anybody may give one. A login can have an
    /// own field "PIN", and that has nothing to do with a card.
    fn is_a_common_word(self) -> bool {
        matches!(
            self,
            Self::CardNumber | Self::SecurityCode | Self::Pin | Self::Holder
        )
    }

    fn field(self) -> FormField {
        match self {
            Self::Address => FormField::Address,
            Self::ConnectWith => FormField::ConnectWith,
            Self::Port => FormField::Port,
            place => place.stored().into(),
        }
    }

    fn label(self) -> String {
        match self {
            Self::Website => tr!("editor.label.website"),
            Self::Address => tr!("editor.label.address"),
            Self::ConnectWith => tr!("editor.label.connect_with"),
            Self::Port => tr!("editor.label.port"),
            Self::App => tr!("editor.label.app"),
            Self::Portal => tr!("editor.label.portal"),
            Self::User => tr!("editor.label.user"),
            Self::Password => tr!("editor.label.password"),
            Self::Sid => tr!("editor.label.sid"),
            Self::Client => tr!("glossary.sap_client"),
            Self::SystemNumber => tr!("glossary.system_number"),
            Self::Role => tr!("editor.label.role"),
            Self::SystemLine => tr!("editor.label.system_line"),
            Self::Server => tr!("editor.label.server"),
            Self::Network => tr!("editor.label.network"),
            Self::CardNumber => tr!("editor.label.card_number"),
            Self::ValidMonth => tr!("editor.label.valid_until"),
            Self::SecurityCode => tr!("editor.label.security_code"),
            Self::Pin => tr!("editor.label.pin"),
            Self::Holder => tr!("editor.label.holder"),
            Self::Notes => tr!("editor.label.notes"),
            Self::Note => tr!("editor.label.note"),
        }
        .to_string()
    }
}

impl Addition {
    /// The word in the line "Add". It names what somebody gets.
    pub fn label(self) -> String {
        match self {
            Self::OneTimeCode => tr!("glossary.one_time_code").to_string(),
            _ => self.field_label(),
        }
    }

    /// The name of the field it brings, for what goes into it. What an entry
    /// has of one-time codes is their key, and six digits typed into a field
    /// called "One-time code" would be the wrong thing.
    pub fn field_label(self) -> String {
        match self {
            Self::OneTimeCode => tr!("editor.label.key_for_codes"),
            Self::ValidUntil => tr!("editor.label.valid_until"),
            Self::Tags => tr!("editor.label.tags"),
            Self::OwnField => tr!("editor.label.own_field"),
            Self::File => tr!("editor.label.file"),
        }
        .to_string()
    }

    /// `None` for what an entry can have more than one of.
    fn field(self) -> Option<FormField> {
        match self {
            Self::OneTimeCode => Some(EntryField::OneTimeCode.into()),
            Self::ValidUntil => Some(EntryField::Expires.into()),
            Self::Tags => Some(FormField::Tags),
            Self::OwnField | Self::File => None,
        }
    }
}

fn row_of(kind: EditKind) -> &'static KindRow {
    let row = KINDS.iter().find(|row| row.kind == kind);
    row.unwrap_or(&KINDS[0])
}

fn places(kind: EditKind) -> impl Iterator<Item = Place> {
    row_of(kind).lines.iter().copied().flatten().copied()
}

impl EditKind {
    /// The name it has in the settings file.
    pub fn key(self) -> &'static str {
        row_of(self).key
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let row = KINDS.iter().find(|row| row.key == key)?;
        Some(row.kind)
    }

    pub fn label(self) -> String {
        match self {
            Self::Login => tr!("glossary.type.web_login"),
            Self::Note => tr!("editor.label.note"),
            Self::Wifi => tr!("glossary.type.wifi"),
            Self::Card => tr!("glossary.type.card"),
            Self::Server => tr!("glossary.type.server"),
            Self::Remote => tr!("glossary.type.remote_access"),
            Self::Sap => tr!("glossary.type.sap_system"),
        }
        .to_string()
    }
}

impl EditSession {
    /// The fields to show, line by line: those of the kind, then the values it
    /// has no field for, then what was added, and the notes last. In a note
    /// the notes come first.
    pub fn lines(&self) -> Vec<Vec<Slot>> {
        let of_the_kind = row_of(self.kind()).lines.iter().map(|line| {
            let slot = |place: &Place| Slot {
                field: place.field(),
                label: place.label(),
                own: None,
                removable: false,
            };
            line.iter().map(slot).collect()
        });
        let mut lines: Vec<Vec<Slot>> = of_the_kind.collect();
        let mut more = self.left_over();
        let own_fields = self.own_fields(&more);
        more.extend(self.added());
        more.extend(own_fields);
        more.extend(self.files().iter().map(|file| Slot {
            field: FormField::File(file.name().to_string()),
            label: Addition::File.label(),
            own: None,
            removable: true,
        }));
        let at = lines.len().saturating_sub(1).max(1);
        lines.splice(at..at, more.into_iter().map(|slot| vec![slot]));
        lines
    }

    /// What the line "Add" still offers.
    pub fn additions(&self) -> Vec<Addition> {
        let is_there = |addition: &Addition| {
            let field = addition.field();
            field.is_some_and(|field| self.is_shown(&field))
        };
        let offered = row_of(self.kind()).additions.iter().copied();
        offered.filter(|addition| !is_there(addition)).collect()
    }

    /// Shows the field so that somebody can fill it. An own field is the last
    /// row then. A file has to be chosen first, so for that nothing happens
    /// here, see [`Self::add_file`].
    pub fn add(&mut self, addition: Addition) {
        if addition == Addition::OwnField {
            self.add_extra(CustomField {
                key: String::new(),
                value: String::new(),
                protected: false,
            });
        } else if let Some(field) = addition.field() {
            self.opened.push(field);
        }
    }

    /// Takes a field away together with its value.
    pub fn remove(&mut self, slot: &Slot) {
        self.opened.retain(|opened| *opened != slot.field);
        match (&slot.field, slot.own) {
            (_, Some(row)) => self.remove_extra(row),
            (FormField::Entry(EntryField::Expires), _) => self.set_valid_until(None),
            (FormField::File(name), _) => self.remove_file(name),
            (field, _) => self.set_text(field, ""),
        }
    }

    /// The places of every kind: those of this one, then those of the kinds
    /// that were shown here before, the last one first, and those of the kind
    /// its address belongs to. The other kinds have only the places nobody
    /// else has a field for.
    fn known_places(&self) -> impl Iterator<Item = Place> {
        let is_server = ServerAddress::of(&self.fields().url).program.is_some();
        let by_its_address = if is_server {
            EditKind::Server
        } else {
            EditKind::Login
        };
        let before = self.kinds_before.iter().rev().copied();
        let kinds = [self.kind()].into_iter().chain(before);
        let others = EditKind::ALL.into_iter().flat_map(places);
        kinds
            .chain([by_its_address])
            .flat_map(places)
            .chain(others.filter(|place| !place.is_a_common_word()))
    }

    /// Whether some kind has a place for this field. The others are fields
    /// somebody gave a name.
    pub(super) fn is_of_a_kind(&self, field: &EntryField) -> bool {
        self.known_places().any(|place| place.stored() == *field)
    }

    /// Values of fields that only other kinds have. Each keeps the name it was
    /// last shown under. One that was never shown here goes by what it is.
    fn left_over(&self) -> Vec<Slot> {
        let mut seen: Vec<EntryField> = places(self.kind()).map(Place::stored).collect();
        let mut slots = Vec::new();
        for place in self.known_places() {
            let field = place.stored();
            // The date has a place of its own among what can be added.
            if seen.contains(&field) || field == EntryField::Expires {
                continue;
            }
            // While somebody types the name of an own field it can be this one
            // for a moment. Its row must not change under their hands.
            if !self.text(&field).is_empty() && !self.is_named_here(&field) {
                slots.push(Slot {
                    field: field.clone().into(),
                    label: place.label(),
                    own: None,
                    removable: true,
                });
            }
            seen.push(field);
        }
        slots
    }

    fn added(&self) -> Vec<Slot> {
        let has_a_place = |field: &FormField| {
            let mut places = places(self.kind());
            places.any(|place| *field == place.stored().into())
        };
        let slot = |addition: Addition| {
            let field = addition.field().filter(|field| self.is_shown(field))?;
            if has_a_place(&field) {
                return None;
            }
            Some(Slot {
                field,
                label: addition.field_label(),
                own: None,
                removable: true,
            })
        };
        EVERYTHING.iter().copied().filter_map(slot).collect()
    }

    /// The fields somebody gave a name: every row that is not shown as
    /// something else. A second row of one name is among them, or nobody could
    /// see why saving refuses it.
    ///
    /// One row is not shown at all: that of another kind's field without a
    /// value. The quick button of the old editor leaves those behind.
    fn own_fields(&self, left_over: &[Slot]) -> Vec<Slot> {
        let of_the_kind = places(self.kind()).map(|place| place.stored().into());
        let left_over = left_over.iter().map(|slot| slot.field.clone());
        let mut shown: Vec<FormField> = of_the_kind.chain(left_over).collect();
        let rows = &self.fields().custom_fields;
        let mut slots = Vec::new();
        for (row, extra) in rows.iter().enumerate() {
            let name = self.name_of(extra);
            let field = EntryField::Extra(name.to_string());
            if !self.is_row_named_here(row) {
                let at = shown.iter().position(|shown| *shown == (&field).into());
                if let Some(at) = at {
                    shown.remove(at);
                    continue;
                }
                let is_only = rows.iter().filter(|it| self.name_of(it) == name).count() == 1;
                if is_only && extra.value.is_empty() && self.is_of_a_kind(&field) {
                    continue;
                }
            }
            slots.push(Slot {
                field: field.into(),
                label: extra.key.clone(),
                own: Some(row),
                removable: true,
            });
        }
        slots
    }

    /// Whether the field shows dots until somebody wants to see the text. The
    /// number of a card does not, although it is a protected one: it gets
    /// compared with the card in somebody's hand.
    pub fn shows_dots(&self, field: &FormField) -> bool {
        let FormField::Entry(field) = field else {
            return false;
        };
        if *field == Place::CardNumber.stored() && self.has_a_place_for(field) {
            return false;
        }
        self.is_always_dots(field) || self.value(field).is_some_and(|value| value.protected)
    }

    /// Whether the field shows dots although the file may have it open.
    pub(super) fn is_always_dots(&self, field: &EntryField) -> bool {
        let is_secret = matches!(field, EntryField::Extra(key) if is_secret(key));
        is_secret && *field != Place::CardNumber.stored() && self.has_a_place_for(field)
    }

    /// Whether the kind that is shown has this field.
    fn has_a_place_for(&self, field: &EntryField) -> bool {
        places(self.kind()).any(|place| place.stored() == *field)
    }

    fn is_shown(&self, field: &FormField) -> bool {
        let has_value = match field {
            FormField::Entry(EntryField::Expires) => self.fields().expires.is_some(),
            field => !self.text(field).is_empty(),
        };
        has_value || self.opened.contains(field)
    }

    /// What stands in gray in a field that is empty, because the rest of the
    /// form already says it. Only a name is saved from here: a list needs one,
    /// and everything else is worked out again wherever it is shown.
    pub fn proposed(&self, field: &FormField) -> Option<String> {
        if can_be_read(&self.text(field)) {
            return None;
        }
        match (self.kind(), field) {
            // One that has none is not given one along the way.
            (_, FormField::Entry(EntryField::Title)) if self.has_no_name() => None,
            (_, FormField::Entry(EntryField::Title)) => self.proposed_name(),
            (EditKind::Server, FormField::Port) => {
                Some(self.connect_with().usual_port().to_string())
            }
            (EditKind::Remote, FormField::Entry(EntryField::Extra(key)))
                if key == KEY_REMOTE_CLIENT =>
            {
                let EntryKind::Remote(remote) = self.read_as("remote") else {
                    return None;
                };
                let name = match remote.program? {
                    RemoteProgram::GlobalProtect => "GlobalProtect",
                    RemoteProgram::Cisco => "Cisco",
                    RemoteProgram::Forti => "FortiClient",
                    RemoteProgram::Citrix => "Citrix",
                    RemoteProgram::Workspot => "Workspot",
                    RemoteProgram::Other(_) => return None,
                };
                Some(name.to_string())
            }
            (EditKind::Sap, FormField::Entry(EntryField::Extra(key))) => {
                let EntryKind::Sap(system) = self.read_as("sap") else {
                    return None;
                };
                match key.as_str() {
                    KEY_SID => system.sid.map(|sid| sid.as_str().to_string()),
                    KEY_CLIENT => system.client,
                    KEY_ROLE => system.role.map(|role| {
                        let name = match role {
                            SapRole::Dev => "DEV",
                            SapRole::Qas => "QAS",
                            SapRole::Prd => "PRD",
                            SapRole::Sbx => "SBX",
                        };
                        name.to_string()
                    }),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn read_as(&self, kind: &str) -> EntryKind {
        read_as(&self.under_their_names(), kind)
    }

    fn proposed_name(&self) -> Option<String> {
        let fields = self.fields();
        match self.kind() {
            EditKind::Login | EditKind::Remote => site_name(&fields.url),
            EditKind::Server => server_name(&fields.url),
            EditKind::Sap => system_name(&self.under_their_names()),
            EditKind::Wifi => {
                let network = self.text(EntryField::Extra(KEY_SSID.to_string()));
                let network = network.trim();
                (!network.is_empty()).then(|| network.to_string())
            }
            EditKind::Note | EditKind::Card => None,
        }
    }
}

fn read_as(fields: &EntryDraft, kind: &str) -> EntryKind {
    classify(&super::kind::as_shown(fields), Some(kind))
}

/// "MEP 200", from the SID and the client.
pub(super) fn system_name(fields: &EntryDraft) -> Option<String> {
    let EntryKind::Sap(system) = read_as(fields, "sap") else {
        return None;
    };
    let sid = system.sid?;
    let sid = sid.as_str();
    Some(match system.client {
        Some(client) => format!("{sid} {client}"),
        None => sid.to_string(),
    })
}

/// "mw-db02" for `ssh://root@mw-db02.north.example:22`.
pub(super) fn server_name(url: &str) -> Option<String> {
    let host = host_as_typed(url)?;
    let is_number = host.parse::<std::net::IpAddr>().is_ok();
    let name = if is_number {
        host
    } else {
        host.split('.').next()?
    };
    Some(name.to_string())
}

/// The host in an address, spelled as somebody typed it: the parser would
/// write `müller.example` as `xn--mller-kva.example`.
pub(super) fn host_as_typed(url: &str) -> Option<&str> {
    let url = url.trim();
    let rest = split_scheme(url).map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '\\', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    Url::parse(&format!("https://{host}")).ok()?;
    let host = match host.strip_prefix('[') {
        Some(ipv6) => ipv6.split(']').next()?,
        None => host.split(':').next()?,
    };
    let host = host.trim_matches('.');
    (!host.is_empty()).then_some(host)
}

/// "Stadtwerke" for `https://kundenportal.stadtwerke.example/login`.
fn site_name(url: &str) -> Option<String> {
    /// What many countries put in front of their own ending, as in `co.uk`.
    const BEFORE_THE_COUNTRY: [&str; 9] =
        ["ac", "co", "com", "edu", "gov", "gv", "net", "or", "org"];
    let host = host_as_typed(url)?;
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Some(host.to_string());
    }
    let parts: Vec<&str> = host.split('.').collect();
    let is_before_it = |part: &str| {
        let mut known = BEFORE_THE_COUNTRY.iter();
        known.any(|it| it.eq_ignore_ascii_case(part))
    };
    let name = match parts.as_slice() {
        [.., name, second, country]
            if country.len() == 2 && is_before_it(second) && !name.eq_ignore_ascii_case("www") =>
        {
            name
        }
        [.., name, _] => name,
        [name] => name,
        [] => return None,
    };
    let mut signs = name.chars();
    let first = signs.next()?;
    Some(first.to_uppercase().chain(signs).collect())
}
