//! The order of names, in every list that has one.
//!
//! Numbers in a name count as numbers, as in Finder: "Harbor Street 2" comes
//! before "Harbor Street 10". Everything else is as it always was: capitals
//! make no difference, and the other letters follow each other as they do in
//! Unicode, "Ä" after "Z".

use super::start_of;

/// A name as something to sort by. Two of them are compared like two texts, so
/// a list makes one for each row and not one for each comparison:
/// `rows.sort_by_cached_key(|row| ByName::of(&row.name))`.
///
/// Like a search it reads the start of a name ([`start_of`]). Names that are
/// equal here can be different ones, in capitals or far behind.
///
/// No `Debug`, since a name is somebody's own.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ByName {
    /// The name in lowercase, and before each number how long it is.
    text: String,
    /// The zeros in front of each number, which say nothing about how large it
    /// is. They only settle which of "Room 1" and "Room 01" comes first.
    zeros: Vec<usize>,
}

impl ByName {
    pub(crate) fn of(name: &str) -> Self {
        Self::of_lowercase(&start_of(name).to_lowercase())
    }

    /// The same for the start of a name that is in lowercase already.
    pub(crate) fn of_lowercase(name: &str) -> Self {
        let mut sorted = Self {
            text: String::with_capacity(name.len() + 4),
            zeros: Vec::new(),
        };
        let mut rest = name;
        // A digit is a byte of its own, so nothing is cut inside of a letter.
        while let Some(at) = rest.bytes().position(|byte| byte.is_ascii_digit()) {
            let (before, number) = rest.split_at(at);
            let end = number.bytes().position(|byte| !byte.is_ascii_digit());
            let (number, after) = number.split_at(end.unwrap_or(number.len()));
            let digits = number.trim_start_matches('0');
            sorted.text.push_str(before);
            push_number(&mut sorted.text, digits);
            sorted.zeros.push(number.len() - digits.len());
            rest = after;
        }
        sorted.text.push_str(rest);
        sorted
    }

    /// The order of names that are all different, such as those of the files of
    /// an entry: where two are equal here, their letters decide.
    pub(crate) fn exactly(name: &str) -> (Self, &str) {
        (Self::of(name), name)
    }
}

/// Writes a number so that a smaller one comes before a larger one, letter by
/// letter: first how many digits it has. It still begins with a digit, so it
/// has its place among the other letters.
fn push_number(text: &mut String, digits: &str) {
    match u8::try_from(digits.len()) {
        Ok(few @ ..9) => text.push(char::from(b'0' + few)),
        // More than one digit can say. How many there are is a number itself.
        _ => {
            text.push('9');
            push_number(text, &digits.len().to_string());
        }
    }
    text.push_str(digits);
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use proptest::prelude::*;

    use super::*;

    fn in_order<'a>(names: &[&'a str]) -> Vec<&'a str> {
        let mut names = names.to_vec();
        names.sort_by_cached_key(|name| ByName::of(name));
        names
    }

    #[test]
    fn numbers_count_as_numbers() {
        let sorted = [
            "Backup 2025-9",
            "Backup 2025-10",
            "Hafenstraße",
            "Hafenstraße 1",
            "hafenstraße 1a",
            "Hafenstraße 2",
            "Hafenstraße 10",
            "hafenstraße 10, Keller 2",
            "Hafenstraße 10, Keller 11",
            "Hafenstraße 11",
            "Haus",
            "Zaun",
            "Ämter 3",
            "Ämter 20",
        ];
        let mut mixed = sorted;
        mixed.reverse();
        assert_eq!(in_order(&mixed), sorted);
        mixed.rotate_left(5);
        assert_eq!(in_order(&mixed), sorted);
    }

    /// A number can have more digits than any type of the computer holds, and
    /// around nine and ten digits their count is written in another way.
    #[test]
    fn a_number_can_have_any_length() {
        let lengths = [1, 2, 7, 8, 9, 10, 11, 99, 100, 101, 999, 9_000];
        let ends = |length: usize| ["1", "9"].map(|digit| digit.repeat(length));
        let numbers: Vec<String> = lengths.into_iter().flat_map(ends).collect();
        let sorted: Vec<&str> = numbers.iter().map(String::as_str).collect();
        let mixed: Vec<&str> = sorted.iter().rev().copied().collect();
        assert!(in_order(&mixed) == sorted);
    }

    #[test]
    fn zeros_in_front_only_settle_a_tie() {
        let sorted = [
            "Raum", "Raum 0", "Raum 00", "Raum 1", "Raum 01", "Raum 001", "Raum 1 b", "Raum 02",
            "Raum 3",
        ];
        let mut mixed = sorted;
        mixed.reverse();
        assert_eq!(in_order(&mixed), sorted);
    }

    /// The same order said in another way: letter by letter, and a number
    /// against a number by its size.
    fn step_by_step(one: &str, other: &str) -> Ordering {
        let (one, other) = (one.to_lowercase(), other.to_lowercase());
        let (mut a, mut b) = (one.as_str(), other.as_str());
        let mut zeros = Ordering::Equal;
        let number = |text: &str| {
            let end = text.find(|letter: char| !letter.is_ascii_digit());
            text[..end.unwrap_or(text.len())].to_string()
        };
        loop {
            let (m, n) = (number(a), number(b));
            if m.is_empty() || n.is_empty() {
                let (mut next, mut others) = (a.chars(), b.chars());
                match (next.next(), others.next()) {
                    (None, None) => return zeros,
                    (x, y) if x == y => (a, b) = (next.as_str(), others.as_str()),
                    (x, y) => return x.cmp(&y),
                }
                continue;
            }
            let size = |number: &str| number.parse::<u128>().expect("a short number");
            let by_size = size(&m).cmp(&size(&n));
            if by_size.is_ne() {
                return by_size;
            }
            zeros = zeros.then(m.len().cmp(&n.len()));
            (a, b) = (&a[m.len()..], &b[n.len()..]);
        }
    }

    fn some_name() -> impl Strategy<Value = String> {
        prop_oneof![
            4 => "[aAbÄß /:0-3]{0,6}",
            4 => "[aB]?0{0,2}[0-9]{1,20}[ a]?[0-2]{0,2}",
            1 => ".{0,8}",
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4_000))]

        #[test]
        fn any_names_have_one_order(names in prop::array::uniform3(some_name())) {
            let [a, b, c] = names.each_ref().map(|name| ByName::of(name));
            let (ab, bc) = (a.cmp(&b), b.cmp(&c));
            prop_assert!(ab == b.cmp(&a).reverse());
            if ab == bc {
                prop_assert!(a.cmp(&c) == ab);
            }
            prop_assert!(ab.is_eq() == (names[0].to_lowercase() == names[1].to_lowercase()));
            prop_assert!(ab == step_by_step(&names[0], &names[1]));
        }

        /// Where there are no numbers nothing has changed.
        #[test]
        fn without_numbers_it_is_the_order_there_was(names in prop::array::uniform2("[^0-9]{0,8}")) {
            let [a, b] = names.each_ref().map(|name| ByName::of(name));
            prop_assert!(a.cmp(&b) == names[0].to_lowercase().cmp(&names[1].to_lowercase()));
        }
    }
}
