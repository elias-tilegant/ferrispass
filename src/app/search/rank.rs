//! The order search results are listed in.
//!
//! [`super`] decides whether an entry matches a query and how well its text
//! matches. This module sorts the matches into four tiers, so the entry the
//! user is plainly asking for comes first however well other entries match
//! the words:
//!
//! 1. **Exact identifier.** The query is the SID and client of an SAP system,
//!    "nhp 100" for NHP 100, or the whole title of an entry. Case and runs of
//!    whitespace do not matter. A SID alone is not an identifier: "nhp" names
//!    every NHP system, so it ranks like any other text.
//! 2. **Favorites** whose text matches.
//! 3. **Recently used** entries whose text matches, the most recent first.
//! 4. **Text quality**: every other match, best match first, in exactly the
//!    order the text search alone gives.
//!
//! Inside a tier, favorites come first, then recently used entries (the
//! most recent first), then entries by title, then by id. The text score
//! only orders the last tier. The first three hold entries the user has
//! singled out by naming, starring or using them; they keep an order the
//! user can learn instead of reshuffling with every letter typed.
//!
//! The SID and client come from [`kinds::classify`]. They name the system in
//! one of two ways (see [`system_identifier`]):
//!
//! - Both come from the custom fields `SAP_SID` and `SAP_CLIENT`, whatever
//!   the title says. An entry titled "Nordhafen production" with these fields
//!   set to NHP and 100 is found by "nhp 100", although no word of its text
//!   matches.
//! - The title is the SID and the client and nothing else, or followed by
//!   one role word the entry kinds know ([`SapRole::parse`]): "NHP 100" and
//!   "NHP 100 PRD" name NHP 100.
//!
//! A title only names the system the entry kinds read from the whole entry.
//! An open `SAP_SID` or `SAP_CLIENT` that contradicts it wins there, so
//! "NHP 100 PRD" with `SAP_SID` BRQ is BRQ 100 to the kinds. A SID and a
//! client pieced together from a field and the title never name a system,
//! and the title no longer says what the entry is, so neither "brq 100"
//! nor "nhp 100" finds the entry as an exact identifier.
//!
//! The entry kinds read every title that starts with a SID and a client as
//! that system, "NHP 100 Nordhafen alt" too. Such a title does not name the
//! system here. It is typically an old or a related entry, and as a favorite
//! it would sit above the system itself in the first row. It ranks by its
//! other tiers instead: as a favorite, as recently used, or by its text.
//!
//! Custom fields are still never search text, except for the name of a Wi-Fi
//! network, and a protected one counts for nothing (see
//! [`kind_without_protected_fields`]).
//!
//! Two results can stand for the same system, typically the same SID and
//! client at two customers. [`tie_count`] says how many results share the
//! first row's identifier or title.

use std::cmp::Reverse;
use std::collections::HashMap;

use chrono::{DateTime, Local};

use crate::app::kinds::{self, EntryKind, KEY_SID, SapRole, SapSystem, Sid};
use crate::domain::{ByName, CustomField, VaultEntry, VaultSnapshot};
use crate::launch::sap::KEY_CLIENT;

use super::{SearchTexts, TextQuery, searched, start_of, start_of_tags, whole};

/// What [`rank`] needs to order the results of one query.
#[derive(Clone, Copy)]
pub struct RankInput<'a, 'q> {
    pub snapshot: &'a VaultSnapshot,
    pub query: &'q str,
    /// When each entry was last used in this session, by entry id.
    pub last_used: &'q HashMap<String, DateTime<Local>>,
    /// The texts of `snapshot`, where the caller has kept them.
    pub texts: Option<&'q SearchTexts>,
}

impl<'a, 'q> RankInput<'a, 'q> {
    /// The input of a caller that has kept no texts.
    pub fn new(
        snapshot: &'a VaultSnapshot,
        query: &'q str,
        last_used: &'q HashMap<String, DateTime<Local>>,
    ) -> Self {
        Self {
            snapshot,
            query,
            last_used,
            texts: None,
        }
    }
}

/// The tiers, best first. The derived order is the ranking order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    ExactIdentifier,
    Favorite,
    RecentlyUsed,
    Text,
}

/// One result: the entry, its tier and how well its text matched.
#[derive(Clone, Copy, Debug)]
pub struct Ranked<'a> {
    pub entry: &'a VaultEntry,
    pub tier: Tier,
    /// The text score; 0 for an entry found only by its identifier.
    pub score: u32,
}

/// Every live entry that matches the query, in the order the app lists them.
/// Deleted entries never show up, not even by their identifier.
pub fn rank<'a>(input: RankInput<'a, '_>) -> Vec<Ranked<'a>> {
    let Some(mut text) = TextQuery::new(input.query) else {
        return Vec::new();
    };
    let query = normalize(input.query);

    let made;
    let texts = match input.texts {
        Some(kept) => kept,
        None => {
            made = SearchTexts::of(input.snapshot);
            &made
        }
    };
    let entries = input.snapshot.live_entries();
    debug_assert_eq!(texts.entries.len(), entries.len());
    let systems = can_name_a_system(&query).then(|| {
        let systems = || entries.iter().copied().map(system_identifier).collect();
        texts.systems.get_or_init(systems)
    });

    let mut ranked: Vec<(Ranked<'_>, &ByName)> = Vec::new();
    for (at, (entry, texts)) in entries.iter().copied().zip(&texts.entries).enumerate() {
        let score = text.score_in(entry, texts);
        let system = systems.and_then(|systems| systems[at].as_ref());
        let tier = if is_named(entry, &texts.title, &query) || system == Some(&query) {
            Tier::ExactIdentifier
        } else if score.is_none() {
            continue;
        } else if entry.starred {
            Tier::Favorite
        } else if input.last_used.contains_key(&entry.id) {
            Tier::RecentlyUsed
        } else {
            Tier::Text
        };
        let found = Ranked {
            entry,
            tier,
            score: score.unwrap_or(0),
        };
        ranked.push((found, &texts.by_name));
    }

    let last_used = input.last_used;
    ranked.sort_by_cached_key(|(ranked, by_name)| {
        let Ranked { entry, tier, score } = *ranked;
        (
            tier,
            Reverse(entry.starred),
            // `None` sorts before any time, so the reverse puts the most
            // recent use first and entries never used last.
            Reverse(last_used.get(&entry.id)),
            (tier == Tier::Text).then_some(Reverse(score)),
            // As in `by_title`.
            (*by_name, &entry.id),
        )
    });
    ranked.into_iter().map(|(ranked, _)| ranked).collect()
}

/// How many results stand for the same thing as the first row, the first row
/// included: the same SID and client, read the way the exact identifier
/// tier reads them and so never from a protected field, or the same title,
/// compared the way identifiers are. 0 for no results, 1 when the first row
/// is unique, so a surface can warn when the row Return would act on has a
/// twin.
pub fn tie_count(ranked: &[Ranked<'_>]) -> usize {
    let Some(first) = ranked.first() else {
        return 0;
    };
    let identity =
        |entry: &VaultEntry| (normalize(start_of(&entry.title)), system_identifier(entry));
    let (title, system) = identity(first.entry);
    ranked
        .iter()
        .filter(|other| {
            let (other_title, other_system) = identity(other.entry);
            other_title == title || (system.is_some() && other_system == system)
        })
        .count()
}

/// The kind an identifier is read from: [`kinds::classify`] on a copy of the
/// entry without its protected custom fields. A protected `SAP_SID` or
/// `SAP_CLIENT` then counts as not set. Otherwise a search would tell which
/// entry holds a protected value: type guesses and watch which entry turns
/// up as an exact match.
pub fn kind_without_protected_fields(entry: &VaultEntry) -> EntryKind {
    if !kinds::reads_a_protected_field(entry) {
        return kinds::classify(entry, None);
    }
    kinds::classify(&identifier_view(entry), None)
}

/// A copy of `entry` with what its kind is read from: without its notes, its
/// protected custom fields and those that say nothing about the kind, and of
/// long texts only the start. It is built field by field, so the first two are
/// never copied, not even for a moment. The pattern lists every field on
/// purpose: a new one does not compile here until someone decides whether an
/// identifier may read it.
///
/// The rows of the quick access panel are made of the same copy, so a row says
/// of an entry what the search has found it by.
pub(crate) fn identifier_view(entry: &VaultEntry) -> VaultEntry {
    let VaultEntry {
        id,
        title,
        username,
        url,
        notes: _,
        has_password,
        password_length,
        has_otp,
        updated,
        tags,
        starred,
        favicon,
        strength,
        group_path,
        in_recycle_bin,
        auto_type_enabled,
        auto_type_windows: _,
        standard_icon,
        has_files,
        custom_fields: _,
    } = entry;
    let start = |text: &String| start_of(text).to_string();
    VaultEntry {
        id: id.clone(),
        title: start(title),
        username: start(username),
        url: start(url),
        notes: String::new(),
        has_password: *has_password,
        password_length: *password_length,
        has_otp: *has_otp,
        updated: updated.clone(),
        tags: start_of_tags(tags).map(str::to_string).collect(),
        starred: *starred,
        favicon: favicon.clone(),
        strength: *strength,
        group_path: group_path.clone(),
        in_recycle_bin: *in_recycle_bin,
        auto_type_enabled: *auto_type_enabled,
        auto_type_windows: Vec::new(),
        standard_icon: *standard_icon,
        has_files: *has_files,
        custom_fields: kinds::unprotected_fields(entry)
            .map(|field| CustomField {
                key: field.key.clone(),
                value: start(&field.value),
                protected: false,
            })
            .collect(),
    }
}

/// Whether `query` names `entry` exactly, which puts it into the first tier:
/// its whole title, or the SID and client of the SAP system it names. For the
/// quick access panel, which gets its rows without their tiers and starts what
/// is named exactly at once.
pub(crate) fn names_exactly(entry: &VaultEntry, query: &str) -> bool {
    let query = normalize(query);
    let is_the_system = || {
        can_name_a_system(&query) && system_identifier(entry).is_some_and(|system| system == query)
    };
    !query.is_empty() && (is_named(entry, &searched(&entry.title), &query) || is_the_system())
}

/// Whether `query`, already passed through [`normalize`], can be what
/// [`system_identifier`] gives. A SID and a client are at least two words. A
/// one-word query can never name a system, so the kind need not be worked out
/// for it.
fn can_name_a_system(query: &str) -> bool {
    query.contains(' ')
}

/// "nhp 100" when `entry` names the SAP system NHP 100, in the form
/// [`normalize`] gives. The kind has to have a SID and a client, read without
/// the protected fields ([`kind_without_protected_fields`]), and either both
/// come from the custom fields, or the title is the same SID and client and
/// nothing else, or followed by one role word. A title that goes on after the
/// client, like "NHP 100 Nordhafen alt", names no system, although the kinds
/// read it as NHP 100. Neither does a field that is too long to look at whole.
/// `None` otherwise.
fn system_identifier(entry: &VaultEntry) -> Option<String> {
    let identifier = sid_and_client(&kind_without_protected_fields(entry))?;
    // The kinds read the start of a field that is too long to look at. What is
    // cut can go on with anything, so it names no system exactly.
    let is_cut = |field: &CustomField| {
        [KEY_SID, KEY_CLIENT].contains(&field.key.as_str()) && whole(&field.value).is_none()
    };
    if kinds::unprotected_fields(entry).any(is_cut) {
        return None;
    }
    let Some((sid, client)) = kinds::title_pattern(&entry.title) else {
        // The kinds take a SID or a client from the title only when it
        // starts with both. This one does not, so both came from the fields.
        return Some(identifier);
    };
    if identifier == identifier_of(&sid, &client)
        && names_only_the_system(&entry.title, &sid, &client)
    {
        return Some(identifier);
    }
    // The title goes on after the client, or names another system than the
    // one the kind is. Only the fields can name the system then, so the kind
    // is worked out once more without the title, from the same copy that
    // leaves out the notes and the protected fields.
    let fields_only = VaultEntry {
        title: String::new(),
        ..identifier_view(entry)
    };
    sid_and_client(&kind_without_protected_fields(&fields_only))
}

/// Whether `title` is `sid` and `client` and nothing else, or followed by
/// one more word that is a role the entry kinds know: "NHP 100" and
/// "NHP 100 PRD", but not "NHP 100 Nordhafen alt", "NHP 100 PROD" or
/// "NHP 100-PRD".
fn names_only_the_system(title: &str, sid: &Sid, client: &str) -> bool {
    let Some(title) = whole(title) else {
        return false;
    };
    let mut words = title.split_whitespace();
    words.next() == Some(sid.as_str())
        && words.next() == Some(client)
        && words
            .next()
            .is_none_or(|role| SapRole::parse(role).is_some())
        && words.next().is_none()
}

/// "nhp 100" for an SAP system with SID NHP and client 100. `None` unless
/// the kind has both.
pub(crate) fn sid_and_client(kind: &EntryKind) -> Option<String> {
    let EntryKind::Sap(SapSystem {
        sid: Some(sid),
        client: Some(client),
        ..
    }) = kind
    else {
        return None;
    };
    Some(identifier_of(sid, client))
}

/// A SID and a client in the form [`normalize`] gives, "nhp 100".
fn identifier_of(sid: &Sid, client: &str) -> String {
    normalize(&format!("{} {client}", sid.as_str()))
}

/// Whether [`normalize`] makes `query` out of the title of `entry`, which is
/// `title` as [`searched`] gives it. It stops at the first word that differs:
/// every entry is asked with every key. A title that is too long to look at
/// the whole of it has no name: behind ten thousand blanks it can say that it
/// is something else.
fn is_named(entry: &VaultEntry, title: &str, query: &str) -> bool {
    whole(&entry.title).is_some() && title.split_whitespace().eq(query.split(' '))
}

/// Lowercase words joined by single spaces, so neither case nor runs of
/// whitespace decide whether two texts are the same.
fn normalize(text: &str) -> String {
    text.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests;
