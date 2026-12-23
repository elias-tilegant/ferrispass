//! Other people's text, as the window may show it.
//!
//! Names, addresses and notes come out of a file many people write to. Every
//! one of them goes through `display_untrusted`, which takes out control
//! characters and the marks that turn the writing direction. That function
//! also cuts at 60 characters, which is right for the name of a vault in one
//! line and wrong for a note. The functions here clean with it and cut where
//! this window has to, or not at all.

use gpui::SharedString;
use url::Url;

use crate::ui::vm::panel::{NAME_MAX, display_untrusted};

/// The most characters of a title, a user or a host this window holds. The
/// view cuts to the width it has and VoiceOver reads the whole name, so this
/// is no matter of looks: it only keeps a name of a million characters out
/// of every row.
const LONGEST: usize = 200;

/// `text` cleaned and whole.
pub(super) fn cleaned(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Pieces that `display_untrusted` never cuts.
    while !rest.is_empty() {
        let end = rest
            .char_indices()
            .nth(NAME_MAX)
            .map_or(rest.len(), |(at, _)| at);
        let (piece, after) = rest.split_at(end);
        out.push_str(&display_untrusted(piece));
        rest = after;
    }
    out
}

/// A name for one place in the window, without spaces around it.
pub(super) fn name(text: &str) -> SharedString {
    let shown = cleaned(text);
    let shown = shown.trim();
    match shown.char_indices().nth(LONGEST) {
        None => shown.to_string().into(),
        Some((end, _)) => format!("{}\u{2026}", shown[..end].trim_end()).into(),
    }
}

/// [`name`], or `None` when nothing is left to show.
pub(super) fn some_name(text: &str) -> Option<SharedString> {
    let shown = name(text);
    (!shown.is_empty()).then_some(shown)
}

/// A note, cleaned line by line and never cut. The line breaks stay, a tab
/// becomes a space, and empty lines at both ends go. `None` for a note that
/// says nothing.
pub(super) fn notes(text: &str) -> Option<SharedString> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| cleaned(&line.replace('\t', " ")).trim_end().to_string())
        .collect();
    let first = lines.iter().position(|line| !line.is_empty())?;
    let last = lines.iter().rposition(|line| !line.is_empty())?;
    Some(lines[first..=last].join("\n").into())
}

/// An address as the window shows it: the host of a website, with its port
/// when it has one of its own. Any other address stands there up to its path,
/// but without the user and the password an address can carry
/// (`ssh://root:secret@host`) and without what follows a `?` or `#`: a
/// password there belongs to nobody's screen. `None` when there is no address,
/// and when nobody can tell which part of it is the login.
pub(super) fn address(url: &str) -> Option<SharedString> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let (start, end) = authority(url);
    if url[end..].contains('@') {
        return host_before_a_stray_at(&url[start..end]);
    }
    let parsed = match Url::parse(url) {
        Err(url::ParseError::RelativeUrlWithoutBase) => Url::parse(&format!("https://{url}")),
        parsed => parsed,
    };
    let Ok(mut parsed) = parsed else {
        return some_name(&without_login(url));
    };
    let Some(host) = parsed.host_str().map(str::to_string) else {
        return some_name(&without_login(url));
    };
    if matches!(parsed.scheme(), "http" | "https") {
        return some_name(&match parsed.port() {
            Some(port) => format!("{host}:{port}"),
            None => host,
        });
    }
    // Both fail only for an address that cannot carry a login at all.
    let _ = parsed.set_username("");
    let _ = parsed.set_password(None);
    parsed.set_query(None);
    parsed.set_fragment(None);
    some_name(parsed.as_str())
}

/// Where the part of an address that names the host begins and ends.
fn authority(text: &str) -> (usize, usize) {
    let is_scheme = |text: &str| {
        text.is_empty()
            || text.strip_suffix(':').is_some_and(|name| {
                name.chars()
                    .all(|sign| sign.is_ascii_alphanumeric() || "+-.".contains(sign))
            })
    };
    let start = text
        .find("//")
        .filter(|at| is_scheme(&text[..*at]))
        .map_or(0, |at| at + 2);
    (start, start + host_part(&text[start..]).len())
}

/// `text` up to the first sign that ends the host part of an address.
/// Browsers take a backslash for a slash.
fn host_part(text: &str) -> &str {
    let end = text.find(['/', '\\', '?', '#']).unwrap_or(text.len());
    &text[..end]
}

/// The host of an address that has an `@` behind its host part.
///
/// Two addresses look like that. In `https://nas.example:5001/of/n@example`
/// it belongs to the path. In `https://nora:12/secret@nas.example` it ends a
/// login whose password has a `/` nobody escaped, and what looks like a port
/// is the start of the password. They cannot be told apart, so only what is
/// harmless in both is shown: the piece before the colon, which is a host or
/// a user, and only when it can be a host.
fn host_before_a_stray_at(authority: &str) -> Option<SharedString> {
    let (login, rest) = authority.rsplit_once('@').unwrap_or(("", authority));
    let (host, port) = rest.split_once(':').unwrap_or((rest, "0"));
    let is_port = !port.is_empty() && port.bytes().all(|digit| digit.is_ascii_digit());
    if login.contains(':') || !is_port || !host.contains('.') {
        return None;
    }
    some_name(host)
}

/// Text that is no address the parser knows, without what stands in front of
/// the `@` in its host part.
fn without_login(text: &str) -> String {
    let (start, end) = authority(text);
    match text[start..end].rfind('@') {
        Some(at) => format!("{}{}", &text[..start], &text[start + at + 1..]),
        None => text.to_string(),
    }
}

/// Whether a text may hold an address with a login in it. It is wide on
/// purpose: a text that is hidden for nothing can still be shown with the
/// eye, a password that was shown cannot be taken back.
pub(super) fn may_hold_a_login(text: &str) -> bool {
    text.split_once("://").is_some_and(|(_, rest)| {
        host_part(rest).contains('@')
            || rest
                .rsplit_once('@')
                .is_some_and(|(before, _)| before.contains(':'))
    })
}

/// The scheme of an address, `ssh` or `https`, in lower case.
pub(super) fn scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.trim().split_once("://")?;
    Some(scheme.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_control_characters_and_direction_marks() {
        assert_eq!(name("  NHP\u{0007} \u{202E}100\u{2069} "), "NHP 100");
        assert_eq!(some_name(" \u{200F}\n "), None);
        let long = "x".repeat(LONGEST + 1);
        assert_eq!(name(&long).chars().count(), LONGEST + 1);
        assert!(name(&long).ends_with('\u{2026}'));
        let fits = "ü".repeat(LONGEST);
        assert_eq!(name(&fits), fits, "a long name stays whole");
    }

    #[test]
    fn notes_are_cleaned_like_names_and_never_cut() {
        let line = "Wartung sonntags von 2 bis 6 Uhr. ".repeat(40);
        let note = format!("\r\n\n{line}\r\n\n\tEnde\u{202E}\u{0000}\n\n");
        assert_eq!(
            notes(&note).as_deref(),
            Some(format!("{}\n\n Ende", line.trim_end()).as_str())
        );
        assert_eq!(notes(" \n\t\n"), None);
        assert_eq!(notes(""), None);
    }

    #[test]
    fn an_address_shows_no_login_it_carries() {
        for (url, shown) in [
            (
                "https://n.weiss:geheim@service.brenner.example/start?a=1",
                "service.brenner.example",
            ),
            ("service.brenner.example/start", "service.brenner.example"),
            ("https://nhp.example:8443/", "nhp.example:8443"),
            ("ssh://root:geheim@mw-db02:22", "ssh://mw-db02:22"),
            ("rdp://br-app01", "rdp://br-app01"),
            ("https://n.weiss:geheim@:bad", "https://:bad"),
            ("https://nora:ge:he@im@host.example/", "host.example"),
            (
                "ssh://host.example/srv?key=geheim#geheim",
                "ssh://host.example/srv",
            ),
            ("otpauth://totp/x?secret=GEHEIM", "otpauth://totp/x"),
        ] {
            assert_eq!(address(url).as_deref(), Some(shown), "{url}");
        }
        assert_eq!(address("  "), None);
    }

    /// A password with a `/`, `?` or `#` that nobody escaped ends the host
    /// part for every parser, and its first characters look like a port.
    #[test]
    fn an_address_whose_login_has_no_certain_end_shows_no_part_of_it() {
        for url in [
            "https://nora:ge/heim@host.example",
            "https://nora:ge#heim@host.example",
            "https://nora:ge?heim@host.example",
            "https://nora:12/geheim@host.example",
            "https://nora:12\\geheim@host.example",
            "https://nora:/geheim@host.example",
            "https://nora:ge@he.im/geheim@host.example",
            "https://nora@firma.example:ge/heim@host.example",
            "https://n.weiss:ge/heim@host.example",
            "https://geheim/geheim@host.example",
            "ssh://root:ge/heim@host.example",
            "nora:ge/heim@host.example",
            "nora:ge//heim@host.example",
            "//nora:ge/heim@host.example",
        ] {
            assert_eq!(address(url), None, "{url}");
        }
        // The first characters of the password would stand in the port.
        for (url, shown) in [
            (
                "https://nas.example:5001/of/nora@example.org",
                "nas.example",
            ),
            ("https://nas.example/@nora", "nas.example"),
            (
                "https://nora@nas.example/of/nora@example.org",
                "nas.example",
            ),
            (
                "https://nora@firma.example:12/geheim@host.example",
                "firma.example",
            ),
        ] {
            assert_eq!(address(url).as_deref(), Some(shown), "{url}");
        }
    }

    #[test]
    fn a_text_with_a_login_in_an_address_is_found() {
        for text in [
            "https://nora:geheim@b.example",
            "https://geheim@b.example/start",
            "https://nora:ge/heim@b.example",
            "ssh://root:ge?heim@b.example",
            "Zugang: https://nora:geheim@b.example, nur intern",
            "https://a.example und https://nora:geheim@b.example",
        ] {
            assert!(may_hold_a_login(text), "{text}");
        }
        for text in [
            "https://b.example/start?a=1",
            "https://b.example:8443/",
            "https://b.example/@nora",
            "nora@example.org",
            "Raum 4.12: links",
            "",
        ] {
            assert!(!may_hold_a_login(text), "{text}");
        }
    }
}
