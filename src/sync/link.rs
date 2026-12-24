//! Links to a vault in SharePoint or OneDrive that somebody pastes.
//!
//! What a link says about itself is read here, without asking anybody.
//! Whether there is a vault behind it only Microsoft knows.
//!
//! No request ever goes to an address out of a link. Microsoft Graph gets the
//! whole link as text (see [`FileLink::sharing_token`]), so a link that only
//! looks like one from Microsoft learns nothing.

use std::fmt;

use base64::Engine as _;
use url::Url;

/// Where the file of a link is kept, as far as the address tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeper {
    SharePoint,
    /// Somebody's OneDrive, at an organization or a private one.
    OneDrive,
}

/// A link that can lead to a file. Who has it may be able to open the file,
/// so it stays out of logs.
#[derive(Clone, PartialEq, Eq)]
pub struct FileLink {
    url: Url,
    keeper: Keeper,
}

impl fmt::Debug for FileLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileLink")
            .field("keeper", &self.keeper)
            .finish_non_exhaustive()
    }
}

impl FileLink {
    /// Reads what was pasted. Mail programs and chats put things around a
    /// link: a title, brackets, or an address of their own that checks it
    /// first. `None` if there is no link to a file in SharePoint or OneDrive
    /// in it.
    pub fn from_pasted(pasted: &str) -> Option<Self> {
        pasted
            .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '“' | '”' | '„'))
            .filter_map(|word| word.find("https://").map(|at| &word[at..]))
            .map(|word| word.trim_end_matches(['.', ',', ';', ')', ']', '\'']))
            .find_map(Self::from_address)
    }

    fn from_address(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok()?;
        let host = url.host_str()?;
        if let Some(checked) = checked_by_outlook(&url, host) {
            // One cover, not a chain of them.
            return Self::of_microsoft(Url::parse(&checked).ok()?);
        }
        Self::of_microsoft(url)
    }

    fn of_microsoft(url: Url) -> Option<Self> {
        if url.scheme() != "https" || !url.username().is_empty() || url.port().is_some() {
            return None;
        }
        let host = url.host_str()?;
        let keeper = match host.strip_suffix(".sharepoint.com") {
            Some(name) if name.is_empty() || name.contains('.') => return None,
            Some(name) if name.ends_with("-my") => Keeper::OneDrive,
            Some(_) => Keeper::SharePoint,
            None if matches!(host, "1drv.ms" | "onedrive.live.com") => Keeper::OneDrive,
            None => return None,
        };
        let url = match file_open_in_library(&url) {
            Some(path) => {
                let mut file = url.clone();
                file.set_query(None);
                file.set_path(&path);
                file
            }
            None => url,
        };
        can_be_a_vault(&url).then_some(Self { url, keeper })
    }

    pub fn keeper(&self) -> Keeper {
        self.keeper
    }

    /// The host of the organization the file belongs to, such as
    /// `contoso.sharepoint.com`. `None` for a private OneDrive.
    pub fn organization(&self) -> Option<String> {
        let name = self.tenant_name()?;
        Some(format!("{name}.sharepoint.com"))
    }

    /// What Microsoft calls that organization at the sign-in. An organization
    /// that was renamed can have another name there.
    pub fn tenant(&self) -> Option<String> {
        let name = self.tenant_name()?;
        Some(format!("{name}.onmicrosoft.com"))
    }

    fn tenant_name(&self) -> Option<&str> {
        let name = self.url.host_str()?.strip_suffix(".sharepoint.com")?;
        Some(name.strip_suffix("-my").unwrap_or(name))
    }

    /// The SharePoint site the link names. For the sentence that says where
    /// the access is missing.
    pub fn site(&self) -> Option<String> {
        let mut path = self.url.path_segments()?.peekable();
        // `/:u:/r/` in front of the path, or `/:u:/` in front of a short name.
        if path.next_if(|part| part.starts_with(':')).is_some() {
            path.next_if_eq(&"r");
        }
        if !matches!(path.next()?, "sites" | "teams" | "s" | "t") {
            return None;
        }
        let name = path.next().filter(|name| !name.is_empty())?;
        decoded(name)
    }

    /// The form Microsoft Graph takes a link in:
    /// <https://learn.microsoft.com/graph/api/shares-get>
    pub(super) fn sharing_token(&self) -> String {
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.url.as_str());
        format!("u!{encoded}")
    }
}

/// Outlook puts an address of its own around a link, which has the real one
/// in it.
fn checked_by_outlook(url: &Url, host: &str) -> Option<String> {
    host.ends_with(".safelinks.protection.outlook.com")
        .then(|| url.query_pairs().find(|(name, _)| name == "url"))?
        .map(|(_, link)| link.into_owned())
}

/// The address of the browser while a file is chosen in a library:
/// `/sites/Team/Shared Documents/Forms/AllItems.aspx?id=/sites/Team/...`.
fn file_open_in_library(url: &Url) -> Option<String> {
    let is_library =
        url.path().ends_with("/AllItems.aspx") || url.path().ends_with("/onedrive.aspx");
    is_library
        .then(|| url.query_pairs().find(|(name, _)| name == "id"))?
        .map(|(_, path)| path.into_owned())
}

/// Whether the address can be the one of a vault. A sharing link has a
/// letter that says what it leads to, `:u:` for a file SharePoint has no
/// program for. Every other address has the name of the file at its end.
fn can_be_a_vault(url: &Url) -> bool {
    let Some(path) = url.path_segments() else {
        return false;
    };
    let path: Vec<&str> = path.filter(|part| !part.is_empty()).collect();
    let is_named_vault = path
        .last()
        .and_then(|name| decoded(name))
        .is_some_and(|name| name.to_lowercase().ends_with(".kdbx"));
    match (url.host_str(), path.first()) {
        (Some("onedrive.live.com"), _) => {
            is_named_vault
                || url
                    .query_pairs()
                    .any(|(name, _)| matches!(&*name, "resid" | "id"))
        }
        (Some("1drv.ms"), kind) => kind == Some(&"u"),
        (_, Some(kind)) if kind.starts_with(':') => *kind == ":u:",
        _ => is_named_vault,
    }
}

/// `Pers%C3%B6nlich` as people read it.
pub(super) fn decoded(part: &str) -> Option<String> {
    let bytes = part.as_bytes();
    let mut plain = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let digits = part.get(at + 1..at + 3)?;
            plain.push(u8::from_str_radix(digits, 16).ok()?);
            at += 3;
        } else {
            plain.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(plain).ok()
}

#[cfg(test)]
mod tests;
