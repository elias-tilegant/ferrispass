//! Names other people wrote, and whether anybody can read them.
//!
//! Many programs write into a vault, and people call things what they like.
//! A name can be empty, or have nothing in it but spaces and marks nobody
//! sees. Whether it can be read is decided here and nowhere else: a row, a
//! page, the quick access panel and a message all ask, and say "Untitled" or
//! leave the name out for the same names.

use gpui::SharedString;

use crate::domain::{shows_nothing, shows_nothing_alone, start_of, whole};
use crate::keepass::repository::UNTITLED;
use crate::tr;

/// `text` without control characters and without the marks that turn the
/// writing direction, so that it cannot read differently from what it is.
/// Nothing is cut: who shows a text of any length looks at the start of it
/// first, as the functions below do.
pub fn cleaned(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !turns_direction(*c))
        .collect()
}

/// Whether there is anything in `name` that somebody could see. Of a very
/// long one only the start is looked at, and the rest counts as something.
pub fn can_be_read(name: &str) -> bool {
    whole(name).is_none_or(|name| !name.chars().all(shows_nothing_alone))
}

/// `name` cleaned and without what nobody sees around it, or `None` when it
/// cannot be read. Of a very long one it is the start.
pub fn readable(name: &str) -> Option<SharedString> {
    readable_up_to(usize::MAX, name)
}

/// The same with room for `most` characters. What nobody sees goes first, so
/// that it takes no room from the name.
pub fn readable_up_to(most: usize, name: &str) -> Option<SharedString> {
    let read = cleaned(start_of(name));
    let shown = without_unseen_ends(&read);
    let end = shown.char_indices().nth(most).map(|(end, _)| end);
    if end.is_none() && whole(name).is_some() {
        return (!shown.is_empty()).then(|| shown.to_string().into());
    }
    let start = without_unseen_ends(&shown[..end.unwrap_or(shown.len())]);
    Some(format!("{start}\u{2026}").into())
}

/// `name` without the signs at both ends that nobody sees. A sign that changes
/// how the one in front of it looks stays with that one: without it a red
/// heart is black.
fn without_unseen_ends(name: &str) -> &str {
    let name = name.trim_start_matches(shows_nothing_alone);
    let seen = name.trim_end_matches(shows_nothing_alone).len();
    let behind = &name[seen..];
    &name[..seen + behind.find(shows_nothing).unwrap_or(behind.len())]
}

/// What two names have in common that look the same to somebody who reads in a
/// hurry: large and small letters make no difference, and no sign that nobody
/// sees does, nor what [`readable`] leaves out.
pub fn looks_like(name: &str) -> String {
    let shown = cleaned(name);
    let seen = shown.chars().filter_map(|c| match c {
        c if c.is_whitespace() => Some(' '),
        c => (!shows_nothing_alone(c)).then_some(c),
    });
    seen.collect::<String>().trim().to_lowercase()
}

/// The title of an entry, or `None` for an entry without one. An empty title
/// comes out of the vault as "Untitled", whatever the language is.
pub fn entry_title(title: &str) -> Option<SharedString> {
    readable(title).filter(|_| title != UNTITLED)
}

/// The title of an entry, or the words for an entry without one.
pub fn entry_title_in_words(title: &str) -> SharedString {
    entry_title(title).unwrap_or_else(|| tr!("main.entry.untitled"))
}

/// The marks that turn the writing direction around: every character Unicode
/// lists as `Bidi_Control`, the Arabic letter mark U+061C among them.
fn turns_direction(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};

    /// Each of these alone, and all of them together, is no name.
    const UNSEEN: [&str; 12] = [
        "",
        " \t\u{A0}\u{3000}",
        "\u{7}\n\u{0}",
        "\u{202E}\u{2069}\u{061C}",
        "\u{200B}",
        "\u{200C}\u{200D}\u{2060}\u{FEFF}",
        "\u{AD}\u{34F}",
        "\u{115F}\u{1160}\u{3164}\u{FFA0}",
        "\u{180E}\u{FE0F}\u{E0100}",
        "\u{E0061}\u{E007F}",
        "\u{2800}",
        "\u{1D173}\u{1BCA0}\u{FFF0}\u{17B4}",
    ];

    #[test]
    fn a_name_of_marks_nobody_sees_is_no_name() {
        for name in UNSEEN.into_iter().chain([UNSEEN.concat().as_str()]) {
            assert!(!can_be_read(name), "{name:?}");
            assert_eq!(readable(name), None, "{name:?}");
            assert_eq!(entry_title(name), None, "{name:?}");
        }
        for name in ["-", "0", "ü", "\u{301}", "中", "👩‍💻", "\u{E000}"] {
            for unseen in UNSEEN {
                let among_others = format!("{unseen}{name}{unseen}");
                assert!(can_be_read(&among_others), "{among_others:?}");
            }
        }
    }

    /// What joins the signs of a name is part of it. What turns the direction
    /// is not, and no spaces stand around it.
    #[test]
    fn a_name_keeps_what_belongs_to_it() {
        for (name, shown) in [
            (" NHP\u{7} \u{202E}100\u{2069} ", "NHP 100"),
            ("👩\u{200D}💻 Nora", "👩\u{200D}💻 Nora"),
            ("می\u{200C}خواهم", "می\u{200C}خواهم"),
            // A red heart, and black without the sign behind it.
            ("\u{2764}\u{FE0F} Haus", "\u{2764}\u{FE0F} Haus"),
            ("Haus \u{2764}\u{FE0F}", "Haus \u{2764}\u{FE0F}"),
            ("\u{FE0F}Haus\u{FE0F}\u{200B} \u{FE0F}", "Haus\u{FE0F}"),
            ("\u{200D}Haus \u{FE0F}", "Haus"),
            (
                "\u{3164}\u{E0061}\u{2764}\u{FE0F}\u{2800}",
                "\u{2764}\u{FE0F}",
            ),
        ] {
            assert_eq!(readable(name).as_deref(), Some(shown));
        }
    }

    #[test]
    fn a_name_is_cut_behind_what_nobody_sees() {
        let unseen = "\u{200B} \u{FE0F}".repeat(30);
        for (name, shown) in [
            (format!("{unseen}Haus"), "Haus"),
            (format!("Haus{unseen}"), "Haus"),
            (format!("{unseen}Hausrat"), "Hausr\u{2026}"),
            (format!("Ha{unseen}usrat"), "Ha\u{2026}"),
            ("Haus am See".to_string(), "Haus\u{2026}"),
        ] {
            let name = readable_up_to(5, &name);
            assert_eq!(name.as_deref(), Some(shown));
        }
        assert_eq!(readable_up_to(5, &unseen), None);
    }

    /// There can be a hundred million characters. Of what was not looked at
    /// nobody can say that it is nothing.
    #[test]
    fn of_a_very_long_name_only_the_start_is_read() {
        for unseen in [" ", "\u{200B}", "\u{7}"] {
            let unseen = unseen.repeat(20_000);
            for (name, shown) in [
                (format!("Haus{unseen}Garten"), "Haus\u{2026}"),
                (format!("{unseen}Haus"), "\u{2026}"),
            ] {
                assert!(can_be_read(&name));
                assert_eq!(readable(&name).as_deref(), Some(shown));
            }
        }
        let long = readable(&"ä".repeat(1_000_000)).expect("a name");
        assert!(long.len() < 11_000 && long.ends_with('\u{2026}'));
    }

    #[test]
    fn names_look_the_same_whatever_nobody_sees_in_them() {
        let name = looks_like("Haus am See");
        for same in [
            "haus AM see",
            "Ha\u{200B}us am\u{A0}See",
            "Haus\u{FE0F} am\u{202E} See",
            " Haus am See\u{200B} ",
            "Haus\t am\n See",
        ] {
            assert_eq!(looks_like(same), name);
        }
        for other in ["Hausam See", "Haus\tam See", "Haus am See 2", "Haus-am See"] {
            assert_ne!(looks_like(other), name);
        }
    }

    #[test]
    fn an_entry_without_a_title_is_called_so_in_every_language() {
        for title in ["", "\u{200B}", UNTITLED] {
            assert_eq!(entry_title(title), None, "{title:?}");
            shown_in::with(Language::German, || {
                assert_eq!(entry_title_in_words(title), "Ohne Titel", "{title:?}");
            });
        }
        assert_eq!(entry_title_in_words(" Radio "), "Radio");
    }
}
