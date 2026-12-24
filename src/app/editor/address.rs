//! The address of a server, taken apart into the three fields the editor
//! shows. The file has one text for them, `ssh://db02.example:22`.

use std::fmt;
use std::net::Ipv6Addr;

use zeroize::Zeroizing;

use super::FormField;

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

/// The three fields. While somebody types an address it can say more than the
/// host, so what the fields mean together is [`Self::parts`].
///
/// No `Debug` with content, and wiped: a password can stand in an address.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct ServerAddress {
    /// `None` while neither the address nor a person says it.
    pub program: Option<ServerProgram>,
    pub address: Zeroizing<String>,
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
        let (program, rest) = match split_scheme(url) {
            Some((scheme, rest)) => match ServerProgram::named(scheme) {
                Some(program) => (Some(program), rest),
                None => {
                    return Self {
                        address: Zeroizing::new(url.to_string()),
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
            address: Zeroizing::new([host, path].concat()),
            port: port.to_string(),
        }
    }

    /// What the fields say together. What was typed into the address itself, a
    /// port for one, goes first. An address for something else has neither a
    /// program nor a port.
    pub fn parts(&self) -> Self {
        let typed = Self::of(&self.address);
        if typed.is_for_something_else() {
            return typed;
        }
        let port = if typed.port.is_empty() {
            self.port.trim().to_string()
        } else {
            typed.port
        };
        Self {
            program: typed.program.or(self.program),
            address: typed.address,
            port,
        }
    }

    /// Puts what was typed into the address where it belongs, before one of
    /// the other two is changed. It would go on counting more than that.
    fn settle(&mut self) {
        let parts = self.parts();
        if !parts.is_for_something_else() {
            *self = parts;
        }
    }

    /// The text for the file. `usual` is written where nobody chose a program.
    /// Without an address there is nothing to connect to and nothing to write.
    pub fn url(&self, usual: Option<ServerProgram>) -> String {
        let parts = self.parts();
        if parts.address.is_empty() || parts.is_for_something_else() {
            return parts.address.to_string();
        }
        let (host, path) = before_the_path(&parts.address);
        let (user, host) = host.split_at(host.rfind('@').map_or(0, |at| at + 1));
        let program = parts.program.or(usual).map(ServerProgram::name);
        let scheme = program.unwrap_or_default().to_ascii_lowercase();
        let after_it = if scheme.is_empty() { "" } else { "://" };
        // Without the brackets its end would read as the port.
        let (open, close) = match host.parse::<Ipv6Addr>() {
            Ok(_) => ("[", "]"),
            Err(_) => ("", ""),
        };
        let colon = if parts.port.is_empty() { "" } else { ":" };
        let whole = [
            &scheme,
            after_it,
            user,
            open,
            host,
            close,
            colon,
            &parts.port,
            path,
        ];
        whole.concat()
    }

    /// Whoever chooses a program for `https://db02.example` wants to connect
    /// to that host with it.
    pub fn choose(&mut self, program: ServerProgram) {
        let without_it = split_scheme(self.address.trim());
        let without_it = without_it.map(|(_, rest)| Zeroizing::new(rest.to_string()));
        if let Some(rest) = without_it {
            self.address = rest;
        }
        self.settle();
        self.program = Some(program);
    }

    /// Takes the digits of `text` as far as they are a port. Nobody types one
    /// for a website, so that is a choice for the program shown as well.
    pub fn set_port(&mut self, text: &str) {
        let mut port = String::new();
        for digit in text.chars().filter(char::is_ascii_digit) {
            port.push(digit);
            if !is_port(&port) {
                port.pop();
            }
        }
        let parts = self.parts();
        if parts.is_for_something_else() && !port.is_empty() {
            self.choose(parts.program.unwrap_or_default());
        }
        self.settle();
        self.port = port;
    }

    /// Puts one of the three back to what it `was`. The other two stay, except
    /// where it was the address of something else, which has only the one.
    pub fn take_back(&mut self, field: &FormField, was: Self) {
        self.settle();
        match field {
            FormField::ConnectWith => self.program = was.program,
            FormField::Port => self.port = was.port,
            _ if was.is_for_something_else() => *self = was,
            _ => self.address = was.address,
        }
    }

    /// Which of the three differ from what they `were`.
    pub fn changed_parts(&self, was: &Self) -> Vec<FormField> {
        let now = self.parts();
        let mut changed = Vec::new();
        if now.address != was.address {
            changed.push(FormField::Address);
        }
        if now.is_for_something_else() || was.is_for_something_else() {
            return changed;
        }
        // That it says how to connect at all belongs to the kind.
        if now.program.unwrap_or_default() != was.program.unwrap_or_default() {
            changed.push(FormField::ConnectWith);
        }
        if now.port != was.port {
            changed.push(FormField::Port);
        }
        changed
    }

    /// `https://` for one.
    pub fn is_for_something_else(&self) -> bool {
        split_scheme(&self.address).is_some()
    }
}

/// `https` and the rest. What stands behind a path or a question mark is no
/// scheme, as in `example.com/?next=https://other.example`.
pub(super) fn split_scheme(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let is_part = |sign: u8| sign.is_ascii_alphanumeric() || b"+-.".contains(&sign);
    (!scheme.is_empty() && scheme.bytes().all(is_part)).then_some((scheme, rest))
}

fn before_the_path(rest: &str) -> (&str, &str) {
    rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()))
}

fn is_port(text: &str) -> bool {
    let is_number = text.len() <= 5 && text.bytes().all(|sign| sign.is_ascii_digit());
    is_number && text.parse::<u16>().is_ok_and(|port| port > 0)
}

/// `::1` ends with a colon and a number, which is no port.
fn ends_within_ipv6(host: &str) -> bool {
    let host = host.rsplit('@').next().unwrap_or(host);
    host.contains(':') && !host.ends_with(']')
}
