//! The address of a server, taken apart into the three fields the editor
//! shows. The file has one text for them, `ssh://db02.example:22`.

use std::fmt;
use std::net::Ipv6Addr;

#[cfg(test)]
mod tests;

/// What connects to a server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerProgram {
    #[default]
    Ssh,
    Rdp,
    Vnc,
}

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
    pub(super) fn named(name: &str) -> Option<Self> {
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

/// No `Debug` with content: a password can stand in an address.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct ServerAddress {
    /// `None` while neither the address nor a person says it.
    pub program: Option<ServerProgram>,
    pub address: String,
    pub port: String,
}

impl fmt::Debug for ServerAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ServerAddress")
            .finish_non_exhaustive()
    }
}

impl ServerAddress {
    /// An address for something else, `https://` for one, stays in one piece.
    pub fn of(url: &str) -> Self {
        let url = url.trim();
        let (program, rest) = match url.split_once("://") {
            Some((scheme, rest)) => match ServerProgram::named(scheme) {
                Some(program) => (Some(program), rest),
                None => {
                    return Self {
                        address: url.to_string(),
                        ..Self::default()
                    };
                }
            },
            None => (None, url),
        };
        let (host, path) = before_the_path(rest);
        let (host, port) = match host.rsplit_once(':') {
            Some((host, port)) if is_port(port) && !ends_within_ipv6(host) => (host, port),
            _ => (host, ""),
        };
        Self {
            program,
            address: format!("{host}{path}"),
            port: port.to_string(),
        }
    }

    /// The text for the file. `usual` is written where nobody chose a program.
    /// What was typed into the address itself, a port for one, goes first.
    /// Without an address there is nothing to connect to and nothing to write.
    pub fn url(&self, usual: Option<ServerProgram>) -> String {
        let typed = Self::of(&self.address);
        if typed.address.is_empty() || typed.is_for_something_else() {
            return typed.address;
        }
        let (host, path) = before_the_path(&typed.address);
        let mut url = String::new();
        if let Some(program) = typed.program.or(self.program).or(usual) {
            url += &program.name().to_ascii_lowercase();
            url += "://";
        }
        if host.parse::<Ipv6Addr>().is_ok() {
            url += &format!("[{host}]");
        } else {
            url += host;
        }
        let port = if typed.port.is_empty() {
            self.port.trim()
        } else {
            &typed.port
        };
        if !port.is_empty() {
            url += ":";
            url += port;
        }
        url + path
    }

    /// Whoever chooses a program for `https://db02.example` wants to connect
    /// to that host with it.
    pub fn choose(&mut self, program: ServerProgram) {
        self.program = Some(program);
        if let Some((_, rest)) = self.address.split_once("://") {
            self.address = rest.to_string();
        }
    }

    fn is_for_something_else(&self) -> bool {
        self.address.contains("://")
    }
}

fn before_the_path(rest: &str) -> (&str, &str) {
    rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()))
}

fn is_port(text: &str) -> bool {
    (1..=5).contains(&text.len()) && text.bytes().all(|sign| sign.is_ascii_digit())
}

/// `::1` ends with a colon and a number, which is no port.
fn ends_within_ipv6(host: &str) -> bool {
    let host = host.rsplit('@').next().unwrap_or(host);
    host.contains(':') && !host.ends_with(']')
}
