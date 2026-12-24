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

use super::{shows_nothing, shows_nothing_alone, whole};

/// Why nobody can say for certain where an address leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unreadable {
    /// It goes on after what the app looks at. An `@` there would make
    /// something else the host.
    TooLong,
    /// There is something in it that nobody sees: a tab, a line break, a mark
    /// that turns the writing direction, a letter that is a gap, or a space in
    /// a login. On the screen what is in front of it can look like the end, or
    /// like the host.
    Broken,
}

/// The whole of `address`, without what is around it and shows nothing. An
/// address that this refuses is not opened, and its host is not shown.
pub(crate) fn read(address: &str) -> Result<&str, Unreadable> {
    let address = whole(address).ok_or(Unreadable::TooLong)?;
    let address = address.trim_matches(shows_nothing);
    if hides_something(address) {
        return Err(Unreadable::Broken);
    }
    Ok(address)
}

/// Whether there is something in `address` that nobody sees.
///
/// In front of the host and in it nothing of the kind has a place, and no space
/// in a login. In one line the end is cut, so `https://bank.example` with three
/// hundred spaces and `@evil.example` behind it would show the wrong one of
/// the two.
///
/// Behind the host Persian words and emoji have signs that join two others or
/// choose how one looks. The browser gets them written as `%`, and whatever
/// they do there, the host stays the same.
fn hides_something(address: &str) -> bool {
    let address = &*as_browsers_read_it(address);
    let is_scheme = |text: &str| !text.contains([' ', '@', '/', '?', '#']);
    let rest = match (parts(address), address.split_once("://")) {
        (Some((_, rest)), _) => rest,
        (None, Some((scheme, rest))) if is_scheme(scheme) => rest,
        _ => address,
    };
    let host = rest.trim_start_matches(['/', '\\']);
    let end = host.find(['/', '?', '#']).unwrap_or(host.len());
    let (front, behind) = address.split_at(address.len() - host.len() + end);
    let login = host[..end].rsplit_once('@').map_or("", |(login, _)| login);
    login.contains(' ')
        || front.contains(|c| c != ' ' && shows_nothing_alone(c))
        || behind.contains(|c| c != ' ' && shows_nothing(c))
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
/// Without a scheme a backslash in front of the first slash makes it something
/// else, such as the login `CORP\nora` or the share `\\files.example\team`. So
/// it ends no host there, also not on the screen.
pub(crate) fn website(address: &str) -> Option<Url> {
    let address = read(address).ok()?;
    match Url::parse(address) {
        Err(ParseError::RelativeUrlWithoutBase) => as_https(address),
        parsed => parsed.ok().filter(|url| is_web(url) && has_a_host(url)),
    }
}

/// `address` with https in front, for one that has no scheme.
///
/// What ends with a colon in front of a slash is a scheme and no host, also
/// one the crate does not know, as in `my_nas://files.example`. The rest would
/// be a path at the host `my_nas`, with whatever password is in it.
fn as_https(address: &str) -> Option<Url> {
    let host = address.trim_start_matches('/');
    let (host, behind) = host.split_at(host.find(['/', '?', '#']).unwrap_or(host.len()));
    let is_a_scheme = host.ends_with(':') && behind.starts_with('/');
    if is_a_scheme || host.contains('\\') {
        return None;
    }
    let url = Url::parse(&format!("https://{address}")).ok();
    url.filter(has_a_host)
}

/// What `address` leads to: a website, or whatever it has another scheme for.
/// One with http or https that is no website leads nowhere, although the crate
/// can read it.
pub(crate) fn parsed(address: &str) -> Option<Url> {
    let other = || Url::parse(read(address).ok()?).ok();
    website(address).or_else(|| other().filter(|url| !is_web(url)))
}

/// Whether `address` would be a website without what nobody sees in it.
///
/// Without a scheme it can be any text, such as "Contact nora@bank.example" or
/// a note of two lines. There a space stays, since it parts two words.
pub(crate) fn would_be_a_website(address: &str) -> bool {
    let Some(address) = whole(address) else {
        return false;
    };
    let is_seen = |c: &char| !shows_nothing_alone(*c);
    let parts_words = |c: &char| is_seen(c) || c.is_whitespace();
    let mut text: String = address.trim().chars().filter(parts_words).collect();
    if parts(&text).is_some() {
        text.retain(|c| is_seen(&c));
    }
    website(&text).is_some()
}

fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// The crate takes a few signs for a part of a host for which macOS opens
/// nothing.
fn has_a_host(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| !host.contains(['"', '`', '{', '}']))
}

/// What the old window opens for `address`: a website, and with https in front
/// also a host with its port, as in `nas.example:5001`, which reads like a
/// scheme.
pub(crate) fn to_open(address: &str) -> Option<String> {
    let url = website(address).or_else(|| {
        let address = read(address).ok()?;
        parts(address).is_none().then(|| as_https(address))?
    });
    url.map(String::from)
}

/// Whether anything opens `address`, a browser or the program for its scheme,
/// so that what looks like its host is one.
pub(crate) fn leads_to_a_host(address: &str) -> bool {
    to_open(address).is_some() || parsed(address).is_some_and(|url| url.has_host())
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

    /// Addresses people have in their vaults. Each of them opened in 0.9.6.
    #[test]
    fn what_people_have_in_their_vaults_opens() {
        for (typed, opens) in [
            ("portal.example", "https://portal.example/"),
            (" portal.example/start\r\n", "https://portal.example/start"),
            (
                "portal.example/login?user=CORP\\nora",
                "https://portal.example/login?user=CORP\\nora",
            ),
            ("portal.example/#a\\b", "https://portal.example/#a\\b"),
            ("portal.example/a\\b", "https://portal.example/a/b"),
            ("nora@portal.example/x", "https://nora@portal.example/x"),
            ("portal.example/my file", "https://portal.example/my%20file"),
            (
                "portal.example/?next=https://other.example/@nora",
                "https://portal.example/?next=https://other.example/@nora",
            ),
            ("192.168.1.3:8006/#v1", "https://192.168.1.3:8006/#v1"),
            ("[::1]:8443", "https://[::1]:8443/"),
            ("localhost:3000", "https://localhost:3000/"),
            ("http://nas:5000/", "http://nas:5000/"),
            ("my_nas.example/x", "https://my_nas.example/x"),
            (
                "portal.example/?q={a}&b=\"c\"",
                "https://portal.example/?q={a}&b=%22c%22",
            ),
            ("portal.example/100%", "https://portal.example/100%"),
            // "I want" in Persian, a family, a heart and the flag of England.
            (
                "https://fa.wiki.example/\u{645}\u{6cc}\u{200c}\u{62e}\u{648}\u{627}\u{647}\u{645}",
                "https://fa.wiki.example/%D9%85%DB%8C%E2%80%8C%D8%AE%D9%88%D8%A7%D9%87%D9%85",
            ),
            (
                "portal.example/\u{1f468}\u{200d}\u{1f467}",
                "https://portal.example/%F0%9F%91%A8%E2%80%8D%F0%9F%91%A7",
            ),
            (
                "portal.example/\u{2764}\u{fe0f}",
                "https://portal.example/%E2%9D%A4%EF%B8%8F",
            ),
            (
                "portal.example/?\u{1f3f4}\u{e0067}\u{e007f}",
                "https://portal.example/?%F0%9F%8F%B4%F3%A0%81%A7%F3%A0%81%BF",
            ),
        ] {
            assert_eq!(to_open(typed).as_deref(), Some(opens), "{typed}");
        }
    }

    /// Behind the host what joins two signs deceives nobody, in front of it
    /// it does. What shows nothing at all has no place in an address.
    #[test]
    fn an_address_with_a_gap_nobody_sees_does_not_open() {
        for blank in ['\u{3164}', '\u{ffa0}', '\u{115f}', '\u{1160}', '\u{2800}']
            .into_iter()
            .chain([
                '\u{180e}',
                '\u{34f}',
                '\u{e0001}',
                '\u{200b}',
                '\u{202e}',
                '\t',
            ])
        {
            for typed in [
                format!("https://bank.example{blank}@evil.example"),
                format!("bank.example{blank}@evil.example"),
                format!("https://bank.example/a{blank}b"),
                format!("bank.example?a{blank}b"),
            ] {
                assert_eq!(read(&typed), Err(Unreadable::Broken), "{typed:?}");
                assert_eq!(to_open(&typed), None, "{typed:?}");
            }
            let around = format!("{blank}https://bank.example/x{blank}");
            assert_eq!(read(&around), Ok("https://bank.example/x"), "{around:?}");
        }
        for joins in ['\u{200c}', '\u{200d}', '\u{fe0f}', '\u{fe0e}', '\u{e0067}'] {
            for typed in [
                format!("https://bank.example{joins}@evil.example"),
                format!("https://bank{joins}.example/x"),
                format!("bank.example{joins}/x"),
                format!("https:/{joins}/bank.example"),
            ] {
                assert_eq!(read(&typed), Err(Unreadable::Broken), "{typed:?}");
            }
            let behind = format!("https://bank.example\\{joins}@evil.example");
            let opens = website(&behind).expect("a website");
            assert_eq!(opens.host_str(), Some("bank.example"));
        }
    }

    /// Slashes in front of either make no website of it.
    #[test]
    fn a_login_or_a_share_does_not_open() {
        for typed in [
            "CORP\\nora",
            "CORP\\nora@files.example/team",
            "\\\\files.example\\team/x",
            "//files.example\\team/x",
            "/\\files.example/team",
            "bank.example\\@evil.example/x",
        ] {
            assert_eq!(to_open(typed), None, "{typed}");
        }
    }

    /// 0.9.6 took the name of the scheme for the host and sent it the rest as
    /// a path, with the password in it. This is refused on purpose, although
    /// it opened something.
    #[test]
    fn another_scheme_is_no_host() {
        for typed in [
            "smb://CORP\\nora:geheim@files.example/team",
            "smb:/CORP\\nora:geheim@files.example/team",
            "smb://files.example/team",
            "evil.example://bank.example",
            "evil.example://bank.example/a\\b",
            "//evil.example://bank.example",
            // No scheme has this sign in it, so the crate reads none.
            "my_nas://CORP\\nora:geheim@files.example/team",
        ] {
            assert_eq!(to_open(typed), None, "{typed}");
            assert_eq!(website(typed), None, "{typed}");
        }
        // Behind the first slash it is a part of the path.
        for typed in ["nas.example:5001/a://b", "nas.example:5001/?to=smb://b"] {
            let opens = to_open(typed).expect("a website");
            assert!(opens.starts_with("https://nas.example:5001/"), "{opens}");
        }
    }

    /// The reason "without the space it would open" is only true for what
    /// somebody meant to be an address. Without a scheme a space or a line
    /// break parts two words.
    #[test]
    fn two_words_are_no_website_with_a_gap_in_it() {
        for typed in [
            "https://bank.example   @evil.example/x",
            "https://bank.example\n.evil.example/x",
            " https://bank.example\t@evil.example/x",
            "bank.example\u{3164}@evil.example/x",
            "bank.example/my file\u{202e}",
            "bank\u{200b}.example",
        ] {
            assert!(would_be_a_website(typed), "{typed:?}");
        }
        for typed in [
            "Contact nora@bank.example",
            "Nora Weiss (nora@bank.example)",
            "Office Berlin\nRoom 12",
            "Office\nBerlin",
            "Office\tBerlin",
            "Office\u{a0}Berlin",
            "1 + 2\n= 3",
        ] {
            assert!(!would_be_a_website(typed), "{typed:?}");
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
            "\u{3164}",
            "\u{2800}",
            "\u{200c}",
            "\u{200d}",
            "\u{fe0f}",
            "/?user=CORP\\nora",
            "#\\",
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
            for unseen in ["%20", "%E2%80%8C", "%E2%80%8D", "%EF%B8%8F"] {
                prop_assert!(!login.contains(unseen), "{} of {}", opens, typed);
            }
            let nowhere = ["%09", "%C2%A0", "%E2%80%AE", "%E2%80%A8", "%E3%85%A4", "%E2%A0%80"];
            for unseen in nowhere {
                prop_assert!(!opens.contains(unseen), "{} of {}", opens, typed);
            }
        }

        /// The other question: no rule may keep somebody from a website that
        /// opened before there were any. In 0.9.6 every one of these did.
        /// What follows the host is what people have there.
        #[test]
        fn an_address_that_opened_before_still_opens(
            scheme in select(vec!["", "http://", "https://"]),
            login in select(vec!["", "nora@", "nora:x@", "nora%40corp@", "n\u{f6}ra@"]),
            host in select(vec![
                "portal.example", "192.168.1.3", "[::1]", "localhost", "my_nas.example",
                "b\u{fc}cher.example",
            ]),
            port in select(vec!["", ":8443"]),
            behind in "([/?#][a-z0-9/?#@:\\\\\"'{}<>|^`%&=;,!*()\\[\\] \u{e4}\u{645}\u{2764}\u{1f600}\u{200c}\u{200d}\u{fe0f}\u{e0067}]{0,12})?",
        ) {
            let typed = format!("{scheme}{login}{host}{port}{behind}");
            let opens = to_open(&typed).and_then(|opens| Url::parse(&opens).ok());
            let host = Url::parse(&format!("https://{host}")).expect("a host");
            let opens = opens.as_ref().and_then(Url::host_str);
            prop_assert_eq!(opens, host.host_str(), "{}", typed);
            if !scheme.is_empty() {
                prop_assert!(website(&typed).is_some(), "{}", typed);
            }
        }

        /// Whatever stands behind it: a name with a colon and a slash after it
        /// is no host.
        #[test]
        fn no_other_scheme_opens_as_a_website(
            scheme in "[a-z][a-z0-9._+-]{0,8}",
            slashes in "/[/\\\\]{0,2}",
            rest in "[a-c.:@/\\\\?#0-3]{0,12}",
        ) {
            prop_assume!(!["http", "https"].contains(&&*scheme));
            let typed = format!("{scheme}:{slashes}{rest}");
            prop_assert_eq!(to_open(&typed), None, "{}", typed);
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
