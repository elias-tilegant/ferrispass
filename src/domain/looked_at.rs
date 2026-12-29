//! How much of an entry the app looks at to find it, to say what it is and to
//! sign in with it.
//!
//! A small file can hold texts of a hundred million letters and entries with a
//! hundred thousand fields, and a search goes through them with every key. So
//! of a text it is the start.
//!
//! What a row says of an entry, whether somebody is asked before a sign-in and
//! what the sign-in uses are all read here. If one of them read more than the
//! others, an entry could name one system and sign in to another.

use super::{ByName, CustomField};

const START: usize = 10_000;

/// As much of a text as the app looks at to find an entry or to say what it is:
/// the first thousands of letters. More than that is no name.
pub(crate) fn start_of(text: &str) -> &str {
    &text[..text.floor_char_boundary(START)]
}

/// The text, if [`start_of`] cuts nothing off. What was cut can go on with
/// anything, so it is not the same as another text.
pub(crate) fn whole(text: &str) -> Option<&str> {
    (text.len() <= START).then_some(text)
}

/// [`start_of`] for the tags of an entry, which count as one text: all of them
/// together are no longer than that. A tag is there as a whole or not at all,
/// since the start of one is another tag.
pub(crate) fn start_of_tags(tags: &[String]) -> impl Iterator<Item = &str> {
    let mut room = START;
    tags.iter().take(START).filter_map(move |tag| {
        let fits = !tag.is_empty() && tag.len() <= room;
        if fits {
            room = room.saturating_sub(tag.len() + 1);
        }
        fits.then_some(tag.as_str())
    })
}

/// So many fields are gone through one after another.
const FEW: usize = 1_000;

/// The field `key` among `fields`, the custom fields of an entry.
///
/// An entry that was read from a vault has each key once, and its fields are
/// sorted by [`ByName::exactly`]. Among more fields than anybody gives an entry
/// this finds one by that order, since the kind of an entry is read with every
/// key of a search. None is too far back to be found: it could be the one that
/// says that a system is in production.
pub(crate) fn field<'a>(fields: &'a [CustomField], key: &str) -> Option<&'a CustomField> {
    let at = if fields.len() <= FEW {
        fields.iter().position(|field| field.key == key)?
    } else {
        let place = ByName::exactly(key);
        fields.partition_point(|field| ByName::exactly(&field.key) < place)
    };
    fields.get(at).filter(|field| field.key == key)
}

/// What the value of a field says: its start, without the blanks around it.
/// `None` when nothing else is there.
pub(crate) fn said(value: &str) -> Option<&str> {
    Some(start_of(value).trim()).filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// Of a few fields and of many it is the same one.
        #[test]
        fn each_field_is_found(
            keys in proptest::collection::btree_set("[A-C_]{0,4}", 0..40),
            more in prop_oneof![Just(0_usize), Just(FEW)],
            key in "[A-C_]{0,4}",
        ) {
            let others = (0..more).map(|at| format!("B{at:04}"));
            let mut fields: Vec<CustomField> = keys
                .iter()
                .cloned()
                .chain(others)
                .map(|key| CustomField { value: format!("of {key}"), key, protected: false })
                .collect();
            fields.sort_by(|a, b| ByName::exactly(&a.key).cmp(&ByName::exactly(&b.key)));
            let found = field(&fields, &key).map(|field| field.value.clone());
            prop_assert_eq!(found, keys.contains(&key).then(|| format!("of {key}")));
        }
    }
}
