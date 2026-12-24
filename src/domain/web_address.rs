//! What a browser makes of an http or https address, whichever way somebody
//! typed the slashes in it.
//!
//! A browser reads a backslash as a slash there, and takes any number of them
//! behind the scheme for two. So `https:\\portal.example` leads to the website
//! `https://portal.example`. The rule is written down once, here: what the
//! windows show of such an address and what the browser gets are the same.
//!
//! Every other address stays as it is. In `smb://CORP\nora@files.example` the
//! backslash belongs to the login, and `CORP\nora` need not be an address.

use std::borrow::Cow;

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

/// What the browser gets for `address`: one without http or https in front
/// opens as https.
pub(crate) fn to_open(address: &str) -> String {
    match parts(address) {
        Some(_) => as_browsers_read_it(address).into_owned(),
        None => format!("https://{address}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use proptest::sample::select;
    use url::Url;

    proptest! {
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
            prop_assert_eq!(to_open(&typed), read);
        }

        #[test]
        fn any_other_address_stays_as_it_is(
            start in select(vec!["", "smb:", "rdp:\\\\", "ftp:/", "httpx:", "CORP\\nora", "\\\\", "xhttps:"]),
            rest in "[a-c.@/\\\\?#]{0,12}",
        ) {
            let typed = format!("{start}{rest}");
            prop_assert_eq!(as_browsers_read_it(&typed), typed.as_str());
            prop_assert_eq!(with_two_slashes(&typed), typed.as_str());
            prop_assert_eq!(to_open(&typed), format!("https://{typed}"));
        }
    }
}
