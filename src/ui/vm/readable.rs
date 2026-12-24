//! Names other people wrote, and whether anybody can read them.
//!
//! Many programs write into a vault, and people call things what they like.
//! A name can be empty, or have nothing in it but spaces and marks nobody
//! sees. Whether it can be read is decided here and nowhere else: a row, a
//! page, the quick access panel and a message all ask, and say "Untitled" or
//! leave the name out for the same names.

use gpui::SharedString;

use crate::keepass::repository::UNTITLED;
use crate::tr;

/// `text` without control characters and without the marks that turn the
/// writing direction, so that it cannot read differently from what it is.
pub fn cleaned(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !turns_direction(*c))
        .collect()
}

/// Whether there is anything in `name` that somebody could see.
pub fn can_be_read(name: &str) -> bool {
    name.chars()
        .any(|c| !c.is_control() && !c.is_whitespace() && !shows_nothing(c))
}

/// `name` cleaned and without the spaces around it, or `None` when it cannot
/// be read.
pub fn readable(name: &str) -> Option<SharedString> {
    can_be_read(name).then(|| cleaned(name).trim().to_string().into())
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

/// The characters that are drawn as nothing: every one Unicode lists as
/// `Default_Ignorable_Code_Point`, the marks for the direction among them, and
/// the Braille pattern without a dot. In a name with letters some of them
/// matter, as between the parts of an emoji, so nobody takes them out.
fn shows_nothing(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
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
        ] {
            assert_eq!(readable(name).as_deref(), Some(shown));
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
