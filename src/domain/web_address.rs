//! Which part of an address can be read, and what a browser makes of one with
//! http or https, whichever way somebody typed the slashes in it.
//!
//! The host an address shows and the one it opens come from the same text, from
//! all of it ([`read`]), and are read once ([`website`]).
//!
//! A browser reads a backslash as a slash there, and takes any number of them
//! behind the scheme for two. So `https:\\portal.example` leads to the website
//! `https://portal.example`. The rule is written down once, here, for what the
//! windows show of such an address.
//!
//! Every other address stays as it is. In `smb://CORP\nora@files.example` the
//! backslash belongs to the login, and `CORP\nora` need not be an address.

use std::borrow::Cow;

use url::{ParseError, Url};

use super::whole;

/// Why nobody can say for certain where an address leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unreadable {
    /// It goes on after what the app looks at. An `@` there would make
    /// something else the host.
    TooLong,
    /// There is something in it that nobody sees: a tab, a line break, a mark
    /// that turns the writing direction, or a space in a login. On the screen
    /// what is in front of it can look like the end, or like the host.
    Broken,
}

/// The whole of `address`, without what is around it and shows nothing. An
/// address that this refuses is not opened, and its host is not shown.
pub(crate) fn read(address: &str) -> Result<&str, Unreadable> {
    let address = whole(address).ok_or(Unreadable::TooLong)?;
    let address = address.trim_matches(is_unseen);
    let is_broken = |c: char| c != ' ' && is_unseen(c);
    if address.contains(is_broken) || has_a_space_in_its_login(address) {
        return Err(Unreadable::Broken);
    }
    Ok(address)
}

/// White space, control characters and the marks that take no room. A browser
/// opens an address with some of them in it as if they were not there, and
/// nobody sees why it should read differently here.
pub(crate) fn is_unseen(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
        )
}

/// Whether there is a space in a login in front of the host of `address`. In
/// one line the end is cut, so `https://bank.example` with three hundred
/// spaces and `@evil.example` behind it would show the wrong one of the two.
fn has_a_space_in_its_login(address: &str) -> bool {
    let address = &*as_browsers_read_it(address);
    let is_scheme = |text: &str| !text.contains([' ', '@', '/', '?', '#']);
    let rest = match (parts(address), address.split_once("://")) {
        (Some((_, rest)), _) => rest,
        (None, Some((scheme, rest))) if is_scheme(scheme) => rest,
        _ => address,
    };
    let rest = rest.trim_start_matches(['/', '\\']);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('@')
        .is_some_and(|(login, _)| login.contains(' '))
}

/// The scheme of an http or https address with its colon, and what is behind
/// the slashes after it.
fn parts(address: &str) -> Option<(&str, &str)> {
    let (name, _) = address.split_once(':')?;
    let is_web = ["http", "https"]
        .iter()
        .any(|web| name.eq_ignore_ascii_case(web));
    let (scheme, rest) = address.split_at(name.len() + 1);
    is_web.then(|| (scheme, rest.trim_start_matches(['/', '\\'])))
}

/// `address` with two slashes behind its scheme when it is http or https.
///
/// The backslashes after them stay. Whoever looks for a login needs them: in
/// `https://CORP\nora:geheim@proxy.example` one says where the host ends, and
/// what follows is no path somebody may see.
pub(crate) fn with_two_slashes(address: &str) -> Cow<'_, str> {
    match parts(address) {
        Some((scheme, rest)) => {
            let is_right = address[scheme.len()..].strip_prefix("//") == Some(rest);
            if is_right {
                address.into()
            } else {
                format!("{scheme}//{rest}").into()
            }
        }
        None => address.into(),
    }
}

/// `address` as a browser reads it when it is http or https: with slashes for
/// all backslashes in front of a `?` or a `#`.
pub(crate) fn as_browsers_read_it(address: &str) -> Cow<'_, str> {
    let address = with_two_slashes(address);
    let end = address.find(['?', '#']).unwrap_or(address.len());
    if parts(&address).is_none() || !address[..end].contains('\\') {
        return address;
    }
    let (path, rest) = address.split_at(end);
    format!("{}{rest}", path.replace('\\', "/")).into()
}

/// The website `address` leads to. One without a scheme leads to https.
///
/// The browser gets what this has read, never what somebody typed. macOS goes
/// by other rules than a browser: of `https://bank.example\@evil.example` it
/// takes the host behind the `@`, a browser and this app the one in front.
///
/// Without a scheme a backslash makes it something else, such as the login
/// `CORP\nora` or the share `\\files.example\team`.
pub(crate) fn website(address: &str) -> Option<Url> {
    let address = read(address).ok()?;
    match Url::parse(address) {
        Err(ParseError::RelativeUrlWithoutBase) => as_https(address),
        parsed => parsed
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && has_a_host(url)),
    }
}

/// `address` with https in front, for one that has no scheme.
fn as_https(address: &str) -> Option<Url> {
    if address.contains('\\') {
        return None;
    }
    let url = Url::parse(&format!("https://{address}")).ok();
    url.filter(has_a_host)
}

/// The crate takes a few signs for a part of a host for which macOS opens
/// nothing.
fn has_a_host(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| !host.contains(['"', '`', '{', '}']))
}

/// What the old window opens for `address`: a website, and with https in front
/// also what has something else there, as in `nas.example:5001`.
pub(crate) fn to_open(address: &str) -> Option<String> {
    let url = website(address).or_else(|| {
        let address = read(address).ok()?;
        parts(address).is_none().then(|| as_https(address))?
    });
    url.map(String::from)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;
    use proptest::sample::select;

    /// The host of an address by RFC 3986, the rules macOS reads an address by
    /// that it is asked to open. Written out here, because a test that asked
    /// the `url` crate again would agree with it about anything. `None` when a
    /// host cannot be written like this: macOS opens no such address.
    pub(crate) fn host_by_the_rfc(address: &str) -> Option<&str> {
        let (_, rest) = address.split_once(':')?;
        let authority = rest.strip_prefix("//")?.split(['/', '?', '#']).next()?;
        let host = authority.rsplit('@').next()?;
        if let Some(ipv6) = host.strip_prefix('[') {
            let end = ipv6.find(']')?;
            let is_one = ipv6[..end].parse::<std::net::Ipv6Addr>().is_ok();
            return is_one.then(|| &host[..end + 2]);
        }
        let host = host.split(':').next()?;
        let is_one = |c: char| c.is_ascii_alphanumeric() || "-._~!$&'()*+,;=".contains(c);
        (!host.is_empty() && host.chars().all(is_one)).then_some(host)
    }

    #[test]
    fn the_rules_of_the_rfc_are_not_those_of_a_browser() {
        for (address, host) in [
            ("https://portal.example", Some("portal.example")),
            (
                "https://nora:x@portal.example:8443/a@b",
                Some("portal.example"),
            ),
            ("https://[::1]:8443/", Some("[::1]")),
            ("https://bank.example\\@evil.example", Some("evil.example")),
            ("https://bank.example\\team", None),
            ("https:///portal.example", None),
        ] {
            assert_eq!(host_by_the_rfc(address), host, "{address}");
        }
    }

    /// What somebody types, with everything the readers of addresses disagree
    /// about.
    fn typed() -> impl Strategy<Value = String> {
        let start = select(vec![
            "",
            "",
            "https://",
            "http:\\",
            "HTTPS:\\/",
            "https:",
            "https:///",
            "//",
            "\\\\",
            "smb://",
            "nora:",
        ]);
        let piece = select(vec![
            "bank.example",
            "evil.example",
            "b\u{fc}cher.example",
            "[::1]",
            "@",
            "@",
            "\\",
            "\\",
            "/",
            "?",
            "#",
            ":",
            ":80",
            "%",
            "%40",
            "%5C",
            "\"",
            "{",
            "'",
            ";",
            " ",
            "\u{a0}",
            "\u{202e}",
            "\u{2028}",
            "\t",
        ]);
        (start, proptest::collection::vec(piece, 0..7))
            .prop_map(|(start, pieces)| format!("{start}{}", pieces.concat()))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4_096))]

        /// The host that opens is the one this app has read, and nothing that
        /// it calls a website is an address macOS cannot read.
        #[test]
        fn the_host_that_opens_is_the_one_that_was_read(typed in typed()) {
            if let Some(url) = website(&typed) {
                let host = url.host_str();
                prop_assert_eq!(host_by_the_rfc(url.as_str()), host, "{} of {}", url, typed);
                prop_assert_eq!(to_open(&typed), Some(url.to_string()));
            }
            if let Some(opens) = to_open(&typed) {
                prop_assert!(host_by_the_rfc(&opens).is_some(), "{} of {}", opens, typed);
            }
        }

        /// In one line the end is cut, and nobody sees what stands between
        /// the front of a login and its host.
        #[test]
        fn no_login_pushes_the_host_out_of_sight(typed in typed()) {
            let Some(opens) = to_open(&typed) else {
                return Ok(());
            };
            let authority = opens.split(['/', '?', '#']).nth(2).unwrap_or_default();
            let login = authority.rsplit_once('@').map_or("", |(login, _)| login);
            prop_assert!(!login.contains("%20"), "{} of {}", opens, typed);
            for unseen in ["%09", "%C2%A0", "%E2%80%AE", "%E2%80%A8"] {
                prop_assert!(!opens.contains(unseen), "{} of {}", opens, typed);
            }
        }

        /// The library reads addresses by the rules of the browsers. Nothing
        /// about an address changes for it, and what it leads to can be read
        /// without knowing these rules.
        #[test]
        fn an_address_leads_where_it_did(
            scheme in select(vec!["http:", "https:", "HTTPS:"]),
            slashes in "[/\\\\]{0,4}",
            rest in "[a-c.:@/\\\\?#0-3%\\[\\] ]{0,16}",
        ) {
            let typed = format!("{scheme}{slashes}{rest}");
            let read = as_browsers_read_it(&typed);
            prop_assert_eq!(Url::parse(&read), Url::parse(&typed), "{}", typed);
            let behind = read.strip_prefix(scheme).and_then(|read| read.strip_prefix("//"));
            prop_assert!(behind.is_some_and(|behind| !behind.starts_with(['/', '\\'])));
            let path = read.split(['?', '#']).next().unwrap_or_default();
            prop_assert!(!path.contains('\\'), "{} of {}", read, typed);
            prop_assert_eq!(as_browsers_read_it(&read), read.clone());
            prop_assert_eq!(website(&read), website(&typed), "{}", typed);
        }

        #[test]
        fn any_other_address_stays_as_it_is(
            start in select(vec!["", "smb:", "rdp:\\\\", "ftp:/", "httpx:", "CORP\\nora", "\\\\", "xhttps:"]),
            rest in "[a-c.@/\\\\?#]{0,12}",
        ) {
            let typed = format!("{start}{rest}");
            prop_assert_eq!(as_browsers_read_it(&typed), typed.as_str());
            prop_assert_eq!(with_two_slashes(&typed), typed.as_str());
        }
    }
}
