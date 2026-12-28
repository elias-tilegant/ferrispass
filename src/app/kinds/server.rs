//! Servers somebody signs in to with a terminal or over a remote desktop.

use super::Source;
use crate::domain::start_of;
use crate::keepass::packed::packed_choice;

/// What connects to a server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerProgram {
    #[default]
    Ssh,
    Rdp,
    Vnc,
}

packed_choice!(ServerProgram { Ssh, Rdp, Vnc });

impl ServerProgram {
    pub const ALL: [ServerProgram; 3] = [Self::Ssh, Self::Rdp, Self::Vnc];

    /// The same in every language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ssh => "SSH",
            Self::Rdp => "RDP",
            Self::Vnc => "VNC",
        }
    }

    /// Reads the name or the scheme of an address, in any case.
    pub fn named(name: &str) -> Option<Self> {
        let is_named = |program: &Self| program.name().eq_ignore_ascii_case(name);
        Self::ALL.into_iter().find(is_named)
    }

    /// The port it takes when the address has none.
    pub fn usual_port(self) -> &'static str {
        match self {
            Self::Ssh => "22",
            Self::Rdp => "3389",
            Self::Vnc => "5900",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub program: ServerProgram,
    pub source: Source,
}

impl Server {
    /// A server has an address that says how to connect to it, such as
    /// `ssh://db02.example`. No browser goes there.
    pub(super) fn at(url: &str) -> Option<Self> {
        let (scheme, _) = start_of(url).trim().split_once("://")?;
        Some(Self {
            program: ServerProgram::named(scheme)?,
            source: Source::Heuristic,
        })
    }
}
