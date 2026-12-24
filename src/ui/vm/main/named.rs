//! Names in a row: the tags and the files of an entry, and what a version
//! changes.

use gpui::SharedString;

use super::detail::Fact;
use super::names;
use crate::keepass::FileNames;
use crate::{tp, tr};

/// So many tags have their name on the page.
const NAMED: usize = 5;

/// The lines with the tags of an entry and with the names of its files, for
/// one that has any.
pub(super) fn tags_and_files(
    tags: &[SharedString],
    files: &FileNames,
) -> impl Iterator<Item = Fact> {
    let named = tags.iter().take(NAMED).cloned().collect();
    let tags = enumerated(named, tags.len().saturating_sub(NAMED));
    let unnamed = || tr!("versions.unnamed_file");
    let named = files.first.iter();
    let named = named.map(|name| names::some_name(name).unwrap_or_else(unnamed));
    let files = enumerated(named.collect(), files.count - files.first.len());
    let tags = tags.map(|tags| Fact::text(tr!("versions.part.tags"), tags));
    let files = files.map(|files| Fact::text(tr!("versions.part.files"), files));
    tags.into_iter().chain(files)
}

/// "Password, User and 2 more", or `None` for nothing.
pub(super) fn enumerated(mut parts: Vec<SharedString>, more: usize) -> Option<SharedString> {
    let last = match more {
        0 => parts.pop()?,
        more => tp!("versions.more", more),
    };
    Some(if parts.is_empty() {
        last
    } else {
        tr!("versions.and", parts = parts.join(", "), last = last)
    })
}
