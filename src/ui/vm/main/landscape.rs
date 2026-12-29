//! Which SAP systems belong together, from development to production.
//!
//! A pure function over what is known of the systems. Two rules put systems
//! into one line, and both hold inside one folder only:
//!
//! 1. They name the same line in `SAP_LINE`.
//! 2. Without a line of their own: the same client, and system ids that are
//!    equal in the first two characters, such as NHD, NHQ and NHP.
//!
//! A system without `SAP_LINE` joins a named line when the second rule leads
//! to exactly one, so writing the line down at one of three systems does not
//! tear the other two off.
//!
//! The folder is the border because system ids repeat: two customers can both
//! run an NHP 100, and a click on a neighbor must never lead into the other
//! customer's production. A line spread over several folders comes out as
//! several lines. That shows too little, and it must not become a wrong claim:
//! before a role is called missing, [`stops`] looks at the other folders too.

use std::collections::{BTreeMap, HashMap, HashSet};

use gpui::SharedString;

use super::EntryKey;
use crate::app::kinds::{SapRole, Sid};
use crate::domain::ByName;

/// What a system is for, in the order a change travels through them.
///
/// `SapRole`, which entries are read into, knows four of the five. Nothing in
/// an entry says pre-production yet, so no entry has that role today; the
/// line has a place for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SystemRole {
    Sandbox,
    Development,
    Quality,
    PreProduction,
    Production,
}

impl SystemRole {
    /// The roles a line is expected to have. One that is not there is a gap;
    /// a sandbox and a pre-production system are shown when there is one and
    /// not missed when there is none.
    const EXPECTED: [SystemRole; 3] = [Self::Development, Self::Quality, Self::Production];
}

impl From<SapRole> for SystemRole {
    fn from(role: SapRole) -> Self {
        match role {
            SapRole::Sbx => Self::Sandbox,
            SapRole::Dev => Self::Development,
            SapRole::Qas => Self::Quality,
            SapRole::Prd => Self::Production,
        }
    }
}

/// One SAP system, as far as its place in a line goes.
#[derive(Clone, PartialEq, Eq)]
pub struct System {
    pub key: EntryKey,
    /// The folder that holds the entry itself, by its id.
    pub folder: SharedString,
    pub sid: Option<Sid>,
    pub client: Option<SharedString>,
    pub role: Option<SystemRole>,
    /// What `SAP_LINE` says.
    pub line: Option<SharedString>,
}

/// The systems of one line. `None` as a name when no system names it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub name: Option<SharedString>,
    /// Where the systems stand in the list the line was made from, in the
    /// order of the line: by role, then system id, then client.
    pub members: Vec<usize>,
}

/// One column of a line: a role and the systems that have it. A column
/// without systems is a gap, and says so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    /// `None` for the systems whose role nothing tells.
    pub role: Option<SystemRole>,
    pub systems: Vec<EntryKey>,
}

impl Stop {
    pub fn is_gap(&self) -> bool {
        self.systems.is_empty()
    }
}

/// What two systems need in common to be in one line.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Bond {
    /// The line's name, without regard to case.
    Named(ByName, String),
    /// The first two characters of the system id, and the client.
    Alike(String, String),
    /// Nothing to go by. The system is alone.
    Alone(usize),
}

impl Bond {
    fn named(name: String) -> Self {
        Self::Named(ByName::of(&name), name)
    }
}

fn alike(system: &System) -> Option<(String, String)> {
    let sid = system.sid.as_ref()?.as_str();
    // Without a client two systems are not known to have the same one.
    let client = system.client.as_ref()?;
    Some((sid.chars().take(2).collect(), client.to_string()))
}

fn named(system: &System) -> Option<String> {
    system
        .line
        .as_ref()
        .map(|line| line.trim().to_lowercase())
        .filter(|line| !line.is_empty())
}

/// Puts `systems` into lines, every system into exactly one. The lines with a
/// name come first, by name, then the others by system id and client, then
/// the systems nothing ties to a line, in the order they came. Lines of
/// different folders never mix; the folders keep the order they came in.
pub fn lines(systems: &[System]) -> Vec<Line> {
    // The named line the second rule leads to, per folder, and `None` where
    // there are several.
    let mut leads: BTreeMap<(&str, (String, String)), Option<String>> = BTreeMap::new();
    for system in systems {
        if let (Some(name), Some(alike)) = (named(system), alike(system)) {
            let folder = system.folder.as_ref();
            let lead = leads.entry((folder, alike)).or_insert(Some(name.clone()));
            lead.take_if(|only| *only != name);
        }
    }

    // The folders by their place in the order they came in.
    let mut folders: HashMap<&str, usize> = HashMap::new();
    let mut groups: BTreeMap<(usize, Bond), Vec<usize>> = BTreeMap::new();
    for (at, system) in systems.iter().enumerate() {
        let folder = system.folder.as_ref();
        let next = folders.len();
        let place = *folders.entry(folder).or_insert(next);
        let bond = match (named(system), alike(system)) {
            (Some(name), _) => Bond::named(name),
            (None, Some(alike)) => match leads.get(&(folder, alike.clone())) {
                Some(Some(only)) => Bond::named(only.clone()),
                _ => Bond::Alike(alike.0, alike.1),
            },
            (None, None) => Bond::Alone(at),
        };
        groups.entry((place, bond)).or_default().push(at);
    }

    groups
        .into_values()
        .map(|mut members| {
            members.sort_by_cached_key(|at| place_in_line(&systems[*at]));
            Line {
                name: members.iter().find_map(|at| {
                    let line = systems[*at].line.as_ref()?.trim();
                    (!line.is_empty()).then(|| SharedString::from(line.to_string()))
                }),
                members,
            }
        })
        .collect()
}

/// By role, a system without one last; then by system id; then by client.
/// Client 000 comes after the others: it is there for the system itself, and
/// nobody who looks for a system means it.
fn place_in_line(system: &System) -> (bool, Option<SystemRole>, String, bool, SharedString) {
    let sid = system
        .sid
        .as_ref()
        .map(|sid| sid.as_str().to_string())
        .unwrap_or_default();
    let client = system.client.clone().unwrap_or_default();
    (
        system.role.is_none(),
        system.role,
        sid,
        client == "000",
        client,
    )
}

/// The columns of the line `line` of `systems`, or none when the system is
/// alone in it, once or for several users: nothing belongs together then, and
/// three gaps around it would be noise.
///
/// A gap is a claim, "there is no quality system", so it is made only when
/// the role of every system in the line is known: an unknown one may be the
/// quality system. And it is made only when none of `near` may be it, which
/// are the systems of the same customer in whatever folder. Otherwise the
/// role has no column at all.
pub fn stops(line: &Line, systems: &[System], near: &[System]) -> Vec<Stop> {
    if line.members.len() < 2 {
        return Vec::new();
    }
    let members = || line.members.iter().map(|at| &systems[*at]);
    let first = &systems[line.members[0]];
    let one_system = members().all(|system| (&system.sid, system.role) == (&first.sid, first.role));
    if one_system && first.sid.is_some() {
        return Vec::new();
    }
    let all_known = members().all(|system| system.role.is_some());
    let mut stops: Vec<Stop> = Vec::new();
    for system in members() {
        match stops.last_mut() {
            Some(stop) if stop.role == system.role => stop.systems.push(system.key.clone()),
            _ => stops.push(Stop {
                role: system.role,
                systems: vec![system.key.clone()],
            }),
        }
    }
    if all_known {
        let known = Known::of(members());
        for role in SystemRole::EXPECTED {
            let there = stops.iter().any(|stop| stop.role == Some(role));
            let may_be_there = || near.iter().any(|other| known.may_have(other, role));
            if !there && !may_be_there() {
                stops.push(Stop {
                    role: Some(role),
                    systems: Vec::new(),
                });
            }
        }
        stops.sort_by_key(|stop| stop.role);
    }
    stops
}

/// What the systems of a line say about it, to ask whether another one may
/// belong to it.
struct Known {
    /// How the system ids begin, and `None` for a system without one.
    starts: HashSet<Option<String>>,
    names: HashSet<String>,
}

impl Known {
    fn of<'a>(members: impl Iterator<Item = &'a System>) -> Self {
        let mut known = Self {
            starts: HashSet::new(),
            names: HashSet::new(),
        };
        for system in members {
            known.starts.insert(start(system));
            known.names.extend(named(system));
        }
        known
    }

    /// Whether `other` may be the system of `role` in the line. The rules
    /// that put systems into one line are strict, so that nobody lands in the
    /// wrong system. This one is wide: the first two characters of the system
    /// id or the name of the line are enough, whatever the client, and what
    /// an entry does not say speaks for it.
    fn may_have(&self, other: &System, role: SystemRole) -> bool {
        if other.role.is_some_and(|other| other != role) {
            return false;
        }
        let start = start(other);
        start.is_none()
            || self.starts.contains(&None)
            || self.starts.contains(&start)
            || named(other).is_some_and(|name| self.names.contains(&name))
    }
}

/// The first two characters of the system id.
fn start(system: &System) -> Option<String> {
    let sid = system.sid.as_ref()?.as_str();
    Some(sid.chars().take(2).collect())
}

impl std::fmt::Debug for System {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("System")
            .field("key", &self.key)
            .field("sid", &self.sid)
            .field("client", &self.client)
            .field("role", &self.role)
            .field("has_line", &self.line.is_some())
            .finish()
    }
}

impl std::fmt::Debug for Line {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Line")
            .field("has_name", &self.name.is_some())
            .field("members", &self.members)
            .finish()
    }
}
