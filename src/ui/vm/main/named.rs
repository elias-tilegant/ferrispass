//! Names in a row: the tags of an entry, and what a version changes.

use gpui::SharedString;

use super::detail::Fact;
use crate::{tp, tr};

/// So many tags have their name on the page.
const NAMED: usize = 5;

/// The line with the tags of an entry, for one that has any.
pub(super) fn tags(tags: &[SharedString]) -> Option<Fact> {
    let named = tags.iter().take(NAMED).cloned().collect();
    let tags = enumerated(named, tags.len().saturating_sub(NAMED))?;
    Some(Fact::text(tr!("editor.label.tags"), tags))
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
