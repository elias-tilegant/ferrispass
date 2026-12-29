//! What of an export a vault has already.
//!
//! An entry of the file is left out only if the vault has all it says. If
//! anything else is in it, it comes along as an entry of its own: the file may
//! be deleted afterwards, and which of two passwords counts nobody but its
//! owner can say.

use std::collections::{HashMap, HashSet};

use crate::app::health::logins::Place;
use crate::domain::{CustomField, as_in_a_file};
use crate::keepass::repository::UNTITLED;
use crate::keepass::{EntryDraft, HeldEntry, NewEntry};

use super::exports::{MORE_ADDRESSES, MOST_OF_ONE_LOGIN, OTHER_CODE, leads_to};

#[cfg(test)]
mod tests;

/// How an entry of the file stands to the vault. The entry named is the one of
/// the vault: a list shows that one, and never what is in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    New,
    /// That one says all of it.
    There(String),
    /// That one is for the same website and user, and this is different.
    Different(String, Part),
}

/// From what is easily overlooked to what matters most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Code,
    Note,
    Password,
}

/// The standing of each of `entries` to `vault`, which has no entry of the
/// Trash in it.
pub fn compare(entries: &[NewEntry], vault: &[HeldEntry<'_>]) -> Vec<Standing> {
    let mut known: HashMap<(Known, &str), Vec<&HeldEntry<'_>>> = HashMap::new();
    for held in vault {
        let entry = held.entry;
        for by in recognised_by(&entry.url, &entry.custom_fields, &entry.title) {
            let same = known.entry((by, entry.username.trim())).or_default();
            same.push(held);
        }
    }
    let standing = |new: &NewEntry| {
        let draft = &new.draft;
        let same = recognised_by(&draft.url, &draft.custom_fields, &draft.title);
        let same = same.into_iter().flat_map(|by| {
            let says_something = by != Known::Title(String::new());
            let same = known.get(&(by, draft.username.trim()));
            same.into_iter()
                .flat_map(|same| same.iter().take(MOST_OF_ONE_LOGIN))
                .map(move |held| (what_is_new(draft, held), says_something, *held))
        });
        match same.min_by_key(|(new, ..)| *new) {
            Some((None, _, held)) => Standing::There(held.entry.id.clone()),
            Some((Some(part), true, held)) => Standing::Different(held.entry.id.clone(), part),
            _ => Standing::New,
        }
    };
    entries.iter().map(standing).collect()
}

/// By what the entries for one login find each other.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Known {
    Place(Place),
    /// Only where there is no address.
    Title(String),
}

fn recognised_by(address: &str, fields: &[CustomField], title: &str) -> Vec<Known> {
    let more = fields
        .iter()
        .filter(|field| field.key.starts_with(MORE_ADDRESSES));
    let addresses = std::iter::once(address).chain(more.map(|field| field.value.as_str()));
    let mut places: Vec<Known> = addresses.filter_map(leads_to).map(Known::Place).collect();
    // Most addresses of a login lead to one place.
    let mut seen = HashSet::new();
    places.retain(|place| seen.insert(place.clone()));
    if places.is_empty() {
        // The vault shows an entry without a title under this one.
        let title = Some(title.trim()).filter(|title| *title != UNTITLED);
        return vec![Known::Title(title.unwrap_or_default().to_string())];
    }
    places
}

/// The most important part of `draft` that `held` does not have.
///
/// Another address is none: it leads to the same place, or to an app of the
/// same maker.
fn what_is_new(draft: &EntryDraft, held: &HeldEntry<'_>) -> Option<Part> {
    let note = draft.notes.trim();
    let has_password = draft.password.is_empty() || held.password() == Some(&draft.password);
    let has_note = note.is_empty() || note == as_in_a_file(&held.entry.notes).trim();
    let mut others = draft.custom_fields.iter().filter(|it| it.key == OTHER_CODE);
    let has_code = (draft.otp.is_empty() || held.makes_the_codes_of(&draft.otp))
        && others.all(|field| held.entry.custom_fields.contains(field));
    match (has_password, has_note, has_code) {
        (false, ..) => Some(Part::Password),
        (_, false, _) => Some(Part::Note),
        (.., false) => Some(Part::Code),
        _ => None,
    }
}
