//! What a deletion has not seen of an entry that lies in the trash.
//!
//! Nobody is asked in the trash as long as what loses stays among the earlier
//! versions. So a deletion can name the version on top and have never heard of
//! a password below it. If the entry went by the one on top, that password
//! would go without a word.

use std::collections::HashSet;

use keepass::db::EntryRef;

use super::parts::{Held, Part, is_hidden, is_secret, parts_in_fields};

/// Whether one of the versions `others` of an entry holds a secret, and none of
/// those the deletions `named` has it. A deletion does not say of every one of
/// the `earlier` versions what it is.
///
/// The version on top is not among the named ones, whatever its time says. Two
/// Macs can throw an entry away in one second, and then it has the time of
/// theirs and holds something else.
pub(super) fn has_a_secret(
    entry: &EntryRef<'_>,
    earlier: &[EntryRef<'_>],
    named: &[&EntryRef<'_>],
    others: &[&EntryRef<'_>],
) -> bool {
    if others.is_empty() {
        return false;
    }
    // As where somebody is asked: a field is one if any version hides it.
    let every = earlier.iter().chain([entry]);
    let fields = every.flat_map(|version| &version.fields);
    let hidden: HashSet<&str> = fields
        .filter(|(_, value)| is_hidden(value))
        .map(|(key, _)| key.as_str())
        .collect();
    let secrets = |version| {
        let held = parts_in_fields(version).into_iter();
        held.filter(|(part, _)| match part {
            Part::Field(key) if hidden.contains(key) => true,
            part => is_secret(*part, &[]),
        })
    };
    let seen = named.iter().copied().flat_map(secrets);
    let seen: HashSet<(Part<&str>, Held<'_>)> = seen.collect();
    let mut unnamed = others.iter().copied().flat_map(secrets);
    unnamed.any(|one| !seen.contains(&one))
}
