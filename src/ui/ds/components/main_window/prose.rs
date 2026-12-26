//! Sentences, so that nothing in them ends up alone on a line.
//!
//! GPUI breaks a line at any space. A sentence that is one word too long for
//! its line then leaves that word by itself on the next one, and a number can
//! stand at the end of a line with what it counts on the next. A space that
//! does not break keeps them together.
//!
//! That is for the eye only. What VoiceOver reads and what can be copied has
//! the space it was written with, and names and whatever somebody typed are
//! never set this way.

use std::ops::Range;

use gpui::{Div, SharedString};

use super::name::wrapped;

/// Words that are together longer than this may stand on two lines after all,
/// in letters: in a narrow column with large text they need one each, and
/// GPUI would break in the middle of a word.
const LONGEST: usize = 24;

/// A sentence in as many lines as it takes.
pub(crate) fn prose(text: impl Into<SharedString>) -> Div {
    wrapped(in_company(&text.into()))
}

/// `text` with the last two words of each line kept together, and every
/// number with the word behind it.
pub(in crate::ui::ds::components) fn in_company(text: &SharedString) -> SharedString {
    if !text.contains(' ') {
        return text.clone();
    }
    let lines: Vec<_> = text.split('\n').map(line_in_company).collect();
    lines.join("\n").into()
}

/// The same, and where `range` of `text` is in it. A space that does not break
/// has more bytes than the one it stands for.
pub(in crate::ui::ds::components) fn with_its_place(
    text: &SharedString,
    range: Option<Range<usize>>,
) -> (SharedString, Option<Range<usize>>) {
    let set = in_company(text);
    let place = |byte: usize| {
        let letters = text[..byte].chars().count();
        let mut places = set.char_indices().map(|(place, _)| place);
        places.nth(letters).unwrap_or(set.len())
    };
    let range = range.map(|range| place(range.start)..place(range.end));
    (set, range)
}

fn line_in_company(line: &str) -> String {
    let words: Vec<&str> = line.split(' ').collect();
    // Whether a word stays with the one before it.
    let mut stays = vec![false; words.len()];
    let last = words.len() - 1;
    let counts = |at: &usize| is_a_number(words[at - 1]);
    let wanted = (last > 0).then_some(last).into_iter();
    for at in wanted.chain((1..=last).filter(counts)) {
        let from = (0..at).rev().find(|word| !stays[*word]).unwrap_or(0);
        let to = (at + 1..=last).find(|word| !stays[*word]);
        let together = &words[from..to.unwrap_or(last + 1)];
        let letters: usize = together.iter().map(|word| word.chars().count()).sum();
        stays[at] |= letters <= LONGEST;
    }
    let mut set = words[0].to_string();
    for (word, stays) in words.iter().zip(stays).skip(1) {
        set.push(if stays { '\u{a0}' } else { ' ' });
        set.push_str(word);
    }
    set
}

/// `12`, and also `5.012` or `5,012`, but not the `1.0` of a version.
fn is_a_number(word: &str) -> bool {
    let Some(separator) = word.chars().find(|c| !c.is_ascii_digit()) else {
        return !word.is_empty();
    };
    let mut groups = word.split(separator);
    matches!(separator, '.' | ',')
        && (groups.next()).is_some_and(|first| (1..=3).contains(&first.len()))
        && groups.all(|group| group.len() == 3 && group.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use gpui::{
        InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _, TestAppContext,
        div, px,
    };

    use super::super::super::probe;
    use super::*;
    use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;
    use crate::ui::ds::typography::{TextStyle, TextStyled as _};

    /// `text` with `~` for every space that does not break.
    fn set(text: &'static str) -> String {
        in_company(&text.into()).replace('\u{a0}', "~")
    }

    #[test]
    fn the_last_word_is_not_alone() {
        assert_eq!(
            set("Nobody has to do anything."),
            "Nobody has to do~anything."
        );
        assert_eq!(set("One line\nand the next"), "One~line\nand the~next");
        assert_eq!(set("Faster"), "Faster");
        assert_eq!(set(""), "");
        let long = "Donaudampfschifffahrt Kapitänsmützenabzeichen";
        assert_eq!(set(long), long, "together they need a line of their own");
    }

    #[test]
    fn a_number_stays_with_what_it_counts() {
        assert_eq!(
            set("Password, notes and 1 other"),
            "Password, notes and 1~other"
        );
        assert_eq!(set("Now and 5 other versions"), "Now and 5~other~versions");
        assert_eq!(set("In 12 days all is gone"), "In 12~days all is~gone");
        assert_eq!(
            set("Alle 5.012 Einträge sind da"),
            "Alle 5.012~Einträge sind~da"
        );
        assert_eq!(
            set("All 5,012 entries are there"),
            "All 5,012~entries are~there"
        );
        assert_eq!(set("Version 1.0 is here now"), "Version 1.0 is here~now");
        assert_eq!(set("In 2026.100 it is there"), "In 2026.100 it is~there");
        assert_eq!(
            set("Still 5 Donaudampfschifffahrtsgesellschaften there now"),
            "Still 5 Donaudampfschifffahrtsgesellschaften there~now"
        );
        // Together they are longer than a narrow line, so the last two stay.
        assert_eq!(
            set("These are 1000 vertrauliche Unterlagen"),
            "These are 1000 vertrauliche~Unterlagen"
        );
    }

    #[test]
    fn a_name_keeps_its_place_in_a_sentence() {
        for (text, name) in [
            ("Take 1 copy of “My house 2.kdbx”.", "My house 2.kdbx"),
            ("Nimm „Haus.kdbx“", "Haus.kdbx"),
            ("Take 3 of them", "them"),
        ] {
            let at = text.find(name).expect("it is in there");
            let (set, place) = with_its_place(&text.into(), Some(at..at + name.len()));
            let place = place.expect("a place");
            assert_ne!(set, text, "a space that does not break");
            assert_eq!(set[place].replace('\u{a0}', " "), name);
        }
        assert_eq!(with_its_place(&"One".into(), None), ("One".into(), None));
    }

    /// Whatever the words are, a line can always break after 24 letters, and
    /// nothing but spaces changes.
    #[test]
    fn nothing_but_spaces_changes() {
        let mut random = 7_u32;
        let mut next = |below: u32| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 16) % below
        };
        for case in 0..400 {
            let words: Vec<String> = (0..next(9))
                .map(|_| match next(4) {
                    0 => next(3000).to_string(),
                    _ => "ä".repeat(next(30) as usize),
                })
                .collect();
            let text = words.join(if next(9) == 0 { "\n" } else { " " });
            let set = in_company(&text.clone().into());
            assert_eq!(set.replace('\u{a0}', " "), text, "case {case}");
            for part in set
                .split([' ', '\n'])
                .filter(|part| part.contains('\u{a0}'))
            {
                let letters = part.chars().filter(|c| *c != '\u{a0}').count();
                assert!(letters <= LONGEST, "case {case}: {letters}");
            }
        }
    }

    /// The word that has no room takes the one before it along, and what is
    /// counted its number.
    #[gpui::test]
    fn the_word_before_comes_along(cx: &mut TestAppContext) {
        let lines = |cx: &mut TestAppContext, set: fn(&'static str) -> Div| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(TEXT_SIZE_STANDARD));
                // Room for twelve letters. In tests each is as wide as 0.6 of
                // the size.
                let room = px(12.1 * 0.6 * TextStyle::Body.size());
                let words = set("Move 3 plants into their place");
                div()
                    .w(room)
                    .text_style(TextStyle::Body)
                    .child(words.debug_selector(|| "words".into()))
                    .into_any_element()
            });
            let words = cx.debug_bounds("words").expect("the words");
            (words.size.height / px(TextStyle::Body.line_height())).round()
        };
        // Move 3 | plants into | their place
        assert_eq!(lines(cx, wrapped), 3.);
        // Move | 3 plants | into | their place
        assert_eq!(lines(cx, prose), 4.);
    }
}
